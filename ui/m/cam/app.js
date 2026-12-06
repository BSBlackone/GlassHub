// GlassCam – alkalmazás logika (jelzés, telefon kapcsolat, előnézet, felület)
'use strict';
const $ = s => document.querySelector(s);
const $$ = s => [...document.querySelectorAll(s)];
const TAURI = window.__TAURI__;
const api = TAURI ? (() => {
  const inv = TAURI.core.invoke, win = () => TAURI.window.getCurrentWindow();
  return {
    tauri: true,
    info: () => inv('app_info'),
    minimize: () => win().minimize(),
    maximize: () => win().toggleMaximize(),
    close: () => win().destroy(),
    installUpdate: url => inv('install_update', { url }),
    openUrl: url => inv('open_url', { url }),
    init: () => inv('cam_init'),
    offer: (sdp, ice) => inv('cam_offer', { sdp, ice }),
    candidate: candidate => inv('cam_candidate', { candidate }),
    hang: () => inv('cam_close'),
    send: data => inv('cam_send', { data }),
    opts: opts => inv('cam_opts', { opts }),
    paused: paused => inv('cam_paused', { paused }),
    preview: since => inv('cam_preview', { since }),
    stats: () => inv('cam_stats'),
    micStatus: () => inv('mic_status'),
    qr: text => inv('qr', { text }),
    vcamStatus: () => inv('vcam_status'),
    vcamEnsure: () => inv('vcam_ensure'),
    vcamMachine: () => inv('vcam_install_machine'),
    vcamRemove: () => inv('vcam_uninstall'),
    pro: cfg => inv('pro_config', { cfg }),
    proMask: bytes => inv('pro_mask', bytes),
    proFrame: since => inv('pro_frame', { since }),
    on: (ev, fn) => TAURI.event.listen(ev, e => fn(e.payload)),
  };
})() : (window.__mockApi || null);

/* ================= beállítások ================= */
const DEFAULTS = {
  server: 'wss://glassshare-signal.onrender.com', name: '', mode: 'fill', mirror: false, rotate: 0, outHeight: 1080, mic: false,
  res: 1080, fps: 30, br: 10, fx: true, tilt: true, autoAccept: true, updateRepo: 'BSBlackone/GlassCam',
};
const safeJSON = s => { try { return JSON.parse(s); } catch { return null; } };
const S = Object.assign({}, DEFAULTS, safeJSON(localStorage.getItem('gc.settings')) || {});
// régi értékek átírása: a kimenet legfeljebb 1080p, a sávszélesség-fokozatok nagyobbak lettek
const normRes = v => (+v >= 1080 ? 1080 : 720), normBr = v => (+v <= 4 ? 4 : +v <= 10 ? 10 : 20);
S.res = normRes(S.res); S.br = normBr(S.br);
if (/^Blackone111\//i.test(S.updateRepo || '')) S.updateRepo = S.updateRepo.replace(/^Blackone111\//i, 'BSBlackone/');
const saveSettings = () => { try { localStorage.setItem('gc.settings', JSON.stringify(S)); } catch {} };
function wsUrl(u) {
  u = String(u || '').trim().replace(/\/+$/, '');
  if (/^https:\/\//i.test(u)) return 'wss://' + u.slice(8);
  if (/^http:\/\//i.test(u)) return 'ws://' + u.slice(7);
  if (!/^wss?:\/\//i.test(u)) return 'wss://' + u;
  return u;
}
const httpUrl = u => wsUrl(u).replace(/^ws/i, 'http');
// párosító kulcs: a QR-kódban van, így a telefon kérdés nélkül csatlakozhat
function pairKey() {
  let k = localStorage.getItem('gc.key');
  if (!k) { k = Array.from(crypto.getRandomValues(new Uint8Array(8)), b => 'abcdefghjkmnpqrstuvwxyz23456789'[b % 31]).join(''); localStorage.setItem('gc.key', k); }
  return k;
}

/* ================= segédek ================= */
const fmtId = id => String(id || '').replace(/\D/g, '').replace(/(\d{3})(?=\d)/g, '$1 ').trim();
function toast(text, kind = '') {
  const t = document.createElement('div');
  t.className = 'toast ' + kind; t.innerHTML = '<i></i><span></span>'; t.lastChild.textContent = text;
  $('#toasts').appendChild(t);
  setTimeout(() => { t.classList.add('out'); setTimeout(() => t.remove(), 400); }, 4200);
}
function openModal(el) { el.classList.remove('hidden', 'closing'); }
function closeModal(el) { if (el.classList.contains('hidden')) return; el.classList.add('closing'); setTimeout(() => { el.classList.add('hidden'); el.classList.remove('closing'); }, 300); }

/* ================= jelzőszerver ================= */
const signal = (() => {
  let ws = null, retry = 0, pingT = null, handlers = {}, wantUrl = null, closedByUs = false;
  const pill = $('#serverPill');
  const setPill = (state, text) => { pill.className = 'server-pill ' + state; pill.lastChild.textContent = text; };
  function connect(url) {
    wantUrl = url;
    if (ws) { closedByUs = true; ws.close(); }
    closedByUs = false;
    setPill('', 'Kapcsolódás…');
    let sock;
    try { sock = new WebSocket(url); } catch { setPill('bad', 'Hibás szervercím'); return; }
    ws = sock;
    sock.onopen = () => {
      retry = 0;
      sock.send(JSON.stringify({ type: 'register', id: localStorage.getItem('gc.id') || undefined, name: S.name }));
      clearInterval(pingT); pingT = setInterval(() => send({ type: 'ping' }), 20000);
    };
    sock.onmessage = e => { const m = safeJSON(e.data); if (!m) return; if (m.type === 'registered') setPill('ok', 'Online'); (handlers[m.type] || []).forEach(fn => fn(m)); };
    sock.onclose = () => {
      if (sock !== ws) return;
      clearInterval(pingT);
      if (closedByUs) return;
      setPill('bad', 'Offline – újrapróbálás');
      setTimeout(() => { if (ws === sock) connect(wantUrl); }, Math.min(15000, 1000 * 2 ** retry++));
    };
  }
  const send = m => { if (ws && ws.readyState === 1) { ws.send(JSON.stringify(m)); return true; } return false; };
  const on = (t, fn) => (handlers[t] = handlers[t] || []).push(fn);
  return { connect, send, on };
})();

let myId = null, iceServers = [{ urls: 'stun:stun.l.google.com:19302' }];
signal.on('registered', m => { myId = m.id; iceServers = m.iceServers || iceServers; localStorage.setItem('gc.id', m.id); renderPair(); });

async function renderPair() {
  const id = myId || localStorage.getItem('gc.id');
  const box = $('#myIdDigits');
  box.innerHTML = '';
  [...(id ? fmtId(id) : '— — —')].forEach((ch, i) => {
    const s = document.createElement('span');
    if (ch === ' ') s.className = 'gap'; else { s.className = 'd'; s.textContent = ch; s.style.animationDelay = i * 45 + 'ms'; }
    box.appendChild(s);
  });
  const base = httpUrl(S.server) + '/cam';
  $('#camHost').textContent = base.replace(/^https?:\/\//, '');
  $('#qrWrap').classList.toggle('blur', !myId);
  if (!id) return;
  try {
    const r = await api.qr(`${base}#${id}-${pairKey()}`);
    if (!r) return;
    const [d, n] = r, q = 2;
    const svg = $('#qrSvg');
    svg.setAttribute('viewBox', `${-q} ${-q} ${n + 2 * q} ${n + 2 * q}`);
    svg.innerHTML = `<path d="${d}"/>`;
  } catch (e) { console.warn(e); }
}

/* ================= telefon kapcsolat ================= */
const cam = { phone: null, name: '', pending: null, state: 'idle', info: null, previewSeq: 0, statsT: null, live: false };

signal.on('incoming', m => {
  // egyszerre egy telefon: az új átveszi a helyet
  signal.send({ type: 'accept', to: m.from });
});
signal.on('signal', async m => {
  const d = m.data || {};
  if (d.sdp) {
    const trusted = d.key && d.key === pairKey() && S.autoAccept;
    const go = () => answerPhone(m.from, m.name, d);
    if (trusted) go();
    else {
      cam.pending = { from: m.from, name: d.device || m.name, go };
      $('#inName').textContent = d.device || 'Egy telefon';
      $('#inAvatar').textContent = (d.device || '?')[0].toUpperCase();
      openModal($('#incomingModal'));
      TAURI && TAURI.window.getCurrentWindow().requestUserAttention(2).catch(() => {});
    }
  }
  if (d.candidate && m.from === cam.phone) api.candidate(d.candidate).catch(() => {});
});
signal.on('hangup', m => { if (m.from === cam.phone) { toast('A telefon befejezte a közvetítést'); dropPhone(false); } });
$('#acceptBtn').onclick = () => { const p = cam.pending; cam.pending = null; closeModal($('#incomingModal')); if (p) p.go(); };
$('#rejectBtn').onclick = () => { const p = cam.pending; cam.pending = null; closeModal($('#incomingModal')); if (p) signal.send({ type: 'reject', to: p.from }); };

async function answerPhone(from, name, d) {
  if (cam.phone && cam.phone !== from) signal.send({ type: 'hangup', to: cam.phone });
  cam.phone = from; cam.name = d.device || (name || '').replace(/^GlassCam · /, '') || 'Telefon';
  cam.info = null;
  setState('connecting');
  try {
    pushOpts();
    const ans = await api.offer(d.sdp, iceServers);
    signal.send({ type: 'signal', to: from, data: { sdp: ans } });
  } catch (e) {
    toast('A kapcsolat nem jött létre: ' + e, 'bad');
    dropPhone(true);
  }
}
async function dropPhone(notify) {
  if (notify && cam.phone) signal.send({ type: 'hangup', to: cam.phone });
  cam.phone = null; cam.info = null;
  await api.hang().catch(() => {});
  setState('idle');
}
$('#disconnect').onclick = () => dropPhone(true);

function setState(st) {
  cam.state = st;
  const on = st !== 'idle';
  $('#pairBox').classList.toggle('hidden', on);
  $('#phoneBox').classList.toggle('hidden', !on);
  $('#liveBadge').classList.toggle('hidden', st !== 'live');
  $('#phName').textContent = cam.name || 'Telefon';
  $('#phSub').textContent = st === 'live' ? 'Élő kép' : st === 'connecting' ? 'Kapcsolódás…' : '';
  ['#cFlip', '#cTorch', '#cMic', '#cPause'].forEach(s => $(s).disabled = st !== 'live');
  if (!on) { cam.enc = null; $('#batt').classList.add('hidden'); $('#zoomCtl').classList.add('hidden'); setLive(false); $('#pvEmptyT').textContent = 'Várakozás a telefonra'; $('#pvEmptyS').textContent = 'A programokban addig a GlassCam várakozó képe látszik.'; }
  else if (st === 'connecting') { $('#pvEmptyT').textContent = 'Kapcsolódás a telefonhoz…'; $('#pvEmptyS').textContent = cam.name; }
  clearInterval(cam.statsT);
  if (on) cam.statsT = setInterval(pollStats, 1000);
  else { $('#pvStats').classList.add('hidden'); $('#phStats').innerHTML = ''; }
}

/* ----- a motor eseményei ----- */
if (api) {
  api.on('cam-ice', p => { if (cam.phone) signal.send({ type: 'signal', to: cam.phone, data: { candidate: p.candidate } }); });
  api.on('cam-state', p => {
    if (p.state === 'connected') { setState('live'); toast(`${cam.name} csatlakozott`, 'ok'); }
    else if (p.state === 'failed') { toast('A kapcsolat a telefonnal megszakadt', 'bad'); cam.phone && dropPhone(false); }
  });
  api.on('cam-dc', p => { const m = safeJSON(p.data); if (m && m.t === 'info') onInfo(m); else if (m && m.t === 'enc') cam.enc = m; });
  api.on('cam-use', p => {
    const b = $('#useBadge');
    b.classList.toggle('on', !!p.inUse);
    b.lastChild.textContent = p.inUse ? 'Egy program használja' : 'Egyik program sem használja';
  });
}

function onInfo(m) {
  cam.info = m;
  if (m.device) { cam.name = m.device; $('#phName').textContent = m.device; }
  $('#phSub').textContent = `${m.facing === 'user' ? 'Előlapi' : 'Hátlapi'} kamera${m.paused ? ' · szünet' : ''}`;
  if (m.battery != null) {
    $('#batt').classList.remove('hidden');
    $('#battFill').style.width = m.battery + '%';
    $('#battTxt').textContent = (m.charging ? '⚡' : '') + m.battery + '%';
    $('#batt').classList.toggle('low', m.battery < 20 && !m.charging);
  }
  $('#cTorch').disabled = !m.torchOk; $('#cTorch').classList.toggle('on', !!m.torch);
  $('#cMic').classList.toggle('on', !!m.mic);
  $('#cPause').classList.toggle('on', !!m.paused);
  api.paused(!!m.paused).catch(() => {});
  if (m.res) { S.res = normRes(m.res); setSeg('#resSeg', S.res); }
  if (m.wantFps) { S.fps = m.wantFps; setSeg('#fpsSeg', m.wantFps); }
  if (m.br) { S.br = normBr(m.br); setSeg('#brSeg', S.br); }
  if (m.zoom != null) { $('#zoomCtl').classList.remove('hidden'); $('#zoom').value = m.zoom; $('#zoomOut').textContent = (+m.zoom).toFixed(1) + '×'; FX.fillRange($('#zoom')); }
  if (S.mic !== !!m.mic) { S.mic = !!m.mic; pushOpts(); }
}
const sendPhone = obj => api.send(JSON.stringify(Object.assign({ t: 'set' }, obj))).catch(e => toast('A telefon nem válaszol: ' + e, 'bad'));

/* ----- előnézet ----- */
// Éles előnézet: NV12 kép (legfeljebb 1280×720) WebGL-lel, a színátalakítás a videokártyán fut
function nv12Renderer(pv) {
  const glv = (() => {
  const gl = pv.getContext('webgl', { alpha: false, antialias: false, preserveDrawingBuffer: false });
  if (!gl) return null;
  const sh = (t, src) => { const o = gl.createShader(t); gl.shaderSource(o, src); gl.compileShader(o); return o; };
  const pr = gl.createProgram();
  gl.attachShader(pr, sh(gl.VERTEX_SHADER, 'attribute vec2 p;varying vec2 v;void main(){v=vec2(p.x*.5+.5,.5-p.y*.5);gl_Position=vec4(p,0.,1.);}'));
  gl.attachShader(pr, sh(gl.FRAGMENT_SHADER, 'precision mediump float;varying vec2 v;uniform sampler2D ty,tc;void main(){float y=1.1644*(texture2D(ty,v).r-.0627);vec2 c=texture2D(tc,v).ra-.502;gl_FragColor=vec4(clamp(vec3(y+1.596*c.y,y-.3918*c.x-.813*c.y,y+2.0172*c.x),0.,1.),1.);}'));
  gl.linkProgram(pr); gl.useProgram(pr);
  gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
  gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 1, -1, -1, 1, 1, 1]), gl.STATIC_DRAW);
  const loc = gl.getAttribLocation(pr, 'p'); gl.enableVertexAttribArray(loc); gl.vertexAttribPointer(loc, 2, gl.FLOAT, false, 0, 0);
  const tex = i => { const t = gl.createTexture(); gl.activeTexture(gl.TEXTURE0 + i); gl.bindTexture(gl.TEXTURE_2D, t); for (const [k, v] of [[gl.TEXTURE_MIN_FILTER, gl.LINEAR], [gl.TEXTURE_MAG_FILTER, gl.LINEAR], [gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE], [gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE]]) gl.texParameteri(gl.TEXTURE_2D, k, v); return t; };
  const ty = tex(0), tc = tex(1);
  gl.uniform1i(gl.getUniformLocation(pr, 'ty'), 0); gl.uniform1i(gl.getUniformLocation(pr, 'tc'), 1);
  gl.pixelStorei(gl.UNPACK_ALIGNMENT, 1);
  return (buf, w, h) => {
    if (pv.width !== w || pv.height !== h) { pv.width = w; pv.height = h; gl.viewport(0, 0, w, h); }
    gl.activeTexture(gl.TEXTURE0); gl.bindTexture(gl.TEXTURE_2D, ty);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.LUMINANCE, w, h, 0, gl.LUMINANCE, gl.UNSIGNED_BYTE, new Uint8Array(buf, 12, w * h));
    gl.activeTexture(gl.TEXTURE1); gl.bindTexture(gl.TEXTURE_2D, tc);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.LUMINANCE_ALPHA, w / 2, h / 2, 0, gl.LUMINANCE_ALPHA, gl.UNSIGNED_BYTE, new Uint8Array(buf, 12 + w * h, w * h / 2));
    gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
  };
})();
  if (glv) return glv;
  // tartalék, ha nincs WebGL: NV12 → RGBA a processzoron
  let pctx = null, pvImg = null;
  return (buf, w, h) => {
  if (!pctx) pctx = pv.getContext('2d');
  if (pv.width !== w || pv.height !== h) { pv.width = w; pv.height = h; pvImg = null; }
  if (!pvImg) pvImg = pctx.createImageData(w, h);
  const Y = new Uint8Array(buf, 12, w * h), C = new Uint8Array(buf, 12 + w * h, w * h / 2), o = pvImg.data;
  for (let r = 0; r < h; r++) for (let c = 0; c < w; c++) {
    const y = Math.max(0, Y[r * w + c] - 16) * 298, ci = (r >> 1) * w + (c & ~1), d = C[ci] - 128, e = C[ci + 1] - 128, i = (r * w + c) * 4;
    o[i] = (y + 409 * e + 128) >> 8; o[i + 1] = (y - 100 * d - 208 * e + 128) >> 8; o[i + 2] = (y + 516 * d + 128) >> 8; o[i + 3] = 255;
  }
  pctx.putImageData(pvImg, 0, 0);
  };
}
window.nv12Renderer = nv12Renderer;
const pv = $('#pv'), drawPv = nv12Renderer(pv);
function setLive(on) { cam.live = on; $('#pvFrame').classList.toggle('live', on); }
async function previewLoop() {
  if (cam.state !== 'idle' && !document.hidden && !$('#view-home').classList.contains('hidden')) {
    try {
      const buf = await api.preview(cam.previewSeq);
      if (buf && buf.byteLength > 12) {
        const dv = new DataView(buf);
        cam.previewSeq = Number(dv.getBigUint64(0, true));
        const w = dv.getUint16(8, true), h = dv.getUint16(10, true);
        if (buf.byteLength >= 12 + w * h * 3 / 2) drawPv(buf, w, h);
        if (!cam.live) setLive(true);
        cam.lastPv = performance.now();
      } else if (cam.live && performance.now() - (cam.lastPv || 0) > 2500) setLive(false);
    } catch {}
  }
  // élő képnél ~30 kép/mp, egyébként ritkán néz rá (nem ébreszti fölöslegesen a gépet)
  setTimeout(() => requestAnimationFrame(previewLoop), cam.state === 'idle' || document.hidden ? 500 : 28);
}

/* ----- statisztika ----- */
const cls = (v, g, m) => v == null ? '' : v <= g ? 'good' : v <= m ? 'mid' : 'bad';
async function pollStats() {
  let s; try { s = await api.stats(); } catch { return; }
  const box = $('#pvStats');
  const chips = [];
  if (s.inW) chips.push([`${s.inW}×${s.inH} → ${s.outW}×${s.outH}`, '']);
  chips.push([`${s.fps} fps`, s.fps >= 24 ? 'good' : s.fps >= 15 ? 'mid' : 'bad']);
  if (s.kbps) chips.push([(s.kbps / 1000).toFixed(1) + ' Mbit/s', '']);
  if (s.rtt != null) chips.push([`${s.rtt} ms`, cls(s.rtt, 40, 120)]);
  if (s.route && s.route !== '—') chips.push([s.route, s.route.startsWith('TURN') ? 'mid' : 'good']);
  const enc = cam.enc;
  if (enc && enc.codec) chips.push([enc.codec + (enc.hw === true ? ' · hardveres' : enc.hw === false ? ' · szoftveres' : ''), enc.hw === false ? 'mid' : 'good']);
  if (enc && enc.limit === 'cpu') chips.push(['Telefon túlterhelt: próbáld 30 fps-sel', 'bad']);
  else if (enc && enc.limit === 'bandwidth') chips.push(['Gyenge Wi-Fi: a minőség ideiglenesen csökkent', 'mid']);
  box.innerHTML = '';
  chips.forEach(([t, c]) => { const sp = document.createElement('span'); sp.textContent = t; if (c) sp.className = c; box.appendChild(sp); });
  box.classList.toggle('hidden', cam.state !== 'live');
  const st = [
    ['Kép', s.inW ? `${s.inW}×${s.inH}` : '—', ''],
    ['Képkocka', `${s.fps} / mp`, s.fps >= 24 ? 'good' : s.fps >= 15 ? 'mid' : 'bad'],
    ['Késleltetés (hálózat)', s.rtt != null ? `${s.rtt} ms` : '—', cls(s.rtt, 40, 120)],
    ['Dekódolás', `${(+s.decodeMs).toFixed(1)} ms`, cls(s.decodeMs, 12, 25)],
    ['Kódoló (telefon)', enc && enc.codec ? (enc.hw === true ? 'Hardveres ' : enc.hw === false ? 'Szoftveres ' : '') + enc.codec : '—', enc && enc.hw === false ? 'mid' : enc && enc.codec ? 'good' : ''],
  ];
  $('#phStats').innerHTML = st.map(([k, v, c]) => `<div class="ph-stat ${c}"><small>${k}</small><b>${v}</b></div>`).join('');
}

/* ----- vezérlők ----- */
function pushOpts() { api.opts({ mode: S.mode, rotate: S.rotate, mirror: S.mirror, outHeight: +S.outHeight, mic: !!S.mic }).catch(() => {}); }
function setSeg(sel, v) {
  const seg = $(sel), btns = [...seg.querySelectorAll('button')];
  const i = btns.findIndex(b => String(b.dataset.v) === String(v));
  btns.forEach((b, j) => b.classList.toggle('on', j === i));
  if (i >= 0) seg.querySelector('.seg-pill').style.transform = `translateX(${i * 100}%)`;
}
function bindSeg(sel, key, num, onChange) {
  setSeg(sel, S[key]);
  $$(sel + ' button').forEach(b => b.onclick = () => { S[key] = num ? +b.dataset.v : b.dataset.v; setSeg(sel, S[key]); saveSettings(); onChange(S[key]); });
}
bindSeg('#modeSeg', 'mode', false, pushOpts);
bindSeg('#resSeg', 'res', true, v => cam.state === 'live' && sendPhone({ res: v }));
bindSeg('#fpsSeg', 'fps', true, v => cam.state === 'live' && sendPhone({ fps: v }));
bindSeg('#brSeg', 'br', true, v => cam.state === 'live' && sendPhone({ br: v }));
$('#cMirror').classList.toggle('on', S.mirror);
$('#cMirror').onclick = () => { S.mirror = !S.mirror; $('#cMirror').classList.toggle('on', S.mirror); saveSettings(); pushOpts(); };
$('#cRotate').onclick = () => { S.rotate = (S.rotate + 90) % 360; saveSettings(); pushOpts(); toast(`Forgatás: ${S.rotate}°`); $('#cRotate').classList.toggle('on', S.rotate !== 0); };
$('#cRotate').classList.toggle('on', S.rotate !== 0);
$('#cFlip').onclick = () => sendPhone({ facing: cam.info && cam.info.facing === 'user' ? 'environment' : 'user' });
$('#cTorch').onclick = () => sendPhone({ torch: !(cam.info && cam.info.torch) });
$('#cMic').onclick = () => { const on = !(cam.info && cam.info.mic); S.mic = on; pushOpts(); sendPhone({ mic: on }); if (on) refreshMic(true); };
$('#cPause').onclick = () => sendPhone({ paused: !(cam.info && cam.info.paused) });
let zoomT; $('#zoom').oninput = e => { $('#zoomOut').textContent = (+e.target.value).toFixed(1) + '×'; clearTimeout(zoomT); zoomT = setTimeout(() => sendPhone({ zoom: +e.target.value }), 60); };

/* ================= virtuális kamera és mikrofon állapot ================= */
async function refreshVcam(install) {
  let st = null, err = null;
  if (install) { try { await api.vcamEnsure(); } catch (e) { err = String(e); } }
  try { st = await api.vcamStatus(); } catch (e) { err = err || String(e); }
  const ok = st && (st.user || st.machine);
  $('#vcamFeat').classList.toggle('ok', !!ok); $('#vcamFeat').classList.toggle('bad', !ok);
  $('#vcamT').textContent = ok ? 'GlassCam kamera kész' : 'A kamera nincs telepítve';
  $('#vcamS').textContent = ok ? 'A programokban „GlassCam”-ként válaszd' : (err || 'kattints a telepítéshez');
  const box = $('#vcamBox'); box.classList.toggle('ok', !!ok); box.classList.toggle('bad', !ok);
  $('#vcamText').textContent = ok ? (st.machine ? 'Telepítve minden programnak' : 'Telepítve (a saját felhasználódnak)') : 'Nincs telepítve';
  $('#vcamHint').textContent = ok && !st.machine
    ? 'Ha egy rendszergazdaként futó program (pl. így indított OBS) nem látja, telepítsd minden programnak (egyszeri rendszergazdai engedély).'
    : ok ? 'Discordban, Teamsben, Zoomban, OBS-ben és a böngészőkben a „GlassCam” kamerát válaszd.' : (err || '');
}
$('#vcamFeat').onclick = () => { if (!$('#vcamFeat').classList.contains('ok')) refreshVcam(true); else toast('A programok kameraválasztójában a „GlassCam” nevűt válaszd', 'ok'); };
$('#vcamMachine').onclick = async () => { try { await api.vcamMachine(); toast('Telepítve minden programnak', 'ok'); } catch (e) { toast('Nem sikerült: ' + e, 'bad'); } refreshVcam(false); };
$('#vcamRemove').onclick = async () => { try { await api.vcamRemove(); toast('A virtuális kamera eltávolítva. A következő indításkor újra települ.'); } catch (e) { toast('Nem sikerült: ' + e, 'bad'); } refreshVcam(false); };

async function refreshMic(warn) {
  let st = { device: null }; try { st = await api.micStatus(); } catch {}
  $('#micFeat').classList.toggle('ok', !!st.device); $('#micFeat').classList.toggle('bad', !st.device);
  $('#micT').textContent = st.device ? 'Virtuális mikrofon kész' : 'Nincs virtuális mikrofon';
  $('#micS').textContent = st.device ? '„CABLE Output”-ként válaszd' : 'a telefon hangjához: VB-CABLE';
  const box = $('#micHost'); box.classList.toggle('ok', !!st.device); box.classList.toggle('bad', !st.device);
  $('#micHostText').textContent = st.device ? `Virtuális mikrofon: ${st.device}${st.running ? ' · élő' : ''}` : 'Nincs virtuális mikrofon (VB-CABLE)';
  $('#micHostHint').textContent = st.device
    ? 'Ha a telefonon bekapcsolod a mikrofont, a hangja a „CABLE Output” mikrofonon szól. Discordban, Teamsben ezt válaszd bemenetnek.'
    : 'Hogy a telefon mikrofonja mikrofonként jelenjen meg ezen a gépen, telepítsd az ingyenes VB-CABLE meghajtót (egyszeri, újraindítás után működik).';
  $('#micInstall').classList.toggle('hidden', !!st.device);
  if (warn && !st.device) toast('A telefon hangjához telepítsd a VB-CABLE-t (Beállítások → Mikrofon)', 'bad');
}
$('#proBadge').onclick = () => { $$('.nav-btn')[1].click(); };
$('#micFeat').onclick = () => { $$('.nav-btn')[2].click(); };
$('#micInstall').onclick = () => api.openUrl('https://vb-audio.com/Cable/').catch(e => toast(String(e), 'bad'));

/* ================= navigáció ================= */
$$('.nav-btn').forEach((b, i) => b.onclick = () => {
  $$('.nav-btn').forEach(x => x.classList.toggle('active', x === b));
  $('.nav-indicator').style.transform = `translateY(${i * 60}px)`;
  $$('.view').forEach(v => v.classList.toggle('active', v.id === 'view-' + b.dataset.view));
  if (b.dataset.view === 'settings') { refreshMic(false); refreshVcam(false); }
  if (b.dataset.view === 'pro' && window.PRO) PRO.show();
  $$('#view-' + b.dataset.view + ' .reveal').forEach(el => { el.style.animation = 'none'; void el.offsetWidth; el.style.animation = ''; });
});
$$('[data-win]').forEach(b => b.onclick = () => ({ min: api.minimize, max: api.maximize, close: api.close })[b.dataset.win]());
document.addEventListener('visibilitychange', () => FX.pause(document.hidden));
$('#qrWrap').onclick = () => { const id = myId || localStorage.getItem('gc.id'); if (id) navigator.clipboard.writeText(`${httpUrl(S.server)}/cam#${id}-${pairKey()}`).then(() => toast('Telefonos link a vágólapon', 'ok')); };

/* ================= beállítások felület ================= */
function bindSettings() {
  $('#setOut').value = String(S.outHeight);
  $('#setOut').onchange = e => { S.outHeight = +e.target.value; saveSettings(); pushOpts(); toast('Kimeneti felbontás: ' + (S.outHeight === 720 ? '1280×720' : '1920×1080'), 'ok'); };
  $('#setServer').value = S.server; $('#setName').value = S.name;
  $('#saveNet').onclick = () => {
    S.server = wsUrl($('#setServer').value) || DEFAULTS.server; $('#setServer').value = S.server;
    S.name = $('#setName').value.trim() || S.name; saveSettings();
    signal.connect(wsUrl(S.server)); renderPair(); toast('Mentve, újracsatlakozás…', 'ok');
  };
  $('#newKey').onclick = () => { localStorage.removeItem('gc.key'); renderPair(); toast('Új QR-kód készült', 'ok'); };
  $('#setFx').checked = S.fx; FX.setParticles(S.fx);
  $('#setFx').onchange = e => { S.fx = e.target.checked; FX.setParticles(S.fx); saveSettings(); };
  $('#setTilt').checked = S.tilt; FX.setTilt(S.tilt);
  $('#setTilt').onchange = e => { S.tilt = e.target.checked; FX.setTilt(S.tilt); saveSettings(); };
  $('#setAutoAccept').checked = S.autoAccept;
  $('#setAutoAccept').onchange = e => { S.autoAccept = e.target.checked; saveSettings(); };
}

/* ================= frissítések (GitHub Releases) ================= */
let appVersion = '0.0.0', pendingUpdate = null;
const normRepo = v => { v = String(v || '').trim().replace(/\.git$/, '').replace(/\/+$/, ''); const m = /github\.com\/([^/]+\/[^/]+)/i.exec(v); return m ? m[1] : v; };
const verNum = v => String(v || '').replace(/^v/i, '').split(/[.\-+]/).slice(0, 3).map(x => parseInt(x, 10) || 0);
const newer = (a, b) => { const x = verNum(a), y = verNum(b); for (let i = 0; i < 3; i++) if (x[i] !== y[i]) return x[i] > y[i]; return false; };
async function checkUpdate(manual) {
  // a GlassHubon belül a Hub frissít egyben: ne fogyasszuk a GitHub API keretét
  if (document.documentElement.classList.contains('embedded')) return;
  const repo = normRepo(S.updateRepo), st = $('#updStatus');
  if (!/^[\w.-]+\/[\w.-]+$/.test(repo)) { if (manual) st.textContent = 'Add meg a GitHub tárolót (felhasználó/tároló).'; return; }
  if (manual) st.textContent = 'Keresés…';
  try {
    const r = await fetch(`https://api.github.com/repos/${repo}/releases/latest`, { headers: { Accept: 'application/vnd.github+json' } });
    if (r.status === 404) { if (manual) st.textContent = 'Még nincs kiadás (Release) ebben a tárolóban.'; return; }
    if (!r.ok) throw new Error('HTTP ' + r.status);
    const rel = await r.json();
    const asset = (rel.assets || []).find(a => /^glasscam.*\.exe$/i.test(a.name));
    if (!newer(rel.tag_name, appVersion)) { st.textContent = `A legfrissebb verziót használod (v${appVersion}).`; return; }
    if (!asset) { st.textContent = `Van új kiadás (${rel.tag_name}), de nincs benne GlassCam.exe.`; return; }
    pendingUpdate = { tag: rel.tag_name, url: asset.browser_download_url };
    st.textContent = `Új verzió: ${rel.tag_name}`;
    $('#ubTitle').textContent = `Új verzió érhető el: ${rel.tag_name}`; $('#ubSub').textContent = `Jelenlegi: v${appVersion}`;
    $('#updBanner').classList.remove('hidden');
  } catch (e) { if (manual) st.textContent = 'Nem sikerült ellenőrizni: ' + e.message; }
}
$('#ubLater').onclick = () => $('#updBanner').classList.add('hidden');
$('#ubInstall').onclick = async () => {
  if (!pendingUpdate) return;
  const b = $('#ubInstall'); b.classList.add('loading'); b.querySelector('.btn-label').textContent = 'Letöltés';
  try { await dropPhone(true); await api.installUpdate(pendingUpdate.url); }
  catch (e) { b.classList.remove('loading'); b.querySelector('.btn-label').textContent = 'Frissítés'; toast('Frissítés sikertelen: ' + (e.message || e), 'bad'); }
};
$('#checkUpd').onclick = () => { S.updateRepo = normRepo($('#setRepo').value); $('#setRepo').value = S.updateRepo; saveSettings(); checkUpdate(true); };

/* ================= indulás ================= */
(async () => {
  const info = await api.info();
  appVersion = info.version || appVersion;
  S.updateRepo = normRepo(S.updateRepo); $('#setRepo').value = S.updateRepo || '';
  if (!S.name) { S.name = info.hostname; saveSettings(); }
  bindSettings();
  $('#about').textContent = `GlassCam v${info.version} · Tauri + Rust · WebView2 ${navigator.userAgent.match(/Edg\/([\d.]+)/)?.[1] || navigator.userAgent.match(/Chrome\/([\d.]+)/)?.[1] || '—'}`;
  const init = await api.init().catch(() => ({}));
  if (init && init.shmError) toast('A virtuális kamera memóriája nem nyitható: ' + init.shmError, 'bad');
  pushOpts();
  renderPair();
  signal.connect(wsUrl(S.server));
  setState('idle');
  previewLoop();
  refreshVcam(true);
  refreshMic(false);
  setTimeout(() => checkUpdate(false), 3000);
  setInterval(() => checkUpdate(false), 6 * 3600 * 1000);
})();
addEventListener('beforeunload', () => { if (cam.phone) signal.send({ type: 'hangup', to: cam.phone }); });
