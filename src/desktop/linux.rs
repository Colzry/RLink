//! Native StatusNotifierItem on the session bus, independent of GTK.
use super::*;
use ksni::{blocking::TrayMethods, menu::*};

struct Indicator {
    view: Option<Snapshot>,
    tx: async_channel::Sender<Action>,
    wake: cpui::Waker,
    pixels: Vec<u8>,
}
impl Indicator {
    fn send(&self, a: Action) {
        let _ = self.tx.try_send(a);
        self.wake.wake();
    }
    fn item(label: &str, action: Action, enabled: bool) -> ksni::MenuItem<Self> {
        StandardItem {
            label: label.into(),
            enabled,
            activate: Box::new(move |this: &mut Self| this.send(action)),
            ..Default::default()
        }
        .into()
    }
}

impl ksni::Tray for Indicator {
    fn id(&self) -> String {
        "rlink".into()
    }
    fn title(&self) -> String {
        "RLink".into()
    }
    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        vec![ksni::Icon {
            width: 32,
            height: 32,
            data: self.pixels.clone(),
        }]
    }
    fn activate(&mut self, _: i32, _: i32) {
        self.send(Action::Show)
    }
    fn watcher_offline(&self, _: ksni::OfflineReason) -> bool {
        self.send(Action::Show);
        false
    }
    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        let mut items = vec![
            Self::item(lang::show(), Action::Show, true),
            MenuItem::Separator,
        ];
        let Some(s) = &self.view else { return items };
        let available = !s.locked;
        if s.entries.is_empty() {
            items.push(Self::item(lang::no_connections(), Action::Show, false))
        }
        for e in &s.entries {
            let id = e.id;
            let mut submenu = Vec::new();
            let status = if e.busy {
                lang::busy()
            } else if e.failed {
                lang::failed()
            } else if !e.active {
                lang::offline()
            } else if e.share {
                lang::sharing()
            } else {
                lang::mounted()
            };
            if e.active {
                submenu.push(Self::item(
                    if e.share {
                        lang::stop_share()
                    } else {
                        lang::unmount()
                    },
                    Action::Stop(id),
                    true,
                ));
                submenu.push(Self::item(lang::open_folder(), Action::Open(id), true));
                if e.share {
                    submenu.push(Self::item(lang::copy_share(), Action::Copy(id), true));
                }
            } else {
                submenu.push(Self::item(
                    if e.share {
                        lang::start_share()
                    } else {
                        lang::mount()
                    },
                    Action::Start(id),
                    true,
                ));
                submenu.push(Self::item(lang::edit_connection(), Action::Edit(id), true));
            }
            items.push(
                SubMenu {
                    label: format!("{} · {} · {status}", e.name, e.target),
                    enabled: available && !e.busy,
                    submenu,
                    ..Default::default()
                }
                .into(),
            );
        }
        items.push(Self::item(
            lang::disconnect_all(),
            Action::StopAll,
            available && s.entries.iter().any(|e| e.active) && !s.entries.iter().any(|e| e.busy),
        ));
        items.push(MenuItem::Separator);
        items.push(
            CheckmarkItem {
                label: lang::startup().into(),
                enabled: available,
                checked: s.startup,
                activate: Box::new(|this: &mut Self| this.send(Action::Startup)),
                ..Default::default()
            }
            .into(),
        );
        if let Some(v) = &s.update {
            items.push(Self::item(
                &lang::update_available(v),
                Action::Settings,
                available,
            ))
        }
        items.push(Self::item(lang::settings(), Action::Settings, available));
        items.push(Self::item(lang::quit(), Action::Quit, available));
        items
    }
}
pub struct Tray {
    handle: ksni::blocking::Handle<Indicator>,
    last: Option<Snapshot>,
}
impl Tray {
    pub fn new(wake: cpui::Waker) -> Result<(Self, async_channel::Receiver<Action>)> {
        let (tx, rx) = async_channel::unbounded();
        let mut pixels = tray_pixels()?;
        for pixel in pixels.as_chunks_mut::<4>().0 {
            pixel.rotate_right(1)
        }
        let handle = Indicator {
            tx,
            wake,
            pixels,
            view: None,
        }
        .spawn()?;
        Ok((Self { handle, last: None }, rx))
    }
    pub fn update(&mut self, snapshot: Snapshot) -> Result<()> {
        anyhow::ensure!(!self.handle.is_closed(), lang::tray_missing());
        if self.last.as_ref() != Some(&snapshot) {
            self.handle
                .update(|tray| tray.view = Some(snapshot.clone()))
                .ok_or_else(|| anyhow::anyhow!(lang::tray_missing()))?;
            self.last = Some(snapshot);
        }
        Ok(())
    }
    pub fn invalidate(&mut self) {
        self.last = None;
    }
}
