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
    p.password = "x".into();
    assert!(p.validate().is_ok());
    let mut p = local(Kind::Smb);
    assert!(p.validate().is_ok());
    p.path = "Public/demo".into();
    assert!(p.validate().is_ok());
    p.path = "Public/../private".into();
    assert!(p.validate().is_err());
    let mut p = local(Kind::Sftp);
    assert_eq!(p.address(), format!("sftp://127.0.0.1:{}/", p.port));
    p.path = "/srv/media".into();
    assert!(p.validate().is_ok());
    p.path = "/srv/../etc".into();
    assert!(p.validate().is_err());
    p.path = "media".into();
    p.key_path = "relative/key".into();
    assert!(p.validate().is_err());
    p.key_path = r"C:\Users\demo\.ssh\id_ed25519".into();
    assert!(p.validate().is_ok());
    // Legacy profile JSON without key_path still deserializes cleanly.
    let mut legacy = serde_json::to_value(&p).unwrap();
    legacy.as_object_mut().unwrap().remove("key_path");
    legacy.as_object_mut().unwrap().remove("openlist_managed");
    legacy.as_object_mut().unwrap().remove("openlist_bin");
    let decoded: Profile = serde_json::from_value(legacy).unwrap();
    assert!(decoded.key_path.is_empty());
    assert!(!decoded.openlist_managed);
    assert!(decoded.openlist_bin.is_empty());
    let mut ol = Profile::new(Kind::OpenList, &[]);
    ol.name = "Cloud Drives".into();
    ol.drive = "X:".into();
    assert!(ol.openlist_managed());
    assert_eq!(ol.port, 5244);
    assert_eq!(ol.user, "admin");
    assert_eq!(ol.password.len(), 20);
    assert_eq!(ol.address(), "http://127.0.0.1:5244/dav/");
    assert_eq!(ol.admin_url().unwrap(), "http://127.0.0.1:5244/");
    ol.path = "/阿里云盘/video".into();
    assert!(ol.validate().is_ok());
    assert_eq!(
        ol.dav_url().unwrap().as_str(),
        "http://127.0.0.1:5244/dav/%E9%98%BF%E9%87%8C%E4%BA%91%E7%9B%98/video/"
    );
    let ol2 = Profile::new(Kind::OpenList, std::slice::from_ref(&ol));
    assert_eq!(ol2.port, ol.port);
    assert_eq!(ol2.password, ol.password);
    ol.openlist_bin = "relative/openlist.exe".into();
    assert!(ol.validate().is_err());
    ol.openlist_bin.clear();
    ol.openlist_managed = false;
    ol.host = "https://pan.example.com".into();
    ol.port = 0;
    ol.path = "quark".into();
    assert!(ol.validate().is_ok());
    assert_eq!(ol.address(), "https://pan.example.com/dav/quark/");
    assert_eq!(ol.admin_url().unwrap(), "https://pan.example.com/");
    ol.host = "https://pan.example.com/openlist/dav/".into();
    ol.path.clear();
    assert_eq!(ol.address(), "https://pan.example.com/openlist/dav/");
    assert_eq!(ol.admin_url().unwrap(), "https://pan.example.com/openlist/");
    let mut nfs = local(Kind::Nfs);
    nfs.path = "/volume1/movies".into();
    nfs.user.clear();
    assert!(nfs.validate().is_ok());
    assert_eq!(nfs.address(), format!("nfs://127.0.0.1:{}/volume1/movies", nfs.port));
    nfs.user = "501:20".into();
    assert!(nfs.validate().is_ok());
    nfs.user = "bad".into();
    assert!(nfs.validate().is_err());
    nfs.user.clear();
    nfs.path = "/a/../b".into();
    assert!(nfs.validate().is_err());
    let mut dlna = local(Kind::Dlna);
    dlna.host = "http://192.168.1.10:8200/rootDesc.xml".into();
    dlna.port = 0;
    assert!(dlna.readonly);
    assert!(dlna.validate().is_ok());
    dlna.readonly = false;
    assert!(dlna.validate().is_err());
    let mut p = local(Kind::Share);
    p.path = r"C:\Users".into();
    p.password = "短".into();
    assert!(p.validate().is_ok());
    p.password.clear();
    assert!(p.validate().is_err());
}

// Run from a separate process because a sync provider's own file operations
// may not generate the same Cloud Files notifications as Explorer.
#[test]
fn dav_external_reader() -> Result<()> {
    let Some(root) = std::env::var_os("RLINK_FIXTURE_ROOT") else {
        return Ok(());
    };
    let root = Path::new(&root);
    let from = root.join("未缓存/rlink-fixture-source.bin");
    let to = root.join("未缓存/rlink-fixture-target.bin");
    assert!(!to.try_exists()?);
    fs::rename(&from, &to)?;
    assert_eq!(fs::read(&to)?, b"external");
    Ok(())
}

fn allocated_bytes(path: &Path) -> Result<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetCompressedFileSizeW;
    let path: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut high = 0;
    let low = unsafe { GetCompressedFileSizeW(path.as_ptr(), &mut high) };
    if low == u32::MAX {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(((high as u64) << 32) | low as u64)
}

fn roundtrip(p: &Profile, folder: &Path) -> Result<()> {
    fs::write(folder.join("source.txt"), b"source")?;
    let mut video = vec![0u8; 32 * 1024 * 1024];
    getrandom::fill(&mut video).unwrap();
    fs::write(folder.join("probe.mp4"), &video)?;
    let cache = tempfile::tempdir()?;
    let hosts = tempfile::tempdir()?;
    let mut mount = Session::start_with_hosts(
        p,
        cache.path().into(),
        Some(hosts.path().join("known_hosts.json")),
    )?;
    let drive = format!(r"{}\", p.drive);
    println!("{} mounted at {drive}", p.kind.label());
    let root = Path::new(&drive);
    {
        use std::io::{Read, Seek, SeekFrom};
        let path = root.join("probe.mp4");
        let mut f = fs::File::open(&path)?;
        let mut block = vec![0; 65536];
        for at in [0, video.len() - block.len(), 11_000_003, 0, 131072, 262144] {
            f.seek(SeekFrom::Start(at as u64))?;
            f.read_exact(&mut block)?;
            assert!(
                block == video[at..at + block.len()],
                "{} offset {at}",
                p.kind.label()
            );
        }
        let used = allocated_bytes(&path)?;
        println!(
            "{} probe allocated {used} of {} bytes",
            p.kind.label(),
            video.len()
        );
        assert!(used > 0 && used < video.len() as u64 / 4);
    }
    assert_eq!(fs::read(root.join("source.txt"))?, b"source");
    assert!(Session::start(p).is_err(), "refuse an occupied drive");
    if p.kind == Kind::Dav {
        let status = Command::new(std::env::current_exe()?)
            .args(["--exact", "tests::dav_external_reader", "--nocapture"])
            .env("RLINK_FIXTURE_ROOT", root)
            .status()?;
        assert!(status.success(), "{:?}", mount.take_error());
        let editing = fs::OpenOptions::new()
            .write(true)
            .open(root.join("source.txt"))?;
        assert!(mount.stop().is_err());
        drop(editing);
        let pending = fs::File::create(root.join("pending.txt"))?;
        assert!(mount.stop().is_err());
        assert!(model::drive_used(&p.drive));
        drop(pending);
        fs::write(root.join("pending.txt"), b"saved")?;
        let nested = root.join("中文 测试");
        fs::create_dir(&nested)?;
        fs::rename(root.join("source.txt"), nested.join("资料.txt"))?;
        assert_eq!(fs::read(nested.join("资料.txt"))?, b"source");
        fs::remove_file(nested.join("资料.txt"))?;
        fs::remove_dir(nested)?;
    }
    fs::write(root.join("rlink-test.txt"), b"written by RLink")?;
    if p.kind == Kind::Dav {
        for _ in 0..50 {
            if folder.join("rlink-test.txt").exists() {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        assert_eq!(fs::read(folder.join("pending.txt"))?, b"saved");
        assert_eq!(
            fs::read(folder.join("rlink-test.txt"))?,
            b"written by RLink"
        );
    }
    mount.stop()?;
    if p.kind == Kind::Dav {
        assert!(!folder.join("source.txt").exists());
    }
    assert_eq!(
        fs::read(folder.join("rlink-test.txt"))?,
        b"written by RLink"
    );
    assert!(!model::drive_used(&p.drive));
    assert_eq!(fs::read_dir(cache.path())?.count(), 0);
    println!("{} round trip and unmount OK", p.kind.label());
    Ok(())
}

#[test]
#[ignore = "Requires NTFS and a free drive letter. Run serially."]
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
    fs::create_dir(dir.path().join("未缓存"))?;
    fs::write(
        dir.path().join("未缓存/rlink-fixture-source.bin"),
        b"external",
    )?;
    roundtrip(&p, dir.path())?;
    // An edit in a partially fetched file must preserve bytes not yet cached.
    {
        use std::io::{Read, Seek, SeekFrom, Write};
        let mut bytes = vec![0u8; 5 * 1024 * 1024 + 777];
        getrandom::fill(&mut bytes).unwrap();
        let source = dir.path().join("partial.bin");
        fs::write(&source, &bytes)?;
        let cache = tempfile::tempdir()?;
        let mut mount = Session::start_in(&p, cache.path().into())?;
        let path = format!(r"{}\partial.bin", p.drive);
        let mut f = fs::File::options().read(true).write(true).open(path)?;
        let mut header = [0; 128];
        f.read_exact(&mut header)?;
        assert_eq!(header, bytes[..128]);
        f.seek(SeekFrom::Start(124))?;
        f.write_all(b"edit")?;
        drop(f);
        bytes[124..128].copy_from_slice(b"edit");
        mount.stop()?;
        assert!(fs::read(source)? == bytes);
    }
    assert_eq!(
        fs::read(dir.path().join("未缓存/rlink-fixture-target.bin"))?,
        b"external"
    );
    assert!(!dir.path().join("未缓存/rlink-fixture-source.bin").exists());
    server.stop()?;
    s.readonly = true;
    fs::write(dir.path().join("source.txt"), b"source")?;
    let mut server = Session::start(&s)?;
    assert!(
        crate::remote::connect(&p)?
            .put(
                "blocked.txt",
                fs::File::open(dir.path().join("source.txt"))?
            )
            .is_err()
    );
    assert!(!dir.path().join("blocked.txt").exists());
    p.readonly = true;
    let cache = tempfile::tempdir()?;
    fs::create_dir(dir.path().join("子文件夹"))?;
    fs::write(dir.path().join("子文件夹/文件.txt"), b"nested")?;
    let mut mount = Session::start_in(&p, cache.path().into())?;
    let nested = Path::new(&format!(r"{}\", p.drive)).join("子文件夹");
    assert_eq!(fs::read(nested.join("文件.txt"))?, b"nested");
    assert!(fs::write(nested.join("文件.txt"), b"denied").is_err());
    assert!(fs::write(nested.join("new.txt"), b"denied").is_err());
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

fn ftp_fixture(folder: &Path) -> Result<(Profile, Fixture)> {
    let mut p = local(Kind::Ftp);
    p.password = "ftp-test-password".into();
    let fixture = Fixture(
        Command::new("node")
            .arg("scripts/ftp-test.cjs")
            .arg(folder)
            .arg(p.port.to_string())
            .env("TEST_USER", &p.user)
            .env("TEST_PASS", &p.password)
            .spawn()?,
    );
    thread::sleep(Duration::from_secs(1));
    Ok((p, fixture))
}
fn smb_fixture(folder: &Path) -> Result<(Profile, Fixture)> {
    let mut p = local(Kind::Smb);
    p.path = "public".into();
    p.domain = "WORKGROUP".into();
    p.user = "demo".into();
    p.password = "rlink-test-only".into();
    let fixture = Fixture(
        Command::new("target/go-smb2.exe")
            .arg(folder)
            .arg(p.port.to_string())
            .env("TEST_USER", &p.user)
            .env("TEST_PASS", &p.password)
            .spawn()?,
    );
    thread::sleep(Duration::from_secs(1));
    Ok((p, fixture))
}

#[test]
#[ignore = "Requires Node.js and the loopback FTP fixture. Run serially."]
fn ftp() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (p, _ftp) = ftp_fixture(dir.path())?;
    roundtrip(&p, dir.path())
}

#[test]
#[ignore = "Requires NTFS and a free drive letter. Run serially."]
fn sftp() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let server = crate::remote::sftp::test_server::start(
        dir.path().to_owned(),
        crate::remote::sftp::test_server::Config {
            user: "demo".into(),
            password: "sftp-test-password".into(),
            authorized_key: None,
            host_key: crate::remote::sftp::test_server::random_ed25519()?,
            keyboard_interactive_only: false,
            read_cap: 64 * 1024,
        },
    )?;
    let mut p = local(Kind::Sftp);
    p.port = server.addr.port();
    p.password = "sftp-test-password".into();
    roundtrip(&p, dir.path())
}

#[test]
#[ignore = "Requires target/go-smb2.exe. Run serially."]
fn smb() -> Result<()> {
    use std::io::Read;
    let dir = tempfile::tempdir()?;
    let (p, _smb) = smb_fixture(dir.path())?;
    // A plain round trip only exercises offset zero. Use nonrepeating data
    // and read across multiple SMB requests from an unaligned position.
    let mut bytes = vec![0u8; 256 * 1024];
    getrandom::fill(&mut bytes).unwrap();
    fs::write(dir.path().join("offset.bin"), &bytes)?;
    let remote = crate::remote::connect(&p)?;
    let mut reader = remote.reader("offset.bin", 73127, bytes.len() as u64)?;
    let mut got = vec![0; 131073];
    reader.read_exact(&mut got)?;
    assert!(got == bytes[73127..73127 + got.len()]);
    let mut other = reader
        .fork_at(17)
        .expect("SMB handle supports independent offsets");
    other.read_exact(&mut got)?;
    assert!(got == bytes[17..17 + got.len()]);
    let mut tail = [0; 8192];
    reader.read_exact(&mut tail)?;
    let next = 73127 + got.len();
    assert_eq!(&tail, &bytes[next..next + tail.len()]);
    drop(other);
    drop(reader);
    roundtrip(&p, dir.path())
}

#[test]
#[ignore = "Set RLINK_FFMPEG and use scripts/test-mounts.ps1 for the FTP and SMB fixtures"]
fn video_playback() -> Result<()> {
    use std::io::{Read, Seek, SeekFrom};
    let ffmpeg = std::env::var_os("RLINK_FFMPEG").expect("RLINK_FFMPEG");
    let dir = tempfile::tempdir()?;
    let filename = "视频 seek test.mp4";
    let source = dir.path().join(filename);
    // MP4 index at EOF. A player must read the tail, then seek back into the video.
    assert!(
        Command::new(&ffmpeg)
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=1280x720:rate=25",
                "-t",
                "60",
                "-c:v",
                "mpeg4",
                "-q:v",
                "2"
            ])
            .arg(&source)
            .status()?
            .success()
    );
    let size = fs::metadata(&source)?.len();
    println!("video bytes: {size}");
    let mut s = local(Kind::Share);
    s.path = dir.path().to_string_lossy().into_owned();
    let mut server = Session::start(&s)?;
    let mut p = local(Kind::Dav);
    p.host = s.address();
    p.port = 0;
    let (ftp, _ftp) = ftp_fixture(dir.path())?;
    let (smb, _smb) = smb_fixture(dir.path())?;
    for p in [p, ftp, smb] {
        println!("Testing {} video", p.kind.label());
        let begin = std::time::Instant::now();
        let cache = tempfile::tempdir()?;
        let mut mount = Session::start_in(&p, cache.path().into())?;
        let mounted = Path::new(&format!(r"{}\", p.drive)).join(filename);
        println!("mounted in {:?}", begin.elapsed());
        let mut original = fs::File::open(&source)?;
        let mut remote = fs::File::open(&mounted)?;
        for at in [0, size - 65536, 1048576, size / 2, 0, size - 65536] {
            let mut expected = vec![0; 65536];
            let mut actual = vec![0; 65536];
            original.seek(SeekFrom::Start(at))?;
            original.read_exact(&mut expected)?;
            remote.seek(SeekFrom::Start(at))?;
            remote.read_exact(&mut actual)?;
            println!("read {at} at {:?}", begin.elapsed());
            assert!(actual == expected, "seek {at}");
        }
        for offset in [72908801, 32000000, 0] {
            remote.seek(SeekFrom::Start(offset))?;
            for _ in 0..100 {
                remote.read_exact(&mut [0; 32768])?;
            }
        }
        println!("streamed at {:?}", begin.elapsed());
        drop(remote);
        let decode = |file: &Path, start: &str| -> Result<Vec<u8>> {
            let out = Command::new(&ffmpeg)
                .args(["-v", "error", "-xerror", "-ss", start, "-i"])
                .arg(file)
                .args(["-frames:v", "30", "-f", "framemd5", "-"])
                .output()?;
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
            assert!(out.stdout.len() > 1500);
            Ok(out.stdout)
        };
        for start in ["0", "51", "12"] {
            assert!(decode(&source, start)? == decode(&mounted, start)?);
            println!("decoded {start} at {:?}", begin.elapsed());
        }
        let allocated = allocated_bytes(&mounted)?;
        println!("{} after decode: {allocated} of {size}", p.kind.label());
        assert!(allocated < size / 2);
        mount.stop()?;
    }
    server.stop()?;
    Ok(())
}

#[test]
#[ignore = "Optional read-only live WebDAV check, needs RLINK_DAV_URL/USER/PASSWORD and RLINK_FFMPEG"]
fn live_video_playback() -> Result<()> {
    let mut p = local(Kind::Dav);
    p.host = std::env::var("RLINK_DAV_URL")?;
    p.port = 0;
    p.user = std::env::var("RLINK_DAV_USER")?;
    p.password = std::env::var("RLINK_DAV_PASSWORD")?;
    p.readonly = true;
    check_live_media(&p)
}

fn smb_test_profile() -> Result<Profile> {
    let mut p = local(Kind::Smb);
    p.host = std::env::var("RLINK_SMB_HOST")?;
    p.port = 445;
    p.user = std::env::var("RLINK_SMB_USER")?;
    p.password = std::env::var("RLINK_SMB_PASSWORD")?;
    p.domain = std::env::var("RLINK_SMB_DOMAIN").unwrap_or_default();
    Ok(p)
}

fn live_smb(compatibility: bool) -> Result<()> {
    let mut p = smb_test_profile()?;
    p.path = std::env::var("RLINK_SMB_SHARE")?;
    p.readonly = compatibility;
    check_live_media(&p)
}

#[test]
#[ignore = "Optional read-only playback checks on a configured SMB share"]
fn live_video_playback_smb_native() -> Result<()> {
    live_smb(false)
}
#[test]
#[ignore = "Optional read-only playback checks on a configured SMB share"]
fn live_video_playback_smb_compat() -> Result<()> {
    live_smb(true)
}

fn check_live_media(p: &Profile) -> Result<()> {
    let cache = tempfile::tempdir()?;
    let mut mount = Session::start_in(p, cache.path().into())?;
    let root = format!(r"{}\", p.drive);
    let files = fs::read_dir(&root)?.collect::<std::io::Result<Vec<_>>>()?;
    let mut tested = 0;
    for ext in ["mp4", "mkv"] {
        let mut candidates: Vec<_> = files
            .iter()
            .filter(|e| {
                e.path()
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case(ext))
            })
            .collect();
        candidates.sort_by_key(|entry| entry.metadata().map(|m| m.len()).unwrap_or(u64::MAX));
        if std::env::var_os("RLINK_ALL_VIDEOS").is_none() {
            candidates.truncate(1);
        }
        for entry in candidates {
            tested += 1;
            println!("testing {ext} {} bytes", entry.metadata()?.len());
            // Launch a decoder directly on a cold mount, then seek far from the start.
            for at in ["0", "60"] {
                let begin = std::time::Instant::now();
                let mut child = Command::new(std::env::var_os("RLINK_FFMPEG").unwrap())
                    .args(["-nostdin", "-v", "error", "-ss", at, "-i"])
                    .arg(entry.path())
                    .args(["-frames:v", "5", "-an", "-f", "framemd5", "-"])
                    .stderr(std::process::Stdio::piped())
                    .stdout(std::process::Stdio::piped())
                    .spawn()?;
                while child.try_wait()?.is_none() {
                    if begin.elapsed() > Duration::from_secs(20) {
                        child.kill()?;
                        child.wait()?;
                        anyhow::bail!("decode timeout {ext} at {at}");
                    }
                    thread::sleep(Duration::from_millis(80));
                }
                let output = child.wait_with_output()?;
                if !output.status.success() {
                    println!(
                        "{}",
                        String::from_utf8_lossy(&output.stderr)
                            .replace(entry.path().to_str().unwrap(), "video")
                    );
                }
                println!(
                    "{ext} at {at}: {:?} {} bytes {}",
                    begin.elapsed(),
                    output.stdout.len(),
                    output.status
                );
                assert!(output.status.success() && output.stdout.len() > 400);
                if p.uses_projection() {
                    println!("cached {} bytes", allocated_bytes(&entry.path())?);
                }
            }
        }
    }
    assert!(tested > 0, "no MP4 or MKV files in the selected directory");
    mount.stop()
}

#[test]
fn native_share_auth_and_ranges() -> Result<()> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let dir = tempfile::tempdir()?;
    let mut p = local(Kind::Share);
    p.password = "short".into();
    p.path = dir.path().display().to_string();
    assert!(!p.uses_projection());
    fs::write(dir.path().join("media.bin"), b"0123456789")?;
    let mut server = Session::start(&p)?;
    let url = format!("{}media.bin", p.address());
    let client: ureq::Agent = ureq::Agent::config_builder()
        .proxy(None)
        .timeout_global(Some(Duration::from_secs(5)))
        .build()
        .into();
    assert!(matches!(
        client.get(&url).call(),
        Err(ureq::Error::StatusCode(401))
    ));
    let auth = format!(
        "Basic {}",
        STANDARD.encode(format!("{}:{}", p.user, p.password))
    );
    for (range, expected) in [
        ("bytes=0-3", "0123"),
        ("bytes=5-", "56789"),
        ("bytes=-2", "89"),
    ] {
        let mut response = client
            .get(&url)
            .header("Authorization", &auth)
            .header("Range", range)
            .call()?;
        assert_eq!(response.status(), 206);
        assert_eq!(response.body_mut().read_to_string()?, expected);
    }
    assert!(matches!(
        client
            .put(&url)
            .header("Authorization", auth)
            .send("blocked"),
        Err(ureq::Error::StatusCode(403))
    ));
    assert_eq!(fs::read(dir.path().join("media.bin"))?, b"0123456789");
    server.stop()?;
    Ok(())
}

#[test]
fn smb_engine_selection() {
    let mut p = local(Kind::Smb);
    p.port = 445;
    assert!(p.uses_projection());
    p.path = "Public".into();
    assert!(p.native_smb() && !p.uses_projection());
    p.readonly = true;
    assert!(p.uses_projection());
    p.readonly = false;
    p.compatibility = true;
    assert!(p.uses_projection());
    p.compatibility = false;
    p.inplace = true;
    assert!(p.uses_projection());
    p.inplace = false;
    p.port = 1445;
    assert!(p.uses_projection());
}

#[test]
#[ignore = "Optional read-only SMB server-root check"]
fn live_video_playback_smb_root() -> Result<()> {
    let mut p = smb_test_profile()?;
    p.readonly = true;
    let cache = tempfile::tempdir()?;
    let mut mount = Session::start_in(&p, cache.path().into())?;
    let root = format!(r"{}\", p.drive);
    let shares = fs::read_dir(root)?.collect::<std::io::Result<Vec<_>>>()?;
    println!("SMB disk shares: {}", shares.len());
    assert!(
        shares
            .iter()
            .all(|s| s.path().is_dir() && !s.file_name().to_string_lossy().ends_with('$'))
    );
    assert!(shares.iter().any(|s| fs::read_dir(s.path()).is_ok()));
    mount.stop()
}

#[test]
fn dav_follows_cross_origin_redirect_without_leaking_auth() -> Result<()> {
    use std::io::{BufRead, BufReader, Read, Write};
    let cdn = TcpListener::bind("127.0.0.1:0")?;
    let cdn_addr = cdn.local_addr()?;
    let origin = TcpListener::bind("127.0.0.1:0")?;
    let mut profile = local(Kind::Dav);
    profile.host = format!("http://{}/", origin.local_addr()?);
    profile.port = 0;
    let client = crate::remote::connect(&profile)?;
    let origin_thread = thread::spawn(move || -> Result<()> {
        let (mut socket, _) = origin.accept()?;
        socket.set_read_timeout(Some(Duration::from_secs(3)))?;
        let headers = BufReader::new(&socket)
            .lines()
            .map_while(|l| l.ok())
            .take_while(|l| !l.is_empty())
            .collect::<Vec<_>>();
        assert!(headers.iter().any(|h| h.to_ascii_lowercase().starts_with("authorization: basic ")));
        write!(
            socket,
            "HTTP/1.1 302 Found\r\nLocation: http://{cdn_addr}/signed/blob.bin?tok=1\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        )?;
        Ok(())
    });
    let cdn_thread = thread::spawn(move || -> Result<()> {
        let (mut socket, _) = cdn.accept()?;
        socket.set_read_timeout(Some(Duration::from_secs(3)))?;
        let headers = BufReader::new(&socket)
            .lines()
            .map_while(|l| l.ok())
            .take_while(|l| !l.is_empty())
            .collect::<Vec<_>>();
        assert!(
            !headers
                .iter()
                .any(|h| h.to_ascii_lowercase().starts_with("authorization:")),
            "Authorization leaked across origins: {headers:?}"
        );
        assert!(
            headers
                .iter()
                .any(|h| h.eq_ignore_ascii_case("Range: bytes=0-3"))
        );
        write!(
            socket,
            "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-3/100\r\nContent-Length: 4\r\nConnection: close\r\n\r\nwxyz"
        )?;
        Ok(())
    });
    let mut stream = client.reader("cloud.mp4", 0, 4)?;
    let mut buf = [0u8; 4];
    stream.read_exact(&mut buf)?;
    assert_eq!(&buf, b"wxyz");
    origin_thread.join().unwrap()?;
    cdn_thread.join().unwrap()?;

    let bad_origin = TcpListener::bind("127.0.0.1:0")?;
    let mut bad_profile = local(Kind::Dav);
    bad_profile.host = format!("http://{}/", bad_origin.local_addr()?);
    bad_profile.port = 0;
    let bad_client = crate::remote::connect(&bad_profile)?;
    let bad_thread = thread::spawn(move || -> Result<()> {
        let (mut socket, _) = bad_origin.accept()?;
        let _ = BufReader::new(&socket)
            .lines()
            .map_while(|l| l.ok())
            .take_while(|l| !l.is_empty())
            .count();
        write!(
            socket,
            "HTTP/1.1 302 Found\r\nLocation: file:///C:/Windows/win.ini\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        )?;
        Ok(())
    });
    let err = bad_client.reader("bad.mp4", 0, 4).err().unwrap();
    assert_eq!(err.to_string(), crate::i18n::dav_redirect());
    bad_thread.join().unwrap()?;
    Ok(())
}

#[test]
fn dav_caches_redirect_target_and_refreshes_on_403() -> Result<()> {
    use std::io::{BufRead, BufReader, Read, Write};
    let cdn1 = TcpListener::bind("127.0.0.1:0")?;
    let cdn1_addr = cdn1.local_addr()?;
    let cdn2 = TcpListener::bind("127.0.0.1:0")?;
    let cdn2_addr = cdn2.local_addr()?;
    let origin = TcpListener::bind("127.0.0.1:0")?;
    let mut profile = local(Kind::Dav);
    profile.host = format!("http://{}/", origin.local_addr()?);
    profile.port = 0;
    let client = crate::remote::connect(&profile)?;

    // Origin must only be hit twice: initial 302 -> cdn1, and refresh after cdn1 returns 403 -> cdn2.
    let origin_thread = thread::spawn(move || -> Result<()> {
        for target in [cdn1_addr, cdn2_addr] {
            let (mut socket, _) = origin.accept()?;
            let _ = BufReader::new(&socket)
                .lines()
                .map_while(|l| l.ok())
                .take_while(|l| !l.is_empty())
                .count();
            write!(
                socket,
                "HTTP/1.1 302 Found\r\nLocation: http://{target}/blob.bin\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            )?;
        }
        Ok(())
    });
    // cdn1 serves two valid ranges (proving cache hit!) then expires with 403.
    let cdn1_thread = thread::spawn(move || -> Result<()> {
        for (idx, body) in [b"aaaa", b"bbbb", b"xxxx"].into_iter().enumerate() {
            let (mut socket, _) = cdn1.accept()?;
            let headers = BufReader::new(&socket)
                .lines()
                .map_while(|l| l.ok())
                .take_while(|l| !l.is_empty())
                .collect::<Vec<_>>();
            assert!(
                !headers
                    .iter()
                    .any(|h| h.to_ascii_lowercase().starts_with("authorization:"))
            );
            if idx < 2 {
                write!(
                    socket,
                    "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-3/100\r\nContent-Length: 4\r\nConnection: close\r\n\r\n"
                )?;
                socket.write_all(body)?;
            } else {
                write!(
                    socket,
                    "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                )?;
            }
        }
        Ok(())
    });
    let cdn2_thread = thread::spawn(move || -> Result<()> {
        let (mut socket, _) = cdn2.accept()?;
        let _ = BufReader::new(&socket)
            .lines()
            .map_while(|l| l.ok())
            .take_while(|l| !l.is_empty())
            .count();
        write!(
            socket,
            "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-3/100\r\nContent-Length: 4\r\nConnection: close\r\n\r\ncccc"
        )?;
        Ok(())
    });

    let mut buf = [0u8; 4];
    client.reader("movie.mp4", 0, 4)?.read_exact(&mut buf)?;
    assert_eq!(&buf, b"aaaa");
    // Second read hits cdn1 directly (no second call to origin).
    client.reader("movie.mp4", 0, 4)?.read_exact(&mut buf)?;
    assert_eq!(&buf, b"bbbb");
    // Third read gets 403 from cdn1, invalidates cache, refreshes via origin -> cdn2.
    client.reader("movie.mp4", 0, 4)?.read_exact(&mut buf)?;
    assert_eq!(&buf, b"cccc");

    origin_thread.join().unwrap()?;
    cdn1_thread.join().unwrap()?;
    cdn2_thread.join().unwrap()?;
    Ok(())
}

#[test]
fn dav_limits_http_reads_and_refuses_full_body_on_seek() -> Result<()> {
    use std::io::{BufRead, BufReader, Read, Write};
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let mut profile = local(Kind::Dav);
    profile.host = format!("http://{}/", listener.local_addr()?);
    profile.port = 0;
    let client = crate::remote::connect(&profile)?;
    let server = thread::spawn(move || -> Result<()> {
        for (span, response) in [
            (
                "0-3",
                "206 Partial Content\r\nContent-Range: bytes 0-3/4000000\r\nContent-Length: 4\r\nConnection: close\r\n\r\nabcd",
            ),
            (
                "3000000-3000003",
                "200 OK\r\nContent-Length: 4000000\r\nConnection: close\r\n\r\n",
            ),
        ] {
            let (mut socket, _) = listener.accept()?;
            socket.set_read_timeout(Some(Duration::from_secs(3)))?;
            let headers = BufReader::new(&socket)
                .lines()
                .map_while(|l| l.ok())
                .take_while(|l| !l.is_empty())
                .collect::<Vec<_>>();
            assert!(
                headers
                    .iter()
                    .any(|h| h.eq_ignore_ascii_case(&format!("Range: bytes={span}")))
            );
            write!(socket, "HTTP/1.1 {response}")?;
        }
        Ok(())
    });
    let mut head = client.reader("probe.mp4", 0, 4)?;
    assert_eq!(head.end(), 4);
    let mut bytes = [0; 4];
    head.read_exact(&mut bytes)?;
    assert_eq!(&bytes, b"abcd");
    let error = client
        .reader("probe.mp4", 3_000_000, 3_000_004)
        .err()
        .expect("a seek must never skip a full response body");
    assert_eq!(error.to_string(), crate::i18n::range_unsupported());
    server.join().unwrap()?;
    Ok(())
}

#[test]
#[ignore = "Read-only SMB seek benchmark. Set RLINK_SMB_VIDEO relative to the mount root."]
fn live_video_playback_seek_smb() -> Result<()> {
    use std::io::{Read, Seek, SeekFrom};
    use std::time::Instant;
    let mut p = smb_test_profile()?;
    p.path = std::env::var("RLINK_SMB_SHARE").unwrap_or_default();
    p.readonly = true;
    let relative = std::env::var("RLINK_SMB_VIDEO")?;
    anyhow::ensure!(
        Path::new(&relative)
            .components()
            .all(|part| matches!(part, std::path::Component::Normal(_)))
    );
    let cache = tempfile::tempdir()?;
    let mut mount = Session::start_in(&p, cache.path().into())?;
    let file = Path::new(&format!(r"{}\", p.drive)).join(relative);
    let mut video = fs::File::open(&file)?;
    let size = video.metadata()?.len();
    anyhow::ensure!(
        size >= 128 * 1024 * 1024,
        "choose a video of at least 128 MiB"
    );
    let mut buf = vec![0; 4 * 1024 * 1024];
    for percent in [65, 15, 80, 40, 95, 30] {
        let pos = size / 100 * percent;
        let start = Instant::now();
        video.seek(SeekFrom::Start(pos))?;
        video.read_exact(&mut buf[..65536])?;
        let first = start.elapsed();
        for block in buf[65536..].chunks_mut(65536) {
            video.read_exact(block)?;
        }
        println!(
            "seek {percent}%: first 64 KiB {first:?}, 4 MiB {:?}",
            start.elapsed()
        );
    }
    drop(video);
    println!("allocated {} bytes of {size}", allocated_bytes(&file)?);
    if let Some(ffmpeg) = std::env::var_os("RLINK_FFMPEG") {
        let times = std::env::var("RLINK_SMB_SEEKS").unwrap_or_else(|_| "900,3600,1500".into());
        let mut frames = std::collections::HashMap::new();
        let positions = times.split(',').map(str::trim).collect::<Vec<_>>();
        for &at in positions.iter().chain(&positions) {
            at.parse::<u64>()?;
            let start = Instant::now();
            let output = Command::new(&ffmpeg)
                .args(["-nostdin", "-v", "error", "-ss", at, "-i"])
                .arg(&file)
                .args(["-frames:v", "1", "-an", "-f", "framemd5", "-"])
                .output()?;
            let text = String::from_utf8_lossy(&output.stdout);
            let frame = text.lines().find(|l| l.starts_with("0,"));
            anyhow::ensure!(
                output.status.success() && frame.is_some(),
                "no video frame at {at}s: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            let frame = frame.unwrap();
            println!("decode {at}s: {:?} {frame}", start.elapsed());
            if let Some(first) = frames.insert(at, frame.to_owned()) {
                assert_eq!(first, frame);
            }
        }
        println!("allocated {} bytes of {size}", allocated_bytes(&file)?);
    }
    mount.stop()
}
