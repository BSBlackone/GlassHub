//! Teszt-híd: valódi motor szimulált géppel, a felület (src/) böngészőből WebSocketen át éri el.
//! cargo run --example bridge -- <név> <home> <ws-port> <tcp-port> <disc-port> [screens: x,y,w,h;...]
use futures_util::{SinkExt, StreamExt};
use gk_core::config::Settings;
use gk_core::platform::SimPlatform;
use gk_core::proto::Rect;
use gk_core::{Cmd, Emit, Engine};
use serde_json::{json, Value};
use std::sync::Arc;
use tokio::sync::broadcast;
use tokio_tungstenite::tungstenite::Message;

struct Bc(broadcast::Sender<String>);
impl Emit for Bc {
    fn emit(&self, e: &str, p: Value) {
        let _ = self.0.send(json!({ "ev": e, "payload": p }).to_string());
    }
}

#[tokio::main]
async fn main() {
    env_logger::init();
    let a: Vec<String> = std::env::args().collect();
    let name = a[1].clone();
    let home = std::path::PathBuf::from(&a[2]);
    let ws_port: u16 = a[3].parse().unwrap();
    let tcp: u16 = a[4].parse().unwrap();
    let disc: u16 = a[5].parse().unwrap();
    let screens: Vec<Rect> = a
        .get(6)
        .map(|s| {
            s.split(';')
                .map(|r| {
                    let v: Vec<i32> = r.split(',').map(|x| x.parse().unwrap()).collect();
                    Rect { x: v[0], y: v[1], w: v[2], h: v[3] }
                })
                .collect()
        })
        .unwrap_or(vec![Rect { x: 0, y: 0, w: 1920, h: 1080 }]);
    std::fs::create_dir_all(&home).unwrap();
    if !home.join("config.json").exists() {
        let st = Settings { name: name.clone(), tcp_port: tcp, disc_port: disc, internet: std::env::var("GK_SIGNAL").is_ok(), signal_url: std::env::var("GK_SIGNAL").unwrap_or_default(), ..Default::default() };
        std::fs::write(home.join("config.json"), json!({ "settings": st }).to_string()).unwrap();
    }
    let p = Arc::new(SimPlatform::new(screens));
    *p.name.lock().unwrap() = name;
    let (tx, _) = broadcast::channel::<String>(256);
    let eng = Arc::new(Engine::start(p.clone(), Arc::new(Bc(tx.clone())), "1.0.0", Some(home), &tokio::runtime::Handle::current()));
    let l = tokio::net::TcpListener::bind(("127.0.0.1", ws_port)).await.unwrap();
    println!("híd: ws://127.0.0.1:{ws_port}");
    loop {
        let (s, _) = l.accept().await.unwrap();
        let eng = eng.clone();
        let p = p.clone();
        let mut rx = tx.subscribe();
        tokio::spawn(async move {
            let Ok(ws) = tokio_tungstenite::accept_async(s).await else { return };
            let (mut sink, mut src) = ws.split();
            loop {
                tokio::select! {
                    m = rx.recv() => { if let Ok(m) = m { if sink.send(Message::Text(m)).await.is_err() { break; } } }
                    m = src.next() => {
                        let Some(Ok(Message::Text(t))) = m else { break };
                        let v: Value = serde_json::from_str(&t).unwrap_or_default();
                        let id = v["id"].clone();
                        let args = &v["args"];
                        let mut res = Value::Null;
                        match v["cmd"].as_str().unwrap_or("") {
                            "state" => res = eng.snapshot().await,
                            "connect_lan" => eng.cmd(Cmd::ConnectLan(args["addr"].as_str().unwrap_or("").into())),
                            "connect_id" => eng.cmd(Cmd::ConnectId(args["id"].as_str().unwrap_or("").into())),
                            "approve" => eng.cmd(Cmd::Approve { sid: args["sid"].as_u64().unwrap_or(0), ok: args["ok"].as_bool().unwrap_or(false) }),
                            "forget" => eng.cmd(Cmd::Forget(args["id"].as_str().unwrap_or("").into())),
                            "set_layout" => {
                                let sp = serde_json::from_value(args["selfPos"].clone()).unwrap_or((0, 0));
                                let d = serde_json::from_value(args["devices"].clone()).unwrap_or_default();
                                eng.cmd(Cmd::SetLayout { self_pos: sp, devices: d });
                            }
                            "set_settings" => { if let Ok(s) = serde_json::from_value(args["settings"].clone()) { eng.cmd(Cmd::SetSettings(s)); } }
                            "sim_move" => p.user_move(args["x"].as_i64().unwrap_or(0) as i32, args["y"].as_i64().unwrap_or(0) as i32),
                            "sim_delta" => p.user_delta(args["dx"].as_i64().unwrap_or(0) as i32, args["dy"].as_i64().unwrap_or(0) as i32),
                            "sim_log" => res = json!(p.take_log().iter().map(|e| format!("{e:?}")).collect::<Vec<_>>()),
                            _ => {}
                        }
                        let _ = sink.send(Message::Text(json!({ "id": id, "result": res }).to_string())).await;
                    }
                }
            }
        });
    }
}
