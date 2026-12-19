use super::*;
use crate::i18n as lang;
use std::{
    net::{TcpStream, ToSocketAddrs},
    time::Duration,
};
use suppaftp::{
    NativeTlsConnector, NativeTlsFtpStream, list::ListParser, native_tls::TlsConnector,
    types::FileType,
};
pub struct Ftp(pub Profile);
fn socket(addr: std::net::SocketAddr) -> std::io::Result<TcpStream> {
    let s = TcpStream::connect_timeout(&addr, Duration::from_secs(10))?;
    s.set_read_timeout(Some(Duration::from_secs(30)))?;
    s.set_write_timeout(Some(Duration::from_secs(30)))?;
    Ok(s)
}
impl Ftp {
    fn session(&self) -> Result<NativeTlsFtpStream> {
        let p = &self.0;
        let mut addresses = (p.host.as_str(), p.port).to_socket_addrs()?;
        let stream = addresses
            .find_map(|addr| socket(addr).ok())
            .ok_or_else(|| anyhow::anyhow!(lang::ftp_connect()))?;
        let mut ftp = NativeTlsFtpStream::connect_with_stream(stream)?;
        if p.ftps {
            ftp = ftp.into_secure(NativeTlsConnector::from(TlsConnector::new()?), &p.host)?;
        }
        ftp = ftp.passive_stream_builder(|addr| {
            socket(addr).map_err(suppaftp::FtpError::ConnectionError)
        });
        ftp.set_passive_nat_workaround(true);
        ftp.login(&p.user, &p.password)?;
        ftp.transfer_type(FileType::Binary)?;
        if !p.path.is_empty() {
            ftp.cwd(&p.path)?;
        }
        Ok(ftp)
    }
}
impl Remote for Ftp {
    fn list(&self, path: &str) -> Result<Vec<Entry>> {
        let mut ftp = self.session()?;
        if !path.is_empty() {
            ftp.cwd(path)?;
        }
        let (lines, mlsd) = match ftp.mlsd(None) {
            Ok(lines) => (lines, true),
            Err(_) => (ftp.list(None)?, false),
        };
        let mut items = vec![];
        for line in lines {
            if line.starts_with("total ") {
                continue;
            }
            let file = if mlsd {
                ListParser::parse_mlsd(&line)
            } else {
                ListParser::parse_posix(&line).or_else(|_| ListParser::parse_dos(&line))
            }
            .map_err(|_| anyhow::anyhow!(lang::ftp_list()))?;
            if !matches!(file.name(), "." | "..") && !file.is_symlink() {
                items.push(Entry {
                    name: file.name().into(),
                    dir: file.is_directory(),
                    size: file.size() as u64,
                });
            }
        }
        Ok(items)
    }
    fn reader(&self, path: &str, offset: u64) -> Result<Box<dyn Read + Send>> {
        let mut ftp = self.session()?;
        if offset > 0 {
            ftp.resume_transfer(offset.try_into()?)?
        }
        Ok(Box::new(ftp.retr_as_stream(path)?))
    }
    fn put(&self, path: &str, mut file: File) -> Result<()> {
        self.session()?.put_file(path, &mut file)?;
        Ok(())
    }
    fn mkdir(&self, path: &str) -> Result<()> {
        self.session()?.mkdir(path)?;
        Ok(())
    }
    fn delete(&self, path: &str, dir: bool) -> Result<()> {
        let mut ftp = self.session()?;
        if dir {
            ftp.rmdir(path)?
        } else {
            ftp.rm(path)?
        }
        Ok(())
    }
    fn rename(&self, path: &str, to: &str) -> Result<()> {
        self.session()?.rename(path, to)?;
        Ok(())
    }
}
