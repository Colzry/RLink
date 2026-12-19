//! Read-only release discovery. Only the repository and the program version
//! are used by the HTTP client. No profile data is sent or downloaded code run.
use semver::Version;
use serde::Deserialize;
use std::{fs, io, path::Path, time::Duration};
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

pub const REPOSITORY: &str = "https://github.com/Colzry/RLink";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const RELEASES: &str = "https://api.github.com/repos/Colzry/RLink/releases?per_page=30";
const OPT_OUT: &str = "disable-update-checks";

#[derive(Deserialize)]
struct Release {
    draft: bool,
    prerelease: bool,
    tag_name: String,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Update {
    pub version: Version,
    tag: String,
}
impl Update {
    pub fn url(&self) -> String {
        // Only tags accepted by the SemVer parser can enter this URL.
        format!("{REPOSITORY}/releases/tag/{}", self.tag)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum CheckError {
    Network,
    Limited,
    Http(u16),
    Invalid,
}
pub type CheckResult = Result<Option<Update>, CheckError>;

fn select_release(bytes: &[u8], current: &Version) -> CheckResult {
    let releases: Vec<Release> = serde_json::from_slice(bytes).map_err(|_| CheckError::Invalid)?;
    Ok(releases
        .into_iter()
        .filter(|r| !r.draft && !r.prerelease)
        .filter_map(|r| {
            let tag = r.tag_name;
            let version = Version::parse(tag.strip_prefix(['v', 'V']).unwrap_or(&tag)).ok()?;
            (version.pre.is_empty() && version.cmp_precedence(current).is_gt())
                .then_some(Update { version, tag })
        })
        .max_by(|a, b| a.version.cmp_precedence(&b.version)))
}

pub fn check() -> CheckResult {
    let client: ureq::Agent = ureq::Agent::config_builder()
        .user_agent(concat!("RLink/", env!("CARGO_PKG_VERSION")))
        .tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::NativeTls)
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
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

#[derive(Debug, PartialEq, Eq)]
pub enum Status {
    Idle,
    Checking,
    Finished(CheckResult),
}

pub struct Checks {
    pub automatic: bool,
    pub status: Status,
    pub dismissed: bool,
}
impl Checks {
    pub fn load(dir: &Path) -> Self {
        // Missing marker means enabled. On access errors respect a possible opt-out.
        let automatic = matches!(dir.join(OPT_OUT).try_exists(), Ok(false));
        Self {
            automatic,
            status: Status::Idle,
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
        if (!manual && !self.automatic) || self.status == Status::Checking {
            return false;
        }
        self.status = Status::Checking;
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
}

#[cfg(test)]
mod tests {
    use super::*;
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
