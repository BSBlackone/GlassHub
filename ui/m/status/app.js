// GlassStatus – élő rendszerállapot
'use strict';
const H = { cpu: [], mem: [], rx: [], tx: [], gpu: {} };
let info = null, timer = null, last = null;

const ICON = {
  disk: '<rect x="3" y="6" width="18" height="12" rx="2.5"/><path d="M7 14h.01M11 14h6"/>',
  usb: '<path d="M12 2v14M8 6l4-4 4 4M7 12h3M14 9h3M9 16a3 3 0 1 0 6 0"/>',
  temp: '<path d="M14 14.8V5a2 2 0 1 0-4 0v9.8a4 4 0 1 0 4 0Z"/>',
  cpu: '<rect x="5" y="5" width="14" height="14" rx="2"/><rect x="9" y="9" width="6" height="6" rx="1"/>',
  gpu: '<rect x="2" y="6" width="20" height="12" rx="2"/><circle cx="9" cy="12" r="3"/><path d="M16 10h3M16 14h3"/>',
  ram: '<rect x="2" y="7" width="20" height="10" rx="1.5"/><path d="M6 17v3M10 17v3M14 17v3M18 17v3M6 10v4M10 10v4M14 10v4M18 10v4"/>',
  board: '<rect x="3" y="3" width="18" height="18" rx="2"/><path d="M7 7h4v4H7zM15 7h2M15 11h2M7 15h10"/>',
  os: '<rect x="3" y="4" width="18" height="13" rx="2"/><path d="M8 21h8M12 17v4"/>',
  clock: '<circle cx="12" cy="12" r="9"/><path d="M12 7v5l3 3"/>',
  user: '<circle cx="12" cy="8" r="4"/><path d="M4 21a8 8 0 0 1 16 0"/>',
};
const ico = k => `<div class="ico"><svg viewBox="0 0 24 24">${ICON[k]}</svg></div>`;
const tempCls = t => (t >= 85 ? 'hot' : t >= 72 ? 'warm' : '');
const fmtMhz = m => (m >= 1000 ? (m / 1000).toFixed(2) + ' GHz' : m ? m + ' MHz' : '—');

function render(s) {
  if (!s || !s.cpu) return;
  last = s;
  const cpu = s.cpu, mem = s.mem;
  ring($('#gCpu'), cpu.usage, pct(cpu.usage), cpu.temp ? Math.round(cpu.temp) + ' °C' : '', cpu.temp >= 85);
  $('#gCpuSub').textContent = info ? info.cpu : fmtMhz(cpu.freq);
  const memP = mem.total ? (mem.used / mem.total) * 100 : 0;
  ring($('#gRam'), memP, pct(memP), fmtBytes(mem.used, 1));
  $('#gRamSub').textContent = `${fmtBytes(mem.used, 1)} / ${fmtBytes(mem.total, 0)}`;
  const g0 = (s.gpus || [])[0];
  if (g0) {
    ring($('#gGpu'), g0.usage, pct(g0.usage), g0.temp != null ? g0.temp + ' °C' : (g0.vram_used ? fmtBytes(g0.vram_used, 1) : ''), g0.temp >= 85);
    $('#gGpuSub').textContent = g0.name;
  } else { ring($('#gGpu'), 0, '—', ''); $('#gGpuSub').textContent = 'Nem érhető el'; }
  const sysd = (s.disks || []).find(d => /^[Cc]:\\?$/.test(d.mount) || d.mount === '/') || (s.disks || [])[0];
  if (sysd) {
    const p = (1 - sysd.avail / sysd.total) * 100;
    ring($('#gDisk'), p, pct(p), fmtBytes(sysd.avail, 0) + ' szabad', p > 92);
    $('#gDiskSub').textContent = `${sysd.mount} · ${fmtBytes(sysd.total, 0)}`;
  }

  // processzor
  $('#cpuHead').textContent = `${cpu.cores.length} szál`;
  const cores = $('#cores');
  if (cores.children.length !== cpu.cores.length) cores.innerHTML = cpu.cores.map(() => '<i></i>').join('');
  cpu.cores.forEach((v, i) => cores.children[i].style.setProperty('--h', Math.min(100, v) + '%'));
  $('#cpuUse').textContent = pct(cpu.usage);
  $('#cpuFreq').textContent = fmtMhz(cpu.freq);
  $('#cpuTemp').textContent = cpu.temp ? Math.round(cpu.temp) + ' °C' : '—';
  pushHist(H.cpu, cpu.usage);
  spark($('#spCpu'), [{ data: H.cpu }], { max: 100, points: 60 });

  // memória
  $('#memHead').textContent = pct(memP);
  setBar($('#memBar'), memP);
  $('#memUsed').textContent = fmtBytes(mem.used, 1);
  $('#memFree').textContent = fmtBytes(mem.total - mem.used, 1);
  $('#memSwap').textContent = mem.swap_total ? `${fmtBytes(mem.swap_used, 1)} / ${fmtBytes(mem.swap_total, 0)}` : '—';
  pushHist(H.mem, memP);
  spark($('#spMem'), [{ data: H.mem, c1: '#22d3ee', c2: '#7c5cff' }], { max: 100, points: 60 });

  // videokártyák
  const gc = $('#gpuCards');
  const gpus = s.gpus || [];
  if (gc.children.length !== gpus.length) {
    gc.innerHTML = gpus.map((g, i) => `<article class="card glass gpu-card reveal" style="--d:.28s" data-i="${i}">
      <div class="card-head"><h3>Videokártya${gpus.length > 1 ? ' ' + (i + 1) : ''}</h3><span class="gpu-name">${esc(g.name)}</span></div>
      <div class="bar"><i></i></div><canvas class="spark"></canvas>
      <div class="kv"></div></article>`).join('') || '<article class="card glass"><div class="empty-state"><b>Nincs adat a videokártyáról</b></div></article>';
  }
  gpus.forEach((g, i) => {
    const el = gc.querySelector(`[data-i="${i}"]`); if (!el) return;
    setBar(el.querySelector('.bar'), g.usage);
    const h = H.gpu[i] = H.gpu[i] || [];
    pushHist(h, g.usage);
    spark(el.querySelector('canvas'), [{ data: h, c1: '#f472b6', c2: '#7c5cff' }], { max: 100, points: 60 });
    const kv = [['Terhelés', pct(g.usage)]];
    if (g.vram_total) kv.push(['Videomemória', `${fmtBytes(g.vram_used, 1)} / ${fmtBytes(g.vram_total, 0)}`]);
    else if (g.vram_used) kv.push(['Videomemória', fmtBytes(g.vram_used, 1)]);
    if (g.temp != null) kv.push(['Hőmérséklet', g.temp + ' °C']);
    if (g.power != null) kv.push(['Fogyasztás', Math.round(g.power) + ' W']);
    if (g.clock != null) kv.push(['Órajel', g.clock + ' MHz']);
    if (g.fan != null) kv.push(['Ventilátor', g.fan + '%']);
    el.querySelector('.kv').innerHTML = kv.map(([k, v]) => `<div class="stat"><small>${k}</small><b>${v}</b></div>`).join('');
  });

  // hálózat
  pushHist(H.rx, s.net.rx); pushHist(H.tx, s.net.tx);
  spark($('#spNet'), [{ data: H.rx, c1: '#22d3ee', c2: '#34d399' }, { data: H.tx, c1: '#7c5cff', c2: '#f472b6', fill: false }], { points: 60 });
  $('#netRx').textContent = fmtRate(s.net.rx);
  $('#netTx').textContent = fmtRate(s.net.tx);
  const main = (s.net.ifaces || []).find(i => i.ip && !i.ip.startsWith('127.') && !i.ip.startsWith('169.254')) || {};
  $('#netIp').textContent = main.ip || '—';
  $('#netHead').textContent = main.name || '';
  $('#pingTag').textContent = 'Ping: ' + (s.ping ? s.ping + ' ms' : 'nincs internet');
  $('#pingTag').className = 'tag ' + (!s.ping ? 'bad' : s.ping < 40 ? 'ok' : s.ping < 100 ? 'warn' : 'bad');
  $('#uptimeTag').textContent = 'Bekapcsolva: ' + fmtDur(s.uptime);

  // lemezek
  $('#disks').innerHTML = (s.disks || []).map(d => {
    const p = (1 - d.avail / d.total) * 100;
    return `<div class="row disk-row">${ico(d.removable ? 'usb' : 'disk')}<div class="main"><b>${esc(d.mount)} ${d.name && d.name !== d.mount ? '<span class="faint">' + esc(d.name) + '</span>' : ''}</b>
      <small>${fmtBytes(d.avail, 1)} szabad / ${fmtBytes(d.total, 0)} · ${esc(d.kind === 'SSD' ? 'SSD' : d.kind === 'HDD' ? 'HDD' : d.fs)} · ↓ ${fmtRate(d.read)} ↑ ${fmtRate(d.write)}</small>
      <div class="bar ${p >= 90 ? 'bad' : p >= 75 ? 'warn' : ''}"><i style="width:${p}%"></i></div></div><div class="side"><span class="size">${pct(p)}</span></div></div>`;
  }).join('') || '<div class="empty-state"><b>Nincs lemez adat</b></div>';

  // hőmérsékletek
  const temps = (s.temps || []).slice().sort((a, b) => b.temp - a.temp);
  const extra = gpus.filter(g => g.temp != null).map(g => ({ label: g.name, temp: g.temp, gpu: true }));
  const all = extra.concat(temps);
  $('#tempHead').textContent = all.length ? '' : '';
  $('#temps').innerHTML = all.slice(0, 12).map(t => `<div class="row">${ico(t.gpu ? 'gpu' : 'temp')}<div class="main"><b>${esc(t.label)}</b>${t.crit ? `<small>Kritikus: ${Math.round(t.crit)} °C</small>` : ''}</div><div class="side"><span class="temp-val ${tempCls(t.temp)}">${Math.round(t.temp)} °C</span></div></div>`).join('')
    || `<div class="empty-state"><svg viewBox="0 0 24 24">${ICON.temp}</svg><b>Nincs elérhető hőmérséklet-érzékelő</b>${PLATFORM === 'win' ? 'A Windows a processzor hőmérsékletét csak rendszergazdaként adja ki – indítsd a GlassHubot rendszergazdaként. Az NVIDIA videokártyák hőmérséklete mindig látszik.' : ''}</div>`;

  // folyamatok
  if (views.cur === 'procs') renderProcs(s.procs || []);

  // címsor
  const hot = (cpu.temp || 0) >= 90 || (g0 && g0.temp >= 90);
  setPill(`CPU ${pct(cpu.usage)}${g0 ? ' · GPU ' + pct(g0.usage) : ''} · RAM ${pct(memP)}`, hot ? 'bad' : '', hot ? 'Magas hőmérséklet!' : 'GlassStatus');
}

function renderProcs(list) {
  $('#procs').innerHTML = list.map(p => `<tr><td><span class="proc-name"><i style="opacity:${Math.min(1, .25 + p.cpu / 30)}"></i>${esc(p.name)}</span></td>
    <td class="r"><span class="proc-cpu">${p.cpu.toFixed(1)}%</span></td><td class="r">${fmtBytes(p.mem, 0)}</td><td class="r faint">${p.pid}</td>
    <td class="r"><button class="kill-btn" data-kill="${p.pid}" data-name="${esc(p.name)}" title="Leállítás"><svg viewBox="0 0 24 24"><path d="M6 6l12 12M18 6 6 18"/></svg></button></td></tr>`).join('')
    || '<tr><td colspan="5" class="muted">Mérés…</td></tr>';
}
$('#procs').addEventListener('click', async e => {
  const b = e.target.closest('[data-kill]'); if (!b) return;
  if (b.dataset.armed !== '1') { b.dataset.armed = '1'; b.style.background = 'rgba(251,113,133,.35)'; b.title = 'Kattints újra a leállításhoz'; setTimeout(() => { b.dataset.armed = ''; b.style.background = ''; }, 2500); return; }
  try { await api.call('st_kill', { pid: +b.dataset.kill }); toast(b.dataset.name + ' leállítva', 'ok'); }
  catch (er) { toast(errText(er), 'bad'); }
});
$('#taskmgr').onclick = () => api.call('st_open_taskmgr').catch(e => toast(errText(e), 'bad'));

async function tick() {
  try { render(await api.call('st_snapshot', { procs: views.cur === 'procs' })); } catch {}
}
function loop(on) {
  clearInterval(timer); timer = null;
  if (on) { tick(); timer = setInterval(tick, 1000); }
}
onActive(loop);

/* ---------- rendszer adatok ---------- */
async function loadInfo() {
  try { info = await api.call('st_static'); } catch { return; }
  const row = (k, t, v) => v ? `<div class="row">${ico(k)}<div class="main"><small>${t}</small><b>${esc(v)}</b></div></div>` : '';
  $('#hw').innerHTML = row('cpu', 'Processzor', `${info.cpu} (${info.cores} mag / ${info.threads} szál)`) + row('ram', 'Memória', fmtBytes(info.mem, 0))
    + (info.gpus || []).map(g => row('gpu', 'Videokártya', g.name + (g.vram ? ' · ' + fmtBytes(g.vram, 0) : ''))).join('')
    + row('board', 'Alaplap', info.board) + row('board', 'Gép', info.model) + row('board', 'BIOS', info.bios);
  $('#swInfo').innerHTML = row('os', 'Operációs rendszer', info.os) + row('os', 'Kernel', info.kernel) + row('user', 'Gép neve', info.host)
    + row('clock', 'Utolsó indítás', info.boot ? new Date(info.boot * 1000).toLocaleString('hu-HU') : '')
    + row('user', 'GlassHub jogosultság', info.elevated ? 'Rendszergazda' : 'Normál felhasználó');
  if (last) render(last);
}
$('#copyInfo').onclick = () => {
  const txt = [...$$('#hw .row'), ...$$('#swInfo .row')].map(r => r.querySelector('small').textContent + ': ' + r.querySelector('b').textContent).join('\n');
  navigator.clipboard.writeText(txt).then(() => toast('Másolva a vágólapra', 'ok'), () => toast('Nem sikerült másolni', 'bad'));
};
onView('procs', () => { if (last) renderProcs(last.procs || []); tick(); });
addEventListener('resize', () => last && render(last));
loadInfo();
loop(GH.active);
