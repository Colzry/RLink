use crate::{
    engine::{self, Session},
    model::{self, Kind, Profile},
};
use anyhow::Result;
use std::{fs, net::TcpListener, path::Path, process::Command, thread, time::Duration};

fn local(kind: Kind) -> Profile {
    let mut p = Profile::new(kind, &[]);
    p.name = "测试连接".into();
    p.host = "127.0.0.1".into();
    p.port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    p.user = "demo".into();
    p.password = "temp:密!98765".into();
    p
}

#[test]
fn secure_store() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let p = local(Kind::Ftp);
    model::save(dir.path(), std::slice::from_ref(&p))?;
    let data = fs::read(dir.path().join("profiles.dat"))?;
    assert!(
        !data
            .windows(p.password.len())
            .any(|w| w == p.password.as_bytes())
    );
    assert!(model::load(dir.path())? == vec![p]);
    model::save(dir.path(), &[])?;
    assert!(model::load(dir.path())?.is_empty());
    Ok(())
}

#[test]
fn dav_port_and_legacy_addresses() -> Result<()> {
    let mut p = local(Kind::Dav);
    p.host = "https://[::1]:8443/path%20a/".into();
    p.port = 0;
    assert_eq!(
        p.dav_fields()?,
        ("https://[::1]/path%20a/".into(), "8443".into())
    );
    p.port = 7443;
    assert_eq!(p.address(), "https://[::1]:7443/path%20a/");
    p.port = 443;
    assert_eq!(p.address(), "https://[::1]/path%20a/");
    p.port = 0;
    p.host = "http://example.org/dav".into();
    assert_eq!(p.dav_url()?.port_or_known_default(), Some(80));
    p.host = "https://example.org:0/".into();
    assert!(p.validate().is_err());
    Ok(())
}

#[test]
fn validation() {
    let mut p = local(Kind::Dav);
    for bad in [
        "",
        "file:///C:/",
        "http://u:p@host/",
        "http://host/#pw",
        "https://host/?token=1",
    ] {
        p.host = bad.into();
        assert!(p.validate().is_err());
    }
    p.host = "https://example.org/我的目录".into();
    assert!(p.validate().is_ok());
    let mut p = local(Kind::Smb);
    assert!(p.validate().is_err());
    p.path = "Public/demo".into();
    assert!(p.validate().is_ok());
    p.path = "Public/../private".into();
    assert!(p.validate().is_err());
    let mut p = local(Kind::Share);
    p.path = r"C:\Users".into();
    assert!(p.validate().is_ok());
    p.password.clear();
    assert!(p.validate().is_err());
}

fn roundtrip(p: &Profile, folder: &Path) -> Result<()> {
    fs::write(folder.join("source.txt"), b"source")?;
    let cache = tempfile::tempdir()?;
    let mut mount = Session::start_in(p, cache.path().into())?;
    let drive = format!(r"{}\", p.drive);
    println!("{} mounted at {drive}", p.kind.label());
    let root = Path::new(&drive);
    assert_eq!(fs::read(root.join("source.txt"))?, b"source");
    assert!(Session::start(p).is_err(), "refuse an occupied drive");
    if p.kind == Kind::Dav {
        let nested = root.join("中文 测试");
        fs::create_dir(&nested)?;
        fs::rename(root.join("source.txt"), nested.join("资料.txt"))?;
        assert_eq!(fs::read(nested.join("资料.txt"))?, b"source");
        fs::remove_file(nested.join("资料.txt"))?;
        fs::remove_dir(nested)?;
        assert!(!folder.join("source.txt").exists());
    }
    fs::write(root.join("rlink-test.txt"), b"written by RLink")?;
    mount.stop()?;
    assert_eq!(
        fs::read(folder.join("rlink-test.txt"))?,
        b"written by RLink"
    );
    assert!(!model::drive_used(&p.drive));
    println!("{} round trip and unmount OK", p.kind.label());
    Ok(())
}

#[test]
#[ignore = "Requires bundled rclone, WinFsp and a free drive letter. Run serially."]
fn webdav() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut s = local(Kind::Share);
    s.path = dir.path().to_string_lossy().into_owned();
    s.readonly = false;
    fs::write(dir.path().join("source.txt"), b"source")?;
    let mut server = Session::start(&s)?;
    let mut p = local(Kind::Dav);
    p.host = "http://127.0.0.1/".into();
    p.port = s.port;
    let mut wrong = p.clone();
    wrong.password.push('x');
    assert!(engine::test(&wrong).is_err());
    assert!(engine::test(&s).is_err());
    roundtrip(&p, dir.path())?;
    server.stop()?;
    s.readonly = true;
    fs::write(dir.path().join("source.txt"), b"source")?;
    let mut server = Session::start(&s)?;
    let (mut c, root) = engine::remote(&p)?;
    assert!(
        !c.args([
            "copyto",
            dir.path().join("source.txt").to_str().unwrap(),
            &format!("{root}blocked.txt")
        ])
        .output()?
        .status
        .success()
    );
    assert!(!dir.path().join("blocked.txt").exists());
    p.readonly = true;
    let cache = tempfile::tempdir()?;
    let mut mount = Session::start_in(&p, cache.path().into())?;
    assert!(fs::write(format!(r"{}\blocked.txt", p.drive), b"denied").is_err());
    mount.stop()?;
    server.stop()?;
    Ok(())
}

struct Fixture(std::process::Child);
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
#[ignore = "Requires rclone and WinFsp. Run serially."]
fn ftp() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut p = local(Kind::Ftp);
    p.password = "ftp-test-password".into();
    let _ftp = Fixture(
        engine::command()?
            .args([
                "serve",
                "ftp",
                dir.path().to_str().unwrap(),
                "--addr",
                &format!("127.0.0.1:{}", p.port),
                "--passive-port",
                "32000-32020",
            ])
            .env("RCLONE_USER", &p.user)
            .env("RCLONE_PASS", &p.password)
            .spawn()?,
    );
    thread::sleep(Duration::from_secs(1));
    roundtrip(&p, dir.path())
}

#[test]
#[ignore = "Requires target/go-smb2.exe and WinFsp. Run serially."]
fn smb() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut p = local(Kind::Smb);
    p.path = "public".into();
    p.inplace = true;
    p.user = "a".into();
    p.password = "a".into();
    let _smb = Fixture(
        Command::new("target/go-smb2.exe")
            .args([
                "--advertise=false",
                "--xattr=false",
                "-s",
                "public",
                "-l",
                &format!("127.0.0.1:{}", p.port),
                "-m",
                dir.path().to_str().unwrap(),
            ])
            .spawn()?,
    );
    thread::sleep(Duration::from_secs(1));
    roundtrip(&p, dir.path())
}
