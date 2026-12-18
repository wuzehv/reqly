use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tauri::{
    AppHandle, Emitter, Listener, Manager, WindowEvent,
    menu::MenuBuilder,
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
};

pub(crate) fn show_main(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        if window.is_minimized().unwrap_or(false) {
            let _ = window.unminimize();
        }
        let _ = window.set_focus();
    }
}

fn quit(app: &AppHandle) {
    static PENDING: AtomicBool = AtomicBool::new(false);
    if PENDING.swap(true, Ordering::AcqRel) {
        return;
    }
    let (tx, rx) = tokio::sync::oneshot::channel();
    let listener = app.once("tray-exit-result", move |event| {
        let _ = tx.send(event.payload() == "true");
    });
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        // A failed or unresponsive webview must not leave an unquittable tray process.
        let cancelled = app.emit("tray-exit-requested", ()).is_ok()
            && matches!(
                tokio::time::timeout(Duration::from_secs(5), rx).await,
                Ok(Ok(false))
            );
        app.unlisten(listener);
        if cancelled {
            PENDING.store(false, Ordering::Release);
            show_main(&app);
        } else {
            app.exit(0);
        }
    });
}

pub(crate) fn install(app: &AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    let window = app.get_webview_window("main").ok_or("主窗口不可用")?;
    let icon = app.default_window_icon().ok_or("应用图标不可用")?;
    let menu = MenuBuilder::new(app)
        .text("reqly-show", "显示主窗口")
        .separator()
        .text("reqly-quit", "退出 Reqly")
        .build()?;
    TrayIconBuilder::with_id("reqly")
        .icon(icon.clone())
        .tooltip("Reqly")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "reqly-show" => show_main(app),
            "reqly-quit" => quit(app),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
            ) {
                show_main(tray.app_handle());
            }
        })
        .build(app)?;

    // Only intercept the main window's close button. App exit and restart stay native.
    let handle = app.clone();
    window.on_window_event(move |event| {
        if let WindowEvent::CloseRequested { api, .. } = event
            && let Some(main) = handle.get_webview_window("main")
            && main.hide().is_ok()
        {
            api.prevent_close();
        }
    });
    Ok(())
}
