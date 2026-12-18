//! Android: a small DNS relay on 127.0.0.1.
//!
//! The core is given one DNS server when it starts, but the phone's own server
//! changes whenever it moves between Wi-Fi and mobile data. The core asks this
//! relay instead, and the relay passes each question to the current server.

use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::net::{TcpListener, TcpStream, UdpSocket};

pub type Upstream = Arc<Mutex<SocketAddr>>;

/// Starts the relay and returns its port. It runs until the app ends.
pub async fn start(upstream: Upstream) -> std::io::Result<u16> {
    let sock = Arc::new(UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await?);
    let port = sock.local_addr()?.port();
    // Answers too long for UDP are asked for again over TCP, on the same port.
    if let Ok(tcp) = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await {
        let upstream = upstream.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut client, _)) = tcp.accept().await else {
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    continue;
                };
                let to = *upstream.lock().unwrap();
                tokio::spawn(tokio::time::timeout(Duration::from_secs(10), async move {
                    if let Ok(mut server) = TcpStream::connect(to).await {
                        let _ = tokio::io::copy_bidirectional(&mut client, &mut server).await;
                    }
                }));
            }
        });
    }
    tokio::spawn(async move {
        let mut buf = vec![0u8; 4096];
        loop {
            let Ok((n, from)) = sock.recv_from(&mut buf).await else { continue };
            let (query, sock) = (buf[..n].to_vec(), sock.clone());
            let to = *upstream.lock().unwrap();
            tokio::spawn(async move {
                if let Ok(answer) = ask(to, &query).await {
                    let _ = sock.send_to(&answer, from).await;
                }
            });
        }
    });
    Ok(port)
}

async fn ask(to: SocketAddr, query: &[u8]) -> std::io::Result<Vec<u8>> {
    let any: SocketAddr = if to.is_ipv4() { (Ipv4Addr::UNSPECIFIED, 0).into() } else { (Ipv6Addr::UNSPECIFIED, 0).into() };
    let s = UdpSocket::bind(any).await?;
    s.connect(to).await?;
    s.send(query).await?;
    let mut buf = vec![0u8; 4096];
    let n = tokio::time::timeout(Duration::from_secs(5), s.recv(&mut buf)).await??;
    buf.truncate(n);
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn fake_dns(reply: &'static [u8]) -> SocketAddr {
        let s = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let addr = s.local_addr().unwrap();
        tokio::spawn(async move {
            let mut b = [0u8; 512];
            while let Ok((_, from)) = s.recv_from(&mut b).await {
                let _ = s.send_to(reply, from).await;
            }
        });
        addr
    }

    /// After a network change the same relay port answers from the new server.
    #[tokio::test]
    async fn follows_the_current_server() {
        let (a, b) = (fake_dns(b"wifi").await, fake_dns(b"mobile").await);
        let up: Upstream = Arc::new(Mutex::new(a));
        let port = start(up.clone()).await.unwrap();
        let c = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        c.connect(("127.0.0.1", port)).await.unwrap();
        let mut buf = [0u8; 64];
        c.send(b"q").await.unwrap();
        let n = c.recv(&mut buf).await.unwrap();
        assert_eq!(&buf[..n], b"wifi");
        *up.lock().unwrap() = b;
        c.send(b"q").await.unwrap();
        let n = c.recv(&mut buf).await.unwrap();
        assert_eq!(&buf[..n], b"mobile");
    }
}
