use super::*;
use crate::i18n as lang;
use anyhow::{Context, anyhow};
use russh::{
    MethodKind,
    client::{AuthResult, Config, DisconnectReason, Handle, Handler, KeyboardInteractiveAuthResponse},
    keys::{HashAlg, PrivateKeyWithHashAlg, PublicKey, PublicKeyOrCertificate, decode_secret_key},
};
use russh_sftp::{
    client::{
        Config as SftpConfig, RawSftpSession,
        error::Error as SftpError,
        rawsession::{Limits, PendingWrite},
    },
    extensions,
    protocol::{FileAttributes, OpenFlags, SftpHandle, StatusCode},
};
use std::{
    collections::{BTreeMap, VecDeque},
    fs,
    io::{self, ErrorKind, Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    time::Duration,
};
use tokio::{runtime::Runtime, task::JoinSet};

const MAX_PACKET_LEN: u32 = 262_144;
const READ_OVERHEAD: u64 = 13;
const WRITE_OVERHEAD: u64 = 25;
const DEFAULT_READ_CHUNK: u32 = 64 * 1024;
const MAX_READ_CHUNK: u64 = 128 * 1024;
const DEFAULT_WRITE_CHUNK: u64 = 32 * 1024;
const MIN_SHORT_READ_CHUNK: u32 = 1024;
const MAX_READ: usize = 512 * 1024;
const READ_PIPELINE: usize = 8;
const WRITE_PIPELINE: usize = 16;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(12);
const REQUEST_TIMEOUT_SECS: u64 = 30;

static HOSTS_LOCK: Mutex<()> = Mutex::new(());

fn host_id(host: &str, port: u16) -> String {
    format!("{}:{port}", host.to_ascii_lowercase())
}

fn load_hosts(path: &Path) -> Result<BTreeMap<String, String>> {
    match fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text).context(lang::sftp_host_store()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(e) => Err(e).context(lang::sftp_host_store()),
    }
}

fn save_hosts(path: &Path, map: &BTreeMap<String, String>) -> Result<()> {
    let parent = path.parent().context(lang::sftp_host_store())?;
    fs::create_dir_all(parent).context(lang::sftp_host_store())?;
    let data = serde_json::to_vec_pretty(map).context(lang::sftp_host_store())?;
    let mut file = tempfile::NamedTempFile::new_in(parent).context(lang::sftp_host_store())?;
    file.write_all(&data).context(lang::sftp_host_store())?;
    file.as_file().sync_all().context(lang::sftp_host_store())?;
    file.persist(path)
        .map_err(|e| e.error)
        .context(lang::sftp_host_store())?;
    Ok(())
}

pub(crate) fn verify_or_pin(
    path: &Path,
    host: &str,
    port: u16,
    presented: &PublicKeyOrCertificate,
) -> Result<()> {
    let key = PublicKey::new(presented.public_key().key_data().clone(), "");
    let encoded = key.to_openssh().context(lang::sftp_host_store())?;
    let actual_fp = key.fingerprint(HashAlg::Sha256).to_string();
    let _guard = HOSTS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut map = load_hosts(path)?;
    let id = host_id(host, port);
    if let Some(saved) = map.get(&id) {
        let saved_key = PublicKey::from_openssh(saved).context(lang::sftp_host_store())?;
        if saved_key.key_data() == key.key_data() {
            return Ok(());
        }
        let expected_fp = saved_key.fingerprint(HashAlg::Sha256).to_string();
        anyhow::bail!(lang::sftp_host_key_changed(expected_fp, actual_fp));
    }
    map.insert(id, encoded);
    save_hosts(path, &map)
}

pub(crate) fn host_fingerprint(path: &Path, host: &str, port: u16) -> Option<String> {
    let _guard = HOSTS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let map = load_hosts(path).ok()?;
    let encoded = map.get(&host_id(host, port))?;
    let key = PublicKey::from_openssh(encoded).ok()?;
    Some(key.fingerprint(HashAlg::Sha256).to_string())
}

pub(crate) fn clear_host(path: &Path, host: &str, port: u16) -> Result<()> {
    let _guard = HOSTS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut map = load_hosts(path)?;
    if map.remove(&host_id(host, port)).is_some() {
        save_hosts(path, &map)?;
    }
    Ok(())
}

fn normalize_base(path: &str) -> String {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return ".".into();
    }
    let abs = trimmed.starts_with('/');
    let parts: Vec<&str> = trimmed.split('/').filter(|s| !s.is_empty()).collect();
    if parts.is_empty() {
        if abs { "/".into() } else { ".".into() }
    } else if abs {
        format!("/{}", parts.join("/"))
    } else {
        parts.join("/")
    }
}

fn join_remote(base: &str, rel: &str) -> String {
    if rel.is_empty() {
        base.to_owned()
    } else if base == "." {
        rel.to_owned()
    } else if base == "/" {
        format!("/{rel}")
    } else {
        format!("{base}/{rel}")
    }
}

fn is_disconnect(err: &SftpError) -> bool {
    matches!(
        err,
        SftpError::IO(_) | SftpError::Timeout | SftpError::UnexpectedBehavior(_)
    )
}

struct ClientHandler {
    host: String,
    port: u16,
    known_hosts: PathBuf,
    host_error: Arc<Mutex<Option<anyhow::Error>>>,
    closed: Arc<AtomicBool>,
}

impl Handler for ClientHandler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        server_public_key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        match verify_or_pin(&self.known_hosts, &self.host, self.port, server_public_key) {
            Ok(()) => Ok(true),
            Err(e) => {
                *self.host_error.lock().unwrap_or_else(|p| p.into_inner()) = Some(e);
                Ok(false)
            }
        }
    }

    async fn disconnected(
        &mut self,
        _reason: DisconnectReason<Self::Error>,
    ) -> Result<(), Self::Error> {
        self.closed.store(true, Ordering::Release);
        Ok(())
    }
}

struct Connection {
    ssh: Handle<ClientHandler>,
    raw: Arc<RawSftpSession>,
    limits: Limits,
    max_packet_len: u32,
    read_chunk: AtomicU32,
    closed: Arc<AtomicBool>,
}

impl Connection {
    fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Acquire) || self.ssh.is_closed()
    }

    fn max_read_len(&self) -> u32 {
        let packet_cap = (self.max_packet_len as u64).saturating_sub(READ_OVERHEAD);
        self.limits
            .read_len
            .unwrap_or(packet_cap)
            .min(packet_cap)
            .clamp(1, MAX_READ_CHUNK) as u32
    }

    fn chunk_len(&self) -> u32 {
        self.read_chunk
            .load(Ordering::Acquire)
            .clamp(1, self.max_read_len())
    }

    fn note_short_read(&self, len: u32) {
        if len >= MIN_SHORT_READ_CHUNK {
            self.read_chunk.fetch_min(len, Ordering::AcqRel);
        }
    }

    fn write_chunk(&self, handle_len: usize) -> usize {
        let overhead = WRITE_OVERHEAD.saturating_add(handle_len as u64);
        let packet_cap = (self.max_packet_len as u64).saturating_sub(overhead);
        self.limits
            .write_len
            .unwrap_or(DEFAULT_WRITE_CHUNK)
            .min(packet_cap)
            .max(1) as usize
    }
}

struct OpenFile {
    conn: Arc<Connection>,
    handle: SftpHandle,
    rt: Arc<Runtime>,
}

impl Drop for OpenFile {
    fn drop(&mut self) {
        let handle = std::mem::take(&mut self.handle);
        if handle.as_bytes().is_empty() {
            return;
        }
        let raw = self.conn.raw.clone();
        drop(self.rt.spawn(async move {
            let _ = raw.close(handle).await;
        }));
    }
}

pub(crate) struct SftpReader {
    file: Arc<OpenFile>,
    offset: u64,
}

impl SftpReader {
    pub(super) fn at(&self, offset: u64) -> Self {
        Self {
            file: self.file.clone(),
            offset,
        }
    }
}

impl Read for SftpReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let len = buf.len().min(MAX_READ);
        if len == 0 {
            return Ok(0);
        }
        let chunk = self.file.conn.chunk_len() as usize;
        let offset = self.offset;
        let conn = &self.file.conn;
        let raw = &conn.raw;
        let handle = &self.file.handle;

        let filled = self.file.rt.block_on(async {
            if len <= chunk {
                return match raw.read(handle.clone(), offset, len as u32).await {
                    Ok(data) => {
                        let n = data.data.len().min(len);
                        buf[..n].copy_from_slice(&data.data[..n]);
                        Ok(n)
                    }
                    Err(SftpError::Status(s)) if s.status_code == StatusCode::Eof => Ok(0),
                    Err(e) => {
                        if is_disconnect(&e) {
                            conn.closed.store(true, Ordering::Release);
                        }
                        Err(io::Error::from(e))
                    }
                };
            }

            let ranges: Vec<(u64, usize)> = (0..len)
                .step_by(chunk)
                .take(READ_PIPELINE)
                .map(|start| (offset + start as u64, (len - start).min(chunk)))
                .collect();
            let count = ranges.len();
            let mut set = JoinSet::new();
            for (idx, &(at, want)) in ranges.iter().enumerate() {
                let raw = raw.clone();
                let handle = handle.clone();
                set.spawn(async move { (idx, raw.read(handle, at, want as u32).await) });
            }
            let mut results: Vec<Option<Result<Vec<u8>, SftpError>>> = vec![None; count];
            while let Some(joined) = set.join_next().await {
                let (idx, res) = joined.map_err(io::Error::other)?;
                results[idx] = Some(res.map(|d| d.data));
            }

            let mut filled = 0usize;
            for (idx, slot) in results.iter().enumerate() {
                let want = ranges[idx].1;
                let Some(res) = slot else {
                    break;
                };
                match res {
                    Ok(data) => {
                        if data.is_empty() {
                            break;
                        }
                        let n = data.len().min(want);
                        buf[filled..filled + n].copy_from_slice(&data[..n]);
                        filled += n;
                        if n < want {
                            let has_more = results
                                .get(idx + 1)
                                .and_then(Option::as_ref)
                                .is_some_and(|r| r.as_ref().is_ok_and(|d| !d.is_empty()));
                            if has_more {
                                conn.note_short_read(n as u32);
                            }
                            break;
                        }
                    }
                    Err(SftpError::Status(s)) if s.status_code == StatusCode::Eof => break,
                    Err(e) => {
                        if filled > 0 {
                            break;
                        }
                        if is_disconnect(e) {
                            conn.closed.store(true, Ordering::Release);
                        }
                        return Err(io::Error::from(e.clone()));
                    }
                }
            }
            Ok(filled)
        })?;

        self.offset += filled as u64;
        Ok(filled)
    }
}

pub struct Sftp {
    profile: Profile,
    base: String,
    known_hosts: PathBuf,
    rt: Arc<Runtime>,
    conn: Mutex<Option<Arc<Connection>>>,
}

impl Sftp {
    pub fn new(profile: Profile, known_hosts: PathBuf) -> Result<Self> {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("sftp-io")
            .enable_all()
            .build()?;
        let base = normalize_base(&profile.path);
        Ok(Self {
            profile,
            base,
            known_hosts,
            rt: Arc::new(rt),
            conn: Mutex::new(None),
        })
    }

    fn path(&self, rel: &str) -> String {
        join_remote(&self.base, rel)
    }

    fn drop_conn(&self, target: &Arc<Connection>) {
        let mut slot = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        if slot.as_ref().is_some_and(|cur| Arc::ptr_eq(cur, target)) {
            slot.take();
        }
    }

    fn connection(&self) -> Result<Arc<Connection>> {
        {
            let slot = self.conn.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(conn) = slot.as_ref()
                && !conn.is_closed()
            {
                return Ok(conn.clone());
            }
        }
        let fresh = self.rt.block_on(self.connect())?;
        let mut slot = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        *slot = Some(fresh.clone());
        Ok(fresh)
    }

    async fn connect(&self) -> Result<Arc<Connection>> {
        let p = &self.profile;
        let private_key = if !p.key_path.is_empty() {
            let text = fs::read_to_string(&p.key_path).context(lang::sftp_key_read())?;
            let pass = (!p.password.is_empty()).then_some(p.password.as_str());
            Some(decode_secret_key(&text, pass).map_err(|e| match e {
                russh::keys::Error::KeyIsEncrypted => anyhow!(lang::sftp_key_encrypted()),
                _ => anyhow!(lang::sftp_key_invalid()),
            })?)
        } else {
            None
        };

        let config = Arc::new(Config {
            window_size: 4 * 1024 * 1024,
            maximum_packet_size: 32_768,
            keepalive_interval: Some(Duration::from_secs(30)),
            keepalive_max: 3,
            nodelay: true,
            ..Default::default()
        });
        let host_error = Arc::new(Mutex::new(None));
        let closed = Arc::new(AtomicBool::new(false));
        let handler = ClientHandler {
            host: p.host.clone(),
            port: p.port,
            known_hosts: self.known_hosts.clone(),
            host_error: host_error.clone(),
            closed: closed.clone(),
        };

        let addr = (p.host.as_str(), p.port);
        let mut ssh = tokio::time::timeout(CONNECT_TIMEOUT, async {
            let stream = tokio::net::TcpStream::connect(addr)
                .await
                .context(lang::sftp_connect())?;
            let _ = stream.set_nodelay(true);
            russh::client::connect_stream(config, stream, handler)
                .await
                .map_err(|e| match e {
                    russh::Error::UnknownKey => host_error
                        .lock()
                        .unwrap_or_else(|p| p.into_inner())
                        .take()
                        .unwrap_or_else(|| anyhow!(lang::sftp_host_key_rejected())),
                    other => anyhow!(other).context(lang::sftp_connect()),
                })
        })
        .await
        .context(lang::sftp_connect())??;

        let authed = if let Some(key) = private_key {
            let hash_alg = if key.algorithm().is_rsa() {
                ssh.best_supported_rsa_hash()
                    .await
                    .ok()
                    .flatten()
                    .unwrap_or(Some(HashAlg::Sha256))
            } else {
                None
            };
            let key = PrivateKeyWithHashAlg::new(Arc::new(key), hash_alg);
            matches!(
                ssh.authenticate_publickey(&p.user, key).await?,
                AuthResult::Success
            )
        } else {
            match ssh.authenticate_password(&p.user, &p.password).await? {
                AuthResult::Success => true,
                AuthResult::Failure {
                    remaining_methods, ..
                } if remaining_methods.contains(&MethodKind::KeyboardInteractive) => {
                    match ssh
                        .authenticate_keyboard_interactive_start(&p.user, None)
                        .await?
                    {
                        KeyboardInteractiveAuthResponse::Success => true,
                        KeyboardInteractiveAuthResponse::InfoRequest { prompts, .. }
                            if prompts.len() == 1 && !prompts[0].echo =>
                        {
                            matches!(
                                ssh.authenticate_keyboard_interactive_respond(vec![
                                    p.password.clone()
                                ])
                                .await?,
                                KeyboardInteractiveAuthResponse::Success
                            )
                        }
                        _ => false,
                    }
                }
                AuthResult::Failure { .. } => false,
            }
        };
        ensure!(authed, lang::sftp_auth_failed());

        let channel = ssh.channel_open_session().await?;
        channel.request_subsystem(true, "sftp").await?;
        let sftp_cfg = SftpConfig {
            max_packet_len: MAX_PACKET_LEN,
            request_timeout_secs: REQUEST_TIMEOUT_SECS,
            ..Default::default()
        };
        let mut raw = RawSftpSession::new_with_config(channel.into_stream(), sftp_cfg);
        let version = raw.init().await?;
        let limits = if version
            .extensions
            .get(extensions::LIMITS)
            .is_some_and(|v| v == "1")
        {
            match raw.limits().await {
                Ok(ext) => {
                    let limits = Limits::from(ext);
                    raw.set_limits(limits);
                    limits
                }
                Err(_) => Limits::default(),
            }
        } else {
            Limits::default()
        };
        let packet_cap = (MAX_PACKET_LEN as u64).saturating_sub(READ_OVERHEAD);
        let initial_chunk = limits
            .read_len
            .unwrap_or(DEFAULT_READ_CHUNK as u64)
            .min(packet_cap)
            .clamp(1, MAX_READ_CHUNK) as u32;
        Ok(Arc::new(Connection {
            ssh,
            raw: Arc::new(raw),
            limits,
            max_packet_len: MAX_PACKET_LEN,
            read_chunk: AtomicU32::new(initial_chunk),
            closed,
        }))
    }
}

impl Remote for Sftp {
    fn list(&self, path: &str) -> Result<Vec<Entry>> {
        let dir_path = self.path(path);
        for attempt in 0..2 {
            let conn = self.connection()?;
            let result = self.rt.block_on(async {
                let raw = &conn.raw;
                let handle = raw.opendir(dir_path.clone()).await?.handle;
                let mut entries = Vec::new();
                let res: Result<(), SftpError> = async {
                    loop {
                        match raw.readdir(handle.clone()).await {
                            Ok(name) => {
                                for item in name.files {
                                    if matches!(item.filename.as_str(), "." | "..") {
                                        continue;
                                    }
                                    let mut attrs = item.attrs;
                                    if attrs.permissions.is_none()
                                        || (!attrs.is_dir()
                                            && !attrs.is_symlink()
                                            && attrs.size.is_none())
                                    {
                                        let full = join_remote(&dir_path, &item.filename);
                                        if let Ok(stat) = raw.lstat(full).await {
                                            attrs = stat.attrs;
                                        }
                                    }
                                    if attrs.is_symlink() {
                                        continue;
                                    }
                                    let ft = attrs.file_type();
                                    if !ft.is_dir() && !ft.is_file() {
                                        continue;
                                    }
                                    entries.push(Entry {
                                        name: item.filename,
                                        dir: ft.is_dir(),
                                        size: if ft.is_dir() {
                                            0
                                        } else {
                                            attrs.size.unwrap_or(0)
                                        },
                                    });
                                }
                            }
                            Err(SftpError::Status(s)) if s.status_code == StatusCode::Eof => break,
                            Err(e) => return Err(e),
                        }
                    }
                    Ok(())
                }
                .await;
                let close_res = raw.close(handle).await;
                res?;
                close_res?;
                Ok::<_, SftpError>(entries)
            });
            match result {
                Ok(entries) => return Ok(entries),
                Err(e) if attempt == 0 && is_disconnect(&e) => self.drop_conn(&conn),
                Err(e) => return Err(e.into()),
            }
        }
        unreachable!()
    }

    fn reader(&self, path: &str, offset: u64, _: u64) -> Result<Stream> {
        let full = self.path(path);
        for attempt in 0..2 {
            let conn = self.connection()?;
            let result = self
                .rt
                .block_on(conn.raw.open(full.clone(), OpenFlags::READ, FileAttributes::empty()));
            match result {
                Ok(opened) => {
                    return Ok(Stream::Sftp(SftpReader {
                        file: Arc::new(OpenFile {
                            conn,
                            handle: opened.handle,
                            rt: self.rt.clone(),
                        }),
                        offset,
                    }));
                }
                Err(e) if attempt == 0 && is_disconnect(&e) => self.drop_conn(&conn),
                Err(e) => return Err(e.into()),
            }
        }
        unreachable!()
    }

    fn put(&self, path: &str, mut file: File) -> Result<()> {
        let full = self.path(path);
        let conn = self.connection()?;
        let result = self.rt.block_on(async {
            let raw = &conn.raw;
            let handle = raw
                .open(
                    full,
                    OpenFlags::CREATE | OpenFlags::TRUNCATE | OpenFlags::WRITE,
                    FileAttributes::empty(),
                )
                .await?
                .handle;
            let chunk = conn.write_chunk(handle.as_bytes().len());
            let write_res: Result<()> = async {
                let mut buf = vec![0u8; chunk];
                let mut pending: VecDeque<PendingWrite> = VecDeque::with_capacity(WRITE_PIPELINE);
                let mut offset = 0u64;
                loop {
                    let n = match file.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => n,
                        Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                        Err(e) => return Err(e.into()),
                    };
                    if pending.len() >= WRITE_PIPELINE {
                        pending.pop_front().unwrap().await?;
                    }
                    let ack = raw.write_nowait(&handle, offset, &buf[..n])?;
                    pending.push_back(ack);
                    offset += n as u64;
                }
                while let Some(ack) = pending.pop_front() {
                    ack.await?;
                }
                Ok(())
            }
            .await;
            let close_res = raw.close(handle).await;
            write_res?;
            close_res?;
            Ok::<_, anyhow::Error>(())
        });
        if result.is_err() && conn.is_closed() {
            self.drop_conn(&conn);
        }
        result
    }

    fn mkdir(&self, path: &str) -> Result<()> {
        let full = self.path(path);
        let conn = self.connection()?;
        let res = self
            .rt
            .block_on(conn.raw.mkdir(full, FileAttributes::empty()));
        if let Err(e) = &res
            && is_disconnect(e)
        {
            self.drop_conn(&conn);
        }
        res?;
        Ok(())
    }

    fn delete(&self, path: &str, dir: bool) -> Result<()> {
        let full = self.path(path);
        let conn = self.connection()?;
        let res = self.rt.block_on(async {
            if dir {
                conn.raw.rmdir(full).await
            } else {
                conn.raw.remove(full).await
            }
        });
        if let Err(e) = &res
            && is_disconnect(e)
        {
            self.drop_conn(&conn);
        }
        res?;
        Ok(())
    }

    fn rename(&self, path: &str, to: &str) -> Result<()> {
        let from = self.path(path);
        let dest = self.path(to);
        let conn = self.connection()?;
        let res = self.rt.block_on(conn.raw.rename(from, dest));
        if let Err(e) = &res
            && is_disconnect(e)
        {
            self.drop_conn(&conn);
        }
        res?;
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod test_server {
    use super::*;
    use russh::{
        Channel, ChannelId, MethodSet,
        keys::{PublicKey, ssh_key::{Algorithm, PrivateKey}},
        server::{
            self, Auth, ChannelOpenHandle, Msg, Response, Session, VerifiedPublicKey,
        },
    };
    use russh_sftp::{
        protocol::{
            Attrs, Data, File as SftpFile, FileMode, FilePermissionFlags, Handle, Name, Status,
            Version,
        },
        server::Handler as SftpHandler,
    };
    use std::{
        collections::HashMap,
        io::{Seek, SeekFrom},
        net::SocketAddr,
        sync::atomic::AtomicU64,
    };
    use tokio::net::TcpListener;

    pub(crate) struct Config {
        pub user: String,
        pub password: String,
        pub authorized_key: Option<PublicKey>,
        pub host_key: PrivateKey,
        pub keyboard_interactive_only: bool,
        pub read_cap: usize,
    }

    pub(crate) struct Fixture {
        pub addr: SocketAddr,
        pub host_key: PublicKey,
        stop: Option<tokio::sync::oneshot::Sender<()>>,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            if let Some(tx) = self.stop.take() {
                let _ = tx.send(());
            }
            if let Some(t) = self.thread.take() {
                let _ = t.join();
            }
        }
    }

    pub(crate) fn start(root: PathBuf, cfg: Config) -> Result<Fixture> {
        let host_key = cfg.host_key.public_key().clone();
        let (addr_tx, addr_rx) = std::sync::mpsc::channel();
        let (stop_tx, mut stop_rx) = tokio::sync::oneshot::channel();
        let thread = std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .expect("test runtime");
            rt.block_on(async move {
                let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
                let addr = listener.local_addr().expect("addr");
                let _ = addr_tx.send(addr);
                let mut methods = MethodSet::empty();
                if cfg.keyboard_interactive_only {
                    methods.push(MethodKind::KeyboardInteractive);
                } else {
                    methods.push(MethodKind::Password);
                    if cfg.authorized_key.is_some() {
                        methods.push(MethodKind::PublicKey);
                    }
                }
                let ssh_cfg = Arc::new(server::Config {
                    methods,
                    keys: vec![cfg.host_key],
                    auth_rejection_time: Duration::from_millis(10),
                    auth_rejection_time_initial: Some(Duration::from_millis(10)),
                    ..Default::default()
                });
                let state = Arc::new(State {
                    root,
                    user: cfg.user,
                    password: cfg.password,
                    authorized_key: cfg.authorized_key,
                    keyboard_interactive_only: cfg.keyboard_interactive_only,
                    read_cap: cfg.read_cap,
                });
                loop {
                    tokio::select! {
                        _ = &mut stop_rx => break,
                        accepted = listener.accept() => {
                            let Ok((stream, _)) = accepted else { break };
                            let ssh_cfg = ssh_cfg.clone();
                            let state = state.clone();
                            tokio::spawn(async move {
                                let handler = SshConn {
                                    state,
                                    channels: HashMap::new(),
                                };
                                let _ = server::run_stream(ssh_cfg, stream, handler).await;
                            });
                        }
                    }
                }
            });
        });
        let addr = addr_rx.recv().context("sftp fixture failed to start")?;
        Ok(Fixture {
            addr,
            host_key,
            stop: Some(stop_tx),
            thread: Some(thread),
        })
    }

    struct State {
        root: PathBuf,
        user: String,
        password: String,
        authorized_key: Option<PublicKey>,
        keyboard_interactive_only: bool,
        read_cap: usize,
    }

    struct SshConn {
        state: Arc<State>,
        channels: HashMap<ChannelId, Channel<Msg>>,
    }

    impl server::Handler for SshConn {
        type Error = russh::Error;

        async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
            if !self.state.keyboard_interactive_only
                && user == self.state.user
                && password == self.state.password
            {
                Ok(Auth::Accept)
            } else {
                Ok(Auth::reject())
            }
        }

        async fn auth_publickey(
            &mut self,
            user: &str,
            key: VerifiedPublicKey<'_>,
        ) -> Result<Auth, Self::Error> {
            if user == self.state.user
                && self
                    .state
                    .authorized_key
                    .as_ref()
                    .is_some_and(|k| k.key_data() == key.public_key.key_data())
            {
                Ok(Auth::Accept)
            } else {
                Ok(Auth::reject())
            }
        }

        async fn auth_keyboard_interactive<'a>(
            &'a mut self,
            user: &str,
            _submethods: &str,
            response: Option<Response<'a>>,
        ) -> Result<Auth, Self::Error> {
            if user != self.state.user {
                return Ok(Auth::reject());
            }
            match response {
                None => Ok(Auth::Partial {
                    name: "Auth".into(),
                    instructions: "".into(),
                    prompts: vec![("Password: ".into(), false)].into(),
                }),
                Some(mut resp) => {
                    let answer = resp.next();
                    let answer = answer
                        .as_deref()
                        .and_then(|bytes| std::str::from_utf8(bytes).ok());
                    if answer == Some(self.state.password.as_str()) {
                        Ok(Auth::Accept)
                    } else {
                        Ok(Auth::reject())
                    }
                }
            }
        }

        async fn channel_open_session(
            &mut self,
            channel: Channel<Msg>,
            reply: ChannelOpenHandle,
            _session: &mut Session,
        ) -> Result<(), Self::Error> {
            self.channels.insert(channel.id(), channel);
            reply.accept().await;
            Ok(())
        }

        async fn subsystem_request(
            &mut self,
            channel_id: ChannelId,
            name: &str,
            session: &mut Session,
        ) -> Result<(), Self::Error> {
            if name == "sftp"
                && let Some(channel) = self.channels.remove(&channel_id)
            {
                let _ = session.channel_success(channel_id);
                let handler = FsConn::new(self.state.root.clone(), self.state.read_cap);
                russh_sftp::server::run(channel.into_stream(), handler).await;
            } else {
                let _ = session.channel_failure(channel_id);
            }
            Ok(())
        }
    }

    enum OpenKind {
        File(fs::File),
        Dir { entries: Vec<SftpFile>, sent: bool },
    }

    struct FsConn {
        root: PathBuf,
        read_cap: usize,
        next_handle: AtomicU64,
        handles: HashMap<Vec<u8>, OpenKind>,
    }

    impl FsConn {
        fn new(root: PathBuf, read_cap: usize) -> Self {
            Self {
                root,
                read_cap,
                next_handle: AtomicU64::new(1),
                handles: HashMap::new(),
            }
        }

        fn resolve(&self, path: &str) -> PathBuf {
            let clean = path.trim_start_matches('/').trim_start_matches('.');
            let clean = clean.trim_start_matches('/');
            if clean.is_empty() {
                self.root.clone()
            } else {
                self.root.join(clean)
            }
        }

        fn alloc_handle(&mut self, kind: OpenKind) -> SftpHandle {
            let id = self.next_handle.fetch_add(1, Ordering::Relaxed);
            let bytes = id.to_le_bytes().to_vec();
            self.handles.insert(bytes.clone(), kind);
            bytes.into()
        }

        fn attrs(meta: &fs::Metadata) -> FileAttributes {
            let mut a = FileAttributes::empty();
            a.size = Some(meta.len());
            let perms = if meta.is_dir() {
                FileMode::DIR.bits() | 0o755
            } else {
                FileMode::REG.bits() | 0o644
            };
            a.permissions = Some(perms);
            let _ = FilePermissionFlags::OWNER_READ;
            a
        }

        fn status_ok(id: u32) -> Status {
            Status {
                id,
                status_code: StatusCode::Ok,
                error_message: "ok".into(),
                language_tag: "en".into(),
            }
        }

        fn map_err(e: io::Error) -> StatusCode {
            match e.kind() {
                ErrorKind::NotFound => StatusCode::NoSuchFile,
                ErrorKind::AlreadyExists => StatusCode::Failure,
                ErrorKind::PermissionDenied => StatusCode::PermissionDenied,
                _ => StatusCode::Failure,
            }
        }
    }

    impl SftpHandler for FsConn {
        type Error = StatusCode;

        fn unimplemented(&self) -> Self::Error {
            StatusCode::OpUnsupported
        }

        async fn init(
            &mut self,
            _version: u32,
            _extensions: HashMap<String, String>,
        ) -> Result<Version, Self::Error> {
            Ok(Version::new())
        }

        async fn opendir(&mut self, id: u32, path: String) -> Result<Handle, Self::Error> {
            let full = self.resolve(&path);
            let dir = fs::read_dir(&full).map_err(Self::map_err)?;
            let mut entries = vec![
                SftpFile::new(".", Self::attrs(&fs::metadata(&full).map_err(Self::map_err)?)),
                SftpFile::new("..", Self::attrs(&fs::metadata(&full).map_err(Self::map_err)?)),
            ];
            for item in dir {
                let item = item.map_err(Self::map_err)?;
                let meta = item.metadata().map_err(Self::map_err)?;
                entries.push(SftpFile::new(
                    item.file_name().to_string_lossy().into_owned(),
                    Self::attrs(&meta),
                ));
            }
            if path == "." || path == "/" {
                let mut sym = FileAttributes::empty();
                sym.permissions = Some(FileMode::LNK.bits() | 0o777);
                sym.size = Some(12);
                entries.push(SftpFile::new("ignored-symlink", sym));
            }
            Ok(Handle {
                id,
                handle: self.alloc_handle(OpenKind::Dir {
                    entries,
                    sent: false,
                }),
            })
        }

        async fn readdir(&mut self, id: u32, handle: SftpHandle) -> Result<Name, Self::Error> {
            let Some(OpenKind::Dir { entries, sent }) = self.handles.get_mut(handle.as_bytes())
            else {
                return Err(StatusCode::BadMessage);
            };
            if *sent {
                return Err(StatusCode::Eof);
            }
            *sent = true;
            Ok(Name {
                id,
                files: std::mem::take(entries),
            })
        }

        async fn open(
            &mut self,
            id: u32,
            filename: String,
            pflags: OpenFlags,
            _attrs: FileAttributes,
        ) -> Result<Handle, Self::Error> {
            let full = self.resolve(&filename);
            let opts: fs::OpenOptions = pflags.into();
            let file = opts.open(full).map_err(Self::map_err)?;
            Ok(Handle {
                id,
                handle: self.alloc_handle(OpenKind::File(file)),
            })
        }

        async fn close(&mut self, id: u32, handle: SftpHandle) -> Result<Status, Self::Error> {
            self.handles.remove(handle.as_bytes());
            Ok(Self::status_ok(id))
        }

        async fn read(
            &mut self,
            id: u32,
            handle: SftpHandle,
            offset: u64,
            len: u32,
        ) -> Result<Data, Self::Error> {
            let Some(OpenKind::File(file)) = self.handles.get_mut(handle.as_bytes()) else {
                return Err(StatusCode::BadMessage);
            };
            file.seek(SeekFrom::Start(offset)).map_err(Self::map_err)?;
            let want = (len as usize).min(self.read_cap);
            let mut buf = vec![0u8; want];
            let n = file.read(&mut buf).map_err(Self::map_err)?;
            if n == 0 {
                return Err(StatusCode::Eof);
            }
            buf.truncate(n);
            Ok(Data { id, data: buf })
        }

        async fn write(
            &mut self,
            id: u32,
            handle: SftpHandle,
            offset: u64,
            data: Vec<u8>,
        ) -> Result<Status, Self::Error> {
            let Some(OpenKind::File(file)) = self.handles.get_mut(handle.as_bytes()) else {
                return Err(StatusCode::BadMessage);
            };
            file.seek(SeekFrom::Start(offset)).map_err(Self::map_err)?;
            file.write_all(&data).map_err(Self::map_err)?;
            Ok(Self::status_ok(id))
        }

        async fn lstat(&mut self, id: u32, path: String) -> Result<Attrs, Self::Error> {
            let meta = fs::symlink_metadata(self.resolve(&path)).map_err(Self::map_err)?;
            Ok(Attrs {
                id,
                attrs: Self::attrs(&meta),
            })
        }

        async fn mkdir(
            &mut self,
            id: u32,
            path: String,
            _attrs: FileAttributes,
        ) -> Result<Status, Self::Error> {
            fs::create_dir(self.resolve(&path)).map_err(Self::map_err)?;
            Ok(Self::status_ok(id))
        }

        async fn rmdir(&mut self, id: u32, path: String) -> Result<Status, Self::Error> {
            fs::remove_dir(self.resolve(&path)).map_err(Self::map_err)?;
            Ok(Self::status_ok(id))
        }

        async fn remove(&mut self, id: u32, filename: String) -> Result<Status, Self::Error> {
            fs::remove_file(self.resolve(&filename)).map_err(Self::map_err)?;
            Ok(Self::status_ok(id))
        }

        async fn rename(
            &mut self,
            id: u32,
            oldpath: String,
            newpath: String,
        ) -> Result<Status, Self::Error> {
            let src = self.resolve(&oldpath);
            let dst = self.resolve(&newpath);
            if dst.try_exists().map_err(Self::map_err)? {
                return Err(StatusCode::Failure);
            }
            fs::rename(src, dst).map_err(Self::map_err)?;
            Ok(Self::status_ok(id))
        }
    }

    pub(crate) fn random_ed25519() -> Result<PrivateKey> {
        let mut rng = russh::keys::key::safe_rng();
        Ok(PrivateKey::random(&mut rng, Algorithm::Ed25519)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_path_normalization_and_joining() {
        assert_eq!(normalize_base(""), ".");
        assert_eq!(normalize_base("   "), ".");
        assert_eq!(normalize_base("/"), "/");
        assert_eq!(normalize_base("///"), "/");
        assert_eq!(normalize_base("/srv/media/"), "/srv/media");
        assert_eq!(normalize_base("docs//sub/"), "docs/sub");

        assert_eq!(join_remote(".", ""), ".");
        assert_eq!(join_remote(".", "a/b"), "a/b");
        assert_eq!(join_remote("/", ""), "/");
        assert_eq!(join_remote("/", "a/b"), "/a/b");
        assert_eq!(join_remote("/srv/media", ""), "/srv/media");
        assert_eq!(join_remote("/srv/media", "a/b"), "/srv/media/a/b");
        assert_eq!(join_remote("docs/sub", ""), "docs/sub");
        assert_eq!(join_remote("docs/sub", "a/b"), "docs/sub/a/b");
    }

    #[test]
    fn tofu_pins_rejects_changes_and_clears() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = dir.path().join("known_hosts.json");
        let k1 = PublicKeyOrCertificate::from(test_server::random_ed25519()?.public_key().clone());
        let k2 = PublicKeyOrCertificate::from(test_server::random_ed25519()?.public_key().clone());
        let fp1 = k1.public_key().fingerprint(HashAlg::Sha256).to_string();
        let fp2 = k2.public_key().fingerprint(HashAlg::Sha256).to_string();

        assert_eq!(host_fingerprint(&store, "nas.local", 22), None);
        verify_or_pin(&store, "NAS.local", 22, &k1)?;
        assert_eq!(
            host_fingerprint(&store, "nas.local", 22).as_deref(),
            Some(fp1.as_str())
        );
        verify_or_pin(&store, "nas.local", 22, &k1)?;

        let err = verify_or_pin(&store, "nas.local", 22, &k2).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains(&fp1) && msg.contains(&fp2), "{msg}");
        assert_eq!(
            host_fingerprint(&store, "nas.local", 22).as_deref(),
            Some(fp1.as_str())
        );

        clear_host(&store, "NAS.LOCAL", 22)?;
        assert_eq!(host_fingerprint(&store, "nas.local", 22), None);
        verify_or_pin(&store, "nas.local", 22, &k2)?;
        assert_eq!(
            host_fingerprint(&store, "nas.local", 22).as_deref(),
            Some(fp2.as_str())
        );

        fs::write(&store, "{broken json")?;
        assert!(verify_or_pin(&store, "nas.local", 22, &k2).is_err());
        assert_eq!(fs::read_to_string(&store)?, "{broken json");
        Ok(())
    }

    #[test]
    fn sftp_password_keyboard_interactive_keys_tofu_and_io() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().join("root");
        fs::create_dir(&root)?;
        let store = dir.path().join("known_hosts.json");
        let client_key = test_server::random_ed25519()?;
        let key_plain = dir.path().join("id_ed25519");
        let key_enc = dir.path().join("id_ed25519_enc");
        fs::write(
            &key_plain,
            client_key.to_openssh(russh::keys::ssh_key::LineEnding::LF)?,
        )?;
        let mut rng = russh::keys::key::safe_rng();
        let encrypted = client_key.encrypt(&mut rng, "passphrase-123")?;
        fs::write(
            &key_enc,
            encrypted.to_openssh(russh::keys::ssh_key::LineEnding::LF)?,
        )?;

        let mut payload = vec![0u8; 300 * 1024 + 777];
        getrandom::fill(&mut payload).unwrap();
        fs::write(root.join("blob.bin"), &payload)?;

        let host_key1 = test_server::random_ed25519()?;
        let server = test_server::start(
            root.clone(),
            test_server::Config {
                user: "alice".into(),
                password: "secret".into(),
                authorized_key: Some(client_key.public_key().clone()),
                host_key: host_key1,
                keyboard_interactive_only: false,
                read_cap: 32 * 1024, // Forces short-read handling under 64 KiB chunks.
            },
        )?;
        let expected_fp = server.host_key.fingerprint(HashAlg::Sha256).to_string();

        let mut profile = Profile::new(Kind::Sftp, &[]);
        profile.name = "Loopback SFTP".into();
        profile.host = "127.0.0.1".into();
        profile.port = server.addr.port();
        profile.user = "alice".into();
        profile.password = "wrong".into();

        // Wrong password still pins the server key under TOFU, then rejects auth.
        assert!(Sftp::new(profile.clone(), store.clone())?.list("").is_err());
        assert_eq!(
            host_fingerprint(&store, "127.0.0.1", profile.port).as_deref(),
            Some(expected_fp.as_str())
        );

        // Password login + list (skips symlinks and dot entries).
        profile.password = "secret".into();
        let client = Sftp::new(profile.clone(), store.clone())?;
        let items = client.list("")?;
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].name, "blob.bin");
        assert!(!items[0].dir);
        assert_eq!(items[0].size, payload.len() as u64);

        // Concurrent offset reads via fork_at across short-read boundaries.
        let mut r1 = client.reader("blob.bin", 73_127, payload.len() as u64)?;
        let mut buf1 = vec![0u8; 180_000];
        r1.read_exact(&mut buf1)?;
        assert!(buf1 == payload[73_127..73_127 + buf1.len()]);
        let mut r2 = r1.fork_at(19).expect("SFTP handle supports fork_at");
        let mut buf2 = vec![0u8; 140_000];
        r2.read_exact(&mut buf2)?;
        assert!(buf2 == payload[19..19 + buf2.len()]);
        let mut tail = [0u8; 8192];
        r1.read_exact(&mut tail)?;
        let next = 73_127 + buf1.len();
        assert_eq!(&tail, &payload[next..next + tail.len()]);
        drop(r2);
        drop(r1);

        // Pipelined upload + empty file + mkdir + rename (no overwrite) + delete.
        let src_file = dir.path().join("upload.bin");
        fs::write(&src_file, &payload)?;
        client.put("uploaded.bin", fs::File::open(&src_file)?)?;
        assert!(fs::read(root.join("uploaded.bin"))? == payload);

        let empty = dir.path().join("empty.bin");
        fs::write(&empty, b"")?;
        client.put("empty.bin", fs::File::open(&empty)?)?;
        assert_eq!(fs::metadata(root.join("empty.bin"))?.len(), 0);

        client.mkdir("sub")?;
        client.rename("empty.bin", "sub/moved.bin")?;
        assert!(client.rename("uploaded.bin", "sub/moved.bin").is_err());
        client.delete("sub/moved.bin", false)?;
        client.delete("sub", true)?;
        client.delete("uploaded.bin", false)?;
        assert!(!root.join("sub").exists());
        drop(client);

        // Plain Ed25519 key auth.
        profile.key_path = key_plain.to_string_lossy().into_owned();
        profile.password.clear();
        assert_eq!(
            Sftp::new(profile.clone(), store.clone())?.list("")?.len(),
            1
        );

        // Encrypted Ed25519 key auth: missing, wrong, and right passphrase.
        profile.key_path = key_enc.to_string_lossy().into_owned();
        let err = Sftp::new(profile.clone(), store.clone())?
            .list("")
            .unwrap_err();
        assert_eq!(err.to_string(), lang::sftp_key_encrypted());
        profile.password = "wrong-pass".into();
        let err = Sftp::new(profile.clone(), store.clone())?
            .list("")
            .unwrap_err();
        assert_eq!(err.to_string(), lang::sftp_key_invalid());
        profile.password = "passphrase-123".into();
        assert_eq!(
            Sftp::new(profile.clone(), store.clone())?.list("")?.len(),
            1
        );
        drop(server);

        // Keyboard-interactive fallback + host key change rejection + clear/re-pin.
        let server2 = test_server::start(
            root.clone(),
            test_server::Config {
                user: "alice".into(),
                password: "secret".into(),
                authorized_key: None,
                host_key: test_server::random_ed25519()?,
                keyboard_interactive_only: true,
                read_cap: 64 * 1024,
            },
        )?;
        let fp2 = server2.host_key.fingerprint(HashAlg::Sha256).to_string();
        let mut p2 = Profile::new(Kind::Sftp, &[]);
        p2.name = "Kbd".into();
        p2.host = "127.0.0.1".into();
        p2.port = server2.addr.port();
        p2.user = "alice".into();
        p2.password = "secret".into();
        assert_eq!(Sftp::new(p2.clone(), store.clone())?.list("")?.len(), 1);
        assert_eq!(
            host_fingerprint(&store, "127.0.0.1", p2.port).as_deref(),
            Some(fp2.as_str())
        );

        // Host key change rejection + clear/re-pin.
        drop(server2);
        let fake_key =
            PublicKeyOrCertificate::from(test_server::random_ed25519()?.public_key().clone());
        let server3 = test_server::start(
            root,
            test_server::Config {
                user: "alice".into(),
                password: "secret".into(),
                authorized_key: None,
                host_key: test_server::random_ed25519()?,
                keyboard_interactive_only: false,
                read_cap: 64 * 1024,
            },
        )?;
        let fake_store = dir.path().join("known_hosts_mismatch.json");
        verify_or_pin(&fake_store, "127.0.0.1", server3.addr.port(), &fake_key)?;
        p2.port = server3.addr.port();
        let err = Sftp::new(p2.clone(), fake_store.clone())?
            .list("")
            .unwrap_err();
        assert!(
            err.to_string()
                .contains(&fake_key.public_key().fingerprint(HashAlg::Sha256).to_string()),
            "{err}"
        );
        clear_host(&fake_store, "127.0.0.1", p2.port)?;
        assert_eq!(Sftp::new(p2, fake_store)?.list("")?.len(), 1);
        Ok(())
    }
}
