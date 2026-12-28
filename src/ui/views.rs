use super::*;
const BLUE: Color = Color::hex(0x335eea);
const WHITE: Color = Color::hex(0xffffff);
const INK: Color = Color::hex(0x18263f);
const MUTED: Color = Color::hex(0x697994);
const PALE: Color = Color::hex(0xf5f7fc);
const LINE: Color = Color::hex(0xe1e7f1);
const GREEN: Color = Color::hex(0x078862);
const RED: Color = Color::hex(0xbe3e49);
fn badge(ui: &mut Ui, i: I, fg: Color, bg: Color) {
    ui.row()
        .size(40, 40)
        .rounded(11)
        .bg(bg)
        .center()
        .children(|ui| {
            ui.icon(i).size(22).text_color(fg);
        });
}
fn protocol(ui: &mut Ui, k: Kind) {
    let (i, fg, bg) = match k {
        Kind::Dav => (I::Cloud, BLUE, 0xe9efff),
        Kind::OpenList => (I::Layers, Color::hex(0x4f46e5), 0xeeecff),
        Kind::Smb => (I::Server, Color::hex(0x7351d6), 0xf1ebff),
        Kind::Nfs => (I::Database, Color::hex(0x475569), 0xedf1f6),
        Kind::Ftp => (I::ArrowLeftRight, Color::hex(0xc9750c), 0xfff2d9),
        Kind::Sftp => (I::LockKeyhole, Color::hex(0x0d7a8a), 0xe2f6f8),
        Kind::Dlna => (I::Film, Color::hex(0xc2255c), 0xffe8ef),
        Kind::Share => (I::FolderPlus, GREEN, 0xdff8f0),
    };
    badge(ui, i, fg, Color::hex(bg))
}
fn card<'u, 'a>(ui: &'u mut Ui<'a>) -> cpui::Container<'u, 'a> {
    ui.column()
        .w_fill()
        .bg(WHITE)
        .border(1, LINE)
        .rounded(14)
        .p(18)
        .gap(12)
}
fn heading(ui: &mut Ui, title: &str) {
    ui.text(title).font_bold().text_size(26);
}
fn label(ui: &mut Ui, text: &str) {
    ui.text(text).font_semibold().text_size(16);
}
fn card_text(ui: &mut Ui, title: &str, detail: &str) {
    ui.column().w_fill().gap(4).children(|ui| {
        label(ui, title);
        hint(ui, detail);
    });
}
fn hint(ui: &mut Ui, text: impl std::fmt::Display) {
    ui.text(text).text_size(13).text_color(MUTED);
}
impl Workspace {
    fn confirmation(&mut self, ui: &mut Ui, action: Confirmation) {
        let (title, body, ok) = match action {
            Confirmation::Exit => (
                lang::quit_title(),
                lang::quit_body().to_owned(),
                lang::quit_confirm(),
            ),
            Confirmation::Disconnect => (
                lang::disconnect_title(),
                lang::disconnect_body().to_owned(),
                lang::disconnect_all(),
            ),
            Confirmation::InstallUpdate => (
                lang::update_title(),
                lang::update_body().to_owned(),
                lang::update_confirm(),
            ),
            Confirmation::Remove(id) => (
                lang::remove_title(),
                lang::remove_body(&self.profile(id).name),
                lang::remove_profile(),
            ),
        };

        ui.column().fill().center().bg(PALE).children(|ui| {
            card(ui).w(450).gap(20).p(24).children(|ui| {
                ui.text(title).font_bold().text_size(20);
                ui.text(body).muted().w_fill();
                ui.row().w_fill().justify_end().gap(10).children(|ui| {
                    if ui.button(lang::cancel()).outline().clicked() {
                        self.confirm = None
                    }
                    if ui.button(ok).primary().clicked() {
                        self.confirm = None;
                        match action {
                            Confirmation::Exit | Confirmation::Disconnect => {
                                self.closing = matches!(action, Confirmation::Exit);
                                self.stopping_all = true;
                                self.advance_batch();
                            }
                            Confirmation::InstallUpdate => {
                                self.installing_update = true;
                                self.closing = true;
                                self.stopping_all = true;
                                self.advance_batch();
                            }
                            Confirmation::Remove(id) => self.remove(id),
                        }
                    }
                })
            })
        })
    }
    fn sidebar(&mut self, ui: &mut Ui) {
        ui.column()
            .w(202)
            .h_fill()
            .bg(WHITE)
            .px(15)
            .py(24)
            .gap(6)
            .children(|ui| {
                ui.row().gap(11).items_center().px(7).children(|ui| {
                    ui.image(&self.icon).size(39, 39);
                    ui.text("RLink").text_size(23).font_bold();
                });
                for (page, icon) in [
                    (Page::All, I::Table),
                    (Page::Mounts, I::HardDrive),
                    (Page::Shares, I::FolderPlus),
                    (Page::Logs, I::FileText),
                    (Page::Environment, I::Settings),
                ] {
                    if matches!(page, Page::All | Page::Logs) {
                        ui.column().h(12).children(|_| {});
                        ui.row().px(10).py(5).children(|ui| {
                            hint(
                                ui,
                                if page == Page::All {
                                    lang::workspace()
                                } else {
                                    lang::tools()
                                },
                            )
                        });
                    }
                    let selected = self.page == page;
                    let color = if selected { BLUE } else { Color::hex(0x52617a) };
                    let (_, r) = ui
                        .row()
                        .w_fill()
                        .h(43)
                        .items_center()
                        .px(12)
                        .gap(11)
                        .rounded(9)
                        .bg(if selected {
                            Color::hex(0xeaf0ff)
                        } else {
                            WHITE
                        })
                        .hover(|s| s.bg(Color::hex(0xeff3ff)))
                        .children_with_response(|ui| {
                            ui.icon(icon).size(18).text_color(color);
                            ui.text(page.title()).font_semibold().text_color(color);
                            if matches!(page, Page::Mounts | Page::Shares) {
                                ui.spacer();
                                ui.text(self.profiles.iter().filter(|p| page.accepts(p)).count())
                                    .text_size(12)
                                    .text_color(color);
                            }
                        });
                    if r.clicked() {
                        self.navigate(page)
                    }
                }
                ui.spacer();
                ui.column().px(10).gap(7).children(|ui| {
                    hint(ui, concat!("RLink   v", env!("CARGO_PKG_VERSION")));
                });
            });
    }
    fn connections(&mut self, ui: &mut Ui) {
        let shares = self
            .profiles
            .iter()
            .filter(|p| p.share() && self.sessions.contains_key(&p.id))
            .count();
        ui.row()
            .w_fill()
            .items_center()
            .justify_between()
            .children(|ui| {
                ui.column().gap(5).children(|ui| {
                    heading(ui, self.page.title());
                    hint(ui, lang::counts(self.sessions.len() - shares, shares));
                });
                if !self.sessions.is_empty()
                    && self.pending.is_empty()
                    && ui.button(lang::disconnect_all()).outline().clicked()
                {
                    self.action(Action::StopAll)
                }
            });
        ui.column().w_fill().gap(12).children(|ui| {
            label(
                ui,
                if self.page == Page::Shares {
                    lang::new_share()
                } else {
                    lang::quick_add()
                },
            );
            let protocols = [
                (Kind::Dav, lang::dav_description()),
                (Kind::OpenList, lang::openlist_description()),
                (Kind::Smb, lang::smb_description()),
                (Kind::Nfs, lang::nfs_description()),
                (Kind::Ftp, lang::ftp_description()),
                (Kind::Sftp, lang::sftp_description()),
                (Kind::Dlna, lang::dlna_description()),
                (Kind::Share, lang::share_description()),
            ];
            let visible = match self.page {
                Page::Mounts => &protocols[..7],
                Page::Shares => &protocols[7..],
                _ => &protocols[..],
            };
            let columns = if visible.len() >= 7 {
                if ui.window_size().0 < 1060. { 2 } else { 4 }
            } else if visible.len() == 6
                || (visible.len() == 5 && ui.window_size().0 < 1180.)
            {
                3
            } else if visible.len() == 4 && ui.window_size().0 < 1060. {
                2
            } else {
                visible.len()
            };
            for row in visible.chunks(columns) {
                ui.row().w_fill().gap(12).children(|ui| {
                    for &(kind, detail) in row {
                        let (_, response) = card(ui)
                            .px(13)
                            .py(16)
                            .hover(|s| s.border(1, BLUE))
                            .children_with_response(|ui| {
                                ui.row().w_fill().items_center().gap(10).children(|ui| {
                                    protocol(ui, kind);
                                    card_text(ui, kind.label(), detail);
                                });
                            });
                        if response.clicked() {
                            self.edit(Profile::new(kind, &self.profiles))
                        }
                    }
                    for _ in row.len()..columns {
                        ui.column().w_fill().children(|_| {});
                    }
                });
            }
        });
        ui.column().w_fill().gap(11).children(|ui| {
            ui.row().items_center().w_fill().gap(10).children(|ui| {
                label(ui, lang::saved());
                ui.spacer();
                ui.text_input(&mut self.search)
                    .placeholder(lang::search())
                    .w(214);
            });
            let query = self.search.trim().to_lowercase();
            let ids = self
                .profiles
                .iter()
                .filter(|p| {
                    self.page.accepts(p)
                        && [&p.name, &p.address(), &p.path, &p.drive]
                            .iter()
                            .any(|s| s.to_lowercase().contains(&query))
                })
                .map(|p| p.id)
                .collect::<Vec<_>>();
            if ids.is_empty() {
                let (title, detail) = if query.is_empty() {
                    (lang::empty(), lang::empty_hint())
                } else {
                    (lang::no_match(), lang::search_hint())
                };
                card(ui).h(190).center().children(|ui| {
                    ui.row().items_center().gap(12).children(|ui| {
                        ui.image(&self.art).size(168, 80);
                        ui.column().gap(6).children(|ui| {
                            label(ui, title);
                            hint(ui, detail);
                        });
                    });
                });
            }
            for id in ids {
                ui.key(id, |ui| self.item(ui, id));
            }
        });
    }
    fn item(&mut self, ui: &mut Ui, id: u64) {
        let p = self.profile(id);
        let busy = self.pending.contains(&id) || self.startup_mounts.contains(&id);
        let running = self.sessions.contains_key(&id);
        let (state, fg) = if busy {
            (lang::busy(), BLUE)
        } else if running {
            (
                if p.share() {
                    lang::sharing()
                } else {
                    lang::mounted()
                },
                GREEN,
            )
        } else if self.failed.contains(&id) {
            (lang::start_failed(), RED)
        } else {
            (lang::offline(), MUTED)
        };
        let mut action = None;
        let mut manage_url = None;
        let mut remove = false;
        card(ui).p(15).children(|ui| {
            ui.row().w_fill().gap(12).items_center().children(|ui| {
                protocol(ui, p.kind);
                ui.column().w_fill().gap(5).children(|ui| {
                    ui.row().w_fill().items_center().gap(9).children(|ui| {
                        ui.text(&p.name).text_size(15).font_semibold().truncate();
                        ui.text(state).text_color(fg).text_size(12);
                    });
                    ui.text(format!(
                        "{}   ·   {}   ·   {}{}",
                        if p.share() {
                            p.address()
                        } else {
                            p.drive.clone()
                        },
                        if p.readonly {
                            lang::read_only()
                        } else {
                            lang::read_write()
                        },
                        if p.share() {
                            p.path.clone()
                        } else {
                            p.address()
                        },
                        if p.auto { lang::auto_suffix() } else { "" }
                    ))
                    .text_size(12)
                    .muted()
                    .truncate()
                    .w_fill();
                });
                if !busy {
                    if running {
                        if p.kind == Kind::OpenList
                            && let Ok(url) = p.admin_url()
                            && ui.button(lang::openlist_manage()).outline().clicked()
                        {
                            manage_url = Some(url);
                        }
                        if p.share() && ui.button(lang::copy_url()).outline().clicked() {
                            action = Some(Action::Copy(id))
                        }
                        if ui.button(lang::open()).outline().clicked() {
                            action = Some(Action::Open(id))
                        }
                        if ui
                            .button(if p.share() {
                                lang::stop()
                            } else {
                                lang::unmount()
                            })
                            .outline()
                            .clicked()
                        {
                            action = Some(Action::Stop(id))
                        }
                    } else {
                        if ui.button(lang::edit()).outline().clicked() {
                            action = Some(Action::Edit(id))
                        }
                        remove = ui.button(lang::remove()).outline().clicked();
                        if ui
                            .button(if p.share() {
                                lang::share()
                            } else {
                                lang::mount()
                            })
                            .primary()
                            .clicked()
                        {
                            action = Some(Action::Start(id))
                        }
                    }
                }
            })
        });
        if let Some(url) = manage_url {
            self.open_github(&url);
        }
        if remove {
            self.confirm = Some(Confirmation::Remove(id))
        }
        if let Some(a) = action {
            self.action(a)
        }
    }
    fn update_settings(&mut self, ui: &mut Ui) {
        card(ui).children(|ui| {
            ui.row().w_fill().items_center().gap(12).children(|ui| {
                badge(ui, I::Refresh, BLUE, Color::hex(0xeaf0ff));
                card_text(ui, lang::auto_check(), lang::update_help());
                let mut enabled = self.updates.automatic;
                if ui.switch(&mut enabled, "").changed()
                    && let Err(e) = self.updates.set_automatic(&self.dir, enabled)
                {
                    self.notify(true, lang::update_save_failed(e));
                }
            });
            ui.separator();
            ui.row().w_fill().items_center().gap(10).children(|ui| {
                ui.text(concat!("RLink v", env!("CARGO_PKG_VERSION")))
                    .font_semibold();
                let downloading = matches!(
                    self.updates.download,
                    updates::DownloadStatus::Downloading { .. }
                );
                let ready = matches!(self.updates.download, updates::DownloadStatus::Ready(_));
                let failed = matches!(self.updates.download, updates::DownloadStatus::Failed(_));
                if self.updates.status != updates::Status::Idle {
                    let color = if matches!(self.updates.status, updates::Status::Finished(Err(_)))
                        || failed
                    {
                        RED
                    } else if self.updates.available().is_some() {
                        BLUE
                    } else {
                        MUTED
                    };
                    ui.text(self.update_message())
                        .text_size(13)
                        .text_color(color)
                        .w_fill();
                } else {
                    ui.spacer()
                }
                if failed
                    && let Some(url) = self.updates.available().map(|u| u.url())
                    && ui.button(lang::view_release()).outline().clicked()
                {
                    self.open_github(&url);
                }
                if self.updates.available().is_some()
                    && ui
                        .button(if ready {
                            lang::install_restart()
                        } else {
                            lang::download_install()
                        })
                        .primary()
                        .loading(downloading)
                        .clicked()
                {
                    self.install_update();
                }
                if !downloading
                    && ui
                        .button(lang::check_now())
                        .outline()
                        .loading(self.updates.status == updates::Status::Checking)
                        .clicked()
                {
                    self.check_updates(true);
                }
            });
            ui.row().w_fill().items_center().gap(10).children(|ui| {
                hint(ui, lang::repository());
                if ui.button(updates::REPOSITORY).link().clicked() {
                    self.open_github(updates::REPOSITORY);
                }
            });
        });
    }
    fn environment(&mut self, ui: &mut Ui) {
        ui.row()
            .w_fill()
            .items_center()
            .justify_between()
            .children(|ui| {
                heading(ui, lang::settings());
                if ui.button(lang::quit()).outline().icon(I::Power).clicked() {
                    self.request_exit()
                }
            });
        card(ui).children(|ui| {
            ui.row().items_center().w_fill().gap(12).children(|ui| {
                badge(ui, I::Globe, BLUE, Color::hex(0xeaf0ff));
                label(ui, lang::language());
                ui.spacer();
                use lang::Language;
                let current = Language::current();
                let mut selected = current;
                let options: Vec<(Language, &'static str)> = Language::ALL
                    .into_iter()
                    .map(|l| (l, l.native_name()))
                    .collect();
                if ui.select(&mut selected, &options).w(220).changed() && selected != current {
                    match selected.select(&self.dir) {
                        Ok(()) => {
                            if let Some(tray) = &mut self.tray {
                                tray.invalidate();
                            }
                            self.notify(false, lang::language_saved().into());
                        }
                        Err(e) => self.notify(true, lang::language_error(e)),
                    }
                }
            });
        });
        card(ui).children(|ui| {
            ui.row().items_center().w_fill().gap(12).children(|ui| {
                badge(ui, I::Power, BLUE, Color::hex(0xeaf0ff));
                card_text(ui, lang::startup(), lang::startup_help());
                let mut startup = self.autostart;
                if ui.switch(&mut startup, "").changed() {
                    self.action(Action::Startup)
                }
            });
            ui.separator();
            hint(
                ui,
                if self.tray.is_some() {
                    lang::tray_help()
                } else {
                    lang::tray_missing()
                },
            );
        });
        self.update_settings(ui);
        card(ui).children(|ui| {
            ui.row().w_fill().items_center().gap(12).children(|ui| {
                badge(ui, I::HardDrive, BLUE, Color::hex(0xeaf0ff));
                card_text(ui, lang::local_data(), lang::data_help());
                if ui
                    .button(lang::open_data())
                    .icon(I::FolderOpen)
                    .outline()
                    .clicked()
                {
                    self.open(&self.dir.display().to_string())
                }
            });
            #[cfg(target_os = "linux")]
            {
                ui.separator();
                ui.row().w_fill().items_center().gap(12).children(|ui| {
                    let mut enabled = self.use_keyring;
                    card_text(
                        ui,
                        lang::use_keyring(),
                        if enabled {
                            lang::keyring_help()
                        } else {
                            lang::local_key_help()
                        },
                    );
                    if ui.switch(&mut enabled, "").changed() {
                        match model::set_use_keyring(&self.dir, enabled) {
                            Ok(()) => self.use_keyring = enabled,
                            Err(e) => {
                                self.use_keyring =
                                    model::uses_keyring(&self.dir).unwrap_or(self.use_keyring);
                                self.notify(true, lang::save_failed(format!("{e:#}")));
                            }
                        }
                    }
                });
            }
        });
    }
    fn logs(&mut self, ui: &mut Ui) {
        ui.row()
            .w_fill()
            .items_center()
            .justify_between()
            .children(|ui| {
                heading(ui, lang::logs());
                if ui.button(lang::clear()).outline().clicked() {
                    self.logs.clear()
                }
            });
        hint(ui, lang::log_help());
        card(ui).children(|ui| {
            if self.logs.is_empty() {
                hint(ui, lang::no_events())
            }
            for (time, bad, msg) in &self.logs {
                ui.row().w_fill().gap(12).children(|ui| {
                    hint(ui, time);
                    ui.text(msg)
                        .w_fill()
                        .text_color(if *bad { RED } else { INK })
                        .selectable();
                });
            }
        });
    }
    pub(super) fn render(&mut self, ui: &mut Ui) {
        if let Some(c) = self.confirm {
            return self.confirmation(ui, c);
        }
        if self.stopping_all || self.closing {
            ui.column()
                .fill()
                .center()
                .children(|ui| label(ui, lang::stopping()));
            return;
        }
        ui.row().fill().gap(0).bg(PALE).children(|ui| {
            self.sidebar(ui);
            ui.column().fill().gap(0).children(|ui| {
                if self.page != Page::Environment
                    && self.form.is_none()
                    && !self.updates.dismissed
                    && self.updates.available().is_some()
                {
                    let downloading = matches!(
                        self.updates.download,
                        updates::DownloadStatus::Downloading { .. }
                    );
                    let ready =
                        matches!(self.updates.download, updates::DownloadStatus::Ready(_));
                    let failed =
                        matches!(self.updates.download, updates::DownloadStatus::Failed(_));
                    let title = self.update_message();
                    ui.row()
                        .w_fill()
                        .items_center()
                        .px(20)
                        .py(9)
                        .gap(10)
                        .bg(if failed {
                            Color::hex(0xfdecef)
                        } else {
                            Color::hex(0xeaf0ff)
                        })
                        .children(|ui| {
                            ui.text(title)
                                .font_semibold()
                                .text_color(if failed { RED } else { BLUE });
                            ui.spacer();
                            if !downloading && ui.button(lang::later()).link().clicked() {
                                self.updates.dismissed = true;
                            }
                            if failed
                                && let Some(update) = self.updates.available()
                                && ui.button(lang::view_release()).outline().clicked()
                            {
                                self.open_github(&update.url());
                            }
                            if ui
                                .button(if ready {
                                    lang::install_restart()
                                } else {
                                    lang::download_install()
                                })
                                .primary()
                                .loading(downloading)
                                .clicked()
                            {
                                self.install_update();
                            }
                        });
                }
                let key = (self.page as u8, self.form.as_ref().map(|f| f.p.id));
                ui.key(key, |ui| {
                    ui.scroll().fill().children(|ui| {
                        ui.column()
                            .w_fill()
                            .p(30)
                            .gap(if self.page == Page::Environment {
                                14
                            } else {
                                22
                            })
                            .children(|ui| {
                                if self.form.is_some() {
                                    self.editor(ui)
                                } else {
                                    match self.page {
                                        Page::Environment => self.environment(ui),
                                        Page::Logs => self.logs(ui),
                                        _ => self.connections(ui),
                                    }
                                }
                            })
                    });
                });
            })
        });
    }
}
