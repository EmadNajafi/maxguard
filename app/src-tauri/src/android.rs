//! Android: the VPN tunnel and where things live on the phone.
//!
//! The cores (sing-box, Xray) run as child processes of the app, exactly as on
//! Windows, but from the app's native library folder (Android only lets apps
//! execute files there). Kotlin's `MaxGuardVpnService` owns the VPN: it opens
//! the tunnel, excludes this app's own traffic from it (so the cores reach the
//! servers directly) and hands the tunnel to hev-socks5-tunnel, which sends
//! every connection to sing-box's local SOCKS port.

use serde::de::DeserializeOwned;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use tauri::plugin::{Builder, PluginHandle, TauriPlugin};
use tauri::{AppHandle, Manager, Runtime, Wry};

pub struct Vpn(PluginHandle<Wry>);

pub fn plugin() -> TauriPlugin<Wry> {
    Builder::new("maxguard")
        .setup(|app, api| {
            let handle = api.register_android_plugin("com.maxguard.vpn", "VpnPlugin")?;
            app.manage(Vpn(handle));
            Ok(())
        })
        .build()
}

fn call<T: DeserializeOwned, R: Runtime>(app: &AppHandle<R>, cmd: &str, args: Value) -> Result<T, String> {
    let vpn = app.try_state::<Vpn>().ok_or("VPN plugin missing")?;
    vpn.0.run_mobile_plugin::<T>(cmd, args).map_err(|e| e.to_string())
}

/// Asks for VPN permission when needed (Android shows its own dialog the first
/// time). Waits for the user's answer, so call it off the main thread.
pub async fn prepare(app: &AppHandle) -> Result<bool, String> {
    let a = app.clone();
    let v: Value = tauri::async_runtime::spawn_blocking(move || call::<Value, _>(&a, "prepare", json!({})))
        .await
        .map_err(|e| e.to_string())??;
    Ok(v["granted"].as_bool().unwrap_or(false))
}

/// Starts the tunnel to sing-box's SOCKS port.
pub fn start(app: &AppHandle, socks_port: u16, title: &str, text: &str, stop_label: &str) -> Result<(), String> {
    let v: Value = call(app, "start", json!({"socksPort": socks_port, "title": title, "text": text, "stopLabel": stop_label}))?;
    if v["ok"].as_bool() == Some(true) {
        Ok(())
    } else {
        Err(v["error"].as_str().unwrap_or("VPN failed to start").to_string())
    }
}

pub fn set_bar_color(app: &AppHandle, color: &str, light: bool) {
    let _ = call::<Value, _>(app, "setBarColor", json!({"color": color, "light": light}));
}

pub fn stop(app: &AppHandle) {
    let _ = call::<Value, _>(app, "stop", json!({}));
}

/// False once the user stopped the VPN from Android (notification, settings,
/// or another VPN app took over).
pub fn running(app: &AppHandle) -> bool {
    call::<Value, _>(app, "status", json!({})).map(|v| v["running"].as_bool() == Some(true)).unwrap_or(false)
}

/// The phone's current DNS server, for lookups that must not use the proxy.
pub fn local_dns(app: &AppHandle) -> String {
    call::<Value, _>(app, "networkInfo", json!({}))
        .ok()
        .and_then(|v| v["dns"].as_array().and_then(|a| a.iter().filter_map(|d| d.as_str()).find(|d| !d.contains(':')).map(String::from)))
        .unwrap_or_else(|| "1.1.1.1".into())
}

/// The folder holding this app's native libraries, where the cores are
/// shipped as `libsingbox.so` and `libxray.so`: the folder of our own library.
pub fn native_lib_dir() -> PathBuf {
    if let Ok(maps) = std::fs::read_to_string("/proc/self/maps") {
        for line in maps.lines() {
            if let Some(i) = line.find('/') {
                let path = &line[i..];
                if path.ends_with("/libapp_lib.so") {
                    return Path::new(path).parent().unwrap().to_path_buf();
                }
            }
        }
    }
    PathBuf::new()
}

pub fn singbox() -> PathBuf {
    native_lib_dir().join("libsingbox.so")
}
pub fn xray() -> PathBuf {
    native_lib_dir().join("libxray.so")
}

static GEOIP_IR: &[u8] = include_bytes!("../resources/geoip-ir.srs");
static GEOSITE_IR: &[u8] = include_bytes!("../resources/geosite-ir.srs");
static COUNTRY_DB: &[u8] = include_bytes!("../resources/dbip-country-lite.mmdb");

/// Android has no resource folder on disk: write the rule files and the
/// country database into the app's data folder (only when they changed) and
/// return that folder, laid out like the Windows one (`resources/...`).
pub fn install_resources(data_dir: &Path) -> PathBuf {
    let root = data_dir.join("res");
    let dir = root.join("resources");
    let _ = std::fs::create_dir_all(&dir);
    for (name, bytes) in [("geoip-ir.srs", GEOIP_IR), ("geosite-ir.srs", GEOSITE_IR), ("dbip-country-lite.mmdb", COUNTRY_DB)] {
        let p = dir.join(name);
        if std::fs::metadata(&p).map(|m| m.len() as usize).ok() != Some(bytes.len()) {
            let _ = std::fs::write(&p, bytes);
        }
    }
    root
}
