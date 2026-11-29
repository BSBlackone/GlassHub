//! Teszt: a PC app szerepe a jelzőszerveren (fix azonosító), a telefon (böngésző) képét fogadja,
//! és N másodperc után statisztikát ír + elmenti az előnézetet PPM-be.
//! Használat: cargo run --release --example recv -- ws://localhost:8099 123456789 kulcs 15 out.ppm
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::sync::Arc;
use tokio_tungstenite::tungstenite::Message;

struct E(tokio::sync::mpsc::UnboundedSender<(String, Value)>);
impl gc_engine::Emit for E {
    fn emit(&self, ev: &str, p: Value) {
        let _ = self.0.send((ev.to_string(), p));
    }
}

#[tokio::main]
async fn main() {
    env_logger::init();
    let a: Vec<String> = std::env::args().collect();
    let (url, id, key, secs, out) = (a[1].clone(), a[2].clone(), a[3].clone(), a[4].parse::<u64>().unwrap(), a[5].clone());
    let (etx, mut erx) = tokio::sync::mpsc::unbounded_channel();
    let eng = gc_engine::Engine::new(tokio::runtime::Handle::current(), Arc::new(E(etx)));
    if let Ok(o) = std::env::var("OPTS") {
        eng.set_opts(serde_json::from_str(&o).unwrap());
    }
    let (ws, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    let (mut tx, mut rx) = ws.split();
    tx.send(Message::Text(json!({"type":"register","id":id,"name":"Teszt PC"}).to_string().into())).await.unwrap();
    let mut ice = vec![];
    let mut phone = String::new();
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(secs);
    let mut tick = tokio::time::interval(std::time::Duration::from_secs(2));
    loop {
        tokio::select! {
            _ = tokio::time::sleep_until(deadline) => break,
            _ = tick.tick() => { println!("STATS {}", eng.stats().await); }
            Some((ev, p)) = erx.recv() => {
                match ev.as_str() {
                    "cam-ice" => { let _ = tx.send(Message::Text(json!({"type":"signal","to":phone,"data":{"candidate":p["candidate"]}}).to_string().into())).await; }
                    "cam-dc" => println!("DC {}", p["data"]),
                    _ => println!("EV {ev} {p}"),
                }
            }
            m = rx.next() => {
                let Some(Ok(Message::Text(t))) = m else { continue };
                let v: Value = serde_json::from_str(&t).unwrap();
                match v["type"].as_str().unwrap_or("") {
                    "registered" => { ice = serde_json::from_value(v["iceServers"].clone()).unwrap_or_default(); println!("registered {}", v["id"]); }
                    "incoming" => { phone = v["from"].as_str().unwrap().to_string(); println!("incoming {}", v["name"]); let _ = tx.send(Message::Text(json!({"type":"accept","to":phone}).to_string().into())).await; }
                    "signal" => {
                        let d = &v["data"];
                        if let Some(sdp) = d["sdp"].as_str() {
                            println!("offer key ok: {}", d["key"].as_str() == Some(key.as_str()));
                            let ans = eng.offer(sdp.to_string(), ice.clone()).await.unwrap();
                            let _ = tx.send(Message::Text(json!({"type":"signal","to":phone,"data":{"sdp":ans}}).to_string().into())).await;
                        }
                        if d["candidate"].is_object() {
                            if let Ok(c) = serde_json::from_value(d["candidate"].clone()) { let _ = eng.candidate(c).await; }
                        }
                    }
                    _ => println!("WS {t}"),
                }
            }
        }
    }
    println!("FINAL {}", eng.stats().await);
    let p = eng.preview(0);
    if p.len() > 12 {
        let w = u16::from_le_bytes([p[8], p[9]]) as usize;
        let h = u16::from_le_bytes([p[10], p[11]]) as usize;
        let mut rgba = Vec::new();
        gc_engine::compose::preview_rgba(&p[12..], w, h, w, h, &mut rgba);
        let mut f = format!("P6 {w} {h} 255\n").into_bytes();
        for px in rgba.chunks(4) { f.extend_from_slice(&px[..3]); }
        std::fs::write(&out, f).unwrap();
        println!("saved {out} {w}x{h}");
    }
    eng.close().await;
}
