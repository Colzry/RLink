use super::*;
use anyhow::Context as _;

pub(super) struct Form {
    pub p: Profile,
    port: String,
    #[cfg(windows)]
    drives: Vec<(String, String)>,
    addresses: Vec<(String, String)>,
    reveal: bool,
    testing: bool,
}
fn field(ui: &mut Ui, label: &str, text: &mut String, hint: &str) {
    ui.column().w_fill().gap(6).children(|ui| {
        ui.text(label).font_semibold().text_size(13);
        ui.text_input(text).placeholder(hint).w_fill();
    });
}
impl Form {
    pub fn new(mut p: Profile, profiles: &[Profile]) -> Self {
        if p.inplace {
            p.compatibility = true;
            p.inplace = false;
        }
        let port = if p.kind == Kind::Dav {
            let (host, port) = p.dav_fields().unwrap_or_default();
            p.host = host;
            port
        } else {
            p.port.to_string()
        };
        #[cfg(unix)]
        let _ = profiles;
        #[cfg(windows)]
        let drives = ('A'..='Z')
            .rev()
            .map(|c| format!("{c}:"))
            .filter(|d| {
                !model::drive_used(d)
                    && !profiles
                        .iter()
                        .any(|q| q.id != p.id && !q.share() && q.drive == *d)
            })
            .map(|d| (d.clone(), d))
            .collect();
        let addresses = model::interfaces()
            .into_iter()
            .map(|s| {
                (
                    s.clone(),
                    if s == "127.0.0.1" {
                        lang::loopback().into()
                    } else {
                        s
                    },
                )
            })
            .collect();
        Self {
            p,
            #[cfg(windows)]
            drives,
            addresses,
            port,
            reveal: false,
            testing: false,
        }
    }
    pub fn read(&self) -> Result<Profile> {
        let mut p = self.p.clone();
        for s in [
            &mut p.host,
            &mut p.name,
            &mut p.domain,
            &mut p.path,
            &mut p.user,
        ] {
            *s = s.trim().to_owned()
        }
        if !p.share() {
            p.path = p.path.replace('\\', "/")
        }
        p.port = if p.kind == Kind::Dav && self.port.trim().is_empty() {
            0
        } else {
            self.port
                .trim()
                .parse::<std::num::NonZeroU16>()
                .context(lang::port_range())?
                .get()
        };
        if p.share() {
            ensure!(
                model::interfaces().contains(&p.host),
                lang::select_ip_again()
            )
        }
        p.validate()?;
        Ok(p)
    }
}
impl Workspace {
    pub(super) fn editor(&mut self, ui: &mut Ui) {
        let f = self.form.as_mut().unwrap();
        let p = &mut f.p;
        let share = p.share();
        let dav = p.kind == Kind::Dav;
        let smb = p.kind == Kind::Smb;
        let mut cancel = false;
        let mut test = false;
        let mut save = None;
        ui.row().w_fill().items_center().gap(12).children(|ui| {
            cancel = ui
                .button(lang::back())
                .icon(I::ArrowLeft)
                .outline()
                .clicked();
            ui.text(lang::form_title(
                if self.profiles.iter().any(|q| q.id == p.id) {
                    lang::edit()
                } else {
                    lang::new()
                },
                p.kind.label(),
            ))
            .text_size(23)
            .font_bold();
        });
        let hint = match p.kind {
            Kind::Dav => lang::dav_help(),
            Kind::Share => lang::share_help(),
            Kind::Ftp => lang::ftp_help(),
            Kind::Smb if p.path.trim().trim_matches('/').is_empty() => lang::smb_root_help(),
            #[cfg(unix)]
            Kind::Smb => lang::smb_unix(),
            #[cfg(windows)]
            Kind::Smb
                if !p.readonly && !p.inplace && !p.compatibility && f.port.trim() == "445" =>
            {
                lang::smb_help()
            }
            #[cfg(windows)]
            Kind::Smb => lang::smb_compat_help(),
        };
        ui.column()
            .w_fill()
            .p(22)
            .gap(16)
            .bg(Color::hex(0xffffff))
            .border(1, Color::hex(0xe1e7f1))
            .rounded(14)
            .disabled(f.testing)
            .children(|ui| {
                ui.row().w_fill().gap(16).children(|ui| {
                    field(
                        ui,
                        lang::connection_name(),
                        &mut p.name,
                        if share {
                            lang::project_example()
                        } else {
                            lang::nas_example()
                        },
                    );
                    if !share {
                        #[cfg(unix)]
                        ui.row().w_fill().gap(8).items_end().children(|ui| {
                            field(ui, lang::drive(), &mut p.drive, lang::mount_hint());
                            if ui
                                .button(lang::browse())
                                .icon(I::FolderOpen)
                                .outline()
                                .clicked()
                                && let Some(path) = rfd::FileDialog::new().pick_folder()
                            {
                                p.drive = path.to_string_lossy().into_owned()
                            }
                        });
                        #[cfg(windows)]
                        ui.column().w(152).gap(6).children(|ui| {
                            ui.text(lang::drive()).font_semibold().text_size(13);
                            ui.select(&mut p.drive, &f.drives).w_fill();
                        });
                    }
                });
                ui.row().w_fill().gap(16).children(|ui| {
                    if share {
                        ui.column().w_fill().gap(6).children(|ui| {
                            ui.text(lang::listen()).text_size(13).font_semibold();
                            ui.select(&mut p.host, &f.addresses).w_fill();
                        });
                    } else {
                        field(
                            ui,
                            if dav { lang::dav_url() } else { lang::server() },
                            &mut p.host,
                            if dav {
                                "https://nas.example.com/dav/"
                            } else {
                                lang::host_hint()
                            },
                        )
                    }
                    ui.column().w(152).children(|ui| {
                        field(
                            ui,
                            lang::port(),
                            &mut f.port,
                            if dav {
                                lang::auto_port()
                            } else {
                                "1 – 65535"
                            },
                        )
                    });
                });
                if !dav {
                    ui.row().w_fill().gap(12).items_end().children(|ui| {
                        field(
                            ui,
                            if share {
                                lang::folder()
                            } else if smb {
                                lang::smb_path()
                            } else {
                                lang::remote_path()
                            },
                            &mut p.path,
                            if share {
                                lang::choose_folder()
                            } else if smb {
                                lang::smb_browse()
                            } else {
                                lang::default_path()
                            },
                        );
                        if share
                            && ui
                                .button(lang::browse())
                                .icon(I::FolderOpen)
                                .outline()
                                .clicked()
                            && let Some(dir) = rfd::FileDialog::new().pick_folder()
                        {
                            p.path = dir.to_string_lossy().into_owned()
                        }
                        if smb {
                            field(ui, lang::domain(), &mut p.domain, lang::domain_example())
                        }
                    });
                }
                ui.row().w_fill().gap(16).children(|ui| {
                    field(
                        ui,
                        lang::username(),
                        &mut p.user,
                        if dav {
                            lang::dav_anonymous()
                        } else if p.kind == Kind::Ftp {
                            lang::ftp_anonymous()
                        } else {
                            lang::username()
                        },
                    );
                    ui.column().w_fill().gap(6).children(|ui| {
                        ui.text(lang::password()).font_semibold().text_size(13);
                        ui.row().w_fill().gap(6).children(|ui| {
                            ui.text_input(&mut p.password)
                                .placeholder(if share {
                                    lang::password_hint()
                                } else {
                                    lang::password()
                                })
                                .when(!f.reveal, |b| b.password())
                                .w_fill();
                            if ui
                                .button(lang::reveal())
                                .icon(if f.reveal { I::EyeOff } else { I::Eye })
                                .icon_only()
                                .outline()
                                .clicked()
                            {
                                f.reveal = !f.reveal
                            }
                        });
                    });
                });
                ui.separator();
                ui.flow().gap(18).children(|ui| {
                    ui.switch(&mut p.readonly, lang::read_only());
                    ui.switch(&mut p.auto, lang::auto_connect());
                    #[cfg(windows)]
                    if smb {
                        ui.switch(&mut p.compatibility, lang::compatibility());
                    }
                    if p.kind == Kind::Ftp {
                        ui.switch(&mut p.ftps, lang::ftps());
                    }
                });
                ui.text(hint).text_size(13).muted();
                ui.row().w_fill().gap(10).items_center().children(|ui| {
                    test = ui
                        .button(if share { lang::check() } else { lang::test() })
                        .outline()
                        .loading(f.testing)
                        .clicked();
                    ui.spacer();
                    if ui.button(lang::save()).outline().clicked() {
                        save = Some(false)
                    }
                    if ui
                        .button(if share {
                            lang::save_share()
                        } else {
                            lang::save_mount()
                        })
                        .primary()
                        .clicked()
                    {
                        save = Some(true)
                    }
                });
            });
        if cancel {
            self.form = None;
            return;
        }
        if test {
            let id = f.p.id;
            match f.read() {
                Err(e) => self.notify(true, e.to_string()),
                Ok(profile) => {
                    f.testing = true;
                    self.spawn(
                        move || engine::test(&profile),
                        move |this, result| {
                            if let Some(form) = &mut this.form
                                && form.p.id == id
                            {
                                form.testing = false;
                                match result {
                                    Ok(()) => this.notify(
                                        false,
                                        if share {
                                            lang::share_ok()
                                        } else {
                                            lang::connection_ok()
                                        }
                                        .into(),
                                    ),
                                    Err(e) => this.notify(true, lang::check_failed(e)),
                                }
                            }
                        },
                    )
                }
            }
        }
        if let Some(start) = save
            && let Err(e) = self.save(start)
        {
            self.notify(true, format!("{e:#}"))
        }
    }
}
