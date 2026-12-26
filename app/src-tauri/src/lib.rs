#[macro_use]
mod i18n;
mod second;
mod udpgw;
#[cfg(target_os = "android")]
mod android;
#[cfg(desktop)]
mod bridge;
mod config;
mod core;
#[cfg(any(target_os = "android", test))]
mod dnsrelay;
mod geo;
mod health;
mod links;
mod store;
mod winsys;
mod xray;

use config::{Mode, RulePaths, Settings};
use futures::StreamExt;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use store::{now_secs, Profile, Store, Subscription};
#[cfg(desktop)]
use tauri::menu::{Menu, MenuItem};
#[cfg(desktop)]
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, WindowEvent};

const UA: &str = "v2rayN/7.0";

/// A server test or "fastest" search started from the extension is running.
static EXT_BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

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
    xray_core: Mutex<Option<core::Core>>,
    /// UDP-over-SSH bridge while connected to an SSH server with udpgw.
    udpgw: Mutex<Option<Vec<udpgw::Bridge>>>,
    /// SSH servers that turned out to allow only one login at a time.
    one_login: Mutex<std::collections::HashSet<String>>,
    /// Core carrying the current connection: "sing-box" or "Xray".
    engine: Mutex<Option<String>>,
    phase: Mutex<Phase>,
    error: Mutex<Option<String>>,
    connected_id: Mutex<Option<String>>,
    connected_at: Mutex<Option<u64>>,
    active_port: Mutex<Option<u16>>,
    home: Mutex<Option<IpInfo>>,
    exit: Mutex<Option<IpInfo>>,
    logs: Arc<Mutex<VecDeque<String>>>,
    /// Number of the current connection; changes when it starts or stops.
    generation: AtomicU64,
    /// Guards every change of `generation` together with what belongs to the
    /// connection (cores, phase, system proxy). Never held across an await or
    /// a call into Android.
    conn: Mutex<()>,
    /// Only one connection is being set up at a time: a canceled one finishes
    /// cleaning up before the next starts.
    connecting: tokio::sync::Mutex<()>,
    /// Times the core died shortly after (re)connecting.
    drops: AtomicU32,
    /// Whether traffic really gets through (see health.rs).
    health: Mutex<health::Health>,
    /// When a stalled connection was last started again.
    restarted: Mutex<Option<std::time::Instant>>,
    geodb: geo::GeoDb,
    /// Tray menu items: connect/disconnect, show, quit.
    #[cfg(desktop)]
    tray_items: Mutex<Vec<MenuItem<tauri::Wry>>>,
    /// Latest live numbers while connected (ping, jitter, loss, speed), for
    /// the browser extension.
    live: Mutex<Value>,
}

#[derive(Serialize, Clone)]
struct Snapshot {
    phase: Phase,
    /// Connected, but the server stopped answering.
    stalled: bool,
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
    engine: Option<String>,
    countries: &'static [geo::Country],
}

impl App {
    fn singbox(&self) -> PathBuf {
        #[cfg(target_os = "android")]
        return android::singbox();
        #[cfg(not(target_os = "android"))]
        self.res_dir.join("resources").join("sing-box.exe")
    }
    fn xray_exe(&self) -> PathBuf {
        #[cfg(target_os = "android")]
        return android::xray();
        #[cfg(not(target_os = "android"))]
        self.res_dir.join("resources").join(config::XRAY_EXE)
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
            stalled: self.health.lock().unwrap().stalled,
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
            engine: self.engine.lock().unwrap().clone(),
            countries: geo::COUNTRIES,
        }
    }
}

fn emit_snapshot(app: &AppHandle) {
    let st = app.state::<App>();
    let _ = app.emit("snapshot", st.snapshot());
    // On the main thread, without waiting for it: the tray can only be changed
    // there, and the last change posted always sees the latest phase.
    #[cfg(desktop)]
    {
        let a = app.clone();
        let _ = app.run_on_main_thread(move || update_tray(&a));
    }
}

/// Tray menu texts and icon: in color only while connected.
#[cfg(desktop)]
fn update_tray(app: &AppHandle) {
    static COLORED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let st = app.state::<App>();
    let phase = st.phase.lock().unwrap().clone();
    if let [toggle, show, quit] = st.tray_items.lock().unwrap().as_slice() {
        let _ = toggle.set_text(if phase != Phase::Off { tr!("قطع اتصال", "Disconnect") } else { tr!("اتصال", "Connect") });
        let _ = show.set_text(tr!("نمایش برنامه", "Show MaxGuard"));
        let _ = quit.set_text(tr!("خروج", "Quit"));
    }
    let (Some(tray), Some(icon)) = (app.tray_by_id("main"), app.default_window_icon()) else { return };
    let on = phase == Phase::On;
    if COLORED.swap(on, Ordering::Relaxed) != on {
        let _ = tray.set_icon(Some(if on { icon.clone() } else { grey_icon(icon) }));
    }
}

/// The icon without color, darkened so it shows on light and dark taskbars.
#[cfg(desktop)]
fn grey_icon(icon: &tauri::image::Image) -> tauri::image::Image<'static> {
    let mut px = icon.rgba().to_vec();
    for p in px.chunks_exact_mut(4) {
        let light = (p[0] as u32 * 299 + p[1] as u32 * 587 + p[2] as u32 * 114) / 1000;
        p[..3].fill((light * 65 / 100) as u8);
    }
    tauri::image::Image::new_owned(px, icon.width(), icon.height())
}

// ---------- IP lookups ----------

async fn lookup_ip(proxy_port: Option<u16>) -> Option<IpInfo> {
    let mut b = core::client_builder().timeout(Duration::from_secs(8)).user_agent("curl/8.0");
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

/// Same server and settings. Compares the sing-box outbound when there is one
/// (profiles saved before Xray support have no Xray outbound), else the Xray one.
fn same_server(a: &Value, ax: &Option<Value>, b: &Value, bx: &Option<Value>) -> bool {
    if !a.is_null() || !b.is_null() {
        a == b
    } else {
        ax == bx
    }
}

/// Resolves server names with the system resolver, in parallel, IPv4 first.
/// Names that do not resolve are left out.
async fn resolve_names(names: Vec<String>) -> std::collections::BTreeMap<String, Vec<String>> {
    let tasks: Vec<_> = names
        .into_iter()
        .map(|n| {
            tokio::spawn(async move {
                let r = tokio::time::timeout(Duration::from_secs(5), tokio::net::lookup_host((n.clone(), 443))).await;
                let addrs: Vec<std::net::IpAddr> = match r {
                    Ok(Ok(it)) => it.map(|a| a.ip()).collect(),
                    _ => vec![],
                };
                let v4: Vec<String> = addrs.iter().filter(|a| a.is_ipv4()).map(|a| a.to_string()).collect();
                let ips = if v4.is_empty() { addrs.iter().map(|a| a.to_string()).collect() } else { v4 };
                (n, ips)
            })
        })
        .collect();
    let mut out = std::collections::BTreeMap::new();
    for t in tasks {
        if let Ok((n, mut ips)) = t.await {
            ips.dedup();
            if !ips.is_empty() {
                out.insert(n, ips);
            }
        }
    }
    out
}

/// Whether Xray carries this profile's traffic (sing-box always stays in front).
fn uses_xray(p: &Profile, s: &Settings) -> bool {
    p.xray.is_some() && (p.outbound.is_null() || s.core == "xray")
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
        xray: p.xray,
        udpgw: p.udpgw,
        link: p.link,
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

/// Panels pick the format by User-Agent: some answer a client name like
/// v2rayN with a full Xray JSON config instead of links, while others only
/// serve known clients. Ask as Pol first, then as v2rayN, and keep the first
/// answer that has links in it.
async fn fetch_sub(url: &str, proxy_port: Option<u16>) -> Result<(String, Option<String>), String> {
    let mut first: Option<Result<(String, Option<String>), String>> = None;
    for ua in [concat!("MaxGuard/", env!("CARGO_PKG_VERSION")), UA] {
        let r = fetch_sub_as(url, proxy_port, ua).await;
        if let Ok((body, _)) = &r {
            if !links::subscription_lines(body).is_empty() {
                return r;
            }
        }
        first.get_or_insert(r);
    }
    first.unwrap()
}

async fn fetch_sub_as(url: &str, proxy_port: Option<u16>, ua: &str) -> Result<(String, Option<String>), String> {
    let mut b = core::client_builder().timeout(Duration::from_secs(20)).user_agent(ua);
    b = match proxy_port {
        Some(p) => b.proxy(reqwest::Proxy::all(format!("http://127.0.0.1:{p}")).map_err(|e| e.to_string())?),
        None => b.no_proxy(),
    };
    let resp = b.build().map_err(|e| e.to_string())?.get(url).send().await.map_err(|e| tr!("دریافت ناموفق: {e}", "Download failed: {e}"))?;
    if !resp.status().is_success() {
        return Err(tr!("سرور سابسکریپشن خطا داد: {}", "The subscription server returned an error: {}", resp.status()));
    }
    let info = resp.headers().get("subscription-userinfo").and_then(|h| h.to_str().ok()).map(|s| s.to_string());
    let body = resp.text().await.map_err(|e| e.to_string())?;
    Ok((body, info))
}

async fn update_sub_inner(app: &AppHandle, sub_id: &str) -> Result<usize, String> {
    let st = app.state::<App>();
    let url = {
        let s = st.store.lock().unwrap();
        s.subs.iter().find(|x| x.id == sub_id).map(|x| x.url.clone()).ok_or_else(|| tr!("سابسکریپشن پیدا نشد", "Subscription not found"))?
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
        let e = tr!("هیچ کانفیگ قابل‌استفاده‌ای در این سابسکریپشن نبود", "No usable configs in this subscription");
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
        // Each old server hands its id on once: a subscription may list the
        // same server twice, and two servers must never share an id.
        let mut taken = std::collections::HashSet::new();
        for pl in parsed {
            let mut p = new_profile(pl, Some(sub_id.to_string()));
            // Keep id, measured delay and country of servers that didn't change.
            if let Some(o) = old.iter().find(|o| !taken.contains(&o.id) && same_server(&o.outbound, &o.xray, &p.outbound, &p.xray)) {
                taken.insert(o.id.clone());
                p.id = o.id.clone();
                p.delay = o.delay;
                if matches!(o.country_src.as_deref(), Some("exit" | "manual")) || p.country.is_none() {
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
                errors.push(tr!("این سابسکریپشن قبلاً اضافه شده", "This subscription is already added"));
                continue;
            }
            let id = uuid::Uuid::new_v4().simple().to_string()[..10].to_string();
            let n = s.subs.len() + 1;
            s.subs.push(Subscription { id: id.clone(), name: tr!("سابسکریپشن {n}", "Subscription {n}"), url: item.clone(), ..Default::default() });
            new_subs.push(id);
        } else if links::is_link(&item) {
            match links::parse_link(&item) {
                Ok(p) => {
                    let mut s = st.store.lock().unwrap();
                    if s.profiles.iter().any(|x| same_server(&x.outbound, &x.xray, &p.outbound, &p.xray)) {
                        errors.push(tr!("«{}» قبلاً اضافه شده", "“{}” is already added", p.name));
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
        errors.push(tr!("هیچ لینک یا سابسکریپشنی پیدا نشد", "No links or subscriptions found"));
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

/// Saves an edited config. With `link`, the config is rebuilt from that share
/// link (same parser as importing); without one (configs added before links
/// were kept), only the name, address and port change. Used from the next connection.
#[tauri::command]
fn update_profile(app: AppHandle, id: String, name: String, link: Option<String>, server: Option<String>, port: Option<u16>) -> Result<(), String> {
    let st = app.state::<App>();
    {
        let mut s = st.store.lock().unwrap();
        let parsed = match link.as_deref().map(str::trim).filter(|l| !l.is_empty()) {
            Some(l) => Some(links::parse_link(l)?),
            None => None,
        };
        if let Some(pl) = &parsed {
            if s.profiles.iter().any(|x| x.id != id && same_server(&x.outbound, &x.xray, &pl.outbound, &pl.xray)) {
                return Err(tr!("این کانفیگ قبلاً اضافه شده", "This config is already added"));
            }
        }
        let p = s.profiles.iter_mut().find(|p| p.id == id).ok_or_else(|| tr!("سرور پیدا نشد", "Server not found"))?;
        let old_server = p.server.clone();
        match parsed {
            Some(pl) => {
                p.protocol = pl.protocol;
                p.server = pl.server;
                p.port = pl.port;
                p.outbound = pl.outbound;
                p.xray = pl.xray;
                p.udpgw = pl.udpgw;
                p.link = pl.link;
                if name.trim().is_empty() {
                    p.name = pl.name;
                }
            }
            None => {
                let server = server.map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).unwrap_or_else(|| p.server.clone());
                let port = port.filter(|x| *x != 0).unwrap_or(p.port);
                set_address(&mut p.outbound, &mut p.xray, &server, port);
                p.server = server;
                p.port = port;
            }
        }
        if !name.trim().is_empty() {
            p.name = name.trim().to_string();
        }
        p.delay = None;
        if p.server != old_server && p.country_src.as_deref() != Some("manual") {
            p.country = geo::from_name(&p.name).map(|c| c.to_string());
            p.country_src = p.country.as_ref().map(|_| "name".to_string());
        }
    }
    st.save();
    emit_snapshot(&app);
    spawn_geo_fill(app.clone());
    Ok(())
}

/// Changes the server address and port in both cores' outbounds.
fn set_address(outbound: &mut Value, xray: &mut Option<Value>, server: &str, port: u16) {
    if outbound.is_object() {
        outbound["server"] = json!(server);
        outbound["server_port"] = json!(port);
    }
    if let Some(x) = xray.as_mut() {
        let st = &mut x["settings"];
        for list in ["vnext", "servers"] {
            if let Some(Value::Object(first)) = st.get_mut(list).and_then(|v| v.get_mut(0)) {
                first.insert("address".into(), json!(server));
                first.insert("port".into(), json!(port));
            }
        }
        if st.get("address").is_some() {
            st["address"] = json!(server);
            st["port"] = json!(port);
        }
    }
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
    // Switching servers needs an explicit disconnect first.
    let same = st.store.lock().unwrap().selected.as_deref() == Some(id.as_str());
    if *st.phase.lock().unwrap() != Phase::Off && !same {
        return Err(tr!("برای تغییر سرور اول «قطع اتصال» را بزن", "Disconnect first to switch servers"));
    }
    st.store.lock().unwrap().selected = Some(id);
    st.save();
    emit_snapshot(&app);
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
        // Language and theme only change how things look: no reconnect for them.
        let conn = |x: &Settings| serde_json::to_value(Settings { lang: String::new(), lang_chosen: false, theme: String::new(), ..x.clone() }).ok();
        let changed = conn(&s.settings) != conn(&settings);
        i18n::set_lang(&settings.lang);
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
        Err(tr!("اجرای برنامه با دسترسی مدیر لغو شد", "Restarting as administrator was cancelled"))
    }
}

// ---------- connect / disconnect ----------

/// Ends the current connection's turn and stops its cores. Call with `conn` held.
fn stop_cores(st: &App) {
    st.generation.fetch_add(1, Ordering::SeqCst);
    if let Some(mut c) = st.core.lock().unwrap().take() {
        c.kill();
    }
    if let Some(mut c) = st.xray_core.lock().unwrap().take() {
        c.kill();
    }
    st.udpgw.lock().unwrap().take();
    *st.engine.lock().unwrap() = None;
    *st.connected_id.lock().unwrap() = None;
    *st.connected_at.lock().unwrap() = None;
    *st.exit.lock().unwrap() = None;
    *st.live.lock().unwrap() = json!({});
}

fn do_disconnect(app: &AppHandle) {
    disconnect_run(app, None, None);
}

/// Disconnects; with `only`, just when that connection is still the current
/// one. False when it wasn't. `error` is what the user is told.
fn disconnect_run(app: &AppHandle, only: Option<u64>, error: Option<String>) -> bool {
    let st = app.state::<App>();
    {
        let _g = st.conn.lock().unwrap();
        if only.is_some_and(|id| !st.is_current(id)) {
            return false;
        }
        stop_cores(&st);
        st.active_port.lock().unwrap().take();
        winsys::restore_system_proxy();
        *st.error.lock().unwrap() = error;
        *st.phase.lock().unwrap() = Phase::Off;
    }
    #[cfg(target_os = "android")]
    android::stop();
    true
}

impl App {
    fn is_current(&self, run_id: u64) -> bool {
        self.generation.load(Ordering::SeqCst) == run_id
    }

    /// Claims the right to connect: None when not disconnected.
    fn begin_run(&self) -> Option<u64> {
        let _g = self.conn.lock().unwrap();
        let mut phase = self.phase.lock().unwrap();
        if *phase != Phase::Off {
            return None;
        }
        *phase = Phase::Connecting;
        *self.error.lock().unwrap() = None;
        Some(self.generation.fetch_add(1, Ordering::SeqCst) + 1)
    }

    /// Hands a started process to the connection it was started for. When that
    /// was canceled meanwhile, the process is stopped and this returns false.
    fn adopt<T>(&self, run_id: u64, slot: &Mutex<Option<T>>, started: T) -> bool {
        let _g = self.conn.lock().unwrap();
        if !self.is_current(run_id) {
            return false;
        }
        *slot.lock().unwrap() = Some(started);
        true
    }

    fn log_tail(&self, n: usize) -> String {
        let tail: Vec<String> = self.logs.lock().unwrap().iter().rev().take(n).cloned().collect();
        tail.into_iter().rev().collect::<Vec<_>>().join(" | ")
    }
}

async fn do_connect(app: AppHandle) -> Result<(), String> {
    let st = app.state::<App>();
    let Some(run_id) = st.begin_run() else { return Ok(()) };
    st.drops.store(0, Ordering::SeqCst);
    *st.health.lock().unwrap() = Default::default();
    *st.restarted.lock().unwrap() = None;
    match connect_run(app.clone(), run_id, None).await {
        Err(e) if disconnect_run(&app, Some(run_id), Some(e.clone())) => {
            st.push_log(e.clone());
            emit_snapshot(&app);
            Err(e)
        }
        // Connected, or canceled by the user.
        _ => Ok(()),
    }
}

/// The core died while connected: starts it again on the same port. Until it
/// is back, the system proxy (or the phone's VPN) stays in place, so apps wait
/// instead of going out directly. In TUN mode the tunnel dies with the core,
/// and apps are direct for that moment.
async fn reconnect(app: AppHandle, run_id: u64, port: u16, reason: String) {
    let st = app.state::<App>();
    st.push_log(reason.clone());
    emit_snapshot(&app);
    let mut last = String::new();
    if st.drops.fetch_add(1, Ordering::SeqCst) < 3 {
        for wait in [0u64, 2, 5, 10] {
            tokio::time::sleep(Duration::from_secs(wait)).await;
            if !st.is_current(run_id) || vpn_gone(&app, run_id) {
                return;
            }
            st.push_log(tr!("در حال اتصال دوباره…", "Reconnecting…"));
            match connect_run(app.clone(), run_id, Some(port)).await {
                Ok(()) => return,
                Err(e) => last = e,
            }
        }
    }
    let msg = if last.is_empty() { reason } else { format!("{reason} {last}") };
    if vpn_gone(&app, run_id) || !disconnect_run(&app, Some(run_id), Some(msg.clone())) {
        return;
    }
    st.push_log(msg.clone());
    emit_snapshot(&app);
    // From here on traffic is direct: say so even when the window is hidden.
    #[cfg(target_os = "android")]
    android::notify(&tr!("اتصال MaxGuard قطع شد", "MaxGuard disconnected"), &msg);
    #[cfg(desktop)]
    show_main(&app);
}

/// The connection is dead though the core runs (see health.rs): starts the
/// cores again on the same port. The system proxy or the phone's VPN stays in
/// place, and unlike `reconnect` this never gives up and lets traffic out
/// directly: the server, or the network, may be back any time.
async fn recover(app: AppHandle, run_id: u64, port: u16, reason: String) {
    let st = app.state::<App>();
    let run_id = {
        let _g = st.conn.lock().unwrap();
        if !st.is_current(run_id) {
            return;
        }
        stop_cores(&st);
        *st.phase.lock().unwrap() = Phase::Connecting;
        st.generation.load(Ordering::SeqCst)
    };
    st.push_log(reason);
    emit_snapshot(&app);
    for wait in [0u64, 2, 5, 10].into_iter().chain(std::iter::repeat(30)) {
        tokio::time::sleep(Duration::from_secs(wait)).await;
        if !st.is_current(run_id) || vpn_gone(&app, run_id) {
            return;
        }
        match connect_run(app.clone(), run_id, Some(port)).await {
            Ok(()) => return,
            Err(e) => st.push_log(e),
        }
    }
}

/// SSH: moves games, calls and lookups to the second login (see second.rs) once
/// it works beside the first, and back when it stops to. With a server that
/// allows only one login everything stays on, or returns to, the first.
fn spawn_second(app: AppHandle, run_id: u64, clash_port: u16, secret: String, mixed_port: u16, probe_port: u16, profile_id: String) {
    use second::{Held, State};
    /// Times one login may end while the other goes on.
    const MAX_ENDED: u32 = 3;
    tauri::async_runtime::spawn(async move {
        let client = core::http();
        let st = app.state::<App>();
        let one_login = || {
            st.one_login.lock().unwrap().insert(profile_id.clone());
            tr!("این سرور SSH فقط یک اتصال هم‌زمان قبول می‌کند؛ همه‌چیز از همان یکی رد می‌شود", "This SSH server allows only one connection at a time; everything uses that one")
        };
        // Without an answer here nothing about the logins could be told later.
        let Some(mut main) = Held::open(mixed_port).await else { return };
        if !st.is_current(run_id) {
            return;
        }
        let Some(mut fast) = Held::open(probe_port).await else {
            if st.is_current(run_id) && main.state().await == State::Works {
                st.push_log(one_login());
            }
            return;
        };
        // A server that allows one login ends the older or the newer one now.
        tokio::time::sleep(Duration::from_secs(5)).await;
        let (m, f) = tokio::join!(main.state(), fast.state());
        if !st.is_current(run_id) {
            return;
        }
        if m == State::Ended {
            // The first one is back by itself, but would be ended again and
            // again while the second is logged in.
            return recover(app.clone(), run_id, mixed_port, one_login()).await;
        }
        if f != State::Works {
            if m == State::Works {
                st.push_log(one_login());
            }
            return;
        }
        if !second::switch(&client, clash_port, &secret, second::TAG).await {
            return;
        }
        st.push_log(tr!("اتصال دوم SSH برای بازی، تماس و DNS برقرار شد", "Second SSH connection for games, calls and DNS is up"));
        let (mut ended, mut first_ended) = (0, false);
        loop {
            tokio::time::sleep(Duration::from_secs(10)).await;
            if !st.is_current(run_id) {
                return;
            }
            let (m, f) = tokio::join!(main.state(), fast.state());
            if !st.is_current(run_id) {
                return;
            }
            if m == State::Works && f == State::Works {
                continue;
            }
            if f != State::Works {
                second::switch(&client, clash_port, &secret, "proxy").await;
            }
            // Both at once is the line, which spawn_health looks after.
            if (m == State::Ended && f == State::Works) || (m == State::Works && f != State::Works) {
                ended += 1;
            }
            first_ended |= m == State::Ended && f == State::Works;
            if ended >= MAX_ENDED {
                let why = one_login();
                if first_ended {
                    // Only new cores really log the second one out.
                    return recover(app.clone(), run_id, mixed_port, why).await;
                }
                return st.push_log(why);
            }
            if m != State::Works {
                loop {
                    if !st.is_current(run_id) {
                        return;
                    }
                    if let Some(h) = Held::open(mixed_port).await {
                        main = h;
                        break;
                    }
                    tokio::time::sleep(Duration::from_secs(5)).await;
                }
            }
            if f != State::Works {
                match Held::open(probe_port).await {
                    Some(h) if st.is_current(run_id) => {
                        fast = h;
                        second::switch(&client, clash_port, &secret, second::TAG).await;
                    }
                    // `fast` stays ended: tried again next time, until MAX_ENDED.
                    _ => {}
                }
            }
        }
    });
}

/// Watches whether traffic really gets through and calls `recover` when it
/// stopped to. Data arriving through the proxy is proof enough; without it a
/// small request (and a lookup, with `dns`) is tested, on a phone only while
/// apps use the tunnel, so an idle phone isn't kept awake.
fn spawn_health(app: AppHandle, run_id: u64, clash_port: u16, secret: String, mixed_port: u16, dns: bool) {
    const TICK: Duration = Duration::from_secs(4);
    tauri::async_runtime::spawn(async move {
        let client = core::http();
        let mut received = health::Received::default();
        let mut last_ok: Option<std::time::Instant> = None;
        let mut was_visible = ui_visible();
        #[cfg(target_os = "android")]
        let (mut net, mut packets) = android::link();
        loop {
            let before = std::time::SystemTime::now();
            tokio::time::sleep(TICK).await;
            let st = app.state::<App>();
            if !st.is_current(run_id) {
                return;
            }
            // The clock ran on much longer than the wait: back from sleep.
            let mut now = before.elapsed().map_or(true, |e| e > TICK + Duration::from_secs(20));
            let visible = ui_visible();
            now |= visible && !was_visible;
            was_visible = visible;
            #[cfg(target_os = "android")]
            {
                let (n, p) = android::link();
                if n == 0 {
                    continue; // No network at all: nothing to test or repair.
                }
                if net != 0 && n != net {
                    // Every connection belonged to the network before.
                    let why = tr!("شبکهٔ گوشی عوض شد؛ اتصال دوباره برقرار می‌شود", "The phone's network changed; reconnecting");
                    return recover(app.clone(), run_id, mixed_port, why).await;
                }
                net = n;
                let used = p != packets;
                packets = p;
                if !used && !now {
                    continue;
                }
            }
            let every = Duration::from_secs(if cfg!(not(target_os = "android")) { 20 } else if visible { 8 } else { 30 });
            let alive = core::connections(&client, clash_port, &secret).await.is_some_and(|v| received.grew(&v));
            if !now && last_ok.is_some_and(|t| t.elapsed() < every) {
                continue;
            }
            let http = !alive || !st.health.lock().unwrap().knows_http();
            if !http && !dns {
                last_ok = Some(std::time::Instant::now());
                continue;
            }
            let mut bad = false;
            for again in [false, true] {
                if again {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
                let (h, d) = health::probe(mixed_port, http, dns).await;
                if !st.is_current(run_id) {
                    return;
                }
                bad = st.health.lock().unwrap().failed(h, d);
                if !bad {
                    break;
                }
                // A slow test while a download goes on is no reason to cut it.
                if d != Some(false) && core::connections(&client, clash_port, &secret).await.is_some_and(|v| received.grew(&v)) {
                    bad = false;
                    break;
                }
            }
            if !bad {
                last_ok = Some(std::time::Instant::now());
                if std::mem::take(&mut st.health.lock().unwrap().stalled) {
                    emit_snapshot(&app);
                }
                continue;
            }
            last_ok = None;
            let (restart, news) = {
                let mut h = st.health.lock().unwrap();
                let news = h.hopeless() && !std::mem::replace(&mut h.stalled, true);
                let since = st.restarted.lock().unwrap().map(|t| t.elapsed());
                (h.restart(since), news)
            };
            if restart {
                *st.restarted.lock().unwrap() = Some(std::time::Instant::now());
                let why = tr!("سرور جواب نمی‌دهد؛ اتصال دوباره برقرار می‌شود", "The server stopped answering; reconnecting");
                return recover(app.clone(), run_id, mixed_port, why).await;
            }
            if news {
                emit_snapshot(&app);
            }
        }
    });
}

/// Android: when the user stopped the VPN from the notification or Android's
/// settings (or another VPN app took over), disconnects and returns true.
/// Reading this also keeps the DNS relay on the current network's server.
fn vpn_gone(app: &AppHandle, run_id: u64) -> bool {
    #[cfg(target_os = "android")]
    if !android::running() {
        if disconnect_run(app, Some(run_id), None) {
            emit_snapshot(app);
        }
        return true;
    }
    let _ = (app, run_id);
    false
}

/// Sets up connection `run_id`. Ok when connected or when it was canceled
/// meanwhile (nothing it started is left running then); on Err the caller
/// disconnects. `keep_port`: reconnecting, on the port apps already use.
async fn connect_run(app: AppHandle, run_id: u64, keep_port: Option<u16>) -> Result<(), String> {
    let st = app.state::<App>();
    let (profile, mut settings) = {
        let s = st.store.lock().unwrap();
        (s.selected_profile().cloned(), s.settings.clone())
    };
    let profile = profile.ok_or_else(|| tr!("اول یک سرور اضافه و انتخاب کن", "Add and select a server first"))?;
    if settings.mode == Mode::Tun && !winsys::is_elevated() {
        return Err("need_admin".into());
    }
    emit_snapshot(&app);
    #[cfg(target_os = "android")]
    {
        // The phone's VPN (Kotlin) feeds sing-box's local port: sing-box
        // itself runs as a plain proxy there.
        settings.mode = Mode::Proxy;
        settings.allow_lan = false;
        if keep_port.is_none() && !android::prepare(&app).await? {
            return Err(tr!("اجازهٔ VPN داده نشد", "VPN permission was not given"));
        }
    }
    let _turn = st.connecting.lock().await;
    if !st.is_current(run_id) {
        return Ok(());
    }
    if let Some(p) = keep_port {
        settings.mixed_port = p;
        // What a failed attempt before this one left.
        let _g = st.conn.lock().unwrap();
        if !st.is_current(run_id) {
            return Ok(());
        }
        st.core.lock().unwrap().take();
        st.xray_core.lock().unwrap().take();
        st.udpgw.lock().unwrap().take();
    } else if core::port_in_use(settings.mixed_port) {
        // Another app (often another VPN client) holds the port: use a free one for this session.
        let p = core::free_port();
        st.push_log(tr!("پورت {} در اختیار برنامه دیگری است؛ از پورت {p} استفاده شد", "Port {} is used by another app; using port {p}", settings.mixed_port));
        settings.mixed_port = p;
    }
    if !st.adopt(run_id, &st.active_port, settings.mixed_port) {
        return Ok(());
    }

    let run = st.run_dir();
    let via_xray = uses_xray(&profile, &settings);
    let proxy_outbound = if via_xray {
        // Xray carries the protocol behind a local SOCKS port; sing-box stays in
        // front for TUN, routing, DNS and stats.
        let socks = core::free_port();
        let xpath = run.join("xray.json");
        let xob = profile.xray.as_ref().unwrap();
        let mut xcfg = xray::client_config(xob, socks, settings.tls_fragment);
        // Resolved now, while the tunnel is not up yet (see xray::add_hosts).
        let hosts = resolve_names(xray::server_names([xob])).await;
        if !xray::server_names([xob]).is_empty() && hosts.is_empty() {
            return Err(tr!("آدرس سرور «{}» پیدا نشد (DNS).", "Couldn't resolve the server address “{}” (DNS).", xray::server_address(xob).unwrap_or("")));
        }
        xray::add_hosts(&mut xcfg, &hosts);
        std::fs::write(&xpath, serde_json::to_vec_pretty(&xcfg).unwrap()).map_err(|e| e.to_string())?;
        let (xexe, xcheck) = (st.xray_exe(), xpath.clone());
        if let Err(e) = core::bounded(move || xray::check(&xexe, &xcheck)).await {
            return Err(tr!("کانفیگ Xray این سرور معتبر نیست: {e}", "This server's Xray config is invalid: {e}"));
        }
        let logs_app = app.clone();
        let xp = core::spawn_xray(&st.xray_exe(), &xpath, move |line| {
            let line = format!("[xray] {line}");
            logs_app.state::<App>().push_log(line.clone());
            let _ = logs_app.emit("log", line);
        })?;
        if !st.adopt(run_id, &st.xray_core, xp) {
            return Ok(());
        }
        if let Err(e) = core::wait_ports(&st.xray_core, &[socks]).await {
            return Err(format!("{e}. {}", st.log_tail(2)));
        }
        xray::socks_outbound(socks)
    } else if profile.outbound.is_null() {
        return Err(tr!("این سرور فقط با Xray کار می‌کند ولی کانفیگ Xray ندارد", "This server only works with Xray but has no Xray config"));
    } else {
        profile.outbound.clone()
    };

    let clash_port = core::free_port();
    let secret = core::random_secret();
    let (geoip, geosite) = st.rule_paths();
    // SSH carries only TCP; with udpgw on the server, UDP goes through a local bridge.
    let ssh = !via_xray && profile.outbound["type"] == "ssh";
    // In proxy mode neither UDP nor lookups come through here.
    let mut second = (ssh && settings.mode == Mode::Tun && !st.one_login.lock().unwrap().contains(&profile.id))
        .then(|| second::Ports { probe: core::free_port(), bulk_udp: None });
    let udpgw_ports = match profile.udpgw.filter(|_| ssh) {
        Some(gw_port) => {
            let start = || async move {
                let in_port = core::free_port();
                let b = udpgw::start(in_port, gw_port).await.map_err(|e| format!("UDPGW: {e}"))?;
                Ok::<_, String>(((in_port, b.port), b))
            };
            let (ports, b) = start().await?;
            let mut bridges = vec![b];
            if let Some(s) = second.as_mut() {
                let (bulk, b) = start().await?;
                s.bulk_udp = Some(bulk);
                bridges.push(b);
            }
            if !st.adopt(run_id, &st.udpgw, bridges) {
                return Ok(());
            }
            st.push_log(format!("UDPGW: 127.0.0.1:{gw_port}"));
            Some(ports)
        }
        None => None,
    };
    #[allow(unused_mut)]
    let mut cfg = config::build(&proxy_outbound, &settings, &RulePaths { geoip_ir: &geoip, geosite_ir: &geosite }, clash_port, &secret, via_xray, udpgw_ports, second);
    #[cfg(target_os = "android")]
    config::for_android(&mut cfg, android::dns_port().await?);
    let cfg_path = run.join("config.json");
    std::fs::write(&cfg_path, serde_json::to_vec_pretty(&cfg).unwrap()).map_err(|e| e.to_string())?;

    let exe = st.singbox();
    let (cexe, ccfg, crun) = (exe.clone(), cfg_path.clone(), run.clone());
    if let Err(e) = core::bounded(move || core::check(&cexe, &ccfg, &crun)).await {
        return Err(tr!("کانفیگ این سرور معتبر نیست: {e}", "This server's config is invalid: {e}"));
    }

    let logs_app = app.clone();
    let core_proc = core::spawn(&exe, &cfg_path, &run, clash_port, secret.clone(), move |line| {
        let st = logs_app.state::<App>();
        st.push_log(line.clone());
        let _ = logs_app.emit("log", line);
    })?;
    if !st.adopt(run_id, &st.core, core_proc) {
        return Ok(());
    }
    if let Err(e) = core::wait_ready(&st.core, clash_port, &secret).await {
        return Err(format!("{e}. {}", st.log_tail(3)));
    }
    #[cfg(target_os = "android")]
    if keep_port.is_none() {
        if !st.is_current(run_id) {
            return Ok(());
        }
        let name = profile.name.clone();
        android::start(settings.mixed_port, "MaxGuard", &tr!("متصل به {name}", "Connected to {name}"), &tr!("قطع اتصال", "Disconnect"))
            .map_err(|e| tr!("VPN اندروید راه نیفتاد: {e}", "Android VPN didn't start: {e}"))?;
        if !st.is_current(run_id) {
            // Canceled just before the start: the cancel found nothing to stop.
            android::stop();
            return Ok(());
        }
    }
    {
        let _g = st.conn.lock().unwrap();
        if !st.is_current(run_id) {
            return Ok(());
        }
        #[cfg(not(target_os = "android"))]
        if settings.mode == Mode::Proxy && !settings.browser_only {
            if let Err(e) = winsys::set_system_proxy(settings.mixed_port) {
                st.push_log(tr!("تنظیم پراکسی سیستم ناموفق بود: {e}", "Setting the system proxy failed: {e}"));
            }
        }
        *st.connected_id.lock().unwrap() = Some(profile.id.clone());
        *st.connected_at.lock().unwrap() = Some(now_secs());
        *st.engine.lock().unwrap() = Some(if via_xray { "Xray" } else { "sing-box" }.into());
        *st.error.lock().unwrap() = None;
        *st.phase.lock().unwrap() = Phase::On;
    }
    emit_snapshot(&app);

    #[cfg(target_os = "android")]
    spawn_vpn_watch(app.clone(), run_id);
    spawn_stats(app.clone(), run_id, clash_port, secret.clone(), settings.mixed_port);
    spawn_quality(app.clone(), run_id, clash_port, secret.clone(), settings.mixed_port);
    // In proxy mode Windows apps leave lookups to the server.
    let dns = cfg!(target_os = "android") || settings.mode == Mode::Tun;
    if let Some(s) = second {
        spawn_second(app.clone(), run_id, clash_port, secret.clone(), settings.mixed_port, s.probe, profile.id.clone());
    }
    spawn_health(app.clone(), run_id, clash_port, secret, settings.mixed_port, dns);
    spawn_exit_lookup(app.clone(), run_id, profile.id.clone(), settings.mixed_port);
    Ok(())
}

/// False while the app isn't on the phone's screen: live numbers nobody sees
/// aren't measured then, to save battery and data. Always true on desktop.
fn ui_visible() -> bool {
    #[cfg(target_os = "android")]
    return android::visible();
    #[cfg(not(target_os = "android"))]
    true
}

/// Android: notices when the VPN was stopped outside the app (notification,
/// system settings, another VPN app) and disconnects the cores too.
#[cfg(target_os = "android")]
fn spawn_vpn_watch(app: AppHandle, run_id: u64) {
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(if ui_visible() { 2 } else { 5 })).await;
            if !app.state::<App>().is_current(run_id) {
                return;
            }
            if vpn_gone(&app, run_id) {
                return;
            }
        }
    });
}

fn spawn_stats(app: AppHandle, run_id: u64, port: u16, secret: String, mixed_port: u16) {
    tauri::async_runtime::spawn(async move {
        let client = core::http();
        let mut last: Option<(u64, u64)> = None;
        loop {
            tokio::time::sleep(Duration::from_secs(if ui_visible() { 1 } else { 5 })).await;
            let st = app.state::<App>();
            let died = {
                let _g = st.conn.lock().unwrap();
                if !st.is_current(run_id) {
                    return;
                }
                let alive = st.core.lock().unwrap().as_mut().map(|c| c.alive()).unwrap_or(false);
                // No Xray process means this connection doesn't use one.
                let xray_alive = st.xray_core.lock().unwrap().as_mut().map(|c| c.alive()).unwrap_or(true);
                if alive && xray_alive {
                    None
                } else {
                    let which = if alive { "Xray".to_string() } else { tr!("هسته sing-box", "The sing-box core") };
                    let reason = tr!("{which} به‌طور غیرمنتظره بسته شد. {}", "{which} closed unexpectedly. {}", st.log_tail(2));
                    // A connection that held for a minute starts the count anew.
                    if st.connected_at.lock().unwrap().is_some_and(|t| now_secs().saturating_sub(t) >= 60) {
                        st.drops.store(0, Ordering::SeqCst);
                    }
                    stop_cores(&st);
                    *st.phase.lock().unwrap() = Phase::Connecting;
                    Some((st.generation.load(Ordering::SeqCst), reason))
                }
            };
            if let Some((next, reason)) = died {
                return reconnect(app.clone(), next, mixed_port, reason).await;
            }
            if !ui_visible() {
                last = None;
                continue;
            }
            if let Some((up, down)) = core::traffic_totals(&client, port, &secret).await {
                let (su, sd) = match last {
                    Some((lu, ld)) => (up.saturating_sub(lu), down.saturating_sub(ld)),
                    None => (0, 0),
                };
                last = Some((up, down));
                {
                    let mut l = st.live.lock().unwrap();
                    l["down"] = json!(sd);
                    l["up"] = json!(su);
                }
                let _ = app.emit("stats", json!({"up": su, "down": sd, "upTotal": up, "downTotal": down}));
            }
        }
    });
}

/// While connected: real ping every 2 s over a kept-open connection (with
/// jitter and loss over the last minute), and the new-connection delay every 10 s.
fn spawn_quality(app: AppHandle, run_id: u64, clash_port: u16, secret: String, mixed_port: u16) {
    let app2 = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut probe = core::RttProbe::new(mixed_port);
        let mut samples: std::collections::VecDeque<Option<u32>> = std::collections::VecDeque::new();
        tokio::time::sleep(Duration::from_secs(2)).await;
        loop {
            if !app.state::<App>().is_current(run_id) {
                return;
            }
            if !ui_visible() {
                tokio::time::sleep(Duration::from_secs(2)).await;
                continue;
            }
            let d = probe.sample().await;
            if !app.state::<App>().is_current(run_id) {
                return;
            }
            if samples.len() == 30 {
                samples.pop_front();
            }
            samples.push_back(d);
            let (ping, jitter, loss) = core::quality(samples.make_contiguous());
            {
                let st = app.state::<App>();
                let mut l = st.live.lock().unwrap();
                l["ping"] = json!(ping);
                l["jitter"] = json!(jitter);
                l["loss"] = json!(loss);
            }
            let _ = app.emit("quality", json!({"ping": ping, "jitter": jitter, "loss": loss, "n": samples.len()}));
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    });
    tauri::async_runtime::spawn(async move {
        let client = core::http();
        tokio::time::sleep(Duration::from_secs(3)).await;
        loop {
            if !app2.state::<App>().is_current(run_id) {
                return;
            }
            if !ui_visible() {
                tokio::time::sleep(Duration::from_secs(2)).await;
                continue;
            }
            let d = core::delay(&client, clash_port, &secret, "proxy").await;
            if !app2.state::<App>().is_current(run_id) {
                return;
            }
            let _ = app2.emit("live_delay", json!({"delay": d}));
            tokio::time::sleep(Duration::from_secs(10)).await;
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
        if !st.is_current(run_id) {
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
            None => st.push_log(tr!("بررسی IP خروجی ممکن نشد؛ شاید سرور به اینترنت دسترسی ندارد", "Couldn't check the exit IP; the server may have no internet access")),
        }
        emit_snapshot(&app);
    });
}

#[tauri::command]
async fn connect(app: AppHandle) -> Result<(), String> {
    do_connect(app).await
}

#[tauri::command]
fn disconnect(app: AppHandle) {
    do_disconnect(&app);
    emit_snapshot(&app);
}

/// Android: colors the phone's status and navigation bars like the theme.
#[tauri::command]
fn set_bar_color(app: AppHandle, color: String, light: bool) {
    #[cfg(target_os = "android")]
    android::set_bar_color(&app, &color, light);
    #[cfg(not(target_os = "android"))]
    let _ = (app, color, light);
}

// ---------- app updates ----------
// Signed updates from the GitHub releases. Desktop: updates.rs. Android:
// apkupdate.rs downloads and checks the APK, then Android asks the user.
#[cfg(desktop)]
mod updates;
#[cfg(any(target_os = "android", test))]
#[cfg_attr(test, allow(dead_code))]
mod apkupdate;
#[cfg(target_os = "android")]
mod updates {
    use super::*;

    /// The update found by `check_update`. Locked during a download, so that
    /// a second tap waits for the first one's file.
    static FOUND: tokio::sync::Mutex<Option<apkupdate::Found>> = tokio::sync::Mutex::const_new(None);

    fn dir(app: &AppHandle) -> Result<PathBuf, String> {
        Ok(app.path().app_cache_dir().map_err(|e| e.to_string())?.join("updates"))
    }

    /// Ways to reach GitHub: directly (this app is outside its own VPN), then
    /// through the connected server.
    fn routes(app: &AppHandle) -> Vec<Option<u16>> {
        let st = app.state::<App>();
        let connected = *st.phase.lock().unwrap() == Phase::On;
        let port = *st.active_port.lock().unwrap();
        std::iter::once(None).chain(port.filter(|_| connected).map(Some)).collect()
    }

    #[tauri::command]
    pub async fn check_update(app: AppHandle) -> Result<Value, String> {
        let current = app.package_info().version.to_string();
        let mut r = Err(String::new());
        for via in routes(&app) {
            r = apkupdate::check(apkupdate::FEED, &current, via).await;
            if r.is_ok() {
                break;
            }
        }
        let found = r.map_err(|e| tr!("بررسی به‌روزرسانی ممکن نشد: {e}", "Couldn't check for updates: {e}"))?;
        let out = match &found {
            Some(f) => json!({"current": current, "available": true, "version": f.version, "notes": f.notes}),
            None => json!({"current": current, "available": false}),
        };
        let mut slot = FOUND.lock().await;
        if let Ok(d) = dir(&app) {
            apkupdate::tidy(&d, found.as_ref());
        }
        *slot = found;
        Ok(out)
    }

    /// Downloads the update found by `check_update` (progress as
    /// "update_progress"), checks its signature and opens Android's installer.
    #[tauri::command]
    pub async fn install_update(app: AppHandle) -> Result<(), String> {
        let slot = FOUND.lock().await;
        let f = slot.as_ref().ok_or_else(|| tr!("اول به‌روزرسانی را بررسی کن", "Check for updates first"))?;
        let dir = dir(&app)?;
        let mut r = apkupdate::ready(f, &dir).await.ok_or_else(String::new);
        if r.is_err() {
            for via in routes(&app) {
                let a = app.clone();
                r = apkupdate::download(f, &dir, via, move |got, total| {
                    let _ = a.emit("update_progress", json!({"got": got, "total": total}));
                })
                .await;
                if r.is_ok() {
                    break;
                }
            }
        }
        let apk = r.map_err(|e| tr!("دانلود به‌روزرسانی ناموفق بود: {e}", "Downloading the update failed: {e}"))?;
        android::install_apk(&apk).map_err(|e| tr!("نصب به‌روزرسانی ناموفق بود: {e}", "Installing the update failed: {e}"))
    }
}
#[cfg(desktop)]
use updates::PendingUpdate;

// ---------- delay test ----------

/// Sorts configs into usable and rejected ones by checking them in groups:
/// a group that fails is split in half until the bad ones are found. One
/// check takes about half a second, so this matters for long lists.
fn split_bad<T: Clone>(items: &[T], ok: &mut impl FnMut(&[T]) -> Result<bool, String>) -> Result<(Vec<T>, Vec<T>), String> {
    if items.is_empty() || ok(items)? {
        return Ok((items.to_vec(), vec![]));
    }
    if items.len() == 1 {
        return Ok((vec![], items.to_vec()));
    }
    let (a, b) = items.split_at(items.len() / 2);
    let (mut good, mut bad) = split_bad(a, ok)?;
    let (more_good, more_bad) = split_bad(b, ok)?;
    good.extend(more_good);
    bad.extend(more_bad);
    Ok((good, bad))
}

#[tauri::command]
async fn test_delays(app: AppHandle, ids: Option<Vec<String>>) -> Result<(), String> {
    let st = app.state::<App>();
    // sing-box targets: (id, outbound). Xray targets: (id, Xray outbound).
    let (mut targets, xray_targets): (Vec<(String, Value)>, Vec<(String, Value)>) = {
        let s = st.store.lock().unwrap();
        let mut sb = vec![];
        let mut xr = vec![];
        let mut seen = std::collections::HashSet::new();
        for p in s.profiles.iter().filter(|p| ids.as_ref().map_or(true, |ids| ids.contains(&p.id))) {
            // Tags must be unique or the tester core won't start.
            if !seen.insert(p.id.as_str()) {
                continue;
            }
            if uses_xray(p, &s.settings) {
                xr.push((p.id.clone(), p.xray.clone().unwrap()));
            } else if !p.outbound.is_null() {
                sb.push((p.id.clone(), p.outbound.clone()));
            }
        }
        (sb, xr)
    };
    if targets.is_empty() && xray_targets.is_empty() {
        return Ok(());
    }
    let exe = st.singbox();
    let run = st.run_dir();
    let fragment = st.store.lock().unwrap().settings.tls_fragment;
    let mut bad: Vec<String> = vec![];

    // Xray profiles: one Xray process with a SOCKS port per profile, and
    // sing-box measures through those ports like any other outbound.
    let mut xray_holder: Option<Mutex<Option<core::Core>>> = None;
    if !xray_targets.is_empty() {
        let xexe = st.xray_exe();
        let xpath = run.join("xray-tester.json");
        let mut used = std::collections::HashSet::new();
        let with_ports: Vec<(String, u16, Value)> = xray_targets
            .into_iter()
            .map(|(id, ob)| {
                let mut p = core::free_port();
                while !used.insert(p) {
                    p = core::free_port();
                }
                (id, p, ob)
            })
            .collect();
        let hosts = resolve_names(xray::server_names(with_ports.iter().map(|(_, _, o)| o))).await;
        let write = |list: &[(String, u16, Value)]| {
            let l: Vec<(u16, Value)> = list.iter().map(|(_, p, o)| (*p, o.clone())).collect();
            let mut cfg = xray::tester_config(&l, fragment);
            xray::add_hosts(&mut cfg, &hosts);
            std::fs::write(&xpath, serde_json::to_vec(&cfg).unwrap()).map_err(|e| e.to_string())
        };
        let (good, rejected) = split_bad(&with_ports, &mut |l| {
            write(l)?;
            Ok(xray::check(&xexe, &xpath).is_ok())
        })?;
        bad.extend(rejected.into_iter().map(|t| t.0));
        write(&good)?;
        if !good.is_empty() {
            let holder = Mutex::new(Some(core::spawn_xray(&xexe, &xpath, |_| {})?));
            let ports: Vec<u16> = good.iter().map(|t| t.1).collect();
            core::wait_ports(&holder, &ports).await?;
            for (id, port, _) in good {
                targets.push((id, xray::socks_outbound(port)));
            }
            xray_holder = Some(holder);
        }
    }

    let port = core::free_port();
    let secret = core::random_secret();
    let path = run.join("tester.json");

    // Drop outbounds sing-box rejects so one bad config doesn't break the rest.
    #[cfg(target_os = "android")]
    let dns = android::dns_port().await?;
    let write = |list: &[(String, Value)]| {
        #[allow(unused_mut)]
        let mut c = config::build_tester(list, fragment, port, &secret);
        #[cfg(target_os = "android")]
        config::for_android(&mut c, dns);
        std::fs::write(&path, serde_json::to_vec(&c).unwrap()).map_err(|e| e.to_string())
    };
    let (good, rejected) = split_bad(&targets, &mut |l| {
        write(l)?;
        Ok(core::check(&exe, &path, &run).is_ok())
    })?;
    bad.extend(rejected.into_iter().map(|t| t.0));
    write(&good)?;
    for id in &bad {
        let _ = app.emit("delay", json!({"id": id, "delay": -2}));
    }
    let mut results: Vec<(String, i32)> = bad.iter().map(|id| (id.clone(), -2)).collect();
    if !good.is_empty() {
        let last = Arc::new(Mutex::new(String::new()));
        let sink = last.clone();
        let tester = core::spawn(&exe, &path, &run, port, secret.clone(), move |line| {
            if line.contains("FATAL") || line.contains("ERROR") {
                *sink.lock().unwrap() = line;
            }
        })?;
        let holder = Mutex::new(Some(tester));
        if let Err(e) = core::wait_ready(&holder, port, &secret).await {
            std::thread::sleep(std::time::Duration::from_millis(200));
            let why = last.lock().unwrap().clone();
            return Err(if why.is_empty() { e } else { format!("{e}: {why}") });
        }
        let client = core::http();
        let app2 = app.clone();
        let measured: Vec<(String, i32)> = futures::stream::iter(good.into_iter().map(|(id, _)| {
            let client = client.clone();
            let secret = secret.clone();
            let app = app2.clone();
            async move {
                let d = core::delay_median(&client, port, &secret, &id).await.map(|d| d as i32).unwrap_or(-1);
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
    drop(xray_holder);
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
    if *app.state::<App>().phase.lock().unwrap() != Phase::Off {
        return Err(tr!("برای تغییر سرور اول «قطع اتصال» را بزن", "Disconnect first to switch servers"));
    }
    test_delays(app.clone(), None).await?;
    let best = {
        let st = app.state::<App>();
        let s = st.store.lock().unwrap();
        s.profiles.iter().filter(|p| p.delay.unwrap_or(-1) > 0).min_by_key(|p| p.delay.unwrap()).map(|p| p.id.clone())
    };
    let Some(best) = best else { return Err(tr!("هیچ سروری جواب نداد", "No server responded")) };
    let st = app.state::<App>();
    if *st.phase.lock().unwrap() != Phase::Off {
        // Connected by hand while the test was running: keep that.
        return Ok(());
    }
    st.store.lock().unwrap().selected = Some(best);
    st.save();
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

// ---------- browser extension (desktop) ----------

/// What the extension sees: no server addresses, keys or subscription links.
#[cfg(desktop)]
fn ext_state(app: &AppHandle) -> Value {
    let st = app.state::<App>();
    let active = *st.active_port.lock().unwrap();
    let s = st.store.lock().unwrap();
    let port = active.unwrap_or(s.settings.mixed_port);
    let servers: Vec<Value> = s
        .profiles
        .iter()
        .map(|p| json!({"id": p.id, "name": p.name, "country": p.country, "delay": p.delay, "group": p.sub_id, "protocol": p.protocol}))
        .collect();
    let groups: Vec<Value> = s.subs.iter().map(|g| json!({"id": g.id, "name": g.name})).collect();
    let ip = |i: &Option<IpInfo>| i.as_ref().map(|i| json!({"ip": i.ip, "country": i.country}));
    json!({
        "phase": *st.phase.lock().unwrap(),
        "error": *st.error.lock().unwrap(),
        "selected": s.selected,
        "connected_id": *st.connected_id.lock().unwrap(),
        "connected_at": *st.connected_at.lock().unwrap(),
        "now": now_secs(),
        "mode": s.settings.mode,
        "browser_only": s.settings.browser_only,
        // The port really in use: another one when the usual port was taken.
        "port": port,
        "lang": s.settings.lang,
        "theme": s.settings.theme,
        "home": ip(&st.home.lock().unwrap()),
        "exit": ip(&st.exit.lock().unwrap()),
        "live": *st.live.lock().unwrap(),
        "busy": EXT_BUSY.load(Ordering::SeqCst),
        "servers": servers,
        "groups": groups,
    })
}

/// Requests from the extension. Only these commands exist; long ones start
/// in the background and the extension follows them through "state".
#[cfg(desktop)]
async fn ext_command(app: AppHandle, cmd: String, args: Value) -> Result<Value, String> {
    let off = || *app.state::<App>().phase.lock().unwrap() == Phase::Off;
    match cmd.as_str() {
        "state" => {}
        "show" => show_main(&app),
        "select" => select_profile(app.clone(), args["id"].as_str().unwrap_or_default().to_string()).await?,
        "connect" | "connect_best" | "test" => {
            if cmd != "test" && !off() {
                return Ok(ext_state(&app));
            }
            let h = app.clone();
            let ids = args["ids"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect());
            let long = cmd != "connect";
            if long && EXT_BUSY.swap(true, Ordering::SeqCst) {
                return Ok(ext_state(&app));
            }
            tauri::async_runtime::spawn(async move {
                let r = match cmd.as_str() {
                    "connect" => do_connect(h.clone()).await,
                    "connect_best" => connect_best(h.clone()).await,
                    _ => test_delays(h.clone(), ids).await,
                };
                // Admin rights are asked for in the app window.
                if long {
                    EXT_BUSY.store(false, Ordering::SeqCst);
                }
                if matches!(&r, Err(e) if e == "need_admin") {
                    show_main(&h);
                }
            });
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
        "disconnect" => {
            do_disconnect(&app);
            emit_snapshot(&app);
        }
        "browser_only" => {
            let mut s = app.state::<App>().store.lock().unwrap().settings.clone();
            s.browser_only = args["on"].as_bool().unwrap_or(false);
            save_settings(app.clone(), s).await?;
        }
        _ => return Err("unknown command".into()),
    }
    Ok(ext_state(&app))
}

fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        #[cfg(desktop)]
        {
            let _ = w.show();
            let _ = w.unminimize();
            let _ = w.set_focus();
        }
        #[cfg(mobile)]
        let _ = w;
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
    #[cfg(desktop)]
    if bridge::is_host_launch() {
        // Started by a browser for the MaxGuard extension: relay its messages.
        bridge::run_host();
        return;
    }
    #[cfg(target_os = "android")]
    let _ = rustls::crypto::ring::default_provider().install_default();
    if std::env::args().any(|a| a == "--restore-proxy") {
        // Started from RunOnce after an unclean exit: put the proxy back and quit.
        winsys::restore_system_proxy();
        return;
    }
    wait_for_parent();
    let minimized = std::env::args().any(|a| a == "--minimized");

    let builder = tauri::Builder::default();
    #[cfg(desktop)]
    let builder = builder
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show_main(app)))
        .plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, Some(vec!["--minimized"])))
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(PendingUpdate(Mutex::new(None)));
    #[cfg(target_os = "android")]
    let builder = builder.plugin(android::plugin());
    builder
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_opener::init())
        .setup(move |app| {
            let data_dir = app.path().app_data_dir()?;
            // Debug builds only: test with separate data.
            #[cfg(debug_assertions)]
            let data_dir = std::env::var_os("MAXGUARD_DATA_DIR").map(PathBuf::from).unwrap_or(data_dir);
            #[cfg(not(target_os = "android"))]
            let res_dir = app.path().resource_dir()?;
            #[cfg(target_os = "android")]
            let res_dir = android::install_resources(&data_dir);
            let store = Store::load(&data_dir);
            i18n::set_lang(&store.settings.lang);
            winsys::restore_system_proxy();
            let geodb = geo::GeoDb::open(&res_dir.join("resources").join("dbip-country-lite.mmdb"));
            let auto_connect = store.settings.auto_connect;
            app.manage(App {
                data_dir,
                res_dir,
                store: Mutex::new(store),
                core: Mutex::new(None),
                xray_core: Mutex::new(None),
                udpgw: Mutex::new(None),
                one_login: Mutex::new(Default::default()),
                engine: Mutex::new(None),
                phase: Mutex::new(Phase::Off),
                error: Mutex::new(None),
                connected_id: Mutex::new(None),
                connected_at: Mutex::new(None),
                active_port: Mutex::new(None),
                home: Mutex::new(None),
                exit: Mutex::new(None),
                logs: Arc::new(Mutex::new(VecDeque::new())),
                generation: AtomicU64::new(0),
                conn: Mutex::new(()),
                connecting: tokio::sync::Mutex::new(()),
                drops: AtomicU32::new(0),
                health: Mutex::new(Default::default()),
                restarted: Mutex::new(None),
                geodb,
                #[cfg(desktop)]
                tray_items: Mutex::new(vec![]),
                live: Mutex::new(json!({})),
            });
            // Desktop: browser extension link and tray icon.
            #[cfg(desktop)]
            {
            bridge::register(&app.state::<App>().data_dir);
            {
                let h = app.handle().clone();
                bridge::serve(app.state::<App>().data_dir.clone(), move |cmd, args| {
                    let h = h.clone();
                    async move { ext_command(h, cmd, args).await }
                });
            }

            let toggle = MenuItem::with_id(app, "toggle", tr!("اتصال", "Connect"), true, None::<&str>)?;
            let show = MenuItem::with_id(app, "show", tr!("نمایش برنامه", "Show MaxGuard"), true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", tr!("خروج", "Quit"), true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&toggle, &show, &quit])?;
            *app.state::<App>().tray_items.lock().unwrap() = vec![toggle, show, quit];
            TrayIconBuilder::with_id("main")
                .icon(grey_icon(app.default_window_icon().unwrap()))
                .tooltip("MaxGuard")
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
            }

            if !minimized {
                show_main(app.handle());
            }
            // Debug builds only: connect, then check for and install an update
            // without clicks (used to test updating in Windows Sandbox).
            #[cfg(all(debug_assertions, desktop))]
            if std::env::args().any(|a| a == "--test-update") {
                let h = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    let dir = h.state::<App>().data_dir.clone();
                    let log = move |m: String| {
                        use std::io::Write;
                        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("test-update.log")) {
                            let _ = writeln!(f, "{m}");
                        }
                    };
                    tokio::time::sleep(Duration::from_secs(3)).await;
                    log(format!("connect: {:?}", connect(h.clone()).await));
                    for _ in 0..40 {
                        if *h.state::<App>().phase.lock().unwrap() == Phase::On {
                            break;
                        }
                        tokio::time::sleep(Duration::from_millis(500)).await;
                    }
                    log(format!("phase on: {}", *h.state::<App>().phase.lock().unwrap() == Phase::On));
                    log(format!("check: {:?}", updates::check_update(h.clone()).await));
                    log(format!("install: {:?}", updates::install_update(h.clone()).await));
                });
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
            update_profile,
            set_bar_color,
            updates::check_update,
            updates::install_update,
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
        .run(|app, ev| match ev {
            tauri::RunEvent::Exit => {
                do_disconnect(app);
                #[cfg(desktop)]
                bridge::stop(&app.state::<App>().data_dir);
            }
            // Swiped away from the recent apps while connected: the VPN goes on.
            #[cfg(target_os = "android")]
            tauri::RunEvent::ExitRequested { code: None, api, .. } => {
                if *app.state::<App>().phase.lock().unwrap() != Phase::Off {
                    api.prevent_exit();
                }
            }
            // Opened again after that: the new screen needs a window.
            #[cfg(target_os = "android")]
            tauri::RunEvent::ActivityRequested { activity_id, .. } => {
                let r = tauri::WebviewWindowBuilder::from_config(app, &app.config().app.windows[0]).and_then(|b| b.activity_id(activity_id).build());
                if let Err(e) = r {
                    app.state::<App>().push_log(format!("window: {e}"));
                }
            }
            _ => {}
        });
}

#[cfg(test)]
mod split_tests {
    #[test]
    fn finds_bad_ones_with_few_checks() {
        let all: Vec<u32> = (0..200).collect();
        let mut checks = 0;
        let (good, bad) = super::split_bad(&all, &mut |l| {
            checks += 1;
            Ok(!l.contains(&7) && !l.contains(&150))
        })
        .unwrap();
        assert_eq!(bad, [7, 150]);
        assert_eq!(good.len(), 198);
        assert!(good.is_sorted());
        assert!(checks < 40, "{checks} checks");
    }
}

#[cfg(test)]
mod sub_live {
    /// POL_SUB_URL=<url> cargo test --lib sub_live -- --ignored --nocapture
    #[test]
    #[ignore]
    fn fetch_real_subscription() {
        let url = std::env::var("POL_SUB_URL").unwrap();
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let (body, info) = rt.block_on(super::fetch_sub(&url, None)).unwrap();
        let n = crate::links::subscription_lines(&body).iter().filter(|l| crate::links::parse_link(l).is_ok()).count();
        eprintln!("parsed={n} userinfo={}", info.is_some());
        assert!(n > 0);
    }
}
