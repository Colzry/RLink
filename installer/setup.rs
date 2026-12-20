//! The EXE and standalone MSI share one wizard and one uninstall registration.
#![windows_subsystem = "windows"]

use anyhow::{Result, ensure};
use std::{env, fs, os::windows::process::CommandExt, path::PathBuf, process::Command};
use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MessageBoxW};

#[cfg(embedded_msi)]
const PACKAGE: &[u8] = include_bytes!(env!("RLINK_SETUP_MSI"));
// Ordinary cargo builds run before the MSI has been generated.
#[cfg(not(embedded_msi))]
const PACKAGE: &[u8] = &[];

fn install(package: &[u8]) -> Result<i32> {
    ensure!(
        !package.is_empty(),
        "Build the installer with scripts/package.ps1"
    );
    let temp = tempfile::Builder::new().prefix("RLink-").tempdir()?;
    let msi = temp
        .path()
        .join(concat!("RLink-", env!("CARGO_PKG_VERSION"), "-x64.msi"));
    fs::write(&msi, package)?;
    let system = PathBuf::from(
        env::var_os("SystemRoot").ok_or_else(|| anyhow::anyhow!("Missing SystemRoot"))?,
    );
    let mut command = Command::new(system.join(r"System32\msiexec.exe"));
    command.arg("/i").arg(&msi);
    for arg in env::args_os().skip(1) {
        if let Some(folder) = arg.to_str().and_then(|s| {
            s.strip_prefix("InstallFolder=")
                .or_else(|| s.strip_prefix("INSTALLFOLDER="))
        }) {
            // MSI requires quotes around the value only, even for paths containing spaces.
            ensure!(
                !folder.is_empty() && !folder.contains('"'),
                "Invalid install folder"
            );
            command.raw_arg(format!("INSTALLFOLDER=\"{folder}\""));
        } else if arg != "/install" {
            command.arg(arg);
        }
    }
    // Keep the package available until Windows Installer has finished or rolled back.
    Ok(command
        .current_dir(temp.path())
        .status()?
        .code()
        .unwrap_or(1))
}

fn main() {
    match install(PACKAGE) {
        Ok(code) => std::process::exit(code),
        Err(error) => {
            let message: Vec<u16> = error.to_string().encode_utf16().chain([0]).collect();
            unsafe {
                MessageBoxW(
                    std::ptr::null_mut(),
                    message.as_ptr(),
                    windows_sys::w!("RLink Setup"),
                    MB_ICONERROR,
                );
            }
            std::process::exit(1);
        }
    }
}
