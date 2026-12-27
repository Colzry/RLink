//! Shared commands and per-platform desktop integration.
use anyhow::Result;
use rlink::i18n as lang;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;
#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub use unix::*;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::Tray;
#[cfg(not(target_os = "linux"))]
use std::sync::Arc;
#[cfg(not(target_os = "linux"))]
use tray_icon::{
    Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu},
};
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Show,
    Settings,
    Startup,
    StopAll,
    Quit,
    Start(u64),
    Stop(u64),
    Open(u64),
    Copy(u64),
    Edit(u64),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstallTarget {
    #[cfg(windows)]
    Msi,
    #[cfg(windows)]
    Portable(std::path::PathBuf),
    #[cfg(target_os = "linux")]
    AppImage(std::path::PathBuf),
    #[cfg(target_os = "linux")]
    Deb,
    #[cfg(target_os = "linux")]
    Rpm,
    #[cfg(target_os = "macos")]
    AppBundle(std::path::PathBuf),
}

impl InstallTarget {
    pub fn asset_name(&self, version: &semver::Version) -> Result<String> {
        let name = match self {
            #[cfg(windows)]
            Self::Msi => format!("RLink-{version}-x64.msi"),
            #[cfg(windows)]
            Self::Portable(_) => "RLink.exe".into(),
            #[cfg(target_os = "linux")]
            Self::AppImage(_) => format!("RLink-{version}-linux-x86_64.AppImage"),
            #[cfg(target_os = "linux")]
            Self::Deb => format!("RLink-{version}-linux-amd64.deb"),
            #[cfg(target_os = "linux")]
            Self::Rpm => format!("RLink-{version}-linux-x86_64.rpm"),
            #[cfg(target_os = "macos")]
            Self::AppBundle(_) if cfg!(target_arch = "aarch64") => {
                format!("RLink-{version}-macos-arm64.dmg")
            }
            #[cfg(target_os = "macos")]
            Self::AppBundle(_) if cfg!(target_arch = "x86_64") => {
                format!("RLink-{version}-macos-x86_64.dmg")
            }
            #[cfg(target_os = "macos")]
            Self::AppBundle(_) => anyhow::bail!(lang::update_unsupported()),
        };
        Ok(name)
    }
}
#[cfg(not(target_os = "linux"))]
impl Action {
    fn parse(id: &str) -> Option<Self> {
        Some(match id {
            "show" => Self::Show,
            "settings" | "updates" => Self::Settings,
            "startup" => Self::Startup,
            "disconnect" => Self::StopAll,
            "quit" => Self::Quit,
            _ => {
                let (op, id) = id.split_once(':')?;
                let id = id.parse().ok()?;
                match op {
                    "start" => Self::Start(id),
                    "stop" => Self::Stop(id),
                    "open" => Self::Open(id),
                    "copy" => Self::Copy(id),
                    "edit" => Self::Edit(id),
                    _ => return None,
                }
            }
        })
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Entry {
    pub id: u64,
    pub name: String,
    pub target: String,
    pub share: bool,
    pub active: bool,
    pub failed: bool,
    pub busy: bool,
}
#[derive(Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub entries: Vec<Entry>,
    pub startup: bool,
    pub update: Option<String>,
    pub locked: bool,
}
#[cfg(not(target_os = "linux"))]
impl Snapshot {
    fn menu(&self) -> Result<Menu> {
        let menu = Menu::new();
        menu.append(&MenuItem::with_id("show", lang::show(), true, None))?;
        menu.append(&PredefinedMenuItem::separator())?;
        if self.entries.is_empty() {
            menu.append(&MenuItem::new(lang::no_connections(), false, None))?;
        }
        for e in &self.entries {
            let state = if e.busy {
                lang::busy()
            } else if e.active {
                if e.share {
                    lang::sharing()
                } else {
                    lang::mounted()
                }
            } else if e.failed {
                lang::failed()
            } else {
                lang::offline()
            };
            let name = e
                .name
                .chars()
                .take(36)
                .collect::<String>()
                .replace('&', "&&");
            let sub = Submenu::new(
                format!("{name}   ·   {}   ·   {state}", e.target),
                !self.locked && !e.busy,
            );
            let (op, label) = match (e.share, e.active) {
                (true, true) => ("stop", lang::stop_share()),
                (true, false) => ("start", lang::start_share()),
                (false, true) => ("stop", lang::unmount_drive()),
                #[cfg(windows)]
                (false, false) => ("start", lang::drive()),
                #[cfg(target_os = "macos")]
                (false, false) => ("start", lang::mount()),
            };
            let add = |op: &str, label: &str| {
                sub.append(&MenuItem::with_id(
                    format!("{op}:{}", e.id),
                    label,
                    true,
                    None,
                ))
            };
            add(op, label)?;
            if e.active {
                add("open", lang::open_folder())?;
                if e.share {
                    add("copy", lang::copy_share())?;
                }
            } else {
                add("edit", lang::edit_connection())?;
            }
            menu.append(&sub)?;
        }
        let idle = !self.locked && !self.entries.iter().any(|e| e.busy);
        menu.append(&MenuItem::with_id(
            "disconnect",
            lang::disconnect_all(),
            idle && self.entries.iter().any(|e| e.active),
            None,
        ))?;
        menu.append(&PredefinedMenuItem::separator())?;
        menu.append(&CheckMenuItem::with_id(
            "startup",
            lang::startup(),
            !self.locked,
            self.startup,
            None,
        ))?;
        if let Some(version) = &self.update {
            menu.append(&MenuItem::with_id(
                "updates",
                lang::update_available(version),
                !self.locked,
                None,
            ))?;
        }
        menu.append(&MenuItem::with_id(
            "settings",
            lang::settings(),
            !self.locked,
            None,
        ))?;
        menu.append(&MenuItem::with_id("quit", lang::quit(), !self.locked, None))?;
        Ok(menu)
    }
}

#[cfg(not(target_os = "linux"))]
pub struct Tray {
    icon: TrayIcon,
    last: Option<Snapshot>,
}

#[cfg(not(target_os = "linux"))]
impl Tray {
    pub fn new(wake: cpui::Waker) -> Result<(Self, async_channel::Receiver<Action>)> {
        let (tx, rx) = async_channel::unbounded();
        let left = tx.clone();
        let click_wake = wake.clone();
        TrayIconEvent::set_event_handler(Some(move |event| {
            if matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
            ) {
                let _ = left.try_send(Action::Show);
                click_wake.wake();
            }
        }));
        MenuEvent::set_event_handler(Some(Arc::new(move |event| {
            if let Some(action) = Action::parse(event.id.as_ref()) {
                let _ = tx.try_send(action);
                wake.wake();
            }
        })));
        #[cfg(windows)]
        let image = Icon::from_resource(1, Some((32, 32)))?;
        #[cfg(target_os = "macos")]
        let image = Icon::from_rgba(tray_pixels()?, 32, 32)?;
        let icon = TrayIconBuilder::new()
            .with_icon(image)
            .with_tooltip("RLink")
            .with_menu_on_left_click(false)
            .with_menu_on_right_click(true)
            .build()?;
        Ok((Self { icon, last: None }, rx))
    }
    pub fn update(&mut self, snapshot: Snapshot) -> Result<()> {
        if self.last.as_ref() == Some(&snapshot) {
            return Ok(());
        }
        let mounts = snapshot
            .entries
            .iter()
            .filter(|e| !e.share && e.active)
            .count();
        let shares = snapshot
            .entries
            .iter()
            .filter(|e| e.share && e.active)
            .count();
        self.icon.set_menu(Some(Box::new(snapshot.menu()?)));
        let _ = self.icon.set_tooltip(Some(lang::tooltip(mounts, shares)));
        self.last = Some(snapshot);
        Ok(())
    }
    pub fn invalidate(&mut self) {
        self.last = None
    }
}
