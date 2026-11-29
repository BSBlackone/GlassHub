//! Közvetlen internetes kapcsolat (WebRTC adatcsatorna, webrtc-rs) – NAT-áttörés STUN/TURN segítségével.
//! A jelzés (SDP) a jelzőszerveren megy; a jelöltek gyűjtését megvárjuk (nincs külön ICE "trickle").

use crate::link::{Link, LinkKind};
use bytes::Bytes;
use serde_json::Value;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};
use webrtc::api::setting_engine::SettingEngine;
use webrtc::api::APIBuilder;
use webrtc::data_channel::data_channel_init::RTCDataChannelInit;
use webrtc::data_channel::RTCDataChannel;
use webrtc::ice_transport::ice_server::RTCIceServer;
use webrtc::peer_connection::configuration::RTCConfiguration;
use webrtc::peer_connection::peer_connection_state::RTCPeerConnectionState;
use webrtc::peer_connection::sdp::session_description::RTCSessionDescription;
use webrtc::peer_connection::RTCPeerConnection;

fn ice_servers(v: &Value) -> Vec<RTCIceServer> {
    let mut out = vec![];
    if let Some(arr) = v.as_array() {
        for s in arr {
            let urls: Vec<String> = match &s["urls"] {
                Value::String(u) => vec![u.clone()],
                Value::Array(a) => a.iter().filter_map(|x| x.as_str().map(String::from)).collect(),
                _ => continue,
            };
            out.push(RTCIceServer {
                urls,
                username: s["username"].as_str().unwrap_or("").into(),
                credential: s["credential"].as_str().unwrap_or("").into(),
            });
        }
    }
    if out.is_empty() {
        out.push(RTCIceServer { urls: vec!["stun:stun.l.google.com:19302".into()], ..Default::default() });
    }
    out
}

async fn new_pc(ice: &Value) -> Result<Arc<RTCPeerConnection>, String> {
    let mut se = SettingEngine::default();
    se.set_ice_multicast_dns_mode(webrtc::ice::mdns::MulticastDnsMode::Disabled);
    let api = APIBuilder::new().with_setting_engine(se).build();
    let pc = api
        .new_peer_connection(RTCConfiguration { ice_servers: ice_servers(ice), ..Default::default() })
        .await
        .map_err(|e| e.to_string())?;
    Ok(Arc::new(pc))
}

async fn local_sdp(pc: &Arc<RTCPeerConnection>) -> Result<String, String> {
    let mut gather = pc.gathering_complete_promise().await;
    let _ = tokio::time::timeout(Duration::from_secs(6), gather.recv()).await;
    let d = pc.local_description().await.ok_or("nincs helyi leírás")?;
    serde_json::to_string(&d).map_err(|e| e.to_string())
}

struct PcGuard(Arc<RTCPeerConnection>);
impl Drop for PcGuard {
    fn drop(&mut self) {
        let pc = self.0.clone();
        if let Ok(h) = tokio::runtime::Handle::try_current() {
            h.spawn(async move {
                let _ = pc.close().await;
            });
        }
    }
}

/// Adatcsatornából kapcsolat; akkor tér vissza, amikor a csatorna megnyílt
async fn dc_link(pc: Arc<RTCPeerConnection>, dc: Arc<RTCDataChannel>) -> Result<Link, String> {
    let (in_tx, in_rx) = mpsc::channel::<Vec<u8>>(256);
    let in_tx = Arc::new(Mutex::new(Some(in_tx)));
    let (open_tx, open_rx) = oneshot::channel::<()>();
    let open_tx = Arc::new(Mutex::new(Some(open_tx)));
    {
        let in_tx = in_tx.clone();
        dc.on_message(Box::new(move |m| {
            let tx = in_tx.lock().unwrap().clone();
            Box::pin(async move {
                if let Some(tx) = tx {
                    let _ = tx.send(m.data.to_vec()).await;
                }
            })
        }));
    }
    {
        let in_tx = in_tx.clone();
        dc.on_close(Box::new(move || {
            in_tx.lock().unwrap().take();
            Box::pin(async {})
        }));
    }
    {
        let in_tx = in_tx.clone();
        pc.on_peer_connection_state_change(Box::new(move |s| {
            if matches!(s, RTCPeerConnectionState::Failed | RTCPeerConnectionState::Closed | RTCPeerConnectionState::Disconnected) {
                in_tx.lock().unwrap().take();
            }
            Box::pin(async {})
        }));
    }
    {
        let open_tx = open_tx.clone();
        dc.on_open(Box::new(move || {
            if let Some(t) = open_tx.lock().unwrap().take() {
                let _ = t.send(());
            }
            Box::pin(async {})
        }));
    }
    if dc.ready_state() == webrtc::data_channel::data_channel_state::RTCDataChannelState::Open {
        if let Some(t) = open_tx.lock().unwrap().take() {
            let _ = t.send(());
        }
    }
    open_rx.await.map_err(|_| "az adatcsatorna nem nyílt meg".to_string())?;
    let (out_tx, mut out_rx) = mpsc::channel::<Vec<u8>>(8);
    let dc2 = dc.clone();
    tokio::spawn(async move {
        while let Some(m) = out_rx.recv().await {
            if dc2.send(&Bytes::from(m)).await.is_err() {
                break;
            }
        }
    });
    Ok(Link { tx: out_tx, rx: in_rx, kind: LinkKind::P2p, guard: Some(Box::new((PcGuard(pc), dc))) })
}

/// Hívó fél: ajánlat készítése. Visszaadja az SDP-t és egy jövőt, ami a csatorna megnyílásakor kész.
pub struct Offerer {
    pub pc: Arc<RTCPeerConnection>,
    dc: Arc<RTCDataChannel>,
    pub sdp: String,
}
impl Offerer {
    pub async fn new(ice: &Value) -> Result<Offerer, String> {
        let pc = new_pc(ice).await?;
        let dc = pc
            .create_data_channel("gk", Some(RTCDataChannelInit { ordered: Some(true), ..Default::default() }))
            .await
            .map_err(|e| e.to_string())?;
        let offer = pc.create_offer(None).await.map_err(|e| e.to_string())?;
        pc.set_local_description(offer).await.map_err(|e| e.to_string())?;
        let sdp = local_sdp(&pc).await?;
        Ok(Offerer { pc, dc, sdp })
    }
    pub async fn finish(self, answer: &str) -> Result<Link, String> {
        let d: RTCSessionDescription = serde_json::from_str(answer).map_err(|e| e.to_string())?;
        let guard = PcGuard(self.pc.clone());
        self.pc.set_remote_description(d).await.map_err(|e| e.to_string())?;
        let r = dc_link(self.pc, self.dc).await;
        if r.is_ok() {
            std::mem::forget(guard);
        }
        r
    }
}

/// Hívott fél: válasz az ajánlatra. A kapcsolat a `link` jövővel érhető el.
pub async fn answer(ice: &Value, offer: &str) -> Result<(String, impl std::future::Future<Output = Result<Link, String>>), String> {
    let pc = new_pc(ice).await?;
    let (dc_tx, dc_rx) = oneshot::channel::<Arc<RTCDataChannel>>();
    let dc_tx = Arc::new(Mutex::new(Some(dc_tx)));
    pc.on_data_channel(Box::new(move |dc| {
        if let Some(t) = dc_tx.lock().unwrap().take() {
            let _ = t.send(dc);
        }
        Box::pin(async {})
    }));
    let d: RTCSessionDescription = serde_json::from_str(offer).map_err(|e| e.to_string())?;
    pc.set_remote_description(d).await.map_err(|e| e.to_string())?;
    let ans = pc.create_answer(None).await.map_err(|e| e.to_string())?;
    pc.set_local_description(ans).await.map_err(|e| e.to_string())?;
    let sdp = local_sdp(&pc).await?;
    let fut = async move {
        let guard = PcGuard(pc.clone());
        let dc = dc_rx.await.map_err(|_| "nincs adatcsatorna".to_string())?;
        let r = dc_link(pc, dc).await;
        if r.is_ok() {
            std::mem::forget(guard); // innentől a kapcsolat őrzője zárja
        }
        r
    };
    Ok((sdp, fut))
}
