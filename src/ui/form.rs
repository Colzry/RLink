use super::*;
use anyhow::Context as _;
use rlink::openlist;

pub(super) struct Form {
    pub p: Profile,
    port: String,
    #[cfg(windows)]
    drives: Vec<(String, String)>,
    addresses: Vec<(String, String)>,
    host_key_lookup: (String, u16),
    host_key_fp: Option<String>,
    openlist_version: Option<String>,
    openlist_downloading: bool,
    openlist_progress: Option<String>,
    dlna_devices: Vec<engine::DlnaDevice>,
    dlna_selected: String,
    dlna_scanning: bool,
    smb_devices: Vec<engine::SmbDevice>,
    smb_selected: String,
    smb_scanning: bool,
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
        let port = if matches!(p.kind, Kind::Dav | Kind::Dlna)
            || (p.kind == Kind::OpenList && !p.openlist_managed)
        {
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
        let host_key_lookup = if p.kind == Kind::Sftp {
            (p.host.trim().to_owned(), p.port)
        } else {
            (String::new(), 0)
        };
        let host_key_fp = if p.kind == Kind::Sftp && !host_key_lookup.0.is_empty() && p.port > 0 {
            engine::sftp_fingerprint(&host_key_lookup.0, p.port)
        } else {
            None
        };
        let openlist_version = if p.kind == Kind::OpenList {
            model::data_dir()
                .ok()
                .and_then(|dir| openlist::installed_version(&dir))
        } else {
            None
        };
        Self {
            p,
            #[cfg(windows)]
            drives,
            addresses,
            host_key_lookup,
            host_key_fp,
            openlist_version,
            openlist_downloading: false,
            openlist_progress: None,
            dlna_devices: Vec::new(),
            dlna_selected: String::new(),
            dlna_scanning: false,
            smb_devices: Vec::new(),
            smb_selected: String::new(),
            smb_scanning: false,
            port,
            reveal: false,
            testing: false,
        }
    }
    pub(super) fn refresh_host_key(&mut self) {
        let host = self.p.host.trim().to_owned();
        let port = self.port.trim().parse::<u16>().unwrap_or(0);
        self.host_key_lookup = (host.clone(), port);
        self.host_key_fp = if self.p.kind == Kind::Sftp && !host.is_empty() && port > 0 {
            engine::sftp_fingerprint(&host, port)
        } else {
            None
        };
    }
    pub fn read(&self) -> Result<Profile> {
        let mut p = self.p.clone();
        for s in [
            &mut p.host,
            &mut p.name,
            &mut p.domain,
            &mut p.path,
            &mut p.user,
            &mut p.key_path,
            &mut p.openlist_bin,
        ] {
            *s = s.trim().to_owned()
        }
        if p.openlist_managed() {
            p.host = "127.0.0.1".into();
        }
        if !p.share() {
            p.path = p.path.replace('\\', "/")
        }
        let allow_empty_port = matches!(p.kind, Kind::Dav | Kind::Dlna)
            || (p.kind == Kind::OpenList && !p.openlist_managed);
        p.port = if allow_empty_port && self.port.trim().is_empty() {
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
        let share = f.p.share();
        let dav = f.p.kind == Kind::Dav;
        let ol = f.p.kind == Kind::OpenList;
        let smb = f.p.kind == Kind::Smb;
        let nfs = f.p.kind == Kind::Nfs;
        let sftp = f.p.kind == Kind::Sftp;
        let dlna = f.p.kind == Kind::Dlna;
        let external_admin_url = (ol && !f.p.openlist_managed)
            .then(|| f.read().and_then(|pr| pr.admin_url()).ok())
            .flatten();
        let mut cancel = false;
        let mut test = false;
        let mut clear_host_key = false;
        let mut download_openlist = false;
        let mut scan_dlna = false;
        let mut scan_smb = false;
        let mut manage_managed_openlist = false;
        let mut stop_managed_openlist = false;
        let admin_active = self.openlist_admin.is_some();
        let mut open_admin = None;
        let mut save = None;
        let busy = f.testing || f.openlist_downloading || f.dlna_scanning || f.smb_scanning;
        ui.row().w_fill().items_center().gap(12).children(|ui| {
            cancel = ui
                .button(lang::back())
                .icon(I::ArrowLeft)
                .outline()
                .clicked();
            ui.text(lang::form_title(
                if self.profiles.iter().any(|q| q.id == f.p.id) {
                    lang::edit()
                } else {
                    lang::new()
                },
                f.p.kind.label(),
            ))
            .text_size(23)
            .font_bold();
        });
        let hint = match f.p.kind {
            Kind::Dav => lang::dav_help(),
            Kind::OpenList if f.p.openlist_managed => lang::openlist_help_managed(),
            Kind::OpenList => lang::openlist_help_external(),
            Kind::Share => lang::share_help(),
            Kind::Nfs => lang::nfs_help(),
            Kind::Dlna => lang::dlna_help(),
            Kind::Ftp => lang::ftp_help(),
            Kind::Sftp => lang::sftp_help(),
            Kind::Smb if f.p.path.trim().trim_matches('/').is_empty() => lang::smb_root_help(),
            #[cfg(unix)]
            Kind::Smb => lang::smb_unix(),
            #[cfg(windows)]
            Kind::Smb
                if !f.p.readonly
                    && !f.p.inplace
                    && !f.p.compatibility
                    && f.port.trim() == "445" =>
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
            .disabled(busy)
            .children(|ui| {
                if ol {
                    ui.row()
                        .w_fill()
                        .items_center()
                        .gap(10)
                        .px(14)
                        .py(12)
                        .rounded(10)
                        .bg(Color::hex(0xeaf0ff))
                        .border(1, Color::hex(0xc4d5fb))
                        .children(|ui| {
                            ui.icon(I::Info).size(18).text_color(Color::hex(0x335eea));
                            ui.text(hint)
                                .text_size(13)
                                .font_semibold()
                                .text_color(Color::hex(0x1f3f9a))
                                .w_fill();
                        });
                }
                ui.row().w_fill().gap(16).children(|ui| {
                    field(
                        ui,
                        lang::connection_name(),
                        &mut f.p.name,
                        if share {
                            lang::project_example()
                        } else {
                            lang::nas_example()
                        },
                    );
                    if !share {
                        #[cfg(unix)]
                        ui.row().w_fill().gap(8).items_end().children(|ui| {
                            field(ui, lang::drive(), &mut f.p.drive, lang::mount_hint());
                            if ui
                                .button(lang::browse())
                                .icon(I::FolderOpen)
                                .outline()
                                .clicked()
                                && let Some(path) = rfd::FileDialog::new().pick_folder()
                            {
                                f.p.drive = path.to_string_lossy().into_owned()
                            }
                        });
                        #[cfg(windows)]
                        ui.column().w(152).gap(6).children(|ui| {
                            ui.text(lang::drive()).font_semibold().text_size(13);
                            ui.select(&mut f.p.drive, &f.drives).w_fill();
                        });
                    }
                });
                if ol {
                    let prev = f.p.openlist_managed;
                    if ui
                        .switch(&mut f.p.openlist_managed, lang::openlist_managed())
                        .changed()
                        && f.p.openlist_managed != prev
                    {
                        if f.p.openlist_managed {
                            f.p.host = "127.0.0.1".into();
                            if f.port.trim().is_empty() || f.port.trim() == "0" {
                                f.port = Kind::OpenList.port().to_string();
                            }
                            if f.p.user.trim().is_empty() {
                                f.p.user = "admin".into();
                            }
                            if f.p.password.is_empty() {
                                f.p.password = openlist::generate_password();
                            }
                        } else if f.p.host == "127.0.0.1" {
                            f.p.host.clear();
                        }
                    }
                }
                let ol_managed = ol && f.p.openlist_managed;
                if ol_managed {
                    ui.row().w_fill().gap(12).items_end().children(|ui| {
                        field(
                            ui,
                            lang::openlist_bin(),
                            &mut f.p.openlist_bin,
                            lang::openlist_bin_hint(),
                        );
                        if ui
                            .button(lang::browse())
                            .icon(I::FolderOpen)
                            .outline()
                            .clicked()
                            && let Some(file) = rfd::FileDialog::new().pick_file()
                        {
                            f.p.openlist_bin = file.to_string_lossy().into_owned()
                        }
                        download_openlist = ui
                            .button(if f.openlist_version.is_some() {
                                lang::openlist_update()
                            } else {
                                lang::openlist_download()
                            })
                            .outline()
                            .loading(f.openlist_downloading)
                            .clicked();
                    });
                    let status = if let Some(msg) = &f.openlist_progress {
                        msg.clone()
                    } else if let Some(ver) = &f.openlist_version {
                        lang::openlist_installed(ver)
                    } else {
                        lang::openlist_not_installed().into()
                    };
                    ui.text(status).text_size(12).muted();
                }
                if smb {
                    ui.row().w_fill().gap(12).items_end().children(|ui| {
                        let options: Vec<(String, String)> = f
                            .smb_devices
                            .iter()
                            .map(|d| (d.host.clone(), format!("{} · {}", d.name, d.host)))
                            .collect();
                        ui.column().w_fill().gap(6).children(|ui| {
                            ui.text(lang::dlna_devices()).font_semibold().text_size(13);
                            if options.is_empty() {
                                ui.text(lang::smb_scan_hint()).text_size(12).muted();
                            } else if ui.select(&mut f.smb_selected, &options).w_fill().changed()
                                && let Some(dev) =
                                    f.smb_devices.iter().find(|d| d.host == f.smb_selected)
                            {
                                f.p.host = dev.host.clone();
                                f.port = dev.port.to_string();
                                if f.p.name.trim().is_empty() {
                                    f.p.name = dev.name.clone();
                                }
                            }
                        });
                        scan_smb = ui
                            .button(lang::dlna_scan())
                            .icon(I::Refresh)
                            .outline()
                            .loading(f.smb_scanning)
                            .clicked();
                    });
                }
                if dlna {
                    ui.row().w_fill().gap(12).items_end().children(|ui| {
                        let options: Vec<(String, String)> = f
                            .dlna_devices
                            .iter()
                            .map(|d| (d.location.clone(), format!("{} · {}", d.name, d.location)))
                            .collect();
                        ui.column().w_fill().gap(6).children(|ui| {
                            ui.text(lang::dlna_devices()).font_semibold().text_size(13);
                            if options.is_empty() {
                                ui.text(lang::dlna_scan_hint()).text_size(12).muted();
                            } else if ui.select(&mut f.dlna_selected, &options).w_fill().changed()
                                && let Some(dev) = f
                                    .dlna_devices
                                    .iter()
                                    .find(|d| d.location == f.dlna_selected)
                            {
                                f.p.host = dev.location.clone();
                                if f.p.name.trim().is_empty() {
                                    f.p.name = dev.name.clone();
                                }
                                f.port.clear();
                            }
                        });
                        scan_dlna = ui
                            .button(lang::dlna_scan())
                            .icon(I::Refresh)
                            .outline()
                            .loading(f.dlna_scanning)
                            .clicked();
                    });
                }
                ui.row().w_fill().gap(16).children(|ui| {
                    if share {
                        ui.column().w_fill().gap(6).children(|ui| {
                            ui.text(lang::listen()).text_size(13).font_semibold();
                            ui.select(&mut f.p.host, &f.addresses).w_fill();
                        });
                    } else if ol_managed {
                        field(
                            ui,
                            lang::remote_path(),
                            &mut f.p.path,
                            lang::openlist_path_hint(),
                        );
                    } else {
                        field(
                            ui,
                            if dav || ol {
                                lang::dav_url()
                            } else if dlna {
                                lang::dlna_url()
                            } else {
                                lang::server()
                            },
                            &mut f.p.host,
                            if dav {
                                "https://nas.example.com/dav/"
                            } else if dlna {
                                "http://192.168.1.10:8200/rootDesc.xml"
                            } else if ol {
                                lang::openlist_server_hint()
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
                            if dav || dlna || (ol && !ol_managed) {
                                lang::auto_port()
                            } else {
                                "1 – 65535"
                            },
                        )
                    });
                });
                if !dav && !dlna && !ol_managed {
                    ui.row().w_fill().gap(12).items_end().children(|ui| {
                        field(
                            ui,
                            if share {
                                lang::folder()
                            } else if smb {
                                lang::smb_path()
                            } else if nfs {
                                lang::nfs_export()
                            } else {
                                lang::remote_path()
                            },
                            &mut f.p.path,
                            if share {
                                lang::choose_folder()
                            } else if smb {
                                lang::smb_browse()
                            } else if nfs {
                                "/volume1/media"
                            } else if ol {
                                lang::openlist_path_hint()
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
                            f.p.path = dir.to_string_lossy().into_owned()
                        }
                        if smb {
                            field(ui, lang::domain(), &mut f.p.domain, lang::domain_example())
                        }
                        if nfs {
                            field(ui, lang::nfs_uid_gid(), &mut f.p.user, "1000:1000")
                        }
                    });
                }
                if sftp {
                    ui.row().w_fill().gap(12).items_end().children(|ui| {
                        field(
                            ui,
                            lang::private_key(),
                            &mut f.p.key_path,
                            lang::choose_key(),
                        );
                        if ui
                            .button(lang::browse())
                            .icon(I::Key)
                            .outline()
                            .clicked()
                            && let Some(file) = rfd::FileDialog::new().pick_file()
                        {
                            f.p.key_path = file.to_string_lossy().into_owned()
                        }
                    });
                }
                let using_key = sftp && !f.p.key_path.trim().is_empty();
                if !nfs && !dlna {
                    ui.row().w_fill().gap(16).children(|ui| {
                        field(
                            ui,
                            lang::username(),
                            &mut f.p.user,
                            if dav || (ol && !ol_managed) {
                                lang::dav_anonymous()
                            } else if f.p.kind == Kind::Ftp {
                                lang::ftp_anonymous()
                            } else {
                                lang::username()
                            },
                        );
                        ui.column().w_fill().gap(6).children(|ui| {
                            ui.text(if using_key {
                                lang::key_passphrase()
                            } else {
                                lang::password()
                            })
                            .font_semibold()
                            .text_size(13);
                            ui.row().w_fill().gap(6).children(|ui| {
                                ui.text_input(&mut f.p.password)
                                    .placeholder(if share {
                                        lang::password_hint()
                                    } else if using_key {
                                        lang::key_passphrase()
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
                }
                if sftp {
                    let cur_host = f.p.host.trim();
                    let cur_port = f.port.trim().parse::<u16>().unwrap_or(0);
                    if cur_host != f.host_key_lookup.0 || cur_port != f.host_key_lookup.1 {
                        f.host_key_lookup = (cur_host.to_owned(), cur_port);
                        f.host_key_fp = if !cur_host.is_empty() && cur_port > 0 {
                            engine::sftp_fingerprint(cur_host, cur_port)
                        } else {
                            None
                        };
                    }
                    ui.row().w_fill().gap(12).items_center().children(|ui| {
                        ui.column().w_fill().gap(4).children(|ui| {
                            ui.text(lang::host_key()).font_semibold().text_size(13);
                            ui.text(
                                f.host_key_fp
                                    .as_deref()
                                    .unwrap_or_else(|| lang::host_key_unset()),
                            )
                            .text_size(12)
                            .muted()
                            .truncate();
                        });
                        if f.host_key_fp.is_some()
                            && ui.button(lang::reset_host_key()).outline().clicked()
                        {
                            clear_host_key = true;
                        }
                    });
                }
                ui.separator();
                ui.flow().gap(18).children(|ui| {
                    if !dlna {
                        ui.switch(&mut f.p.readonly, lang::read_only());
                    }
                    ui.switch(&mut f.p.auto, lang::auto_connect());
                    #[cfg(windows)]
                    if smb {
                        ui.switch(&mut f.p.compatibility, lang::compatibility());
                    }
                    if f.p.kind == Kind::Ftp {
                        ui.switch(&mut f.p.ftps, lang::ftps());
                    }
                });
                if !ol {
                    ui.text(hint).text_size(13).muted();
                }
                ui.row().w_fill().gap(10).items_center().children(|ui| {
                    test = ui
                        .button(if share { lang::check() } else { lang::test() })
                        .outline()
                        .loading(f.testing)
                        .clicked();
                    if let Some(url) = &external_admin_url
                        && ui.button(lang::openlist_manage()).outline().clicked()
                    {
                        open_admin = Some(url.clone());
                    }
                    if ol_managed && ui.button(lang::openlist_manage()).outline().clicked() {
                        manage_managed_openlist = true;
                    }
                    if ol_managed
                        && admin_active
                        && ui
                            .button(lang::openlist_stop())
                            .icon(I::Power)
                            .danger()
                            .clicked()
                    {
                        stop_managed_openlist = true;
                    }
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
            self.openlist_admin = None;
            return;
        }
        if stop_managed_openlist {
            self.openlist_admin = None;
            self.notify(false, lang::openlist_stopped().into());
            return;
        }
        if scan_smb {
            let id = f.p.id;
            f.smb_scanning = true;
            self.spawn(engine::discover_smb, move |this, result| {
                if let Some(form) = &mut this.form
                    && form.p.id == id
                {
                    form.smb_scanning = false;
                    match result {
                        Ok(devices) => {
                            let count = devices.len();
                            if let Some(first) = devices.first()
                                && form.smb_selected.is_empty()
                            {
                                form.smb_selected = first.host.clone();
                                if form.p.host.trim().is_empty() {
                                    form.p.host = first.host.clone();
                                    form.port = first.port.to_string();
                                }
                                if form.p.name.trim().is_empty() {
                                    form.p.name = first.name.clone();
                                }
                            }
                            form.smb_devices = devices;
                            if count == 0 {
                                this.notify(false, lang::smb_none_found().into());
                            } else {
                                this.notify(false, lang::smb_found(count));
                            }
                        }
                        Err(e) => this.notify(true, format!("{e:#}")),
                    }
                }
            });
            return;
        }
        if scan_dlna {
            let id = f.p.id;
            f.dlna_scanning = true;
            self.spawn(engine::discover_dlna, move |this, result| {
                if let Some(form) = &mut this.form
                    && form.p.id == id
                {
                    form.dlna_scanning = false;
                    match result {
                        Ok(devices) => {
                            let count = devices.len();
                            if let Some(first) = devices.first()
                                && form.dlna_selected.is_empty()
                            {
                                form.dlna_selected = first.location.clone();
                                if form.p.host.trim().is_empty() {
                                    form.p.host = first.location.clone();
                                }
                                if form.p.name.trim().is_empty() {
                                    form.p.name = first.name.clone();
                                }
                            }
                            form.dlna_devices = devices;
                            if count == 0 {
                                this.notify(false, lang::dlna_none_found().into());
                            } else {
                                this.notify(false, lang::dlna_found(count));
                            }
                        }
                        Err(e) => this.notify(true, format!("{e:#}")),
                    }
                }
            });
            return;
        }
        if manage_managed_openlist {
            let port = match f.port.trim().parse::<std::num::NonZeroU16>() {
                Ok(port) => port.get(),
                Err(_) => {
                    self.notify(true, lang::port_range().into());
                    return;
                }
            };
            let mut probe = f.p.clone();
            probe.port = port;
            probe.host = "127.0.0.1".into();
            probe.openlist_bin = probe.openlist_bin.trim().to_owned();
            probe.user = probe.user.trim().to_owned();
            if probe.password.is_empty() {
                self.notify(true, lang::openlist_password_required().into());
                return;
            }
            if !probe.openlist_bin.is_empty() && !std::path::Path::new(&probe.openlist_bin).is_absolute()
            {
                self.notify(true, lang::openlist_bin_invalid().into());
                return;
            }
            let id = f.p.id;
            let dir = self.dir.clone();
            let admin_url = format!("http://127.0.0.1:{port}/");
            f.testing = true;
            self.spawn(
                move || openlist::acquire(&probe, &dir),
                move |this, result| {
                    if let Some(form) = &mut this.form
                        && form.p.id == id
                    {
                        form.testing = false;
                    }
                    match result {
                        Ok(lease) => {
                            this.openlist_admin = Some(lease);
                            this.open_github(&admin_url);
                        }
                        Err(e) => this.notify(true, format!("{e:#}")),
                    }
                },
            );
            return;
        }
        if let Some(url) = open_admin {
            self.open_github(&url);
            return;
        }
        if download_openlist {
            self.openlist_admin = None;
            if openlist::is_running() {
                self.notify(true, lang::openlist_running().into());
                return;
            }
            let id = f.p.id;
            let dir = self.dir.clone();
            f.openlist_downloading = true;
            f.openlist_progress = Some(lang::checking().into());
            let tx = self.tx.clone();
            let wake = self.waker.clone().unwrap();
            thread::spawn(move || {
                let result = openlist::download_latest(&dir, |progress| {
                    let _ = tx.send(Box::new(move |this| {
                        if let Some(form) = &mut this.form
                            && form.p.id == id
                        {
                            form.openlist_progress = Some(match progress {
                                openlist::DownloadProgress::Checking => lang::checking().into(),
                                openlist::DownloadProgress::Extracting => {
                                    lang::openlist_extracting().into()
                                }
                                openlist::DownloadProgress::Downloading { received, total } => {
                                    if let Some(percent) =
                                        received.saturating_mul(100).checked_div(total)
                                    {
                                        lang::openlist_downloading_percent(percent.min(100))
                                    } else {
                                        lang::openlist_downloading_bytes(format!(
                                            "{:.1}",
                                            received as f64 / (1024.0 * 1024.0)
                                        ))
                                    }
                                }
                            });
                        }
                    }));
                    wake.wake();
                });
                let _ = tx.send(Box::new(move |this| {
                    if let Some(form) = &mut this.form
                        && form.p.id == id
                    {
                        form.openlist_downloading = false;
                        form.openlist_progress = None;
                        if let Ok(version) = &result {
                            form.openlist_version = Some(version.clone());
                            form.p.openlist_bin.clear();
                        }
                    }
                    match result {
                        Ok(version) => this.notify(false, lang::openlist_downloaded(version)),
                        Err(e) => this.notify(true, format!("{e:#}")),
                    }
                }));
                wake.wake();
            });
            return;
        }
        if clear_host_key {
            let (host, port) = f.host_key_lookup.clone();
            let result = engine::clear_sftp_host(&host, port);
            if result.is_ok() {
                f.refresh_host_key();
            }
            match result {
                Ok(()) => self.notify(false, lang::host_key_cleared().into()),
                Err(e) => self.notify(true, format!("{e:#}")),
            }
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
                                form.refresh_host_key();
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
