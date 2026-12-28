use crate::i18n as lang;
#[cfg(windows)]
use crate::smb::Mapping;
use crate::{
    model::{self, Profile},
    projection::Mount,
    remote,
    share::Share,
};
use crate::openlist;
pub use crate::remote::dlna::{Device as DlnaDevice, discover as discover_dlna};
pub use crate::remote::smb::{Device as SmbDevice, discover as discover_smb};
use anyhow::{Context, Result, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use std::{
    net::TcpListener,
    path::{Path, PathBuf},
};

pub(crate) fn auth(p: &Profile) -> String {
    format!(
        "Basic {}",
        STANDARD.encode(format!("{}:{}", p.user, p.password))
    )
}
pub fn sftp_fingerprint(host: &str, port: u16) -> Option<String> {
    let path = model::data_dir().ok()?.join("known_hosts.json");
    remote::sftp::host_fingerprint(&path, host, port)
}
pub fn clear_sftp_host(host: &str, port: u16) -> Result<()> {
    let path = model::data_dir()?.join("known_hosts.json");
    remote::sftp::clear_host(&path, host, port)
}
pub fn test(p: &Profile) -> Result<()> {
    test_with_hosts(p, None)
}
pub(crate) fn test_with_hosts(p: &Profile, known_hosts: Option<&Path>) -> Result<()> {
    p.validate()?;
    if p.share() {
        ensure!(Path::new(&p.path).is_dir(), lang::folder_missing());
        std::fs::read_dir(&p.path)?;
        TcpListener::bind((p.host.as_str(), p.port)).context(lang::port_busy())?;
        return Ok(());
    }
    #[cfg(windows)]
    if p.native_smb() {
        ensure!(!model::drive_used(&p.drive), lang::drive_busy());
        return Mapping::start(p)?.stop();
    }
    let _openlist = if p.openlist_managed() {
        Some(openlist::acquire(p, &model::data_dir()?)?)
    } else {
        None
    };
    if p.openlist_managed() && openlist::no_storages_configured(p) {
        anyhow::bail!(lang::openlist_no_storage());
    }
    remote::connect_with_hosts(p, known_hosts)?
        .list("")
        .context(lang::read_remote())?;
    Ok(())
}
pub struct Session(Backend);
enum Backend {
    Share(Share),
    #[cfg(windows)]
    Smb(Mapping),
    Mount {
        mount: Box<Mount>,
        openlist: Option<openlist::Lease>,
    },
}
impl Session {
    pub fn start(p: &Profile) -> Result<Self> {
        Self::start_in(p, model::data_dir()?.join("mounts"))
    }
    pub(crate) fn start_in(p: &Profile, cache: PathBuf) -> Result<Self> {
        Self::start_with_hosts(p, cache, None)
    }
    pub(crate) fn start_with_hosts(
        p: &Profile,
        cache: PathBuf,
        known_hosts: Option<PathBuf>,
    ) -> Result<Self> {
        p.validate()?;
        if p.share() {
            test(p)?;
            return Ok(Self(Backend::Share(Share::start(p, auth(p))?)));
        }
        ensure!(!model::drive_used(&p.drive), lang::drive_taken());
        #[cfg(windows)]
        if p.native_smb() {
            return Ok(Self(Backend::Smb(Mapping::start(p)?)));
        }
        let openlist = if p.openlist_managed() {
            Some(openlist::acquire(p, &model::data_dir()?)?)
        } else {
            None
        };
        if p.openlist_managed() && openlist::no_storages_configured(p) {
            anyhow::bail!(lang::openlist_no_storage());
        }
        let mount = Box::new(Mount::start_with_hosts(
            p,
            cache,
            known_hosts.as_deref(),
        )?);
        Ok(Self(Backend::Mount { mount, openlist }))
    }
    pub fn take_error(&self) -> Option<String> {
        match &self.0 {
            Backend::Mount { mount, .. } => mount.take_error(),
            _ => None,
        }
    }
    pub fn exited(&mut self) -> Result<bool> {
        match &mut self.0 {
            Backend::Mount { mount, .. } => mount.exited(),
            Backend::Share(s) => Ok(s.exited()),
            #[cfg(windows)]
            Backend::Smb(s) => s.exited(),
        }
    }
    pub fn stop(&mut self) -> Result<()> {
        match &mut self.0 {
            Backend::Mount { mount, openlist } => {
                mount.stop()?;
                drop(openlist.take());
                Ok(())
            }
            Backend::Share(s) => {
                s.stop();
                Ok(())
            }
            #[cfg(windows)]
            Backend::Smb(s) => s.stop(),
        }
    }
}
