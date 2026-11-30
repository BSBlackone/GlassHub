// GlassLibrary – játékkönyvtár
'use strict';
const PLAT = { steam: 'Steam', epic: 'Epic', gog: 'GOG', ubisoft: 'Ubisoft', ea: 'EA', battlenet: 'Battle.net', riot: 'Riot', rockstar: 'Rockstar', xbox: 'Xbox', other: 'Egyéb', custom: 'Saját' };
let games = [], plat = 'all', favOnly = false, cur = null;
const UI = (() => { try { return JSON.parse(localStorage.getItem('gl.ui')) || {}; } catch { return {}; } })();
const saveUi = () => { try { localStorage.setItem('gl.ui', JSON.stringify(UI)); } catch {} };
if (UI.sort) $('#sort').value = UI.sort;

const coverUrl = g => g.cover_local && TAURI ? TAURI.core.convertFileSrc(g.cover_local, 'glib') : '';
const initials = n => n.replace(/[^\p{L}\p{N} ]/gu, '').split(/\s+/).filter(Boolean).slice(0, 2).map(w => w[0]).join('').toUpperCase() || '?';

function imgHtml(g) {
  const urls = [coverUrl(g), g.cover].filter(Boolean);
  if (!urls.length) return '';
  return `<img loading="lazy" decoding="async" alt="" data-urls="${esc(urls.join('|'))}" src="${esc(urls[0])}">`;
}
// képbetöltés: ha az első forrás hibás, a következő; ha egyik sem, marad a névkártya
document.addEventListener('load', e => { if (e.target.tagName === 'IMG' && e.target.dataset.urls != null) { e.target.classList.add('ok'); e.target.closest('.game')?.classList.remove('noimg'); } }, true);
document.addEventListener('error', e => {
  const im = e.target; if (im.tagName !== 'IMG' || im.dataset.urls == null) return;
  const list = im.dataset.urls.split('|'); list.shift();
  if (list.length) { im.dataset.urls = list.join('|'); im.src = list[0]; } else im.remove();
}, true);

function visible() {
  const q = $('#q').value.trim().toLowerCase();
  let v = plat === 'hidden' ? games.filter(g => g.hidden) : games.filter(g => !g.hidden && (plat === 'all' || g.platform === plat) && (!favOnly || g.fav));
  if (q) v = v.filter(g => g.name.toLowerCase().includes(q));
  const s = $('#sort').value;
  const by = { name: (a, b) => a.name.localeCompare(b.name, 'hu'), last: (a, b) => (b.last || 0) - (a.last || 0) || a.name.localeCompare(b.name, 'hu'), play: (a, b) => (b.playtime || 0) - (a.playtime || 0), size: (a, b) => (b.size || 0) - (a.size || 0) };
  return v.sort((a, b) => (b.fav - a.fav) || by[s](a, b));
}

function render() {
  const counts = {};
  games.forEach(g => { if (!g.hidden) counts[g.platform] = (counts[g.platform] || 0) + 1; });
  const hiddenN = games.filter(g => g.hidden).length;
  $('#plats').innerHTML = `<button class="chip-btn ${plat === 'all' ? 'on' : ''}" data-p="all">Mind<em>${games.length - hiddenN}</em></button>`
    + Object.keys(PLAT).filter(p => counts[p]).map(p => `<button class="chip-btn ${plat === p ? 'on' : ''}" data-p="${p}">${PLAT[p]}<em>${counts[p]}</em></button>`).join('')
    + (hiddenN ? `<button class="chip-btn ${plat === 'hidden' ? 'on' : ''}" data-p="hidden">Rejtett<em>${hiddenN}</em></button>` : '');
  const v = visible();
  $('#games').innerHTML = v.map((g, i) => `<div class="game noimg ${g.hidden ? 'hid' : ''}" data-id="${esc(g.id)}" style="--d:${Math.min(i, 30) * 0.02}s" title="${esc(g.name)}">
      <div class="ph"><div><span>${esc(initials(g.name))}</span>${esc(g.name)}</div></div>${imgHtml(g)}
      <div class="shade"></div><span class="plat">${PLAT[g.platform] || g.platform}</span>
      ${g.running ? '<span class="live"><i></i>Fut</span>' : g.fav ? '<span class="fav">★</span>' : ''}
      <div class="play"><svg viewBox="0 0 24 24"><path d="M8 5v14l11-7z"/></svg></div>
      <div class="meta"><b>${esc(g.name)}</b><small>${g.playtime ? fmtDur(g.playtime) + ' · ' : ''}${g.last ? fmtAgo(g.last) : 'még nem játszott'}</small></div></div>`).join('');
  $('#noGames').classList.toggle('hidden', v.length > 0);
  $('#libSub').textContent = games.length ? `${games.length - hiddenN} játék · ${Object.keys(counts).map(p => PLAT[p] || p).join(', ')}` : 'Steam, Epic, GOG, Ubisoft, EA, Battle.net, Riot, Xbox és a saját programjaid.';
  // folytatás: a legutóbb játszott 4
  const rec = games.filter(g => g.last && !g.hidden).sort((a, b) => b.last - a.last).slice(0, 4);
  $('#continueWrap').classList.toggle('hidden', !rec.length || !!$('#q').value);
  $('#continueRow').innerHTML = rec.map(g => {
    const u = coverUrl(g) || g.cover;
    return `<div class="cont" data-id="${esc(g.id)}"><div class="th" style="${u ? `background-image:url('${esc(u)}'),linear-gradient(135deg,rgba(124,92,255,.4),rgba(34,211,238,.2))` : ''}"></div><div><b>${esc(g.name)}</b><small>${fmtAgo(g.last)}${g.playtime ? ' · ' + fmtDur(g.playtime) : ''}</small></div><button class="mini-play" data-play="${esc(g.id)}" title="Játék"><svg viewBox="0 0 24 24"><path d="M8 5v14l11-7z"/></svg></button></div>`;
  }).join('');
  renderStats();
  const running = games.filter(g => g.running);
  setPill(running.length ? 'Játékban: ' + running[0].name : games.length + ' játék', running.length ? 'ok' : '', 'GlassLibrary');
  lookupCovers();
}

/* borítók keresése a nem Steam játékokhoz (egyszer, sorban) */
let lookingUp = false;
async function lookupCovers() {
  if (lookingUp) return;
  lookingUp = true;
  const tried = UI.tried || (UI.tried = {});
  for (const g of games.filter(g => !g.cover && !g.cover_local && !tried[g.id])) {
    tried[g.id] = 1; saveUi();
    try { g.cover = await api.call('l_cover_lookup', { id: g.id, name: g.name }); render(); } catch {}
    await new Promise(r => setTimeout(r, 700));
  }
  lookingUp = false;
}

function renderStats() {
  $('#stCount').textContent = games.length;
  $('#stHours').textContent = Math.round(games.reduce((a, g) => a + (g.playtime || 0), 0) / 3600);
  $('#stSize').innerHTML = fmtBytes(games.reduce((a, g) => a + (g.size || 0), 0), 0).replace(' ', '<small>') + '</small>';
  const top = games.filter(g => g.playtime > 60).sort((a, b) => b.playtime - a.playtime).slice(0, 10);
  const max = top[0]?.playtime || 1;
  $('#topPlayed').innerHTML = top.map(g => `<div class="row" data-id="${esc(g.id)}"><div class="ico"><svg viewBox="0 0 24 24"><rect x="2" y="6" width="20" height="12" rx="4"/><path d="M6 12h4M8 10v4M15 11h.01M18 13h.01"/></svg></div><div class="main top-bar"><b>${esc(g.name)}</b><div class="bar"><i style="width:${(g.playtime / max) * 100}%"></i></div></div><div class="side"><span class="size">${fmtDur(g.playtime)}</span></div></div>`).join('')
    || '<div class="empty-state"><b>Még nincs mért játékidő</b>Játssz valamivel – a GlassHub a háttérben számolja.</div>';
}

async function scan(btn) {
  await busy(btn, async () => {
    try { games = await api.call('l_scan'); render(); if (btn) toast(`${games.length} játék található`, 'ok'); }
    catch (e) { toast(errText(e), 'bad'); }
  });
}

/* ---------- részletek ---------- */
function openGame(id) {
  cur = games.find(g => g.id === id); if (!cur) return;
  const u = coverUrl(cur) || cur.cover;
  $('#gmCover').style.backgroundImage = u ? `url('${u}'), url('${cur.cover || ''}')` : '';
  $('#gmName').textContent = cur.name;
  $('#gmTags').innerHTML = `<span class="tag acc">${PLAT[cur.platform] || cur.platform}</span>${cur.running ? '<span class="tag ok">Fut</span>' : ''}${cur.fav ? '<span class="tag warn">★ Kedvenc</span>' : ''}`;
  $('#gmKv').innerHTML = [['Játékidő', cur.playtime ? fmtDur(cur.playtime) : '—'], ['Utoljára', fmtAgo(cur.last)], ['Méret', cur.size ? fmtBytes(cur.size, 1) : '—']].map(([k, v]) => `<div class="stat"><small>${k}</small><b>${v}</b></div>`).join('')
    + (cur.dir ? `<div class="gm-path" style="grid-column:1/-1">${esc(cur.dir)}</div>` : '');
  $('#gmFav').textContent = cur.fav ? '★ Kedvenc (levétel)' : '☆ Kedvenc';
  $('#gmHide').textContent = cur.hidden ? 'Megjelenítés' : 'Elrejtés';
  $('#gmStore').classList.toggle('hidden', cur.platform !== 'steam');
  $('#gmRemove').classList.toggle('hidden', cur.platform !== 'custom');
  $('#gmDir').classList.toggle('hidden', !cur.dir);
  openModal($('#gameModal'));
}
async function play(id, fps) {
  const g = games.find(x => x.id === id);
  try { await api.call('l_launch', { id, fps: !!fps }); toast(`${g ? g.name : 'A játék'} indul…`, 'ok'); closeModal($('#gameModal')); }
  catch (e) { toast(errText(e), 'bad'); }
}
async function meta(patch) {
  try { await api.call('l_set_meta', Object.assign({ id: cur.id }, patch)); Object.assign(cur, patch); render(); openGame(cur.id); }
  catch (e) { toast(errText(e), 'bad'); }
}
$('#games').onclick = e => {
  const g = e.target.closest('.game'); if (!g) return;
  if (e.target.closest('.play')) play(g.dataset.id); else openGame(g.dataset.id);
};
$('#continueRow').onclick = e => {
  const p = e.target.closest('[data-play]'); if (p) return play(p.dataset.play);
  const c = e.target.closest('.cont'); if (c) openGame(c.dataset.id);
};
$('#topPlayed').onclick = e => { const r = e.target.closest('[data-id]'); if (r) openGame(r.dataset.id); };
$('#gmPlay').onclick = () => play(cur.id);
$('#gmPlayFps').onclick = () => play(cur.id, true);
$('#gmFav').onclick = () => meta({ fav: !cur.fav });
$('#gmHide').onclick = () => meta({ hidden: !cur.hidden });
$('#gmDir').onclick = () => api.call('l_open_dir', { id: cur.id }).catch(e => toast(errText(e), 'bad'));
$('#gmStore').onclick = () => api.call('l_open_store', { id: cur.id }).catch(e => toast(errText(e), 'bad'));
$('#gmCoverFind').onclick = async () => {
  try { cur.cover = await api.call('l_cover_lookup', { id: cur.id, name: cur.name }); render(); openGame(cur.id); toast('Borító frissítve', 'ok'); }
  catch (e) { toast('Nem találtam borítót: ' + errText(e), 'bad'); }
};
$('#gmRemove').onclick = async () => {
  try { await api.call('l_remove_custom', { id: cur.id }); games = games.filter(g => g.id !== cur.id); closeModal($('#gameModal')); render(); }
  catch (e) { toast(errText(e), 'bad'); }
};

/* ---------- szűrők ---------- */
$('#plats').onclick = e => { const b = e.target.closest('[data-p]'); if (b) { plat = b.dataset.p; render(); } };
$('#q').oninput = () => render();
$('#sort').onchange = e => { UI.sort = e.target.value; saveUi(); render(); };
$('#favOnly').onclick = e => { favOnly = !favOnly; e.currentTarget.classList.toggle('on', favOnly); render(); };
$('#rescan').onclick = e => scan(e.currentTarget);

/* ---------- hozzáadás ---------- */
$('#addBtn').onclick = () => { $('#addExe').value = ''; $('#addName').value = ''; openModal($('#addModal')); };
$('#addPick').onclick = async () => {
  const p = await api.call('l_pick_exe').catch(() => null);
  if (!p) return;
  $('#addExe').value = p;
  if (!$('#addName').value) $('#addName').value = p.split(/[\\/]/).pop().replace(/\.(exe|lnk|bat|url)$/i, '');
};
$('#addOk').onclick = e => busy(e.currentTarget, async () => {
  const exe = $('#addExe').value.trim(), name = $('#addName').value.trim();
  if (!exe || !name) return toast('Add meg a programot és a nevét', 'bad');
  try { games = await api.call('l_add_custom', { name, exe }); closeModal($('#addModal')); render(); toast(name + ' hozzáadva', 'ok'); }
  catch (er) { toast(errText(er), 'bad'); }
});

api.on('lib-running', ids => { games.forEach(g => g.running = ids.includes(g.id)); render(); });
onActive(on => { if (on && games.length) api.call('l_list').then(l => { if (l.length) { games = l; render(); } }).catch(() => {}); });
scan();
