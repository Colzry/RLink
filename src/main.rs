#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use rlink::{i18n as lang, model};
mod desktop;
mod ui;
mod updates;

use anyhow::{Context as _, Result};
use cpui::{Bitmap, Color, Options, Theme};

fn run() -> Result<()> {
    let dir = model::data_dir()?;
    lang::Language::init(&dir);
    let restore = desktop::RestoreEvent::new(&dir)?;
    let background = std::env::args_os().any(|a| a == "--tray");
    let lock = std::fs::File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join("instance.lock"))?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(std::fs::TryLockError::WouldBlock) => {
            if !background {
                restore.signal()?;
            }
            return Ok(());
        }
        Err(e) => return Err(e).context(lang::lock_failed()),
    }
    let profiles = model::load(&dir).context(lang::profiles_error())?;
    let options = Options::new("RLink")
        .size(1080, 720)
        .centered()
        .min_size(900, 600)
        .theme(theme())
        .icon(Bitmap::from_png(include_bytes!(concat!(
            env!("OUT_DIR"),
            "/icon.png"
        )))?)
        .visible(!background)
        .focused(!background);
    cpui::run(options, ui::Workspace::new(profiles, dir, restore)?)
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    drop(lock);
    Ok(())
}

fn theme() -> Theme {
    let mut theme = Theme::light()
        .with_accent(Color::hex(0x335eea))
        .with_font_size(14)
        .with_radius(8);
    theme.foreground = Color::hex(0x18263f);
    theme.muted_foreground = Color::hex(0x697994);
    theme.border = Color::hex(0xe1e7f1);
    theme
}

fn main() {
    #[cfg(target_os = "linux")]
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "--version")
    {
        println!("RLink {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    if let Err(e) = run() {
        rfd::MessageDialog::new()
            .set_title("RLink")
            .set_level(rfd::MessageLevel::Error)
            .set_description(format!("{e:#}"))
            .show();
    }
}
