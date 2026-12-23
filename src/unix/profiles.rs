//! Linux profile storage. The header and ciphertext change in one atomic rename.
use super::{Profile, crypt, lang, profile_key};
use crate::model::{decode_profiles, persist_profiles};
use anyhow::{Context, Result, ensure};
use std::{
    fs,
    io::{Read, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    path::Path,
};

const LOCAL: &[u8] = b"RLink\x01L";
const KEYRING: &[u8] = b"RLink\x01K";
const KEY_FILE: &str = "profiles.key";

fn local_key(dir: &Path, create: bool) -> Result<Vec<u8>> {
    let path = dir.join(KEY_FILE);
    if create && !path.try_exists()? {
        let mut key = [0; 32];
        getrandom::fill(&mut key)?;
        let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
        tmp.as_file()
            .set_permissions(fs::Permissions::from_mode(0o600))?;
        tmp.write_all(&key)?;
        tmp.as_file().sync_all()?;
        tmp.persist_noclobber(&path)?;
        fs::File::open(dir)?.sync_all()?;
    }
    let mut file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let meta = file.metadata()?;
    ensure!(meta.is_file() && meta.len() == 32, lang::cipher_error());
    if meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o777 != 0o600 {
        return Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied).into());
    }
    let mut key = vec![0; 32];
    file.read_exact(&mut key)?;
    Ok(key)
}

struct Store<'a> {
    dir: &'a Path,
    vault: &'a dyn Fn(bool) -> Result<Vec<u8>>,
}

struct Opened {
    header: &'static [u8],
    key: Vec<u8>,
    json: Vec<u8>,
}

impl<'a> Store<'a> {
    fn new(dir: &'a Path) -> Self {
        Self {
            dir,
            vault: &profile_key,
        }
    }

    fn key(&self, header: &[u8], create: bool) -> Result<Vec<u8>> {
        if header == LOCAL {
            local_key(self.dir, create).context(lang::local_key_error())
        } else {
            (self.vault)(create).context(lang::vault_error())
        }
    }

    fn open(&self) -> Result<Option<Opened>> {
        let path = self.dir.join("profiles.dat");
        if !path.try_exists()? {
            return Ok(None);
        }
        let bytes = fs::read(path)?;
        let header = if bytes.starts_with(LOCAL) {
            LOCAL
        } else if bytes.starts_with(KEYRING) {
            KEYRING
        } else {
            // Legacy files begin directly with the random nonce.
            ensure!(!bytes.starts_with(b"RLink"), lang::cipher_error());
            &[]
        };
        let key = self.key(header, false)?;
        let json = crypt(&bytes[header.len()..], &key, false)?;
        Ok(Some(Opened { header, key, json }))
    }

    fn write(&self, header: &[u8], key: &[u8], json: &[u8]) -> Result<()> {
        let encrypted = crypt(json, key, true)?;
        persist_profiles(self.dir, &[header, &encrypted].concat())
    }

    fn load(&self) -> Result<Vec<Profile>> {
        let Some(old) = self.open()? else {
            return Ok(vec![]);
        };
        let profiles = decode_profiles(&old.json)?;
        if old.header.is_empty() {
            // Only migrate after authentication and validation, with a distinct key.
            self.write(LOCAL, &self.key(LOCAL, true)?, &old.json)?;
        }
        Ok(profiles)
    }

    fn save(&self, profiles: &[Profile]) -> Result<()> {
        let json = serde_json::to_vec(profiles)?;
        // Authenticate the existing file before replacing it, including after
        // a key file was deleted or replaced while the app was running.
        if let Some(old) = self.open()?
            && !old.header.is_empty()
        {
            return self.write(old.header, &old.key, &json);
        }
        self.write(LOCAL, &self.key(LOCAL, true)?, &json)
    }

    fn switch(&self, enabled: bool) -> Result<()> {
        let header = if enabled { KEYRING } else { LOCAL };
        let old = self.open()?;
        let json = match &old {
            Some(data) => {
                decode_profiles(&data.json)?;
                &data.json[..]
            }
            None => b"[]",
        };
        let key = self.key(header, true)?;
        if enabled {
            // A provider must be able to return the stored key on a fresh lookup.
            ensure!(self.key(header, false)? == key, lang::vault_error());
        }
        self.write(header, &key, json)?;
        if enabled && old.is_some_and(|data| data.header == LOCAL) {
            fs::File::open(self.dir)?.sync_all()?;
            fs::remove_file(self.dir.join(KEY_FILE))?;
        }
        Ok(())
    }
}

pub fn load(dir: &Path) -> Result<Vec<Profile>> {
    Store::new(dir).load()
}

pub fn save(dir: &Path, profiles: &[Profile]) -> Result<()> {
    Store::new(dir).save(profiles)
}

pub fn uses_keyring(dir: &Path) -> Result<bool> {
    let path = dir.join("profiles.dat");
    if !path.try_exists()? {
        return Ok(false);
    }
    let mut prefix = [0; KEYRING.len()];
    fs::File::open(path)?.read_exact(&mut prefix)?;
    Ok(prefix == KEYRING)
}

pub fn set_use_keyring(dir: &Path, enabled: bool) -> Result<()> {
    Store::new(dir).switch(enabled)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Kind;

    fn sample() -> Vec<Profile> {
        let mut p = Profile::new(Kind::Dav, &[]);
        p.name = "Test".into();
        p.drive = "/tmp/rlink-test".into();
        p.host = "https://example.org/dav/".into();
        p.user = "demo".into();
        p.password = "test-password-only".into();
        vec![p]
    }

    #[test]
    fn local_by_default_and_never_replace_lost_keys() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path();
        let store = Store {
            dir,
            vault: &|_| panic!("unexpected keyring access"),
        };
        let path = dir.join(KEY_FILE);
        let profiles = sample();
        assert!(!uses_keyring(dir)?);
        assert!(store.load()?.is_empty());
        store.save(&profiles)?;
        let data = fs::read(dir.join("profiles.dat"))?;
        let password = profiles[0].password.as_bytes();
        assert!(!data.windows(password.len()).any(|w| w == password));
        assert_eq!(path.metadata()?.mode() & 0o777, 0o600);
        let key = fs::read(&path)?;
        assert_eq!(key.len(), 32);
        assert!(store.load()? == profiles);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644))?;
        assert!(store.load().is_err());
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
        fs::write(&path, [0; 32])?;
        assert!(store.save(&[]).is_err());
        fs::remove_file(&path)?;
        assert!(store.save(&[]).is_err());
        assert!(!path.exists());
        let other = dir.join("other");
        fs::write(&other, key)?;
        fs::set_permissions(&other, fs::Permissions::from_mode(0o600))?;
        std::os::unix::fs::symlink(other, &path)?;
        assert!(store.load().is_err());
        assert_eq!(data, fs::read(dir.join("profiles.dat"))?);
        Ok(())
    }

    #[test]
    fn migrate_once_and_switch_both_ways() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path();
        let profiles = sample();
        let key = vec![42; 32];
        let old = crypt(&serde_json::to_vec(&profiles)?, &key, true)?;
        fs::write(dir.join("profiles.dat"), old)?;
        let store = Store {
            dir,
            vault: &|_| Ok(key.clone()),
        };
        assert!(store.load()? == profiles);
        assert!(!uses_keyring(dir)?);
        assert_ne!(fs::read(dir.join(KEY_FILE))?, key);
        assert!(load(dir)? == profiles);
        store.switch(true)?;
        assert!(uses_keyring(dir)?);
        assert!(!dir.join(KEY_FILE).exists());
        assert!(store.load()? == profiles);
        store.save(&profiles)?;
        assert!(uses_keyring(dir)?);
        store.switch(false)?;
        assert!(!uses_keyring(dir)?);
        assert!(load(dir)? == profiles);
        Ok(())
    }

    #[test]
    fn keyring_choice_before_first_connection_survives_save() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path();
        let store = Store {
            dir,
            vault: &|_| Ok(vec![42; 32]),
        };
        store.switch(true)?;
        assert!(uses_keyring(dir)?);
        assert!(store.load()?.is_empty());
        let profiles = sample();
        store.save(&profiles)?;
        assert!(store.load()? == profiles);
        assert!(!dir.join(KEY_FILE).exists());
        Ok(())
    }

    #[test]
    fn failed_migration_and_switch_preserve_original_files() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path();
        let path = dir.join("profiles.dat");
        let locked = Store {
            dir,
            vault: &|_| anyhow::bail!("locked"),
        };
        let old = crypt(b"[]", &[8; 32], true)?;
        fs::write(&path, &old)?;
        assert!(locked.load().is_err());
        assert_eq!(fs::read(&path)?, old);
        assert!(!dir.join(KEY_FILE).exists());
        fs::remove_file(&path)?;
        let profiles = sample();
        locked.save(&profiles)?;
        let before = fs::read(&path)?;
        assert!(locked.switch(true).is_err());
        let broken = Store {
            dir,
            vault: &|create| Ok(vec![u8::from(create); 32]),
        };
        assert!(broken.switch(true).is_err());
        assert_eq!(fs::read(&path)?, before);
        assert!(locked.load()? == profiles);
        Ok(())
    }
}
