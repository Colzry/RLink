use crate::i18n as lang;
mod dav;
pub mod dlna;
mod ftp;
pub(crate) mod nfs;
pub(crate) mod sftp;
pub mod smb;
use crate::model::{Kind, Profile};
use anyhow::{Result, ensure};
use std::{
    fs::File,
    io::Read,
    path::Path,
    sync::Arc,
};

#[derive(Clone, Debug)]
pub struct Entry {
    pub name: String,
    pub dir: bool,
    pub size: u64,
}

pub enum Stream {
    Sequential {
        data: Box<dyn Read + Send>,
        end: u64,
    },
    Smb(smb::SmbReader),
    Sftp(sftp::SftpReader),
    Nfs(nfs::NfsReader),
}
impl Stream {
    fn continuous(data: impl Read + Send + 'static) -> Self {
        Self::Sequential {
            data: Box::new(data),
            end: u64::MAX,
        }
    }
    pub fn end(&self) -> u64 {
        match self {
            Self::Sequential { end, .. } => *end,
            Self::Smb(_) | Self::Sftp(_) | Self::Nfs(_) => u64::MAX,
        }
    }
    pub fn random_access(&self) -> bool {
        matches!(self, Self::Smb(_) | Self::Sftp(_) | Self::Nfs(_))
    }
    pub fn fork_at(&self, offset: u64) -> Option<Self> {
        match self {
            Self::Sequential { .. } => None,
            Self::Smb(reader) => Some(Self::Smb(reader.at(offset))),
            Self::Sftp(reader) => Some(Self::Sftp(reader.at(offset))),
            Self::Nfs(reader) => Some(Self::Nfs(reader.at(offset))),
        }
    }
}
impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Self::Sequential { data, .. } => data.read(buf),
            Self::Smb(reader) => reader.read(buf),
            Self::Sftp(reader) => reader.read(buf),
            Self::Nfs(reader) => reader.read(buf),
        }
    }
}

pub trait Remote: Send + Sync {
    fn list(&self, path: &str) -> Result<Vec<Entry>>;
    fn random_access(&self) -> bool {
        true
    }
    fn reader(&self, path: &str, offset: u64, end: u64) -> Result<Stream>;
    fn put(&self, path: &str, file: File) -> Result<()>;
    fn mkdir(&self, path: &str) -> Result<()>;
    fn delete(&self, path: &str, dir: bool) -> Result<()>;
    fn rename(&self, path: &str, to: &str) -> Result<()>;
}
#[cfg(test)]
pub fn connect(p: &Profile) -> Result<Arc<dyn Remote>> {
    connect_with_hosts(p, None)
}
pub fn connect_with_hosts(p: &Profile, known_hosts: Option<&Path>) -> Result<Arc<dyn Remote>> {
    Ok(match p.kind {
        Kind::Dav | Kind::OpenList => Arc::new(dav::Dav::new(p)?),
        Kind::Dlna => Arc::new(dlna::Dlna::new(p)?),
        Kind::Nfs => Arc::new(nfs::Nfs::new(p)?),
        Kind::Ftp => Arc::new(ftp::Ftp::new(p.clone())),
        Kind::Sftp => {
            let path = match known_hosts {
                Some(path) => path.to_owned(),
                None => crate::model::data_dir()?.join("known_hosts.json"),
            };
            Arc::new(sftp::Sftp::new(p.clone(), path)?)
        }
        Kind::Smb => Arc::new(smb::Smb::new(p)?),
        Kind::Share => anyhow::bail!(lang::not_remote()),
    })
}

// Only single, unambiguous Windows file names may enter the projection.
#[cfg(windows)]
pub fn validate_name(name: &str) -> Result<()> {
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    ensure!(
        !name.is_empty()
            && !name.ends_with(['.', ' '])
            && !name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
            && !name.chars().any(char::is_control)
            && !matches!(
                stem.as_str(),
                "CON" | "NUL" | "AUX" | "PRN" | "CONIN$" | "CONOUT$"
            )
            && !((stem.starts_with("COM") || stem.starts_with("LPT"))
                && stem.len() == 4
                && stem.as_bytes()[3].is_ascii_digit())
            && name.encode_utf16().count() <= 255,
        lang::unsupported_name()
    );
    Ok(())
}
#[cfg(unix)]
pub fn validate_name(name: &str) -> Result<()> {
    ensure!(
        !matches!(name, "" | "." | "..")
            && name.len() <= 255
            && !name.contains(['/', '\\'])
            && !name.chars().any(char::is_control),
        lang::invalid_path()
    );
    Ok(())
}
