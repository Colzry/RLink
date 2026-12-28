<div align="center">
  <img src="docs/images/logo.png" width="72" alt="RLink">
  <h1>RLink</h1>
  <p>把远程文件夹挂载为本地盘符或目录，也能通过 WebDAV 分享本地文件夹。</p>
  <p>
    <a href="https://github.com/Colzry/RLink">GitHub</a> ·
    <a href="https://github.com/Colzry/RLink/releases">版本发布</a> ·
    <a href="#快速上手">快速上手</a> ·
    <a href="#从源码构建">从源码构建</a> ·
    <a href="README.en.md">English</a>
  </p>
  <p>Windows 10 / 11 x64 · Linux · macOS（实验性） · Rust · <a href="https://github.com/DEEIX-AI/cpui">CPUI</a> · <a href="LICENSE">MIT</a></p>
</div>

用常用播放器打开 NAS 上的视频，在资源管理器中浏览 WebDAV 文件，或让另一台设备读取电脑上的文件夹。RLink 把这些连接集中在主窗口和系统托盘中。

[![全部连接页面列出 WebDAV、SMB 和本地分享三项示例配置](docs/images/connections-zh.png)](docs/images/connections-zh.png)

上图以 Windows 为例。点击 **Studio Library** 右侧的「挂载」，即可在资源管理器中打开 `Z:\`。点击 **Project Exports** 右侧的「分享」，即可为这个文件夹启动 WebDAV 服务。

## 主要功能

- **挂载远程目录。** 将 WebDAV、OpenList（网盘聚合）、SMB、NFS（NFSv3）、FTP / 显式 FTPS、SFTP 或 UPnP/DLNA（只读）挂载为 Windows 盘符、Linux 或 macOS 目录，连接成功后自动打开文件管理器。
- **按需读取与大视频优化。** WebDAV / OpenList / DLNA 支持跨源 302 直链重定向（自动剥离凭据）、短时直链缓存与顺序播放自适应大窗口（`512 KiB → 2 MiB → 4 MiB`）+ 块级校验批处理；内置 SMB、NFS 与 SFTP 原生支持按偏移读取，FTP/FTPS 支持断点续传时按需读取片段。
- **局域网设备扫描。** SMB 支持 mDNS、TCP 445 与 NetBIOS 自动扫描，UPnP/DLNA 支持 SSDP 局域网发现，选中设备即可一键回填连接信息。
- **本地分享。** 自行选择文件夹、监听地址、端口和登录凭据，默认只读。
- **后台运行。** 从托盘管理挂载和分享，按连接选择登录后自动恢复的项目。
- **18 种界面语言。** 默认跟随系统语言，支持在设置中通过下拉列表切换简繁中文、英语、日语、韩语、德语、西班牙语、法语、葡萄牙语、意大利语、俄语、阿拉伯语、印地语、印尼语、泰语、越南语、荷兰语和波兰语，主窗口和托盘菜单同步生效。

## v0.2.0 更新

新增 OpenList 网盘聚合挂载（含 302 直链缓存与自适应大窗口优化）、纯 Rust NFSv3 与只读 UPnP/DLNA 支持，新增 SMB 与 DLNA 局域网扫描，并将气泡提示改为顶部居中、优化多项表单交互与全部 18 种语言文案。

[下载 v0.2.0](https://github.com/Colzry/RLink/releases/tag/v0.2.0) · [完整更新日志](docs/releases/v0.2.0.md)

## 快速上手

### Windows 安装

适用于 Windows 10 22H2 和 Windows 11 x64。

| 文件 | 适用场景 |
| --- | --- |
| `RLink-0.2.0-x64-setup.exe` | 首页直接显示安装目录。可编辑路径或点击 **Browse** 选择文件夹，再点击 **Install** |
| `RLink-0.2.0-x64.msi` | 通过 Windows Installer 打开相同的安装向导 |
| `RLink.exe` | 免安装，直接运行 |

两个安装包均可离线使用，默认安装到 `C:\Program Files\RLink`，供所有用户使用。安装时可能需要管理员确认。选择 `D:\Apps` 后，向导会自动补上 `RLink`，已有同名目录时不会重复添加。默认创建开始菜单和桌面快捷方式，取消勾选 **Create a desktop shortcut** 即可跳过桌面快捷方式。

RLink 使用 Windows 自带的盘符映射和云文件功能，无需安装额外挂载驱动。使用云文件功能时，`%LOCALAPPDATA%` 所在的本地磁盘需使用 NTFS，且系统的 `CldFlt` 服务应可用。

**卸载程序**　等文件传输结束后，在系统托盘右键选择「退出 RLink」。双击安装目录中的 `Uninstall.exe`，按提示确认卸载。也可以在 Windows 设置的「应用」中卸载 RLink。连接配置会保留。免安装版退出后删除 `RLink.exe` 即可。

### Linux 与 macOS

Linux 和 macOS 使用内置协议客户端，通过 FUSE 挂载远程目录。

- **Linux x86_64**　Debian / Ubuntu 选择 `.deb`，Fedora 选择 `.rpm`。使用 `.AppImage` 前请先赋予可执行权限。
- **macOS**　Apple 芯片选择 `arm64.dmg`，Intel 选择 `x86_64.dmg`。应用采用临时签名，未经 Apple 公证。

| 平台 | 运行条件 | 测试情况 |
| --- | --- | --- |
| Linux | 图形桌面、FUSE 3、可访问的 `/dev/fuse`、`xdg-open` 和字体。系统托盘需支持 StatusNotifierItem | 在 x86_64 Linux 虚拟机中验证了三种协议的挂载和读写、本地分享与离屏渲染 |
| macOS 13+ | 安装并按提示启用 [macFUSE](https://macfuse.github.io/)，保存连接时允许 RLink 访问钥匙串 | Apple 芯片和 Intel 的 DMG 均已通过镜像、签名和架构检查，待实机验证挂载 |

挂载时可保留自动生成的目录（如 `~/RLink/Mount-1`），或选择空目录。手动输入时请用绝对路径。挂载目录不能相互嵌套。正常卸载时，仅清理本次自动创建的空挂载点。Linux 桌面没有可用托盘时，关闭窗口将走退出流程。登录启动分别使用 XDG Autostart 和 LaunchAgent。

**界面语言**默认跟随系统显示语言，支持简繁中文、英语、日语、韩语、德语、西班牙语、法语、葡萄牙语、意大利语、俄语、阿拉伯语、印地语、印尼语、泰语、越南语、荷兰语和波兰语共 18 种语言。可在「设置 → 界面语言」下拉列表中切换，主窗口与托盘菜单会记住手动选择。

### 挂载远程目录

1. 在「快速添加」中选择协议，填写连接名称，选择空闲盘符或挂载目录。
2. 参考下表填写服务器信息。如果只需浏览文件或播放视频，可以开启「只读」。
3. 点击「测试连接」，成功后选择「保存并挂载」。文件管理器会自动打开挂载位置。

| 协议 | 填写示例 | 说明 |
| --- | --- | --- |
| WebDAV | `https://cloud.example.org/dav/` | 填写最终服务地址。单独填写的端口优先，留空则沿用地址中的端口或 HTTP/HTTPS 默认端口。支持跨源 302 直链重定向（不向第三方域名泄露认证头）。 |
| OpenList | 托管模式（默认 `127.0.0.1:5244`）或外部地址 `https://pan.example.com` | **托管模式**按需从官方 GitHub Releases 下载并校验未修改的 OpenList 程序，自动初始化仅监听本机 `127.0.0.1` 的实例。可先在表单顶部提示引导下点击「管理网盘」打开后台添加夸克、阿里云盘、115、百度网盘、OneDrive 等，再保存并挂载；编辑态可点击「停止 OpenList」关闭，卸载全部托管连接或退出 RLink 时也会自动停止。**外部模式**直接填入服务地址并自动补全 `/dav/`（支持 302 直链）。 |
| SMB | 服务器 `nas.example.org`，共享名 `Public/Photos` | 可点击「扫描局域网」自动发现附近 SMB 设备（mDNS + 445 + NetBIOS）。共享名和子目录可留空，留空时列出服务器公开的磁盘共享。Windows 指定共享时，445 端口的可写连接默认由 Windows 映射。 |
| NFS | 服务器 `nas.example.org`，端口 `2049`，导出路径 `/volume1/media` | 内置纯 Rust NFSv3 客户端，支持端口映射 `111` 与自定义 NFS 端口；`UID:GID` 留空时默认使用 `1000:1000`。 |
| FTP / FTPS | 服务器 `ftp.example.org`，远程目录 `/media` | 目录留空时使用登录目录。普通 FTP 明文传输账号和数据，服务器支持时建议开启「显式 FTPS」。 |
| SFTP | 服务器 `nas.example.org`，端口 `22`，远程目录 `/srv/media` | 目录留空时使用登录目录。支持密码（含 `keyboard-interactive` 回退）或私钥文件（可选口令）登录。首次连接自动记录服务器指纹，变更时拒绝连接，可在编辑连接中清除。 |
| UPnP/DLNA | 设备描述 URL `http://192.168.1.10:8200/rootDesc.xml` | 可点击「扫描局域网」通过 SSDP 自动发现媒体服务器，也可手动粘贴描述 XML 地址。强制只读挂载，复用自适应大窗口读取视频流。 |

跳转播放需要 WebDAV / OpenList / DLNA 服务端支持 HTTP Range，或 FTP/FTPS 服务端支持 REST；内置 SMB、NFS 和 SFTP 原生支持按偏移读取。若 FTP 服务端不支持断点读取，首次访问会完整缓存文件。播放器的预读、资源管理器生成缩略图等操作也会触发读取。Windows 云文件的已读片段保留在本地，正常卸载后清理。

### 通过 WebDAV 分享本地文件夹

选择「本地分享」，浏览并选定文件夹，设置用户名和密码。分享密码不能为空，建议使用较长的独立密码。若对方只需查看或下载，保留默认的「只读」即可。

- **只在本机使用**时，监听地址选择 `127.0.0.1`。例如，端口设为 `8080` 后，可在本机通过 `http://127.0.0.1:8080/` 访问。
- **供局域网内其他设备访问**时，在「监听地址」中选择本机的局域网 IPv4 地址。依次点击「检查配置」和「保存并分享」，然后「复制地址」，将其填入另一台设备的 WebDAV 客户端。

内置服务使用未加密的 HTTP。请仅在可信网络内分享，避免直接暴露到公网。

[![本地分享示例，监听 127.0.0.1 的 8080 端口，启用只读](docs/images/share-zh.png)](docs/images/share-zh.png)

## 托盘和自动连接

托盘可用时，关闭窗口后挂载和分享会继续在后台运行。单击托盘图标可恢复窗口，右键可管理连接。选择「退出 RLink」会先卸载远程目录，再停止分享。

「开机自启动」默认关闭。在设置中开启后，登录 Windows 时 RLink 会在托盘运行。希望自动恢复的连接还需分别勾选「随 RLink 启动」。程序会先启动本地分享，再挂载远程盘符。

## 检查更新

RLink 默认在每次启动时通过 [GitHub Releases](https://github.com/Colzry/RLink/releases) 在后台检查一次更新，登录后从托盘启动时也会检查。关闭「设置 → 启动时自动检查更新」后，程序下次启动时会跳过检查。你仍可随时点击「检查更新」。

发现新的正式版后，主窗口和托盘菜单会显示提示。点击 **「下载并安装」** 即可在应用内下载当前平台对应的安装包（Windows 安装版使用 `.msi`、免安装版直接替换 `RLink.exe`；Linux 支持 `AppImage`、`.deb`、`.rpm`；macOS 支持 `.dmg`）。仅允许 HTTPS 访问 GitHub 官方下载域名，并强制校验 SHA-256，校验通过后自动安装并重启。有活跃挂载或分享时会先提示卸载并刷新上传队列；若下载或自动安装失败，可点击 **「查看新版」** 前往发布页手动下载。检查使用 GitHub 公开接口，不会发送已保存的连接信息或密码。

[![设置页中的启动时自动检查更新开关、手动检查按钮与 GitHub 仓库链接](docs/images/settings-zh.png)](docs/images/settings-zh.png)

## 缓存与故障处理

Linux 默认数据目录为 `~/.local/share/rlink`，也支持 `$XDG_DATA_HOME/rlink`。macOS 使用 `~/Library/Application Support/RLink`。macOS 使用系统钥匙串保存配置加密密钥。编辑文件时会在 `mounts/` 下暂存未加密的内容，同步或关闭文件时上传。剩余空间按暂存盘计算，远端配额以服务器为准。上传失败时请恢复网络后重试卸载，清理暂存目录前请先检查未上传内容。重命名不会覆盖同名目标，部分编辑器的替换保存可能需要改用另存为。

Linux 默认使用本地随机密钥加密连接配置。首次保存时，RLink 在数据目录中创建仅当前用户可读写的 `profiles.key`（权限 `0600`）。请妥善备份密钥和 `profiles.dat`，同时拿到这两个文件的程序可以解密密码。密钥丢失后无法恢复已保存的连接。

如需由系统保管密钥，在「设置 → 本地数据」开启「使用系统密钥环」，需要桌面提供 Secret Service。切换成功后，RLink 会用密钥环中的密钥重新加密配置并移除本地密钥文件。旧版配置在首次启动时自动迁移到本地模式，可能需要解锁一次原密钥环。取消解锁会保留原配置。

**Windows**

- 连接配置保存在 `%LOCALAPPDATA%\RLink\profiles.dat`，由 Windows DPAPI 为当前用户加密。语言偏好单独保存在 `language.txt`，SFTP 主机指纹保存在 `known_hosts.json`，按需下载的 OpenList 程序与数据位于 `openlist\`（运行日志在 `openlist\openlist.log`）。文件内容缓存在 `mounts\` 下，按普通本地文件存储。
- WebDAV、FTP、SFTP 和内置 SMB 挂载会在后台写回改动。卸载前请先关闭正在编辑的文件。上传失败时盘符会保留，可查看「运行日志」，解决问题后再次卸载。异常退出后，清理缓存前请先检查是否有未上传的文件。
- 其他设备修改了文件时，重新挂载即可刷新已缓存的目录。避免同时在多台设备编辑同一个文件。文件名需符合 Windows 命名规则。
- SMB 提示账号冲突时，可使用 Windows 已连接的账号，或开启「兼容模式」。只读 SMB 和非标准端口也会使用内置客户端。

## 从源码构建

### Linux

使用稳定版 Rust。在 Debian / Ubuntu 桌面上可用以下命令安装依赖并打包。仅在迁移旧配置或启用系统密钥环时需要 Secret Service。脚本在 `dist/` 生成 x86_64 的 DEB、RPM 和 AppImage。Debian 和 Ubuntu 使用 DEB，Fedora 使用 RPM。AppImage 免安装，首次使用可执行 `chmod +x dist/*.AppImage`，再以普通用户身份运行。

```sh
sudo apt install build-essential pkg-config libssl-dev fuse3 xdg-utils xdg-desktop-portal gnome-keyring fonts-dejavu-core fonts-noto-cjk rpm cpio squashfs-tools desktop-file-utils curl
sh scripts/package-linux.sh
```

### macOS

安装 Xcode 命令行工具、稳定版 Rust、pkg-config 和 macFUSE。以下脚本生成当前架构的 `dist/RLink-*-macos-*.dmg`，默认使用本地临时签名，未做 Apple 公证。将 RLink 拖到「应用程序」后再设置登录启动。

```sh
export PKG_CONFIG_PATH="/usr/local/lib/pkgconfig:${PKG_CONFIG_PATH:-}"
pkg-config --modversion fuse
sh scripts/package-macos.sh
```

两个平台均可用 `cargo run --locked --release --bin rlink` 启动，使用 `cargo test --locked --release` 运行常规测试。安装 Go、Node.js 和 npm 后运行 `sh scripts/test-mounts.sh`，即可用临时目录和本机回环服务测试 WebDAV、SMB、FTP 的真实挂载。需要当前用户有挂载权限。

### Windows

RLink 使用 Rust 和 CPUI 开发。在 Windows x64 上安装稳定版 Rust MSVC 工具链、Visual Studio C++ 构建工具和 Windows SDK，在项目根目录用 PowerShell 执行以下命令。

```powershell
cargo run --locked
cargo test --locked --release
cargo clippy --locked --all-targets -- -D warnings
./scripts/package.ps1
```

打包脚本在 `dist\` 下生成上述三个文件。构建机首次缺少 WiX 4.0.6 时，脚本会下载并校验工具包。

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

要测量内置 SMB 的跳转速度，请将 `RLINK_SMB_VIDEO` 设为挂载根目录下的视频相对路径（至少 128 MiB）。测试会在六个位置各读取 4 MiB。若已设置 `RLINK_FFMPEG`，还会在指定时间点分别解码两次并比较首帧。请将示例中的秒数改为片长范围内的时间点。

```powershell
$env:RLINK_SMB_VIDEO = 'Movies/sample.mp4'
$env:RLINK_SMB_SEEKS = '900,3600,1500'
cargo test --locked --release --lib live_video_playback_seek_smb -- --ignored --nocapture --test-threads=1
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
| Linux 与 macOS 集成 | [fuser](https://github.com/cberner/fuser)、[macFUSE](https://macfuse.github.io/)、[ksni](https://github.com/iovxw/ksni)、[arboard](https://github.com/1Password/arboard)、[keyring](https://crates.io/crates/keyring)、[RustCrypto](https://github.com/RustCrypto/AEADs)、[rustix](https://github.com/bytecodealliance/rustix)、[sys-locale](https://crates.io/crates/sys-locale) |
| 盘符映射与云文件 | [windows-rs](https://github.com/microsoft/windows-rs)、[windows-sys](https://github.com/microsoft/windows-rs)、[cloud-filter](https://github.com/ho-229/cloud-filter-rs) |
| WebDAV 与 HTTP | [dav-server](https://github.com/messense/dav-server-rs)、[ureq](https://github.com/algesten/ureq)、[quick-xml](https://github.com/tafia/quick-xml)、[hyper](https://github.com/hyperium/hyper)、[hyper-util](https://github.com/hyperium/hyper-util) |
| SMB、NFS、FTP、FTPS 与 SFTP | [smb-rs](https://github.com/afiffon/smb-rs)、[nfs3_client](https://github.com/Vaiz/nfs3)、[SuppaFTP](https://github.com/veeso/suppaftp)、[russh](https://github.com/warp-tech/russh)、[russh-sftp](https://github.com/AspectUnk/russh-sftp) |
| 托盘、菜单与开机自启动 | [tray-icon](https://github.com/tauri-apps/tray-icon)、[muda](https://github.com/tauri-apps/muda)、[winreg](https://github.com/gentoo90/winreg-rs) |
| 异步任务与事件 | [Rayon](https://github.com/rayon-rs/rayon)、[Tokio](https://github.com/tokio-rs/tokio)、[async-channel](https://github.com/smol-rs/async-channel) |
| 外部网盘聚合 | [OpenList](https://github.com/OpenListTeam/OpenList)（独立第三方项目，AGPL-3.0；RLink 不包含也不再分发其源码或程序） |
| 构建与打包 | [Rust](https://www.rust-lang.org/)、[resvg](https://github.com/linebender/resvg)、[embed-resource](https://github.com/nabijaczleweli/rust-embed-resource)、[WiX Toolset](https://github.com/wixtoolset/wix) |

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
