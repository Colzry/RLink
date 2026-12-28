//! Multi-language UI messages (18 languages), defaulting to the system locale.
//! Every pack implements the full `Pack` struct so missing keys fail to compile,
//! and unit tests verify placeholder parity across every locale.
use std::{
    fmt::Display,
    fs,
    io::Write,
    path::Path,
    sync::atomic::{AtomicU8, Ordering},
};

mod ar;
mod de;
mod en;
mod es;
mod fr;
mod hi;
mod id;
mod it;
mod ja;
mod ko;
mod nl;
mod pl;
mod pt;
mod ru;
mod th;
mod vi;
mod zh_cn;
mod zh_tw;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Language {
    #[default]
    English,
    Chinese,
    TraditionalChinese,
    Japanese,
    Korean,
    German,
    Spanish,
    French,
    Portuguese,
    Italian,
    Russian,
    Arabic,
    Hindi,
    Indonesian,
    Thai,
    Vietnamese,
    Dutch,
    Polish,
}

static LANGUAGE: AtomicU8 = AtomicU8::new(Language::English as u8);
const FILE: &str = "language.txt";

impl Language {
    pub const ALL: [Self; 18] = [
        Self::English,
        Self::Chinese,
        Self::TraditionalChinese,
        Self::Japanese,
        Self::Korean,
        Self::German,
        Self::Spanish,
        Self::French,
        Self::Portuguese,
        Self::Italian,
        Self::Russian,
        Self::Arabic,
        Self::Hindi,
        Self::Indonesian,
        Self::Thai,
        Self::Vietnamese,
        Self::Dutch,
        Self::Polish,
    ];

    pub fn current() -> Self {
        let raw = LANGUAGE.load(Ordering::Relaxed);
        Self::ALL
            .into_iter()
            .find(|&lang| lang as u8 == raw)
            .unwrap_or(Self::English)
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::Chinese => "zh-CN",
            Self::TraditionalChinese => "zh-TW",
            Self::Japanese => "ja",
            Self::Korean => "ko",
            Self::German => "de",
            Self::Spanish => "es",
            Self::French => "fr",
            Self::Portuguese => "pt",
            Self::Italian => "it",
            Self::Russian => "ru",
            Self::Arabic => "ar",
            Self::Hindi => "hi",
            Self::Indonesian => "id",
            Self::Thai => "th",
            Self::Vietnamese => "vi",
            Self::Dutch => "nl",
            Self::Polish => "pl",
        }
    }

    pub fn native_name(self) -> &'static str {
        match self {
            Self::English => "English",
            Self::Chinese => "简体中文",
            Self::TraditionalChinese => "繁體中文",
            Self::Japanese => "日本語",
            Self::Korean => "한국어",
            Self::German => "Deutsch",
            Self::Spanish => "Español",
            Self::French => "Français",
            Self::Portuguese => "Português",
            Self::Italian => "Italiano",
            Self::Russian => "Русский",
            Self::Arabic => "العربية",
            Self::Hindi => "हिन्दी",
            Self::Indonesian => "Bahasa Indonesia",
            Self::Thai => "ไทย",
            Self::Vietnamese => "Tiếng Việt",
            Self::Dutch => "Nederlands",
            Self::Polish => "Polski",
        }
    }

    fn from_code(code: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|lang| lang.code().eq_ignore_ascii_case(code))
    }

    #[cfg(any(windows, test))]
    fn from_lang_id(id: u16) -> Self {
        match id & 0x03ff {
            0x01 => Self::Arabic,
            0x04 => match id {
                0x0404 | 0x0c04 | 0x1404 | 0x7c04 => Self::TraditionalChinese,
                _ => Self::Chinese,
            },
            0x07 => Self::German,
            0x09 => Self::English,
            0x0a => Self::Spanish,
            0x0c => Self::French,
            0x10 => Self::Italian,
            0x11 => Self::Japanese,
            0x12 => Self::Korean,
            0x13 => Self::Dutch,
            0x15 => Self::Polish,
            0x16 => Self::Portuguese,
            0x19 => Self::Russian,
            0x1e => Self::Thai,
            0x21 => Self::Indonesian,
            0x2a => Self::Vietnamese,
            0x39 => Self::Hindi,
            _ => Self::English,
        }
    }

    #[cfg(any(unix, test))]
    fn from_locale(locale: &str) -> Self {
        let mut parts = locale.split(['-', '_', '.', '@']).map(str::to_ascii_lowercase);
        let Some(primary) = parts.next() else {
            return Self::English;
        };
        match primary.as_str() {
            "zh" => {
                if parts.any(|p| matches!(p.as_str(), "hant" | "tw" | "hk" | "mo")) {
                    Self::TraditionalChinese
                } else {
                    Self::Chinese
                }
            }
            "en" => Self::English,
            "ja" => Self::Japanese,
            "ko" => Self::Korean,
            "de" => Self::German,
            "es" => Self::Spanish,
            "fr" => Self::French,
            "pt" => Self::Portuguese,
            "it" => Self::Italian,
            "ru" => Self::Russian,
            "ar" => Self::Arabic,
            "hi" => Self::Hindi,
            "id" | "in" => Self::Indonesian,
            "th" => Self::Thai,
            "vi" => Self::Vietnamese,
            "nl" => Self::Dutch,
            "pl" => Self::Polish,
            _ => Self::English,
        }
    }

    #[cfg(unix)]
    pub fn system() -> Self {
        sys_locale::get_locale()
            .map(|s| Self::from_locale(&s))
            .unwrap_or(Self::English)
    }

    #[cfg(windows)]
    pub fn system() -> Self {
        Self::from_lang_id(unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() })
    }

    fn load(dir: &Path) -> Self {
        let saved = fs::read_to_string(dir.join(FILE)).unwrap_or_default();
        Self::from_code(saved.trim()).unwrap_or_else(Self::system)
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

    fn pack(self) -> &'static Pack {
        match self {
            Self::English => &en::PACK,
            Self::Chinese => &zh_cn::PACK,
            Self::TraditionalChinese => &zh_tw::PACK,
            Self::Japanese => &ja::PACK,
            Self::Korean => &ko::PACK,
            Self::German => &de::PACK,
            Self::Spanish => &es::PACK,
            Self::French => &fr::PACK,
            Self::Portuguese => &pt::PACK,
            Self::Italian => &it::PACK,
            Self::Russian => &ru::PACK,
            Self::Arabic => &ar::PACK,
            Self::Hindi => &hi::PACK,
            Self::Indonesian => &id::PACK,
            Self::Thai => &th::PACK,
            Self::Vietnamese => &vi::PACK,
            Self::Dutch => &nl::PACK,
            Self::Polish => &pl::PACK,
        }
    }
}

fn render(template: &str, args: &[(&str, String)]) -> String {
    let mut out = String::with_capacity(template.len() + 24);
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let Some(close) = after.find('}') else {
            out.push('{');
            out.push_str(after);
            return out;
        };
        let key = &after[..close];
        if let Some((_, val)) = args.iter().find(|(k, _)| *k == key) {
            out.push_str(val);
        } else {
            out.push('{');
            out.push_str(key);
            out.push('}');
        }
        rest = &after[close + 1..];
    }
    out.push_str(rest);
    out
}

#[allow(dead_code)] // Platform-specific fields are used across Windows, Linux and macOS targets.
pub(super) struct Pack {
    // Unix / FUSE specific
    pub vault_error: &'static str,
    pub cipher_error: &'static str,
    pub close_files: &'static str,
    pub mount_hint: &'static str,
    pub smb_unix: &'static str,
    pub fuse_linux: &'static str,
    pub fuse_macos: &'static str,

    // Updates
    pub auto_check: &'static str,
    pub update_help: &'static str,
    pub check_now: &'static str,
    pub checking: &'static str,
    pub up_to_date: &'static str,
    pub download_install: &'static str,
    pub install_restart: &'static str,
    pub update_title: &'static str,
    pub update_body: &'static str,
    pub update_confirm: &'static str,
    pub update_unsupported: &'static str,
    pub update_missing_asset: &'static str,
    pub update_missing_checksum: &'static str,
    pub update_invalid_url: &'static str,
    pub update_too_large: &'static str,
    pub update_checksum_failed: &'static str,
    pub update_io_failed: &'static str,
    pub update_folder_readonly: &'static str,
    pub update_install_failed: &'static str,
    pub view_release: &'static str,
    pub later: &'static str,
    pub repository: &'static str,
    pub update_limited: &'static str,
    pub update_network: &'static str,
    pub update_invalid: &'static str,
    pub link_failed: &'static str,

    // Common & navigation
    pub local_share: &'static str,
    pub language: &'static str,
    pub language_saved: &'static str,
    pub quit_title: &'static str,
    pub quit_body_win: &'static str,
    pub quit_body_unix: &'static str,
    pub quit_confirm: &'static str,
    pub disconnect_title: &'static str,
    pub disconnect_body_win: &'static str,
    pub disconnect_body_unix: &'static str,
    pub disconnect_all: &'static str,
    pub remove_title: &'static str,
    pub remove_profile: &'static str,
    pub cancel: &'static str,
    pub workspace: &'static str,
    pub tools: &'static str,
    pub new_share: &'static str,
    pub quick_add: &'static str,
    pub dav_description: &'static str,
    pub openlist_description: &'static str,
    pub smb_description: &'static str,
    pub nfs_description: &'static str,
    pub ftp_description: &'static str,
    pub sftp_description: &'static str,
    pub dlna_description: &'static str,
    pub share_description: &'static str,
    pub saved: &'static str,
    pub search: &'static str,
    pub empty: &'static str,
    pub no_match: &'static str,
    pub empty_hint: &'static str,
    pub search_hint: &'static str,
    pub busy: &'static str,
    pub sharing: &'static str,
    pub mounted: &'static str,
    pub start_failed: &'static str,
    pub offline: &'static str,
    pub read_only: &'static str,
    pub read_write: &'static str,
    pub auto_suffix: &'static str,
    pub copy_url: &'static str,
    pub open: &'static str,
    pub stop: &'static str,
    pub unmount: &'static str,
    pub edit: &'static str,
    pub remove: &'static str,
    pub share: &'static str,
    pub mount: &'static str,
    pub settings: &'static str,
    pub quit: &'static str,

    // Settings
    pub startup: &'static str,
    pub startup_help_win: &'static str,
    pub startup_help_unix: &'static str,
    pub tray_help: &'static str,
    pub tray_missing: &'static str,
    pub local_data: &'static str,
    pub data_help_win: &'static str,
    pub data_help_macos: &'static str,
    pub data_help_linux: &'static str,
    pub use_keyring: &'static str,
    pub keyring_help: &'static str,
    pub local_key_help: &'static str,
    pub local_key_error: &'static str,
    pub open_data: &'static str,
    pub logs: &'static str,
    pub clear: &'static str,
    pub log_help: &'static str,
    pub no_events: &'static str,
    pub stopping: &'static str,

    // Editor form
    pub loopback: &'static str,
    pub port_range: &'static str,
    pub select_ip_again: &'static str,
    pub back: &'static str,
    pub new: &'static str,
    pub dav_help: &'static str,
    pub share_help: &'static str,
    pub ftp_help: &'static str,
    pub sftp_help: &'static str,
    pub smb_help: &'static str,
    pub smb_compat_help: &'static str,
    pub connection_name: &'static str,
    pub project_example: &'static str,
    pub nas_example: &'static str,
    pub drive_win: &'static str,
    pub drive_unix: &'static str,
    pub listen: &'static str,
    pub dav_url: &'static str,
    pub server: &'static str,
    pub host_hint: &'static str,
    pub port: &'static str,
    pub auto_port: &'static str,
    pub folder: &'static str,
    pub smb_path: &'static str,
    pub remote_path: &'static str,
    pub choose_folder: &'static str,
    pub default_path: &'static str,
    pub browse: &'static str,
    pub domain: &'static str,
    pub domain_example: &'static str,
    pub username: &'static str,
    pub dav_anonymous: &'static str,
    pub ftp_anonymous: &'static str,
    pub private_key: &'static str,
    pub choose_key: &'static str,
    pub key_passphrase: &'static str,
    pub host_key: &'static str,
    pub host_key_unset: &'static str,
    pub reset_host_key: &'static str,
    pub host_key_cleared: &'static str,
    pub password: &'static str,
    pub password_hint: &'static str,
    pub reveal: &'static str,
    pub auto_connect: &'static str,
    pub compatibility: &'static str,
    pub ftps: &'static str,
    pub check: &'static str,
    pub test: &'static str,
    pub save: &'static str,
    pub save_share: &'static str,
    pub save_mount: &'static str,
    pub share_ok: &'static str,
    pub connection_ok: &'static str,

    // Sections & actions
    pub all: &'static str,
    pub mounts_win: &'static str,
    pub mounts_unix: &'static str,
    pub shares: &'static str,
    pub started: &'static str,
    pub removed: &'static str,
    pub disconnect_first: &'static str,
    pub name_taken: &'static str,
    pub drive_assigned_win: &'static str,
    pub drive_assigned_unix: &'static str,
    pub address_assigned: &'static str,
    pub stop_share: &'static str,
    pub start_share: &'static str,
    pub ended: &'static str,
    pub wait_to_quit: &'static str,
    pub startup_on: &'static str,
    pub startup_off: &'static str,
    pub finish_edit: &'static str,
    pub copied: &'static str,
    pub clipboard_error: &'static str,
    pub path_encoding: &'static str,
    pub path_long: &'static str,
    pub startup_update: &'static str,
    pub show: &'static str,
    pub no_connections: &'static str,
    pub failed: &'static str,
    pub unmount_drive_win: &'static str,
    pub unmount_drive_unix: &'static str,
    pub open_folder: &'static str,
    pub copy_share: &'static str,
    pub edit_connection: &'static str,

    // Errors & validation
    pub lock_failed: &'static str,
    pub profiles_error: &'static str,
    pub full_url: &'static str,
    pub invalid_url: &'static str,
    pub invalid_port: &'static str,
    pub bad_port: &'static str,
    pub name_required: &'static str,
    pub control_chars: &'static str,
    pub drive_required_win: &'static str,
    pub drive_required_unix: &'static str,
    pub user_required: &'static str,
    pub host_required: &'static str,
    pub invalid_path: &'static str,
    pub smb_browse: &'static str,
    pub smb_root_help: &'static str,
    pub smb_list_failed: &'static str,
    pub smb_root_locked: &'static str,
    pub range_unsupported: &'static str,
    pub ftp_user_required: &'static str,
    pub local_ip: &'static str,
    pub folder_required: &'static str,
    pub share_user: &'static str,
    pub share_password: &'static str,
    pub data_missing: &'static str,
    pub folder_missing: &'static str,
    pub port_busy: &'static str,
    pub drive_busy: &'static str,
    pub read_remote: &'static str,
    pub drive_taken_win: &'static str,
    pub drive_taken_unix: &'static str,
    pub unmount_error_win: &'static str,
    pub unmount_error_unix: &'static str,
    pub cloud_error: &'static str,
    pub no_links: &'static str,
    pub invalid_name: &'static str,
    pub case_conflict: &'static str,
    pub id_error: &'static str,
    pub move_root: &'static str,
    pub delete_root: &'static str,
    pub type_changed: &'static str,
    pub system_missing: &'static str,
    pub acl_error: &'static str,
    pub unsynced: &'static str,
    pub smb_account: &'static str,
    pub share_unavailable: &'static str,
    pub not_remote: &'static str,
    pub unsupported_name: &'static str,
    pub dav_xml: &'static str,
    pub dav_redirect: &'static str,
    pub file_size: &'static str,
    pub missing_range: &'static str,
    pub wrong_offset: &'static str,
    pub changed: &'static str,
    pub not_dir: &'static str,
    pub not_file: &'static str,
    pub disk_share: &'static str,
    pub ftp_connect: &'static str,
    pub ftp_list: &'static str,
    pub sftp_user_required: &'static str,
    pub key_path_invalid: &'static str,
    pub sftp_key_read: &'static str,
    pub sftp_key_encrypted: &'static str,
    pub sftp_key_invalid: &'static str,
    pub sftp_auth_failed: &'static str,
    pub sftp_connect: &'static str,
    pub sftp_host_store: &'static str,
    pub sftp_host_key_rejected: &'static str,
    pub openlist_help_managed: &'static str,
    pub openlist_help_external: &'static str,
    pub openlist_managed: &'static str,
    pub openlist_bin: &'static str,
    pub openlist_bin_hint: &'static str,
    pub openlist_download: &'static str,
    pub openlist_update: &'static str,
    pub openlist_not_installed: &'static str,
    pub openlist_extracting: &'static str,
    pub openlist_manage: &'static str,
    pub openlist_path_hint: &'static str,
    pub openlist_server_hint: &'static str,
    pub openlist_bin_invalid: &'static str,
    pub openlist_bin_missing: &'static str,
    pub openlist_password_required: &'static str,
    pub openlist_asset_missing: &'static str,
    pub openlist_extract_failed: &'static str,
    pub openlist_start_failed: &'static str,
    pub openlist_running: &'static str,
    pub openlist_no_storage: &'static str,
    pub openlist_stop: &'static str,
    pub openlist_stopped: &'static str,
    pub nfs_help: &'static str,
    pub nfs_export: &'static str,
    pub nfs_uid_gid: &'static str,
    pub nfs_uid_invalid: &'static str,
    pub nfs_connect: &'static str,
    pub dlna_help: &'static str,
    pub dlna_devices: &'static str,
    pub dlna_scan: &'static str,
    pub dlna_scan_hint: &'static str,
    pub dlna_url: &'static str,
    pub dlna_none_found: &'static str,
    pub dlna_no_service: &'static str,
    pub dlna_discover_failed: &'static str,
    pub dlna_connect: &'static str,
    pub dlna_xml: &'static str,
    pub dlna_readonly: &'static str,
    pub smb_scan_hint: &'static str,
    pub smb_none_found: &'static str,

    // Formatted templates
    pub smb_found: &'static str,
    pub dlna_found: &'static str,
    pub openlist_installed: &'static str,
    pub openlist_downloaded: &'static str,
    pub openlist_downloading_percent: &'static str,
    pub openlist_downloading_bytes: &'static str,
    pub openlist_port_mismatch: &'static str,
    pub sftp_host_key_changed: &'static str,
    pub update_available: &'static str,
    pub update_http: &'static str,
    pub update_download_http: &'static str,
    pub downloading_percent: &'static str,
    pub downloading_bytes: &'static str,
    pub update_ready: &'static str,
    pub update_save_failed: &'static str,
    pub language_error: &'static str,
    pub form_title: &'static str,
    pub remove_body: &'static str,
    pub counts: &'static str,
    pub check_failed: &'static str,
    pub tray_unavailable: &'static str,
    pub save_failed: &'static str,
    pub saved_name: &'static str,
    pub pending: &'static str,
    pub success: &'static str,
    pub failure: &'static str,
    pub tray_error: &'static str,
    pub port_number: &'static str,
    pub startup_error: &'static str,
    pub tooltip: &'static str,
    pub map_error: &'static str,
    pub not_empty: &'static str,
    pub check_dir: &'static str,
    pub check_file: &'static str,
    pub close_file: &'static str,
    pub fetch_error: &'static str,
    pub upload_error: &'static str,
    pub sync_error: &'static str,
    pub smb_error: &'static str,
    pub smb_status: &'static str,
    pub smb_stop: &'static str,
    pub dav_http: &'static str,
}

macro_rules! plain {
    ($($(#[$meta:meta])* $name:ident => $field:ident;)*) => {$(
        $(#[$meta])*
        pub fn $name() -> &'static str {
            Language::current().pack().$field
        }
    )*};
}

macro_rules! tmpl {
    ($($name:ident($($arg:ident),+) => [$($fmt:tt)*];)*) => {$(
        pub fn $name($($arg: impl Display),+) -> String {
            render(Language::current().pack().$name, &[$($fmt)*])
        }
    )*};
}

#[cfg(unix)]
plain! {
    vault_error => vault_error;
    cipher_error => cipher_error;
    close_files => close_files;
    mount_hint => mount_hint;
    smb_unix => smb_unix;
}
#[cfg(target_os = "linux")]
plain! { fuse_error => fuse_linux; }
#[cfg(target_os = "macos")]
plain! { fuse_error => fuse_macos; }

plain! {
    auto_check => auto_check;
    update_help => update_help;
    check_now => check_now;
    checking => checking;
    up_to_date => up_to_date;
    download_install => download_install;
    install_restart => install_restart;
    update_title => update_title;
    update_body => update_body;
    update_confirm => update_confirm;
    update_unsupported => update_unsupported;
    update_missing_asset => update_missing_asset;
    update_missing_checksum => update_missing_checksum;
    update_invalid_url => update_invalid_url;
    update_too_large => update_too_large;
    update_checksum_failed => update_checksum_failed;
    update_io_failed => update_io_failed;
    update_folder_readonly => update_folder_readonly;
    update_install_failed => update_install_failed;
    view_release => view_release;
    later => later;
    repository => repository;
    update_limited => update_limited;
    update_network => update_network;
    update_invalid => update_invalid;
    link_failed => link_failed;
    local_share => local_share;
    language => language;
    language_saved => language_saved;
    quit_title => quit_title;
    #[cfg(windows)]
    quit_body => quit_body_win;
    #[cfg(unix)]
    quit_body => quit_body_unix;
    quit_confirm => quit_confirm;
    disconnect_title => disconnect_title;
    #[cfg(windows)]
    disconnect_body => disconnect_body_win;
    #[cfg(unix)]
    disconnect_body => disconnect_body_unix;
    disconnect_all => disconnect_all;
    remove_title => remove_title;
    remove_profile => remove_profile;
    cancel => cancel;
    workspace => workspace;
    tools => tools;
    new_share => new_share;
    quick_add => quick_add;
    dav_description => dav_description;
    openlist_description => openlist_description;
    smb_description => smb_description;
    nfs_description => nfs_description;
    ftp_description => ftp_description;
    sftp_description => sftp_description;
    dlna_description => dlna_description;
    share_description => share_description;
    saved => saved;
    search => search;
    empty => empty;
    no_match => no_match;
    empty_hint => empty_hint;
    search_hint => search_hint;
    busy => busy;
    sharing => sharing;
    mounted => mounted;
    start_failed => start_failed;
    offline => offline;
    read_only => read_only;
    read_write => read_write;
    auto_suffix => auto_suffix;
    copy_url => copy_url;
    open => open;
    stop => stop;
    unmount => unmount;
    edit => edit;
    remove => remove;
    share => share;
    mount => mount;
    settings => settings;
    quit => quit;
    startup => startup;
    #[cfg(windows)]
    startup_help => startup_help_win;
    #[cfg(unix)]
    startup_help => startup_help_unix;
    tray_help => tray_help;
    tray_missing => tray_missing;
    local_data => local_data;
    #[cfg(windows)]
    data_help => data_help_win;
    #[cfg(target_os = "macos")]
    data_help => data_help_macos;
    #[cfg(target_os = "linux")]
    data_help => data_help_linux;
    #[cfg(target_os = "linux")]
    use_keyring => use_keyring;
    #[cfg(target_os = "linux")]
    keyring_help => keyring_help;
    #[cfg(target_os = "linux")]
    local_key_help => local_key_help;
    #[cfg(target_os = "linux")]
    local_key_error => local_key_error;
    open_data => open_data;
    logs => logs;
    clear => clear;
    log_help => log_help;
    no_events => no_events;
    stopping => stopping;
    loopback => loopback;
    port_range => port_range;
    select_ip_again => select_ip_again;
    back => back;
    new => new;
    dav_help => dav_help;
    share_help => share_help;
    ftp_help => ftp_help;
    sftp_help => sftp_help;
    smb_help => smb_help;
    smb_compat_help => smb_compat_help;
    connection_name => connection_name;
    project_example => project_example;
    nas_example => nas_example;
    #[cfg(windows)]
    drive => drive_win;
    #[cfg(unix)]
    drive => drive_unix;
    listen => listen;
    dav_url => dav_url;
    server => server;
    host_hint => host_hint;
    port => port;
    auto_port => auto_port;
    folder => folder;
    smb_path => smb_path;
    remote_path => remote_path;
    choose_folder => choose_folder;
    default_path => default_path;
    browse => browse;
    domain => domain;
    domain_example => domain_example;
    username => username;
    dav_anonymous => dav_anonymous;
    ftp_anonymous => ftp_anonymous;
    private_key => private_key;
    choose_key => choose_key;
    key_passphrase => key_passphrase;
    host_key => host_key;
    host_key_unset => host_key_unset;
    reset_host_key => reset_host_key;
    host_key_cleared => host_key_cleared;
    password => password;
    password_hint => password_hint;
    reveal => reveal;
    auto_connect => auto_connect;
    compatibility => compatibility;
    ftps => ftps;
    check => check;
    test => test;
    save => save;
    save_share => save_share;
    save_mount => save_mount;
    share_ok => share_ok;
    connection_ok => connection_ok;
    all => all;
    #[cfg(windows)]
    mounts => mounts_win;
    #[cfg(unix)]
    mounts => mounts_unix;
    shares => shares;
    started => started;
    removed => removed;
    disconnect_first => disconnect_first;
    name_taken => name_taken;
    #[cfg(windows)]
    drive_assigned => drive_assigned_win;
    #[cfg(unix)]
    drive_assigned => drive_assigned_unix;
    address_assigned => address_assigned;
    stop_share => stop_share;
    start_share => start_share;
    ended => ended;
    wait_to_quit => wait_to_quit;
    startup_on => startup_on;
    startup_off => startup_off;
    finish_edit => finish_edit;
    copied => copied;
    clipboard_error => clipboard_error;
    path_encoding => path_encoding;
    path_long => path_long;
    startup_update => startup_update;
    show => show;
    no_connections => no_connections;
    failed => failed;
    #[cfg(windows)]
    unmount_drive => unmount_drive_win;
    #[cfg(unix)]
    unmount_drive => unmount_drive_unix;
    open_folder => open_folder;
    copy_share => copy_share;
    edit_connection => edit_connection;
    lock_failed => lock_failed;
    profiles_error => profiles_error;
    full_url => full_url;
    invalid_url => invalid_url;
    invalid_port => invalid_port;
    bad_port => bad_port;
    name_required => name_required;
    control_chars => control_chars;
    #[cfg(windows)]
    drive_required => drive_required_win;
    #[cfg(unix)]
    drive_required => drive_required_unix;
    user_required => user_required;
    host_required => host_required;
    invalid_path => invalid_path;
    smb_browse => smb_browse;
    smb_root_help => smb_root_help;
    smb_list_failed => smb_list_failed;
    smb_root_locked => smb_root_locked;
    range_unsupported => range_unsupported;
    ftp_user_required => ftp_user_required;
    local_ip => local_ip;
    folder_required => folder_required;
    share_user => share_user;
    share_password => share_password;
    data_missing => data_missing;
    folder_missing => folder_missing;
    port_busy => port_busy;
    drive_busy => drive_busy;
    read_remote => read_remote;
    #[cfg(windows)]
    drive_taken => drive_taken_win;
    #[cfg(unix)]
    drive_taken => drive_taken_unix;
    #[cfg(windows)]
    unmount_error => unmount_error_win;
    #[cfg(unix)]
    unmount_error => unmount_error_unix;
    cloud_error => cloud_error;
    no_links => no_links;
    invalid_name => invalid_name;
    case_conflict => case_conflict;
    id_error => id_error;
    move_root => move_root;
    delete_root => delete_root;
    type_changed => type_changed;
    system_missing => system_missing;
    acl_error => acl_error;
    unsynced => unsynced;
    smb_account => smb_account;
    share_unavailable => share_unavailable;
    not_remote => not_remote;
    unsupported_name => unsupported_name;
    dav_xml => dav_xml;
    dav_redirect => dav_redirect;
    file_size => file_size;
    missing_range => missing_range;
    wrong_offset => wrong_offset;
    changed => changed;
    not_dir => not_dir;
    not_file => not_file;
    disk_share => disk_share;
    ftp_connect => ftp_connect;
    ftp_list => ftp_list;
    sftp_user_required => sftp_user_required;
    key_path_invalid => key_path_invalid;
    sftp_key_read => sftp_key_read;
    sftp_key_encrypted => sftp_key_encrypted;
    sftp_key_invalid => sftp_key_invalid;
    sftp_auth_failed => sftp_auth_failed;
    sftp_connect => sftp_connect;
    sftp_host_store => sftp_host_store;
    sftp_host_key_rejected => sftp_host_key_rejected;
    openlist_help_managed => openlist_help_managed;
    openlist_help_external => openlist_help_external;
    openlist_managed => openlist_managed;
    openlist_bin => openlist_bin;
    openlist_bin_hint => openlist_bin_hint;
    openlist_download => openlist_download;
    openlist_update => openlist_update;
    openlist_not_installed => openlist_not_installed;
    openlist_extracting => openlist_extracting;
    openlist_manage => openlist_manage;
    openlist_path_hint => openlist_path_hint;
    openlist_server_hint => openlist_server_hint;
    openlist_bin_invalid => openlist_bin_invalid;
    openlist_bin_missing => openlist_bin_missing;
    openlist_password_required => openlist_password_required;
    openlist_asset_missing => openlist_asset_missing;
    openlist_extract_failed => openlist_extract_failed;
    openlist_start_failed => openlist_start_failed;
    openlist_running => openlist_running;
    openlist_no_storage => openlist_no_storage;
    openlist_stop => openlist_stop;
    openlist_stopped => openlist_stopped;
    nfs_help => nfs_help;
    nfs_export => nfs_export;
    nfs_uid_gid => nfs_uid_gid;
    nfs_uid_invalid => nfs_uid_invalid;
    nfs_connect => nfs_connect;
    dlna_help => dlna_help;
    dlna_devices => dlna_devices;
    dlna_scan => dlna_scan;
    dlna_scan_hint => dlna_scan_hint;
    dlna_url => dlna_url;
    dlna_none_found => dlna_none_found;
    dlna_no_service => dlna_no_service;
    dlna_discover_failed => dlna_discover_failed;
    dlna_connect => dlna_connect;
    dlna_xml => dlna_xml;
    dlna_readonly => dlna_readonly;
    smb_scan_hint => smb_scan_hint;
    smb_none_found => smb_none_found;
}

tmpl! {
    smb_found(count) => [("count", count.to_string())];
    dlna_found(count) => [("count", count.to_string())];
    openlist_installed(version) => [("version", version.to_string())];
    openlist_downloaded(version) => [("version", version.to_string())];
    openlist_downloading_percent(percent) => [("percent", percent.to_string())];
    openlist_downloading_bytes(mb) => [("mb", mb.to_string())];
    openlist_port_mismatch(port) => [("port", port.to_string())];
    sftp_host_key_changed(expected, actual) => [("expected", expected.to_string()), ("actual", actual.to_string())];
    update_available(version) => [("version", version.to_string())];
    update_http(status) => [("status", status.to_string())];
    update_download_http(status) => [("status", status.to_string())];
    downloading_percent(version, percent) => [("version", version.to_string()), ("percent", percent.to_string())];
    downloading_bytes(version, mb) => [("version", version.to_string()), ("mb", mb.to_string())];
    update_ready(version) => [("version", version.to_string())];
    update_save_failed(e) => [("e", e.to_string())];
    language_error(e) => [("e", e.to_string())];
    form_title(action, kind) => [("action", action.to_string()), ("kind", kind.to_string())];
    remove_body(name) => [("name", name.to_string())];
    counts(mounts, shares) => [("mounts", mounts.to_string()), ("shares", shares.to_string())];
    check_failed(e) => [("e", format!("{e:#}"))];
    tray_unavailable(e) => [("e", e.to_string())];
    save_failed(e) => [("e", e.to_string())];
    saved_name(name) => [("name", name.to_string())];
    pending(verb, name) => [("verb", verb.to_string()), ("name", name.to_string())];
    success(name, verb) => [("name", name.to_string()), ("verb", verb.to_string())];
    failure(name, verb, e) => [("name", name.to_string()), ("verb", verb.to_string()), ("e", format!("{e:#}"))];
    tray_error(e) => [("e", e.to_string())];
    port_number(port) => [("port", port.to_string())];
    startup_error(e) => [("e", format!("{e:#}"))];
    tooltip(mounts, shares) => [("mounts", mounts.to_string()), ("shares", shares.to_string())];
    map_error(error) => [("error", error.to_string())];
    not_empty(path) => [("path", path.to_string())];
    check_dir(dir) => [("dir", dir.to_string())];
    check_file(path) => [("path", path.to_string())];
    close_file(path) => [("path", path.to_string())];
    fetch_error(path) => [("path", path.to_string())];
    upload_error(path) => [("path", path.to_string())];
    sync_error(e) => [("e", format!("{e:#}"))];
    smb_error(error) => [("error", error.to_string())];
    smb_status(error) => [("error", error.to_string())];
    smb_stop(error) => [("error", error.to_string())];
    dav_http(status) => [("status", status.to_string())];
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn placeholders(s: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut rest = s;
        while let Some(open) = rest.find('{') {
            let after = &rest[open + 1..];
            let close = after.find('}').expect("unclosed placeholder");
            out.push(after[..close].to_owned());
            rest = &after[close + 1..];
        }
        out.sort();
        out
    }

    #[test]
    fn windows_ui_languages() {
        let cases = [
            (0x0804, Language::Chinese),
            (0x1004, Language::Chinese),
            (0x0404, Language::TraditionalChinese),
            (0x0c04, Language::TraditionalChinese),
            (0x1404, Language::TraditionalChinese),
            (0x7c04, Language::TraditionalChinese),
            (0x0411, Language::Japanese),
            (0x0412, Language::Korean),
            (0x0407, Language::German),
            (0x0c0a, Language::Spanish),
            (0x040c, Language::French),
            (0x0416, Language::Portuguese),
            (0x0410, Language::Italian),
            (0x0419, Language::Russian),
            (0x0401, Language::Arabic),
            (0x0439, Language::Hindi),
            (0x0421, Language::Indonesian),
            (0x041e, Language::Thai),
            (0x042a, Language::Vietnamese),
            (0x0413, Language::Dutch),
            (0x0415, Language::Polish),
            (0x0409, Language::English),
            (0, Language::English),
            (0x041d, Language::English),
        ];
        for (id, expected) in cases {
            assert_eq!(Language::from_lang_id(id), expected, "LCID {id:#06x}");
        }
    }

    #[test]
    fn unix_locales() {
        let cases = [
            ("zh_CN.UTF-8", Language::Chinese),
            ("zh-Hans", Language::Chinese),
            ("zh_SG", Language::Chinese),
            ("zh_TW.UTF-8", Language::TraditionalChinese),
            ("zh-Hant-HK", Language::TraditionalChinese),
            ("zh_MO", Language::TraditionalChinese),
            ("ja_JP.UTF-8", Language::Japanese),
            ("ko-KR", Language::Korean),
            ("de_DE.UTF-8", Language::German),
            ("es_MX", Language::Spanish),
            ("fr_FR.UTF-8", Language::French),
            ("pt_BR", Language::Portuguese),
            ("it_IT", Language::Italian),
            ("ru_RU.UTF-8", Language::Russian),
            ("ar_SA", Language::Arabic),
            ("hi_IN", Language::Hindi),
            ("id_ID", Language::Indonesian),
            ("in_ID", Language::Indonesian),
            ("th_TH", Language::Thai),
            ("vi_VN", Language::Vietnamese),
            ("nl_NL", Language::Dutch),
            ("pl_PL", Language::Polish),
            ("en_GB", Language::English),
            ("C.UTF-8", Language::English),
        ];
        for (locale, expected) in cases {
            assert_eq!(Language::from_locale(locale), expected, "{locale}");
        }
    }

    #[test]
    fn language_preference_round_trip() -> anyhow::Result<()> {
        assert_eq!(Language::ALL.len(), 18);
        let codes: BTreeSet<_> = Language::ALL.iter().map(|l| l.code()).collect();
        assert_eq!(codes.len(), 18);
        let temp = tempfile::tempdir()?;
        let dir = temp.path();
        assert_eq!(Language::load(dir), Language::system());
        for selection in Language::ALL {
            assert!(!selection.native_name().is_empty());
            selection.save(dir)?;
            assert_eq!(Language::load(dir), selection);
        }
        fs::write(dir.join(FILE), "unknown")?;
        assert_eq!(Language::load(dir), Language::system());
        Ok(())
    }

    #[test]
    fn render_does_not_reexpand_substituted_values() {
        assert_eq!(render("{verb} {name}", &[("verb", "{name}".into()), ("name", "ok".into())]), "{name} ok");
    }

    #[test]
    fn all_templates_match_english_placeholders() {
        let base = Language::English.pack();
        let pairs = |p: &Pack| -> Vec<(&'static str, &'static str)> {
            vec![
                ("smb_found", p.smb_found),
                ("dlna_found", p.dlna_found),
                ("openlist_installed", p.openlist_installed),
                ("openlist_downloaded", p.openlist_downloaded),
                ("openlist_downloading_percent", p.openlist_downloading_percent),
                ("openlist_downloading_bytes", p.openlist_downloading_bytes),
                ("openlist_port_mismatch", p.openlist_port_mismatch),
                ("sftp_host_key_changed", p.sftp_host_key_changed),
                ("update_available", p.update_available),
                ("update_http", p.update_http),
                ("update_download_http", p.update_download_http),
                ("downloading_percent", p.downloading_percent),
                ("downloading_bytes", p.downloading_bytes),
                ("update_ready", p.update_ready),
                ("update_save_failed", p.update_save_failed),
                ("language_error", p.language_error),
                ("form_title", p.form_title),
                ("remove_body", p.remove_body),
                ("counts", p.counts),
                ("check_failed", p.check_failed),
                ("tray_unavailable", p.tray_unavailable),
                ("save_failed", p.save_failed),
                ("saved_name", p.saved_name),
                ("pending", p.pending),
                ("success", p.success),
                ("failure", p.failure),
                ("tray_error", p.tray_error),
                ("port_number", p.port_number),
                ("startup_error", p.startup_error),
                ("tooltip", p.tooltip),
                ("map_error", p.map_error),
                ("not_empty", p.not_empty),
                ("check_dir", p.check_dir),
                ("check_file", p.check_file),
                ("close_file", p.close_file),
                ("fetch_error", p.fetch_error),
                ("upload_error", p.upload_error),
                ("sync_error", p.sync_error),
                ("smb_error", p.smb_error),
                ("smb_status", p.smb_status),
                ("smb_stop", p.smb_stop),
                ("dav_http", p.dav_http),
            ]
        };
        let expected = pairs(base);
        for lang in Language::ALL {
            let p = lang.pack();
            for ((key, tmpl), (_, en_tmpl)) in pairs(p).into_iter().zip(&expected) {
                assert!(!tmpl.is_empty(), "{lang:?}.{key} is empty");
                assert_eq!(
                    placeholders(tmpl),
                    placeholders(en_tmpl),
                    "{lang:?}.{key} placeholder mismatch"
                );
            }
            assert!(!p.language_saved.is_empty(), "{lang:?}.language_saved");
            assert!(!p.mount.is_empty(), "{lang:?}.mount");
        }
    }
}
