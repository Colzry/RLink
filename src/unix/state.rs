//! One namespace per mount. Only writes and non-resumable FTP need a local file.
use crate::remote::{self, Remote, Stream};
use anyhow::{Result, ensure};
use fuser::*;
use std::{
    collections::HashMap,
    ffi::OsStr,
    io::{Read, Seek, SeekFrom, Write},
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};
use tempfile::NamedTempFile;

pub(super) const ROOT: INodeNo = INodeNo(1);
pub(super) const TTL: Duration = Duration::from_secs(2);
type FsResult<T> = Result<T, Errno>;

struct Cursor {
    pos: u64,
    stream: Stream,
}
struct Node {
    path: String,
    attr: FileAttr,
    listed: Option<Instant>,
    opens: u32,
    staging: Option<NamedTempFile>,
    dirty: bool,
    cursor: Option<Cursor>,
}

impl Node {
    fn read(
        &mut self,
        remote: &dyn Remote,
        offset: u64,
        size: u32,
        cache: &std::path::Path,
    ) -> Result<Vec<u8>> {
        let len = self.attr.size.saturating_sub(offset).min(size as u64) as usize;
        if len == 0 {
            return Ok(Vec::new());
        }
        if !remote.random_access() && self.staging.is_none() {
            self.stage(remote, cache, false)?;
        }
        let mut data = vec![0; len];
        if let Some(file) = self.staging.as_mut() {
            file.seek(SeekFrom::Start(offset))?;
            file.read_exact(&mut data)?;
            return Ok(data);
        }
        let mut done = 0;
        while done < len {
            let pos = offset + done as u64;
            let mut stream = match self.cursor.take() {
                Some(c) if c.pos == pos && c.stream.end() > pos => c.stream,
                other => match other.and_then(|c| c.stream.fork_at(pos)) {
                    Some(s) => s,
                    None => remote.reader(
                        &self.path,
                        pos,
                        self.attr.size.min(pos.saturating_add(2 * 1024 * 1024)),
                    )?,
                },
            };
            let n = (stream.end().saturating_sub(pos)).min((len - done) as u64) as usize;
            ensure!(n > 0, "Empty read range");
            stream.read_exact(&mut data[done..done + n])?;
            self.cursor = Some(Cursor {
                pos: pos + n as u64,
                stream,
            });
            done += n;
        }
        Ok(data)
    }

    fn stage(
        &mut self,
        remote: &dyn Remote,
        cache: &std::path::Path,
        truncate: bool,
    ) -> Result<()> {
        self.cursor = None;
        if self.staging.is_some() {
            return Ok(());
        }
        let mut file = NamedTempFile::new_in(cache)?;
        if !truncate {
            let mut offset = 0;
            while offset < self.attr.size {
                let mut stream = remote.reader(&self.path, offset, self.attr.size)?;
                let len = (self.attr.size.min(stream.end())).saturating_sub(offset);
                ensure!(
                    len > 0 && std::io::copy(&mut stream.by_ref().take(len), &mut file)? == len,
                    "Incomplete remote file"
                );
                offset += len;
            }
        }
        self.staging = Some(file);
        Ok(())
    }

    fn upload(&mut self, remote: &dyn Remote) -> Result<()> {
        if self.dirty {
            let file = self
                .staging
                .as_ref()
                .expect("dirty file must have local data");
            file.as_file().sync_all()?;
            remote.put(&self.path, file.reopen()?)?;
            self.dirty = false;
        }
        if self.opens == 0 {
            self.cursor = None;
            self.staging = None;
        }
        Ok(())
    }
}
impl Drop for Node {
    fn drop(&mut self) {
        // Keep recoverable data if a forced external unmount interrupted upload.
        if self.dirty
            && let Some(file) = self.staging.take()
        {
            let _ = file.keep();
        }
    }
}

pub(super) struct State {
    remote: Arc<dyn Remote>,
    nodes: HashMap<INodeNo, Node>,
    names: HashMap<String, INodeNo>,
    pub(super) cache: PathBuf,
    next: u64,
    readonly: bool,
    pub(super) closing: bool,
    pub(super) error: Option<String>,
}

impl State {
    pub(super) fn new(remote: Arc<dyn Remote>, cache: PathBuf, readonly: bool) -> Self {
        let mut fs = Self {
            remote,
            nodes: HashMap::new(),
            names: HashMap::new(),
            cache,
            next: 1,
            readonly,
            closing: false,
            error: None,
        };
        fs.insert(String::new(), true, 0);
        fs
    }

    fn insert(&mut self, path: String, dir: bool, size: u64) -> INodeNo {
        let ino = INodeNo(self.next);
        self.next += 1;
        let now = SystemTime::now();
        let attr = FileAttr {
            ino,
            size,
            blocks: size.div_ceil(512),
            atime: now,
            mtime: now,
            ctime: now,
            crtime: now,
            kind: if dir {
                FileType::Directory
            } else {
                FileType::RegularFile
            },
            perm: (if dir { 0o500 } else { 0o400 }) | if self.readonly { 0 } else { 0o200 },
            nlink: if dir { 2 } else { 1 },
            uid: unsafe { libc::geteuid() },
            gid: unsafe { libc::getegid() },
            rdev: 0,
            blksize: 4096,
            flags: 0,
        };
        self.names.insert(path.clone(), ino);
        self.nodes.insert(
            ino,
            Node {
                path,
                attr,
                listed: None,
                opens: 0,
                staging: None,
                dirty: false,
                cursor: None,
            },
        );
        ino
    }
    fn io<T>(&mut self, result: Result<T>) -> FsResult<T> {
        result.map_err(|e| {
            self.error = Some(format!("{e:#}"));
            Errno::EIO
        })
    }
    fn writable(&self) -> FsResult<()> {
        if self.readonly {
            Err(Errno::EROFS)
        } else if self.closing {
            Err(Errno::EBUSY)
        } else {
            Ok(())
        }
    }
    fn node(&self, ino: INodeNo) -> FsResult<&Node> {
        self.nodes.get(&ino).ok_or(Errno::ENOENT)
    }
    pub(super) fn attr(&self, ino: INodeNo) -> FsResult<FileAttr> {
        Ok(self.node(ino)?.attr)
    }
    fn child(&self, parent: INodeNo, name: &OsStr) -> FsResult<String> {
        let par = self.node(parent)?;
        if par.attr.kind != FileType::Directory {
            return Err(Errno::ENOTDIR);
        }
        let name = name.to_str().ok_or(Errno::EINVAL)?;
        remote::validate_name(name).map_err(|_| Errno::EINVAL)?;
        Ok(if par.path.is_empty() {
            name.to_owned()
        } else {
            format!("{}/{name}", par.path)
        })
    }
    pub(super) fn refresh(&mut self, parent: INodeNo) -> FsResult<()> {
        let dir = self.node(parent)?;
        if dir.listed.is_some_and(|time| time.elapsed() < TTL) {
            return Ok(());
        }
        let base = dir.path.clone();
        let list = self.io(self.remote.list(&base))?;
        let mut found = std::collections::HashSet::new();
        for e in list {
            let Ok(path) = self.child(parent, OsStr::new(&e.name)) else {
                continue;
            };
            found.insert(path.clone());
            if let Some(&ino) = self.names.get(&path) {
                let n = self.nodes.get_mut(&ino).unwrap();
                if n.opens != 0 || n.dirty {
                    continue;
                }
                if (n.attr.kind == FileType::Directory) == e.dir {
                    if n.attr.size != e.size {
                        n.attr.size = e.size;
                        n.attr.blocks = e.size.div_ceil(512);
                        n.attr.mtime = SystemTime::now();
                    }
                    continue;
                }
                if self.busy(&path) {
                    continue;
                }
                self.remove_tree(&path);
            }
            self.insert(path, e.dir, e.size);
        }
        let missing: Vec<_> = self
            .nodes
            .values()
            .filter(|n| {
                !n.path.is_empty() && parent_path(&n.path) == base && !found.contains(&n.path)
            })
            .map(|n| n.path.clone())
            .collect();
        for path in missing {
            if !self.busy(&path) {
                self.remove_tree(&path)
            }
        }
        self.nodes.get_mut(&parent).unwrap().listed = Some(Instant::now());
        Ok(())
    }
    fn busy(&self, path: &str) -> bool {
        self.nodes
            .values()
            .any(|n| (n.opens != 0 || n.dirty) && under(&n.path, path))
    }
    fn remove_tree(&mut self, path: &str) {
        self.names.retain(|p, id| {
            if under(p, path) {
                self.nodes.remove(id);
                false
            } else {
                true
            }
        });
    }
    pub(super) fn lookup(&mut self, parent: INodeNo, name: &OsStr) -> FsResult<FileAttr> {
        let path = self.child(parent, name)?;
        self.refresh(parent)?;
        self.attr(*self.names.get(&path).ok_or(Errno::ENOENT)?)
    }
    pub(super) fn list(
        &mut self,
        ino: INodeNo,
        offset: u64,
        reply: &mut ReplyDirectory,
    ) -> FsResult<()> {
        self.refresh(ino)?;
        let base = &self.node(ino)?.path;
        let parent = self.names[parent_path(base)];
        let mut entries = vec![
            (ino, FileType::Directory, "."),
            (parent, FileType::Directory, ".."),
        ];
        for n in self
            .nodes
            .values()
            .filter(|n| !n.path.is_empty() && parent_path(&n.path) == base)
        {
            entries.push((n.attr.ino, n.attr.kind, n.path.rsplit('/').next().unwrap()));
        }
        entries[2..].sort_unstable_by_key(|(id, _, _)| id.0);
        for (index, (id, kind, name)) in entries.into_iter().enumerate().skip(offset as usize) {
            if reply.add(id, index as u64 + 1, kind, name) {
                break;
            }
        }
        Ok(())
    }
    pub(super) fn open(&mut self, id: INodeNo, flags: i32) -> FsResult<()> {
        if self.closing {
            return Err(Errno::EBUSY);
        }
        if flags & libc::O_ACCMODE != libc::O_RDONLY {
            self.writable()?
        }
        if self.attr(id)?.kind == FileType::Directory {
            return Err(Errno::EISDIR);
        }
        self.nodes.get_mut(&id).unwrap().opens += 1;
        Ok(())
    }
    pub(super) fn read(&mut self, id: INodeNo, off: u64, size: u32) -> FsResult<Vec<u8>> {
        let n = self.nodes.get_mut(&id).ok_or(Errno::ENOENT)?;
        let result = n.read(self.remote.as_ref(), off, size, &self.cache);
        self.io(result)
    }
    pub(super) fn modify(
        &mut self,
        id: INodeNo,
        off: u64,
        data: Option<&[u8]>,
    ) -> FsResult<FileAttr> {
        self.writable()?;
        let node = self.nodes.get_mut(&id).ok_or(Errno::ENOENT)?;
        if node.attr.kind == FileType::Directory {
            return Err(Errno::EISDIR);
        }
        let result = (|| -> Result<FileAttr> {
            node.stage(
                self.remote.as_ref(),
                &self.cache,
                data.is_none() && off == 0,
            )?;
            let file = node.staging.as_mut().unwrap();
            if let Some(bytes) = data {
                file.seek(SeekFrom::Start(off))?;
                file.write_all(bytes)?;
            } else {
                file.as_file().set_len(off)?;
            }
            node.dirty = true;
            node.attr.size = file.as_file().metadata()?.len();
            node.attr.blocks = node.attr.size.div_ceil(512);
            node.attr.mtime = SystemTime::now();
            if node.opens == 0 {
                node.upload(self.remote.as_ref())?
            }
            Ok(node.attr)
        })();
        self.io(result)
    }
    pub(super) fn flush(&mut self, id: INodeNo, release: bool) -> FsResult<()> {
        let n = self.nodes.get_mut(&id).ok_or(Errno::ENOENT)?;
        if release {
            n.opens = n.opens.saturating_sub(1)
        }
        let result = n.upload(self.remote.as_ref());
        self.io(result)
    }
    pub(super) fn has_open_files(&self) -> bool {
        self.nodes.values().any(|n| n.opens > 0)
    }

    pub(super) fn drain(&mut self) -> Result<()> {
        ensure!(!self.has_open_files(), crate::i18n::close_files());
        for node in self.nodes.values_mut() {
            node.upload(self.remote.as_ref())?
        }
        self.closing = true;
        Ok(())
    }
    pub(super) fn create(
        &mut self,
        parent: INodeNo,
        name: &OsStr,
        dir: bool,
    ) -> FsResult<FileAttr> {
        self.writable()?;
        let path = self.child(parent, name)?;
        self.refresh(parent)?;
        if self.names.contains_key(&path) {
            return Err(Errno::EEXIST);
        }
        if dir {
            self.io(self.remote.mkdir(&path))?;
        } else {
            let file = self.io(tempfile::tempfile_in(&self.cache).map_err(Into::into))?;
            self.io(self.remote.put(&path, file))?;
        }
        let id = self.insert(path, dir, 0);
        if !dir {
            self.open(id, libc::O_RDWR)?
        }
        self.attr(id)
    }
    pub(super) fn delete(&mut self, parent: INodeNo, name: &OsStr, dir: bool) -> FsResult<()> {
        self.writable()?;
        let id = self.lookup(parent, name)?.ino;
        let path = self.node(id)?.path.clone();
        if self.busy(&path) {
            return Err(Errno::EBUSY);
        }
        if (self.attr(id)?.kind == FileType::Directory) != dir {
            return Err(Errno::EINVAL);
        }
        if dir && !self.io(self.remote.list(&path))?.is_empty() {
            return Err(Errno::ENOTEMPTY);
        }
        self.io(self.remote.delete(&path, dir))?;
        self.remove_tree(&path);
        Ok(())
    }
    pub(super) fn rename(
        &mut self,
        parent: INodeNo,
        name: &OsStr,
        to: INodeNo,
        new: &OsStr,
    ) -> FsResult<()> {
        self.writable()?;
        let id = self.lookup(parent, name)?.ino;
        let src = self.node(id)?.path.clone();
        let dest = self.child(to, new)?;
        if src == dest {
            return Ok(());
        }
        if under(&dest, &src) {
            return Err(Errno::EINVAL);
        }
        self.refresh(to)?;
        if self.names.contains_key(&dest) {
            return Err(Errno::EEXIST);
        }
        if self.busy(&src) {
            return Err(Errno::EBUSY);
        }
        self.io(self.remote.rename(&src, &dest))?;
        for n in self.nodes.values_mut().filter(|n| under(&n.path, &src)) {
            self.names.remove(&n.path);
            n.path.replace_range(..src.len(), &dest);
            self.names.insert(n.path.clone(), n.attr.ino);
        }
        Ok(())
    }
}
fn parent_path(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(p, _)| p)
}
fn under(path: &str, base: &str) -> bool {
    path == base || path.strip_prefix(base).is_some_and(|s| s.starts_with('/'))
}
