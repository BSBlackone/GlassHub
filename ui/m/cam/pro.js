// GlassCam Pro – háttér elmosás / háttércsere (MediaPipe szelfi-szegmentálás a WebView-ban, az
// elmosást a Rust motor végzi a kamera kimenetén) és képszűrők.
'use strict';
const PRO = (() => {
  const PDEF = { enabled: true, bg: 'none', blur: 0.6, color: '#1fbf5f', brightness: 0, contrast: 0, saturation: 0, warmth: 0, tint: 0, mono: false, vignette: 0, preset: 'orig' };
  const P = Object.assign({}, PDEF, (() => { try { return JSON.parse(localStorage.getItem('gc.pro')) || {}; } catch { return {}; } })());
  const save = () => { try { localStorage.setItem('gc.pro', JSON.stringify(P)); } catch {} };

  const PRESETS = [
    { id: 'orig', name: 'Eredeti', v: {} },
    { id: 'natural', name: 'Természetes', v: { contrast: 0.08, saturation: 0.1, brightness: 0.03 } },
    { id: 'warm', name: 'Meleg', v: { warmth: 0.45, saturation: 0.1, contrast: 0.05 } },
    { id: 'cool', name: 'Hideg', v: { warmth: -0.45, contrast: 0.08 } },
    { id: 'vivid', name: 'Élénk', v: { saturation: 0.45, contrast: 0.18 } },
    { id: 'cinema', name: 'Mozi', v: { contrast: 0.25, saturation: -0.15, warmth: 0.15, vignette: 0.55 } },
    { id: 'soft', name: 'Lágy', v: { contrast: -0.2, brightness: 0.08, saturation: -0.1 } },
    { id: 'mono', name: 'Fekete-fehér', v: { mono: true, contrast: 0.2 } },
  ];
  const SLIDERS = [
    ['brightness', 'Fényerő', -1, 1], ['contrast', 'Kontraszt', -1, 1], ['saturation', 'Telítettség', -1, 1],
    ['warmth', 'Színhőmérséklet', -1, 1], ['tint', 'Árnyalat', -1, 1], ['vignette', 'Vignetta', 0, 1],
  ];
  const SWATCHES = ['#1fbf5f', '#1e6bff', '#0b0b16', '#f2f2f2', '#7c5cff', '#ff8a3d'];
  const ICON = {
    bg: '<svg viewBox="0 0 24 24"><circle cx="12" cy="8" r="3.4"/><path d="M5.5 20a6.5 6.5 0 0 1 13 0"/><path d="M3 4.5h2M3 9h1M19 4.5h2M20 9h1" opacity=".6"/></svg>',
    fx: '<svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="8.5"/><path d="M12 3.5v17M12 7.5l4.8-3.2M12 12.5l7.4-4.7M12 17.5l8-4.5" opacity=".7"/></svg>',
    eye: '<svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="3"/><path d="M2 12s3.6-7 10-7 10 7 10 7-3.6 7-10 7S2 12 2 12Z"/></svg>',
  };

  let built = false;
  const q = s => document.querySelector(s);

  /* ---------- motor beállítás ---------- */
  function hexRgb(h) { const n = parseInt(String(h).slice(1), 16) || 0; return [(n >> 16) & 255, (n >> 8) & 255, n & 255]; }
  let pushT = 0;
  function push() {
    if (pushT) return;
    pushT = requestAnimationFrame(() => {
      pushT = 0;
      const cfg = {
        enabled: !!P.enabled, bg: P.bg, blur: +P.blur, color: hexRgb(P.color),
        brightness: +P.brightness, contrast: +P.contrast, saturation: +P.saturation, warmth: +P.warmth, tint: +P.tint,
        mono: !!P.mono, vignette: +P.vignette,
      };
      api.pro(cfg).catch(() => {});
      updateBadge();
    });
  }
  function updateBadge() {
    const active = P.enabled && (P.bg !== 'none' || P.preset !== 'orig' || SLIDERS.some(([k]) => +P[k] !== 0) || P.mono);
    const b = q('#proBadge'); if (b) b.classList.toggle('hidden', !active);
  }

  /* ---------- szegmentálás (MediaPipe) ---------- */
  const seg = { state: 'off', model: null, seq: 0, ms: 0, fps: 0, n: 0, t0: 0, inv: false, err: '', busy: false };
  async function ensureModel() {
    if (seg.model || seg.state === 'loading' || seg.state === 'error') return;
    seg.state = 'loading'; segStatus();
    try {
      const mp = await import('./vendor/mediapipe/vision_bundle.mjs');
      const files = await mp.FilesetResolver.forVisionTasks(new URL('vendor/mediapipe/wasm', location.href).href.replace(/\/$/, ''));
      const make = delegate => mp.ImageSegmenter.createFromOptions(files, {
        baseOptions: { modelAssetPath: new URL('vendor/mediapipe/selfie_segmenter_landscape.tflite', location.href).href, delegate },
        runningMode: 'VIDEO', outputConfidenceMasks: true, outputCategoryMask: false,
      });
      try { seg.model = await make('GPU'); seg.delegate = 'GPU'; } catch (e) { console.warn('GPU szegmentálás nem elérhető', e); seg.model = await make('CPU'); seg.delegate = 'CPU'; }
      const labels = (seg.model.getLabels && seg.model.getLabels()) || [];
      seg.inv = labels.length === 1 && /background/i.test(labels[0]);
      seg.state = 'ready';
    } catch (e) {
      console.error(e); seg.state = 'error'; seg.err = String(e && e.message || e);
    }
    segStatus();
  }
  let segImg = null, maskBuf = null;
  async function segLoop() {
    let wait = 120;
    const want = P.enabled && P.bg !== 'none' && cam.state === 'live';
    if (want && !seg.model) ensureModel();
    if (want && seg.model && !seg.busy) {
      seg.busy = true;
      try {
        const buf = await api.proFrame(seg.seq);
        if (buf && buf.byteLength > 12) {
          const dv = new DataView(buf);
          seg.seq = Number(dv.getBigUint64(0, true));
          const w = dv.getUint16(8, true), h = dv.getUint16(10, true);
          if (!segImg || segImg.width !== w || segImg.height !== h) { segImg = new ImageData(w, h); maskBuf = new Uint8Array(4 + w * h); }
          segImg.data.set(new Uint8Array(buf, 12, w * h * 4));
          const t = performance.now();
          const r = seg.model.segmentForVideo(segImg, t);
          const masks = r.confidenceMasks || [];
          const m = masks[masks.length > 1 ? masks.length - 1 : 0];
          if (m) {
            const f = m.getAsFloat32Array();
            maskBuf[0] = w & 255; maskBuf[1] = w >> 8; maskBuf[2] = h & 255; maskBuf[3] = h >> 8;
            const inv = seg.inv;
            for (let i = 0, n = w * h; i < n; i++) { const v = inv ? 1 - f[i] : f[i]; maskBuf[4 + i] = v <= 0 ? 0 : v >= 1 ? 255 : (v * 255) | 0; }
            await api.proMask(maskBuf);
          }
          if (r.close) r.close();
          seg.ms = seg.ms ? seg.ms * 0.8 + (performance.now() - t) * 0.2 : performance.now() - t;
          seg.n++;
          const now = performance.now();
          if (now - seg.t0 > 1000) { seg.fps = seg.n * 1000 / (now - seg.t0); seg.n = 0; seg.t0 = now; segStatus(); }
          wait = 0;
        } else wait = 8;
      } catch (e) { console.warn('szegmentálás', e); wait = 500; }
      seg.busy = false;
    }
    setTimeout(segLoop, wait);
  }
  function segStatus() {
    const el = q('#proSegStat'); if (!el) return;
    let t, cls = '';
    if (P.bg === 'none' || !P.enabled) t = 'A háttér változatlan';
    else if (seg.state === 'loading') t = 'Szegmentáló modell betöltése…';
    else if (seg.state === 'error') { t = 'A szegmentálás nem indult el: ' + seg.err; cls = 'bad'; }
    else if (cam.state !== 'live') t = 'A telefon csatlakozása után indul';
    else if (seg.state === 'ready') { t = `Ember felismerés: ${seg.fps.toFixed(0)} kép/mp · ${seg.ms.toFixed(1)} ms (${seg.delegate === 'GPU' ? 'videokártya' : 'processzor'})`; cls = 'good'; }
    else t = '…';
    el.textContent = t; el.className = 'pro-stat ' + cls;
  }

  /* ---------- előnézet a Pro nézetben ---------- */
  let pvSeq = 0, pvImg = null;
  async function pvLoop() {
    const view = q('#view-pro');
    if (built && view.classList.contains('active') && cam.state !== 'idle' && !document.hidden) {
      try {
        const buf = await api.preview(pvSeq);
        if (buf && buf.byteLength > 12) {
          const dv = new DataView(buf);
          pvSeq = Number(dv.getBigUint64(0, true));
          const w = dv.getUint16(8, true), h = dv.getUint16(10, true);
          const c = q('#proPv'), ctx = c.getContext('2d');
          if (c.width !== w || c.height !== h) { c.width = w; c.height = h; pvImg = null; }
          if (!pvImg) pvImg = ctx.createImageData(w, h);
          pvImg.data.set(new Uint8Array(buf, 12, w * h * 4));
          ctx.putImageData(pvImg, 0, 0);
          q('#proPvFrame').classList.add('live');
        }
      } catch {}
    } else if (built && cam.state === 'idle') q('#proPvFrame').classList.remove('live');
    setTimeout(() => requestAnimationFrame(pvLoop), 40);
  }

  /* ---------- felület ---------- */
  function build() {
    if (built) return;
    built = true;
    const root = q('#proRoot');
    root.innerHTML = `
      <div class="pro-grid">
        <article class="card glass reveal pro-pv-card" style="--d:.1s">
          <div class="card-head">
            <div class="chip">${ICON.eye}Élő kép effektekkel</div>
            <label class="switch compact"><input type="checkbox" id="proOn"><span class="track"><span class="knob"></span></span><span class="sw-label">Pro effektek</span></label>
          </div>
          <div class="pv-frame" id="proPvFrame">
            <canvas id="proPv" width="640" height="360"></canvas>
            <div class="pv-empty"><b>Nincs csatlakoztatott telefon</b><small>Az effekteket már most beállíthatod, a kapcsolódáskor azonnal érvényesek.</small></div>
          </div>
          <p class="hint">Minden effekt a gépeden fut, és minden programban (Discord, Teams, OBS, Zoom…) így jelenik meg a GlassCam kamera képe.</p>
        </article>
        <div class="pro-side">
          <article class="card glass reveal" style="--d:.16s">
            <div class="card-head"><div class="chip">${ICON.bg}Háttér</div></div>
            <div class="segmented three" id="proBg"><button data-v="none">Eredeti</button><button data-v="blur">Elmosás</button><button data-v="color">Egyszínű</button><span class="seg-pill"></span></div>
            <div class="pro-sub" id="proBlurBox">
              <div class="field"><label for="proBlur">Elmosás erőssége <output id="proBlurOut"></output></label><input type="range" id="proBlur" min="0" max="1" step="0.01"></div>
            </div>
            <div class="pro-sub" id="proColorBox">
              <div class="swatches" id="proSw">${SWATCHES.map(c => `<button data-c="${c}" style="--c:${c}" title="${c}"></button>`).join('')}<label class="sw-custom" title="Saját szín"><input type="color" id="proColor"><span>+</span></label></div>
            </div>
            <div class="pro-stat" id="proSegStat"></div>
          </article>
          <article class="card glass reveal" style="--d:.22s">
            <div class="card-head"><div class="chip">${ICON.fx}Képszűrők</div><button class="btn ghost small" id="proReset">Alaphelyzet</button></div>
            <div class="presets" id="proPresets">${PRESETS.map(p => `<button data-p="${p.id}" class="preset p-${p.id}"><i></i><span>${p.name}</span></button>`).join('')}</div>
            <div class="pro-sliders">${SLIDERS.map(([k, n, mn, mx]) => `<div class="field"><label for="pro_${k}">${n} <output id="pro_${k}_o"></output></label><input type="range" id="pro_${k}" data-k="${k}" min="${mn}" max="${mx}" step="0.01"></div>`).join('')}</div>
          </article>
        </div>
      </div>`;
    q('#proOn').onchange = e => { P.enabled = e.target.checked; save(); push(); render(); };
    q('#proBg').querySelectorAll('button').forEach(b => b.onclick = () => { P.bg = b.dataset.v; save(); push(); render(); });
    q('#proBlur').oninput = e => { P.blur = +e.target.value; save(); push(); render(); };
    q('#proSw').querySelectorAll('button').forEach(b => b.onclick = () => { P.color = b.dataset.c; save(); push(); render(); });
    q('#proColor').oninput = e => { P.color = e.target.value; save(); push(); render(); };
    q('#proPresets').querySelectorAll('button').forEach(b => b.onclick = () => applyPreset(b.dataset.p));
    root.querySelectorAll('.pro-sliders input').forEach(inp => {
      inp.oninput = () => { P[inp.dataset.k] = +inp.value; P.preset = 'custom'; save(); push(); render(); };
      inp.ondblclick = () => { P[inp.dataset.k] = 0; P.preset = 'custom'; save(); push(); render(); };
    });
    q('#proReset').onclick = () => applyPreset('orig');
    render();
  }
  function applyPreset(id) {
    const p = PRESETS.find(x => x.id === id); if (!p) return;
    for (const [k] of SLIDERS) P[k] = 0;
    P.mono = false;
    Object.assign(P, p.v);
    P.preset = id;
    save(); push(); render();
  }
  const fmt = (k, v) => k === 'vignette' || k === 'blur' ? Math.round(v * 100) + '%' : (v > 0 ? '+' : '') + Math.round(v * 100);
  function fill(inp) { const mn = +inp.min, mx = +inp.max; inp.style.setProperty('--fill', ((+inp.value - mn) / (mx - mn) * 100) + '%'); }
  function render() {
    if (!built) return;
    q('#proOn').checked = !!P.enabled;
    q('#proRoot').classList.toggle('off', !P.enabled);
    const bgs = [...q('#proBg').querySelectorAll('button')], i = bgs.findIndex(b => b.dataset.v === P.bg);
    bgs.forEach((b, j) => b.classList.toggle('on', j === i));
    q('#proBg .seg-pill').style.transform = `translateX(${Math.max(0, i) * 100}%)`;
    q('#proBlurBox').classList.toggle('open', P.bg === 'blur');
    q('#proColorBox').classList.toggle('open', P.bg === 'color');
    const bl = q('#proBlur'); bl.value = P.blur; fill(bl); q('#proBlurOut').textContent = fmt('blur', P.blur);
    q('#proSw').querySelectorAll('button').forEach(b => b.classList.toggle('on', b.dataset.c.toLowerCase() === String(P.color).toLowerCase()));
    q('#proColor').value = P.color;
    q('.sw-custom').classList.toggle('on', !SWATCHES.includes(String(P.color).toLowerCase()));
    q('.sw-custom').style.setProperty('--c', P.color);
    q('#proPresets').querySelectorAll('button').forEach(b => b.classList.toggle('on', b.dataset.p === P.preset));
    for (const [k] of SLIDERS) { const inp = q('#pro_' + k); inp.value = P[k]; fill(inp); q('#pro_' + k + '_o').textContent = fmt(k, +P[k]); }
    segStatus();
  }

  return {
    init() { push(); segLoop(); pvLoop(); updateBadge(); setInterval(segStatus, 1500); },
    show() { build(); render(); },
    get cfg() { return P; },
    get seg() { return seg; },
  };
})();
window.PRO = PRO;
// app.js után töltődik be, így az api és a cam már létezik
PRO.init();
