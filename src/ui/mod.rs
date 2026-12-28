use rlink::i18n as lang;
#[cfg(test)]
mod documentation;
mod form;
mod system;
mod views;
use crate::desktop::{self, Action, Tray};
use crate::updates;
use anyhow::{Result, ensure};
use cpui::{App, AppControl, Bitmap, Color, IconName as I, Options, Ui, Window};
use form::Form;
use rlink::{
    engine::{self, Session},
    model::{self, Kind, Profile},
};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::PathBuf,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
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
            Self::All => lang::all(),
            Self::Mounts => lang::mounts(),
            Self::Shares => lang::shares(),
            Self::Logs => lang::logs(),
            Self::Environment => lang::settings(),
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
    InstallUpdate,
    Remove(u64),
}

type Update = Box<dyn FnOnce(&mut Workspace) + Send>;
pub struct Workspace {
    restore: Option<desktop::RestoreEvent>,
    tray: Option<Tray>,
    actions: Option<async_channel::Receiver<Action>>,
    waker: Option<cpui::Waker>,
    tx: mpsc::Sender<Update>,
    rx: mpsc::Receiver<Update>,
    dir: PathBuf,
    autostart: bool,
    #[cfg(target_os = "linux")]
    use_keyring: bool,
    updates: updates::Checks,
    confirm: Option<Confirmation>,
    profiles: Vec<Profile>,
    sessions: HashMap<u64, Session>,
    openlist_admin: Option<rlink::openlist::Lease>,
    pending: HashSet<u64>,
    failed: HashSet<u64>,
    logs: VecDeque<(String, bool, String)>,
    toasts: VecDeque<(Instant, bool, String)>,
    page: Page,
    search: String,
    form: Option<Form>,
    closing: bool,
    stopping_all: bool,
    installing_update: bool,
    startup_mounts: Vec<u64>,
    art: Bitmap,
    icon: Bitmap,
    wayland_window: Option<Options>,
    show: bool,
    hide: bool,
    quit: bool,
    last_check: Instant,
}
impl Workspace {
    pub fn new(
        profiles: Vec<Profile>,
        dir: PathBuf,
        restore: desktop::RestoreEvent,
    ) -> Result<Self> {
        let (tx, rx) = mpsc::channel();
        Ok(Self {
            restore: Some(restore),
            tray: None,
            actions: None,
            waker: None,
            tx,
            rx,
            updates: updates::Checks::load(&dir),
            #[cfg(target_os = "linux")]
            use_keyring: model::uses_keyring(&dir)?,
            dir,
            autostart: desktop::autostart().unwrap_or(false),
            confirm: None,
            profiles,
            sessions: HashMap::new(),
            openlist_admin: None,
            pending: HashSet::new(),
            failed: HashSet::new(),
            logs: VecDeque::new(),
            toasts: VecDeque::new(),
            page: Page::All,
            search: String::new(),
            form: None,
            closing: false,
            stopping_all: false,
            installing_update: false,
            startup_mounts: vec![],
            icon: Bitmap::from_png(include_bytes!(concat!(env!("OUT_DIR"), "/icon.png")))?,
            wayland_window: None,
            art: Bitmap::from_png(include_bytes!(concat!(env!("OUT_DIR"), "/empty.png")))?,
            show: false,
            hide: false,
            quit: false,
            last_check: Instant::now(),
        })
    }
    pub fn window_options(&self) -> Options {
        Self::main_window(&self.icon)
    }

    fn main_window(icon: &Bitmap) -> Options {
        Options::new("RLink")
            .size(1080, 720)
            .centered()
            .min_size(900, 600)
            .theme(crate::theme())
            .icon(icon.clone())
    }

    #[cfg(any(target_os = "linux", test))]
    fn remember_wayland_window(&mut self, size: (f32, f32), maximized: bool) {
        let options = self
            .wayland_window
            .get_or_insert_with(|| Self::main_window(&self.icon));
        options.maximized = maximized;
        if !maximized {
            options.size = size;
        }
    }

    fn close_to_tray(&mut self) -> bool {
        self.confirm = None;
        // CPUI cannot hide a mapped Wayland window. Drop only the window;
        // update keeps the tray and sessions alive until an explicit quit.
        if self.wayland_window.is_some() {
            return true;
        }
        self.hide = true;
        false
    }

    fn spawn<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> T + Send + 'static,
        done: impl FnOnce(&mut Self, T) + Send + 'static,
    ) {
        let tx = self.tx.clone();
        let wake = self.waker.clone().unwrap();
        thread::spawn(move || {
            let out = work();
            let _ = tx.send(Box::new(move |this| done(this, out)));
            wake.wake();
        });
    }
    fn init(&mut self, waker: cpui::Waker) {
        self.waker = Some(waker.clone());
        self.log(false, lang::started().into());
        match Tray::new(waker.clone()) {
            Ok((tray, events)) => {
                self.tray = Some(tray);
                self.actions = Some(events);
            }
            Err(e) => {
                self.show = true;
                self.notify(true, lang::tray_unavailable(e))
            }
        }
        // CPUI does not paint hidden windows. Wake App::update independently.
        let tx = self.tx.clone();
        let request = self.restore.take().unwrap();
        thread::spawn(move || {
            loop {
                let show = request.wait();
                if tx.send(Box::new(move |this| this.show |= show)).is_err() {
                    break;
                }
                waker.wake();
            }
        });
        let mut shares = vec![];
        for p in self.profiles.iter().filter(|p| p.auto) {
            if p.share() {
                shares.push(p.id)
            } else {
                self.startup_mounts.push(p.id)
            }
        }
        for id in shares {
            self.toggle(id)
        }
        self.advance_batch();
        self.check_updates(false);
    }
    fn advance_batch(&mut self) {
        if !self.pending.is_empty() {
            return;
        }
        for id in std::mem::take(&mut self.startup_mounts) {
            if self.profiles.iter().any(|p| p.id == id && p.auto)
                && !self.sessions.contains_key(&id)
            {
                self.toggle(id)
            }
        }
        if self.stopping_all {
            let mounts = self
                .sessions
                .keys()
                .copied()
                .filter(|&id| !self.profile(id).share())
                .collect::<Vec<_>>();
            let ids = if mounts.is_empty() {
                self.sessions.keys().copied().collect()
            } else {
                mounts
            };
            if ids.is_empty() {
                self.stopping_all = false;
                if self.installing_update {
                    self.installing_update = false;
                    match self.start_update_installer() {
                        Ok(()) => self.quit = true,
                        Err(e) => {
                            self.closing = false;
                            self.notify(true, format!("{e:#}"));
                        }
                    }
                } else {
                    self.quit = self.closing;
                }
            }
            for id in ids {
                self.toggle(id)
            }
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
    fn notify(&mut self, bad: bool, msg: String) {
        self.log(bad, msg.clone());
        // Hidden tray windows do not render. Keep only the latest visible stack.
        if self.toasts.len() == 3 {
            self.toasts.pop_front();
        }
        let duration = Duration::from_secs(if bad { 5 } else { 3 });
        self.toasts.push_back((Instant::now() + duration, bad, msg));
    }
    fn navigate(&mut self, page: Page) {
        self.page = page;
        self.form = None;
        self.search.clear();
        if page == Page::Environment {
            self.autostart = desktop::autostart().unwrap_or(false)
        }
    }
    fn edit(&mut self, p: Profile) {
        self.form = Some(Form::new(p, &self.profiles))
    }
    fn remove(&mut self, id: u64) {
        let mut next = self.profiles.clone();
        next.retain(|p| p.id != id);
        match model::data_dir().and_then(|dir| model::save(&dir, &next)) {
            Ok(()) => {
                self.profiles = next;
                self.failed.remove(&id);
                self.notify(false, lang::removed().into())
            }
            Err(e) => self.notify(true, lang::save_failed(e)),
        }
    }
    fn save(&mut self, start: bool) -> Result<()> {
        let mut p = self.form.as_ref().unwrap().read()?;
        ensure!(
            !self.pending.contains(&p.id) && !self.sessions.contains_key(&p.id),
            lang::disconnect_first()
        );
        let mut next = self.profiles.clone();
        for other in next.iter().filter(|q| q.id != p.id) {
            ensure!(p.name != other.name, lang::name_taken());
            if !p.share() && !other.share() {
                #[cfg(unix)]
                ensure!(
                    !std::path::Path::new(&p.drive).starts_with(&other.drive)
                        && !std::path::Path::new(&other.drive).starts_with(&p.drive),
                    lang::drive_assigned()
                );
                #[cfg(windows)]
                ensure!(p.drive != other.drive, lang::drive_assigned())
            }
            if p.share() && other.share() {
                ensure!(
                    p.port != other.port || p.host != other.host,
                    lang::address_assigned()
                )
            }
        }
        if let Some(old) = next.iter_mut().find(|q| q.id == p.id) {
            self.failed.remove(&p.id);
            // Don't replay cached writes on a different server or account.
            if old.address() != p.address()
                || old.user != p.user
                || old.domain != p.domain
                || old.key_path != p.key_path
                || old.openlist_managed != p.openlist_managed
            {
                p.id = getrandom::u64().unwrap()
            }
            *old = p.clone();
        } else {
            next.insert(0, p.clone());
        }
        model::save(&model::data_dir()?, &next)?;
        self.profiles = next;
        self.navigate(if self.page.accepts(&p) {
            self.page
        } else {
            Page::All
        });
        if start {
            self.toggle(p.id)
        } else {
            self.openlist_admin = None;
            self.notify(false, lang::saved_name(&p.name))
        }
        Ok(())
    }

    fn toggle(&mut self, id: u64) {
        if self.pending.contains(&id) {
            return;
        }
        let p = self.profile(id).clone();
        let existing = self.sessions.remove(&id);
        let stop = existing.is_some();
        let share = p.share();
        let verb = move || match (stop, share) {
            (true, true) => lang::stop_share(),
            (true, false) => lang::unmount(),
            (false, true) => lang::start_share(),
            (false, false) => lang::mount(),
        };
        self.pending.insert(id);
        self.failed.remove(&id);
        self.log(false, lang::pending(verb(), &p.name));
        self.spawn(
            move || match existing {
                Some(mut s) => match s.stop() {
                    Ok(()) => (None, Ok(())),
                    Err(e) => (Some(s), Err(e)),
                },
                None => match Session::start(&p) {
                    Ok(s) => (Some(s), Ok(())),
                    Err(e) => (None, Err(e)),
                },
            },
            move |this, (session, outcome)| {
                this.pending.remove(&id);
                if let Some(s) = session {
                    this.sessions.insert(id, s);
                }
                if !stop && this.profile(id).openlist_managed() {
                    this.openlist_admin = None;
                }
                let name = this.profile(id).name.clone();
                match outcome {
                    Ok(()) => {
                        this.notify(false, lang::success(name, verb()));
                        if !stop && !this.profile(id).share() {
                            this.open(&this.profile(id).mount_path());
                        }
                    }
                    Err(e) => {
                        this.closing = false;
                        this.stopping_all = false;
                        this.installing_update = false;
                        if !stop {
                            this.failed.insert(id);
                        }
                        this.notify(true, lang::failure(name, verb(), e))
                    }
                }
                this.advance_batch();
            },
        );
    }
}
impl App for Workspace {
    fn close_requested(&mut self, _: Window) -> bool {
        if self.tray.is_none() {
            self.request_exit()
        } else if self.close_to_tray() {
            return true;
        }
        if let Some(w) = &self.waker {
            w.wake()
        }
        false
    }
    fn update(&mut self, app: &mut AppControl<'_>) {
        if self.waker.is_none() {
            self.init(app.waker())
        }
        while let Ok(f) = self.rx.try_recv() {
            f(self)
        }
        while let Some(a) = self.actions.as_ref().and_then(|r| r.try_recv().ok()) {
            self.action(a)
        }
        if self.last_check.elapsed() > Duration::from_secs(2) {
            self.last_check = Instant::now();
            let issues: Vec<_> = self
                .sessions
                .iter()
                .filter_map(|(id, s)| s.take_error().map(|msg| (*id, msg)))
                .collect();
            for (id, msg) in issues {
                let msg = format!("{} · {msg}", self.profile(id).name);
                if self.logs.front().is_none_or(|(_, _, old)| *old != msg) {
                    self.notify(true, msg);
                }
            }
            let mut lost = vec![];
            self.sessions.retain(|id, s| match s.exited() {
                Ok(false) => true,
                result => {
                    lost.push((
                        *id,
                        result
                            .err()
                            .map(|e| e.to_string())
                            .unwrap_or(lang::ended().into()),
                    ));
                    false
                }
            });
            for (id, msg) in lost {
                self.failed.insert(id);
                self.notify(true, format!("{} · {msg}", self.profile(id).name))
            }
        }
        let snapshot = self.snapshot();
        if let Some(tray) = &mut self.tray
            && let Err(e) = tray.update(snapshot)
        {
            self.tray = None;
            self.show = true;
            self.notify(true, lang::tray_error(e))
        }
        if std::mem::take(&mut self.hide) {
            app.hide_window(Window::MAIN)
        }
        if std::mem::take(&mut self.show) {
            if let Some(options) = &self.wayland_window
                && !app.windows().contains(&Window::MAIN)
            {
                app.open_window(Window::MAIN, options.clone());
            } else {
                app.show_window(Window::MAIN);
                app.focus_window(Window::MAIN)
            }
        }
        if self.quit {
            app.quit()
        }
    }
    fn ui(&mut self, ui: &mut Ui<'_>) {
        #[cfg(target_os = "linux")]
        {
            use cpui::raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if matches!(
                ui.window_handle().map(|h| h.as_raw()),
                Ok(RawWindowHandle::Wayland(_))
            ) {
                self.remember_wayland_window(ui.window_size(), ui.window_maximized());
            }
        }
        self.render(ui);
        ui.set_toast_position(cpui::ToastPosition::TopCenter);
        for (deadline, bad, text) in self.toasts.drain(..) {
            if let Some(left) = deadline.checked_duration_since(Instant::now()) {
                let toast = ui.toast(text).duration(left);
                if bad {
                    toast.danger();
                } else {
                    toast.success();
                }
            }
        }
        if self.quit {
            ui.quit()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wayland_close_and_restore_keeps_workspace() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut ws = Workspace::new(
            vec![],
            dir.path().to_owned(),
            desktop::RestoreEvent::new(dir.path())?,
        )?;
        ws.navigate(Page::Mounts);
        ws.search = "NAS".into();
        ws.remember_wayland_window((1200., 780.), false);
        for maximized in [true, false] {
            if maximized {
                ws.remember_wayland_window((1920., 1080.), true);
            } else {
                ws.remember_wayland_window((1200., 780.), false);
            }
            ws.confirm = Some(Confirmation::Exit);
            assert!(ws.close_to_tray());
            assert!(!ws.hide && !ws.quit && ws.confirm.is_none());
            ws.action(Action::Show);
            assert!(std::mem::take(&mut ws.show));
            let options = ws.wayland_window.as_ref().unwrap();
            assert!(options.visible && options.focused);
            assert_eq!(options.maximized, maximized);
            assert_eq!(options.size, (1200., 780.));
            assert!(ws.page == Page::Mounts);
            assert_eq!(ws.search, "NAS");
        }
        // Without a tray the normal exit path must still run.
        assert!(!ws.close_requested(Window::MAIN));
        assert!(ws.quit);
        Ok(())
    }

    #[test]
    fn hide_supported_window_without_closing_it() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut ws = Workspace::new(
            vec![],
            dir.path().to_owned(),
            desktop::RestoreEvent::new(dir.path())?,
        )?;
        assert!(!ws.close_to_tray());
        assert!(ws.hide && !ws.quit);
        Ok(())
    }
}
