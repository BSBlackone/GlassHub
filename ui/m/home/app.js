// GlassHub kezdőlap: a részek áttekintése, közös címjegyzék, beállítások és saját frissítés
'use strict';
// ezek a fülek csak első megnyitáskor töltődnek be (shell.js LAZY)
const LAZY_MODS = new Set(['status', 'fps', 'library', 'lights', 'cleaner', 'driver', 'splitter', 'studio']);
const $ = s => document.querySelector(s);
const $$ = s => [...document.querySelectorAll(s)];
const TAURI = window.__TAURI__;
const IS_MAC = /Mac/i.test(navigator.platform || navigator.userAgent);
const toParent = msg => { try { if (window.parent !== window) window.parent.postMessage(Object.assign({ gh: 1, mod: 'home' }, msg), '*'); } catch {} };
// a parancsnevek elé az embed.js teszi a „h_” előtagot
const api = TAURI ? (() => {
  const inv = TAURI.core.invoke;
  return {
    tauri: true,
    info: () => inv('app_info'),
    openFolder: path => inv('open_folder', { path }),
    autostartGet: () => inv('autostart_get'),
    autostartSet: on => inv('autostart_set', { on }),
    setTray: on => inv('set_close_to_tray', { on }),
    devicesLoad: () => inv('devices_load'),
    devicesSave: data => inv('devices_save', { data }),
    wake: mac => inv('wake', { mac }),
    selfUpdate: (url, total) => inv('self_update', { url, total }),
    openUrl: url => inv('open_url', { url }),
    browserStatus: () => inv('browser_status'),
    browserOpen: () => inv('browser_open'),
    browserInstall: (url, total) => inv('browser_install', { url, total }),
    on: (ev, fn) => TAURI.event.listen(ev, e => fn(e.payload)),
  };
})() : (() => {
  // böngészős előnézet / teszt (Tauri nélkül)
  let devs = { version: 1, devices: [] };
  return {
    tauri: false,
    info: async () => ({ hostname: 'Böngésző', version: '2.0.0', apps_dir: 'C:\\Users\\Te\\AppData\\Local\\GlassHub', shared_dir: 'C:\\Users\\Te\\AppData\\Local\\Glass', exe: '' }),
    openFolder: async () => {}, autostartGet: async () => false, autostartSet: async () => {}, setTray: async () => {},
    devicesLoad: async () => devs, devicesSave: async d => { devs = d; },
    wake: async () => {}, selfUpdate: async () => {}, on: () => {},
    openUrl: async u => window.open(u, '_blank'), browserStatus: async () => ({ installed: false }), browserOpen: async () => {}, browserInstall: async () => {},
  };
})();

/* ================= ikonok ================= */
const IC = {
  share: '<path d="M4 5h16a1 1 0 0 1 1 1v10a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V6a1 1 0 0 1 1-1Z"/><path d="M8 21h8M12 17v4"/><path d="M8 11c1.2-1.6 2.4-1.6 4 0s2.8 1.6 4 0"/>',
  cam: '<rect x="7" y="2" width="10" height="20" rx="2.5"/><circle cx="12" cy="9" r="2.6"/><path d="M11 18.5h2"/>',
  key: '<rect x="2" y="6" width="20" height="12" rx="2.5"/><path d="M6 10h.01M10 10h.01M14 10h.01M18 10h.01M7 14h10"/>',
  down: '<path d="M12 3v12M7 10l5 5 5-5"/><path d="M4 17v2a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-2"/>',
  app: '<rect x="3" y="3" width="18" height="18" rx="4"/><path d="M8 12h8M12 8v8"/>',
  note: '<path d="M6 3h9l4 4v14H6Z"/><path d="M14 3v5h5M9 13h7M9 17h5"/>',
  studio: '<path d="M12 3l1.8 4.6L18.5 9l-4.7 1.5L12 15l-1.8-4.5L5.5 9l4.7-1.4Z"/><path d="M18 15l.9 2.1 2.1.9-2.1.9L18 21l-.9-2.1L15 18l2.1-.9Z"/>',
  split: '<path d="M3 12h2M7 8v8M11 5v14M15 9v6M19 7v10"/>',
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
  globe: '<circle cx="12" cy="12" r="9"/><path d="M3 12h18M12 3a14 14 0 0 1 0 18M12 3a14 14 0 0 0 0 18"/>',
  status: '<path d="M3 12h4l2-6 4 12 2-6h6"/>',
  fps: '<path d="M4 18a8 8 0 1 1 16 0"/><path d="M12 18l4-6"/>',
  lib: '<rect x="3" y="4" width="5" height="16" rx="1.2"/><rect x="10" y="4" width="5" height="16" rx="1.2"/><path d="m17 5.2 3.8 1-3.6 13.6-3.8-1"/>',
  lights: '<path d="M9 18h6M10 21h4"/><path d="M12 3a6 6 0 0 0-4 10.5c.8.8 1 1.5 1 2.5h6c0-1 .2-1.7 1-2.5A6 6 0 0 0 12 3Z"/>',
  clean: '<path d="M14 3l7 7-9 9H5v-7Z"/><path d="M3 21h8"/>',
  driver: '<rect x="5" y="5" width="14" height="14" rx="2"/><path d="M9 12l2 2 4-4"/><path d="M9 2v3M15 2v3M9 19v3M15 19v3M2 9h3M2 15h3M19 9h3M19 15h3"/>',
};
const svg = (k, cls = '') => `<svg viewBox="0 0 24 24" class="${cls}">${IC[k] || IC.app}</svg>`;


/* ================= a részek ================= */
const MODS = [
  { id: 'share', name: 'GlassShare', desc: 'Képernyőmegosztás hanggal és távvezérléssel, bárhová az interneten át.', icon: 'share', c1: '#7c5cff', c2: '#22d3ee' },
  { id: 'cam', name: 'GlassCam', desc: 'A telefonod kamerája webkameraként a gépen. Pro: háttér elmosás és szűrők.', icon: 'cam', c1: '#db2777', c2: '#f472b6', mac: 'macOS-en a virtuális kamera még nem érhető el' },
  { id: 'key', name: 'GlassKey', desc: 'Egy billentyűzet és egér több géphez, a képernyő szélén átlépve. Mac és Windows között is.', icon: 'key', c1: '#0d9488', c2: '#34d399' },
  { id: 'notes', name: 'Notes', desc: 'Közös jegyzetek élőben: meghívókóddal vagy QR-kóddal, gépen és telefonon is, formázással.', icon: 'note', c1: '#6366f1', c2: '#22d3ee' },
  { id: 'studio', name: 'GlassStudio', desc: 'AI kép- és videógenerálás Glass stílusban: ingyen a saját videókártyádon, vagy a felhőben.', icon: 'studio', c1: '#7c5cff', c2: '#f472b6' },
  { id: 'splitter', name: 'GlassSplitter', desc: 'Dalok sávokra bontása stúdióminőségben (ének, dob, basszus, gitár, zongora), hangnem és BPM, megosztás kóddal.', icon: 'split', c1: '#a855f7', c2: '#f472b6' },
  { id: 'download', name: 'GlassDownload', desc: 'Letöltéskezelő szüneteltetéssel, sebességkorláttal és ütemezéssel.', icon: 'down', c1: '#f59e0b', c2: '#fb7185' },
  { id: 'status', name: 'GlassStatus', desc: 'A géped élőben: processzor, videokártya, memória, lemezek, hálózat, hőmérsékletek és folyamatok.', icon: 'status', c1: '#0ea5e9', c2: '#22d3ee' },
  { id: 'fps', name: 'GlassFPS', desc: 'FPS, 1% low és képkocka-idő bármelyik játékban, átlátszó overlayjel és játékmenet-statisztikával.', icon: 'fps', c1: '#ef4444', c2: '#f59e0b', mac: 'Az FPS mérés Windowsra készült' },
  { id: 'library', name: 'GlassLibrary', desc: 'Minden játékod egy helyen: Steam, Epic, GOG, Ubisoft, EA, Battle.net, Riot, Xbox – játékidővel.', icon: 'lib', c1: '#8b5cf6', c2: '#ec4899' },
  { id: 'lights', name: 'GlassLights', desc: 'Minden RGB világítás egy kézben: alaplap, memória, videokártya, periféria, ventilátorok, LED szalagok.', icon: 'lights', c1: '#f472b6', c2: '#22d3ee' },
  { id: 'cleaner', name: 'GlassCleaner', desc: 'Felesleges fájlok, gyorsítótárak és a Lomtár takarítása, automatikusan induló programok, nagy fájlok.', icon: 'clean', c1: '#10b981', c2: '#22d3ee' },
  { id: 'driver', name: 'GlassDriver', desc: 'Driver frissítések egy kattintással a Windows Update-ből, hibás eszközök, driver mentés és visszaállítás.', icon: 'driver', c1: '#3b82f6', c2: '#a78bfa', mac: 'macOS-en a drivereket a rendszer kezeli' },
];
const status = {}; // mod → { text, ok, bad }

/* ================= beállítások ================= */
const DEFAULTS = { autoCheck: true, token: '', hubRepo: 'BSBlackone/glasshub', fx: true, tilt: true, tray: true };
const S = Object.assign({}, DEFAULTS, safeJSON(localStorage.getItem('gh.settings')) || {});
if (/^(Blackone111|BSBlackone)\/GlassHub$/i.test(S.hubRepo || '')) S.hubRepo = 'BSBlackone/glasshub';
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
    let settled = false;
    const done = v => { if (settled) return; settled = true; m.removeEventListener('pointerdown', bg); closeModal(m); res(v); };
    // háttérre kattintva is záruljon le a kérdés (különben a Promise örökre függőben marad)
    const bg = e => { if (e.target === m) done(false); };
    m.addEventListener('pointerdown', bg);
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
        ${d.gsId ? `<button class="btn primary" data-dact="connect">${svg('share')}Kapcsolódás</button>` : ''}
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
      toParent({ type: 'open', to: 'share', connect: id });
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


let INFO = { apps_dir: '', shared_dir: '', version: '0.0.0' };

/* ================= áttekintés ================= */
const cards = {};
function renderMods() {
  const grid = $('#appGrid');
  MODS.forEach((m, i) => {
    let el = cards[m.id];
    if (!el) {
      el = cards[m.id] = document.createElement('article');
      el.className = 'card glass tilt app-card';
      el.style.setProperty('--d', (0.12 + i * 0.06) + 's');
      el.style.setProperty('--c1', m.c1); el.style.setProperty('--c2', m.c2);
      el.dataset.id = m.id;
      bindTilt(el);
      grid.appendChild(el);
    }
    const st = status[m.id] || {};
    const off = IS_MAC && m.mac;
    let badge;
    if (off) badge = `<span class="badge off"><i></i>Csak Windowson</span>`;
    else if (st.ok) badge = `<span class="badge run"><i></i>${esc(st.text || 'Kapcsolódva')}</span>`;
    else if (st.bad) badge = `<span class="badge off"><i></i>${esc(st.text || 'Nincs kapcsolat')}</span>`;
    else if (st.text) badge = `<span class="badge ok"><i></i>${esc(st.text)}</span>`;
    else if (LAZY_MODS.has(m.id)) badge = `<span class="badge off"><i></i>Készenlétben</span>`;
    else badge = `<span class="badge off"><i></i>Betöltés…</span>`;
    const html = `
      <div class="app-top">
        <div class="app-icon">${svg(m.icon)}</div>
        <div class="app-name"><b>${esc(m.name)}</b><small>${off ? esc(m.mac) : 'a GlassHub része'}</small></div>
      </div>
      <p class="app-desc">${esc(m.desc)}</p>
      <div class="app-ver">${badge}</div>
      <div class="app-actions">
        <button class="btn run-btn" data-act="open">${svg('play')}<span class="btn-label">Megnyitás</span></button>
      </div>`;
    el.classList.toggle('running', !!st.ok);
    if (el._html !== html) {
      el._html = html; el.innerHTML = html;
      el.querySelector('[data-act=open]').onclick = e => { e.stopPropagation(); toParent({ type: 'open', to: m.id }); };
    }
  });
  bump($('#stOnline'), `${['share', 'cam', 'key'].filter(k => status[k]?.ok).length}/3`);
}

// a saját GlassShare azonosító a Share részből (ugyanabból az ablakból olvasható)
function readShareId() {
  try {
    const f = window.parent.document.querySelector('iframe[data-id=share]');
    const t = f?.contentDocument?.getElementById('myIdDigits')?.textContent?.trim();
    if (t && /\d/.test(t)) bump($('#stShareId'), t);
  } catch {}
}

addEventListener('message', e => {
  const d = e.data || {};
  if (!d.gh || e.source !== window.parent) return;
  if (d.type === 'toast') { toast(d.text, d.kind || ''); return; }
  if (d.type === 'status' && d.mod) { status[d.mod] = { text: d.text, ok: d.ok, bad: d.bad }; renderMods(); if (d.mod === 'share') readShareId(); }
});

/* ================= GlassBrowser (külön program, innen indítható és frissíthető) ================= */
const BR_REPO = 'BSBlackone/GlassBrowser';
let BR = { installed: false }, brRel = null, brBusy = '';
async function browserRelease(force) {
  const cache = safeJSON(localStorage.getItem('gh.brrel'));
  if (!force && cache && Date.now() - cache.t < 20 * 60 * 1000) return cache;
  const headers = { Accept: 'application/vnd.github+json' };
  if (S.token) headers.Authorization = 'Bearer ' + S.token.trim();
  try {
    const r = await fetch(`https://api.github.com/repos/${BR_REPO}/releases/latest`, { headers });
    if (!r.ok) return cache || null;
    const rel = await r.json();
    const ext = IS_MAC ? /\.dmg$/i : /\.exe$/i;
    const a = (rel.assets || []).find(x => /^glassbrowser/i.test(x.name) && ext.test(x.name) && !/blockmap/i.test(x.name));
    const out = { t: Date.now(), tag: rel.tag_name, url: a ? a.browser_download_url : '', size: a ? a.size : 0, page: rel.html_url };
    try { localStorage.setItem('gh.brrel', JSON.stringify(out)); } catch {}
    return out;
  } catch { return cache || null; }
}
function renderBrowser() {
  let el = cards.browser;
  if (!el) {
    el = cards.browser = document.createElement('article');
    el.className = 'card glass tilt app-card';
    el.style.setProperty('--d', (0.12 + MODS.length * 0.06) + 's');
    el.style.setProperty('--c1', '#2563eb'); el.style.setProperty('--c2', '#22d3ee');
    el.dataset.id = 'browser';
    bindTilt(el);
    $('#appGrid').appendChild(el);
  }
  const upd = BR.installed && brRel && brRel.url && BR.version && newer(brRel.tag, BR.version);
  let badge;
  if (brBusy) badge = `<span class="badge ok"><i></i>${esc(brBusy)}</span>`;
  else if (!BR.installed) badge = `<span class="badge off"><i></i>Nincs telepítve${brRel && brRel.tag ? ' · ' + esc(brRel.tag) + ' elérhető' : ''}</span>`;
  else if (upd) badge = `<span class="badge ok"><i></i>Új verzió: ${esc(brRel.tag)}</span>`;
  else badge = `<span class="badge run"><i></i>Telepítve${BR.version ? ' · v' + esc(BR.version) : ''}</span>`;
  const canGet = brRel && brRel.url;
  const main = !BR.installed ? (canGet ? ['install', 'down', 'Telepítés'] : ['page', 'link', 'Letöltési oldal'])
    : ['open', 'play', 'Megnyitás'];
  const html = `
    <div class="app-top">
      <div class="app-icon">${svg('globe')}</div>
      <div class="app-name"><b>GlassBrowser</b><small>külön program</small></div>
    </div>
    <p class="app-desc">Gyors böngésző Glass stílusban: Brave hirdetésblokkoló, Chrome bővítmények, YouTube letöltés gomb a GlassDownloaddal.</p>
    <div class="app-ver">${badge}</div>
    <div class="app-actions">
      <button class="btn run-btn" data-act="${main[0]}" ${brBusy ? 'disabled' : ''}>${svg(main[1])}<span class="btn-label">${main[2]}</span></button>
      ${upd ? `<button class="btn ghost" data-act="install" ${brBusy ? 'disabled' : ''}>${svg('down')}<span class="btn-label">Frissítés</span></button>` : ''}
    </div>`;
  if (el._html === html) return;
  el._html = html; el.innerHTML = html;
  el.querySelectorAll('[data-act]').forEach(b => b.onclick = e => { e.stopPropagation(); browserAct(b.dataset.act); });
}
async function browserAct(act) {
  if (act === 'open') { api.browserOpen().catch(e => toast(String(e), 'bad')); return; }
  if (act === 'page') { api.openUrl(brRel?.page || `https://github.com/${BR_REPO}/releases`).catch(e => toast(String(e), 'bad')); return; }
  if (act === 'install' && brRel?.url) {
    brBusy = IS_MAC ? 'Letöltés a böngészőben…' : 'Letöltés…'; renderBrowser();
    try { await api.browserInstall(brRel.url, brRel.size || 0); if (!IS_MAC) toast('A GlassBrowser telepítve és elindítva', 'ok'); }
    catch (e) { toast('Telepítés sikertelen: ' + (e?.message || e), 'bad'); }
    brBusy = ''; await refreshBrowser(false);
  }
}
async function refreshBrowser(force) {
  try { BR = await api.browserStatus(); } catch {}
  renderBrowser();
  brRel = await browserRelease(force);
  renderBrowser();
}
api.on('browser-dl', p => {
  if (!brBusy) return;
  brBusy = p.phase === 'install' ? 'Telepítés…' : (p.total ? `Letöltés ${Math.min(100, Math.round(p.got / p.total * 100))}%` : 'Letöltés…');
  renderBrowser();
});

/* ================= GitHub kiadás ================= */
async function fetchRelease(repo, force) {
  repo = normRepo(repo);
  if (!/^[\w.-]+\/[\w.-]+$/.test(repo)) return { status: 'norepo' };
  const cache = safeJSON(localStorage.getItem('gh.hubrel'));
  if (!force && cache && cache.repo === repo && Date.now() - cache.t < 20 * 60 * 1000) return cache;
  const headers = { Accept: 'application/vnd.github+json' };
  if (S.token) headers.Authorization = 'Bearer ' + S.token.trim();
  let out;
  try {
    const r = await fetch(`https://api.github.com/repos/${repo}/releases/latest`, { headers });
    if (r.status === 404) out = { status: 'none' };
    else if (r.status === 403 || r.status === 429) return { status: 'limit' };
    else if (!r.ok) return { status: 'err', msg: 'HTTP ' + r.status };
    else {
      const rel = await r.json();
      const ext = IS_MAC ? /\.(dmg|zip)$/i : /\.exe$/i;
      const asset = (rel.assets || []).find(x => /^glasshub/i.test(x.name) && ext.test(x.name));
      out = asset ? { status: 'ok', tag: rel.tag_name, url: asset.browser_download_url, size: asset.size, page: rel.html_url }
        : { status: 'noasset', tag: rel.tag_name, page: rel.html_url };
    }
  } catch (e) { return { status: 'err', msg: e.message }; }
  Object.assign(out, { t: Date.now(), repo });
  try { localStorage.setItem('gh.hubrel', JSON.stringify(out)); } catch {}
  return out;
}

/* ================= beállítások felület ================= */
function bindSettings() {
  const sw = (id, key, fn) => { const el = $(id); el.checked = !!S[key]; el.onchange = () => { S[key] = el.checked; saveSettings(); fn && fn(el.checked); }; };
  sw('#setAutoCheck', 'autoCheck');
  sw('#setFx', 'fx', on => { FX.setParticles(on); toParent({ type: 'fx', on }); });
  FX.setParticles(S.fx); if (!S.fx) setTimeout(() => toParent({ type: 'fx', on: false }), 1500);
  sw('#setTilt', 'tilt', on => FX.setTilt(on)); FX.setTilt(S.tilt);
  sw('#setTray', 'tray', on => api.setTray(on).catch(() => {}));
  api.setTray(!!S.tray).catch(() => {});
  $('#setToken').value = S.token || '';
  $('#setToken').onchange = () => { S.token = $('#setToken').value.trim(); saveSettings(); };
  $('#setHubRepo').value = S.hubRepo || '';
  $('#setHubRepo').onchange = () => { S.hubRepo = normRepo($('#setHubRepo').value); $('#setHubRepo').value = S.hubRepo; saveSettings(); };
  $('#checkHub').onclick = () => { S.hubRepo = normRepo($('#setHubRepo').value); saveSettings(); checkHub(true); };
  $('#appsDir').textContent = INFO.apps_dir; $('#appsDir').title = INFO.apps_dir;
  $('#sharedDir').textContent = INFO.shared_dir; $('#sharedDir').title = INFO.shared_dir;
  $('#openAppsDir').onclick = () => api.openFolder(INFO.apps_dir).catch(e => toast(String(e), 'bad'));
  $('#openSharedDir').onclick = () => api.openFolder(INFO.shared_dir).catch(e => toast(String(e), 'bad'));
  const as = $('#setAutostart');
  api.autostartGet().then(v => as.checked = !!v).catch(() => {});
  as.onchange = () => api.autostartSet(as.checked).then(() => toast(as.checked ? 'A GlassHub bejelentkezéskor elindul' : 'Automatikus indítás kikapcsolva', 'ok')).catch(e => { as.checked = !as.checked; toast(String(e), 'bad'); });
}

/* ================= saját frissítés ================= */
let hubUpdate = null, hubRel = null;
function setPill(kind, text) {
  const p = $('#updPill'); if (!p) return;
  p.className = 'server-pill ' + kind;
  p.querySelector('span').textContent = text;
}
async function checkHub(manual) {
  const st = $('#hubStatus');
  if (manual) st.textContent = 'Keresés…';
  const rel = await fetchRelease(S.hubRepo, manual);
  if (rel && rel.tag) hubRel = rel;
  if (rel.status === 'none') { st.textContent = 'Még nincs kiadás (Release) ebben a tárolóban.'; return; }
  if (rel.status === 'norepo') { st.textContent = 'Add meg a GitHub tárolót (felhasználó/tároló).'; return; }
  if (rel.status === 'limit' || rel.status === 'err') { if (manual) st.textContent = 'Nem sikerült ellenőrizni (a GitHub nem érhető el vagy elfogyott a korlát).'; return; }
  if (rel.status === 'noasset') { st.textContent = `Van kiadás (${rel.tag}), de nincs benne GlassHub ${IS_MAC ? '.dmg' : '.exe'}.`; return; }
  if (!newer(rel.tag, INFO.version)) { st.textContent = `A legfrissebb verziót használod (v${INFO.version}).`; setPill('ok', 'Naprakész'); return; }
  hubUpdate = rel;
  st.textContent = `Új verzió: ${rel.tag}`;
  setPill('upd', 'Frissítés elérhető');
  $('#ubTitle').textContent = `Új GlassHub verzió: ${rel.tag}`;
  $('#ubSub').textContent = `Jelenlegi: v${INFO.version}${IS_MAC ? ' · a letöltés a böngészőben indul' : ''}`;
  $('#updBanner').classList.remove('hidden');
}
$('#ubLater').onclick = () => $('#updBanner').classList.add('hidden');
$('#ubInstall').onclick = async () => {
  if (!hubUpdate) return;
  const b = $('#ubInstall');
  b.classList.add('loading'); b.querySelector('.btn-label').textContent = 'Letöltés';
  try { await api.selfUpdate(hubUpdate.url, hubUpdate.size || 0); if (IS_MAC) { b.classList.remove('loading'); b.querySelector('.btn-label').textContent = 'Frissítés'; } }
  catch (e) { b.classList.remove('loading'); b.querySelector('.btn-label').textContent = 'Frissítés'; toast('Frissítés sikertelen: ' + (e?.message || e), 'bad'); }
};
api.on('hub-dl', p => { const b = $('#ubInstall .btn-label'); if (b && p.total) b.textContent = `Letöltés ${Math.min(100, Math.round(p.got / p.total * 100))}%`; });

async function checkAll() {
  const btn = $('#checkAll'); if (btn) btn.disabled = true;
  const s = $('#checkAllStatus'); if (s) s.textContent = 'Keresés…';
  try { await Promise.all([checkHub(true), refreshBrowser(true)]); } catch {}
  const lines = [];
  // GlassHub
  if (hubRel && hubRel.tag && newer(hubRel.tag, INFO.version)) lines.push(`GlassHub: új verzió elérhető (${hubRel.tag}) – lásd a sávot fent.`);
  else lines.push(`GlassHub: naprakész (v${INFO.version}).`);
  // GlassBrowser
  if (!BR.installed) lines.push('GlassBrowser: nincs telepítve – a kártyáján telepítheted.');
  else if (brRel && brRel.url && BR.version && newer(brRel.tag, BR.version)) lines.push(`GlassBrowser: új verzió elérhető (${brRel.tag}) – a kártyáján frissítheted.`);
  else lines.push(`GlassBrowser: naprakész${BR.version ? ' (v' + BR.version + ')' : ''}.`);
  if (s) s.innerHTML = lines.map(esc).join('<br>');
  if (btn) btn.disabled = false;
}
const _caBtn = $('#checkAll'); if (_caBtn) _caBtn.onclick = checkAll;

document.addEventListener('visibilitychange', () => FX.pause(document.hidden));

/* ================= indulás ================= */
(async () => {
  try { INFO = await api.info(); } catch (e) { console.warn(e); }
  bindSettings();
  $('#stVersion').textContent = 'v' + INFO.version;
  $('#about').textContent = `GlassHub v${INFO.version} · Tauri + Rust · ${IS_MAC ? 'WebKit' : 'WebView2 ' + (navigator.userAgent.match(/Edg\/([\d.]+)/)?.[1] || navigator.userAgent.match(/Chrome\/([\d.]+)/)?.[1] || '—')}`;
  renderMods();
  refreshBrowser(false);
  loadDevices();
  readShareId(); setInterval(readShareId, 5000);
  if (S.autoCheck) setTimeout(() => checkHub(false), 4000);
  setInterval(() => { if (S.autoCheck) checkHub(false); refreshBrowser(false); }, 3 * 3600 * 1000);
  addEventListener('focus', () => api.browserStatus().then(b => { BR = b; renderBrowser(); }).catch(() => {}));
})();
