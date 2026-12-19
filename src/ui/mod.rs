mod form;
mod system;
mod views;
use crate::desktop;
use anyhow::{Result, ensure};
use form::Form;
use gpui_kit::{
    assets::IconName as I,
    component::{
        Icon,
        input::{Input, InputState},
        switch::Switch,
    },
    prelude::FluentBuilder,
    *,
};
use rlink::{
    engine::{self, Session},
    model::{self, Kind, Profile},
};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::Arc,
    time::Duration,
};

#[derive(Clone, Copy, PartialEq)]
enum Page {
    All,
    Mounts,
    Shares,
    Logs,
    Environment,
}
impl Page {
    fn title(self) -> &'static str {
        match self {
            Self::All => "全部连接",
            Self::Mounts => "远程挂载",
            Self::Shares => "本地分享",
            Self::Logs => "运行日志",
            Self::Environment => "设置",
        }
    }
    fn accepts(self, p: &Profile) -> bool {
        match self {
            Self::All => true,
            Self::Mounts => !p.share(),
            Self::Shares => p.share(),
            _ => false,
        }
    }
}

#[derive(Clone, Copy)]
enum Confirmation {
    Exit,
    Disconnect,
    Remove(u64),
}

pub struct Workspace {
    tray: Option<desktop::Tray>,
    autostart: bool,
    confirm: Option<Confirmation>,
    profiles: Vec<Profile>,
    sessions: HashMap<u64, Session>,
    pending: HashSet<u64>,
    failed: HashSet<u64>,
    logs: VecDeque<(String, bool, String)>,
    notice: Option<(bool, String)>,
    page: Page,
    search: Entity<InputState>,
    form: Option<Form>,
    closing: bool,
    stopping_all: bool,
    startup_mounts: Vec<u64>,
    ready: (bool, bool),
    art: Arc<Image>,
}

impl Workspace {
    pub fn new(
        profiles: Vec<Profile>,
        background: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("搜索名称或地址"));
        cx.observe(&search, |_, _, cx| cx.notify()).detach();
        let mut this = Self {
            tray: None,
            autostart: false,
            confirm: None,
            profiles,
            sessions: HashMap::new(),
            pending: HashSet::new(),
            failed: HashSet::new(),
            logs: VecDeque::new(),
            notice: None,
            page: Page::All,
            search,
            form: None,
            closing: false,
            stopping_all: false,
            startup_mounts: vec![],
            ready: (engine::binary().is_ok(), engine::driver()),
            art: Arc::new(Image::from_bytes(
                ImageFormat::Svg,
                include_bytes!("../../assets/empty.svg").to_vec(),
            )),
        };
        this.log(false, "RLink 已启动".into());
        this.refresh_startup(cx);
        if let Err(e) = this.setup_tray(window, cx) {
            this.tray = None;
            this.notify(true, format!("托盘不可用，关闭窗口将请求退出 · {e:#}"), cx);
            if background {
                desktop::show(window);
            }
        }
        let weak = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            weak.update(cx, |this, cx| {
                if this.tray.is_some() {
                    this.confirm = None;
                    if let Err(e) = desktop::hide(window) {
                        this.notify(true, format!("无法隐藏到托盘 · {e}"), cx);
                    }
                    cx.notify();
                } else {
                    this.request_exit(cx);
                }
                false
            })
            .unwrap_or(true)
        });
        cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(2)).await;
                if weak
                    .update(cx, |this, cx| {
                        let mut lost = vec![];
                        this.sessions.retain(|id, session| match session.exited() {
                            Ok(false) => true,
                            result => {
                                lost.push((
                                    *id,
                                    result
                                        .err()
                                        .map(|e| e.to_string())
                                        .unwrap_or("进程意外退出".into()),
                                ));
                                false
                            }
                        });
                        for (id, e) in lost {
                            this.failed.insert(id);
                            this.notify(true, format!("{} · {e}", this.profile(id).name), cx);
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        let mut shares = Vec::new();
        for p in this.profiles.iter().filter(|p| p.auto) {
            if p.share() {
                shares.push(p.id)
            } else {
                this.startup_mounts.push(p.id)
            }
        }
        for id in shares {
            this.toggle(id, cx)
        }
        this.advance_batch(cx);
        this
    }
    fn advance_batch(&mut self, cx: &mut Context<Self>) {
        if !self.pending.is_empty() {
            return;
        }
        // A WebDAV mount can use a share served by this same instance.
        for id in std::mem::take(&mut self.startup_mounts) {
            if self.profiles.iter().any(|p| p.id == id && p.auto)
                && !self.sessions.contains_key(&id)
            {
                self.toggle(id, cx);
            }
        }
        if self.stopping_all {
            self.stopping_all = false;
            for id in self.sessions.keys().copied().collect::<Vec<_>>() {
                self.toggle(id, cx);
            }
        }
        if self.closing && self.pending.is_empty() && self.sessions.is_empty() {
            cx.quit();
        }
    }
    fn profile(&self, id: u64) -> &Profile {
        self.profiles.iter().find(|p| p.id == id).unwrap()
    }
    fn log(&mut self, bad: bool, msg: String) {
        self.logs.push_front((
            chrono::Local::now().format("%H:%M:%S").to_string(),
            bad,
            msg,
        ));
        self.logs.truncate(250);
    }
    fn notify(&mut self, bad: bool, msg: String, cx: &mut Context<Self>) {
        self.log(bad, msg.clone());
        self.notice = Some((bad, msg));
        cx.notify();
    }
    fn navigate(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |s, cx| s.set_value("", window, cx));
        self.page = page;
        self.form = None;
        self.notice = None;
        if page == Page::Environment {
            self.refresh_startup(cx)
        }
        cx.notify();
    }
    fn edit(&mut self, p: Profile, window: &mut Window, cx: &mut Context<Self>) {
        self.notice = None;
        self.form = Some(Form::new(p, &self.profiles, window, cx));
        cx.notify()
    }
    fn remove(&mut self, id: u64, cx: &mut Context<Self>) {
        let mut next = self.profiles.clone();
        next.retain(|p| p.id != id);
        match model::data_dir().and_then(|dir| model::save(&dir, &next)) {
            Ok(()) => {
                self.profiles = next;
                self.failed.remove(&id);
                self.notify(false, "已移除连接".into(), cx)
            }
            Err(e) => self.notify(true, format!("无法保存配置 · {e}"), cx),
        }
    }
    fn save(&mut self, start: bool, window: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        let mut p = self.form.as_ref().unwrap().read(cx)?;
        ensure!(
            !self.pending.contains(&p.id) && !self.sessions.contains_key(&p.id),
            "请先断开连接"
        );
        let mut next = self.profiles.clone();
        for other in next.iter().filter(|q| q.id != p.id) {
            ensure!(p.name != other.name, "已有同名连接");
            if !p.share() && !other.share() {
                ensure!(p.drive != other.drive, "盘符已分配给其他连接")
            }
            if p.share() && other.share() {
                ensure!(
                    p.port != other.port || p.host != other.host,
                    "该地址和端口已分配给其他分享"
                )
            }
        }
        if let Some(old) = next.iter_mut().find(|q| q.id == p.id) {
            self.failed.remove(&p.id);
            // Don't replay cached writes on a different server or account.
            if old.address() != p.address() || old.user != p.user || old.domain != p.domain {
                p.id = getrandom::u64().unwrap()
            }
            *old = p.clone();
        } else {
            next.insert(0, p.clone());
        }
        model::save(&model::data_dir()?, &next)?;
        self.profiles = next;
        self.navigate(
            if self.page.accepts(&p) {
                self.page
            } else {
                Page::All
            },
            window,
            cx,
        );
        if start {
            self.toggle(p.id, cx)
        } else {
            self.notify(false, format!("已保存「{}」", p.name), cx)
        }
        Ok(())
    }
    fn stop_all(&mut self, cx: &mut Context<Self>) {
        self.stopping_all = true;
        for id in self.sessions.keys().copied().collect::<Vec<_>>() {
            if !self.profile(id).share() {
                self.toggle(id, cx)
            }
        }
        self.advance_batch(cx);
    }
    fn toggle(&mut self, id: u64, cx: &mut Context<Self>) {
        if !self.pending.insert(id) {
            return;
        }
        let p = self.profile(id).clone();
        let existing = self.sessions.remove(&id);
        let stop = existing.is_some();
        let verb = match (stop, p.share()) {
            (true, true) => "停止分享",
            (true, false) => "卸载",
            (false, true) => "启动分享",
            (false, false) => "挂载",
        };
        self.failed.remove(&id);
        self.notice = None;
        self.log(false, format!("正在{verb}「{}」", p.name));
        cx.notify();
        let task = cx.background_executor().spawn(async move {
            if let Some(mut session) = existing {
                match session.stop() {
                    Ok(()) => (None, Ok(())),
                    Err(e) => (Some(session), Err(e)),
                }
            } else {
                match Session::start(&p) {
                    Ok(s) => (Some(s), Ok(())),
                    Err(e) => (None, Err(e)),
                }
            }
        });
        cx.spawn(async move |weak, cx| {
            let (session, outcome) = task.await;
            let _ = weak.update(cx, |this, cx| {
                this.pending.remove(&id);
                if let Some(s) = session {
                    this.sessions.insert(id, s);
                }
                let name = this.profile(id).name.clone();
                match outcome {
                    Ok(()) => this.notify(false, format!("「{name}」{verb}成功"), cx),
                    Err(e) => {
                        this.closing = false;
                        this.stopping_all = false;
                        if !stop {
                            this.failed.insert(id);
                        }
                        this.notify(true, format!("「{name}」{verb}失败 · {e:#}"), cx);
                    }
                }
                this.advance_batch(cx);
            });
        })
        .detach();
    }
}

const BLUE: u32 = 0x335eea;
const INK: u32 = 0x18263f;
const MUTED: u32 = 0x697994;
const LINE: u32 = 0xe1e7f1;
const GREEN: u32 = 0x078862;
const RED: u32 = 0xbe3e49;
const WHITE: u32 = 0xffffff;
const PALE: u32 = 0xf5f7fc;
fn row() -> Div {
    div().flex().items_center()
}
fn col() -> Div {
    div().flex().flex_col()
}
fn txt(s: impl Into<SharedString>, size: f32, color: u32) -> Div {
    div()
        .text_size(px(size))
        .text_color(rgb(color))
        .child(s.into())
}
fn bold(s: impl Into<SharedString>, size: f32, color: u32) -> Div {
    txt(s, size, color).font_weight(FontWeight::SEMIBOLD)
}
fn icon(i: I, size: f32, color: u32) -> Icon {
    Icon::new(i).size(px(size)).text_color(rgb(color))
}
fn card() -> Div {
    col()
        .bg(rgb(WHITE))
        .border_1()
        .border_color(rgb(LINE))
        .rounded(px(14.))
}
fn button(id: impl Into<ElementId>, label: &'static str, i: I, primary: bool) -> Stateful<Div> {
    let fg = if primary { WHITE } else { 0x435371 };
    row()
        .id(id)
        .flex_shrink_0()
        .justify_center()
        .cursor_pointer()
        .gap_2()
        .h(px(35.))
        .px_3()
        .border_1()
        .border_color(rgb(if primary { BLUE } else { LINE }))
        .rounded(px(8.))
        .bg(rgb(if primary { BLUE } else { WHITE }))
        .hover(move |s| s.bg(rgb(if primary { 0x234ece } else { 0xf0f4ff })))
        .child(icon(i, 16., fg))
        .when(!label.is_empty(), |d| d.child(bold(label, 13., fg)))
}
fn badge(i: I, color: u32, bg: u32, size: f32) -> Div {
    row()
        .size(px(size))
        .flex_shrink_0()
        .justify_center()
        .rounded(px(size * 0.28))
        .bg(rgb(bg))
        .child(icon(i, size * 0.54, color))
}
fn protocol(k: Kind, size: f32) -> Div {
    let (i, color, bg) = match k {
        Kind::Dav => (I::Cloud, BLUE, 0xe9efff),
        Kind::Smb => (I::Network, 0x7351d6, 0xf1ebff),
        Kind::Ftp => (I::ArrowLeftRight, 0xc9750c, 0xfff2d9),
        Kind::Share => (I::FolderUp, GREEN, 0xdff8f0),
    };
    badge(i, color, bg, size)
}
