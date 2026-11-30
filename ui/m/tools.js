// GlassHub új részei: közös segédek (Tauri hívások, navigáció, formázás, mérők, értesítések)
'use strict';
const $ = s => document.querySelector(s);
const $$ = s => [...document.querySelectorAll(s)];
const TAURI = window.__TAURI__;
// a parancsokat teljes nevükkel hívjuk (st_, f_, l_, cl_, dr_, rgb_, h_), ezért közvetlenül a GlassHub ablakon át
const RAW = (() => { try { return window.parent !== window && window.parent.__TAURI__ ? window.parent.__TAURI__ : TAURI; } catch { return TAURI; } })();
const api = {
  call: (cmd, args = {}) => RAW ? RAW.core.invoke(cmd, args) : Promise.reject('nincs Tauri'),
  on: (ev, fn) => TAURI ? TAURI.event.listen(ev, e => fn(e.payload)) : null,
};
const PLATFORM = /Mac/i.test(navigator.platform) ? 'mac' : /Win/i.test(navigator.platform) ? 'win' : 'linux';
document.documentElement.classList.add('is-' + PLATFORM);

const esc = s => String(s ?? '').replace(/[&<>"']/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c]);
function fmtBytes(b, dec) {
  if (b == null || isNaN(b)) return '—';
  const u = ['B', 'KB', 'MB', 'GB', 'TB']; let i = 0;
  while (Math.abs(b) >= 1024 && i < u.length - 1) { b /= 1024; i++; }
  const d = dec ?? (b >= 100 ? 0 : b >= 10 ? 1 : 2);
  return (i === 0 ? Math.round(b) : b.toFixed(d)) + ' ' + u[i];
}
const fmtRate = b => fmtBytes(b, 1) + '/s';
function fmtDur(s) {
  s = Math.max(0, Math.round(s || 0));
  const h = Math.floor(s / 3600), m = Math.floor((s % 3600) / 60);
  if (h >= 1) return `${h} ó ${m} p`;
  if (m >= 1) return `${m} p`;
  return `${s} mp`;
}
function fmtAgo(ts) {
  if (!ts) return 'még soha';
  const d = Date.now() / 1000 - ts;
  if (d < 90) return 'most';
  if (d < 3600) return Math.round(d / 60) + ' perce';
  if (d < 86400) return Math.round(d / 3600) + ' órája';
  if (d < 86400 * 30) return Math.round(d / 86400) + ' napja';
  return new Date(ts * 1000).toLocaleDateString('hu-HU');
}
const pct = v => (v == null || isNaN(v) ? '—' : Math.round(v) + '%');

function toast(text, kind = '') {
  const t = document.createElement('div');
  t.className = 'toast ' + kind;
  t.innerHTML = '<i></i><span></span>';
  t.lastChild.textContent = text;
  $('#toasts').appendChild(t);
  setTimeout(() => { t.classList.add('out'); setTimeout(() => t.remove(), 400); }, 4600);
}
const errText = e => (typeof e === 'string' ? e : e && e.message) || 'ismeretlen hiba';
function openModal(el) { el.classList.remove('hidden', 'closing'); }
function closeModal(el) {
  if (!el || el.classList.contains('hidden')) return;
  el.classList.add('closing');
  setTimeout(() => { el.classList.add('hidden'); el.classList.remove('closing'); }, 300);
}
document.addEventListener('click', e => {
  const c = e.target.closest('[data-close]');
  if (c) closeModal(c.closest('.modal'));
  else if (e.target.classList && e.target.classList.contains('modal')) closeModal(e.target);
});
document.addEventListener('keydown', e => { if (e.key === 'Escape') $$('.modal:not(.hidden)').forEach(closeModal); });

/* gomb töltés jelzés egy aszinkron művelet alatt */
async function busy(btn, fn) {
  if (btn) { btn.disabled = true; btn.classList.add('loading'); }
  try { return await fn(); } finally { if (btn) { btn.disabled = false; btn.classList.remove('loading'); } }
}

/* ---------- navigáció a bal oldali sávban ---------- */
const views = { cb: {}, cur: null };
function onView(name, fn) { views.cb[name] = fn; }
function goView(v) { const b = $(`.nav-btn[data-view="${v}"]`); if (b) b.click(); }
function initNav() {
  $$('.nav-btn').forEach((b, i) => b.onclick = () => {
    $$('.nav-btn').forEach(x => x.classList.toggle('active', x === b));
    $('.nav-indicator').style.transform = `translateY(${i * 60}px)`;
    $$('.view').forEach(v => v.classList.toggle('active', v.id === 'view-' + b.dataset.view));
    $$('#view-' + b.dataset.view + ' .reveal').forEach(el => { el.style.animation = 'none'; void el.offsetWidth; el.style.animation = ''; });
    views.cur = b.dataset.view;
    if (views.cb[views.cur]) views.cb[views.cur]();
  });
  views.cur = ($('.nav-btn.active') || {}).dataset?.view;
}

/* ---------- a GlassHub jelzi, ha ez a fül látszik ---------- */
const GH = { active: window.parent === window, fns: [] };
function onActive(fn) { GH.fns.push(fn); }
addEventListener('message', e => {
  const d = e.data || {};
  if (d.gh && d.type === 'active') { GH.active = !!d.on && !document.hidden; GH.fns.forEach(f => f(GH.active)); }
});
document.addEventListener('visibilitychange', () => { if (window.FX) FX.pause(document.hidden); GH.fns.forEach(f => f(GH.active && !document.hidden)); });

/* ---------- kör mérő ---------- */
(function defs() {
  const s = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  s.setAttribute('width', 0); s.setAttribute('height', 0); s.style.position = 'absolute';
  s.innerHTML = '<defs><linearGradient id="ringGrad" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#7c5cff"/><stop offset=".55" stop-color="#5b8cff"/><stop offset="1" stop-color="#22d3ee"/></linearGradient><linearGradient id="ringHot" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#fbbf24"/><stop offset="1" stop-color="#fb7185"/></linearGradient></defs>';
  document.addEventListener('DOMContentLoaded', () => document.body.appendChild(s));
})();
function ring(el, value, text, small, hot) {
  if (!el._init) {
    el.innerHTML = '<svg viewBox="0 0 120 120"><circle class="bg" cx="60" cy="60" r="52"/><circle class="fg" cx="60" cy="60" r="52"/></svg><div class="val"><div><b></b><small></small></div></div>';
    el._fg = el.querySelector('.fg'); el._c = 2 * Math.PI * 52;
    el._fg.style.strokeDasharray = el._c; el._fg.style.strokeDashoffset = el._c; el._init = true;
  }
  const v = Math.max(0, Math.min(100, value || 0));
  el._fg.style.strokeDashoffset = el._c * (1 - v / 100);
  el.querySelector('b').textContent = text;
  el.querySelector('small').textContent = small || '';
  el.classList.toggle('hot', !!hot);
}
function setBar(el, p) {
  if (!el) return;
  const v = Math.max(0, Math.min(100, p || 0));
  el.firstElementChild.style.width = v + '%';
  el.classList.toggle('warn', v >= 75 && v < 90);
  el.classList.toggle('bad', v >= 90);
}

/* ---------- vonaldiagram (canvas) ---------- */
function spark(cv, series, opts = {}) {
  const dpr = Math.min(devicePixelRatio || 1, 2);
  const w = cv.clientWidth, h = cv.clientHeight;
  if (!w || !h) return;
  if (cv.width !== w * dpr || cv.height !== h * dpr) { cv.width = w * dpr; cv.height = h * dpr; }
  const x = cv.getContext('2d');
  x.setTransform(dpr, 0, 0, dpr, 0, 0);
  x.clearRect(0, 0, w, h);
  const all = series.flatMap(s => s.data);
  const max = opts.max || Math.max(1, ...all) * 1.15;
  const n = opts.points || Math.max(2, ...series.map(s => s.data.length));
  x.strokeStyle = 'rgba(255,255,255,.05)'; x.lineWidth = 1;
  for (let i = 1; i < 4; i++) { x.beginPath(); x.moveTo(0, h * i / 4); x.lineTo(w, h * i / 4); x.stroke(); }
  for (const s of series) {
    const d = s.data; if (d.length < 2) continue;
    const off = n - d.length;
    const px = i => ((i + off) / (n - 1)) * w, py = v => h - 3 - (Math.min(v, max) / max) * (h - 8);
    const g = x.createLinearGradient(0, 0, w, 0);
    g.addColorStop(0, s.c1 || '#7c5cff'); g.addColorStop(1, s.c2 || '#22d3ee');
    x.beginPath(); d.forEach((v, i) => i ? x.lineTo(px(i), py(v)) : x.moveTo(px(i), py(v)));
    x.strokeStyle = g; x.lineWidth = 2; x.lineJoin = 'round'; x.stroke();
    if (s.fill !== false) {
      x.lineTo(px(d.length - 1), h); x.lineTo(px(0), h); x.closePath();
      const f = x.createLinearGradient(0, 0, 0, h);
      f.addColorStop(0, (s.c1 || '#7c5cff') + '55'); f.addColorStop(1, (s.c1 || '#7c5cff') + '00');
      x.fillStyle = f; x.fill();
    }
  }
}
function pushHist(arr, v, n = 60) { arr.push(v); if (arr.length > n) arr.shift(); return arr; }

/* ---------- állapot a GlassHub címsorában ---------- */
function setPill(text, cls = '', title = '') {
  const p = $('.titlebar .server-pill');
  if (!p) return;
  p.className = 'server-pill ' + cls;
  p.querySelector('span').textContent = text;
  p.title = title;
}

/* ---------- indulás ---------- */
document.addEventListener('DOMContentLoaded', () => {
  initNav();
  try {
    const ui = JSON.parse(localStorage.getItem('hub.fx') || 'null');
    if (window.FX && ui === false) FX.setParticles(false);
  } catch {}
  $$('[data-win]').forEach(b => b.onclick = () => {});
});
