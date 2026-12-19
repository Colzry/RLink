#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use rlink::model;
mod desktop;
mod ui;

use anyhow::{Context as _, Result};
use gpui_kit::{
    component::{Theme, ThemeMode},
    *,
};

fn run() -> Result<()> {
    let dir = model::data_dir()?;
    let background = std::env::args_os().any(|a| a == "--tray");
    let lock = std::fs::File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join("instance.lock"))?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(std::fs::TryLockError::WouldBlock) if background || desktop::reveal_existing() => {
            return Ok(());
        }
        Err(e) => return Err(e).context("无法获取实例锁，请检查 RLink 是否已启动"),
    }
    let profiles = model::load(&dir).context("无法读取加密配置，原文件已保留")?;
    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            gpui_kit::component::set_locale("zh-CN");
            Theme::change(ThemeMode::Light, None, cx);
            Theme::update(cx, |t| {
                t.font_family = "Microsoft YaHei UI".into();
                t.font_size = px(14.);
                t.colors.primary = rgb(0x315fef).into();
                t.colors.ring = rgb(0x809ffa).into();
                t.colors.input = rgb(0xd9e0eb).into();
            });
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit()
                }
            })
            .detach();
            let bounds = Bounds::centered(None, size(px(1080.), px(720.)), cx);
            gpui_kit::open_window(
                WindowOptions {
                    show: !background,
                    focus: !background,
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(size(px(900.), px(600.))),
                    titlebar: Some(TitlebarOptions {
                        title: Some("RLink".into()),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                cx,
                move |window, cx| cx.new(|cx| ui::Workspace::new(profiles, background, window, cx)),
            )
            .detach_and_log_err(cx);
            if !background {
                cx.activate(true);
            }
        });
    drop(lock);
    Ok(())
}

fn main() {
    if let Err(e) = run() {
        rfd::MessageDialog::new()
            .set_title("RLink")
            .set_level(rfd::MessageLevel::Error)
            .set_description(format!("{e:#}"))
            .show();
    }
}
