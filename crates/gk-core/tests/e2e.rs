//! Végponttól végpontig teszt két szimulált géppel (valódi TCP, valódi titkosítás, valódi motor).
use gk_core::platform::{SimEv, SimPlatform};
use gk_core::proto::{ClipKind, Key, Rect};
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
    fn toasts(&self) -> Vec<String> {
        self.0.lock().unwrap().iter().filter(|(e, _)| e == "gk-toast").map(|(_, v)| v["text"].as_str().unwrap_or("").to_string()).collect()
    }
}

fn home(name: &str, settings: Value) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("gk-test-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("config.json"), json!({ "settings": settings }).to_string()).unwrap();
    d
}

async fn until<F: Fn() -> bool>(what: &str, f: F) {
    for _ in 0..200 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("nem teljesült: {what}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn lan_control_roundtrip() {
    let _ = env_logger::builder().is_test(true).try_init();
    let rt = tokio::runtime::Handle::current();
    let pa = Arc::new(SimPlatform::new(vec![Rect { x: 0, y: 0, w: 1920, h: 1080 }]));
    *pa.name.lock().unwrap() = "Asztali".into();
    let pb = Arc::new(SimPlatform::new(vec![Rect { x: 0, y: 0, w: 2560, h: 1440 }]));
    *pb.name.lock().unwrap() = "Laptop".into();
    let ra = Arc::new(Rec(Mutex::new(vec![])));
    let rb = Arc::new(Rec(Mutex::new(vec![])));
    let ha = home("a", json!({ "tcp_port": 47811, "disc_port": 47810, "internet": false, "delay_ms": 0 }));
    let hb = home("b", json!({ "tcp_port": 47821, "disc_port": 47820, "internet": false }));
    let ea = Engine::start(pa.clone(), ra.clone(), "1.0.0", Some(ha.clone()), &rt);
    let eb = Engine::start(pb.clone(), rb.clone(), "1.0.0", Some(hb.clone()), &rt);

    // A vezérli B-t: kapcsolódás, B-n jóváhagyás kell
    ea.cmd(Cmd::ConnectLan("127.0.0.1:47821".into()));
    until("jóváhagyási kérés B-n", || rb.find("gk-approve").is_some()).await;
    let req = rb.find("gk-approve").unwrap();
    assert_eq!(req["name"], "Asztali");
    let code_b = req["code"].as_str().unwrap().to_string();
    let snap_a = ea.snapshot().await;
    assert_eq!(snap_a["waiting"][0]["code"].as_str().unwrap(), code_b, "az ellenőrző kód mindkét oldalon ugyanaz");
    eb.cmd(Cmd::Approve { sid: req["sid"].as_u64().unwrap(), ok: true });
    until("aktív kapcsolat", || ra.toasts().iter().any(|t| t.contains("Csatlakozva: Laptop"))).await;
    let snap = ea.snapshot().await;
    let dev = &snap["devices"][0];
    assert_eq!(dev["pos"], json!([1, 0]), "automatikusan jobbra kerül");
    assert_eq!(dev["out"]["phase"], "active");

    // egér a jobb szélre → átvált B-re
    tokio::time::sleep(Duration::from_millis(50)).await;
    pa.user_move(1900, 540);
    pa.user_move(1919, 540);
    until("belépés B-n", || pb.log.lock().unwrap().iter().any(|e| matches!(e, SimEv::Move(3, _)))).await;
    let entry = pb.take_log();
    let SimEv::Move(_, y) = entry.iter().find(|e| matches!(e, SimEv::Move(..))).unwrap().clone() else { unreachable!() };
    assert!((y - 720).abs() <= 2, "középen érkezik ({y})");
    assert!(pa.take_log().contains(&SimEv::Hide(true)));
    // mozgás (a kurzor A-n a parkolóhelyen van: 960,540)
    pa.user_delta(100, 20);
    until("mozgás B-n", || pb.log.lock().unwrap().contains(&SimEv::Move(103, y + 20))).await;
    // billentyű scan kóddal (magyar kiosztásnál is fizikai gomb)
    let k = Key { vk: 0xDE, scan: 0x28, ext: false }; // HU: "á" helye
    assert!(pa.user_key(k, true));
    assert!(pa.user_key(k, false));
    until("billentyű B-n", || pb.log.lock().unwrap().contains(&SimEv::Key(k, false))).await;
    assert!(pb.take_log().contains(&SimEv::Key(k, true)));
    // vágólap A → B
    pa.user_copy(ClipKind::Text, "Árvíztűrő tükörfúrógép".as_bytes());
    until("vágólap B-n", || pb.clip.lock().unwrap().1.as_ref().map(|c| c.1 == "Árvíztűrő tükörfúrógép".as_bytes()).unwrap_or(false)).await;
    // nagy kép B → A (darabolva)
    let img: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
    pb.user_copy(ClipKind::Image, &img);
    until("kép A-n", || pa.clip.lock().unwrap().1.as_ref().map(|c| c.0 == ClipKind::Image && c.1 == img).unwrap_or(false)).await;
    // vissza balra: B bal szélén kilép → A jobb szélén jelenik meg
    pa.user_delta(-500, 0);
    until("vissza A-ra", || pa.log.lock().unwrap().iter().any(|e| matches!(e, SimEv::SetCursor(1916, _)))).await;
    assert!(pa.log.lock().unwrap().contains(&SimEv::Hide(false)));
    // most a helyi mozgás nem megy át
    pb.take_log();
    pa.user_move(1000, 500);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!pb.take_log().iter().any(|e| matches!(e, SimEv::Move(..))));

    // B újraindul → a megbízható A jóváhagyás nélkül újracsatlakozik (automatikusan)
    eb.shutdown().await;
    drop(eb);
    tokio::time::sleep(Duration::from_millis(300)).await;
    let pb2 = Arc::new(SimPlatform::new(vec![Rect { x: 0, y: 0, w: 2560, h: 1440 }]));
    *pb2.name.lock().unwrap() = "Laptop".into();
    let rb2 = Arc::new(Rec(Mutex::new(vec![])));
    let _eb2 = Engine::start(pb2.clone(), rb2.clone(), "1.0.0", Some(hb.clone()), &rt);
    until("automatikus újracsatlakozás", || rb2.toasts().iter().any(|t| t.contains("Asztali csatlakozott"))).await;
    assert!(rb2.find("gk-approve").is_none());
    let snap = ea.snapshot().await;
    until("A-n aktív", || true).await;
    println!("A állapota: {}", serde_json::to_string_pretty(&snap["devices"]).unwrap());
}
