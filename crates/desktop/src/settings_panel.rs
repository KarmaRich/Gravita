//! 桌面端 5 分类选项设置纯数据输入状态与系统目录选择/打开/窗口置顶辅助模块（零 UI 框架绑定）

use idm_core::AppSettings;
use std::path::{Path, PathBuf};

/// 选项弹窗 5 大分类标签页（严格对齐 ARIA2_OPTIONS.md）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    General,
    Connection,
    HttpProxy,
    BitTorrent,
    EngineSession,
}

impl SettingsTab {
    pub fn all() -> [(Self, &'static str); 5] {
        [
            (Self::General, "常规与保存"),
            (Self::Connection, "连接与限速"),
            (Self::HttpProxy, "HTTP 与代理"),
            (Self::BitTorrent, "BT 与磁力"),
            (Self::EngineSession, "引擎与会话"),
        ]
    }
}

/// 选项弹窗全量纯数据输入状态集合
#[derive(Debug, Clone)]
pub struct SettingsForm {
    // 1. 常规与保存
    pub download_dir: String,
    pub file_allocation: String,
    pub disk_cache: String,
    pub continue_download: bool,
    pub allow_overwrite: bool,
    pub auto_file_renaming: bool,
    pub remote_time: bool,
    pub enable_notifications: bool,
    pub auto_start: bool,
    pub auto_check_update: bool,
    // 2. 连接与限速
    pub max_concurrent: String,
    pub split: String,
    pub max_conn_per_server: String,
    pub min_split_size: String,
    pub speed_limit: String,
    pub upload_limit: String,
    pub lowest_speed_limit: String,
    // 3. HTTP 与代理
    pub proxy: String,
    pub no_proxy: String,
    pub user_agent: String,
    pub connect_timeout: String,
    pub timeout_secs: String,
    pub max_tries: String,
    pub retry_wait: String,
    pub check_certificate: bool,
    pub http_accept_gzip: bool,
    // 4. BT 与磁力
    pub bt_max_peers: String,
    pub seed_ratio: String,
    pub seed_time: String,
    pub bt_tracker: String,
    pub enable_dht: bool,
    pub enable_peer_exchange: bool,
    pub bt_save_metadata: bool,
    // 5. 引擎与会话
    pub rpc_secret: String,
    pub save_session_interval: String,
    pub enable_session_persistence: bool,
    pub disable_ipv6: bool,
}

impl SettingsForm {
    pub fn from_settings(s: &AppSettings) -> Self {
        Self {
            download_dir: s.default_download_dir.to_string_lossy().into_owned(),
            file_allocation: s.file_allocation.clone(),
            disk_cache: s.disk_cache.clone(),
            continue_download: s.continue_download,
            allow_overwrite: s.allow_overwrite,
            auto_file_renaming: s.auto_file_renaming,
            remote_time: s.remote_time,
            enable_notifications: s.enable_notifications,
            auto_start: s.auto_start,
            auto_check_update: s.auto_check_update,
            max_concurrent: s.max_concurrent_downloads.to_string(),
            split: s.default_split.to_string(),
            max_conn_per_server: s.max_connection_per_server.to_string(),
            min_split_size: s.min_split_size.clone(),
            speed_limit: s.max_overall_download_limit.clone(),
            upload_limit: s.max_overall_upload_limit.clone(),
            lowest_speed_limit: s.lowest_speed_limit.clone(),
            proxy: s.proxy.clone().unwrap_or_default(),
            no_proxy: s.no_proxy.clone().unwrap_or_default(),
            user_agent: s.user_agent.clone().unwrap_or_default(),
            connect_timeout: s.connect_timeout_secs.to_string(),
            timeout_secs: s.timeout_secs.to_string(),
            max_tries: s.max_tries.to_string(),
            retry_wait: s.retry_wait_secs.to_string(),
            check_certificate: s.check_certificate,
            http_accept_gzip: s.http_accept_gzip,
            bt_max_peers: s.bt_max_peers.to_string(),
            seed_ratio: s.seed_ratio.clone(),
            seed_time: s.seed_time.clone(),
            bt_tracker: s.bt_tracker.clone().unwrap_or_default(),
            enable_dht: s.enable_dht,
            enable_peer_exchange: s.enable_peer_exchange,
            bt_save_metadata: s.bt_save_metadata,
            rpc_secret: s.aria2.secret.clone().unwrap_or_default(),
            save_session_interval: s.save_session_interval_secs.to_string(),
            enable_session_persistence: s.enable_session_persistence,
            disable_ipv6: s.disable_ipv6,
        }
    }

    pub fn apply_to(&self, s: &mut AppSettings) {
        let non_empty = |v: &str| {
            let t = v.trim();
            (!t.is_empty()).then(|| t.to_string())
        };

        if let Some(d) = non_empty(&self.download_dir) { s.default_download_dir = PathBuf::from(d); }
        if let Some(a) = non_empty(&self.file_allocation) { s.file_allocation = a; }
        if let Some(c) = non_empty(&self.disk_cache) { s.disk_cache = c; }
        s.continue_download = self.continue_download;
        s.allow_overwrite = self.allow_overwrite;
        s.auto_file_renaming = self.auto_file_renaming;
        s.remote_time = self.remote_time;
        s.enable_notifications = self.enable_notifications;
        s.auto_start = self.auto_start;
        s.auto_check_update = self.auto_check_update;

        if let Ok(v) = self.max_concurrent.trim().parse::<u32>() { s.max_concurrent_downloads = v.clamp(1, 32); }
        if let Ok(v) = self.split.trim().parse::<u32>() { s.default_split = v.clamp(1, 64); }
        if let Ok(v) = self.max_conn_per_server.trim().parse::<u32>() { s.max_connection_per_server = v.clamp(1, 64); }
        if let Some(v) = non_empty(&self.min_split_size) { s.min_split_size = v; }
        s.max_overall_download_limit = non_empty(&self.speed_limit).unwrap_or_else(|| "0".into());
        s.max_overall_upload_limit = non_empty(&self.upload_limit).unwrap_or_else(|| "0".into());
        s.lowest_speed_limit = non_empty(&self.lowest_speed_limit).unwrap_or_else(|| "0".into());

        s.proxy = non_empty(&self.proxy);
        s.no_proxy = non_empty(&self.no_proxy);
        s.user_agent = non_empty(&self.user_agent);
        if let Ok(v) = self.connect_timeout.trim().parse::<u32>() { s.connect_timeout_secs = v.clamp(5, 600); }
        if let Ok(v) = self.timeout_secs.trim().parse::<u32>() { s.timeout_secs = v.clamp(5, 600); }
        if let Ok(v) = self.max_tries.trim().parse::<u32>() { s.max_tries = v; }
        if let Ok(v) = self.retry_wait.trim().parse::<u32>() { s.retry_wait_secs = v; }
        s.check_certificate = self.check_certificate;
        s.http_accept_gzip = self.http_accept_gzip;

        if let Ok(v) = self.bt_max_peers.trim().parse::<u32>() { s.bt_max_peers = v; }
        if let Some(v) = non_empty(&self.seed_ratio) { s.seed_ratio = v; }
        s.seed_time = non_empty(&self.seed_time).unwrap_or_else(|| "0".into());
        s.bt_tracker = non_empty(&self.bt_tracker);
        s.enable_dht = self.enable_dht;
        s.enable_peer_exchange = self.enable_peer_exchange;
        s.bt_save_metadata = self.bt_save_metadata;

        s.aria2.secret = non_empty(&self.rpc_secret);
        if let Ok(v) = self.save_session_interval.trim().parse::<u32>() { s.save_session_interval_secs = v.clamp(10, 3600); }
        s.enable_session_persistence = self.enable_session_persistence;
        s.disable_ipv6 = self.disable_ipv6;
    }
}

pub fn pick_directory(initial: Option<&Path>) -> Option<PathBuf> {
    let mut dialog = rfd::FileDialog::new();
    if let Some(dir) = initial.filter(|p| p.is_dir()) {
        dialog = dialog.set_directory(dir);
    }
    dialog.pick_folder()
}

pub fn open_directory(path: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    { std::process::Command::new("explorer").arg(path).spawn()?; }
    #[cfg(target_os = "macos")]
    { std::process::Command::new("open").arg(path).spawn()?; }
    #[cfg(all(unix, not(target_os = "macos")))]
    { std::process::Command::new("xdg-open").arg(path).spawn()?; }
    Ok(())
}

pub fn reveal_file_in_directory(file_path: &Path, fallback_dir: &Path) -> std::io::Result<()> {
    if file_path.exists() {
        #[cfg(windows)]
        {
            std::process::Command::new("explorer")
                .arg(format!("/select,{}", file_path.display()))
                .spawn()?;
        }
        #[cfg(target_os = "macos")]
        {
            std::process::Command::new("open")
                .args(["-R", &file_path.to_string_lossy()])
                .spawn()?;
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            open_directory(fallback_dir)?;
        }
        Ok(())
    } else {
        open_directory(fallback_dir)
    }
}

pub fn open_file(file_path: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    { std::process::Command::new("explorer").arg(file_path).spawn()?; }
    #[cfg(target_os = "macos")]
    { std::process::Command::new("open").arg(file_path).spawn()?; }
    #[cfg(all(unix, not(target_os = "macos")))]
    { std::process::Command::new("xdg-open").arg(file_path).spawn()?; }
    Ok(())
}

pub fn open_url_in_browser(url: &str) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::process::Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", url])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()?;
    }
    #[cfg(target_os = "macos")]
    { std::process::Command::new("open").arg(url).spawn()?; }
    #[cfg(all(unix, not(target_os = "macos")))]
    { std::process::Command::new("xdg-open").arg(url).spawn()?; }
    Ok(())
}

pub fn bring_window_to_front(title: &str) {
    #[cfg(windows)]
    {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        #[repr(C)]
        #[derive(Default, Clone, Copy)]
        struct WinRect {
            left: i32,
            top: i32,
            right: i32,
            bottom: i32,
        }
        #[repr(C)]
        struct MonitorInfo {
            cb_size: u32,
            rc_monitor: WinRect,
            rc_work: WinRect,
            dw_flags: u32,
        }
        #[link(name = "user32")]
        unsafe extern "system" {
            fn FindWindowW(class_name: *const u16, window_name: *const u16) -> isize;
            fn ShowWindow(hwnd: isize, cmd_show: i32) -> i32;
            fn GetWindowRect(hwnd: isize, rect: *mut WinRect) -> i32;
            fn MonitorFromRect(rect: *const WinRect, flags: u32) -> isize;
            fn MonitorFromWindow(hwnd: isize, flags: u32) -> isize;
            fn GetMonitorInfoW(monitor: isize, info: *mut MonitorInfo) -> i32;
            fn SetWindowPos(hwnd: isize, after: isize, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> i32;
            fn SetForegroundWindow(hwnd: isize) -> i32;
            fn InvalidateRect(hwnd: isize, rect: *const WinRect, erase: i32) -> i32;
        }
        let wide: Vec<u16> = OsStr::new(title).encode_wide().chain(Some(0)).collect();
        unsafe {
            let hwnd = FindWindowW(std::ptr::null(), wide.as_ptr());
            if hwnd != 0 {
                ShowWindow(hwnd, 9); // SW_RESTORE

                // 多显示器热插拔/切换后校验窗口是否落在可见屏幕内且尺寸正常，否则自动拉回主屏幕居中
                let mut rect = WinRect::default();
                let mut need_reposition = false;
                if GetWindowRect(hwnd, &mut rect) != 0 {
                    let w = rect.right - rect.left;
                    let h = rect.bottom - rect.top;
                    let on_any_monitor = MonitorFromRect(&rect, 0 /* MONITOR_DEFAULTTONULL */) != 0;
                    if !on_any_monitor || w < 200 || h < 150 {
                        need_reposition = true;
                    }
                }
                if need_reposition {
                    let hmon = MonitorFromWindow(hwnd, 1 /* MONITOR_DEFAULTTOPRIMARY */);
                    let mut mi = MonitorInfo {
                        cb_size: std::mem::size_of::<MonitorInfo>() as u32,
                        rc_monitor: WinRect::default(),
                        rc_work: WinRect::default(),
                        dw_flags: 0,
                    };
                    if hmon != 0 && GetMonitorInfoW(hmon, &mut mi) != 0 {
                        let work_w = (mi.rc_work.right - mi.rc_work.left).max(640);
                        let work_h = (mi.rc_work.bottom - mi.rc_work.top).max(480);
                        let cur_w = rect.right - rect.left;
                        let cur_h = rect.bottom - rect.top;
                        let target_w = if cur_w >= 200 && cur_w <= work_w { cur_w } else { 1080.min(work_w - 40) };
                        let target_h = if cur_h >= 150 && cur_h <= work_h { cur_h } else { 680.min(work_h - 40) };
                        let x = mi.rc_work.left + (work_w - target_w) / 2;
                        let y = mi.rc_work.top + (work_h - target_h) / 2;
                        SetWindowPos(hwnd, 0, x, y, target_w, target_h, 0x0044 /* SWP_SHOWWINDOW | SWP_NOZORDER */);
                    }
                }

                SetWindowPos(hwnd, -1, 0, 0, 0, 0, 0x0043);
                SetWindowPos(hwnd, -2, 0, 0, 0, 0, 0x0043);
                SetForegroundWindow(hwnd);
                InvalidateRect(hwnd, std::ptr::null(), 1);
            }
        }
    }
    #[cfg(not(windows))]
    { let _ = title; }
}

pub fn hide_window(title: &str) {
    #[cfg(windows)]
    {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "user32")]
        unsafe extern "system" {
            fn FindWindowW(class_name: *const u16, window_name: *const u16) -> isize;
            fn ShowWindow(hwnd: isize, cmd_show: i32) -> i32;
        }
        let wide: Vec<u16> = OsStr::new(title).encode_wide().chain(Some(0)).collect();
        unsafe {
            let hwnd = FindWindowW(std::ptr::null(), wide.as_ptr());
            if hwnd != 0 {
                ShowWindow(hwnd, 0);
            }
        }
    }
    #[cfg(not(windows))]
    { let _ = title; }
}
