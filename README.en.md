<div align="center">
  <img src="docs/images/logo.png" width="72" alt="RLink">
  <h1>RLink</h1>
  <p>Mount remote folders as Windows drives and share local folders over WebDAV.</p>
  <p>
    <a href="https://github.com/Colzry/RLink">GitHub</a> ·
    <a href="https://github.com/Colzry/RLink/releases">Releases</a> ·
    <a href="#quick-start">Quick start</a> ·
    <a href="#build-from-source">Build from source</a> ·
    <a href="README.md">简体中文</a>
  </p>
  <p>Windows 10 / 11 x64 · Rust · <a href="https://github.com/DEEIX-AI/cpui">CPUI</a> · <a href="LICENSE">MIT</a></p>
</div>

Open a video from your NAS in your usual player, browse a WebDAV library in File Explorer, or let another device read a folder on your PC. RLink keeps these connections in one window and in the Windows system tray.

[![All connections with saved WebDAV, SMB and local sharing profiles](docs/images/connections-en.png)](docs/images/connections-en.png)

Select **Mount** beside **Studio Library** to open it as `Z:\`. **Share** beside **Project Exports** starts a WebDAV server for that folder.

## Features

- **Windows drives.** Assign a drive letter to WebDAV, SMB, FTP or explicit FTPS. File Explorer opens the drive when it connects.
- **On-demand reads.** WebDAV, the built-in SMB client and FTP/FTPS servers with restart support can fetch just the part of a video your player requests.
- **Local sharing.** Choose a folder, listening address, port and credentials. Shares start in read-only mode by default.
- **Background connections.** Manage drives and shares from the tray. Choose which ones to restore when you sign in.
- **English and Simplified Chinese.** Switch the window and tray menu together in Settings.

## Quick start

### Install

For Windows 10 22H2 and Windows 11 x64, download a package from [GitHub Releases](https://github.com/Colzry/RLink/releases/latest) or [build from source](#build-from-source).

| File | When to use it |
| --- | --- |
| `RLink-0.1.0-x64-setup.exe` | The first screen shows the install folder. Edit the path or select **Browse**, then **Install**. |
| `RLink-0.1.0-x64.msi` | Open the same setup wizard with Windows Installer. |
| `RLink.exe` | Run the app without installing it. |

Both installers work offline and install for all users in `C:\Program Files\RLink` by default. Windows may ask for administrator approval. Selecting `D:\Apps` adds an `RLink` subfolder automatically. Selecting an existing `RLink` folder keeps that path. Clear **Create a desktop shortcut** to keep only the Start menu shortcut.

RLink uses Windows drive mapping and Cloud Files, with no additional mount driver to install. Cloud Files requires a local NTFS volume for `%LOCALAPPDATA%` and the Windows `CldFlt` service.

**Uninstalling RLink**  Wait for transfers to finish, then right-click the tray icon and choose **Quit RLink**. Run `Uninstall.exe` in the installation folder and confirm removal, or uninstall RLink from Apps in Windows Settings. Your saved connections are kept. For the portable edition, quit RLink and delete `RLink.exe`.

**Language** follows the Windows display language for your account. Chinese locales default to Simplified Chinese, all others to English. Choose **Settings → Language** to override this for both the window and tray menu.

### Mount a drive

1. Choose a protocol under **Quick add**, name your connection and pick a free drive letter.
2. Enter the server details below. Enable **Read only** if you only need to browse or play media.
3. Select **Test connection**, then **Save and mount**. File Explorer opens the drive automatically.

| Protocol | Example | Connection details |
| --- | --- | --- |
| WebDAV | `https://cloud.example.org/dav/` | Use the final URL. A separate port overrides the URL port. Leave it blank to use the URL or the HTTP/HTTPS default. |
| SMB | Server `nas.example.org`, share `Public/Photos` | Leave the share and subfolder blank to list disk shares under the drive. If the server disables enumeration, specify a share. Writable connections to a named share on port 445 use Windows mapping by default. |
| FTP / FTPS | Server `ftp.example.org`, folder `/media` | Leave the folder blank for the login directory. Enable **Explicit FTPS** if available. Plain FTP sends credentials and data unencrypted. |

Seeking needs HTTP Range on WebDAV or REST on FTP/FTPS. FTP servers without restart support require a full file download on first access. Player buffering and Explorer thumbnails can also trigger reads. Cached ranges are cleared on normal unmount.

### Share a folder over WebDAV

Choose **Local share**, browse to a folder and set a username and password. The password cannot be empty. We recommend a long, unique password. Keep **Read only** enabled unless the other device needs to change files.

- **This PC only** binds to `127.0.0.1`. For example, use `http://127.0.0.1:8080/` to try the share on the same computer.
- **Another device on your LAN** needs a private IPv4 address from the **Listen address** list. Choose **Check settings → Save and share**, then **Copy URL** and enter that URL in the other device’s WebDAV client.

The built-in server uses unencrypted HTTP. Use it only on a trusted network and avoid exposing it to the internet.

[![A read-only WebDAV share on 127.0.0.1, port 8080](docs/images/share-en.png)](docs/images/share-en.png)

## Keep connections running

Closing the window leaves drives and shares running in the system tray. Click the tray icon to reopen RLink or right-click to manage connections. **Quit RLink** unmounts drives before stopping shares.

**Start at sign-in** is off by default. Turn it on in Settings to launch RLink in the tray when you sign in. Enable **Start with RLink** separately on each connection you want to restore. RLink starts local shares first.

## Check for updates

By default, RLink checks [GitHub Releases](https://github.com/Colzry/RLink/releases) once in the background at launch, including when starting in the tray. Turn off **Settings → Check for updates at startup** to skip this request. **Check now** still works when automatic checks are off.

When a newer stable version is available, RLink shows it in the window and tray menu. **View release** opens the release page in your browser. You decide whether to download and install it. The check uses the public GitHub API without sending your saved connections or credentials.

[![Settings with startup update checks enabled and a link to the GitHub repository](docs/images/settings-en.png)](docs/images/settings-en.png)

## Files, cache and recovery

- Windows DPAPI protects saved connections in `%LOCALAPPDATA%\RLink\profiles.dat`. The interface preference lives in `language.txt`. Cached content under `mounts\` is stored as ordinary local files.
- For WebDAV, FTP and built-in SMB mounts, close editors before unmounting. If an upload fails, the drive stays mounted. Check **Activity log**, resolve the error and try again. After an unexpected shutdown, check the cache for unsent files before deleting anything.
- Remount a cached drive to see changes made on another device. Avoid concurrent edits to the same file. Windows filename restrictions apply.
- For SMB account conflicts, use the same account as the existing Windows connection or enable **Compatibility mode**. Read-only SMB mounts and custom ports also use the built-in client.

## Build from source

RLink is written in Rust with CPUI. On Windows x64, install the stable Rust MSVC toolchain, Visual Studio C++ Build Tools and the Windows SDK. Run these commands from the repository root in PowerShell.

```powershell
cargo run --locked
cargo test --locked --release
cargo clippy --locked --all-targets -- -D warnings
./scripts/package.ps1
```

The packaging script produces all three files in `dist\`. It downloads and verifies WiX 4.0.6 on the build machine if needed.

<details>
<summary>Drive, tray and playback tests</summary>

The loopback tests need a free drive letter, NTFS, Node.js, npm and Go. Set `RLINK_FFMPEG` to the full path of `ffmpeg.exe` to include MP4 decoding and seeking. Run tray tests in an interactive Windows session.

```powershell
./scripts/test-mounts.ps1
cargo test --locked --release --bin rlink -- --include-ignored --test-threads=1
```

For optional read-only playback tests, supply `RLINK_FFMPEG` and the relevant environment variables in your local session.

- WebDAV uses `RLINK_DAV_URL`, `RLINK_DAV_USER` and `RLINK_DAV_PASSWORD`.
- SMB uses `RLINK_SMB_HOST`, `RLINK_SMB_SHARE`, `RLINK_SMB_USER`, `RLINK_SMB_PASSWORD` and optionally `RLINK_SMB_DOMAIN`.

Run only the test for the service you configured. Each test selects the smallest MP4 and MKV in the root folder. Set `RLINK_ALL_VIDEOS=1` to check all matching files.

```powershell
cargo test --locked --release --lib tests::live_video_playback -- --exact --ignored --test-threads=1
cargo test --locked --release --lib live_video_playback_smb -- --ignored --test-threads=1
```

To measure seeks on the built-in SMB client, set `RLINK_SMB_VIDEO` to the path of a video of at least 128 MiB relative to the mount root. The test reads 4 MiB at six positions. With `RLINK_FFMPEG` set, it also decodes each timestamp twice and compares the first frames. Choose timestamps in seconds within the video duration.

```powershell
$env:RLINK_SMB_VIDEO = 'Movies/sample.mp4'
$env:RLINK_SMB_SEEKS = '900,3600,1500'
cargo test --locked --release --lib live_video_playback_seek_smb -- --ignored --nocapture --test-threads=1
```

</details>

<details>
<summary>Regenerate the screenshots</summary>

Run this in a Windows desktop session. CPUI renders both languages offscreen at 2× scale using sample profiles. No server connection is needed.

```powershell
$env:RLINK_DOC_IMAGES = "docs/images"
cargo test --locked --release --bin rlink render_readme -- --ignored --test-threads=1
Remove-Item Env:RLINK_DOC_IMAGES
```

</details>

## Acknowledgements

Thank you to the people who build and maintain these projects. [CPUI](https://github.com/DEEIX-AI/cpui) renders both the desktop interface and the screenshots in this guide.

| Used for | Projects |
| --- | --- |
| Desktop interface | [CPUI](https://github.com/DEEIX-AI/cpui), [Lucide](https://lucide.dev), [rfd](https://github.com/PolyMeilex/rfd), [clipboard-win](https://github.com/DoumanAsh/clipboard-win) |
| Drive mapping and Cloud Files | [windows-rs](https://github.com/microsoft/windows-rs), [windows-sys](https://github.com/microsoft/windows-rs), [cloud-filter](https://github.com/ho-229/cloud-filter-rs) |
| WebDAV and HTTP | [dav-server](https://github.com/messense/dav-server-rs), [ureq](https://github.com/algesten/ureq), [quick-xml](https://github.com/tafia/quick-xml), [hyper](https://github.com/hyperium/hyper), [hyper-util](https://github.com/hyperium/hyper-util) |
| SMB, FTP and FTPS | [smb-rs](https://github.com/afiffon/smb-rs), [SuppaFTP](https://github.com/veeso/suppaftp) |
| Tray, menus and sign-in | [tray-icon](https://github.com/tauri-apps/tray-icon), [muda](https://github.com/tauri-apps/muda), [winreg](https://github.com/gentoo90/winreg-rs) |
| Async tasks and events | [Rayon](https://github.com/rayon-rs/rayon), [Tokio](https://github.com/tokio-rs/tokio), [async-channel](https://github.com/smol-rs/async-channel) |
| Build and packaging | [Rust](https://www.rust-lang.org/), [resvg](https://github.com/linebender/resvg), [embed-resource](https://github.com/nabijaczleweli/rust-embed-resource), [WiX Toolset](https://github.com/wixtoolset/wix) |

<details>
<summary>Additional libraries and test tools</summary>

| Used for | Projects |
| --- | --- |
| Addresses and encoding | [if-addrs](https://github.com/messense/if-addrs), [url](https://github.com/servo/rust-url), [percent-encoding](https://github.com/servo/rust-url), [base64](https://github.com/marshallpierce/rust-base64), [hex](https://github.com/KokaKiwi/rust-hex) |
| Settings, logs and version checks | [Serde](https://github.com/serde-rs/serde), [serde_json](https://github.com/serde-rs/json), [semver](https://github.com/dtolnay/semver), [chrono](https://github.com/chronotope/chrono), [anyhow](https://github.com/dtolnay/anyhow) |
| Randomness, hashing and comparison | [getrandom](https://github.com/rust-random/getrandom), [sha2](https://github.com/RustCrypto/hashes), [subtle](https://github.com/dalek-cryptography/subtle) |
| Temporary files and documentation | [tempfile](https://github.com/Stebalien/tempfile), [png](https://github.com/image-rs/image-png) |
| Protocol and playback tests | [go-smb](https://github.com/jfjallid/go-smb), [ftp-srv](https://www.npmjs.com/package/ftp-srv), [FFmpeg](https://ffmpeg.org) |

For exact dependency versions, see [Cargo.lock](https://github.com/Colzry/RLink/blob/main/Cargo.lock).

</details>

## License

[MIT](LICENSE) · [Third-party notices](https://github.com/Colzry/RLink/tree/main/licenses)
