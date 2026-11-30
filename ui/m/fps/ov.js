// GlassFPS overlay rajzoló: az overlay ablak és a beállítások előnézete is ezt használja
'use strict';
window.OV = (() => {
  const ALL = [
    ['fps', 'FPS'], ['low', '1% / 0,1% low'], ['ft', 'Képkocka-idő'], ['graph', 'Grafikon'], ['cpu', 'CPU'], ['gpu', 'GPU'],
    ['temp', 'Hőmérséklet'], ['ram', 'RAM'], ['vram', 'VRAM'], ['app', 'Játék neve'], ['clock', 'Óra'],
  ];
  const r0 = v => (v == null || isNaN(v) ? '—' : Math.round(v));
  const gb = b => (b / 1073741824).toFixed(1);
  function fpsCls(f) { return f >= 100 ? 'great' : f >= 55 ? 'good' : f >= 30 ? 'mid' : 'low'; }
  function html(d, s) {
    const on = k => s.items.includes(k);
    const sys = d.sys || {}, cpu = sys.cpu || {}, mem = sys.mem || {}, g = (sys.gpus || [])[0] || {};
    const rows = [];
    if (on('app') && d.app) rows.push(`<div class="ov-app">${String(d.app).replace(/\.exe$/i, '').replace(/[<>&]/g, '')}</div>`);
    if (on('fps')) rows.push(`<div class="ov-fps ${fpsCls(d.fps || 0)}"><b>${d.app ? r0(d.fps) : '—'}</b><span>FPS</span></div>`);
    const sm = [];
    if (on('low')) sm.push(`<i>1%</i>${d.app ? r0(d.low1) : '—'} <i>0,1%</i>${d.app ? r0(d.low01) : '—'}`);
    if (on('ft')) sm.push(`${d.app && d.ft ? d.ft.toFixed(1) : '—'}<i>ms</i>`);
    if (sm.length) rows.push(`<div class="ov-sub">${sm.join('<em></em>')}</div>`);
    if (on('graph')) rows.push('<canvas class="ov-graph"></canvas>');
    const t = (v) => (on('temp') && v != null ? ` <u>${r0(v)}°</u>` : '');
    if (on('cpu')) rows.push(`<div class="ov-line"><i>CPU</i><b>${r0(cpu.usage)}%</b>${t(cpu.temp)}</div>`);
    if (on('gpu') && g.name) rows.push(`<div class="ov-line"><i>GPU</i><b>${r0(g.usage)}%</b>${t(g.temp)}${g.power != null && on('temp') ? ` <u>${r0(g.power)}W</u>` : ''}</div>`);
    if (on('vram') && g.vram_total) rows.push(`<div class="ov-line"><i>VRAM</i><b>${gb(g.vram_used)}</b><u>/ ${gb(g.vram_total)} GB</u></div>`);
    if (on('ram') && mem.total) rows.push(`<div class="ov-line"><i>RAM</i><b>${gb(mem.used)}</b><u>/ ${gb(mem.total)} GB</u></div>`);
    if (on('clock')) rows.push(`<div class="ov-line"><i>Idő</i><b>${new Date().toLocaleTimeString('hu-HU', { hour: '2-digit', minute: '2-digit' })}</b></div>`);
    return rows.join('');
  }
  function graph(cv, data) {
    if (!cv || !data || data.length < 2) return;
    const dpr = Math.min(devicePixelRatio || 1, 2), w = cv.clientWidth, h = cv.clientHeight;
    cv.width = w * dpr; cv.height = h * dpr;
    const x = cv.getContext('2d'); x.scale(dpr, dpr);
    const sorted = data.slice().sort((a, b) => a - b);
    const med = sorted[Math.floor(sorted.length / 2)] || 16;
    const max = Math.max(med * 2.2, sorted[sorted.length - 1] * 1.05);
    const g = x.createLinearGradient(0, 0, w, 0); g.addColorStop(0, '#7c5cff'); g.addColorStop(1, '#22d3ee');
    x.beginPath();
    data.forEach((v, i) => { const px = (i / (data.length - 1)) * w, py = h - 2 - (Math.min(v, max) / max) * (h - 4); i ? x.lineTo(px, py) : x.moveTo(px, py); });
    x.strokeStyle = g; x.lineWidth = 1.6; x.lineJoin = 'round'; x.stroke();
    // akadások (a medián 2,5-szerese fölött) pirossal
    data.forEach((v, i) => { if (v > med * 2.5) { const px = (i / (data.length - 1)) * w; x.fillStyle = '#fb7185'; x.fillRect(px - 1, 0, 2, h); } });
  }
  function render(root, d, s) {
    root.style.setProperty('--ov-scale', s.scale || 1);
    root.style.setProperty('--ov-bg', `rgba(12,12,30,${s.opacity ?? .85})`);
    root.style.setProperty('--ov-border', `rgba(255,255,255,${.06 + (s.opacity ?? .85) * .1})`);
    root.innerHTML = html(d, s);
    graph(root.querySelector('.ov-graph'), d.graph);
  }
  const SAMPLE = { app: 'Játék.exe', fps: 144, low1: 118, low01: 97, ft: 6.9, graph: Array.from({ length: 120 }, (_, i) => 6.5 + Math.sin(i / 6) * .6 + (i % 47 === 0 ? 9 : Math.random() * .8)), sys: { cpu: { usage: 38, temp: 64 }, mem: { used: 9.6e9, total: 34.3e9 }, gpus: [{ name: 'GPU', usage: 97, temp: 71, power: 220, vram_used: 6.1e9, vram_total: 8.6e9 }] } };
  return { ALL, render, SAMPLE };
})();
