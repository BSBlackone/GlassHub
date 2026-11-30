// GlassHub Splitter – sávbontás (BS-RoFormer / MelBand RoFormer / HT-Demucs, a videokártyán), hangnem és BPM,
// keverő, WAV export, és projektek megosztása meghívókóddal (a Notes szinkronjára épül, a fájlok gépről gépre mennek).
import * as Y from 'yjs';
import nacl from 'tweetnacl';
import { Separator, MODEL_ARTIFACTS, MODEL_CONFIGS } from 'unblend';
import { allKeys, keyName, keyShort, camelot } from './analysis.js';

const $ = s => document.querySelector(s);
const $$ = s => [...document.querySelectorAll(s)];
const TAURI = window.__TAURI__;
const invoke = (cmd, args, opts) => TAURI.core.invoke(cmd, args, opts);
const DEFAULT_SERVER = 'wss://glassshare-signal.onrender.com';
const ORT_BASE = new URL('./ort/', location.href).href;
const SR = 44100;

/* ================= sávok ================= */
const STEMS = {
  lead: { label: 'Fővokál', color: '#f472b6' },
  backing: { label: 'Háttérvokál', color: '#c084fc' },
  vocals: { label: 'Ének', color: '#f472b6' },
  drums: { label: 'Dob', color: '#fbbf24' },
  bass: { label: 'Basszus', color: '#8b5cf6' },
  guitar: { label: 'Gitár', color: '#fb923c' },
  piano: { label: 'Zongora', color: '#22d3ee' },
  other: { label: 'Egyéb', color: '#34d399' },
  original: { label: 'Eredeti', color: '#9ca3af' },
};
const STEM_ORDER = ['lead', 'backing', 'vocals', 'drums', 'bass', 'guitar', 'piano', 'other'];
const QUALITY = {
  ultra: { label: 'Stúdió+', models: ['bs_roformer_sw', 'melband_roformer_kim'], gpu: true },
  premium: { label: 'Stúdió', models: ['bs_roformer_sw'], gpu: true },
  fast: { label: 'Gyors', models: ['htdemucs'], gpu: false },
};
const MODEL_INFO = {
  bs_roformer_sw: { name: 'BS-RoFormer SW', desc: '6 sáv: ének, dob, basszus, gitár, zongora, egyéb – a Stúdió minőség alapja' },
  melband_roformer_kim: { name: 'MelBand RoFormer (Kim)', desc: 'Ének-specialista: a Stúdió+ finomításhoz' },
  htdemucs: { name: 'HT-Demucs', desc: '4 sáv, gyors – a Gyors módhoz, videokártya nélkül is fut' },
  karaoke_becruily: { name: 'MelBand RoFormer Karaoke (becruily)', desc: 'Fő- és háttérvokál szétválasztása az ének sávból' },
};
const KARAOKE = 'karaoke_becruily';

/* ================= segédek ================= */
const enc = new TextEncoder(), dec = new TextDecoder();
function b64(u8) { let s = ''; for (let i = 0; i < u8.length; i += 0x8000) s += String.fromCharCode.apply(null, u8.subarray(i, i + 0x8000)); return btoa(s); }
function unb64(s) { const b = atob(s); const u = new Uint8Array(b.length); for (let i = 0; i < b.length; i++) u[i] = b.charCodeAt(i); return u; }
const b64url = u8 => b64(u8).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
const unb64url = s => unb64(s.replace(/-/g, '+').replace(/_/g, '/') + '==='.slice((s.length + 3) % 4));
const randTok = () => b64url(nacl.randomBytes(24));
const tokenHash = t => b64url(nacl.hash(enc.encode(t)).subarray(0, 32));
const esc = s => String(s ?? '').replace(/[&<>"']/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c]);
function safeJSON(s) { try { return JSON.parse(s); } catch { return null; } }
function initials(n) { return String(n || '?').trim().split(/\s+/).map(w => w[0]).slice(0, 2).join('').toUpperCase() || '?'; }
const fmtTime = s => { s = Math.max(0, s || 0); const m = Math.floor(s / 60); return m + ':' + String(Math.floor(s % 60)).padStart(2, '0'); };
const fmtMB = b => (b / 1048576).toFixed(b > 1e9 ? 0 : 1).replace('.', ',') + ' MB';
const sleep = ms => new Promise(r => setTimeout(r, ms));
function ago(t) {
  if (!t) return '';
  const s = (Date.now() - t) / 1000;
  if (s < 60) return 'most';
  if (s < 3600) return Math.floor(s / 60) + ' perce';
  if (s < 86400) return Math.floor(s / 3600) + ' órája';
  return new Date(t).toLocaleDateString('hu-HU', { month: 'short', day: 'numeric' });
}
function toast(text, kind = '') {
  const t = document.createElement('div');
  t.className = 'toast ' + kind;
  t.innerHTML = '<i></i><span></span>';
  t.lastChild.textContent = text;
  $('#toasts').appendChild(t);
  setTimeout(() => { t.classList.add('out'); setTimeout(() => t.remove(), 400); }, 4200);
}
function openModal(el) { el.classList.remove('hidden', 'closing'); }
function closeModal(el) {
  if (!el || el.classList.contains('hidden')) return;
  el.classList.add('closing');
  setTimeout(() => { el.classList.add('hidden'); el.classList.remove('closing'); }, 300);
}
$$('[data-close]').forEach(b => b.addEventListener('click', () => closeModal(b.closest('.modal'))));
$$('.modal').forEach(m => m.addEventListener('pointerdown', e => { if (e.target === m) closeModal(m); }));
function confirmBox(title, text, yes = 'Igen') {
  return new Promise(res => {
    const m = $('#confirmModal');
    $('#cfTitle').textContent = title; $('#cfText').textContent = text; $('#cfYes').textContent = yes;
    const done = v => { closeModal(m); res(v); };
    $('#cfYes').onclick = () => done(true); $('#cfNo').onclick = () => done(false);
    openModal(m);
  });
}
async function copyText(text, msg) {
  try { await navigator.clipboard.writeText(text); toast(msg || 'Vágólapra másolva', 'ok'); }
  catch {
    const ta = document.createElement('textarea'); ta.value = text; ta.style.cssText = 'position:fixed;opacity:0'; document.body.appendChild(ta); ta.select();
    try { document.execCommand('copy'); toast(msg || 'Vágólapra másolva', 'ok'); } catch { toast('Nem sikerült másolni', 'bad'); }
    ta.remove();
  }
}

/* ================= tárolás (Rust oldal) ================= */
const store = {
  get: key => invoke('store_get', { key }),
  set: (key, value) => invoke('store_set', { key, value }),
  del: key => invoke('store_del', { key }),
};
const fsx = {
  url: path => TAURI.core.convertFileSrc(path, 'gsplit'),
  async write(path, u8, off = 0) {
    // nagy fájl: 8 MB-os darabokban
    const CH = 8 << 20;
    if (u8.byteLength <= CH) return invoke('write', u8, { headers: { 'x-path': path, 'x-off': String(off) } });
    for (let o = 0; o < u8.byteLength; o += CH) await invoke('write', u8.subarray(o, Math.min(u8.byteLength, o + CH)), { headers: { 'x-path': path, 'x-off': String(off + o) } });
  },
  read: async (path, off, len) => new Uint8Array(await invoke('read', { path, off, len })),
  list: path => invoke('list', { path }),
  sha: path => invoke('sha', { path }),
  del: path => invoke('delete', { path }),
  rename: (from, to) => invoke('rename', { from, to }),
  async fetch(path) {
    const r = await fetch(fsx.url(path));
    if (!r.ok) throw new Error('A fájl nem olvasható: ' + path);
    return r.arrayBuffer();
  },
};
const pdir = id => 'projects/' + id.replace(/[^A-Za-z0-9_-]/g, '_');

/* ================= WAV ================= */
function encodeWav16(inter, channels = 2, sr = SR) {
  const n = inter.length, buf = new ArrayBuffer(44 + n * 2), v = new DataView(buf);
  const w = (o, s) => { for (let i = 0; i < s.length; i++) v.setUint8(o + i, s.charCodeAt(i)); };
  w(0, 'RIFF'); v.setUint32(4, 36 + n * 2, true); w(8, 'WAVE'); w(12, 'fmt ');
  v.setUint32(16, 16, true); v.setUint16(20, 1, true); v.setUint16(22, channels, true); v.setUint32(24, sr, true);
  v.setUint32(28, sr * channels * 2, true); v.setUint16(32, channels * 2, true); v.setUint16(34, 16, true);
  w(36, 'data'); v.setUint32(40, n * 2, true);
  const out = new Int16Array(buf, 44, n);
  // TPDF dither: a 16 bitre kerekítés zaja egyenletes, nem torzít
  for (let i = 0; i < n; i++) {
    let s = inter[i] * 32767 + (Math.random() - Math.random());
    s = s > 32767 ? 32767 : s < -32768 ? -32768 : s;
    out[i] = Math.round(s);
  }
  return new Uint8Array(buf);
}
function interleave(ab) {
  const L = ab.getChannelData(0), R = ab.numberOfChannels > 1 ? ab.getChannelData(1) : L;
  const out = new Float32Array(L.length * 2);
  for (let i = 0; i < L.length; i++) { out[2 * i] = L[i]; out[2 * i + 1] = R[i]; }
  return out;
}

/* ================= saját adatok, ACL ================= */
let ME = null;      // { name, sk, pk, server, quality, prec, shifts }
let INDEX = [];     // [{ id, token, role, acl, title, updated, revoked, invites, have:{fájl:sha} }]
let INFO = {};
let saveIndexT = 0;
function saveIndex() { clearTimeout(saveIndexT); saveIndexT = setTimeout(() => store.set('index', JSON.stringify(INDEX)).catch(e => toast('Mentés sikertelen: ' + e, 'bad')), 250); }
function saveMe() { store.set('me', JSON.stringify(ME)).catch(() => {}); }
function ownerKeys() {
  if (!ME.sk) { const kp = nacl.sign.keyPair(); ME.sk = b64(kp.secretKey); ME.pk = b64url(kp.publicKey); saveMe(); }
  return { sk: unb64(ME.sk), pk: ME.pk };
}
function aclBody(acl) { return safeJSON(acl?.body) || { v: 0, members: [] }; }
function verifyAcl(id, acl) {
  try {
    const pk = unb64url(id.split('.')[0]);
    const body = aclBody(acl);
    return body.note === id && nacl.sign.detached.verify(enc.encode(acl.body), unb64(acl.sig), pk) ? body : null;
  } catch { return null; }
}
function signAcl(body) {
  const { sk } = ownerKeys();
  const s = JSON.stringify(body);
  return { body: s, sig: b64(nacl.sign.detached(enc.encode(s), sk)) };
}
function updateAcl(entry, fn) {
  const body = aclBody(entry.acl);
  fn(body);
  body.v = (body.v || 0) + 1;
  entry.acl = signAcl(body);
  saveIndex();
  net.send({ t: 'n_acl', note: entry.id, acl: entry.acl });
  return body;
}
const isProjectId = id => /^[A-Za-z0-9_-]{43}\.sp[A-Za-z0-9_-]{12}$/.test(id);

/* ================= projekt dokumentumok (Yjs) ================= */
// meta: title, bpm, bpmConf, beat, key {tonic,minor}, keyConf, keyCands, dur, model, quality, created, splitBy
// files: fájlnév → { size, sha, kind: 'original'|'stem', stem, by }
const docs = new Map(); // id → { doc, joined, saveT }
function meta(id) { return docs.get(id)?.doc.getMap('meta'); }
function files(id) { return docs.get(id)?.doc.getMap('files'); }
function openDoc(entry, stateB64) {
  if (docs.has(entry.id)) return docs.get(entry.id);
  const doc = new Y.Doc();
  if (stateB64) { try { Y.applyUpdate(doc, unb64(stateB64), 'load'); } catch (e) { console.warn(e); } }
  const d = { doc, joined: false, saveT: 0 };
  docs.set(entry.id, d);
  doc.on('update', (u, origin) => {
    if (origin !== 'load') {
      clearTimeout(d.saveT);
      d.saveT = setTimeout(() => store.set('doc_' + entry.id, b64(Y.encodeStateAsUpdate(doc))).catch(e => toast('Mentés sikertelen: ' + e, 'bad')), 400);
      entry.updated = Date.now();
      saveIndex();
    }
    if (origin !== 'remote' && origin !== 'load' && d.joined) net.send({ t: 'n_up', note: entry.id, u: b64(u) });
  });
  doc.getMap('meta').observe(() => {
    const t = doc.getMap('meta').get('title') || '';
    if (entry.title !== t) { entry.title = t; saveIndex(); }
    scheduleList();
    if (entry.id === ACTIVE) renderFacts();
  });
  doc.getMap('files').observe(() => {
    scheduleList();
    xfer.check(entry);
    if (entry.id === ACTIVE) renderProject();
  });
  return d;
}

/* ================= hálózat ================= */
let MYCONN = null;
const net = (() => {
  let ws = null, retry = 0, timer = 0;
  const queue = [];
  const url = () => (ME?.server || DEFAULT_SERVER).trim();
  function connect() {
    clearTimeout(timer);
    try { ws = new WebSocket(url()); } catch { schedule(); return; }
    setPill('busy', 'Kapcsolódás…');
    ws.onopen = () => {
      retry = 0;
      setPill('ok', 'Megosztás elérhető');
      for (const e of INDEX) if (!e.revoked) join(e);
      while (queue.length) ws.send(queue.shift());
    };
    ws.onmessage = ev => { const m = safeJSON(ev.data); if (m && m.t) onMessage(m); };
    ws.onclose = () => {
      for (const [, d] of docs) d.joined = false;
      xfer.allGone();
      setPill('bad', 'Offline – a projektjeid helyben megvannak');
      schedule();
    };
    ws.onerror = () => {};
  }
  function schedule() { clearTimeout(timer); timer = setTimeout(connect, Math.min(15000, 800 * 2 ** retry++)); }
  function send(m, queueIfClosed) {
    const s = JSON.stringify(m);
    if (ws && ws.readyState === 1) { ws.send(s); return true; }
    if (queueIfClosed) queue.push(s);
    return false;
  }
  function join(e) { send({ t: 'n_join', note: e.id, token: e.token, acl: e.acl }); }
  function reconnect() { try { ws && ws.close(); } catch {} retry = 0; connect(); }
  addEventListener('online', () => { if (!ws || ws.readyState > 1) reconnect(); });
  return { connect, send, join, reconnect, get open() { return ws && ws.readyState === 1; }, get buffered() { return ws ? ws.bufferedAmount : 0; } };
})();
const rel = (id, d, to) => net.send(to != null ? { t: 'n_rel', note: id, to, d } : { t: 'n_rel', note: id, d });

function onMessage(m) {
  const entry = INDEX.find(e => e.id === m.note);
  const d = m.note ? docs.get(m.note) : null;
  switch (m.t) {
    case 'n_joined': {
      if (!entry || !d) return;
      if (m.me != null) MYCONN = m.me;
      const sb = verifyAcl(entry.id, m.acl), mine = aclBody(entry.acl);
      if (sb && sb.v > (mine.v || 0)) { entry.acl = m.acl; saveIndex(); }
      const tmp = new Y.Doc();
      for (const u of m.log || []) { try { const b = unb64(u); Y.applyUpdate(tmp, b); Y.applyUpdate(d.doc, b, 'remote'); } catch (e) { console.warn(e); } }
      d.joined = true;
      const diff = Y.encodeStateAsUpdate(d.doc, Y.encodeStateVector(tmp));
      if (diff.length > 2) net.send({ t: 'n_up', note: entry.id, u: b64(diff) });
      if ((m.log || []).length > 40 && m.seq > 0) net.send({ t: 'n_compact', note: entry.id, upto: m.seq, u: b64(Y.encodeStateAsUpdate(d.doc)) });
      if (entry.role === 'owner') {
        const members = new Set(aclBody(entry.acl).members.map(x => x.h));
        entry.invites = (entry.invites || []).filter(i => members.has(i.h) && Date.now() - i.created < 30 * 864e5);
        for (const i of entry.invites) net.send({ t: 'n_invite', note: entry.id, token: i.token, code: i.code });
      }
      xfer.hello(entry);
      if (entry.id === ACTIVE) renderShare();
      break;
    }
    case 'n_up':
      if (d) try { Y.applyUpdate(d.doc, unb64(m.u), 'remote'); } catch (e) { console.warn(e); }
      break;
    case 'n_compact_req':
      if (d && d.joined) net.send({ t: 'n_compact', note: m.note, upto: m.seq, u: b64(Y.encodeStateAsUpdate(d.doc)) });
      break;
    case 'n_rel':
      if (entry && d && !entry.revoked && m.d) xfer.onRel(entry, m.from, m.d);
      break;
    case 'n_acl': {
      if (!entry) return;
      const sb = verifyAcl(entry.id, m.acl);
      if (sb && sb.v > (aclBody(entry.acl).v || 0)) { entry.acl = m.acl; saveIndex(); if (entry.id === ACTIVE) renderShare(); scheduleList(); }
      break;
    }
    case 'n_err': {
      if (m.code === 'badcode') { joinBusy(false); toast('Ismeretlen vagy már felhasznált meghívókód', 'bad'); return; }
      if (!entry) return;
      if (m.code === 'revoked') {
        const sb = m.acl && verifyAcl(entry.id, m.acl);
        if (!sb || sb.v < (aclBody(entry.acl).v || 0)) return;
        entry.acl = m.acl;
        if (d) d.joined = false;
        xfer.dropProject(entry.id);
        if (!entry.revoked) { entry.revoked = true; saveIndex(); toast(`„${entry.title || 'Névtelen projekt'}” – a hozzáférésedet visszavonták`, 'bad'); }
        scheduleList();
        if (entry.id === ACTIVE) renderProject();
      } else if (m.code === 'noinvite') toast('A meghívó nem jött létre, próbáld újra', 'bad');
      break;
    }
    case 'n_invited': {
      if (!entry) return;
      const i = (entry.invites || []).find(x => x.h === m.h);
      if (i) { i.code = m.code; saveIndex(); }
      if (entry.id === ACTIVE && SHOW_INVITE === m.h) $('#invCode').textContent = m.code;
      break;
    }
    case 'n_accepted': {
      if (!entry || entry.role !== 'owner') return;
      const name = (m.name || '').trim() || 'Meghívott';
      entry.invites = (entry.invites || []).filter(i => i.h !== m.h);
      updateAcl(entry, b => { const x = b.members.find(x => x.h === m.h); if (x) { x.name = name; x.pending = false; x.joined = Date.now(); } });
      toast(`${name} elfogadta a meghívót – most kapja meg a sávokat`, 'ok');
      if (entry.id === ACTIVE) { renderShare(); if (SHOW_INVITE === m.h) { SHOW_INVITE = null; $('#inviteOut').classList.add('hidden'); } }
      break;
    }
    case 'n_redeemed': {
      const body = verifyAcl(m.note, m.acl);
      joinBusy(false);
      if (!body || !isProjectId(m.note)) { toast(body ? 'Ez a kód nem Splitter-projekthez tartozik (talán egy Notes jegyzethez?)' : 'A meghívó érvénytelen', 'bad'); return; }
      closeModal($('#joinModal'));
      let e = INDEX.find(x => x.id === m.note);
      if (e) { e.token = m.token; e.acl = m.acl; e.revoked = false; }
      else { e = { id: m.note, token: m.token, role: 'edit', acl: m.acl, title: '', updated: Date.now(), revoked: false, invites: [], have: {} }; INDEX.push(e); }
      saveIndex();
      openDoc(e, null);
      net.join(e);
      select(e.id);
      toast('Csatlakoztál a projekthez – a sávok érkeznek', 'ok');
      break;
    }
  }
}

/* ================= fájlátvitel (gépről gépre WebRTC-vel, tartalékként a szerveren át) ================= */
const xfer = (() => {
  const RELAY_CH = 192 * 1024, DC_CH = 64 * 1024, WINDOW = 6;
  const peers = new Map();   // projekt → Map(kapcsolat → { name, have:{f:sha}, pc, dc, dcOpen, waiters })
  const jobs = new Map();    // projekt → { f, sha, size, peer, off, via, last, writing }
  const serving = new Map(); // `${projekt}|${peer}|${f}` → { acked, cancel }
  const ICE = [{ urls: 'stun:stun.l.google.com:19302' }, { urls: 'stun:stun.cloudflare.com:3478' }];
  const P = id => { if (!peers.has(id)) peers.set(id, new Map()); return peers.get(id); };

  function myHave(entry) {
    const fm = files(entry.id), out = {};
    if (!fm) return out;
    for (const [f, info] of fm.entries()) if (entry.have?.[f] && entry.have[f] === info.sha) out[f] = info.sha;
    return out;
  }
  function hello(entry, to, re = false) {
    if (!docs.get(entry.id)?.joined) return;
    rel(entry.id, { k: 'hello', name: ME.name, have: myHave(entry), re }, to);
  }
  function missing(entry) {
    const fm = files(entry.id); if (!fm) return [];
    const out = [];
    for (const [f, info] of fm.entries()) if (info && info.sha && entry.have?.[f] !== info.sha) out.push({ f, ...info });
    // az eredeti és az ének előre (azzal már lehet kezdeni valamit)
    const rank = x => x.kind === 'original' ? 0 : STEM_ORDER.indexOf(x.stem) + 1;
    return out.sort((a, b) => rank(a) - rank(b));
  }
  function setBox() {
    const e = INDEX.find(x => x.id === ACTIVE);
    const box = $('#xferBox');
    if (!e) return box.classList.add('hidden');
    const miss = missing(e), job = jobs.get(e.id);
    if (!miss.length || RUN?.id === e.id) { box.classList.add('hidden'); return; }
    box.classList.remove('hidden');
    const total = miss.reduce((a, x) => a + (x.size || 0), 0);
    const done = job ? job.off : 0;
    if (job) {
      const p = peers.get(e.id)?.get(job.peer);
      $('#xferTitle').textContent = `Érkezik: ${STEMS[job.stem]?.label || job.f} (${miss.length} fájl van hátra)`;
      $('#xferSub').textContent = `${p?.name || 'A barátod'} gépéről · ${job.via === 'p2p' ? 'közvetlen kapcsolat' : 'a szerveren át'} · ${fmtMB(done)} / ${fmtMB(job.size)}`;
      $('#xferBar').style.width = (job.size ? 100 * done / job.size : 0) + '%';
    } else {
      const anyPeer = [...(peers.get(e.id)?.values() || [])].some(p => miss.some(x => p.have[x.f] === x.sha));
      $('#xferTitle').textContent = `${miss.length} fájl hiányzik erről a gépről (${fmtMB(total)})`;
      $('#xferSub').textContent = anyPeer ? 'Indul az átvitel…' : 'Akkor jönnek át, amikor a barátod GlassHubja is fut (internetkapcsolattal).';
      $('#xferBar').style.width = '0%';
    }
  }
  function check(entry) {
    if (entry.revoked || jobs.has(entry.id) || RUN?.id === entry.id) { if (entry.id === ACTIVE) setBox(); return; }
    const miss = missing(entry);
    const ps = peers.get(entry.id);
    if (miss.length && ps) {
      for (const x of miss) {
        // közvetlen kapcsolattal rendelkező társ előnyben
        const cands = [...ps.entries()].filter(([, p]) => p.have[x.f] === x.sha).sort((a, b) => (b[1].dcOpen ? 1 : 0) - (a[1].dcOpen ? 1 : 0));
        if (cands.length) { start(entry, x, cands[0][0]); break; }
      }
    }
    if (entry.id === ACTIVE) setBox();
  }
  async function start(entry, x, peerId) {
    const p = P(entry.id).get(peerId);
    const job = { f: x.f, sha: x.sha, size: x.size, stem: x.stem || x.kind, peer: peerId, off: 0, via: 'relay', last: Date.now(), q: Promise.resolve(), tmp: `${pdir(entry.id)}/${x.f}.part` };
    jobs.set(entry.id, job);
    setBox();
    // közvetlen kapcsolat kiépítése (legfeljebb ~6 mp-ig várunk rá)
    if (!p.dcOpen && window.RTCPeerConnection) { rtcEnsure(entry.id, peerId); await waitDc(p, 6000); }
    if (jobs.get(entry.id) !== job) return;
    job.via = p.dcOpen ? 'p2p' : 'relay';
    job.last = Date.now();
    const req = { k: 'get', f: x.f, sha: x.sha, off: 0 };
    if (p.dcOpen) p.dc.send(JSON.stringify(req)); else rel(entry.id, req, peerId);
    setBox();
  }
  function waitDc(p, ms) {
    if (p.dcOpen) return Promise.resolve(true);
    return new Promise(res => { const t = setTimeout(() => res(false), ms); (p.waiters ||= []).push(() => { clearTimeout(t); res(true); }); });
  }
  function fail(entry, why) {
    const job = jobs.get(entry.id); if (!job) return;
    jobs.delete(entry.id);
    console.warn('átvitel megszakadt:', why);
    setTimeout(() => check(entry), 3000);
    setBox();
  }
  // bejövő darab (bármelyik csatornáról)
  function onChunk(entry, from, h, bytes, viaDc) {
    const job = jobs.get(entry.id);
    if (!job || job.f !== h.f || job.sha !== h.sha || job.peer !== from) return;
    if (h.off !== job.off) return; // sorrenden kívüli (újrakérés után): eldobjuk
    job.off += bytes.length;
    job.last = Date.now();
    const off = h.off;
    job.q = job.q.then(() => fsx.write(job.tmp, bytes, off)).then(() => {
      if (!viaDc) rel(entry.id, { k: 'ack', f: h.f, off: off + bytes.length }, from);
    }).catch(e => fail(entry, e));
    if (entry.id === ACTIVE) setBox();
    if (h.last || job.off >= job.size) {
      job.q.then(async () => {
        const sha = await fsx.sha(job.tmp);
        if (sha !== job.sha) { await fsx.del(job.tmp).catch(() => {}); return fail(entry, 'ellenőrzőösszeg'); }
        await fsx.rename(job.tmp, `${pdir(entry.id)}/${job.f}`);
        (entry.have ||= {})[job.f] = job.sha;
        saveIndex();
        jobs.delete(entry.id);
        hello(entry);
        scheduleList();
        if (entry.id === ACTIVE) { renderProject(); if (!missing(entry).length) toast('Minden sáv megérkezett', 'ok'); }
        check(entry);
      }).catch(e => fail(entry, e));
    }
  }
  // küldés egy társnak
  async function serve(entry, from, req, dc) {
    const info = files(entry.id)?.get(req.f);
    if (!info || entry.have?.[req.f] !== req.sha || info.sha !== req.sha) { const n = { k: 'nope', f: req.f }; dc ? dc.send(JSON.stringify(n)) : rel(entry.id, n, from); return; }
    const key = `${entry.id}|${from}|${req.f}`;
    serving.get(key)?.cancel();
    const st = { acked: req.off || 0, cancelled: false, cancel() { this.cancelled = true; } };
    serving.set(key, st);
    const path = `${pdir(entry.id)}/${req.f}`;
    const CH = dc ? DC_CH : RELAY_CH;
    let off = req.off || 0;
    try {
      while (off < info.size && !st.cancelled) {
        if (dc) {
          if (dc.readyState !== 'open') throw new Error('a kapcsolat megszakadt');
          while (dc.bufferedAmount > 4 << 20 && !st.cancelled) await new Promise(r => { dc.onbufferedamountlow = r; setTimeout(r, 200); });
        } else {
          const t0 = Date.now();
          while (off - st.acked >= WINDOW * CH && !st.cancelled) {
            if (Date.now() - t0 > 30000) throw new Error('nem érkezik visszaigazolás');
            await sleep(15);
          }
          while (net.buffered > 2 << 20) await sleep(20);
        }
        const len = Math.min(dc ? 1 << 20 : CH, info.size - off);
        const data = await fsx.read(path, off, len);
        if (!data.length) throw new Error('olvasási hiba');
        for (let o = 0; o < data.length && !st.cancelled; o += CH) {
          const part = data.subarray(o, Math.min(data.length, o + CH));
          const h = { k: 'c', f: req.f, sha: req.sha, off: off + o, last: off + o + part.length >= info.size };
          if (dc) {
            const hb = enc.encode(JSON.stringify(h)), frame = new Uint8Array(4 + hb.length + part.length);
            new DataView(frame.buffer).setUint32(0, hb.length);
            frame.set(hb, 4); frame.set(part, 4 + hb.length);
            dc.send(frame);
          } else rel(entry.id, { ...h, b: b64(part) }, from);
        }
        off += data.length;
      }
    } catch (e) { console.warn('küldés megszakadt:', e); }
    finally { if (serving.get(key) === st) serving.delete(key); }
  }
  // WebRTC: a kisebb kapcsolat-azonosítójú fél kezdeményez, a másik kérheti
  function rtcEnsure(id, peerId) {
    const p = P(id).get(peerId); if (!p || p.pc) return;
    if (MYCONN != null && MYCONN > peerId) { rel(id, { k: 'rtc?' }, peerId); return; }
    const pc = mkPc(id, peerId, p);
    attachDc(id, peerId, p, pc.createDataChannel('f', { ordered: true }));
    pc.createOffer().then(o => pc.setLocalDescription(o)).then(() => rel(id, { k: 'sdp', sdp: pc.localDescription }, peerId)).catch(e => console.warn(e));
  }
  function mkPc(id, peerId, p) {
    const pc = new RTCPeerConnection({ iceServers: ICE });
    p.pc = pc;
    pc.onicecandidate = e => { if (e.candidate) rel(id, { k: 'ice', c: e.candidate }, peerId); };
    pc.ondatachannel = e => attachDc(id, peerId, p, e.channel);
    pc.onconnectionstatechange = () => { if (['failed', 'closed'].includes(pc.connectionState)) closePeer(p); };
    return pc;
  }
  function closePeer(p) {
    try { p.dc?.close(); } catch {}
    try { p.pc?.close(); } catch {}
    p.pc = null; p.dc = null; p.dcOpen = false;
  }
  function attachDc(id, peerId, p, dc) {
    dc.binaryType = 'arraybuffer';
    dc.bufferedAmountLowThreshold = 1 << 20;
    p.dc = dc;
    dc.onopen = () => { p.dcOpen = true; (p.waiters || []).splice(0).forEach(f => f()); };
    dc.onclose = () => { p.dcOpen = false; const job = jobs.get(id); if (job && job.peer === peerId && job.via === 'p2p') { const e = INDEX.find(x => x.id === id); e && fail(e, 'p2p bezárult'); } };
    dc.onmessage = ev => {
      const entry = INDEX.find(x => x.id === id); if (!entry) return;
      if (typeof ev.data === 'string') { const m = safeJSON(ev.data); if (m) handle(entry, peerId, m, dc); return; }
      const u8 = new Uint8Array(ev.data), hl = new DataView(ev.data).getUint32(0);
      const h = safeJSON(dec.decode(u8.subarray(4, 4 + hl)));
      if (h) onChunk(entry, peerId, h, u8.subarray(4 + hl), true);
    };
  }
  function handle(entry, from, d, dc) {
    const ps = P(entry.id);
    switch (d.k) {
      case 'hello': {
        const p = ps.get(from) || {};
        p.name = String(d.name || 'Barátod').slice(0, 40); p.have = d.have && typeof d.have === 'object' ? d.have : {};
        ps.set(from, p);
        if (!d.re) hello(entry, from, true);
        if (entry.id === ACTIVE) renderPresence();
        check(entry);
        break;
      }
      case 'bye': {
        const p = ps.get(from); if (p) closePeer(p);
        ps.delete(from);
        const job = jobs.get(entry.id); if (job && job.peer === from) fail(entry, 'a társ kilépett');
        if (entry.id === ACTIVE) renderPresence();
        break;
      }
      case 'get': serve(entry, from, d, dc); break;
      case 'ack': { const st = serving.get(`${entry.id}|${from}|${d.f}`); if (st && d.off > st.acked) st.acked = d.off; break; }
      case 'nope': { const job = jobs.get(entry.id); if (job && job.peer === from && job.f === d.f) { const p = ps.get(from); if (p) delete p.have[d.f]; fail(entry, 'nincs meg neki'); } break; }
      case 'c': if (d.b) onChunk(entry, from, d, unb64(d.b), false); break;
      case 'rtc?': { const p = ps.get(from); if (p && !p.pc) { const pc = mkPc(entry.id, from, p); attachDc(entry.id, from, p, pc.createDataChannel('f', { ordered: true })); pc.createOffer().then(o => pc.setLocalDescription(o)).then(() => rel(entry.id, { k: 'sdp', sdp: pc.localDescription }, from)).catch(() => {}); } break; }
      case 'sdp': {
        const p = ps.get(from) || (ps.set(from, { name: 'Barátod', have: {} }), ps.get(from));
        if (!d.sdp || !d.sdp.type) return;
        if (d.sdp.type === 'offer') {
          if (p.pc) closePeer(p);
          const pc = mkPc(entry.id, from, p);
          pc.setRemoteDescription(d.sdp).then(() => pc.createAnswer()).then(a => pc.setLocalDescription(a)).then(() => rel(entry.id, { k: 'sdp', sdp: pc.localDescription }, from)).catch(e => console.warn(e));
        } else if (p.pc) p.pc.setRemoteDescription(d.sdp).catch(e => console.warn(e));
        break;
      }
      case 'ice': { const p = ps.get(from); if (p?.pc && d.c) p.pc.addIceCandidate(d.c).catch(() => {}); break; }
    }
  }
  // elakadt átvitel figyelése
  setInterval(() => {
    for (const [id, job] of jobs) {
      if (Date.now() - job.last > 25000) { const e = INDEX.find(x => x.id === id); if (e) fail(e, 'időtúllépés'); }
    }
  }, 5000);
  return {
    hello, check, missing, setBox,
    onRel: (entry, from, d) => handle(entry, from, d, null),
    allGone() { for (const ps of peers.values()) for (const p of ps.values()) closePeer(p); peers.clear(); jobs.clear(); for (const s of serving.values()) s.cancel(); serving.clear(); renderPresence(); setBox(); },
    dropProject(id) { rel(id, { k: 'bye' }); const ps = peers.get(id); if (ps) for (const p of ps.values()) closePeer(p); peers.delete(id); jobs.delete(id); },
    peers: id => [...(peers.get(id)?.values() || [])],
    busy: id => jobs.has(id),
  };
})();

/* ================= állapotjelzők ================= */
function setPill(kind, text) {
  const p = $('#syncPill');
  p.className = 'server-pill ' + kind;
  p.querySelector('span').textContent = text;
}

/* ================= videokártya ================= */
let GPU = { ok: false, name: '', f16: false };
async function detectGpu() {
  try {
    if (!navigator.gpu) throw 0;
    const a = await navigator.gpu.requestAdapter({ powerPreference: 'high-performance' });
    if (!a) throw 0;
    const i = a.info || (a.requestAdapterInfo ? await a.requestAdapterInfo() : {});
    GPU = { ok: true, name: [i.vendor, i.description || i.architecture || i.device].filter(Boolean).join(' · ') || 'WebGPU', f16: a.features.has('shader-f16') };
  } catch { GPU = { ok: false, name: '', f16: false }; }
  const txt = GPU.ok
    ? `<i></i>Videokártyás gyorsítás bekapcsolva${GPU.name ? ' (' + esc(GPU.name) + ')' : ''}`
    : '<i></i>Nincs elérhető videokártyás gyorsítás (WebGPU) – csak a Gyors mód működik, a processzoron';
  for (const el of [$('#gpuLine'), $('#gpuLine2')]) { el.className = el.className.replace(/\b(ok|warn)\b/g, '').trim() + ' ' + (GPU.ok ? 'ok' : 'warn'); el.innerHTML = txt; }
}

/* ================= modellek ================= */
let MODELS = {};
async function refreshModels() { try { MODELS = await invoke('models'); } catch { MODELS = {}; } renderModels(); }
const modelKey = (m, prec) => `${m}_${prec}`;
const defPrec = m => (m === KARAOKE ? 'fp16' : m === 'htdemucs' ? 'fp32' : (ME.prec || 'fp32'));
const leadBackOn = q => ME.leadBack !== false && GPU.ok && q !== 'fast';
function renderModels() {
  $('#models').innerHTML = Object.entries(MODEL_INFO).map(([m, info]) => {
    const rows = Object.keys(MODEL_ARTIFACTS[m]).map(p => {
      const k = modelKey(m, p), have = MODELS[k] === MODEL_ARTIFACTS[m][p].sizeBytes;
      return have ? `<span class="st ok">${p === 'fp32' ? 'Maximális' : 'Kímélő'} · ${fmtMB(MODELS[k])}</span><button class="icon-btn" data-del="${k}" title="Törlés (helyet szabadít fel)"><svg viewBox="0 0 24 24"><path d="M4 7h16M10 11v6M14 11v6M6 7l1 13h10l1-13M9 7V4h6v3"/></svg></button>` : '';
    }).join('');
    return `<div class="model"><div class="mm"><b>${info.name}</b><small>${info.desc}</small></div>${rows || `<span class="st no">Nincs letöltve · ${fmtMB(MODEL_ARTIFACTS[m][defPrec(m)].sizeBytes)}</span>`}</div>`;
  }).join('');
  $('#models').querySelectorAll('[data-del]').forEach(b => b.onclick = async () => {
    if (!await confirmBox('Modell törlése', 'A modell lekerül a gépről. A következő bontásnál újra letölti a program.', 'Törlés')) return;
    await invoke('model_del', { name: b.dataset.del }).catch(e => toast(String(e), 'bad'));
    refreshModels();
  });
}
async function ensureModel(m, prec, onProg) {
  const k = modelKey(m, prec), art = MODEL_ARTIFACTS[m][prec];
  if (MODELS[k] === art.sizeBytes) return;
  const un = await TAURI.event.listen('p-dl', ev => { if (ev.payload?.name === k) onProg(ev.payload.got, ev.payload.total, ev.payload.verify); });
  try { await invoke('model_get', { name: k, url: art.url, size: art.sizeBytes, sha: art.sha256 }); }
  finally { un(); }
  await refreshModels();
}

/* ================= sávbontás ================= */
let RUN = null; // { id, abort, stage, pct }
const analysisWorker = (() => {
  let w = null, seq = 0; const pend = new Map();
  return job => new Promise((res, rej) => {
    if (!w) {
      w = new Worker(new URL('./analysis-worker.js', import.meta.url), { type: 'module' });
      w.onmessage = e => { const p = pend.get(e.data.id); if (!p) return; pend.delete(e.data.id); e.data.error ? p.rej(new Error(e.data.error)) : p.res(e.data.result); };
      w.onerror = e => { for (const p of pend.values()) p.rej(new Error(e.message || 'elemzési hiba')); pend.clear(); w = null; };
    }
    const id = ++seq; pend.set(id, { res, rej });
    w.postMessage({ id, ...job }, Object.values(job).filter(v => v && v.buffer instanceof ArrayBuffer).map(v => v.buffer));
  });
})();

async function decodeFile(path) {
  const buf = await fsx.fetch(path);
  const ctx = new OfflineAudioContext(2, SR, SR);
  let ab = await ctx.decodeAudioData(buf);
  if (ab.numberOfChannels !== 2) {
    const st = new AudioBuffer({ numberOfChannels: 2, length: ab.length, sampleRate: SR });
    st.copyToChannel(ab.getChannelData(0), 0); st.copyToChannel(ab.getChannelData(ab.numberOfChannels > 1 ? 1 : 0), 1);
    ab = st;
  }
  return ab;
}

function setRun(stage, pct, info) {
  if (!RUN) return;
  if (stage != null) RUN.stage = stage;
  if (pct != null) RUN.pct = Math.max(0, Math.min(100, pct));
  if (info != null) RUN.info = info;
  if (RUN.id === ACTIVE) {
    $('#runStage').textContent = RUN.stage;
    $('#runPct').textContent = Math.floor(RUN.pct) + '%';
    $('#runBar').style.width = RUN.pct + '%';
    $('#runInfo').textContent = RUN.info || '';
    $('#runSteps').innerHTML = RUN.steps.map((s, i) => `<span class="${i < RUN.step ? 'done' : i === RUN.step ? 'on' : ''}">${s}</span>`).join('');
  }
  scheduleList();
}

// mode: 'full' (teljes bontás) vagy 'voc' (csak a meglévő ének sáv szétválasztása fő- és háttérvokálra)
async function startSplit(entry, quality, mode = 'full') {
  if (RUN) { toast('Már fut egy bontás – várd meg, vagy szakítsd meg', 'bad'); return; }
  const fm = files(entry.id), mm = meta(entry.id);
  const orig = [...fm.entries()].find(([, v]) => v.kind === 'original');
  const vocF = [...fm.entries()].find(([, v]) => v.kind === 'stem' && v.stem === 'vocals');
  if (mode === 'full' && (!orig || entry.have?.[orig[0]] !== orig[1].sha)) { toast('Az eredeti dal még nincs meg ezen a gépen', 'bad'); return; }
  if (mode === 'voc' && (!vocF || entry.have?.[vocF[0]] !== vocF[1].sha)) { toast('Ehhez a projektnek kell egy ének sáv', 'bad'); return; }
  const Q = mode === 'voc' ? { label: mm.get('quality') && QUALITY[mm.get('quality')]?.label || 'Stúdió', models: [], gpu: true } : QUALITY[quality];
  const leadBack = mode === 'voc' || leadBackOn(quality);
  if ((Q.gpu || leadBack) && !GPU.ok) { toast('Ehhez videokártyás gyorsítás (WebGPU) kell', 'bad'); return; }
  let prec = quality === 'fast' ? 'fp32' : (ME.prec || 'fp32');
  const shifts = Math.max(1, Math.min(3, +ME.shifts || 1));
  // menetek: [modell, pontosság, súly a folyamatjelzőn]
  const precOf = m => (m === KARAOKE ? 'fp16' : m === 'htdemucs' ? 'fp32' : prec);
  const passes = [...Q.models, ...(leadBack ? [KARAOKE] : [])];
  const PW = { bs_roformer_sw: 50, melband_roformer_kim: 24, htdemucs: 60, [KARAOKE]: 20 };
  const totalW = passes.reduce((a, m) => a + PW[m], 0);
  const steps = ['Modell', ...(mode === 'full' ? ['Sávbontás'] : []), ...(Q.models.length > 1 ? ['Ének finomítása'] : []), ...(leadBack ? ['Fő/háttérvokál'] : []), 'Mentés', ...(mode === 'full' ? ['Hangnem és tempó'] : [])];
  const abort = new AbortController();
  RUN = { id: entry.id, abort, stage: 'Előkészítés…', pct: 0, steps, step: 0, info: '' };
  mixer.stop();
  renderProject();
  const DL = 8, SAVE = 6, AN = mode === 'full' ? 5 : 0, SEP = 100 - DL - SAVE - AN;
  const t0 = performance.now();
  let sep = null;
  const checkAbort = () => { if (abort.signal.aborted) throw new DOMException('megszakítva', 'AbortError'); };
  try {
    // 1) modellek letöltése (egyszer)
    for (let i = 0; i < passes.length; i++) {
      const m = passes[i], p = precOf(m);
      if (MODELS[modelKey(m, p)] !== MODEL_ARTIFACTS[m][p].sizeBytes) {
        await ensureModel(m, p, (got, total, verify) => setRun(verify ? `Modell ellenőrzése: ${MODEL_INFO[m].name}` : `Modell letöltése: ${MODEL_INFO[m].name}`, DL * (i + got / total) / passes.length, `${fmtMB(got)} / ${fmtMB(total)} · csak az első alkalommal`));
      }
      checkAbort();
    }
    RUN.step = 1;
    setRun('Hang beolvasása…', DL, '');
    const load = async (m, p) => {
      setRun(`Betöltés a ${GPU.ok && m !== 'htdemucs' ? 'videokártyára' : 'memóriába'}: ${MODEL_INFO[m].name}`, null, 'ez eltarthat fél percig');
      return Separator.load(m, {
        backend: GPU.ok ? 'webgpu' : 'wasm', precision: p, wasmPaths: ORT_BASE, cache: false, signal: abort.signal,
        modelUrl: fsx.url(`models/${modelKey(m, p)}.onnx`),
      });
    };
    let done = 0; // eddigi menetek súlya
    const run = async (m, audio, label) => {
      let p = precOf(m);
      try { sep = await load(m, p); }
      catch (e) {
        if (abort.signal.aborted || p !== 'fp32' || m === 'htdemucs') throw e;
        // kevés videomemória: a kímélő változattal próbáljuk
        console.warn(e);
        toast('A teljes pontosságú modell nem fért el a videokártyán – a kímélő változattal folytatom', '');
        prec = p = 'fp16';
        await ensureModel(m, p, (got, total) => setRun(`Modell letöltése: ${MODEL_INFO[m].name} (kímélő)`, null, `${fmtMB(got)} / ${fmtMB(total)}`));
        sep = await load(m, p);
      }
      const backend = sep.backend, tS = performance.now(), base = DL + SEP * done / totalW, w = SEP * PW[m] / totalW;
      setRun(label + '…', base, backend === 'webgpu' ? 'a videokártyán' : 'a processzoron (lassabb)');
      const r = await sep.separate(audio, {
        shifts, signal: abort.signal, onProgress: pr => {
          const el = (performance.now() - tS) / 1000, left = pr.fraction > 0.02 ? el / pr.fraction - el : 0;
          setRun(`${label}: ${pr.segIdx}. / ${pr.totalSegs} szakasz`, base + w * pr.fraction, left ? `még kb. ${fmtTime(left)} · ${backend === 'webgpu' ? 'videokártya' : 'processzor'}` : '');
        },
      });
      await sep.unload(); sep = null;
      done += PW[m];
      return r.stems;
    };
    let stems;
    if (mode === 'full') {
      const audio = await decodeFile(`${pdir(entry.id)}/${orig[0]}`);
      mm.set('dur', audio.duration);
      stems = await run(Q.models[0], audio, 'Sávbontás');
      RUN.step++;
      if (Q.models.length > 1) {
        const s2 = await run(Q.models[1], audio, 'Ének finomítása');
        // a tisztább ének lesz az ének sáv; ami a kettő közti különbség (áthallás), az az "egyéb" sávba kerül,
        // így a sávok összege továbbra is pontosan az eredeti dal
        const v1 = stems.vocals, v2 = s2.vocals, o = stems.other;
        for (let i = 0; i < v1.length; i++) { o[i] += v1[i] - v2[i]; v1[i] = v2[i]; }
        RUN.step++;
      }
    } else {
      const vb = await decodeFile(`${pdir(entry.id)}/${vocF[0]}`);
      stems = { vocals: interleave(vb) };
    }
    const vocalsAll = stems.vocals;
    if (leadBack && vocalsAll) {
      // fő- és háttérvokál: a karaoke modell a (már tiszta) ének sávból választja le a fővokált,
      // a maradék a háttérvokál – a kettő összege pontosan az ének sáv
      const n = vocalsAll.length / 2;
      const ab = new AudioBuffer({ numberOfChannels: 2, length: n, sampleRate: SR });
      const L = new Float32Array(n), R = new Float32Array(n);
      for (let i = 0; i < n; i++) { L[i] = vocalsAll[2 * i]; R[i] = vocalsAll[2 * i + 1]; }
      ab.copyToChannel(L, 0); ab.copyToChannel(R, 1);
      const ks = await run(KARAOKE, ab, 'Fő- és háttérvokál');
      const lead = ks[MODEL_CONFIGS[KARAOKE].modelSources[0]];
      const back = new Float32Array(vocalsAll.length);
      for (let i = 0; i < back.length; i++) back[i] = vocalsAll[i] - lead[i];
      stems.lead = lead; stems.backing = back;
      delete stems.vocals;
      RUN.step++;
    }
    // mentés
    const names = STEM_ORDER.filter(s => stems[s]);
    const dir = pdir(entry.id);
    const produced = {};
    for (let i = 0; i < names.length; i++) {
      const s = names[i];
      setRun(`Mentés: ${STEMS[s].label}`, DL + SEP + SAVE * i / names.length, '');
      const wav = encodeWav16(stems[s]);
      await fsx.write(`${dir}/${s}.wav`, wav);
      produced[s] = { size: wav.byteLength, sha: await fsx.sha(`${dir}/${s}.wav`) };
    }
    RUN.step++;
    // hangnem és tempó (csak teljes bontásnál)
    let an = null;
    if (mode === 'full') {
      setRun('Hangnem és tempó elemzése…', 100 - AN, '');
      const n = stems[names[0]].length / 2;
      const mono = (arrs, w) => { const out = new Float32Array(n); arrs.forEach((a, j) => { if (!a) return; const g = w ? w[j] : 1; for (let i = 0; i < n; i++) out[i] += (a[2 * i] + a[2 * i + 1]) * 0.5 * g; }); return out; };
      const drums = stems.drums ? mono([stems.drums]) : null;
      const harm = mono([stems.bass, stems.other, stems.guitar, stems.piano, vocalsAll], [0.6, 1, 1, 1, 0.5]);
      const bass = stems.bass ? mono([stems.bass]) : null;
      an = await analysisWorker({ drums, mix: drums ? null : mono([stems.other, vocalsAll]), harm, bass, sr: SR });
    }
    // a projekt frissítése (ez szinkronizálódik a barátodhoz is)
    const oldStems = [...fm.entries()].filter(([, v]) => v.kind === 'stem').map(([k, v]) => [k, v.stem]);
    docs.get(entry.id).doc.transact(() => {
      for (const [k, s] of oldStems) if (!produced[s] && (mode === 'full' || s === 'vocals')) fm.delete(k);
      for (const [s, v] of Object.entries(produced)) fm.set(`${s}.wav`, { ...v, kind: 'stem', stem: s, by: ME.name });
      if (an?.tempo?.bpm && !mm.get('bpmManual')) { mm.set('bpm', an.tempo.bpm); mm.set('bpmConf', an.tempo.confidence); mm.set('beat', an.tempo.beatOffset); mm.set('bpmCands', an.tempo.candidates); }
      if (an?.key && !mm.get('keyManual')) { mm.set('key', { tonic: an.key.tonic, minor: an.key.minor }); mm.set('keyConf', an.key.confidence); mm.set('keyCands', an.key.candidates.map(c => ({ tonic: c.tonic, minor: c.minor }))); }
      if (mode === 'full') {
        mm.set('model', `${Q.label} · ${prec === 'fp32' ? 'maximális' : 'kímélő'} pontosság${shifts > 1 ? ` · ${shifts} menet` : ''}${leadBack ? ' · fő/háttérvokál' : ''}`);
        mm.set('quality', quality);
      } else mm.set('model', (mm.get('model') || Q.label).replace(/ · fő\/háttérvokál$/, '') + ' · fő/háttérvokál');
      mm.set('splitBy', ME.name);
    });
    for (const [s, v] of Object.entries(produced)) (entry.have ||= {})[`${s}.wav`] = v.sha;
    if (leadBack) { fsx.del(`${dir}/vocals.wav`).catch(() => {}); delete entry.have['vocals.wav']; }
    saveIndex();
    xfer.hello(entry);
    toast(`Kész! ${names.length} sáv ${fmtTime((performance.now() - t0) / 1000)} alatt`, 'ok');
    RUN = null;
    renderProject();
  } catch (e) {
    const aborted = abort.signal.aborted || e?.name === 'AbortError';
    try { await sep?.unload(); } catch {}
    RUN = null;
    console.error(e);
    toast(aborted ? 'Bontás megszakítva' : 'A bontás nem sikerült: ' + friendlyErr(e), aborted ? '' : 'bad');
    renderProject();
  }
}
function friendlyErr(e) {
  const s = String(e?.message || e);
  if (/bad_alloc|out of memory|OOM|allocation/i.test(s)) return 'elfogyott a memória – próbáld a Kímélő pontosságot vagy a Gyors módot';
  if (/WebGPU/i.test(s)) return 'a videokártyás gyorsítás nem érhető el';
  if (/letöltési|HTTP|fetch/i.test(s)) return s + ' (van internet?)';
  return s.length > 160 ? s.slice(0, 160) + '…' : s;
}

/* ================= keverő ================= */
const mixer = (() => {
  let ctx = null, master = null, tracks = [], playing = false, startAt = 0, offset = 0, dur = 0, raf = 0, loadedFor = null, loadingFor = null;
  let metro = false, metroTimer = 0, nextBeat = 0;
  const state = new Map(); // projekt → { vol:{}, mute:{}, solo:{}, preset }
  const S = id => { if (!state.has(id)) state.set(id, { vol: {}, mute: { original: true }, solo: {}, preset: 'all' }); return state.get(id); };
  function ac() {
    if (!ctx) { ctx = new AudioContext({ latencyHint: 'playback' }); master = ctx.createGain(); master.gain.value = +$('#masterVol').value; master.connect(ctx.destination); }
    return ctx;
  }
  const pos = () => playing ? Math.min(dur, offset + ac().currentTime - startAt) : offset;
  function gainFor(id, name) {
    const st = S(id);
    const anySolo = Object.entries(st.solo).some(([k, v]) => v && tracks.some(t => t.name === k));
    if (anySolo) return st.solo[name] ? (st.vol[name] ?? 1) : 0;
    return st.mute[name] ? 0 : (st.vol[name] ?? 1);
  }
  function applyGains() {
    if (!loadedFor) return;
    for (const t of tracks) {
      const g = gainFor(loadedFor, t.name);
      if (t.gain) t.gain.gain.setTargetAtTime(g, ac().currentTime, 0.015);
      t.row?.classList.toggle('silent', g === 0);
      const st = S(loadedFor);
      t.row?.querySelector('.m')?.classList.toggle('on', !!st.mute[t.name]);
      t.row?.querySelector('.s')?.classList.toggle('on', !!st.solo[t.name]);
    }
    $$('#presets button').forEach(b => b.classList.toggle('on', b.dataset.p === S(loadedFor).preset));
  }
  function start() {
    const c = ac();
    if (c.state === 'suspended') c.resume();
    if (offset >= dur - 0.05) offset = 0;
    startAt = c.currentTime + 0.05;
    for (const t of tracks) {
      t.gain = c.createGain(); t.gain.gain.value = gainFor(loadedFor, t.name); t.gain.connect(master);
      t.src = c.createBufferSource(); t.src.buffer = t.buf; t.src.connect(t.gain);
      t.src.start(startAt, offset);
    }
    tracks[0] && (tracks[0].src.onended = () => { if (playing && pos() >= dur - 0.1) { stopSources(); playing = false; offset = 0; ui(); } });
    playing = true;
    if (metro) startMetro();
    ui(); loop();
  }
  function stopSources() {
    for (const t of tracks) { try { t.src?.stop(); } catch {} try { t.src?.disconnect(); t.gain?.disconnect(); } catch {} t.src = null; t.gain = null; }
    clearInterval(metroTimer);
  }
  function pause() { if (!playing) return; offset = pos(); stopSources(); playing = false; ui(); }
  function seek(t) { const was = playing; if (was) { stopSources(); playing = false; } offset = Math.max(0, Math.min(dur, t)); if (was) start(); else ui(); }
  function ui() {
    $('#playBtn').classList.toggle('on', playing);
    $('#tNow').textContent = fmtTime(pos());
    $('#tDur').textContent = fmtTime(dur);
    drawHead();
  }
  function drawHead() {
    const w = $('.tr-wave'), ph = $('#playhead');
    if (!w || !dur) { ph.style.display = 'none'; return; }
    ph.style.display = '';
    const tb = $('#tracks').getBoundingClientRect(), wb = w.getBoundingClientRect();
    ph.style.left = (wb.left - tb.left) + 'px';
    ph.style.transform = `translateX(${(pos() / dur) * wb.width}px)`;
  }
  function loop() { cancelAnimationFrame(raf); const f = () => { ui(); if (playing) raf = requestAnimationFrame(f); }; raf = requestAnimationFrame(f); }
  // metronóm: kattanások előre ütemezve (pontos, akadásmentes)
  function startMetro() {
    clearInterval(metroTimer);
    const id = loadedFor, bpm = +meta(id)?.get('bpm') || 0; if (!bpm || !playing) return;
    const per = 60 / bpm, beat0 = +meta(id)?.get('beat') || 0;
    const p = pos();
    let n = Math.ceil((p - beat0) / per);
    nextBeat = n;
    const tick = () => {
      if (!playing) return;
      const now = pos();
      while (beat0 + nextBeat * per < now + 0.15) {
        const t = beat0 + nextBeat * per;
        if (t >= now - 0.01) {
          const when = startAt + (t - offset), c = ac();
          const o = c.createOscillator(), g = c.createGain();
          o.frequency.value = nextBeat % 4 === 0 ? 1760 : 1175;
          g.gain.setValueAtTime(0.0001, when); g.gain.exponentialRampToValueAtTime(0.5, when + 0.002); g.gain.exponentialRampToValueAtTime(0.0001, when + 0.05);
          o.connect(g); g.connect(master); o.start(when); o.stop(when + 0.06);
        }
        nextBeat++;
      }
    };
    tick(); metroTimer = setInterval(tick, 40);
  }
  function peaks(buf, n) {
    const L = buf.getChannelData(0), R = buf.numberOfChannels > 1 ? buf.getChannelData(1) : L;
    const per = Math.max(1, Math.floor(L.length / n)), out = new Float32Array(n * 2);
    for (let i = 0; i < n; i++) {
      let mn = 0, mx = 0, rms = 0;
      const a = i * per, b = Math.min(L.length, a + per);
      for (let j = a; j < b; j += 4) { const v = (L[j] + R[j]) * 0.5; if (v < mn) mn = v; if (v > mx) mx = v; rms += v * v; }
      out[2 * i] = Math.max(-mn, mx); out[2 * i + 1] = Math.sqrt(rms / Math.max(1, (b - a) / 4));
    }
    return out;
  }
  function draw(t) {
    const cv = t.row.querySelector('canvas'), dpr = devicePixelRatio || 1;
    const w = cv.clientWidth, h = cv.clientHeight; if (!w) return;
    cv.width = w * dpr; cv.height = h * dpr;
    const g = cv.getContext('2d'); g.scale(dpr, dpr);
    const n = t.peaks.length / 2, mid = h / 2, col = STEMS[t.name]?.color || '#7c5cff';
    let gmax = 0.0001; for (let i = 0; i < n; i++) gmax = Math.max(gmax, t.peaks[2 * i]);
    const scale = Math.min(1 / gmax, 4) * (mid - 3);
    const grad = g.createLinearGradient(0, 0, 0, h);
    grad.addColorStop(0, col); grad.addColorStop(0.5, col + 'cc'); grad.addColorStop(1, col);
    for (let x = 0; x < w; x++) {
      const i = Math.floor(x / w * n);
      const pk = t.peaks[2 * i] * scale, rm = t.peaks[2 * i + 1] * scale;
      g.fillStyle = col + '55'; g.fillRect(x, mid - pk, 1, pk * 2 || 1);
      g.fillStyle = grad; g.fillRect(x, mid - rm, 1, rm * 2 || 1);
    }
  }
  function redraw() { tracks.forEach(t => t.peaks && draw(t)); drawHead(); }
  addEventListener('resize', () => { clearTimeout(redraw.t); redraw.t = setTimeout(redraw, 120); });

  async function load(entry) {
    const id = entry.id;
    const fm = files(id); if (!fm) return;
    const list = [...fm.entries()].filter(([f, v]) => entry.have?.[f] === v.sha);
    const stems = list.filter(([, v]) => v.kind === 'stem').sort((a, b) => STEM_ORDER.indexOf(a[1].stem) - STEM_ORDER.indexOf(b[1].stem));
    const orig = list.find(([, v]) => v.kind === 'original');
    const want = [...stems, ...(orig ? [orig] : [])];
    const sig = id + '|' + want.map(([f, v]) => f + v.sha).join(',');
    if (loadedFor === id && mixer.sig === sig) return;
    if (loadingFor === sig) return;
    loadingFor = sig;
    stop();
    tracks = []; loadedFor = null; $('#tracks').querySelectorAll('.track-row').forEach(r => r.remove());
    if (!stems.length) { $('#mixer').classList.add('hidden'); loadingFor = null; return; }
    $('#mixer').classList.remove('hidden');
    setStatus('busy', 'Sávok betöltése…');
    const c = ac();
    const out = [];
    try {
      for (const [f, v] of want) {
        const buf = await c.decodeAudioData(await fsx.fetch(`${pdir(id)}/${f}`));
        if (loadingFor !== sig) return;
        out.push({ name: v.kind === 'original' ? 'original' : v.stem, file: f, buf });
      }
    } catch (e) { console.error(e); setStatus('bad', 'Egy sáv nem tölthető be'); loadingFor = null; return; }
    loadingFor = null;
    if (ACTIVE !== id) return;
    tracks = out; loadedFor = id; mixer.sig = sig;
    dur = Math.max(...tracks.map(t => t.buf.duration)); offset = 0;
    const st = S(id);
    const host = $('#tracks');
    tracks.forEach((t, i) => {
      const s = STEMS[t.name] || { label: t.name, color: '#7c5cff' };
      const row = document.createElement('div');
      row.className = 'track-row' + (t.name === 'original' ? ' orig' : '');
      row.style.cssText = `--c:${s.color};--d:${i * 0.04}s`;
      row.innerHTML = `<div class="tr-ctl"><div class="tr-top"><b>${s.label}</b><button class="ms m" title="Némítás">M</button><button class="ms s" title="Szóló">S</button><button class="dl" title="Sáv mentése (WAV)"><svg viewBox="0 0 24 24"><path d="M12 3v12M7 10l5 5 5-5"/><path d="M4 19h16"/></svg></button></div>
        <div class="tr-vol"><input type="range" min="0" max="1.5" step="0.01" value="${st.vol[t.name] ?? 1}"><span>${Math.round((st.vol[t.name] ?? 1) * 100)}%</span></div></div>
        <div class="tr-wave"><canvas></canvas></div>`;
      host.appendChild(row);
      t.row = row;
      t.peaks = peaks(t.buf, 1600);
      row.querySelector('.m').onclick = () => { st.mute[t.name] = !st.mute[t.name]; st.preset = ''; applyGains(); };
      row.querySelector('.s').onclick = () => { st.solo[t.name] = !st.solo[t.name]; st.preset = ''; applyGains(); };
      row.querySelector('.dl').onclick = () => exportFile(entry, t.file, s.label);
      const vol = row.querySelector('input');
      vol.oninput = () => { st.vol[t.name] = +vol.value; row.querySelector('.tr-vol span').textContent = Math.round(vol.value * 100) + '%'; applyGains(); };
      vol.ondblclick = () => { vol.value = 1; vol.oninput(); };
      const wave = row.querySelector('.tr-wave');
      wave.onpointerdown = e => {
        const r = wave.getBoundingClientRect();
        const go = ev => seek((Math.max(0, Math.min(r.width, ev.clientX - r.left)) / r.width) * dur);
        go(e); wave.setPointerCapture(e.pointerId);
        wave.onpointermove = ev => { if (ev.buttons) go(ev); };
      };
    });
    requestAnimationFrame(() => { redraw(); applyGains(); ui(); });
    setStatus('ok', 'Kész');
  }
  function preset(p) {
    if (!loadedFor) return;
    const st = S(loadedFor);
    st.solo = {}; st.mute = { original: true }; st.preset = p;
    const VOC = ['vocals', 'lead', 'backing'];
    // karaoke: a fővokál nélkül (a háttérvokál marad, mint a profi karaoke alapokban); instrumentális: semmi ének
    if (p === 'karaoke') { st.mute.vocals = true; st.mute.lead = true; }
    if (p === 'instr') for (const v of VOC) st.mute[v] = true;
    if (p === 'acapella') for (const t of tracks) if (!VOC.includes(t.name)) st.mute[t.name] = true;
    if (p === 'nodrums') st.mute.drums = true;
    if (p === 'original') { for (const t of tracks) st.mute[t.name] = true; st.mute.original = false; }
    applyGains();
  }
  function stop() { stopSources(); playing = false; offset = 0; cancelAnimationFrame(raf); if (tracks.length) ui(); }
  async function exportMix(entry) {
    if (!loadedFor || !tracks.length) return;
    const len = Math.ceil(dur * SR);
    setStatus('busy', 'Keverés készítése…');
    const oc = new OfflineAudioContext(2, len, SR);
    for (const t of tracks) {
      const g = gainFor(loadedFor, t.name); if (!g) continue;
      const s = oc.createBufferSource(), gn = oc.createGain();
      s.buffer = t.buf; gn.gain.value = g; s.connect(gn); gn.connect(oc.destination); s.start(0);
    }
    const out = await oc.startRendering();
    const tmp = `${pdir(entry.id)}/mix-export.wav`;
    await fsx.write(tmp, encodeWav16(interleave(out)));
    const st = S(loadedFor);
    const tag = st.preset === 'instr' ? 'instrumentális' : st.preset === 'karaoke' ? 'karaoke' : st.preset === 'acapella' ? 'a cappella' : st.preset === 'nodrums' ? 'dob nélkül' : 'saját keverés';
    setStatus('ok', 'Kész');
    await exportFile(entry, 'mix-export.wav', tag, true);
    fsx.del(tmp).catch(() => {});
  }
  return {
    load, stop, preset, seek, exportMix, redraw,
    toggle() { if (!tracks.length) return; playing ? pause() : start(); },
    rewind() { seek(0); },
    setMaster(v) { ac(); master.gain.setTargetAtTime(v, ctx.currentTime, 0.02); },
    metro(on) { metro = on; if (on && playing) startMetro(); else clearInterval(metroTimer); },
    get loadedFor() { return loadedFor; }, set loadedFor(v) { loadedFor = v; },
    unload() { stop(); tracks = []; loadedFor = null; mixer.sig = ''; $('#tracks').querySelectorAll('.track-row').forEach(r => r.remove()); },
    get playing() { return playing; },
    sig: '',
  };
})();
async function exportFile(entry, f, label, isMix) {
  const title = (meta(entry.id)?.get('title') || 'GlassSplitter').trim();
  try {
    const p = await invoke('export', { path: `${pdir(entry.id)}/${f}`, name: `${title} - ${label}.wav` });
    if (p) toast('Elmentve: ' + p, 'ok');
  } catch (e) { toast('Mentés sikertelen: ' + e, 'bad'); }
}
function setStatus(kind, text) {
  const s = $('#pStatus');
  s.className = 'ed-status ' + kind;
  s.querySelector('b').textContent = text;
}

/* ================= lista ================= */
let ACTIVE = null, listT = 0;
function scheduleList() { clearTimeout(listT); listT = setTimeout(renderList, 120); }
function entryKey(e) { const k = meta(e.id)?.get('key'); return k ? keyShort(k.tonic, k.minor) : ''; }
function renderList() {
  const q = $('#search').value.trim().toLowerCase();
  const items = INDEX.slice().sort((a, b) => (b.updated || 0) - (a.updated || 0)).filter(e => {
    if (!q) return true;
    const m = meta(e.id);
    return [e.title, entryKey(e), m?.get('bpm'), m?.get('key') && camelot(m.get('key').tonic, m.get('key').minor)].join(' ').toLowerCase().includes(q);
  });
  $('#projItems').innerHTML = items.map((e, i) => {
    const m = meta(e.id), k = m?.get('key'), bpm = m?.get('bpm');
    const miss = xfer.missing(e).length, live = xfer.peers(e.id).length;
    const shared = aclBody(e.acl).members.length > 1;
    const run = RUN?.id === e.id;
    return `<button class="nl-item${e.id === ACTIVE ? ' active' : ''}" data-id="${esc(e.id)}" style="--d:${Math.min(i, 12) * 0.03}s">
      <div class="nl-top"><b>${esc(e.title || 'Névtelen projekt')}</b>${live ? '<span class="live"><i></i>élő</span>' : ''}</div>
      <div class="chips">${k ? `<span class="chip-k">${esc(keyShort(k.tonic, k.minor))} · ${camelot(k.tonic, k.minor)}</span>` : ''}${bpm ? `<span class="chip-b">${bpm} BPM</span>` : ''}</div>
      ${run ? `<div class="mini-bar"><i style="width:${RUN.pct}%"></i></div>` : ''}
      <div class="nl-meta">${e.revoked ? '<span class="tag bad">jog visszavonva</span>' : ''}${shared ? `<span class="tag">${e.role === 'owner' ? 'megosztva' : 'megosztották veled'}</span>` : ''}${miss && !run ? `<span class="tag">${miss} fájl hiányzik</span>` : ''}${run ? '<span class="tag">bontás…</span>' : ''}<span>${ago(e.updated)}</span></div>
    </button>`;
  }).join('') || `<div class="nl-empty">${q ? 'Nincs találat.' : 'Még nincs projekted.<br>Húzz be egy zenét, vagy csatlakozz egy barátod projektjéhez kóddal.'}</div>`;
  $('#projItems').querySelectorAll('.nl-item').forEach(b => b.onclick = () => select(b.dataset.id));
}
$('#search').oninput = scheduleList;

/* ================= projekt nézet ================= */
function select(id) {
  if (ACTIVE !== id) { mixer.unload(); }
  ACTIVE = id;
  try { localStorage.setItem('gsp.active', id || ''); } catch {}
  const e = INDEX.find(x => x.id === id);
  $('#pEmpty').classList.toggle('hidden', !!e);
  $('#pMain').classList.toggle('hidden', !e);
  document.body.classList.toggle('editing', !!e);
  renderList();
  if (e) renderProject();
}
$('#backBtn').onclick = () => { document.body.classList.remove('editing'); };
function renderFacts() {
  const e = INDEX.find(x => x.id === ACTIVE); if (!e) return;
  const m = meta(e.id);
  const t = m.get('title') || '';
  if (document.activeElement !== $('#title') && $('#title').value !== t) $('#title').value = t;
  const k = m.get('key');
  $('#keyName').textContent = k ? keyName(k.tonic, k.minor) : '—';
  $('#keyCam').textContent = k ? camelot(k.tonic, k.minor) : '';
  const rel = k ? (k.minor ? keyName((k.tonic + 3) % 12, false) : keyName((k.tonic + 9) % 12, true)) : '';
  $('#keySub').textContent = k ? `párhuzamos: ${rel}${m.get('keyManual') ? ' · kézzel beállítva' : ''}` : 'a bontás után derül ki';
  $('#keyConf').style.width = k ? Math.round((m.get('keyManual') ? 1 : (m.get('keyConf') || 0)) * 100) + '%' : '0';
  const bpm = m.get('bpm');
  if (document.activeElement !== $('#bpmIn')) { $('#bpmIn').value = bpm ? String(bpm).replace('.', ',') : '—'; fitBpm(); }
  $('#bpmConf').style.width = bpm ? Math.round((m.get('bpmManual') ? 1 : (m.get('bpmConf') || 0)) * 100) + '%' : '0';
  const dur = m.get('dur');
  $('#durTxt').textContent = dur ? fmtTime(dur) : '—';
  $('#modelTxt').textContent = m.get('model') || 'még nincs sávokra bontva';
}
function renderProject() {
  const e = INDEX.find(x => x.id === ACTIVE); if (!e) return;
  renderFacts();
  renderPresence();
  const fm = files(e.id);
  const stems = [...fm.values()].filter(v => v.kind === 'stem');
  const orig = [...fm.entries()].find(([, v]) => v.kind === 'original');
  const haveOrig = orig && e.have?.[orig[0]] === orig[1].sha;
  const running = RUN?.id === e.id;
  // bontás doboz: ha még nincs sáv (vagy épp fut / újrabontást kértek)
  const showSplit = running || (!stems.length && haveOrig) || e._resplit;
  $('#splitBox').classList.toggle('hidden', !showSplit || e.revoked);
  $('#splitReady').classList.toggle('hidden', running);
  $('#splitRun').classList.toggle('hidden', !running);
  if (showSplit && !running) {
    const q = QUALITY[e._q] && (!QUALITY[e._q].gpu || GPU.ok) ? e._q : (ME.quality && (!QUALITY[ME.quality].gpu || GPU.ok) ? ME.quality : (GPU.ok ? 'ultra' : 'fast'));
    e._q = q;
    $$('#qualityPick button').forEach(b => { b.classList.toggle('on', b.dataset.q === q); b.disabled = QUALITY[b.dataset.q].gpu && !GPU.ok; });
    const need = [...QUALITY[q].models, ...(leadBackOn(q) ? [KARAOKE] : [])].map(m => { const p = defPrec(m); return MODELS[modelKey(m, p)] === MODEL_ARTIFACTS[m][p].sizeBytes ? 0 : MODEL_ARTIFACTS[m][p].sizeBytes; }).reduce((a, b) => a + b, 0);
    $('#lbSwitch').checked = ME.leadBack !== false; $('#lbRow').classList.toggle('hidden', !GPU.ok || q === 'fast');
    $('#splitHint').innerHTML = (need ? `Az első alkalommal a program letölti a modellt (${fmtMB(need)}), utána internet nélkül is megy. ` : '') +
      (GPU.ok ? 'A bontás a videokártyádon fut; egy 4 perces dal jó kártyán 1–3 perc.' : 'Videokártyás gyorsítás nélkül a bontás a processzoron fut, ez lassabb.');
    $('#splitGo').disabled = false;
  }
  if (running) setRun();
  $('#moreMenu [data-m=leadback]').classList.toggle('hidden', !stems.some(v => v.stem === 'vocals') || running);
  xfer.setBox();
  $('#pRole').textContent = e.revoked ? 'A hozzáférésedet visszavonták – a helyi másolat megmaradt' : e.role === 'owner' ? '' : 'Megosztották veled';
  const total = [...fm.entries()].filter(([f, v]) => e.have?.[f] === v.sha).reduce((a, [, v]) => a + (v.size || 0), 0);
  $('#pInfo').textContent = total ? `${stems.length} sáv · ${fmtMB(total)} a gépen` : '';
  if (!stems.length && !haveOrig && !running) {
    $('#mixer').classList.add('hidden');
    setStatus(xfer.missing(e).length ? 'busy' : 'ok', xfer.missing(e).length ? 'Várakozás a fájlokra' : 'Kész');
  } else if (!running && VISIBLE) mixer.load(e);
  if (running) { $('#mixer').classList.add('hidden'); setStatus('busy', 'Sávbontás folyamatban'); }
}
function renderPresence() {
  const e = INDEX.find(x => x.id === ACTIVE); if (!e) return;
  const ps = xfer.peers(e.id);
  $('#presence').innerHTML = ps.slice(0, 4).map(p => `<span class="pav" style="--c:#22d3ee" title="${esc(p.name)} – most elérhető">${esc(initials(p.name))}</span>`).join('');
  scheduleList();
}
$('#title').oninput = () => { const e = INDEX.find(x => x.id === ACTIVE); if (e) meta(e.id).set('title', $('#title').value); };
$$('#qualityPick button').forEach(b => b.onclick = () => { const e = INDEX.find(x => x.id === ACTIVE); if (!e) return; e._q = b.dataset.q; renderProject(); });
$('#splitGo').onclick = () => { const e = INDEX.find(x => x.id === ACTIVE); if (!e) return; e._resplit = false; $('#splitGo').disabled = true; startSplit(e, e._q || 'ultra'); };
$('#splitCancel').onclick = () => RUN?.abort.abort();

/* hangnem kézi beállítása */
$('#keyFact').onclick = () => {
  const e = INDEX.find(x => x.id === ACTIVE); if (!e) return;
  const m = meta(e.id), cur = m.get('key'), cands = m.get('keyCands') || [];
  $('#keyCandTxt').textContent = cands.length ? `A felismerés szerint legvalószínűbb: ${cands.slice(0, 3).map(c => keyName(c.tonic, c.minor)).join(', ')}. Ha mást hallasz, válaszd ki:` : 'Válaszd ki a dal hangnemét:';
  const isC = k => cands.slice(0, 3).some(c => c.tonic === k.tonic && c.minor === k.minor);
  $('#keyGrid').innerHTML = allKeys().sort((a, b) => (a.minor - b.minor) || (a.tonic - b.tonic)).map(k => `<button data-t="${k.tonic}" data-m="${k.minor ? 1 : 0}" class="${cur && cur.tonic === k.tonic && !!cur.minor === k.minor ? 'on' : ''}${isC(k) ? ' cand' : ''}">${k.short}<small>${k.camelot}</small></button>`).join('');
  $('#keyGrid').querySelectorAll('button').forEach(b => b.onclick = () => {
    docs.get(e.id).doc.transact(() => { m.set('key', { tonic: +b.dataset.t, minor: b.dataset.m === '1' }); m.set('keyManual', true); });
    closeModal($('#keyModal'));
  });
  openModal($('#keyModal'));
};
/* tempó kézi javítása, tap */
function setBpm(v, manual = true) {
  const e = INDEX.find(x => x.id === ACTIVE); if (!e) return;
  v = Math.round(v * 10) / 10;
  if (!(v >= 30 && v <= 300)) { renderFacts(); return; }
  const m = meta(e.id);
  docs.get(e.id).doc.transact(() => { m.set('bpm', v); if (manual) m.set('bpmManual', true); });
}
function fitBpm() { $('#bpmIn').style.width = Math.max(2, $('#bpmIn').value.length + 0.4) + 'ch'; }
$('#bpmIn').addEventListener('input', fitBpm);
$('#bpmIn').onchange = () => setBpm(parseFloat($('#bpmIn').value.replace(',', '.')));
$('#bpmIn').onkeydown = e => { if (e.key === 'Enter') $('#bpmIn').blur(); };
$('#bpmIn').onfocus = () => $('#bpmIn').select();
$('#bpmHalf').onclick = () => { const b = +meta(ACTIVE)?.get('bpm'); if (b) setBpm(b / 2); };
$('#bpmDouble').onclick = () => { const b = +meta(ACTIVE)?.get('bpm'); if (b) setBpm(b * 2); };
let taps = [];
function tap() {
  const now = performance.now();
  taps = taps.filter(t => now - t < 3000); taps.push(now);
  $('#tapBtn').classList.remove('tap'); void $('#tapBtn').offsetWidth; $('#tapBtn').classList.add('tap');
  if (taps.length >= 4) { const iv = (taps[taps.length - 1] - taps[0]) / (taps.length - 1); setBpm(60000 / iv); }
}
$('#tapBtn').onclick = tap;
$('#metroBtn').onclick = () => { const on = !$('#metroBtn').classList.contains('on'); $('#metroBtn').classList.toggle('on', on); mixer.metro(on); };

/* keverő vezérlők */
$('#playBtn').onclick = () => mixer.toggle();
$('#stopBtn').onclick = () => mixer.rewind();
$('#masterVol').oninput = () => mixer.setMaster(+$('#masterVol').value);
$$('#presets button').forEach(b => b.onclick = () => mixer.preset(b.dataset.p));

/* menü */
$('#moreBtn').onclick = e => { e.stopPropagation(); $('#moreMenu').classList.toggle('hidden'); };
addEventListener('click', () => $('#moreMenu').classList.add('hidden'));
$('#moreMenu').onclick = async ev => {
  const b = ev.target.closest('button'); if (!b) return;
  const e = INDEX.find(x => x.id === ACTIVE); if (!e) return;
  const fm = files(e.id);
  switch (b.dataset.m) {
    case 'exportall': {
      const list = [...fm.entries()].filter(([f, v]) => e.have?.[f] === v.sha && v.kind === 'stem').map(([f, v]) => [`${pdir(e.id)}/${f}`, `${String(STEM_ORDER.indexOf(v.stem) + 1).padStart(2, '0')} ${STEMS[v.stem]?.label || v.stem}.wav`]);
      if (!list.length) return toast('Még nincs elmentett sáv', 'bad');
      const title = (meta(e.id).get('title') || 'GlassSplitter').trim();
      try { const p = await invoke('export_all', { files: list, folder: title }); if (p) toast('Sávok elmentve: ' + p, 'ok'); } catch (er) { toast('Mentés sikertelen: ' + er, 'bad'); }
      break;
    }
    case 'exportmix': mixer.exportMix(e).catch(er => toast('Nem sikerült: ' + er, 'bad')); break;
    case 'resplit': e._resplit = true; renderProject(); break;
    case 'leadback': {
      if (!GPU.ok) return toast('Ehhez videokártyás gyorsítás (WebGPU) kell', 'bad');
      startSplit(e, meta(e.id).get('quality') || 'premium', 'voc'); break;
    }
    case 'folder': invoke('open', { path: pdir(e.id) }).catch(er => toast(String(er), 'bad')); break;
    case 'delete': deleteProject(e); break;
  }
};
async function deleteProject(e) {
  const owner = e.role === 'owner';
  const shared = aclBody(e.acl).members.length > 1;
  const ok = await confirmBox(owner ? 'Projekt törlése' : 'Eltávolítás',
    owner ? (shared ? 'A projekt és a sávjai törlődnek erről a gépről, és a barátaid elveszítik hozzá a jogot (ami már náluk van, az megmarad).' : 'A projekt és a sávjai törlődnek erről a gépről. Ez nem vonható vissza.')
      : 'A projekt és a sávjai lekerülnek erről a gépről. Újra csak új meghívóval csatlakozhatsz.',
    owner ? 'Törlés' : 'Eltávolítás');
  if (!ok) return;
  if (RUN?.id === e.id) RUN.abort.abort();
  xfer.dropProject(e.id);
  if (owner) updateAcl(e, b => { b.members = []; b.deleted = true; });
  else net.send({ t: 'n_leave', note: e.id });
  const d = docs.get(e.id);
  if (d) { d.doc.destroy(); docs.delete(e.id); }
  INDEX = INDEX.filter(x => x !== e);
  saveIndex();
  store.del('doc_' + e.id).catch(() => {});
  fsx.del(pdir(e.id)).catch(() => {});
  if (ACTIVE === e.id) select(null);
  renderList();
  toast(owner ? 'Projekt törölve' : 'Eltávolítva', 'ok');
}

/* ================= új projekt ================= */
async function newProject(file) {
  if (!file) return;
  if (file.size > 400 * 1048576) { toast('Ez a fájl túl nagy (legfeljebb 400 MB)', 'bad'); return; }
  const ext = (/\.([A-Za-z0-9]{1,5})$/.exec(file.name)?.[1] || 'audio').toLowerCase();
  const { pk } = ownerKeys();
  const id = pk + '.sp' + b64url(nacl.randomBytes(9));
  const token = randTok();
  const e = { id, token, role: 'owner', title: '', updated: Date.now(), revoked: false, invites: [], have: {},
    acl: signAcl({ note: id, v: 1, members: [{ h: tokenHash(token), role: 'owner', name: ME.name, added: Date.now() }] }) };
  const fname = 'original.' + ext;
  try {
    const bytes = new Uint8Array(await file.arrayBuffer());
    // ellenőrzés: tényleg hang?
    let dur = 0;
    try { const ab = await new OfflineAudioContext(1, SR, SR).decodeAudioData(bytes.slice().buffer); dur = ab.duration; }
    catch { toast('Ezt a fájlt nem tudom lejátszani – próbáld MP3, WAV, FLAC vagy M4A formátumban', 'bad'); return; }
    await fsx.write(`${pdir(id)}/${fname}`, bytes);
    const sha = await fsx.sha(`${pdir(id)}/${fname}`);
    INDEX.push(e);
    e.have[fname] = sha;
    const d = openDoc(e, null);
    d.doc.transact(() => {
      const m = d.doc.getMap('meta');
      m.set('title', file.name.replace(/\.[^.]+$/, '').replace(/[_]+/g, ' ').trim().slice(0, 120));
      m.set('dur', dur); m.set('created', Date.now()); m.set('owner', ME.name);
      d.doc.getMap('files').set(fname, { size: bytes.byteLength, sha, kind: 'original', name: file.name.slice(0, 120), by: ME.name });
    });
    saveIndex();
    net.join(e);
    select(id);
    $('.nav-btn[data-view=projects]').click();
    if (ME.autoSplit !== false && !RUN) startSplit(e, e._q || (ME.quality && (!QUALITY[ME.quality].gpu || GPU.ok) ? ME.quality : (GPU.ok ? 'ultra' : 'fast')));
  } catch (er) { toast('Nem sikerült beolvasni: ' + er, 'bad'); }
}
$('#newBtn').onclick = () => $('#fileIn').click();
$('#pickBtn').onclick = () => $('#fileIn').click();
$('#fileIn').onchange = () => { const f = $('#fileIn').files[0]; $('#fileIn').value = ''; newProject(f); };
// behúzás az ablakba
let dragN = 0;
addEventListener('dragenter', e => { if ([...(e.dataTransfer?.types || [])].includes('Files')) { dragN++; $('#dropVeil').classList.remove('hidden'); e.preventDefault(); } });
addEventListener('dragover', e => { if ([...(e.dataTransfer?.types || [])].includes('Files')) e.preventDefault(); });
addEventListener('dragleave', () => { if (--dragN <= 0) { dragN = 0; $('#dropVeil').classList.add('hidden'); } });
addEventListener('drop', e => { e.preventDefault(); dragN = 0; $('#dropVeil').classList.add('hidden'); const f = e.dataTransfer?.files?.[0]; if (f) newProject(f); });
// GlassDownload „Szétbontás" gombja: a Hub behozza a fájlt a splitter mappába és ide küldi (rel út + eredeti név)
try {
  TAURI.event.listen('gh-splitter-import', async e => {
    const { rel, name } = e.payload || {};
    if (!rel) return;
    try {
      const buf = await fetch(fsx.url(rel)).then(r => r.arrayBuffer());
      await newProject(new File([buf], name || 'audio'));
    } catch (er) { toast('Nem sikerült betölteni a letöltött fájlt: ' + er, 'bad'); }
    finally { fsx.del(rel).catch(() => {}); }
  });
} catch {}

/* ================= megosztás ================= */
let SHOW_INVITE = null;
$('#shareBtn').onclick = () => { SHOW_INVITE = null; $('#inviteOut').classList.add('hidden'); renderShare(); openModal($('#shareModal')); };
function renderShare() {
  const e = INDEX.find(x => x.id === ACTIVE); if (!e) return;
  const owner = e.role === 'owner';
  $('#inviteBox').classList.toggle('hidden', !owner || e.revoked);
  $('#notOwner').classList.toggle('hidden', owner);
  const body = aclBody(e.acl), myH = tokenHash(e.token);
  const live = new Set(xfer.peers(e.id).map(p => p.name));
  $('#members').innerHTML = (body.members || []).map(m => `
    <div class="member">
      <span class="pav" style="--c:${m.role === 'owner' ? '#7c5cff' : '#22d3ee'}">${esc(initials(m.name))}</span>
      <div class="mm"><b>${esc(m.name || 'Névtelen')}${m.h === myH ? ' (te)' : ''}</b><small>${m.role === 'owner' ? 'Tulajdonos' : m.pending ? 'Meghívókód elküldve, még nem használta' : 'Hozzáfér a projekthez'}${live.has(m.name) && m.h !== myH ? ' · <span class="on">most elérhető</span>' : ''}</small></div>
      ${owner && m.role !== 'owner' ? `<button class="btn ghost danger-text" data-revoke="${esc(m.h)}">${m.pending ? 'Kód törlése' : 'Jog elvétele'}</button>` : ''}
    </div>`).join('') || '<p class="hint">Még nincs tag.</p>';
  $('#members').querySelectorAll('[data-revoke]').forEach(b => b.onclick = async () => {
    const m = body.members.find(x => x.h === b.dataset.revoke);
    if (!m.pending && !await confirmBox('Jog elvétele', `${m.name} azonnal elveszíti a hozzáférést ehhez a projekthez. Ami már az ő gépén van, azt nem lehet törölni.`, 'Jog elvétele')) return;
    updateAcl(e, b2 => { b2.members = b2.members.filter(x => x.h !== m.h); });
    e.invites = (e.invites || []).filter(i => i.h !== m.h);
    saveIndex();
    if (SHOW_INVITE === m.h) { SHOW_INVITE = null; $('#inviteOut').classList.add('hidden'); }
    renderShare(); scheduleList();
    toast(m.pending ? 'Meghívókód törölve' : `${m.name} jogát elvetted`, 'ok');
  });
}
$('#mkInvite').onclick = () => {
  const e = INDEX.find(x => x.id === ACTIVE); if (!e || e.role !== 'owner') return;
  if (!net.open) { toast('Most nincs kapcsolat a szerverrel – a meghívóhoz internet kell', 'bad'); return; }
  const token = randTok(), h = tokenHash(token);
  updateAcl(e, b => { b.members.push({ h, role: 'edit', name: 'Meghívott', pending: true, added: Date.now() }); });
  (e.invites ||= []).push({ token, h, code: null, created: Date.now() });
  saveIndex();
  SHOW_INVITE = h;
  net.send({ t: 'n_invite', note: e.id, token });
  $('#invCode').textContent = '…';
  $('#inviteOut').classList.remove('hidden');
  renderShare();
};
$('#copyCode').onclick = () => { const c = $('#invCode').textContent; if (c.length === 9) copyText(c, 'Meghívókód a vágólapon'); };

/* csatlakozás kóddal */
function openJoin(code) {
  $('#joinCode').value = code || '';
  $('#joinName').value = ME.name || '';
  openModal($('#joinModal'));
  setTimeout(() => (code ? $('#joinName') : $('#joinCode')).focus(), 80);
}
$('#joinBtn').onclick = () => openJoin();
$('#joinBtn2').onclick = () => openJoin();
$('#joinCode').oninput = e => {
  const v = e.target.value.toUpperCase().replace(/[^A-Z0-9]/g, '').slice(0, 8);
  e.target.value = v.length > 4 ? v.slice(0, 4) + '-' + v.slice(4) : v;
};
function joinBusy(on) { $('#joinGo').disabled = on; $('#joinGo .btn-label').textContent = on ? 'Csatlakozás…' : 'Csatlakozás'; }
$('#joinGo').onclick = () => {
  const code = $('#joinCode').value.replace(/[^A-Z0-9]/g, '');
  const name = $('#joinName').value.trim();
  if (code.length !== 8) { toast('A kód 8 karakter (pl. ABCD-EFGH)', 'bad'); return; }
  if (!name) { toast('Add meg a neved', 'bad'); return; }
  if (name !== ME.name) { ME.name = name; saveMe(); $('#setName').value = name; }
  joinBusy(true);
  net.send({ t: 'n_redeem', code, name }, true);
  setTimeout(() => { if ($('#joinGo').disabled) { joinBusy(false); if (!net.open) toast('Nincs kapcsolat a szerverrel, próbáld újra kicsit később', 'bad'); } }, 20000);
};
$('#joinName').onkeydown = e => { if (e.key === 'Enter') $('#joinGo').click(); };
$('#joinCode').onkeydown = e => { if (e.key === 'Enter') $('#joinName').focus(); };

/* ================= beállítások ================= */
function seg(el, key, def, after) {
  const mark = () => el.querySelectorAll('button').forEach(b => b.classList.toggle('on', b.dataset.v === String(ME[key] ?? def)));
  el.querySelectorAll('button').forEach(b => b.onclick = () => { ME[key] = b.dataset.v; saveMe(); mark(); after?.(); });
  mark();
}
function bindSettings() {
  seg($('#setQuality'), 'quality', GPU.ok ? 'ultra' : 'fast', () => renderProject());
  seg($('#setPrec'), 'prec', 'fp32', () => { renderModels(); renderProject(); });
  seg($('#setShifts'), 'shifts', '1');
  for (const id of ['#setLeadBack', '#lbSwitch']) { $(id).checked = ME.leadBack !== false; $(id).onchange = () => { ME.leadBack = $(id).checked; saveMe(); $('#setLeadBack').checked = $('#lbSwitch').checked = ME.leadBack; renderProject(); }; }
  $('#setName').value = ME.name;
  $('#setName').onchange = () => {
    ME.name = $('#setName').value.trim() || ME.name; $('#setName').value = ME.name; saveMe();
    for (const e of INDEX) {
      if (e.role === 'owner' && !e.revoked) { const h = tokenHash(e.token); const m = aclBody(e.acl).members.find(x => x.h === h); if (m && m.name !== ME.name) updateAcl(e, b => { const x = b.members.find(x => x.h === h); if (x) x.name = ME.name; }); }
      xfer.hello(e);
    }
  };
  $('#setServer').value = ME.server || '';
  $('#setServer').onchange = () => { ME.server = $('#setServer').value.trim(); saveMe(); net.reconnect(); };
  $('#spDir').textContent = INFO.dir || '—'; $('#spDir').title = INFO.dir || '';
  $('#openDir').onclick = () => invoke('open', { path: '' }).catch(e => toast(String(e), 'bad'));
  $('#about').textContent = 'GlassSplitter · BS-RoFormer, MelBand RoFormer, HT-Demucs (ONNX Runtime Web) · Yjs szinkron';
}

/* ================= navigáció, billentyűk ================= */
$$('.nav-btn').forEach((b, i) => b.onclick = () => {
  $$('.nav-btn').forEach(x => x.classList.toggle('active', x === b));
  $('.nav-indicator').style.transform = `translateY(${i * 60}px)`;
  $$('.view').forEach(v => v.classList.toggle('active', v.id === 'view-' + b.dataset.view));
  if (b.dataset.view === 'projects') requestAnimationFrame(() => mixer.redraw());
});
addEventListener('keydown', e => {
  const typing = /INPUT|TEXTAREA|SELECT/.test(document.activeElement?.tagName) && document.activeElement.type !== 'range';
  if (e.key === 'Escape') $$('.modal:not(.hidden)').forEach(closeModal);
  if (typing || !ACTIVE) return;
  if (e.code === 'Space') { e.preventDefault(); mixer.toggle(); }
  else if (e.key === 'Home') mixer.rewind();
  else if (e.key.toLowerCase() === 't' && !e.ctrlKey && !e.metaKey) tap();
});
// a GlassHub fülváltásakor a háttérbe került rész ne szóljon tovább? – a zene szóljon, ez szándékos (keverés közben fület válthatsz)

// a GlassHub jelzi, ha ez a fül látszik: a sávokat (sok memória) csak akkor töltjük be, amikor ténylegesen megnyitod
let VISIBLE = window.parent === window;
addEventListener('message', ev => {
  const d = ev.data || {};
  if (!d.gh || d.type !== 'active' || ev.source !== window.parent) return;
  if (d.on && !VISIBLE) { VISIBLE = true; if (ACTIVE) renderProject(); }
});

/* ================= indulás ================= */
(async () => {
  if (!TAURI) { document.body.innerHTML = '<p style="padding:40px;color:#fff">A GlassSplitter a GlassHub programban fut.</p>'; return; }
  try { INFO = await invoke('info'); } catch {}
  ME = safeJSON(await store.get('me').catch(() => null)) || {};
  if (!ME.name) ME.name = INFO.hostname || 'Én';
  saveMe();
  INDEX = (safeJSON(await store.get('index').catch(() => null)) || []).filter(e => isProjectId(e.id));
  for (const e of INDEX) {
    e.have ||= {};
    let st = null;
    try { st = await store.get('doc_' + e.id); } catch {}
    openDoc(e, st);
  }
  await detectGpu();
  await refreshModels();
  bindSettings();
  renderList();
  net.connect();
  let last = null; try { last = localStorage.getItem('gsp.active'); } catch {}
  if (last && INDEX.some(e => e.id === last)) select(last);
})();
