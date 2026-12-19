# RLink

Windows x64 远程文件挂载与本地 WebDAV 分享工具。界面和会话管理使用 Rust 与 gpui-kit 1.0，协议与文件系统操作由独立的 rclone 1.76.1 进程执行。

## 直接使用

解压 `dist/RLink-windows-x64.zip`，或直接打开 `dist/RLink/RLink.exe`。请将 `rclone.exe` 保留在程序旁。挂载盘符需要 [WinFsp](https://winfsp.dev/rel/)，本地分享不需要该驱动。建议在使用文件资源管理器的同一 Windows 用户会话中运行 RLink。

### 系统托盘与开机自启动

- 点击关闭按钮或按 Alt+F4，主窗口会隐藏到系统托盘，挂载和分享继续运行。单击托盘图标或再次运行 `RLink.exe` 可以恢复主窗口。
- 右键单击图标即可查看每个连接的状态，挂载或卸载盘符、启动或停止分享、打开目录、复制分享地址，以及编辑已断开的连接。也可选择“全部断开”，保留程序在后台运行。
- “开机自启动”默认关闭。在“设置”页或托盘菜单中开启后，当前用户登录 Windows 时将以 `RLink.exe --tray` 启动。该开关使用 [Windows 当前用户的 Run 启动项](https://learn.microsoft.com/en-us/windows/win32/setupapi/run-and-runonce-registry-keys)。移动程序前请先关闭开关，在新位置重新开启。
- 每条连接的“随 RLink 启动”单独控制自动连接。程序先启动已勾选的分享，再挂载已勾选的远程盘符。要完全退出，请在托盘菜单或“设置”页选择“退出 RLink”。断开时先卸载盘符，再停止分享。

### 挂载远程目录

1. 选择 WebDAV、SMB 或 FTP，设置名称和空闲盘符。
2. 填写下表中的地址与凭据。使用“测试连接”验证服务器和目录。
3. 选择“保存并挂载”。挂载成功后，点击“打开”或在“此电脑”中访问盘符。“仅保存”会将连接留到下次手动启动。
4. 请先保存并关闭远程文件，再点击“卸载”。未完成的上传会阻止正常卸载，请等待后重试。若长期无法完成，请检查网络和远端写权限，保留本地缓存以便恢复。

| 类型 | 地址示例 | 注意事项 |
| --- | --- | --- |
| WebDAV | `https://nas.example.com/dav/` | 使用服务器提供的完整目录地址。支持匿名访问或单独填写用户名和密码，不接受地址中的凭据、查询串或片段。 |
| SMB | 主机 `192.168.1.20`，共享名 `Public/Photos` | 默认端口 445，可填写域。仅在服务端无法重命名上传临时文件时启用“直接写入”。中断时可能留下不完整的文件。 |
| FTP | 主机 `ftp.example.com`，目录 `/photos` | 默认端口 21，留空目录使用登录目录。普通 FTP 明文传输，支持显式 FTPS。匿名登录可填 `anonymous`。 |

**WebDAV 端口**可以独立填写。例如，地址填 `https://nas.example.com/dav/`，端口填 `8443`。也可直接粘贴 `https://nas.example.com:8443/dav/`。两处同时填写时，端口框优先。两处都没有端口时，HTTP 默认使用 80，HTTPS 默认使用 443。旧配置中的自定义端口会在编辑时自动回填。

### 分享本地文件夹

1. 点击“本地分享”，浏览选择专用文件夹，填写独立用户名和至少 8 位的密码。
2. 默认仅允许本机访问且只读。选择具体局域网 IPv4 地址后，其他设备可以尝试连接该网卡的指定端口。默认从 8080 开始，可修改。RLink 不会自动放行防火墙端口。
3. “检查配置”验证文件夹和端口。“保存并分享”启动服务，点击“复制地址”，将地址与凭据分别填入 WebDAV 客户端。
4. 关闭只读后，客户端可修改和删除分享目录内的文件。结束后点击“停止”。移除配置不会删除分享目录或远程文件。

**本地分享使用 HTTP 和账号密码验证，传输没有 TLS 加密。** 请只在可信网络使用，避免直接暴露到公网。不要分享包含密码、缓存或其他敏感资料的目录。网卡地址变化后请重新选择地址。

## 数据与排查

- 配置文件位于 `%LOCALAPPDATA%\RLink\profiles.dat`，整体使用 Windows 当前账户 DPAPI 加密。应用以临时文件写入后替换。换账户后不能直接复用该文件。
- 挂载写入缓存位于 `%LOCALAPPDATA%\RLink\cache`，按连接隔离，缓存文件未额外加密。写入通常在关闭文件后延迟约 1 秒上传。目录列表可能短暂滞后。
- “运行日志”保留本次运行最近 250 条记录。“设置”页可检查组件位置和打开数据目录。状态表示本机进程和盘符的运行情况，网络中断时远端可能暂时不可读写。
- 进程通过随机口令保护的本机回环端口接受状态查询及退出请求。程序使用 Windows 作业对象管理子进程，不会修改用户已有的 rclone 配置。
- 仅支持同时启动一个实例。端口、盘符已被占用时请停止冲突的连接或改用其他值。局域网设备连接失败时，请检查网卡地址、端口和 Windows 防火墙策略。

## 从源码构建

使用 Windows x64、Rust stable MSVC、Visual Studio C++ 生成工具及 Windows SDK。在项目根目录打开 PowerShell。首次运行安装脚本会下载并校验指定版本的 rclone，使用 `-InstallWinFsp` 参数可通过 winget 安装驱动。

```powershell
.\scripts\setup.ps1
cargo run --locked
.\scripts\package.ps1
```

发布脚本生成 `dist/RLink/` 和 ZIP。第三方组件采用各自的许可证，见 `licenses/`、[gpui-kit](https://github.com/longbridge/gpui-kit)、[rclone](https://rclone.org/) 和 Cargo.lock。

## 测试

```powershell
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo test --locked --bin rlink -- --include-ignored --test-threads=1
.\scripts\test-mounts.ps1
```

托盘测试需要交互式 Windows 桌面，只验证菜单命令分发，不修改系统启动项。最后一项需要 WinFsp、一个空闲盘符和 Go 工具链。它会构建仅用于测试的 go-smb2 服务程序，使用临时目录与回环地址串行验证 WebDAV、SMB、FTP 的实际挂载、读写和卸载。SMB 测试服务采用直接写入模式。测试不需要真实 NAS 或外部服务器账号。
