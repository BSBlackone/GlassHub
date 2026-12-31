// GlassHub keret: fülek, a részek betöltése, üzenetek a részekkel, ablakkezelés
'use strict';
const $ = s => document.querySelector(s);
const TAURI = window.__TAURI__;
const win = () => TAURI.window.getCurrentWindow();

const MODS = [
  { id: 'home', name: 'Kezdőlap', src: 'm/home/index.html', icon: '<rect x="4" y="4" width="7" height="7" rx="2"/><rect x="13" y="4" width="7" height="7" rx="2"/><rect x="4" y="13" width="7" height="7" rx="2"/><rect x="13" y="13" width="7" height="7" rx="2"/>' },
  { id: 'share', name: 'Share', src: 'm/share/index.html', icon: '<path d="M4 5h16a1 1 0 0 1 1 1v10a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V6a1 1 0 0 1 1-1Z"/><path d="M8 21h8M12 17v4"/>' },
  { id: 'cam', name: 'Cam', src: 'm/cam/index.html', icon: '<rect x="7" y="2" width="10" height="20" rx="2.5"/><circle cx="12" cy="9" r="2.6"/>' },
  { id: 'key', name: 'Key', src: 'm/key/index.html', icon: '<rect x="2" y="6" width="20" height="12" rx="2.5"/><path d="M6 10h.01M10 10h.01M14 10h.01M18 10h.01M7 14h10"/>' },
  { id: 'notes', name: 'Notes', src: 'm/notes/index.html', icon: '<path d="M6 3h9l4 4v14H6Z"/><path d="M14 3v5h5M9 13h7M9 17h5"/>' },
  { id: 'studio', name: 'Studio', src: 'm/studio/index.html', icon: '<path d="M12 3l1.8 4.6L18.5 9l-4.7 1.5L12 15l-1.8-4.5L5.5 9l4.7-1.4Z"/><path d="M18 15l.9 2.1 2.1.9-2.1.9L18 21l-.9-2.1L15 18l2.1-.9Z"/>' },
  { id: 'splitter', name: 'Splitter', src: 'm/splitter/index.html', icon: '<path d="M3 12h2M7 8v8M11 5v14M15 9v6M19 7v10"/>' },
  { id: 'download', name: 'Download', src: 'm/download/index.html', icon: '<path d="M12 3v12M7 10l5 5 5-5"/><path d="M4 17v2a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-2"/>' },
  { id: 'status', name: 'Status', src: 'm/status/index.html', icon: '<path d="M3 12h4l2-6 4 12 2-6h6"/>' },
  { id: 'fps', name: 'FPS', src: 'm/fps/index.html', icon: '<path d="M4 18a8 8 0 1 1 16 0"/><path d="M12 18l4-6"/>' },
  { id: 'library', name: 'Library', src: 'm/library/index.html', icon: '<rect x="3" y="4" width="5" height="16" rx="1.2"/><rect x="10" y="4" width="5" height="16" rx="1.2"/><path d="m17 5.2 3.8 1-3.6 13.6-3.8-1"/>' },
  { id: 'lights', name: 'Lights', src: 'm/lights/index.html', icon: '<path d="M9 18h6M10 21h4"/><path d="M12 3a6 6 0 0 0-4 10.5c.8.8 1 1.5 1 2.5h6c0-1 .2-1.7 1-2.5A6 6 0 0 0 12 3Z"/>' },
  { id: 'cleaner', name: 'Cleaner', src: 'm/cleaner/index.html', icon: '<path d="M14 3l7 7-9 9H5v-7Z"/><path d="M3 21h8"/>' },
  { id: 'driver', name: 'Driver', src: 'm/driver/index.html', icon: '<rect x="5" y="5" width="14" height="14" rx="2"/><path d="M9 12l2 2 4-4"/><path d="M9 2v3M15 2v3M9 19v3M15 19v3M2 9h3M2 15h3M19 9h3M19 15h3"/>' },
];
const FULL = { home: 'Kezdőlap', share: 'GlassShare', cam: 'GlassCam', key: 'GlassKey', download: 'GlassDownload', notes: 'GlassHub Notes', studio: 'GlassStudio', splitter: 'GlassSplitter', status: 'GlassStatus', fps: 'GlassFPS', library: 'GlassLibrary', lights: 'GlassLights', cleaner: 'GlassCleaner', driver: 'GlassDriver' };
const frames = {}, tabs = {}, pills = {};
let active = null;

function safe(fn) { try { return fn(); } catch { return null; } }
function send(id, msg) { const f = frames[id]; if (f && f.contentWindow) f.contentWindow.postMessage(Object.assign({ gh: 1 }, msg), '*'); }

/* ---------- fülek és keretek ---------- */
for (const m of MODS) {
  const t = document.createElement('button');
  t.className = 'mod-tab'; t.dataset.id = m.id; t.title = FULL[m.id];
  t.innerHTML = `<svg viewBox="0 0 24 24">${m.icon}</svg><span>${m.name}</span>`;
  t.onclick = () => show(m.id);
  $('#modTabs').appendChild(t); tabs[m.id] = t;
}
function load(id) {
  if (frames[id]) return frames[id];
  const m = MODS.find(x => x.id === id);
  const f = document.createElement('iframe');
  f.src = m.src; f.dataset.id = id; f.title = FULL[id];
  f.allow = 'display-capture *; camera *; microphone *; clipboard-read *; clipboard-write *; autoplay *; fullscreen *';
  const ld = document.createElement('div'); ld.className = 'frame-loader'; ld.innerHTML = '<i></i>';
  f.addEventListener('load', () => { ld.classList.add('gone'); setTimeout(() => ld.remove(), 500); send(id, { type: 'active', on: id === active }); setTimeout(() => { if (active !== id) f.classList.add('off'); }, 1500); });
  $('#frames').append(f, ld);
  frames[id] = f;
  return f;
}
function moveGlow() {
  const t = tabs[active]; if (!t) return;
  const g = $('#tabGlow');
  g.style.width = t.offsetWidth + 'px';
  g.style.transform = `translateX(${t.offsetLeft}px)`;
}
function show(id) {
  if (!FULL[id]) id = 'home';
  const prev = active; active = id;
  load(id);
  // a rejtett fülek display:none-t kapnak az áttűnés után: nem futnak animációik és rajzolásuk
  const cur = frames[id];
  if (cur.classList.contains('off')) {
    cur.classList.remove('off');
    void cur.offsetWidth; // az áttűnés induljon el
    safe(() => cur.contentWindow.dispatchEvent(new Event('resize')));
  }
  for (const k in frames) frames[k].classList.toggle('active', k === id);
  if (prev && prev !== id && frames[prev]) {
    const pf = frames[prev];
    setTimeout(() => { if (active !== prev) pf.classList.add('off'); }, 480);
  }
  for (const k in tabs) tabs[k].classList.toggle('active', k === id);
  moveGlow();
  // keskeny ablakban csak az aktív fül felirata látszik: a szélesség változik, a jelölő utána igazodik
  requestAnimationFrame(moveGlow); setTimeout(moveGlow, 320);
  if (prev && prev !== id) send(prev, { type: 'active', on: false });
  send(id, { type: 'active', on: true });
  renderPill();
  safe(() => localStorage.setItem('hub.tab', id));
  setTimeout(() => safe(() => frames[id].contentWindow.focus()), 50);
}
addEventListener('resize', moveGlow);

/* ---------- a részek üzenetei ---------- */
function renderPill() {
  const p = pills[active], el = $('#modPill');
  if (!p || active === 'home') { el.classList.add('hidden'); return; }
  el.className = p.cls;
  el.querySelector('span').textContent = p.text;
  el.title = p.title;
}
addEventListener('message', e => {
  const d = e.data || {};
  if (!d.gh) return;
  const id = Object.keys(frames).find(k => frames[k].contentWindow === e.source);
  if (d.type === 'open' && FULL[d.to]) { show(d.to); if (d.connect) send('share', { type: 'connect', id: d.connect }); return; }
  if (d.type === 'fx') { for (const k in frames) send(k, { type: 'fx', on: d.on }); return; }
  if (!id) return;
  // a kezdőlap jelzi, ha új GlassHub verzió érhető el: kék pötty a Kezdőlap fülön
  if (d.type === 'pill' && id === 'home') {
    let dot = tabs.home.querySelector('.dot');
    if (/\bupd\b/.test(d.cls)) { if (!dot) { dot = document.createElement('i'); dot.className = 'dot upd'; tabs.home.appendChild(dot); } }
    else if (dot) dot.remove();
  }
  if (d.type === 'pill' && id !== 'home') {
    pills[id] = d; renderPill();
    // állapotpötty a fülön (zöld: rendben, piros: hiba)
    const ok = /\bok\b/.test(d.cls), bad = /\bbad\b/.test(d.cls);
    let dot = tabs[id].querySelector('.dot');
    if (ok || bad) { if (!dot) { dot = document.createElement('i'); dot.className = 'dot'; tabs[id].appendChild(dot); } dot.classList.toggle('ok', ok); }
    else if (dot) dot.remove();
    send('home', { type: 'status', mod: id, text: d.text, ok, bad });
  }
  // a kezdőlap később töltődik be: a részek eddigi állapotát újraküldjük neki
  if (d.type === 'ready' && id === 'home') for (const k in pills) { const p = pills[k]; send('home', { type: 'status', mod: k, text: p.text, ok: /\bok\b/.test(p.cls), bad: /\bbad\b/.test(p.cls) }); }
  if (d.type === 'alert' && id !== active) { show(id); safe(() => win().unminimize()); safe(() => win().show()); safe(() => win().setFocus()); }
  if (d.type === 'fullscreen') document.body.classList.toggle('fs', !!d.on);
});

/* ---------- ablak ---------- */
document.querySelectorAll('[data-win]').forEach(b => b.onclick = () => {
  if (!TAURI) return;
  const w = win();
  ({ min: () => w.minimize(), max: () => w.toggleMaximize(), close: () => w.close() })[b.dataset.win]();
});
document.addEventListener('visibilitychange', () => { if (active) send(active, { type: 'active', on: !document.hidden }); });
// Ctrl+1..9: gyors váltás
addEventListener('keydown', e => { if (e.ctrlKey && !e.shiftKey && /^[1-9]$/.test(e.key) && MODS[+e.key - 1]) { show(MODS[+e.key - 1].id); e.preventDefault(); } });

/* ---------- események a Rust oldalról (glasshub:// linkek, pl. a GlassBrowser YouTube letöltés gombja) ---------- */
if (TAURI && TAURI.event) {
  TAURI.event.listen('gh-open', e => { const d = e.payload || {}; if (FULL[d.to]) show(d.to); });
  TAURI.event.listen('gh-alert', e => { const d = e.payload || {}; send('home', { type: 'toast', text: d.text || 'Hiba', kind: 'bad' }); if (d.to && FULL[d.to]) show(d.to); });
}

/* ---------- indulás: az utolsó fül azonnal, a háttérben is futó részek kicsit később ----------
   Az eszköz-fülek (Status, FPS, Library, Lights, Cleaner, Driver, Splitter) csak első megnyitáskor
   töltődnek be: induláskor nem futtatnak keresést / PowerShellt, a háttérmunkájuk a Rust oldalon fut. */
const LAZY = new Set(['status', 'fps', 'library', 'lights', 'cleaner', 'driver', 'splitter', 'studio']);
const first = safe(() => localStorage.getItem('hub.tab')) || 'home';
show(first);
setTimeout(() => { for (const m of MODS) if (!LAZY.has(m.id)) load(m.id); }, 900);
