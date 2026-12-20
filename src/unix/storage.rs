use crate::{i18n as lang, model::Profile};
use anyhow::{Context, Result, ensure};
use chacha20poly1305::{
    XChaCha20Poly1305, XNonce,
    aead::{Aead, KeyInit},
};
use std::{
    env, fs,
    os::unix::fs::{DirBuilderExt, MetadataExt},
    path::{Path, PathBuf},
};

pub fn data_dir() -> Result<PathBuf> {
    let home = env::home_dir().context(lang::data_missing())?;
    #[cfg(target_os = "linux")]
    let dir = env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home.join(".local/share"))
        .join("rlink");
    #[cfg(target_os = "macos")]
    let dir = home.join("Library/Application Support/RLink");
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)?;
    Ok(dir)
}

pub fn valid_folder(folder: &str) -> bool {
    let p = Path::new(folder);
    p.is_absolute()
        && p.file_name().is_some()
        && !folder.chars().any(char::is_control)
        && !folder.split('/').any(|s| matches!(s, ".." | "."))
}

pub fn drive_used(folder: &str) -> bool {
    let p = Path::new(folder.trim_end_matches('/'));
    if !valid_folder(folder) {
        return true;
    }
    match p.symlink_metadata() {
        Ok(m) => {
            !m.is_dir()
                || p.parent()
                    .and_then(|parent| parent.metadata().ok())
                    .is_none_or(|parent| parent.dev() != m.dev())
                || fs::read_dir(p).map_or(true, |mut d| d.next().is_some())
        }
        Err(e) => e.kind() != std::io::ErrorKind::NotFound,
    }
}

pub fn free_folder(others: &[Profile]) -> String {
    let Some(home) = env::home_dir() else {
        return String::new();
    };
    let base = home.join("RLink");
    (1..=10000)
        .map(|i| base.join(format!("Mount-{i}")))
        .find(|p| {
            !others
                .iter()
                .any(|o| !o.share() && Path::new(&o.drive) == p)
                && !p.exists()
        })
        .and_then(|p| p.into_os_string().into_string().ok())
        .unwrap_or_default()
}

// Store only the random encryption key in the OS vault. Never fall back to
// writing passwords to disk when the desktop keyring is locked or missing.
pub fn protect(dir: &Path, data: &mut [u8], encrypt: bool) -> Result<Vec<u8>> {
    let vault = keyring::Entry::new("io.github.Colzry.RLink", "profiles")?;
    let key = match vault.get_secret() {
        Ok(key) => key,
        Err(keyring::Error::NoEntry) if encrypt && !dir.join("profiles.dat").try_exists()? => {
            let mut key = vec![0; 32];
            getrandom::fill(&mut key)?;
            vault.set_secret(&key).context(lang::vault_error())?;
            key
        }
        Err(e) => return Err(e).context(lang::vault_error()),
    };
    crypt(data, &key, encrypt)
}

fn crypt(data: &[u8], key: &[u8], encrypt: bool) -> Result<Vec<u8>> {
    let cipher =
        XChaCha20Poly1305::new_from_slice(key).map_err(|_| anyhow::anyhow!(lang::vault_error()))?;
    if encrypt {
        let mut nonce = [0u8; 24];
        getrandom::fill(&mut nonce)?;
        let ciphertext = cipher
            .encrypt(XNonce::from_slice(&nonce), data)
            .map_err(|_| anyhow::anyhow!(lang::vault_error()))?;
        Ok([nonce.as_slice(), &ciphertext].concat())
    } else {
        ensure!(data.len() >= 40, lang::vault_error());
        let (nonce, body) = data.split_at(24);
        cipher
            .decrypt(XNonce::from_slice(nonce), body)
            .map_err(|_| anyhow::anyhow!(lang::vault_error()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn profile_roundtrip() {
        let key = [10; 32];
        let encrypted = crypt(b"password", &key, true).unwrap();
        assert_eq!(crypt(&encrypted, &key, false).unwrap(), b"password");
        assert!(crypt(&encrypted[..20], &key, false).is_err());
        assert!(crypt(&encrypted, &[5; 32], false).is_err());
    }
    #[test]
    fn requires_empty_real_folder() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().to_str().unwrap();
        assert!(!drive_used(path));
        assert!(drive_used("/"));
        assert!(drive_used("/tmp/../home"));
        let links = tempfile::tempdir().unwrap();
        let alias = links.path().join("alias");
        std::os::unix::fs::symlink(dir.path(), &alias).unwrap();
        assert!(drive_used(&format!("{}/", alias.display())));
        fs::write(dir.path().join("file"), "keep").unwrap();
        assert!(drive_used(path));
    }
}
