#![cfg(all(windows, feature = "desktop"))]

include!("../src/tray.rs");

#[cfg(target_env = "msvc")]
#[link(name = "resource", kind = "static", modifiers = "-bundle")]
unsafe extern "C" {}

#[test]
fn close_hides_then_show_restores_and_quit_exits() {
    use std::sync::Arc;
    use tauri::{RunEvent, WebviewUrl, WebviewWindowBuilder};

    let folder = tempfile::tempdir().unwrap();
    let mut context = tauri::generate_context!();
    context.config_mut().identifier = folder.path().to_str().unwrap().to_owned();
    context.config_mut().app.windows.clear();
    let app = tauri::Builder::default()
        .any_thread()
        .setup(|app| {
            WebviewWindowBuilder::new(
                app,
                "main",
                WebviewUrl::External("about:blank".parse().unwrap()),
            )
            .skip_taskbar(true)
            .position(-5000.0, -5000.0)
            .inner_size(64.0, 64.0)
            .focused(false)
            .build()?;
            install(app.handle())
        })
        .build(context)
        .unwrap();
    let saved = Arc::new(AtomicBool::new(false));
    let ack = saved.clone();
    let handle = app.handle().clone();
    app.once("tray-exit-requested", move |_| {
        ack.store(true, Ordering::Release);
        handle.emit("tray-exit-result", true).unwrap();
    });
    let mut step = 0;
    let result = app.run_return(move |app, event| match event {
        RunEvent::Ready => {
            assert!(app.tray_by_id("reqly").is_some());
            let main = app.get_webview_window("main").unwrap();
            assert!(main.is_visible().unwrap());
            step = 1;
            main.close().unwrap();
        }
        RunEvent::MainEventsCleared if step == 1 => {
            let main = app.get_webview_window("main").unwrap();
            if !main.is_visible().unwrap() {
                show_main(app);
                assert!(main.is_visible().unwrap());
                step = 2;
                quit(app);
            }
        }
        RunEvent::Exit => assert_eq!(step, 2),
        _ => {}
    });
    assert_eq!(result, 0);
    assert!(saved.load(Ordering::Acquire));
}
