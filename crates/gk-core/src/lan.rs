//! Helyi hálózat: gépek felfedezése UDP szórással, és a bejövő TCP kapcsolatok fogadása.

use serde::{Deserialize, Serialize};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::{TcpListener, UdpSocket};
use tokio::sync::mpsc::UnboundedSender;

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Beacon {
    pub gk: u32,
    pub id: String,
    pub name: String,
    pub port: u16,
    pub ver: String,
    #[serde(default)]
    pub reply: bool,
}

pub fn local_ipv4() -> Vec<(Ipv4Addr, Option<Ipv4Addr>)> {
    let mut v = vec![];
    if let Ok(ifs) = if_addrs::get_if_addrs() {
        for i in ifs {
            if i.is_loopback() {
                continue;
            }
            if let if_addrs::IfAddr::V4(a) = i.addr {
                if a.ip.is_link_local() {
                    continue;
                }
                v.push((a.ip, a.broadcast));
            }
        }
    }
    v
}

/// Felfedezés: 2 mp-enként jeladás minden hálózati csatolón, és a mások jeladásainak figyelése.
pub async fn discovery(me: impl Fn() -> Beacon + Send + Sync + 'static, port: u16, found: UnboundedSender<(Beacon, SocketAddr)>) {
    let sock = match UdpSocket::bind(("0.0.0.0", port)).await {
        Ok(s) => s,
        Err(e) => {
            log::warn!("felfedezés: a {port} UDP port foglalt ({e}) – csak küldünk");
            match UdpSocket::bind(("0.0.0.0", 0)).await {
                Ok(s) => s,
                Err(_) => return,
            }
        }
    };
    let _ = sock.set_broadcast(true);
    let sock = Arc::new(sock);
    let me = Arc::new(me);
    {
        let sock = sock.clone();
        let me = me.clone();
        tokio::spawn(async move {
            let mut t = tokio::time::interval(Duration::from_secs(2));
            loop {
                t.tick().await;
                if Arc::strong_count(&sock) < 2 {
                    return;
                }
                let b = serde_json::to_vec(&me()).unwrap();
                let mut targets: Vec<SocketAddr> = vec![SocketAddr::new(IpAddr::V4(Ipv4Addr::BROADCAST), port)];
                for (_, bc) in local_ipv4() {
                    if let Some(bc) = bc {
                        targets.push(SocketAddr::new(IpAddr::V4(bc), port));
                    }
                }
                for t in targets {
                    let _ = sock.send_to(&b, t).await;
                }
            }
        });
    }
    let mut buf = [0u8; 2048];
    loop {
        let r = tokio::select! {
            r = sock.recv_from(&mut buf) => r,
            _ = found.closed() => return,
        };
        let Ok((n, from)) = r else { continue };
        let Ok(b) = serde_json::from_slice::<Beacon>(&buf[..n]) else { continue };
        if b.gk != 1 || b.id == me().id {
            continue;
        }
        // gyors válasz, hogy a másik is azonnal lásson minket
        if !b.reply {
            let mut r = me();
            r.reply = true;
            let _ = sock.send_to(&serde_json::to_vec(&r).unwrap(), from).await;
        }
        let addr = SocketAddr::new(from.ip(), b.port);
        if found.send((b, addr)).is_err() {
            break;
        }
    }
}

pub async fn listen(port: u16) -> std::io::Result<TcpListener> {
    TcpListener::bind(("0.0.0.0", port)).await
}
