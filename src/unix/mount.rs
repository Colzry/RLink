//! Linux FUSE and macFUSE adapter. One serialized namespace per connection.
#[path = "state.rs"]
mod state;
use crate::{
    i18n as lang,
    model::{self, Profile},
    remote,
};
use anyhow::{Context, Result, ensure};
use fuser::*;
use state::{ROOT, State, TTL};
use std::{
    ffi::OsStr,
    fs,
    os::unix::fs::DirBuilderExt,
    path::PathBuf,
    sync::{Arc, Condvar, Mutex, MutexGuard},
    time::{Duration, SystemTime},
};

struct Shared {
    state: Mutex<State>,
    released: Condvar,
}

pub struct Mount {
    worker: Option<BackgroundSession>,
    shared: Arc<Shared>,
    created: Option<PathBuf>,
}
impl Mount {
    pub fn start_with_hosts(
        p: &Profile,
        cache: PathBuf,
        known_hosts: Option<&std::path::Path>,
    ) -> Result<Self> {
        let path = PathBuf::from(&p.drive);
        let remote = remote::connect_with_hosts(p, known_hosts)?;
        let cache = cache.join(p.id.to_string());
        fs::DirBuilder::new()
            .mode(0o700)
            .recursive(true)
            .create(&cache)?;
        let mut fs = State::new(remote, cache.clone(), p.readonly);
        if fs.refresh(ROOT).is_err() {
            anyhow::bail!("{}", fs.error.unwrap_or_else(|| lang::read_remote().into()))
        }
        let shared = Arc::new(Shared {
            state: Mutex::new(fs),
            released: Condvar::new(),
        });
        let mut config = Config::default();
        config.mount_options = vec![
            MountOption::FSName("RLink".into()),
            MountOption::NoSuid,
            MountOption::NoDev,
            MountOption::NoExec,
            MountOption::DefaultPermissions,
        ];
        if p.readonly {
            config.mount_options.push(MountOption::RO);
        }
        #[cfg(target_os = "macos")]
        config
            .mount_options
            .push(MountOption::CUSTOM("volname=RLink".into()));
        let mut mount = Self {
            worker: None,
            shared,
            created: None,
        };
        if !path.try_exists()? {
            fs::DirBuilder::new()
                .mode(0o700)
                .recursive(true)
                .create(path.parent().context(lang::drive_required())?)?;
            fs::DirBuilder::new().mode(0o700).create(&path)?;
            mount.created = Some(path.clone());
        }
        let target = path.canonicalize()?;
        let staging = cache.canonicalize()?;
        ensure!(
            !model::drive_used(&p.drive)
                && !staging.starts_with(&target)
                && !target.starts_with(&staging),
            lang::drive_taken()
        );
        mount.worker = Some(
            spawn_mount2(Adapter(mount.shared.clone()), &path, &config)
                .context(lang::fuse_error())?,
        );
        Ok(mount)
    }
    pub fn take_error(&self) -> Option<String> {
        self.shared.state.try_lock().ok()?.error.take()
    }
    pub fn exited(&mut self) -> Result<bool> {
        Ok(self.worker.as_ref().is_none_or(|w| w.guard.is_finished()))
    }
    pub fn stop(&mut self) -> Result<()> {
        {
            // A kernel RELEASE can arrive shortly after close() has returned.
            let poison = || anyhow::anyhow!(lang::unmount_error());
            let guard = self.shared.state.lock().map_err(|_| poison())?;
            let (mut state, _) = self
                .shared
                .released
                .wait_timeout_while(guard, Duration::from_millis(250), |s| s.has_open_files())
                .map_err(|_| poison())?;
            state.drain()?;
        }
        if let Some(worker) = self.worker.take() {
            worker.umount_and_join()?
        }
        Ok(())
    }
}
impl Drop for Mount {
    fn drop(&mut self) {
        drop(self.worker.take());
        if let Some(path) = self.created.take() {
            let _ = fs::remove_dir(path);
        }
    }
}

struct Adapter(Arc<Shared>);
impl Adapter {
    fn fs(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().expect("mount worker failed")
    }
}
fn complete(reply: ReplyEmpty, result: Result<(), Errno>) {
    match result {
        Ok(()) => reply.ok(),
        Err(e) => reply.error(e),
    }
}
impl Filesystem for Adapter {
    fn statfs(&self, _: &Request, _: INodeNo, reply: ReplyStatfs) {
        // Writes are staged locally. These protocols have no common quota API.
        match rustix::fs::statvfs(&self.fs().cache) {
            Ok(v) => reply.statfs(
                v.f_blocks,
                v.f_bfree,
                v.f_bavail,
                v.f_files,
                v.f_ffree,
                v.f_bsize as u32,
                255,
                v.f_frsize as u32,
            ),
            Err(_) => reply.error(Errno::EIO),
        }
    }
    fn lookup(&self, _: &Request, parent: INodeNo, name: &OsStr, reply: ReplyEntry) {
        match self.fs().lookup(parent, name) {
            Ok(a) => reply.entry(&TTL, &a, Generation(0)),
            Err(e) => reply.error(e),
        }
    }
    fn getattr(&self, _: &Request, id: INodeNo, _: Option<FileHandle>, reply: ReplyAttr) {
        match self.fs().attr(id) {
            Ok(a) => reply.attr(&TTL, &a),
            Err(e) => reply.error(e),
        }
    }
    fn readdir(
        &self,
        _: &Request,
        id: INodeNo,
        _: FileHandle,
        off: u64,
        mut reply: ReplyDirectory,
    ) {
        match self.fs().list(id, off, &mut reply) {
            Ok(()) => reply.ok(),
            Err(e) => reply.error(e),
        }
    }
    fn open(&self, _: &Request, id: INodeNo, flags: OpenFlags, reply: ReplyOpen) {
        match self.fs().open(id, flags.0) {
            Ok(()) => reply.opened(FileHandle(id.0), FopenFlags::empty()),
            Err(e) => reply.error(e),
        }
    }
    fn read(
        &self,
        _: &Request,
        id: INodeNo,
        _: FileHandle,
        off: u64,
        size: u32,
        _: OpenFlags,
        _: Option<LockOwner>,
        reply: ReplyData,
    ) {
        match self.fs().read(id, off, size) {
            Ok(data) => reply.data(&data),
            Err(e) => reply.error(e),
        }
    }
    fn write(
        &self,
        _: &Request,
        id: INodeNo,
        _: FileHandle,
        off: u64,
        data: &[u8],
        _: WriteFlags,
        _: OpenFlags,
        _: Option<LockOwner>,
        reply: ReplyWrite,
    ) {
        match self.fs().modify(id, off, Some(data)) {
            Ok(_) => reply.written(data.len() as u32),
            Err(e) => reply.error(e),
        }
    }
    fn setattr(
        &self,
        _: &Request,
        id: INodeNo,
        _: Option<u32>,
        _: Option<u32>,
        _: Option<u32>,
        size: Option<u64>,
        _: Option<TimeOrNow>,
        _: Option<TimeOrNow>,
        _: Option<SystemTime>,
        _: Option<FileHandle>,
        _: Option<SystemTime>,
        _: Option<SystemTime>,
        _: Option<SystemTime>,
        _: Option<BsdFileFlags>,
        reply: ReplyAttr,
    ) {
        let mut fs = self.fs();
        let result = match size {
            Some(n) => fs.modify(id, n, None),
            None => fs.attr(id),
        };
        match result {
            Ok(a) => reply.attr(&TTL, &a),
            Err(e) => reply.error(e),
        }
    }
    fn flush(&self, _: &Request, id: INodeNo, _: FileHandle, _: LockOwner, reply: ReplyEmpty) {
        complete(reply, self.fs().flush(id, false))
    }
    fn fsync(&self, _: &Request, id: INodeNo, _: FileHandle, _: bool, reply: ReplyEmpty) {
        complete(reply, self.fs().flush(id, false))
    }
    fn release(
        &self,
        _: &Request,
        id: INodeNo,
        _: FileHandle,
        _: OpenFlags,
        _: Option<LockOwner>,
        _: bool,
        reply: ReplyEmpty,
    ) {
        let result = self.fs().flush(id, true);
        self.0.released.notify_all();
        complete(reply, result)
    }
    fn mkdir(&self, _: &Request, p: INodeNo, name: &OsStr, _: u32, _: u32, reply: ReplyEntry) {
        match self.fs().create(p, name, true) {
            Ok(a) => reply.entry(&TTL, &a, Generation(0)),
            Err(e) => reply.error(e),
        }
    }
    fn create(
        &self,
        _: &Request,
        p: INodeNo,
        name: &OsStr,
        _: u32,
        _: u32,
        _: i32,
        reply: ReplyCreate,
    ) {
        match self.fs().create(p, name, false) {
            Ok(a) => reply.created(
                &TTL,
                &a,
                Generation(0),
                FileHandle(a.ino.0),
                FopenFlags::empty(),
            ),
            Err(e) => reply.error(e),
        }
    }
    fn unlink(&self, _: &Request, p: INodeNo, name: &OsStr, reply: ReplyEmpty) {
        complete(reply, self.fs().delete(p, name, false))
    }
    fn rmdir(&self, _: &Request, p: INodeNo, name: &OsStr, reply: ReplyEmpty) {
        complete(reply, self.fs().delete(p, name, true))
    }
    fn rename(
        &self,
        _: &Request,
        p: INodeNo,
        name: &OsStr,
        dest: INodeNo,
        new: &OsStr,
        flags: RenameFlags,
        reply: ReplyEmpty,
    ) {
        if flags.bits() & !1 != 0 {
            return reply.error(Errno::EINVAL);
        }
        complete(reply, self.fs().rename(p, name, dest, new))
    }
}
