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
