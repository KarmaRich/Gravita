//! 基于 CPUI (纯 CPU 超轻量渲染引擎) 的 Gravita 主窗口应用

use crate::engine::{DownloadEngine, EngineCommand, EngineSnapshot};
use crate::settings_panel::{
    SettingsForm, SettingsTab, bring_window_to_front, hide_window, open_file,
    reveal_file_in_directory,
};
use crate::state::{
    DesktopState, SidebarFilter, format_bytes, format_eta, format_speed, task_progress,
};
use crate::system::send_system_notification;
use crate::tray::start_system_tray;
use cpui::{App, AppControl, Appearance, Color, Rect, Ui, Waker, Window};
use idm_core::{
    AppSettings, CURRENT_VERSION, DownloadStatus, DownloadTask, FileCategory, NewDownloadRequest,
    UpdateInfo, UrlProbeInfo, check_github_update, probe_download_url,
};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddTaskTab {
    Basic,
    HttpAdvanced,
}

#[derive(Debug, Clone, Default)]
pub struct AddTaskForm {
    pub url: String,
    pub filename: String,
    pub save_dir: String,
    pub speed_limit: String,
    pub allow_overwrite: bool,
    pub use_proxy: bool,
    pub referer: String,
    pub user_agent: String,
    pub cookie: String,
    pub proxy: String,
    pub probe_status: Option<String>,
    pub probe_seq: u64,
    pub replace_gid: Option<String>,
}

impl AddTaskForm {
    pub fn build_headers(&self) -> Vec<String> {
        let mut h = Vec::new();
        if !self.referer.trim().is_empty() {
            h.push(format!("Referer: {}", self.referer.trim()));
        }
        if !self.user_agent.trim().is_empty() {
            h.push(format!("User-Agent: {}", self.user_agent.trim()));
        }
        if !self.cookie.trim().is_empty() {
            h.push(format!("Cookie: {}", self.cookie.trim()));
        }
        h
    }
}

enum BgEvent {
    ProbeResult {
        seq: u64,
        is_replacing: bool,
        res: Result<UrlProbeInfo, String>,
    },
    UpdateResult {
        manual: bool,
        res: Result<Option<UpdateInfo>, String>,
    },
}

pub struct GravitaApp {
    pub state: DesktopState,
    pub engine: DownloadEngine,
    pub snapshot: EngineSnapshot,
    pub add_tab: AddTaskTab,
    pub settings_tab: SettingsTab,
    pub add_form: AddTaskForm,
    pub batch_urls: String,
    pub batch_save_dir: String,
    pub batch_use_proxy: bool,
    pub settings_form: SettingsForm,
    pub search_query: String,
    pub last_task_statuses: HashMap<String, DownloadStatus>,
    pub notice: Option<String>,
    pub update_prompt: Option<UpdateInfo>,
    pub checking_update: bool,
    pub about_update_status: Option<String>,
    pub pending_update_installer: Option<PathBuf>,
    bg_tx: Sender<BgEvent>,
    bg_rx: Receiver<BgEvent>,
    ticker_started: bool,
    startup_update_checked: bool,
    open_add_next_frame: bool,
    open_update_next_frame: bool,
    theme_applied: bool,
    category_pill: Option<FileCategory>,
    speed_history: VecDeque<u64>,
}

impl GravitaApp {
    pub fn new() -> Self {
        let mut state = DesktopState::new();
        if let Ok(loaded) = AppSettings::load_from_file(&AppSettings::default_config_path()) {
            state.settings = loaded;
        }
        let engine = DownloadEngine::start(
            state.settings.aria2.clone(),
            state.settings.to_aria2_startup_args(),
            state.settings.bridge_port,
            state.settings.bridge_token.clone(),
        );
        engine.send(EngineCommand::ApplyGlobalOptions(
            state.settings.to_aria2_global_options(),
        ));
        start_system_tray(engine.command_sender());

        let preferred_dir = state
            .settings
            .last_save_dir
            .as_ref()
            .unwrap_or(&state.settings.default_download_dir)
            .to_string_lossy()
            .into_owned();
        let settings_form = SettingsForm::from_settings(&state.settings);
        let (bg_tx, bg_rx) = channel();

        Self {
            state,
            engine,
            snapshot: EngineSnapshot::default(),
            add_tab: AddTaskTab::Basic,
            settings_tab: SettingsTab::General,
            add_form: AddTaskForm {
                save_dir: preferred_dir.clone(),
                allow_overwrite: settings_form.allow_overwrite,
                ..Default::default()
            },
            batch_urls: String::new(),
            batch_save_dir: preferred_dir,
            batch_use_proxy: false,
            settings_form,
            search_query: String::new(),
            last_task_statuses: HashMap::new(),
            notice: None,
            update_prompt: None,
            checking_update: false,
            about_update_status: None,
            pending_update_installer: None,
            bg_tx,
            bg_rx,
            ticker_started: false,
            startup_update_checked: false,
            open_add_next_frame: false,
            open_update_next_frame: false,
            theme_applied: false,
            category_pill: None,
            speed_history: VecDeque::from(vec![0u64; 36]),
        }
    }
}

impl GravitaApp {
    fn open_add_with_request(&mut self, req: NewDownloadRequest, waker: Waker) {
        let filename = req.inferred_filename();
        let cat = FileCategory::from_filename(&filename);
        let auto_cat_dir = self.state.settings.resolve_save_dir(cat);
        let preferred_dir = req
            .save_dir
            .as_ref()
            .or(self.state.settings.last_save_dir.as_ref())
            .unwrap_or(&auto_cat_dir)
            .to_string_lossy()
            .into_owned();

        self.add_form.url = req.url;
        self.add_form.filename = filename;
        self.add_form.save_dir = preferred_dir;
        self.add_form.referer = extract_header(&req.headers, "referer").unwrap_or_default();
        self.add_form.user_agent = extract_header(&req.headers, "user-agent").unwrap_or_default();
        self.add_form.cookie = extract_header(&req.headers, "cookie").unwrap_or_default();
        self.add_form.proxy.clear();
        self.add_form.allow_overwrite = self.state.settings.allow_overwrite;
        self.add_form.use_proxy = false;
        self.add_form.replace_gid = None;
        self.add_tab = AddTaskTab::Basic;
        self.open_add_next_frame = true;
        self.notice = Some("已捕获下载请求，请确认目录与设置后点击「开始下载」".into());
        self.trigger_url_probe(waker);
    }

    pub fn trigger_url_probe(&mut self, waker: Waker) {
        let url = self.add_form.url.trim().to_string();
        if url.is_empty() {
            self.add_form.probe_status = Some("请先输入有效的下载链接".into());
            return;
        }
        self.add_form.probe_seq += 1;
        let seq = self.add_form.probe_seq;
        let is_replacing = self.add_form.replace_gid.is_some();
        let headers = self.add_form.build_headers();
        let proxy = self
            .state
            .settings
            .resolve_task_proxy(self.add_form.use_proxy, Some(&self.add_form.proxy));
        self.add_form.probe_status = Some("正在连接服务器探测文件信息...".into());

        let tx = self.bg_tx.clone();
        std::thread::spawn(move || {
            let res = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|e| e.to_string())
                .and_then(|rt| rt.block_on(probe_download_url(&url, &headers, proxy.as_deref())));
            let _ = tx.send(BgEvent::ProbeResult {
                seq,
                is_replacing,
                res,
            });
            waker.wake();
        });
    }

    pub fn trigger_update_check(&mut self, manual: bool, waker: Waker) {
        if self.checking_update {
            return;
        }
        self.checking_update = true;
        if manual {
            self.about_update_status = Some("正在连接 GitHub Releases 检查更新...".into());
            self.notice = Some("正在检查 GitHub 最新版本...".into());
        }
        let proxy = self.state.settings.proxy.clone();
        let tx = self.bg_tx.clone();
        std::thread::spawn(move || {
            if !manual {
                std::thread::sleep(std::time::Duration::from_secs(2));
            }
            let res = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|e| e.to_string())
                .and_then(|rt| rt.block_on(check_github_update(proxy.as_deref())));
            let _ = tx.send(BgEvent::UpdateResult { manual, res });
            waker.wake();
        });
    }

    fn visible_tasks(&self) -> Vec<DownloadTask> {
        let kw = self.search_query.trim().to_ascii_lowercase();
        let mut list: Vec<(usize, DownloadTask)> = self
            .snapshot
            .tasks
            .iter()
            .cloned()
            .enumerate()
            .filter(|(_, t)| match self.state.active_filter {
                SidebarFilter::All => true,
                SidebarFilter::Active => t.status == DownloadStatus::Active,
                SidebarFilter::Waiting => t.status == DownloadStatus::Waiting,
                SidebarFilter::Paused => t.status == DownloadStatus::Paused,
                SidebarFilter::Completed => t.status == DownloadStatus::Completed,
                SidebarFilter::Error => t.status == DownloadStatus::Error,
                SidebarFilter::Category(cat) => t.category == cat,
            })
            .filter(|(_, t)| {
                self.category_pill
                    .map(|cat| t.category == cat)
                    .unwrap_or(true)
            })
            .filter(|(_, t)| {
                kw.is_empty()
                    || t.filename.to_ascii_lowercase().contains(&kw)
                    || t.url.to_ascii_lowercase().contains(&kw)
            })
            .collect();

        list.sort_by(|(ia, a), (ib, b)| {
            b.created_at_ms
                .cmp(&a.created_at_ms)
                .then_with(|| ib.cmp(ia))
        });
        list.into_iter().map(|(_, t)| t).collect()
    }

    fn count_for(&self, filter: SidebarFilter) -> usize {
        self.snapshot
            .tasks
            .iter()
            .filter(|t| match filter {
                SidebarFilter::All => true,
                SidebarFilter::Active => t.status == DownloadStatus::Active,
                SidebarFilter::Waiting => t.status == DownloadStatus::Waiting,
                SidebarFilter::Paused => t.status == DownloadStatus::Paused,
                SidebarFilter::Completed => t.status == DownloadStatus::Completed,
                SidebarFilter::Error => t.status == DownloadStatus::Error,
                SidebarFilter::Category(cat) => t.category == cat,
            })
            .count()
    }
}

impl App for GravitaApp {
    fn close_requested(&mut self, _window: Window) -> bool {
        hide_window("Gravita 下载器");
        false
    }

    fn update(&mut self, app: &mut AppControl<'_>) {
        if !self.ticker_started {
            self.ticker_started = true;
            let waker = app.waker();
            std::thread::spawn(move || loop {
                std::thread::sleep(std::time::Duration::from_millis(500));
                waker.wake();
            });
        }
        if !self.startup_update_checked {
            self.startup_update_checked = true;
            if self.state.settings.auto_check_update {
                self.trigger_update_check(false, app.waker());
            }
        }

        // 1. 同步后台下载引擎快照 + 检测完成/失败通知 + 更新包自动拉起安装
        let next = self.engine.snapshot();
        if self.state.settings.enable_notifications {
            for t in &next.tasks {
                if let Some(prev) = self.last_task_statuses.get(&t.id) {
                    if *prev != DownloadStatus::Completed && t.status == DownloadStatus::Completed {
                        send_system_notification("Gravita 下载完成", format!("已完成下载: {}", t.filename));
                    } else if *prev != DownloadStatus::Error && t.status == DownloadStatus::Error {
                        send_system_notification("Gravita 下载失败", format!("下载出错: {}", t.filename));
                    }
                }
            }
        }
        self.last_task_statuses = next.tasks.iter().map(|t| (t.id.clone(), t.status)).collect();

        if let Some(installer_path) = self.pending_update_installer.clone() {
            if next.tasks.iter().any(|t| {
                t.status == DownloadStatus::Completed && t.full_path() == installer_path
            }) {
                self.pending_update_installer = None;
                #[cfg(windows)]
                if installer_path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
                {
                    let mut cmd = std::process::Command::new(&installer_path);
                    if let Ok(exe) = std::env::current_exe() {
                        if let Some(dir) = exe.parent() {
                            cmd.arg(format!("/D={}", dir.display()));
                        }
                    }
                    let _ = cmd.spawn();
                    self.engine.send(EngineCommand::ShutdownAndExit);
                } else {
                    let _ = open_file(&installer_path);
                }
                #[cfg(not(windows))]
                {
                    let _ = open_file(&installer_path);
                }
            }
        }
        if self.speed_history.len() >= 36 {
            self.speed_history.pop_front();
        }
        self.speed_history.push_back(next.global_download_speed);
        self.snapshot = next;

        // 2. 检查来自浏览器插件的待确认下载请求
        if let Some(req) = self.engine.pop_pending_request() {
            self.open_add_with_request(req, app.waker());
            bring_window_to_front("Gravita 下载器");
        }

        // 3. 消费后台异步探测与更新检测结果
        while let Ok(ev) = self.bg_rx.try_recv() {
            match ev {
                BgEvent::ProbeResult {
                    seq,
                    is_replacing,
                    res,
                } => {
                    if self.add_form.probe_seq != seq {
                        continue;
                    }
                    match res {
                        Ok(info) => {
                            let sz = info.total_bytes.map(format_bytes).unwrap_or_else(|| "未知大小".into());
                            let r = if info.resumable { "支持多线程分片/续传" } else { "单线程流式下载" };
                            self.add_form.probe_status = Some(format!(
                                "大小: {sz}  |  分类: {}  |  {r}",
                                info.category.display_name()
                            ));
                            if !is_replacing {
                                let cur = self.add_form.filename.trim();
                                if cur.is_empty() || cur == "download.bin" {
                                    self.add_form.filename = info.filename;
                                }
                                if self.state.settings.last_save_dir.is_none()
                                    && self.add_form.save_dir.trim().is_empty()
                                {
                                    self.add_form.save_dir = self
                                        .state
                                        .settings
                                        .resolve_save_dir(info.category)
                                        .to_string_lossy()
                                        .into_owned();
                                }
                            }
                        }
                        Err(e) => self.add_form.probe_status = Some(e),
                    }
                }
                BgEvent::UpdateResult { manual, res } => {
                    self.checking_update = false;
                    match res {
                        Ok(Some(info)) => {
                            let ignored = !manual
                                && self.state.settings.ignored_update_version.as_deref()
                                    == Some(info.latest_version.as_str());
                            if !ignored {
                                self.about_update_status = Some(format!("发现新版本: {}", info.latest_version));
                                self.notice = Some(format!("发现新版本 Gravita {}", info.latest_version));
                                self.update_prompt = Some(info);
                                self.open_update_next_frame = true;
                            }
                        }
                        Ok(None) if manual => {
                            let msg = format!("✓ 当前已是最新版本 (v{CURRENT_VERSION})");
                            self.about_update_status = Some(msg.clone());
                            self.notice = Some(msg);
                        }
                        Err(err) if manual => {
                            self.about_update_status = Some(err.clone());
                            self.notice = Some(err);
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    fn ui(&mut self, ui: &mut Ui<'_>) {
        if !self.theme_applied {
            self.theme_applied = true;
            ui.set_appearance(parse_appearance(&self.state.settings.theme_mode));
        }
        if std::mem::take(&mut self.open_add_next_frame) {
            ui.open_dialog("add_task");
        }
        if std::mem::take(&mut self.open_update_next_frame) {
            ui.close_dialog("about");
            ui.open_dialog("update");
        }

        // 方案 A：极简现代工作台布局（左侧导航+实时网速曲线，右侧顶栏+分类胶囊+卡片流）
        ui.row().fill().children(|ui| {
            self.render_sidebar(ui);
            ui.column().fill().children(|ui| {
                self.render_main_header(ui);
                ui.separator();
                self.render_task_list(ui);
                self.render_inspector(ui);
                self.render_footer_bar(ui);
            });
        });

        // 渲染所有模态弹窗（CPUI 原生居中遮罩，彻底防穿透）
        self.render_add_task_dialog(ui);
        self.render_batch_dialog(ui);
        self.render_settings_dialog(ui);
        self.render_about_dialog(ui);
        self.render_update_dialog(ui);
        self.render_clear_tasks_dialog(ui);
    }
}

impl GravitaApp {
    fn open_new_task_dialog(&mut self, ui: &mut Ui<'_>) {
        let mut dir = self
            .state
            .settings
            .last_save_dir
            .as_ref()
            .unwrap_or(&self.state.settings.default_download_dir)
            .to_string_lossy()
            .into_owned();
        let mut auto_probed = false;
        if let Some(clip) = ui.clipboard_text() {
            let trimmed = clip.trim();
            if trimmed.starts_with("http://")
                || trimmed.starts_with("https://")
                || trimmed.starts_with("magnet:?")
            {
                let inferred = NewDownloadRequest {
                    url: trimmed.to_string(),
                    filename: None,
                    save_dir: None,
                    headers: vec![],
                    auto_start: true,
                }
                .inferred_filename();
                if self.state.settings.last_save_dir.is_none() {
                    dir = self
                        .state
                        .settings
                        .resolve_save_dir(FileCategory::from_filename(&inferred))
                        .to_string_lossy()
                        .into_owned();
                }
                self.add_form.url = trimmed.to_string();
                self.add_form.filename = inferred;
                auto_probed = true;
            }
        }
        self.add_form.save_dir = dir;
        self.add_form.proxy.clear();
        self.add_form.allow_overwrite = self.state.settings.allow_overwrite;
        self.add_form.use_proxy = false;
        self.add_form.replace_gid = None;
        self.add_form.probe_status = None;
        self.add_tab = AddTaskTab::Basic;
        ui.open_dialog("add_task");
        if auto_probed {
            self.trigger_url_probe(ui.waker());
        }
    }

    fn render_sidebar(&mut self, ui: &mut Ui<'_>) {
        let theme = ui.theme();
        let nodes = [
            (SidebarFilter::All, "❖ 全部任务"),
            (SidebarFilter::Active, "● 正在下载"),
            (SidebarFilter::Completed, "✓ 已完成"),
            (SidebarFilter::Paused, "❚❚ 已暂停"),
            (SidebarFilter::Waiting, "◔ 等待队列"),
            (SidebarFilter::Error, "⚠ 下载出错"),
        ];

        ui.column()
            .w(212)
            .h_fill()
            .p(12)
            .gap(10)
            .bg(theme.surface)
            .children(|ui| {
                // 1. 品牌标识 + 引擎在线状态
                ui.row().w_fill().items_center().gap(6).children(|ui| {
                    ui.heading("Gravita");
                    ui.text(format!("v{CURRENT_VERSION}")).text_sm().muted();
                    ui.spacer();
                    let dot_color = if self.snapshot.connected {
                        Color::hex(0x2da44e)
                    } else {
                        theme.muted_foreground
                    };
                    ui.canvas(8, 8).paint(|p| {
                        p.rounded(Rect::new(0.0, 0.0, 8.0, 8.0), 4.0, dot_color);
                    });
                });

                // 2. 主操作按钮：新建下载 + 批量
                ui.row().w_fill().gap(6).items_center().children(|ui| {
                    if ui.button("＋ 新建下载").primary().w(144).clicked() {
                        self.open_new_task_dialog(ui);
                    }
                    if ui.button("▤").outline().w(38).clicked() {
                        self.batch_save_dir = self
                            .state
                            .settings
                            .last_save_dir
                            .as_ref()
                            .unwrap_or(&self.state.settings.default_download_dir)
                            .to_string_lossy()
                            .into_owned();
                        self.batch_use_proxy = false;
                        ui.open_dialog("batch_task");
                    }
                });

                ui.separator();

                // 3. 状态导航
                ui.column().w_fill().gap(3).children(|ui| {
                    for (filter, label) in nodes {
                        let count = self.count_for(filter);
                        let active = self.state.active_filter == filter;
                        let text = format!("{label}  ({count})");
                        let btn = ui.button(&text).w_fill();
                        let resp = if active { btn.primary() } else { btn.ghost() };
                        if resp.clicked() {
                            self.state.active_filter = filter;
                        }
                    }
                });

                ui.spacer();

                // 4. 实时网速迷你折线图卡片
                let speed_str = format_speed(self.snapshot.global_download_speed);
                let history: Vec<u64> = self.speed_history.iter().copied().collect();
                let accent = theme.accent;
                let track = theme.border;
                ui.column()
                    .w_fill()
                    .p(8)
                    .gap(6)
                    .rounded(8)
                    .border(1, theme.border)
                    .children(|ui| {
                        ui.row().w_fill().items_center().children(|ui| {
                            ui.text("实时速率").text_sm().muted();
                            ui.spacer();
                            ui.text(&speed_str).text_sm();
                        });
                        ui.canvas(170, 34).paint(|p| {
                            let (w, h) = p.size();
                            p.line((0.0, h - 1.0), (w, h - 1.0), 1.0, track);
                            let max_v = history.iter().copied().max().unwrap_or(0).max(1024);
                            let n = history.len().max(2);
                            let step = w / (n - 1) as f32;
                            for i in 1..history.len() {
                                let x0 = (i - 1) as f32 * step;
                                let x1 = i as f32 * step;
                                let y0 = h - 2.0 - (history[i - 1] as f32 / max_v as f32) * (h - 6.0);
                                let y1 = h - 2.0 - (history[i] as f32 / max_v as f32) * (h - 6.0);
                                p.line((x0, y0), (x1, y1), 1.8, accent);
                            }
                        });
                    });

                // 5. 底部工具图标栏（主题 / 设置 / 托盘 / 关于）
                let theme_icon = match self.state.settings.theme_mode.as_str() {
                    "light" => "☀",
                    "dark" => "🌙",
                    _ => "🌗",
                };
                ui.row().w_fill().gap(4).items_center().children(|ui| {
                    if ui.button(theme_icon).outline().w(44).clicked() {
                        let next = match self.state.settings.theme_mode.as_str() {
                            "system" => "light",
                            "light" => "dark",
                            _ => "system",
                        };
                        self.state.settings.theme_mode = next.to_string();
                        ui.set_appearance(parse_appearance(next));
                        let _ = self
                            .state
                            .settings
                            .save_to_file(&AppSettings::default_config_path());
                        self.notice = Some(match next {
                            "light" => "已切换为浅色主题".into(),
                            "dark" => "已切换为深色主题".into(),
                            _ => "已切换为跟随系统主题".into(),
                        });
                    }
                    if ui.button("⚙").outline().w(44).clicked() {
                        self.settings_form = SettingsForm::from_settings(&self.state.settings);
                        ui.open_dialog("settings");
                    }
                    if ui.button("⬇").outline().w(44).clicked() {
                        hide_window("Gravita 下载器");
                    }
                    if ui.button("ⓘ").outline().w(44).clicked() {
                        ui.open_dialog("about");
                    }
                });
            });
    }

    fn render_main_header(&mut self, ui: &mut Ui<'_>) {
        let view_title = match self.state.active_filter {
            SidebarFilter::All => "全部任务",
            SidebarFilter::Active => "正在下载",
            SidebarFilter::Waiting => "等待队列",
            SidebarFilter::Paused => "已暂停",
            SidebarFilter::Completed => "已完成",
            SidebarFilter::Error => "下载出错",
            SidebarFilter::Category(cat) => cat.display_name(),
        };
        let visible_count = self.visible_tasks().len();

        ui.column().w_fill().px(16).py(10).gap(8).children(|ui| {
            // 第一行：视图标题 + 搜索框 + 批量快捷操作
            ui.row().w_fill().gap(8).items_center().children(|ui| {
                ui.heading(format!("{view_title} ({visible_count})"));
                ui.spacer();
                ui.text_input(&mut self.search_query)
                    .placeholder("搜索文件名或链接...")
                    .w(210);
                if ui.button("⏩ 全部继续").small().outline().clicked() {
                    self.engine.send(EngineCommand::UnpauseAll);
                }
                if ui.button("⏹ 全部暂停").small().outline().clicked() {
                    self.engine.send(EngineCommand::PauseAll);
                }
                if ui.button("🧹 清空").small().outline().clicked() {
                    if self.snapshot.tasks.is_empty() {
                        self.notice = Some("当前下载列表为空".into());
                    } else {
                        ui.open_dialog("clear_tasks");
                    }
                }
            });

            // 第二行：文件分类筛选胶囊
            let pills: [(Option<FileCategory>, &str); 7] = [
                (None, "全部分类"),
                (Some(FileCategory::Compressed), "📦 压缩"),
                (Some(FileCategory::Video), "🎬 视频"),
                (Some(FileCategory::Program), "⚙ 程序"),
                (Some(FileCategory::Document), "📄 文档"),
                (Some(FileCategory::Music), "🎵 音乐"),
                (Some(FileCategory::Other), "📁 其他"),
            ];
            ui.row().w_fill().gap(6).items_center().children(|ui| {
                for (cat, label) in pills {
                    let active = self.category_pill == cat;
                    let btn = ui.button(label).small();
                    let resp = if active { btn.primary() } else { btn.ghost() };
                    if resp.clicked() {
                        self.category_pill = cat;
                    }
                }
            });
        });
    }

    fn render_footer_bar(&mut self, ui: &mut Ui<'_>) {
        let selected_err = self
            .state
            .selected_task_id
            .as_deref()
            .and_then(|id| self.snapshot.tasks.iter().find(|t| t.id == id))
            .and_then(|t| t.error_message.clone());
        let msg = selected_err
            .or_else(|| self.snapshot.last_error.clone())
            .or_else(|| self.notice.clone());
        if let Some(text) = msg {
            ui.separator();
            ui.row().w_fill().px(14).py(4).items_center().children(|ui| {
                ui.text(&text).text_sm().muted();
                ui.spacer();
                if ui.button("×").small().ghost().clicked() {
                    self.notice = None;
                }
            });
        }
    }

    fn render_task_list(&mut self, ui: &mut Ui<'_>) {
        let tasks = self.visible_tasks();
        if tasks.is_empty() {
            ui.column().fill().center().gap(8).children(|ui| {
                ui.text("当前视图暂无下载任务").text_sm().muted();
                if ui.button("＋ 新建下载").small().primary().clicked() {
                    self.open_new_task_dialog(ui);
                }
            });
            return;
        }

        let theme = ui.theme();
        ui.scroll().fill().children(|ui| {
            ui.column().w_fill().gap(8).p(14).children(|ui| {
                for task in &tasks {
                    let is_sel = self.state.selected_task_id.as_deref() == Some(task.id.as_str());
                    let pct = task_progress(task.completed_bytes, task.total_bytes);
                    let status_text = match task.status {
                        DownloadStatus::Active => format!("下载中 {pct:.1}%"),
                        DownloadStatus::Waiting => "等待队列中".into(),
                        DownloadStatus::Paused => format!("已暂停 {pct:.1}%"),
                        DownloadStatus::Completed => "已完成".into(),
                        DownloadStatus::Error => "下载出错".into(),
                    };
                    let bar_color = match task.status {
                        DownloadStatus::Completed => Color::hex(0x2da44e),
                        DownloadStatus::Active => theme.accent,
                        DownloadStatus::Paused => Color::hex(0xd97706),
                        DownloadStatus::Error => Color::hex(0xdc2626),
                        DownloadStatus::Waiting => theme.muted_foreground,
                    };
                    let card_bg = if is_sel {
                        theme.accent.alpha(0.14)
                    } else {
                        theme.surface
                    };
                    let card_border = if is_sel { theme.accent } else { theme.border };
                    let track_bg = theme.border;
                    let cat_icon = match task.category {
                        FileCategory::Compressed => "📦",
                        FileCategory::Video => "🎬",
                        FileCategory::Program => "⚙",
                        FileCategory::Document => "📄",
                        FileCategory::Music => "🎵",
                        FileCategory::Other => "📁",
                    };
                    let short_name = truncate_str(&task.filename, 64);
                    let size_meta = if task.total_bytes > 0 && task.status != DownloadStatus::Completed {
                        format!(
                            "{} / {}",
                            format_bytes(task.completed_bytes),
                            format_bytes(task.total_bytes)
                        )
                    } else {
                        format_bytes(task.total_bytes)
                    };
                    let speed_str = format_speed(task.speed_bytes_per_sec);
                    let eta_str = format_eta(
                        task.completed_bytes,
                        task.total_bytes,
                        task.speed_bytes_per_sec,
                    );

                    ui.key(&task.id, |ui| {
                        let (_, resp) = ui
                            .column()
                            .w_fill()
                            .px(14)
                            .py(10)
                            .gap(7)
                            .bg(card_bg)
                            .border(1, card_border)
                            .rounded(8)
                            .children_with_response(|ui| {
                                // 第一行：文件图标 + 文件名 + 快捷操作按钮
                                ui.row().w_fill().gap(8).items_center().children(|ui| {
                                    ui.text(format!("{cat_icon}  {short_name}")).text_sm();
                                    ui.spacer();
                                    match task.status {
                                        DownloadStatus::Active | DownloadStatus::Waiting => {
                                            if ui.button("⏸").small().ghost().clicked() {
                                                self.engine.send(EngineCommand::Pause(task.id.clone()));
                                            }
                                        }
                                        DownloadStatus::Paused | DownloadStatus::Error => {
                                            if ui.button("▶").small().ghost().clicked() {
                                                self.engine.send(EngineCommand::Unpause(task.id.clone()));
                                            }
                                        }
                                        DownloadStatus::Completed => {
                                            if ui.button("📂").small().ghost().clicked() {
                                                let _ = open_file(&task.full_path());
                                            }
                                        }
                                    }
                                    if ui.button("📁").small().ghost().clicked() {
                                        let _ = reveal_file_in_directory(
                                            &task.full_path(),
                                            &task.save_dir,
                                        );
                                    }
                                    if ui.button("✕").small().ghost().clicked() {
                                        if self.state.selected_task_id.as_deref()
                                            == Some(task.id.as_str())
                                        {
                                            self.state.selected_task_id = None;
                                        }
                                        self.engine.send(EngineCommand::Remove {
                                            gid: task.id.clone(),
                                            delete_local_file: false,
                                        });
                                        self.notice = Some("已从列表移除任务（保留本地文件）".into());
                                    }
                                });

                                // 第二行：通栏细进度条
                                ui.canvas(680, 6).paint(|p| {
                                    let (w, h) = p.size();
                                    p.rounded(Rect::new(0.0, 0.0, w, h), 3.0, track_bg);
                                    let fw = (w * (pct / 100.0)).clamp(0.0, w);
                                    if fw > 0.0 {
                                        p.rounded(Rect::new(0.0, 0.0, fw, h), 3.0, bar_color);
                                    }
                                });

                                // 第三行：元信息（左：大小·分类·状态，右：速率·剩余时间·下载日期）
                                let date_str = format_timestamp_ms(task.created_at_ms);
                                ui.row().w_fill().items_center().children(|ui| {
                                    ui.text(format!(
                                        "{size_meta}  ·  {}  ·  {status_text}",
                                        task.category.display_name()
                                    ))
                                    .text_sm()
                                    .muted();
                                    ui.spacer();
                                    if task.status == DownloadStatus::Active {
                                        let right_meta = if date_str.is_empty() {
                                            format!("{speed_str}  ·  剩余 {eta_str}")
                                        } else {
                                            format!("{speed_str}  ·  剩余 {eta_str}  ·  {date_str}")
                                        };
                                        ui.text(&right_meta).text_sm().muted();
                                    } else if !date_str.is_empty() {
                                        ui.text(&date_str).text_sm().muted();
                                    }
                                });
                            });

                        if resp.clicked() {
                            if self.state.selected_task_id.as_deref() == Some(task.id.as_str()) {
                                self.state.selected_task_id = None;
                            } else {
                                self.state.selected_task_id = Some(task.id.clone());
                            }
                        } else if resp.secondary_clicked() {
                            self.state.selected_task_id = Some(task.id.clone());
                        }
                        ui.context_menu(&resp).children(|ui| {
                            if matches!(
                                task.status,
                                DownloadStatus::Paused
                                    | DownloadStatus::Waiting
                                    | DownloadStatus::Error
                            ) && ui.menu_item("▶ 继续下载").clicked()
                            {
                                self.engine.send(EngineCommand::Unpause(task.id.clone()));
                            }
                            if matches!(
                                task.status,
                                DownloadStatus::Active | DownloadStatus::Waiting
                            ) && ui.menu_item("⏸ 暂停下载").clicked()
                            {
                                self.engine.send(EngineCommand::Pause(task.id.clone()));
                            }
                            if matches!(
                                task.status,
                                DownloadStatus::Paused | DownloadStatus::Error
                            ) && ui.menu_item("🔄 刷新链接 / 续传").clicked()
                            {
                                self.add_form.url = task.url.clone();
                                self.add_form.filename = task.filename.clone();
                                self.add_form.save_dir =
                                    task.save_dir.to_string_lossy().into_owned();
                                self.add_form.allow_overwrite = true;
                                self.add_form.replace_gid = Some(task.id.clone());
                                self.add_form.probe_status = None;
                                self.add_tab = AddTaskTab::Basic;
                                ui.open_dialog("add_task");
                            }
                            ui.menu_separator();
                            if task.status == DownloadStatus::Completed
                                && ui.menu_item("📂 打开文件").clicked()
                            {
                                let _ = open_file(&task.full_path());
                            }
                            if ui.menu_item("📁 打开所在目录").clicked() {
                                let _ = reveal_file_in_directory(&task.full_path(), &task.save_dir);
                            }
                            if ui.menu_item("📋 复制下载链接").clicked() {
                                ui.copy_text(&task.url);
                                self.notice = Some("已复制下载链接到剪贴板".into());
                            }
                            ui.menu_separator();
                            if ui.menu_item("✕ 仅删除记录").danger().clicked() {
                                if self.state.selected_task_id.as_deref() == Some(task.id.as_str())
                                {
                                    self.state.selected_task_id = None;
                                }
                                self.engine.send(EngineCommand::Remove {
                                    gid: task.id.clone(),
                                    delete_local_file: false,
                                });
                                self.notice = Some("已从列表移除任务（保留本地文件）".into());
                            }
                            if ui.menu_item("🗑 删除记录和本地文件").danger().clicked() {
                                if self.state.selected_task_id.as_deref() == Some(task.id.as_str())
                                {
                                    self.state.selected_task_id = None;
                                }
                                self.engine.send(EngineCommand::Remove {
                                    gid: task.id.clone(),
                                    delete_local_file: true,
                                });
                                self.notice = Some("已删除任务及本地文件".into());
                            }
                        });
                    });
                }
            });
        });
    }

    fn render_inspector(&mut self, ui: &mut Ui<'_>) {
        let Some(task) = self
            .state
            .selected_task_id
            .as_deref()
            .and_then(|id| self.snapshot.tasks.iter().find(|t| t.id == id))
            .cloned()
        else {
            return;
        };

        let pct = task_progress(task.completed_bytes, task.total_bytes);
        let collapsed = self.state.inspector_collapsed;
        let slots = task.piece_slots(32);

        ui.separator();
        ui.column().w_fill().px(10).py(8).gap(6).children(|ui| {
            // 第一行：标题、统计、展开/收起与关闭
            ui.row().w_fill().gap(8).items_center().children(|ui| {
                ui.text(format!("任务详情: {}", task.filename)).text_sm();
                ui.spacer();
                ui.text(format!(
                    "已下载 {} / {} ({pct:.1}%) | 连接: {} | 分片: {}",
                    format_bytes(task.completed_bytes),
                    format_bytes(task.total_bytes),
                    task.connections,
                    task.num_pieces.max(1)
                ))
                .text_sm()
                .muted();
                let toggle_lbl = if collapsed { "▴ 展开详情" } else { "▾ 收起详情" };
                if ui.button(toggle_lbl).small().outline().clicked() {
                    self.state.inspector_collapsed = !self.state.inspector_collapsed;
                }
                if ui.button("✕ 关闭").small().ghost().clicked() {
                    self.state.selected_task_id = None;
                }
            });

            // 第二行：5 个快捷操作按钮
            ui.row().w_fill().gap(6).children(|ui| {
                if ui.button("▶ 打开文件").small().outline().clicked() {
                    let p = task.full_path();
                    if p.exists() {
                        let _ = open_file(&p);
                    } else {
                        self.notice = Some("本地文件尚未生成或已被移除".into());
                    }
                }
                if ui.button("📁 定位文件").small().outline().clicked() {
                    let _ = reveal_file_in_directory(&task.full_path(), &task.save_dir);
                }
                if ui.button("🔗 复制链接").small().outline().clicked() {
                    ui.copy_text(&task.url);
                    self.notice = Some("已复制原始下载链接".into());
                }
                if ui.button("↻ 刷新链接/重下").small().outline().clicked() {
                    let req = NewDownloadRequest {
                        url: task.url.clone(),
                        filename: Some(task.filename.clone()),
                        save_dir: Some(task.save_dir.clone()),
                        headers: task.headers.clone(),
                        auto_start: true,
                    };
                    self.open_add_with_request(req, ui.waker());
                    self.add_form.allow_overwrite = true;
                    self.add_form.replace_gid = Some(task.id.clone());
                }
                if ui.button("🗑 彻底删除(含本地文件)").small().danger().clicked() {
                    self.engine.send(EngineCommand::Remove {
                        gid: task.id.clone(),
                        delete_local_file: true,
                    });
                    self.state.selected_task_id = None;
                    self.notice = Some("已彻底删除该任务及本地文件".into());
                }
            });

            if !collapsed {
                // 第三行：32 槽动态分片进度图
                let empty_slot_bg = ui.theme().border;
                let filled_slot_bg = ui.theme().accent;
                ui.row().w_fill().gap(8).items_center().children(|ui| {
                    ui.text("分片进度:").text_sm().muted();
                    ui.canvas(560, 12).paint(|p| {
                        let (w, h) = p.size();
                        let gap = 2.0;
                        let n = slots.len().max(1) as f32;
                        let sw = ((w - gap * (n - 1.0)) / n).max(2.0);
                        for (i, done) in slots.iter().enumerate() {
                            let x = i as f32 * (sw + gap);
                            let c = if *done { filled_slot_bg } else { empty_slot_bg };
                            p.rounded(Rect::new(x, 0.0, sw, h), 1.5, c);
                        }
                    });
                });

                // 第四行：单行截断展示保存路径与原始链接（绝不折行撑高面板）
                let path_str = truncate_str(&task.full_path().display().to_string(), 48);
                let url_str = truncate_str(&task.url, 72);
                ui.row().w_fill().gap(12).children(|ui| {
                    ui.text(format!("保存路径: {path_str}")).text_sm().muted();
                    ui.text(format!("原始链接: {url_str}")).text_sm().muted();
                });
            }
        });
    }

    fn render_clear_tasks_dialog(&mut self, ui: &mut Ui<'_>) {
        let total = self.snapshot.tasks.len();
        let completed_gids: Vec<String> = self
            .snapshot
            .tasks
            .iter()
            .filter(|t| t.status == DownloadStatus::Completed)
            .map(|t| t.id.clone())
            .collect();
        let all_gids: Vec<String> = self.snapshot.tasks.iter().map(|t| t.id.clone()).collect();
        let completed_count = completed_gids.len();

        ui.dialog("clear_tasks")
            .title("清空下载列表")
            .children(|ui| {
                ui.column().w(400).gap(10).children(|ui| {
                    ui.text(format!(
                        "当前共有 {total} 条下载记录（其中已完成 {completed_count} 条），请选择清空方式："
                    ))
                    .text_sm()
                    .muted();

                    ui.column().w_fill().gap(6).children(|ui| {
                        if ui
                            .button(format!("清空已完成任务 ({completed_count})"))
                            .w_fill()
                            .outline()
                            .disabled(completed_count == 0)
                            .clicked()
                        {
                            self.engine.send(EngineCommand::ClearTasks {
                                gids: completed_gids.clone(),
                                delete_local_files: false,
                            });
                            if self
                                .state
                                .selected_task_id
                                .as_deref()
                                .is_some_and(|id| completed_gids.iter().any(|g| g == id))
                            {
                                self.state.selected_task_id = None;
                            }
                            self.notice = Some(format!("已清空 {completed_count} 条已完成记录"));
                            ui.close_dialog("clear_tasks");
                        }
                        if ui
                            .button(format!("清空全部记录 ({total}，保留本地文件)"))
                            .w_fill()
                            .outline()
                            .clicked()
                        {
                            self.engine.send(EngineCommand::ClearTasks {
                                gids: all_gids.clone(),
                                delete_local_files: false,
                            });
                            self.state.selected_task_id = None;
                            self.notice = Some(format!("已清空全部 {total} 条记录（保留本地文件）"));
                            ui.close_dialog("clear_tasks");
                        }
                        if ui
                            .button(format!("清空全部记录并删除本地文件 ({total})"))
                            .w_fill()
                            .danger()
                            .clicked()
                        {
                            self.engine.send(EngineCommand::ClearTasks {
                                gids: all_gids.clone(),
                                delete_local_files: true,
                            });
                            self.state.selected_task_id = None;
                            self.notice = Some(format!("已清空全部 {total} 条记录及本地文件"));
                            ui.close_dialog("clear_tasks");
                        }
                    });

                    ui.row().w_fill().justify_end().children(|ui| {
                        if ui.button("取消").small().outline().clicked() {
                            ui.close_dialog("clear_tasks");
                        }
                    });
                });
            });
    }
}

fn parse_appearance(mode: &str) -> Appearance {
    match mode {
        "light" => Appearance::Light,
        "dark" => Appearance::Dark,
        _ => Appearance::System,
    }
}

/// 将毫秒时间戳格式化为本地日期时间（YYYY-MM-DD HH:MM，UTC+8 默认偏移）
fn format_timestamp_ms(ms: u64) -> String {
    if ms == 0 {
        return String::new();
    }
    let secs = (ms / 1000) as i64 + 8 * 3600;
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    let hour = rem / 3600;
    let min = (rem % 3600) / 60;
    // Howard Hinnant civil-from-days 算法
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    format!("{year:04}-{m:02}-{d:02} {hour:02}:{min:02}")
}

fn truncate_str(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let prefix: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{prefix}...")
    } else {
        prefix
    }
}

fn extract_header(headers: &[String], name: &str) -> Option<String> {
    headers.iter().find_map(|h| {
        let (k, v) = h.split_once(':')?;
        if k.trim().eq_ignore_ascii_case(name) {
            Some(v.trim().to_string())
        } else {
            None
        }
    })
}
