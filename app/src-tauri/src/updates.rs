//! Desktop: signed in-app updates from the GitHub release feed.
use super::*;

/// The update found by `check_update`, kept for `install_update`.
pub struct PendingUpdate(pub Mutex<Option<tauri_plugin_updater::Update>>);

/// Updater for the GitHub release feed (see tauri.conf.json); `via` = local
/// proxy port, for when GitHub can't be reached directly. Before the installer
/// starts, the connection is closed so the system proxy is restored.
fn updater(app: &AppHandle, via: Option<u16>) -> Result<tauri_plugin_updater::Updater, String> {
    use tauri_plugin_updater::UpdaterExt;
    let mut b = app.updater_builder().timeout(Duration::from_secs(60));
    // Debug builds only: a local feed for testing updates without publishing.
    #[cfg(debug_assertions)]
    if let Ok(u) = std::env::var("MAXGUARD_UPDATE_URL") {
        b = b.endpoints(vec![u.parse().map_err(|e| format!("{e}"))?]).map_err(|e| e.to_string())?;
    }
    if let Some(p) = via {
        b = b.proxy(format!("http://127.0.0.1:{p}").parse().unwrap());
    }
    let a = app.clone();
    b = b.on_before_exit(move || do_disconnect(&a));
    b.build().map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn check_update(app: AppHandle) -> Result<Value, String> {
    let current = app.package_info().version.to_string();
    let st = app.state::<App>();
    let connected = *st.phase.lock().unwrap() == Phase::On;
    let port = *st.active_port.lock().unwrap();
    let mut r = updater(&app, None)?.check().await;
    if r.is_err() && connected {
        if let Some(p) = port {
            r = updater(&app, Some(p))?.check().await;
        }
    }
    let found = r.map_err(|e| tr!("بررسی به‌روزرسانی ممکن نشد: {e}", "Couldn't check for updates: {e}"))?;
    let out = match &found {
        Some(u) => json!({"current": current, "available": true, "version": u.version, "notes": u.body, "date": u.date.map(|d| d.unix_timestamp())}),
        None => json!({"current": current, "available": false}),
    };
    *app.state::<PendingUpdate>().0.lock().unwrap() = found;
    Ok(out)
}

/// Downloads the update found by `check_update` (progress as "update_progress"),
/// checks its signature, then runs the installer and quits; the installer
/// opens the app again when it's done.
#[tauri::command]
pub async fn install_update(app: AppHandle) -> Result<(), String> {
    let update = app.state::<PendingUpdate>().0.lock().unwrap().take().ok_or_else(|| tr!("اول به‌روزرسانی را بررسی کن", "Check for updates first"))?;
    let mut got: u64 = 0;
    let a = app.clone();
    let bytes = update
        .download(
            move |n, total| {
                got += n as u64;
                let _ = a.emit("update_progress", json!({"got": got, "total": total}));
            },
            || {},
        )
        .await
        .map_err(|e| tr!("دانلود به‌روزرسانی ناموفق بود: {e}", "Downloading the update failed: {e}"))?;
    let _ = app.emit("update_progress", json!({"installing": true}));
    update.install(bytes).map_err(|e| tr!("نصب به‌روزرسانی ناموفق بود: {e}", "Installing the update failed: {e}"))
}

