use crate::i18n as lang;
#[cfg(unix)]
pub use crate::storage::{data_dir, drive_used};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
#[cfg(not(target_os = "linux"))]
use std::fs;
use std::{io::Write, net::Ipv4Addr, path::Path};
#[cfg(windows)]
use std::{path::PathBuf, ptr::null};
#[cfg(windows)]
use windows_sys::Win32::{
    Foundation::LocalFree, Security::Cryptography::*, Storage::FileSystem::GetLogicalDrives,
};

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Debug)]
pub enum Kind {
    Dav,
    OpenList,
    Smb,
    Nfs,
    Ftp,
    Sftp,
    Dlna,
    Share,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Dav => "WebDAV",
            Self::OpenList => "OpenList",
            Self::Smb => "SMB",
            Self::Nfs => "NFS",
            Self::Ftp => "FTP",
            Self::Sftp => "SFTP",
            Self::Dlna => "UPnP/DLNA",
            Self::Share => lang::local_share(),
        }
    }
    pub fn port(self) -> u16 {
        match self {
            Self::Dav | Self::Dlna => 0,
            Self::OpenList => 5244,
            Self::Smb => 445,
            Self::Nfs => 2049,
            Self::Ftp => 21,
            Self::Sftp => 22,
            Self::Share => 8080,
        }
    }
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Profile {
    pub id: u64,
    pub kind: Kind,
    pub name: String,
    pub host: String,
    pub path: String,
    pub port: u16,
    pub user: String,
    pub password: String,
    pub domain: String,
    pub ftps: bool,
    #[serde(default)]
    pub key_path: String,
    #[serde(default)]
    pub openlist_managed: bool,
    #[serde(default)]
    pub openlist_bin: String,
    #[serde(default)]
    pub inplace: bool,
    #[serde(default)]
    pub compatibility: bool,
    pub drive: String,
    pub readonly: bool,
    pub auto: bool,
}

#[cfg(windows)]
pub fn drive_used(drive: &str) -> bool {
    let Some(c @ b'A'..=b'Z') = drive.bytes().next() else {
        return true;
    };
    let mask = unsafe { GetLogicalDrives() };
    mask == 0 || mask & (1 << (c - b'A')) != 0
}

pub fn interfaces() -> Vec<String> {
    let mut ips = vec!["127.0.0.1".into()];
    for addr in if_addrs::get_if_addrs().unwrap_or_default() {
        if let std::net::IpAddr::V4(ip) = addr.ip()
            && ip.is_private()
            && !ips.contains(&ip.to_string())
        {
            ips.push(ip.to_string());
        }
    }
    ips
}

impl Profile {
    pub fn new(kind: Kind, others: &[Self]) -> Self {
        #[cfg(unix)]
        let drive = crate::storage::free_folder(others);
        #[cfg(windows)]
        let drive = ('D'..='Z')
            .rev()
            .map(|c| format!("{c}:"))
            .find(|s| {
                !drive_used(s)
                    && !others
                        .iter()
                        .any(|p| p.kind != Kind::Share && p.drive == *s)
            })
            .unwrap_or_default();
        let mut port = kind.port();
        if kind == Kind::Share {
            while others.iter().any(|p| p.kind == kind && p.port == port) && port < u16::MAX {
                port += 1
            }
        }
        let existing_openlist = (kind == Kind::OpenList)
            .then(|| {
                others
                    .iter()
                    .find(|p| p.kind == Kind::OpenList && p.openlist_managed)
            })
            .flatten();
        if let Some(existing) = existing_openlist {
            port = existing.port;
        }
        Self {
            id: getrandom::u64().expect("system RNG"),
            kind,
            name: String::new(),
            host: if kind == Kind::Share || kind == Kind::OpenList {
                "127.0.0.1".into()
            } else {
                String::new()
            },
            port,
            path: String::new(),
            user: if kind == Kind::OpenList {
                existing_openlist
                    .map(|p| p.user.clone())
                    .unwrap_or_else(|| "admin".into())
            } else {
                String::new()
            },
            password: if kind == Kind::OpenList {
                existing_openlist
                    .map(|p| p.password.clone())
                    .unwrap_or_else(crate::openlist::generate_password)
            } else {
                String::new()
            },
            domain: String::new(),
            ftps: false,
            key_path: String::new(),
            openlist_managed: kind == Kind::OpenList,
            openlist_bin: existing_openlist
                .map(|p| p.openlist_bin.clone())
                .unwrap_or_default(),
            inplace: false,
            compatibility: false,
            drive,
            readonly: matches!(kind, Kind::Share | Kind::Dlna),
            auto: false,
        }
    }
    pub fn native_smb(&self) -> bool {
        cfg!(windows)
            && self.kind == Kind::Smb
            && !self.path.trim_matches('/').is_empty()
            && self.port == 445
            && !self.readonly
            && !self.inplace
            && !self.compatibility
    }
    pub fn mount_path(&self) -> String {
        #[cfg(windows)]
        {
            format!("{}\\", self.drive)
        }
        #[cfg(unix)]
        {
            self.drive.clone()
        }
    }
    pub fn uses_projection(&self) -> bool {
        !self.share() && !self.native_smb()
    }
    pub fn share(&self) -> bool {
        self.kind == Kind::Share
    }
    pub fn openlist_managed(&self) -> bool {
        self.kind == Kind::OpenList && self.openlist_managed
    }
    fn append_remote_path(url: &mut url::Url, path: &str) {
        let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
        if let Ok(mut out) = url.path_segments_mut() {
            out.pop_if_empty();
            out.extend(segments);
            out.push("");
        }
    }
    // Older profiles stored the entire URL in host with port = 0. Keep accepting
    // pasted URLs, but let a non-empty port field override the embedded port.
    pub fn dav_url(&self) -> Result<url::Url> {
        if self.openlist_managed() {
            ensure!(self.port > 0, lang::bad_port());
            let mut url = url::Url::parse(&format!("http://127.0.0.1:{}/dav/", self.port))?;
            if !self.path.trim_matches('/').is_empty() {
                Self::append_remote_path(&mut url, &self.path);
            }
            return Ok(url);
        }
        let mut url = url::Url::parse(&self.host).context(lang::full_url())?;
        ensure!(
            matches!(url.scheme(), "https" | "http")
                && url.host().is_some()
                && url.username().is_empty()
                && url.password().is_none()
                && url.query().is_none()
                && url.fragment().is_none(),
            lang::invalid_url()
        );
        if self.port != 0 {
            url.set_port(Some(self.port))
                .map_err(|_| anyhow::anyhow!(lang::invalid_port()))?;
        }
        ensure!(url.port() != Some(0), lang::bad_port());
        if self.kind == Kind::OpenList {
            let trimmed = url.path().trim_end_matches('/');
            let has_dav = trimmed == "/dav" || trimmed.ends_with("/dav") || trimmed.contains("/dav/");
            if !has_dav && let Ok(mut segs) = url.path_segments_mut() {
                segs.pop_if_empty();
                segs.push("dav");
            }
            if !self.path.trim_matches('/').is_empty() {
                Self::append_remote_path(&mut url, &self.path);
            } else if !url.path().ends_with('/')
                && let Ok(mut segs) = url.path_segments_mut()
            {
                segs.push("");
            }
        }
        Ok(url)
    }
    pub fn admin_url(&self) -> Result<String> {
        if self.openlist_managed() {
            ensure!(self.port > 0, lang::bad_port());
            return Ok(format!("http://127.0.0.1:{}/", self.port));
        }
        let mut url = self.dav_url()?;
        let prefix: Vec<String> = url
            .path_segments()
            .into_iter()
            .flatten()
            .take_while(|s| *s != "dav")
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .collect();
        if let Ok(mut segs) = url.path_segments_mut() {
            segs.clear();
            segs.extend(prefix);
            segs.push("");
        }
        Ok(url.into())
    }
    pub fn dav_fields(&self) -> Result<(String, String)> {
        let mut url = if self.kind == Kind::OpenList && !self.openlist_managed {
            let mut url = url::Url::parse(&self.host).context(lang::full_url())?;
            if self.port != 0 {
                url.set_port(Some(self.port))
                    .map_err(|_| anyhow::anyhow!(lang::invalid_port()))?;
            }
            url
        } else {
            self.dav_url()?
        };
        let port = url.port().map(|v| v.to_string()).unwrap_or_default();
        let _ = url.set_port(None);
        Ok((url.into(), port))
    }
    pub fn address(&self) -> String {
        match self.kind {
            Kind::Dav | Kind::OpenList | Kind::Dlna => self
                .dav_url()
                .map(String::from)
                .unwrap_or_else(|_| self.host.clone()),
            Kind::Share => format!("http://{}:{}/", self.host, self.port),
            Kind::Smb | Kind::Nfs | Kind::Ftp | Kind::Sftp => format!(
                "{}://{}:{}/{}",
                match self.kind {
                    Kind::Smb => "smb",
                    Kind::Nfs => "nfs",
                    Kind::Sftp => "sftp",
                    _ if self.ftps => "ftps",
                    _ => "ftp",
                },
                self.host,
                self.port,
                self.path.trim_start_matches('/')
            ),
        }
    }
    pub fn validate(&self) -> Result<()> {
        ensure!(!self.name.trim().is_empty(), lang::name_required());
        for field in [
            &self.name,
            &self.host,
            &self.path,
            &self.user,
            &self.password,
            &self.domain,
            &self.key_path,
            &self.openlist_bin,
        ] {
            ensure!(!field.chars().any(char::is_control), lang::control_chars());
        }
        if !self.share() {
            #[cfg(unix)]
            ensure!(
                crate::storage::valid_folder(&self.drive),
                lang::drive_required()
            );
            #[cfg(windows)]
            ensure!(
                self.drive.len() == 2
                    && self.drive.ends_with(':')
                    && self.drive.as_bytes()[0].is_ascii_uppercase(),
                lang::drive_required()
            );
        }
        if !matches!(self.kind, Kind::Dav | Kind::Dlna)
            && !(self.kind == Kind::OpenList && !self.openlist_managed)
        {
            ensure!(self.port > 0, lang::bad_port())
        }
        match self.kind {
            Kind::Dav => {
                self.dav_url()?;
                ensure!(
                    self.password.is_empty() || !self.user.is_empty(),
                    lang::user_required()
                );
            }
            Kind::Dlna => {
                self.dav_url()?;
                ensure!(self.readonly, lang::dlna_readonly());
            }
            Kind::OpenList => {
                ensure!(
                    !self.path.contains(['\\', ':'])
                        && !self.path.split('/').any(|s| matches!(s, "." | "..")),
                    lang::invalid_path()
                );
                if self.openlist_managed {
                    ensure!(
                        self.openlist_bin.is_empty()
                            || Path::new(&self.openlist_bin).is_absolute(),
                        lang::openlist_bin_invalid()
                    );
                    ensure!(!self.user.is_empty(), lang::user_required());
                    ensure!(!self.password.is_empty(), lang::openlist_password_required());
                } else {
                    self.dav_url()?;
                    ensure!(
                        self.password.is_empty() || !self.user.is_empty(),
                        lang::user_required()
                    );
                }
            }
            Kind::Smb | Kind::Nfs | Kind::Ftp | Kind::Sftp => {
                ensure!(
                    !self.host.is_empty()
                        && !self.host.contains([':', '/', '\\', '@', ' ', '?', '#'])
                        && url::Host::parse(&self.host).is_ok(),
                    lang::host_required()
                );
                ensure!(
                    !self.path.contains(['\\', ':'])
                        && !self.path.split('/').any(|s| matches!(s, "." | "..")),
                    lang::invalid_path()
                );
                if self.kind == Kind::Nfs {
                    crate::remote::nfs::parse_uid_gid(&self.user)?;
                } else if self.kind == Kind::Sftp {
                    ensure!(!self.user.is_empty(), lang::sftp_user_required());
                    ensure!(
                        self.key_path.is_empty() || Path::new(&self.key_path).is_absolute(),
                        lang::key_path_invalid()
                    );
                } else {
                    ensure!(!self.user.is_empty(), lang::ftp_user_required());
                }
            }
            Kind::Share => {
                ensure!(
                    self.host
                        .parse::<Ipv4Addr>()
                        .is_ok_and(|ip| ip.is_private() || ip == Ipv4Addr::LOCALHOST),
                    lang::local_ip()
                );
                ensure!(
                    Path::new(&self.path).is_absolute()
                        && (!cfg!(windows) || self.path.as_bytes().get(1) == Some(&b':')),
                    lang::folder_required()
                );
                ensure!(
                    !self.user.is_empty() && !self.user.contains(':'),
                    lang::share_user()
                );
                ensure!(!self.password.is_empty(), lang::share_password());
            }
        }
        Ok(())
    }
}

#[cfg(windows)]
fn protect(_dir: &Path, data: &mut [u8], encrypt: bool) -> Result<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: data.len().try_into()?,
        pbData: data.as_mut_ptr(),
    };
    let mut out = CRYPT_INTEGER_BLOB::default();
    // DPAPI allocates the output with LocalAlloc. Copy it before freeing it.
    unsafe {
        let ok = if encrypt {
            CryptProtectData(
                &input,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        } else {
            CryptUnprotectData(
                &input,
                std::ptr::null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        };
        if ok == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        let buf = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(out.pbData.cast());
        Ok(buf)
    }
}

#[cfg(target_os = "linux")]
pub use crate::storage::profiles::{load, save, set_use_keyring, uses_keyring};
#[cfg(target_os = "macos")]
use crate::storage::protect;
#[cfg(windows)]
pub fn data_dir() -> Result<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("LOCALAPPDATA").context(lang::data_missing())?)
        .join("RLink");
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

#[cfg(not(target_os = "linux"))]
pub fn load(dir: &Path) -> Result<Vec<Profile>> {
    let file = dir.join("profiles.dat");
    if !file.try_exists()? {
        return Ok(vec![]);
    }
    decode_profiles(&protect(dir, &mut fs::read(file)?, false)?)
}

pub(crate) fn decode_profiles(data: &[u8]) -> Result<Vec<Profile>> {
    let profiles: Vec<Profile> = serde_json::from_slice(data)?;
    for p in &profiles {
        p.validate()?
    }
    Ok(profiles)
}

#[cfg(not(target_os = "linux"))]
pub fn save(dir: &Path, profiles: &[Profile]) -> Result<()> {
    persist_profiles(
        dir,
        &protect(dir, &mut serde_json::to_vec(profiles)?, true)?,
    )
}

pub(crate) fn persist_profiles(dir: &Path, encrypted: &[u8]) -> Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    file.write_all(encrypted)?;
    file.as_file().sync_all()?;
    file.persist(dir.join("profiles.dat"))?;
    Ok(())
}
