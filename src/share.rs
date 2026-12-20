//! In-process, authenticated WebDAV sharing. No drive, external process or driver.
use crate::i18n as lang;
use crate::model::Profile;
use anyhow::{Context, Result};
use dav_server::{
    DavHandler, DavMethodSet, body::Body, davpath::DavPath, localfs::LocalFs, memls::MemLs,
};
use hyper::{
    Request, Response, StatusCode, Uri, body::Incoming, header, server::conn::http1,
    service::service_fn,
};
use hyper_util::rt::{TokioIo, TokioTimer};
use std::{
    convert::Infallible,
    fs,
    net::TcpListener,
    path::{Component, Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use subtle::ConstantTimeEq;
use tokio::{runtime::Runtime, sync::Semaphore, task::JoinHandle};

struct Service {
    handler: DavHandler,
    root: PathBuf,
    auth: String,
    readonly: bool,
}

#[cfg(windows)]
fn link(meta: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    meta.file_attributes() & 0x400 != 0
}
#[cfg(unix)]
fn link(meta: &fs::Metadata) -> bool {
    meta.is_symlink() || !(meta.is_file() || meta.is_dir())
}

fn safe_path(root: &Path, uri: &Uri, recursive: bool) -> bool {
    let Ok(path) = DavPath::from_uri(uri) else {
        return false;
    };
    let Ok(decoded) = std::str::from_utf8(path.as_bytes()) else {
        return false;
    };
    if decoded.contains(['\\', ':', '\0']) {
        return false;
    }
    let mut current = root.to_owned();
    for component in path.as_rel_ospath().components() {
        let Component::Normal(name) = component else {
            return false;
        };
        let name = name.to_string_lossy();
        let stem = name
            .split('.')
            .next()
            .unwrap_or("")
            .trim_end()
            .to_ascii_uppercase();
        if name.ends_with(['.', ' '])
            || matches!(
                stem.as_str(),
                "CON" | "AUX" | "PRN" | "NUL" | "CONIN$" | "CONOUT$"
            )
            || (stem.starts_with("LPT") || stem.starts_with("COM"))
                && stem.len() == 4
                && stem.as_bytes()[3].is_ascii_digit()
        {
            return false;
        }
        current.push(name.as_ref());
        match fs::symlink_metadata(&current) {
            Ok(meta) if link(&meta) => return false,
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return false,
            _ => {}
        }
    }
    if !recursive {
        return true;
    }
    if current == root {
        return false;
    }
    // A recursive COPY or DELETE must not descend into a junction.
    let mut pending = vec![current];
    while let Some(path) = pending.pop() {
        if !path.is_dir() {
            continue;
        }
        let Ok(entries) = fs::read_dir(path) else {
            return false;
        };
        for item in entries {
            let Ok(item) = item else { return false };
            let Ok(meta) = item.metadata() else {
                return false;
            };
            if link(&meta) {
                return false;
            }
            if meta.is_dir() {
                pending.push(item.path())
            }
        }
    }
    true
}

impl Service {
    async fn respond(&self, req: Request<Incoming>) -> Result<Response<Body>, Infallible> {
        let supplied = req
            .headers()
            .get(header::AUTHORIZATION)
            .map(|h| h.as_bytes())
            .unwrap_or_default();
        if !bool::from(supplied.ct_eq(self.auth.as_bytes())) {
            return Ok(Response::builder()
                .status(StatusCode::UNAUTHORIZED)
                .header(
                    header::WWW_AUTHENTICATE,
                    r#"Basic realm="RLink", charset="UTF-8""#,
                )
                .body(Body::empty())
                .unwrap());
        }
        let recursive = matches!(req.method().as_str(), "COPY" | "MOVE" | "DELETE");
        let target_ok = req.headers().get("Destination").is_none_or(|h| {
            h.to_str()
                .ok()
                .and_then(|s| s.parse::<Uri>().ok())
                .is_some_and(|u| safe_path(&self.root, &u, true))
        });
        if (self.readonly
            && !matches!(
                req.method().as_str(),
                "HEAD" | "GET" | "OPTIONS" | "PROPFIND"
            ))
            || !safe_path(&self.root, req.uri(), recursive)
            || !target_ok
        {
            return Ok(Response::builder()
                .status(StatusCode::FORBIDDEN)
                .body(Body::empty())
                .unwrap());
        }
        // Windows ERROR_ALREADY_EXISTS should be a WebDAV 405, not a server error.
        if req.method().as_str() == "MKCOL"
            && DavPath::from_uri(req.uri())
                .is_ok_and(|p| self.root.join(p.as_rel_ospath()).is_dir())
        {
            return Ok(Response::builder()
                .status(StatusCode::METHOD_NOT_ALLOWED)
                .body(Body::empty())
                .unwrap());
        }

        Ok(self.handler.handle(req).await)
    }
}

pub(crate) struct Share {
    runtime: Option<Runtime>,
    task: JoinHandle<()>,
}
impl Share {
    pub fn start(p: &Profile, auth: String) -> Result<Self> {
        let listener =
            TcpListener::bind((p.host.as_str(), p.port)).context(lang::share_unavailable())?;
        listener.set_nonblocking(true)?;
        let root = fs::canonicalize(&p.path)?;
        let handler = DavHandler::builder()
            .filesystem(LocalFs::new(&root, false, false, false))
            .methods(if p.readonly {
                DavMethodSet::WEBDAV_RO
            } else {
                DavMethodSet::WEBDAV_RW
            })
            .locksystem(MemLs::new())
            .hide_symlinks(true)
            .allow_infinity_depth(false)
            .autoindex(true)
            .read_buf_size(128 * 1024)
            .build_handler();
        let service = Arc::new(Service {
            handler,
            root,
            auth,
            readonly: p.readonly,
        });
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()?;
        let listener = {
            let _guard = runtime.enter();
            tokio::net::TcpListener::from_std(listener)?
        };
        let task = runtime.spawn(async move {
            let slots = Arc::new(Semaphore::new(64));
            while let Ok((stream, _)) = listener.accept().await {
                let Ok(slot) = slots.clone().try_acquire_owned() else {
                    continue;
                };
                let service = service.clone();
                tokio::spawn(async move {
                    let _slot = slot;
                    let serve = service_fn(move |req| {
                        let service = service.clone();
                        async move { service.respond(req).await }
                    });
                    let _ = http1::Builder::new()
                        .timer(TokioTimer::new())
                        .header_read_timeout(Duration::from_secs(20))
                        .serve_connection(TokioIo::new(stream), serve)
                        .await;
                });
            }
        });
        Ok(Self {
            runtime: Some(runtime),
            task,
        })
    }
    pub fn exited(&self) -> bool {
        self.task.is_finished()
    }
    pub fn stop(&mut self) {
        self.task.abort();
        if let Some(rt) = self.runtime.take() {
            rt.shutdown_timeout(Duration::from_secs(3))
        }
    }
}
impl Drop for Share {
    fn drop(&mut self) {
        self.stop()
    }
}
