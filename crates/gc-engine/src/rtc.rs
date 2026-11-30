//! WebRTC fogadó (webrtc-rs): a telefon küld ajánlatot (kép H.264 + mikrofon Opus + "ctl" adatcsatorna),
//! mi válaszolunk. A kép a képkocka-összerakón át a dekódoló szálra megy.
use crate::decode::VideoOut;
use crate::jitter::Jitter;
use crate::Emit;
use serde::Deserialize;
use serde_json::json;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::runtime::Handle;
use webrtc::api::interceptor_registry::{configure_rtcp_reports, configure_twcc_receiver_only};
use webrtc::api::media_engine::{MediaEngine, MIME_TYPE_H264, MIME_TYPE_OPUS};
use webrtc::api::setting_engine::SettingEngine;
use webrtc::api::APIBuilder;
use webrtc::data_channel::RTCDataChannel;
use webrtc::ice_transport::ice_candidate::{RTCIceCandidate, RTCIceCandidateInit};
use webrtc::ice_transport::ice_server::RTCIceServer;
use webrtc::interceptor::registry::Registry;
use webrtc::peer_connection::configuration::RTCConfiguration;
use webrtc::peer_connection::peer_connection_state::RTCPeerConnectionState;
use webrtc::peer_connection::policy::bundle_policy::RTCBundlePolicy;
use webrtc::peer_connection::policy::rtcp_mux_policy::RTCRtcpMuxPolicy;
use webrtc::peer_connection::sdp::session_description::RTCSessionDescription;
use webrtc::peer_connection::RTCPeerConnection;
use webrtc::rtcp::payload_feedbacks::picture_loss_indication::PictureLossIndication;
use webrtc::rtp_transceiver::rtp_codec::{RTCRtpCodecCapability, RTCRtpCodecParameters, RTPCodecType};
use webrtc::rtp_transceiver::RTCPFeedback;
use webrtc::stats::StatsReportType;
use webrtc::track::track_remote::TrackRemote;

/// ICE szerver a felülettől (böngészős formátum: urls lehet szöveg vagy lista)
#[derive(Deserialize, Clone, Debug)]
pub struct IceServer {
    pub urls: Urls,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub credential: Option<String>,
}
#[derive(Deserialize, Clone, Debug)]
#[serde(untagged)]
pub enum Urls {
    One(String),
    Many(Vec<String>),
}

fn h264_cap(profile: &str) -> RTCRtpCodecCapability {
    RTCRtpCodecCapability {
        mime_type: MIME_TYPE_H264.to_owned(),
        clock_rate: 90000,
        channels: 0,
        sdp_fmtp_line: format!("level-asymmetry-allowed=1;packetization-mode=1;profile-level-id={profile}"),
        rtcp_feedback: vec![
            RTCPFeedback { typ: "goog-remb".into(), parameter: "".into() },
            RTCPFeedback { typ: "ccm".into(), parameter: "fir".into() },
            RTCPFeedback { typ: "nack".into(), parameter: "".into() },
            RTCPFeedback { typ: "nack".into(), parameter: "pli".into() },
        ],
    }
}

/// a telefon kódolójának legutóbbi adatai (naplózáshoz)
pub static LAST_ENC: Mutex<String> = Mutex::new(String::new());

pub struct Peer {
    pub pc: Arc<RTCPeerConnection>,
    ctl: Arc<Mutex<Option<Arc<RTCDataChannel>>>>,
    pub mic_on: Arc<AtomicBool>,
    pub video_ssrc: Arc<AtomicU32>,
}

impl Peer {
    pub async fn create(ice: Vec<IceServer>, out: Arc<VideoOut>, emit: Arc<dyn Emit>, rt: Handle, mic_on: Arc<AtomicBool>) -> webrtc::error::Result<Arc<Peer>> {
        let mut m = MediaEngine::default();
        // H.264 profil: csak Baseline. A telefonok hardveres High kódolója a mi dekóderünkkel kockás,
        // szétcsúszó képet adott (és a High dekódolás 1080p-n 3-4× lassabb); GC_H264=high visszakapcsolja
        let profs: &[(u8, &str)] = if std::env::var("GC_H264").as_deref() == Ok("high") {
            &[(106, "42e01f"), (108, "42001f"), (112, "640c1f"), (114, "64001f"), (116, "4d001f")]
        } else {
            &[(106, "42e01f"), (108, "42001f")]
        };
        for &(pt, prof) in profs {
            m.register_codec(RTCRtpCodecParameters { capability: h264_cap(prof), payload_type: pt, ..Default::default() }, RTPCodecType::Video)?;
        }
        m.register_codec(
            RTCRtpCodecParameters {
                capability: RTCRtpCodecCapability { mime_type: MIME_TYPE_OPUS.to_owned(), clock_rate: 48000, channels: 2, sdp_fmtp_line: "minptime=10;useinbandfec=1".into(), rtcp_feedback: vec![] },
                payload_type: 111,
                ..Default::default()
            },
            RTPCodecType::Audio,
        )?;
        let mut reg = Registry::new();
        // újraküldés-kérés (NACK) 20 ms-onként: az alapértelmezett 100 ms-os ütem mellett az elveszett
        // csomag sosem ért vissza időben, így minden apró Wi-Fi csomagvesztés kifagyasztotta a képet
        m.register_feedback(RTCPFeedback { typ: "nack".into(), parameter: "".into() }, RTPCodecType::Video);
        m.register_feedback(RTCPFeedback { typ: "nack".into(), parameter: "pli".into() }, RTPCodecType::Video);
        // a kéréseket a képkocka-összerakó küldi (jitter.rs nack_list): csak a még várt csomagokat
        reg = configure_rtcp_reports(reg);
        // sávszélesség: saját REMB becslés (bwe.rs); a TWCC csak tartaléknak, GC_BWE=twcc beállítással
        if std::env::var("GC_BWE").as_deref() == Ok("twcc") {
            reg = configure_twcc_receiver_only(reg, &mut m)?;
        }
        let mut se = SettingEngine::default();
        // SRTP visszajátszás-védelem: az alapértelmezett 64 csomagos ablak nagy bitrátán (egy kulcskocka
        // 100+ csomag) az újraküldött csomagokat "túl régiként" eldobta, így a sérült kulcskocka sosem javult
        se.set_srtp_replay_protection_window(8192);
        // a telefon .local (mDNS) jelöltjeit nem használjuk: az ellenőrző csomagjaiból megismerjük a címét
        se.set_ice_multicast_dns_mode(webrtc::ice::mdns::MulticastDnsMode::Disabled);
        let api = APIBuilder::new().with_media_engine(m).with_interceptor_registry(reg).with_setting_engine(se).build();
        let ice_servers = ice
            .into_iter()
            .map(|s| RTCIceServer {
                urls: match s.urls {
                    Urls::One(u) => vec![u],
                    Urls::Many(v) => v,
                },
                username: s.username.unwrap_or_default(),
                credential: s.credential.unwrap_or_default(),
            })
            .collect();
        let pc = Arc::new(
            api.new_peer_connection(RTCConfiguration { ice_servers, bundle_policy: RTCBundlePolicy::MaxBundle, rtcp_mux_policy: RTCRtcpMuxPolicy::Require, ..Default::default() })
                .await?,
        );
        let peer = Arc::new(Peer { pc: pc.clone(), ctl: Arc::new(Mutex::new(None)), mic_on, video_ssrc: Arc::new(AtomicU32::new(0)) });

        // adatcsatorna (a telefon hozza létre)
        let em = emit.clone();
        let ctl = peer.ctl.clone();
        pc.on_data_channel(Box::new(move |dc: Arc<RTCDataChannel>| {
            let em = em.clone();
            let ctl = ctl.clone();
            Box::pin(async move {
                if dc.label() != "ctl" {
                    return;
                }
                *ctl.lock().unwrap() = Some(dc.clone());
                let e2 = em.clone();
                dc.on_open(Box::new(move || {
                    e2.emit("cam-dc-open", json!({}));
                    Box::pin(async {})
                }));
                let e3 = em.clone();
                dc.on_message(Box::new(move |msg| {
                    if let Ok(s) = std::str::from_utf8(&msg.data) {
                        if s.contains("\"t\":\"enc\"") {
                            *LAST_ENC.lock().unwrap() = s.to_string();
                        }
                        e3.emit("cam-dc", json!({ "data": s }));
                    }
                    Box::pin(async {})
                }));
            })
        }));

        let em = emit.clone();
        pc.on_ice_candidate(Box::new(move |c: Option<RTCIceCandidate>| {
            let em = em.clone();
            Box::pin(async move {
                if let Some(c) = c {
                    if let Ok(init) = c.to_json() {
                        em.emit("cam-ice", json!({ "candidate": init }));
                    }
                }
            })
        }));
        let em = emit.clone();
        pc.on_peer_connection_state_change(Box::new(move |s: RTCPeerConnectionState| {
            em.emit("cam-state", json!({ "state": s.to_string() }));
            Box::pin(async {})
        }));

        // bejövő sávok
        let pc_w = Arc::downgrade(&pc);
        let ssrc_cell = peer.video_ssrc.clone();
        let mic_flag = peer.mic_on.clone();
        let rt2 = rt.clone();
        pc.on_track(Box::new(move |track: Arc<TrackRemote>, _rx, _tr| {
            let out = out.clone();
            let pc_w = pc_w.clone();
            let ssrc_cell = ssrc_cell.clone();
            let mic_flag = mic_flag.clone();
            let rt = rt2.clone();
            Box::pin(async move {
                match track.kind() {
                    RTPCodecType::Video => {
                        log::info!("kép sáv: {} ssrc={}", track.codec().capability.sdp_fmtp_line, track.ssrc());
                        ssrc_cell.store(track.ssrc(), Ordering::Relaxed);
                        rt.spawn(video_task(track, out, pc_w));
                    }
                    RTPCodecType::Audio => {
                        rt.spawn(audio_task(track, mic_flag));
                    }
                    _ => {}
                }
            })
        }));
        Ok(peer)
    }

    /// a telefon ajánlatára válasz (a jelölteket a cam-ice esemény viszi)
    pub async fn answer(&self, offer: String) -> webrtc::error::Result<String> {
        self.pc.set_remote_description(RTCSessionDescription::offer(offer)?).await?;
        let ans = self.pc.create_answer(None).await?;
        self.pc.set_local_description(ans).await?;
        Ok(self.pc.local_description().await.map(|d| d.sdp).unwrap_or_default())
    }

    pub async fn candidate(&self, c: RTCIceCandidateInit) -> webrtc::error::Result<()> {
        if c.candidate.is_empty() || c.candidate.contains(".local ") {
            return Ok(());
        }
        self.pc.add_ice_candidate(c).await
    }

    pub async fn send(&self, data: String) -> webrtc::error::Result<()> {
        let dc = self.ctl.lock().unwrap().clone();
        if let Some(dc) = dc {
            dc.send_text(data).await?;
        }
        Ok(())
    }

    pub async fn info(&self) -> serde_json::Value {
        let mut rtt = None;
        let mut route = "—";
        let mut pair_ids = None;
        let rep = self.pc.get_stats().await;
        for r in rep.reports.values() {
            if let StatsReportType::CandidatePair(p) = r {
                if p.nominated && p.state == webrtc::ice::candidate::CandidatePairState::Succeeded {
                    rtt = Some((p.current_round_trip_time * 1000.0).round());
                    pair_ids = Some((p.local_candidate_id.clone(), p.remote_candidate_id.clone()));
                }
            }
        }
        if let Some((l, rmt)) = pair_ids {
            let typ = |id: &str| {
                rep.reports.values().find_map(|r| match r {
                    StatsReportType::LocalCandidate(c) | StatsReportType::RemoteCandidate(c) if c.id == id => Some(c.candidate_type.to_string()),
                    _ => None,
                })
            };
            let (lt, rt) = (typ(&l).unwrap_or_default(), typ(&rmt).unwrap_or_default());
            route = if lt.contains("relay") || rt.contains("relay") {
                "TURN relé"
            } else if lt.contains("host") && (rt.contains("host") || rt.contains("prflx")) {
                "Helyi hálózat (Wi-Fi)"
            } else {
                "Interneten át, közvetlen"
            };
        }
        json!({ "rtt": rtt, "route": route })
    }

    pub async fn close(&self) {
        let _ = self.pc.close().await;
    }
}

async fn video_task(track: Arc<TrackRemote>, out: Arc<VideoOut>, pc_w: std::sync::Weak<RTCPeerConnection>) {
    let ssrc = track.ssrc();
    // kulcskocka-kérés (PLI) a dekódoló szálról
    let (pli_tx, mut pli_rx) = tokio::sync::mpsc::unbounded_channel::<()>();
    let pcw = pc_w.clone();
    tokio::spawn(async move {
        while pli_rx.recv().await.is_some() {
            let Some(pc) = pcw.upgrade() else { break };
            let _ = pc.write_rtcp(&[Box::new(PictureLossIndication { sender_ssrc: 0, media_ssrc: ssrc })]).await;
        }
    });
    // biztonsági PLI a kapcsolat elején, amíg nem jön kép
    let (tx, rx) = std::sync::mpsc::sync_channel::<crate::jitter::Frame>(240);
    let out2 = out.clone();
    let pli2 = pli_tx.clone();
    let dec = std::thread::Builder::new().name("glasscam-dec".into()).spawn(move || crate::decode::run(rx, out2, move || {
        let _ = pli2.send(());
    }));
    // hálózati körülfordulási idő: ennyit érdemes várni egy elveszett csomag újraküldésére
    let rtt_ms = Arc::new(AtomicU32::new(30));
    let (rw, pcw2) = (rtt_ms.clone(), pc_w.clone());
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(1)).await;
            let Some(pc) = pcw2.upgrade() else { break };
            if matches!(pc.connection_state(), RTCPeerConnectionState::Closed | RTCPeerConnectionState::Failed) {
                break;
            }
            let rep = pc.get_stats().await;
            drop(pc);
            for r in rep.reports.values() {
                if let StatsReportType::CandidatePair(p) = r {
                    if p.nominated && p.state == webrtc::ice::candidate::CandidatePairState::Succeeded && p.current_round_trip_time > 0.0 {
                        rw.store((p.current_round_trip_time * 1000.0) as u32, Ordering::Relaxed);
                    }
                }
            }
        }
    });
    let mut jb = Jitter::new();
    let use_remb = std::env::var("GC_BWE").as_deref() != Ok("twcc");
    let mut bwe = crate::bwe::Bwe::new();
    let mut last_nack = std::time::Instant::now();
    let mut last_log = std::time::Instant::now();
    let mut log_prev = (0u64, 0u64, 0u64);
    let mut frames = Vec::new();
    let mut overflow = false;
    // minta a beérkező videóból (első ~15 mp, legfeljebb 40 MB) a képhibák kivizsgálásához
    let mut sample = std::env::var("LOCALAPPDATA").ok().and_then(|d| {
        let dir = std::path::PathBuf::from(d).join("GlassHub");
        let _ = std::fs::create_dir_all(&dir);
        std::fs::File::create(dir.join("glasscam-sample.h264")).ok()
    });
    let (sample_t0, mut sample_n) = (std::time::Instant::now(), 0usize);
    loop {
        let r = tokio::time::timeout(Duration::from_millis(100), track.read_rtp()).await;
        match r {
            Ok(Ok((pkt, _))) => {
                out.stats.bytes.fetch_add(pkt.payload.len() as u64 + 12, Ordering::Relaxed);
                bwe.on_packet(pkt.header.timestamp, pkt.payload.len());
                jb.push(pkt.header.sequence_number, pkt.header.timestamp, pkt.header.marker, pkt.payload);
            }
            Ok(Err(_)) => break,
            Err(_) => {
                if pc_w.upgrade().map(|pc| matches!(pc.connection_state(), RTCPeerConnectionState::Closed | RTCPeerConnectionState::Failed)).unwrap_or(true) {
                    break;
                }
            }
        }
        if use_remb {
            if let Some(bps) = bwe.tick() {
                out.stats.bwe_kbps.store((bps / 1000.0) as u64, Ordering::Relaxed);
                out.stats.queue_ms.store(bwe.queuing().max(0.0) as u64, Ordering::Relaxed);
                if let Some(pc) = pc_w.upgrade() {
                    let remb = webrtc::rtcp::payload_feedbacks::receiver_estimated_maximum_bitrate::ReceiverEstimatedMaximumBitrate { sender_ssrc: 0, bitrate: bps as f32, ssrcs: vec![ssrc] };
                    let _ = pc.write_rtcp(&[Box::new(remb)]).await;
                }
            }
        }
        // 10 mp-enként összefoglaló a naplóba (a felhasználó gépén így látszik, hol a szűk keresztmetszet)
        if last_log.elapsed() >= Duration::from_secs(10) {
            let st = &out.stats;
            let (fo, by, dr) = (st.frames_out.load(Ordering::Relaxed), st.bytes.load(Ordering::Relaxed), st.dropped.load(Ordering::Relaxed));
            let dt = last_log.elapsed().as_secs_f64();
            log::info!(
                "kamera: {}x{} {:.1} fps {:.1} Mbit/s, becslés {} kbit/s, sor {} ms, rtt {} ms, eldobva +{}, átugorva {}, PLI {}, elveszett {}, dekódolás {:.1} ms | telefon: {}",
                st.in_w.load(Ordering::Relaxed),
                st.in_h.load(Ordering::Relaxed),
                (fo - log_prev.0) as f64 / dt,
                (by - log_prev.1) as f64 * 8.0 / dt / 1e6,
                st.bwe_kbps.load(Ordering::Relaxed),
                st.queue_ms.load(Ordering::Relaxed),
                rtt_ms.load(Ordering::Relaxed),
                dr - log_prev.2,
                st.skipped.load(Ordering::Relaxed),
                st.plis.load(Ordering::Relaxed),
                jb.lost,
                st.dec_us.load(Ordering::Relaxed) as f64 / 1000.0,
                LAST_ENC.lock().unwrap()
            );
            log_prev = (fo, by, dr);
            last_log = std::time::Instant::now();
        }
        // újraküldés-kérés a hiányzó, még várt csomagokra (~RTT-nként, legalább 15 ms)
        if last_nack.elapsed() >= Duration::from_millis(10) {
            last_nack = std::time::Instant::now();
            let iv = Duration::from_millis((rtt_ms.load(Ordering::Relaxed) as u64 * 3 / 2 + 10).clamp(15, 150));
            let miss = jb.nack_list(iv);
            if !miss.is_empty() {
                if let Some(pc) = pc_w.upgrade() {
                    use webrtc::rtcp::transport_feedbacks::transport_layer_nack::{nack_pairs_from_sequence_numbers, TransportLayerNack};
                    let n = TransportLayerNack { sender_ssrc: 0, media_ssrc: ssrc, nacks: nack_pairs_from_sequence_numbers(&miss) };
                    let _ = pc.write_rtcp(&[Box::new(n)]).await;
                }
            }
        }
        // várakozás egy hiányzó csomagra: 2 körülfordulás + tartalék (80–260 ms), csak veszteségkor késleltet
        jb.set_wait(Duration::from_millis((rtt_ms.load(Ordering::Relaxed) as u64 * 2 + 45).clamp(80, 260)));
        jb.pop(&mut frames);
        for mut f in frames.drain(..) {
            if let Some(w) = sample.as_mut() {
                use std::io::Write;
                if sample_t0.elapsed() > Duration::from_secs(15) || sample_n > 40 << 20 || w.write_all(&f.data).is_err() {
                    sample = None;
                } else {
                    sample_n += f.data.len();
                }
            }
            if overflow {
                f.broken = true;
                overflow = false;
            }
            if let Err(std::sync::mpsc::TrySendError::Full(_)) = tx.try_send(f) {
                // a dekódoló lemaradt: eldobjuk, a következő kulcskockáig vár
                overflow = true;
                out.stats.dropped.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
    drop(tx);
    if let Ok(h) = dec {
        let _ = h.join();
    }
    log::info!("kép sáv vége");
}

async fn audio_task(track: Arc<TrackRemote>, mic_on: Arc<AtomicBool>) {
    while let Ok((pkt, _)) = track.read_rtp().await {
        if !mic_on.load(Ordering::Relaxed) || pkt.payload.is_empty() {
            continue;
        }
        let mut p = Vec::with_capacity(pkt.payload.len() + 3);
        p.push(1u8);
        p.extend_from_slice(&pkt.header.sequence_number.to_le_bytes());
        p.extend_from_slice(&pkt.payload);
        crate::mic::push(&p);
    }
}
