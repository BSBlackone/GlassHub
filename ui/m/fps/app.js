// GlassFPS – FPS mérés és overlay
'use strict';
let ST = null, S = null, timer = null, ftHist = [];

async function refresh() {
  try { ST = await api.call('f_state'); } catch (e) { return; }
  S = ST.settings;
  $('#macCard').classList.toggle('hidden', ST.supported);
  $('#installCard').classList.toggle('hidden', !ST.supported || ST.installed);
  $('#permCard').classList.toggle('hidden', !ST.need_perm);
  $('#errCard').classList.toggle('hidden', !ST.error || ST.need_perm);
  $('#errText').textContent = ST.error || '';
  const ok = ST.supported && ST.installed;
  $('#measureBtn').disabled = !ok; $('#overlayBtn').disabled = !ok;
  $('#measureBtn .btn-label').textContent = ST.running ? 'Mérés leállítása' : 'Mérés indítása';
  $('#measureBtn svg').innerHTML = ST.running ? '<rect x="6" y="6" width="12" height="12" rx="2"/>' : '<path d="M8 5v14l11-7z"/>';
  $('#overlayBtn .btn-label').textContent = ST.overlay ? 'Overlay kikapcsolása' : 'Overlay bekapcsolása';
  $$('.hk').forEach(e => e.textContent = S.hotkey || 'nincs');
  setPill(ST.running ? (ST.overlay ? 'Overlay be' : 'Mér') : 'Nem mér', ST.running ? 'ok' : '', 'GlassFPS');
  fillSettings();
}

/* ---------- élő mérés ---------- */
function renderLive(d) {
  const has = !!d.app;
  $('#gameName').textContent = has ? d.app.replace(/\.exe$/i, '') : (d.running ? 'Nincs futó játék' : 'A mérés nem fut');
  $('#fpsNum').innerHTML = (has ? Math.round(d.fps) : '—') + '<small>FPS</small>';
  $('#low1').textContent = has ? Math.round(d.low1) + ' FPS' : '—';
  $('#low01').textContent = has ? Math.round(d.low01) + ' FPS' : '—';
  $('#ftNum').textContent = has && d.ft ? d.ft.toFixed(2) + ' ms' : '—';
  $('#sessTag').textContent = has ? 'Játékmenet: ' + fmtDur(d.sess) : '—';
  ftHist = has ? d.graph : [];
  spark($('#ftGraph'), [{ data: ftHist, c1: '#7c5cff', c2: '#22d3ee' }], { points: 150 });
  $('#apps').innerHTML = (d.apps || []).slice(0, 10).map(a => `<div class="row ${a.pid === d.pid ? 'cur' : ''}"><div class="ico"><svg viewBox="0 0 24 24"><rect x="3" y="5" width="18" height="12" rx="2"/><path d="M8 21h8"/></svg></div><div class="main"><b>${esc(a.name)}</b><small>PID ${a.pid}${a.pid === d.pid ? ' · mérve' : ''}</small></div><div class="side"><span class="app-fps">${Math.round(a.fps)} FPS</span></div></div>`).join('')
    || `<div class="empty-state"><b>${d.running ? 'Nem rajzol semmi' : 'Még nincs mérés'}</b>${d.running ? 'Indíts el egy játékot.' : 'Kapcsold be a mérést vagy az overlayt.'}</div>`;
  if (ST && ST.running !== d.running) refresh();
}
async function tick() { try { renderLive(await api.call('f_current')); } catch {} }
function loop(on) { clearInterval(timer); timer = null; if (on) { tick(); refresh(); timer = setInterval(tick, 500); } }
onActive(loop);

$('#installBtn').onclick = e => busy(e.currentTarget, async () => {
  $('#pmProg').classList.remove('hidden');
  try { await api.call('f_install'); toast('A PresentMon letöltve – indulhat a mérés', 'ok'); }
  catch (er) { toast('Letöltési hiba: ' + errText(er), 'bad'); }
  $('#pmProg').classList.add('hidden');
  refresh();
});
api.on('fps-dl', p => { const b = $('#pmProg > i'); if (b) b.style.width = (p.total ? (p.got / p.total) * 100 : 50) + '%'; });
$('#measureBtn').onclick = e => busy(e.currentTarget, async () => {
  try { if (ST.running) await api.call('f_stop'); else await api.call('f_start', {}); } catch (er) { toast(errText(er), 'bad'); }
  setTimeout(refresh, 600);
});
$('#overlayBtn').onclick = e => busy(e.currentTarget, async () => {
  try { await api.call('f_overlay', { on: !ST.overlay }); } catch (er) { toast(errText(er), 'bad'); }
  setTimeout(refresh, 400);
});
$('#grantBtn').onclick = e => busy(e.currentTarget, async () => {
  try { await api.call('f_grant'); toast('Kész! Jelentkezz ki és be (vagy indítsd újra a gépet), utána a mérés engedély nélkül megy.', 'ok'); }
  catch (er) { toast(errText(er), 'bad'); }
});
$('#adminBtn').onclick = e => busy(e.currentTarget, async () => {
  try { await api.call('f_start', { admin: true }); toast('Mérés rendszergazdaként elindítva', 'ok'); } catch (er) { toast(errText(er), 'bad'); }
  setTimeout(refresh, 800);
});
api.on('fps-overlay', () => refresh());

/* ---------- overlay beállítások ---------- */
let filled = false;
function fillSettings() {
  if (!S) return;
  $$('#posGrid [data-pos]').forEach(b => b.classList.toggle('on', b.dataset.pos === S.pos));
  $('#ovStage').dataset.pos = S.pos;
  if (!filled) {
    $('#scale').value = S.scale; $('#opacity').value = S.opacity; $('#hotkey').value = S.hotkey;
    $('#autoHide').checked = S.auto_hide; $('#startHub').checked = S.start_with_hub; $('#adminMode').checked = S.admin_mode;
    $('#items').innerHTML = OV.ALL.map(([k, n]) => `<button class="chip-btn" data-item="${k}">${n}</button>`).join('');
    filled = true;
  }
  $('#scaleOut').textContent = Math.round(S.scale * 100) + '%';
  $('#opOut').textContent = Math.round(S.opacity * 100) + '%';
  ['#scale', '#opacity'].forEach(s => FX.fillRange($(s)));
  $$('#items [data-item]').forEach(b => b.classList.toggle('on', S.items.includes(b.dataset.item)));
  OV.render($('#ovPreview'), OV.SAMPLE, S);
}
let saveT = null;
function save() {
  fillSettings();
  clearTimeout(saveT);
  saveT = setTimeout(() => api.call('f_set_settings', { settings: S }).then(refresh).catch(e => toast(errText(e), 'bad')), 250);
}
$('#posGrid').onclick = e => { const b = e.target.closest('[data-pos]'); if (b) { S.pos = b.dataset.pos; save(); } };
$('#scale').oninput = e => { S.scale = +e.target.value; save(); };
$('#opacity').oninput = e => { S.opacity = +e.target.value; save(); };
$('#hotkey').onchange = e => { S.hotkey = e.target.value; save(); };
$('#autoHide').onchange = e => { S.auto_hide = e.target.checked; save(); };
$('#startHub').onchange = e => { S.start_with_hub = e.target.checked; save(); };
$('#adminMode').onchange = e => { S.admin_mode = e.target.checked; save(); };
$('#items').onclick = e => {
  const b = e.target.closest('[data-item]'); if (!b) return;
  const k = b.dataset.item;
  S.items = S.items.includes(k) ? S.items.filter(x => x !== k) : OV.ALL.map(a => a[0]).filter(x => x === k || S.items.includes(x));
  save();
};

/* ---------- előzmények ---------- */
async function loadHist() {
  let h = [];
  try { h = await api.call('f_history'); } catch {}
  $('#hist').innerHTML = h.map(r => `<tr><td><b>${esc(r.app.replace(/\.exe$/i, ''))}</b></td><td class="muted">${new Date(r.start * 1000).toLocaleString('hu-HU', { month: 'short', day: 'numeric', hour: '2-digit', minute: '2-digit' })}</td>
    <td class="r">${fmtDur(r.dur)}</td><td class="r"><b>${Math.round(r.avg)}</b></td><td class="r">${Math.round(r.low1)}</td><td class="r">${Math.round(r.low01)}</td><td class="r">${Math.round(r.max)}</td></tr>`).join('')
    || '<tr><td colspan="7" class="muted">Még nincs mért játékmenet. Játssz egy kicsit bekapcsolt méréssel!</td></tr>';
}
onView('history', loadHist);
onView('overlay', fillSettings);
api.on('fps-history', loadHist);
$('#clearHist').onclick = async () => { await api.call('f_history_clear').catch(() => {}); loadHist(); };

refresh();
loop(GH.active);
