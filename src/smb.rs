//! Only disconnect a temporary mapping if it still refers to our UNC path.
use crate::i18n as lang;
use crate::model::Profile;
use anyhow::{Result, bail, ensure};
use windows_sys::Win32::NetworkManagement::WNet::*;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
pub(crate) struct Mapping {
    drive: Vec<u16>,
    remote: String,
    connected: bool,
}
impl Mapping {
    pub fn start(p: &Profile) -> Result<Self> {
        let mut drive = wide(&p.drive);
        let remote = format!(
            r"\\{}\{}",
            p.host,
            p.path.trim_matches('/').replace('/', r"\")
        );
        let mut unc = wide(&remote);
        let resource = NETRESOURCEW {
            dwType: RESOURCETYPE_DISK,
            lpLocalName: drive.as_mut_ptr(),
            lpRemoteName: unc.as_mut_ptr(),
            ..Default::default()
        };
        let user = wide(&if p.domain.is_empty() {
            p.user.clone()
        } else {
            format!(r"{}\{}", p.domain, p.user)
        });
        let pass = wide(&p.password);
        let code = unsafe {
            WNetAddConnection2W(&resource, pass.as_ptr(), user.as_ptr(), CONNECT_TEMPORARY)
        };
        if code == 1219 {
            bail!(lang::smb_account())
        }
        ensure!(
            code == 0,
            lang::smb_error(std::io::Error::from_raw_os_error(code as i32))
        );
        Ok(Self {
            drive,
            remote,
            connected: true,
        })
    }
    pub fn exited(&self) -> Result<bool> {
        if !self.connected {
            return Ok(true);
        }
        let mut len = 32768;
        let mut buf = vec![0u16; len as usize];
        let code = unsafe { WNetGetConnectionW(self.drive.as_ptr(), buf.as_mut_ptr(), &mut len) };
        if code == 2250 {
            return Ok(true);
        }
        ensure!(
            code == 0,
            lang::smb_status(std::io::Error::from_raw_os_error(code as i32))
        );
        let name =
            String::from_utf16_lossy(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(buf.len())]);
        Ok(!name.eq_ignore_ascii_case(&self.remote))
    }
    pub fn stop(&mut self) -> Result<()> {
        if !self.exited()? {
            let code = unsafe { WNetCancelConnection2W(self.drive.as_ptr(), 0, 0) };
            ensure!(
                code == 0 || code == 2250,
                lang::smb_stop(std::io::Error::from_raw_os_error(code as i32))
            );
        }
        self.connected = false;
        Ok(())
    }
}
impl Drop for Mapping {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}
