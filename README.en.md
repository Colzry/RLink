<div align="center">
  <img src="docs/images/logo.png" width="72" alt="RLink">
  <h1>RLink</h1>
  <p>Mount remote folders as local drives or directories and share local folders over WebDAV.</p>
  <p>
    <a href="https://github.com/Colzry/RLink">GitHub</a> ·
    <a href="https://github.com/Colzry/RLink/releases">Releases</a> ·
    <a href="#quick-start">Quick start</a> ·
    <a href="#build-from-source">Build from source</a> ·
    <a href="README.md">简体中文</a>
  </p>
  <p>Windows 10 / 11 x64 · Linux · macOS (experimental) · Rust · <a href="https://github.com/DEEIX-AI/cpui">CPUI</a> · <a href="LICENSE">MIT</a></p>
</div>

Open a video from your NAS in your usual player, browse a WebDAV library in File Explorer, or let another device read a folder on your PC. RLink keeps these connections in one window and in the system tray.

[![All connections with saved WebDAV, SMB and local sharing profiles](docs/images/connections-en.png)](docs/images/connections-en.png)

In this Windows example, select **Mount** beside **Studio Library** to open it as `Z:\`. **Share** beside **Project Exports** starts a WebDAV server for that folder.

## Features

- **Remote mounts.** Connect WebDAV, OpenList (cloud drives), SMB, NFS (NFSv3), FTP / explicit FTPS, SFTP or UPnP/DLNA (read-only) to a Windows drive letter or an empty directory on Linux and macOS. Your file manager opens the mount automatically.
- **On-demand reads & streaming optimizations.** WebDAV, OpenList and DLNA follow cross-origin 302 redirects without leaking credentials, cache final `GET` redirect targets briefly, ramp sequential reads from `512 KiB → 2 MiB → 4 MiB`, and batch `validate_data` calls. Built-in SMB, NFS and SFTP natively support offset reads, and FTP/FTPS servers with restart support fetch ranges on demand.
- **LAN discovery.** Scan local SMB servers (mDNS, TCP 445, NetBIOS) and UPnP/DLNA media servers (SSDP) straight from the editor to fill connection settings in one click.
- **Local sharing.** Choose a folder, listening address, port and credentials. Shares start in read-only mode by default.
- **Background connections.** Manage drives and shares from the tray. Choose which ones to restore when you sign in.
- **18 interface languages.** Defaults to your system language and lets you switch via a dropdown in Settings across Simplified & Traditional Chinese, English, Japanese, Korean, German, Spanish, French, Portuguese, Italian, Russian, Arabic, Hindi, Indonesian, Thai, Vietnamese, Dutch and Polish. The window and tray menu update together.

## What's new in v0.2.0

Adds OpenList cloud-drive mounting (with 302 redirect caching and adaptive read-ahead), pure-Rust NFSv3 and read-only UPnP/DLNA support, LAN discovery for SMB and DLNA servers, top-center toast notifications, and UI polish across all 18 interface languages.

[Download v0.2.0](https://github.com/Colzry/RLink/releases/tag/v0.2.0) · [Release notes](docs/releases/v0.2.0.md#english)

## Quick start

### Windows installation

RLink supports Windows 10 22H2 and Windows 11 x64.

| File | When to use it |
| --- | --- |
| `RLink-0.2.0-x64-setup.exe` | The first screen shows the install folder. Edit the path or select **Browse**, then **Install**. |
| `RLink-0.2.0-x64.msi` | Open the same setup wizard with Windows Installer. |
| `RLink.exe` | Run the app without installing it. |

Both installers work offline and install for all users in `C:\Program Files\RLink` by default. Windows may ask for administrator approval. Selecting `D:\Apps` adds an `RLink` subfolder automatically. Selecting an existing `RLink` folder keeps that path. Clear **Create a desktop shortcut** to keep only the Start menu shortcut.

RLink uses Windows drive mapping and Cloud Files, with no additional mount driver to install. Cloud Files requires a local NTFS volume for `%LOCALAPPDATA%` and the Windows `CldFlt` service.

**Uninstalling RLink**  Wait for transfers to finish, then right-click the tray icon and choose **Quit RLink**. Run `Uninstall.exe` in the installation folder and confirm removal, or uninstall RLink from Apps in Windows Settings. Your saved connections are kept. For the portable edition, quit RLink and delete `RLink.exe`.

### Linux and macOS

Linux and macOS use built-in protocol clients and FUSE to mount remote folders.

- **Linux x86_64** users can choose `.deb` for Debian or Ubuntu, `.rpm` for Fedora, or a portable `.AppImage`. Make the AppImage executable before launching it.
- **macOS** users should choose `arm64.dmg` for Apple silicon or `x86_64.dmg` for Intel. The app is ad hoc signed and has no Apple notarization.

| Platform | Requirements | Verification |
| --- | --- | --- |
| Linux | A graphical desktop, FUSE 3, access to `/dev/fuse`, `xdg-open` and fonts. Tray integration requires a StatusNotifierItem host. | Tested mounting, seeking and writing with all three protocols, WebDAV sharing and offscreen rendering on an x86_64 Linux VM. |
| macOS 13+ | Install and enable [macFUSE](https://macfuse.github.io/). Allow RLink to use Keychain when saving connections. | Both DMGs passed image, signature and architecture checks. Mounting on a Mac is pending. |

Keep the suggested directory (such as `~/RLink/Mount-1`) or choose an empty folder. Enter an absolute path when typing it manually. Avoid nested mounts. RLink removes only empty mount points it created when unmounting. Linux desktops without a tray use the quit flow when closing the window. Start at sign-in uses XDG Autostart on Linux and a LaunchAgent on macOS.

**Language** follows your system display language across 18 supported locales: Simplified & Traditional Chinese, English, Japanese, Korean, German, Spanish, French, Portuguese, Italian, Russian, Arabic, Hindi, Indonesian, Thai, Vietnamese, Dutch and Polish. Choose **Settings → Language** to switch via the dropdown for both the window and tray menu.

### Mount a remote folder

1. Choose a protocol under **Quick add**, name your connection and pick a free drive letter or an empty folder.
2. Enter the server details below. Enable **Read only** if you only need to browse or play media.
3. Select **Test connection**, then **Save and mount**. Your file manager opens the mount automatically.

| Protocol | Example | Connection details |
| --- | --- | --- |
| WebDAV | `https://cloud.example.org/dav/` | Use the final URL. A separate port overrides the URL port. Leave it blank to use the URL or the HTTP/HTTPS default. Follows cross-origin 302 redirects without leaking credentials to third-party hosts. |
| OpenList | Managed (`127.0.0.1:5244` by default) or external URL `https://pan.example.com` | **Managed mode** downloads and SHA-256 verifies the unmodified official OpenList binary on demand and binds it strictly to `127.0.0.1`. Click **Manage** in the editor to open the Web UI and add cloud drives (Quark, Aliyun, 115, Baidu, OneDrive, etc.) before mounting. Click **Stop OpenList** to stop the editor instance; mounted instances stop automatically when unmounted or when quitting RLink. **External mode** appends `/dav/` automatically and supports 302 direct-link redirects. |
| SMB | Server `nas.example.org`, share `Public/Photos` | Click **Scan LAN** to discover nearby SMB servers (mDNS + 445 + NetBIOS). Leave the share and subfolder blank to list disk shares at the mount root. On Windows, writable connections to a named share on port 445 use Windows mapping by default. |
| NFS | Server `nas.example.org`, port `2049`, export `/volume1/media` | Built-in pure-Rust NFSv3 client supporting portmapper `111` and custom NFS ports. Leave `UID:GID` blank to default to `1000:1000`. |
| FTP / FTPS | Server `ftp.example.org`, folder `/media` | Leave the folder blank for the login directory. Enable **Explicit FTPS** if available. Plain FTP sends credentials and data unencrypted. |
| SFTP | Server `nas.example.org`, port `22`, folder `/srv/media` | Leave the folder blank for the login directory. Supports password login (including `keyboard-interactive` fallback) or a private key file with an optional passphrase. The server host key is pinned on first connect; changed keys are rejected until cleared in the editor. |
| UPnP/DLNA | Device XML URL `http://192.168.1.10:8200/rootDesc.xml` | Click **Scan LAN** to discover media servers over SSDP or paste the description XML URL. Mounted read-only with the same adaptive read-ahead pipeline. |

Seeking needs HTTP Range on WebDAV / OpenList / DLNA or REST on FTP/FTPS. Built-in SMB, NFS and SFTP natively support offset reads. FTP servers without restart support require a full file download on first access. Player buffering and Explorer thumbnails can also trigger reads. On Windows, cached ranges are cleared on normal unmount.

### Share a folder over WebDAV

Choose **Local share**, browse to a folder and set a username and password. The password cannot be empty. We recommend a long, unique password. Keep **Read only** enabled unless the other device needs to change files.

- **This PC only** binds to `127.0.0.1`. For example, use `http://127.0.0.1:8080/` to try the share on the same computer.
- **Another device on your LAN** needs a private IPv4 address from the **Listen address** list. Choose **Check settings → Save and share**, then **Copy URL** and enter that URL in the other device’s WebDAV client.

The built-in server uses unencrypted HTTP. Use it only on a trusted network and avoid exposing it to the internet.

[![A read-only WebDAV share on 127.0.0.1, port 8080](docs/images/share-en.png)](docs/images/share-en.png)

## Keep connections running

When a tray is available, closing the window keeps mounts and shares active. Click the tray icon to reopen RLink or right-click to manage connections. **Quit RLink** unmounts drives before stopping shares.

**Start at sign-in** is off by default. Turn it on in Settings to launch RLink in the tray when you sign in. Enable **Start with RLink** separately on each connection you want to restore. RLink starts local shares first.

## Check for updates

By default, RLink checks [GitHub Releases](https://github.com/Colzry/RLink/releases) once in the background at launch, including when starting in the tray. Turn off **Settings → Check for updates at startup** to skip this request. **Check now** still works when automatic checks are off.

When a newer stable version is available, RLink shows it in the window and tray menu. Select **Download & install** to download the matching package in place (`.msi` for installed Windows builds or `RLink.exe` for portable copies, `AppImage` / `.deb` / `.rpm` on Linux, and `.dmg` on macOS). Downloads are restricted to HTTPS GitHub release hosts and verified by SHA-256 before RLink installs the update and restarts. Active mounts and shares are safely unmounted and flushed after confirmation. If automatic installation fails, **View release** opens the release page as a fallback. The check uses the public GitHub API without sending your saved connections or credentials.

[![Settings with startup update checks enabled and a link to the GitHub repository](docs/images/settings-en.png)](docs/images/settings-en.png)

## Files, cache and recovery

Linux stores data in `$XDG_DATA_HOME/rlink` or `~/.local/share/rlink`. macOS uses `~/Library/Application Support/RLink`. On macOS, Keychain stores the encryption key for connection settings. Edits use unencrypted staging files under `mounts/` and upload on sync or close. Reported free space reflects the staging disk. The server may have a separate quota. After upload failures, reconnect and retry unmounting. Check for unsent files before clearing this directory. Renaming over an existing file is unsupported, so some editors may require Save As.

Linux encrypts connection settings with a random local key by default. The first save creates `profiles.key` in the data folder with owner-only permissions (`0600`). Back up the key and `profiles.dat` securely. Any program that can read both files can decrypt the passwords. Losing the key makes saved connections unreadable.

To store the key in a desktop Secret Service provider, enable **Use system keyring** under **Settings → Local data**. RLink re-encrypts the settings with the keyring key before removing the local key. On first launch after upgrading, RLink migrates legacy settings to local storage. You may need to unlock the old keyring once. Cancelling the prompt preserves the original settings.

**Windows**

- Windows DPAPI protects saved connections in `%LOCALAPPDATA%\RLink\profiles.dat`. The interface preference lives in `language.txt`, pinned SFTP host keys live in `known_hosts.json`, and the optional OpenList binary and data live in `openlist\` (logs at `openlist\openlist.log`). Cached content under `mounts\` is stored as ordinary local files.
- For WebDAV, FTP, SFTP and built-in SMB mounts, close editors before unmounting. If an upload fails, the drive stays mounted. Check **Activity log**, resolve the error and try again. After an unexpected shutdown, check the cache for unsent files before deleting anything.
- Remount a cached drive to see changes made on another device. Avoid concurrent edits to the same file. Windows filename restrictions apply.
- For SMB account conflicts, use the same account as the existing Windows connection or enable **Compatibility mode**. Read-only SMB mounts and custom ports also use the built-in client.

## Build from source

### Linux

Install stable Rust. On a Debian or Ubuntu desktop, install the dependencies below. Secret Service is only required for legacy migration or optional keyring storage. The script creates x86_64 DEB, RPM and AppImage packages in `dist/`. Use DEB on Debian or Ubuntu and RPM on Fedora. For portable use, run `chmod +x dist/*.AppImage` and launch the AppImage as a regular user.

```sh
sudo apt install build-essential pkg-config libssl-dev fuse3 xdg-utils xdg-desktop-portal gnome-keyring fonts-dejavu-core fonts-noto-cjk rpm cpio squashfs-tools desktop-file-utils curl
sh scripts/package-linux.sh
```

### macOS

Install the Xcode command line tools, stable Rust, pkg-config and macFUSE. The script creates `dist/RLink-*-macos-*.dmg` for your build architecture. By default the app is ad hoc signed and has no Apple notarization. Drag RLink into Applications before enabling start at sign-in.

```sh
export PKG_CONFIG_PATH="/usr/local/lib/pkgconfig:${PKG_CONFIG_PATH:-}"
pkg-config --modversion fuse
sh scripts/package-macos.sh
```

On both platforms use `cargo run --locked --release --bin rlink` to launch and `cargo test --locked --release` to run the regular tests. With Go, Node.js, npm and mount permissions, run `sh scripts/test-mounts.sh` to test real WebDAV, SMB and FTP mounts using temporary directories and loopback servers.

### Windows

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
| Linux and macOS integration | [fuser](https://github.com/cberner/fuser), [macFUSE](https://macfuse.github.io/), [ksni](https://github.com/iovxw/ksni), [arboard](https://github.com/1Password/arboard), [keyring](https://crates.io/crates/keyring), [RustCrypto](https://github.com/RustCrypto/AEADs), [rustix](https://github.com/bytecodealliance/rustix), [sys-locale](https://crates.io/crates/sys-locale) |
| Drive mapping and Cloud Files | [windows-rs](https://github.com/microsoft/windows-rs), [windows-sys](https://github.com/microsoft/windows-rs), [cloud-filter](https://github.com/ho-229/cloud-filter-rs) |
| WebDAV and HTTP | [dav-server](https://github.com/messense/dav-server-rs), [ureq](https://github.com/algesten/ureq), [quick-xml](https://github.com/tafia/quick-xml), [hyper](https://github.com/hyperium/hyper), [hyper-util](https://github.com/hyperium/hyper-util) |
| SMB, NFS, FTP, FTPS and SFTP | [smb-rs](https://github.com/afiffon/smb-rs), [nfs3_client](https://github.com/Vaiz/nfs3), [SuppaFTP](https://github.com/veeso/suppaftp), [russh](https://github.com/warp-tech/russh), [russh-sftp](https://github.com/AspectUnk/russh-sftp) |
| Tray, menus and sign-in | [tray-icon](https://github.com/tauri-apps/tray-icon), [muda](https://github.com/tauri-apps/muda), [winreg](https://github.com/gentoo90/winreg-rs) |
| Async tasks and events | [Rayon](https://github.com/rayon-rs/rayon), [Tokio](https://github.com/tokio-rs/tokio), [async-channel](https://github.com/smol-rs/async-channel) |
| Cloud drive aggregation | [OpenList](https://github.com/OpenListTeam/OpenList) (independent third-party project, AGPL-3.0; not bundled or redistributed with RLink) |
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
