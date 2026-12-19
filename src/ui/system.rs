use super::*;
use desktop::{Entry, Snapshot};

impl Workspace {
    pub(super) fn snapshot(&self) -> Snapshot {
        Snapshot {
            entries: self
                .profiles
                .iter()
                .map(|p| Entry {
                    id: p.id,
                    name: p.name.clone(),
                    target: if p.share() {
                        lang::port_number(p.port)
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
            update: self.updates.available().map(|u| u.version.to_string()),
        }
    }

    pub(super) fn request_exit(&mut self) {
        if !self.pending.is_empty() {
            self.notify(true, lang::wait_to_quit().into());
            self.show = true;
        } else if self.sessions.is_empty() {
            self.quit = true
        } else {
            self.confirm = Some(Confirmation::Exit);
            self.show = true
        }
    }
    pub(super) fn action(&mut self, a: Action) {
        if self.confirm.is_some() || self.stopping_all || self.closing {
            self.show = true;
            return;
        }
        match a {
            Action::Show => self.show = true,
            Action::Settings => {
                self.navigate(Page::Environment);
                self.show = true
            }
            Action::Startup => {
                if let Some(tray) = &mut self.tray {
                    tray.invalidate()
                }
                let enabled = !self.autostart;
                match desktop::set_autostart(enabled) {
                    Ok(()) => {
                        self.autostart = enabled;
                        self.notify(
                            false,
                            if enabled {
                                lang::startup_on()
                            } else {
                                lang::startup_off()
                            }
                            .into(),
                        )
                    }
                    Err(e) => {
                        self.show = true;
                        self.notify(true, lang::startup_error(e))
                    }
                }
            }
            Action::Quit => self.request_exit(),
            Action::StopAll => {
                if self.pending.is_empty() && !self.sessions.is_empty() {
                    self.confirm = Some(Confirmation::Disconnect);
                    self.show = true
                }
            }
            Action::Start(id)
            | Action::Stop(id)
            | Action::Edit(id)
            | Action::Open(id)
            | Action::Copy(id) => {
                if self.pending.contains(&id) || self.startup_mounts.contains(&id) {
                    return;
                }
                let Some(p) = self.profiles.iter().find(|p| p.id == id) else {
                    return;
                };
                let running = self.sessions.contains_key(&id);
                match a {
                    Action::Start(_) if !running => {
                        if self.form.as_ref().is_some_and(|f| f.p.id == id) {
                            self.show = true;
                            self.notify(true, lang::finish_edit().into())
                        } else {
                            self.toggle(id)
                        }
                    }
                    Action::Stop(_) if running => self.toggle(id),
                    Action::Edit(_) if !running => {
                        self.edit(p.clone());
                        self.show = true
                    }
                    Action::Copy(_) if running && p.share() => {
                        match clipboard_win::set_clipboard_string(&p.address()) {
                            Ok(()) => self.notify(false, lang::copied().into()),
                            Err(_) => self.notify(true, lang::clipboard_error().into()),
                        }
                    }
                    Action::Open(_) if running => {
                        let path = if p.share() {
                            p.path.clone()
                        } else {
                            format!("{}\\", p.drive)
                        };
                        self.open(&path)
                    }
                    _ => {}
                }
            }
        }
    }
    pub(super) fn check_updates(&mut self, manual: bool) {
        if !self.updates.begin(manual) {
            return;
        }
        self.spawn(updates::check, move |this, result| {
            this.updates.status = updates::Status::Finished(result);
            if manual || !matches!(this.updates.status, updates::Status::Finished(Ok(None))) {
                this.log(
                    matches!(this.updates.status, updates::Status::Finished(Err(_))),
                    this.update_message(),
                );
            }
        });
    }

    pub(super) fn update_message(&self) -> String {
        use updates::{CheckError, Status};
        match &self.updates.status {
            Status::Idle => lang::update_help().into(),
            Status::Checking => lang::checking().into(),
            Status::Finished(Ok(Some(update))) => lang::update_available(&update.version),
            Status::Finished(Ok(None)) => lang::up_to_date().into(),
            Status::Finished(Err(CheckError::Limited)) => lang::update_limited().into(),
            Status::Finished(Err(CheckError::Http(code))) => lang::update_http(code),
            Status::Finished(Err(CheckError::Network)) => lang::update_network().into(),
            Status::Finished(Err(CheckError::Invalid)) => lang::update_invalid().into(),
        }
    }
    pub(super) fn open_github(&mut self, url: &str) {
        if let Err(e) = desktop::open_github(url) {
            self.notify(true, e.to_string())
        }
    }
    pub(super) fn open(&mut self, path: &str) {
        if let Err(e) = std::process::Command::new("explorer.exe").arg(path).spawn() {
            self.notify(true, e.to_string())
        }
    }
}
