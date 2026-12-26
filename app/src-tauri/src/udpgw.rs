//! UDP over SSH through a badvpn-udpgw server.
//!
//! SSH only forwards TCP. SSH VPN servers commonly run `badvpn-udpgw` on the
//! server's loopback (usually 127.0.0.1:7300): a client sends UDP datagrams to
//! it framed inside one TCP stream, and it sends them on as real UDP.
//!
//! sing-box sends UDP to this bridge as a SOCKS5 UDP ASSOCIATE. For each
//! association the bridge opens a TCP stream to the udpgw port through the SSH
//! tunnel (a SOCKS5 CONNECT to a sing-box inbound routed to the SSH outbound)
//! and translates between SOCKS5 UDP packets and udpgw packets.
//!
//! udpgw protocol (badvpn `protocol/udpgw_proto.h`, `protocol/packetproto.h`):
//! every packet is `u16 length (little-endian)` + payload, and the payload is
//! `u8 flags, u16 conid (little-endian), address, data`. The address is IPv4
//! (4 bytes + port) or, with the IPv6 flag, IPv6 (16 bytes + port), both in
//! network byte order. A keepalive is a payload of just flags=KEEPALIVE and
//! conid 0; the server drops clients that stay silent for about 20 seconds.

use std::collections::{HashMap, VecDeque};
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::tcp::OwnedWriteHalf;
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::sync::watch;
use tokio::task::JoinHandle;

pub const DEFAULT_PORT: u16 = 7300;

const FLAG_KEEPALIVE: u8 = 1 << 0;
const FLAG_IPV6: u8 = 1 << 3;
const KEEPALIVE_EVERY: Duration = Duration::from_secs(10);

/// A running bridge. Dropping it stops every association.
pub struct Bridge {
    /// Local SOCKS5 port sing-box sends UDP to.
    pub port: u16,
    stop: watch::Sender<bool>,
}

impl Drop for Bridge {
    fn drop(&mut self) {
        let _ = self.stop.send(true);
    }
}

/// Starts the bridge. `upstream` is the local SOCKS5 port that leads through
/// the SSH tunnel; `udpgw_port` is the udpgw port on the SSH server's loopback.
pub async fn start(upstream: u16, udpgw_port: u16) -> io::Result<Bridge> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let port = listener.local_addr()?.port();
    let (stop, stop_rx) = watch::channel(false);
    let mut rx = stop_rx.clone();
    tokio::spawn(async move {
        loop {
            tokio::select! {
                acc = listener.accept() => {
                    let Ok((ctl, _)) = acc else { continue };
                    let rx = stop_rx.clone();
                    tokio::spawn(async move { let _ = associate(ctl, upstream, udpgw_port, rx).await; });
                }
                _ = rx.changed() => break,
            }
        }
    });
    Ok(Bridge { port, stop })
}

/// One SOCKS5 control connection: UDP ASSOCIATE only.
async fn associate(mut ctl: TcpStream, upstream: u16, udpgw_port: u16, mut stop: watch::Receiver<bool>) -> io::Result<()> {
    // Greeting: VER NMETHODS METHODS… → no authentication.
    let mut head = [0u8; 2];
    ctl.read_exact(&mut head).await?;
    let mut methods = vec![0u8; head[1] as usize];
    ctl.read_exact(&mut methods).await?;
    ctl.write_all(&[5, 0]).await?;
    // Request: VER CMD RSV ATYP ADDR PORT.
    let mut req = [0u8; 4];
    ctl.read_exact(&mut req).await?;
    skip_socks_addr(&mut ctl, req[3]).await?;
    if req[1] != 3 {
        ctl.write_all(&[5, 7, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
        return Ok(());
    }
    let udp = Arc::new(UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await?);
    let bound = udp.local_addr()?.port().to_be_bytes();
    let up = match socks_connect(upstream, udpgw_port).await {
        Ok(s) => s,
        Err(e) => {
            ctl.write_all(&[5, 1, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
            return Err(e);
        }
    };
    ctl.write_all(&[5, 0, 0, 1, 127, 0, 0, 1, bound[0], bound[1]]).await?;

    // Where replies go: the address sing-box sends from.
    let client: Arc<Mutex<Option<SocketAddr>>> = Arc::new(Mutex::new(None));
    let mut link = Some(Link::new(up, &udp, &client));
    let mut dial: Option<JoinHandle<TcpStream>> = None;
    let mut conids = Conids::default();
    let mut keepalive = tokio::time::interval(KEEPALIVE_EVERY);
    let mut buf = vec![0u8; 65536];
    let mut ctl_buf = [0u8; 64];
    loop {
        // The stream to udpgw ended. sing-box wouldn't start a new association
        // for a game or call that goes on, so the stream is replaced instead;
        // packets are lost until then, as UDP allows.
        if link.is_none() && dial.is_none() {
            dial = Some(tokio::spawn(redial(upstream, udpgw_port)));
        }
        let sent = tokio::select! {
            // The association lives as long as its control connection.
            n = ctl.read(&mut ctl_buf) => if matches!(n, Ok(n) if n > 0) { Ok(()) } else { break },
            r = udp.recv_from(&mut buf) => {
                let Ok((n, src)) = r else { continue };
                let Some((dst, data)) = parse_socks_udp(&buf[..n]).await else { continue };
                *client.lock().unwrap() = Some(src);
                let packet = encode(conids.get(dst), dst, data);
                match link.as_mut() {
                    Some(l) => l.out.write_all(&packet).await,
                    None => Ok(()),
                }
            }
            _ = keepalive.tick() => match link.as_mut() {
                Some(l) => l.out.write_all(&[3, 0, FLAG_KEEPALIVE, 0, 0]).await,
                None => Ok(()),
            },
            _ = async { (&mut link.as_mut().unwrap().replies).await }, if link.is_some() => Err(io::ErrorKind::UnexpectedEof.into()),
            up = async { dial.as_mut().unwrap().await }, if dial.is_some() => {
                dial = None;
                link = up.ok().map(|up| Link::new(up, &udp, &client));
                Ok(())
            }
            _ = stop.changed() => break,
        };
        if sent.is_err() {
            link = None;
        }
    }
    if let Some(d) = dial {
        d.abort();
    }
    Ok(())
}

/// The stream to udpgw: packets go out through `out`, a task passes on what
/// comes back.
struct Link {
    out: OwnedWriteHalf,
    replies: JoinHandle<()>,
}

impl Link {
    fn new(up: TcpStream, udp: &Arc<UdpSocket>, client: &Arc<Mutex<Option<SocketAddr>>>) -> Link {
        let _ = up.set_nodelay(true);
        let (mut up_r, out) = up.into_split();
        let (udp, client) = (udp.clone(), client.clone());
        let replies = tokio::spawn(async move {
            while let Ok(pkt) = read_frame(&mut up_r).await {
                let Some((from, data)) = decode(&pkt) else { continue };
                let to = *client.lock().unwrap();
                if let Some(to) = to {
                    let _ = udp.send_to(&socks_udp_packet(from, data), to).await;
                }
            }
        });
        Link { out, replies }
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.replies.abort();
    }
}

/// Opens a new stream to udpgw, trying until it works.
async fn redial(upstream: u16, udpgw_port: u16) -> TcpStream {
    let mut wait = Duration::from_millis(200);
    loop {
        tokio::time::sleep(wait).await;
        if let Ok(Ok(s)) = tokio::time::timeout(Duration::from_secs(10), socks_connect(upstream, udpgw_port)).await {
            return s;
        }
        wait = (wait * 3).min(Duration::from_secs(5));
    }
}

/// Numbers for the destinations of one association. The oldest is given up for
/// a new one, so a number never stands for two of them.
#[derive(Default)]
struct Conids {
    ids: HashMap<SocketAddr, u16>,
    used: VecDeque<SocketAddr>,
}

impl Conids {
    const MAX: usize = 1024;

    fn get(&mut self, dst: SocketAddr) -> u16 {
        if let Some(id) = self.ids.get(&dst) {
            return *id;
        }
        let id = if self.used.len() < Self::MAX {
            self.used.len() as u16
        } else {
            self.used.pop_front().and_then(|old| self.ids.remove(&old)).unwrap_or(0)
        };
        self.used.push_back(dst);
        self.ids.insert(dst, id);
        id
    }
}

/// Opens a TCP stream to `127.0.0.1:port` as seen from the SSH server.
async fn socks_connect(upstream: u16, port: u16) -> io::Result<TcpStream> {
    let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, upstream)).await?;
    s.write_all(&[5, 1, 0]).await?;
    let mut r = [0u8; 2];
    s.read_exact(&mut r).await?;
    if r != [5, 0] {
        return Err(io::Error::other("socks auth refused"));
    }
    let p = port.to_be_bytes();
    s.write_all(&[5, 1, 0, 1, 127, 0, 0, 1, p[0], p[1]]).await?;
    let mut rep = [0u8; 4];
    s.read_exact(&mut rep).await?;
    if rep[1] != 0 {
        return Err(io::Error::other(format!("socks connect failed ({})", rep[1])));
    }
    skip_socks_addr(&mut s, rep[3]).await?;
    Ok(s)
}

async fn skip_socks_addr(s: &mut TcpStream, atyp: u8) -> io::Result<()> {
    let len = match atyp {
        1 => 4,
        4 => 16,
        3 => s.read_u8().await? as usize,
        _ => return Err(io::Error::other("bad address type")),
    };
    let mut skip = vec![0u8; len + 2];
    s.read_exact(&mut skip).await?;
    Ok(())
}

async fn read_frame(r: &mut (impl AsyncReadExt + Unpin)) -> io::Result<Vec<u8>> {
    let len = r.read_u16_le().await? as usize;
    let mut pkt = vec![0u8; len];
    r.read_exact(&mut pkt).await?;
    Ok(pkt)
}

/// SOCKS5 UDP packet → destination and data. Domain names are resolved here,
/// because udpgw only takes addresses. Fragmented packets are dropped.
async fn parse_socks_udp(p: &[u8]) -> Option<(SocketAddr, &[u8])> {
    if p.len() < 4 || p[2] != 0 {
        return None;
    }
    let (ip, rest): (IpAddr, &[u8]) = match p[3] {
        1 if p.len() >= 10 => (Ipv4Addr::new(p[4], p[5], p[6], p[7]).into(), &p[8..]),
        4 if p.len() >= 22 => (Ipv6Addr::from(<[u8; 16]>::try_from(&p[4..20]).ok()?).into(), &p[20..]),
        3 => {
            let n = *p.get(4)? as usize;
            let host = std::str::from_utf8(p.get(5..5 + n)?).ok()?;
            let rest = p.get(5 + n..)?;
            let port = u16::from_be_bytes([*rest.first()?, *rest.get(1)?]);
            let addrs: Vec<SocketAddr> = tokio::net::lookup_host((host, port)).await.ok()?.collect();
            let a = addrs.iter().find(|a| a.is_ipv4()).or(addrs.first())?;
            return Some((*a, &rest[2..]));
        }
        _ => return None,
    };
    let port = u16::from_be_bytes([rest[0], rest[1]]);
    Some((SocketAddr::new(ip, port), &rest[2..]))
}

fn socks_udp_packet(from: SocketAddr, data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 22);
    out.extend_from_slice(&[0, 0, 0]);
    match from.ip() {
        IpAddr::V4(ip) => {
            out.push(1);
            out.extend_from_slice(&ip.octets());
        }
        IpAddr::V6(ip) => {
            out.push(4);
            out.extend_from_slice(&ip.octets());
        }
    }
    out.extend_from_slice(&from.port().to_be_bytes());
    out.extend_from_slice(data);
    out
}

/// One udpgw packet with its length prefix.
fn encode(conid: u16, dst: SocketAddr, data: &[u8]) -> Vec<u8> {
    let mut p = Vec::with_capacity(data.len() + 23);
    p.extend_from_slice(&[0, 0]);
    match dst.ip() {
        IpAddr::V4(ip) => {
            p.push(0);
            p.extend_from_slice(&conid.to_le_bytes());
            p.extend_from_slice(&ip.octets());
        }
        IpAddr::V6(ip) => {
            p.push(FLAG_IPV6);
            p.extend_from_slice(&conid.to_le_bytes());
            p.extend_from_slice(&ip.octets());
        }
    }
    p.extend_from_slice(&dst.port().to_be_bytes());
    p.extend_from_slice(data);
    let len = (p.len() - 2) as u16;
    p[..2].copy_from_slice(&len.to_le_bytes());
    p
}

/// udpgw payload (without the length prefix) → source address and data.
fn decode(p: &[u8]) -> Option<(SocketAddr, &[u8])> {
    let flags = *p.first()?;
    if flags & FLAG_KEEPALIVE != 0 {
        return None;
    }
    let a = p.get(3..)?;
    if flags & FLAG_IPV6 != 0 {
        let ip = Ipv6Addr::from(<[u8; 16]>::try_from(a.get(..16)?).ok()?);
        let port = u16::from_be_bytes([*a.get(16)?, *a.get(17)?]);
        Some((SocketAddr::new(ip.into(), port), &a[18..]))
    } else {
        let ip = Ipv4Addr::new(*a.first()?, *a.get(1)?, *a.get(2)?, *a.get(3)?);
        let port = u16::from_be_bytes([*a.get(4)?, *a.get(5)?]);
        Some((SocketAddr::new(ip.into(), port), &a[6..]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conids_stay_unique() {
        let mut c = Conids::default();
        let dst = |i: u32| SocketAddr::new(Ipv4Addr::from(i).into(), 53);
        assert_eq!((c.get(dst(1)), c.get(dst(2)), c.get(dst(1))), (0, 1, 0));
        for i in 0..70_000 {
            c.get(dst(i));
        }
        let ids: std::collections::HashSet<u16> = c.ids.values().copied().collect();
        assert_eq!((ids.len(), c.ids.len(), c.used.len()), (Conids::MAX, Conids::MAX, Conids::MAX));
    }

    #[test]
    fn udpgw_framing() {
        let dst: SocketAddr = "1.2.3.4:5353".parse().unwrap();
        let f = encode(0x0102, dst, b"hi");
        // len 11 LE | flags 0 | conid 0x0102 LE | 1.2.3.4 | port BE | data
        assert_eq!(f, [11, 0, 0, 2, 1, 1, 2, 3, 4, 0x14, 0xe9, b'h', b'i']);
        let (from, data) = decode(&f[2..]).unwrap();
        assert_eq!((from, data), (dst, &b"hi"[..]));

        let v6: SocketAddr = "[2001:db8::1]:443".parse().unwrap();
        let f6 = encode(7, v6, b"x");
        assert_eq!(f6[2], FLAG_IPV6);
        assert_eq!(decode(&f6[2..]).unwrap(), (v6, &b"x"[..]));
        // Keepalives carry nothing.
        assert!(decode(&[FLAG_KEEPALIVE, 0, 0]).is_none());
    }

    #[test]
    fn socks_udp_round_trip() {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let src: SocketAddr = "8.8.4.4:53".parse().unwrap();
        let pkt = socks_udp_packet(src, b"abc");
        let (dst, data) = rt.block_on(parse_socks_udp(&pkt)).unwrap();
        assert_eq!((dst, data), (src, &b"abc"[..]));
    }

    /// A game goes on when the stream to udpgw is replaced, over the same association.
    #[tokio::test(flavor = "multi_thread")]
    async fn association_outlives_the_stream() {
        // Stands for the SSH tunnel and udpgw: answers one packet per stream, then ends it.
        let gw = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let gw_port = gw.local_addr().unwrap().port();
        tokio::spawn(async move {
            loop {
                let (mut s, _) = gw.accept().await.unwrap();
                tokio::spawn(async move {
                    let mut hello = [0u8; 3];
                    s.read_exact(&mut hello).await.unwrap();
                    s.write_all(&[5, 0]).await.unwrap();
                    let mut req = [0u8; 10];
                    s.read_exact(&mut req).await.unwrap();
                    s.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0]).await.unwrap();
                    while let Ok(p) = read_frame(&mut s).await {
                        if p[0] & FLAG_KEEPALIVE == 0 {
                            let mut out = (p.len() as u16).to_le_bytes().to_vec();
                            out.extend_from_slice(&p);
                            s.write_all(&out).await.unwrap();
                            return;
                        }
                    }
                });
            }
        });
        let bridge = start(gw_port, 7300).await.unwrap();
        let mut ctl = TcpStream::connect(("127.0.0.1", bridge.port)).await.unwrap();
        ctl.write_all(&[5, 1, 0]).await.unwrap();
        let mut r = [0u8; 2];
        ctl.read_exact(&mut r).await.unwrap();
        ctl.write_all(&[5, 3, 0, 1, 0, 0, 0, 0, 0, 0]).await.unwrap();
        let mut rep = [0u8; 10];
        ctl.read_exact(&mut rep).await.unwrap();
        let udp = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        udp.connect(("127.0.0.1", u16::from_be_bytes([rep[8], rep[9]]))).await.unwrap();
        let mut answered = 0;
        for i in 0..40u8 {
            udp.send(&socks_udp_packet("9.9.9.9:9000".parse().unwrap(), &[i])).await.unwrap();
            let mut b = [0u8; 100];
            if tokio::time::timeout(Duration::from_millis(100), udp.recv(&mut b)).await.is_ok() {
                answered += 1;
            }
        }
        assert!(answered >= 3, "only {answered} answers");
    }

    /// End-to-end against a real udpgw. Run with
    /// `UDPGW_UPSTREAM=<socks port through SSH> UDPGW_PORTFILE=<file> cargo test --lib live_bridge -- --ignored`:
    /// writes the bridge port to that file and keeps it up for `UDPGW_SECS` seconds (default 60).
    #[test]
    #[ignore]
    fn live_bridge() {
        let up: u16 = std::env::var("UDPGW_UPSTREAM").unwrap().parse().unwrap();
        let port: u16 = std::env::var("UDPGW_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(DEFAULT_PORT);
        let secs: u64 = std::env::var("UDPGW_SECS").ok().and_then(|p| p.parse().ok()).unwrap_or(60);
        let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
        rt.block_on(async {
            let b = start(up, port).await.unwrap();
            std::fs::write(std::env::var("UDPGW_PORTFILE").unwrap(), b.port.to_string()).unwrap();
            tokio::time::sleep(Duration::from_secs(secs)).await;
        });
    }
}
