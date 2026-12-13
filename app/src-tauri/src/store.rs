//! Saved profiles, subscriptions and settings.

use crate::config::Settings;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub protocol: String,
    pub server: String,
    pub port: u16,
    /// sing-box outbound; null when only Xray can run this profile.
    #[serde(default)]
    pub outbound: Value,
    /// Xray outbound, when Xray can run this profile.
    #[serde(default)]
    pub xray: Option<Value>,
    #[serde(default)]
    pub country: Option<String>,
    /// "name", "ip" or "exit" — how the country was found.
    #[serde(default)]
    pub country_src: Option<String>,
    #[serde(default)]
    pub sub_id: Option<String>,
    /// Last measured delay in ms; -1 = failed, -2 = invalid config.
    #[serde(default)]
    pub delay: Option<i32>,
    /// SSH only: badvpn-udpgw port on the server.
    #[serde(default)]
    pub udpgw: Option<u16>,
    /// Share link, for editing (absent for configs added before 1.2.0).
    #[serde(default)]
    pub link: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Subscription {
    pub id: String,
    pub name: String,
    pub url: String,
    #[serde(default)]
    pub updated_at: Option<u64>,
    #[serde(default)]
    pub upload: Option<u64>,
    #[serde(default)]
    pub download: Option<u64>,
    #[serde(default)]
    pub total: Option<u64>,
    #[serde(default)]
    pub expire: Option<u64>,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Store {
    pub profiles: Vec<Profile>,
    pub subs: Vec<Subscription>,
    pub selected: Option<String>,
    pub settings: Settings,
}

impl Store {
    pub fn path(dir: &Path) -> PathBuf {
        dir.join("store.json")
    }

    pub fn load(dir: &Path) -> Store {
        let Ok(bytes) = std::fs::read(Self::path(dir)) else { return Store::default() };
        match serde_json::from_slice(&bytes) {
            Ok(s) => s,
            Err(_) => {
                // Never silently lose the user's servers: keep the unreadable file.
                let _ = std::fs::copy(Self::path(dir), dir.join(format!("store.broken-{}.json", now_secs())));
                Store::default()
            }
        }
    }

    /// Writes atomically (temp file + rename) so a crash can't corrupt it.
    pub fn save(&self, dir: &Path) {
        let _ = std::fs::create_dir_all(dir);
        let tmp = dir.join("store.json.tmp");
        if let Ok(bytes) = serde_json::to_vec_pretty(self) {
            if std::fs::write(&tmp, bytes).is_ok() {
                let _ = std::fs::rename(&tmp, Self::path(dir));
            }
        }
    }

    pub fn selected_profile(&self) -> Option<&Profile> {
        let id = self.selected.as_ref()?;
        self.profiles.iter().find(|p| &p.id == id)
    }
}

pub fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Parses `subscription-userinfo: upload=1; download=2; total=3; expire=4`.
pub fn parse_userinfo(h: &str, sub: &mut Subscription) {
    for part in h.split(';') {
        if let Some((k, v)) = part.split_once('=') {
            let v = v.trim().parse::<f64>().ok().map(|f| f as u64);
            match k.trim().to_lowercase().as_str() {
                "upload" => sub.upload = v,
                "download" => sub.download = v,
                "total" => sub.total = v,
                "expire" => sub.expire = v.filter(|x| *x > 0),
                _ => {}
            }
        }
    }
}
