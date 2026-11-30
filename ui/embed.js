// GlassHub: a részek (GlassShare, GlassCam, GlassKey, GlassDownload) beágyazása a közös ablakba.
// Minden rész a saját oldalán fut (iframe), a Tauri hívásokat a főablakon keresztül, előtaggal küldi.
(function () {
  'use strict';
  const me = document.currentScript;
  const MOD = me.dataset.mod, PRE = me.dataset.pre;
  const P = window.parent !== window ? window.parent : null;
  if (P && P.__TAURI__) {
    const T = P.__TAURI__;
    // nyers bájtok (Uint8Array) a főablak saját típusává alakítva, különben a Tauri nem ismeri fel
    const raw = a => {
      if (!a || !ArrayBuffer.isView(a) || a instanceof P.Uint8Array) return a;
      const c = new P.Uint8Array(a.byteLength); c.set(new Uint8Array(a.buffer, a.byteOffset, a.byteLength)); return c;
    };
    const invoke = (cmd, args, opts) => T.core.invoke(cmd.startsWith('plugin:') ? cmd : PRE + cmd, raw(args), opts);
    window.__TAURI__ = Object.assign({}, T, { core: Object.assign({}, T.core, { invoke }) });
  }
  document.documentElement.classList.add('embedded', 'mod-' + MOD);

  // háttérben lévő rész: a requestAnimationFrame hívások várnak, amíg a fül újra aktív lesz
  // (a rejtett fülek animációs ciklusai különben folyamatosan képkockát rajzoltattak az egész ablakkal)
  let ghActive = true;
  const rafQ = new Map();
  let rafN = 0;
  const oRaf = window.requestAnimationFrame.bind(window), oCaf = window.cancelAnimationFrame.bind(window);
  window.requestAnimationFrame = cb => { if (ghActive) return oRaf(cb); rafN -= 1; rafQ.set(rafN, cb); return rafN; };
  window.cancelAnimationFrame = id => { if (id < 0) rafQ.delete(id); else oCaf(id); };
  function setActive(on) {
    ghActive = on;
    if (on && rafQ.size) { const q = [...rafQ.values()]; rafQ.clear(); q.forEach(cb => oRaf(cb)); }
  }
  const post = msg => { try { P && P.postMessage(Object.assign({ gh: 1, mod: MOD }, msg), '*'); } catch {} };

  // fontos ablakok (bejövő kapcsolat, jóváhagyás): a GlassHub erre a részre vált
  const ALERTS = ['#incomingModal', '#approveModal'];
  // az állapotjelző (pl. jelzőszerver) a GlassHub címsorában jelenik meg
  function watch() {
    const pill = document.querySelector('.titlebar .server-pill');
    if (pill) {
      const send = () => post({ type: 'pill', text: pill.textContent.trim(), cls: pill.className, title: pill.title || '' });
      new MutationObserver(send).observe(pill, { attributes: true, childList: true, subtree: true, characterData: true });
      send();
    }
    for (const sel of ALERTS) {
      const el = document.querySelector(sel);
      if (!el) continue;
      new MutationObserver(() => { if (!el.classList.contains('hidden')) post({ type: 'alert' }); }).observe(el, { attributes: true, attributeFilter: ['class'] });
    }
    // teljes képernyő (GlassShare néző): a GlassHub címsora eltűnik
    new MutationObserver(() => post({ type: 'fullscreen', on: document.body.classList.contains('fullscreen') })).observe(document.body, { attributes: true, attributeFilter: ['class'] });
    post({ type: 'ready' });
  }
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', watch); else watch();

  // a GlassHub üzenetei: aktív/háttérben (a háttérben lévő rész nem rajzol animációt)
  addEventListener('message', e => {
    const d = e.data || {};
    if (!d.gh || e.source !== P) return;
    if (d.type === 'active') { setActive(!!d.on); if (window.FX) FX.pause(!d.on || document.hidden); }
    if (d.type === 'fx' && window.FX) { FX.setParticles(!!d.on); }
    // címjegyzékből kapcsolódás: a GlassShare azonosító beírása és Kapcsolódás
    if (d.type === 'connect' && MOD === 'share') {
      const inp = document.getElementById('remoteId'), btn = document.getElementById('connectBtn');
      if (inp && btn) { inp.value = String(d.id).replace(/\D/g, '').replace(/(\d{3})(?=\d)/g, '$1 '); inp.dispatchEvent(new Event('input', { bubbles: true })); setTimeout(() => btn.click(), 150); }
    }
  });
})();
