//! Windows integration. Only the UI thread owns the icon and the native menu.
use anyhow::{Context, Result, ensure};
use rlink::i18n as lang;
use sha2::{Digest, Sha256};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::{env, io::ErrorKind, path::Path};

use windows_sys::Win32::{
    Foundation::WAIT_OBJECT_0,
    System::Threading::{CreateEventW, SetEvent, WaitForSingleObject},
};
use winreg::{
    RegKey,
    enums::{HKEY_CURRENT_USER, KEY_SET_VALUE},
};

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const APP_NAME: &str = "RLink";

pub fn open_github(url: &str) -> Result<()> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    let wide: Vec<u16> = url.encode_utf16().chain([0]).collect();
    // Only the fixed repository URL and validated release tag URLs are passed in.
    let result = unsafe {
        ShellExecuteW(
            null_mut(),
            windows_sys::w!("open"),
            wide.as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        )
    };
    ensure!(result as isize > 32, lang::link_failed());
    Ok(())
}

// Wake a hidden instance without relying on the UI framework's window class.
pub struct RestoreEvent(OwnedHandle);
impl RestoreEvent {
    pub fn new(dir: &Path) -> Result<Self> {
        let key = hex::encode(Sha256::digest(dir.as_os_str().as_encoded_bytes()));
        let name: Vec<_> = format!(r"Local\RLink-{key}")
            .encode_utf16()
            .chain([0])
            .collect();
        let raw = unsafe { CreateEventW(std::ptr::null(), 0, 0, name.as_ptr()) };
        if raw.is_null() {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(Self(unsafe { OwnedHandle::from_raw_handle(raw) }))
    }
    pub fn signal(&self) -> Result<()> {
        if unsafe { SetEvent(self.0.as_raw_handle()) } == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(())
    }
    pub fn wait(&self) -> bool {
        unsafe { WaitForSingleObject(self.0.as_raw_handle(), 2000) == WAIT_OBJECT_0 }
    }
}

fn startup_command(exe: &Path) -> Result<String> {
    let path = exe.to_str().context(lang::path_encoding())?;
    let command = format!("\"{path}\" --tray");
    ensure!(command.encode_utf16().count() <= 260, lang::path_long());
    Ok(command)
}

pub fn autostart() -> Result<bool> {
    let value = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(RUN_KEY)
        .and_then(|key| key.get_value::<String, _>(APP_NAME));
    match value {
        Ok(value) => Ok(value.eq_ignore_ascii_case(&startup_command(&env::current_exe()?)?)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

pub fn set_autostart(enabled: bool) -> Result<()> {
    let user = RegKey::predef(HKEY_CURRENT_USER);
    if enabled {
        let command = startup_command(&env::current_exe()?)?;
        let (key, _) = user.create_subkey_with_flags(RUN_KEY, KEY_SET_VALUE)?;
        key.set_value(APP_NAME, &command)?;
    } else if autostart()? {
        user.open_subkey_with_flags(RUN_KEY, KEY_SET_VALUE)?
            .delete_value(APP_NAME)?;
    }
    ensure!(autostart()? == enabled, lang::startup_update());
    Ok(())
}

pub fn copy(text: &str) -> Result<()> {
    clipboard_win::set_clipboard_string(text).map_err(|_| anyhow::anyhow!(lang::clipboard_error()))
}
pub fn open_folder(path: &str) -> Result<()> {
    std::process::Command::new("explorer.exe")
        .arg(path)
        .spawn()?;
    Ok(())
}

// Same component GUID as installer/Product.wxs and installer/uninstall.rs.
const APP_COMPONENT: windows_sys::core::PCWSTR =
    windows_sys::w!("{A5E64266-8ADB-4E94-A7BC-CDEBF1B87B35}");

fn normalize_dir(path: &Path) -> String {
    let s = path.to_string_lossy();
    let s = s.strip_prefix(r"\\?\").unwrap_or(&s);
    s.trim_end_matches(['\\', '/']).to_ascii_lowercase()
}

fn msi_install_dir() -> Option<std::path::PathBuf> {
    use windows_sys::Win32::System::ApplicationInstallationAndServicing::MsiGetProductCodeW;
    use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_64KEY};
    let mut code = [0u16; 39];
    if unsafe { MsiGetProductCodeW(APP_COMPONENT, code.as_mut_ptr()) } != 0 {
        return None;
    }
    let folder = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey_with_flags(r"Software\Colzry\RLink", KEY_READ | KEY_WOW64_64KEY)
        .ok()?
        .get_value::<String, _>("InstallFolder")
        .ok()?;
    (!folder.is_empty()).then(|| std::path::PathBuf::from(folder))
}

pub fn detect_install_target() -> Result<super::InstallTarget> {
    ensure!(cfg!(target_arch = "x86_64"), lang::update_unsupported());
    let exe = env::current_exe().context(lang::update_unsupported())?;
    if let (Some(parent), Some(installed)) = (exe.parent(), msi_install_dir())
        && normalize_dir(parent) == normalize_dir(&installed)
    {
        return Ok(super::InstallTarget::Msi);
    }
    Ok(super::InstallTarget::Portable(exe))
}

pub fn launch_installer(target: &super::InstallTarget, package: &Path) -> Result<()> {
    use std::os::windows::process::CommandExt;
    use std::process::Command;
    let system = env::var_os("SystemRoot")
        .map(std::path::PathBuf::from)
        .context(lang::system_missing())?;
    let ps = system.join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let pid = std::process::id().to_string();
    let exe = match target {
        super::InstallTarget::Msi => env::current_exe()?,
        super::InstallTarget::Portable(path) => {
            let parent = path.parent().context(lang::update_install_failed())?;
            let probe = tempfile::NamedTempFile::new_in(parent)
                .context(lang::update_folder_readonly())?;
            drop(probe);
            path.clone()
        }
    };
    let script = match target {
        super::InstallTarget::Msi => {
            "$p=[int]$env:RLINK_PID;$d=(Get-Date).AddSeconds(30);while((Get-Date)-lt $d -and (Get-Process -Id $p -ErrorAction SilentlyContinue)){Start-Sleep -Milliseconds 150};$pkg=$env:RLINK_PKG;$exe=$env:RLINK_EXE;$msi=Join-Path $env:SystemRoot 'System32\\msiexec.exe';$c=-1;try{$r=Start-Process -FilePath $msi -ArgumentList @('/i',('\"'+$pkg+'\"'),'/passive','/norestart') -Wait -PassThru;$c=$r.ExitCode}catch{};Remove-Item -LiteralPath $pkg -Force -ErrorAction SilentlyContinue;Remove-Item -LiteralPath (Split-Path $pkg) -ErrorAction SilentlyContinue;if(($c -eq 0 -or $c -eq 3010) -and (Test-Path -LiteralPath $exe)){Start-Process -FilePath $exe}"
        }
        super::InstallTarget::Portable(_) => {
            "$pkg=$env:RLINK_PKG;$exe=$env:RLINK_EXE;$new=\"$exe.new\";$bak=\"$exe.bak\";try{Copy-Item -LiteralPath $pkg -Destination $new -Force -ErrorAction Stop}catch{Remove-Item -LiteralPath $pkg -Force -ErrorAction SilentlyContinue;Remove-Item -LiteralPath (Split-Path $pkg) -ErrorAction SilentlyContinue;exit 1};$p=[int]$env:RLINK_PID;$d=(Get-Date).AddSeconds(30);while((Get-Date)-lt $d -and (Get-Process -Id $p -ErrorAction SilentlyContinue)){Start-Sleep -Milliseconds 150};$ok=$false;for($i=0;$i -lt 15;$i++){try{Remove-Item -LiteralPath $bak -Force -ErrorAction SilentlyContinue;Move-Item -LiteralPath $exe -Destination $bak -Force -ErrorAction Stop;try{Move-Item -LiteralPath $new -Destination $exe -Force -ErrorAction Stop}catch{Move-Item -LiteralPath $bak -Destination $exe -Force -ErrorAction SilentlyContinue;throw};$ok=$true;break}catch{Start-Sleep -Milliseconds 250}};Remove-Item -LiteralPath $pkg -Force -ErrorAction SilentlyContinue;Remove-Item -LiteralPath (Split-Path $pkg) -ErrorAction SilentlyContinue;if($ok){Remove-Item -LiteralPath $bak -Force -ErrorAction SilentlyContinue;Start-Process -FilePath $exe}else{Remove-Item -LiteralPath $new -Force -ErrorAction SilentlyContinue}"
        }
    };
    Command::new(ps)
        .creation_flags(0x08000000)
        .current_dir(env::temp_dir())
        .env("RLINK_PID", pid)
        .env("RLINK_PKG", package)
        .env("RLINK_EXE", exe)
        .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", script])
        .spawn()
        .context(lang::update_install_failed())?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::{Action, Entry, Snapshot, Tray};
    use tray_icon::menu::ContextMenu;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    #[test]
    fn quoted_logon_command() {
        assert_eq!(
            startup_command(Path::new(r"C:\My Apps\工具\RLink.exe")).unwrap(),
            r#""C:\My Apps\工具\RLink.exe" --tray"#
        );
        assert!(startup_command(Path::new(&"a".repeat(261))).is_err());
    }
    #[test]
    fn menu_routing() {
        assert_eq!(Action::parse("start:42"), Some(Action::Start(42)));
        assert_eq!(Action::parse("stop:42"), Some(Action::Stop(42)));
        assert_eq!(Action::parse("open:bad"), None);
        assert_eq!(Action::parse("quit"), Some(Action::Quit));
    }
    #[test]
    fn install_target_names_and_paths() {
        assert_eq!(
            normalize_dir(Path::new(r"\\?\C:\Program Files\RLink\")),
            r"c:\program files\rlink"
        );
        let ver = semver::Version::new(0, 2, 0);
        assert_eq!(
            crate::desktop::InstallTarget::Msi.asset_name(&ver).unwrap(),
            "RLink-0.2.0-x64.msi"
        );
        assert_eq!(
            crate::desktop::InstallTarget::Portable(std::path::PathBuf::from("RLink.exe"))
                .asset_name(&ver)
                .unwrap(),
            "RLink.exe"
        );
    }

    #[test]
    #[ignore = "Requires an interactive Windows desktop."]
    fn native_tray_commands() -> Result<()> {
        let (tray, events) = Tray::new(cpui::Waker::new(|| {}))?;
        let mut snapshot = Snapshot {
            locked: false,
            startup: false,
            update: Some("0.1.1".into()),
            entries: vec![Entry {
                id: 42,
                name: "测试 & test".into(),
                target: "Z:".into(),
                active: false,
                share: false,
                busy: false,
                failed: false,
            }],
        };
        for (active, share, commands) in [
            (false, false, vec![Action::Start(42), Action::Edit(42)]),
            (true, false, vec![Action::Stop(42), Action::Open(42)]),
            (
                true,
                true,
                vec![Action::Stop(42), Action::Open(42), Action::Copy(42)],
            ),
        ] {
            snapshot.entries[0].active = active;
            snapshot.entries[0].share = share;
            let menu = snapshot.menu()?;
            let handle = menu.hpopupmenu() as HMENU;
            tray.icon.set_menu(Some(Box::new(menu)));
            // Exercise the real Win32 command IDs of our test icon. No actions
            // are executed against the user session or any other process.
            unsafe {
                let sub = GetSubMenu(handle, 2);
                assert!(!sub.is_null());
                assert_eq!(GetMenuItemCount(sub), commands.len() as i32);
                for (i, expected) in commands.into_iter().enumerate() {
                    let id = GetMenuItemID(sub, i as i32);
                    SendMessageW(tray.icon.window_handle(), WM_COMMAND, id as usize, 0);
                    assert_eq!(events.try_recv()?, expected);
                }
                for (index, action) in [
                    (0, Action::Show),
                    (5, Action::Startup),
                    (6, Action::Settings),
                    (7, Action::Settings),
                    (8, Action::Quit),
                ] {
                    let id = GetMenuItemID(handle, index);
                    SendMessageW(tray.icon.window_handle(), WM_COMMAND, id as usize, 0);
                    assert_eq!(events.try_recv()?, action);
                }
            }
        }
        Ok(())
    }
}
