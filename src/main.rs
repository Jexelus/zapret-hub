#![cfg_attr(windows, windows_subsystem = "windows")]

mod app;
mod tray;

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use app::ZapretHub;
use gpui_kit::*;
use zapret_hub_core::{InstanceAcquire, InstanceListener, TrayAction, TrayState};
fn main() {
    let instance = match InstanceListener::acquire_default() {
        Ok(InstanceAcquire::Primary(listener)) => Some(listener),
        Ok(InstanceAcquire::Secondary) => return,
        Err(err) => {
            eprintln!("zapret-hub: single-instance socket unavailable: {err}");
            None
        }
    };

    let (tray_actions, tray_actions_rx) = async_channel::unbounded();
    let (tray_updates, tray_updates_rx) = async_channel::unbounded();
    let tray_state = Arc::new(Mutex::new(TrayState::default()));
    let tray_available = Arc::new(AtomicBool::new(false));

    if let Some(listener) = instance {
        let actions = tray_actions.clone();
        std::thread::Builder::new()
            .name("zapret-hub-instance".to_string())
            .spawn(move || {
                while listener.wait_for_show() {
                    if actions.send_blocking(TrayAction::Open).is_err() {
                        break;
                    }
                }
            })
            .ok();
    }

    tray::spawn(
        tray_state.clone(),
        tray_actions,
        tray_updates_rx,
        tray_available.clone(),
    );

    application()
        .with_quit_mode(QuitMode::Explicit)
        .with_assets(assets::Assets)
        .run(move |cx| {
            init(cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(200.), px(160.)),
                    size(px(1040.), px(680.)),
                ))),
                titlebar: Some(TitlebarOptions {
                    title: Some("zapret-hub".into()),
                    ..Default::default()
                }),
                app_id: Some("zapret-hub".into()),
                ..Default::default()
            };
            open_window(options, cx, move |window, cx| {
                cx.new(|cx| {
                    ZapretHub::new(
                        window,
                        cx,
                        tray_actions_rx,
                        tray_state,
                        tray_available,
                        tray_updates,
                    )
                })
            })
            .detach_and_log_err(cx);
        });
}
