use super::*;
use crate::i18n as lang;
use ::smb::{
    Client, ClientConfig, CreateOptions, FileAccessMask, FileAttributes, FileCreateArgs,
    FileDirectoryInformation, FileRenameInformation, Resource, UncPath,
};

// smb 0.13's Seek implementation checks the requested position but leaves
// its internal cursor unchanged. Always supply the actual offset on the wire.
struct SmbReader {
    file: ::smb::File,
    offset: u64,
}
impl Read for SmbReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        // Stay within one SMB2 credit even for servers without large MTU.
        let len = buf.len().min(64 * 1024);
        let n = self
            .file
            .read_block(&mut buf[..len], self.offset, None, false)?;
        self.offset += n as u64;
        Ok(n)
    }
}
impl Drop for SmbReader {
    fn drop(&mut self) {
        let _ = self.file.close();
    }
}

pub struct Smb {
    client: Client,
    share: UncPath,
    prefix: String,
}
impl Smb {
    pub fn new(p: &Profile) -> Result<Self> {
        let mut config = ClientConfig::default();
        config.connection.port = Some(p.port);
        config.connection.smb2_only_negotiate = true;
        config.dfs = false;
        let client = Client::new(config);
        let (name, prefix) = p
            .path
            .trim_matches('/')
            .split_once('/')
            .unwrap_or((p.path.trim_matches('/'), ""));
        let share = UncPath::new(&p.host)?.with_share(name)?;
        let user = if p.domain.is_empty() {
            p.user.clone()
        } else {
            format!(r"{}\{}", p.domain, p.user)
        };
        client.share_connect(&share, &user, p.password.clone())?;
        Ok(Self {
            client,
            share,
            prefix: prefix.to_owned(),
        })
    }
    fn name(&self, path: &str) -> String {
        format!("{}/{path}", self.prefix)
            .trim_matches('/')
            .replace('/', r"\")
    }
    fn open(&self, path: &str, args: FileCreateArgs) -> Result<Resource> {
        Ok(self
            .client
            .create_file(&self.share.clone().with_path(&self.name(path)), &args)?)
    }
}
impl Remote for Smb {
    fn list(&self, path: &str) -> Result<Vec<Entry>> {
        let resource = self.open(path, FileCreateArgs::make_list_dir())?;
        let dir = resource
            .as_dir()
            .ok_or_else(|| anyhow::anyhow!(lang::not_dir()))?;
        let mut items = vec![];
        for item in dir.query::<FileDirectoryInformation>("*")? {
            let item = item?;
            let name = item.file_name.to_string();
            if !matches!(name.as_str(), "." | "..") {
                items.push(Entry {
                    name,
                    dir: item.file_attributes.directory(),
                    size: item.end_of_file,
                });
            }
        }
        dir.close()?;
        Ok(items)
    }
    fn reader(&self, path: &str, offset: u64) -> Result<Box<dyn Read + Send>> {
        let resource = self.open(
            path,
            FileCreateArgs::make_open_existing(FileAccessMask::new().with_generic_read(true)),
        )?;
        ensure!(resource.is_file(), lang::not_file());
        Ok(Box::new(SmbReader {
            file: resource.unwrap_file(),
            offset,
        }))
    }
    fn put(&self, path: &str, mut file: File) -> Result<()> {
        let resource = self.open(
            path,
            FileCreateArgs::make_overwrite(
                FileAttributes::new(),
                CreateOptions::new().with_non_directory_file(true),
            ),
        )?;
        ensure!(resource.is_file(), lang::not_file());
        let mut remote = resource.unwrap_file();
        std::io::copy(&mut file, &mut remote)?;
        remote.close()?;
        Ok(())
    }
    fn mkdir(&self, path: &str) -> Result<()> {
        let dir = self.open(
            path,
            FileCreateArgs::make_create_new(
                FileAttributes::new().with_directory(true),
                CreateOptions::new().with_directory_file(true),
            ),
        )?;
        dir.unwrap_dir().close()?;
        Ok(())
    }
    fn delete(&self, path: &str, _: bool) -> Result<()> {
        let item = self.open(
            path,
            FileCreateArgs::make_open_existing(FileAccessMask::new().with_delete(true)),
        )?;
        handle(&item)?.mark_for_deletion()?;
        handle(&item)?.close()?;
        Ok(())
    }
    fn rename(&self, path: &str, to: &str) -> Result<()> {
        let item = self.open(
            path,
            FileCreateArgs::make_open_existing(FileAccessMask::new().with_delete(true)),
        )?;
        handle(&item)?.set_info(FileRenameInformation {
            replace_if_exists: false.into(),
            root_directory: 0,
            file_name: self.name(to).as_str().into(),
        })?;
        handle(&item)?.close()?;
        Ok(())
    }
}

fn handle(resource: &Resource) -> Result<&::smb::ResourceHandle> {
    match resource {
        Resource::Directory(d) => Ok(d.handle()),
        Resource::File(f) => Ok(f.handle()),
        _ => anyhow::bail!(lang::disk_share()),
    }
}
