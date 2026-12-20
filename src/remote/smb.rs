use super::*;
use anyhow::Context;
use rayon::prelude::*;
use smb_rpc::interface::ShareKind;
use std::{
    collections::HashSet,
    io,
    sync::{Mutex, OnceLock},
};

use crate::i18n as lang;
use ::smb::{
    Client, ClientConfig, CreateOptions, FileAccessMask, FileAttributes, FileCreateArgs,
    FileDirectoryInformation, FileRenameInformation, Resource, UncPath,
};

struct Server {
    user: String,
    password: String,
    names: Vec<String>,
    connected: Mutex<HashSet<String>>,
}

// Each outstanding read consumes at most one SMB2 credit. Let the negotiated
// credit window limit concurrency, including on servers that grant one credit.
const CREDIT: usize = 64 * 1024;
const PIPELINE: usize = 8;

fn read_pool() -> Option<&'static rayon::ThreadPool> {
    static POOL: OnceLock<Option<rayon::ThreadPool>> = OnceLock::new();
    POOL.get_or_init(|| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(PIPELINE)
            .thread_name(|i| format!("smb-read-{i}"))
            .build()
            .ok()
    })
    .as_ref()
}

struct OpenFile(::smb::File);
impl Drop for OpenFile {
    fn drop(&mut self) {
        let _ = self.0.close();
    }
}
pub(crate) struct SmbReader {
    file: Arc<OpenFile>,
    offset: u64,
    parallel: bool,
}
impl SmbReader {
    pub(super) fn at(&self, offset: u64) -> Self {
        Self {
            file: self.file.clone(),
            offset,
            parallel: self.parallel,
        }
    }
}
impl Read for SmbReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        // smb 0.13's Seek does not move its cursor. Use independent offsets
        // even when a player and Windows read different parts of one file.
        let file = &self.file.0;
        let len = buf.len().min(CREDIT * PIPELINE);
        if self.parallel
            && len > CREDIT
            && let Some(pool) = read_pool()
        {
            let start = self.offset;
            pool.install(|| {
                buf[..len].par_chunks_mut(CREDIT).enumerate().try_for_each(
                    |(i, mut part)| -> io::Result<()> {
                        let mut at = start + (i * CREDIT) as u64;
                        while !part.is_empty() {
                            let n = file.read_block(part, at, None, false)?;
                            if n == 0 {
                                return Err(io::ErrorKind::UnexpectedEof.into());
                            }
                            at += n as u64;
                            part = &mut part[n..];
                        }
                        Ok(())
                    },
                )
            })?;
            self.offset += len as u64;
            return Ok(len);
        }
        let n = file.read_block(&mut buf[..len.min(CREDIT)], self.offset, None, false)?;
        self.offset += n as u64;
        Ok(n)
    }
}

pub struct Smb {
    client: Client,
    parallel: bool,
    share: UncPath,
    prefix: String,
    server: Option<Server>,
}
impl Smb {
    pub fn new(p: &Profile) -> Result<Self> {
        let mut config = ClientConfig::default();
        config.connection.port = Some(p.port);
        config.connection.smb2_only_negotiate = true;
        config.dfs = false;
        let client = Client::new(config);
        let (name, prefix) = p
            .path
            .trim_matches('/')
            .split_once('/')
            .unwrap_or((p.path.trim_matches('/'), ""));
        let share =
            UncPath::new(&p.host)?.with_share(if name.is_empty() { "IPC$" } else { name })?;
        let user = if p.domain.is_empty() {
            p.user.clone()
        } else {
            format!(r"{}\{}", p.domain, p.user)
        };
        client.share_connect(&share, &user, p.password.clone())?;
        let parallel = client
            .get_connection(&p.host)?
            .conn_info()
            .is_some_and(|c| c.negotiation.caps.large_mtu());
        let server = if name.is_empty() {
            let names: Vec<_> = client
                .list_shares(&p.host)
                .context(lang::smb_list_failed())?
                .into_iter()
                .filter(|s| s.share_type.kind() == ShareKind::Disk && !s.share_type.special())
                .filter_map(|s| {
                    s.netname
                        .as_ref()
                        .map(|n| n.to_string().trim_end_matches('\0').to_owned())
                })
                .filter(|n| !n.ends_with('$') && validate_name(n).is_ok())
                .collect();
            ensure!(!names.is_empty(), lang::smb_list_failed());
            Some(Server {
                user,
                password: p.password.clone(),
                names,
                connected: Mutex::default(),
            })
        } else {
            None
        };
        Ok(Self {
            server,
            parallel,
            client,
            share,
            prefix: prefix.to_owned(),
        })
    }
    fn resolve(&self, path: &str, allow_root: bool) -> Result<(UncPath, String)> {
        let Some(server) = &self.server else {
            let name = format!("{}/{path}", self.prefix)
                .trim_matches('/')
                .replace('/', r"\");
            return Ok((self.share.clone(), name));
        };
        let (name, rest) = path.split_once('/').unwrap_or((path, ""));
        ensure!(
            (allow_root || !rest.is_empty()) && server.names.iter().any(|n| n == name),
            lang::smb_root_locked()
        );
        let share = UncPath::new(self.share.server())?.with_share(name)?;
        let mut connected = server.connected.lock().unwrap();
        if !connected.contains(name) {
            self.client
                .share_connect(&share, &server.user, server.password.clone())?;
            connected.insert(name.to_owned());
        }
        Ok((share, rest.replace('/', r"\")))
    }
    fn open(&self, path: &str, args: FileCreateArgs) -> Result<Resource> {
        let (share, name) = self.resolve(path, false)?;
        Ok(self.client.create_file(&share.with_path(&name), &args)?)
    }
}
impl Remote for Smb {
    fn list(&self, path: &str) -> Result<Vec<Entry>> {
        if path.is_empty()
            && let Some(server) = &self.server
        {
            return Ok(server
                .names
                .iter()
                .map(|n| Entry {
                    name: n.clone(),
                    dir: true,
                    size: 0,
                })
                .collect());
        }
        let (share, name) = self.resolve(path, true)?;
        let resource = self
            .client
            .create_file(&share.with_path(&name), &FileCreateArgs::make_list_dir())?;
        let dir = resource
            .as_dir()
            .ok_or_else(|| anyhow::anyhow!(lang::not_dir()))?;
        let mut items = vec![];
        for item in dir.query::<FileDirectoryInformation>("*")? {
            let item = item?;
            let name = item.file_name.to_string();
            if !matches!(name.as_str(), "." | "..") {
                items.push(Entry {
                    name,
                    dir: item.file_attributes.directory(),
                    size: item.end_of_file,
                });
            }
        }
        dir.close()?;
        Ok(items)
    }
    fn reader(&self, path: &str, offset: u64, _: u64) -> Result<Stream> {
        let resource = self.open(
            path,
            FileCreateArgs::make_open_existing(FileAccessMask::new().with_generic_read(true)),
        )?;
        ensure!(resource.is_file(), lang::not_file());
        Ok(Stream::Smb(SmbReader {
            file: Arc::new(OpenFile(resource.unwrap_file())),
            parallel: self.parallel,
            offset,
        }))
    }
    fn put(&self, path: &str, mut file: File) -> Result<()> {
        let resource = self.open(
            path,
            FileCreateArgs::make_overwrite(
                FileAttributes::new(),
                CreateOptions::new().with_non_directory_file(true),
            ),
        )?;
        ensure!(resource.is_file(), lang::not_file());
        let mut remote = resource.unwrap_file();
        std::io::copy(&mut file, &mut remote)?;
        remote.close()?;
        Ok(())
    }
    fn mkdir(&self, path: &str) -> Result<()> {
        let dir = self.open(
            path,
            FileCreateArgs::make_create_new(
                FileAttributes::new().with_directory(true),
                CreateOptions::new().with_directory_file(true),
            ),
        )?;
        dir.unwrap_dir().close()?;
        Ok(())
    }
    fn delete(&self, path: &str, _: bool) -> Result<()> {
        let item = self.open(
            path,
            FileCreateArgs::make_open_existing(FileAccessMask::new().with_delete(true)),
        )?;
        handle(&item)?.mark_for_deletion()?;
        handle(&item)?.close()?;
        Ok(())
    }
    fn rename(&self, path: &str, to: &str) -> Result<()> {
        ensure!(
            self.server.is_none() || path.split('/').next() == to.split('/').next(),
            lang::smb_root_locked()
        );
        let (_, target) = self.resolve(to, false)?;
        let item = self.open(
            path,
            FileCreateArgs::make_open_existing(FileAccessMask::new().with_delete(true)),
        )?;
        handle(&item)?.set_info(FileRenameInformation {
            replace_if_exists: false.into(),
            root_directory: 0,
            file_name: target.as_str().into(),
        })?;
        handle(&item)?.close()?;
        Ok(())
    }
}

fn handle(resource: &Resource) -> Result<&::smb::ResourceHandle> {
    match resource {
        Resource::Directory(d) => Ok(d.handle()),
        Resource::File(f) => Ok(f.handle()),
        _ => anyhow::bail!(lang::disk_share()),
    }
}
