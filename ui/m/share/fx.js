// Vizuális effektek: részecskék, kurzor-fény, 3D döntés, hullám-kattintás
'use strict';
window.FX = (() => {
  const state = { particles: true, tilt: true, paused: false, idle: false };
  const canvas = document.getElementById('particles');
  const ctx = canvas.getContext('2d');
  let W = 0, H = 0, dpr = 1, pts = [];
  const mouse = { x: -9999, y: -9999 };

  function resize() {
    dpr = Math.min(window.devicePixelRatio || 1, 2);
    W = canvas.width = innerWidth * dpr;
    H = canvas.height = innerHeight * dpr;
    canvas.style.width = innerWidth + 'px';
    canvas.style.height = innerHeight + 'px';
    const n = Math.round((innerWidth * innerHeight) / 22000);
    pts = Array.from({ length: n }, () => ({
      x: Math.random() * W, y: Math.random() * H,
      vx: (Math.random() - .5) * .25 * dpr, vy: (Math.random() - .5) * .25 * dpr,
      r: (Math.random() * 1.4 + .4) * dpr, h: Math.random() < .5 ? 255 : 190,
    }));
  }

  // a rajzolás csak akkor fut, ha látszik és nem tétlen (szüneteltetve egyáltalán nem ébreszti a gépet), ~30 kép/mp
  let running = false, lastT = 0;
  const idleStop = () => state.paused || state.idle || !state.particles;
  function kick() { if (!running && !idleStop()) { running = true; requestAnimationFrame(frame); } }
  function frame(t) {
    if (idleStop()) { running = false; return; }
    requestAnimationFrame(frame);
    if (t - lastT < 32) return;
    lastT = t;
    ctx.clearRect(0, 0, W, H);
    const md = 140 * dpr, ld = 110 * dpr;
    for (const p of pts) {
      const dx = p.x - mouse.x * dpr, dy = p.y - mouse.y * dpr, d = Math.hypot(dx, dy);
      if (d < md && d > 0) { p.vx += dx / d * .04; p.vy += dy / d * .04; }
      p.vx *= .985; p.vy *= .985;
      if (Math.abs(p.vx) < .05) p.vx += (Math.random() - .5) * .02;
      if (Math.abs(p.vy) < .05) p.vy += (Math.random() - .5) * .02;
      p.x += p.vx; p.y += p.vy;
      if (p.x < 0) p.x = W; if (p.x > W) p.x = 0; if (p.y < 0) p.y = H; if (p.y > H) p.y = 0;
      ctx.beginPath(); ctx.arc(p.x, p.y, p.r, 0, 6.283);
      ctx.fillStyle = `hsla(${p.h}, 90%, 75%, .7)`; ctx.fill();
    }
    ctx.lineWidth = .6 * dpr;
    for (let i = 0; i < pts.length; i++) for (let j = i + 1; j < pts.length; j++) {
      const a = pts[i], b = pts[j], d = Math.hypot(a.x - b.x, a.y - b.y);
      if (d < ld) { ctx.strokeStyle = `rgba(160,150,255,${(1 - d / ld) * .18})`; ctx.beginPath(); ctx.moveTo(a.x, a.y); ctx.lineTo(b.x, b.y); ctx.stroke(); }
    }
  }

  addEventListener('mousemove', e => { mouse.x = e.clientX; mouse.y = e.clientY; }, { passive: true });
  addEventListener('mouseleave', () => { mouse.x = mouse.y = -9999; });

  // 3D döntés + fényfolt a kártyákon
  function bindTilt(el) {
    el.addEventListener('mousemove', e => {
      const r = el.getBoundingClientRect();
      const x = (e.clientX - r.left) / r.width, y = (e.clientY - r.top) / r.height;
      if (!state.tilt) return;
      el.style.transform = `perspective(1100px) rotateX(${(.5 - y) * 5}deg) rotateY(${(x - .5) * 6}deg) translateY(-3px)`;
    });
    el.addEventListener('mouseleave', () => { el.style.transform = ''; });
  }
  document.querySelectorAll('.tilt').forEach(bindTilt);

  // hullám effekt minden gombon
  document.addEventListener('pointerdown', e => {
    const b = e.target.closest('.btn, .vb-btn, .nav-btn, .src, .source-btn');
    if (!b) return;
    const r = b.getBoundingClientRect(), s = Math.max(r.width, r.height);
    const rp = document.createElement('span');
    rp.className = 'ripple';
    rp.style.cssText = `width:${s}px;height:${s}px;left:${e.clientX - r.left - s / 2}px;top:${e.clientY - r.top - s / 2}px`;
    if (getComputedStyle(b).position === 'static') b.style.position = 'relative';
    b.style.overflow = 'hidden';
    b.appendChild(rp);
    setTimeout(() => rp.remove(), 700);
  });

  // csúszka kitöltés
  function fillRange(r) { r.style.setProperty('--fill', ((r.value - r.min) / (r.max - r.min)) * 100 + '%'); }
  document.addEventListener('input', e => { if (e.target.type === 'range') fillRange(e.target); });

  addEventListener('resize', resize);
  resize(); kick();

  // Takarékos mód: 6 mp tétlenség után (vagy ha az ablak nincs előtérben) a díszítő animációk
  // (részecskék, forgó kártyakeret, színátmenetek, pulzáló pontok) megállnak; mozdulatra azonnal folytatódnak.
  // A háttér "aurora" foltjai állók: az elmosott, mozgó réteg folyamatosan terhelte a videokártyát.
  const st = document.createElement('style');
  st.textContent = '.aurora .blob{animation:none!important}' +
    'html.gh-idle .card::before,html.gh-idle .btn.primary,html.gh-idle .grad-text,html.gh-idle .logo-wave,html.gh-idle .logo-pulse,' +
    'html.gh-idle .radar span,html.gh-idle .server-pill i,html.gh-idle .ring-avatar span,html.gh-idle .ub-icon svg,html.gh-idle .now-pill i,' +
    'html.gh-idle .live-badge i,html.gh-idle .dot,html.gh-idle .skeleton,html.gh-idle .vb-peer .dot,html.gh-idle .tile.connecting .mini' +
    '{animation-play-state:paused!important}';
  document.head.appendChild(st);
  let idleT = null;
  function setIdle(on) {
    if (state.idle === on) return;
    state.idle = on;
    document.documentElement.classList.toggle('gh-idle', on);
    kick();
  }
  function poke() { setIdle(false); clearTimeout(idleT); idleT = setTimeout(() => setIdle(true), 6000); }
  for (const ev of ['mousemove', 'pointerdown', 'keydown', 'wheel', 'touchstart']) addEventListener(ev, poke, { passive: true, capture: true });
  addEventListener('blur', () => { clearTimeout(idleT); idleT = setTimeout(() => setIdle(true), 1500); });
  addEventListener('focus', poke);
  poke();

  return {
    setParticles(on) { state.particles = on; if (!on) ctx.clearRect(0, 0, W, H); document.body.classList.toggle('no-fx', !on); kick(); },
    setTilt(on) { state.tilt = on; },
    pause(p) { state.paused = p; kick(); },
    fillRange,
  };
})();
