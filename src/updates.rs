//! Release discovery and verified in-app download. Only the repository,
//! current version and platform asset name are sent. No profile data is sent.
use hex::FromHex;
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use subtle::ConstantTimeEq;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use url::Url;

pub const REPOSITORY: &str = "https://github.com/Colzry/RLink";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const RELEASES: &str = "https://api.github.com/repos/Colzry/RLink/releases?per_page=30";
const OPT_OUT: &str = "disable-update-checks";
const MAX_REDIRECTS: usize = 5;
const MAX_PACKAGE_BYTES: u64 = 128 * 1024 * 1024;
const ALLOWED_HOSTS: [&str; 3] = [
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
];

#[derive(Deserialize)]
struct Release {
    draft: bool,
    prerelease: bool,
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
struct Asset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    digest: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Package {
    pub name: String,
    pub url: String,
    pub size: u64,
    pub sha256: [u8; 32],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Update {
    pub version: Version,
    tag: String,
    body: String,
    assets: Vec<Asset>,
}
impl Update {
    pub fn url(&self) -> String {
        // Only tags accepted by the SemVer parser can enter this URL.
        format!("{REPOSITORY}/releases/tag/{}", self.tag)
    }
    pub fn package(&self, asset_name: &str) -> Result<Package, DownloadError> {
        if asset_name.is_empty()
            || matches!(asset_name, "." | "..")
            || asset_name.contains(['/', '\\'])
        {
            return Err(DownloadError::MissingAsset);
        }
        let asset = self
            .assets
            .iter()
            .find(|a| a.name == asset_name)
            .ok_or(DownloadError::MissingAsset)?;
        if !allowed_download_url(&asset.browser_download_url) {
            return Err(DownloadError::InvalidUrl);
        }
        if asset.size > MAX_PACKAGE_BYTES {
            return Err(DownloadError::TooLarge);
        }
        let sha256 = asset
            .digest
            .as_deref()
            .and_then(parse_api_digest)
            .or_else(|| parse_body_digest(&self.body, asset_name))
            .ok_or(DownloadError::MissingChecksum)?;
        Ok(Package {
            name: asset.name.clone(),
            url: asset.browser_download_url.clone(),
            size: asset.size,
            sha256,
        })
    }
}

fn parse_api_digest(value: &str) -> Option<[u8; 32]> {
    let hex = value.strip_prefix("sha256:")?;
    <[u8; 32]>::from_hex(hex).ok()
}

fn parse_body_digest(body: &str, asset_name: &str) -> Option<[u8; 32]> {
    let mut in_section = false;
    for line in body.lines() {
        let trimmed = line.trim();
        if let Some(heading) = trimmed.strip_prefix("## ") {
            in_section = heading.trim().eq_ignore_ascii_case("SHA-256");
            continue;
        }
        if !in_section {
            continue;
        }
        if let Some((hash, name)) = trimmed
            .split_once("  ")
            .or_else(|| trimmed.split_once(" *"))
            && name.trim() == asset_name
            && let Ok(bytes) = <[u8; 32]>::from_hex(hash.trim())
        {
            return Some(bytes);
        }
    }
    None
}

fn allowed_download_url(raw: &str) -> bool {
    let Ok(url) = Url::parse(raw) else {
        return false;
    };
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url
            .host_str()
            .is_some_and(|h| ALLOWED_HOSTS.iter().any(|ok| h.eq_ignore_ascii_case(ok)))
}

#[derive(Debug, PartialEq, Eq)]
pub enum CheckError {
    Network,
    Limited,
    Http(u16),
    Invalid,
}
pub type CheckResult = Result<Option<Update>, CheckError>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DownloadError {
    MissingAsset,
    MissingChecksum,
    InvalidUrl,
    TooLarge,
    Network,
    Limited,
    Http(u16),
    Checksum,
    Io,
}

fn select_release(bytes: &[u8], current: &Version) -> CheckResult {
    let releases: Vec<Release> = serde_json::from_slice(bytes).map_err(|_| CheckError::Invalid)?;
    Ok(releases
        .into_iter()
        .filter(|r| !r.draft && !r.prerelease)
        .filter_map(|r| {
            let tag = r.tag_name;
            let version = Version::parse(tag.strip_prefix(['v', 'V']).unwrap_or(&tag)).ok()?;
            (version.pre.is_empty() && version.cmp_precedence(current).is_gt()).then_some(Update {
                version,
                tag,
                body: r.body.unwrap_or_default(),
                assets: r.assets,
            })
        })
        .max_by(|a, b| a.version.cmp_precedence(&b.version)))
}

fn tls_config() -> TlsConfig {
    TlsConfig::builder()
        .provider(TlsProvider::NativeTls)
        .root_certs(RootCerts::PlatformVerifier)
        .build()
}

pub fn check() -> CheckResult {
    let client: ureq::Agent = ureq::Agent::config_builder()
        .user_agent(concat!("RLink/", env!("CARGO_PKG_VERSION")))
        .tls_config(tls_config())
        .timeout_global(Some(Duration::from_secs(12)))
        .http_status_as_error(false)
        .max_redirects(0)
        .build()
        .into();
    let mut response = client
        .get(RELEASES)
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|_| CheckError::Network)?;
    match response.status().as_u16() {
        200 => {}
        429 => return Err(CheckError::Limited),
        403 if response
            .headers()
            .get("x-ratelimit-remaining")
            .is_some_and(|v| v == "0") =>
        {
            return Err(CheckError::Limited);
        }
        code => return Err(CheckError::Http(code)),
    }
    let bytes = response
        .body_mut()
        .with_config()
        .limit(4 * 1024 * 1024)
        .read_to_vec()
        .map_err(|_| CheckError::Network)?;
    select_release(
        &bytes,
        &Version::parse(VERSION).expect("valid Cargo version"),
    )
}

pub fn download(
    package: &Package,
    dest_dir: &Path,
    mut on_progress: impl FnMut(u64, u64),
) -> Result<PathBuf, DownloadError> {
    let client: ureq::Agent = ureq::Agent::config_builder()
        .user_agent(concat!("RLink/", env!("CARGO_PKG_VERSION")))
        .tls_config(tls_config())
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_per_read(Some(Duration::from_secs(30)))
        .http_status_as_error(false)
        .max_redirects(0)
        .build()
        .into();
    download_with_agent(&client, package, dest_dir, true, &mut on_progress)
}

fn download_with_agent(
    client: &ureq::Agent,
    package: &Package,
    dest_dir: &Path,
    enforce_hosts: bool,
    on_progress: &mut impl FnMut(u64, u64),
) -> Result<PathBuf, DownloadError> {
    if enforce_hosts && !allowed_download_url(&package.url) {
        return Err(DownloadError::InvalidUrl);
    }
    if package.name.is_empty()
        || matches!(package.name.as_str(), "." | "..")
        || package.name.contains(['/', '\\'])
    {
        return Err(DownloadError::MissingAsset);
    }
    if package.size > MAX_PACKAGE_BYTES {
        return Err(DownloadError::TooLarge);
    }
    let mut url = package.url.clone();
    let response = {
        let mut hops = 0;
        loop {
            let res = client
                .get(&url)
                .header("Accept", "application/octet-stream")
                .call()
                .map_err(|_| DownloadError::Network)?;
            let code = res.status().as_u16();
            if matches!(code, 301 | 302 | 303 | 307 | 308) {
                if hops >= MAX_REDIRECTS {
                    return Err(DownloadError::Network);
                }
                let loc = res
                    .headers()
                    .get("location")
                    .and_then(|v| v.to_str().ok())
                    .ok_or(DownloadError::InvalidUrl)?;
                let next = Url::parse(&url)
                    .and_then(|base| base.join(loc))
                    .map_err(|_| DownloadError::InvalidUrl)?;
                if enforce_hosts && !allowed_download_url(next.as_str()) {
                    return Err(DownloadError::InvalidUrl);
                }
                url = next.into();
                hops += 1;
                continue;
            }
            break res;
        }
    };
    match response.status().as_u16() {
        200 => {}
        429 => return Err(DownloadError::Limited),
        403 if response
            .headers()
            .get("x-ratelimit-remaining")
            .is_some_and(|v| v == "0") =>
        {
            return Err(DownloadError::Limited);
        }
        code => return Err(DownloadError::Http(code)),
    }
    let total = if package.size > 0 {
        package.size
    } else {
        response
            .headers()
            .get("content-length")
            .and_then(|v| v.to_str().ok()?.parse::<u64>().ok())
            .unwrap_or(0)
    };
    if total > MAX_PACKAGE_BYTES {
        return Err(DownloadError::TooLarge);
    }

    fs::create_dir_all(dest_dir).map_err(|_| DownloadError::Io)?;
    let mut temp = tempfile::NamedTempFile::new_in(dest_dir).map_err(|_| DownloadError::Io)?;
    let mut reader = response.into_body().into_reader();
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut received = 0u64;
    let mut last_report = Instant::now();
    on_progress(0, total);
    loop {
        let n = match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(DownloadError::Network),
        };
        received = received.saturating_add(n as u64);
        if received > MAX_PACKAGE_BYTES || (package.size > 0 && received > package.size) {
            return Err(DownloadError::TooLarge);
        }
        hasher.update(&buf[..n]);
        temp.write_all(&buf[..n]).map_err(|_| DownloadError::Io)?;
        if last_report.elapsed() >= Duration::from_millis(120) {
            on_progress(received, total);
            last_report = Instant::now();
        }
    }
    if package.size > 0 && received != package.size {
        return Err(DownloadError::Checksum);
    }
    let digest = hasher.finalize();
    if digest.as_slice().ct_eq(&package.sha256).unwrap_u8() != 1 {
        return Err(DownloadError::Checksum);
    }
    temp.as_file().sync_all().map_err(|_| DownloadError::Io)?;
    let dest = dest_dir.join(&package.name);
    temp.persist(&dest).map_err(|_| DownloadError::Io)?;
    on_progress(received, received);
    Ok(dest)
}

#[derive(Debug, PartialEq, Eq)]
pub enum Status {
    Idle,
    Checking,
    Finished(CheckResult),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DownloadStatus {
    Idle,
    Downloading { received: u64, total: u64 },
    Ready(PathBuf),
    Failed(DownloadError),
}

pub struct Checks {
    pub automatic: bool,
    pub status: Status,
    pub download: DownloadStatus,
    pub dismissed: bool,
}
impl Checks {
    pub fn load(dir: &Path) -> Self {
        // Missing marker means enabled. On access errors respect a possible opt-out.
        let automatic = matches!(dir.join(OPT_OUT).try_exists(), Ok(false));
        Self {
            automatic,
            status: Status::Idle,
            download: DownloadStatus::Idle,
            dismissed: false,
        }
    }
    pub fn set_automatic(&mut self, dir: &Path, enabled: bool) -> io::Result<()> {
        let path = dir.join(OPT_OUT);
        if enabled {
            match fs::remove_file(path) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
        } else {
            fs::write(path, b"")?;
        }
        self.automatic = enabled;
        Ok(())
    }
    pub fn begin(&mut self, manual: bool) -> bool {
        if (!manual && !self.automatic)
            || self.status == Status::Checking
            || matches!(self.download, DownloadStatus::Downloading { .. })
        {
            return false;
        }
        self.status = Status::Checking;
        self.download = DownloadStatus::Idle;
        self.dismissed = false;
        true
    }
    pub fn available(&self) -> Option<&Update> {
        if let Status::Finished(Ok(Some(update))) = &self.status {
            Some(update)
        } else {
            None
        }
    }
    pub fn ready_package(&self) -> Option<&Path> {
        if let DownloadStatus::Ready(path) = &self.download {
            Some(path.as_path())
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;

    #[test]
    fn prefers_highest_stable_semver() {
        let current = Version::new(0, 1, 0);
        let response = br#"[
            {"tag_name":"v0.1.2","draft":false,"prerelease":false},
            {"tag_name":"0.1.10","draft":false,"prerelease":false},
            {"tag_name":"v0.4.0-rc.1","draft":false,"prerelease":false},
            {"tag_name":"v1.0.0","draft":true,"prerelease":false},
            {"tag_name":"v0.5.0","draft":false,"prerelease":true},
            {"tag_name":"v2.0.0/other","draft":false,"prerelease":false}
        ]"#;
        let found = select_release(response, &current).unwrap().unwrap();
        assert_eq!(
            found.url(),
            "https://github.com/Colzry/RLink/releases/tag/0.1.10"
        );
        assert_eq!(select_release(response, &found.version), Ok(None));
        assert_eq!(select_release(b"[]", &current), Ok(None));
        assert_eq!(select_release(b"{}", &current), Err(CheckError::Invalid));
        assert_eq!(
            select_release(
                br#"[{"tag_name":"v0.1.0+build","draft":false,"prerelease":false}]"#,
                &current
            ),
            Ok(None)
        );
    }

    #[test]
    fn parses_api_and_body_checksums_and_rejects_untrusted_urls() {
        let data = b"rlink-binary";
        let hash = hex::encode(Sha256::digest(data));
        let mut expected = [0u8; 32];
        expected.copy_from_slice(&Sha256::digest(data));
        let response = format!(
            r#"[{{
                "tag_name":"v0.2.0",
                "draft":false,
                "prerelease":false,
                "body":"Release notes\n\n## SHA-256\n\n    {hash}  RLink-0.2.0-x64.msi\n",
                "assets":[
                    {{"name":"RLink.exe","browser_download_url":"https://github.com/Colzry/RLink/releases/download/v0.2.0/RLink.exe","size":12,"digest":"sha256:{hash}"}},
                    {{"name":"RLink-0.2.0-x64.msi","browser_download_url":"https://objects.githubusercontent.com/rlink/RLink-0.2.0-x64.msi","size":12}},
                    {{"name":"evil.exe","browser_download_url":"https://evil.example/evil.exe","size":12,"digest":"sha256:{hash}"}},
                    {{"name":"http.exe","browser_download_url":"http://github.com/Colzry/RLink/releases/download/v0.2.0/RLink.exe","size":12,"digest":"sha256:{hash}"}},
                    {{"name":"nocsum.exe","browser_download_url":"https://github.com/Colzry/RLink/releases/download/v0.2.0/nocsum.exe","size":12}}
                ]
            }}]"#
        );
        let update = select_release(response.as_bytes(), &Version::new(0, 1, 1))
            .unwrap()
            .unwrap();
        let exe = update.package("RLink.exe").unwrap();
        assert_eq!(exe.sha256, expected);
        let msi = update.package("RLink-0.2.0-x64.msi").unwrap();
        assert_eq!(msi.sha256, expected);
        assert_eq!(update.package("missing.exe"), Err(DownloadError::MissingAsset));
        assert_eq!(update.package("evil.exe"), Err(DownloadError::InvalidUrl));
        assert_eq!(update.package("http.exe"), Err(DownloadError::InvalidUrl));
        assert_eq!(
            update.package("nocsum.exe"),
            Err(DownloadError::MissingChecksum)
        );
        assert!(allowed_download_url(
            "https://release-assets.githubusercontent.com/file"
        ));
        assert!(!allowed_download_url("https://user:pass@github.com/file"));
        assert!(!allowed_download_url("https://github.com.evil.com/file"));
    }

    #[test]
    fn downloads_verifies_follows_redirect_and_rejects_bad_checksum() -> io::Result<()> {
        let payload = b"0123456789abcdef-rlink-package".to_vec();
        let mut good_hash = [0u8; 32];
        good_hash.copy_from_slice(&Sha256::digest(&payload));
        let bad_hash = [0xAA; 32];

        let listener = TcpListener::bind("127.0.0.1:0")?;
        let addr = listener.local_addr()?;
        let body = payload.clone();
        let server = thread::spawn(move || {
            for idx in 0..3 {
                let (mut sock, _) = listener.accept().unwrap();
                let mut req = [0u8; 1024];
                let _ = sock.read(&mut req);
                if idx == 0 {
                    let _ = write!(
                        sock,
                        "HTTP/1.1 302 Found\r\nLocation: /real\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    );
                } else {
                    let _ = write!(
                        sock,
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = sock.write_all(&body);
                }
            }
        });

        let client: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .max_redirects(0)
            .build()
            .into();
        let tmp = tempfile::tempdir()?;
        let good = Package {
            name: "RLink.exe".into(),
            url: format!("http://{addr}/start"),
            size: payload.len() as u64,
            sha256: good_hash,
        };
        let mut seen_total = 0;
        let path = download_with_agent(&client, &good, tmp.path(), false, &mut |r, t| {
            assert!(r <= t || t == 0);
            seen_total = t;
        })
        .unwrap();
        assert_eq!(seen_total, payload.len() as u64);
        assert_eq!(fs::read(&path)?, payload);

        let bad_dir = tmp.path().join("bad");
        let bad = Package {
            sha256: bad_hash,
            ..good.clone()
        };
        assert_eq!(
            download_with_agent(&client, &bad, &bad_dir, false, &mut |_, _| {}),
            Err(DownloadError::Checksum)
        );
        assert!(!bad_dir.join("RLink.exe").exists());
        server.join().unwrap();

        // Enforce host allowlist on the public path.
        assert_eq!(
            download_with_agent(&client, &good, tmp.path(), true, &mut |_, _| {}),
            Err(DownloadError::InvalidUrl)
        );
        Ok(())
    }

    #[test]
    fn default_on_opt_out_persists_and_manual_checks_work() -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path();
        let mut checks = Checks::load(dir);
        assert!(checks.begin(false));
        assert!(!checks.begin(true));
        checks.set_automatic(dir, false)?;
        let mut checks = Checks::load(dir);
        assert!(!checks.begin(false));
        assert!(checks.begin(true));
        checks.set_automatic(dir, true)?;
        assert!(Checks::load(dir).begin(false));
        Ok(())
    }

    #[test]
    #[ignore = "Uses the public GitHub Releases API"]
    fn github_releases() {
        println!("Stable update: {:?}", check().unwrap());
    }
}
