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
        match serde_json::from_slice::<Store>(&bytes) {
            Ok(mut s) => {
                let renamed = s.settings.migrate_theme();
                if s.fix_duplicate_ids() | renamed {
                    s.save(dir);
                }
                s
            }
            Err(_) => {
                // Never silently lose the user's servers: keep the unreadable file.
                let _ = std::fs::copy(Self::path(dir), dir.join(format!("store.broken-{}.json", now_secs())));
                Store::default()
            }
        }
    }

    /// Gives a fresh id to every server whose id another server already has.
    /// Older versions could do that when a subscription listed the same
    /// server twice, and sing-box refuses a config with duplicate tags.
    pub fn fix_duplicate_ids(&mut self) -> bool {
        let mut seen = std::collections::HashSet::new();
        let mut changed = false;
        for p in &mut self.profiles {
            while !seen.insert(p.id.clone()) {
                p.id = uuid::Uuid::new_v4().simple().to_string()[..12].to_string();
                changed = true;
            }
        }
        changed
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_themes_map_to_new() {
        let mut s = Settings::default();
        for (old, new) in [("dark", "graphite"), ("light", "cloud"), ("midnight", "ocean"), ("emerald", "aurora"), ("nebula", "sunset"), ("system", "system"), ("neon", "neon")] {
            s.theme = old.into();
            assert_eq!(s.migrate_theme(), old != new);
            assert_eq!(s.theme, new);
        }
    }

    #[test]
    fn repairs_duplicate_ids() {
        let p = |id: &str| -> Profile {
            serde_json::from_value(serde_json::json!({"id": id, "name": "x", "protocol": "Shadowsocks", "server": "1.2.3.4", "port": 1080, "outbound": null})).unwrap()
        };
        let mut s = Store { profiles: vec![p("a"), p("a"), p("b"), p("a")], ..Default::default() };
        assert!(s.fix_duplicate_ids());
        let ids: std::collections::HashSet<_> = s.profiles.iter().map(|p| p.id.clone()).collect();
        assert_eq!(ids.len(), 4);
        assert_eq!((s.profiles[0].id.as_str(), s.profiles[2].id.as_str()), ("a", "b"));
        assert!(!s.fix_duplicate_ids());
    }
}
