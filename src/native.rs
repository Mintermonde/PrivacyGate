use tauri::{
    Manager, WebviewUrl, WebviewWindowBuilder, ipc::CapabilityBuilder, webview::NewWindowResponse,
};

pub fn error(message: &str) -> ! {
    rfd::MessageDialog::new()
        .set_title("PrivacyGate")
        .set_level(rfd::MessageLevel::Error)
        .set_description(message)
        .show();
    std::process::exit(1)
}

#[tauri::command]
async fn pick_database(
    window: tauri::WebviewWindow,
    state: tauri::State<'_, crate::Shared>,
) -> Result<Option<String>, String> {
    let Some(file) = rfd::AsyncFileDialog::new()
        .set_parent(&window)
        .set_title("Подключить базу SQLite")
        .add_filter("SQLite", &["db", "sqlite", "sqlite3"])
        .pick_file()
        .await
    else {
        return Ok(None);
    };
    crate::chats::register(&state, file.path())
        .await
        .map(Some)
        .map_err(|_| {
            "Не удалось подключить файл: проверьте, что это неповреждённая совместимая база SQLite."
                .into()
        })
}

pub fn run() {
    let _lock = crate::standalone::prepare().unwrap_or_else(|_| {
        error("Закройте другой экземпляр PrivacyGate или проверьте доступ к каталогу профиля.")
    });
    let runtime = tokio::runtime::Runtime::new()
        .unwrap_or_else(|_| error("Не удалось запустить локальный сервер."));
    let (listener, router, session, state) = runtime.block_on(crate::backend(true)).unwrap_or_else(|_| {
        error("Не удалось запустить сервер PrivacyGate. Проверьте порт, настройки и доступ к локальным данным.")
    });
    let url = tauri::Url::parse(&format!("http://127.0.0.1:{}/", session.port)).unwrap();
    let (stop, closed) = tokio::sync::oneshot::channel();
    let server = runtime.spawn(async move {
        axum::serve(listener, router)
            .with_graceful_shutdown(async {
                let _ = closed.await;
            })
            .await
    });
    let app = tauri::Builder::default()
        .manage(state)
        .invoke_handler(tauri::generate_handler![pick_database])
        .build(tauri::generate_context!())
        .unwrap_or_else(|_| error("Не удалось создать приложение PrivacyGate."));
    app.add_capability(
        CapabilityBuilder::new("window-controls")
            .window("main")
            .local(false)
            .remote(url.to_string())
            .permission("allow-pick-database")
            .permission("core:window:allow-start-dragging")
            .permission("core:window:allow-minimize")
            .permission("core:window:allow-toggle-maximize")
            .permission("core:window:allow-is-maximized")
            .permission("core:window:allow-close"),
    )
    .unwrap_or_else(|_| error("Не удалось настроить управление окном PrivacyGate."));
    WebviewWindowBuilder::new(&app, "main", WebviewUrl::External(url.clone()))
        .title("PrivacyGate")
        .decorations(false)
        .inner_size(1280., 820.)
        .resizable(true)
        .data_directory(std::env::current_dir().unwrap().join(".private/WebView2"))
        // Navigation cancellation can race speculative connections. Only our listener goes direct.
        .additional_browser_args(&format!(
            "--proxy-server=127.0.0.1:0 --proxy-bypass-list=<-loopback>;http://127.0.0.1:{} --disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection",
            session.port
        ))
        .devtools(false)
        .disable_drag_drop_handler()
        .on_navigation(move |dest| dest == &url)
        .on_new_window(|_, _| NewWindowResponse::Deny)
        .initialization_script(session.bootstrap())
        .build()
        .unwrap_or_else(|_| error("Не удалось открыть окно PrivacyGate. Установите или обновите Microsoft Edge WebView2 Runtime."));
    app.run_return(|_, _| {});
    let _ = stop.send(());
    runtime.block_on(async {
        let _ = tokio::time::timeout(std::time::Duration::from_secs(5), server).await;
    });
}
