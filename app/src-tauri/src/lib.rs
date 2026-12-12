mod config;
mod core;
mod geo;
mod links;
mod store;
mod winsys;

use config::{Mode, RulePaths, Settings};
use futures::StreamExt;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use store::{now_secs, Profile, Store, Subscription};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, WindowEvent};

const UA: &str = "v2rayN/7.0 Pol/1.0";

#[derive(Debug, Clone, Serialize, Default)]
pub struct IpInfo {
    pub ip: String,
    pub country: Option<String>,
    pub city: Option<String>,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    Off,
    Connecting,
    On,
}

pub struct App {
    data_dir: PathBuf,
    res_dir: PathBuf,
    store: Mutex<Store>,
    core: Mutex<Option<core::Core>>,
    phase: Mutex<Phase>,
    error: Mutex<Option<String>>,
    connected_id: Mutex<Option<String>>,
    connected_at: Mutex<Option<u64>>,
    active_port: Mutex<Option<u16>>,
    home: Mutex<Option<IpInfo>>,
    exit: Mutex<Option<IpInfo>>,
    logs: Arc<Mutex<VecDeque<String>>>,
    generation: AtomicU64,
    geodb: geo::GeoDb,
    tray_toggle: Mutex<Option<MenuItem<tauri::Wry>>>,
}

#[derive(Serialize, Clone)]
struct Snapshot {
    phase: Phase,
    error: Option<String>,
    selected: Option<String>,
    connected_id: Option<String>,
    connected_at: Option<u64>,
    profiles: Vec<Profile>,
    subs: Vec<Subscription>,
    settings: Settings,
    elevated: bool,
    home: Option<IpInfo>,
    exit: Option<IpInfo>,
    countries: &'static [geo::Country],
}

impl App {
    fn singbox(&self) -> PathBuf {
        self.res_dir.join("resources").join("sing-box.exe")
    }
    fn run_dir(&self) -> PathBuf {
        let d = self.data_dir.join("run");
        let _ = std::fs::create_dir_all(&d);
        d
    }
    fn rule_paths(&self) -> (PathBuf, PathBuf) {
        let r = self.res_dir.join("resources");
        (r.join("geoip-ir.srs"), r.join("geosite-ir.srs"))
    }
    fn save(&self) {
        self.store.lock().unwrap().save(&self.data_dir);
    }
    fn push_log(&self, line: String) {
        let mut l = self.logs.lock().unwrap();
        if l.len() >= 500 {
            l.pop_front();
        }
        l.push_back(line);
    }
    fn snapshot(&self) -> Snapshot {
        let s = self.store.lock().unwrap();
        Snapshot {
            phase: self.phase.lock().unwrap().clone(),
            error: self.error.lock().unwrap().clone(),
            selected: s.selected.clone(),
            connected_id: self.connected_id.lock().unwrap().clone(),
            connected_at: *self.connected_at.lock().unwrap(),
            profiles: s.profiles.clone(),
            subs: s.subs.clone(),
            settings: s.settings.clone(),
            elevated: winsys::is_elevated(),
            home: self.home.lock().unwrap().clone(),
            exit: self.exit.lock().unwrap().clone(),
            countries: geo::COUNTRIES,
        }
    }
}

fn emit_snapshot(app: &AppHandle) {
    let st = app.state::<App>();
    let _ = app.emit("snapshot", st.snapshot());
    let on = *st.phase.lock().unwrap() != Phase::Off;
    if let Some(item) = st.tray_toggle.lock().unwrap().as_ref() {
        let _ = item.set_text(if on { "قطع اتصال" } else { "اتصال" });
    }
}

fn set_phase(app: &AppHandle, phase: Phase, error: Option<String>) {
    let st = app.state::<App>();
    *st.phase.lock().unwrap() = phase;
    *st.error.lock().unwrap() = error;
    emit_snapshot(app);
}

// ---------- IP lookups ----------

async fn lookup_ip(proxy_port: Option<u16>) -> Option<IpInfo> {
    let mut b = reqwest::Client::builder().timeout(Duration::from_secs(8)).user_agent("curl/8.0");
    b = match proxy_port {
        Some(p) => b.proxy(reqwest::Proxy::all(format!("http://127.0.0.1:{p}")).ok()?),
        None => b.no_proxy(),
    };
    let client = b.build().ok()?;
    if let Ok(r) = client.get("https://ipinfo.io/json").send().await {
        if let Ok(v) = r.json::<Value>().await {
            if let Some(ip) = v["ip"].as_str() {
                let (lat, lon) = v["loc"]
                    .as_str()
                    .and_then(|l| l.split_once(','))
                    .map(|(a, b)| (a.parse().ok(), b.parse().ok()))
                    .unwrap_or((None, None));
                return Some(IpInfo {
                    ip: ip.to_string(),
                    country: v["country"].as_str().map(|s| s.to_string()),
                    city: v["city"].as_str().map(|s| s.to_string()),
                    lat,
                    lon,
                });
            }
        }
    }
    let v: Value = client.get("https://api.ip.sb/geoip").send().await.ok()?.json().await.ok()?;
    Some(IpInfo {
        ip: v["ip"].as_str()?.to_string(),
        country: v["country_code"].as_str().map(|s| s.to_string()),
        city: v["city"].as_str().map(|s| s.to_string()),
        lat: v["latitude"].as_f64(),
        lon: v["longitude"].as_f64(),
    })
}

// ---------- profiles ----------

fn same_server(a: &Value, b: &Value) -> bool {
    a == b
}

fn new_profile(p: links::ParsedLink, sub_id: Option<String>) -> Profile {
    let country = geo::from_name(&p.name).map(|s| s.to_string());
    Profile {
        id: uuid::Uuid::new_v4().simple().to_string()[..12].to_string(),
        name: p.name,
        protocol: p.protocol,
        server: p.server,
        port: p.port,
        outbound: p.outbound,
        country_src: country.as_ref().map(|_| "name".to_string()),
        country,
        sub_id,
        delay: None,
    }
}

/// Fills in missing countries from the GeoIP database (needs DNS for hostnames).
fn spawn_geo_fill(app: AppHandle) {
    tauri::async_runtime::spawn_blocking(move || {
        let st = app.state::<App>();
        let todo: Vec<(String, String)> = st
            .store
            .lock()
            .unwrap()
            .profiles
            .iter()
            .filter(|p| p.country.is_none())
            .map(|p| (p.id.clone(), p.server.clone()))
            .collect();
        if todo.is_empty() {
            return;
        }
        let mut changed = false;
        for (id, host) in todo {
            if let Some(cc) = st.geodb.country_of_host(&host) {
                let mut s = st.store.lock().unwrap();
                if let Some(p) = s.profiles.iter_mut().find(|p| p.id == id) {
                    if p.country.is_none() {
                        p.country = Some(cc);
                        p.country_src = Some("ip".into());
                        changed = true;
                    }
                }
            }
        }
        if changed {
            st.save();
            emit_snapshot(&app);
        }
    });
}

#[derive(Serialize)]
struct ImportResult {
    added: usize,
    subs: usize,
    errors: Vec<String>,
}

async fn fetch_sub(url: &str, proxy_port: Option<u16>) -> Result<(String, Option<String>), String> {
    let mut b = reqwest::Client::builder().timeout(Duration::from_secs(20)).user_agent(UA);
    b = match proxy_port {
        Some(p) => b.proxy(reqwest::Proxy::all(format!("http://127.0.0.1:{p}")).map_err(|e| e.to_string())?),
        None => b.no_proxy(),
    };
    let resp = b.build().map_err(|e| e.to_string())?.get(url).send().await.map_err(|e| format!("دریافت ناموفق: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("سرور سابسکریپشن خطا داد: {}", resp.status()));
    }
    let info = resp.headers().get("subscription-userinfo").and_then(|h| h.to_str().ok()).map(|s| s.to_string());
    let body = resp.text().await.map_err(|e| e.to_string())?;
    Ok((body, info))
}

async fn update_sub_inner(app: &AppHandle, sub_id: &str) -> Result<usize, String> {
    let st = app.state::<App>();
    let url = {
        let s = st.store.lock().unwrap();
        s.subs.iter().find(|x| x.id == sub_id).map(|x| x.url.clone()).ok_or("سابسکریپشن پیدا نشد")?
    };
    let connected = *st.phase.lock().unwrap() == Phase::On;
    let port = st.active_port.lock().unwrap().unwrap_or(st.store.lock().unwrap().settings.mixed_port);
    let mut res = fetch_sub(&url, None).await;
    if res.is_err() && connected {
        res = fetch_sub(&url, Some(port)).await;
    }
    let (body, info) = match res {
        Ok(r) => r,
        Err(e) => {
            let mut s = st.store.lock().unwrap();
            if let Some(sub) = s.subs.iter_mut().find(|x| x.id == sub_id) {
                sub.error = Some(e.clone());
            }
            drop(s);
            st.save();
            return Err(e);
        }
    };
    let parsed: Vec<links::ParsedLink> = links::subscription_lines(&body).iter().filter_map(|l| links::parse_link(l).ok()).collect();
    if parsed.is_empty() {
        let e = "هیچ کانفیگ قابل‌استفاده‌ای در این سابسکریپشن نبود".to_string();
        let mut s = st.store.lock().unwrap();
        if let Some(sub) = s.subs.iter_mut().find(|x| x.id == sub_id) {
            sub.error = Some(e.clone());
        }
        return Err(e);
    }
    let n = parsed.len();
    {
        let mut s = st.store.lock().unwrap();
        let old: Vec<Profile> = s.profiles.iter().filter(|p| p.sub_id.as_deref() == Some(sub_id)).cloned().collect();
        let selected = s.selected.clone();
        s.profiles.retain(|p| p.sub_id.as_deref() != Some(sub_id));
        let mut new_selected = None;
        for pl in parsed {
            let mut p = new_profile(pl, Some(sub_id.to_string()));
            // Keep id, measured delay and country of servers that didn't change.
            if let Some(o) = old.iter().find(|o| same_server(&o.outbound, &p.outbound)) {
                p.id = o.id.clone();
                p.delay = o.delay;
                if o.country_src.as_deref() == Some("exit") || p.country.is_none() {
                    p.country = o.country.clone();
                    p.country_src = o.country_src.clone();
                }
                if selected.as_deref() == Some(o.id.as_str()) {
                    new_selected = Some(p.id.clone());
                }
            }
            s.profiles.push(p);
        }
        if let Some(sel) = &selected {
            if !s.profiles.iter().any(|p| &p.id == sel) {
                s.selected = new_selected.or_else(|| s.profiles.first().map(|p| p.id.clone()));
            }
        }
        if let Some(sub) = s.subs.iter_mut().find(|x| x.id == sub_id) {
            sub.updated_at = Some(now_secs());
            sub.error = None;
            if let Some(i) = info {
                store::parse_userinfo(&i, sub);
            }
        }
        if s.selected.is_none() {
            s.selected = s.profiles.first().map(|p| p.id.clone());
        }
    }
    st.save();
    emit_snapshot(app);
    spawn_geo_fill(app.clone());
    Ok(n)
}

#[tauri::command]
async fn import_text(app: AppHandle, text: String) -> Result<ImportResult, String> {
    let st = app.state::<App>();
    let mut added = 0;
    let mut errors = vec![];
    let mut new_subs = vec![];
    let candidates: Vec<String> = if text.lines().any(links::is_link) || text.trim().starts_with("http") {
        text.split_whitespace().map(|s| s.to_string()).collect()
    } else {
        links::subscription_lines(&text)
    };
    for item in candidates {
        let item = item.trim().to_string();
        if item.starts_with("http://") || item.starts_with("https://") {
            let mut s = st.store.lock().unwrap();
            if s.subs.iter().any(|x| x.url == item) {
                errors.push("این سابسکریپشن قبلاً اضافه شده".into());
                continue;
            }
            let id = uuid::Uuid::new_v4().simple().to_string()[..10].to_string();
            let n = s.subs.len() + 1;
            s.subs.push(Subscription { id: id.clone(), name: format!("سابسکریپشن {n}"), url: item.clone(), ..Default::default() });
            new_subs.push(id);
        } else if links::is_link(&item) {
            match links::parse_link(&item) {
                Ok(p) => {
                    let mut s = st.store.lock().unwrap();
                    if s.profiles.iter().any(|x| same_server(&x.outbound, &p.outbound)) {
                        errors.push(format!("«{}» قبلاً اضافه شده", p.name));
                        continue;
                    }
                    let prof = new_profile(p, None);
                    if s.selected.is_none() {
                        s.selected = Some(prof.id.clone());
                    }
                    s.profiles.push(prof);
                    added += 1;
                }
                Err(e) => errors.push(e),
            }
        }
    }
    if added == 0 && new_subs.is_empty() && errors.is_empty() {
        errors.push("هیچ لینک یا سابسکریپشنی پیدا نشد".into());
    }
    st.save();
    emit_snapshot(&app);
    spawn_geo_fill(app.clone());
    let subs = new_subs.len();
    for id in new_subs {
        match update_sub_inner(&app, &id).await {
            Ok(n) => added += n,
            Err(e) => errors.push(e),
        }
    }
    Ok(ImportResult { added, subs, errors })
}

#[tauri::command]
async fn update_subscription(app: AppHandle, id: Option<String>) -> Result<usize, String> {
    let ids: Vec<String> = match id {
        Some(i) => vec![i],
        None => app.state::<App>().store.lock().unwrap().subs.iter().map(|s| s.id.clone()).collect(),
    };
    let mut total = 0;
    let mut last_err = None;
    for i in ids {
        match update_sub_inner(&app, &i).await {
            Ok(n) => total += n,
            Err(e) => last_err = Some(e),
        }
    }
    emit_snapshot(&app);
    match (total, last_err) {
        (0, Some(e)) => Err(e),
        _ => Ok(total),
    }
}

#[tauri::command]
fn delete_subscription(app: AppHandle, id: String) {
    let st = app.state::<App>();
    {
        let mut s = st.store.lock().unwrap();
        s.subs.retain(|x| x.id != id);
        s.profiles.retain(|p| p.sub_id.as_deref() != Some(id.as_str()));
        if s.selected_profile().is_none() {
            s.selected = s.profiles.first().map(|p| p.id.clone());
        }
    }
    st.save();
    emit_snapshot(&app);
}

#[tauri::command]
fn rename_subscription(app: AppHandle, id: String, name: String) {
    let st = app.state::<App>();
    if let Some(s) = st.store.lock().unwrap().subs.iter_mut().find(|x| x.id == id) {
        s.name = name.trim().to_string();
    }
    st.save();
    emit_snapshot(&app);
}

#[tauri::command]
fn delete_profile(app: AppHandle, id: String) {
    let st = app.state::<App>();
    {
        let mut s = st.store.lock().unwrap();
        s.profiles.retain(|p| p.id != id);
        if s.selected_profile().is_none() {
            s.selected = s.profiles.first().map(|p| p.id.clone());
        }
    }
    st.save();
    emit_snapshot(&app);
}

#[tauri::command]
fn rename_profile(app: AppHandle, id: String, name: String) {
    let st = app.state::<App>();
    if let Some(p) = st.store.lock().unwrap().profiles.iter_mut().find(|p| p.id == id) {
        p.name = name.trim().to_string();
    }
    st.save();
    emit_snapshot(&app);
}

#[tauri::command]
fn set_profile_country(app: AppHandle, id: String, country: Option<String>) {
    let st = app.state::<App>();
    if let Some(p) = st.store.lock().unwrap().profiles.iter_mut().find(|p| p.id == id) {
        p.country_src = country.as_ref().map(|_| "manual".to_string());
        p.country = country;
    }
    st.save();
    emit_snapshot(&app);
}

#[tauri::command]
async fn select_profile(app: AppHandle, id: String) -> Result<(), String> {
    let st = app.state::<App>();
    st.store.lock().unwrap().selected = Some(id);
    st.save();
    let on = *st.phase.lock().unwrap() == Phase::On;
    emit_snapshot(&app);
    if on {
        // Switch server while connected: reconnect.
        do_disconnect(&app);
        return do_connect(app).await;
    }
    Ok(())
}

#[tauri::command]
fn get_snapshot(app: AppHandle) -> Snapshot {
    app.state::<App>().snapshot()
}

#[tauri::command]
fn get_logs(app: AppHandle) -> Vec<String> {
    app.state::<App>().logs.lock().unwrap().iter().cloned().collect()
}

#[tauri::command]
async fn save_settings(app: AppHandle, settings: Settings) -> Result<(), String> {
    let st = app.state::<App>();
    let reconnect = {
        let mut s = st.store.lock().unwrap();
        let changed = serde_json::to_value(&s.settings).ok() != serde_json::to_value(&settings).ok();
        s.settings = settings;
        changed && *st.phase.lock().unwrap() == Phase::On
    };
    st.save();
    emit_snapshot(&app);
    if reconnect {
        do_disconnect(&app);
        return do_connect(app).await;
    }
    Ok(())
}

#[tauri::command]
fn restart_as_admin(app: AppHandle) -> Result<(), String> {
    let pid = std::process::id();
    do_disconnect(&app);
    if winsys::relaunch_elevated(&format!("--wait-pid={pid}")) {
        app.exit(0);
        Ok(())
    } else {
        Err("اجرای برنامه با دسترسی مدیر لغو شد".into())
    }
}

// ---------- connect / disconnect ----------

fn do_disconnect(app: &AppHandle) {
    let st = app.state::<App>();
    st.generation.fetch_add(1, Ordering::SeqCst);
    st.active_port.lock().unwrap().take();
    if let Some(mut c) = st.core.lock().unwrap().take() {
        c.kill();
    }
    winsys::restore_system_proxy();
    *st.connected_id.lock().unwrap() = None;
    *st.connected_at.lock().unwrap() = None;
    *st.exit.lock().unwrap() = None;
    *st.phase.lock().unwrap() = Phase::Off;
}

async fn do_connect(app: AppHandle) -> Result<(), String> {
    let st = app.state::<App>();
    let (profile, settings) = {
        let s = st.store.lock().unwrap();
        (s.selected_profile().cloned(), s.settings.clone())
    };
    let Some(profile) = profile else {
        let e = "اول یک سرور اضافه و انتخاب کن".to_string();
        set_phase(&app, Phase::Off, Some(e.clone()));
        return Err(e);
    };
    if settings.mode == Mode::Tun && !winsys::is_elevated() {
        let e = "need_admin".to_string();
        set_phase(&app, Phase::Off, Some(e.clone()));
        return Err(e);
    }
    let mut settings = settings;
    if core::port_in_use(settings.mixed_port) {
        // Another app (often another VPN client) holds the port: use a free one for this session.
        let p = core::free_port();
        st.push_log(format!("پورت {} در اختیار برنامه دیگری است؛ از پورت {p} استفاده شد", settings.mixed_port));
        settings.mixed_port = p;
    }
    *st.active_port.lock().unwrap() = Some(settings.mixed_port);
    let run_id = st.generation.fetch_add(1, Ordering::SeqCst) + 1;
    set_phase(&app, Phase::Connecting, None);

    let clash_port = core::free_port();
    let secret = core::random_secret();
    let (geoip, geosite) = st.rule_paths();
    let cfg = config::build(&profile.outbound, &settings, &RulePaths { geoip_ir: &geoip, geosite_ir: &geosite }, clash_port, &secret);
    let run = st.run_dir();
    let cfg_path = run.join("config.json");
    std::fs::write(&cfg_path, serde_json::to_vec_pretty(&cfg).unwrap()).map_err(|e| e.to_string())?;

    let exe = st.singbox();
    if let Err(e) = core::check(&exe, &cfg_path, &run) {
        let msg = format!("کانفیگ این سرور معتبر نیست: {e}");
        st.push_log(msg.clone());
        set_phase(&app, Phase::Off, Some(msg.clone()));
        return Err(msg);
    }

    let logs_app = app.clone();
    let core_proc = core::spawn(&exe, &cfg_path, &run, clash_port, secret.clone(), move |line| {
        let st = logs_app.state::<App>();
        st.push_log(line.clone());
        let _ = logs_app.emit("log", line);
    })
    .map_err(|e| {
        set_phase(&app, Phase::Off, Some(e.clone()));
        e
    })?;
    *st.core.lock().unwrap() = Some(core_proc);

    if let Err(e) = core::wait_ready(&st.core, clash_port, &secret).await {
        if st.generation.load(Ordering::SeqCst) != run_id {
            // The user pressed cancel while connecting.
            return Ok(());
        }
        let tail: Vec<String> = st.logs.lock().unwrap().iter().rev().take(3).cloned().collect();
        let msg = format!("{e}. {}", tail.into_iter().rev().collect::<Vec<_>>().join(" | "));
        do_disconnect(&app);
        set_phase(&app, Phase::Off, Some(msg.clone()));
        return Err(msg);
    }
    if st.generation.load(Ordering::SeqCst) != run_id {
        return Ok(());
    }
    if settings.mode == Mode::Proxy {
        if let Err(e) = winsys::set_system_proxy(settings.mixed_port) {
            st.push_log(format!("تنظیم پراکسی سیستم ناموفق بود: {e}"));
        }
    }
    *st.connected_id.lock().unwrap() = Some(profile.id.clone());
    *st.connected_at.lock().unwrap() = Some(now_secs());
    set_phase(&app, Phase::On, None);

    spawn_stats(app.clone(), run_id, clash_port, secret);
    spawn_exit_lookup(app.clone(), run_id, profile.id.clone(), settings.mixed_port);
    Ok(())
}

fn spawn_stats(app: AppHandle, run_id: u64, port: u16, secret: String) {
    tauri::async_runtime::spawn(async move {
        let mut last: Option<(u64, u64)> = None;
        loop {
            tokio::time::sleep(Duration::from_secs(1)).await;
            let st = app.state::<App>();
            if st.generation.load(Ordering::SeqCst) != run_id {
                return;
            }
            let alive = st.core.lock().unwrap().as_mut().map(|c| c.alive()).unwrap_or(false);
            if !alive {
                let tail: Vec<String> = st.logs.lock().unwrap().iter().rev().take(2).cloned().collect();
                do_disconnect(&app);
                set_phase(&app, Phase::Off, Some(format!("هسته به‌طور غیرمنتظره بسته شد. {}", tail.join(" | "))));
                return;
            }
            if let Some((up, down)) = core::traffic_totals(port, &secret).await {
                let (su, sd) = match last {
                    Some((lu, ld)) => (up.saturating_sub(lu), down.saturating_sub(ld)),
                    None => (0, 0),
                };
                last = Some((up, down));
                let _ = app.emit("stats", json!({"up": su, "down": sd, "upTotal": up, "downTotal": down}));
            }
        }
    });
}

fn spawn_exit_lookup(app: AppHandle, run_id: u64, profile_id: String, port: u16) {
    tauri::async_runtime::spawn(async move {
        let mut info = None;
        for _ in 0..3 {
            info = lookup_ip(Some(port)).await;
            if info.is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
        let st = app.state::<App>();
        if st.generation.load(Ordering::SeqCst) != run_id {
            return;
        }
        match info {
            Some(info) => {
                if let Some(cc) = &info.country {
                    let mut s = st.store.lock().unwrap();
                    if let Some(p) = s.profiles.iter_mut().find(|p| p.id == profile_id) {
                        if p.country_src.as_deref() != Some("manual") {
                            p.country = Some(cc.clone());
                            p.country_src = Some("exit".into());
                        }
                    }
                }
                st.save();
                *st.exit.lock().unwrap() = Some(info);
            }
            None => st.push_log("بررسی IP خروجی ممکن نشد؛ شاید سرور به اینترنت دسترسی ندارد".into()),
        }
        emit_snapshot(&app);
    });
}

#[tauri::command]
async fn connect(app: AppHandle) -> Result<(), String> {
    if *app.state::<App>().phase.lock().unwrap() != Phase::Off {
        return Ok(());
    }
    do_connect(app).await
}

#[tauri::command]
fn disconnect(app: AppHandle) {
    do_disconnect(&app);
    emit_snapshot(&app);
}

// ---------- delay test ----------

#[tauri::command]
async fn test_delays(app: AppHandle, ids: Option<Vec<String>>) -> Result<(), String> {
    let st = app.state::<App>();
    let targets: Vec<(String, Value)> = {
        let s = st.store.lock().unwrap();
        s.profiles
            .iter()
            .filter(|p| ids.as_ref().map_or(true, |ids| ids.contains(&p.id)))
            .map(|p| (p.id.clone(), p.outbound.clone()))
            .collect()
    };
    if targets.is_empty() {
        return Ok(());
    }
    let exe = st.singbox();
    let run = st.run_dir();
    let port = core::free_port();
    let secret = core::random_secret();
    let path = run.join("tester.json");

    // Drop outbounds sing-box rejects so one bad config doesn't break the rest.
    let mut good = targets.clone();
    let mut bad = vec![];
    let write = |list: &[(String, Value)]| std::fs::write(&path, serde_json::to_vec(&config::build_tester(list, port, &secret)).unwrap());
    write(&good).map_err(|e| e.to_string())?;
    if core::check(&exe, &path, &run).is_err() {
        good.clear();
        for t in &targets {
            write(std::slice::from_ref(t)).map_err(|e| e.to_string())?;
            if core::check(&exe, &path, &run).is_ok() {
                good.push(t.clone());
            } else {
                bad.push(t.0.clone());
            }
        }
        write(&good).map_err(|e| e.to_string())?;
    }
    for id in &bad {
        let _ = app.emit("delay", json!({"id": id, "delay": -2}));
    }
    let mut results: Vec<(String, i32)> = bad.iter().map(|id| (id.clone(), -2)).collect();
    if !good.is_empty() {
        let tester = core::spawn(&exe, &path, &run, port, secret.clone(), |_| {})?;
        let holder = Mutex::new(Some(tester));
        core::wait_ready(&holder, port, &secret).await?;
        let client = core::http();
        let app2 = app.clone();
        let measured: Vec<(String, i32)> = futures::stream::iter(good.into_iter().map(|(id, _)| {
            let client = client.clone();
            let secret = secret.clone();
            let app = app2.clone();
            async move {
                let d = core::delay(&client, port, &secret, &id).await.map(|d| d as i32).unwrap_or(-1);
                let _ = app.emit("delay", json!({"id": id, "delay": d}));
                (id, d)
            }
        }))
        .buffer_unordered(12)
        .collect()
        .await;
        results.extend(measured);
        drop(holder);
    }
    {
        let mut s = st.store.lock().unwrap();
        for (id, d) in results {
            if let Some(p) = s.profiles.iter_mut().find(|p| p.id == id) {
                p.delay = Some(d);
            }
        }
    }
    st.save();
    emit_snapshot(&app);
    Ok(())
}

#[tauri::command]
async fn connect_best(app: AppHandle) -> Result<(), String> {
    test_delays(app.clone(), None).await?;
    let best = {
        let st = app.state::<App>();
        let s = st.store.lock().unwrap();
        s.profiles.iter().filter(|p| p.delay.unwrap_or(-1) > 0).min_by_key(|p| p.delay.unwrap()).map(|p| p.id.clone())
    };
    let Some(best) = best else { return Err("هیچ سروری جواب نداد".into()) };
    let st = app.state::<App>();
    st.store.lock().unwrap().selected = Some(best);
    st.save();
    if *st.phase.lock().unwrap() != Phase::Off {
        do_disconnect(&app);
    }
    do_connect(app).await
}

#[tauri::command]
async fn refresh_home(app: AppHandle) -> Option<IpInfo> {
    let info = lookup_ip(None).await;
    let st = app.state::<App>();
    if info.is_some() {
        *st.home.lock().unwrap() = info.clone();
        emit_snapshot(&app);
    }
    info
}

// ---------- app ----------

fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

fn wait_for_parent() {
    for a in std::env::args() {
        if let Some(pid) = a.strip_prefix("--wait-pid=").and_then(|p| p.parse::<u32>().ok()) {
            for _ in 0..50 {
                let alive = std::process::Command::new("tasklist")
                    .args(["/FI", &format!("PID eq {pid}"), "/NH"])
                    .creation_flags_no_window()
                    .output()
                    .map(|o| String::from_utf8_lossy(&o.stdout).contains(&pid.to_string()))
                    .unwrap_or(false);
                if !alive {
                    return;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }
}

trait NoWindow {
    fn creation_flags_no_window(&mut self) -> &mut Self;
}
impl NoWindow for std::process::Command {
    fn creation_flags_no_window(&mut self) -> &mut Self {
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            self.creation_flags(0x0800_0000);
        }
        self
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    if std::env::args().any(|a| a == "--restore-proxy") {
        // Started from RunOnce after an unclean exit: put the proxy back and quit.
        winsys::restore_system_proxy();
        return;
    }
    wait_for_parent();
    let minimized = std::env::args().any(|a| a == "--minimized");

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show_main(app)))
        .plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, Some(vec!["--minimized"])))
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_opener::init())
        .setup(move |app| {
            let data_dir = app.path().app_data_dir()?;
            let res_dir = app.path().resource_dir()?;
            let store = Store::load(&data_dir);
            winsys::restore_system_proxy();
            let geodb = geo::GeoDb::open(&res_dir.join("resources").join("dbip-country-lite.mmdb"));
            let auto_connect = store.settings.auto_connect;
            app.manage(App {
                data_dir,
                res_dir,
                store: Mutex::new(store),
                core: Mutex::new(None),
                phase: Mutex::new(Phase::Off),
                error: Mutex::new(None),
                connected_id: Mutex::new(None),
                connected_at: Mutex::new(None),
                active_port: Mutex::new(None),
                home: Mutex::new(None),
                exit: Mutex::new(None),
                logs: Arc::new(Mutex::new(VecDeque::new())),
                generation: AtomicU64::new(0),
                geodb,
                tray_toggle: Mutex::new(None),
            });

            let toggle = MenuItem::with_id(app, "toggle", "اتصال", true, None::<&str>)?;
            let show = MenuItem::with_id(app, "show", "نمایش برنامه", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "خروج", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&toggle, &show, &quit])?;
            *app.state::<App>().tray_toggle.lock().unwrap() = Some(toggle);
            TrayIconBuilder::with_id("main")
                .icon(app.default_window_icon().unwrap().clone())
                .tooltip("پل")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, ev| match ev.id().as_ref() {
                    "toggle" => {
                        let app = app.clone();
                        tauri::async_runtime::spawn(async move {
                            let off = *app.state::<App>().phase.lock().unwrap() == Phase::Off;
                            if off {
                                if let Err(e) = do_connect(app.clone()).await {
                                    if e == "need_admin" {
                                        show_main(&app);
                                    }
                                }
                            } else {
                                do_disconnect(&app);
                                emit_snapshot(&app);
                            }
                        });
                    }
                    "show" => show_main(app),
                    "quit" => {
                        do_disconnect(app);
                        app.exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, ev| {
                    if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = ev {
                        show_main(tray.app_handle());
                    }
                })
                .build(app)?;

            if !minimized {
                show_main(app.handle());
            }
            let h = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let _ = refresh_home(h.clone()).await;
            });
            if auto_connect {
                let h = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    let _ = do_connect(h).await;
                });
            }
            Ok(())
        })
        .on_window_event(|w, ev| {
            if let WindowEvent::CloseRequested { api, .. } = ev {
                // Closing the window keeps the app (and the connection) in the tray.
                api.prevent_close();
                let _ = w.hide();
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_snapshot,
            get_logs,
            import_text,
            update_subscription,
            delete_subscription,
            rename_subscription,
            delete_profile,
            rename_profile,
            set_profile_country,
            select_profile,
            save_settings,
            connect,
            disconnect,
            connect_best,
            test_delays,
            refresh_home,
            restart_as_admin,
        ])
        .build(tauri::generate_context!())
        .expect("error while building app")
        .run(|app, ev| {
            if let tauri::RunEvent::Exit = ev {
                do_disconnect(app);
            }
        });
}
