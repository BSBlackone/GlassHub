// GlassKey – felület logika (az állapotot a Rust motor adja, gk-state eseményekben)
'use strict';
const $ = s => document.querySelector(s);
const $$ = s => [...document.querySelectorAll(s)];
const TAURI = window.__TAURI__;
const api = TAURI ? (() => {
  const inv = TAURI.core.invoke, win = () => TAURI.window.getCurrentWindow();
  return {
    tauri: true,
    info: () => inv('app_info'),
    state: () => inv('state'),
    connectLan: addr => inv('connect_lan', { addr }),
    connectId: id => inv('connect_id', { id }),
    approve: (sid, ok) => inv('approve', { sid, ok }),
    forget: id => inv('forget', { id }),
    setLayout: (selfPos, devices) => inv('set_layout', { selfPos, devices }),
    setSettings: settings => inv('set_settings', { settings }),
    setAutostart: on => inv('set_autostart', { on }),
    openPermission: () => inv('open_permission'),
    installUpdate: url => inv('install_update', { url }),
    quit: () => inv('quit'),
    minimize: () => win().minimize(),
    maximize: () => win().toggleMaximize(),
    close: () => inv('hide_window'),
    on: (ev, fn) => TAURI.event.listen(ev, e => fn(e.payload)),
  };
})() : (window.__mockApi || {
  // böngészős előnézet (Tauri nélkül)
  tauri: false,
  info: async () => ({ version: 'dev', autostart: false, log: '' }),
  state: async () => null, connectLan() {}, connectId() {}, approve() {}, forget() {}, setLayout() {}, setSettings() {},
  setAutostart: async on => on, installUpdate: async () => { throw new Error('csak az asztali appban'); }, quit() {},
  minimize() {}, maximize() {}, close() {}, on() {},
});

/* ================= felület-beállítások (csak ezen a gépen) ================= */
const UI = Object.assign({ fx: true, tilt: true, updateRepo: 'Blackone111/GlassKey', trayHint: false }, safeJSON(localStorage.getItem('gk.ui')) || {});
function saveUI() { try { localStorage.setItem('gk.ui', JSON.stringify(UI)); } catch {} }
function safeJSON(s) { try { return JSON.parse(s); } catch { return null; } }

/* ================= segédek ================= */
const fmtId = id => String(id || '').replace(/\D/g, '').replace(/(\d{3})(?=\d)/g, '$1 ').trim();
const esc = s => String(s ?? '').replace(/[&<>"']/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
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
const ICON_PC = '<svg viewBox="0 0 24 24"><rect x="3" y="4" width="18" height="12" rx="2"/><path d="M8 20h8"/></svg>';
const ICON_X = '<svg viewBox="0 0 12 12"><path d="M3 3l6 6M9 3l-6 6"/></svg>';
const ICON_CURSOR = '<svg viewBox="0 0 24 24"><path d="M5 3l14 7-6 2-2 6-6-15Z"/></svg>';

let ST = null;          // utolsó állapot a motortól
let shownId = null;

/* ================= állapot megjelenítése ================= */
function render(st) {
  if (!st) return;
  ST = st;
  const me = st.me;
  // jelzőszerver
  const pill = $('#serverPill');
  if (!st.settings.internet) { pill.className = 'server-pill lan'; pill.lastChild.textContent = 'Csak helyi hálózat'; }
  else {
    const m = { online: ['ok', 'Online'], connecting: ['', 'Kapcsolódás…'], offline: ['bad', 'Offline – újrapróbálás'] }[me.signal] || ['', '…'];
    pill.className = 'server-pill ' + m[0]; pill.lastChild.textContent = m[1];
  }
  if (me.signalId && me.signalId !== shownId) { shownId = me.signalId; renderMyId(me.signalId); }
  $('#myName').textContent = me.name;
  $('#permBanner').classList.toggle('hidden', me.permission !== false);
  if (me.os === 'macos') $('#autostartLabel').textContent = 'Indítás bejelentkezéskor (a menüsoron)';
  $('#ipLine').innerHTML = (me.ips.length ? me.ips : ['nincs hálózat']).map(ip => `<span>${esc(ip)}</span>`).join('');
  // most
  const np = $('#nowPill');
  if (st.active) { np.className = 'now-pill remote'; $('#nowText').innerHTML = `Vezérelt gép: <b>${esc(st.active.name)}</b>`; }
  else if (st.controlledBy) { np.className = 'now-pill controlled'; $('#nowText').innerHTML = `Ezt a gépet most <b>${esc(st.controlledBy.name)}</b> vezérli`; }
  else { np.className = 'now-pill'; $('#nowText').textContent = 'Ezt a gépet használod'; }
  renderStage(st);
  renderFound(st);
  renderPaired(st);
  renderPending(st);
  renderWaiting(st);
  fillSettings(st.settings, me);
}

function renderMyId(id) {
  const box = $('#myIdDigits');
  box.innerHTML = '';
  [...fmtId(id)].forEach((ch, i) => {
    const s = document.createElement('span');
    if (ch === ' ') { s.className = 'gap'; } else { s.className = 'd'; s.textContent = ch; s.style.animationDelay = i * 45 + 'ms'; }
    box.appendChild(s);
  });
}

/* ---------------- elrendezés ---------------- */
const CW = 168, CH = 106, GAP = 18;
const tiles = new Map();
let drag = null;

function nodesOf(st) {
  const n = [{ id: 'self', self: true, pos: st.selfPos, name: st.me.name, screens: st.me.screens }];
  for (const d of st.devices) if (d.pos) n.push({ id: d.id, pos: d.pos, name: d.name, screens: d.screens, dev: d });
  return n;
}
function nodeState(n, st) {
  if (n.self) return { cls: '', dot: 'ok', foot: ['Ez a gép', st.me.ips[0] || ''] };
  const d = n.dev, out = d.out;
  if (out && out.phase === 'active') return { cls: '', dot: 'ok', foot: [out.link.replace(/ · .*$/, ''), out.rtt != null ? out.rtt + ' ms' : ''], title: out.link };
  if (out || d.connecting) return { cls: 'connecting', dot: 'wait', foot: [out && out.phase === 'waiting' ? 'Jóváhagyásra vár' : 'Kapcsolódás…', ''] };
  return { cls: 'offline', dot: '', foot: ['Nem elérhető', d.lan ? 'LAN' : ''] };
}
function miniScreens(screens) {
  if (!screens || !screens.length) screens = [[0, 0, 1920, 1080]];
  const MW = CW - 24, MH = CH - 62; // a kis kép területe (px)
  const x0 = Math.min(...screens.map(s => s[0])), y0 = Math.min(...screens.map(s => s[1]));
  const bw = Math.max(...screens.map(s => s[0] + s[2])) - x0, bh = Math.max(...screens.map(s => s[1] + s[3])) - y0;
  const k = Math.min(0.9 * MW / bw, 0.84 * MH / bh);
  const ox = (MW - bw * k) / 2, oy = (MH - bh * k) / 2;
  const pc = (v, of) => (v / of * 100).toFixed(2) + '%';
  return screens.map(s => `<span style="left:${pc(ox + (s[0] - x0) * k + 1, MW)};top:${pc(oy + (s[1] - y0) * k + 1, MH)};width:${pc(s[2] * k - 2, MW)};height:${pc(s[3] * k - 2, MH)}"></span>`).join('');
}
const cellXY = (p, c) => [(p[0] - c[0]) * (CW + GAP) - CW / 2, (p[1] - c[1]) * (CH + GAP) - CH / 2];

function renderStage(st) {
  const inner = $('#stageInner');
  const nodes = nodesOf(st);
  if (drag) return; // húzás közben nem rajzolunk újra
  const xs = nodes.map(n => n.pos[0]), ys = nodes.map(n => n.pos[1]);
  const c = [(Math.min(...xs) + Math.max(...xs)) / 2, (Math.min(...ys) + Math.max(...ys)) / 2];
  inner.dataset.c = JSON.stringify(c);
  // célcellák (húzáskor látszanak)
  inner.querySelectorAll('.cell-ghost, .link-line').forEach(e => e.remove());
  for (let y = Math.min(...ys) - 1; y <= Math.max(...ys) + 1; y++) for (let x = Math.min(...xs) - 1; x <= Math.max(...xs) + 1; x++) {
    const g = document.createElement('div');
    g.className = 'cell-ghost'; g.dataset.x = x; g.dataset.y = y;
    const [l, t] = cellXY([x, y], c);
    g.style.cssText = `left:${l}px;top:${t}px;width:${CW}px;height:${CH}px`;
    inner.appendChild(g);
  }
  // összeköttetések a szomszédok között
  const live = n => n.self || (n.dev.out && n.dev.out.phase === 'active');
  for (const a of nodes) for (const b of nodes) {
    if (a === b || !(b.pos[0] - a.pos[0] === 1 && b.pos[1] === a.pos[1] || b.pos[1] - a.pos[1] === 1 && b.pos[0] === a.pos[0])) continue;
    const [ax, ay] = cellXY(a.pos, c), [bx, by] = cellXY(b.pos, c);
    const l = document.createElement('div');
    l.className = 'link-line' + (live(a) && live(b) ? ' on' : '');
    const horiz = a.pos[1] === b.pos[1];
    const x1 = horiz ? ax + CW - 6 : ax + CW / 2, y1 = horiz ? ay + CH / 2 : ay + CH - 6;
    const x2 = horiz ? bx + 6 : bx + CW / 2, y2 = horiz ? by + CH / 2 : by + 6;
    l.style.cssText = `left:${x1}px;top:${y1 - 2}px;width:${Math.hypot(x2 - x1, y2 - y1)}px;transform:rotate(${Math.atan2(y2 - y1, x2 - x1)}rad)`;
    inner.prepend(l);
  }
  // csempék
  const seen = new Set();
  const activeId = st.active ? st.active.id : 'self';
  for (const n of nodes) {
    seen.add(n.id);
    let t = tiles.get(n.id);
    if (!t) {
      t = document.createElement('div');
      t.className = 'tile';
      t.dataset.id = n.id;
      t.innerHTML = `<div class="tile-head"><i class="dot"></i><b></b>${n.self ? '' : `<button class="tile-x" title="Kivétel az elrendezésből">${ICON_X}</button>`}</div><div class="mini"></div><div class="tile-foot"><span></span><span></span></div>`;
      t.addEventListener('pointerdown', startDrag);
      const x = t.querySelector('.tile-x');
      if (x) x.addEventListener('pointerdown', e => { e.stopPropagation(); unplace(n.id); });
      inner.appendChild(t);
      tiles.set(n.id, t);
    }
    const s = nodeState(n, st);
    t.className = `tile ${n.self ? 'self' : ''} ${s.cls} ${n.id === activeId ? 'active' : ''}`;
    t.querySelector('b').textContent = n.self ? `${n.name}` : n.name;
    t.querySelector('.dot').className = 'dot ' + s.dot;
    const key = JSON.stringify(n.screens);
    if (t.dataset.sk !== key) { t.dataset.sk = key; t.querySelector('.mini').innerHTML = miniScreens(n.screens); }
    const f = t.querySelectorAll('.tile-foot span');
    f[0].textContent = s.foot[0]; f[1].textContent = s.foot[1];
    t.title = s.title || '';
    const [l, tp] = cellXY(n.pos, c);
    t.style.left = l + 'px'; t.style.top = tp + 'px'; t.style.width = CW + 'px'; t.style.height = CH + 'px';
  }
  for (const [id, t] of tiles) if (!seen.has(id)) { t.remove(); tiles.delete(id); }
  // a kurzor jelzi, melyik gépen jár az egér
  let cur = inner.querySelector('.cursor-dot');
  if (!cur) { cur = document.createElement('div'); cur.className = 'cursor-dot'; cur.innerHTML = ICON_CURSOR; inner.appendChild(cur); }
  const an = nodes.find(n => n.id === activeId) || nodes[0];
  const [al, at] = cellXY(an.pos, c);
  cur.style.left = (al + CW - 26) + 'px'; cur.style.top = (at + 14) + 'px';
  const placed = nodes.length - 1;
  $('#layoutInfo').textContent = placed ? `${placed} további gép` : '';
  $('#stageHint2').textContent = placed ? '' : 'Adj hozzá egy gépet lent.';
}

function startDrag(e) {
  if (e.button !== 0) return;
  const t = e.currentTarget;
  const inner = $('#stageInner');
  const r = t.getBoundingClientRect();
  drag = { t, id: t.dataset.id, dx: e.clientX - r.left, dy: e.clientY - r.top, sx: e.clientX, sy: e.clientY, moved: false, c: JSON.parse(inner.dataset.c), cell: null };
  t.setPointerCapture(e.pointerId);
  t.addEventListener('pointermove', moveDrag);
  t.addEventListener('pointerup', endDrag, { once: true });
  t.addEventListener('pointercancel', endDrag, { once: true });
}
function moveDrag(e) {
  if (!drag) return;
  if (!drag.moved && Math.hypot(e.clientX - drag.sx, e.clientY - drag.sy) < 4) return;
  if (!drag.moved) { drag.moved = true; drag.t.classList.add('drag'); $('#stage').classList.add('dragging'); }
  const ir = $('#stageInner').getBoundingClientRect();
  const l = e.clientX - ir.left - drag.dx, t = e.clientY - ir.top - drag.dy;
  drag.t.style.left = l + 'px'; drag.t.style.top = t + 'px';
  const cx = Math.round((l + CW / 2) / (CW + GAP) + drag.c[0]), cy = Math.round((t + CH / 2) / (CH + GAP) + drag.c[1]);
  drag.cell = [cx, cy];
  $$('.cell-ghost').forEach(g => g.classList.toggle('hot', +g.dataset.x === cx && +g.dataset.y === cy));
}
function endDrag() {
  const d = drag;
  drag = null;
  if (!d) return;
  d.t.removeEventListener('pointermove', moveDrag);
  d.t.classList.remove('drag');
  $('#stage').classList.remove('dragging');
  $$('.cell-ghost.hot').forEach(g => g.classList.remove('hot'));
  if (!d.moved || !d.cell || !ST) { render(ST); return; }
  const nodes = nodesOf(ST);
  const me = nodes.find(n => n.id === d.id);
  const other = nodes.find(n => n.id !== d.id && n.pos[0] === d.cell[0] && n.pos[1] === d.cell[1]);
  if (other) other.pos = me.pos; // csere
  me.pos = d.cell;
  applyLayout(nodes);
}
function applyLayout(nodes, removed) {
  const self = nodes.find(n => n.self);
  const devs = nodes.filter(n => !n.self).map(n => [n.id, n.pos]);
  if (removed) devs.push([removed, null]);
  // azonnali visszajelzés, a motor válasza felülírja
  ST.selfPos = self.pos;
  for (const d of ST.devices) { const m = devs.find(x => x[0] === d.id); if (m) d.pos = m[1]; }
  render(ST);
  api.setLayout(self.pos, devs);
}
function unplace(id) {
  if (!ST) return;
  const d = ST.devices.find(x => x.id === id);
  applyLayout(nodesOf(ST).filter(n => n.id !== id), id);
  toast(`${d ? d.name : 'A gép'} kivéve az elrendezésből – a „Gép hozzáadása” listából visszarakhatod`);
}

/* ---------------- gép hozzáadása ---------------- */
const adding = new Map();
function renderFound(st) {
  const ul = $('#foundList');
  const items = st.discovered;
  const key = JSON.stringify(items.map(i => [i.id, i.name, i.addr])) + [...adding.keys()].join();
  if (ul.dataset.k === key) return;
  ul.dataset.k = key;
  if (!items.length) {
    ul.innerHTML = `<li class="scan" style="--i:0;background:none;border:0"><div class="radar"><span></span><span></span><span></span><div class="radar-core">${ICON_PC}</div></div><span>Keresés a helyi hálózaton… Indítsd el a GlassKeyt a másik gépen is.</span></li>`;
    return;
  }
  ul.innerHTML = '';
  items.forEach((it, i) => {
    const li = document.createElement('li');
    li.style.setProperty('--i', i);
    li.innerHTML = `<div class="av">${ICON_PC}</div><div class="fn"><b>${esc(it.name)}</b><small>${esc(it.addr.replace(/:\d+$/, ''))}${it.known ? ' · párosítva' : ''}</small></div><button class="btn primary"><span class="btn-label">Hozzáadás</span></button>`;
    const b = li.querySelector('button');
    if (adding.has(it.id)) b.classList.add('loading');
    b.onclick = () => {
      adding.set(it.id, Date.now());
      b.classList.add('loading');
      api.connectLan(it.id);
      setTimeout(() => { adding.delete(it.id); if (ST) { $('#foundList').dataset.k = ''; renderFound(ST); } }, 12000);
    };
    ul.appendChild(li);
  });
}

const remoteInput = $('#remoteId');
remoteInput.addEventListener('input', () => {
  const pos = remoteInput.selectionStart, before = remoteInput.value.length;
  remoteInput.value = fmtId(remoteInput.value.replace(/\D/g, '').slice(0, 9));
  const diff = remoteInput.value.length - before;
  remoteInput.setSelectionRange(pos + diff, pos + diff);
});
function connectById() {
  const id = remoteInput.value.replace(/\D/g, '');
  if (id.length !== 9) { const w = $('.id-input-wrap'); w.classList.remove('shake'); void w.offsetWidth; w.classList.add('shake'); return; }
  const b = $('#connectBtn');
  b.classList.add('loading');
  setTimeout(() => b.classList.remove('loading'), 6000);
  api.connectId(id);
}
remoteInput.addEventListener('keydown', e => { if (e.key === 'Enter') connectById(); });
$('#connectBtn').onclick = connectById;
$('#manualIp').onclick = () => { $('#ipRow').classList.toggle('hidden'); $('#ipInput').focus(); };
function connectIp() { const v = $('#ipInput').value.trim(); if (v) { api.connectLan(v); toast('Kapcsolódás: ' + v); } }
$('#ipConnect').onclick = connectIp;
$('#ipInput').addEventListener('keydown', e => { if (e.key === 'Enter') connectIp(); });
function copyId() {
  if (!shownId) return;
  navigator.clipboard.writeText(shownId).then(() => toast('Azonosító vágólapra másolva', 'ok')).catch(() => {});
}
$('#myId').onclick = copyId;

/* ---------------- párosított gépek ---------------- */
function renderPaired(st) {
  const ul = $('#pairedList');
  const key = JSON.stringify(st.devices.map(d => [d.id, d.name, d.pos, d.mayControlMe]));
  if (ul.dataset.k === key) return;
  ul.dataset.k = key;
  if (!st.devices.length) { ul.innerHTML = '<li class="empty">Még nincs párosított gép</li>'; return; }
  ul.innerHTML = '';
  for (const d of st.devices) {
    const li = document.createElement('li');
    const tags = [d.pos ? '<span class="tag ok">ezt vezérlem</span>' : '', d.mayControlMe ? '<span class="tag">vezérelhet engem</span>' : ''].join('');
    li.innerHTML = `<b>${esc(d.name)}</b>${tags}<button class="link">Elfelejtés</button>`;
    li.querySelector('button').onclick = () => {
      if (li.dataset.sure) { api.forget(d.id); toast(`${d.name} elfelejtve – újra jóvá kell hagyni`); }
      else { li.dataset.sure = 1; li.querySelector('button').textContent = 'Biztos?'; setTimeout(() => { delete li.dataset.sure; li.querySelector('button').textContent = 'Elfelejtés'; }, 3000); }
    };
    ul.appendChild(li);
  }
}

/* ---------------- jóváhagyás ---------------- */
let apSid = null;
const dismissed = new Set();
function renderPending(st) {
  const p = st.pending.find(x => !dismissed.has(x.sid));
  if (!p) { if (apSid != null) { apSid = null; closeModal($('#approveModal')); } return; }
  if (apSid === p.sid) return;
  apSid = p.sid;
  $('#apName').textContent = p.name || 'Egy gép';
  $('#apAvatar').textContent = (p.name || '?').trim().charAt(0).toUpperCase();
  $('#apCode').textContent = p.code;
  $('#apLink').textContent = p.link;
  openModal($('#approveModal'));
}
$('#apAccept').onclick = () => { if (apSid == null) return; api.approve(apSid, true); dismissed.add(apSid); apSid = null; closeModal($('#approveModal')); };
$('#apReject').onclick = () => { if (apSid == null) return; api.approve(apSid, false); dismissed.add(apSid); apSid = null; closeModal($('#approveModal')); };

function renderWaiting(st) {
  const w = st.waiting.find(x => x.phase === 'waiting');
  const b = $('#waitBanner');
  if (!w) { b.classList.add('hidden'); return; }
  $('#wbTitle').textContent = `Hagyd jóvá a(z) ${w.name || 'másik'} gépen – ellenőrző kód:`;
  $('#wbCode').textContent = w.code;
  b.classList.remove('hidden');
}

/* ---------------- beállítások ---------------- */
let settingsFilled = false;
function fillSettings(s, me) {
  const set = (sel, prop, v) => { const el = $(sel); if (document.activeElement !== el) el[prop] = v; };
  set('#setCorner', 'value', s.corner); $('#cornerOut').textContent = s.corner + ' px';
  set('#setDelay', 'value', s.delay_ms); $('#delayOut').textContent = s.delay_ms ? s.delay_ms + ' ms' : 'azonnal';
  set('#setBlockBtn', 'checked', s.block_while_button);
  set('#setHide', 'checked', s.hide_cursor);
  set('#setSwap', 'checked', s.swap_ctrl_cmd);
  set('#setClipText', 'checked', s.clip_text);
  set('#setClipImg', 'checked', s.clip_image);
  set('#setInternet', 'checked', s.internet);
  if (!settingsFilled) {
    $('#setName').value = s.name; $('#setServer').value = s.signal_url;
    settingsFilled = true;
  }
  FX.fillRange($('#setCorner')); FX.fillRange($('#setDelay'));
  $('#portInfo').textContent = `Helyi hálózat: TCP ${s.tcp_port}, felfedezés UDP ${s.disc_port}. Ha a Windows tűzfal rákérdez, engedélyezd (magánhálózat).`;
}
function pushSettings(patch) {
  if (!ST) return;
  const s = Object.assign({}, ST.settings, patch);
  ST.settings = s;
  api.setSettings(s);
}
$('#setCorner').addEventListener('input', e => { $('#cornerOut').textContent = e.target.value + ' px'; });
$('#setCorner').addEventListener('change', e => pushSettings({ corner: +e.target.value }));
$('#setDelay').addEventListener('input', e => { $('#delayOut').textContent = +e.target.value ? e.target.value + ' ms' : 'azonnal'; });
$('#setDelay').addEventListener('change', e => pushSettings({ delay_ms: +e.target.value }));
$('#setBlockBtn').onchange = e => pushSettings({ block_while_button: e.target.checked });
$('#setHide').onchange = e => pushSettings({ hide_cursor: e.target.checked });
$('#setSwap').onchange = e => pushSettings({ swap_ctrl_cmd: e.target.checked });
$('#permBtn').onclick = () => api.openPermission && api.openPermission();
$('#setClipText').onchange = e => pushSettings({ clip_text: e.target.checked });
$('#setClipImg').onchange = e => pushSettings({ clip_image: e.target.checked });
$('#setInternet').onchange = e => pushSettings({ internet: e.target.checked });
$('#saveNet').onclick = () => {
  let url = $('#setServer').value.trim();
  pushSettings({ name: $('#setName').value.trim(), signal_url: url });
  toast('Mentve', 'ok');
};
$('#autostart').onchange = async e => {
  try { e.target.checked = await api.setAutostart(e.target.checked); toast(e.target.checked ? 'A GlassKey a Windows-zal indul (a tálcán)' : 'Automatikus indítás kikapcsolva', 'ok'); }
  catch (err) { toast('Nem sikerült: ' + err, 'bad'); }
};
$('#setFx').checked = UI.fx; FX.setParticles(UI.fx);
$('#setFx').onchange = e => { UI.fx = e.target.checked; FX.setParticles(UI.fx); saveUI(); };
$('#setTilt').checked = UI.tilt; FX.setTilt(UI.tilt);
$('#setTilt').onchange = e => { UI.tilt = e.target.checked; FX.setTilt(UI.tilt); saveUI(); };
$('#quitBtn').onclick = () => api.quit();

/* ---------------- navigáció, ablak ---------------- */
$$('.nav-btn').forEach((b, i) => b.onclick = () => {
  $$('.nav-btn').forEach(x => x.classList.toggle('active', x === b));
  $('.nav-indicator').style.transform = `translateY(${i * 60}px)`;
  $$('.view').forEach(v => v.classList.toggle('active', v.id === 'view-' + b.dataset.view));
  $$('#view-' + b.dataset.view + ' .reveal').forEach(el => { el.style.animation = 'none'; void el.offsetWidth; el.style.animation = ''; });
});
$$('[data-win]').forEach(b => b.onclick = () => {
  if (b.dataset.win === 'close' && !UI.trayHint) { UI.trayHint = true; saveUI(); toast('A GlassKey a tálcán fut tovább – kilépés a tálcaikon menüjéből'); setTimeout(api.close, 900); return; }
  ({ min: api.minimize, max: api.maximize, close: api.close })[b.dataset.win]();
});
document.addEventListener('visibilitychange', () => FX.pause(document.hidden));
addEventListener('wheel', e => { if (e.ctrlKey) e.preventDefault(); }, { passive: false });
addEventListener('keydown', e => { if (e.ctrlKey && ['Equal', 'Minus', 'Digit0', 'NumpadAdd', 'NumpadSubtract', 'Numpad0'].includes(e.code)) e.preventDefault(); }, true);

/* ================= frissítések (GitHub Releases) ================= */
let appVersion = '0.0.0', pendingUpdate = null;
function normRepo(v) {
  v = String(v || '').trim().replace(/\.git$/, '').replace(/\/+$/, '');
  const m = /github\.com\/([^/]+\/[^/]+)/i.exec(v);
  return m ? m[1] : v;
}
function verNum(v) { return String(v || '').replace(/^v/i, '').split(/[.\-+]/).slice(0, 3).map(x => parseInt(x, 10) || 0); }
function newer(a, b) { const x = verNum(a), y = verNum(b); for (let i = 0; i < 3; i++) { if (x[i] !== y[i]) return x[i] > y[i]; } return false; }
async function checkUpdate(manual) {
  // a GlassHubon belül a Hub frissít egyben: ne fogyasszuk a GitHub API keretét
  if (document.documentElement.classList.contains('embedded')) return;
  const repo = normRepo(UI.updateRepo);
  const st = $('#updStatus');
  if (!/^[\w.-]+\/[\w.-]+$/.test(repo)) { if (manual) st.textContent = 'Add meg a GitHub tárolót (felhasználó/tároló).'; return; }
  if (manual) st.textContent = 'Keresés…';
  try {
    const r = await fetch(`https://api.github.com/repos/${repo}/releases/latest`, { headers: { Accept: 'application/vnd.github+json' } });
    if (r.status === 404) { if (manual) st.textContent = 'Még nincs kiadás (Release) ebben a tárolóban.'; return; }
    if (!r.ok) throw new Error('HTTP ' + r.status);
    const rel = await r.json();
    const mac = ST && ST.me.os === 'macos';
    const asset = (rel.assets || []).find(a => mac ? /^glasskey.*(mac|\.dmg).*$/i.test(a.name) : /^glasskey.*\.exe$/i.test(a.name));
    if (!newer(rel.tag_name, appVersion)) { if (manual) st.textContent = `A legfrissebb verziót használod (v${appVersion}).`; return; }
    if (!asset) { st.textContent = `Van új kiadás (${rel.tag_name}), de nincs benne ehhez a rendszerhez való fájl.`; return; }
    pendingUpdate = { tag: rel.tag_name, url: asset.browser_download_url, notes: (rel.name || '').trim() };
    st.textContent = `Új verzió: ${rel.tag_name}`;
    $('#ubTitle').textContent = `Új verzió érhető el: ${rel.tag_name}`;
    $('#ubSub').textContent = `Jelenlegi: v${appVersion}${pendingUpdate.notes && pendingUpdate.notes !== rel.tag_name ? ' · ' + pendingUpdate.notes : ''}`;
    $('#updBanner').classList.remove('hidden');
  } catch (e) {
    if (manual) st.textContent = 'Nem sikerült ellenőrizni: ' + e.message;
  }
}
$('#ubLater').onclick = () => $('#updBanner').classList.add('hidden');
$('#ubInstall').onclick = async () => {
  if (!pendingUpdate) return;
  if (ST && ST.active) { toast('Előbb hozd vissza az egeret erre a gépre', 'bad'); return; }
  const b = $('#ubInstall');
  b.classList.add('loading'); b.querySelector('.btn-label').textContent = 'Letöltés';
  try { await api.installUpdate(pendingUpdate.url); }
  catch (e) { b.classList.remove('loading'); b.querySelector('.btn-label').textContent = 'Frissítés'; toast('Frissítés sikertelen: ' + (e.message || e), 'bad'); }
};
$('#checkUpd').onclick = () => { UI.updateRepo = normRepo($('#setRepo').value); $('#setRepo').value = UI.updateRepo; saveUI(); checkUpdate(true); };

/* ================= indulás ================= */
(async () => {
  const info = await api.info();
  appVersion = info.version || appVersion;
  $('#autostart').checked = !!info.autostart;
  UI.updateRepo = normRepo(UI.updateRepo); $('#setRepo').value = UI.updateRepo;
  $('#about').textContent = `GlassKey v${info.version} · Tauri + Rust${info.log ? ' · napló: ' + info.log : ''}`;
  api.on('gk-state', render);
  api.on('gk-toast', t => toast(t.text, t.kind));
  api.on('gk-approve', () => api.state().then(render));
  render(await api.state());
  setTimeout(() => checkUpdate(false), 4000);
  setInterval(() => checkUpdate(false), 6 * 3600 * 1000);
})();
