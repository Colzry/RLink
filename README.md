<div align="center">
  <img src="docs/images/logo.png" width="72" alt="RLink">
  <h1>RLink</h1>
  <p>把远程文件夹挂载为 Windows 盘符，也能通过 WebDAV 分享本地文件夹。</p>
  <p>
    <a href="https://github.com/Colzry/RLink">GitHub</a> ·
    <a href="https://github.com/Colzry/RLink/releases">版本发布</a> ·
    <a href="#快速上手">快速上手</a> ·
    <a href="#从源码构建">从源码构建</a> ·
    <a href="README.en.md">English</a>
  </p>
  <p>Windows 10 / 11 x64 · Rust · <a href="https://github.com/DEEIX-AI/cpui">CPUI</a> · <a href="LICENSE">MIT</a></p>
</div>

用常用播放器打开 NAS 上的视频，在资源管理器中浏览 WebDAV 文件，或让另一台设备读取电脑上的文件夹。RLink 把这些连接集中在主窗口和 Windows 系统托盘中。

[![全部连接页面列出 WebDAV、SMB 和本地分享三项示例配置](docs/images/connections-zh.png)](docs/images/connections-zh.png)

点击 **Studio Library** 右侧的「挂载」，即可在资源管理器中打开 `Z:\`。点击 **Project Exports** 右侧的「分享」，即可为这个文件夹启动 WebDAV 服务。

## 主要功能

- **挂载盘符。** 为 WebDAV、SMB、FTP 或显式 FTPS 指定盘符，连接成功后自动打开资源管理器。
- **按需读取。** WebDAV 和内置 SMB 客户端可以只读取播放器请求的视频片段。FTP 在首次访问时缓存整个文件。
- **本地分享。** 自行选择文件夹、监听地址、端口和登录凭据，默认只读。
- **后台运行。** 从托盘管理盘符和分享，按连接选择登录后自动恢复的项目。
- **中英文切换。** 在设置中切换语言，主窗口和托盘菜单同步生效。

## 快速上手

### 安装

适用于 Windows 10 22H2 和 Windows 11 x64。从 [GitHub Releases](https://github.com/Colzry/RLink/releases/latest) 下载适合你的版本，或[从源码构建](#从源码构建)。

| 文件 | 适用场景 |
| --- | --- |
| `RLink-0.1.0-x64-setup.exe` | 使用图形向导安装到当前 Windows 账户 |
| `RLink-0.1.0-x64.msi` | 通过 Windows Installer 安装 |
| `RLink.exe` | 免安装，直接运行 |

两个安装包均可离线使用。RLink 使用 Windows 自带的盘符映射和云文件功能，无需安装额外挂载驱动。使用云文件功能时，`%LOCALAPPDATA%` 所在的本地磁盘需使用 NTFS，且系统的 `CldFlt` 服务应可用。

**首次启动默认使用英文。** 打开 **Settings → Language → 简体中文**，主窗口和托盘菜单会立即切换为中文。RLink 会为当前 Windows 账户记住这项设置。

### 挂载远程盘符

1. 在「快速添加」中选择协议，填写连接名称，选择空闲盘符。
2. 参考下表填写服务器信息。如果只需浏览文件或播放视频，可以开启「只读」。
3. 点击「测试连接」，成功后选择「保存并挂载」。资源管理器会自动打开新盘符。

| 协议 | 填写示例 | 说明 |
| --- | --- | --- |
| WebDAV | `https://cloud.example.org/dav/` | 填写最终服务地址。单独填写的端口优先，留空则沿用地址中的端口或 HTTP/HTTPS 默认端口。 |
| SMB | 服务器 `nas.example.org`，共享名 `Public/Photos` | 主机和共享名分开填写，按需指定域。使用 445 端口的可写连接默认由 Windows 映射。 |
| FTP / FTPS | 服务器 `ftp.example.org`，远程目录 `/media` | 目录留空时使用登录目录。普通 FTP 明文传输账号和数据，服务器支持时建议开启「显式 FTPS」。 |

如果播放 WebDAV 视频时拖动进度条很慢，请确认服务器支持 HTTP Range 请求。

### 通过 WebDAV 分享本地文件夹

选择「本地分享」，浏览并选定文件夹，设置用户名和至少 8 位的密码。若对方只需查看或下载，保留默认的「只读」即可。

- **只在本机使用**时，监听地址选择 `127.0.0.1`。例如，端口设为 `8080` 后，可在本机通过 `http://127.0.0.1:8080/` 访问。
- **供局域网内其他设备访问**时，在「监听地址」中选择本机的局域网 IPv4 地址。依次点击「检查配置」和「保存并分享」，然后「复制地址」，将其填入另一台设备的 WebDAV 客户端。

内置服务使用未加密的 HTTP。请仅在可信网络内分享，避免直接暴露到公网。

[![本地分享示例，监听 127.0.0.1 的 8080 端口，启用只读](docs/images/share-zh.png)](docs/images/share-zh.png)

## 托盘和自动连接

关闭窗口后，盘符和分享会继续在后台运行。单击托盘图标可恢复窗口，右键可管理连接。选择「退出 RLink」会先卸载盘符，再停止分享。

「开机自启动」默认关闭。在设置中开启后，登录 Windows 时 RLink 会在托盘运行。希望自动恢复的连接还需分别勾选「随 RLink 启动」。程序会先启动本地分享，再挂载远程盘符。

## 检查更新

RLink 默认在每次启动时通过 [GitHub Releases](https://github.com/Colzry/RLink/releases) 在后台检查一次更新，登录后从托盘启动时也会检查。关闭「设置 → 启动时自动检查更新」后，程序下次启动时会跳过检查。你仍可随时点击「检查更新」。

发现新的正式版后，主窗口和托盘菜单会显示提示。点击「查看新版」即可在浏览器中打开发布页，由你决定是否下载和安装。检查使用 GitHub 公开接口，不会发送已保存的连接信息或密码。

[![设置页中的启动时自动检查更新开关、手动检查按钮与 GitHub 仓库链接](docs/images/settings-zh.png)](docs/images/settings-zh.png)

## 缓存与故障处理

- 连接配置保存在 `%LOCALAPPDATA%\RLink\profiles.dat`，由 Windows DPAPI 为当前用户加密。语言偏好单独保存在 `language.txt`。文件内容缓存在 `mounts\` 下，按普通本地文件存储。
- WebDAV、FTP 和内置 SMB 挂载会在后台写回改动。卸载前请先关闭正在编辑的文件。上传失败时盘符会保留，可查看「运行日志」，解决问题后再次卸载。异常退出后，清理缓存前请先检查是否有未上传的文件。
- 其他设备修改了文件时，重新挂载即可刷新已缓存的目录。避免同时在多台设备编辑同一个文件。文件名需符合 Windows 命名规则。
- SMB 提示账号冲突时，可使用 Windows 已连接的账号，或开启「兼容模式」。只读 SMB 和非标准端口也会使用内置客户端。

## 从源码构建

RLink 使用 Rust 和 CPUI 开发。在 Windows x64 上安装稳定版 Rust MSVC 工具链、Visual Studio C++ 构建工具和 Windows SDK，在项目根目录用 PowerShell 执行以下命令。

```powershell
cargo run --locked
cargo test --locked --release
cargo clippy --locked --all-targets -- -D warnings
./scripts/package.ps1
```

打包脚本在 `dist\` 下生成上述三个文件。构建机首次缺少 WiX 3.14.1 时，脚本会下载并校验工具包。

<details>
<summary>盘符、托盘和视频播放测试</summary>

本机回环测试需要空闲盘符、NTFS、Node.js、npm 和 Go。把环境变量 `RLINK_FFMPEG` 设为 `ffmpeg.exe` 的绝对路径，即可测试 MP4 解码和跳转。托盘测试需要可交互的 Windows 桌面。

```powershell
./scripts/test-mounts.ps1
cargo test --locked --release --bin rlink -- --include-ignored --test-threads=1
```

若要对真实服务器进行只读播放测试，请在当前会话中设置 `RLINK_FFMPEG` 和相应的环境变量。

- WebDAV 使用 `RLINK_DAV_URL`、`RLINK_DAV_USER`、`RLINK_DAV_PASSWORD`。
- SMB 使用 `RLINK_SMB_HOST`、`RLINK_SMB_SHARE`、`RLINK_SMB_USER`、`RLINK_SMB_PASSWORD`，可选填 `RLINK_SMB_DOMAIN`。

只运行已配置服务的命令。默认分别选择根目录中最小的 MP4 和 MKV 文件。设置 `RLINK_ALL_VIDEOS=1` 可检查全部匹配文件。

```powershell
cargo test --locked --release --lib tests::live_video_playback -- --exact --ignored --test-threads=1
cargo test --locked --release --lib live_video_playback_smb -- --ignored --test-threads=1
```

</details>

<details>
<summary>重新生成文档图片</summary>

在 Windows 桌面环境中执行以下命令。CPUI 使用示例配置离屏渲染中英文界面，输出两倍分辨率的 PNG，无需连接服务器。

```powershell
$env:RLINK_DOC_IMAGES = "docs/images"
cargo test --locked --release --bin rlink render_readme -- --ignored --test-threads=1
Remove-Item Env:RLINK_DOC_IMAGES
```

</details>

## 鸣谢

感谢以下开源项目的作者和维护者。RLink 的窗口和控件使用 [CPUI](https://github.com/DEEIX-AI/cpui) 构建，本文档中的界面图片也由 CPUI 直接渲染。

| 用途 | 项目 |
| --- | --- |
| 桌面界面 | [CPUI](https://github.com/DEEIX-AI/cpui)、[Lucide](https://lucide.dev)、[rfd](https://github.com/PolyMeilex/rfd)、[clipboard-win](https://github.com/DoumanAsh/clipboard-win) |
| 盘符映射与云文件 | [windows-rs](https://github.com/microsoft/windows-rs)、[windows-sys](https://github.com/microsoft/windows-rs)、[cloud-filter](https://github.com/ho-229/cloud-filter-rs) |
| WebDAV 与 HTTP | [dav-server](https://github.com/messense/dav-server-rs)、[ureq](https://github.com/algesten/ureq)、[quick-xml](https://github.com/tafia/quick-xml)、[hyper](https://github.com/hyperium/hyper)、[hyper-util](https://github.com/hyperium/hyper-util) |
| SMB、FTP 与 FTPS | [smb-rs](https://github.com/afiffon/smb-rs)、[SuppaFTP](https://github.com/veeso/suppaftp) |
| 托盘、菜单与开机自启动 | [tray-icon](https://github.com/tauri-apps/tray-icon)、[muda](https://github.com/tauri-apps/muda)、[winreg](https://github.com/gentoo90/winreg-rs) |
| 异步任务与事件 | [Tokio](https://github.com/tokio-rs/tokio)、[async-channel](https://github.com/smol-rs/async-channel) |
| 构建与打包 | [Rust](https://www.rust-lang.org/)、[resvg](https://github.com/linebender/resvg)、[embed-resource](https://github.com/nabijaczleweli/rust-embed-resource)、[WiX Toolset](https://github.com/wixtoolset/wix3) |

<details>
<summary>其他依赖与测试工具</summary>

| 用途 | 项目 |
| --- | --- |
| 网络地址与编码 | [if-addrs](https://github.com/messense/if-addrs)、[url](https://github.com/servo/rust-url)、[percent-encoding](https://github.com/servo/rust-url)、[base64](https://github.com/marshallpierce/rust-base64)、[hex](https://github.com/KokaKiwi/rust-hex) |
| 配置、日志与版本检测 | [Serde](https://github.com/serde-rs/serde)、[serde_json](https://github.com/serde-rs/json)、[semver](https://github.com/dtolnay/semver)、[chrono](https://github.com/chronotope/chrono)、[anyhow](https://github.com/dtolnay/anyhow) |
| 随机数、摘要与比较 | [getrandom](https://github.com/rust-random/getrandom)、[sha2](https://github.com/RustCrypto/hashes)、[subtle](https://github.com/dalek-cryptography/subtle) |
| 临时文件与文档图片 | [tempfile](https://github.com/Stebalien/tempfile)、[png](https://github.com/image-rs/image-png) |
| 协议与播放测试 | [go-smb](https://github.com/jfjallid/go-smb)、[ftp-srv](https://www.npmjs.com/package/ftp-srv)、[FFmpeg](https://ffmpeg.org) |

完整依赖版本见 [Cargo.lock](https://github.com/Colzry/RLink/blob/main/Cargo.lock)。

</details>

## 许可

[MIT 许可证](LICENSE) · [第三方声明](https://github.com/Colzry/RLink/tree/main/licenses)
