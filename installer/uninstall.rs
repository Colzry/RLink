//! Start the installer that owns this copy and exit before it removes our EXE.
#![windows_subsystem = "windows"]

use anyhow::Result;
use rlink::i18n::Language;
use std::{env, fs::File, io::ErrorKind, path::PathBuf, process::Command};
use windows_sys::Win32::{
    System::ApplicationInstallationAndServicing::MsiGetProductCodeW,
    UI::WindowsAndMessaging::{MB_ICONERROR, MB_ICONINFORMATION, MessageBoxW},
};

// The App component GUID in Product.wxs is stable across MSI rebuilds.
const APP_COMPONENT: windows_sys::core::PCWSTR =
    windows_sys::w!("{A5E64266-8ADB-4E94-A7BC-CDEBF1B87B35}");

fn product_code() -> Result<String> {
    let mut code = [0u16; 39];
    let status = unsafe { MsiGetProductCodeW(APP_COMPONENT, code.as_mut_ptr()) };
    if status != 0 {
        return Err(std::io::Error::from_raw_os_error(status as i32).into());
    }
    Ok(String::from_utf16(&code[..38])?)
}

fn uninstall_command(product: &str) -> Result<Command> {
    let mut command = Command::new(
        std::env::var_os("SystemRoot")
            .map(PathBuf::from)
            .ok_or_else(|| anyhow::anyhow!("Missing SystemRoot"))?
            .join(r"System32\msiexec.exe"),
    );
    command.args(["/x", product]);
    Ok(command)
}

fn message(en: &str, zh: &str, style: u32) {
    let text = if Language::current() == Language::Chinese {
        zh
    } else {
        en
    };
    let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            wide.as_ptr(),
            windows_sys::w!("RLink"),
            style,
        );
    }
}

fn run() -> Result<()> {
    let dir = PathBuf::from(
        env::var_os("LOCALAPPDATA").ok_or_else(|| anyhow::anyhow!("Missing LOCALAPPDATA"))?,
    )
    .join("RLink");
    Language::init(&dir);
    let mut command = uninstall_command(&product_code()?)?;
    // Closing the main window only hides RLink. Let it flush pending uploads
    // and disconnect through its normal Quit action before starting removal.
    let lock = match File::options().write(true).open(dir.join("instance.lock")) {
        Ok(file) => Some(file),
        Err(e) if e.kind() == ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    if let Some(file) = &lock {
        match file.try_lock() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => {
                message(
                    "Choose Quit RLink from the system tray, then run Uninstall.exe again. Wait for any uploads to finish first.",
                    "请等待文件上传完成，在系统托盘右键选择「退出 RLink」，然后重新运行 Uninstall.exe。",
                    MB_ICONINFORMATION,
                );
                return Ok(());
            }
            Err(e) => return Err(e.into()),
        }
    }
    // Use the registered installer for removal. Never force
    // removal or keep the install directory as the child's working directory.
    command.current_dir(env::temp_dir()).spawn()?;
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        message(
            &format!(
                "Unable to start the uninstaller. Open Windows Settings > Apps and select RLink.\n\n{error}"
            ),
            &format!(
                "无法启动卸载程序。请在 Windows 设置的「应用」中找到 RLink 并选择卸载。\n\n{error}"
            ),
            MB_ICONERROR,
        );
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "Read-only check of an installed RLink package. Does not launch the uninstaller."]
    fn registered_uninstaller() -> Result<()> {
        let command = uninstall_command(&product_code()?)?;
        assert!(std::path::Path::new(command.get_program()).is_file());
        println!("{command:?}");
        Ok(())
    }
}
