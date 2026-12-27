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
                    Action::Copy(_) if running && p.share() => match desktop::copy(&p.address()) {
                        Ok(()) => self.notify(false, lang::copied().into()),
                        Err(_) => self.notify(true, lang::clipboard_error().into()),
                    },
                    Action::Open(_) if running => {
                        let path = if p.share() {
                            p.path.clone()
                        } else {
                            p.mount_path()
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

    pub(super) fn install_update(&mut self) {
        if let Some(path) = self.updates.ready_package().map(std::path::Path::to_owned) {
            self.apply_ready_update(path);
            return;
        }
        if matches!(
            self.updates.download,
            updates::DownloadStatus::Downloading { .. }
        ) {
            return;
        }
        let Some(update) = self.updates.available().cloned() else {
            return;
        };
        let target = match desktop::detect_install_target() {
            Ok(t) => t,
            Err(e) => {
                self.updates.download =
                    updates::DownloadStatus::Failed(updates::DownloadError::MissingAsset);
                self.notify(true, format!("{e:#}"));
                return;
            }
        };
        let asset_name = match target.asset_name(&update.version) {
            Ok(name) => name,
            Err(e) => {
                self.updates.download =
                    updates::DownloadStatus::Failed(updates::DownloadError::MissingAsset);
                self.notify(true, format!("{e:#}"));
                return;
            }
        };
        let package = match update.package(&asset_name) {
            Ok(pkg) => pkg,
            Err(e) => {
                let msg = self.download_error_message(&e);
                self.updates.download = updates::DownloadStatus::Failed(e);
                self.notify(true, msg);
                return;
            }
        };
        let dest = self.dir.join("updates").join(update.version.to_string());
        self.updates.download = updates::DownloadStatus::Downloading {
            received: 0,
            total: package.size,
        };
        self.updates.dismissed = false;
        let tx = self.tx.clone();
        let wake = self.waker.clone().unwrap();
        let version = update.version.clone();
        thread::spawn(move || {
            let result = updates::download(&package, &dest, |received, total| {
                let _ = tx.send(Box::new(move |this| {
                    if matches!(
                        this.updates.download,
                        updates::DownloadStatus::Downloading { .. }
                    ) {
                        this.updates.download =
                            updates::DownloadStatus::Downloading { received, total };
                    }
                }));
                wake.wake();
            });
            let _ = tx.send(Box::new(move |this| match result {
                Ok(path) => {
                    this.updates.download = updates::DownloadStatus::Ready(path.clone());
                    this.log(false, lang::update_ready(&version));
                    this.apply_ready_update(path);
                }
                Err(e) => {
                    let msg = this.download_error_message(&e);
                    this.updates.download = updates::DownloadStatus::Failed(e);
                    this.notify(true, msg);
                }
            }));
            wake.wake();
        });
    }

    fn apply_ready_update(&mut self, _path: PathBuf) {
        if self.closing || self.stopping_all || self.confirm.is_some() {
            return;
        }
        if !self.pending.is_empty() {
            self.notify(true, lang::wait_to_quit().into());
            self.show = true;
            return;
        }
        if !self.sessions.is_empty() {
            self.confirm = Some(Confirmation::InstallUpdate);
            self.show = true;
            return;
        }
        match self.start_update_installer() {
            Ok(()) => self.quit = true,
            Err(e) => self.notify(true, format!("{e:#}")),
        }
    }

    pub(super) fn start_update_installer(&self) -> Result<()> {
        use anyhow::Context as _;
        let target = desktop::detect_install_target()?;
        let path = self
            .updates
            .ready_package()
            .context(lang::update_install_failed())?;
        desktop::launch_installer(&target, path)
    }

    fn download_error_message(&self, error: &updates::DownloadError) -> String {
        use updates::DownloadError;
        match error {
            DownloadError::MissingAsset => lang::update_missing_asset().into(),
            DownloadError::MissingChecksum => lang::update_missing_checksum().into(),
            DownloadError::InvalidUrl => lang::update_invalid_url().into(),
            DownloadError::TooLarge => lang::update_too_large().into(),
            DownloadError::Network => lang::update_network().into(),
            DownloadError::Limited => lang::update_limited().into(),
            DownloadError::Http(code) => lang::update_download_http(code),
            DownloadError::Checksum => lang::update_checksum_failed().into(),
            DownloadError::Io => lang::update_io_failed().into(),
        }
    }

    pub(super) fn update_message(&self) -> String {
        use updates::{CheckError, DownloadStatus, Status};
        if let Some(update) = self.updates.available() {
            match &self.updates.download {
                DownloadStatus::Idle => return lang::update_available(&update.version),
                DownloadStatus::Downloading { received, total } => {
                    return if let Some(percent) = received.saturating_mul(100).checked_div(*total) {
                        lang::downloading_percent(&update.version, percent.min(100))
                    } else {
                        lang::downloading_bytes(
                            &update.version,
                            format!("{:.1}", *received as f64 / (1024.0 * 1024.0)),
                        )
                    };
                }
                DownloadStatus::Ready(_) => return lang::update_ready(&update.version),
                DownloadStatus::Failed(e) => return self.download_error_message(e),
            }
        }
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
        if let Err(e) = desktop::open_folder(path) {
            self.notify(true, e.to_string())
        }
    }
}
