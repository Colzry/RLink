use super::*;
use desktop::{Action, Entry, Snapshot, Tray};

impl Workspace {
    fn snapshot(&self) -> Snapshot {
        Snapshot {
            entries: self
                .profiles
                .iter()
                .map(|p| Entry {
                    id: p.id,
                    name: p.name.clone(),
                    target: if p.share() {
                        format!("端口 {}", p.port)
                    } else {
                        p.drive.clone()
                    },
                    share: p.share(),
                    active: self.sessions.contains_key(&p.id),
                    busy: self.pending.contains(&p.id) || self.startup_mounts.contains(&p.id),
                    failed: self.failed.contains(&p.id),
                })
                .collect(),
            locked: self.closing || self.stopping_all || self.confirm.is_some(),
            startup: self.autostart,
        }
    }
    pub(super) fn setup_tray(&mut self, w: &Window, cx: &mut Context<Self>) -> Result<()> {
        let (mut tray, rx) = Tray::new()?;
        tray.update(self.snapshot())?;
        self.tray = Some(tray);
        // Sync on entity changes, not on paint: GPUI can skip rendering while hidden.
        cx.observe_self(|this, cx| {
            let snapshot = this.snapshot();
            if let Some(tray) = this.tray.as_mut()
                && let Err(e) = tray.update(snapshot)
            {
                this.tray = None;
                this.notify(true, format!("托盘菜单更新失败 · {e}"), cx);
            }
        })
        .detach();
        cx.spawn_in(w, async move |weak, cx| {
            while let Ok(action) = rx.recv().await {
                if weak
                    .update_in(cx, |this, w, cx| {
                        this.handle_action(action, w, cx);
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        Ok(())
    }
    fn handle_action(&mut self, action: Action, w: &mut Window, cx: &mut Context<Self>) {
        if self.closing || self.stopping_all || self.confirm.is_some() {
            desktop::show(w);
            return;
        }
        match action {
            Action::Show => desktop::show(w),
            Action::Settings => {
                self.navigate(Page::Environment, w, cx);
                desktop::show(w);
            }
            Action::Startup => {
                if let Some(tray) = &mut self.tray {
                    tray.invalidate()
                }
                if !self.change_startup(!self.autostart, cx) {
                    desktop::show(w)
                }
            }
            Action::Quit => {
                if !self.sessions.is_empty() || !self.pending.is_empty() {
                    desktop::show(w)
                }
                self.request_exit(cx);
            }
            Action::StopAll => {
                if self.pending.is_empty() && !self.sessions.is_empty() {
                    self.confirm = Some(Confirmation::Disconnect);
                    desktop::show(w);
                }
            }
            Action::Start(id)
            | Action::Stop(id)
            | Action::Copy(id)
            | Action::Open(id)
            | Action::Edit(id) => {
                // A menu click can arrive after a pending operation has completed.
                let Some(p) = self.profiles.iter().find(|p| p.id == id) else {
                    return;
                };
                if self.pending.contains(&id) || self.startup_mounts.contains(&id) {
                    return;
                }
                let running = self.sessions.contains_key(&id);
                match action {
                    Action::Open(_) if running => self.open_folder(id, cx),
                    Action::Copy(_) if running && p.share() => self.copy_address(id, cx),
                    Action::Edit(_) if !running => {
                        self.edit(p.clone(), w, cx);
                        desktop::show(w);
                    }
                    Action::Stop(_) if running => self.toggle(id, cx),
                    Action::Start(_) if !running => {
                        if self.form.as_ref().is_some_and(|f| f.id() == id) {
                            self.notify(true, "请先完成当前连接的编辑".into(), cx);
                            desktop::show(w);
                        } else {
                            self.toggle(id, cx)
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    pub(super) fn request_exit(&mut self, cx: &mut Context<Self>) {
        if !self.pending.is_empty() {
            self.notify(true, "操作进行中，请稍后再退出".into(), cx);
        } else if !self.sessions.is_empty() {
            self.confirm = Some(Confirmation::Exit);
            cx.notify();
        } else {
            cx.quit()
        }
    }
    pub(super) fn refresh_startup(&mut self, cx: &mut Context<Self>) {
        match desktop::autostart() {
            Ok(enabled) => self.autostart = enabled,
            Err(e) => self.notify(true, format!("无法读取开机自启动设置 · {e}"), cx),
        }
    }
    pub(super) fn change_startup(&mut self, enabled: bool, cx: &mut Context<Self>) -> bool {
        match desktop::set_autostart(enabled) {
            Ok(()) => {
                self.autostart = enabled;
                self.notify(
                    false,
                    if enabled {
                        "已开启开机自启动，登录后将在托盘运行"
                    } else {
                        "已关闭开机自启动"
                    }
                    .into(),
                    cx,
                );
                true
            }
            Err(e) => {
                self.refresh_startup(cx);
                self.notify(true, format!("自启动设置失败 · {e:#}"), cx);
                false
            }
        }
    }
    pub(super) fn copy_address(&mut self, id: u64, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(self.profile(id).address()));
        self.notify(false, "已复制 WebDAV 地址".into(), cx)
    }
    pub(super) fn open_folder(&mut self, id: u64, cx: &mut Context<Self>) {
        let p = self.profile(id);
        let path = if p.share() {
            p.path.clone()
        } else {
            format!("{}\\", p.drive)
        };
        if let Err(e) = std::process::Command::new("explorer.exe").arg(path).spawn() {
            self.notify(true, e.to_string(), cx)
        }
    }
}
