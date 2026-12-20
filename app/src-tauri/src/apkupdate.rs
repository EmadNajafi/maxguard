//! Android: finds, downloads and checks new versions. Android itself installs
//! them, after asking the user (`install_update` in lib.rs).
//!
//! The feed is a file of its own (`latest-android.json`, written by
//! scripts/latest-json.mjs), so that it can never break the Windows one. The
//! APK is signed with the same key as the Windows installer.
use base64::Engine;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// MAXGUARD_ANDROID_FEED, set while building, makes a test build that reads
/// another feed. Never set it for a release.
pub const FEED: &str = match option_env!("MAXGUARD_ANDROID_FEED") {
    Some(u) => u,
    None => "https://github.com/EmadNajafi/maxguard/releases/latest/download/latest-android.json",
};
const PLATFORM: &str = "android-aarch64";
/// Far above the size of an APK; stops a wrong file from filling the phone.
const MAX_SIZE: u64 = 300 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub version: String,
    pub notes: String,
    url: String,
    signature: String,
}

/// "1.4.3" as numbers; anything else is not a version of ours.
fn numbers(v: &str) -> Option<[u64; 3]> {
    let mut parts = v.split('.').map(|p| if p.bytes().all(|b| b.is_ascii_digit()) { p.parse().ok() } else { None });
    let n = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(n)
}

/// What the feed offers, if it is newer than `current`.
fn offered(feed: &Value, current: &str) -> Result<Option<Found>, String> {
    let text = |v: &Value| v.as_str().map(str::to_string);
    let version = text(&feed["version"]).ok_or("bad feed")?;
    let new = numbers(&version).ok_or("bad version in feed")?;
    if new <= numbers(current).ok_or("bad current version")? {
        return Ok(None);
    }
    let p = &feed["platforms"][PLATFORM];
    Ok(Some(Found {
        version,
        notes: text(&feed["notes"]).unwrap_or_default(),
        url: text(&p["url"]).ok_or("no APK in feed")?,
        signature: text(&p["signature"]).ok_or("no signature in feed")?,
    }))
}

/// `via` = local proxy port, for when GitHub can't be reached directly. There
/// is no limit on the whole download, only on silence.
fn client(via: Option<u16>) -> Result<reqwest::Client, String> {
    let b = crate::core::client_builder().connect_timeout(Duration::from_secs(12)).read_timeout(Duration::from_secs(30));
    match via {
        Some(p) => b.proxy(reqwest::Proxy::all(format!("http://127.0.0.1:{p}")).map_err(|e| e.to_string())?),
        None => b.no_proxy(),
    }
    .build()
    .map_err(|e| e.to_string())
}

async fn get(url: &str, via: Option<u16>) -> Result<reqwest::Response, String> {
    client(via)?.get(url).send().await.and_then(|r| r.error_for_status()).map_err(|e| e.to_string())
}

pub async fn check(feed: &str, current: &str, via: Option<u16>) -> Result<Option<Found>, String> {
    let v: Value = get(feed, via).await?.json().await.map_err(|e| e.to_string())?;
    offered(&v, current)
}

/// The key updates are signed with: the one in tauri.conf.json.
fn public_key() -> Result<String, String> {
    let conf: Value = serde_json::from_str(include_str!("../tauri.conf.json")).map_err(|e| e.to_string())?;
    Ok(conf["plugins"]["updater"]["pubkey"].as_str().ok_or("no update key")?.to_string())
}

/// Signature check, the same as Tauri's updater does on Windows.
fn verify(data: &[u8], signature: &str, key: &str) -> Result<(), String> {
    let text = |b64: &str| -> Result<String, String> {
        let raw = base64::engine::general_purpose::STANDARD.decode(b64.trim()).map_err(|e| e.to_string())?;
        String::from_utf8(raw).map_err(|e| e.to_string())
    };
    let key = minisign_verify::PublicKey::decode(&text(key)?).map_err(|e| e.to_string())?;
    let sig = minisign_verify::Signature::decode(&text(signature)?).map_err(|e| e.to_string())?;
    key.verify(data, &sig, true).map_err(|e| e.to_string())
}

fn verified(file: &Path, f: &Found, key: &str) -> Result<(), String> {
    verify(&std::fs::read(file).map_err(|e| e.to_string())?, &f.signature, key)
}

fn file_for(dir: &Path, f: &Found) -> PathBuf {
    dir.join(format!("MaxGuard-{}.apk", f.version))
}

/// The update, if it is already on the phone and intact: downloaded before,
/// but not installed.
pub async fn ready(f: &Found, dir: &Path) -> Option<PathBuf> {
    ready_with(f, dir, public_key().ok()?).await
}

async fn ready_with(f: &Found, dir: &Path, key: String) -> Option<PathBuf> {
    let (f, file) = (f.clone(), file_for(dir, f));
    tauri::async_runtime::spawn_blocking(move || verified(&file, &f, &key).is_ok().then_some(file)).await.ok()?
}

/// Downloads the APK and checks its signature. Only a file that passed gets
/// the name that `ready` looks for.
pub async fn download(f: &Found, dir: &Path, via: Option<u16>, progress: impl FnMut(u64, Option<u64>)) -> Result<PathBuf, String> {
    download_with(f, dir, via, public_key()?, progress).await
}

async fn download_with(f: &Found, dir: &Path, via: Option<u16>, key: String, mut progress: impl FnMut(u64, Option<u64>)) -> Result<PathBuf, String> {
    use tokio::io::AsyncWriteExt;
    tidy(dir, None);
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let part = dir.join("download.part");
    let mut res = get(&f.url, via).await?;
    let total = res.content_length();
    let mut out = tokio::io::BufWriter::new(tokio::fs::File::create(&part).await.map_err(|e| e.to_string())?);
    let (mut got, mut shown) = (0u64, 0u64);
    while let Some(chunk) = res.chunk().await.map_err(|e| e.to_string())? {
        got += chunk.len() as u64;
        if got > MAX_SIZE {
            return Err("file too large".into());
        }
        out.write_all(&chunk).await.map_err(|e| e.to_string())?;
        // Not for every chunk: that floods the screen with events.
        if got - shown >= 256 * 1024 || Some(got) == total {
            shown = got;
            progress(got, total);
        }
    }
    out.flush().await.map_err(|e| e.to_string())?;
    drop(out);
    let (f, file) = (f.clone(), file_for(dir, f));
    tauri::async_runtime::spawn_blocking(move || {
        if let Err(e) = verified(&part, &f, &key) {
            let _ = std::fs::remove_file(&part);
            return Err(e);
        }
        std::fs::rename(&part, &file).map_err(|e| e.to_string())?;
        Ok(file)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Deletes old downloads, all but the one for `keep`.
pub fn tidy(dir: &Path, keep: Option<&Found>) {
    let keep = keep.map(|f| file_for(dir, f));
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if Some(e.path()) != keep {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    fn feed(version: &str) -> Value {
        json!({"version": version, "notes": "n", "platforms": {PLATFORM: {"url": "https://x/a.apk", "signature": "s"}}})
    }

    #[test]
    fn only_newer_versions_are_offered() {
        for (v, newer) in [("1.4.4", true), ("1.10.0", true), ("2.0.0", true), ("1.4.3", false), ("1.4.2", false), ("0.9.9", false)] {
            assert_eq!(offered(&feed(v), "1.4.3").unwrap().is_some(), newer, "{v}");
        }
        for bad in ["", "1.4", "1.4.4.1", "v1.4.4", "1.4.4-beta", "1.+4.4", "../../x"] {
            assert!(offered(&feed(bad), "1.4.3").is_err(), "{bad}");
        }
        // Newer, but without an Android file.
        assert!(offered(&json!({"version": "9.0.0", "platforms": {}}), "1.4.3").is_err());
    }

    // "test" signed with a throwaway key (from minisign-verify's own tests).
    fn sample() -> (String, String) {
        let b64 = |s: &str| base64::engine::general_purpose::STANDARD.encode(s);
        (
            b64("untrusted comment: minisign public key E7620F1842B4E81F\nRWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3"),
            b64("untrusted comment: signature from minisign secret key\nRUQf6LRCGA9i559r3g7V1qNyJDApGip8MfqcadIgT9CuhV3EMhHoN1mGTkUidF/z7SrlQgXdy8ofjb7bNJJylDOocrCo8KLzZwo=\ntrusted comment: timestamp:1556193335\tfile:test\ny/rUw2y8/hOUYjZU71eHp/Wo1KZ40fGy2VJEDl34XMJM+TX48Ss/17u3IvIfbVR1FkZZSNCisQbuQY+bHwhEBg=="),
        )
    }

    #[test]
    fn signature() {
        let (key, sig) = sample();
        assert_eq!(verify(b"test", &sig, &key), Ok(()));
        assert!(verify(b"tesT", &sig, &key).is_err());
        assert!(verify(b"test", "", &key).is_err());
        // A good signature, but not made with MaxGuard's key.
        assert!(verify(b"test", &sig, &public_key().unwrap()).is_err());
    }

    /// Serves one file over HTTP, also when asked as a proxy.
    async fn serve(body: &'static [u8], status: &'static str) -> u16 {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = l.accept().await {
                let _ = s.read(&mut [0u8; 4096]).await;
                let _ = s.write_all(format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).as_bytes()).await;
                let _ = s.write_all(body).await;
                let _ = s.shutdown().await;
            }
        });
        port
    }

    #[tokio::test]
    async fn check_reads_the_feed() {
        let body: &'static str = Box::leak(feed("1.4.4").to_string().into_boxed_str());
        let port = serve(body.as_bytes(), "200 OK").await;
        let url = format!("http://127.0.0.1:{port}/latest-android.json");
        assert_eq!(check(&url, "1.4.3", None).await.unwrap().unwrap().version, "1.4.4");
        assert_eq!(check(&url, "1.4.4", None).await.unwrap(), None);
        // A release without the Android feed.
        let port = serve(b"Not Found", "404 Not Found").await;
        assert!(check(&format!("http://127.0.0.1:{port}/x"), "1.4.3", None).await.is_err());
    }

    #[tokio::test]
    async fn download_keeps_only_a_verified_file() {
        let dir = std::env::temp_dir().join(format!("mg-apk-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("MaxGuard-1.0.0.apk"), b"old").unwrap();
        let (key, signature) = sample();
        let port = serve(b"test", "200 OK").await;
        let f = Found { version: "9.0.0".into(), notes: String::new(), url: format!("http://127.0.0.1:{port}/a.apk"), signature };
        let names = || std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect::<Vec<_>>();

        assert_eq!(ready_with(&f, &dir, key.clone()).await, None);
        let mut last = (0, None);
        let file = download_with(&f, &dir, None, key.clone(), |g, t| last = (g, t)).await.unwrap();
        assert_eq!(last, (4, Some(4)));
        assert_eq!(std::fs::read(&file).unwrap(), b"test");
        assert_eq!(names(), ["MaxGuard-9.0.0.apk"], "the old download is gone");
        assert_eq!(ready_with(&f, &dir, key.clone()).await, Some(file.clone()));

        // Changed on the phone after the check.
        std::fs::write(&file, b"tesT").unwrap();
        assert_eq!(ready_with(&f, &dir, key.clone()).await, None);

        // A tampered file leaves nothing behind.
        let bad = Found { url: format!("http://127.0.0.1:{}/a.apk", serve(b"evil", "200 OK").await), ..f.clone() };
        assert!(download_with(&bad, &dir, None, key.clone(), |_, _| {}).await.is_err());
        assert!(names().is_empty());

        let gone = Found { url: format!("http://127.0.0.1:{}/a.apk", serve(b"test", "404 Not Found").await), ..f.clone() };
        assert!(download_with(&gone, &dir, None, key.clone(), |_, _| {}).await.is_err());

        // Through the proxy: the name resolves only there.
        let far = Found { url: "http://update.invalid/a.apk".into(), ..f.clone() };
        assert!(download_with(&far, &dir, None, key.clone(), |_, _| {}).await.is_err());
        assert!(download_with(&far, &dir, Some(port), key, |_, _| {}).await.is_ok());

        tidy(&dir, Some(&f));
        assert_eq!(names(), ["MaxGuard-9.0.0.apk"]);
        tidy(&dir, None);
        assert!(names().is_empty());
        let _ = std::fs::remove_dir(&dir);
    }

    /// The real files of a release, before it is published:
    /// MAXGUARD_TEST_FEED=<latest-android.json> MAXGUARD_TEST_APK=<apk>
    /// cargo test --lib release_files -- --ignored
    #[test]
    #[ignore]
    fn release_files() {
        let read = |k: &str| std::fs::read(std::env::var(k).unwrap()).unwrap();
        let f = offered(&serde_json::from_slice(&read("MAXGUARD_TEST_FEED")).unwrap(), "0.0.1").unwrap().unwrap();
        let mut apk = read("MAXGUARD_TEST_APK");
        assert!(f.url.ends_with(&format!("/v{0}/MaxGuard_{0}_android-arm64.apk", f.version)), "{}", f.url);
        let key = public_key().unwrap();
        assert_eq!(verify(&apk, &f.signature, &key), Ok(()));
        let mid = apk.len() / 2;
        apk[mid] ^= 1;
        assert!(verify(&apk, &f.signature, &key).is_err());
    }
}
