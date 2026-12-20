//! Render the same views and theme as the application, without mounting drives
//! or opening a network connection. Only example data is used in the images.
use super::*;
use lang::Language;
use std::{fs, path::Path};

fn capture(app: &mut Workspace, path: &Path) -> Result<()> {
    let mut target = cpui::Offscreen::new(1080., 720., 2.)?;
    let mut context = cpui::Context::new(crate::theme());
    for _ in 0..3 {
        context.frame(&mut target, app);
    }
    let frame = target.snapshot();
    assert_eq!((frame.width, frame.height), (2160, 1440));
    let rgb: Vec<u8> = frame
        .pixels
        .iter()
        .flat_map(|argb| {
            let [_, r, g, b] = argb.to_be_bytes();
            [r, g, b]
        })
        .collect();
    let mut encoder = png::Encoder::new(fs::File::create(path)?, frame.width, frame.height);
    encoder.set_color(png::ColorType::Rgb);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(&rgb)?;
    writer.finish()?;
    Ok(())
}

#[test]
#[ignore = "Render README screenshots on a Windows desktop. Set RLINK_DOC_IMAGES to the output directory."]
fn render_readme() -> Result<()> {
    let Some(out) = std::env::var_os("RLINK_DOC_IMAGES").map(PathBuf::from) else {
        return Ok(());
    };
    fs::create_dir_all(&out)?;
    fs::write(
        out.join("logo.png"),
        include_bytes!(concat!(env!("OUT_DIR"), "/icon.png")),
    )?;
    let dir = tempfile::tempdir()?;
    let mut dav = Profile::new(Kind::Dav, &[]);
    dav.name = "Studio Library".into();
    dav.host = "https://cloud.example.org/dav/".into();
    dav.drive = "Z:".into();
    dav.readonly = true;
    let mut nas = Profile::new(Kind::Smb, &[]);
    nas.name = "Photo Archive".into();
    nas.host = "nas.example.org".into();
    nas.path = "Public/Photos".into();
    nas.drive = "Y:".into();
    let mut share = Profile::new(Kind::Share, &[]);
    share.name = "Project Exports".into();
    share.user = "studio".into();
    share.path = r"D:\Studio\Exports".into();
    share.password = "example-only".into();
    let mut app = Workspace::new(
        vec![dav, nas, share.clone()],
        dir.path().to_owned(),
        desktop::RestoreEvent::new(dir.path())?,
    )?;
    app.tray = Some(Tray::new(cpui::Waker::new(|| {}))?.0);
    app.updates.status = updates::Status::Finished(Ok(None));
    let original = Language::current();
    for (language, suffix) in [(Language::English, "en"), (Language::Chinese, "zh")] {
        language.select(dir.path())?;
        app.navigate(Page::All);
        capture(&mut app, &out.join(format!("connections-{suffix}.png")))?;
        app.edit(share.clone());
        capture(&mut app, &out.join(format!("share-{suffix}.png")))?;
        app.navigate(Page::Environment);
        app.autostart = false;
        capture(&mut app, &out.join(format!("settings-{suffix}.png")))?;
    }
    original.select(dir.path())?;
    Ok(())
}

#[test]
fn toast_expires_without_moving_the_page() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut app = Workspace::new(
        vec![],
        dir.path().to_owned(),
        desktop::RestoreEvent::new(dir.path())?,
    )?;
    let mut target = cpui::Offscreen::new(900., 600., 1.)?;
    let mut ctx = cpui::Context::new(crate::theme());
    let mut time = Instant::now();
    let mut advance = |app: &mut Workspace, target: &mut cpui::Offscreen, frames: usize| {
        for _ in 0..frames {
            time += Duration::from_millis(16);
            ctx.input.time = Some(time);
            ctx.frame(target, app);
        }
    };
    advance(&mut app, &mut target, 5);
    let before = target.snapshot().pixels.clone();
    for bad in [false, true] {
        app.notify(
            bad,
            if bad {
                lang::share_password()
            } else {
                lang::copied()
            }
            .into(),
        );
        advance(&mut app, &mut target, 30);
        let during = &target.snapshot().pixels;
        assert!(during[..900 * 120] != before[..900 * 120]);
        assert!(during[900 * 120..] == before[900 * 120..]);
        advance(&mut app, &mut target, 190);
        if bad {
            assert!(target.snapshot().pixels != before);
            advance(&mut app, &mut target, 130);
        }
        assert!(target.snapshot().pixels == before);
    }
    assert_eq!(app.logs.len(), 2);
    Ok(())
}
