//! Windows 系统托盘图标与右键快捷菜单模块

use crate::engine::EngineCommand;
use crate::settings_panel::{bring_window_to_front, hide_window};
use tokio::sync::mpsc;
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

const WINDOW_TITLE: &str = "Gravita 下载器";
const TRAY_ICON_RGBA: &[u8] = include_bytes!("../../../resources/tray_32x32.rgba");

/// 加载预渲染的 32x32 Gravita 引力轨道高清抗锯齿 RGBA 托盘图标
pub fn build_tray_rgba_icon() -> (Vec<u8>, u32, u32) {
    (TRAY_ICON_RGBA.to_vec(), 32, 32)
}

/// 在独立后台线程启动系统托盘图标与右键菜单事件循环
pub fn start_system_tray(cmd_tx: mpsc::UnboundedSender<EngineCommand>) {
    #[cfg(windows)]
    std::thread::spawn(move || {
        let (rgba, w, h) = build_tray_rgba_icon();
        let Ok(icon) = Icon::from_rgba(rgba, w, h) else {
            return;
        };

        let menu = Menu::new();
        let item_show = MenuItem::new("显示主窗口", true, None);
        let item_hide = MenuItem::new("隐藏到托盘", true, None);
        let item_pause_all = MenuItem::new("全部暂停", true, None);
        let item_resume_all = MenuItem::new("全部继续", true, None);
        let item_restart = MenuItem::new("重启应用", true, None);
        let item_quit = MenuItem::new("退出", true, None);

        let _ = menu.append(&item_show);
        let _ = menu.append(&item_hide);
        let _ = menu.append(&PredefinedMenuItem::separator());
        let _ = menu.append(&item_pause_all);
        let _ = menu.append(&item_resume_all);
        let _ = menu.append(&PredefinedMenuItem::separator());
        let _ = menu.append(&item_restart);
        let _ = menu.append(&item_quit);

        let Ok(_tray) = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .with_tooltip("Gravita 下载器")
            .with_icon(icon)
            .build()
        else {
            return;
        };

        let show_id = item_show.id().clone();
        let hide_id = item_hide.id().clone();
        let pause_id = item_pause_all.id().clone();
        let resume_id = item_resume_all.id().clone();
        let restart_id = item_restart.id().clone();
        let quit_id = item_quit.id().clone();

        // 独立阻塞监听托盘图标事件（零延迟响应左键单击，避免大量 Move 事件排队拖慢）
        std::thread::spawn(move || {
            let tray_rx = TrayIconEvent::receiver();
            while let Ok(ev) = tray_rx.recv() {
                if let TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } = ev
                {
                    bring_window_to_front(WINDOW_TITLE);
                }
            }
        });

        // 独立阻塞监听托盘右键菜单事件（零延迟、零空转 CPU）
        std::thread::spawn(move || {
            let menu_rx = MenuEvent::receiver();
            while let Ok(ev) = menu_rx.recv() {
                if ev.id == show_id {
                    bring_window_to_front(WINDOW_TITLE);
                } else if ev.id == hide_id {
                    hide_window(WINDOW_TITLE);
                } else if ev.id == pause_id {
                    let _ = cmd_tx.send(EngineCommand::PauseAll);
                } else if ev.id == resume_id {
                    let _ = cmd_tx.send(EngineCommand::UnpauseAll);
                } else if ev.id == restart_id {
                    let _ = cmd_tx.send(EngineCommand::RestartApp);
                } else if ev.id == quit_id {
                    let _ = cmd_tx.send(EngineCommand::ShutdownAndExit);
                }
            }
        });

        // 运行轻量 Win32 消息循环以保持托盘图标响应
        #[link(name = "user32")]
        unsafe extern "system" {
            fn GetMessageW(msg: *mut [u8; 48], hwnd: isize, min: u32, max: u32) -> i32;
            fn TranslateMessage(msg: *const [u8; 48]) -> i32;
            fn DispatchMessageW(msg: *const [u8; 48]) -> isize;
        }
        let mut msg = [0u8; 48];
        unsafe {
            while GetMessageW(&mut msg, 0, 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    });

    #[cfg(not(windows))]
    {
        let _ = cmd_tx;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_build_tray_rgba_icon_dimensions() {
        let (rgba, w, h) = build_tray_rgba_icon();
        assert_eq!(w, 32);
        assert_eq!(h, 32);
        assert_eq!(rgba.len(), (32 * 32 * 4) as usize);
    }
}
