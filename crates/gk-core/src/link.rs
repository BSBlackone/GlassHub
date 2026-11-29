//! Üzenet-alapú átvitel a gépek között. Háromféle: közvetlen TCP (helyi hálózat),
//! WebRTC adatcsatorna (internet, P2P) és továbbítás a jelzőszerveren át (internet, tartalék).
//! Mindhárom ugyanazt adja: bájtcsomagok be/ki – a titkosítás e fölött történik (session.rs).

use std::net::SocketAddr;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::mpsc;

#[derive(Clone, Debug, PartialEq)]
pub enum LinkKind {
    Lan(SocketAddr),
    P2p,
    Relay,
}
impl LinkKind {
    pub fn label(&self) -> String {
        match self {
            LinkKind::Lan(a) => format!("LAN · {}", a.ip()),
            LinkKind::P2p => "Internet · közvetlen".into(),
            LinkKind::Relay => "Internet · szerveren át".into(),
        }
    }
}

pub struct Link {
    pub tx: mpsc::Sender<Vec<u8>>,
    pub rx: mpsc::Receiver<Vec<u8>>,
    pub kind: LinkKind,
    /// a kapcsolat élettartamához kötött erőforrás (pl. WebRTC peer); eldobáskor zár
    pub guard: Option<Box<dyn Send + Sync>>,
}

pub const MAX_FRAME: usize = 1 << 20;

pub fn tcp_link(stream: TcpStream, peer: SocketAddr) -> Link {
    let _ = stream.set_nodelay(true);
    let (mut rd, mut wr) = stream.into_split();
    let (in_tx, in_rx) = mpsc::channel::<Vec<u8>>(64);
    let (out_tx, mut out_rx) = mpsc::channel::<Vec<u8>>(8);
    tokio::spawn(async move {
        let mut len = [0u8; 4];
        loop {
            if rd.read_exact(&mut len).await.is_err() {
                break;
            }
            let n = u32::from_be_bytes(len) as usize;
            if n > MAX_FRAME {
                break;
            }
            let mut buf = vec![0u8; n];
            if rd.read_exact(&mut buf).await.is_err() {
                break;
            }
            if in_tx.send(buf).await.is_err() {
                break;
            }
        }
    });
    tokio::spawn(async move {
        while let Some(m) = out_rx.recv().await {
            let mut buf = Vec::with_capacity(m.len() + 4);
            buf.extend_from_slice(&(m.len() as u32).to_be_bytes());
            buf.extend_from_slice(&m);
            if wr.write_all(&buf).await.is_err() {
                break;
            }
        }
        let _ = wr.shutdown().await;
    });
    Link { tx: out_tx, rx: in_rx, kind: LinkKind::Lan(peer), guard: None }
}

/// Két összekötött memóriabeli kapcsolat (tesztekhez)
pub fn mem_pair() -> (Link, Link) {
    let (a_tx, b_rx) = mpsc::channel(64);
    let (b_tx, a_rx) = mpsc::channel(64);
    let a = Link { tx: a_tx, rx: a_rx, kind: LinkKind::Relay, guard: None };
    let b = Link { tx: b_tx, rx: b_rx, kind: LinkKind::Relay, guard: None };
    (a, b)
}
