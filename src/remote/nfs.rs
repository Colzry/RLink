//! Pure-Rust NFSv3 client using `nfs3_client` (ONC RPC / MOUNT v3 / NFS v3).
use super::*;
use crate::i18n as lang;
use anyhow::{Context, anyhow};
use nfs3_client::{
    Nfs3Connection, Nfs3ConnectionBuilder,
    nfs3_types::{
        nfs3::{
            COMMIT3args, CREATE3args, FSINFO3args, GETATTR3args, LOOKUP3args, MKDIR3args,
            Nfs3Option, Nfs3Result, READ3args, READDIR3args, READDIRPLUS3args, REMOVE3args,
            RENAME3args, RMDIR3args, WRITE3args, cookieverf3, createhow3, diropargs3, filename3,
            ftype3, nfs_fh3, nfsstat3, sattr3, set_mode3, set_size3, stable_how,
        },
        rpc::{auth_unix, opaque_auth},
        xdr_codec::{BoundedOpaque, BoundedVec, Opaque},
    },
    tokio::{TokioConnector, TokioIo},
};
use std::{
    collections::HashMap,
    io,
    net::{IpAddr, ToSocketAddrs},
    sync::Arc,
    time::Duration,
};
use tokio::{net::TcpStream, runtime::Runtime, sync::Mutex};

const DEFAULT_UID: u32 = 1000;
const DEFAULT_GID: u32 = 1000;
const MAX_READ_CHUNK: usize = 512 * 1024;
const MAX_WRITE_CHUNK: usize = 512 * 1024;
const DIR_BUF_COUNT: u32 = 128 * 1024;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

type Conn = Nfs3Connection<TokioIo<TcpStream>>;

pub(crate) fn parse_uid_gid(input: &str) -> Result<(u32, u32)> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Ok((DEFAULT_UID, DEFAULT_GID));
    }
    if let Some((u, g)) = trimmed.split_once(':') {
        let uid = u.trim().parse::<u32>().context(lang::nfs_uid_invalid())?;
        let gid = g.trim().parse::<u32>().context(lang::nfs_uid_invalid())?;
        Ok((uid, gid))
    } else {
        let uid = trimmed.parse::<u32>().context(lang::nfs_uid_invalid())?;
        Ok((uid, uid))
    }
}

fn normalize_export(path: &str) -> String {
    let trimmed = path.trim().replace('\\', "/");
    let trimmed = trimmed.trim_matches('/');
    if trimmed.is_empty() {
        "/".into()
    } else {
        format!("/{trimmed}")
    }
}

fn make_auth(uid: u32, gid: u32) -> Result<opaque_auth<'static>> {
    let auth = auth_unix {
        stamp: getrandom::u32().unwrap_or(1),
        machinename: BoundedOpaque::try_from_bytes(b"rlink".to_vec().into())
            .map_err(|e| anyhow!("{e}"))?,
        uid,
        gid,
        gids: BoundedVec::from_array([gid]),
    };
    opaque_auth::auth_unix(&auth).map_err(|e| anyhow!("{e}"))
}

fn resolve_ip(host: &str, port: u16) -> Result<IpAddr> {
    if let Ok(ip) = host.parse::<IpAddr>() {
        return Ok(ip);
    }
    (host, port)
        .to_socket_addrs()
        .context(lang::nfs_connect())?
        .next()
        .map(|addr| addr.ip())
        .context(lang::nfs_connect())
}

fn fname(name: &str) -> Result<filename3<'_>> {
    Ok(filename3(Opaque::borrowed(name.as_bytes())))
}

fn check_stat<T, E>(res: Nfs3Result<T, E>, op: &str) -> Result<T> {
    match res {
        Nfs3Result::Ok(val) => Ok(val),
        Nfs3Result::Err((code, _)) => anyhow::bail!("{op}: {code}"),
    }
}

struct NfsState {
    conn: Conn,
    root: nfs_fh3,
    handles: HashMap<String, (nfs_fh3, bool)>,
    read_max: usize,
    write_max: usize,
}

impl NfsState {
    fn invalidate_prefix(&mut self, path: &str) {
        self.handles
            .retain(|k, _| k != path && !k.starts_with(&format!("{path}/")));
    }

    async fn lookup_handle(&mut self, path: &str) -> Result<(nfs_fh3, bool)> {
        let clean = path.trim_matches('/');
        if clean.is_empty() {
            return Ok((self.root.clone(), true));
        }
        if let Some(hit) = self.handles.get(clean) {
            return Ok(hit.clone());
        }
        let mut cur_fh = self.root.clone();
        let mut cur_path = String::new();
        let mut is_dir = true;
        for seg in clean.split('/').filter(|s| !s.is_empty()) {
            if !cur_path.is_empty() {
                cur_path.push('/');
            }
            cur_path.push_str(seg);
            if let Some((fh, dir)) = self.handles.get(&cur_path) {
                cur_fh = fh.clone();
                is_dir = *dir;
                continue;
            }
            let res = tokio::time::timeout(
                REQUEST_TIMEOUT,
                self.conn.lookup(&LOOKUP3args {
                    what: diropargs3 {
                        dir: cur_fh.clone(),
                        name: fname(seg)?,
                    },
                }),
            )
            .await
            .context(lang::nfs_connect())?
            .context(lang::nfs_connect())?;
            let ok = check_stat(res, "LOOKUP")?;
            is_dir = matches!(ok.obj_attributes, Nfs3Option::Some(ref a) if a.type_ == ftype3::NF3DIR);
            if matches!(ok.obj_attributes, Nfs3Option::None) {
                let ga = tokio::time::timeout(
                    REQUEST_TIMEOUT,
                    self.conn.getattr(&GETATTR3args {
                        object: ok.object.clone(),
                    }),
                )
                .await
                .context(lang::nfs_connect())?
                .context(lang::nfs_connect())?;
                if let Nfs3Result::Ok(attr) = ga {
                    is_dir = attr.obj_attributes.type_ == ftype3::NF3DIR;
                }
            }
            cur_fh = ok.object;
            self.handles.insert(cur_path.clone(), (cur_fh.clone(), is_dir));
        }
        Ok((cur_fh, is_dir))
    }

    async fn parent_and_name<'a>(&mut self, path: &'a str) -> Result<(nfs_fh3, &'a str)> {
        let clean = path.trim_matches('/');
        ensure!(!clean.is_empty(), lang::invalid_path());
        let (parent, name) = match clean.rsplit_once('/') {
            Some((p, n)) => (p, n),
            None => ("", clean),
        };
        let (fh, dir) = self.lookup_handle(parent).await?;
        ensure!(dir, lang::not_dir());
        Ok((fh, name))
    }
}

pub struct Nfs {
    rt: Arc<Runtime>,
    state: Arc<Mutex<NfsState>>,
    use_readdirplus: std::sync::atomic::AtomicBool,
}

impl Nfs {
    pub fn new(p: &Profile) -> Result<Self> {
        let (uid, gid) = parse_uid_gid(&p.user)?;
        let export = normalize_export(&p.path);
        let ip = resolve_ip(&p.host, p.port)?;
        let ip_str = ip.to_string();
        let port = p.port;
        let rt = Arc::new(
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()?,
        );
        let conn = rt.block_on(async {
            let cred = make_auth(uid, gid)?;
            let attempt = |privileged: bool, use_explicit_nfs_port: bool| {
                let mut builder = Nfs3ConnectionBuilder::new(TokioConnector, &ip_str, &export)
                    .connect_from_privileged_port(privileged)
                    .credential(cred.clone());
                if use_explicit_nfs_port && port != 2049 {
                    builder = builder.nfs3_port(port);
                }
                async move {
                    tokio::time::timeout(Duration::from_secs(12), builder.mount())
                        .await
                        .context(lang::nfs_connect())?
                        .context(lang::nfs_connect())
                }
            };
            let explicit_nfs = port != 2049;
            // Try privileged source port on IPv4 first (required by default `secure`
            // NFS exports), falling back to an ephemeral port for `insecure` exports
            // and unprivileged users.
            if ip.is_ipv4() {
                match attempt(true, explicit_nfs).await {
                    Ok(conn) => Ok(conn),
                    Err(_) => attempt(false, explicit_nfs).await,
                }
            } else {
                attempt(false, explicit_nfs).await
            }
        })?;
        let root = conn.root_nfs_fh3();
        let (conn, read_max, write_max) = rt.block_on(async {
            let mut conn = conn;
            let info = tokio::time::timeout(
                REQUEST_TIMEOUT,
                conn.fsinfo(&FSINFO3args {
                    fsroot: root.clone(),
                }),
            )
            .await
            .ok()
            .and_then(|r| r.ok());
            let (rmax, wmax) = match info {
                Some(Nfs3Result::Ok(ok)) => (
                    (ok.rtpref as usize)
                        .max(ok.rtmax as usize)
                        .clamp(4096, MAX_READ_CHUNK),
                    (ok.wtpref as usize)
                        .max(ok.wtmax as usize)
                        .clamp(4096, MAX_WRITE_CHUNK),
                ),
                _ => (MAX_READ_CHUNK, MAX_WRITE_CHUNK),
            };
            (conn, rmax, wmax)
        });
        Ok(Self {
            rt,
            state: Arc::new(Mutex::new(NfsState {
                conn,
                root,
                handles: HashMap::new(),
                read_max,
                write_max,
            })),
            use_readdirplus: std::sync::atomic::AtomicBool::new(true),
        })
    }
}

impl Drop for Nfs {
    fn drop(&mut self) {
        // Best-effort unmount notification when the last reference drops.
        if Arc::strong_count(&self.state) == 1 {
            let state = self.state.clone();
            self.rt.block_on(async move {
                let mut st = state.lock().await;
                let path = st.conn.mount_path.clone();
                let _ = tokio::time::timeout(Duration::from_secs(2), st.conn.mount_client.umnt(path)).await;
            });
        }
    }
}

pub(crate) struct NfsReader {
    rt: Arc<Runtime>,
    state: Arc<Mutex<NfsState>>,
    handle: nfs_fh3,
    offset: u64,
    end: u64,
}

impl NfsReader {
    pub(super) fn at(&self, offset: u64) -> Self {
        Self {
            rt: self.rt.clone(),
            state: self.state.clone(),
            handle: self.handle.clone(),
            offset,
            end: u64::MAX,
        }
    }
}

impl Read for NfsReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() || self.offset >= self.end {
            return Ok(0);
        }
        let max_left = self.end.saturating_sub(self.offset);
        let req_len = (buf.len() as u64).min(max_left);
        let rt = self.rt.clone();
        let state = self.state.clone();
        let handle = self.handle.clone();
        let offset = self.offset;
        let data = rt
            .block_on(async move {
                let mut st = state.lock().await;
                let count = req_len.min(st.read_max as u64) as u32;
                let res = tokio::time::timeout(
                    REQUEST_TIMEOUT,
                    st.conn.read(&READ3args {
                        file: handle,
                        offset,
                        count,
                    }),
                )
                .await
                .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "NFS read timeout"))?
                .map_err(|e| io::Error::other(e.to_string()))?;
                match res {
                    Nfs3Result::Ok(ok) => Ok(ok.data.into_bytes()),
                    Nfs3Result::Err((code, _)) => Err(io::Error::other(format!("READ: {code}"))),
                }
            })?;
        let n = data.len().min(buf.len());
        buf[..n].copy_from_slice(&data[..n]);
        self.offset += n as u64;
        Ok(n)
    }
}

impl Remote for Nfs {
    fn list(&self, path: &str) -> Result<Vec<Entry>> {
        let rt = self.rt.clone();
        let state = self.state.clone();
        let clean = path.trim_matches('/').to_owned();
        let try_plus = self
            .use_readdirplus
            .load(std::sync::atomic::Ordering::Relaxed);
        let (entries, plus_supported) = rt.block_on(async move {
            let mut st = state.lock().await;
            let (dir_fh, is_dir) = st.lookup_handle(&clean).await?;
            ensure!(is_dir, lang::not_dir());
            let mut out = Vec::new();
            let mut cookie = 0u64;
            let mut cookieverf = cookieverf3::default();
            let mut used_plus = try_plus;

            if used_plus {
                loop {
                    let res = tokio::time::timeout(
                        REQUEST_TIMEOUT,
                        st.conn.readdirplus(&READDIRPLUS3args {
                            dir: dir_fh.clone(),
                            cookie,
                            cookieverf,
                            dircount: DIR_BUF_COUNT,
                            maxcount: DIR_BUF_COUNT,
                        }),
                    )
                    .await
                    .context(lang::nfs_connect())?
                    .context(lang::nfs_connect())?;
                    match res {
                        Nfs3Result::Ok(ok) => {
                            cookieverf = ok.cookieverf;
                            let eof = ok.reply.eof;
                            for item in ok.reply.entries.0 {
                                cookie = item.cookie;
                                let Ok(name) =
                                    std::str::from_utf8(item.name.0.as_ref()).map(ToOwned::to_owned)
                                else {
                                    continue;
                                };
                                if matches!(name.as_str(), "." | "..") {
                                    continue;
                                }
                                let (dir, size) = match item.name_attributes {
                                    Nfs3Option::Some(ref attr) => {
                                        (attr.type_ == ftype3::NF3DIR, attr.size)
                                    }
                                    Nfs3Option::None => (false, 0),
                                };
                                if let Nfs3Option::Some(fh) = item.name_handle {
                                    let child = if clean.is_empty() {
                                        name.clone()
                                    } else {
                                        format!("{clean}/{name}")
                                    };
                                    st.handles.insert(child, (fh, dir));
                                }
                                out.push(Entry {
                                    name,
                                    dir,
                                    size: if dir { 0 } else { size },
                                });
                            }
                            if eof {
                                return Ok::<_, anyhow::Error>((out, true));
                            }
                        }
                        Nfs3Result::Err((nfsstat3::NFS3ERR_NOTSUPP, _)) => {
                            used_plus = false;
                            out.clear();
                            break;
                        }
                        Nfs3Result::Err((code, _)) => anyhow::bail!("READDIRPLUS: {code}"),
                    }
                }
            }

            if !used_plus {
                cookie = 0;
                cookieverf = cookieverf3::default();
                let mut names = Vec::new();
                loop {
                    let res = tokio::time::timeout(
                        REQUEST_TIMEOUT,
                        st.conn.readdir(&READDIR3args {
                            dir: dir_fh.clone(),
                            cookie,
                            cookieverf,
                            count: DIR_BUF_COUNT,
                        }),
                    )
                    .await
                    .context(lang::nfs_connect())?
                    .context(lang::nfs_connect())?;
                    let ok = check_stat(res, "READDIR")?;
                    cookieverf = ok.cookieverf;
                    let eof = ok.reply.eof;
                    for item in ok.reply.entries.0 {
                        cookie = item.cookie;
                        if let Ok(name) = std::str::from_utf8(item.name.0.as_ref())
                            && !matches!(name, "." | "..")
                        {
                            names.push(name.to_owned());
                        }
                    }
                    if eof {
                        break;
                    }
                }
                for name in names {
                    let res = tokio::time::timeout(
                        REQUEST_TIMEOUT,
                        st.conn.lookup(&LOOKUP3args {
                            what: diropargs3 {
                                dir: dir_fh.clone(),
                                name: fname(&name)?,
                            },
                        }),
                    )
                    .await
                    .context(lang::nfs_connect())?
                    .context(lang::nfs_connect())?;
                    let Nfs3Result::Ok(ok) = res else {
                        continue;
                    };
                    let attr = match ok.obj_attributes {
                        Nfs3Option::Some(a) => Some(a),
                        Nfs3Option::None => tokio::time::timeout(
                            REQUEST_TIMEOUT,
                            st.conn.getattr(&GETATTR3args {
                                object: ok.object.clone(),
                            }),
                        )
                        .await
                        .ok()
                        .and_then(|r| r.ok())
                        .and_then(|r| match r {
                            Nfs3Result::Ok(a) => Some(a.obj_attributes),
                            Nfs3Result::Err(_) => None,
                        }),
                    };
                    let (dir, size) = match attr {
                        Some(a) => (a.type_ == ftype3::NF3DIR, a.size),
                        None => (false, 0),
                    };
                    let child = if clean.is_empty() {
                        name.clone()
                    } else {
                        format!("{clean}/{name}")
                    };
                    st.handles.insert(child, (ok.object, dir));
                    out.push(Entry {
                        name,
                        dir,
                        size: if dir { 0 } else { size },
                    });
                }
            }
            Ok((out, used_plus))
        })?;
        if !plus_supported {
            self.use_readdirplus
                .store(false, std::sync::atomic::Ordering::Relaxed);
        }
        Ok(entries)
    }

    fn reader(&self, path: &str, offset: u64, end: u64) -> Result<Stream> {
        ensure!(end > offset, lang::wrong_offset());
        let rt = self.rt.clone();
        let state = self.state.clone();
        let clean = path.trim_matches('/').to_owned();
        let handle = rt.block_on(async move {
            let mut st = state.lock().await;
            let (fh, dir) = st.lookup_handle(&clean).await?;
            ensure!(!dir, lang::not_file());
            Ok::<_, anyhow::Error>(fh)
        })?;
        Ok(Stream::Nfs(NfsReader {
            rt: self.rt.clone(),
            state: self.state.clone(),
            handle,
            offset,
            end: u64::MAX,
        }))
    }

    fn put(&self, path: &str, mut file: File) -> Result<()> {
        let rt = self.rt.clone();
        let state = self.state.clone();
        let clean = path.trim_matches('/').to_owned();
        rt.block_on(async move {
            let mut st = state.lock().await;
            let (parent, name) = st.parent_and_name(&clean).await?;
            let create = tokio::time::timeout(
                REQUEST_TIMEOUT,
                st.conn.create(&CREATE3args {
                    where_: diropargs3 {
                        dir: parent,
                        name: fname(name)?,
                    },
                    how: createhow3::UNCHECKED(sattr3 {
                        mode: set_mode3::Some(0o644),
                        size: set_size3::Some(0),
                        ..Default::default()
                    }),
                }),
            )
            .await
            .context(lang::nfs_connect())?
            .context(lang::nfs_connect())?;
            let created = check_stat(create, "CREATE")?;
            let Nfs3Option::Some(fh) = created.obj else {
                anyhow::bail!("CREATE returned no handle");
            };
            st.handles.insert(clean.clone(), (fh.clone(), false));

            let chunk_size = st.write_max;
            let mut buf = vec![0u8; chunk_size];
            let mut offset = 0u64;
            let mut need_commit = false;
            loop {
                let n = std::io::Read::read(&mut file, &mut buf)?;
                if n == 0 {
                    break;
                }
                let mut sent = 0usize;
                while sent < n {
                    let res = tokio::time::timeout(
                        REQUEST_TIMEOUT,
                        st.conn.write(&WRITE3args {
                            file: fh.clone(),
                            offset: offset + sent as u64,
                            count: (n - sent) as u32,
                            stable: stable_how::UNSTABLE,
                            data: Opaque::borrowed(&buf[sent..n]),
                        }),
                    )
                    .await
                    .context(lang::nfs_connect())?
                    .context(lang::nfs_connect())?;
                    let ok = check_stat(res, "WRITE")?;
                    ensure!(ok.count > 0, "NFS short write");
                    if matches!(ok.committed, stable_how::UNSTABLE) {
                        need_commit = true;
                    }
                    sent += ok.count as usize;
                }
                offset += n as u64;
            }
            if need_commit {
                let res = tokio::time::timeout(
                    REQUEST_TIMEOUT,
                    st.conn.commit(&COMMIT3args {
                        file: fh,
                        offset: 0,
                        count: 0,
                    }),
                )
                .await
                .context(lang::nfs_connect())?
                .context(lang::nfs_connect())?;
                check_stat(res, "COMMIT")?;
            }
            Ok::<_, anyhow::Error>(())
        })
    }

    fn mkdir(&self, path: &str) -> Result<()> {
        let rt = self.rt.clone();
        let state = self.state.clone();
        let clean = path.trim_matches('/').to_owned();
        rt.block_on(async move {
            let mut st = state.lock().await;
            let (parent, name) = st.parent_and_name(&clean).await?;
            let res = tokio::time::timeout(
                REQUEST_TIMEOUT,
                st.conn.mkdir(&MKDIR3args {
                    where_: diropargs3 {
                        dir: parent,
                        name: fname(name)?,
                    },
                    attributes: sattr3 {
                        mode: set_mode3::Some(0o755),
                        ..Default::default()
                    },
                }),
            )
            .await
            .context(lang::nfs_connect())?
            .context(lang::nfs_connect())?;
            let ok = check_stat(res, "MKDIR")?;
            if let Nfs3Option::Some(fh) = ok.obj {
                st.handles.insert(clean, (fh, true));
            }
            Ok(())
        })
    }

    fn delete(&self, path: &str, dir: bool) -> Result<()> {
        let rt = self.rt.clone();
        let state = self.state.clone();
        let clean = path.trim_matches('/').to_owned();
        rt.block_on(async move {
            let mut st = state.lock().await;
            let (parent, name) = st.parent_and_name(&clean).await?;
            let arg = diropargs3 {
                dir: parent,
                name: fname(name)?,
            };
            if dir {
                let res = tokio::time::timeout(
                    REQUEST_TIMEOUT,
                    st.conn.rmdir(&RMDIR3args { object: arg }),
                )
                .await
                .context(lang::nfs_connect())?
                .context(lang::nfs_connect())?;
                check_stat(res, "RMDIR")?;
            } else {
                let res = tokio::time::timeout(
                    REQUEST_TIMEOUT,
                    st.conn.remove(&REMOVE3args { object: arg }),
                )
                .await
                .context(lang::nfs_connect())?
                .context(lang::nfs_connect())?;
                check_stat(res, "REMOVE")?;
            }
            st.invalidate_prefix(&clean);
            Ok(())
        })
    }

    fn rename(&self, path: &str, to: &str) -> Result<()> {
        let rt = self.rt.clone();
        let state = self.state.clone();
        let from_clean = path.trim_matches('/').to_owned();
        let to_clean = to.trim_matches('/').to_owned();
        rt.block_on(async move {
            let mut st = state.lock().await;
            let (from_dir, from_name) = st.parent_and_name(&from_clean).await?;
            let from_name = from_name.to_owned();
            let (to_dir, to_name) = st.parent_and_name(&to_clean).await?;
            let res = tokio::time::timeout(
                REQUEST_TIMEOUT,
                st.conn.rename(&RENAME3args {
                    from: diropargs3 {
                        dir: from_dir,
                        name: fname(&from_name)?,
                    },
                    to: diropargs3 {
                        dir: to_dir,
                        name: fname(to_name)?,
                    },
                }),
            )
            .await
            .context(lang::nfs_connect())?
            .context(lang::nfs_connect())?;
            check_stat(res, "RENAME")?;
            st.invalidate_prefix(&from_clean);
            st.invalidate_prefix(&to_clean);
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_uid_gid_and_normalizes_export() {
        assert_eq!(parse_uid_gid("").unwrap(), (1000, 1000));
        assert_eq!(parse_uid_gid("0").unwrap(), (0, 0));
        assert_eq!(parse_uid_gid("501:20").unwrap(), (501, 20));
        assert!(parse_uid_gid("abc").is_err());
        assert_eq!(normalize_export(""), "/");
        assert_eq!(normalize_export("volume1/media/"), "/volume1/media");
        assert_eq!(normalize_export(r"\exports\data"), "/exports/data");
    }
}
