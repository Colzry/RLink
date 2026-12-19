use crate::i18n as lang;
mod dav;
mod ftp;
mod smb;
use crate::model::{Kind, Profile};
use anyhow::{Result, ensure};
use std::{fs::File, io::Read, sync::Arc};

#[derive(Clone, Debug)]
pub struct Entry {
    pub name: String,
    pub dir: bool,
    pub size: u64,
}

pub trait Remote: Send + Sync {
    fn list(&self, path: &str) -> Result<Vec<Entry>>;
    fn reader(&self, path: &str, offset: u64) -> Result<Box<dyn Read + Send>>;
    fn put(&self, path: &str, file: File) -> Result<()>;
    fn mkdir(&self, path: &str) -> Result<()>;
    fn delete(&self, path: &str, dir: bool) -> Result<()>;
    fn rename(&self, path: &str, to: &str) -> Result<()>;
}
pub fn connect(p: &Profile) -> Result<Arc<dyn Remote>> {
    Ok(match p.kind {
        Kind::Dav => Arc::new(dav::Dav::new(p)?),
        Kind::Ftp => Arc::new(ftp::Ftp(p.clone())),
        Kind::Smb => Arc::new(smb::Smb::new(p)?),
        Kind::Share => anyhow::bail!(lang::not_remote()),
    })
}

// Only single, unambiguous Windows file names may enter the projection.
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
