use super::*;

impl Workspace {
    fn confirmation(&self, action: Confirmation, cx: &mut Context<Self>) -> Div {
        let (title, body, ok) = match action {
            Confirmation::Exit => (
                "退出 RLink？",
                "将先卸载所有盘符，再停止分享。请先保存并关闭远程文件。".to_owned(),
                "断开并退出",
            ),
            Confirmation::Disconnect => (
                "断开所有连接？",
                "将卸载所有盘符并停止分享。请先保存并关闭远程文件。".to_owned(),
                "全部断开",
            ),
            Confirmation::Remove(id) => (
                "移除连接？",
                format!(
                    "将移除「{}」的保存配置，本地和远程文件将保留。",
                    self.profile(id).name
                ),
                "移除配置",
            ),
        };
        row().size_full().justify_center().bg(rgb(0xeff3fc)).child(
            card()
                .w(px(440.))
                .p_6()
                .gap_4()
                .shadow_md()
                .child(
                    row()
                        .gap_3()
                        .child(badge(I::CircleAlert, BLUE, 0xeaf0ff, 36.))
                        .child(bold(title, 20., INK)),
                )
                .child(txt(body, 14., MUTED))
                .child(
                    row()
                        .justify_end()
                        .mt_2()
                        .gap_2()
                        .child(
                            button("cancel-action", "取消", I::X, false).on_click(cx.listener(
                                |this, _, _, cx| {
                                    this.confirm = None;
                                    cx.notify()
                                },
                            )),
                        )
                        .child(
                            button("confirm-action", ok, I::Check, true).on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.confirm = None;
                                    match action {
                                        Confirmation::Remove(id) => this.remove(id, cx),
                                        Confirmation::Disconnect | Confirmation::Exit => {
                                            this.closing = matches!(action, Confirmation::Exit);
                                            this.stop_all(cx);
                                        }
                                    }
                                    cx.notify();
                                },
                            )),
                        ),
                ),
        )
    }
    fn sidebar(&self, cx: &mut Context<Self>) -> Div {
        let mut nav = col()
            .w(px(202.))
            .flex_shrink_0()
            .h_full()
            .bg(rgb(WHITE))
            .border_r_1()
            .border_color(rgb(LINE))
            .px(px(15.))
            .py(px(26.))
            .gap_1()
            .child(
                row()
                    .gap_3()
                    .px_2()
                    .mb_6()
                    .child(badge(I::Link2, WHITE, BLUE, 38.))
                    .child(
                        bold("RLink", 23., INK)
                            .font_family("Segoe UI")
                            .font_weight(FontWeight::BOLD),
                    ),
            );
        for (page, i) in [
            (Page::All, I::LayoutGrid),
            (Page::Mounts, I::HardDrive),
            (Page::Shares, I::FolderUp),
            (Page::Logs, I::ScrollText),
            (Page::Environment, I::Settings),
        ] {
            if page == Page::All || page == Page::Logs {
                nav = nav.child(
                    txt(
                        if page == Page::All {
                            "工作区"
                        } else {
                            "工具"
                        },
                        12.,
                        0x8795ab,
                    )
                    .px_3()
                    .mb_1()
                    .when(page == Page::Logs, |d| d.mt_5()),
                )
            }
            let on = self.page == page;
            let fg = if on { BLUE } else { 0x52617a };
            nav = nav.child(
                row()
                    .id(("nav", page as usize))
                    .h(px(43.))
                    .px_3()
                    .gap_3()
                    .rounded(px(9.))
                    .cursor_pointer()
                    .when(on, |d| d.bg(rgb(0xeaf0ff)))
                    .when(!on, |d| d.hover(|d| d.bg(rgb(PALE))))
                    .child(icon(i, 18., fg))
                    .child(bold(page.title(), 14., fg).flex_1())
                    .when(matches!(page, Page::Mounts | Page::Shares), |d| {
                        d.child(txt(
                            self.profiles
                                .iter()
                                .filter(|p| page.accepts(p))
                                .count()
                                .to_string(),
                            12.,
                            fg,
                        ))
                    })
                    .on_click(cx.listener(move |this, _, w, cx| this.navigate(page, w, cx))),
            );
        }
        let ok = self.ready == (true, true);
        nav.child(div().flex_1()).child(
            col()
                .px_3()
                .gap_2()
                .child(
                    row()
                        .gap_2()
                        .child(div().size(px(8.)).rounded_full().bg(rgb(if ok {
                            0x18b982
                        } else {
                            0xe2a12a
                        })))
                        .child(txt(
                            if ok {
                                "运行环境就绪"
                            } else {
                                "请检查运行环境"
                            },
                            13.,
                            MUTED,
                        )),
                )
                .child(txt(
                    concat!("RLink   v", env!("CARGO_PKG_VERSION")),
                    12.,
                    0x8b99b0,
                )),
        )
    }

    fn quick(&self, k: Kind, cx: &mut Context<Self>) -> Stateful<Div> {
        let detail = match k {
            Kind::Dav => "云盘与网络存储",
            Kind::Smb => "局域网共享",
            Kind::Ftp => "文件传输服务",
            Kind::Share => "通过 WebDAV 分享",
        };
        card()
            .id(("quick", k as usize))
            .flex_1()
            .min_w_0()
            .cursor_pointer()
            .p(px(18.))
            .gap_1()
            .hover(|d| d.border_color(rgb(0xa6bdfa)).shadow_sm())
            .child(
                row()
                    .justify_between()
                    .mb_2()
                    .child(protocol(k, 40.))
                    .child(icon(I::ArrowUpRight, 17., 0x9aa9be)),
            )
            .child(bold(k.label(), 16., INK))
            .child(txt(detail, 12., MUTED))
            .on_click(
                cx.listener(move |this, _, w, cx| {
                    this.edit(Profile::new(k, &this.profiles), w, cx)
                }),
            )
    }

    fn item(&self, p: &Profile, cx: &mut Context<Self>) -> Div {
        let id = p.id;
        let running = self.sessions.contains_key(&id);
        let pending = self.pending.contains(&id) || self.startup_mounts.contains(&id);
        let failed = self.failed.contains(&id);
        let (status, fg, bg) = if pending {
            ("处理中", BLUE, 0xeaf1ff)
        } else if running {
            (if p.share() { "分享中" } else { "已挂载" }, GREEN, 0xe2f8ef)
        } else if failed {
            ("启动失败", RED, 0xffebeb)
        } else {
            ("未连接", MUTED, PALE)
        };
        let operation = match (running, p.share()) {
            (true, true) => "停止",
            (true, false) => "卸载",
            (false, true) => "分享",
            (false, false) => "挂载",
        };
        let mut actions = row().gap_2().flex_shrink_0();
        if !pending && !self.closing && !self.stopping_all {
            if running {
                if p.share() {
                    actions = actions
                        .child(button(("copy", id), "复制地址", I::Copy, false).on_click(
                            cx.listener(move |this, _, _, cx| this.copy_address(id, cx)),
                        ));
                }
                actions = actions.child(
                    button(("open", id), "打开", I::FolderOpen, false)
                        .on_click(cx.listener(move |this, _, _, cx| this.open_folder(id, cx))),
                );
            } else {
                actions =
                    actions
                        .child(button(("edit", id), "编辑", I::Pencil, false).on_click(
                            cx.listener(move |this, _, w, cx| {
                                this.edit(this.profile(id).clone(), w, cx)
                            }),
                        ))
                        .child(button(("remove", id), "移除", I::Trash, false).on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.confirm = Some(Confirmation::Remove(id));
                                cx.notify()
                            }),
                        ));
            }
            actions = actions.child(
                button(
                    ("toggle", id),
                    operation,
                    if running { I::CircleStop } else { I::Play },
                    !running,
                )
                .on_click(cx.listener(move |this, _, _, cx| this.toggle(id, cx))),
            );
        }
        let target = if p.share() {
            p.address()
        } else {
            p.drive.clone()
        };
        row()
            .p_4()
            .gap_3()
            .bg(rgb(WHITE))
            .rounded(px(12.))
            .border_1()
            .border_color(rgb(LINE))
            .child(protocol(p.kind, 40.))
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(
                        row()
                            .gap_2()
                            .child(bold(p.name.clone(), 15., INK).truncate())
                            .child(
                                txt(status, 11., fg)
                                    .flex_shrink_0()
                                    .bg(rgb(bg))
                                    .px_2()
                                    .py(px(2.))
                                    .rounded_full(),
                            ),
                    )
                    .child(
                        txt(
                            format!(
                                "{}   ·   {}   ·   {}{}",
                                target,
                                if p.readonly { "只读" } else { "读写" },
                                if p.share() {
                                    p.path.clone()
                                } else {
                                    p.address()
                                },
                                if p.auto { "   ·   自动启动" } else { "" }
                            ),
                            12.,
                            MUTED,
                        )
                        .truncate(),
                    ),
            )
            .child(actions)
    }

    fn connections(&self, cx: &mut Context<Self>) -> Div {
        let query = self.search.read(cx).value().trim().to_lowercase();
        let profiles: Vec<_> = self
            .profiles
            .iter()
            .filter(|p| {
                self.page.accepts(p)
                    && [&p.name, &p.address(), &p.path, &p.drive]
                        .iter()
                        .any(|s| s.to_lowercase().contains(&query))
            })
            .collect();
        let mut quick = row().gap_3();
        for kind in [Kind::Dav, Kind::Smb, Kind::Ftp, Kind::Share] {
            if (kind == Kind::Share && self.page == Page::Mounts)
                || (kind != Kind::Share && self.page == Page::Shares)
            {
                continue;
            }
            quick = quick.child(self.quick(kind, cx));
        }
        let shares = self
            .profiles
            .iter()
            .filter(|p| p.share() && self.sessions.contains_key(&p.id))
            .count();
        let head = row()
            .justify_between()
            .child(
                col()
                    .gap_1()
                    .child(bold(self.page.title(), 26., INK))
                    .child(txt(
                        format!(
                            "{} 个已挂载    /    {} 个分享中",
                            self.sessions.len() - shares,
                            shares
                        ),
                        13.,
                        MUTED,
                    )),
            )
            .when(!self.sessions.is_empty() && self.pending.is_empty(), |d| {
                d.child(
                    button("stop-all", "全部断开", I::Unplug, false).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.confirm = Some(Confirmation::Disconnect);
                            cx.notify();
                        },
                    )),
                )
            });
        let mut list = col().gap_3();
        if profiles.is_empty() {
            let empty = query.is_empty();
            list = list.child(
                card()
                    .items_center()
                    .justify_center()
                    .h(px(252.))
                    .gap_2()
                    .child(img(self.art.clone()).w(px(220.)).h(px(105.)))
                    .child(bold(
                        if empty {
                            "还没有保存的连接"
                        } else {
                            "未找到匹配的连接"
                        },
                        17.,
                        INK,
                    ))
                    .child(txt(
                        if !empty {
                            "试试其他名称或地址"
                        } else {
                            match self.page {
                                Page::Shares => "点击上方「本地分享」，选择要分享的文件夹",
                                Page::Mounts => "选择上方的协议，将远程目录挂载到本地盘符",
                                _ => "选择上方的协议添加挂载，或分享本地文件夹",
                            }
                        },
                        13.,
                        MUTED,
                    )),
            );
        } else {
            for p in &profiles {
                list = list.child(self.item(p, cx))
            }
        }
        col()
            .child(head)
            .child(
                bold(
                    if self.page == Page::Shares {
                        "新建分享"
                    } else {
                        "快速添加"
                    },
                    15.,
                    INK,
                )
                .mt(px(28.))
                .mb_3(),
            )
            .child(quick)
            .child(
                row()
                    .mt(px(27.))
                    .mb_3()
                    .gap_2()
                    .child(bold("已保存的连接", 15., INK))
                    .child(
                        txt(profiles.len().to_string(), 12., MUTED)
                            .bg(rgb(0xe9edf6))
                            .px_2()
                            .rounded_full(),
                    )
                    .child(div().flex_1())
                    .child(
                        div().w(px(212.)).child(
                            Input::new(&self.search)
                                .prefix(icon(I::Search, 16., MUTED))
                                .cleanable(true),
                        ),
                    ),
            )
            .child(list)
    }

    fn logs(&self, cx: &mut Context<Self>) -> Div {
        let mut items = card().px_5();
        for (time, bad, msg) in &self.logs {
            items = items.child(
                row()
                    .gap_3()
                    .py_3()
                    .border_b_1()
                    .border_color(rgb(PALE))
                    .child(txt(time.clone(), 13., MUTED))
                    .child(icon(
                        if *bad { I::CircleAlert } else { I::Activity },
                        16.,
                        if *bad { RED } else { BLUE },
                    ))
                    .child(txt(msg.clone(), 13., if *bad { RED } else { INK }).flex_1()),
            );
        }
        col()
            .gap_5()
            .child(
                row()
                    .justify_between()
                    .child(bold("运行日志", 26., INK))
                    .child(
                        button("clear", "清空", I::Trash, false).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.logs.clear();
                                cx.notify()
                            },
                        )),
                    ),
            )
            .child(txt("仅保留本次运行的最近 250 条记录。", 13., MUTED))
            .when(self.logs.is_empty(), |d| {
                d.child(txt("暂无记录", 14., MUTED))
            })
            .child(items)
    }

    fn environment(&self, cx: &mut Context<Self>) -> Div {
        let mut page = col().gap_4().child(
            row()
                .justify_between()
                .child(bold("设置", 26., INK))
                .child(
                    button("quit-app","退出 RLink",I::Power,false).on_click(cx.listener(|this,_,_,cx|this.request_exit(cx)))
                ),
        )
        .child(card().p_5().gap_4()
            .child(row().gap_3().child(badge(I::Power,BLUE,0xeaf0ff,40.))
                .child(col().gap_1().flex_1().child(bold("开机自启动",16.,INK))
                    .child(txt("登录 Windows 后在系统托盘运行，自动连接已勾选「随 RLink 启动」的项目。",13.,MUTED)))
                .child(Switch::new("autostart").accessibility_label("开机自启动").checked(self.autostart)
                    .on_click(cx.listener(|this,on:&bool,_,cx|{this.change_startup(*on,cx);}))))
            .child(div().h(px(1.)).bg(rgb(LINE)))
            .child(row().gap_2().child(icon(I::Info,16.,MUTED)).child(txt(if self.tray.is_some(){
                "关闭窗口后挂载和分享继续运行。左键单击托盘图标恢复窗口，右键管理连接或退出。"
            }else{"系统托盘不可用，关闭窗口将请求退出。"},13.,MUTED).flex_1())))
        .child(row().justify_between().child(bold("运行环境",17.,INK)).child(
                    button("check", "重新检测", I::RefreshCw, false).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.ready = (engine::binary().is_ok(), engine::driver());
                            this.notify(false, "环境检测完成".into(), cx);
                        },
                    )),
                ),
        );
        for (i, title, desc, ok, link) in [
            (
                I::Server,
                "rclone",
                engine::binary()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|e| e.to_string()),
                self.ready.0,
                "https://rclone.org/downloads/",
            ),
            (
                I::HardDrive,
                "WinFsp",
                "Windows 盘符挂载驱动。本地分享可以独立运行。".into(),
                self.ready.1,
                "https://winfsp.dev/rel/",
            ),
        ] {
            page = page.child(
                card()
                    .p_5()
                    .gap_3()
                    .child(
                        row()
                            .gap_3()
                            .child(badge(i, BLUE, 0xeaf0ff, 40.))
                            .child(bold(title, 17., INK).flex_1())
                            .child(txt(
                                if ok { "已找到" } else { "未检测到" },
                                13.,
                                if ok { GREEN } else { RED },
                            ))
                            .child(
                                button(title, "下载页", I::ArrowUpRight, false)
                                    .on_click(move |_, _, cx| cx.open_url(link)),
                            ),
                    )
                    .child(txt(desc, 13., MUTED)),
            )
        }
        page.child(card().p_5().gap_3().child(row().gap_2().child(icon(I::ShieldCheck,20.,GREEN)).child(bold("本地数据",16.,INK)))
            .child(txt("连接配置由 Windows 当前账户加密保存。挂载写入缓存为本地文件，请在上传完成后再卸载。",13.,MUTED))
            .child(row().child(button("dir","打开数据目录",I::FolderOpen,false).on_click(cx.listener(|this,_,_,cx|{
                if let Err(e)=model::data_dir().and_then(|d|Ok(std::process::Command::new("explorer.exe").arg(d).spawn()?)){this.notify(true,e.to_string(),cx)}
            })))))
    }
}

impl Render for Workspace {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(action) = self.confirm {
            return self.confirmation(action, cx);
        }
        if self.closing {
            return row()
                .size_full()
                .justify_center()
                .bg(rgb(PALE))
                .gap_3()
                .child(icon(I::RefreshCw, 20., BLUE))
                .child(bold("正在检查上传队列并断开连接…", 16., INK));
        }
        let mut main = col().flex_1().min_w_0().h_full();
        if let Some((bad, msg)) = &self.notice {
            let color = if *bad { RED } else { GREEN };
            main = main.child(
                row()
                    .px_5()
                    .py_3()
                    .gap_3()
                    .bg(rgb(if *bad { 0xffefef } else { 0xe1f7ef }))
                    .child(icon(
                        if *bad { I::CircleAlert } else { I::CircleCheck },
                        17.,
                        color,
                    ))
                    .child(
                        txt(msg.clone(), 13., color)
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .max_h(px(71.)),
                    )
                    .child(
                        div()
                            .id("dismiss")
                            .cursor_pointer()
                            .child(icon(I::X, 16., color))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.notice = None;
                                cx.notify()
                            })),
                    ),
            );
        }
        let content = if let Some(f) = &self.form {
            f.view(&self.profiles, cx)
        } else {
            match self.page {
                Page::Logs => self.logs(cx),
                Page::Environment => self.environment(cx),
                _ => self.connections(cx),
            }
        };
        let scroll = div()
            .id(if self.form.is_some() {
                "form-scroll"
            } else {
                self.page.title()
            })
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(div().px(px(32.)).py(px(28.)).child(content));
        row()
            .size_full()
            .text_color(rgb(INK))
            .font_family("Microsoft YaHei UI")
            .bg(rgb(PALE))
            .child(self.sidebar(cx))
            .child(main.child(scroll))
    }
}
