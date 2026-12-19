use crate::model::{self, Kind, Profile};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use std::{
    env,
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    os::windows::{
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::CommandExt,
    },
    path::PathBuf,
    process::{Child, Command, Stdio},
    ptr::null,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::System::{JobObjects::*, Threading::CREATE_NO_WINDOW};

pub fn binary() -> Result<PathBuf> {
    let exe = env::current_exe()?;
    let dir = exe.parent().unwrap();
    let mut paths = vec![dir.join("rclone.exe"), dir.join("tools/rclone.exe")];
    if let Some(target) = dir.ancestors().find(|p| p.ends_with("target"))
        && let Some(root) = target.parent()
        && root.join("Cargo.toml").is_file()
    {
        paths.push(root.join("tools/rclone.exe"));
    }
    paths
        .into_iter()
        .find(|p| p.is_file())
        .context("未找到 rclone.exe，请放在 RLink 程序旁或运行 scripts/setup.ps1")
}

pub fn driver() -> bool {
    ["ProgramFiles(x86)", "ProgramFiles"]
        .iter()
        .filter_map(env::var_os)
        .any(|p| PathBuf::from(p).join("WinFsp/bin/winfsp-x64.dll").is_file())
}

pub(crate) fn command() -> Result<Command> {
    let mut c = Command::new(binary()?);
    // Isolate the desktop app from the user's rclone config, flags and credentials.
    for (name, _) in env::vars_os() {
        if name
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("RCLONE_")
        {
            c.env_remove(name);
        }
    }
    c.creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .args([
            "--config",
            "NUL",
            "--log-level",
            "ERROR",
            "--retries",
            "1",
            "--low-level-retries",
            "2",
            "--contimeout",
            "10s",
            "--timeout",
            "30s",
        ]);
    Ok(c)
}

fn obscure(secret: &str) -> Result<String> {
    let mut child = command()?
        .args(["obscure", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    writeln!(child.stdin.take().unwrap(), "{secret}")?;
    let result = child.wait_with_output()?;
    ensure!(result.status.success(), "无法生成连接凭据");
    Ok(String::from_utf8(result.stdout)?.trim().to_string())
}

pub(crate) fn remote(p: &Profile) -> Result<(Command, String)> {
    let mut c = command()?;
    let mut set = |key: &str, value: &str| {
        c.env(format!("RCLONE_CONFIG_RLINK_{key}"), value);
    };
    set("USER", &p.user);
    if !p.password.is_empty() {
        set("PASS", &obscure(&p.password)?)
    }
    match p.kind {
        Kind::Dav => {
            set("TYPE", "webdav");
            set("URL", p.dav_url()?.as_str());
            set("VENDOR", "other");
        }
        Kind::Smb | Kind::Ftp => {
            set("HOST", &p.host);
            set("PORT", &p.port.to_string());
            if p.kind == Kind::Smb {
                set("TYPE", "smb");
                if !p.domain.is_empty() {
                    set("DOMAIN", &p.domain);
                }
            } else {
                set("TYPE", "ftp");
                if p.ftps {
                    set("EXPLICIT_TLS", "true");
                }
            }
        }
        Kind::Share => bail!("本地分享没有远程服务器"),
    }
    let path = match p.kind {
        Kind::Smb => p.path.trim_matches('/'),
        Kind::Ftp => p.path.as_str(),
        _ => "",
    };
    Ok((c, format!("rlink:{path}")))
}

// A private Windows job prevents orphaned shares and mounts even on a crash.
fn contain(child: &Child) -> Result<OwnedHandle> {
    unsafe {
        let raw = CreateJobObjectW(null(), null());
        if raw.is_null() {
            return Err(std::io::Error::last_os_error().into());
        }
        let handle = OwnedHandle::from_raw_handle(raw);
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if SetInformationJobObject(
            raw,
            JobObjectExtendedLimitInformation,
            (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            size_of_val(&info) as u32,
        ) == 0
            || AssignProcessToJobObject(raw, child.as_raw_handle()) == 0
        {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(handle)
    }
}

struct Worker {
    child: Child,
    _job: OwnedHandle,
    last: Arc<Mutex<String>>,
    reader: Option<thread::JoinHandle<()>>,
}

impl Worker {
    fn spawn(c: &mut Command) -> Result<Self> {
        let mut child = c.spawn().context("无法启动 rclone")?;
        let job = contain(&child).inspect_err(|_| {
            let _ = child.kill();
            let _ = child.wait();
        })?;
        let stderr = child.stderr.take().unwrap();
        let last = Arc::new(Mutex::new(String::new()));
        let error = last.clone();
        let reader = thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                if !line.trim().is_empty() {
                    *error.lock().unwrap() = line.chars().take(500).collect();
                }
            }
        });
        Ok(Self {
            child,
            _job: job,
            last,
            reader: Some(reader),
        })
    }
    fn exited(&mut self) -> Result<bool> {
        if let Some(status) = self.child.try_wait()? {
            if let Some(reader) = self.reader.take() {
                let _ = reader.join();
            }
            let error = self.last.lock().unwrap();
            if !status.success() {
                ensure!(error.is_empty(), "{error}");
                bail!("rclone 已退出 ({status})");
            }
            return Ok(true);
        }
        Ok(false)
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub fn test(p: &Profile) -> Result<()> {
    p.validate()?;
    if p.share() {
        ensure!(
            std::path::Path::new(&p.path).is_dir(),
            "本地文件夹不存在或无法访问"
        );
        std::fs::read_dir(&p.path)?;
        TcpListener::bind((p.host.as_str(), p.port)).context("地址不可用或端口已占用")?;
        binary()?;
    } else {
        let (mut cmd, root) = remote(p)?;
        let mut check = Worker::spawn(cmd.args(["lsf", &root, "--max-depth", "1"]))?;
        let start = Instant::now();
        while !check.exited()? {
            ensure!(
                start.elapsed() < Duration::from_secs(35),
                "连接超时，请检查网络、服务器和端口"
            );
            thread::sleep(Duration::from_millis(80));
        }
    }
    Ok(())
}

fn http() -> ureq::Agent {
    ureq::Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(3)))
        .build()
        .into()
}
fn auth(user: &str, pass: &str) -> String {
    format!("Basic {}", STANDARD.encode(format!("{user}:{pass}")))
}

pub struct Session {
    worker: Worker,
    control: String,
    token: String,
    writable_mount: bool,
}

impl Session {
    pub fn start(p: &Profile) -> Result<Self> {
        Self::start_in(p, model::data_dir()?.join("cache"))
    }
    pub(crate) fn start_in(p: &Profile, cache: PathBuf) -> Result<Self> {
        if !p.share() {
            ensure!(!model::drive_used(&p.drive), "盘符 {} 已被占用", p.drive)
        }
        test(p)?;
        let mut cmd = if p.share() {
            let mut cmd = command()?;
            cmd.args([
                "serve",
                "webdav",
                &p.path,
                "--addr",
                &format!("{}:{}", p.host, p.port),
                "--dir-cache-time",
                "1s",
            ])
            .env("RCLONE_USER", &p.user)
            .env("RCLONE_PASS", &p.password);
            cmd
        } else {
            let (mut cmd, root) = remote(p)?;
            cmd.args([
                "mount",
                &root,
                &p.drive,
                "--volname",
                &format!("RLink {}", p.kind.label()),
                "--dir-cache-time",
                "15s",
                "--vfs-cache-mode",
                "writes",
                "--vfs-write-back",
                "1s",
                "--vfs-cache-max-size",
                "4G",
                "--cache-dir",
            ])
            .arg(cache.join(p.id.to_string()));
            cmd
        };
        if p.kind == Kind::Smb && p.inplace {
            cmd.arg("--inplace");
        }
        if p.readonly {
            cmd.arg("--read-only");
        }
        let rc = TcpListener::bind("127.0.0.1:0")?.local_addr()?;
        let secret = format!(
            "{:016x}{:016x}",
            getrandom::u64().unwrap(),
            getrandom::u64().unwrap()
        );
        cmd.args(["--rc", "--rc-addr", &rc.to_string()])
            .env("RCLONE_RC_USER", "rlink")
            .env("RCLONE_RC_PASS", &secret);
        let mut session = Self {
            worker: Worker::spawn(&mut cmd)?,
            control: format!("http://{rc}"),
            token: auth("rlink", &secret),
            writable_mount: !p.share() && !p.readonly,
        };
        let start = Instant::now();
        loop {
            thread::sleep(Duration::from_millis(150));
            ensure!(!session.worker.exited()?, "进程提前退出");
            if (p.share() || model::drive_used(&p.drive)) && session.rc("core/version").is_ok() {
                ensure!(
                    matches!(
                        http()
                            .post(format!("{}/vfs/stats", session.control))
                            .send_empty(),
                        Err(ureq::Error::StatusCode(401))
                    ),
                    "本机控制端口身份验证失败"
                );
                if p.share() {
                    let url = p.address();
                    // Do not report success for a misconfigured anonymous share.
                    let agent = http();
                    ensure!(
                        matches!(agent.head(&url).call(), Err(ureq::Error::StatusCode(401))),
                        "分享身份验证检查失败"
                    );
                    agent
                        .head(&url)
                        .header("Authorization", auth(&p.user, &p.password))
                        .call()
                        .context("分享登录检查失败")?;
                }
                return Ok(session);
            }
            ensure!(
                start.elapsed() < Duration::from_secs(20),
                "启动超时，请检查 WinFsp、端口及网络"
            );
        }
    }

    fn rc(&self, method: &str) -> Result<serde_json::Value> {
        let text = http()
            .post(format!("{}/{method}", self.control))
            .header("Authorization", &self.token)
            .send_empty()?
            .body_mut()
            .read_to_string()?;
        Ok(serde_json::from_str(&text)?)
    }
    pub fn exited(&mut self) -> Result<bool> {
        self.worker.exited()
    }

    pub fn stop(&mut self) -> Result<()> {
        if self.exited()? {
            return Ok(());
        }
        if self.writable_mount {
            let start = Instant::now();
            loop {
                let stats = self
                    .rc("vfs/stats")
                    .context("无法确认缓存状态，已保留挂载")?;
                let disk = &stats["diskCache"];
                if disk["uploadsQueued"] == 0
                    && disk["uploadsInProgress"] == 0
                    && disk["erroredFiles"] == 0
                {
                    break;
                }
                ensure!(
                    start.elapsed() < Duration::from_secs(10),
                    "仍有打开的文件或待上传数据，请关闭文件，等待同步后重试"
                );
                thread::sleep(Duration::from_millis(350));
            }
        }
        self.rc("core/quit").context("停止请求失败")?;
        let start = Instant::now();
        while !self.exited()? {
            ensure!(start.elapsed() < Duration::from_secs(5), "正在等待服务退出");
            thread::sleep(Duration::from_millis(100));
        }
        Ok(())
    }
}
