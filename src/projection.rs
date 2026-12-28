//! Session-scoped NTFS projections. Windows supplies file handles and requests
//! missing byte ranges; no network drive, persistent shell registration or kernel extension.
use crate::i18n as lang;
use crate::{
    model::Profile,
    remote::{self, Entry, Remote},
};
use anyhow::{Context, Result, ensure};
use cloud_filter::{
    error::{CResult, CloudErrorKind as CloudError},
    filter::{Request, StateWatchEvent, SyncFilter, info, ticket},
    metadata::Metadata,
    placeholder_create_info::PlaceholderCreateInfo as Placeholder,
    root::{Connection, Session},
    utility::{FileTime, WriteAt},
};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    fs,
    io::Read,
    ops::Range,
    os::windows::{
        fs::{MetadataExt, OpenOptionsExt},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant, SystemTime},
};
use windows::{
    Win32::Storage::CloudFilters::*,
    core::{HSTRING, w},
};
use windows_sys::Win32::Foundation::ERROR_CLOUD_FILE_REQUEST_CANCELED;
use windows_sys::Win32::Storage::FileSystem::{
    DDD_EXACT_MATCH_ON_REMOVE, DDD_RAW_TARGET_PATH, DDD_REMOVE_DEFINITION, DefineDosDeviceW,
    QueryDosDeviceW,
};

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
struct Drive {
    name: Vec<u16>,
    target: Vec<u16>,
}
impl Drive {
    fn new(letter: &str, root: &Path) -> Result<Self> {
        let name = wide(letter);
        let target = wide(&format!(r"\??\{}", root.display()));
        ensure!(
            unsafe { DefineDosDeviceW(DDD_RAW_TARGET_PATH, name.as_ptr(), target.as_ptr()) } != 0,
            lang::map_error(std::io::Error::last_os_error())
        );
        Ok(Self { name, target })
    }
    fn active(&self) -> bool {
        let mut buf = vec![0; 32768];
        let n = unsafe { QueryDosDeviceW(self.name.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) };
        n > 0 && buf.starts_with(&self.target)
    }
    fn remove(&self) -> Result<()> {
        if self.active() {
            let flags = DDD_RAW_TARGET_PATH | DDD_REMOVE_DEFINITION | DDD_EXACT_MATCH_ON_REMOVE;
            ensure!(
                unsafe { DefineDosDeviceW(flags, self.name.as_ptr(), self.target.as_ptr()) } != 0,
                lang::unmount_error()
            );
        }
        Ok(())
    }
}
impl Drop for Drive {
    fn drop(&mut self) {
        let _ = self.remove();
    }
}

struct Registration(PathBuf);
impl Registration {
    fn register(path: &Path, random_access: bool) -> Result<Self> {
        let registration = CF_SYNC_REGISTRATION {
            StructSize: size_of::<CF_SYNC_REGISTRATION>() as u32,
            ProviderName: w!("RLink"),
            ProviderVersion: w!("0.2.0"),
            ..Default::default()
        };
        let policies = CF_SYNC_POLICIES {
            StructSize: size_of::<CF_SYNC_POLICIES>() as u32,
            // With partial hydration, persist each range before completing reads.
            // Otherwise unaligned decoder reads across the cache boundary can
            // fail with ERROR_OFFSET_ALIGNMENT_VIOLATION on Windows.
            Hydration: if random_access {
                CF_HYDRATION_POLICY {
                    Primary: CF_HYDRATION_POLICY_PARTIAL,
                    Modifier: CF_HYDRATION_POLICY_MODIFIER_VALIDATION_REQUIRED,
                }
            } else {
                // FTP servers need not support restarting a transfer at an offset.
                CF_HYDRATION_POLICY {
                    Primary: CF_HYDRATION_POLICY_FULL,
                    Modifier: CF_HYDRATION_POLICY_MODIFIER_NONE,
                }
            },
            Population: CF_POPULATION_POLICY {
                Primary: CF_POPULATION_POLICY_FULL,
                Modifier: CF_POPULATION_POLICY_MODIFIER_NONE,
            },
            InSync: CF_INSYNC_POLICY_TRACK_FILE_LAST_WRITE_TIME,
            ..Default::default()
        };
        unsafe {
            CfRegisterSyncRoot(
                &HSTRING::from(path),
                &registration,
                &policies,
                CF_REGISTER_FLAG_DISABLE_ON_DEMAND_POPULATION_ON_ROOT
                    | CF_REGISTER_FLAG_MARK_IN_SYNC_ON_ROOT,
            )
        }
        .context(lang::cloud_error())?;
        Ok(Self(path.to_owned()))
    }
}
impl Drop for Registration {
    fn drop(&mut self) {
        unsafe {
            let _ = CfUnregisterSyncRoot(&HSTRING::from(self.0.as_path()));
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Stamp {
    dir: bool,
    len: u64,
    mtime: u64,
}
impl Stamp {
    fn local(m: &fs::Metadata) -> Self {
        Self {
            dir: m.is_dir(),
            len: m.len(),
            mtime: m.last_write_time(),
        }
    }
}
#[derive(Default)]
struct Index {
    known: BTreeMap<String, Stamp>,
    loaded: BTreeSet<String>,
}
fn join(parent: &str, name: &str) -> String {
    if parent.is_empty() {
        name.to_owned()
    } else {
        format!("{parent}/{name}")
    }
}
fn check_entry(path: &Path, m: &fs::Metadata) -> Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::{
        Foundation::INVALID_HANDLE_VALUE,
        Storage::FileSystem::{FindClose, FindFirstFileW, WIN32_FIND_DATAW},
    };
    if m.file_attributes() & 0x400 == 0 {
        return Ok(());
    }
    let name: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut info = WIN32_FIND_DATAW::default();
    let h = unsafe { FindFirstFileW(name.as_ptr(), &mut info) };
    if h == INVALID_HANDLE_VALUE {
        return Err(std::io::Error::last_os_error().into());
    }
    unsafe { FindClose(h) };
    // Only Cloud Files tags (IO_REPARSE_TAG_CLOUD through CLOUD_F).
    ensure!(info.dwReserved0 & !0xf000 == 0x9000001a, lang::no_links());
    Ok(())
}
// SMB can share one handle across offsets. FTP needs separate transfers for
// the player and Windows' outstanding probes at the previous position.
struct Cursor {
    id: i64,
    path: String,
    next: u64,
    stream: remote::Stream,
    last_use: Instant,
}
struct Shared {
    idle: Mutex<VecDeque<Cursor>>,
    reader_limit: usize,
    reads: Option<Mutex<ReadAhead>>,
    spare: Mutex<Vec<u8>>,
    root: PathBuf,
    remote: Arc<dyn Remote>,
    readonly: bool,
    index: Mutex<Index>,
    writes: Mutex<()>,
    dirty: AtomicBool,
    error: Mutex<Option<String>>,
}
impl Shared {
    fn reader_at(&self, id: i64, path: &str, offset: u64) -> Option<remote::Stream> {
        let mut idle = self.idle.lock().unwrap();
        if let Some(idx) = idle.iter().position(|c| {
            c.id == id && c.path == path && (c.next == offset || c.stream.random_access())
        }) {
            if let Some(reader) = idle[idx].stream.fork_at(offset) {
                idle[idx].last_use = Instant::now();
                return Some(reader);
            }
            return idle.remove(idx).map(|c| c.stream);
        }
        if idle.len() >= self.reader_limit {
            let old = idle.pop_front();
            drop(idle);
            drop(old);
        }
        None
    }
    fn save_reader(&self, cursor: Cursor) {
        let mut idle = self.idle.lock().unwrap();
        idle.push_back(cursor);
        if idle.len() > self.reader_limit {
            let old = idle.pop_front();
            drop(idle);
            drop(old);
        }
    }
    fn close_reader(&self) {
        let old = std::mem::take(&mut *self.idle.lock().unwrap());
        drop(old);
    }
    fn expire_reader(&self) {
        let mut idle = self.idle.lock().unwrap();
        let mut old = Vec::new();
        while idle
            .front()
            .is_some_and(|c| c.last_use.elapsed() >= Duration::from_secs(4))
        {
            old.push(idle.pop_front().unwrap());
        }
        drop(idle);
        drop(old);
    }
    fn relative(&self, path: &Path) -> Result<String> {
        let rel = path
            .strip_prefix(&self.root)?
            .to_str()
            .context(lang::invalid_name())?
            .replace('\\', "/");
        for part in rel.split('/').filter(|s| !s.is_empty()) {
            remote::validate_name(part)?;
        }
        Ok(rel)
    }
    fn populate(
        &self,
        parent: &str,
        entries: Vec<Entry>,
        ticket: Option<ticket::FetchPlaceholders>,
    ) -> Result<()> {
        let mut files = Vec::new();
        let mut known = BTreeMap::new();
        let mut names = BTreeSet::new();
        let time = FileTime::try_from(SystemTime::now())?;
        for entry in entries {
            if remote::validate_name(&entry.name).is_err() {
                continue;
            }
            ensure!(
                names.insert(entry.name.to_lowercase()),
                lang::case_conflict()
            );
            let path = join(parent, &entry.name);
            let mut meta = if entry.dir {
                Metadata::directory()
            } else {
                Metadata::file().size(entry.size)
            };
            if self.readonly && !entry.dir {
                meta = meta.attributes(1)
            }
            let placeholder = Placeholder::new(&entry.name)
                .metadata(
                    meta.created(time)
                        .written(time)
                        .changed(time)
                        .accessed(time),
                )
                .blob(
                    getrandom::u64()
                        .map_err(|_| anyhow::anyhow!(lang::id_error()))?
                        .to_le_bytes()
                        .to_vec(),
                )
                .mark_in_sync();
            files.push(placeholder);
            known.insert(
                path,
                Stamp {
                    dir: entry.dir,
                    len: entry.size,
                    mtime: time.to_raw(),
                },
            );
        }
        let folder = self.root.join(parent);
        match ticket {
            None => {
                for file in files {
                    file.create(&folder)?;
                }
            }
            Some(t) => {
                t.pass_with_placeholders(&mut files)?;
                for file in &files {
                    file.result()?;
                }
            }
        }
        let mut index = self.index.lock().unwrap();
        index.known.extend(known);
        index.loaded.insert(parent.to_owned());
        Ok(())
    }
    fn make_parents(&self, path: &str) -> Result<()> {
        let Some((parent, _)) = path.rsplit_once('/') else {
            return Ok(());
        };
        if self.index.lock().unwrap().known.contains_key(parent) {
            return Ok(());
        }
        self.make_parents(parent)?;
        self.remote.mkdir(parent)?;
        let mut idx = self.index.lock().unwrap();
        idx.known.insert(
            parent.to_owned(),
            Stamp {
                dir: true,
                len: 0,
                mtime: 0,
            },
        );
        idx.loaded.insert(parent.to_owned());
        Ok(())
    }
    fn rename(&self, old: &str, new: &str) -> Result<()> {
        ensure!(!old.is_empty() && !new.is_empty(), lang::move_root());
        let _guard = self.writes.lock().unwrap();
        if !self.index.lock().unwrap().known.contains_key(old) {
            return Ok(());
        }
        self.make_parents(new)?;
        self.close_reader();
        self.remote.rename(old, new)?;
        let mut index = self.index.lock().unwrap();
        let rename = |key: String| {
            if key == old || key.starts_with(&format!("{old}/")) {
                format!("{new}{}", &key[old.len()..])
            } else {
                key
            }
        };
        index.known = std::mem::take(&mut index.known)
            .into_iter()
            .map(|(k, v)| (rename(k), v))
            .collect();
        index.loaded = std::mem::take(&mut index.loaded)
            .into_iter()
            .map(rename)
            .collect();
        Ok(())
    }
    fn remove_remote(&self, path: &str, dir: bool) -> Result<()> {
        // A DAV DELETE recursively removes collections. Never delete unseen children.
        ensure!(
            !dir || self.remote.list(path)?.is_empty(),
            lang::not_empty(path)
        );
        self.close_reader();
        self.remote.delete(path, dir)
    }
    fn delete(&self, path: &str) -> Result<()> {
        ensure!(!path.is_empty(), lang::delete_root());
        let _guard = self.writes.lock().unwrap();
        let stamp = self.index.lock().unwrap().known.get(path).copied();
        if let Some(info) = stamp {
            self.remove_remote(path, info.dir)?;
            let mut idx = self.index.lock().unwrap();
            idx.known.remove(path);
            idx.loaded.remove(path);
        }
        Ok(())
    }
    // Only enumerate materialized directories; never walk unvisited remote trees.
    fn sync(&self, mut stopping: Option<&mut Vec<fs::File>>) -> Result<()> {
        if self.readonly {
            return Ok(());
        }
        let _guard = self.writes.lock().unwrap();
        let mut removed = BTreeMap::new();
        let mut dirs = self.index.lock().unwrap().loaded.clone();
        while let Some(dir) = dirs.pop_first() {
            let folder = if dir.is_empty() {
                self.root.clone()
            } else {
                self.root.join(&dir)
            };
            if !folder.try_exists()? {
                for (key, stamp) in &self.index.lock().unwrap().known {
                    if key.starts_with(&format!("{dir}/")) {
                        removed.insert(key.clone(), stamp.dir);
                    }
                }
                continue;
            }
            check_entry(&folder, &fs::symlink_metadata(&folder)?)
                .with_context(|| lang::check_dir(&dir))?;
            let mut present = BTreeSet::new();
            for item in fs::read_dir(&folder)? {
                let item = item?;
                let path = self.relative(&item.path())?;
                let m = item.metadata()?;
                check_entry(&item.path(), &m).with_context(|| lang::check_file(&path))?;
                // Last-write timestamps can lag until the editor closes its handle.
                // Hold non-hydrating read handles until the drive is disconnected.
                if !m.is_dir()
                    && let Some(held) = stopping.as_mut()
                {
                    use windows_sys::Win32::Storage::FileSystem::{
                        FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
                    };
                    held.push(
                        fs::File::options()
                            .read(true)
                            .share_mode(FILE_SHARE_READ)
                            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
                            .open(item.path())
                            .with_context(|| lang::close_file(&path))?,
                    );
                }
                let stamp = Stamp::local(&m);
                present.insert(path.clone());
                let previous = self.index.lock().unwrap().known.get(&path).copied();
                if let Some(prev) = previous {
                    ensure!(prev.dir == stamp.dir, lang::type_changed());
                    if stamp.dir || stamp == prev {
                        continue;
                    }
                }
                if stamp.dir {
                    self.remote.mkdir(&path)?;
                    dirs.insert(path.clone());
                    self.index.lock().unwrap().loaded.insert(path.clone());
                } else {
                    // Refuse to upload while another handle is writing.
                    let file = fs::File::options()
                        .read(true)
                        .share_mode(1)
                        .open(item.path())?;
                    // PUT/overwrite may truncate the source before the upload reads
                    // its body. Materialize any untouched ranges while it still exists.
                    if m.file_attributes()
                        & windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT
                        != 0
                        && stamp.len != 0
                    {
                        use std::os::windows::io::AsRawHandle;
                        use windows::Win32::Foundation::HANDLE;
                        // The handle remains open through this synchronous operation.
                        unsafe {
                            CfHydratePlaceholder(
                                HANDLE(file.as_raw_handle()),
                                0,
                                -1,
                                CF_HYDRATE_FLAG_NONE,
                                None,
                            )
                        }
                        .with_context(|| lang::fetch_error(&path))?;
                    }
                    self.close_reader();
                    self.remote
                        .put(&path, file)
                        .with_context(|| lang::upload_error(&path))?;
                }
                self.index.lock().unwrap().known.insert(path, stamp);
            }
            // New local files are ordinary NTFS entries, so CFAPI does not
            // dispatch delete callbacks for them. Reconcile those separately.
            let missing: Vec<_> = self
                .index
                .lock()
                .unwrap()
                .known
                .iter()
                .filter(|(p, _)| {
                    p.rsplit_once('/').map_or("", |(s, _)| s) == dir && !present.contains(*p)
                })
                .map(|(p, s)| (p.clone(), s.dir))
                .collect();
            removed.extend(missing);
        }
        // Finish every upload before deleting old names from a moved tree.
        for (path, is_dir) in removed.into_iter().rev() {
            if self.root.join(&path).try_exists()? {
                continue;
            }
            self.remove_remote(&path, is_dir)?;
            let mut idx = self.index.lock().unwrap();
            idx.known.remove(&path);
            idx.loaded.remove(&path);
        }
        Ok(())
    }
    fn report(&self, r: Result<()>) -> CResult<()> {
        r.map_err(|e| {
            *self.error.lock().unwrap() = Some(format!("{e:#}"));
            CloudError::NetworkUnavailable
        })
    }
}
const READ_AHEAD: usize = 128 * 1024;
const MAX_BLOCK: usize = 256 * 1024;
const PAGE: usize = 4096;
const SMB_WINDOW: usize = 512 * 1024;
const DAV_INITIAL: usize = 512 * 1024;
const DAV_STEP_1: usize = 2 * 1024 * 1024;
const DAV_MAX_WINDOW: usize = 4 * 1024 * 1024;
const DAV_BLOCK: usize = 512 * 1024;

#[derive(Clone, Copy)]
struct ReadPolicy {
    initial: usize,
    step_1: usize,
    max_ahead: usize,
    block: usize,
    stream_full_range: bool,
}
impl ReadPolicy {
    const SMB: Self = Self {
        initial: READ_AHEAD,
        step_1: SMB_WINDOW,
        max_ahead: SMB_WINDOW,
        block: SMB_WINDOW,
        stream_full_range: false,
    };
    const DAV: Self = Self {
        initial: DAV_INITIAL,
        step_1: DAV_STEP_1,
        max_ahead: DAV_MAX_WINDOW,
        block: DAV_BLOCK,
        stream_full_range: true,
    };
}

struct ReadAhead {
    policy: ReadPolicy,
    next: Option<(i64, u64)>,
    streak: u8,
    blocks: VecDeque<(i64, Range<u64>)>,
}
impl ReadAhead {
    fn new(policy: ReadPolicy) -> Self {
        Self {
            policy,
            next: None,
            streak: 0,
            blocks: VecDeque::new(),
        }
    }
    fn window(&mut self, id: i64, required: &Range<u64>, optional: Range<u64>, size: u64) -> u64 {
        // Windows can keep asking for individual pages at the old position
        // after a seek. Don't turn those probes into continuous prefetch.
        if required.end - required.start <= PAGE as u64 {
            return required.end.min(size);
        }
        let sequential = self.next.is_some_and(|(file, pos)| {
            file == id && required.start >= pos && required.start - pos <= READ_AHEAD as u64
        });
        if sequential {
            self.streak = self.streak.saturating_add(1);
        } else {
            self.streak = 0;
        }
        let ahead = match self.streak {
            0 => self.policy.initial,
            1 => self.policy.step_1,
            _ => self.policy.max_ahead,
        };
        let end = fetch_end(required.clone(), optional, size, ahead);
        self.next = Some((id, end));
        end
    }

    // Validation can start inside write_at. Record only complete transferred blocks
    // ready for transfer. Eviction falls back to Windows' exact request.
    fn track(&mut self, id: i64, block: Range<u64>) {
        if self.blocks.len() == 16 {
            self.blocks.pop_front();
        }
        self.blocks.push_back((id, block));
    }
    fn take_block(&mut self, id: i64, range: &Range<u64>) -> Option<Range<u64>> {
        let idx = self.blocks.iter().rposition(|(file, block)| {
            *file == id && block.start == range.start && block.end >= range.end
        })?;
        self.blocks.remove(idx).map(|(_, block)| block)
    }
}

fn cancelled(error: &windows::core::Error) -> bool {
    error.code() == windows::core::HRESULT::from_win32(ERROR_CLOUD_FILE_REQUEST_CANCELED)
}

// Do not hydrate a gap or read past the range Windows allows us to prefetch.
fn fetch_end(required: Range<u64>, optional: Range<u64>, size: u64, ahead: usize) -> u64 {
    let ahead = required.start.saturating_add(ahead as u64);
    let end = if optional.start <= required.end {
        required.end.max(optional.end.min(ahead))
    } else {
        required.end
    };
    end.min(size)
}
struct Provider(Arc<Shared>);
impl SyncFilter for Provider {
    fn validate_data(
        &self,
        r: Request,
        t: ticket::ValidateData,
        i: info::ValidateData,
    ) -> CResult<()> {
        let range = i.file_range();
        // Acknowledge the whole transferred block once instead of round-tripping
        // through the filter for every 4 KiB page of the same read.
        if let Some(reads) = &self.0.reads {
            let block = reads.lock().unwrap().take_block(r.file_id(), &range);
            if let Some(block) = block
                && block.end > range.end
            {
                match t.pass(block) {
                    Ok(()) => return Ok(()),
                    Err(e) if cancelled(&e) => return Ok(()),
                    Err(_) => {} // The platform may have invalidated the extra pages.
                }
            }
        }
        match t.pass(range) {
            Err(e) if cancelled(&e) => Ok(()),
            result => self.0.report(result.map_err(Into::into)),
        }
    }
    fn fetch_data(&self, r: Request, t: ticket::FetchData, info: info::FetchData) -> CResult<()> {
        self.0.report((|| {
            let path = self.0.relative(&r.path())?;
            let range = info.required_file_range();
            let mut pos = range.start;
            let id = r.file_id();
            let optional = info.optional_file_range();
            let (end, limit, stream_full_range) = match &self.0.reads {
                Some(reads) => {
                    let mut state = reads.lock().unwrap();
                    let end = state.window(id, &range, optional, r.file_size());
                    (end, state.policy.block, state.policy.stream_full_range)
                }
                None => (
                    fetch_end(range, optional, r.file_size(), READ_AHEAD),
                    MAX_BLOCK,
                    false,
                ),
            };
            if pos >= end {
                return Ok(());
            }
            let mut stream = self.0.reader_at(id, &path, pos);
            let len = (end - pos).min(limit as u64) as usize;
            // Reuse the aligned transfer buffer without holding a lock during I/O.
            let mut storage = std::mem::take(&mut *self.0.spare.lock().unwrap());
            if storage.len() < len + PAGE {
                storage.resize(len + PAGE, 0);
            }
            let aligned = storage.as_ptr().align_offset(PAGE);
            let buf = &mut storage[aligned..aligned + len];
            while pos < end {
                let n = (end - pos).min(buf.len() as u64) as usize;
                let mut filled = 0;
                while filled < n {
                    let at = pos + filled as u64;
                    let reused = stream.is_some();
                    let req_end = if stream_full_range {
                        end
                    } else {
                        pos + n as u64
                    };
                    let mut source = match stream.take() {
                        Some(s) => s,
                        None => self.0.remote.reader(&path, at, req_end)?,
                    };
                    ensure!(source.end() > at, lang::changed());
                    let count = (source.end() - at).min((n - filled) as u64) as usize;
                    if let Err(e) = source.read_exact(&mut buf[filled..filled + count]) {
                        // A server may have closed a paused connection. Retry from
                        // the original offset once, overwriting any partial bytes.
                        if reused && self.0.remote.random_access() {
                            continue;
                        }
                        return Err(e.into());
                    }
                    filled += count;
                    if at + (count as u64) < source.end() {
                        stream = Some(source);
                    }
                }
                let block = pos..pos + n as u64;
                let batch = self.0.reads.as_ref().filter(|_| n > PAGE);
                if let Some(reads) = batch {
                    reads.lock().unwrap().track(id, block.clone());
                }
                if let Err(e) = t.write_at(&buf[..n], pos) {
                    if let Some(reads) = batch {
                        reads.lock().unwrap().take_block(id, &block);
                    }
                    // A player may cancel pending reads on seek. Never fail its newer request.
                    if cancelled(&e) {
                        return Ok(());
                    }
                    return Err(e.into());
                }
                pos += n as u64;
            }
            *self.0.spare.lock().unwrap() = storage;
            if let Some(stream) = stream
                && (pos < r.file_size() || stream.random_access())
            {
                self.0.save_reader(Cursor {
                    id,
                    path,
                    next: pos,
                    stream,
                    last_use: Instant::now(),
                });
            }
            Ok(())
        })())
    }
    fn fetch_placeholders(
        &self,
        r: Request,
        t: ticket::FetchPlaceholders,
        _: info::FetchPlaceholders,
    ) -> CResult<()> {
        self.0.report((|| {
            let path = self.0.relative(&r.path())?;
            let entries = self.0.remote.list(&path)?;
            self.0.populate(&path, entries, Some(t))
        })())
    }
    fn rename(&self, r: Request, t: ticket::Rename, i: info::Rename) -> CResult<()> {
        if self.0.readonly || !i.target_in_scope() {
            return Err(CloudError::AccessDenied);
        }
        self.0.report((|| {
            let old = self.0.relative(&r.path())?;
            let new = self.0.relative(&i.target_path())?;
            self.0.rename(&old, &new)?;
            Ok(t.pass()?)
        })())
    }
    fn delete(&self, r: Request, t: ticket::Delete, _: info::Delete) -> CResult<()> {
        if self.0.readonly {
            return Err(CloudError::AccessDenied);
        }
        self.0.report((|| {
            self.0.delete(&self.0.relative(&r.path())?)?;
            Ok(t.pass()?)
        })())
    }
    fn state_changed(&self, _: StateWatchEvent) {
        self.0.dirty.store(true, Ordering::Release);
    }
}
pub struct Mount {
    drive: Option<Drive>,
    shared: Arc<Shared>,
    connection: Option<Connection<Provider>>,
    registration: Option<Registration>,
    worker: Option<(mpsc::Sender<()>, thread::JoinHandle<()>)>,
}
impl Mount {
    pub fn start_with_hosts(
        p: &Profile,
        cache: PathBuf,
        known_hosts: Option<&Path>,
    ) -> Result<Self> {
        let remote = remote::connect_with_hosts(p, known_hosts)?;
        let entries = remote.list("")?;
        fs::create_dir_all(&cache)?;
        let temp = tempfile::Builder::new()
            .prefix(&format!("{}-", p.id))
            .tempdir_in(cache)?;
        let root = temp.path().to_owned();
        let registration = Registration::register(&root, remote.random_access())?;
        let shared = Arc::new(Shared {
            root,
            reader_limit: if matches!(
                p.kind,
                crate::model::Kind::Dav | crate::model::Kind::OpenList | crate::model::Kind::Dlna
            ) || (p.kind == crate::model::Kind::Ftp && remote.random_access())
            {
                2
            } else {
                1
            },
            remote,
            idle: Mutex::default(),
            reads: match p.kind {
                crate::model::Kind::Smb => Some(Mutex::new(ReadAhead::new(ReadPolicy::SMB))),
                crate::model::Kind::Dav
                | crate::model::Kind::OpenList
                | crate::model::Kind::Dlna => Some(Mutex::new(ReadAhead::new(ReadPolicy::DAV))),
                _ => None,
            },
            spare: Mutex::default(),
            readonly: p.readonly,
            index: Mutex::default(),
            writes: Mutex::new(()),
            dirty: AtomicBool::new(false),
            error: Mutex::new(None),
        });
        let connection = Session::new().connect(&shared.root, Provider(shared.clone()))?;
        shared.populate("", entries, None)?;
        let server_root = p.kind == crate::model::Kind::Smb && p.path.trim_matches('/').is_empty();
        if p.readonly || server_root {
            let acl =
                PathBuf::from(std::env::var_os("SystemRoot").context(lang::system_missing())?)
                    .join("System32/icacls.exe");
            let status = std::process::Command::new(acl)
                .creation_flags(0x08000000)
                .arg(&shared.root)
                .args([
                    "/deny",
                    if p.readonly {
                        "*S-1-1-0:(CI)(WD,AD)"
                    } else {
                        "*S-1-1-0:(WD,AD)"
                    },
                ])
                .output()?;
            ensure!(status.status.success(), lang::acl_error());
        }
        ensure!(!crate::model::drive_used(&p.drive), lang::drive_taken());
        let drive = Drive::new(&p.drive, &shared.root)?;
        let _ = temp.keep();
        let (tx, rx) = mpsc::channel();
        let state = shared.clone();
        let worker = thread::spawn(move || {
            while let Err(mpsc::RecvTimeoutError::Timeout) = rx.recv_timeout(Duration::from_secs(2))
            {
                state.expire_reader();
                if state.dirty.swap(false, Ordering::AcqRel)
                    && let Err(e) = state.sync(None)
                {
                    *state.error.lock().unwrap() = Some(lang::sync_error(e));
                    state.dirty.store(true, Ordering::Release);
                }
            }
        });
        Ok(Self {
            drive: Some(drive),
            shared,
            connection: Some(connection),
            registration: Some(registration),
            worker: Some((tx, worker)),
        })
    }
    pub fn take_error(&self) -> Option<String> {
        self.shared.error.lock().unwrap().take()
    }
    pub fn exited(&self) -> Result<bool> {
        Ok(self.drive.as_ref().is_none_or(|d| !d.active()))
    }
    fn disconnect(&mut self) {
        self.drive.take();
        if let Some((tx, handle)) = self.worker.take() {
            let _ = tx.send(());
            let _ = handle.join();
        }
        self.connection.take();
        self.shared.close_reader();
        self.registration.take();
    }
    pub fn stop(&mut self) -> Result<()> {
        if self.drive.is_none() {
            return Ok(());
        }
        let mut held = Vec::new();
        self.shared
            .sync(Some(&mut held))
            .context(lang::unsynced())?;
        self.drive.as_ref().unwrap().remove()?;
        drop(held);
        self.disconnect();
        fs::remove_dir_all(&self.shared.root).ok();
        Ok(())
    }
}
impl Drop for Mount {
    fn drop(&mut self) {
        self.disconnect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smb_prefetch_follows_the_player_and_stays_within_windows_ranges() {
        let mut reads = ReadAhead::new(ReadPolicy::SMB);
        let size = 20_000_000_000;
        let window = |reads: &mut ReadAhead, id, start, len| {
            reads.window(id, &(start..start + len), start + len..size, size)
        };
        let first = window(&mut reads, 1, 0, 65536);
        assert_eq!(first, READ_AHEAD as u64);
        let next = window(&mut reads, 1, first, 65536);
        assert_eq!(next - first, SMB_WINDOW as u64);
        let seek = 12 * 1024 * 1024 * 1024;
        let new_pos = window(&mut reads, 1, seek, 65536);
        assert_eq!(new_pos - seek, READ_AHEAD as u64);
        // A single-page request at the old position cannot restart the old stream.
        assert_eq!(window(&mut reads, 1, next, 4096), next + 4096);
        let end = window(&mut reads, 1, new_pos, 65536);
        assert_eq!(end - new_pos, SMB_WINDOW as u64);
        assert_eq!(window(&mut reads, 2, end, 65536) - end, READ_AHEAD as u64);
        assert_eq!(reads.window(1, &(0..8192), 16384..size, size), 8192);
        assert_eq!(reads.window(1, &(0..8192), 8192..12288, size), 12288);
        assert_eq!(reads.window(1, &(0..8192), 8192..16384, 12123), 12123);
    }

    #[test]
    fn dav_prefetch_ramps_up_for_sequential_reads_and_resets_on_seek() {
        let mut reads = ReadAhead::new(ReadPolicy::DAV);
        let size = 20_000_000_000;
        let window = |reads: &mut ReadAhead, id, start, len| {
            reads.window(id, &(start..start + len), start + len..size, size)
        };
        let r1 = window(&mut reads, 1, 0, 65536);
        assert_eq!(r1, DAV_INITIAL as u64);
        let r2 = window(&mut reads, 1, r1, 65536);
        assert_eq!(r2 - r1, DAV_STEP_1 as u64);
        let r3 = window(&mut reads, 1, r2, 65536);
        assert_eq!(r3 - r2, DAV_MAX_WINDOW as u64);
        let seek = 8 * 1024 * 1024 * 1024;
        let r4 = window(&mut reads, 1, seek, 65536);
        assert_eq!(r4 - seek, DAV_INITIAL as u64);
        assert_eq!(window(&mut reads, 1, r3, 4096), r3 + 4096);
        assert_eq!(window(&mut reads, 2, r4, 65536) - r4, DAV_INITIAL as u64);
    }

    #[test]
    fn smb_validation_is_scoped_to_one_file_and_one_completed_block() {
        let mut reads = ReadAhead::new(ReadPolicy::SMB);
        reads.track(1, 0..131072);
        assert_eq!(reads.take_block(2, &(0..4096)), None);
        assert_eq!(reads.take_block(1, &(0..262144)), None);
        assert_eq!(reads.take_block(1, &(0..4096)), Some(0..131072));
        assert_eq!(reads.take_block(1, &(0..4096)), None);
    }
}
