//! Windows integration. Only the UI thread owns the icon and the native menu.
use anyhow::{Context, Result, ensure};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{env, io::ErrorKind, path::Path, sync::Arc};
use tray_icon::{
    Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu},
};
use windows_sys::{
    Win32::{Foundation::HWND, UI::WindowsAndMessaging::*},
    core::w,
};
use winreg::{
    RegKey,
    enums::{HKEY_CURRENT_USER, KEY_SET_VALUE},
};

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const APP_NAME: &str = "RLink";

fn startup_command(exe: &Path) -> Result<String> {
    let path = exe.to_str().context("程序路径无法编码")?;
    let command = format!("\"{path}\" --tray");
    ensure!(
        command.encode_utf16().count() <= 260,
        "程序路径太长，请移到较短的目录再开启自启动"
    );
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
    ensure!(autostart()? == enabled, "无法更新开机自启动设置");
    Ok(())
}

fn handle(window: &gpui_kit::Window) -> Result<HWND> {
    let RawWindowHandle::Win32(raw) = HasWindowHandle::window_handle(window)
        .map_err(|_| anyhow::anyhow!("无法获取窗口句柄"))?
        .as_raw()
    else {
        anyhow::bail!("需要 Windows 桌面")
    };
    Ok(raw.hwnd.get() as HWND)
}

pub fn hide(window: &gpui_kit::Window) -> Result<()> {
    // Posting the visibility change avoids re-entering GPUI's WM_CLOSE handler.
    if unsafe { ShowWindowAsync(handle(window)?, SW_HIDE) } == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}

fn restore(hwnd: HWND) {
    unsafe {
        let mode = if IsIconic(hwnd) != 0 {
            SW_RESTORE
        } else {
            SW_SHOW
        };
        ShowWindowAsync(hwnd, mode);
        SetForegroundWindow(hwnd);
    }
}

pub fn show(window: &gpui_kit::Window) {
    if let Ok(hwnd) = handle(window) {
        restore(hwnd);
    }
    window.activate_window();
}

pub fn reveal_existing() -> bool {
    // GPUI uses this class name on Windows. The caller already checked the
    // per-user instance lock; a hidden top-level window is still discoverable.
    let hwnd = unsafe { FindWindowW(w!("Zed::Window"), w!("RLink")) };
    if hwnd.is_null() {
        return false;
    }
    restore(hwnd);
    true
}

#[derive(PartialEq, Eq, Debug)]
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
impl Action {
    fn parse(id: &str) -> Option<Self> {
        Some(match id {
            "show" => Self::Show,
            "settings" => Self::Settings,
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

#[derive(PartialEq, Eq)]
pub struct Entry {
    pub id: u64,
    pub name: String,
    pub target: String,
    pub share: bool,
    pub active: bool,
    pub failed: bool,
    pub busy: bool,
}
#[derive(PartialEq, Eq)]
pub struct Snapshot {
    pub entries: Vec<Entry>,
    pub startup: bool,
    pub locked: bool,
}
impl Snapshot {
    fn menu(&self) -> Result<Menu> {
        let menu = Menu::new();
        menu.append(&MenuItem::with_id("show", "显示主窗口", true, None))?;
        menu.append(&PredefinedMenuItem::separator())?;
        if self.entries.is_empty() {
            menu.append(&MenuItem::new("暂无已保存的连接", false, None))?;
        }
        for e in &self.entries {
            let state = if e.busy {
                "处理中"
            } else if e.active {
                if e.share { "分享中" } else { "已挂载" }
            } else if e.failed {
                "连接失败"
            } else {
                "未连接"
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
                (true, true) => ("stop", "停止分享"),
                (true, false) => ("start", "启动分享"),
                (false, true) => ("stop", "卸载盘符"),
                (false, false) => ("start", "挂载盘符"),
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
                add("open", "打开文件夹")?;
                if e.share {
                    add("copy", "复制分享地址")?;
                }
            } else {
                add("edit", "编辑连接")?;
            }
            menu.append(&sub)?;
        }
        let idle = !self.locked && !self.entries.iter().any(|e| e.busy);
        menu.append(&MenuItem::with_id(
            "disconnect",
            "全部断开",
            idle && self.entries.iter().any(|e| e.active),
            None,
        ))?;
        menu.append(&PredefinedMenuItem::separator())?;
        menu.append(&CheckMenuItem::with_id(
            "startup",
            "开机自启动",
            !self.locked,
            self.startup,
            None,
        ))?;
        menu.append(&MenuItem::with_id("settings", "设置", !self.locked, None))?;
        menu.append(&MenuItem::with_id("quit", "退出 RLink", !self.locked, None))?;
        Ok(menu)
    }
}

pub struct Tray {
    icon: TrayIcon,
    last: Option<Snapshot>,
}

impl Tray {
    pub fn new() -> Result<(Self, async_channel::Receiver<Action>)> {
        let (tx, rx) = async_channel::unbounded();
        let left = tx.clone();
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
            }
        }));
        MenuEvent::set_event_handler(Some(Arc::new(move |event| {
            if let Some(action) = Action::parse(event.id.as_ref()) {
                let _ = tx.try_send(action);
            }
        })));
        let icon = TrayIconBuilder::new()
            .with_icon(Icon::from_resource(1, Some((32, 32)))?)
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
        let _ = self.icon.set_tooltip(Some(format!(
            "RLink  ·  {mounts} 个已挂载  ·  {shares} 个分享中"
        )));
        self.last = Some(snapshot);
        Ok(())
    }
    pub fn invalidate(&mut self) {
        self.last = None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tray_icon::menu::ContextMenu;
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
    #[ignore = "Requires an interactive Windows desktop."]
    fn native_tray_commands() -> Result<()> {
        let (tray, events) = Tray::new()?;
        let mut snapshot = Snapshot {
            locked: false,
            startup: false,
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
                    (7, Action::Quit),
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
