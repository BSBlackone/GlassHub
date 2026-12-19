// GlassStudio – AI kép- és videógenerálás (helyi stable-diffusion.cpp motor vagy fal.ai felhő)
'use strict';

const STYLES = [
  { id: '', name: 'Nincs' },
  { id: 'glass', name: 'Glass', p: 'glassmorphism style, frosted translucent glass, soft light refraction, glowing purple and cyan aurora gradients, dark background, depth of field, ultra detailed' },
  { id: 'photo', name: 'Fotó', p: 'photorealistic, natural light, 35mm photograph, sharp focus, high detail' },
  { id: 'cinema', name: 'Filmes', p: 'cinematic shot, dramatic lighting, anamorphic lens, film grain, color graded' },
  { id: 'anime', name: 'Anime', p: 'anime style, cel shading, vibrant colors, clean line art' },
  { id: '3d', name: '3D', p: '3D render, octane render, soft studio lighting, high detail, smooth materials' },
  { id: 'paint', name: 'Festmény', p: 'oil painting, visible brush strokes, rich colors, fine art' },
  { id: 'neon', name: 'Neon', p: 'cyberpunk neon lights, night, wet reflections, cinematic' },
];
const ASPECTS = {
  image: [{ id: '1:1', w: 1024, h: 1024 }, { id: '16:9', w: 1344, h: 768 }, { id: '9:16', w: 768, h: 1344 }, { id: '4:3', w: 1152, h: 896 }, { id: '3:4', w: 896, h: 1152 }],
  video: [{ id: '16:9', w: 832, h: 480 }, { id: '9:16', w: 480, h: 832 }, { id: '1:1', w: 624, h: 624 }],
};
const CLOUD = {
  image: [
    { ep: 'fal-ai/flux/schnell', name: 'FLUX.1 schnell – olcsó, gyors' },
    { ep: 'fal-ai/z-image/turbo', name: 'Z-Image Turbo' },
    { ep: 'fal-ai/flux-2-pro', name: 'FLUX.2 pro – csúcsminőség' },
    { ep: 'fal-ai/nano-banana-2', name: 'Nano Banana 2' },
  ],
  video: [
    { ep: 'fal-ai/kling-video/v3/pro/text-to-video', i2v: 'fal-ai/kling-video/v3/pro/image-to-video', name: 'Kling 3 Pro' },
    { ep: 'bytedance/seedance-2.5/us/text-to-video', i2v: 'bytedance/seedance-2.5/us/image-to-video', name: 'Seedance 2.5' },
    { ep: 'minimax/h3-max/text-to-video', i2v: 'minimax/h3-max/image-to-video', name: 'MiniMax H3 Max' },
  ],
};

const S = {
  st: null, kind: 'image', src: 'local', style: 'glass', aspect: { image: '1:1', video: '16:9' },
  init: '', busy: false, last: null, gallery: [], galFilter: 'all', dl: {},
};
const media = file => TAURI ? TAURI.core.convertFileSrc(file, 'gstudio') : file;
const pref = (k, v) => { try { if (v === undefined) return JSON.parse(localStorage.getItem('studio.' + k)); localStorage.setItem('studio.' + k, JSON.stringify(v)); } catch { return null; } };

/* ---------- segédek ---------- */
function seg(el, val, cb) {
  const btns = [...el.querySelectorAll('button')];
  const set = v => { btns.forEach(b => b.classList.toggle('on', b.dataset.v === v)); el.classList.toggle('right', btns[1].dataset.v === v); };
  btns.forEach(b => b.onclick = () => { set(b.dataset.v); cb(b.dataset.v); });
  set(val);
  return set;
}
function rangeFill(r) { const p = (r.value - r.min) / (r.max - r.min) * 100; r.style.setProperty('--fill', p + '%'); }
function bindRange(id, out, fmt) {
  const r = $('#' + id);
  const upd = () => { rangeFill(r); $('#' + out).textContent = fmt(+r.value); };
  r.addEventListener('input', upd);
  return upd;
}
function kv(el, pairs) { el.innerHTML = pairs.filter(p => p[1] !== '' && p[1] != null).map(([k, v]) => `<div class="k"><small>${esc(k)}</small><b title="${esc(v)}">${esc(v)}</b></div>`).join(''); }
const curModel = () => S.st && S.st.models.find(m => m.id === $('#model').value);
const curAspect = () => ASPECTS[S.kind].find(a => a.id === S.aspect[S.kind]) || ASPECTS[S.kind][0];
const fname = p => (p || '').split(/[\\/]/).pop();

/* ---------- állapot ---------- */
async function refresh() {
  try { S.st = await api.call('ai_state'); } catch (e) { toast(errText(e), 'bad'); return; }
  renderModelSelect(); renderModels(); renderSettings(); updatePill();
}
function updatePill() {
  if (S.busy) return;
  const st = S.st;
  if (!st) return;
  const any = st.models.some(m => m.installed);
  if (st.engine && any) setPill('Helyi motor kész', 'ok', 'A helyi AI motor és legalább egy modell telepítve');
  else if (st.settings.has_key) setPill('Felhő kész', 'ok', 'fal.ai kulcs beállítva');
  else setPill('Telepítésre vár', '', 'Töltsd le a motort és egy modellt a Modellek fülön');
}

/* ---------- Alkotás: mód, modell, mezők ---------- */
function renderModelSelect() {
  const sel = $('#model'); const prev = sel.value || pref('model.' + S.src + '.' + S.kind);
  let html = '';
  if (S.src === 'local') {
    const list = (S.st ? S.st.models : []).filter(m => m.kind === S.kind);
    html = list.map(m => `<option value="${m.id}">${esc(m.name)}${m.installed ? '' : ' – nincs letöltve'}</option>`).join('');
  } else {
    html = CLOUD[S.kind].map(m => `<option value="${m.ep}">${esc(m.name)}</option>`).join('') + '<option value="custom">Egyéni fal.ai modell…</option>';
  }
  sel.innerHTML = html;
  if (prev && [...sel.options].some(o => o.value === prev)) sel.value = prev;
  else if (S.src === 'local') { const inst = [...sel.options].find(o => !/nincs letöltve/.test(o.text)); if (inst) sel.value = inst.value; }
  onModel(false);
}
function onModel(user) {
  const m = curModel();
  $('#customWrap').classList.toggle('hidden', !(S.src === 'cloud' && $('#model').value === 'custom'));
  if (user) pref('model.' + S.src + '.' + S.kind, $('#model').value);
  if (m) {
    $('#steps').value = m.steps; $('#cfg').value = m.cfg;
    if (m.frames) $('#frames').value = m.frames;
    updSteps(); updCfg(); updFrames();
  }
  applyKind();
}
function applyKind() {
  const vid = S.kind === 'video', loc = S.src === 'local';
  document.querySelectorAll('.video-only').forEach(e => e.classList.toggle('is-hidden-kind', !vid || (e.classList.contains('local-only') && !loc) || (e.classList.contains('cloud-only') && loc)));
  document.querySelectorAll('.image-only').forEach(e => e.classList.toggle('is-hidden-kind', vid));
  document.querySelectorAll('.local-only:not(.video-only)').forEach(e => e.classList.toggle('is-hidden-kind', !loc));
  document.querySelectorAll('.cloud-only:not(.video-only)').forEach(e => e.classList.toggle('is-hidden-kind', loc));
  // kiindulókép: helyi képnél (kép → kép), Wan 2.2 és felhős videónál (kép → videó)
  const m = curModel();
  const initOk = !vid ? (loc || false) : (loc ? !!(m && m.i2v) : true);
  $('#initField').classList.toggle('is-hidden-kind', !initOk);
  $('#initLabel').textContent = vid ? 'Kiindulókép (képből videó)' : 'Kiindulókép (átalakítás)';
  if (!initOk && S.init) setInit('');
  $('#strengthField').classList.toggle('hidden', !S.init || vid || !loc);
  $('#genLabel').textContent = vid ? 'Videó generálása' : 'Kép generálása';
  renderAspects(); hint();
}
function renderAspects() {
  $('#aspects').innerHTML = ASPECTS[S.kind].map(a => {
    const r = a.w / a.h, w = r >= 1 ? 14 : Math.round(14 * r), h = r >= 1 ? Math.round(14 / r) : 14;
    return `<button class="chip-btn ${a.id === S.aspect[S.kind] ? 'on' : ''}" data-a="${a.id}"><span class="ar" style="width:${w}px;height:${h}px"></span>${a.id}</button>`;
  }).join('');
  $('#aspects').querySelectorAll('button').forEach(b => b.onclick = () => { S.aspect[S.kind] = b.dataset.a; pref('aspect', S.aspect); renderAspects(); });
  const a = curAspect();
  $('#sizeOut').textContent = S.src === 'local' ? `${a.w}×${a.h}` : '';
}
function renderStyles() {
  $('#styles').innerHTML = STYLES.map(s => `<button class="chip-btn ${s.id === S.style ? 'on' : ''}" data-s="${s.id}">${esc(s.name)}</button>`).join('');
  $('#styles').querySelectorAll('button').forEach(b => b.onclick = () => { S.style = b.dataset.s; pref('style', S.style); renderStyles(); });
}
function hint() {
  const h = $('#genHint'), st = S.st;
  if (!st) { h.textContent = ''; return; }
  if (S.src === 'local') {
    const m = curModel();
    if (!st.engine) h.innerHTML = 'Előbb telepítsd a helyi motort a <a class="link" href="#" data-go="models">Modellek</a> fülön.';
    else if (m && !m.installed) h.innerHTML = `A(z) ${esc(m.name)} még nincs letöltve (${m.gb} GB) – <a class="link" href="#" data-go="models">letöltés</a>.`;
    else if (S.kind === 'video') h.textContent = 'Egy rövid videó a 3060 Ti-n kb. 3–10 perc.';
    else h.textContent = m && m.id === 'flux-schnell' ? 'Feliratot idézőjelben vagy NAGYBETŰVEL írj. Szöveghez a Z-Image jobb.' : 'Feliratot idézőjelben vagy NAGYBETŰVEL írj a képre.';
  } else {
    h.innerHTML = st.settings.has_key ? 'A felhős generálás fizetős (a fal.ai egyenlegedből).' : 'Add meg a fal.ai kulcsodat a <a class="link" href="#" data-go="settings">Beállításokban</a>.';
  }
}
document.addEventListener('click', e => { const a = e.target.closest('[data-go]'); if (a) { e.preventDefault(); goView(a.dataset.go); } });

const updSteps = bindRange('steps', 'stepsOut', v => v);
const updCfg = bindRange('cfg', 'cfgOut', v => v.toFixed(1));
const updFrames = bindRange('frames', 'framesOut', v => { const m = curModel(); const fps = (m && m.fps) || 16; return `${v} kocka · ${(v / fps).toFixed(1)} mp`; });
const updDur = bindRange('duration', 'durOut', v => v + ' mp');
const updStrength = bindRange('strength', 'strengthOut', v => Math.round(v * 100) + '%');

function setInit(p) {
  S.init = p || '';
  $('#initName').textContent = S.init ? fname(S.init) : 'Kép választása…';
  $('#initThumb').style.backgroundImage = S.init && TAURI ? `url("${TAURI.core.convertFileSrc(S.init)}")` : '';
  $('#initClear').classList.toggle('hidden', !S.init);
  $('#strengthField').classList.toggle('hidden', !S.init || S.kind === 'video' || S.src !== 'local');
}
$('#initPick').onclick = async () => { const p = await api.call('ai_pick_image').catch(() => null); if (p) setInit(p); };
$('#initClear').onclick = e => { e.preventDefault(); setInit(''); };
$('#seedDice').onclick = () => { $('#seed').value = String(Math.floor(Math.random() * 2147483647)); };
$('#modelHelp').onclick = e => { e.preventDefault(); goView(S.src === 'local' ? 'models' : 'settings'); };
$('#model').onchange = () => onModel(true);
$('#prompt').addEventListener('input', () => { const n = $('#prompt').value.length; $('#promptLen').textContent = n ? n + ' karakter' : ''; pref('prompt', $('#prompt').value); });
$('#prompt').addEventListener('keydown', e => { if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) { e.preventDefault(); generate(); } });

/* ---------- generálás ---------- */
function fullPrompt() {
  const p = $('#prompt').value.trim();
  const st = STYLES.find(s => s.id === S.style);
  return st && st.p ? `${p}, ${st.p}` : p;
}
function seedVal() { const v = $('#seed').value.trim(); return /^\d+$/.test(v) ? +v : -1; }

async function generate() {
  if (S.busy) { api.call('ai_cancel'); return; }
  const prompt = $('#prompt').value.trim();
  if (!prompt) { toast('Írd le, mit szeretnél látni', 'bad'); $('#prompt').focus(); return; }
  const a = curAspect();
  let call, args;
  if (S.src === 'local') {
    const m = curModel();
    if (!S.st.engine) { toast('Előbb telepítsd a helyi motort', 'bad'); goView('models'); return; }
    if (!m || !m.installed) { toast('Ez a modell még nincs letöltve', 'bad'); goView('models'); return; }
    call = 'ai_generate';
    args = { req: { model: m.id, prompt: fullPrompt(), negative: $('#negative').value, width: a.w, height: a.h, steps: +$('#steps').value, cfg: +$('#cfg').value, seed: seedVal(), frames: S.kind === 'video' ? +$('#frames').value : 0, init_image: S.init, strength: +$('#strength').value, style: S.style } };
  } else {
    if (!S.st.settings.has_key) { toast('Add meg a fal.ai kulcsodat', 'bad'); goView('settings'); return; }
    let ep = $('#model').value;
    if (ep === 'custom') ep = $('#customEp').value.trim();
    else if (S.init && S.kind === 'video') { const c = CLOUD.video.find(x => x.ep === ep); if (c && c.i2v) ep = c.i2v; }
    if (!ep) { toast('Add meg a modell azonosítóját', 'bad'); return; }
    call = 'ai_cloud';
    args = { req: { endpoint: ep, kind: S.kind, prompt: fullPrompt(), negative: $('#negative').value, width: a.w, height: a.h, seed: seedVal(), init_image: S.init, duration: S.kind === 'video' ? +$('#duration').value : 0, aspect: a.id, style: S.style } };
  }
  setBusy(true);
  try {
    const meta = await api.call(call, args);
    showResult(meta);
    toast(meta.kind === 'video' ? 'Kész a videó' : 'Kész a kép', 'ok');
    loadGallery();
  } catch (e) {
    const t = errText(e);
    if (t !== 'megszakítva') toast(t, 'bad'); else toast('Megszakítva');
  } finally { setBusy(false); }
}
$('#genBtn').onclick = generate;
$('#cancelBtn').onclick = () => api.call('ai_cancel');

let tStart = 0, tTimer = 0;
function setBusy(on) {
  S.busy = on;
  $('.stage').classList.toggle('working', on);
  $('#stageProg').classList.toggle('hidden', !on);
  $('#genBtn').classList.toggle('stop', on);
  $('#genLabel').textContent = on ? 'Megszakítás' : (S.kind === 'video' ? 'Videó generálása' : 'Kép generálása');
  clearInterval(tTimer);
  if (on) {
    tStart = Date.now();
    prog({ text: 'Indul…' });
    tTimer = setInterval(() => { if (!S.lastProg || !S.lastProg.step) $('#progSub').textContent = fmtDur((Date.now() - tStart) / 1000); }, 1000);
    setPill('Generálás…', 'busy', '');
  } else { S.lastProg = null; updatePill(); }
}
function prog(p) {
  S.lastProg = p;
  const ring_ = $('#progRing');
  const el = Math.round((Date.now() - tStart) / 1000);
  if (p.step && p.total) {
    const v = p.step / p.total * 100;
    $('#stageProg').classList.remove('indet');
    ring(ring_, v, Math.round(v) + '%', `${p.step}/${p.total}`);
    let eta = '';
    const m = /([\d.]+)s\/it/.exec(p.rate || ''), m2 = /([\d.]+)it\/s/.exec(p.rate || '');
    const spi = m ? +m[1] : m2 ? 1 / +m2[1] : 0;
    if (spi && p.phase === 'sample') eta = ` · még kb. ${fmtDur(spi * (p.total - p.step))}`;
    $('#progSub').textContent = `${fmtDur(el)} telt el${eta}`;
    if (p.phase === 'sample') setPill(`Generálás ${Math.round(v)}%`, 'busy', '');
  } else {
    $('#stageProg').classList.add('indet');
    ring(ring_, 28, '', '');
    $('#progSub').textContent = fmtDur(p.secs != null ? p.secs : el);
  }
  $('#progText').textContent = p.text || '';
}
api.on('ai-prog', p => { if (S.busy) prog(p); });

function showResult(meta) {
  S.last = meta;
  const box = $('#stageMedia');
  box.innerHTML = '';
  const url = media(meta.file);
  if (meta.kind === 'video' && !/\.avi$/i.test(meta.file)) {
    const v = document.createElement('video');
    v.src = url; v.controls = true; v.loop = true; v.autoplay = true; v.muted = true; v.playsInline = true;
    box.appendChild(v);
  } else if (meta.kind === 'video') {
    box.innerHTML = '<div class="empty-state"><b>A videó elkészült</b>Ezt a formátumot a beépített lejátszó nem tudja – nyisd meg a Megnyitás gombbal.</div>';
  } else {
    const i = new Image(); i.src = url; i.alt = meta.prompt || ''; box.appendChild(i);
  }
  $('#stageEmpty').classList.add('hidden');
  box.classList.remove('hidden');
  $('#stageBar').classList.remove('hidden');
  $('#resTitle').textContent = meta.prompt || '';
  $('#resTitle').title = meta.prompt_en ? 'A modell ezt kapta: ' + meta.prompt_en : '';
  const bits = [meta.model_name || meta.model, meta.width && meta.height ? `${meta.width}×${meta.height}` : '', meta.seed >= 0 ? 'seed ' + meta.seed : '', meta.secs ? fmtDur(meta.secs) : ''];
  $('#resSub').textContent = bits.filter(Boolean).join(' · ');
  $('#resInit').classList.toggle('hidden', meta.kind === 'video');
}
function reuse(meta, sameSeed) {
  if (!meta) return;
  const st = STYLES.find(s => s.id === (meta.style || ''));
  let p = meta.prompt || '';
  if (st && st.p && p.endsWith(', ' + st.p)) p = p.slice(0, -(st.p.length + 2));
  $('#prompt').value = p; $('#prompt').dispatchEvent(new Event('input'));
  S.style = meta.style || ''; renderStyles();
  $('#negative').value = meta.negative || '';
  $('#seed').value = sameSeed && meta.seed >= 0 ? meta.seed : '';
  goView('create');
}
async function asInit(meta) {
  if (!meta || meta.kind === 'video') return;
  const p = await api.call('ai_path', { file: meta.file }).catch(() => '');
  if (!p) return;
  if (S.kind === 'video' && S.src === 'local' && !(curModel() || {}).i2v) { S.kind = 'image'; setKind('image'); renderModelSelect(); }
  setInit(p); $('#adv').open = true; applyKind(); goView('create');
  toast('Kiindulókép beállítva');
}
async function del(meta) {
  if (!meta) return;
  try { await api.call('ai_delete', { file: meta.file }); } catch (e) { toast(errText(e), 'bad'); return; }
  if (S.last && S.last.file === meta.file) { S.last = null; $('#stageMedia').classList.add('hidden'); $('#stageBar').classList.add('hidden'); $('#stageEmpty').classList.remove('hidden'); }
  loadGallery();
}
$('#resReuse').onclick = () => { reuse(S.last, true); generate(); };
$('#resVary').onclick = () => { reuse(S.last, false); generate(); };
$('#resInit').onclick = () => asInit(S.last);
$('#resOpen').onclick = () => S.last && api.call('ai_open', { file: S.last.file }).catch(e => toast(errText(e), 'bad'));
$('#resDir').onclick = () => S.last && api.call('ai_reveal', { file: S.last.file });
$('#resDel').onclick = () => del(S.last);

/* ---------- galéria ---------- */
function thumb(m, cls) {
  const url = media(m.file);
  if (m.kind === 'video') return /\.avi$/i.test(m.file) ? `<div class="${cls}" style="aspect-ratio:16/9"></div>` : `<video class="${cls}" src="${url}#t=0.5" muted loop playsinline preload="metadata"></video>`;
  return `<img class="${cls}" src="${url}" loading="lazy" alt="">`;
}
async function loadGallery() {
  S.gallery = await api.call('ai_gallery').catch(() => []);
  renderGallery(); renderRecent();
}
function renderRecent() {
  const el = $('#recentStrip');
  el.innerHTML = S.gallery.slice(0, 14).map((m, i) => `<div class="th" data-i="${i}" title="${esc(m.prompt)}">${thumb(m, '')}${m.kind === 'video' ? '<span class="vbadge"><svg viewBox="0 0 24 24"><path d="M8 5v14l11-7z"/></svg></span>' : ''}</div>`).join('');
  el.querySelectorAll('.th').forEach(t => t.onclick = () => showResult(S.gallery[+t.dataset.i]));
}
function renderGallery() {
  const q = $('#galQ').value.trim().toLowerCase();
  const list = S.gallery.filter(m => (S.galFilter === 'all' || m.kind === S.galFilter) && (!q || (m.prompt || '').toLowerCase().includes(q)));
  const g = $('#gallery');
  g.innerHTML = list.map((m, i) => `<div class="gal-item" style="--d:${Math.min(i, 20) * 0.03}s" data-f="${esc(m.file)}">${thumb(m, '')}<span class="src">${m.kind === 'video' ? 'Videó' : 'Kép'} · ${m.source === 'cloud' ? 'Felhő' : 'Helyi'}</span><div class="cap">${esc(m.prompt)}</div></div>`).join('');
  g.querySelectorAll('.gal-item').forEach(it => {
    const m = S.gallery.find(x => x.file === it.dataset.f);
    it.onclick = () => openViewer(m);
    const v = it.querySelector('video');
    if (v) { it.onmouseenter = () => v.play().catch(() => {}); it.onmouseleave = () => v.pause(); }
  });
  $('#galEmpty').classList.toggle('hidden', list.length > 0);
  const nI = S.gallery.filter(m => m.kind === 'image').length, nV = S.gallery.length - nI;
  $('#galSub').textContent = S.gallery.length ? `${nI} kép és ${nV} videó – a gépeden maradnak.` : 'A képek és videók a gépeden maradnak.';
}
$('#galQ').addEventListener('input', renderGallery);
$('#galFilter').querySelectorAll('button').forEach(b => b.onclick = () => { S.galFilter = b.dataset.f; $('#galFilter').querySelectorAll('button').forEach(x => x.classList.toggle('on', x === b)); renderGallery(); });
$('#galDir').onclick = () => api.call('ai_reveal', {});

let vmCur = null;
function openViewer(m) {
  vmCur = m;
  const url = media(m.file);
  $('#vmMedia').innerHTML = m.kind === 'video' ? (/\.avi$/i.test(m.file) ? '<div class="empty-state">Nyisd meg a Megnyitás gombbal.</div>' : `<video src="${url}" controls autoplay loop muted playsinline></video>`) : `<img src="${url}" alt="">`;
  $('#vmTitle').textContent = m.kind === 'video' ? 'Videó' : 'Kép';
  $('#vmPrompt').textContent = m.prompt || '';
  kv($('#vmKv'), [
    ['Angolul', m.prompt_en || ''], ['Modell', m.model_name || m.model], ['Forrás', m.source === 'cloud' ? 'Felhő' : 'Helyi'], ['Méret', m.width && m.height ? `${m.width}×${m.height}` : ''],
    ['Seed', m.seed >= 0 ? m.seed : ''], ['Lépések', m.steps || ''], ['Idő', m.secs ? fmtDur(m.secs) : ''], ['Készült', m.time ? new Date(m.time * 1000).toLocaleString('hu-HU') : ''],
  ]);
  $('#vmInit').classList.toggle('hidden', m.kind === 'video');
  openModal($('#viewModal'));
}
$('#vmReuse').onclick = () => { closeModal($('#viewModal')); setKind(vmCur.kind); reuse(vmCur, true); };
$('#vmInit').onclick = () => { closeModal($('#viewModal')); asInit(vmCur); };
$('#vmCopy').onclick = () => navigator.clipboard.writeText(vmCur.prompt || '').then(() => toast('Másolva'), () => {});
$('#vmOpen').onclick = () => api.call('ai_open', { file: vmCur.file }).catch(e => toast(errText(e), 'bad'));
$('#vmDir').onclick = () => api.call('ai_reveal', { file: vmCur.file });
$('#vmDel').onclick = () => { closeModal($('#viewModal')); del(vmCur); };
// a modális ablak bezárásakor a videó álljon meg
new MutationObserver(() => { if ($('#viewModal').classList.contains('hidden')) $('#vmMedia').innerHTML = ''; }).observe($('#viewModal'), { attributes: true, attributeFilter: ['class'] });

/* ---------- Modellek ---------- */
const BK = { cuda: 'CUDA (NVIDIA)', vulkan: 'Vulkan (AMD / Intel / NVIDIA)', cpu: 'Processzor (lassú)', metal: 'Metal (Apple)' };
function renderModels() {
  const st = S.st; if (!st) return;
  const sel = $('#engBackend');
  const want = (st.engine && st.engine.backend) || st.settings.backend || st.suggested;
  sel.innerHTML = st.backends.map(b => `<option value="${b}">${BK[b] || b}${b === st.suggested ? ' – ajánlott' : ''}</option>`).join('');
  if (want) sel.value = want;
  const g = st.gpu ? `${st.gpu.name}${st.gpu.vram ? ' · ' + st.gpu.vram + ' GB VRAM' : ''}` : 'Nem találtam videókártyát';
  const dl = S.dl.engine;
  if (!st.backends.length) {
    $('#engTitle').textContent = 'Ezen a gépen nincs helyi motor';
    $('#engSub').textContent = 'Intel Macen csak a felhős generálás működik.';
    $('#engBtn').classList.add('hidden'); sel.classList.add('hidden');
  } else if (st.engine) {
    $('#engTitle').innerHTML = `Motor telepítve <span class="tag ok">${esc(BK[st.engine.backend] || st.engine.backend)}</span>`;
    $('#engSub').textContent = g + (st.engine.current ? '' : ' · új motorverzió érhető el');
    $('#engBtn').querySelector('.btn-label').textContent = st.engine.current && sel.value === st.engine.backend ? 'Újratelepítés' : 'Frissítés';
    $('#engBtn').className = 'btn ghost small';
  } else {
    $('#engTitle').textContent = 'A helyi motor még nincs telepítve';
    $('#engSub').textContent = `${g}. A motor kb. 50–600 MB (a CUDA-s a legnagyobb, de NVIDIA kártyán a leggyorsabb).`;
    $('#engBtn').querySelector('.btn-label').textContent = 'Telepítés';
    $('#engBtn').className = 'btn primary small';
  }
  $('#engProg').classList.toggle('hidden', !dl);
  if (dl) { $('#engProg').firstElementChild.style.width = (dl.total ? dl.got / dl.total * 100 : 0) + '%'; $('#engSub').textContent = `${dl.label} – ${fmtBytes(dl.got)}${dl.total ? ' / ' + fmtBytes(dl.total) : ''}`; }
  $('#engBtn').disabled = st.busy || S.busy;

  const vram = st.gpu ? st.gpu.vram : 0;
  const row = m => {
    const d = S.dl[m.id];
    const warn = vram && vram + 0.6 < m.min_vram ? `<span class="tag warn">${m.min_vram} GB VRAM kell</span>` : '';
    const side = d
      ? `<div class="mprog"><div class="progress ${d.total ? '' : 'indet'}"><i style="width:${d.total ? d.got / d.total * 100 : 0}%"></i></div><small>${esc(d.label)} · ${fmtBytes(d.got)}${d.total ? ' / ' + fmtBytes(d.total) : ''}</small></div><button class="btn ghost small" data-cancel>Mégse</button>`
      : m.installed
        ? `<span class="tag ok">Letöltve</span><button class="btn ghost small" data-use="${m.id}">Használat</button><button class="icon-btn danger" data-del="${m.id}" title="Törlés"><svg viewBox="0 0 24 24"><path d="M4 7h16M10 11v6M14 11v6M6 7l1 13h10l1-13M9 7V4h6v3"/></svg></button>`
        : `<span class="size">${m.gb} GB</span><button class="btn primary small" data-get="${m.id}" ${st.busy || S.busy ? 'disabled' : ''}><span class="btn-label">Letöltés</span></button>`;
    return `<div class="row"><div class="ico"><svg viewBox="0 0 24 24">${m.kind === 'video' ? '<rect x="3" y="5" width="13" height="14" rx="2"/><path d="m16 10 5-3v10l-5-3"/>' : '<rect x="3" y="4" width="18" height="16" rx="3"/><circle cx="9" cy="10" r="1.8"/><path d="m21 16-5-5-8 9"/>'}</svg></div>
      <div class="main"><b>${esc(m.name)} ${warn}</b><small>${esc(m.desc)}</small></div><div class="side">${side}</div></div>`;
  };
  $('#imgModels').innerHTML = st.models.filter(m => m.kind === 'image').map(row).join('');
  $('#vidModels').innerHTML = st.models.filter(m => m.kind === 'video').map(row).join('');
  $('#modelsHint').textContent = `A modellek a Hugging Face-ről töltődnek le ide: ${st.dir}`;
  document.querySelectorAll('[data-get]').forEach(b => b.onclick = () => getModel(b.dataset.get));
  document.querySelectorAll('[data-del]').forEach(b => b.onclick = async () => { S.st = await api.call('ai_model_del', { id: b.dataset.del }).catch(e => (toast(errText(e), 'bad'), S.st)); renderModels(); renderModelSelect(); updatePill(); });
  document.querySelectorAll('[data-use]').forEach(b => b.onclick = () => { const m = st.models.find(x => x.id === b.dataset.use); setKind(m.kind); setSrc('local'); renderModelSelect(); $('#model').value = m.id; onModel(true); goView('create'); });
  document.querySelectorAll('[data-cancel]').forEach(b => b.onclick = () => api.call('ai_cancel'));
}
async function getModel(id) {
  S.dl[id] = { label: 'Indul…', got: 0, total: 0 }; renderModels();
  try {
    S.st = await api.call('ai_model_get', { id });
    toast('A modell letöltve – mehet a generálás!', 'ok');
  } catch (e) { const t = errText(e); toast(t === 'megszakítva' ? 'Letöltés megszakítva (később folytatható)' : t, t === 'megszakítva' ? '' : 'bad'); }
  delete S.dl[id];
  await refresh();
}
$('#engBtn').onclick = async () => {
  const backend = $('#engBackend').value;
  S.dl.engine = { label: 'Indul…', got: 0, total: 0 }; renderModels();
  try {
    S.st = await api.call('ai_install_engine', { backend });
    toast('A helyi motor telepítve', 'ok');
  } catch (e) { toast(errText(e), 'bad'); }
  delete S.dl.engine;
  await refresh();
};
let dlDraw = 0;
api.on('ai-dl', d => {
  if (!S.dl[d.id]) return;
  S.dl[d.id] = d;
  if (performance.now() - dlDraw > 250) { dlDraw = performance.now(); renderModels(); }
});

/* ---------- Beállítások ---------- */
function renderSettings() {
  const s = S.st.settings;
  $('#keyState').textContent = s.has_key ? '✓ elmentve' : '';
  $('#falKey').placeholder = s.has_key ? '•••••••• (elmentve)' : 'fal_…';
  $('#keyDel').classList.toggle('hidden', !s.has_key);
  $('#lowVram').checked = !!s.low_vram;
  $('#translate').checked = s.translate !== false;
  $('#threads').value = s.threads || 0; updThr();
  const st = S.st;
  kv($('#setKv'), [['Videókártya', st.gpu ? st.gpu.name : '—'], ['VRAM', st.gpu && st.gpu.vram ? st.gpu.vram + ' GB' : '—'], ['Motor', st.engine ? (BK[st.engine.backend] || st.engine.backend) : 'nincs']]);
  hint();
}
const updThr = bindRange('threads', 'thrOut', v => v ? v + ' szál' : 'auto');
$('#threads').addEventListener('change', () => api.call('ai_set_settings', { threads: +$('#threads').value }));
$('#translate').onchange = () => api.call('ai_set_settings', { translate: $('#translate').checked }).then(refresh);
$('#lowVram').onchange = () => api.call('ai_set_settings', { lowVram: $('#lowVram').checked }).then(refresh);
$('#keySave').onclick = async () => {
  const k = $('#falKey').value.trim();
  if (!k) { toast('Másold be a kulcsot', 'bad'); return; }
  await api.call('ai_set_settings', { falKey: k }).catch(e => toast(errText(e), 'bad'));
  $('#falKey').value = ''; toast('Kulcs elmentve', 'ok'); refresh();
};
$('#keyDel').onclick = async () => { await api.call('ai_set_settings', { falKey: '' }); toast('Kulcs törölve'); refresh(); };
$('#keyLink').onclick = () => api.call('h_open_url', { url: 'https://fal.ai/dashboard/keys' });
$('#openBase').onclick = () => api.call('ai_reveal', {});

/* ---------- indulás ---------- */
let setKind, setSrc;
function init() {
  S.style = pref('style') ?? 'glass';
  S.aspect = Object.assign(S.aspect, pref('aspect') || {});
  S.kind = pref('kind') || 'image'; S.src = pref('src') || 'local';
  $('#prompt').value = pref('prompt') || '';
  setKind = seg($('#kindSeg'), S.kind, v => { S.kind = v; pref('kind', v); renderModelSelect(); });
  setSrc = seg($('#srcSeg'), S.src, v => { S.src = v; pref('src', v); renderModelSelect(); });
  const sk = setKind, ss = setSrc;
  setKind = v => { S.kind = v; pref('kind', v); sk(v); };
  setSrc = v => { S.src = v; pref('src', v); ss(v); };
  renderStyles(); renderAspects();
  updDur(); updStrength();
  refresh().then(() => { if (S.st && !S.st.engine && !S.st.settings.has_key) setTimeout(() => toast('Első lépés: telepítsd a helyi motort és egy modellt a Modellek fülön'), 600); });
  loadGallery();
  onView('gallery', loadGallery);
  onView('models', refresh);
}
init();
