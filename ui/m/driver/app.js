// GlassDriver – driver frissítések, eszközök, mentés
'use strict';
let updates = [], sel = new Set(), devData = null, oldOnly = false, installing = false;
const CLASS = { DISPLAY: 'Videokártyák', NET: 'Hálózat', MEDIA: 'Hang és videó', AUDIOENDPOINT: 'Hangeszközök', USB: 'USB', HIDCLASS: 'Beviteli eszközök', KEYBOARD: 'Billentyűzetek', MOUSE: 'Egerek', BLUETOOTH: 'Bluetooth', SYSTEM: 'Rendszereszközök', DISKDRIVE: 'Lemezek', SCSIADAPTER: 'Tárolóvezérlők', HDC: 'Tárolóvezérlők', MONITOR: 'Monitorok', PRINTER: 'Nyomtatók', CAMERA: 'Kamerák', IMAGE: 'Kamerák', PROCESSOR: 'Processzorok', BATTERY: 'Akkumulátor', SOFTWAREDEVICE: 'Szoftveres eszközök', VOLUME: 'Kötetek', COMPUTER: 'Számítógép', FIRMWARE: 'Firmware', BIOMETRIC: 'Biometrikus', SECURITYDEVICES: 'Biztonsági eszközök', SENSOR: 'Érzékelők' };
const ERR = { 1: 'nincs megfelelően beállítva', 3: 'a driver sérült', 10: 'nem indítható', 18: 'újratelepítés kell', 19: 'hibás beállítás a registryben', 21: 'eltávolítás alatt', 24: 'nincs jelen vagy nem működik', 28: 'nincs telepítve driver', 31: 'nem működik megfelelően', 37: 'a driver nem indult el', 39: 'a driver sérült vagy hiányzik', 43: 'a Windows leállította (hibát jelzett)', 45: 'nincs csatlakoztatva', 52: 'aláíratlan driver' };

/* NVIDIA: a Windows driver verzióból a megszokott (pl. 32.0.15.6094 → 560.94) */
function nvVer(v) {
  const p = (v || '').split('.'); if (p.length < 4) return v;
  const s = (p[2].slice(-1) + p[3].padStart(4, '0'));
  return s.slice(0, 3) + '.' + s.slice(3);
}
function vendorOf(g) {
  const n = ((g.vendor || '') + ' ' + g.n).toLowerCase();
  return n.includes('nvidia') ? 'nvidia' : n.includes('amd') || n.includes('advanced micro') || n.includes('radeon') ? 'amd' : n.includes('intel') ? 'intel' : 'other';
}
const VLINK = { nvidia: ['NVIDIA App', 'https://www.nvidia.com/hu-hu/software/nvidia-app/'], amd: ['AMD Adrenalin', 'https://www.amd.com/en/support/download/drivers.html'], intel: ['Intel Driver Assistant', 'https://www.intel.com/content/www/us/en/support/detect.html'] };
const yearsOld = d => (d ? (Date.now() - new Date(d).getTime()) / (365.25 * 86400000) : 0);

function renderGpus() {
  const gpus = (devData && devData.gpus) || [];
  $('#gpuRow').innerHTML = gpus.filter(g => !/basic|remote|virtual|parsec|meta/i.test(g.n)).map(g => {
    const v = vendorOf(g), ver = v === 'nvidia' ? nvVer(g.v) : g.v, old = yearsOld(g.d);
    const link = VLINK[v];
    return `<article class="card glass gpu-card reveal" style="--d:.12s"><div class="g-logo ${v}">${v === 'other' ? 'GPU' : v.toUpperCase()}</div>
      <div class="g-main"><b>${esc(g.n)}</b><small>Driver: <b style="display:inline">${esc(ver || '—')}</b>${g.d ? ' · ' + g.d : ''} ${old > 1 ? '<span class="tag warn">' + Math.floor(old * 12) + ' hónapos</span>' : '<span class="tag ok">friss</span>'}</small></div>
      ${link ? `<button class="btn ghost small" data-url="${link[1]}" title="A legújabb játékos driverek a gyártótól">${link[0]}</button>` : ''}</article>`;
  }).join('');
}
$('#gpuRow').onclick = e => { const b = e.target.closest('[data-url]'); if (b) api.call('h_open_url', { url: b.dataset.url }).catch(() => window.open(b.dataset.url)); };

/* ---------- frissítések ---------- */
function renderUpdates() {
  $('#updSub').textContent = updates.length ? `${updates.length} frissítés érhető el` : 'Minden driver naprakész';
  $('#updList').innerHTML = updates.map(u => `<label class="row upd-row ${sel.has(u.id) ? '' : 'off'}" data-id="${esc(u.id)}">
      <div class="ico"><svg viewBox="0 0 24 24"><rect x="5" y="5" width="14" height="14" rx="2"/><path d="M9 12l2 2 4-4"/></svg></div>
      <div class="main"><b>${esc(u.model || u.title)}</b><small>${esc(u.maker || '')}${u.cls ? ' · ' + esc(u.cls) : ''}${u.date ? ' · ' + u.date : ''}${u.size ? ' · ' + fmtBytes(u.size, 1) : ''}</small></div>
      <div class="side"><span class="switch"><input type="checkbox" ${sel.has(u.id) ? 'checked' : ''}><span class="track"><span class="knob"></span></span></span></div></label>`).join('')
    || '<div class="empty-state"><svg viewBox="0 0 24 24"><path d="M5 12l4 4 10-10"/></svg><b>Minden driver naprakész</b>A Windows Update nem kínál újabb drivert ehhez a géphez.</div>';
  $('#updFoot').classList.toggle('hidden', !updates.length || PLATFORM === 'mac');
  $('#installBtn').disabled = !sel.size || installing;
  setPill(updates.length ? updates.length + ' frissítés' : 'Naprakész', updates.length ? 'bad' : 'ok', 'GlassDriver');
}
$('#updList').addEventListener('change', e => {
  const r = e.target.closest('[data-id]'); if (!r) return;
  if (e.target.checked) sel.add(r.dataset.id); else sel.delete(r.dataset.id);
  r.classList.toggle('off', !e.target.checked);
  $('#installBtn').disabled = !sel.size || installing;
});
$('#checkBtn').onclick = e => busy(e.currentTarget, async () => {
  $('#updSub').textContent = 'Keresés a Windows Update-ben…';
  $('#updList').innerHTML = '<div class="empty-state"><div class="progress indet" style="max-width:260px;margin:0 auto 12px"><i></i></div>Keresés… (fél–két perc)</div>';
  try { const r = await api.call('dr_check'); updates = r.updates || []; sel = new Set(updates.map(u => u.id)); renderUpdates(); }
  catch (er) { $('#updList').innerHTML = `<div class="empty-state"><b>Nem sikerült a keresés</b>${esc(errText(er))}</div>`; $('#updSub').textContent = 'Hiba'; }
});
$('#installBtn').onclick = async () => {
  if (PLATFORM === 'mac') return api.call('dr_install', { ids: [], restorePoint: false });
  installing = true; $('#installBtn').disabled = true;
  $('#progCard').classList.remove('hidden');
  $('#progTitle').textContent = 'Telepítés előkészítése…';
  $('#progText').textContent = 'Fogadd el a Windows rendszergazdai kérdését.';
  $('#progBar').classList.add('indet');
  try { await api.call('dr_install', { ids: [...sel], restorePoint: $('#restorePt').checked }); }
  catch (er) { installing = false; $('#progCard').classList.add('hidden'); toast(errText(er), 'bad'); renderUpdates(); }
};
const STEP = { prepare: 'Előkészítés…', restore: 'Visszaállítási pont készítése…', search: 'Frissítések ellenőrzése…', download: 'Letöltés', install: 'Telepítés' };
api.on('dr-progress', p => {
  $('#progCard').classList.remove('hidden');
  if (p.done) {
    installing = false;
    $('#progBar').classList.remove('indet'); $('#progBar > i').style.width = '100%';
    if (p.error) { $('#progTitle').textContent = 'Nem sikerült'; $('#progText').textContent = p.error; toast(p.error, 'bad'); }
    else {
      const res = p.results || [], ok = res.filter(r => r.code === 2 || r.code === 3).length, reboot = res.some(r => r.reboot);
      $('#progTitle').textContent = `Kész: ${ok} / ${res.length} driver telepítve`;
      $('#progText').textContent = reboot ? 'A befejezéshez indítsd újra a gépet.' : 'Nem kell újraindítani.';
      toast(`${ok} driver frissítve${reboot ? ' – indítsd újra a gépet' : ''}`, ok === res.length ? 'ok' : 'bad');
      updates = updates.filter(u => !res.some(r => r.id === u.id && (r.code === 2 || r.code === 3)));
      sel = new Set([...sel].filter(id => updates.some(u => u.id === id)));
    }
    renderUpdates();
    loadDevices();
    return;
  }
  $('#progTitle').textContent = (STEP[p.step] || 'Dolgozom…') + (p.n ? ` (${p.i}/${p.n})` : '');
  $('#progText').textContent = p.title || '';
  if (p.n) { $('#progBar').classList.remove('indet'); $('#progBar > i').style.width = (((p.i - 1) + (p.step === 'install' ? .5 : 0)) / p.n) * 100 + '%'; }
  else $('#progBar').classList.add('indet');
});

/* ---------- eszközök ---------- */
async function loadDevices() {
  try { devData = await api.call('dr_list'); } catch (e) { $('#devList').innerHTML = `<div class="empty-state"><b>Nem sikerült beolvasni</b>${esc(errText(e))}</div>`; return; }
  renderGpus(); renderDevices();
}
function renderDevices() {
  const probs = (devData.problems || []);
  $('#problems').innerHTML = probs.length ? `<div class="group-title"><span>Figyelmet igényel</span><span>${probs.length}</span></div><div class="rows" style="margin-bottom:18px">` + probs.map(p => `<div class="row problem-row"><div class="ico"><svg viewBox="0 0 24 24"><path d="M12 9v4M12 17h.01"/><path d="M10.3 3.9 1.8 18a2 2 0 0 0 1.7 3h17a2 2 0 0 0 1.7-3L13.7 3.9a2 2 0 0 0-3.4 0Z"/></svg></div><div class="main"><b>${esc(p.n)}</b><small>${esc(ERR[p.e] || 'hibakód ' + p.e)}${p.c ? ' · ' + esc(p.c) : ''}</small></div><div class="side"><span class="tag bad">${p.e === 28 ? 'Nincs driver' : 'Hiba'}</span></div></div>`).join('') + '</div>' : '';
  const q = $('#devQ').value.trim().toLowerCase();
  let list = (devData.drivers || []).filter(d => !q || [d.n, d.m, d.p, d.v].join(' ').toLowerCase().includes(q));
  if (oldOnly) list = list.filter(d => yearsOld(d.d) >= 3 && d.p && !/microsoft/i.test(d.p));
  const groups = {};
  list.forEach(d => { const g = CLASS[(d.c || '').toUpperCase()] || d.c || 'Egyéb'; (groups[g] = groups[g] || []).push(d); });
  const names = Object.keys(groups).sort((a, b) => (a === 'Videokártyák' ? -1 : b === 'Videokártyák' ? 1 : a.localeCompare(b, 'hu')));
  $('#devList').innerHTML = names.map(g => `<details class="dev-group" ${q || oldOnly || names.length < 4 ? 'open' : ''}><summary><span>${esc(g)} <span class="faint">(${groups[g].length})</span></span><svg class="chev2" viewBox="0 0 24 24"><path d="m9 6 6 6-6 6"/></svg></summary><div class="rows">`
    + groups[g].sort((a, b) => a.n.localeCompare(b.n, 'hu')).map(d => { const o = yearsOld(d.d); return `<div class="row"><div class="main"><b>${esc(d.n)}</b><small>${esc(d.p || d.m || '')} · ${esc(d.v || '')}${d.d ? ' · ' + d.d : ''}</small></div><div class="side">${o >= 3 && !/microsoft/i.test(d.p || '') ? `<span class="tag warn">${Math.floor(o)} éves</span>` : ''}${d.s === false ? '<span class="tag bad">aláíratlan</span>' : ''}</div></div>`; }).join('') + '</div></details>').join('')
    || '<div class="empty-state"><b>Nincs találat</b></div>';
}
$('#devQ').oninput = () => devData && renderDevices();
$('#oldOnly').onclick = e => { oldOnly = !oldOnly; e.currentTarget.classList.toggle('on', oldOnly); devData && renderDevices(); };
$('#reloadDev').onclick = e => busy(e.currentTarget, loadDevices);
$('#devmgmt').onclick = () => api.call('dr_open', { what: 'devmgmt' }).catch(er => toast(errText(er), 'bad'));
$('#rstrui').onclick = () => api.call('dr_open', { what: 'restore' }).catch(er => toast(errText(er), 'bad'));

/* ---------- mentés ---------- */
api.call('dr_default_backup_dir').then(d => { if (!$('#bkDir').value) $('#bkDir').value = d; }).catch(() => {});
$('#bkPick').onclick = async () => { const d = await api.call('dr_pick_dir').catch(() => null); if (d) $('#bkDir').value = d; };
$('#bkBtn').onclick = e => busy(e.currentTarget, async () => {
  const base = $('#bkDir').value.trim();
  const stamp = new Date().toISOString().slice(0, 16).replace('T', '_').replace(':', '');
  try { const dir = await api.call('dr_backup', { dir: base ? base.replace(/[\\/]+$/, '') + (PLATFORM === 'win' ? '\\' : '/') + stamp : null }); toast('Driverek elmentve: ' + dir, 'ok'); api.call('h_open_folder', { path: dir }).catch(() => {}); }
  catch (er) { toast(errText(er), 'bad'); }
});
$('#rsBtn').onclick = e => busy(e.currentTarget, async () => {
  const d = await api.call('dr_pick_dir').catch(() => null); if (!d) return;
  try { await api.call('dr_restore', { dir: d }); toast('Driverek visszaállítva', 'ok'); loadDevices(); } catch (er) { toast(errText(er), 'bad'); }
});

if (PLATFORM === 'mac') {
  $('#checkBtn .btn-label').textContent = 'macOS frissítések';
  $('#devList').innerHTML = '<div class="empty-state"><b>macOS-en a drivereket a rendszer kezeli</b>A Frissítések lapon a macOS rendszerfrissítéseit látod.</div>';
} else loadDevices();
