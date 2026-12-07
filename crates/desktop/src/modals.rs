//! 基于 CPUI 的 5 大模态弹窗模块：新建任务、批量任务、5 分类选项设置、关于 Gravita、发现新版本

use crate::engine::EngineCommand;
use crate::settings_panel::{SettingsTab, open_url_in_browser, pick_directory};
use crate::system::apply_autostart;
use crate::ui::{AddTaskTab, GravitaApp};
use cpui::Ui;
use idm_core::{
    AppSettings, CURRENT_VERSION, FileCategory, GITHUB_REPO_URL, NewDownloadRequest,
    batch::expand_batch_urls,
};
use std::path::PathBuf;

/// 通用表单单行（左标签 96px + 右侧输入框）
fn form_row(ui: &mut Ui<'_>, label: &str, value: &mut String, placeholder: &str) {
    ui.row().w_fill().gap(8).items_center().children(|ui| {
        ui.text(label).w(96).text_sm();
        ui.text_input(value).placeholder(placeholder).w_fill();
    });
}

impl GravitaApp {
    /// 渲染「新建下载任务」弹窗
    pub fn render_add_task_dialog(&mut self, ui: &mut Ui<'_>) {
        let mut trigger_probe = false;
        let mut submit_now = false;
        let mut close_now = false;
        let configured_proxy = self.state.settings.proxy.clone();

        ui.dialog("add_task").title("新建下载任务").children(|ui| {
            ui.row().gap(6).children(|ui| {
                let b1 = ui.button("常规下载").small();
                if (if self.add_tab == AddTaskTab::Basic { b1.primary() } else { b1.outline() }).clicked() {
                    self.add_tab = AddTaskTab::Basic;
                }
                let b2 = ui.button("高级 HTTP / 代理").small();
                if (if self.add_tab == AddTaskTab::HttpAdvanced { b2.primary() } else { b2.outline() }).clicked() {
                    self.add_tab = AddTaskTab::HttpAdvanced;
                }
            });

            let proxy_label = match configured_proxy.as_deref().filter(|s| !s.trim().is_empty()) {
                Some(px) => format!("使用代理下载 ({px})"),
                None => "使用代理下载".to_string(),
            };

            match self.add_tab {
                AddTaskTab::Basic => {
                    ui.row().w_fill().gap(6).items_center().children(|ui| {
                        ui.text("下载地址:").w(96).text_sm();
                        ui.text_input(&mut self.add_form.url)
                            .placeholder("请输入 HTTP / HTTPS / 磁力下载链接")
                            .w_fill();
                        if ui.button("探测信息").small().outline().clicked() {
                            trigger_probe = true;
                        }
                    });
                    if let Some(hint) = &self.add_form.probe_status {
                        ui.text(hint).text_sm().muted();
                    }
                    form_row(ui, "保存文件名:", &mut self.add_form.filename, "留空则自动识别");
                    ui.row().w_fill().gap(6).items_center().children(|ui| {
                        ui.text("保存目录:").w(96).text_sm();
                        ui.text_input(&mut self.add_form.save_dir).placeholder("选择或输入保存目录").w_fill();
                        if ui.button("浏览...").small().outline().clicked() {
                            let cur = self.add_form.save_dir.trim();
                            let init = (!cur.is_empty()).then(|| PathBuf::from(cur));
                            if let Some(dir) = pick_directory(init.as_deref()) {
                                self.add_form.save_dir = dir.to_string_lossy().into_owned();
                            }
                        }
                    });
                    form_row(ui, "单任务限速:", &mut self.add_form.speed_limit, "0(不限) / 2M / 500K");
                    ui.checkbox(&mut self.add_form.allow_overwrite, "若本地已存在同名文件，允许直接覆盖");
                    if ui.checkbox(&mut self.add_form.use_proxy, &proxy_label).changed() {
                        trigger_probe = true;
                    }
                }
                AddTaskTab::HttpAdvanced => {
                    form_row(ui, "Referer:", &mut self.add_form.referer, "可选 Referer");
                    form_row(ui, "User-Agent:", &mut self.add_form.user_agent, "可选自定义 User-Agent");
                    form_row(ui, "Cookie:", &mut self.add_form.cookie, "可选 Cookie 请求头");
                    if ui.checkbox(&mut self.add_form.use_proxy, &proxy_label).changed() {
                        trigger_probe = true;
                    }
                    form_row(ui, "使用其他代理:", &mut self.add_form.proxy, "留空则使用选项中的预设代理");
                }
            }

            ui.row().w_fill().gap(8).children(|ui| {
                ui.spacer();
                if ui.button("取消").outline().clicked() {
                    close_now = true;
                }
                if ui.button("开始下载").primary().clicked() {
                    submit_now = true;
                }
            });
        });

        if trigger_probe {
            self.trigger_url_probe(ui.waker());
        }
        if submit_now {
            let url = self.add_form.url.trim().to_string();
            if !url.is_empty() {
                let custom_name = self.add_form.filename.trim().to_string();
                let custom_dir = self.add_form.save_dir.trim().to_string();
                let speed_limit = self.add_form.speed_limit.trim().to_string();
                let task_proxy = self.add_form.proxy.trim().to_string();
                let resolved_proxy = self
                    .state
                    .settings
                    .resolve_task_proxy(self.add_form.use_proxy, Some(&task_proxy));
                let headers = self.add_form.build_headers();
                let filename = (!custom_name.is_empty()).then_some(custom_name);
                let save_dir = if custom_dir.is_empty() {
                    let cat = FileCategory::from_filename(filename.as_deref().unwrap_or(&url));
                    self.state.settings.resolve_save_dir(cat)
                } else {
                    PathBuf::from(custom_dir)
                };

                self.state.settings.last_save_dir = Some(save_dir.clone());
                let _ = self.state.settings.save_to_file(&AppSettings::default_config_path());

                self.engine.send(EngineCommand::AddUri {
                    url,
                    filename,
                    save_dir: Some(save_dir),
                    split: self.state.settings.default_split,
                    max_connection_per_server: self.state.settings.max_connection_per_server,
                    min_split_size: self.state.settings.min_split_size.clone(),
                    allow_overwrite: self.add_form.allow_overwrite,
                    max_download_limit: (!speed_limit.is_empty()).then_some(speed_limit),
                    headers,
                    proxy: resolved_proxy,
                    replace_gid: self.add_form.replace_gid.take(),
                });
                self.add_form.url.clear();
                self.add_form.filename.clear();
                self.notice = Some("已提交下载任务".into());
                ui.close_dialog("add_task");
            }
        } else if close_now {
            ui.close_dialog("add_task");
        }
    }
}

impl GravitaApp {
    /// 渲染「批量下载 / 通配符导入」弹窗（原生多行 Textarea）
    pub fn render_batch_dialog(&mut self, ui: &mut Ui<'_>) {
        let mut submit_now = false;
        let mut close_now = false;
        let urls = expand_batch_urls(&self.batch_urls);
        let preview_count = urls.len();
        let proxy_label = match self.state.settings.proxy.as_deref().filter(|s| !s.trim().is_empty()) {
            Some(px) => format!("使用代理下载 ({px})"),
            None => "使用代理下载".to_string(),
        };

        ui.dialog("batch_task").title("批量下载 / 通配符导入").children(|ui| {
            ui.text("支持多行链接粘贴（回车换行）、逗号/分号分隔，以及多重通配符（如 [01-10]、[a-d]）：")
                .text_sm()
                .muted();
            ui.textarea(&mut self.batch_urls)
                .placeholder("https://example.com/ep_[01-10].mp4")
                .multiline(5)
                .w_fill();
            ui.row().w_fill().gap(6).items_center().children(|ui| {
                ui.text("保存目录:").w(76).text_sm();
                ui.text_input(&mut self.batch_save_dir).placeholder("选择或输入保存目录").w_fill();
                if ui.button("浏览...").small().outline().clicked() {
                    let cur = self.batch_save_dir.trim();
                    let init = (!cur.is_empty()).then(|| PathBuf::from(cur));
                    if let Some(dir) = pick_directory(init.as_deref()) {
                        self.batch_save_dir = dir.to_string_lossy().into_owned();
                    }
                }
            });
            ui.checkbox(&mut self.batch_use_proxy, &proxy_label);
            ui.text(format!("预计展开下载任务数：{preview_count} 条")).text_sm();
            ui.row().w_fill().gap(8).children(|ui| {
                ui.spacer();
                if ui.button("取消").outline().clicked() {
                    close_now = true;
                }
                if ui.button(format!("批量开始 ({preview_count})")).primary().disabled(preview_count == 0).clicked() {
                    submit_now = true;
                }
            });
        });

        if submit_now && !urls.is_empty() {
            let custom_dir = self.batch_save_dir.trim().to_string();
            let default_root = self.state.settings.default_download_dir.to_string_lossy().into_owned();
            let use_auto_cat = custom_dir.is_empty() || custom_dir == default_root;
            if !custom_dir.is_empty() {
                self.state.settings.last_save_dir = Some(PathBuf::from(&custom_dir));
                let _ = self.state.settings.save_to_file(&AppSettings::default_config_path());
            }
            let batch_proxy = self.state.settings.resolve_task_proxy(self.batch_use_proxy, None);
            for url in urls {
                let save_dir = if use_auto_cat {
                    let inferred = NewDownloadRequest {
                        url: url.clone(),
                        filename: None,
                        save_dir: None,
                        headers: vec![],
                        auto_start: true,
                    }
                    .inferred_filename();
                    self.state.settings.resolve_save_dir(FileCategory::from_filename(&inferred))
                } else {
                    PathBuf::from(&custom_dir)
                };
                self.engine.send(EngineCommand::AddUri {
                    url,
                    filename: None,
                    save_dir: Some(save_dir),
                    split: self.state.settings.default_split,
                    max_connection_per_server: self.state.settings.max_connection_per_server,
                    min_split_size: self.state.settings.min_split_size.clone(),
                    allow_overwrite: self.state.settings.allow_overwrite,
                    max_download_limit: None,
                    headers: vec![],
                    proxy: batch_proxy.clone(),
                    replace_gid: None,
                });
            }
            self.batch_urls.clear();
            self.notice = Some(format!("已批量提交 {preview_count} 条下载任务"));
            ui.close_dialog("batch_task");
        } else if close_now {
            ui.close_dialog("batch_task");
        }
    }

    /// 渲染「选项设置」5 大分类标签页弹窗
    pub fn render_settings_dialog(&mut self, ui: &mut Ui<'_>) {
        let mut save_now = false;
        let mut close_now = false;

        ui.dialog("settings").title("选项设置").children(|ui| {
            ui.row().gap(4).children(|ui| {
                for (tab, label) in SettingsTab::all() {
                    let btn = ui.button(label).small();
                    if (if self.settings_tab == tab { btn.primary() } else { btn.outline() }).clicked() {
                        self.settings_tab = tab;
                    }
                }
            });

            ui.scroll().w_fill().h(290).children(|ui| {
                ui.column().w_fill().gap(8).py(4).children(|ui| match self.settings_tab {
                    SettingsTab::General => {
                        ui.row().w_fill().gap(6).items_center().children(|ui| {
                            ui.text("默认下载目录:").w(96).text_sm();
                            ui.text_input(&mut self.settings_form.download_dir).w_fill();
                            if ui.button("浏览...").small().outline().clicked() {
                                let cur = self.settings_form.download_dir.trim();
                                let init = (!cur.is_empty()).then(|| PathBuf::from(cur));
                                if let Some(dir) = pick_directory(init.as_deref()) {
                                    self.settings_form.download_dir = dir.to_string_lossy().into_owned();
                                }
                            }
                        });
                        form_row(ui, "文件预分配*:", &mut self.settings_form.file_allocation, "none / prealloc / falloc");
                        form_row(ui, "磁盘缓存*:", &mut self.settings_form.disk_cache, "如 16M / 32M");
                        ui.checkbox(&mut self.settings_form.continue_download, "启用断点续传 (continue)");
                        ui.checkbox(&mut self.settings_form.allow_overwrite, "允许覆盖已存在同名文件 (allow-overwrite)");
                        ui.checkbox(&mut self.settings_form.auto_file_renaming, "同名文件自动重命名 (auto-file-renaming)");
                        ui.checkbox(&mut self.settings_form.remote_time, "保留服务器修改时间 (remote-time)");
                        ui.checkbox(&mut self.settings_form.enable_notifications, "下载完成或失败时发送系统通知");
                        ui.checkbox(&mut self.settings_form.auto_start, "开机自动启动 Gravita");
                        ui.checkbox(&mut self.settings_form.auto_check_update, "启动时自动检查 GitHub 新版本更新");
                    }
                    SettingsTab::Connection => {
                        form_row(ui, "最大同时下载:", &mut self.settings_form.max_concurrent, "1 ~ 32");
                        form_row(ui, "单任务分片数:", &mut self.settings_form.split, "1 ~ 64");
                        form_row(ui, "单服最大连接:", &mut self.settings_form.max_conn_per_server, "1 ~ 64");
                        form_row(ui, "最小分片大小:", &mut self.settings_form.min_split_size, "如 1M / 4M");
                        form_row(ui, "全局下载限速:", &mut self.settings_form.speed_limit, "0(不限) / 5M");
                        form_row(ui, "全局上传限速:", &mut self.settings_form.upload_limit, "0(不限) / 1M");
                        form_row(ui, "最低速度断连:", &mut self.settings_form.lowest_speed_limit, "0(禁用) / 50K");
                    }
                    SettingsTab::HttpProxy => {
                        form_row(ui, "预设代理地址:", &mut self.settings_form.proxy, "如 http://127.0.0.1:7890");
                        form_row(ui, "代理白名单:", &mut self.settings_form.no_proxy, "逗号分隔域名白名单");
                        form_row(ui, "默认 UA:", &mut self.settings_form.user_agent, "留空使用默认 UA");
                        form_row(ui, "连接超时(秒):", &mut self.settings_form.connect_timeout, "默认 60");
                        form_row(ui, "读写超时(秒):", &mut self.settings_form.timeout_secs, "默认 60");
                        form_row(ui, "最大重试次数:", &mut self.settings_form.max_tries, "0 表示无限重试");
                        form_row(ui, "重试间隔(秒):", &mut self.settings_form.retry_wait, "默认 3");
                        ui.checkbox(&mut self.settings_form.check_certificate, "校验 HTTPS 证书* (check-certificate)");
                        ui.checkbox(&mut self.settings_form.http_accept_gzip, "启用 HTTP Gzip 压缩 (http-accept-gzip)");
                    }
                    SettingsTab::BitTorrent => {
                        form_row(ui, "最大连接节点:", &mut self.settings_form.bt_max_peers, "默认 55");
                        form_row(ui, "分享率上限:", &mut self.settings_form.seed_ratio, "0.0 表示不做种");
                        form_row(ui, "做种时间(分):", &mut self.settings_form.seed_time, "0 表示下完即停");
                        form_row(ui, "附加 Tracker:", &mut self.settings_form.bt_tracker, "逗号分隔 Tracker URL");
                        ui.checkbox(&mut self.settings_form.enable_dht, "启用 IPv4 DHT 网络* (enable-dht)");
                        ui.checkbox(&mut self.settings_form.enable_peer_exchange, "启用 PEX 节点交换* (enable-peer-exchange)");
                        ui.checkbox(&mut self.settings_form.bt_save_metadata, "保存磁力 .torrent 元数据 (bt-save-metadata)");
                    }
                    SettingsTab::EngineSession => {
                        form_row(ui, "RPC Secret*:", &mut self.settings_form.rpc_secret, "可选 RPC Secret");
                        form_row(ui, "会话保存间隔*:", &mut self.settings_form.save_session_interval, "秒，默认 60");
                        ui.checkbox(&mut self.settings_form.enable_session_persistence, "启用会话持久化*（自动保存/恢复未完成任务）");
                        ui.checkbox(&mut self.settings_form.disable_ipv6, "禁用 IPv6* (disable-ipv6)");
                        ui.text("注：带 * 号的引擎参数修改后，点击「保存并应用」将自动热重启内置引擎立即生效。")
                            .text_sm()
                            .muted();
                    }
                });
            });

            ui.row().w_fill().gap(8).children(|ui| {
                ui.spacer();
                if ui.button("取消").outline().clicked() {
                    close_now = true;
                }
                if ui.button("保存并应用").primary().clicked() {
                    save_now = true;
                }
            });
        });

        if save_now {
            let prev_args = self.state.settings.to_aria2_startup_args();
            let prev_secret = self.state.settings.aria2.secret.clone();
            self.settings_form.apply_to(&mut self.state.settings);
            let _ = self.state.settings.save_to_file(&AppSettings::default_config_path());
            let _ = apply_autostart(self.state.settings.auto_start);

            let next_args = self.state.settings.to_aria2_startup_args();
            let next_secret = self.state.settings.aria2.secret.clone();
            if prev_args != next_args || prev_secret != next_secret {
                self.engine.send(EngineCommand::RestartEngine {
                    config: self.state.settings.aria2.clone(),
                    startup_args: next_args,
                    global_options: self.state.settings.to_aria2_global_options(),
                });
                self.notice = Some("检测到带 * 引擎参数变更，已自动热重启内置引擎并应用".into());
            } else {
                self.engine.send(EngineCommand::ApplyGlobalOptions(
                    self.state.settings.to_aria2_global_options(),
                ));
                self.notice = Some("设置已保存并实时生效".into());
            }
            ui.close_dialog("settings");
        } else if close_now {
            ui.close_dialog("settings");
        }
    }
}

impl GravitaApp {
    /// 渲染「关于 Gravita」软件信息弹窗
    pub fn render_about_dialog(&mut self, ui: &mut Ui<'_>) {
        let mut check_now = false;
        let mut close_now = false;
        let engine_ver = self
            .snapshot
            .aria2_version
            .as_deref()
            .map(|v| format!("aria2 v{v} (OpenSSL 128-Thread Enhanced)"))
            .unwrap_or_else(|| "引擎启动中".into());
        let status_text = if self.checking_update {
            "正在连接 GitHub Releases 检查最新版本...".to_string()
        } else {
            self.about_update_status
                .clone()
                .unwrap_or_else(|| "点击下方「检查更新」可检测 GitHub Release 最新版本".into())
        };

        ui.dialog("about").title("关于 Gravita").children(|ui| {
            ui.heading(format!("Gravita (引力下载器)  v{CURRENT_VERSION}"));
            ui.text("基于 Rust + CPUI + Aria2 构建的高性能轻量多线程桌面下载器")
                .text_sm()
                .muted();
            ui.separator();
            let kv = |ui: &mut Ui<'_>, k: &str, v: &str| {
                ui.row().w_fill().children(|ui| {
                    ui.text(k).text_sm().muted();
                    ui.spacer();
                    ui.text(v).text_sm();
                });
            };
            kv(ui, "软件版本", &format!("v{CURRENT_VERSION}"));
            kv(ui, "下载引擎", &engine_ver);
            kv(ui, "UI 框架", "Rust CPUI (纯 CPU 超轻量渲染)");
            kv(ui, "开源许可证", "MIT License");
            kv(ui, "GitHub 仓库", GITHUB_REPO_URL);
            ui.separator();
            ui.text(&status_text).text_sm();

            ui.row().w_fill().gap(6).children(|ui| {
                if ui.button("复制链接").small().outline().clicked() {
                    ui.copy_text(GITHUB_REPO_URL);
                    self.notice = Some(format!("已复制 GitHub 仓库地址: {GITHUB_REPO_URL}"));
                }
                if ui.button("GitHub 主页").small().outline().clicked() {
                    let _ = open_url_in_browser(GITHUB_REPO_URL);
                }
                ui.spacer();
                if ui
                    .button(if self.checking_update { "检查中..." } else { "检查更新" })
                    .small()
                    .primary()
                    .disabled(self.checking_update)
                    .clicked()
                {
                    check_now = true;
                }
                if ui.button("关闭").small().outline().clicked() {
                    close_now = true;
                }
            });
        });

        if check_now {
            self.trigger_update_check(true, ui.waker());
        }
        if close_now {
            ui.close_dialog("about");
        }
    }

    /// 渲染「发现新版本更新」弹窗
    pub fn render_update_dialog(&mut self, ui: &mut Ui<'_>) {
        let Some(info) = self.update_prompt.clone() else {
            return;
        };
        let mut ignore_now = false;
        let mut download_now = false;
        let mut close_now = false;

        ui.dialog("update").title("发现新版本更新").children(|ui| {
            ui.row().w_fill().children(|ui| {
                ui.text(format!("{} ({})", info.release_name, info.latest_version));
                ui.spacer();
                ui.text(format!("当前: {}  |  {}", info.current_version, info.published_at))
                    .text_sm()
                    .muted();
            });
            ui.text("版本更新说明 (Release Notes):").text_sm().muted();
            ui.scroll().w_fill().h(150).children(|ui| {
                ui.column().w_fill().gap(2).p(6).children(|ui| {
                    for line in info.release_notes.lines() {
                        ui.text(line).text_sm();
                    }
                });
            });
            if let Some(asset) = &info.asset_name {
                ui.text(format!("已匹配当前系统安装包: {asset}")).text_sm().muted();
            }

            ui.row().w_fill().gap(6).children(|ui| {
                if ui.button(format!("忽略此版本 ({})", info.latest_version)).small().outline().clicked() {
                    ignore_now = true;
                }
                if ui.button("稍后提醒").small().outline().clicked() {
                    close_now = true;
                }
                ui.spacer();
                if ui.button("查看 Release").small().outline().clicked() {
                    let _ = open_url_in_browser(&info.html_url);
                }
                let dl_label = if info.download_url.is_some() {
                    "立即下载并更新"
                } else {
                    "前往 GitHub"
                };
                if ui.button(dl_label).small().primary().clicked() {
                    download_now = true;
                }
            });
        });

        if ignore_now {
            self.state.settings.ignored_update_version = Some(info.latest_version.clone());
            let _ = self.state.settings.save_to_file(&AppSettings::default_config_path());
            self.update_prompt = None;
            self.notice = Some(format!("已忽略版本 {} 的自动更新提醒", info.latest_version));
            ui.close_dialog("update");
        } else if download_now {
            if let (Some(url), Some(filename)) = (info.download_url, info.asset_name) {
                let save_dir = self.state.settings.resolve_save_dir(FileCategory::Program);
                self.pending_update_installer = Some(save_dir.join(&filename));
                self.engine.send(EngineCommand::AddUri {
                    url,
                    filename: Some(filename.clone()),
                    save_dir: Some(save_dir),
                    split: self.state.settings.default_split,
                    max_connection_per_server: self.state.settings.max_connection_per_server,
                    min_split_size: self.state.settings.min_split_size.clone(),
                    allow_overwrite: true,
                    max_download_limit: None,
                    headers: vec![],
                    proxy: self.state.settings.proxy.clone(),
                    replace_gid: None,
                });
                self.notice = Some(format!("正在高速下载安装包 {filename}，完成后将自动启动安装"));
            } else {
                let _ = open_url_in_browser(&info.html_url);
            }
            self.update_prompt = None;
            ui.close_dialog("update");
        } else if close_now {
            self.update_prompt = None;
            ui.close_dialog("update");
        }
    }
}
