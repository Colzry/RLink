#![cfg(unix)]

use anyhow::Result;
use rlink::{
    engine::Session,
    model::{Kind, Profile},
};
use std::{
    fs,
    io::{Read, Seek, SeekFrom, Write},
    net::TcpListener,
    path::Path,
};

fn local(root: &Path) -> Result<(Profile, Session)> {
    let mut share = Profile::new(Kind::Share, &[]);
    share.name = "Local".into();
    share.path = root.to_str().unwrap().into();
    share.user = "test".into();
    share.password = "x".into();
    share.readonly = false;
    share.port = TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
    let server = Session::start(&share)?;
    let mut client = Profile::new(Kind::Dav, &[]);
    client.name = "Loopback".into();
    client.host = share.address();
    client.user = share.user;
    client.password = share.password;
    Ok((client, server))
}

#[test]
fn local_webdav_access_and_symlinks() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (p, mut server) = local(dir.path())?;
    fs::write(dir.path().join("data"), b"abcdefghij")?;
    std::os::unix::fs::symlink("data", dir.path().join("link"))?;
    let client: ureq::Agent = ureq::Agent::config_builder().proxy(None).build().into();
    let read = |name: &str| {
        client
            .get(format!("{}{name}", p.address()))
            .header("Range", "bytes=4-6")
            .header("Authorization", "Basic dGVzdDp4")
            .call()
    };
    assert_eq!(read("data")?.body_mut().read_to_string()?, "efg");
    assert!(matches!(read("link"), Err(ureq::Error::StatusCode(403))));
    assert!(matches!(
        client.get(p.address()).call(),
        Err(ureq::Error::StatusCode(401))
    ));
    server.stop()
}

#[test]
#[ignore = "Requires FUSE and permission to mount"]
fn mount_loopback() -> Result<()> {
    let root = tempfile::tempdir()?;
    let source = root.path().join("source");
    let target = root.path().join("挂载 test");
    fs::create_dir(&source)?;
    let (mut p, mut server) = local(&source)?;
    p.drive = target.to_str().unwrap().into();
    let bytes: Vec<u8> = (0..8 * 1024 * 1024).map(|i| (i % 251) as u8).collect();
    fs::write(source.join("movie"), &bytes)?;
    let mut mount = Session::start(&p)?;
    {
        let mut file = fs::File::open(target.join("movie"))?;
        for pos in [7_000_000, 0, 2_096_111, 4_200_000, 1000] {
            file.seek(SeekFrom::Start(pos))?;
            let mut buf = [0; 8192];
            file.read_exact(&mut buf)?;
            assert_eq!(buf, bytes[pos as usize..pos as usize + 8192]);
        }
        assert!(mount.stop().is_err());
    }
    let folder = target.join("测试");
    fs::create_dir(&folder)?;
    let path = folder.join("item");
    fs::write(&path, "first")?;
    assert_eq!(fs::read(source.join("测试/item"))?, b"first");
    let mut file = fs::OpenOptions::new().write(true).open(&path)?;
    file.seek(SeekFrom::Start(1))?;
    file.write_all(b"AA")?;
    file.sync_all()?;
    drop(file);
    assert_eq!(fs::read(source.join("测试/item"))?, b"fAAst");
    fs::rename(&path, folder.join("next"))?;
    fs::remove_file(folder.join("next"))?;
    fs::remove_dir(&folder)?;
    assert!(!source.join("测试").exists());
    mount.stop()?;
    p.readonly = true;
    let mut mount = Session::start(&p)?;
    assert!(fs::write(target.join("nosave"), "oops").is_err());
    mount.stop()?;
    server.stop()
}
#[test]
#[ignore = "Requires FUSE and permission to mount"]
fn retry_failed_upload_before_unmount() -> Result<()> {
    let root = tempfile::tempdir()?;
    let source = root.path().join("source");
    let offline = root.path().join("offline");
    let target = root.path().join("existing");
    fs::create_dir(&source)?;
    fs::create_dir(&target)?;
    let (mut p, mut server) = local(&source)?;
    p.drive = target.to_str().unwrap().into();
    let mut mount = Session::start(&p)?;
    let mut file = fs::File::create(target.join("draft"))?;
    file.write_all(b"unsaved changes")?;
    fs::rename(&source, &offline)?;
    assert!(file.sync_all().is_err());
    assert!(mount.take_error().is_some());
    drop(file);
    assert!(mount.stop().is_err());
    fs::rename(&offline, &source)?;
    mount.stop()?;
    assert_eq!(fs::read(source.join("draft"))?, b"unsaved changes");
    assert!(target.is_dir());
    server.stop()
}

#[test]
#[ignore = "Build the loopback servers with scripts/test-mounts.sh first"]
fn ftp_and_smb_mounts() -> Result<()> {
    use std::process::{Child, Command};
    use std::time::Duration;
    struct Server(Child);
    impl Drop for Server {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    for kind in [Kind::Smb, Kind::Ftp] {
        let dir = tempfile::tempdir()?;
        let source = dir.path().join("source");
        fs::create_dir(&source)?;
        let mut profile = Profile::new(kind, &[]);
        profile.drive = dir.path().join("mounted").to_string_lossy().into_owned();
        profile.name = kind.label().into();
        profile.user = "demo".into();
        profile.password = "rlink-test-only".into();
        profile.host = "127.0.0.1".into();
        profile.port = TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
        let mut command = if kind == Kind::Smb {
            profile.path = "public".into();
            profile.domain = "WORKGROUP".into();
            Command::new("target/go-smb2")
        } else {
            let mut cmd = Command::new("node");
            cmd.arg("scripts/ftp-test.cjs");
            cmd
        };
        let mut server = Server(
            command
                .arg(&source)
                .arg(profile.port.to_string())
                .env("TEST_USER", &profile.user)
                .env("TEST_PASS", &profile.password)
                .spawn()?,
        );
        let data: Vec<u8> = (0..1024 * 1024).map(|i| (i % 251) as u8).collect();
        fs::write(source.join("video.mp4"), &data)?;
        for _ in 0..100 {
            if std::net::TcpStream::connect(("127.0.0.1", profile.port)).is_ok() {
                break;
            }
            anyhow::ensure!(server.0.try_wait()?.is_none(), "Fixture stopped");
            std::thread::sleep(Duration::from_millis(100));
        }
        eprintln!("Mounting {}", kind.label());
        let mut mount = Session::start(&profile)?;
        let target = Path::new(&profile.drive);
        let mut video = fs::File::open(target.join("video.mp4"))?;
        for offset in [847393, 9, 58333] {
            video.seek(SeekFrom::Start(offset))?;
            let mut buf = [0; 8192];
            video.read_exact(&mut buf)?;
            assert_eq!(
                &buf[..],
                &data[offset as usize..offset as usize + buf.len()]
            );
        }
        drop(video);
        fs::write(target.join("new.txt"), b"RLink")?;
        assert_eq!(fs::read(source.join("new.txt"))?, b"RLink");
        fs::rename(target.join("new.txt"), target.join("renamed.txt"))?;
        fs::remove_file(target.join("renamed.txt"))?;
        mount.stop()?;
    }
    Ok(())
}
