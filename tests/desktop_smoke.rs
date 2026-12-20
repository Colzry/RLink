#![cfg(windows)]
use rlink::model::{self, Kind, Profile};
use std::{net::TcpListener, process::Command, thread, time::Duration};
#[test]
#[ignore = "Interactive. Set RLINK_TEST_APP to the packaged EXE and follow the instructions with --nocapture."]
fn tray_share() -> anyhow::Result<()> {
    let exe = std::env::var("RLINK_TEST_APP")?;
    let temp = tempfile::tempdir()?;
    let dir = temp.path().join("RLink");
    std::fs::create_dir(&dir)?;
    let folder = tempfile::tempdir()?;
    let mut p = Profile::new(Kind::Share, &[]);
    p.path = folder.path().to_string_lossy().into_owned();
    p.name = "测试文件夹".into();
    p.auto = true;
    p.port = TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
    p.user = "test".into();
    p.password = format!("{:x}", getrandom::u64().unwrap());
    let url = p.address();
    let mut dav = Profile::new(Kind::Dav, &[]);
    dav.name = "自动挂载测试".into();
    dav.host = url.clone();
    dav.auto = true;
    dav.readonly = true;
    dav.user = p.user.clone();
    dav.password = p.password.clone();
    let drive = dav.drive.clone();
    std::fs::write(folder.path().join("RLink 自动打开测试.txt"), b"auto open")?;
    model::save(&dir, &[p, dav])?;
    let launch = || {
        let mut c = Command::new(&exe);
        c.env("LOCALAPPDATA", temp.path());
        c
    };
    let mut app = launch().arg("--tray").spawn()?;
    for _ in 0..40 {
        if matches!(ureq::head(&url).call(), Err(ureq::Error::StatusCode(401))) {
            break;
        }
        thread::sleep(Duration::from_millis(200))
    }
    assert!(app.try_wait()?.is_none());
    assert!(matches!(
        ureq::head(&url).call(),
        Err(ureq::Error::StatusCode(401))
    ));
    for _ in 0..60 {
        if model::drive_used(&drive) {
            break;
        }
        thread::sleep(Duration::from_millis(200))
    }
    let mounted = std::path::PathBuf::from(format!(r"{drive}\RLink 自动打开测试.txt"));
    assert_eq!(std::fs::read(mounted)?, b"auto open");
    println!("Verify Explorer opened {drive}");
    assert!(!dir.join("runtime").exists());
    assert!(launch().status()?.success());
    println!("Close with X, create target/restore-test, then use Settings > Exit.");
    let mut restored = false;
    let start = std::time::Instant::now();
    loop {
        if start.elapsed() > Duration::from_secs(180) {
            app.kill()?;
            app.wait()?;
            anyhow::bail!("interactive test timed out");
        }
        if let Some(code) = app.try_wait()? {
            assert!(code.success());
            break;
        }
        if std::fs::remove_file("target/restore-test").is_ok() {
            assert!(matches!(
                ureq::head(&url).call(),
                Err(ureq::Error::StatusCode(401))
            ));
            assert!(launch().status()?.success());
            restored = true;
        }
        thread::sleep(Duration::from_millis(400));
    }
    assert!(restored);
    assert!(!model::drive_used(&drive));
    assert!(TcpListener::bind(url.trim_start_matches("http://").trim_end_matches('/')).is_ok());
    Ok(())
}

/// Launch the documentation workspace with a disposable loopback server.
/// Only the loopback profile connects automatically. Quit via Settings.
#[test]
#[ignore = "Interactive README preview. Set RLINK_TEST_APP to the application to capture."]
fn documentation_preview() -> anyhow::Result<()> {
    use rlink::engine::Session;
    let temp = tempfile::tempdir()?;
    let dir = temp.path().join("RLink");
    std::fs::create_dir(&dir)?;
    let folder = tempfile::tempdir()?;
    let mut local = Profile::new(Kind::Share, &[]);
    local.name = "Demo".into();
    local.path = folder.path().display().to_string();
    local.port = TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
    local.user = "demo".into();
    local.password = format!("{:016x}", getrandom::u64().unwrap());
    let mut service = Session::start(&local)?;
    let mut dav = Profile::new(Kind::Dav, &[]);
    dav.host = local.address();
    dav.name = "Studio Library".into();
    dav.user = local.user;
    dav.password = local.password;
    dav.readonly = true;
    dav.auto = true;
    let mut profiles = vec![dav];
    let mut nas = Profile::new(Kind::Smb, &profiles);
    nas.host = "nas.example.org".into();
    nas.path = "Photos".into();
    nas.name = "Photo Archive".into();
    nas.user = "demo".into();
    profiles.push(nas);
    let mut exports = Profile::new(Kind::Share, &profiles);
    exports.name = "Project Exports".into();
    exports.path = r"D:\Studio\Exports".into();
    exports.user = "demo".into();
    exports.password = format!("{:016x}", getrandom::u64().unwrap());
    profiles.push(exports);
    model::save(&dir, &profiles)?;
    let status = Command::new(std::env::var("RLINK_TEST_APP")?)
        .env("LOCALAPPDATA", temp.path())
        .status()?;
    service.stop()?;
    assert!(status.success());
    Ok(())
}

/// Exercise the preference in a disposable Windows data directory, independent
/// of the user's real profiles, current language and running RLink instance.
#[test]
#[ignore = "Interactive. Set RLINK_TEST_APP. Toggle startup update checks and quit twice."]
fn update_preferences() -> anyhow::Result<()> {
    let exe = std::env::var("RLINK_TEST_APP")?;
    let temp = tempfile::tempdir()?;
    let marker = temp.path().join("RLink").join("disable-update-checks");
    for disable in [true, false] {
        println!(
            "In Settings, set automatic update checks to {}, then quit RLink.",
            !disable
        );
        let status = Command::new(&exe)
            .env("LOCALAPPDATA", temp.path())
            .status()?;
        assert!(status.success());
        assert_eq!(marker.try_exists()?, disable);
    }
    Ok(())
}
