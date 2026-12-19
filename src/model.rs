use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Write,
    net::Ipv4Addr,
    path::{Path, PathBuf},
    ptr::null,
};
use windows_sys::Win32::{
    Foundation::LocalFree, Security::Cryptography::*, Storage::FileSystem::GetLogicalDrives,
};

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Debug)]
pub enum Kind {
    Dav,
    Smb,
    Ftp,
    Share,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Dav => "WebDAV",
            Self::Smb => "SMB",
            Self::Ftp => "FTP",
            Self::Share => "本地分享",
        }
    }
    pub fn port(self) -> u16 {
        match self {
            Self::Dav => 0,
            Self::Smb => 445,
            Self::Ftp => 21,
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
    pub inplace: bool,
    pub drive: String,
    pub readonly: bool,
    pub auto: bool,
}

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
        Self {
            id: getrandom::u64().expect("Windows RNG"),
            kind,
            name: String::new(),
            host: if kind == Kind::Share {
                "127.0.0.1".into()
            } else {
                String::new()
            },
            port,
            path: String::new(),
            user: String::new(),
            password: String::new(),
            domain: String::new(),
            ftps: false,
            inplace: false,
            drive,
            readonly: kind == Kind::Share,
            auto: false,
        }
    }
    pub fn share(&self) -> bool {
        self.kind == Kind::Share
    }
    // Older profiles stored the entire URL in host with port = 0. Keep accepting
    // pasted URLs, but let a non-empty port field override the embedded port.
    pub fn dav_url(&self) -> Result<url::Url> {
        let mut url = url::Url::parse(&self.host)
            .context("请输入完整的 WebDAV 地址，例如 https://nas.example/dav/")?;
        ensure!(
            matches!(url.scheme(), "https" | "http")
                && url.host().is_some()
                && url.username().is_empty()
                && url.password().is_none()
                && url.query().is_none()
                && url.fragment().is_none(),
            "请使用 HTTP 或 HTTPS 地址，账号和密码请单独填写，不支持查询参数和片段"
        );
        if self.port != 0 {
            url.set_port(Some(self.port))
                .map_err(|_| anyhow::anyhow!("无法设置 WebDAV 端口"))?;
        }
        ensure!(url.port() != Some(0), "端口范围为 1 – 65535");
        Ok(url)
    }
    pub fn dav_fields(&self) -> Result<(String, String)> {
        let mut url = self.dav_url()?;
        let port = url.port().map(|v| v.to_string()).unwrap_or_default();
        let _ = url.set_port(None);
        Ok((url.into(), port))
    }
    pub fn address(&self) -> String {
        match self.kind {
            Kind::Dav => self
                .dav_url()
                .map(String::from)
                .unwrap_or_else(|_| self.host.clone()),
            Kind::Share => format!("http://{}:{}/", self.host, self.port),
            Kind::Smb | Kind::Ftp => format!(
                "{}://{}:{}/{}",
                if self.kind == Kind::Smb {
                    "smb"
                } else if self.ftps {
                    "ftps"
                } else {
                    "ftp"
                },
                self.host,
                self.port,
                self.path.trim_start_matches('/')
            ),
        }
    }
    pub fn validate(&self) -> Result<()> {
        ensure!(!self.name.trim().is_empty(), "请填写名称");
        for field in [
            &self.name,
            &self.host,
            &self.path,
            &self.user,
            &self.password,
            &self.domain,
        ] {
            ensure!(
                !field.chars().any(char::is_control),
                "输入中不能含有换行符或控制字符"
            );
        }
        if !self.share() {
            ensure!(
                self.drive.len() == 2
                    && self.drive.ends_with(':')
                    && self.drive.as_bytes()[0].is_ascii_uppercase(),
                "请选择有效盘符"
            );
        }
        if self.kind != Kind::Dav {
            ensure!(self.port > 0, "端口范围为 1 – 65535")
        }
        match self.kind {
            Kind::Dav => {
                self.dav_url()?;
                ensure!(
                    self.password.is_empty() || !self.user.is_empty(),
                    "请填写用户名"
                );
            }
            Kind::Smb | Kind::Ftp => {
                ensure!(
                    !self.host.is_empty()
                        && !self.host.contains([':', '/', '\\', '@', ' ', '?', '#'])
                        && url::Host::parse(&self.host).is_ok(),
                    "请输入主机名或 IPv4 地址，端口和目录请单独填写"
                );
                ensure!(
                    !self.path.split('/').any(|s| matches!(s, "." | "..")),
                    "请填写不含 . 或 .. 的远程目录"
                );
                if self.kind == Kind::Smb {
                    ensure!(
                        !self.path.trim_matches('/').is_empty(),
                        "请填写 SMB 共享名，可附带子目录"
                    );
                }
                ensure!(
                    !self.user.is_empty(),
                    "请填写用户名，FTP 匿名登录可填 anonymous"
                );
            }
            Kind::Share => {
                ensure!(
                    self.host
                        .parse::<Ipv4Addr>()
                        .is_ok_and(|ip| ip.is_private() || ip == Ipv4Addr::LOCALHOST),
                    "请选择本机或局域网 IPv4 地址"
                );
                ensure!(
                    Path::new(&self.path).is_absolute()
                        && self.path.as_bytes().get(1) == Some(&b':'),
                    "请选择本地文件夹"
                );
                ensure!(
                    !self.user.is_empty() && !self.user.contains(':'),
                    "分享需要用户名，且不能包含冒号"
                );
                ensure!(
                    self.password.chars().count() >= 8,
                    "请设置至少 8 位分享密码"
                );
            }
        }
        Ok(())
    }
}

fn dpapi(data: &mut [u8], encrypt: bool) -> Result<Vec<u8>> {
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

pub fn data_dir() -> Result<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("LOCALAPPDATA").context("无法定位本地数据目录")?)
        .join("RLink");
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

pub fn load(dir: &Path) -> Result<Vec<Profile>> {
    let file = dir.join("profiles.dat");
    if !file.try_exists()? {
        return Ok(vec![]);
    }
    let profiles: Vec<Profile> = serde_json::from_slice(&dpapi(&mut fs::read(file)?, false)?)?;
    for p in &profiles {
        p.validate()?
    }
    Ok(profiles)
}

pub fn save(dir: &Path, profiles: &[Profile]) -> Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    file.write_all(&dpapi(&mut serde_json::to_vec(profiles)?, true)?)?;
    file.as_file().sync_all()?;
    file.persist(dir.join("profiles.dat"))?;
    Ok(())
}
