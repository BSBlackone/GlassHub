// GlassHub – alkalmazás logika (appok, frissítések, közös címjegyzék)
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
    probe: paths => inv('probe', { paths }),
    launch: (path, args = []) => inv('launch', { path, args }),
    closeApp: path => inv('close_app', { path }),
    install: (id, url, dest, total) => inv('install_app', { id, url, dest, total }),
    remove: path => inv('remove_app', { path }),
    openFolder: path => inv('open_folder', { path }),
    openUrl: url => inv('open_url', { url }),
    shortcut: (path, name) => inv('shortcut', { path, name }),
    autostartGet: () => inv('autostart_get'),
    autostartSet: on => inv('autostart_set', { on }),
    devicesLoad: () => inv('devices_load'),
    devicesSave: data => inv('devices_save', { data }),
    publish: data => inv('apps_publish', { data }),
    wake: mac => inv('wake', { mac }),
    selfUpdate: (url, total) => inv('self_update', { url, total }),
    pickExe: () => inv('plugin:dialog|open', { options: { multiple: false, directory: false, filters: [{ name: 'Program', extensions: ['exe'] }] } }),
    on: (ev, fn) => TAURI.event.listen(ev, e => fn(e.payload)),
  };
})() : (() => {
  // böngészős előnézet / teszt (Tauri nélkül)
  const files = window.__files || { 'A:\\screenshare-app\\GlassShare.exe': { version: '3.1.1', running: true } };
  let devs = { version: 1, devices: [] };
  const handlers = {};
  return {
    tauri: false,
    info: async () => ({ hostname: 'Böngésző', version: '1.0.0', apps_dir: 'C:\\Users\\Te\\AppData\\Local\\GlassHub\\apps', shared_dir: 'C:\\Users\\Te\\AppData\\Local\\Glass', exe: '' }),
    minimize() {}, maximize() {}, close() {},
    probe: async paths => paths.map(p => ({ path: p, exists: !!files[p], version: files[p]?.version || null, running: !!files[p]?.running, size: 0, modified: 0 })),
    launch: async p => { files[p].running = true; },
    closeApp: async p => { if (files[p]) files[p].running = false; },
    install: async (id, url, dest, total) => {
      for (let i = 0; i <= 20; i++) { await new Promise(r => setTimeout(r, 80)); (handlers.dl || (() => {}))({ id, got: total * i / 20, total }); }
      files[dest] = { version: (window.__latest || {})[id] || '9.9.9', running: false }; return dest;
    },
    remove: async p => { delete files[p]; },
    openFolder: async () => {}, openUrl: async u => window.open(u), shortcut: async () => {},
    autostartGet: async () => false, autostartSet: async () => {},
    devicesLoad: async () => devs, devicesSave: async d => { devs = d; }, publish: async () => {},
    wake: async () => {}, selfUpdate: async () => {}, pickExe: async () => null,
    on: (ev, fn) => { handlers[ev] = fn; },
  };
})();

/* ================= ikonok ================= */
const IC = {
  share: '<path d="M4 5h16a1 1 0 0 1 1 1v10a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V6a1 1 0 0 1 1-1Z"/><path d="M8 21h8M12 17v4"/><path d="M8 11c1.2-1.6 2.4-1.6 4 0s2.8 1.6 4 0"/>',
  cam: '<rect x="7" y="2" width="10" height="20" rx="2.5"/><circle cx="12" cy="9" r="2.6"/><path d="M11 18.5h2"/>',
  key: '<rect x="2" y="6" width="20" height="12" rx="2.5"/><path d="M6 10h.01M10 10h.01M14 10h.01M18 10h.01M7 14h10"/>',
  down: '<path d="M12 3v12M7 10l5 5 5-5"/><path d="M4 17v2a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-2"/>',
  app: '<rect x="3" y="3" width="18" height="18" rx="4"/><path d="M8 12h8M12 8v8"/>',
  folder: '<path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2Z"/>',
  gear: '<circle cx="12" cy="12" r="3"/><path d="M12 2v3M12 19v3M4.2 4.2l2.1 2.1M17.7 17.7l2.1 2.1M2 12h3M19 12h3M4.2 19.8l2.1-2.1M17.7 6.3l2.1-2.1"/>',
  play: '<path d="M7 4.5v15l12.5-7.5Z"/>',
  stop: '<rect x="6" y="6" width="12" height="12" rx="2"/>',
  pc: '<rect x="3" y="4" width="18" height="12" rx="2"/><path d="M8 20h8M12 16v4"/>',
  laptop: '<rect x="5" y="5" width="14" height="10" rx="1.5"/><path d="M2 19h20"/>',
  phone: '<rect x="7" y="2" width="10" height="20" rx="2.5"/><path d="M11 18.5h2"/>',
  other: '<circle cx="12" cy="12" r="9"/><path d="M3 12h18M12 3a14 14 0 0 1 0 18M12 3a14 14 0 0 0 0 18"/>',
  edit: '<path d="M4 20h4L19 9a2.8 2.8 0 0 0-4-4L4 16v4Z"/>',
  power: '<path d="M12 3v8"/><path d="M6.3 7.5a8 8 0 1 0 11.4 0"/>',
  copy: '<rect x="9" y="9" width="11" height="11" rx="2"/><path d="M5 15V5a2 2 0 0 1 2-2h10"/>',
  link: '<path d="M10 14a4 4 0 0 0 5.7 0l3-3a4 4 0 0 0-5.7-5.7l-1 1"/><path d="M14 10a4 4 0 0 0-5.7 0l-3 3a4 4 0 0 0 5.7 5.7l1-1"/>',
  net: '<circle cx="12" cy="12" r="9"/><path d="M3 12h18"/>',
};
const svg = (k, cls = '') => `<svg viewBox="0 0 24 24" class="${cls}">${IC[k] || IC.app}</svg>`;

/* ================= katalógus ================= */
// devPath: Erik gépén ezekben a mappákban készülnek az appok – ha ott megvannak, azokat használjuk
const CATALOG = [
  { id: 'glassshare', name: 'GlassShare', desc: 'Képernyőmegosztás hanggal és távvezérléssel, bárhová az interneten át.', icon: 'share', c1: '#7c5cff', c2: '#22d3ee', repo: 'BSBlackone/GlassShare', asset: 'GlassShare', exclude: /szerver|server/i, devPath: 'A:\\screenshare-app\\GlassShare.exe' },
  { id: 'glasscam', name: 'GlassCam', desc: 'A telefonod kamerája webkameraként a gépen. Pro bővítés: háttér elmosás és szűrők.', icon: 'cam', c1: '#db2777', c2: '#f472b6', repo: 'BSBlackone/GlassCam', asset: 'GlassCam', devPath: 'A:\\GlassCam\\GlassCam.exe' },
  { id: 'glasskey', name: 'GlassKey', desc: 'Egy billentyűzet és egér több géphez, a képernyő szélén átlépve.', icon: 'key', c1: '#0d9488', c2: '#34d399', repo: 'BSBlackone/GlassKey', asset: 'GlassKey', devPath: 'A:\\GlassKey\\GlassKey.exe' },
  { id: 'glassdownload', name: 'GlassDownload', desc: 'Letöltéskezelő szüneteltetéssel és sebességkorláttal.', icon: 'down', c1: '#f59e0b', c2: '#fb7185', repo: 'BSBlackone/GlassDownload', asset: 'GlassDownload', devPath: 'A:\\GlassDownload\\GlassDownload.exe' },
];

/* ================= beállítások ================= */
const DEFAULTS = { autoCheck: true, autoUpdate: false, token: '', hubRepo: 'BSBlackone/GlassHub', fx: true, tilt: true, apps: {}, custom: [] };
const S = Object.assign({}, DEFAULTS, safeJSON(localStorage.getItem('gh.settings')) || {});
// a GitHub felhasználónév megváltozott (Blackone111 → BSBlackone): a régi mentett címek átírása
if (/^Blackone111\//i.test(S.hubRepo || '')) S.hubRepo = S.hubRepo.replace(/^Blackone111\//i, 'BSBlackone/');
for (const o of Object.values(S.apps || {})) if (o && /^Blackone111\//i.test(o.repo || '')) o.repo = o.repo.replace(/^Blackone111\//i, 'BSBlackone/');
function saveSettings() { try { localStorage.setItem('gh.settings', JSON.stringify(S)); } catch {} }
function safeJSON(s) { try { return JSON.parse(s); } catch { return null; } }

/* ================= segédek ================= */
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
  if (el.classList.contains('hidden')) return;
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
const esc = s => String(s ?? '').replace(/[&<>"']/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c]);
const fmtId = id => String(id || '').replace(/\D/g, '').replace(/(\d{3})(?=\d)/g, '$1 ').trim();
const fmtSize = b => b >= 1048576 ? (b / 1048576).toFixed(1) + ' MB' : Math.round(b / 1024) + ' kB';
function normRepo(v) {
  v = String(v || '').trim().replace(/\.git$/, '').replace(/\/+$/, '');
  const m = /github\.com\/([^/]+\/[^/]+)/i.exec(v);
  return m ? m[1] : v;
}
function verNum(v) { return String(v || '').replace(/^v/i, '').split(/[.\-+]/).slice(0, 3).map(x => parseInt(x, 10) || 0); }
function newer(a, b) { const x = verNum(a), y = verNum(b); for (let i = 0; i < 3; i++) { if (x[i] !== y[i]) return x[i] > y[i]; } return false; }
const cleanVer = v => String(v || '').replace(/^v/i, '');
function bump(el, v) { if (el.textContent !== String(v)) { el.textContent = v; el.classList.remove('bump'); void el.offsetWidth; el.classList.add('bump'); } }
async function copy(text, msg) { try { await navigator.clipboard.writeText(text); toast(msg || 'Vágólapra másolva', 'ok'); } catch { toast('Nem sikerült másolni', 'bad'); } }

/* ================= appok állapota ================= */
let INFO = { apps_dir: '', shared_dir: '', version: '0.0.0' };
const state = {};   // id → { path, exists, version, running, rel, dl }
const releases = safeJSON(localStorage.getItem('gh.releases')) || {}; // repo → { t, tag, url, size, name, status }

function appList() {
  const custom = (S.custom || []).map(c => ({ icon: 'app', c1: '#6366f1', c2: '#a855f7', desc: 'Saját app', ...c, custom: true }));
  return [...CATALOG, ...custom].filter(a => !(S.apps[a.id] || {}).hidden).map(a => {
    const o = S.apps[a.id] || {};
    return { ...a, repo: o.repo ?? a.repo ?? '', asset: o.asset ?? a.asset ?? a.name, userPath: o.path || '' };
  });
}
const defaultTarget = a => `${INFO.apps_dir}\\${a.name.replace(/[^\w.-]/g, '')}\\${a.name.replace(/[^\w.-]/g, '')}.exe`;
function candidates(a) { return [a.userPath, a.devPath, defaultTarget(a)].filter(Boolean); }

async function probeAll() {
  const apps = appList();
  const all = [...new Set(apps.flatMap(candidates))];
  let res = [];
  try { res = await api.probe(all); } catch (e) { console.warn(e); }
  const by = Object.fromEntries(res.map(r => [r.path, r]));
  for (const a of apps) {
    const st = state[a.id] || (state[a.id] = {});
    const hit = candidates(a).map(p => by[p]).find(r => r && r.exists);
    st.exists = !!hit;
    st.path = hit ? hit.path : (a.userPath || defaultTarget(a));
    st.version = hit ? (hit.version || S.apps[a.id]?.installedVer || null) : null;
    st.running = !!(hit && hit.running);
  }
  api.publish({ updated: new Date().toISOString(), apps: apps.filter(a => state[a.id].exists).map(a => ({ id: a.id, name: a.name, path: state[a.id].path, version: state[a.id].version, repo: a.repo })) }).catch(() => {});
}

async function fetchRelease(repo, assetPrefix, exclude, force) {
  repo = normRepo(repo);
  if (!/^[\w.-]+\/[\w.-]+$/.test(repo)) return { status: 'norepo' };
  const key = repo + '|' + assetPrefix;
  const c = releases[key];
  if (!force && c && Date.now() - c.t < 20 * 60 * 1000) return c;
  const headers = { Accept: 'application/vnd.github+json' };
  if (S.token) headers.Authorization = 'Bearer ' + S.token.trim();
  let out;
  try {
    const r = await fetch(`https://api.github.com/repos/${repo}/releases/latest`, { headers });
    if (r.status === 404) out = { status: 'none' };
    else if (r.status === 403 || r.status === 429) return c || { status: 'limit' };
    else if (!r.ok) return c || { status: 'err', msg: 'HTTP ' + r.status };
    else {
      const rel = await r.json();
      const pre = assetPrefix.toLowerCase();
      const asset = (rel.assets || []).find(x => x.name.toLowerCase().startsWith(pre) && /\.exe$/i.test(x.name) && !(exclude && exclude.test(x.name)));
      out = asset ? { status: 'ok', tag: rel.tag_name, url: asset.browser_download_url, size: asset.size, name: rel.name || '', page: rel.html_url }
        : { status: 'noasset', tag: rel.tag_name, page: rel.html_url };
    }
  } catch (e) { return c || { status: 'err', msg: e.message }; }
  out.t = Date.now();
  releases[key] = out;
  try { localStorage.setItem('gh.releases', JSON.stringify(releases)); } catch {}
  return out;
}

const hasUpdate = (st) => st.exists && st.rel && st.rel.status === 'ok' && (st.version ? newer(st.rel.tag, st.version) : false);

let checking = false;
async function checkAll(force) {
  if (checking) return;
  checking = true;
  $('#refreshBtn').classList.add('loading');
  setPill('busy', 'Frissítések keresése…');
  const apps = appList();
  await Promise.all(apps.map(async a => { (state[a.id] ||= {}).rel = await fetchRelease(a.repo, a.asset, a.exclude, force); }));
  checking = false;
  $('#refreshBtn').classList.remove('loading');
  render();
  if (force) {
    const lim = apps.some(a => state[a.id].rel?.status === 'limit');
    toast(lim ? 'A GitHub lekérdezési korlát elfogyott, később próbáld újra' : 'Frissítések ellenőrizve', lim ? 'bad' : 'ok');
  }
  if (S.autoUpdate) for (const a of apps) if (hasUpdate(state[a.id]) && !state[a.id].running && !state[a.id].dl) await installApp(a, true);
}

function setPill(kind, text) {
  const p = $('#updPill');
  p.className = 'server-pill ' + (kind === 'ok' ? 'ok' : kind === 'upd' ? 'upd' : kind === 'bad' ? 'bad' : '');
  p.querySelector('span').textContent = text;
}

/* ================= kártyák ================= */
const cards = {};
function render() {
  const apps = appList();
  const grid = $('#appGrid');
  const ids = new Set(apps.map(a => a.id));
  for (const id of Object.keys(cards)) if (!ids.has(id)) { cards[id].remove(); delete cards[id]; }
  apps.forEach((a, i) => {
    let el = cards[a.id];
    if (!el) {
      el = cards[a.id] = document.createElement('article');
      el.className = 'card glass tilt app-card';
      el.style.setProperty('--d', (0.12 + i * 0.06) + 's');
      el.dataset.id = a.id;
      bindTilt(el);
    }
    grid.appendChild(el); // sorrend
    renderCard(el, a);
  });
  let add = $('#addCard');
  if (!add) {
    add = document.createElement('article');
    add.id = 'addCard'; add.className = 'card glass app-card ghost-card';
    add.style.setProperty('--d', (0.12 + apps.length * 0.06) + 's');
    add.innerHTML = `<div class="plus"><svg viewBox="0 0 24 24"><path d="M12 5v14M5 12h14"/></svg></div><b>Saját app hozzáadása</b><small>Bármilyen .exe, akár GitHub frissítéssel</small>`;
    add.onclick = () => openAppModal(null);
  }
  grid.appendChild(add);

  const inst = apps.filter(a => state[a.id]?.exists).length;
  const run = apps.filter(a => state[a.id]?.running).length;
  const upd = apps.filter(a => hasUpdate(state[a.id] || {})).length;
  bump($('#stInstalled'), inst); bump($('#stRunning'), run); bump($('#stUpdates'), upd);
  $('#updateAllBtn').classList.toggle('hidden', upd < 2);
  if (!checking) setPill(upd ? 'upd' : 'ok', upd ? `${upd} frissítés elérhető` : 'Minden naprakész');
}

function renderCard(el, a) {
  const st = state[a.id] || {};
  const rel = st.rel || {};
  const upd = hasUpdate(st);
  el.classList.toggle('running', !!st.running);
  el.style.setProperty('--c1', a.c1); el.style.setProperty('--c2', a.c2);
  let badge;
  if (st.dl) badge = `<span class="badge upd"><i></i>Letöltés</span>`;
  else if (st.running) badge = `<span class="badge run"><i></i>Fut</span>`;
  else if (upd) badge = `<span class="badge upd"><i></i>Frissíthető</span>`;
  else if (st.exists) badge = `<span class="badge ok"><i></i>Telepítve</span>`;
  else badge = `<span class="badge off"><i></i>Nincs telepítve</span>`;

  const ver = [];
  if (st.exists) ver.push(`<span>${st.version ? 'v' + esc(cleanVer(st.version)) : 'verzió ismeretlen'}</span>`);
  if (rel.status === 'ok') ver.push(`<span class="${upd ? 'new' : ''}">${upd ? 'új: ' : 'legújabb: '}v${esc(cleanVer(rel.tag))} · ${fmtSize(rel.size)}</span>`);
  else if (rel.status === 'none') ver.push(`<span>Még nincs GitHub kiadás</span>`);
  else if (rel.status === 'noasset') ver.push(`<span>A kiadásban nincs ${esc(a.asset)}*.exe</span>`);
  else if (rel.status === 'norepo') ver.push(`<span>Nincs frissítési tároló</span>`);
  else if (rel.status === 'limit') ver.push(`<span>GitHub korlát – később</span>`);
  else if (rel.status === 'err') ver.push(`<span>Nem érhető el a GitHub</span>`);
  else ver.push(`<span>Ellenőrzés…</span>`);

  let main;
  if (st.dl) main = `<button class="btn ghost" disabled><span class="btn-label">${st.dl.label}</span></button>`;
  else if (upd) main = `<button class="btn primary" data-act="update">${svg('down')}<span class="btn-label">Frissítés</span></button>`;
  else if (st.running) main = `<button class="btn ghost" data-act="close">${svg('stop')}<span class="btn-label">Bezárás</span></button>`;
  else if (st.exists) main = `<button class="btn run-btn" data-act="launch">${svg('play')}<span class="btn-label">Indítás</span></button>`;
  else if (rel.status === 'ok') main = `<button class="btn primary" data-act="install">${svg('down')}<span class="btn-label">Telepítés</span></button>`;
  else main = `<button class="btn ghost" data-act="locate">${svg('folder')}<span class="btn-label">Keresés a gépen</span></button>`;

  const prog = st.dl ? `<div><div class="progress ${st.dl.total ? '' : 'indet'}"><i style="width:${st.dl.total ? Math.min(100, st.dl.got / st.dl.total * 100).toFixed(1) : 0}%"></i></div>
    <div class="progress-text"><span>${st.dl.total ? Math.round(st.dl.got / st.dl.total * 100) : 0}%</span><span>${fmtSize(st.dl.got || 0)}${st.dl.total ? ' / ' + fmtSize(st.dl.total) : ''}</span></div></div>` : '';

  const html = `
    <div class="app-top">
      <div class="app-icon">${svg(a.icon)}</div>
      <div class="app-name"><b>${esc(a.name)}</b><small>${esc(a.repo || 'helyi program')}</small></div>
    </div>
    <p class="app-desc">${esc(a.desc)}</p>
    <div class="app-ver">${badge}${ver.join('')}</div>
    ${prog}
    <div class="app-actions">
      ${main}
      ${st.exists ? `<button class="icon-btn" data-act="folder" title="Mappa megnyitása">${svg('folder')}</button>` : ''}
      <button class="icon-btn" data-act="settings" title="App beállításai">${svg('gear')}</button>
    </div>`;
  if (el._html !== html) {
    el._html = html; el.innerHTML = html;
    el.querySelectorAll('[data-act]').forEach(b => b.onclick = e => { e.stopPropagation(); act(a.id, b.dataset.act, b); });
  }
}

// csak a folyamatjelzőt frissítjük (ne villogjon az egész kártya)
function renderProgress(id) {
  const el = cards[id], st = state[id];
  if (!el || !st?.dl) return;
  const bar = el.querySelector('.progress i'), txt = el.querySelectorAll('.progress-text span');
  if (!bar) { const a = appList().find(x => x.id === id); if (a) renderCard(el, a); return; }
  const pct = st.dl.total ? Math.min(100, st.dl.got / st.dl.total * 100) : 0;
  bar.parentElement.classList.toggle('indet', !st.dl.total);
  bar.style.width = pct.toFixed(1) + '%';
  if (txt.length === 2) { txt[0].textContent = Math.round(pct) + '%'; txt[1].textContent = fmtSize(st.dl.got || 0) + (st.dl.total ? ' / ' + fmtSize(st.dl.total) : ''); }
}
api.on('dl', p => {
  if (p.id === '__hub') { const b = $('#ubInstall .btn-label'); if (b && p.total) b.textContent = `Letöltés ${Math.round(p.got / p.total * 100)}%`; return; }
  const st = state[p.id]; if (!st || !st.dl) return;
  st.dl.got = p.got; if (p.total) st.dl.total = p.total;
  renderProgress(p.id);
});

async function act(id, what) {
  const a = appList().find(x => x.id === id); if (!a) return;
  const st = state[id];
  try {
    if (what === 'launch') {
      await api.launch(st.path);
      toast(`${a.name} elindítva`, 'ok');
      setTimeout(refreshRunning, 1200);
    } else if (what === 'close') {
      if (!await confirmBox(`${a.name} bezárása`, 'A program bezárul. Ha éppen használod (pl. megosztás közben), a kapcsolat megszakad.', 'Bezárás')) return;
      await api.closeApp(st.path); toast(`${a.name} bezárva`); await refreshRunning();
    } else if (what === 'install' || what === 'update') {
      await installApp(a, false);
    } else if (what === 'folder') {
      await api.openFolder(st.path);
    } else if (what === 'settings') {
      openAppModal(a);
    } else if (what === 'locate') {
      const p = await api.pickExe();
      if (p) { (S.apps[id] ||= {}).path = p; saveSettings(); await probeAll(); render(); toast(`${a.name} hozzárendelve`, 'ok'); }
    }
  } catch (e) { toast(String(e?.message || e), 'bad'); }
}

async function installApp(a, silent) {
  const st = state[a.id];
  if (!st.rel || st.rel.status !== 'ok') { if (!silent) toast('Nincs letölthető kiadás', 'bad'); return; }
  const wasRunning = st.running;
  if (wasRunning) {
    if (silent) return;
    if (!await confirmBox(`${a.name} frissítése`, 'A program most fut. Bezárom, frissítem, majd újra elindítom.', 'Bezárás és frissítés')) return;
    try { await api.closeApp(st.path); } catch (e) { toast(String(e), 'bad'); return; }
  }
  const dest = st.exists ? st.path : (a.userPath || defaultTarget(a));
  st.dl = { got: 0, total: st.rel.size || 0, label: st.exists ? 'Frissítés…' : 'Telepítés…' };
  render();
  try {
    const path = await api.install(a.id, st.rel.url, dest, st.rel.size || 0);
    (S.apps[a.id] ||= {}).installedVer = cleanVer(st.rel.tag);
    if (!a.devPath || path.toLowerCase() !== a.devPath.toLowerCase()) S.apps[a.id].path = path;
    saveSettings();
    st.dl = null;
    await probeAll();
    toast(`${a.name} v${cleanVer(st.rel.tag)} ${st.exists ? 'kész' : 'telepítve'}`, 'ok');
    if (wasRunning) { await api.launch(state[a.id].path).catch(() => {}); setTimeout(refreshRunning, 1200); }
  } catch (e) {
    st.dl = null;
    toast(`${a.name}: ${e?.message || e}`, 'bad');
  }
  render();
}

$('#updateAllBtn').onclick = async () => {
  for (const a of appList()) if (hasUpdate(state[a.id]) && !state[a.id].dl) await installApp(a, false);
};
$('#refreshBtn').onclick = async () => { await probeAll(); render(); checkAll(true); };
$('#updPill').onclick = () => { if ($('#updPill').classList.contains('upd')) $('.nav-btn[data-view=apps]').click(); };

async function refreshRunning() {
  if (document.hidden) return;
  const before = JSON.stringify(Object.values(state).map(s => [s.exists, s.running, s.version]));
  await probeAll();
  if (JSON.stringify(Object.values(state).map(s => [s.exists, s.running, s.version])) !== before) render();
}

/* ================= app beállításai ================= */
let editing = null;
function openAppModal(a) {
  editing = a;
  const isNew = !a;
  $('#amTitle').textContent = isNew ? 'Saját app hozzáadása' : `${a.name} beállításai`;
  $('#amNameField').classList.toggle('hidden', !isNew && !a.custom);
  $('#amName').value = a ? a.name : '';
  $('#amPath').value = a ? (a.userPath || (state[a.id]?.exists ? state[a.id].path : '')) : '';
  $('#amPath').placeholder = a ? defaultTarget(a) : 'C:\\…\\App.exe';
  $('#amRepo').value = a ? a.repo : '';
  $('#amAsset').value = a ? a.asset : '';
  $('#amRemove').classList.toggle('hidden', isNew);
  $('#amRemove').textContent = a && state[a.id]?.exists && !a.custom ? 'Eltávolítás' : 'Levétel a listáról';
  let sc = $('#amShortcut');
  if (!sc) {
    sc = document.createElement('button'); sc.id = 'amShortcut'; sc.className = 'btn ghost'; sc.style.cssText = 'width:100%;margin:-2px 0 16px';
    sc.innerHTML = `${svg('link')}Parancsikon az asztalra`;
    $('#amAsset').closest('.field').after(sc);
  }
  sc.classList.toggle('hidden', !(a && state[a.id]?.exists));
  sc.onclick = async () => { try { await api.shortcut(state[a.id].path, a.name); toast('Parancsikon az asztalon', 'ok'); } catch (e) { toast(String(e), 'bad'); } };
  openModal($('#appModal'));
}
$('#amBrowse').onclick = async () => { try { const p = await api.pickExe(); if (p) { $('#amPath').value = p; if (!$('#amName').value) $('#amName').value = p.split('\\').pop().replace(/\.exe$/i, ''); } } catch (e) { toast(String(e), 'bad'); } };
$('#amSave').onclick = async () => {
  const path = $('#amPath').value.trim(), repo = normRepo($('#amRepo').value), asset = $('#amAsset').value.trim();
  if (path && !/\.exe$/i.test(path)) { toast('A program helye egy .exe fájl legyen', 'bad'); return; }
  if (!editing) {
    const name = $('#amName').value.trim();
    if (!name) { toast('Adj nevet az appnak', 'bad'); return; }
    if (!path && !repo) { toast('Add meg a program helyét vagy a GitHub tárolót', 'bad'); return; }
    const id = 'c_' + Date.now().toString(36);
    S.custom = [...(S.custom || []), { id, name, asset: asset || name }];
    S.apps[id] = { path, repo, asset: asset || name };
  } else {
    const o = S.apps[editing.id] ||= {};
    o.path = path; o.repo = repo; o.asset = asset || editing.name;
    if (editing.custom) { const c = S.custom.find(x => x.id === editing.id); if (c) c.name = $('#amName').value.trim() || c.name; }
  }
  saveSettings();
  closeModal($('#appModal'));
  await probeAll(); render(); checkAll(false);
};
$('#amRemove').onclick = async () => {
  const a = editing; if (!a) return;
  const st = state[a.id];
  const own = st?.exists && st.path.toLowerCase().startsWith(INFO.apps_dir.toLowerCase());
  const text = own ? `A(z) ${a.name} programfájlt törlöm a GlassHub mappájából.` : `A(z) ${a.name} lekerül a listáról. A fájlt nem törlöm, mert nem a GlassHub telepítette.`;
  if (!await confirmBox(`${a.name} eltávolítása`, text, 'Eltávolítás')) return;
  try {
    if (own) { await api.remove(st.path); delete S.apps[a.id]?.installedVer; }
    else if (a.custom) { S.custom = S.custom.filter(x => x.id !== a.id); delete S.apps[a.id]; }
    else (S.apps[a.id] ||= {}).hidden = true;
    saveSettings(); closeModal($('#appModal'));
    await probeAll(); render();
    toast(`${a.name} eltávolítva`, 'ok');
  } catch (e) { toast(String(e?.message || e), 'bad'); }
};

/* ================= eszközök (közös címjegyzék) ================= */
let DEV = { version: 1, devices: [] }, devEditing = null, devKind = 'pc';
async function loadDevices() { try { DEV = await api.devicesLoad(); if (!Array.isArray(DEV.devices)) DEV.devices = []; } catch {} renderDevices(); }
async function saveDevices() { DEV.version = 1; DEV.updated = new Date().toISOString(); try { await api.devicesSave(DEV); } catch (e) { toast('Mentés sikertelen: ' + e, 'bad'); } renderDevices(); }
function renderDevices() {
  bump($('#stDevices'), DEV.devices.length);
  const q = $('#devSearch').value.trim().toLowerCase();
  const list = DEV.devices.filter(d => !q || [d.name, d.gsId, d.host, d.note, d.mac].some(v => String(v || '').toLowerCase().replace(/\s/g, '').includes(q.replace(/\s/g, ''))));
  const g = $('#devGrid');
  if (!DEV.devices.length) {
    g.innerHTML = `<div class="empty-state"><div class="big-ic">${svg('pc')}</div><b>Még nincs eszköz</b>Vedd fel a gépeidet és telefonjaidat, és minden Glass app látni fogja őket.<br><button class="btn primary" style="margin-top:18px" onclick="openDevModal(null)">${svg('app')}Első eszköz hozzáadása</button></div>`;
    return;
  }
  if (!list.length) { g.innerHTML = `<div class="empty-state">Nincs találat.</div>`; return; }
  const gs = state.glassshare;
  g.innerHTML = list.map((d, i) => `
    <div class="dev" style="--d:${(i * 0.04).toFixed(2)}s" data-id="${esc(d.id)}">
      <div class="dev-top">
        <div class="dev-av">${svg(d.kind || 'pc')}</div>
        <div class="dev-name"><b>${esc(d.name)}</b><small>${esc(d.note || ({ pc: 'PC', laptop: 'Laptop', phone: 'Telefon', other: 'Eszköz' })[d.kind] || 'Eszköz')}</small></div>
        <button class="icon-btn" data-dact="edit" title="Szerkesztés">${svg('edit')}</button>
      </div>
      <div class="dev-meta">
        ${d.gsId ? `<span data-copy="${esc(d.gsId)}" title="GlassShare azonosító másolása">${svg('share')}${esc(fmtId(d.gsId))}</span>` : ''}
        ${d.host ? `<span data-copy="${esc(d.host)}" title="Cím másolása">${svg('net')}${esc(d.host)}</span>` : ''}
        ${d.mac ? `<span data-copy="${esc(d.mac)}" title="MAC-cím másolása">${svg('power')}${esc(d.mac)}</span>` : ''}
      </div>
      <div class="dev-actions">
        ${d.gsId ? `<button class="btn primary" data-dact="connect" ${gs?.exists ? '' : 'disabled title="A GlassShare nincs telepítve"'}>${svg('share')}Kapcsolódás</button>` : ''}
        ${d.mac ? `<button class="btn ghost" data-dact="wake">${svg('power')}Ébresztés</button>` : ''}
      </div>
    </div>`).join('');
  g.querySelectorAll('.dev').forEach(el => {
    const d = DEV.devices.find(x => x.id === el.dataset.id);
    el.querySelectorAll('[data-copy]').forEach(s => s.onclick = () => copy(s.dataset.copy.replace(/\s/g, '')));
    el.querySelectorAll('[data-dact]').forEach(b => b.onclick = () => devAct(d, b.dataset.dact));
  });
}
async function devAct(d, what) {
  try {
    if (what === 'edit') openDevModal(d);
    else if (what === 'wake') { await api.wake(d.mac); toast(`Ébresztő csomag elküldve: ${d.name}`, 'ok'); }
    else if (what === 'connect') {
      const id = String(d.gsId).replace(/\D/g, '');
      try { await navigator.clipboard.writeText(id); } catch {}
      const gs = state.glassshare;
      if (!gs.running) await api.launch(gs.path, ['--connect', id]);
      toast(gs.running ? `Azonosító a vágólapon (${fmtId(id)}) – illeszd be a GlassShare-ben` : `GlassShare indul · az azonosító (${fmtId(id)}) a vágólapon`, 'ok');
      setTimeout(refreshRunning, 1500);
    }
  } catch (e) { toast(String(e?.message || e), 'bad'); }
}
function setKind(v) {
  devKind = v;
  const btns = [...$('#dmKind').querySelectorAll('button')];
  const i = Math.max(0, btns.findIndex(b => b.dataset.v === v));
  btns.forEach((b, j) => b.classList.toggle('on', j === i));
  $('#dmKind .seg-pill').style.transform = `translateX(${i * 100}%)`;
}
$('#dmKind').querySelectorAll('button').forEach(b => b.onclick = () => setKind(b.dataset.v));
window.openDevModal = function (d) {
  devEditing = d;
  $('#dmTitle').textContent = d ? 'Eszköz szerkesztése' : 'Új eszköz';
  $('#dmName').value = d?.name || ''; $('#dmGsId').value = d ? fmtId(d.gsId) : '';
  $('#dmHost').value = d?.host || ''; $('#dmMac').value = d?.mac || ''; $('#dmNote').value = d?.note || '';
  setKind(d?.kind || 'pc');
  $('#dmDelete').classList.toggle('hidden', !d);
  openModal($('#devModal'));
  setTimeout(() => $('#dmName').focus(), 100);
};
$('#addDevice').onclick = () => openDevModal(null);
$('#dmGsId').oninput = e => {
  const el = e.target, digitsBefore = el.value.slice(0, el.selectionStart).replace(/\D/g, '').length;
  el.value = fmtId(el.value.replace(/\D/g, '').slice(0, 9));
  let pos = 0, n = 0; while (pos < el.value.length && n < digitsBefore) { if (/\d/.test(el.value[pos])) n++; pos++; }
  el.setSelectionRange(pos, pos);
};
$('#dmSave').onclick = async () => {
  const name = $('#dmName').value.trim();
  const gsId = $('#dmGsId').value.replace(/\D/g, '');
  const mac = $('#dmMac').value.trim().toUpperCase();
  if (!name) { toast('Adj nevet az eszköznek', 'bad'); return; }
  if (gsId && gsId.length !== 9) { toast('A GlassShare azonosító 9 számjegyből áll', 'bad'); return; }
  if (mac && mac.replace(/[^0-9A-F]/g, '').length !== 12) { toast('Érvénytelen MAC-cím (pl. 1A:2B:3C:4D:5E:6F)', 'bad'); return; }
  const rec = { name, gsId, host: $('#dmHost').value.trim(), mac, kind: devKind, note: $('#dmNote').value.trim() };
  if (devEditing) Object.assign(devEditing, rec);
  else DEV.devices.push({ id: 'd_' + Date.now().toString(36), added: new Date().toISOString(), ...rec });
  closeModal($('#devModal'));
  await saveDevices();
  toast(devEditing ? 'Eszköz mentve' : 'Eszköz hozzáadva', 'ok');
};
$('#dmDelete').onclick = async () => {
  if (!devEditing) return;
  if (!await confirmBox('Eszköz törlése', `${devEditing.name} törlődik a közös címjegyzékből.`, 'Törlés')) return;
  DEV.devices = DEV.devices.filter(x => x !== devEditing);
  closeModal($('#devModal'));
  await saveDevices();
};
$('#devSearch').oninput = renderDevices;

/* ================= navigáció ================= */
$$('.nav-btn').forEach((b, i) => b.onclick = () => {
  $$('.nav-btn').forEach(x => x.classList.toggle('active', x === b));
  $('.nav-indicator').style.transform = `translateY(${i * 60}px)`;
  $$('.view').forEach(v => v.classList.toggle('active', v.id === 'view-' + b.dataset.view));
  $$('#view-' + b.dataset.view + ' .reveal, #view-' + b.dataset.view + ' .app-card, #view-' + b.dataset.view + ' .dev').forEach(el => { el.style.animation = 'none'; void el.offsetWidth; el.style.animation = ''; });
});

/* ================= 3D döntés (a GlassShare fx.js-ével azonos) ================= */
function bindTilt(el) {
  el.addEventListener('mousemove', e => {
    if (!S.tilt) return;
    const r = el.getBoundingClientRect();
    const x = (e.clientX - r.left) / r.width, y = (e.clientY - r.top) / r.height;
    el.style.transform = `perspective(1100px) rotateX(${(.5 - y) * 5}deg) rotateY(${(x - .5) * 6}deg) translateY(-3px)`;
  });
  el.addEventListener('mouseleave', () => { el.style.transform = ''; });
}

/* ================= beállítások felület ================= */
function bindSettings() {
  const sw = (id, key, fn) => { const el = $(id); el.checked = !!S[key]; el.onchange = () => { S[key] = el.checked; saveSettings(); fn && fn(el.checked); }; };
  sw('#setAutoCheck', 'autoCheck');
  sw('#setAutoUpdate', 'autoUpdate', on => { if (on) checkAll(false); });
  sw('#setFx', 'fx', on => FX.setParticles(on)); FX.setParticles(S.fx);
  sw('#setTilt', 'tilt', on => FX.setTilt(on)); FX.setTilt(S.tilt);
  $('#setToken').value = S.token || '';
  $('#setToken').onchange = () => { S.token = $('#setToken').value.trim(); saveSettings(); };
  $('#setHubRepo').value = S.hubRepo || '';
  $('#setHubRepo').onchange = () => { S.hubRepo = normRepo($('#setHubRepo').value); $('#setHubRepo').value = S.hubRepo; saveSettings(); };
  $('#checkHub').onclick = () => { S.hubRepo = normRepo($('#setHubRepo').value); saveSettings(); checkHub(true); };
  $('#appsDir').textContent = INFO.apps_dir; $('#appsDir').title = INFO.apps_dir;
  $('#sharedDir').textContent = INFO.shared_dir; $('#sharedDir').title = INFO.shared_dir;
  $('#openAppsDir').onclick = () => api.openFolder(INFO.apps_dir).catch(e => toast(String(e), 'bad'));
  $('#openSharedDir').onclick = () => api.openFolder(INFO.shared_dir).catch(e => toast(String(e), 'bad'));
  $('#addCustom').onclick = () => openAppModal(null);
  const as = $('#setAutostart');
  api.autostartGet().then(v => as.checked = !!v).catch(() => {});
  as.onchange = () => api.autostartSet(as.checked).then(() => toast(as.checked ? 'A GlassHub a Windowszal indul' : 'Automatikus indítás kikapcsolva', 'ok')).catch(e => { as.checked = !as.checked; toast(String(e), 'bad'); });
}

/* ================= saját frissítés ================= */
let hubUpdate = null;
async function checkHub(manual) {
  const st = $('#hubStatus');
  if (manual) st.textContent = 'Keresés…';
  const rel = await fetchRelease(S.hubRepo, 'GlassHub', null, manual);
  if (rel.status === 'none') { st.textContent = 'Még nincs kiadás (Release) ebben a tárolóban.'; return; }
  if (rel.status === 'norepo') { st.textContent = 'Add meg a GitHub tárolót (felhasználó/tároló).'; return; }
  if (rel.status === 'limit' || rel.status === 'err') { if (manual) st.textContent = 'Nem sikerült ellenőrizni (GitHub nem érhető el vagy korlát).'; return; }
  if (rel.status === 'noasset') { st.textContent = `Van kiadás (${rel.tag}), de nincs benne GlassHub.exe.`; return; }
  if (!newer(rel.tag, INFO.version)) { st.textContent = `A legfrissebb verziót használod (v${INFO.version}).`; return; }
  hubUpdate = rel;
  st.textContent = `Új verzió: ${rel.tag}`;
  $('#ubTitle').textContent = `Új GlassHub verzió: ${rel.tag}`;
  $('#ubSub').textContent = `Jelenlegi: v${INFO.version}`;
  $('#updBanner').classList.remove('hidden');
}
$('#ubLater').onclick = () => $('#updBanner').classList.add('hidden');
$('#ubInstall').onclick = async () => {
  if (!hubUpdate) return;
  const b = $('#ubInstall');
  b.classList.add('loading'); b.querySelector('.btn-label').textContent = 'Letöltés';
  try { await api.selfUpdate(hubUpdate.url, hubUpdate.size || 0); }
  catch (e) { b.classList.remove('loading'); b.querySelector('.btn-label').textContent = 'Frissítés'; toast('Frissítés sikertelen: ' + (e?.message || e), 'bad'); }
};

/* ================= ablak ================= */
$$('[data-win]').forEach(b => b.onclick = () => ({ min: api.minimize, max: api.maximize, close: api.close })[b.dataset.win]());
document.addEventListener('visibilitychange', () => { FX.pause(document.hidden); if (!document.hidden) refreshRunning(); });

/* ================= indulás ================= */
(async () => {
  try { INFO = await api.info(); } catch (e) { console.warn(e); }
  bindSettings();
  $('#about').textContent = `GlassHub v${INFO.version} · Tauri + Rust · WebView2 ${navigator.userAgent.match(/Edg\/([\d.]+)/)?.[1] || navigator.userAgent.match(/Chrome\/([\d.]+)/)?.[1] || '—'}`;
  // a gyorsítótárazott kiadásokkal azonnal rajzolunk, aztán frissítünk
  for (const a of appList()) { (state[a.id] ||= {}).rel = releases[normRepo(a.repo) + '|' + a.asset]; }
  await probeAll();
  render();
  loadDevices();
  if (S.autoCheck) { checkAll(false); setTimeout(() => checkHub(false), 2500); }
  else render();
  setInterval(refreshRunning, 3000);
  setInterval(() => { if (S.autoCheck) { checkAll(false); checkHub(false); } }, 3 * 3600 * 1000);
})();
