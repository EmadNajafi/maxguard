//! A second SSH login for games, calls and lookups.
//!
//! SSH carries everything in one TCP connection, so small packets wait behind
//! every download: ping rises from 60 ms to about a second. With a second
//! login for UDP and DNS they don't. Many SSH accounts allow only one login at
//! a time, so the core starts with everything on the first one, and
//! `spawn_second` in lib.rs moves traffic over once both are known to work.

use serde_json::{json, Value};
use std::io;
use std::time::Duration;
use tokio::net::TcpStream;

/// The core's switch between the two logins, and the second one.
pub const SWITCH: &str = "fast";
pub const TAG: &str = "proxy-fast";

const TIMEOUT: Duration = Duration::from_secs(6);

/// Local ports for the second login.
#[derive(Clone, Copy)]
pub struct Ports {
    /// Proxy that always uses the second login, to test it.
    pub probe: u16,
    /// Like `udpgw` of `config::build`, but over the first login: for UDP that
    /// is a download in itself.
    pub bulk_udp: Option<(u16, u16)>,
}

/// A connection held open through a local proxy port. When it ends, the login
/// that carries it most likely ended too: a new request would hide that,
/// because the core logs in again by itself.
pub struct Held(TcpStream);

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum State {
    Works,
    /// No answer in time: a full or dead line.
    Silent,
    Ended,
}

impl Held {
    pub async fn open(port: u16) -> Option<Held> {
        tokio::time::timeout(TIMEOUT, crate::core::RttProbe::open(port)).await.ok()?.ok().map(Held)
    }

    pub async fn state(&mut self) -> State {
        let r: Result<io::Result<()>, _> = tokio::time::timeout(TIMEOUT, crate::core::RttProbe::request(&mut self.0)).await;
        match r {
            Ok(Ok(())) => State::Works,
            Ok(Err(_)) => State::Ended,
            Err(_) => State::Silent,
        }
    }
}

/// Sends UDP and lookups through `tag` from now on.
pub async fn switch(client: &reqwest::Client, clash_port: u16, secret: &str, tag: &str) -> bool {
    let r = client
        .put(format!("http://127.0.0.1:{clash_port}/proxies/{SWITCH}"))
        .bearer_auth(secret)
        .timeout(Duration::from_secs(2))
        .json(&json!({ "name": tag }))
        .send()
        .await;
    r.is_ok_and(|r| r.status().is_success())
}

/// Adds the second login to the core's outbounds, with the switch on the first.
pub fn outbounds(proxy: &Value) -> [Value; 2] {
    let mut second = proxy.clone();
    second["tag"] = json!(TAG);
    [second, json!({"type": "selector", "tag": SWITCH, "outbounds": ["proxy", TAG], "default": "proxy", "interrupt_exist_connections": true})]
}
