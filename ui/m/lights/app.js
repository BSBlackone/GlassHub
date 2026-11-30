// GlassLights – RGB világítás vezérlése (OpenRGB motorral)
'use strict';
let ST = null, S = null, scanUntil = 0, scanT = null;
const EFFECTS = [
  ['wave', 'Hullám', 'Szivárvány hullám végig az eszközökön'],
  ['rainbow', 'Szivárvány', 'Minden LED együtt vált színt'],
  ['aurora', 'Aurora', 'A két szín hullámzik, mint a GlassHub háttere'],
  ['breath', 'Lélegzés', 'Lassú ki-be halványulás'],
  ['cycle', 'Színváltás', 'Lágy átmenet a két szín között'],
  ['chase', 'Fénycsík', 'Futó fény a második szín felett'],
  ['static', 'Egyszínű', 'Egy szín mindenhol'],
  ['gradient', 'Átmenet', 'Színátmenet a LED-eken végig'],
  ['temp', 'Hőmérséklet', 'Hideg türkiztől forró pirosig'],
  ['off', 'Kikapcsolva', 'Minden fény le'],
];
const SWATCH = ['#7c5cff', '#22d3ee', '#f472b6', '#ff3b30', '#ff9500', '#ffd60a', '#34d399', '#0a84ff', '#ffffff'];
const KIND = {
  keyboard: '<rect x="2" y="7" width="20" height="10" rx="2"/><path d="M6 11h.01M10 11h.01M14 11h.01M18 11h.01M7 14h10"/>',
  mouse: '<rect x="6" y="3" width="12" height="18" rx="6"/><path d="M12 7v3"/>',
  gpu: '<rect x="2" y="6" width="20" height="12" rx="2"/><circle cx="9" cy="12" r="3"/><path d="M16 10h3M16 14h3"/>',
  dram: '<rect x="2" y="7" width="20" height="10" rx="1.5"/><path d="M6 17v3M10 17v3M14 17v3M18 17v3"/>',
  motherboard: '<rect x="3" y="3" width="18" height="18" rx="2"/><path d="M7 7h4v4H7zM15 7h2M15 11h2M7 15h10"/>',
  cooler: '<circle cx="12" cy="12" r="9"/><path d="M12 12c0-4 2-6 4-6M12 12c4 0 6 2 6 4M12 12c0 4-2 6-4 6M12 12c-4 0-6-2-6-4"/>',
  ledstrip: '<path d="M2 12h20"/><circle cx="5" cy="12" r="1.5"/><circle cx="10" cy="12" r="1.5"/><circle cx="15" cy="12" r="1.5"/><circle cx="20" cy="12" r="1.5"/>',
  headset: '<path d="M4 15v-3a8 8 0 0 1 16 0v3"/><rect x="2" y="14" width="5" height="7" rx="2"/><rect x="17" y="14" width="5" height="7" rx="2"/>',
  light: '<path d="M9 18h6M10 21h4"/><path d="M12 3a6 6 0 0 0-4 10.5c.8.8 1 1.5 1 2.5h6c0-1 .2-1.7 1-2.5A6 6 0 0 0 12 3Z"/>',
};
const SRC = { openrgb: 'OpenRGB', wdl: 'Windows', razer: 'Razer Chroma', ss: 'SteelSeries' };
const KIND_HU = { keyboard: 'Billentyűzet', mouse: 'Egér', gpu: 'Videokártya', dram: 'Memória', motherboard: 'Alaplap', cooler: 'Hűtő', ledstrip: 'LED szalag', headset: 'Fejhallgató', mousemat: 'Egérpad', light: 'Lámpa', speaker: 'Hangszóró', case: 'Gépház', gamepad: 'Kontroller', keypad: 'Billentyűzet', microphone: 'Mikrofon', storage: 'Tároló', accessory: 'Kiegészítő', headset_stand: 'Fejhallgató állvány', virtual: 'Virtuális', unknown: 'Eszköz' };

/* ---------- állapot ---------- */
async function load(state) {
  if (state) ST = state; else { try { ST = await api.call('rgb_state'); } catch { return; } }
  S = ST.settings;
  const devs = ST.devices || [];
  $('#setupInstall').classList.toggle('hidden', ST.installed || ST.connected);
  $('#setupStart').classList.toggle('hidden', !ST.installed || ST.connected);
  const any = ST.connected || devs.length > 0;
  $('#setupScan').classList.toggle('hidden', !ST.connected || devs.length > 0);
  $('#devCount').textContent = any ? `${devs.length} eszköz · ${devs.reduce((a, d) => a + d.leds, 0)} LED` : 'Nincs kapcsolat';
  $('#devCount').className = 'tag ' + (any ? 'ok' : '');
  $('#devSum').textContent = devs.length ? `${devs.length} eszköz` : '';
  $('#orgbGui').checked = !!ST.gui;
  $('#orgbState').textContent = ST.connected ? 'Kapcsolódva' : ST.installed ? 'Nem fut' : 'Nincs telepítve';
  $('#orgbState').className = 'tag ' + (ST.connected ? 'ok' : 'warn');
  $('#exePath').textContent = ST.exe ? 'Program: ' + ST.exe : '';
  setPill(any ? `${devs.length} eszköz · ${(EFFECTS.find(e => e[0] === S.effect) || ['', 'Saját módok'])[1]}` : ST.error || 'Nincs kapcsolat', any ? 'ok' : '', 'GlassLights');
  if (ST.connected && !devs.length && !scanT) { scanUntil = Date.now() + 60000; scanT = setInterval(autoScan, 4000); }
  fill();
  renderDevices();
}
async function autoScan() {
  if (Date.now() > scanUntil || (ST && ST.devices.length)) { clearInterval(scanT); scanT = null; return; }
  try { await load(await api.call('rgb_refresh')); } catch {}
}

/* ---------- vezérlők ---------- */
let filled = false;
function fill() {
  if (!S) return;
  if (!filled) {
    $('#effects').innerHTML = EFFECTS.map(([id, n, d]) => `<button class="tile" data-fx="${id}"><div class="sw"></div><b>${n}</b><small>${d}</small></button>`).join('');
    $('#swatches').innerHTML = SWATCH.map(c => `<button style="background:${c}" data-c="${c}" title="${c}"></button>`).join('');
    $('#autoApply').checked = S.auto_apply;
    $('#host').value = S.host; $('#port').value = S.port;
    filled = true;
  }
  $('#autoTask').checked = !!ST.task;
  $('#bright').value = S.brightness; $('#brOut').textContent = S.brightness + '%';
  $('#speed').value = S.speed; $('#spOut').textContent = S.speed;
  ['#bright', '#speed'].forEach(s => FX.fillRange($(s)));
  $('#c1').value = S.c1; $('#c2').value = S.c2;
  $$('#effects .tile').forEach(t => {
    t.classList.toggle('on', t.dataset.fx === S.effect);
    t.querySelector('.sw').className = 'sw ' + ({ breath: 'breath', static: 'static', gradient: 'static', off: 'static' }[t.dataset.fx] || '');
    t.querySelector('.sw').style.background = swatchBg(t.dataset.fx);
  });
  const fx = S.effect;
  $('#speedField').classList.toggle('hidden', ['static', 'gradient', 'off', 'temp', 'hardware'].includes(fx));
  $('#colorsField').classList.toggle('hidden', ['rainbow', 'wave', 'off', 'temp', 'hardware'].includes(fx));
  $('#c2Wrap').classList.toggle('hidden', ['static', 'breath'].includes(fx));
  $('#tempField').classList.toggle('hidden', fx !== 'temp');
  $$('#tempSrc button').forEach(b => b.classList.toggle('on', b.dataset.v === S.temp_src));
}
function swatchBg(fx) {
  const r = 'linear-gradient(90deg,#ff3b30,#ff9500,#ffd60a,#34d399,#22d3ee,#0a84ff,#7c5cff,#f472b6,#ff3b30)';
  return ({ wave: r, rainbow: r, aurora: `linear-gradient(90deg,${S.c1},${S.c2},${S.c1})`, breath: S.c1, cycle: `linear-gradient(90deg,${S.c1},${S.c2},${S.c1})`,
    chase: `linear-gradient(90deg,${S.c2}33 0%,${S.c1} 20%,${S.c2}33 35%,${S.c2}33 100%)`, static: S.c1, gradient: `linear-gradient(90deg,${S.c1},${S.c2})`,
    temp: 'linear-gradient(90deg,#22d3ee,#7c5cff,#fb7185)', off: '#111' })[fx];
}
let saveT = null;
function save(immediate) {
  fill();
  clearTimeout(saveT);
  saveT = setTimeout(() => api.call('rgb_set', { settings: S }).catch(e => toast(errText(e), 'bad')), immediate ? 0 : 120);
}
$('#effects').onclick = e => { const t = e.target.closest('[data-fx]'); if (t) { S.effect = t.dataset.fx; save(true); } };
$('#bright').oninput = e => { S.brightness = +e.target.value; save(); };
$('#speed').oninput = e => { S.speed = +e.target.value; save(); };
$('#c1').oninput = e => { S.c1 = e.target.value; save(); };
$('#c2').oninput = e => { S.c2 = e.target.value; save(); };
$('#swatches').onclick = e => { const b = e.target.closest('[data-c]'); if (b) { S.c1 = b.dataset.c; if (S.effect === 'off' || S.effect === 'temp' || S.effect === 'rainbow' || S.effect === 'wave') S.effect = 'static'; save(true); } };
$('#tempSrc').onclick = e => { const b = e.target.closest('[data-v]'); if (b) { S.temp_src = b.dataset.v; save(true); } };

/* ---------- élő előnézet (ugyanaz a számítás, mint a Rust oldalon) ---------- */
const hex = h => [1, 3, 5].map(i => parseInt((h || '#ffffff').slice(i, i + 2), 16) || 0);
const lerp = (a, b, t) => a.map((v, i) => v + (b[i] - v) * t);
function hsv(h, s, v) {
  h = ((h % 360) + 360) % 360 / 60; const c = v * s, x = c * (1 - Math.abs((h % 2) - 1)), m = v - c;
  const [r, g, b] = h < 1 ? [c, x, 0] : h < 2 ? [x, c, 0] : h < 3 ? [0, c, x] : h < 4 ? [0, x, c] : h < 5 ? [x, 0, c] : [c, 0, x];
  return [(r + m) * 255, (g + m) * 255, (b + m) * 255];
}
function ledColor(x, t, temp) {
  const c1 = hex(S.c1), c2 = hex(S.c2), sp = Math.max(1, Math.min(10, S.speed)), br = S.brightness / 100;
  let c;
  switch (S.effect) {
    case 'off': c = [0, 0, 0]; break;
    case 'static': c = c1; break;
    case 'gradient': c = lerp(c1, c2, x); break;
    case 'rainbow': c = hsv(t * sp * 18, 1, 1); break;
    case 'wave': c = hsv(x * 300 - t * sp * 40, 1, 1); break;
    case 'aurora': c = lerp(c1, c2, .5 + .5 * Math.sin(x * 6.283 * 1.2 - t * sp * .6)); break;
    case 'breath': { const k = .5 - .5 * Math.cos(t * sp * .7); c = lerp([0, 0, 0], c1, k * k); break; }
    case 'cycle': c = lerp(c1, c2, .5 - .5 * Math.cos(t * sp * .5)); break;
    case 'chase': { const pos = (t * sp * .25) % 1, dist = ((x - pos) % 1 + 1) % 1, k = Math.max(0, 1 - dist * 4); c = lerp(lerp([0, 0, 0], c2, .15), c1, k); break; }
    case 'temp': c = temp; break;
    default: c = c1;
  }
  return c.map(v => Math.max(0, Math.min(255, v * br)));
}
let temp = [34, 211, 238], t0 = performance.now(), raf = null;
function draw() {
  raf = requestAnimationFrame(draw);
  if (!S || !GH.active || views.cur !== 'fx') return;
  const cv = $('#ledPreview'), dpr = Math.min(devicePixelRatio || 1, 2), w = cv.clientWidth, h = cv.clientHeight;
  if (!w) return;
  if (cv.width !== w * dpr) { cv.width = w * dpr; cv.height = h * dpr; }
  const x = cv.getContext('2d'); x.setTransform(dpr, 0, 0, dpr, 0, 0);
  x.fillStyle = '#05050f'; x.fillRect(0, 0, w, h);
  const t = (performance.now() - t0) / 1000;
  const dot = (px, py, r, c) => { const s = `rgb(${c[0] | 0},${c[1] | 0},${c[2] | 0})`; x.shadowColor = s; x.shadowBlur = r * 3; x.fillStyle = s; x.beginPath(); x.arc(px, py, r, 0, 6.283); x.fill(); };
  // LED szalag felül
  const n = 36;
  for (let i = 0; i < n; i++) dot(18 + (i / (n - 1)) * (w - 36), 26, 4.5, ledColor(i / (n - 1), t, temp));
  // billentyűzet
  const cols = 18, rows = 5, kw = (w - 60) / cols, kh = 15, ky = 52;
  x.shadowBlur = 0;
  for (let r = 0; r < rows; r++) for (let c = 0; c < cols; c++) {
    const col = ledColor((c + r * .5) / cols, t, temp);
    x.shadowColor = `rgb(${col[0] | 0},${col[1] | 0},${col[2] | 0})`; x.shadowBlur = 10;
    x.fillStyle = `rgba(${col[0] | 0},${col[1] | 0},${col[2] | 0},.85)`;
    x.beginPath(); x.roundRect(30 + c * kw + 2, ky + r * (kh + 4), kw - 4, kh, 4); x.fill();
  }
  // ventilátor gyűrűk
  const fy = h - 24;
  for (let f = 0; f < 3; f++) {
    const cx = w / 2 + (f - 1) * 70;
    for (let i = 0; i < 12; i++) { const a = (i / 12) * 6.283; dot(cx + Math.cos(a) * 16, fy + Math.sin(a) * 16 - 4, 2.6, ledColor(((i / 12) + f * .33) % 1, t, temp)); }
  }
  x.shadowBlur = 0;
}
draw();
setInterval(async () => {
  if (!S || S.effect !== 'temp' || !GH.active) return;
  try { const s = await api.call('st_snapshot', {}); const v = S.temp_src === 'gpu' ? (s.gpus?.[0]?.temp ?? s.gpus?.[0]?.usage) : S.temp_src === 'load' ? s.cpu.usage : (s.cpu.temp ?? s.cpu.usage); const lo = S.temp_src === 'load' || (S.temp_src === 'cpu' && s.cpu.temp == null) ? 0 : 35, hi = S.temp_src === 'load' || (S.temp_src === 'cpu' && s.cpu.temp == null) ? 100 : 88; temp = hsv(190 - 190 * Math.max(0, Math.min(1, (v - lo) / (hi - lo))), 1, 1); } catch {}
}, 1000);

/* ---------- eszközök ---------- */
function renderDevices() {
  const devs = (ST && ST.devices) || [];
  if (!ST || (!ST.connected && !devs.length)) { $('#devList').innerHTML = '<div class="empty-state"><b>Nincs kapcsolat az RGB motorral</b>Indítsd el a Világítás lapon.</div>'; return; }
  $('#devList').innerHTML = devs.map(d => {
    const on = !S.disabled.includes(d.key), hw = S.hw[d.key], own = S.dev_color[d.key];
    return `<div class="row dev-row ${on ? '' : 'off'}" data-k="${esc(d.key)}">
      <div class="ico"><svg viewBox="0 0 24 24">${KIND[d.kind] || KIND.light}</svg></div>
      <div class="main"><b>${esc(d.name)}<span class="src-tag">${SRC[d.src] || 'OpenRGB'}</span></b><small>${esc(d.src === 'razer' || d.src === 'ss' ? 'Gyártói felület' : KIND_HU[d.kind] || d.kind)} · ${esc(d.vendor || '')}${d.src === 'openrgb' ? ` · ${d.leds} LED` : ''}${d.zones.length > 1 ? ' · ' + d.zones.length + ' zóna' : ''}${!d.direct ? ' · csak hardveres módok' : ''}${d.note ? ' · ' + esc(d.note) : ''}</small></div>
      <div class="side"><label class="switch" title="Vezérelje-e a GlassLights"><input type="checkbox" data-act="on" ${on ? 'checked' : ''}><span class="track"><span class="knob"></span></span></label></div>
      <div class="dev-ctrl">
        ${d.src !== 'openrgb' ? '' : '<span class="lbl">Mód:</span>'}<select data-act="mode" ${d.src !== 'openrgb' ? 'hidden' : ''}><option value="">GlassLights effekt</option>${d.modes.map(m => `<option ${hw && hw.mode === m.name ? 'selected' : ''}>${esc(m.name)}</option>`).join('')}</select>
        <input type="color" data-act="color" value="${esc((hw && hw.color) || own || S.c1)}" title="${hw ? 'A hardveres mód színe' : 'Saját szín (Egyszínű effektnél)'}">
        ${own && !hw ? '<button class="mini-btn" data-act="nocolor">Saját szín törlése</button>' : ''}
        ${hw ? '<button class="mini-btn" data-act="savehw" title="Az eszköz memóriájába menti: GlassHub nélkül is így marad">Mentés az eszközre</button>' : ''}
      </div></div>`;
  }).join('') || '<div class="empty-state"><b>Még nincs eszköz</b>Az RGB motor most keresi őket…</div>';
}
$('#devList').addEventListener('change', async e => {
  const row = e.target.closest('[data-k]'); if (!row) return;
  const k = row.dataset.k, act = e.target.dataset.act;
  if (act === 'on') { S.disabled = e.target.checked ? S.disabled.filter(x => x !== k) : S.disabled.concat(k); row.classList.toggle('off', !e.target.checked); save(true); }
  if (act === 'mode') {
    const mode = e.target.value;
    try {
      if (mode) { const m = { mode, color: row.querySelector('[data-act=color]').value, speed: S.speed }; await api.call('rgb_hw', { key: k, mode: m, save: false }); S.hw[k] = m; }
      else { await api.call('rgb_hw', { key: k, mode: null, save: false }); delete S.hw[k]; }
      renderDevices();
    } catch (er) { toast(errText(er), 'bad'); }
  }
  if (act === 'color') {
    const c = e.target.value;
    if (S.hw[k]) { S.hw[k].color = c; api.call('rgb_hw', { key: k, mode: S.hw[k], save: false }).catch(er => toast(errText(er), 'bad')); }
    else { S.dev_color[k] = c; save(true); renderDevices(); }
  }
});
$('#devList').addEventListener('click', async e => {
  const b = e.target.closest('button[data-act]'); if (!b) return;
  const k = b.closest('[data-k]').dataset.k;
  if (b.dataset.act === 'nocolor') { delete S.dev_color[k]; save(true); renderDevices(); }
  if (b.dataset.act === 'savehw') { try { await api.call('rgb_hw', { key: k, mode: S.hw[k], save: true }); toast('Elmentve az eszközre', 'ok'); } catch (er) { toast(errText(er), 'bad'); } }
});
$('#refreshDev').onclick = e => busy(e.currentTarget, async () => { try { await load(await api.call('rgb_refresh')); } catch (er) { toast(errText(er), 'bad'); } });

/* ---------- profilok ---------- */
async function loadProfiles() {
  if (!ST || !ST.connected) return;
  let p = [];
  try { p = await api.call('rgb_profiles'); } catch {}
  if (p.length) $('#profiles').innerHTML = p.map(n => `<button class="chip-btn" data-prof="${esc(n)}">${esc(n)}</button>`).join('');
}
$('#profiles').onclick = async e => {
  const b = e.target.closest('[data-prof]'); if (!b) return;
  try { await api.call('rgb_load_profile', { name: b.dataset.prof }); S.effect = 'hardware'; fill(); toast('Profil betöltve: ' + b.dataset.prof, 'ok'); } catch (er) { toast(errText(er), 'bad'); }
};

/* ---------- telepítés, indítás ---------- */
$('#installBtn').onclick = e => busy(e.currentTarget, async () => {
  $('#orgbProg').classList.remove('hidden');
  try { await load(await api.call('rgb_install')); toast('Az RGB motor telepítve', 'ok'); } catch (er) { toast('Letöltési hiba: ' + errText(er), 'bad'); }
  $('#orgbProg').classList.add('hidden');
});
api.on('rgb-dl', p => { const b = $('#orgbProg > i'); if (b) b.style.width = (p.total ? (p.got / p.total) * 100 : 50) + '%'; });
async function start(admin, btn) {
  await busy(btn, async () => {
    try {
      await load(await api.call('rgb_start', { admin })); loadProfiles(); toast('Az RGB motor fut', 'ok');
      await diag();
      if (D && D.platform === 'windows' && !D.pawnio) toast('A memória és alaplap LED-ekhez telepítsd a PawnIO meghajtót (Eszközök lap)', 'bad');
      else if (D && D.outdated) toast('Elavult RGB motor – frissítsd az Eszközök lapon, több eszközt fog látni', 'bad');
    } catch (er) { toast(errText(er), 'bad'); }
  });
}
$('#startAdmin').onclick = e => start(true, e.currentTarget);
$('#startUser').onclick = e => start(false, e.currentTarget);
$('#rescan').onclick = e => busy(e.currentTarget, async () => { try { await load(await api.call('rgb_refresh')); } catch (er) { toast(errText(er), 'bad'); } });
$('#devSite').onclick = $('#devSite2').onclick = () => api.call('rgb_open_site').catch(() => {});

/* ---------- beállítások ---------- */
$('#autoApply').onchange = e => { S.auto_apply = e.target.checked; save(true); };
$('#autoTask').onchange = async e => {
  const on = e.target.checked;
  try { await load(await api.call('rgb_autostart', { on })); toast(on ? 'Bejelentkezéskor rendszergazdaként indul' : 'Automatikus indítás kikapcsolva', 'ok'); }
  catch (er) { e.target.checked = !on; toast(errText(er), 'bad'); }
};
$('#saveHost').onclick = e => busy(e.currentTarget, async () => {
  S.host = $('#host').value.trim() || '127.0.0.1'; S.port = +$('#port').value || 6742;
  await api.call('rgb_set', { settings: S }).catch(() => {});
  try { await load(await api.call('rgb_connect')); loadProfiles(); toast('Kapcsolódva', 'ok'); } catch (er) { toast('Nem sikerült kapcsolódni: ' + errText(er), 'bad'); }
});
onView('devices', () => { load(); diag(); });
api.on('rgb-changed', () => { clearTimeout(chgT); chgT = setTimeout(() => load(), 300); });
let chgT = null;

/* ---------- hibakeresés: miért hiányzik egy eszköz ---------- */
let D = null;
const IC = {
  ok: '<path d="M5 12l5 5 9-10"/>',
  warn: '<path d="M12 3l10 18H2Z"/><path d="M12 10v5M12 18h.01"/>',
  info: '<circle cx="12" cy="12" r="9"/><path d="M12 11v6M12 7h.01"/>',
};
const drow = (st, title, text, btns = '') => `<div class="row diag-row"><div class="ico ${st}"><svg viewBox="0 0 24 24">${IC[st]}</svg></div><div class="main"><b>${title}</b><small>${text}</small></div><div class="side">${btns}</div></div>`;
const ver = t => (t || '').replace('release_candidate_', '').replace('release_', '');
async function diag() {
  try { D = await api.call('rgb_diag'); } catch (e) { $('#diagList').innerHTML = `<div class="empty-state">${esc(errText(e))}</div>`; return; }
  const win = D.platform === 'windows', r = [];
  // 1) motor verzió
  if (!ST || !ST.installed) r.push(drow('warn', 'Az RGB motor nincs telepítve', 'Az OpenRGB nélkül csak a Windows Dynamic Lighting, Razer és SteelSeries eszközök látszanak.', '<button class="mini-btn on" data-d="install">Letöltés</button>'));
  else if (D.outdated) r.push(drow('warn', `Elavult RGB motor${D.installed ? ' (' + esc(ver(D.installed)) + ')' : ' (0.9)'}`, `Az OpenRGB ${esc(ver(D.latest) || 'új verziója')} sokkal több eszközt ismer (újabb alaplapok, memóriák, videokártyák, perifériák).`, '<button class="mini-btn on" data-d="install">Frissítés</button>'));
  else r.push(drow('ok', `RGB motor: OpenRGB ${esc(ver(D.installed) || '')}`, 'A legújabb verzió fut.'));
  // 2) rendszergazdai mód
  if (ST && ST.connected) {
    if (D.server_elevated === false) r.push(drow('warn', 'Az RGB motor nem rendszergazdaként fut', 'Így a memória (RAM), az alaplap és néhány videokártya világítása nem érhető el (SMBus).', '<button class="mini-btn on" data-d="admin">Újraindítás rendszergazdaként</button>'));
    else if (D.server_elevated) r.push(drow('ok', 'Rendszergazdaként fut', 'A memória és az alaplap világítása is elérhető.'));
  }
  // 3) PawnIO meghajtó
  if (win && !D.pawnio) r.push(drow('warn', 'Hiányzik a PawnIO meghajtó', 'Az OpenRGB 1.x ezen keresztül éri el a memória és az alaplap LED-jeit. Ingyenes, aláírt meghajtó, egyszer kell telepíteni.', '<button class="mini-btn on" data-d="pawnio">Telepítés</button>'));
  else if (win) r.push(drow('ok', 'PawnIO meghajtó telepítve', 'Memória és alaplap hozzáférés rendben.'));
  // 4) ütköző gyártói programok
  for (const c of D.conflicts || []) {
    if (c.sdk) r.push(drow('info', `${esc(c.label)} fut`, 'Ezeket az eszközöket a gyártó felületén át is vezérli a GlassLights. Ha mégis hiányoznak, zárd be, és az OpenRGB közvetlenül kezeli őket.', `<button class="mini-btn" data-d="close" data-p="${esc(c.pattern)}">Bezárás</button>`));
    else r.push(drow('warn', `${esc(c.label)} fut`, 'Lefoglalja az eszközeit, így az OpenRGB nem éri el őket. Zárd be (és kapcsold ki az automatikus indulását), majd keress újra.', `<button class="mini-btn on" data-d="close" data-p="${esc(c.pattern)}">Bezárás</button>`));
  }
  // 5) Windows Dynamic Lighting, Razer, SteelSeries
  const x = D.extra || {};
  if (win) r.push(drow(x.wdl_count ? 'ok' : 'info', `Windows Dynamic Lighting: ${x.wdl_count || 0} eszköz`, x.wdl_count ? 'A Windows a háttérben futó vezérlőt a Gépház → Személyre szabás → Dinamikus világítás alatt választja ki; ha villog vagy nem vált, ott kapcsold ki a Windows saját effektjét.' : 'Az újabb billentyűzetek, egerek és headsetek a Windows 11 szabványos világításán is látszanak.'));
  r.push(drow(x.razer ? 'ok' : 'info', `Razer Chroma: ${x.razer ? 'kapcsolódva' : 'nem fut'}`, x.razer ? 'A Synapse-ban lévő összes Razer eszköz együtt vezérelhető.' : 'Razer eszközökhöz: vagy az OpenRGB kezeli őket közvetlenül, vagy indítsd el a Razer Synapse-t.'));
  r.push(drow(x.steelseries ? 'ok' : 'info', `SteelSeries GG: ${x.steelseries ? 'kapcsolódva' : 'nem fut'}`, x.steelseries ? 'A GG-ben lévő SteelSeries eszközök a GlassLights effektjeit kapják.' : 'SteelSeries eszközökhöz: vagy az OpenRGB kezeli őket, vagy indítsd el a SteelSeries GG-t.'));
  // 6) hálózati fények
  r.push(drow('info', 'Philips Hue, Nanoleaf, WLED, LED vezérlők hálózaton', 'Ezeket egyszer az OpenRGB ablakában kell hozzáadni (Settings fül), utána itt is megjelennek.', ST && ST.installed ? '<button class="mini-btn" data-d="gui">OpenRGB ablak</button>' : ''));
  $('#diagList').innerHTML = r.join('');
}
const adminNow = () => !!(D && D.server_elevated) || !!(ST && ST.task);
$('#diagList').onclick = e => {
  const b = e.target.closest('[data-d]'); if (!b) return;
  busy(b, async () => {
    try {
      switch (b.dataset.d) {
        case 'install': await load(await api.call('rgb_install')); toast('Az RGB motor frissítve', 'ok'); break;
        case 'admin': await load(await api.call('rgb_restart', { admin: true })); toast('Az RGB motor rendszergazdaként fut', 'ok'); break;
        case 'pawnio': await api.call('rgb_pawnio'); toast('PawnIO telepítve – az RGB motor újraindul', 'ok'); await load(await api.call('rgb_restart', { admin: true })); break;
        case 'close': await api.call('rgb_close_app', { pattern: b.dataset.p }); toast('Bezárva – újrakeresés…', 'ok'); await load(await api.call('rgb_restart', { admin: adminNow() })); break;
        case 'gui': await load(await api.call('rgb_restart', { admin: adminNow(), gui: true })); toast('Az OpenRGB ablaka a tálca ikonjáról nyitható', 'ok'); break;
      }
    } catch (er) { toast(errText(er), 'bad'); }
    diag();
  });
};
$('#fullRescan').onclick = e => busy(e.currentTarget, async () => {
  try {
    if (ST && ST.installed) await load(await api.call('rgb_restart', { admin: adminNow() }));
    else await load(await api.call('rgb_refresh'));
    toast('Újrakeresés elindítva – az eszközök menet közben jelennek meg', 'ok');
  } catch (er) { toast(errText(er), 'bad'); }
  diag();
});
$('#orgbGui').onchange = async e => {
  const on = e.target.checked;
  try { await load(await api.call('rgb_restart', { admin: adminNow(), gui: on })); } catch (er) { e.target.checked = !on; toast(errText(er), 'bad'); }
};
onActive(on => { if (on) load(); });

/* indulás: ha már fut egy OpenRGB szerver, csendben rákapcsolódunk */
(async () => {
  await load();
  if (ST && ST.installed !== undefined && !ST.connected) { try { await load(await api.call('rgb_refresh')); loadProfiles(); } catch {} }
  else loadProfiles();
})();
