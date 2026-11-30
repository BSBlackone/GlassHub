// GlassCleaner – takarítás, indítópult, nagy fájlok
'use strict';
const GROUPS = { system: 'Rendszer', browser: 'Böngészők', apps: 'Programok', games: 'Játékok', admin: 'Rendszerfájlok (rendszergazdai jóváhagyással)' };
const ICONS = {
  system: '<rect x="3" y="4" width="18" height="13" rx="2"/><path d="M8 21h8M12 17v4"/>',
  browser: '<circle cx="12" cy="12" r="9"/><path d="M3 12h18M12 3a14 14 0 0 1 0 18M12 3a14 14 0 0 0 0 18"/>',
  apps: '<rect x="4" y="4" width="7" height="7" rx="2"/><rect x="13" y="4" width="7" height="7" rx="2"/><rect x="4" y="13" width="7" height="7" rx="2"/><rect x="13" y="13" width="7" height="7" rx="2"/>',
  games: '<rect x="2" y="6" width="20" height="12" rx="4"/><path d="M6 12h4M8 10v4M15 11h.01M18 13h.01"/>',
  admin: '<path d="M12 3l8 3v6c0 5-3.5 8-8 9-4.5-1-8-4-8-9V6Z"/>',
};
let cats = [], sel = null, scanning = false;
const UI = (() => { try { return JSON.parse(localStorage.getItem('gc.sel')) || null; } catch { return null; } })();

function total() { return cats.filter(c => sel.has(c.id)).reduce((a, c) => a + (c.size || 0), 0); }
function renderSum() {
  const t = total();
  const adminSel = cats.some(c => sel.has(c.id) && c.admin);
  $('#sumNum').innerHTML = fmtBytes(t, 1).replace(' ', '<small>') + '</small>';
  $('#sumSub').textContent = `${sel.size} kategória kiválasztva${adminSel ? ' · a rendszerfájlokhoz jóváhagyást kér a Windows' : ''}`;
  $('#cleanBtn').disabled = !sel.size || scanning;
}
function render() {
  let html = '';
  for (const g of Object.keys(GROUPS)) {
    const list = cats.filter(c => c.group === g);
    if (!list.length) continue;
    html += `<div class="group-title"><span>${GROUPS[g]}</span><span class="num">${fmtBytes(list.reduce((a, c) => a + c.size, 0), 1)}</span></div><div class="rows" style="margin-bottom:6px">`;
    html += list.map(c => `<label class="row cat-row ${sel.has(c.id) ? '' : 'off'}" data-id="${c.id}">
      <div class="ico"><svg viewBox="0 0 24 24">${ICONS[c.group] || ICONS.system}</svg></div>
      <div class="main"><b>${esc(c.name)}${c.admin ? ' <span class="tag warn">rendszergazda</span>' : ''}</b><small>${esc(c.desc)}${c.count ? ` · ${c.count.toLocaleString('hu-HU')} fájl` : ''}</small></div>
      <div class="side"><span class="size ${c.size ? '' : 'zero'}">${c.admin && !c.size ? '?' : fmtBytes(c.size, 1)}</span>
      <span class="switch"><input type="checkbox" ${sel.has(c.id) ? 'checked' : ''}><span class="track"><span class="knob"></span></span></span></div></label>`).join('');
    html += '</div>';
  }
  $('#cats').innerHTML = html;
  renderSum();
}
$('#cats').addEventListener('change', e => {
  const r = e.target.closest('[data-id]'); if (!r) return;
  const id = r.dataset.id;
  if (e.target.checked) sel.add(id); else sel.delete(id);
  r.classList.toggle('off', !e.target.checked);
  try { localStorage.setItem('gc.sel', JSON.stringify([...sel])); } catch {}
  renderSum();
});

async function scan() {
  if (scanning) return;
  scanning = true;
  $('#cleanProg').classList.remove('hidden');
  $('#sumLabel').textContent = 'Felmérés…';
  await busy($('#scanBtn'), async () => {
    try { cats = await api.call('cl_scan'); } catch (e) { toast(errText(e), 'bad'); }
  });
  if (!sel) sel = new Set(UI ? UI.filter(id => cats.some(c => c.id === id)) : cats.filter(c => c.default).map(c => c.id));
  scanning = false;
  $('#cleanProg').classList.add('hidden');
  $('#sumLabel').textContent = 'Felszabadítható';
  render();
  const t = total();
  setPill(t > 0 ? fmtBytes(t, 1) + ' szemét' : 'Tiszta', '', 'GlassCleaner');
}
$('#scanBtn').onclick = scan;
$('#cleanBtn').onclick = e => busy(e.currentTarget, async () => {
  const ids = [...sel];
  scanning = true; renderSum();
  $('#cleanProg').classList.remove('hidden');
  $('#sumLabel').textContent = 'Takarítás…';
  try {
    const r = await api.call('cl_clean', { ids });
    $$('.cat-row').forEach(row => { if (r.per && r.per[row.dataset.id] != null) { row.classList.add('done'); row.querySelector('.size').textContent = '−' + fmtBytes(r.per[row.dataset.id], 1); } });
    toast(`Kész! ${fmtBytes(r.freed, 1)} felszabadítva (${r.files.toLocaleString('hu-HU')} fájl)${r.failed ? ` · ${r.failed} használatban lévő fájl maradt` : ''}`, 'ok');
    if (r.admin_error) toast('Rendszerfájlok: ' + r.admin_error, 'bad');
    showStats(r.stats);
  } catch (er) { toast(errText(er), 'bad'); }
  scanning = false;
  $('#cleanProg').classList.add('hidden');
  setTimeout(scan, 1600);
});
api.on('cl-progress', p => { $('#sumLabel').textContent = 'Takarítás: ' + p.name; $$('.cat-row').forEach(r => r.classList.toggle('cleaning', r.dataset.id === p.id)); });
function showStats(s) {
  if (!s || !s.total) return;
  $('#totalStat').textContent = `Eddig összesen ${fmtBytes(s.total, 1)} felszabadítva · utoljára ${fmtAgo(s.last)}`;
}
api.call('cl_stats').then(showStats).catch(() => {});

/* ---------- indítópult ---------- */
const SRC = { hkcu: 'Felhasználó', hklm: 'Minden felhasználó', hklm32: 'Minden felhasználó (32 bit)', folder: 'Indítópult mappa', folder_all: 'Közös indítópult mappa' };
async function loadStartup() {
  let l = [];
  try { l = await api.call('cl_startup_list'); } catch (e) { toast(errText(e), 'bad'); }
  $('#startup').innerHTML = l.map((s, i) => `<label class="row ${s.on ? '' : 'off'}" data-i="${i}">
    <div class="ico"><svg viewBox="0 0 24 24"><path d="M12 2v10"/><path d="M18.4 6.6a9 9 0 1 1-12.8 0"/></svg></div>
    <div class="main"><b>${esc(s.name)}${s.admin ? ' <span class="tag warn">rendszergazda</span>' : ''}</b><small class="cmd">${esc(s.cmd)}</small></div>
    <div class="side"><span class="tag">${SRC[s.src] || s.src}</span><span class="switch"><input type="checkbox" ${s.on ? 'checked' : ''}><span class="track"><span class="knob"></span></span></span></div></label>`).join('')
    || `<div class="empty-state"><b>${PLATFORM === 'win' ? 'Nincs automatikusan induló program' : 'Ez a lap Windowsra készült'}</b>${PLATFORM === 'mac' ? 'macOS-en: Rendszerbeállítások → Általános → Bejelentkezési elemek.' : ''}</div>`;
  $('#startup').onchange = async e => {
    const row = e.target.closest('[data-i]'); if (!row) return;
    const s = l[+row.dataset.i], on = e.target.checked;
    try { await api.call('cl_startup_set', { src: s.src, name: s.name, on }); s.on = on; row.classList.toggle('off', !on); toast(`${s.name}: ${on ? 'bekapcsolva' : 'kikapcsolva'}`, 'ok'); }
    catch (er) { e.target.checked = !on; toast(errText(er), 'bad'); }
  };
}
onView('startup', loadStartup);

/* ---------- nagy fájlok ---------- */
$('#bigScan').onclick = e => busy(e.currentTarget, async () => {
  $('#bigList').innerHTML = '<div class="empty-state"><div class="progress indet" style="max-width:260px;margin:0 auto 12px"><i></i></div>Keresés…</div>';
  let l = [];
  try { l = await api.call('cl_big_files'); } catch (er) { toast(errText(er), 'bad'); }
  $('#bigList').innerHTML = l.map((f, i) => `<div class="row big-row" data-i="${i}"><div class="ico"><svg viewBox="0 0 24 24"><path d="M6 3h9l4 4v14H6Z"/><path d="M14 3v5h5"/></svg></div>
    <div class="main"><b>${esc(f.name)}</b><small>${esc(f.path)}</small></div>
    <div class="side"><span class="size">${fmtBytes(f.size, 1)}</span><button class="mini-btn" data-act="show">Megnyitás</button><button class="mini-btn bad" data-act="trash">Lomtárba</button></div></div>`).join('')
    || '<div class="empty-state"><b>Nincs 200 MB-nál nagyobb fájl</b>Szép rend van!</div>';
  $('#bigList').onclick = async ev => {
    const b = ev.target.closest('[data-act]'); if (!b) return;
    const row = b.closest('[data-i]'), f = l[+row.dataset.i];
    if (b.dataset.act === 'show') return api.call('cl_reveal', { path: f.path }).catch(er => toast(errText(er), 'bad'));
    if (b.dataset.armed !== '1') { b.dataset.armed = '1'; b.textContent = 'Biztos?'; setTimeout(() => { b.dataset.armed = ''; b.textContent = 'Lomtárba'; }, 2500); return; }
    try { await api.call('cl_trash', { path: f.path }); row.remove(); toast(f.name + ' a Lomtárba került', 'ok'); } catch (er) { toast(errText(er), 'bad'); }
  };
});

scan();
