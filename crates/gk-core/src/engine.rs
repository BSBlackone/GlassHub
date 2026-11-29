//! A GlassKey motor: egyetlen "szereplő" (actor) feladat, ami az összes állapotot birtokolja.
//! Ide fut be minden: a hookok eseményei, a munkamenetek üzenetei, a felület parancsai,
//! a felfedezés és a jelzőszerver eseményei.

use crate::capture::{CapConfig, CapEvent, Capture};
use crate::config::{device_id, hex, unhex, Config, Device, Settings};
use crate::geom;
use crate::lan::{self, Beacon};
use crate::link::{tcp_link, Link, LinkKind};
use crate::platform::Platform;
use crate::proto::{fnv64, ClipKind, Edge, Key, Msg, Rect, PROTO_VERSION};
use crate::rtc;
use crate::session::{self, SessEvent, SessIo};
use crate::signal::{self, SigEvent, SignalHandle};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, oneshot};

pub trait Emit: Send + Sync + 'static {
    fn emit(&self, event: &str, payload: Value);
}

pub enum Cmd {
    Snapshot(oneshot::Sender<Value>),
    ConnectLan(String),
    ConnectId(String),
    Approve { sid: u64, ok: bool },
    Forget(String),
    /// elrendezés: saját hely + gépek helye (None = kivéve az elrendezésből)
    SetLayout { self_pos: (i32, i32), devices: Vec<(String, Option<(i32, i32)>)> },
    SetSettings(Settings),
    /// minden felengedése, vissza helyi módba (kilépés előtt)
    Shutdown(oneshot::Sender<()>),
}

enum Ev {
    Cap(CapEvent),
    Sess(u64, SessEvent),
    Cmd(Cmd),
    Found(Beacon, SocketAddr),
    Incoming(Link),
    LinkUp { link: Link, target: String, signal_peer: Option<String> },
    ConnectFailed { target: String, why: String },
    Sig(SigEvent),
    ClipLocal(ClipKind, Vec<u8>, u64),
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Phase {
    Handshake,
    Hello,
    /// mi (vezérelt) várunk a felhasználó jóváhagyására
    AwaitApproval,
    /// mi (vezérlő) várunk a másik gép jóváhagyására
    AwaitAccept,
    Active,
}

struct ClipRx {
    id: u32,
    kind: ClipKind,
    total: usize,
    hash: u64,
    buf: Vec<u8>,
}

struct Sess {
    io: SessIo,
    initiator: bool,
    kind: LinkKind,
    target: String,
    signal_peer: Option<String>,
    dev: Option<String>,
    pubkey: Option<Vec<u8>>,
    code: String,
    phase: Phase,
    name: String,
    screens: Vec<Rect>,
    rtt: Option<u32>,
    since: Instant,
    clip: Option<ClipRx>,
    // vezérelt oldalon: lenyomva tartott billentyűk/gombok (bontáskor felengedjük)
    held_keys: HashSet<Key>,
    held_btn: u8,
    last_exit: Instant,
}

struct Found {
    name: String,
    addr: SocketAddr,
    seen: Instant,
}

const MAX_CLIP: usize = 48 << 20;
const CLIP_CHUNK: usize = 32 * 1024;

struct Actor {
    p: Arc<dyn Platform>,
    emit: Arc<dyn Emit>,
    cap: Arc<Capture>,
    tx: mpsc::UnboundedSender<Ev>,
    cfg: Config,
    priv_key: Vec<u8>,
    my_id: String,
    version: String,
    screens: Vec<Rect>,
    sessions: HashMap<u64, Sess>,
    next_sid: u64,
    found: HashMap<String, Found>,
    /// amelyik gépet éppen vezéreljük (munkamenet)
    active: Option<u64>,
    /// amelyik gép éppen minket vezérel
    controlled_by: Option<u64>,
    vpos: (i32, i32),
    last_inject: Instant,
    // újracsatlakozás
    connecting: HashMap<String, Instant>,
    next_try: HashMap<String, (Instant, u64)>,
    denied_until: HashMap<String, Instant>,
    // internet
    sig: Option<SignalHandle>,
    sig_state: String,
    sig_id: Option<String>,
    ice: Value,
    rtc_waiters: HashMap<String, mpsc::UnboundedSender<Value>>,
    // vágólap
    clip_cmd: std::sync::mpsc::Sender<ClipCmd>,
    clip_flags: Arc<(AtomicBool, AtomicBool)>,
    last_clip: u64,
    clip_id: u32,
    dirty: bool,
    last_emit: Instant,
    shutting_down: bool,
}

enum ClipCmd {
    Set(ClipKind, Vec<u8>, u64),
}

pub struct Engine {
    tx: mpsc::UnboundedSender<Ev>,
}

impl Engine {
    /// A motor indítása a megadott tokio futtatón
    pub fn start(p: Arc<dyn Platform>, emit: Arc<dyn Emit>, version: &str, home: Option<std::path::PathBuf>, rt: &tokio::runtime::Handle) -> Engine {
        let (tx, rx) = mpsc::unbounded_channel::<Ev>();
        let (cap_tx, mut cap_rx) = mpsc::unbounded_channel::<CapEvent>();
        let cap = Arc::new(Capture::new(cap_tx));
        let mut cfg = Config::load(home);
        if cfg.settings.name.trim().is_empty() {
            cfg.settings.name = p.hostname();
            cfg.save();
        }
        let priv_key = unhex(&cfg.private_key).unwrap_or_default();
        let my_id = cfg.my_id();
        let (clip_tx, clip_rx) = std::sync::mpsc::channel::<ClipCmd>();
        let clip_flags = Arc::new((AtomicBool::new(cfg.settings.clip_text), AtomicBool::new(cfg.settings.clip_image)));
        {
            let p = p.clone();
            let tx = tx.clone();
            let flags = clip_flags.clone();
            std::thread::Builder::new().name("gk-clip".into()).spawn(move || clip_worker(p, clip_rx, tx, flags)).ok();
        }
        let screens = p.screens();
        let actor = Actor {
            p: p.clone(),
            emit,
            cap: cap.clone(),
            tx: tx.clone(),
            cfg,
            priv_key,
            my_id,
            version: version.to_string(),
            screens: screens.clone(),
            sessions: HashMap::new(),
            next_sid: 1,
            found: HashMap::new(),
            active: None,
            controlled_by: None,
            vpos: (0, 0),
            last_inject: Instant::now(),
            connecting: HashMap::new(),
            next_try: HashMap::new(),
            denied_until: HashMap::new(),
            sig: None,
            sig_state: "offline".into(),
            sig_id: None,
            ice: Value::Null,
            rtc_waiters: HashMap::new(),
            clip_cmd: clip_tx,
            clip_flags,
            last_clip: 0,
            clip_id: 1,
            dirty: true,
            last_emit: Instant::now(),
            shutting_down: false,
        };
        {
            let tx = tx.clone();
            rt.spawn(async move {
                while let Some(e) = cap_rx.recv().await {
                    if tx.send(Ev::Cap(e)).is_err() {
                        break;
                    }
                }
            });
        }
        let _g = rt.enter();
        rt.spawn(actor.run(rx));
        p.start_capture(cap);
        Engine { tx }
    }

    pub fn cmd(&self, c: Cmd) {
        let _ = self.tx.send(Ev::Cmd(c));
    }

    pub async fn snapshot(&self) -> Value {
        let (t, r) = oneshot::channel();
        self.cmd(Cmd::Snapshot(t));
        r.await.unwrap_or(Value::Null)
    }

    pub async fn shutdown(&self) {
        let (t, r) = oneshot::channel();
        self.cmd(Cmd::Shutdown(t));
        let _ = tokio::time::timeout(Duration::from_millis(800), r).await;
    }
}

fn clip_worker(p: Arc<dyn Platform>, rx: std::sync::mpsc::Receiver<ClipCmd>, tx: mpsc::UnboundedSender<Ev>, flags: Arc<(AtomicBool, AtomicBool)>) {
    let mut last_seq = p.clip_seq();
    let mut ignore_seq = 0u64;
    let mut last_hash = 0u64;
    loop {
        match rx.recv_timeout(Duration::from_millis(300)) {
            Ok(ClipCmd::Set(kind, data, hash)) => {
                ignore_seq = p.clip_set(kind, &data);
                last_hash = hash;
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
            Err(_) => {}
        }
        let s = p.clip_seq();
        if s == last_seq {
            continue;
        }
        last_seq = s;
        if s == ignore_seq {
            continue;
        }
        let (text, image) = (flags.0.load(Ordering::Relaxed), flags.1.load(Ordering::Relaxed));
        if !text && !image {
            continue;
        }
        if let Some((k, d)) = p.clip_get(text, image) {
            if d.is_empty() || d.len() > MAX_CLIP {
                continue;
            }
            let h = fnv64(&d) ^ (k as u64);
            if h != last_hash {
                last_hash = h;
                if tx.send(Ev::ClipLocal(k, d, h)).is_err() {
                    return;
                }
            }
        }
    }
}

fn edge_idx(e: Edge) -> usize {
    match e {
        Edge::Left => 0,
        Edge::Right => 1,
        Edge::Top => 2,
        Edge::Bottom => 3,
    }
}

fn phase_str(p: Phase) -> &'static str {
    match p {
        Phase::Handshake => "handshake",
        Phase::Hello => "hello",
        Phase::AwaitApproval => "approval",
        Phase::AwaitAccept => "waiting",
        Phase::Active => "active",
    }
}

impl Actor {
    async fn run(mut self, mut rx: mpsc::UnboundedReceiver<Ev>) {
        self.start_net();
        self.apply_capture();
        let mut tick = tokio::time::interval(Duration::from_millis(100));
        let mut n: u64 = 0;
        loop {
            tokio::select! {
                e = rx.recv() => {
                    let Some(e) = e else { break };
                    self.handle(e);
                    if self.shutting_down { break; }
                }
                _ = tick.tick() => {
                    n += 1;
                    if n % 10 == 0 { self.slow_tick(); }
                    if self.dirty && self.last_emit.elapsed() > Duration::from_millis(60) {
                        self.flush_state();
                    }
                }
            }
        }
    }

    fn start_net(&mut self) {
        // felfedezés
        let tx = self.tx.clone();
        let (ftx, mut frx) = mpsc::unbounded_channel();
        let id = self.my_id.clone();
        let name = Arc::new(std::sync::Mutex::new(self.cfg.settings.name.clone()));
        let port = self.cfg.settings.tcp_port;
        let ver = self.version.clone();
        let disc_port = self.cfg.settings.disc_port;
        tokio::spawn(lan::discovery(
            move || Beacon { gk: 1, id: id.clone(), name: name.lock().unwrap().clone(), port, ver: ver.clone(), reply: false },
            disc_port,
            ftx,
        ));
        {
            let tx = tx.clone();
            tokio::spawn(async move {
                while let Some((b, a)) = frx.recv().await {
                    if tx.send(Ev::Found(b, a)).is_err() {
                        break;
                    }
                }
            });
        }
        // bejövő TCP kapcsolatok (ha a port foglalt, később újrapróbáljuk)
        let emit = self.emit.clone();
        tokio::spawn(async move {
            let mut warned = false;
            loop {
                match lan::listen(port).await {
                    Ok(l) => loop {
                        tokio::select! {
                            r = l.accept() => {
                                if let Ok((s, a)) = r {
                                    if tx.send(Ev::Incoming(tcp_link(s, a))).is_err() { return; }
                                }
                            }
                            _ = tx.closed() => return,
                        }
                    },
                    Err(e) => {
                        if !warned {
                            warned = true;
                            log::warn!("a {port} TCP port foglalt: {e}");
                            emit.emit("gk-toast", json!({ "text": format!("A {port}-es port foglalt – fut már egy GlassKey ezen a gépen?"), "kind": "bad" }));
                        }
                        tokio::select! {
                            _ = tokio::time::sleep(Duration::from_secs(3)) => {}
                            _ = tx.closed() => return,
                        }
                    }
                }
            }
        });
        self.restart_signal();
    }

    fn restart_signal(&mut self) {
        if let Some(s) = self.sig.take() {
            s.stop();
        }
        self.sig_state = "offline".into();
        if !self.cfg.settings.internet || self.cfg.settings.signal_url.trim().is_empty() {
            self.dirty = true;
            return;
        }
        let (stx, mut srx) = mpsc::unbounded_channel();
        let h = signal::spawn(self.cfg.settings.signal_url.clone(), self.cfg.signal_id.clone(), self.cfg.settings.name.clone(), stx);
        let tx = self.tx.clone();
        tokio::spawn(async move {
            while let Some(e) = srx.recv().await {
                if tx.send(Ev::Sig(e)).is_err() {
                    break;
                }
            }
        });
        self.sig = Some(h);
        self.dirty = true;
    }

    fn toast(&self, text: impl Into<String>, kind: &str) {
        self.emit.emit("gk-toast", json!({ "text": text.into(), "kind": kind }));
    }

    fn handle(&mut self, e: Ev) {
        match e {
            Ev::Cap(c) => self.on_cap(c),
            Ev::Sess(sid, s) => self.on_sess(sid, s),
            Ev::Cmd(c) => self.on_cmd(c),
            Ev::Found(b, a) => {
                let new = !self.found.contains_key(&b.id);
                let changed = self.found.get(&b.id).map(|f| f.addr != a || f.name != b.name).unwrap_or(true);
                self.found.insert(b.id.clone(), Found { name: b.name.clone(), addr: a, seen: Instant::now() });
                let mut save = false;
                if let Some(d) = self.cfg.devices.get_mut(&b.id) {
                    let addr = a.to_string();
                    if d.addr.as_deref() != Some(&addr) {
                        d.addr = Some(addr);
                        save = true;
                    }
                    // ismert, elrendezett gép jelent meg: azonnali próbálkozás
                    if new && d.pos.is_some() {
                        self.next_try.remove(&b.id);
                    }
                }
                if save {
                    self.cfg.save();
                }
                if changed {
                    self.dirty = true;
                }
            }
            Ev::Incoming(link) => {
                self.spawn_session(link, false, String::new(), None);
            }
            Ev::LinkUp { link, target, signal_peer } => {
                self.connecting.remove(&target);
                let initiator = !target.starts_with("in:");
                self.spawn_session(link, initiator, target, signal_peer);
            }
            Ev::ConnectFailed { target, why } => {
                self.connecting.remove(&target);
                log::info!("kapcsolódás sikertelen ({target}): {why}");
                if target.starts_with("manual:") {
                    self.toast(format!("Nem sikerült kapcsolódni: {why}"), "bad");
                }
                self.dirty = true;
            }
            Ev::Sig(s) => self.on_sig(s),
            Ev::ClipLocal(kind, data, hash) => {
                self.last_clip = hash;
                let targets: Vec<u64> = self.sessions.iter().filter(|(_, s)| s.phase == Phase::Active).map(|(k, _)| *k).collect();
                self.send_clip(&targets, kind, Arc::new(data), hash);
            }
        }
    }

    fn spawn_session(&mut self, link: Link, initiator: bool, target: String, signal_peer: Option<String>) {
        let sid = self.next_sid;
        self.next_sid += 1;
        let kind = link.kind.clone();
        let (etx, mut erx) = mpsc::unbounded_channel();
        let io = session::spawn(link, initiator, self.priv_key.clone(), sid, etx);
        let tx = self.tx.clone();
        tokio::spawn(async move {
            while let Some((sid, e)) = erx.recv().await {
                if tx.send(Ev::Sess(sid, e)).is_err() {
                    break;
                }
            }
        });
        self.sessions.insert(
            sid,
            Sess {
                io,
                initiator,
                kind,
                target,
                signal_peer,
                dev: None,
                pubkey: None,
                code: String::new(),
                phase: Phase::Handshake,
                name: String::new(),
                screens: vec![],
                rtt: None,
                since: Instant::now(),
                clip: None,
                held_keys: HashSet::new(),
                held_btn: 0,
                last_exit: Instant::now(),
            },
        );
        self.dirty = true;
    }

    fn send(&self, sid: u64, m: Msg) {
        if let Some(s) = self.sessions.get(&sid) {
            let _ = s.io.out.send(m);
        }
    }

    fn close(&mut self, sid: u64) {
        // a küldő csatorna eldobása → a munkamenet "Bye"-t küld és bezár
        if let Some(s) = self.sessions.remove(&sid) {
            self.after_close(sid, s, "bontva".into());
        }
    }

    fn after_close(&mut self, sid: u64, mut s: Sess, reason: String) {
        if self.active == Some(sid) {
            let park = self.cap.park_point();
            self.go_local(park, false);
        }
        if self.controlled_by == Some(sid) {
            self.controlled_by = None;
        }
        self.release_held(&mut s);
        if s.phase == Phase::Active && !self.shutting_down {
            let who = if s.name.is_empty() { "a másik gép".to_string() } else { s.name.clone() };
            self.toast(format!("Kapcsolat bontva: {who} ({reason})"), "");
        }
        if let Some(d) = &s.dev {
            if s.initiator {
                // gyors újrapróbálás
                self.next_try.insert(d.clone(), (Instant::now() + Duration::from_secs(2), 2));
            }
        }
        self.apply_capture();
        self.dirty = true;
    }

    fn release_held(&self, s: &mut Sess) {
        for k in s.held_keys.drain() {
            self.p.inject_key(k, false);
        }
        for b in 0..5u8 {
            if s.held_btn & (1 << b) != 0 {
                self.p.inject_button(b, false);
            }
        }
        s.held_btn = 0;
    }

    /* ---------------- elrendezés ---------------- */

    fn neighbor(&self, of: (i32, i32), edge: Edge) -> Option<Option<String>> {
        let (dx, dy) = edge.delta();
        let p = (of.0 + dx, of.1 + dy);
        if p == self.cfg.self_pos {
            return Some(None);
        }
        self.cfg.devices.iter().find(|(_, d)| d.pos == Some(p)).map(|(id, _)| Some(id.clone()))
    }

    /// az adott géphez tartozó aktív, általunk vezérelt munkamenet
    fn out_session(&self, dev: &str) -> Option<u64> {
        self.sessions.iter().find(|(_, s)| s.initiator && s.phase == Phase::Active && s.dev.as_deref() == Some(dev)).map(|(k, _)| *k)
    }

    fn apply_capture(&mut self) {
        let mut edges = [false; 4];
        for e in Edge::all() {
            if let Some(Some(dev)) = self.neighbor(self.cfg.self_pos, e) {
                edges[edge_idx(e)] = self.out_session(&dev).is_some();
            }
        }
        let st = &self.cfg.settings;
        self.p.set_option("swap_ctrl_cmd", st.swap_ctrl_cmd);
        self.cap.set_config(CapConfig {
            screens: self.screens.clone(),
            edges,
            corner: st.corner,
            delay_ms: st.delay_ms,
            block_while_button: st.block_while_button,
        });
    }

    fn place_new(&mut self, dev: &str) {
        if self.cfg.devices.get(dev).and_then(|d| d.pos).is_some() {
            return;
        }
        let taken: HashSet<(i32, i32)> = self.cfg.devices.values().filter_map(|d| d.pos).chain(std::iter::once(self.cfg.self_pos)).collect();
        let (sx, sy) = self.cfg.self_pos;
        let order = [(1, 0), (-1, 0), (0, -1), (0, 1), (2, 0), (-2, 0), (1, -1), (1, 1), (-1, -1), (-1, 1)];
        let pos = order.iter().map(|(dx, dy)| (sx + dx, sy + dy)).find(|p| !taken.contains(p)).unwrap_or((sx + 3, sy));
        if let Some(d) = self.cfg.devices.get_mut(dev) {
            d.pos = Some(pos);
        }
    }

    /* ---------------- helyi bemenet (vezérlő oldal) ---------------- */

    fn go_local(&mut self, at: (i32, i32), notify: bool) {
        if let Some(sid) = self.active.take() {
            if notify {
                self.send(sid, Msg::Leave);
            }
        }
        self.cap.set_local();
        self.p.set_cursor(at.0, at.1);
        if self.cfg.settings.hide_cursor {
            self.p.hide_cursor(false);
        }
        self.dirty = true;
    }

    fn on_cap(&mut self, c: CapEvent) {
        match c {
            CapEvent::EdgeHit { edge, frac } => {
                let target = match self.neighbor(self.cfg.self_pos, edge) {
                    Some(Some(dev)) => self.out_session(&dev),
                    _ => None,
                };
                match target {
                    Some(sid) => {
                        self.send(sid, Msg::Enter { edge: edge.opposite(), frac });
                        self.active = Some(sid);
                        if self.cfg.settings.hide_cursor {
                            self.p.hide_cursor(true);
                        }
                        self.dirty = true;
                    }
                    None => {
                        self.cap.set_local();
                        let (x, y) = self.p.cursor();
                        self.p.set_cursor(x, y);
                    }
                }
            }
            CapEvent::ForceLocal => {
                let park = self.cap.park_point();
                self.go_local(park, true);
            }
            other => {
                let Some(sid) = self.active else {
                    if self.cap.is_remote() {
                        let park = self.cap.park_point();
                        self.go_local(park, false);
                    }
                    return;
                };
                let m = match other {
                    CapEvent::Move { dx, dy } => Msg::Move { dx, dy },
                    CapEvent::Button { b, down } => Msg::Button { b, down },
                    CapEvent::Wheel { dx, dy } => Msg::Wheel { dx, dy },
                    CapEvent::Key { key, down } => Msg::Key { key, down },
                    _ => return,
                };
                self.send(sid, m);
            }
        }
    }

    /* ---------------- munkamenetek ---------------- */

    fn on_sess(&mut self, sid: u64, e: SessEvent) {
        match e {
            SessEvent::Closed(reason) => {
                if let Some(s) = self.sessions.remove(&sid) {
                    log::info!("munkamenet {sid} vége: {reason}");
                    self.after_close(sid, s, reason);
                }
            }
            SessEvent::Rtt(ms) => {
                if let Some(s) = self.sessions.get_mut(&sid) {
                    s.rtt = Some(ms);
                    self.dirty = true;
                }
            }
            SessEvent::Handshake { pubkey, code } => {
                let dev = device_id(&pubkey);
                if dev == self.my_id {
                    self.close(sid);
                    return;
                }
                let initiator = match self.sessions.get(&sid) {
                    Some(s) => s.initiator,
                    None => return,
                };
                // ugyanabba az irányba már van kapcsolat ezzel a géppel? a régit cseréljük
                let dup: Vec<u64> = self
                    .sessions
                    .iter()
                    .filter(|(k, s)| **k != sid && s.initiator == initiator && s.dev.as_deref() == Some(&dev))
                    .map(|(k, _)| *k)
                    .collect();
                for d in dup {
                    if initiator {
                        // vezérlőként a meglévő marad, az új felesleges
                        self.close(sid);
                        return;
                    }
                    self.close(d);
                }
                let hello = Msg::Hello {
                    name: self.cfg.settings.name.clone(),
                    version: self.version.clone(),
                    proto: PROTO_VERSION,
                    screens: self.screens.clone(),
                    controller: initiator,
                };
                if let Some(s) = self.sessions.get_mut(&sid) {
                    s.dev = Some(dev);
                    s.pubkey = Some(pubkey);
                    s.code = code;
                    s.phase = Phase::Hello;
                    let _ = s.io.out.send(hello);
                }
                self.dirty = true;
            }
            SessEvent::Msg(m) => self.on_msg(sid, m),
        }
    }

    fn upsert_device(&mut self, sid: u64) -> Option<String> {
        let s = self.sessions.get(&sid)?;
        let dev = s.dev.clone()?;
        let d = self.cfg.devices.entry(dev.clone()).or_insert_with(Device::default);
        if !s.name.is_empty() {
            d.name = s.name.clone();
        }
        if let Some(pk) = &s.pubkey {
            d.pubkey = hex(pk);
        }
        if let LinkKind::Lan(a) = &s.kind {
            if s.initiator {
                d.addr = Some(a.to_string());
            }
        }
        if let Some(p) = &s.signal_peer {
            d.signal_id = Some(p.clone());
        }
        Some(dev)
    }

    fn on_msg(&mut self, sid: u64, m: Msg) {
        let Some(s) = self.sessions.get_mut(&sid) else { return };
        let phase = s.phase;
        let initiator = s.initiator;
        match m {
            Msg::Hello { name, screens, controller, proto, .. } => {
                if phase != Phase::Hello {
                    return;
                }
                s.name = name.chars().take(40).collect();
                s.screens = screens;
                if controller == initiator || proto != PROTO_VERSION {
                    let reason = if proto != PROTO_VERSION { "eltérő GlassKey verzió – frissítsd mindkét gépet" } else { "hibás szerep" };
                    let _ = s.io.out.send(Msg::Deny { reason: reason.into() });
                    self.toast(format!("Kapcsolat elutasítva: {reason}"), "bad");
                    self.close(sid);
                    return;
                }
                if initiator {
                    s.phase = Phase::AwaitAccept;
                } else {
                    let dev = s.dev.clone().unwrap_or_default();
                    let trusted = self.cfg.devices.get(&dev).map(|d| d.may_control_me && Some(d.pubkey.clone()) == s.pubkey.as_ref().map(|k| hex(k))).unwrap_or(false);
                    if trusted {
                        s.phase = Phase::Active;
                        let _ = s.io.out.send(Msg::Accept);
                        let _ = self.upsert_device(sid);
                        self.cfg.save();
                        let n = self.sessions[&sid].name.clone();
                        self.toast(format!("{n} csatlakozott – vezérelheti ezt a gépet"), "ok");
                    } else {
                        s.phase = Phase::AwaitApproval;
                        let n = s.name.clone();
                        let code = s.code.clone();
                        self.emit.emit("gk-approve", json!({ "sid": sid, "name": n, "code": code }));
                    }
                }
                self.dirty = true;
            }
            Msg::Accept => {
                if !initiator || phase != Phase::AwaitAccept {
                    return;
                }
                s.phase = Phase::Active;
                let name = s.name.clone();
                if let Some(dev) = self.upsert_device(sid) {
                    self.place_new(&dev);
                    self.next_try.remove(&dev);
                    self.denied_until.remove(&dev);
                }
                self.cfg.save();
                self.apply_capture();
                self.toast(format!("Csatlakozva: {name}"), "ok");
                self.dirty = true;
            }
            Msg::Deny { reason } => {
                let name = s.name.clone();
                if let Some(d) = s.dev.clone() {
                    self.denied_until.insert(d, Instant::now() + Duration::from_secs(120));
                }
                let who = if name.is_empty() { "A másik gép".to_string() } else { name };
                self.toast(format!("{who} elutasította: {reason}"), "bad");
                self.close(sid);
            }
            Msg::Screens(sc) => {
                s.screens = sc;
                self.dirty = true;
            }
            Msg::Exit { edge, frac } => {
                if !initiator || self.active != Some(sid) {
                    return;
                }
                let Some(dev) = s.dev.clone() else { return };
                let Some(pos) = self.cfg.devices.get(&dev).and_then(|d| d.pos) else { return };
                match self.neighbor(pos, edge) {
                    Some(None) => {
                        let at = geom::entry_point(&self.screens, edge.opposite(), frac);
                        self.go_local(at, true);
                    }
                    Some(Some(next)) => {
                        if let Some(s2) = self.out_session(&next) {
                            self.send(sid, Msg::Leave);
                            self.send(s2, Msg::Enter { edge: edge.opposite(), frac });
                            self.active = Some(s2);
                            self.dirty = true;
                        }
                    }
                    None => {}
                }
            }
            Msg::ClipStart { id, kind, total, hash } => {
                if phase != Phase::Active || total as usize > MAX_CLIP {
                    return;
                }
                s.clip = Some(ClipRx { id, kind, total: total as usize, hash, buf: Vec::with_capacity(total as usize) });
            }
            Msg::ClipData { id, data } => {
                if phase != Phase::Active {
                    return;
                }
                let done = match &mut s.clip {
                    Some(c) if c.id == id => {
                        c.buf.extend_from_slice(&data);
                        if c.buf.len() > c.total {
                            s.clip = None;
                            false
                        } else {
                            c.buf.len() == c.total
                        }
                    }
                    _ => false,
                };
                if done {
                    let c = s.clip.take().unwrap();
                    let ok_kind = match c.kind {
                        ClipKind::Text => self.cfg.settings.clip_text,
                        ClipKind::Image => self.cfg.settings.clip_image,
                    };
                    if ok_kind && c.hash != self.last_clip && fnv64(&c.buf) ^ (c.kind as u64) == c.hash {
                        self.last_clip = c.hash;
                        let data = Arc::new(c.buf);
                        let _ = self.clip_cmd.send(ClipCmd::Set(c.kind, (*data).clone(), c.hash));
                        // továbbítás a többi gépnek (pl. B → fő gép → C)
                        let others: Vec<u64> = self.sessions.iter().filter(|(k, x)| **k != sid && x.phase == Phase::Active).map(|(k, _)| *k).collect();
                        self.send_clip(&others, c.kind, data, c.hash);
                    }
                }
            }
            // ---- bemenet: csak attól fogadjuk el, aki minket vezérel, és csak jóváhagyás után ----
            other => {
                if initiator || phase != Phase::Active {
                    return;
                }
                self.on_input(sid, other);
            }
        }
    }

    fn on_input(&mut self, sid: u64, m: Msg) {
        let now = Instant::now();
        match m {
            Msg::Enter { edge, frac } => {
                let (x, y) = geom::entry_point(&self.screens, edge, frac);
                self.p.inject_move(x, y);
                self.vpos = (x, y);
                self.last_inject = now;
                if self.controlled_by != Some(sid) {
                    self.controlled_by = Some(sid);
                    self.dirty = true;
                }
            }
            Msg::Move { dx, dy } => {
                if self.controlled_by != Some(sid) {
                    self.controlled_by = Some(sid);
                    self.dirty = true;
                }
                if now.duration_since(self.last_inject) > Duration::from_millis(150) {
                    self.vpos = self.p.cursor();
                }
                let (np, exit) = geom::apply_move(&self.screens, self.vpos, dx, dy);
                if np != self.vpos {
                    self.p.inject_move(np.0, np.1);
                }
                self.vpos = np;
                self.last_inject = now;
                if let Some((edge, frac)) = exit {
                    if let Some(s) = self.sessions.get_mut(&sid) {
                        if now.duration_since(s.last_exit) > Duration::from_millis(60) {
                            s.last_exit = now;
                            let _ = s.io.out.send(Msg::Exit { edge, frac });
                        }
                    }
                }
            }
            Msg::Button { b, down } => {
                if b > 4 {
                    return;
                }
                self.p.inject_button(b, down);
                if let Some(s) = self.sessions.get_mut(&sid) {
                    if down {
                        s.held_btn |= 1 << b;
                    } else {
                        s.held_btn &= !(1 << b);
                    }
                }
            }
            Msg::Wheel { dx, dy } => self.p.inject_wheel(dx, dy),
            Msg::Key { key, down } => {
                self.p.inject_key(key, down);
                if let Some(s) = self.sessions.get_mut(&sid) {
                    if down {
                        s.held_keys.insert(key);
                    } else {
                        s.held_keys.remove(&key);
                    }
                }
            }
            Msg::Leave | Msg::ReleaseAll => {
                if let Some(mut s) = self.sessions.remove(&sid) {
                    self.release_held(&mut s);
                    self.sessions.insert(sid, s);
                }
                if self.controlled_by == Some(sid) {
                    self.controlled_by = None;
                    self.dirty = true;
                }
            }
            _ => {}
        }
    }

    fn send_clip(&mut self, targets: &[u64], kind: ClipKind, data: Arc<Vec<u8>>, hash: u64) {
        let enabled = match kind {
            ClipKind::Text => self.cfg.settings.clip_text,
            ClipKind::Image => self.cfg.settings.clip_image,
        };
        if !enabled || targets.is_empty() {
            return;
        }
        let id = self.clip_id;
        self.clip_id = self.clip_id.wrapping_add(1);
        for sid in targets {
            let Some(s) = self.sessions.get(sid) else { continue };
            let bulk = s.io.bulk.clone();
            let data = data.clone();
            tokio::spawn(async move {
                if bulk.send(Msg::ClipStart { id, kind, total: data.len() as u32, hash }).await.is_err() {
                    return;
                }
                for ch in data.chunks(CLIP_CHUNK) {
                    if bulk.send(Msg::ClipData { id, data: ch.to_vec() }).await.is_err() {
                        return;
                    }
                }
            });
        }
    }

    /* ---------------- kapcsolódás ---------------- */

    fn connect_lan(&mut self, addr: SocketAddr, target: String) {
        if self.connecting.contains_key(&target) {
            return;
        }
        self.connecting.insert(target.clone(), Instant::now());
        let tx = self.tx.clone();
        tokio::spawn(async move {
            match tokio::time::timeout(Duration::from_secs(3), tokio::net::TcpStream::connect(addr)).await {
                Ok(Ok(s)) => {
                    let _ = tx.send(Ev::LinkUp { link: tcp_link(s, addr), target, signal_peer: None });
                }
                Ok(Err(e)) => {
                    let _ = tx.send(Ev::ConnectFailed { target, why: e.to_string() });
                }
                Err(_) => {
                    let _ = tx.send(Ev::ConnectFailed { target, why: "időtúllépés".into() });
                }
            }
        });
        self.dirty = true;
    }

    fn connect_internet(&mut self, peer: String, target: String) {
        let Some(sig) = self.sig.clone() else {
            let _ = self.tx.send(Ev::ConnectFailed { target, why: "nincs internetes kapcsolat a jelzőszerverrel".into() });
            return;
        };
        if self.sig_id.is_none() {
            let _ = self.tx.send(Ev::ConnectFailed { target, why: "a jelzőszerver még nem elérhető".into() });
            return;
        }
        if self.connecting.contains_key(&target) || self.rtc_waiters.contains_key(&peer) {
            return;
        }
        self.connecting.insert(target.clone(), Instant::now());
        let (wtx, wrx) = mpsc::unbounded_channel();
        self.rtc_waiters.insert(peer.clone(), wtx);
        let tx = self.tx.clone();
        let ice = self.ice.clone();
        let name = self.cfg.settings.name.clone();
        let dev = self.my_id.clone();
        tokio::spawn(async move {
            let r = dial(sig, peer.clone(), ice, wrx, name, dev).await;
            match r {
                Ok(link) => {
                    let _ = tx.send(Ev::LinkUp { link, target, signal_peer: Some(peer) });
                }
                Err(why) => {
                    let _ = tx.send(Ev::ConnectFailed { target, why });
                }
            }
        });
        self.dirty = true;
    }

    fn on_sig(&mut self, e: SigEvent) {
        match e {
            SigEvent::Connecting => self.sig_state = "connecting".into(),
            SigEvent::Offline => {
                self.sig_state = "offline".into();
            }
            SigEvent::Registered { id, ice } => {
                self.sig_state = "online".into();
                if self.cfg.signal_id.as_deref() != Some(&id) {
                    self.cfg.signal_id = Some(id.clone());
                    self.cfg.save();
                }
                self.sig_id = Some(id);
                self.ice = ice;
            }
            SigEvent::Unreachable { to } => {
                if let Some(w) = self.rtc_waiters.get(&to) {
                    let _ = w.send(json!({ "gk": "unreachable" }));
                }
            }
            SigEvent::Msg { from, name, data } => {
                let typ = data["gk"].as_str().unwrap_or("").to_string();
                // futó kapcsolódáshoz tartozik?
                let waiter_alive = self.rtc_waiters.get(&from).map(|w| !w.is_closed()).unwrap_or(false);
                if !waiter_alive {
                    self.rtc_waiters.remove(&from);
                }
                if typ == "knock" {
                    // valaki vezérelni szeretné ezt a gépet az interneten át: a jóváhagyás a titkosított kézfogás után jön
                    if let Some(old) = self.rtc_waiters.remove(&from) {
                        drop(old);
                    }
                    let Some(sig) = self.sig.clone() else { return };
                    let (wtx, wrx) = mpsc::unbounded_channel();
                    self.rtc_waiters.insert(from.clone(), wtx);
                    let tx = self.tx.clone();
                    let ice = self.ice.clone();
                    let target = format!("in:{from}");
                    log::info!("internetes kapcsolódási kérés: {name} ({from})");
                    tokio::spawn(async move {
                        if let Ok(link) = accept_dial(sig, from.clone(), ice, wrx).await {
                            let _ = tx.send(Ev::LinkUp { link, target, signal_peer: Some(from) });
                        }
                    });
                    return;
                }
                if waiter_alive {
                    if let Some(w) = self.rtc_waiters.get(&from) {
                        let _ = w.send(data);
                    }
                }
            }
        }
        self.dirty = true;
    }

    /* ---------------- felület parancsai ---------------- */

    fn on_cmd(&mut self, c: Cmd) {
        match c {
            Cmd::Snapshot(t) => {
                let _ = t.send(self.snapshot());
            }
            Cmd::ConnectLan(a) => {
                let a = a.trim().to_string();
                let with_port = if a.contains(':') { a.clone() } else { format!("{a}:{}", self.cfg.settings.tcp_port) };
                match with_port.parse::<SocketAddr>() {
                    Ok(addr) => self.connect_lan(addr, format!("manual:{addr}")),
                    Err(_) => {
                        // talán egy felfedezett gép azonosítója
                        if let Some(f) = self.found.get(&a) {
                            let addr = f.addr;
                            self.connect_lan(addr, a.clone());
                        } else {
                            self.toast("Hibás cím (pl. 192.168.1.20)", "bad");
                        }
                    }
                }
            }
            Cmd::ConnectId(id) => {
                let id: String = id.chars().filter(|c| c.is_ascii_digit()).collect();
                if id.len() != 9 {
                    self.toast("Az internetes azonosító 9 számjegy", "bad");
                    return;
                }
                if Some(&id) == self.sig_id.as_ref() {
                    self.toast("Ez a saját azonosítód", "bad");
                    return;
                }
                self.connect_internet(id.clone(), format!("manual:{id}"));
            }
            Cmd::Approve { sid, ok } => {
                let Some(s) = self.sessions.get_mut(&sid) else { return };
                if s.phase != Phase::AwaitApproval {
                    return;
                }
                if ok {
                    s.phase = Phase::Active;
                    let _ = s.io.out.send(Msg::Accept);
                    if let Some(dev) = self.upsert_device(sid) {
                        if let Some(d) = self.cfg.devices.get_mut(&dev) {
                            d.may_control_me = true;
                        }
                    }
                    self.cfg.save();
                } else {
                    let _ = s.io.out.send(Msg::Deny { reason: "a felhasználó elutasította".into() });
                    let io = s.io.clone();
                    // a Deny elküldése után zárunk
                    tokio::spawn(async move {
                        tokio::time::sleep(Duration::from_millis(300)).await;
                        drop(io);
                    });
                    self.close(sid);
                }
                self.dirty = true;
            }
            Cmd::Forget(dev) => {
                let sids: Vec<u64> = self.sessions.iter().filter(|(_, s)| s.dev.as_deref() == Some(&dev)).map(|(k, _)| *k).collect();
                for s in sids {
                    self.close(s);
                }
                self.cfg.devices.remove(&dev);
                self.next_try.remove(&dev);
                self.cfg.save();
                self.apply_capture();
                self.dirty = true;
            }
            Cmd::SetLayout { self_pos, devices } => {
                self.cfg.self_pos = self_pos;
                for (id, pos) in devices {
                    if let Some(d) = self.cfg.devices.get_mut(&id) {
                        d.pos = pos;
                    }
                }
                // levett gépek munkamenetét (vezérlőként) bontjuk
                let unplaced: Vec<u64> = self
                    .sessions
                    .iter()
                    .filter(|(_, s)| s.initiator && s.dev.as_ref().map(|d| self.cfg.devices.get(d).map(|x| x.pos.is_none()).unwrap_or(false)).unwrap_or(false))
                    .map(|(k, _)| *k)
                    .collect();
                for s in unplaced {
                    self.close(s);
                }
                self.cfg.save();
                self.apply_capture();
                self.dirty = true;
            }
            Cmd::SetSettings(mut st) => {
                st.name = st.name.trim().chars().take(40).collect();
                if st.name.is_empty() {
                    st.name = self.p.hostname();
                }
                st.corner = st.corner.clamp(0, 400);
                st.delay_ms = st.delay_ms.min(2000);
                let sig_changed = st.signal_url != self.cfg.settings.signal_url || st.internet != self.cfg.settings.internet || st.name != self.cfg.settings.name;
                self.clip_flags.0.store(st.clip_text, Ordering::Relaxed);
                self.clip_flags.1.store(st.clip_image, Ordering::Relaxed);
                self.cfg.settings = st;
                self.cfg.save();
                if sig_changed {
                    self.restart_signal();
                }
                self.apply_capture();
                self.dirty = true;
            }
            Cmd::Shutdown(t) => {
                if self.active.is_some() {
                    let park = self.cap.park_point();
                    self.go_local(park, true);
                }
                self.shutting_down = true;
                let sids: Vec<u64> = self.sessions.keys().copied().collect();
                for s in sids {
                    self.close(s);
                }
                self.p.hide_cursor(false);
                let _ = t.send(());
            }
        }
    }

    /* ---------------- időzített feladatok ---------------- */

    fn slow_tick(&mut self) {
        // monitorok változása
        let sc = self.p.screens();
        if sc != self.screens && !sc.is_empty() {
            self.screens = sc.clone();
            self.apply_capture();
            for (_, s) in self.sessions.iter().filter(|(_, s)| s.phase == Phase::Active) {
                let _ = s.io.out.send(Msg::Screens(sc.clone()));
            }
            self.dirty = true;
        }
        // elavult felfedezések
        let before = self.found.len();
        self.found.retain(|_, f| f.seen.elapsed() < Duration::from_secs(9));
        if self.found.len() != before {
            self.dirty = true;
        }
        // jóváhagyásra váró, lejárt kérések
        let stale: Vec<u64> = self
            .sessions
            .iter()
            .filter(|(_, s)| (s.phase == Phase::AwaitApproval && s.since.elapsed() > Duration::from_secs(90)) || (s.phase != Phase::Active && s.phase != Phase::AwaitApproval && s.phase != Phase::AwaitAccept && s.since.elapsed() > Duration::from_secs(20)) || (s.phase == Phase::AwaitAccept && s.since.elapsed() > Duration::from_secs(100)))
            .map(|(k, _)| *k)
            .collect();
        for s in stale {
            self.close(s);
        }
        // elakadt kapcsolódások
        self.connecting.retain(|_, t| t.elapsed() < Duration::from_secs(40));
        self.rtc_waiters.retain(|_, w| !w.is_closed());
        // automatikus (újra)csatlakozás az elrendezésben lévő gépekhez
        let now = Instant::now();
        let want: Vec<(String, Device)> = self.cfg.devices.iter().filter(|(_, d)| d.pos.is_some()).map(|(k, d)| (k.clone(), d.clone())).collect();
        for (id, d) in want {
            let has = self.sessions.values().any(|s| s.initiator && s.dev.as_deref() == Some(&id));
            if has || self.connecting.contains_key(&id) {
                continue;
            }
            if self.denied_until.get(&id).map(|t| *t > now).unwrap_or(false) {
                continue;
            }
            let (at, backoff) = self.next_try.get(&id).copied().unwrap_or((now, 2));
            if at > now {
                continue;
            }
            self.next_try.insert(id.clone(), (now + Duration::from_secs(backoff), (backoff * 2).min(30)));
            let lan = self.found.get(&id).map(|f| f.addr).or_else(|| d.addr.as_ref().and_then(|a| a.parse().ok()));
            // ha a helyi hálózaton látszik, ott; különben interneten (ha ismert az azonosítója)
            if let Some(a) = lan.filter(|_| self.found.contains_key(&id) || d.signal_id.is_none() || self.sig_id.is_none()) {
                self.connect_lan(a, id.clone());
            } else if let (Some(sigid), true) = (d.signal_id.clone(), self.sig_id.is_some()) {
                self.connect_internet(sigid, id.clone());
            }
        }
    }

    fn snapshot(&self) -> Value {
        let ips: Vec<String> = lan::local_ipv4().into_iter().map(|(ip, _)| ip.to_string()).collect();
        let sess_json = |s: &Sess| {
            json!({
                "phase": phase_str(s.phase),
                "link": s.kind.label(),
                "rtt": s.rtt,
                "code": s.code,
            })
        };
        let mut devices = vec![];
        for (id, d) in &self.cfg.devices {
            let out = self.sessions.values().find(|s| s.initiator && s.dev.as_deref() == Some(id));
            let inc = self.sessions.values().find(|s| !s.initiator && s.dev.as_deref() == Some(id));
            let screens = out.or(inc).map(|s| s.screens.clone()).unwrap_or_default();
            devices.push(json!({
                "id": id,
                "name": if d.name.is_empty() { id.clone() } else { d.name.clone() },
                "pos": d.pos,
                "mayControlMe": d.may_control_me,
                "addr": d.addr,
                "signalId": d.signal_id,
                "lan": self.found.get(id).map(|f| f.addr.to_string()),
                "connecting": self.connecting.contains_key(id),
                "out": out.map(sess_json),
                "inc": inc.map(sess_json),
                "screens": screens.iter().map(|r| [r.x, r.y, r.w, r.h]).collect::<Vec<_>>(),
            }));
        }
        let discovered: Vec<Value> = self
            .found
            .iter()
            .filter(|(id, _)| !self.cfg.devices.get(*id).map(|d| d.pos.is_some()).unwrap_or(false))
            .map(|(id, f)| json!({ "id": id, "name": f.name, "addr": f.addr.to_string(), "known": self.cfg.devices.contains_key(id) }))
            .collect();
        let pending: Vec<Value> = self
            .sessions
            .iter()
            .filter(|(_, s)| s.phase == Phase::AwaitApproval)
            .map(|(k, s)| json!({ "sid": k, "name": s.name, "code": s.code, "link": s.kind.label() }))
            .collect();
        // kimenő, még nem azonosított próbálkozások (kézi)
        let waiting: Vec<Value> = self
            .sessions
            .values()
            .filter(|s| s.initiator && s.phase != Phase::Active)
            .map(|s| json!({ "name": s.name, "code": s.code, "phase": phase_str(s.phase), "target": s.target }))
            .collect();
        let dev_of = |sid: Option<u64>| sid.and_then(|k| self.sessions.get(&k)).map(|s| json!({ "id": s.dev, "name": s.name }));
        json!({
            "me": {
                "id": self.my_id,
                "name": self.cfg.settings.name,
                "signalId": self.sig_id.clone().or(self.cfg.signal_id.clone()),
                "signal": self.sig_state,
                "ips": ips,
                "port": self.cfg.settings.tcp_port,
                "version": self.version,
                "os": std::env::consts::OS,
                "permission": self.p.permission(),
                "screens": self.screens.iter().map(|r| [r.x, r.y, r.w, r.h]).collect::<Vec<_>>(),
            },
            "selfPos": self.cfg.self_pos,
            "active": dev_of(self.active),
            "controlledBy": dev_of(self.controlled_by),
            "devices": devices,
            "discovered": discovered,
            "pending": pending,
            "waiting": waiting,
            "settings": self.cfg.settings,
        })
    }

    fn flush_state(&mut self) {
        self.dirty = false;
        self.last_emit = Instant::now();
        self.emit.emit("gk-state", self.snapshot());
    }
}

/* ---------------- internetes kapcsolódás ---------------- */

async fn wait_msg(rx: &mut mpsc::UnboundedReceiver<Value>, want: &str, secs: u64) -> Result<Value, String> {
    let dl = tokio::time::Instant::now() + Duration::from_secs(secs);
    loop {
        match tokio::time::timeout_at(dl, rx.recv()).await {
            Ok(Some(v)) => {
                let t = v["gk"].as_str().unwrap_or("");
                if t == "unreachable" {
                    return Err("a másik gép nem elérhető (nincs online)".into());
                }
                if t == "bye" {
                    return Err("a másik gép megszakította".into());
                }
                if t == want {
                    return Ok(v);
                }
            }
            Ok(None) => return Err("megszakítva".into()),
            Err(_) => return Err("időtúllépés".into()),
        }
    }
}

/// Vezérlő: kopogás → WebRTC ajánlat → ha 8 mp alatt nincs közvetlen kapcsolat, továbbítás a szerveren át
async fn dial(sig: SignalHandle, peer: String, ice: Value, mut rx: mpsc::UnboundedReceiver<Value>, name: String, dev: String) -> Result<Link, String> {
    sig.send(&peer, json!({ "gk": "knock", "name": name, "dev": dev }));
    wait_msg(&mut rx, "ready", 10).await?;
    if std::env::var_os("GK_FORCE_RELAY").is_some() {
        sig.send(&peer, json!({ "gk": "relay" }));
        return Ok(sig.relay_link(&peer));
    }
    let off = match rtc::Offerer::new(&ice).await {
        Ok(o) => o,
        Err(e) => {
            log::warn!("WebRTC hiba: {e} – továbbítás a szerveren át");
            sig.send(&peer, json!({ "gk": "relay" }));
            return Ok(sig.relay_link(&peer));
        }
    };
    sig.send(&peer, json!({ "gk": "sdp", "sdp": off.sdp }));
    let pc = off.pc.clone();
    let p2p = async {
        let ans = wait_msg(&mut rx, "sdp", 12).await?;
        let sdp = ans["sdp"].as_str().unwrap_or("").to_string();
        off.finish(&sdp).await
    };
    match tokio::time::timeout(Duration::from_secs(14), p2p).await {
        Ok(Ok(link)) => Ok(link),
        other => {
            let why = match other {
                Ok(Err(e)) => e,
                _ => "időtúllépés".into(),
            };
            log::info!("nincs közvetlen kapcsolat ({why}) – továbbítás a szerveren át");
            let _ = pc.close().await;
            sig.send(&peer, json!({ "gk": "relay" }));
            Ok(sig.relay_link(&peer))
        }
    }
}

/// Vezérelt: válasz a kopogásra
async fn accept_dial(sig: SignalHandle, peer: String, ice: Value, mut rx: mpsc::UnboundedReceiver<Value>) -> Result<Link, String> {
    sig.send(&peer, json!({ "gk": "ready" }));
    let dl = tokio::time::Instant::now() + Duration::from_secs(40);
    type P2p = std::pin::Pin<Box<dyn std::future::Future<Output = Result<Link, String>> + Send>>;
    let mut p2p: Option<P2p> = None;
    loop {
        let msg = if let Some(f) = p2p.as_mut() {
            tokio::select! {
                m = tokio::time::timeout_at(dl, rx.recv()) => m,
                r = f => {
                    match r {
                        Ok(l) => return Ok(l),
                        Err(e) => { log::info!("P2P sikertelen: {e}"); }
                    }
                    p2p = None;
                    continue;
                }
            }
        } else {
            tokio::time::timeout_at(dl, rx.recv()).await
        };
        let v = match msg {
            Ok(Some(v)) => v,
            _ => return Err("időtúllépés".into()),
        };
        match v["gk"].as_str().unwrap_or("") {
            "sdp" if p2p.is_none() => {
                let offer = v["sdp"].as_str().unwrap_or("").to_string();
                match rtc::answer(&ice, &offer).await {
                    Ok((sdp, fut)) => {
                        sig.send(&peer, json!({ "gk": "sdp", "sdp": sdp }));
                        p2p = Some(Box::pin(fut));
                    }
                    Err(e) => log::warn!("WebRTC válasz hiba: {e}"),
                }
            }
            "relay" => return Ok(sig.relay_link(&peer)),
            "bye" => return Err("megszakítva".into()),
            _ => {}
        }
    }
}
