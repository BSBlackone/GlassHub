//! Internetes kapcsolatfelvétel a GlassShare jelzőszerverén át (ugyanaz a szerver, saját 9 jegyű azonosító).
//! Csak "signal" üzeneteket használunk (data.gk mezővel), így a GlassShare kliensek nem zavarodnak össze.
//! Ha a közvetlen (P2P) kapcsolat nem jön létre, a titkosított forgalom a szerveren át is mehet ("r" üzenetek).

use crate::link::{Link, LinkKind};
use base64::Engine as _;
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;

#[derive(Debug, Clone)]
pub enum SigEvent {
    Connecting,
    Offline,
    Registered { id: String, ice: Value },
    /// egy másik GlassKey üzenete (data.gk szerint)
    Msg { from: String, name: String, data: Value },
    /// a cél nem elérhető
    Unreachable { to: String },
}

type Sinks = Arc<Mutex<HashMap<String, mpsc::Sender<Vec<u8>>>>>;

#[derive(Clone)]
pub struct SignalHandle {
    out: mpsc::UnboundedSender<String>,
    sinks: Sinks,
    stop: Arc<tokio::sync::Notify>,
}

impl SignalHandle {
    pub fn send(&self, to: &str, data: Value) {
        let _ = self.out.send(json!({ "type": "signal", "to": to, "data": data }).to_string());
    }
    pub fn stop(&self) {
        self.stop.notify_waiters();
        self.stop.notify_one();
    }
    /// titkosított forgalom továbbítása a szerveren át ehhez a géphez
    pub fn relay_link(&self, peer: &str) -> Link {
        let (in_tx, in_rx) = mpsc::channel(256);
        let (out_tx, mut out_rx) = mpsc::channel::<Vec<u8>>(8);
        self.sinks.lock().unwrap().insert(peer.to_string(), in_tx);
        let me = self.clone();
        let p = peer.to_string();
        tokio::spawn(async move {
            while let Some(m) = out_rx.recv().await {
                let d = base64::engine::general_purpose::STANDARD.encode(&m);
                me.send(&p, json!({ "gk": "r", "d": d }));
            }
        });
        struct Guard(Sinks, String);
        impl Drop for Guard {
            fn drop(&mut self) {
                self.0.lock().unwrap().remove(&self.1);
            }
        }
        Link { tx: out_tx, rx: in_rx, kind: LinkKind::Relay, guard: Some(Box::new(Guard(self.sinks.clone(), peer.to_string()))) }
    }
}

pub fn spawn(url: String, want_id: Option<String>, name: String, ev: mpsc::UnboundedSender<SigEvent>) -> SignalHandle {
    let (out_tx, out_rx) = mpsc::unbounded_channel::<String>();
    let sinks: Sinks = Arc::new(Mutex::new(HashMap::new()));
    let stop = Arc::new(tokio::sync::Notify::new());
    let h = SignalHandle { out: out_tx, sinks: sinks.clone(), stop: stop.clone() };
    tokio::spawn(run(url, want_id, name, ev, out_rx, sinks, stop));
    h
}

fn ws_url(u: &str) -> String {
    let u = u.trim().trim_end_matches('/');
    if let Some(r) = u.strip_prefix("https://") {
        format!("wss://{r}")
    } else if let Some(r) = u.strip_prefix("http://") {
        format!("ws://{r}")
    } else if u.starts_with("ws://") || u.starts_with("wss://") {
        u.to_string()
    } else {
        format!("wss://{u}")
    }
}

async fn run(
    url: String,
    mut want_id: Option<String>,
    name: String,
    ev: mpsc::UnboundedSender<SigEvent>,
    mut out_rx: mpsc::UnboundedReceiver<String>,
    sinks: Sinks,
    stop: Arc<tokio::sync::Notify>,
) {
    let url = ws_url(&url);
    let mut retry = 0u32;
    loop {
        let _ = ev.send(SigEvent::Connecting);
        let conn = tokio::select! {
            r = tokio::time::timeout(Duration::from_secs(20), tokio_tungstenite::connect_async(url.as_str())) => r,
            _ = stop.notified() => return,
        };
        match conn {
            Ok(Ok((ws, _))) => {
                retry = 0;
                let (mut sink, mut source) = ws.split();
                let reg = json!({ "type": "register", "id": want_id, "name": format!("GlassKey · {name}") }).to_string();
                if sink.send(Message::Text(reg)).await.is_err() {
                    continue;
                }
                let mut ping = tokio::time::interval(Duration::from_secs(20));
                loop {
                    tokio::select! {
                        _ = stop.notified() => { let _ = sink.close().await; return; }
                        m = out_rx.recv() => {
                            let Some(m) = m else { return };
                            if sink.send(Message::Text(m)).await.is_err() { break; }
                        }
                        _ = ping.tick() => {
                            if sink.send(Message::Text(json!({"type":"ping"}).to_string())).await.is_err() { break; }
                        }
                        m = tokio::time::timeout(Duration::from_secs(75), source.next()) => {
                            let m = match m { Ok(Some(Ok(m))) => m, _ => break };
                            let Message::Text(t) = m else { continue };
                            let Ok(v) = serde_json::from_str::<Value>(&t) else { continue };
                            match v["type"].as_str().unwrap_or("") {
                                "registered" => {
                                    let id = v["id"].as_str().unwrap_or("").to_string();
                                    want_id = Some(id.clone());
                                    let _ = ev.send(SigEvent::Registered { id, ice: v["iceServers"].clone() });
                                }
                                "signal" => {
                                    let from = v["from"].as_str().unwrap_or("").to_string();
                                    let data = &v["data"];
                                    match data["gk"].as_str() {
                                        Some("r") => {
                                            let tx = sinks.lock().unwrap().get(&from).cloned();
                                            if let (Some(tx), Some(d)) = (tx, data["d"].as_str()) {
                                                if let Ok(b) = base64::engine::general_purpose::STANDARD.decode(d) {
                                                    let _ = tx.send(b).await;
                                                }
                                            }
                                        }
                                        Some(_) => {
                                            let name = v["name"].as_str().unwrap_or("").trim_start_matches("GlassKey · ").to_string();
                                            let _ = ev.send(SigEvent::Msg { from, name, data: data.clone() });
                                        }
                                        None => {}
                                    }
                                }
                                "error" => {
                                    let _ = ev.send(SigEvent::Unreachable { to: v["to"].as_str().unwrap_or("").to_string() });
                                }
                                _ => {}
                            }
                        }
                    }
                }
            }
            Ok(Err(e)) => log::warn!("jelzőszerver: {e}"),
            Err(_) => log::warn!("jelzőszerver: időtúllépés"),
        }
        let _ = ev.send(SigEvent::Offline);
        let delay = Duration::from_millis((1000u64 << retry.min(4)).min(15000));
        retry += 1;
        tokio::select! {
            _ = tokio::time::sleep(delay) => {}
            _ = stop.notified() => return,
        }
    }
}
