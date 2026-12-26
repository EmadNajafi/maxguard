//! Notices a connection that is dead although the cores run and the app says
//! "connected": a phone network that forgot an idle connection, a switch from
//! Wi-Fi to mobile data, a computer back from sleep. Protocols that carry
//! everything in one connection (gRPC, SSH, Hysteria2), and the core's own
//! connection for DNS lookups with every protocol, can then wait for minutes.
//! `spawn_health` in lib.rs starts the cores again when this says so.

use serde_json::Value;
use std::collections::HashMap;
use std::io;
use std::net::Ipv4Addr;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpStream, UdpSocket};

/// Long enough for a slow server; two in a row must fail.
const PROBE_TIMEOUT: Duration = Duration::from_secs(6);
/// Least time between two restarts while the server doesn't come back.
const BACKOFF: [u64; 4] = [0, 15, 30, 60];

/// What is known about the current connection. Kept across the restarts it
/// causes, reset when the user connects.
#[derive(Default, Debug)]
pub struct Health {
    /// Requests and lookups count as failing only after they once worked: a
    /// server that blocks the test address must not cause restarts.
    http_worked: bool,
    dns_worked: bool,
    /// Restarts since the last sign of life.
    restarts: usize,
    /// The connection didn't come back after a restart (shown to the user).
    pub stalled: bool,
}

impl Health {
    /// Takes in a probe (None = not tested). True when something that used to
    /// work failed.
    pub fn failed(&mut self, http: Option<bool>, dns: Option<bool>) -> bool {
        let bad = (http == Some(false) && self.http_worked) || (dns == Some(false) && self.dns_worked);
        self.http_worked |= http == Some(true);
        self.dns_worked |= dns == Some(true);
        if !bad && (http == Some(true) || dns == Some(true)) {
            self.restarts = 0;
        }
        bad
    }

    /// Whether a test request has worked yet. Until then it is sent even while
    /// data arrives: without it a later failure couldn't be told apart from a
    /// server that blocks the test address.
    pub fn knows_http(&self) -> bool {
        self.http_worked
    }

    /// Whether a restart is due `since` the last one; counts it when so.
    pub fn restart(&mut self, since: Option<Duration>) -> bool {
        let wait = Duration::from_secs(BACKOFF[self.restarts.min(BACKOFF.len() - 1)]);
        let due = since.is_none_or(|s| s >= wait);
        if due {
            self.restarts += 1;
        }
        due
    }

    /// Whether restarts so far didn't help.
    pub fn hopeless(&self) -> bool {
        self.restarts > 0
    }
}

/// Bytes received so far by each open connection that uses the proxy.
#[derive(Default)]
pub struct Received(HashMap<String, u64>);

impl Received {
    /// Takes in the core's `/connections` answer. True when data came through
    /// the proxy since the last call: a sure sign that it works.
    pub fn grew(&mut self, answer: &Value) -> bool {
        let now: HashMap<String, u64> = answer["connections"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|c| c["chains"].as_array().is_some_and(|a| a.iter().any(|t| t == "proxy")))
            .filter_map(|c| Some((c["id"].as_str()?.to_string(), c["download"].as_u64()?)))
            .collect();
        let grew = now.iter().any(|(id, n)| *n > self.0.get(id).copied().unwrap_or(0));
        self.0 = now;
        grew
    }
}

/// Tests a new request and/or a lookup through the core's local port.
pub async fn probe(port: u16, http: bool, dns: bool) -> (Option<bool>, Option<bool>) {
    let ok = |r: Result<io::Result<()>, _>| matches!(r, Ok(Ok(())));
    tokio::join!(
        async { if http { Some(ok(tokio::time::timeout(PROBE_TIMEOUT, crate::core::request_once(port)).await)) } else { None } },
        async { if dns { Some(ok(tokio::time::timeout(PROBE_TIMEOUT, lookup(port)).await)) } else { None } },
    )
}

/// Looks up a name that can't be cached, the way apps' lookups reach the core
/// (UDP to port 53, which the core answers itself). Any DNS answer will do.
async fn lookup(port: u16) -> io::Result<()> {
    let mut ctl = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await?;
    ctl.write_all(&[5, 1, 0]).await?;
    let mut r = [0u8; 2];
    ctl.read_exact(&mut r).await?;
    ctl.write_all(&[5, 3, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
    let mut rep = [0u8; 10];
    ctl.read_exact(&mut rep).await?;
    if rep[1] != 0 || rep[3] != 1 {
        return Err(io::Error::other("no UDP"));
    }
    let udp = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    udp.connect((Ipv4Addr::LOCALHOST, u16::from_be_bytes([rep[8], rep[9]]))).await?;
    // SOCKS header to 172.19.0.2:53, then the question.
    let mut q = vec![0, 0, 0, 1, 172, 19, 0, 2, 0, 53, 0x4d, 0x47, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    let first = format!("mg{}", &crate::core::random_secret()[..12]);
    for label in [first.as_str(), "gstatic", "com"] {
        q.push(label.len() as u8);
        q.extend_from_slice(label.as_bytes());
    }
    q.extend_from_slice(&[0, 0, 1, 0, 1]);
    udp.send(&q).await?;
    let mut buf = [0u8; 1500];
    let n = udp.recv(&mut buf).await?;
    // NOERROR or "no such name"; SERVFAIL means the lookup didn't get through.
    if n > 22 && buf[10..12] == [0x4d, 0x47] && matches!(buf[13] & 15, 0 | 3) {
        Ok(())
    } else {
        Err(io::Error::other("lookup failed"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Against a running core: HEALTH_PORT=<mixed port> … health_live -- --ignored --nocapture
    #[tokio::test]
    #[ignore]
    async fn health_live() {
        let port: u16 = std::env::var("HEALTH_PORT").unwrap().parse().unwrap();
        println!("HEALTH {:?}", probe(port, true, true).await);
    }

    #[test]
    fn only_what_once_worked_can_fail() {
        let mut h = Health::default();
        // A server that blocks the test address.
        assert!(!h.failed(Some(false), Some(false)));
        assert!(!h.failed(Some(false), Some(true)));
        assert!(h.failed(None, Some(false)));
        assert!(!h.failed(Some(false), None));
        assert!(!h.failed(Some(true), Some(true)));
        assert!(h.failed(Some(false), Some(true)));
    }

    #[test]
    fn restarts_slow_down_until_it_works_again() {
        let s = |n| Some(Duration::from_secs(n));
        let mut h = Health::default();
        assert!(h.restart(None));
        assert!(h.hopeless());
        assert!(!h.restart(s(14)));
        assert!(h.restart(s(15)));
        assert!(!h.restart(s(29)));
        assert!(h.restart(s(30)));
        assert!(h.restart(s(60)));
        assert!(!h.restart(s(59)));
        assert!(!h.failed(Some(true), None));
        assert!(!h.hopeless());
        assert!(h.restart(s(1)));
    }

    #[test]
    fn sees_data_from_the_proxy_only() {
        let c = |id: &str, out: &str, n: u64| json!({"id": id, "chains": [out], "download": n});
        let mut r = Received::default();
        assert!(!r.grew(&json!({"connections": [c("a", "proxy", 0), c("b", "direct", 10)]})));
        assert!(!r.grew(&json!({"connections": [c("a", "proxy", 0), c("b", "direct", 99)]})));
        assert!(r.grew(&json!({"connections": [c("a", "proxy", 5)]})));
        assert!(!r.grew(&json!({"connections": [c("a", "proxy", 5)]})));
        assert!(r.grew(&json!({"connections": [c("a", "proxy", 5), c("n", "proxy", 1)]})));
        assert!(!r.grew(&json!({"connections": null})));
    }
}
