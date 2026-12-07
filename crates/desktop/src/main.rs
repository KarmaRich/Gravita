#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! Gravita (引力下载器) 桌面客户端入口（基于 Rust + CPUI 轻量纯 CPU 渲染引擎）

mod engine;
mod modals;
mod settings_panel;
mod state;
mod system;
mod tray;
mod ui;

use cpui::Options;
use ui::GravitaApp;

fn main() {
    let options = Options::new("Gravita 下载器").size(1080, 680);
    cpui::run(options, GravitaApp::new()).expect("启动 Gravita 主窗口失败");
}
