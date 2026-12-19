use super::*;
use anyhow::Context as _;

pub(super) struct Form {
    p: Profile,
    name: Entity<InputState>,
    host: Entity<InputState>,
    port: Entity<InputState>,
    path: Entity<InputState>,
    user: Entity<InputState>,
    password: Entity<InputState>,
    domain: Entity<InputState>,
    addresses: Vec<String>,
    drives: Vec<String>,
    choose: bool,
    testing: bool,
}

fn field(label: &'static str, input: &Entity<InputState>) -> Div {
    col()
        .gap_2()
        .flex_1()
        .min_w_0()
        .child(bold(label, 13., 0x435371))
        .child(Input::new(input))
}
impl Form {
    pub(super) fn id(&self) -> u64 {
        self.p.id
    }
    pub(super) fn new(
        p: Profile,
        profiles: &[Profile],
        w: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Self {
        let drives = ('A'..='Z')
            .rev()
            .map(|d| format!("{d}:"))
            .filter(|d| {
                !model::drive_used(d)
                    && !profiles
                        .iter()
                        .any(|other| !other.share() && other.id != p.id && other.drive == *d)
            })
            .collect();
        let mut input = |value: &str, hint: &'static str, secret: bool| {
            cx.new(|cx| {
                InputState::new(w, cx)
                    .default_value(value.to_owned())
                    .placeholder(hint)
                    .masked(secret)
            })
        };
        let (host, port) = if p.kind == Kind::Dav {
            p.dav_fields().unwrap_or_default()
        } else {
            (p.host.clone(), p.port.to_string())
        };
        let f = Self {
            name: input(
                &p.name,
                if p.share() {
                    "例如，项目资料"
                } else {
                    "例如，家庭 NAS"
                },
                false,
            ),
            host: input(
                &host,
                if p.kind == Kind::Dav {
                    "https://nas.example.com/dav/"
                } else {
                    "192.168.1.100 或 nas.example.com"
                },
                false,
            ),
            path: input(
                &p.path,
                match p.kind {
                    Kind::Share => "选择本地文件夹",
                    Kind::Smb => "例如，Public 或 Public/Photos",
                    _ => "留空使用登录目录",
                },
                false,
            ),
            port: input(
                &port,
                if p.kind == Kind::Dav {
                    "自动 · 80 / 443"
                } else {
                    "1 – 65535"
                },
                false,
            ),
            user: input(
                &p.user,
                match p.kind {
                    Kind::Dav => "匿名访问可留空",
                    Kind::Ftp => "匿名访问填 anonymous",
                    _ => "用户名",
                },
                false,
            ),
            password: input(
                &p.password,
                if p.share() { "至少 8 位" } else { "密码" },
                true,
            ),
            domain: input(&p.domain, "默认 WORKGROUP", false),
            p,
            addresses: model::interfaces(),
            drives,
            choose: false,
            testing: false,
        };
        f.name.update(cx, |s, cx| s.focus(w, cx));
        f
    }
    pub(super) fn read(&self, cx: &App) -> Result<Profile> {
        let mut p = self.p.clone();
        let value = |state: &Entity<InputState>| state.read(cx).value().trim().to_string();
        p.name = value(&self.name);
        p.user = value(&self.user);
        p.password = self.password.read(cx).value().to_string();
        if !p.share() {
            p.host = value(&self.host);
        }
        let port = value(&self.port);
        p.port = if p.kind == Kind::Dav && port.is_empty() {
            0
        } else {
            port.parse::<std::num::NonZeroU16>()
                .context("端口必须是 1 – 65535 的数字")?
                .get()
        };
        p.path = value(&self.path);
        if !p.share() {
            p.path = p.path.replace('\\', "/");
        }
        p.domain = value(&self.domain);
        p.validate()?;
        Ok(p)
    }
    fn run_test(&mut self, cx: &mut Context<Workspace>) -> Result<()> {
        let p = self.read(cx)?;
        self.testing = true;
        let id = p.id;
        let test = cx
            .background_executor()
            .spawn(async move { engine::test(&p) });
        cx.spawn(async move |weak, cx| {
            let outcome = test.await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(f) = &mut this.form
                    && f.p.id == id
                {
                    f.testing = false;
                    let share = f.p.share();
                    match outcome {
                        Ok(()) => this.notify(
                            false,
                            if share {
                                "目录可访问，端口可用"
                            } else {
                                "连接成功，远程目录可访问"
                            }
                            .into(),
                            cx,
                        ),
                        Err(e) => this.notify(true, format!("检测失败 · {e:#}"), cx),
                    }
                }
            });
        })
        .detach();
        cx.notify();
        Ok(())
    }
    fn drive(&self, cx: &mut Context<Workspace>) -> Div {
        let mut picker = col()
            .gap_2()
            .w(px(150.))
            .child(bold("挂载盘符", 13., 0x435371))
            .child(
                row()
                    .id("drive")
                    .h(px(34.))
                    .border_1()
                    .border_color(rgb(LINE))
                    .rounded(px(7.))
                    .px_3()
                    .justify_between()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(PALE)))
                    .child(bold(self.p.drive.clone(), 14., INK))
                    .child(icon(I::ChevronDown, 15., MUTED))
                    .on_click(cx.listener(|this, _, _, cx| {
                        let f = this.form.as_mut().unwrap();
                        f.choose = !f.choose;
                        cx.notify()
                    })),
            );
        if self.drives.is_empty() {
            picker = picker.child(txt("无可用盘符", 12., RED))
        }
        picker
    }
    fn toggles(&self, cx: &mut Context<Workspace>) -> Div {
        let mut opts = row().gap_5().flex_wrap();
        let mut list = vec![("只读", self.p.readonly), ("随 RLink 启动", self.p.auto)];
        if self.p.kind == Kind::Ftp {
            list.push(("显式 FTPS", self.p.ftps))
        }
        if self.p.kind == Kind::Smb {
            list.push(("直接写入", self.p.inplace))
        }
        for (label, on) in list {
            opts = opts.child(
                row()
                    .gap_2()
                    .child(
                        Switch::new(label)
                            .checked(on)
                            .accessibility_label(label)
                            .on_click(cx.listener(move |this, v: &bool, _, cx| {
                                let p = &mut this.form.as_mut().unwrap().p;
                                match label {
                                    "只读" => p.readonly = *v,
                                    "随 RLink 启动" => p.auto = *v,
                                    "显式 FTPS" => p.ftps = *v,
                                    _ => p.inplace = *v,
                                }
                                cx.notify()
                            })),
                    )
                    .child(txt(label, 13., INK)),
            )
        }
        opts
    }
    fn share_fields(&self, cx: &mut Context<Workspace>) -> Div {
        let mut ips = row().gap_2().flex_wrap();
        for (idx, ip) in self.addresses.iter().cloned().enumerate() {
            let active = ip == self.p.host;
            let label = if idx == 0 {
                "仅本机".to_owned()
            } else {
                format!("局域网  {ip}")
            };
            ips = ips.child(
                row()
                    .id(("ip", idx))
                    .cursor_pointer()
                    .border_1()
                    .rounded(px(8.))
                    .h(px(34.))
                    .px_3()
                    .border_color(rgb(if active { BLUE } else { LINE }))
                    .bg(rgb(if active { 0xeff4ff } else { WHITE }))
                    .child(txt(label, 13., if active { BLUE } else { MUTED }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.form.as_mut().unwrap().p.host = ip.clone();
                        cx.notify();
                    })),
            );
        }
        col()
            .gap_4()
            .child(
                row()
                    .items_end()
                    .gap_3()
                    .child(field("本地文件夹", &self.path))
                    .child(
                        button("browse", "浏览", I::FolderOpen, false).on_click(cx.listener(
                            |this, _, w, cx| {
                                let id = this.form.as_ref().unwrap().p.id;
                                let picker = cx.prompt_for_paths(PathPromptOptions {
                                    files: false,
                                    directories: true,
                                    multiple: false,
                                    prompt: Some("选择要分享的文件夹".into()),
                                });
                                cx.spawn_in(w, async move |weak, cx| {
                                    let Ok(Ok(Some(dirs))) = picker.await else {
                                        return;
                                    };
                                    let Some(dir) = dirs.first() else { return };
                                    let _ = weak.update_in(cx, |this, w, cx| {
                                        let Some(f) = this.form.as_mut().filter(|f| f.p.id == id)
                                        else {
                                            return;
                                        };
                                        f.path.update(cx, |s, cx| {
                                            s.set_value(dir.to_string_lossy().into_owned(), w, cx)
                                        });
                                        if f.name.read(cx).value().is_empty()
                                            && let Some(name) = dir.file_name()
                                        {
                                            f.name.update(cx, |s, cx| {
                                                s.set_value(
                                                    name.to_string_lossy().into_owned(),
                                                    w,
                                                    cx,
                                                )
                                            });
                                        }
                                    });
                                })
                                .detach();
                            },
                        )),
                    ),
            )
            .child(
                row()
                    .items_start()
                    .gap_4()
                    .child(
                        col()
                            .gap_2()
                            .flex_1()
                            .child(bold("访问范围", 13., 0x435371))
                            .child(ips),
                    )
                    .child(div().w(px(150.)).child(field("端口", &self.port))),
            )
    }
    pub(super) fn view(&self, profiles: &[Profile], cx: &mut Context<Workspace>) -> Div {
        let k = self.p.kind;
        let share = self.p.share();
        let existing = profiles.iter().any(|p| p.id == self.p.id);
        let title = if share {
            if existing {
                "编辑本地分享".into()
            } else {
                "新建本地分享".into()
            }
        } else {
            format!(
                "{} {} 挂载",
                if existing { "编辑" } else { "新建" },
                k.label()
            )
        };
        let mut body = card().p_5().gap_4().child(
            row()
                .gap_4()
                .child(field("连接名称", &self.name))
                .when(!share, |d| d.child(self.drive(cx))),
        );
        if self.choose {
            let mut choices = row().flex_wrap().gap_1();
            for (ix, drive) in self.drives.iter().cloned().enumerate() {
                let selected = self.p.drive == drive;
                choices = choices.child(
                    row()
                        .id(("letter", ix))
                        .justify_center()
                        .w(px(41.))
                        .h(px(31.))
                        .rounded(px(6.))
                        .cursor_pointer()
                        .bg(rgb(if selected { 0xe7edff } else { PALE }))
                        .hover(|s| s.bg(rgb(0xdce7ff)))
                        .child(bold(drive.clone(), 13., if selected { BLUE } else { INK }))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let f = this.form.as_mut().unwrap();
                            f.p.drive = drive.clone();
                            f.choose = false;
                            cx.notify()
                        })),
                );
            }
            body = body.child(choices);
        }
        body = match k {
            Kind::Share => body.child(self.share_fields(cx)),
            Kind::Dav => body.child(
                row()
                    .gap_4()
                    .child(field("WebDAV 地址", &self.host))
                    .child(div().w(px(150.)).child(field("端口（可选）", &self.port))),
            ),
            Kind::Smb | Kind::Ftp => body
                .child(
                    row()
                        .gap_4()
                        .child(field("服务器", &self.host))
                        .child(div().w(px(150.)).child(field("端口", &self.port))),
                )
                .child(
                    row()
                        .gap_4()
                        .child(field(
                            if k == Kind::Smb {
                                "共享名 / 子目录"
                            } else {
                                "远程目录"
                            },
                            &self.path,
                        ))
                        .when(k == Kind::Smb, |d| {
                            d.child(field("域名（可选）", &self.domain))
                        }),
                ),
        };
        let tip = match k {
            Kind::Share if self.p.host != "127.0.0.1" => {
                "局域网分享使用明文 HTTP。请仅在可信网络使用，并设置独立密码。"
            }
            Kind::Share => "仅此电脑可通过 WebDAV 访问。关闭只读后，登录用户可以修改或删除文件。",
            Kind::Ftp if !self.p.ftps => {
                "FTP 会明文传输账号和文件。服务器支持时，建议开启显式 FTPS。"
            }
            Kind::Smb if self.p.inplace => {
                "直接写入适用于无法重命名临时文件的服务器。传输中断可能留下不完整的文件。"
            }
            Kind::Smb => "共享名不包含主机名。仅在服务器无法重命名临时文件时启用直接写入。",
            Kind::Dav => {
                "端口留空时使用地址中的端口，默认 HTTP 80、HTTPS 443。单独填写的端口优先。"
            }
            Kind::Ftp => "使用显式 FTPS 加密连接。请确认服务器支持此模式。",
        };
        body = body
            .child(
                row().gap_4().child(field("用户名", &self.user)).child(
                    col()
                        .gap_2()
                        .flex_1()
                        .min_w_0()
                        .child(bold("密码", 13., 0x435371))
                        .child(Input::new(&self.password).mask_toggle()),
                ),
            )
            .child(div().h(px(1.)).bg(rgb(LINE)))
            .child(self.toggles(cx))
            .child(
                row()
                    .gap_2()
                    .child(icon(I::ShieldCheck, 16., MUTED))
                    .child(txt(tip, 12., MUTED).flex_1()),
            );
        let mut actions = row().gap_2();
        if self.testing {
            actions = actions.child(txt("检测中…", 13., BLUE))
        } else {
            actions = actions.child(
                button(
                    "test",
                    if share {
                        "检查配置"
                    } else {
                        "测试连接"
                    },
                    I::Activity,
                    false,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.notice = None;
                    if let Err(e) = this.form.as_mut().unwrap().run_test(cx) {
                        this.notify(true, e.to_string(), cx)
                    }
                })),
            );
        }
        actions = actions.child(div().flex_1());
        for (start, label) in [
            (false, "仅保存"),
            (
                true,
                if share {
                    "保存并分享"
                } else {
                    "保存并挂载"
                },
            ),
        ] {
            actions = actions.child(
                button(label, label, if start { I::Play } else { I::Check }, start).on_click(
                    cx.listener(move |this, _, w, cx| {
                        if let Err(e) = this.save(start, w, cx) {
                            this.notify(true, format!("{e:#}"), cx)
                        }
                    }),
                ),
            )
        }
        col()
            .gap_5()
            .child(
                row()
                    .gap_3()
                    .child(protocol(k, 43.))
                    .child(bold(title, 23., INK).flex_1())
                    .child(button("cancel", "取消", I::X, false).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.form = None;
                            this.notice = None;
                            cx.notify()
                        },
                    ))),
            )
            .child(body)
            .child(actions)
    }
}
