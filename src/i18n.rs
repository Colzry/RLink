//! English and Simplified Chinese messages. Both variants are checked by
//! Rust's formatter. Only the per-user language code is stored on disk.
use std::{
    fmt::Display,
    fs,
    io::Write,
    path::Path,
    sync::atomic::{AtomicU8, Ordering},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Language {
    #[default]
    English,
    Chinese,
}

static LANGUAGE: AtomicU8 = AtomicU8::new(Language::English as u8);
const FILE: &str = "language.txt";

impl Language {
    pub fn current() -> Self {
        match LANGUAGE.load(Ordering::Relaxed) {
            v if v == Self::Chinese as u8 => Self::Chinese,
            _ => Self::English,
        }
    }
    pub fn code(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::Chinese => "zh-CN",
        }
    }
    #[cfg(any(windows, test))]
    fn from_lang_id(id: u16) -> Self {
        // The low ten bits are the primary language, independent of region/script.
        if id & 0x03ff == 0x04 {
            Self::Chinese
        } else {
            Self::English
        }
    }
    #[cfg(unix)]
    pub fn system() -> Self {
        if sys_locale::get_locale().is_some_and(|s| {
            s.split(['-', '_'])
                .next()
                .is_some_and(|lang| lang.eq_ignore_ascii_case("zh"))
        }) {
            Self::Chinese
        } else {
            Self::English
        }
    }
    #[cfg(windows)]
    pub fn system() -> Self {
        Self::from_lang_id(unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() })
    }
    fn load(dir: &Path) -> Self {
        match fs::read_to_string(dir.join(FILE))
            .unwrap_or_default()
            .trim()
        {
            "zh-CN" => Self::Chinese,
            "en" => Self::English,
            _ => Self::system(),
        }
    }
    pub fn init(dir: &Path) {
        LANGUAGE.store(Self::load(dir) as u8, Ordering::Relaxed)
    }
    fn save(self, dir: &Path) -> anyhow::Result<()> {
        let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
        tmp.write_all(self.code().as_bytes())?;
        tmp.persist(dir.join(FILE))?;
        Ok(())
    }
    pub fn select(self, dir: &Path) -> anyhow::Result<()> {
        self.save(dir)?;
        LANGUAGE.store(self as u8, Ordering::Relaxed);
        Ok(())
    }
}

macro_rules! messages {
    ($($(#[$meta:meta])* $key:ident => $en:literal, $zh:literal;)*) => {$(
        $(#[$meta])*
        pub fn $key()->&'static str {
            match Language::current(){
                Language::English=>$en,
                Language::Chinese=>$zh,
            }
        }
    )*};
}
macro_rules! formatted {
    ($($key:ident($($arg:ident),+) => $en:literal, $zh:literal;)*) => {$(
        pub fn $key($($arg:impl Display),+)->String{
            match Language::current(){
                Language::English=>format!($en, $($arg=$arg),+),
                Language::Chinese=>format!($zh, $($arg=$arg),+),
            }
        }
    )*};
}

#[cfg(unix)]
messages! {
    vault_error => "Unlock your system keyring to read or save connections.", "请解锁系统钥匙串后读取或保存连接。";
    cipher_error => "Invalid encryption key or damaged connection settings.", "加密密钥不匹配或连接配置已损坏。";
    close_files => "Close open files before unmounting.", "卸载前请先关闭已打开的文件。";
    mount_hint => "Choose an empty folder", "选择一个空目录";
    smb_unix => "Uses the built-in SMB client and reads files on demand.", "使用内置 SMB 客户端，按需读取文件。";
}
#[cfg(target_os = "linux")]
messages! { fuse_error => "Check FUSE 3, fusermount3 and /dev/fuse permissions.", "请检查 FUSE 3、fusermount3 和 /dev/fuse 权限。"; }
#[cfg(target_os = "macos")]
messages! { fuse_error => "Install and enable macFUSE to mount remote folders.", "请安装并启用 macFUSE 后挂载远程目录。"; }
messages! {
    auto_check => "Check for updates at startup", "启动时自动检查更新";
    update_help => "Check GitHub for stable releases. Downloads are manual.", "在后台检查 GitHub 正式版，不会自动下载安装。";
    check_now => "Check now", "检查更新";
    checking => "Checking GitHub…", "正在检查更新…";
    up_to_date => "No newer version found", "未发现新版本";
    view_release => "View release", "查看新版";
    later => "Later", "稍后";
    repository => "GitHub repository", "GitHub 仓库";
    update_limited => "GitHub rate limit reached. Try again later.", "GitHub 请求次数已达上限，请稍后再试。";
    update_network => "Could not reach GitHub. Check your network.", "无法连接 GitHub，请检查网络。";
    update_invalid => "GitHub returned invalid release data.", "无法解析 GitHub 版本信息。";
    link_failed => "Could not open the default browser.", "无法打开默认浏览器。";
    local_share => "Local share", "本地分享";
    language => "Language", "界面语言";
    language_saved => "Language changed to English.", "已切换为简体中文。";
    quit_title => "Quit RLink?", "退出 RLink？";
    #[cfg(windows)]
    quit_body => "Save and close remote files first. RLink will unmount all drives, then stop sharing.", "将先卸载所有盘符，再停止分享。请先保存并关闭远程文件。";
    #[cfg(unix)]
    quit_body => "Save and close remote files first. RLink will unmount all folders and stop sharing.", "将先卸载所有挂载目录，再停止分享。请先保存并关闭远程文件。";
    quit_confirm => "Disconnect and quit", "断开并退出";
    disconnect_title => "Disconnect everything?", "断开所有连接？";
    #[cfg(windows)]
    disconnect_body => "Save and close remote files first. This will unmount all drives and stop sharing.", "将卸载所有盘符并停止分享。请先保存并关闭远程文件。";
    #[cfg(unix)]
    disconnect_body => "Close remote files first. All mounts and shares will stop.", "将卸载所有挂载目录并停止分享。请先保存并关闭远程文件。";
    disconnect_all => "Disconnect all", "全部断开";
    remove_title => "Remove connection?", "移除连接？";
    remove_profile => "Remove connection", "移除配置";
    cancel => "Cancel", "取消";
    workspace => "Workspace", "工作区";
    tools => "Tools", "工具";
    new_share => "New share", "新建分享";
    quick_add => "Quick add", "快速添加";
    dav_description => "Cloud storage", "云盘与网络存储";
    smb_description => "Network shares", "局域网共享";
    ftp_description => "File servers", "文件传输服务";
    share_description => "Share via WebDAV", "通过 WebDAV 分享";
    saved => "Saved connections", "已保存的连接";
    search => "Search by name or address", "搜索名称或地址";
    empty => "No saved connections", "还没有保存的连接";
    no_match => "No matching connections", "未找到匹配的连接";
    empty_hint => "Choose a protocol above to mount a drive or share a folder.", "选择上方协议，挂载远程目录或分享本地文件夹";
    search_hint => "Try another name or address.", "请尝试其他名称或地址";
    busy => "Working", "处理中";
    sharing => "Sharing", "分享中";
    mounted => "Mounted", "已挂载";
    start_failed => "Failed to start", "启动失败";
    offline => "Disconnected", "未连接";
    read_only => "Read only", "只读";
    read_write => "Read and write", "读写";
    auto_suffix => "   ·   Auto start", "   ·   自动启动";
    copy_url => "Copy URL", "复制地址";
    open => "Open", "打开";
    stop => "Stop", "停止";
    unmount => "Unmount", "卸载";
    edit => "Edit", "编辑";
    remove => "Remove", "移除";
    share => "Share", "分享";
    mount => "Mount", "挂载";
    settings => "Settings", "设置";
    quit => "Quit RLink", "退出 RLink";
    startup => "Start at sign-in", "开机自启动";
    #[cfg(windows)]
    startup_help => "Launch in the tray and connect items marked “Start with RLink”.", "登录 Windows 后在系统托盘运行，自动连接已勾选「随 RLink 启动」的项目。";
    #[cfg(unix)]
    startup_help => "Launch in the tray at sign-in and reconnect automatically.", "登录后在系统托盘运行，自动连接已勾选「随 RLink 启动」的项目。";
    tray_help => "Close to tray to keep connections active. Click the icon to reopen or right-click for options.", "关闭窗口后挂载和分享继续运行。单击托盘图标恢复窗口，右键管理连接或退出。";
    tray_missing => "The tray is unavailable. Closing the window will prompt you to quit.", "系统托盘不可用，关闭窗口将请求退出。";
    local_data => "Local data", "本地数据";
    #[cfg(windows)]
    data_help => "Windows encrypts settings for your account. Wait for uploads to finish before unmounting.", "连接配置由 Windows 当前账户加密保存。请在文件上传完成后再卸载。";
    #[cfg(target_os = "macos")]
    data_help => "Connection settings are encrypted with a key from your system keyring.", "使用系统钥匙串中的密钥加密连接配置。卸载前请等待上传完成。";
    #[cfg(target_os = "linux")]
    data_help => "Connection settings are encrypted. Wait for uploads before unmounting.", "连接配置已加密。卸载前请等待上传完成。";
    #[cfg(target_os = "linux")]
    use_keyring => "Use system keyring", "使用系统密钥环";
    #[cfg(target_os = "linux")]
    keyring_help => "The desktop may ask you to unlock the keyring.", "密钥由系统密钥环保管，读取连接时可能需要解锁。";
    #[cfg(target_os = "linux")]
    local_key_help => "The key is stored next to the settings. Keep both files private.", "密钥与配置保存在同一目录。能读取这两个文件的程序也能解密密码。";
    #[cfg(target_os = "linux")]
    local_key_error => "Check profiles.key, its owner and permissions (0600).", "请检查 profiles.key 是否存在、归当前用户所有且权限为 0600。";
    open_data => "Open data folder", "打开数据目录";
    logs => "Activity log", "运行日志";
    clear => "Clear", "清空";
    log_help => "Shows the last 250 events from this session.", "仅保留本次运行的最近 250 条记录。";
    no_events => "No events yet", "暂无记录";
    stopping => "Checking uploads and disconnecting…", "正在检查上传队列并断开连接…";
    loopback => "127.0.0.1 · This PC only", "127.0.0.1 · 仅本机";
    port_range => "Enter a port from 1 to 65535.", "端口必须在 1 到 65535 之间";
    select_ip_again => "Select a local address again.", "请重新选择本机地址";
    back => "Back", "返回";
    new => "New", "新建";
    dav_help => "Leave the port blank to use the URL or protocol default. Files load on demand.", "端口留空时使用地址中的端口或协议默认值。支持按需读取和视频跳转。";
    share_help => "This WebDAV share uses unencrypted HTTP. Only share on a trusted network.", "内置 WebDAV 服务，无需挂载驱动。HTTP 明文传输，请仅在可信网络分享。";
    ftp_help => "FTP sends data in plain text. Use explicit FTPS when available.", "普通 FTP 使用明文传输。支持时建议开启显式 FTPS。";
    smb_help => "Testing briefly maps the drive in Windows. If it fails, try compatibility mode.", "使用 Windows 原生映射。测试会临时挂载并卸载所选盘符。连接失败可开启兼容模式。";
    smb_compat_help => "Uses the built-in SMB client and Windows Cloud Files.", "使用内置 SMB 客户端和 Windows 云文件服务。";
    connection_name => "Connection name", "连接名称";
    project_example => "Project files", "例如，项目资料";
    nas_example => "Home NAS", "例如，家庭 NAS";
    #[cfg(windows)]
    drive => "Drive letter", "挂载盘符";
    #[cfg(unix)]
    drive => "Mount folder", "挂载目录";
    listen => "Listen address", "监听地址";
    dav_url => "WebDAV URL", "WebDAV 地址";
    server => "Server", "服务器地址";
    host_hint => "Hostname or IPv4 address", "主机名或 IPv4 地址";
    port => "Port", "端口";
    auto_port => "Auto · 80 / 443", "自动 · 80 / 443";
    folder => "Local folder", "本地文件夹";
    smb_path => "Share / subfolder (optional)", "共享名 / 子目录（可选）";
    remote_path => "Remote folder", "远程目录";
    choose_folder => "Choose a folder", "选择本地文件夹";
    default_path => "Leave blank for the login folder", "留空使用登录目录";
    browse => "Browse", "浏览";
    domain => "Domain (optional)", "域（可选）";
    domain_example => "WORKGROUP", "例如，WORKGROUP";
    username => "Username", "用户名";
    dav_anonymous => "Leave blank for anonymous access", "匿名访问可留空";
    ftp_anonymous => "Use anonymous for guest access", "匿名登录填 anonymous";
    password => "Password", "密码";
    password_hint => "Enter a share password", "请输入分享密码";
    reveal => "Show or hide password", "显示或隐藏密码";
    auto_connect => "Start with RLink", "随 RLink 启动";
    compatibility => "Compatibility mode", "兼容模式";
    ftps => "Explicit FTPS", "显式 FTPS";
    check => "Check settings", "检查配置";
    test => "Test connection", "测试连接";
    save => "Save only", "仅保存";
    save_share => "Save and share", "保存并分享";
    save_mount => "Save and mount", "保存并挂载";
    share_ok => "Folder accessible and port available.", "目录可访问，端口可用";
    connection_ok => "Connected. The folder is accessible.", "连接成功，目录可访问";
    all => "All connections", "全部连接";
    #[cfg(windows)]
    mounts => "Drives", "远程挂载";
    #[cfg(unix)]
    mounts => "Mounts", "远程挂载";
    shares => "Shares", "本地分享";
    started => "RLink started", "RLink 已启动";
    removed => "Connection removed", "已移除连接";
    disconnect_first => "Disconnect first.", "请先断开连接";
    name_taken => "This connection name is already in use.", "已有同名连接";
    #[cfg(windows)]
    drive_assigned => "Another connection uses this drive letter.", "盘符已分配给其他连接";
    #[cfg(unix)]
    drive_assigned => "Mount folders must not overlap.", "挂载目录不能重复或相互嵌套。";
    address_assigned => "Another share uses this address and port.", "该地址和端口已分配给其他分享";
    stop_share => "Stop sharing", "停止分享";
    start_share => "Start sharing", "启动分享";
    ended => "Connection ended", "连接已结束";
    wait_to_quit => "Wait for the current operation to finish before quitting.", "操作进行中，请稍后退出";
    startup_on => "Start at sign-in enabled", "已开启开机自启动";
    startup_off => "Start at sign-in disabled", "已关闭开机自启动";
    finish_edit => "Finish editing first.", "请先完成编辑";
    copied => "WebDAV URL copied", "已复制 WebDAV 地址";
    clipboard_error => "Clipboard unavailable", "剪贴板不可用";
    path_encoding => "The application path contains invalid characters.", "程序路径无法编码";
    path_long => "Move RLink to a shorter path before enabling startup.", "程序路径太长，请移到较短的目录再开启自启动";
    startup_update => "Could not change the sign-in setting.", "无法更新开机自启动设置";
    show => "Show RLink", "显示主窗口";
    no_connections => "No saved connections", "暂无已保存的连接";
    failed => "Connection failed", "连接失败";
    #[cfg(windows)]
    unmount_drive => "Unmount drive", "卸载盘符";
    #[cfg(unix)]
    unmount_drive => "Unmount", "卸载目录";
    open_folder => "Open folder", "打开文件夹";
    copy_share => "Copy share URL", "复制分享地址";
    edit_connection => "Edit connection", "编辑连接";
    lock_failed => "Could not acquire the application lock. Check if RLink is running.", "无法获取实例锁，请检查 RLink 是否已启动";
    profiles_error => "Could not read the encrypted settings. The original file has been preserved.", "无法读取加密配置，原文件已保留";
    full_url => "Enter a full WebDAV URL such as https://nas.example/dav/", "请输入完整的 WebDAV 地址，例如 https://nas.example/dav/";
    invalid_url => "Use HTTP or HTTPS without query strings or fragments. Enter credentials separately.", "请使用 HTTP 或 HTTPS 地址，账号和密码请单独填写，不支持查询参数和片段";
    invalid_port => "Could not set the WebDAV port.", "无法设置 WebDAV 端口";
    bad_port => "Port must be between 1 and 65535.", "端口范围为 1 – 65535";
    name_required => "Enter a connection name.", "请填写名称";
    control_chars => "Line breaks and control characters are not allowed.", "输入中不能含有换行符或控制字符";
    #[cfg(windows)]
    drive_required => "Select a valid drive letter.", "请选择有效盘符";
    #[cfg(unix)]
    drive_required => "Choose an absolute mount path.", "请选择绝对路径作为挂载目录。";
    user_required => "Enter a username.", "请填写用户名";
    host_required => "Enter a hostname or IPv4 address. Enter the port and folder separately.", "请输入主机名或 IPv4 地址，端口和目录请单独填写";
    invalid_path => "Enter a remote folder without . or .. segments.", "请填写不含 . 或 .. 的远程目录";
    smb_browse => "Leave blank to browse shared folders", "留空列出服务器共享目录";
    smb_root_help => "Lists disk shares as folders. If browsing is disabled, enter a share name.", "留空时将各共享显示为文件夹。若服务器禁止枚举，请填写共享名。";
    smb_list_failed => "Cannot list SMB shares. Enter a share name or check permissions.", "无法列出 SMB 共享，请填写共享名或检查权限。";
    smb_root_locked => "Choose a folder inside a share. Share roots cannot be modified or moved across shares.", "请在共享内操作，不能修改共享根目录或跨共享重命名。";
    range_unsupported => "This server ignored the seek request. Enable HTTP Range on the WebDAV server.", "服务器忽略了跳转请求，请在 WebDAV 服务器上启用 HTTP Range。";
    ftp_user_required => "Enter a username. For anonymous FTP, use anonymous.", "请填写用户名，FTP 匿名登录可填 anonymous";
    local_ip => "Choose a local or private IPv4 address.", "请选择本机或局域网 IPv4 地址";
    folder_required => "Choose a local folder.", "请选择本地文件夹";
    share_user => "Enter a username without a colon.", "分享需要用户名，且不能包含冒号";
    share_password => "Enter a password for the share.", "请设置分享密码";
    data_missing => "Could not locate the local data folder.", "无法定位本地数据目录";
    folder_missing => "The local folder is missing or inaccessible.", "本地文件夹不存在或无法访问";
    port_busy => "Address unavailable or port in use.", "地址不可用或端口已占用";
    drive_busy => "Drive letter in use.", "盘符已占用";
    read_remote => "Could not read the remote folder.", "无法读取远程目录";
    #[cfg(windows)]
    drive_taken => "Drive letter in use.", "盘符已被占用";
    #[cfg(unix)]
    drive_taken => "Choose an empty, unused mount folder.", "请选择未占用的空目录。";
    #[cfg(windows)]
    unmount_error => "Could not unmount the drive.", "卸载盘符失败";
    #[cfg(unix)]
    unmount_error => "Could not unmount the folder.", "卸载目录失败";
    cloud_error => "Could not register the Cloud Files folder. Check the local NTFS volume and the CldFlt service.", "无法注册 Windows 云文件目录，请检查本地 NTFS 磁盘和 CldFlt 服务";
    no_links => "Links and junctions cannot be synced.", "不允许同步链接或目录联接";
    invalid_name => "Invalid filename encoding.", "文件名编码无效";
    case_conflict => "Remote filenames differ only in case.", "远程目录含有仅大小写不同的同名文件";
    id_error => "Could not generate a file ID.", "无法生成文件标识";
    move_root => "Cannot move the root of a mounted drive.", "无法移动挂载根目录";
    delete_root => "Cannot delete the root of a mounted drive.", "无法删除挂载根目录";
    type_changed => "The file type has changed. Move the local file first.", "文件类型已更改，请先移走本地文件";
    system_missing => "Windows system folder unavailable.", "缺少系统目录";
    acl_error => "Could not set read-only permissions.", "无法设置只读权限";
    unsynced => "Some changes have not synced. Close open files and try again.", "仍有未同步的改动，请关闭文件后重试";
    smb_account => "Windows is connected with another account. Use that account or try compatibility mode.", "Windows 已使用其他账号连接到此服务器，请使用相同账号或选择兼容模式";
    share_unavailable => "Share address or port unavailable.", "分享地址或端口不可用";
    not_remote => "A local share cannot be used as a remote folder.", "本地分享不是远程目录";
    unsupported_name => "Windows does not support this filename.", "Windows 不支持此文件名";
    dav_xml => "Invalid WebDAV directory response.", "WebDAV 目录响应无效";
    file_size => "Could not determine file size.", "无法获取文件大小";
    missing_range => "Missing Content-Range header.", "缺少 Content-Range";
    wrong_offset => "The server returned a different file offset.", "服务器返回的文件偏移不匹配";
    changed => "The file has changed.", "文件已改变";
    not_dir => "Expected an SMB folder.", "不是 SMB 目录";
    not_file => "Expected an SMB file.", "不是 SMB 文件";
    disk_share => "A disk share is required.", "需要磁盘共享";
    ftp_connect => "Could not connect to the FTP server.", "无法连接 FTP 服务器";
    ftp_list => "Could not parse the FTP directory entry.", "无法解析 FTP 目录条目";
}
formatted! {
    update_available(version) => "RLink v{version} is available", "发现新版本 RLink v{version}";
    update_http(status) => "Update check failed · HTTP {status}", "检查更新失败 · HTTP {status}";
    update_save_failed(e) => "Could not save update preference · {e}", "保存更新设置失败 · {e}";
    language_error(e) => "Could not save language preference · {e}", "无法保存语言设置 · {e}";
    form_title(action,kind) => "{action} {kind}", "{action}{kind}";
    remove_body(name) => "Remove the saved settings for “{name}”? Local and remote files will be kept.", "将移除「{name}」的保存配置，本地和远程文件将保留。";
    counts(mounts,shares) => "Mounted drives  {mounts}    /    Active shares  {shares}", "{mounts} 个已挂载    /    {shares} 个分享中";
    check_failed(e) => "Test failed · {e:#}", "检测失败 · {e:#}";
    tray_unavailable(e) => "Tray unavailable · {e}", "托盘不可用 · {e}";
    save_failed(e) => "Could not save settings · {e}", "无法保存配置 · {e}";
    saved_name(name) => "Saved “{name}”", "已保存「{name}」";
    pending(verb,name) => "{verb} · {name}…", "正在{verb}「{name}」";
    success(name,verb) => "{verb} · {name} · Done", "「{name}」{verb}成功";
    failure(name,verb,e) => "{verb} · {name} · Failed · {e:#}", "「{name}」{verb}失败 · {e:#}";
    tray_error(e) => "Tray error · {e}", "托盘错误 · {e}";
    port_number(port) => "Port {port}", "端口 {port}";
    startup_error(e) => "Could not update startup settings · {e:#}", "自启动设置失败 · {e:#}";
    tooltip(mounts,shares) => "RLink  ·  Mounted drives  {mounts}  ·  Active shares  {shares}", "RLink  ·  {mounts} 个已挂载  ·  {shares} 个分享中";
    map_error(error) => "Could not map drive · {error}", "盘符映射失败 · {error}";
    not_empty(path) => "Kept nonempty remote folder {path}", "远程目录非空，已保留 {path}";
    check_dir(dir) => "Could not check folder {dir}", "检查目录 {dir} 失败";
    check_file(path) => "Could not check file {path}", "检查文件 {path} 失败";
    close_file(path) => "Close {path} first.", "请先关闭 {path}";
    fetch_error(path) => "Could not fetch uncached data for {path}", "无法补全 {path} 的未缓存内容";
    upload_error(path) => "Could not upload {path}", "上传 {path} 失败";
    sync_error(e) => "Sync failed · {e:#}", "同步失败 · {e:#}";
    smb_error(error) => "Windows could not connect. Try compatibility mode · {error}", "Windows SMB 连接失败，可尝试兼容模式 · {error}";
    smb_status(error) => "Could not check drive status · {error}", "无法确认映射状态 · {error}";
    smb_stop(error) => "Close open files before disconnecting SMB · {error}", "无法断开 Windows SMB，请先关闭文件 · {error}";
    dav_http(status) => "WebDAV returned HTTP {status}. Check the server URL.", "WebDAV HTTP {status}，请检查服务器地址";
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn windows_ui_languages() {
        for id in [0x0804, 0x0404, 0x0c04, 0x1004, 0x1404] {
            assert_eq!(Language::from_lang_id(id), Language::Chinese);
        }
        for id in [0, 0x0409, 0x0411, 0x040c] {
            assert_eq!(Language::from_lang_id(id), Language::English);
        }
    }
    #[test]
    fn language_preference_round_trip() -> anyhow::Result<()> {
        let temp = tempfile::tempdir()?;
        let dir = temp.path();
        assert_eq!(Language::load(dir), Language::system());
        for selection in [Language::Chinese, Language::English] {
            selection.save(dir)?;
            assert_eq!(Language::load(dir), selection);
        }
        fs::write(dir.join(FILE), "unknown")?;
        assert_eq!(Language::load(dir), Language::system());
        Ok(())
    }
}
