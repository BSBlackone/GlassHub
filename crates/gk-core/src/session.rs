//! Titkosított munkamenet egy kapcsolaton: Noise XX kézfogás (X25519 + ChaCha20-Poly1305 + BLAKE2s),
//! majd kötegelt üzenetek. A billentyűleütések (jelszavak is!) soha nem mennek titkosítatlanul.

use crate::link::Link;
use crate::proto::{decode_batch, encode_batch, Msg};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::mpsc;

pub const NOISE: &str = "Noise_XX_25519_ChaChaPoly_BLAKE2s";
const PROLOGUE: &[u8] = b"GlassKey/1";
const MAX_PLAIN: usize = 60_000;

pub fn generate_keypair() -> (Vec<u8>, Vec<u8>) {
    let kp = snow::Builder::new(NOISE.parse().unwrap()).generate_keypair().expect("kulcspár");
    (kp.private, kp.public)
}

#[derive(Debug)]
pub enum SessEvent {
    /// sikeres kézfogás: a másik gép nyilvános kulcsa és a mindkét oldalon látható ellenőrző kód
    Handshake { pubkey: Vec<u8>, code: String },
    Msg(Msg),
    Rtt(u32),
    Closed(String),
}

/// A munkamenet felé küldés: `out` = sürgős (bemenet), `bulk` = nagy adat (vágólap darabok)
#[derive(Clone)]
pub struct SessIo {
    pub out: mpsc::UnboundedSender<Msg>,
    pub bulk: mpsc::Sender<Msg>,
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

pub fn spawn(link: Link, initiator: bool, local_priv: Vec<u8>, sid: u64, ev: mpsc::UnboundedSender<(u64, SessEvent)>) -> SessIo {
    let (out_tx, out_rx) = mpsc::unbounded_channel();
    let (bulk_tx, bulk_rx) = mpsc::channel(4);
    tokio::spawn(async move {
        let reason = run(link, initiator, local_priv, sid, &ev, out_rx, bulk_rx).await;
        let _ = ev.send((sid, SessEvent::Closed(reason)));
    });
    SessIo { out: out_tx, bulk: bulk_tx }
}

async fn handshake(link: &mut Link, initiator: bool, local_priv: &[u8]) -> Result<(snow::TransportState, Vec<u8>, String), String> {
    let b = snow::Builder::new(NOISE.parse().unwrap()).local_private_key(local_priv).prologue(PROLOGUE);
    let mut hs = if initiator { b.build_initiator() } else { b.build_responder() }.map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; 65535];
    let mut pl = vec![0u8; 65535];
    let mut step = 0;
    while !hs.is_handshake_finished() {
        let my_turn = (step % 2 == 0) == initiator;
        if my_turn {
            let n = hs.write_message(&[], &mut buf).map_err(|e| e.to_string())?;
            link.tx.send(buf[..n].to_vec()).await.map_err(|_| "a kapcsolat megszakadt".to_string())?;
        } else {
            let m = link.rx.recv().await.ok_or("a kapcsolat megszakadt")?;
            hs.read_message(&m, &mut pl).map_err(|e| format!("hibás kézfogás: {e}"))?;
        }
        step += 1;
    }
    let remote = hs.get_remote_static().ok_or("nincs távoli kulcs")?.to_vec();
    let h = hs.get_handshake_hash();
    let n = u32::from_le_bytes([h[0], h[1], h[2], h[3]]) % 1_000_000;
    let code = format!("{:03} {:03}", n / 1000, n % 1000);
    let t = hs.into_transport_mode().map_err(|e| e.to_string())?;
    Ok((t, remote, code))
}

async fn run(
    mut link: Link,
    initiator: bool,
    local_priv: Vec<u8>,
    sid: u64,
    ev: &mpsc::UnboundedSender<(u64, SessEvent)>,
    mut out_rx: mpsc::UnboundedReceiver<Msg>,
    mut bulk_rx: mpsc::Receiver<Msg>,
) -> String {
    let (mut t, remote, code) = match tokio::time::timeout(Duration::from_secs(12), handshake(&mut link, initiator, &local_priv)).await {
        Ok(Ok(v)) => v,
        Ok(Err(e)) => return e,
        Err(_) => return "időtúllépés a kézfogásnál".into(),
    };
    let _ = ev.send((sid, SessEvent::Handshake { pubkey: remote, code }));
    let mut cbuf = vec![0u8; 65535];
    let mut pbuf = vec![0u8; 65535];
    let mut ping = tokio::time::interval(Duration::from_secs(2));
    let mut last_rx = Instant::now();
    let mut bulk_open = true;

    macro_rules! send_batch {
        ($msgs:expr) => {{
            let plain = encode_batch($msgs);
            match t.write_message(&plain, &mut cbuf) {
                Ok(n) => {
                    if link.tx.send(cbuf[..n].to_vec()).await.is_err() {
                        return "a kapcsolat megszakadt".into();
                    }
                }
                Err(e) => return format!("titkosítási hiba: {e}"),
            }
        }};
    }

    loop {
        tokio::select! {
            biased;
            m = link.rx.recv() => {
                let Some(m) = m else { return "a másik gép bontotta a kapcsolatot".into() };
                last_rx = Instant::now();
                let n = match t.read_message(&m, &mut pbuf) { Ok(n) => n, Err(_) => return "hibás titkosított csomag".into() };
                let Some(msgs) = decode_batch(&pbuf[..n]) else { continue };
                for msg in msgs {
                    match msg {
                        Msg::Ping { t: ts } => send_batch!(&[Msg::Pong { t: ts }]),
                        Msg::Pong { t: ts } => { let _ = ev.send((sid, SessEvent::Rtt(now_ms().saturating_sub(ts) as u32))); }
                        Msg::Bye => return "a másik gép bontotta a kapcsolatot".into(),
                        other => { let _ = ev.send((sid, SessEvent::Msg(other))); }
                    }
                }
            }
            m = out_rx.recv() => {
                let Some(first) = m else {
                    send_batch!(&[Msg::Bye]);
                    return "bontva".into();
                };
                let mut batch = vec![first];
                let mut size = 64;
                while size < MAX_PLAIN / 2 {
                    match out_rx.try_recv() {
                        Ok(m) => {
                            // egymást követő egérmozgások összevonása
                            if let (Msg::Move { dx, dy }, Some(Msg::Move { dx: px, dy: py })) = (&m, batch.last_mut()) {
                                *px += *dx; *py += *dy;
                                continue;
                            }
                            size += 32;
                            batch.push(m);
                        }
                        Err(_) => break,
                    }
                }
                send_batch!(&batch);
            }
            m = bulk_rx.recv(), if bulk_open => {
                match m { Some(m) => send_batch!(&[m]), None => bulk_open = false }
            }
            _ = ping.tick() => {
                if last_rx.elapsed() > Duration::from_secs(12) {
                    return "időtúllépés (nincs válasz)".into();
                }
                send_batch!(&[Msg::Ping { t: now_ms() }]);
            }
        }
    }
}
