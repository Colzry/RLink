use anyhow::{Context, Result, ensure};
use rlink::i18n as lang;
use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

pub struct RestoreEvent(PathBuf);
impl RestoreEvent {
    pub fn new(dir: &Path) -> Result<Self> {
        Ok(Self(dir.join("restore.request")))
    }
    pub fn signal(&self) -> Result<()> {
        match fs::File::create_new(&self.0) {
            Ok(_) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
            Err(e) => Err(e.into()),
        }
    }
    pub fn wait(&self) -> bool {
        std::thread::sleep(Duration::from_millis(700));
        fs::remove_file(&self.0).is_ok()
    }
}
pub fn tray_pixels() -> Result<Vec<u8>> {
    let bitmap = cpui::Bitmap::from_png(include_bytes!(concat!(env!("OUT_DIR"), "/tray.png")))
        .map_err(|_| anyhow::anyhow!("Invalid tray icon"))?;
    Ok(bitmap.rgba().to_vec())
}
pub fn open_folder(path: &str) -> Result<()> {
    #[cfg(target_os = "linux")]
    let program = "xdg-open";
    #[cfg(target_os = "macos")]
    let program = "/usr/bin/open";
    let mut child = Command::new(program).arg(path).spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}
pub fn open_github(url: &str) -> Result<()> {
    open_folder(url)
}
pub fn copy(text: &str) -> Result<()> {
    // X11 clipboard ownership is lost when the last clipboard handle closes.
    thread_local! {static BOARD:std::cell::RefCell<Option<arboard::Clipboard>>=const{std::cell::RefCell::new(None)};}
    BOARD.with(|slot| {
        let mut board = slot.borrow_mut();
        if board.is_none() {
            *board = Some(arboard::Clipboard::new()?);
        }
        board.as_mut().unwrap().set_text(text.to_owned())?;
        Ok(())
    })
}
#[cfg(target_os = "linux")]
fn startup(exe: &str) -> Result<(PathBuf, String)> {
    let dir = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or(
            env::home_dir()
                .context(lang::data_missing())?
                .join(".config"),
        );
    // Desktop Entry unescaping precedes Exec argument parsing.
    let quoted = exe
        .replace('\\', r"\\\\")
        .replace('"', "\\\\\"")
        .replace('$', r"\\$")
        .replace('\x60', "\\\\\x60")
        .replace('%', "%%");
    Ok((
        dir.join("autostart/rlink.desktop"),
        format!(
            "[Desktop Entry]\nType=Application\nName=RLink\nExec=\"{quoted}\" --tray\nTerminal=false\n"
        ),
    ))
}
fn startup_file() -> Result<(PathBuf, String)> {
    let path = env::current_exe()?;
    // An AppImage's internal mount point changes every time it runs.
    #[cfg(target_os = "linux")]
    let path = match (env::var_os("APPIMAGE"), env::var_os("APPDIR")) {
        (Some(image), Some(dir))
            if Path::new(&image).is_absolute()
                && Path::new(&image).is_file()
                && Path::new(&dir).join("usr/bin/rlink") == path =>
        {
            PathBuf::from(image)
        }
        _ => path,
    };
    let exe = path.to_str().context(lang::path_encoding())?;
    ensure!(!exe.chars().any(char::is_control), lang::path_encoding());
    startup(exe)
}
pub fn autostart() -> Result<bool> {
    let (file, contents) = startup_file()?;
    Ok(file.try_exists()? && fs::read_to_string(file)? == contents)
}
pub fn set_autostart(enabled: bool) -> Result<()> {
    let (path, contents) = startup_file()?;
    if enabled {
        let dir = path.parent().unwrap();
        fs::create_dir_all(dir)?;
        let mut temp = tempfile::NamedTempFile::new_in(dir)?;
        temp.write_all(contents.as_bytes())?;
        temp.persist(path)?;
    } else if autostart()? {
        fs::remove_file(path)?;
    }
    ensure!(autostart()? == enabled, lang::startup_update());
    Ok(())
}

#[cfg(target_os = "linux")]
pub fn detect_install_target() -> Result<super::InstallTarget> {
    ensure!(cfg!(target_arch = "x86_64"), lang::update_unsupported());
    let exe = env::current_exe().context(lang::update_unsupported())?;
    if let (Some(image), Some(dir)) = (env::var_os("APPIMAGE"), env::var_os("APPDIR"))
        && Path::new(&image).is_absolute()
        && Path::new(&image).is_file()
        && Path::new(&dir).join("usr/bin/rlink") == exe
    {
        return Ok(super::InstallTarget::AppImage(PathBuf::from(image)));
    }
    if exe == Path::new("/usr/bin/rlink") {
        if Command::new("dpkg-query")
            .args(["-W", "-f=${Status}", "rlink"])
            .output()
            .is_ok_and(|o| {
                o.status.success()
                    && String::from_utf8_lossy(&o.stdout).contains("install ok installed")
            })
        {
            return Ok(super::InstallTarget::Deb);
        }
        if Command::new("rpm")
            .args(["-q", "rlink"])
            .output()
            .is_ok_and(|o| o.status.success())
        {
            return Ok(super::InstallTarget::Rpm);
        }
    }
    anyhow::bail!(lang::update_unsupported())
}

#[cfg(target_os = "linux")]
pub fn launch_installer(target: &super::InstallTarget, package: &Path) -> Result<()> {
    let pid = std::process::id().to_string();
    match target {
        super::InstallTarget::AppImage(image) => {
            use std::os::unix::fs::PermissionsExt;
            let parent = image.parent().context(lang::update_install_failed())?;
            let probe = tempfile::NamedTempFile::new_in(parent)
                .context(lang::update_folder_readonly())?;
            drop(probe);
            let staged = image.with_extension("AppImage.new");
            fs::copy(package, &staged).context(lang::update_install_failed())?;
            fs::set_permissions(&staged, fs::Permissions::from_mode(0o755))
                .context(lang::update_install_failed())?;
            let script = "while kill -0 \"$RLINK_PID\" 2>/dev/null; do sleep 0.15; done; rm -f \"$RLINK_PKG\"; mv -f \"$RLINK_NEW\" \"$RLINK_TARGET\" && exec \"$RLINK_TARGET\"";
            Command::new("/bin/sh")
                .current_dir(env::temp_dir())
                .env("RLINK_PID", pid)
                .env("RLINK_PKG", package)
                .env("RLINK_NEW", &staged)
                .env("RLINK_TARGET", image)
                .args(["-c", script])
                .spawn()
                .context(lang::update_install_failed())?;
        }
        super::InstallTarget::Deb | super::InstallTarget::Rpm => {
            let tool = if matches!(target, super::InstallTarget::Deb) {
                "dpkg -i"
            } else {
                "rpm -U"
            };
            let script = format!(
                "while kill -0 \"$RLINK_PID\" 2>/dev/null; do sleep 0.15; done; pkexec {tool} \"$RLINK_PKG\"; status=$?; rm -f \"$RLINK_PKG\"; [ \"$status\" -eq 0 ] && exec /usr/bin/rlink"
            );
            Command::new("/bin/sh")
                .current_dir(env::temp_dir())
                .env("RLINK_PID", pid)
                .env("RLINK_PKG", package)
                .args(["-c", &script])
                .spawn()
                .context(lang::update_install_failed())?;
        }
    }
    Ok(())
}

#[cfg(target_os = "macos")]
pub fn detect_install_target() -> Result<super::InstallTarget> {
    let exe = env::current_exe().context(lang::update_unsupported())?;
    let app = exe
        .parent()
        .and_then(Path::parent)
        .and_then(Path::parent)
        .filter(|p| p.extension().is_some_and(|e| e == "app"))
        .context(lang::update_unsupported())?;
    Ok(super::InstallTarget::AppBundle(app.to_path_buf()))
}

#[cfg(target_os = "macos")]
pub fn launch_installer(target: &super::InstallTarget, package: &Path) -> Result<()> {
    let super::InstallTarget::AppBundle(app) = target;
    let parent = app.parent().context(lang::update_install_failed())?;
    let writable = tempfile::NamedTempFile::new_in(parent).is_ok();
    let mount = tempfile::tempdir()?.keep();
    let stage = parent.join(".RLink-update.app");
    let pid = std::process::id().to_string();
    let script = if writable {
        "while kill -0 \"$RLINK_PID\" 2>/dev/null; do sleep 0.15; done; hdiutil attach -nobrowse -readonly -mountpoint \"$RLINK_MNT\" \"$RLINK_PKG\" || { rm -f \"$RLINK_PKG\"; rmdir \"$RLINK_MNT\"; exit 1; }; rm -rf \"$RLINK_STAGE\"; ditto \"$RLINK_MNT/RLink.app\" \"$RLINK_STAGE\"; status=$?; hdiutil detach \"$RLINK_MNT\" || true; rmdir \"$RLINK_MNT\" || true; rm -f \"$RLINK_PKG\"; [ \"$status\" -eq 0 ] || { rm -rf \"$RLINK_STAGE\"; exit 1; }; bak=\"$RLINK_APP.bak\"; rm -rf \"$bak\"; mv \"$RLINK_APP\" \"$bak\" && { mv \"$RLINK_STAGE\" \"$RLINK_APP\" || { mv \"$bak\" \"$RLINK_APP\"; rm -rf \"$RLINK_STAGE\"; exit 1; }; rm -rf \"$bak\"; /usr/bin/open \"$RLINK_APP\"; }"
    } else {
        "while kill -0 \"$RLINK_PID\" 2>/dev/null; do sleep 0.15; done; hdiutil attach -nobrowse -readonly -mountpoint \"$RLINK_MNT\" \"$RLINK_PKG\" || { rm -f \"$RLINK_PKG\"; rmdir \"$RLINK_MNT\"; exit 1; }; bak=\"$RLINK_APP.bak\"; osascript -e 'on run argv' -e 'set src to item 1 of argv' -e 'set dst to item 2 of argv' -e 'set bak to item 3 of argv' -e 'do shell script \"rm -rf \" & quoted form of bak & \" && mv \" & quoted form of dst & \" \" & quoted form of bak & \" && (ditto \" & quoted form of src & \" \" & quoted form of dst & \" || (mv \" & quoted form of bak & \" \" & quoted form of dst & \"; exit 1)) && rm -rf \" & quoted form of bak\" with administrator privileges' -e 'end run' \"$RLINK_MNT/RLink.app\" \"$RLINK_APP\" \"$bak\"; status=$?; hdiutil detach \"$RLINK_MNT\" || true; rmdir \"$RLINK_MNT\" || true; rm -f \"$RLINK_PKG\"; [ \"$status\" -eq 0 ] && /usr/bin/open \"$RLINK_APP\""
    };
    Command::new("/bin/sh")
        .current_dir(env::temp_dir())
        .env("RLINK_PID", pid)
        .env("RLINK_PKG", package)
        .env("RLINK_APP", app)
        .env("RLINK_MNT", mount)
        .env("RLINK_STAGE", stage)
        .args(["-c", script])
        .spawn()
        .context(lang::update_install_failed())?;
    Ok(())
}

#[cfg(target_os = "macos")]
fn startup(exe: &str) -> Result<(PathBuf, String)> {
    let path = env::home_dir()
        .context(lang::data_missing())?
        .join("Library/LaunchAgents/io.github.Colzry.RLink.plist");
    let escaped = quick_xml::escape::escape(exe);
    Ok((
        path,
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>Label</key><string>io.github.Colzry.RLink</string>
<key>ProgramArguments</key><array><string>{escaped}</string><string>--tray</string></array>
<key>RunAtLoad</key><true/>
<key>LimitLoadToSessionType</key><string>Aqua</string>
</dict></plist>
"#
        ),
    ))
}
