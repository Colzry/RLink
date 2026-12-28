//! Managed external OpenList process & verified binary downloader.
//! RLink does not embed or link OpenList (AGPL-3.0) source code; it only
//! manages an unmodified external `openlist` executable via its CLI and local
//! WebDAV endpoint on 127.0.0.1.
use crate::{i18n as lang, model::Profile};
use anyhow::{Context, Result, ensure};
use hex::FromHex;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    net::{Ipv4Addr, SocketAddrV4, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Mutex, OnceLock},
    thread,
    time::{Duration, Instant},
};
use subtle::ConstantTimeEq;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use url::Url;

const LATEST_RELEASE_URL: &str =
    "https://api.github.com/repos/OpenListTeam/OpenList/releases/latest";
const ALLOWED_HOSTS: [&str; 3] = [
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
];
const MAX_ARCHIVE_BYTES: u64 = 128 * 1024 * 1024;
const MAX_REDIRECTS: usize = 5;
const START_TIMEOUT: Duration = Duration::from_secs(20);
const PASSWORD_INIT_MARKER: &str = ".password-init";
const VERSION_FILE: &str = "version.txt";

#[cfg(windows)]
const BINARY_NAME: &str = "openlist.exe";
#[cfg(unix)]
const BINARY_NAME: &str = "openlist";

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    digest: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ReleaseAsset {
    tag: String,
    name: String,
    url: String,
    size: u64,
    sha256: [u8; 32],
}

pub enum DownloadProgress {
    Checking,
    Downloading { received: u64, total: u64 },
    Extracting,
}

fn asset_name_for(os: &str, arch: &str) -> Option<&'static str> {
    match (os, arch) {
        ("windows", "x86_64") => Some("openlist-windows-amd64.zip"),
        ("windows", "aarch64") => Some("openlist-windows-arm64.zip"),
        ("linux", "x86_64") => Some("openlist-linux-amd64.tar.gz"),
        ("linux", "aarch64") => Some("openlist-linux-arm64.tar.gz"),
        ("macos", "x86_64") => Some("openlist-darwin-amd64.tar.gz"),
        ("macos", "aarch64") => Some("openlist-darwin-arm64.tar.gz"),
        _ => None,
    }
}

fn parse_sha256_digest(value: &str) -> Option<[u8; 32]> {
    let hex = value.strip_prefix("sha256:")?;
    <[u8; 32]>::from_hex(hex).ok()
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

fn select_asset(bytes: &[u8], asset_name: &str) -> Result<ReleaseAsset> {
    let release: Release = serde_json::from_slice(bytes).context(lang::update_invalid())?;
    ensure!(
        !release.draft && !release.prerelease,
        lang::openlist_asset_missing()
    );
    let tag = release.tag_name.trim();
    ensure!(
        !tag.is_empty() && !tag.chars().any(char::is_control),
        lang::update_invalid()
    );
    let asset = release
        .assets
        .into_iter()
        .find(|a| a.name == asset_name)
        .context(lang::openlist_asset_missing())?;
    ensure!(
        allowed_download_url(&asset.browser_download_url),
        lang::update_invalid_url()
    );
    ensure!(asset.size <= MAX_ARCHIVE_BYTES, lang::update_too_large());
    let sha256 = asset
        .digest
        .as_deref()
        .and_then(parse_sha256_digest)
        .context(lang::update_missing_checksum())?;
    Ok(ReleaseAsset {
        tag: tag.to_owned(),
        name: asset.name,
        url: asset.browser_download_url,
        size: asset.size,
        sha256,
    })
}

pub fn root_dir(base_dir: &Path) -> PathBuf {
    base_dir.join("openlist")
}

pub fn default_bin(base_dir: &Path) -> PathBuf {
    root_dir(base_dir).join("bin").join(BINARY_NAME)
}

pub fn data_dir(base_dir: &Path) -> PathBuf {
    root_dir(base_dir).join("data")
}

pub fn installed_version(base_dir: &Path) -> Option<String> {
    let bin = default_bin(base_dir);
    if !fs::metadata(&bin).is_ok_and(|m| m.is_file()) {
        return None;
    }
    let version = fs::read_to_string(root_dir(base_dir).join(VERSION_FILE))
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());
    Some(version.unwrap_or_else(|| "local".into()))
}

pub fn resolve_bin(profile: &Profile, base_dir: &Path) -> Result<PathBuf> {
    let candidate = if profile.openlist_bin.trim().is_empty() {
        default_bin(base_dir)
    } else {
        PathBuf::from(profile.openlist_bin.trim())
    };
    ensure!(
        fs::metadata(&candidate).is_ok_and(|m| m.is_file()),
        lang::openlist_bin_missing()
    );
    Ok(candidate)
}

fn tls_config() -> TlsConfig {
    TlsConfig::builder()
        .provider(TlsProvider::NativeTls)
        .root_certs(RootCerts::PlatformVerifier)
        .build()
}

fn http_agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .user_agent(concat!("RLink/", env!("CARGO_PKG_VERSION")))
        .tls_config(tls_config())
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_per_read(Some(Duration::from_secs(30)))
        .http_status_as_error(false)
        .max_redirects(0)
        .build()
        .into()
}

fn hide_console(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    #[cfg(not(windows))]
    let _ = cmd;
}

fn tar_program() -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(root) = std::env::var_os("SystemRoot") {
            let candidate = PathBuf::from(root).join(r"System32\tar.exe");
            if candidate.is_file() {
                return candidate;
            }
        }
        PathBuf::from("tar.exe")
    }
    #[cfg(unix)]
    {
        PathBuf::from("tar")
    }
}

fn download_archive(
    client: &ureq::Agent,
    asset: &ReleaseAsset,
    dest_dir: &Path,
    enforce_hosts: bool,
    on_progress: &mut impl FnMut(DownloadProgress),
) -> Result<PathBuf> {
    if enforce_hosts {
        ensure!(allowed_download_url(&asset.url), lang::update_invalid_url());
    }
    ensure!(asset.size <= MAX_ARCHIVE_BYTES, lang::update_too_large());
    let mut url = asset.url.clone();
    let response = {
        let mut hops = 0;
        loop {
            let res = client
                .get(&url)
                .header("Accept", "application/octet-stream")
                .call()
                .context(lang::update_network())?;
            let code = res.status().as_u16();
            if matches!(code, 301 | 302 | 303 | 307 | 308) {
                ensure!(hops < MAX_REDIRECTS, lang::update_network());
                let loc = res
                    .headers()
                    .get("location")
                    .and_then(|v| v.to_str().ok())
                    .context(lang::update_invalid_url())?;
                let next = Url::parse(&url)
                    .and_then(|base| base.join(loc))
                    .context(lang::update_invalid_url())?;
                if enforce_hosts {
                    ensure!(
                        allowed_download_url(next.as_str()),
                        lang::update_invalid_url()
                    );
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
        429 => anyhow::bail!(lang::update_limited()),
        403 if response
            .headers()
            .get("x-ratelimit-remaining")
            .is_some_and(|v| v == "0") =>
        {
            anyhow::bail!(lang::update_limited());
        }
        code => anyhow::bail!(lang::update_download_http(code)),
    }
    let total = if asset.size > 0 {
        asset.size
    } else {
        response
            .headers()
            .get("content-length")
            .and_then(|v| v.to_str().ok()?.parse::<u64>().ok())
            .unwrap_or(0)
    };
    ensure!(total <= MAX_ARCHIVE_BYTES, lang::update_too_large());

    let archive_path = dest_dir.join(&asset.name);
    let mut temp = tempfile::NamedTempFile::new_in(dest_dir).context(lang::update_io_failed())?;
    let mut reader = response.into_body().into_reader();
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut received = 0u64;
    let mut last_report = Instant::now();
    on_progress(DownloadProgress::Downloading { received: 0, total });
    loop {
        let n = match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => anyhow::bail!(lang::update_network()),
        };
        received = received.saturating_add(n as u64);
        ensure!(
            received <= MAX_ARCHIVE_BYTES && (asset.size == 0 || received <= asset.size),
            lang::update_too_large()
        );
        hasher.update(&buf[..n]);
        temp.write_all(&buf[..n]).context(lang::update_io_failed())?;
        if last_report.elapsed() >= Duration::from_millis(120) {
            on_progress(DownloadProgress::Downloading { received, total });
            last_report = Instant::now();
        }
    }
    ensure!(
        asset.size == 0 || received == asset.size,
        lang::update_checksum_failed()
    );
    let digest = hasher.finalize();
    ensure!(
        digest.as_slice().ct_eq(&asset.sha256).unwrap_u8() == 1,
        lang::update_checksum_failed()
    );
    temp.as_file().sync_all().context(lang::update_io_failed())?;
    temp.persist(&archive_path)
        .context(lang::update_io_failed())?;
    on_progress(DownloadProgress::Downloading {
        received,
        total: received,
    });
    Ok(archive_path)
}

fn find_extracted_binary(dir: &Path, depth: usize) -> Option<PathBuf> {
    if depth > 2 {
        return None;
    }
    for entry in fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        let ft = meta.file_type();
        if ft.is_symlink() {
            continue;
        }
        if ft.is_file()
            && path
                .file_name()
                .is_some_and(|n| n == BINARY_NAME || n.eq_ignore_ascii_case(BINARY_NAME))
        {
            return Some(path);
        }
        if ft.is_dir()
            && let Some(found) = find_extracted_binary(&path, depth + 1)
        {
            return Some(found);
        }
    }
    None
}

fn extract_binary(archive: &Path, extract_dir: &Path, dest_bin: &Path) -> Result<()> {
    fs::create_dir_all(extract_dir)?;
    let mut cmd = Command::new(tar_program());
    hide_console(&mut cmd);
    let output = cmd
        .arg("-xf")
        .arg(archive)
        .arg("-C")
        .arg(extract_dir)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .context(lang::openlist_extract_failed())?;
    ensure!(output.status.success(), lang::openlist_extract_failed());
    let found = find_extracted_binary(extract_dir, 0).context(lang::openlist_extract_failed())?;
    let bin_dir = dest_bin.parent().context(lang::update_io_failed())?;
    fs::create_dir_all(bin_dir).context(lang::update_io_failed())?;
    let mut temp = tempfile::NamedTempFile::new_in(bin_dir).context(lang::update_io_failed())?;
    let mut src = File::open(&found).context(lang::update_io_failed())?;
    io::copy(&mut src, &mut temp).context(lang::update_io_failed())?;
    temp.as_file().sync_all().context(lang::update_io_failed())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        temp.as_file()
            .set_permissions(fs::Permissions::from_mode(0o755))
            .context(lang::update_io_failed())?;
    }
    temp.persist(dest_bin).context(lang::update_io_failed())?;
    Ok(())
}

pub fn download_latest(
    base_dir: &Path,
    mut on_progress: impl FnMut(DownloadProgress),
) -> Result<String> {
    ensure!(!is_running(), lang::openlist_running());
    let asset_name = asset_name_for(std::env::consts::OS, std::env::consts::ARCH)
        .context(lang::openlist_asset_missing())?;
    on_progress(DownloadProgress::Checking);
    let client = http_agent();
    let mut response = client
        .get(LATEST_RELEASE_URL)
        .header("Accept", "application/vnd.github+json")
        .call()
        .context(lang::update_network())?;
    match response.status().as_u16() {
        200 => {}
        429 => anyhow::bail!(lang::update_limited()),
        403 if response
            .headers()
            .get("x-ratelimit-remaining")
            .is_some_and(|v| v == "0") =>
        {
            anyhow::bail!(lang::update_limited());
        }
        code => anyhow::bail!(lang::update_http(code)),
    }
    let bytes = response
        .body_mut()
        .with_config()
        .limit(4 * 1024 * 1024)
        .read_to_vec()
        .context(lang::update_network())?;
    let asset = select_asset(&bytes, asset_name)?;
    let root = root_dir(base_dir);
    fs::create_dir_all(&root).context(lang::update_io_failed())?;
    let work = tempfile::tempdir_in(&root).context(lang::update_io_failed())?;
    let archive = download_archive(&client, &asset, work.path(), true, &mut on_progress)?;
    on_progress(DownloadProgress::Extracting);
    ensure!(!is_running(), lang::openlist_running());
    extract_binary(&archive, &work.path().join("extract"), &default_bin(base_dir))?;
    let mut vtmp = tempfile::NamedTempFile::new_in(&root).context(lang::update_io_failed())?;
    vtmp.write_all(asset.tag.as_bytes())
        .context(lang::update_io_failed())?;
    vtmp.as_file().sync_all().context(lang::update_io_failed())?;
    vtmp.persist(root.join(VERSION_FILE))
        .context(lang::update_io_failed())?;
    Ok(asset.tag)
}

fn ensure_private_dir(dir: &Path) -> Result<()> {
    fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

// Force OpenList to bind strictly to 127.0.0.1 while preserving other keys.
pub(crate) fn ensure_config(data_dir: &Path, port: u16) -> Result<()> {
    ensure_private_dir(data_dir)?;
    let path = data_dir.join("config.json");
    let mut config: Value = match fs::read_to_string(&path) {
        Ok(raw) => serde_json::from_str(&raw).unwrap_or_else(|_| json!({})),
        Err(e) if e.kind() == io::ErrorKind::NotFound => json!({}),
        Err(e) => return Err(e.into()),
    };
    if !config.is_object() {
        config = json!({});
    }
    let root = config.as_object_mut().unwrap();
    let scheme = root.entry("scheme").or_insert_with(|| json!({}));
    if !scheme.is_object() {
        *scheme = json!({});
    }
    let scheme = scheme.as_object_mut().unwrap();
    scheme.insert("address".into(), json!("127.0.0.1"));
    scheme.insert("http_port".into(), json!(port));
    scheme.insert("https_port".into(), json!(-1));
    scheme.insert("force_https".into(), json!(false));

    let mut temp = tempfile::NamedTempFile::new_in(data_dir)?;
    serde_json::to_writer_pretty(&mut temp, &config)?;
    temp.as_file().sync_all()?;
    temp.persist(&path)?;
    Ok(())
}

fn needs_password_init(data_dir: &Path) -> Result<bool> {
    Ok(!data_dir.join(PASSWORD_INIT_MARKER).try_exists()?
        && !data_dir.join("data.db").try_exists()?)
}

struct Running {
    child: Child,
    data_dir: PathBuf,
    port: u16,
    refs: usize,
}

impl Running {
    fn stop(mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn manager() -> &'static Mutex<Option<Running>> {
    static STATE: OnceLock<Mutex<Option<Running>>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(None))
}

pub fn is_running() -> bool {
    let mut guard = manager().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(running) = guard.as_mut() {
        if matches!(running.child.try_wait(), Ok(None)) {
            return true;
        }
        *guard = None;
    }
    false
}

pub struct Lease {
    data_dir: PathBuf,
}

impl Drop for Lease {
    fn drop(&mut self) {
        let stopped = {
            let mut guard = manager().lock().unwrap_or_else(|e| e.into_inner());
            if let Some(running) = guard.as_mut()
                && running.data_dir == self.data_dir
            {
                running.refs = running.refs.saturating_sub(1);
                if running.refs == 0 {
                    guard.take()
                } else {
                    None
                }
            } else {
                None
            }
        };
        if let Some(running) = stopped {
            running.stop();
        }
    }
}

fn wait_ready(child: &mut Child, port: u16) -> Result<()> {
    let addr = SocketAddrV4::new(Ipv4Addr::LOCALHOST, port);
    let deadline = Instant::now() + START_TIMEOUT;
    loop {
        if let Some(_status) = child.try_wait().context(lang::openlist_start_failed())? {
            anyhow::bail!(lang::openlist_start_failed());
        }
        if TcpStream::connect_timeout(&addr.into(), Duration::from_millis(150)).is_ok() {
            return Ok(());
        }
        ensure!(Instant::now() < deadline, lang::openlist_start_failed());
        thread::sleep(Duration::from_millis(100));
    }
}

pub fn acquire(profile: &Profile, base_dir: &Path) -> Result<Lease> {
    let dir = data_dir(base_dir);
    let mut guard = manager().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(running) = guard.as_mut() {
        if matches!(running.child.try_wait(), Ok(None)) && running.data_dir == dir {
            ensure!(
                running.port == profile.port,
                lang::openlist_port_mismatch(running.port)
            );
            running.refs += 1;
            return Ok(Lease { data_dir: dir });
        }
        if let Some(stale) = guard.take() {
            stale.stop();
        }
    }

    let bin = resolve_bin(profile, base_dir)?;
    ensure_config(&dir, profile.port)?;
    let first_init = needs_password_init(&dir)?;

    let log_path = root_dir(base_dir).join("openlist.log");
    let log_err = File::create(&log_path).ok();
    // On first init OpenList prints the initial admin password to stdout, so
    // discard stdout rather than persisting credentials to openlist.log.
    let log_out = (!first_init)
        .then(|| log_err.as_ref().and_then(|f| f.try_clone().ok()))
        .flatten();
    let mut cmd = Command::new(&bin);
    hide_console(&mut cmd);
    cmd.arg("--data")
        .arg(&dir)
        .arg("server")
        .env("OPENLIST_ADDR", "127.0.0.1")
        .env("OPENLIST_HTTP_PORT", profile.port.to_string())
        .current_dir(root_dir(base_dir))
        .stdin(Stdio::null())
        .stdout(log_out.map_or_else(Stdio::null, Stdio::from))
        .stderr(log_err.map_or_else(Stdio::null, Stdio::from));
    if first_init {
        // OpenList v4.2 only seeds the admin user row during `server` startup;
        // running `admin set` before first boot fails silently with exit code 0.
        cmd.env("OPENLIST_ADMIN_PASSWORD", &profile.password);
    }
    let mut child = cmd.spawn().context(lang::openlist_start_failed())?;
    if let Err(err) = wait_ready(&mut child, profile.port) {
        let _ = child.kill();
        let _ = child.wait();
        return Err(err);
    }
    if first_init {
        let _ = fs::write(dir.join(PASSWORD_INIT_MARKER), b"1");
    }
    *guard = Some(Running {
        child,
        data_dir: dir.clone(),
        port: profile.port,
        refs: 1,
    });
    Ok(Lease { data_dir: dir })
}

pub(crate) fn no_storages_configured(profile: &Profile) -> bool {
    let Ok(base) = profile.admin_url() else {
        return false;
    };
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .proxy(None)
        .timeout_global(Some(Duration::from_secs(3)))
        .http_status_as_error(false)
        .max_redirects(0)
        .build()
        .into();
    let body = match serde_json::to_string(&json!({
        "username": profile.user,
        "password": profile.password,
    })) {
        Ok(body) => body,
        Err(_) => return false,
    };
    let Ok(mut login) = agent
        .post(format!("{base}api/auth/login"))
        .header("Content-Type", "application/json")
        .send(body)
    else {
        return false;
    };
    let Ok(login_json) = login
        .body_mut()
        .with_config()
        .limit(64 * 1024)
        .read_to_vec()
        .map_err(|_| ())
        .and_then(|b| serde_json::from_slice::<Value>(&b).map_err(|_| ()))
    else {
        return false;
    };
    let Some(token) = login_json
        .get("data")
        .and_then(|d| d.get("token"))
        .and_then(Value::as_str)
    else {
        return false;
    };
    let Ok(mut list) = agent
        .get(format!("{base}api/admin/storage/list"))
        .header("Authorization", token)
        .call()
    else {
        return false;
    };
    let Ok(list_json) = list
        .body_mut()
        .with_config()
        .limit(64 * 1024)
        .read_to_vec()
        .map_err(|_| ())
        .and_then(|b| serde_json::from_slice::<Value>(&b).map_err(|_| ()))
    else {
        return false;
    };
    list_json.get("code").and_then(Value::as_i64) == Some(200)
        && list_json
            .get("data")
            .and_then(|d| d.get("total"))
            .and_then(Value::as_i64)
            == Some(0)
}

pub fn generate_password() -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let mut raw = [0u8; 20];
    getrandom::fill(&mut raw).expect("system RNG");
    raw.iter()
        .map(|b| ALPHABET[(*b as usize) % ALPHABET.len()] as char)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_supported_targets() {
        assert_eq!(
            asset_name_for("windows", "x86_64"),
            Some("openlist-windows-amd64.zip")
        );
        assert_eq!(
            asset_name_for("windows", "aarch64"),
            Some("openlist-windows-arm64.zip")
        );
        assert_eq!(
            asset_name_for("linux", "x86_64"),
            Some("openlist-linux-amd64.tar.gz")
        );
        assert_eq!(
            asset_name_for("macos", "aarch64"),
            Some("openlist-darwin-arm64.tar.gz")
        );
        assert_eq!(asset_name_for("freebsd", "x86_64"), None);
    }

    #[test]
    fn validates_release_digest_and_hosts() {
        let hash = hex::encode(Sha256::digest(b"openlist-archive"));
        let json = format!(
            r#"{{
                "tag_name":"v4.2.10",
                "draft":false,
                "prerelease":false,
                "assets":[
                    {{"name":"openlist-windows-amd64.zip","browser_download_url":"https://github.com/OpenListTeam/OpenList/releases/download/v4.2.10/openlist-windows-amd64.zip","size":16,"digest":"sha256:{hash}"}},
                    {{"name":"evil.zip","browser_download_url":"https://evil.example/evil.zip","size":16,"digest":"sha256:{hash}"}},
                    {{"name":"nocsum.zip","browser_download_url":"https://github.com/OpenListTeam/OpenList/releases/download/v4.2.10/nocsum.zip","size":16}}
                ]
            }}"#
        );
        let asset = select_asset(json.as_bytes(), "openlist-windows-amd64.zip").unwrap();
        assert_eq!(asset.tag, "v4.2.10");
        assert!(select_asset(json.as_bytes(), "evil.zip").is_err());
        assert!(select_asset(json.as_bytes(), "nocsum.zip").is_err());
        assert!(allowed_download_url(
            "https://release-assets.githubusercontent.com/openlist.zip"
        ));
        assert!(!allowed_download_url("http://github.com/openlist.zip"));
        assert!(!allowed_download_url("https://user:pass@github.com/a.zip"));
        assert!(!allowed_download_url("https://github.com.evil.org/a.zip"));
    }

    #[test]
    fn config_forces_loopback_and_preserves_other_fields() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let data = dir.path().join("data");
        fs::create_dir_all(&data)?;
        fs::write(
            data.join("config.json"),
            r#"{"jwt_secret":"keep-me","scheme":{"address":"0.0.0.0","http_port":9999,"https_port":8443,"force_https":true}}"#,
        )?;
        ensure_config(&data, 5244)?;
        let saved: Value = serde_json::from_str(&fs::read_to_string(data.join("config.json"))?)?;
        assert_eq!(saved["jwt_secret"], "keep-me");
        assert_eq!(saved["scheme"]["address"], "127.0.0.1");
        assert_eq!(saved["scheme"]["http_port"], 5244);
        assert_eq!(saved["scheme"]["https_port"], -1);
        assert_eq!(saved["scheme"]["force_https"], false);
        Ok(())
    }

    #[test]
    fn generates_alphanumeric_password() {
        let pw = generate_password();
        assert_eq!(pw.len(), 20);
        assert!(pw.chars().all(|c| c.is_ascii_alphanumeric()));
    }
}
