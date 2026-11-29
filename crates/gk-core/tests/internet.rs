//! Internetes kapcsolat a jelzőszerveren át (GK_SIGNAL=ws://... kell; GK_FORCE_RELAY=1 → szerveres továbbítás)
use gk_core::platform::{SimEv, SimPlatform};
use gk_core::proto::{Key, Rect};
use gk_core::{Cmd, Emit, Engine};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::Duration;

struct Rec(Mutex<Vec<(String, Value)>>);
impl Emit for Rec {
    fn emit(&self, e: &str, p: Value) {
        self.0.lock().unwrap().push((e.to_string(), p));
    }
}
impl Rec {
    fn find(&self, ev: &str) -> Option<Value> {
        self.0.lock().unwrap().iter().rev().find(|(e, _)| e == ev).map(|(_, v)| v.clone())
    }
}
fn home(name: &str, settings: Value) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("gk-itest-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("config.json"), json!({ "settings": settings }).to_string()).unwrap();
    d
}
async fn until<F: Fn() -> bool>(what: &str, secs: u64, f: F) {
    for _ in 0..secs * 40 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("nem teljesült: {what}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn internet_control() {
    let Ok(url) = std::env::var("GK_SIGNAL") else { return };
    let _ = env_logger::builder().is_test(true).try_init();
    let rt = tokio::runtime::Handle::current();
    let pa = Arc::new(SimPlatform::new(vec![Rect { x: 0, y: 0, w: 1920, h: 1080 }]));
    let pb = Arc::new(SimPlatform::new(vec![Rect { x: 0, y: 0, w: 1920, h: 1080 }]));
    let ra = Arc::new(Rec(Mutex::new(vec![])));
    let rb = Arc::new(Rec(Mutex::new(vec![])));
    // eltérő portok, a felfedezés kikapcsolva (más port): csak az internetes út marad
    let ea = Engine::start(pa.clone(), ra.clone(), "1.0.0", Some(home("a", json!({ "tcp_port": 47831, "disc_port": 47830, "signal_url": url, "name": "Otthoni" }))), &rt);
    let eb = Engine::start(pb.clone(), rb.clone(), "1.0.0", Some(home("b", json!({ "tcp_port": 47841, "disc_port": 47840, "signal_url": url, "name": "Irodai" }))), &rt);
    let mut bid = String::new();
    for _ in 0..200 {
        let s = eb.snapshot().await;
        if s["me"]["signal"] == "online" {
            bid = s["me"]["signalId"].as_str().unwrap().to_string();
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    for _ in 0..200 {
        if ea.snapshot().await["me"]["signal"] == "online" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(bid.len(), 9);
    let t0 = std::time::Instant::now();
    ea.cmd(Cmd::ConnectId(bid));
    until("jóváhagyás", 30, || rb.find("gk-approve").is_some()).await;
    println!("kapcsolat felépült {:?} alatt", t0.elapsed());
    let req = rb.find("gk-approve").unwrap();
    eb.cmd(Cmd::Approve { sid: req["sid"].as_u64().unwrap(), ok: true });
    for _ in 0..100 {
        let s = ea.snapshot().await;
        if s["devices"][0]["out"]["phase"] == "active" {
            println!("kapcsolat: {}", s["devices"][0]["out"]["link"]);
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    tokio::time::sleep(Duration::from_millis(50)).await;
    pa.user_move(1900, 540);
    pa.user_move(1919, 540);
    until("belépés", 5, || pb.log.lock().unwrap().iter().any(|e| matches!(e, SimEv::Move(3, _)))).await;
    let k = Key { vk: 0x41, scan: 0x1E, ext: false };
    pa.user_key(k, true);
    until("billentyű", 5, || pb.log.lock().unwrap().contains(&SimEv::Key(k, true))).await;
    tokio::time::sleep(Duration::from_millis(2500)).await;
    let s = ea.snapshot().await;
    println!("RTT: {} ms, kapcsolat: {}", s["devices"][0]["out"]["rtt"], s["devices"][0]["out"]["link"]);
    assert_eq!(s["devices"][0]["signalId"].as_str().unwrap().len(), 9);
}
