// GlassHub Notes – közös, élő jegyzetek (Yjs + Tiptap), a GlassHub-ban és telefonon (szerver /notes)
import * as Y from 'yjs';
import * as awarenessProtocol from 'y-protocols/awareness';
import nacl from 'tweetnacl';
import qrcode from 'qrcode-generator';
import { Editor } from '@tiptap/core';
import StarterKit from '@tiptap/starter-kit';
import Collaboration from '@tiptap/extension-collaboration';
import CollaborationCaret from '@tiptap/extension-collaboration-caret';
import Highlight from '@tiptap/extension-highlight';
import TextAlign from '@tiptap/extension-text-align';
import { TextStyle, Color } from '@tiptap/extension-text-style';
import { TaskList, TaskItem } from '@tiptap/extension-list';
import { Placeholder, CharacterCount } from '@tiptap/extensions';

const $ = s => document.querySelector(s);
const $$ = s => [...document.querySelectorAll(s)];
const TAURI = window.__TAURI__;
const PHONE = !TAURI && /^\/notes/.test(location.pathname);
const DEFAULT_SERVER = 'wss://glassshare-signal.onrender.com';
const PUBLIC_PAGE = 'https://glassshare-signal.onrender.com/notes';
const COLORS = ['#7c5cff', '#22d3ee', '#f472b6', '#34d399', '#fbbf24', '#fb7185', '#a78bfa', '#38bdf8', '#f97316', '#e879f9'];
const TEXT_COLORS = [null, '#f1f2ff', '#fb7185', '#f97316', '#fbbf24', '#34d399', '#22d3ee', '#60a5fa', '#a78bfa', '#f472b6', '#9ca3af'];
const HL_COLORS = [null, 'rgba(251,191,36,.45)', 'rgba(52,211,153,.4)', 'rgba(34,211,238,.4)', 'rgba(124,92,255,.45)', 'rgba(244,114,182,.45)', 'rgba(251,113,133,.45)'];

/* ================= tárolás ================= */
const store = TAURI ? {
  get: key => TAURI.core.invoke('store_get', { key }),
  set: (key, value) => TAURI.core.invoke('store_set', { key, value }),
  del: key => TAURI.core.invoke('store_del', { key }),
  info: () => TAURI.core.invoke('info'),
  open: () => TAURI.core.invoke('open_dir'),
} : {
  get: async key => { try { return localStorage.getItem('gn.' + key); } catch { return null; } },
  set: async (key, value) => { localStorage.setItem('gn.' + key, value); },
  del: async key => { try { localStorage.removeItem('gn.' + key); } catch {} },
  info: async () => ({ hostname: PHONE ? 'Telefon' : 'Böngésző', dir: '' }),
  open: async () => {},
};

/* ================= segédek ================= */
const enc = new TextEncoder();
function b64(u8) { let s = ''; for (let i = 0; i < u8.length; i += 0x8000) s += String.fromCharCode.apply(null, u8.subarray(i, i + 0x8000)); return btoa(s); }
function unb64(s) { const b = atob(s); const u = new Uint8Array(b.length); for (let i = 0; i < b.length; i++) u[i] = b.charCodeAt(i); return u; }
const b64url = u8 => b64(u8).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
const unb64url = s => unb64(s.replace(/-/g, '+').replace(/_/g, '/') + '==='.slice((s.length + 3) % 4));
const randTok = () => b64url(nacl.randomBytes(24));
const tokenHash = t => b64url(nacl.hash(enc.encode(t)).subarray(0, 32));
const esc = s => String(s ?? '').replace(/[&<>"']/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c]);
const safeKey = id => 'doc_' + id;
function safeJSON(s) { try { return JSON.parse(s); } catch { return null; } }
function initials(n) { return String(n || '?').trim().split(/\s+/).map(w => w[0]).slice(0, 2).join('').toUpperCase() || '?'; }
function ago(t) {
  if (!t) return '';
  const s = (Date.now() - t) / 1000;
  if (s < 60) return 'most';
  if (s < 3600) return Math.floor(s / 60) + ' perce';
  if (s < 86400) return Math.floor(s / 3600) + ' órája';
  const d = new Date(t);
  return d.toLocaleDateString('hu-HU', { month: 'short', day: 'numeric' });
}
function toast(text, kind = '') {
  const t = document.createElement('div');
  t.className = 'toast ' + kind;
  t.innerHTML = '<i></i><span></span>';
  t.lastChild.textContent = text;
  $('#toasts').appendChild(t);
  setTimeout(() => { t.classList.add('out'); setTimeout(() => t.remove(), 400); }, 3800);
}
function openModal(el) { el.classList.remove('hidden', 'closing'); }
function closeModal(el) {
  if (!el || el.classList.contains('hidden')) return;
  el.classList.add('closing');
  setTimeout(() => { el.classList.add('hidden'); el.classList.remove('closing'); }, 300);
}
$$('[data-close]').forEach(b => b.addEventListener('click', () => closeModal(b.closest('.modal'))));
$$('.modal').forEach(m => m.addEventListener('pointerdown', e => { if (e.target === m) closeModal(m); }));
function confirmBox(title, text, yes = 'Igen') {
  return new Promise(res => {
    const m = $('#confirmModal');
    $('#cfTitle').textContent = title; $('#cfText').textContent = text; $('#cfYes').textContent = yes;
    const done = v => { closeModal(m); res(v); };
    $('#cfYes').onclick = () => done(true); $('#cfNo').onclick = () => done(false);
    openModal(m);
  });
}
async function copyText(text, html, msg) {
  try {
    if (html && window.ClipboardItem) {
      await navigator.clipboard.write([new ClipboardItem({ 'text/html': new Blob([html], { type: 'text/html' }), 'text/plain': new Blob([text], { type: 'text/plain' }) })]);
    } else await navigator.clipboard.writeText(text);
    toast(msg || 'Vágólapra másolva', 'ok');
  } catch {
    // tartalék: rejtett szövegmező
    const ta = document.createElement('textarea'); ta.value = text; ta.style.cssText = 'position:fixed;opacity:0'; document.body.appendChild(ta); ta.select();
    try { document.execCommand('copy'); toast(msg || 'Vágólapra másolva', 'ok'); } catch { toast('Nem sikerült másolni', 'bad'); }
    ta.remove();
  }
}

/* ================= saját adatok ================= */
let ME = null;      // { name, color, sk, pk }
let INDEX = [];     // [{ id, token, role, acl:{body,sig}, title, updated, pinned, revoked, invites:[{code,token,h,created}] }]
let INFO = {};
let saveIndexT = 0;
function saveIndex() { clearTimeout(saveIndexT); saveIndexT = setTimeout(() => store.set('index', JSON.stringify(INDEX)).catch(e => toast('Mentés sikertelen: ' + e, 'bad')), 250); }
function saveMe() { store.set('me', JSON.stringify(ME)).catch(() => {}); }
function ownerKeys() {
  if (!ME.sk) { const kp = nacl.sign.keyPair(); ME.sk = b64(kp.secretKey); ME.pk = b64url(kp.publicKey); saveMe(); }
  return { sk: unb64(ME.sk), pk: ME.pk };
}

/* ================= aláírt taglista (ACL) ================= */
function aclBody(acl) { return safeJSON(acl?.body) || { v: 0, members: [] }; }
function verifyAcl(noteId, acl) {
  try {
    const pk = unb64url(noteId.split('.')[0]);
    const body = aclBody(acl);
    return body.note === noteId && nacl.sign.detached.verify(enc.encode(acl.body), unb64(acl.sig), pk) ? body : null;
  } catch { return null; }
}
function signAcl(body) {
  const { sk } = ownerKeys();
  const s = JSON.stringify(body);
  return { body: s, sig: b64(nacl.sign.detached(enc.encode(s), sk)) };
}
// új ACL verzió (csak a tulajdonos)
function updateAcl(entry, fn) {
  const body = aclBody(entry.acl);
  fn(body);
  body.v = (body.v || 0) + 1;
  entry.acl = signAcl(body);
  saveIndex();
  net.send({ t: 'n_acl', note: entry.id, acl: entry.acl });
  return body;
}

/* ================= dokumentumok ================= */
const docs = new Map(); // id → { doc, aw, joined, saveT }
function docText(doc) {
  const out = [];
  const walk = n => {
    if (n instanceof Y.XmlText) out.push(n.toString().replace(/<[^>]+>/g, ''));
    else if (n instanceof Y.XmlElement || n instanceof Y.XmlFragment) { n.toArray().forEach(walk); if (n instanceof Y.XmlElement) out.push(' '); }
  };
  walk(doc.getXmlFragment('default'));
  return out.join('').replace(/\s+/g, ' ').trim();
}
function openDoc(entry, stateB64) {
  if (docs.has(entry.id)) return docs.get(entry.id);
  const doc = new Y.Doc();
  if (stateB64) { try { Y.applyUpdate(doc, unb64(stateB64), 'load'); } catch (e) { console.warn(e); } }
  const aw = new awarenessProtocol.Awareness(doc);
  aw.setLocalState(null);
  const d = { doc, aw, joined: false, saveT: 0, preview: docText(doc) };
  docs.set(entry.id, d);
  doc.on('update', (u, origin) => {
    if (origin !== 'load') {
      clearTimeout(d.saveT);
      d.saveT = setTimeout(() => {
        store.set(safeKey(entry.id), b64(Y.encodeStateAsUpdate(doc))).catch(e => toast('Mentés sikertelen: ' + e, 'bad'));
        setStatus();
      }, 500);
      entry.updated = Date.now();
      d.preview = docText(doc);
      saveIndex();
      scheduleList();
      setStatus(true);
    }
    if (origin !== 'remote' && origin !== 'load' && d.joined) net.send({ t: 'n_up', note: entry.id, u: b64(u) });
  });
  doc.getMap('meta').observe(() => {
    const t = doc.getMap('meta').get('title') || '';
    if (entry.title !== t) { entry.title = t; saveIndex(); scheduleList(); }
    if (entry.id === ACTIVE && document.activeElement !== $('#title') && $('#title').value !== t) $('#title').value = t;
  });
  aw.on('update', ({ added, updated, removed }, origin) => {
    if (origin === 'remote' || !d.joined) return;
    const mine = [...added, ...updated, ...removed].filter(id => id === aw.clientID);
    if (mine.length) net.send({ t: 'n_aw', note: entry.id, u: b64(awarenessProtocol.encodeAwarenessUpdate(aw, mine)) });
  });
  aw.on('change', ({ added, removed }, origin) => {
    // új résztvevő: a saját állapotunkat elküldjük neki is
    if (origin === 'remote' && added.length && aw.getLocalState() && d.joined) net.send({ t: 'n_aw', note: entry.id, u: b64(awarenessProtocol.encodeAwarenessUpdate(aw, [aw.clientID])) });
    if (added.length || removed.length) { if (entry.id === ACTIVE) renderPresence(); scheduleList(); }
  });
  return d;
}
function peers(id) {
  const d = docs.get(id); if (!d) return [];
  const out = [];
  d.aw.getStates().forEach((s, cid) => { if (cid !== d.aw.clientID && s && s.user) out.push(s.user); });
  return out;
}

/* ================= hálózat ================= */
const net = (() => {
  let ws = null, retry = 0, timer = 0, wantOpen = true;
  const queue = [];
  function url() {
    if (PHONE && location.host) return (location.protocol === 'https:' ? 'wss://' : 'ws://') + location.host;
    return (ME?.server || DEFAULT_SERVER).trim();
  }
  function connect() {
    clearTimeout(timer);
    try { ws = new WebSocket(url()); } catch { schedule(); return; }
    setPill('busy', 'Kapcsolódás…');
    ws.onopen = () => {
      retry = 0;
      setPill('ok', 'Élő szinkron');
      for (const e of INDEX) if (!e.revoked) join(e);
      while (queue.length) ws.send(queue.shift());
    };
    ws.onmessage = ev => { const m = safeJSON(ev.data); if (m && m.t) onMessage(m); };
    ws.onclose = () => {
      for (const [, d] of docs) { d.joined = false; awarenessProtocol.removeAwarenessStates(d.aw, [...d.aw.getStates().keys()].filter(k => k !== d.aw.clientID), 'remote'); }
      setPill('bad', 'Offline – a változások helyben megmaradnak');
      setStatus();
      if (wantOpen) schedule();
    };
    ws.onerror = () => {};
  }
  function schedule() { clearTimeout(timer); timer = setTimeout(connect, Math.min(15000, 800 * 2 ** retry++)); }
  function send(m, queueIfClosed) {
    const s = JSON.stringify(m);
    if (ws && ws.readyState === 1) ws.send(s);
    else if (queueIfClosed) queue.push(s);
  }
  function join(e) { send({ t: 'n_join', note: e.id, token: e.token, acl: e.acl }); }
  function reconnect() { try { ws && ws.close(); } catch {} retry = 0; connect(); }
  addEventListener('online', () => { if (!ws || ws.readyState > 1) reconnect(); });
  document.addEventListener('visibilitychange', () => { if (!document.hidden && (!ws || ws.readyState > 1)) reconnect(); });
  return { connect, send, join, reconnect, get open() { return ws && ws.readyState === 1; } };
})();

const pendingRedeem = {};
function onMessage(m) {
  const entry = INDEX.find(e => e.id === m.note);
  const d = m.note ? docs.get(m.note) : null;
  switch (m.t) {
    case 'n_joined': {
      if (!entry || !d) return;
      // frissebb, érvényes taglista a szervertől
      const sb = verifyAcl(entry.id, m.acl), mine = aclBody(entry.acl);
      if (sb && sb.v > (mine.v || 0)) { entry.acl = m.acl; saveIndex(); }
      const tmp = new Y.Doc();
      for (const u of m.log || []) { try { const b = unb64(u); Y.applyUpdate(tmp, b); Y.applyUpdate(d.doc, b, 'remote'); } catch (e) { console.warn(e); } }
      d.joined = true;
      const diff = Y.encodeStateAsUpdate(d.doc, Y.encodeStateVector(tmp));
      if (diff.length > 2) net.send({ t: 'n_up', note: entry.id, u: b64(diff) });
      if ((m.log || []).length > 40 && m.seq > 0) net.send({ t: 'n_compact', note: entry.id, upto: m.seq, u: b64(Y.encodeStateAsUpdate(d.doc)) });
      if (d.aw.getLocalState()) net.send({ t: 'n_aw', note: entry.id, u: b64(awarenessProtocol.encodeAwarenessUpdate(d.aw, [d.aw.clientID])) });
      // a még fel nem használt meghívókat újra bejelentjük (a szerver újraindulhatott)
      if (entry.role === 'owner') {
        const members = new Set(aclBody(entry.acl).members.map(x => x.h));
        entry.invites = (entry.invites || []).filter(i => members.has(i.h) && Date.now() - i.created < 30 * 864e5);
        for (const i of entry.invites) net.send({ t: 'n_invite', note: entry.id, token: i.token, code: i.code });
      }
      setStatus();
      if (entry.id === ACTIVE) renderShare();
      break;
    }
    case 'n_up':
      if (d) try { Y.applyUpdate(d.doc, unb64(m.u), 'remote'); } catch (e) { console.warn(e); }
      break;
    case 'n_aw':
      if (d) try { awarenessProtocol.applyAwarenessUpdate(d.aw, unb64(m.u), 'remote'); } catch (e) { console.warn(e); }
      break;
    case 'n_compact_req':
      if (d && d.joined) net.send({ t: 'n_compact', note: m.note, upto: m.seq, u: b64(Y.encodeStateAsUpdate(d.doc)) });
      break;
    case 'n_acl': {
      if (!entry) return;
      const sb = verifyAcl(entry.id, m.acl);
      if (sb && sb.v > (aclBody(entry.acl).v || 0)) { entry.acl = m.acl; saveIndex(); if (entry.id === ACTIVE) renderShare(); scheduleList(); }
      break;
    }
    case 'n_err': {
      if (m.code === 'badcode') { joinBusy(false); toast('Ismeretlen vagy már felhasznált meghívókód', 'bad'); return; }
      if (!entry) return;
      if (m.code === 'revoked') {
        const sb = m.acl && verifyAcl(entry.id, m.acl);
        if (!sb || sb.v < (aclBody(entry.acl).v || 0)) return; // hamis vagy régi taglista: nem fogadjuk el
        entry.acl = m.acl;
        if (d) { d.joined = false; d.aw.setLocalState(null); awarenessProtocol.removeAwarenessStates(d.aw, [...d.aw.getStates().keys()].filter(k => k !== d.aw.clientID), 'remote'); }
        if (!entry.revoked) {
          entry.revoked = true;
          saveIndex();
          toast(`„${entry.title || 'Névtelen jegyzet'}” – a hozzáférésedet visszavonták`, 'bad');
        }
        if (entry.id === ACTIVE) applyEditable();
        scheduleList();
      } else if (m.code === 'noinvite') toast('A meghívó nem jött létre, próbáld újra', 'bad');
      break;
    }
    case 'n_invited': {
      if (!entry) return;
      const i = (entry.invites || []).find(x => x.h === m.h);
      if (i) { i.code = m.code; saveIndex(); }
      if (entry.id === ACTIVE && SHOW_INVITE === m.h) showInvite(m.code);
      break;
    }
    case 'n_accepted': {
      if (!entry || entry.role !== 'owner') return;
      const name = (m.name || '').trim() || 'Meghívott';
      entry.invites = (entry.invites || []).filter(i => i.h !== m.h);
      updateAcl(entry, b => { const x = b.members.find(x => x.h === m.h); if (x) { x.name = name; x.pending = false; x.joined = Date.now(); } });
      toast(`${name} elfogadta a meghívót`, 'ok');
      if (entry.id === ACTIVE) { renderShare(); if (SHOW_INVITE === m.h) { SHOW_INVITE = null; $('#inviteOut').classList.add('hidden'); } }
      break;
    }
    case 'n_redeemed': {
      const body = verifyAcl(m.note, m.acl);
      if (!body) { joinBusy(false); toast('A meghívó érvénytelen', 'bad'); return; }
      // GlassSplitter projekt kódja (azonosító: <kulcs>.sp<12 karakter>) – az a Splitter fülön használható
      if (/^[A-Za-z0-9_-]{43}\.sp[A-Za-z0-9_-]{12}$/.test(m.note)) { joinBusy(false); toast('Ez egy GlassSplitter projekt kódja – a Splitter fülön írd be', 'bad'); return; }
      joinBusy(false);
      closeModal($('#joinModal'));
      let e = INDEX.find(x => x.id === m.note);
      if (e) { e.token = m.token; e.acl = m.acl; e.revoked = false; }
      else { e = { id: m.note, token: m.token, role: 'edit', acl: m.acl, title: '', updated: Date.now(), pinned: false, revoked: false, invites: [] }; INDEX.push(e); }
      saveIndex();
      openDoc(e, null);
      net.join(e);
      select(e.id);
      toast('Csatlakoztál a jegyzethez', 'ok');
      break;
    }
  }
}

/* ================= állapotjelzők ================= */
function setPill(kind, text) {
  const p = $('#syncPill');
  p.className = 'server-pill ' + kind;
  p.querySelector('span').textContent = text;
}
function setStatus(saving) {
  const st = $('#edStatus'); if (!st) return;
  const e = INDEX.find(x => x.id === ACTIVE), d = docs.get(ACTIVE);
  let cls = '', txt = 'Mentve az eszközön';
  if (e?.revoked) { cls = 'bad'; txt = 'Csak olvasható – a hozzáférést visszavonták'; }
  else if (saving) { cls = 'busy'; txt = 'Mentés…'; }
  else if (d?.joined) { cls = 'ok'; txt = 'Élő szinkron'; }
  else if (net.open) { cls = 'busy'; txt = 'Szinkronizálás…'; }
  else { cls = 'bad'; txt = 'Offline – helyben mentve'; }
  st.className = 'ed-status ' + cls;
  st.querySelector('b').textContent = txt;
}

/* ================= jegyzetlista ================= */
let ACTIVE = null, listT = 0;
function scheduleList() { clearTimeout(listT); listT = setTimeout(renderList, 120); }
function renderList() {
  const q = $('#search').value.trim().toLowerCase();
  const items = INDEX.filter(e => !q || (e.title || '').toLowerCase().includes(q) || (docs.get(e.id)?.preview || '').toLowerCase().includes(q))
    .sort((a, b) => (b.pinned - a.pinned) || (b.updated || 0) - (a.updated || 0));
  const box = $('#noteItems');
  if (!INDEX.length) { box.innerHTML = `<div class="nl-empty">Még nincs jegyzeted.<br>Kezdj egy újat, vagy csatlakozz egy meghívóval.</div>`; return; }
  if (!items.length) { box.innerHTML = `<div class="nl-empty">Nincs találat.</div>`; return; }
  box.innerHTML = items.map((e, i) => {
    const d = docs.get(e.id), members = aclBody(e.acl).members || [], live = peers(e.id);
    const tags = [];
    if (e.pinned) tags.push('<span class="tag">Kitűzve</span>');
    if (e.revoked) tags.push('<span class="tag bad">Visszavonva</span>');
    else if (e.role !== 'owner') tags.push('<span class="tag">Megosztva veled</span>');
    else if (members.filter(m => !m.pending).length > 1) tags.push(`<span class="tag">${members.filter(m => !m.pending).length} tag</span>`);
    return `<button class="nl-item ${e.id === ACTIVE ? 'active' : ''}" data-id="${esc(e.id)}" style="--d:${(i * 0.03).toFixed(2)}s">
      <div class="nl-top"><b>${esc(e.title || 'Névtelen jegyzet')}</b>${live.length ? `<span class="live" title="${esc(live.map(u => u.name).join(', '))}"><i></i>${live.length}</span>` : ''}</div>
      <small>${esc((d?.preview || '').slice(0, 90) || 'Üres jegyzet')}</small>
      <div class="nl-meta">${tags.join('')}<span class="grow"></span><span>${ago(e.updated)}</span></div>
    </button>`;
  }).join('');
  box.querySelectorAll('.nl-item').forEach(b => b.onclick = () => select(b.dataset.id));
}
$('#search').oninput = scheduleList;
setInterval(scheduleList, 60000);

/* ================= szerkesztő ================= */
let editor = null;
function select(id) {
  const e = INDEX.find(x => x.id === id);
  if (!e) return;
  if (ACTIVE && ACTIVE !== id) { const pd = docs.get(ACTIVE); if (pd) pd.aw.setLocalState(null); }
  ACTIVE = id;
  try { localStorage.setItem('gn.active', id); } catch {}
  const d = openDoc(e, null);
  if (editor) { editor.destroy(); editor = null; }
  $('#editor').innerHTML = '';
  $('#edEmpty').classList.add('hidden');
  $('#edMain').classList.remove('hidden');
  document.body.classList.add('editing');
  $('#title').value = d.doc.getMap('meta').get('title') || '';
  // (a setLocalStateField null állapotnál nem csinál semmit, ezért teljes állapotot adunk)
  d.aw.setLocalState({ user: { name: ME.name, color: ME.color } });
  editor = new Editor({
    element: $('#editor'),
    extensions: [
      StarterKit.configure({ undoRedo: false, link: { openOnClick: false, autolink: true, HTMLAttributes: { rel: 'noopener noreferrer', target: '_blank' } } }),
      TextStyle, Color,
      Highlight.configure({ multicolor: true }),
      TextAlign.configure({ types: ['heading', 'paragraph'] }),
      TaskList, TaskItem.configure({ nested: true }),
      Placeholder.configure({ placeholder: 'Kezdj el írni… (a többiek élőben látják)' }),
      CharacterCount,
      Collaboration.configure({ document: d.doc, field: 'default' }),
      CollaborationCaret.configure({ provider: { awareness: d.aw }, user: { name: ME.name, color: ME.color } }),
    ],
    editable: !e.revoked,
    onTransaction: () => updateToolbar(),
    onSelectionUpdate: () => updateToolbar(),
  });
  updateToolbar();
  renderPresence();
  applyEditable();
  setStatus();
  renderList();
  if (!d.preview && !e.title && !e.revoked && !PHONE) setTimeout(() => $('#title').focus(), 50);
}
function applyEditable() {
  const e = INDEX.find(x => x.id === ACTIVE); if (!e) return;
  const ro = !!e.revoked;
  editor?.setEditable(!ro);
  $('#title').readOnly = ro;
  $('#toolbar').classList.toggle('disabled', ro);
  $('#edRole').textContent = e.role === 'owner' ? '' : (ro ? '' : 'Megosztva veled');
  setStatus();
}
$('#title').oninput = () => {
  const d = docs.get(ACTIVE); if (!d) return;
  d.doc.getMap('meta').set('title', $('#title').value);
};
$('#title').onkeydown = e => { if (e.key === 'Enter') { e.preventDefault(); editor?.commands.focus('start'); } };
$('#backBtn').onclick = () => document.body.classList.remove('editing');

function renderPresence() {
  const list = peers(ACTIVE);
  $('#presence').innerHTML = list.slice(0, 5).map(u => `<span class="pav" style="--c:${esc(u.color)}" title="${esc(u.name)} – itt van most">${esc(initials(u.name))}</span>`).join('') + (list.length > 5 ? `<span class="pav more">+${list.length - 5}</span>` : '');
}

/* ---------- eszköztár ---------- */
const CMDS = {
  undo: c => c.undo(), redo: c => c.redo(),
  bold: c => c.toggleBold(), italic: c => c.toggleItalic(), underline: c => c.toggleUnderline(), strike: c => c.toggleStrike(), code: c => c.toggleCode(),
  bulletList: c => c.toggleBulletList(), orderedList: c => c.toggleOrderedList(), taskList: c => c.toggleTaskList(), blockquote: c => c.toggleBlockquote(),
  left: c => c.setTextAlign('left'), center: c => c.setTextAlign('center'), right: c => c.setTextAlign('right'),
  hr: c => c.setHorizontalRule(), clear: c => c.unsetAllMarks().clearNodes(),
};
$$('#toolbar [data-c]').forEach(b => {
  b.onmousedown = e => e.preventDefault();
  b.onclick = () => {
    if (!editor) return;
    if (b.dataset.c === 'link') return openLink();
    CMDS[b.dataset.c](editor.chain().focus()).run();
  };
});
$('#blockType').onchange = () => {
  const v = $('#blockType').value, c = editor.chain().focus();
  if (v === 'p') c.setParagraph().run();
  else if (v === 'code') c.toggleCodeBlock().run();
  else c.toggleHeading({ level: +v[1] }).run();
};
function updateToolbar() {
  if (!editor) return;
  const is = (n, a) => editor.isActive(n, a);
  const map = { bold: is('bold'), italic: is('italic'), underline: is('underline'), strike: is('strike'), code: is('code'), bulletList: is('bulletList'), orderedList: is('orderedList'), taskList: is('taskList'), blockquote: is('blockquote'), link: is('link'),
    left: is({ textAlign: 'left' }), center: is({ textAlign: 'center' }), right: is({ textAlign: 'right' }) };
  $$('#toolbar [data-c]').forEach(b => b.classList.toggle('on', !!map[b.dataset.c]));
  $('#blockType').value = is('heading', { level: 1 }) ? 'h1' : is('heading', { level: 2 }) ? 'h2' : is('heading', { level: 3 }) ? 'h3' : is('codeBlock') ? 'code' : 'p';
  $('#colorBar').style.background = editor.getAttributes('textStyle').color || 'linear-gradient(90deg,#7c5cff,#22d3ee)';
  const words = editor.storage.characterCount?.words?.() ?? 0;
  $('#edCount').textContent = `${words} szó · ${editor.storage.characterCount?.characters?.() ?? 0} karakter`;
}
// színválasztók
function buildPop(id, colors, apply) {
  const p = $('#pop-' + id);
  document.body.appendChild(p); // a kártya transzformja/overflow-ja ne vágja le
  p.innerHTML = colors.map(c => `<button data-v="${c || ''}" class="${c ? '' : 'none'}" style="--c:${c || 'transparent'}" title="${c ? '' : 'Nincs'}"></button>`).join('');
  p.querySelectorAll('button').forEach(b => { b.onmousedown = e => e.preventDefault(); b.onclick = () => { apply(b.dataset.v || null); p.classList.add('hidden'); }; });
}
buildPop('color', TEXT_COLORS, v => v ? editor.chain().focus().setColor(v).run() : editor.chain().focus().unsetColor().run());
buildPop('hl', HL_COLORS, v => v ? editor.chain().focus().setHighlight({ color: v }).run() : editor.chain().focus().unsetHighlight().run());
$$('[data-pop]').forEach(b => {
  b.onmousedown = e => e.preventDefault();
  b.onclick = e => { e.stopPropagation(); const p = $('#pop-' + b.dataset.pop); const was = p.classList.contains('hidden'); $$('.pop').forEach(x => x.classList.add('hidden')); if (was) { const r = b.getBoundingClientRect(); p.style.left = Math.min(r.left, innerWidth - 220) + 'px'; p.style.top = r.bottom + 'px'; p.classList.remove('hidden'); } };
});
document.addEventListener('click', e => {
  if (!e.target.closest('.pop')) $$('.pop').forEach(x => x.classList.add('hidden'));
  if (!e.target.closest('.menu-wrap')) $('#moreMenu').classList.add('hidden');
});
// hivatkozás
function openLink() {
  $('#linkUrl').value = editor.getAttributes('link').href || '';
  openModal($('#linkModal'));
  setTimeout(() => $('#linkUrl').focus(), 80);
}
$('#linkSave').onclick = () => {
  let u = $('#linkUrl').value.trim();
  if (u && !/^[a-z]+:/i.test(u)) u = 'https://' + u;
  if (u) editor.chain().focus().extendMarkRange('link').setLink({ href: u }).run();
  else editor.chain().focus().extendMarkRange('link').unsetLink().run();
  closeModal($('#linkModal'));
};
$('#linkUrl').onkeydown = e => { if (e.key === 'Enter') $('#linkSave').click(); };
$('#linkRemove').onclick = () => { editor.chain().focus().extendMarkRange('link').unsetLink().run(); closeModal($('#linkModal')); };

/* ---------- másolás, menü ---------- */
function noteHTML() {
  const t = $('#title').value.trim();
  return (t ? `<h1>${esc(t)}</h1>` : '') + editor.getHTML();
}
function noteText() {
  const t = $('#title').value.trim();
  return (t ? t + '\n\n' : '') + editor.getText({ blockSeparator: '\n' });
}
function toMarkdown() {
  const lines = [];
  const t = $('#title').value.trim(); if (t) lines.push('# ' + t, '');
  const inline = n => (n.content || []).map(c => {
    if (c.type === 'hardBreak') return '  \n';
    let s = c.text || '';
    for (const m of c.marks || []) {
      if (m.type === 'bold') s = `**${s}**`; else if (m.type === 'italic') s = `*${s}*`; else if (m.type === 'strike') s = `~~${s}~~`;
      else if (m.type === 'code') s = '`' + s + '`'; else if (m.type === 'link') s = `[${s}](${m.attrs.href})`;
    }
    return s;
  }).join('');
  const block = (n, pre = '') => {
    switch (n.type) {
      case 'heading': lines.push(pre + '#'.repeat(n.attrs.level) + ' ' + inline(n), ''); break;
      case 'paragraph': lines.push(pre + inline(n)); if (!pre) lines.push(''); break;
      case 'blockquote': (n.content || []).forEach(c => block(c, pre + '> ')); lines.push(''); break;
      case 'codeBlock': lines.push('```', (n.content || []).map(c => c.text).join(''), '```', ''); break;
      case 'horizontalRule': lines.push('---', ''); break;
      case 'bulletList': case 'orderedList': case 'taskList':
        (n.content || []).forEach((li, i) => {
          const mark = n.type === 'orderedList' ? `${i + 1}. ` : n.type === 'taskList' ? `- [${li.attrs.checked ? 'x' : ' '}] ` : '- ';
          (li.content || []).forEach((c, j) => { if (c.type === 'paragraph') lines.push(pre + (j ? '   ' : mark) + inline(c)); else block(c, pre + '   '); });
        });
        if (!pre) lines.push('');
        break;
    }
  };
  (editor.getJSON().content || []).forEach(n => block(n));
  return lines.join('\n').replace(/\n{3,}/g, '\n\n').trim() + '\n';
}
$('#copyBtn').onclick = () => editor && copyText(noteText(), noteHTML(), 'A jegyzet a vágólapon (formázással)');
$('#moreBtn').onclick = e => { e.stopPropagation(); const e2 = INDEX.find(x => x.id === ACTIVE); $('#moreMenu [data-m=pin]').textContent = e2?.pinned ? 'Kitűzés megszüntetése' : 'Kitűzés a lista tetejére'; $('#moreMenu [data-m=delete]').textContent = e2?.role === 'owner' ? 'Törlés (mindenkinél)' : 'Eltávolítás a listámról'; $('#moreMenu').classList.toggle('hidden'); };
$$('#moreMenu [data-m]').forEach(b => b.onclick = async () => {
  $('#moreMenu').classList.add('hidden');
  const e = INDEX.find(x => x.id === ACTIVE); if (!e || !editor) return;
  const m = b.dataset.m;
  if (m === 'copytext') copyText(noteText(), null, 'Szöveg a vágólapon');
  else if (m === 'copymd') copyText(toMarkdown(), null, 'Markdown a vágólapon');
  else if (m === 'pin') { e.pinned = !e.pinned; saveIndex(); renderList(); }
  else if (m === 'download') {
    const html = `<!doctype html><meta charset="utf-8"><title>${esc(e.title || 'Jegyzet')}</title><body style="font-family:system-ui;max-width:780px;margin:40px auto;line-height:1.6">${noteHTML()}</body>`;
    const a = document.createElement('a'); a.href = URL.createObjectURL(new Blob([html], { type: 'text/html' })); a.download = (e.title || 'jegyzet').replace(/[\\/:*?"<>|]+/g, '_') + '.html'; a.click();
    setTimeout(() => URL.revokeObjectURL(a.href), 4000);
  } else if (m === 'delete') deleteNote(e);
});
async function deleteNote(e) {
  const owner = e.role === 'owner';
  const ok = await confirmBox(owner ? 'Jegyzet törlése' : 'Eltávolítás',
    owner ? 'A jegyzet törlődik erről az eszközről, és mindenki más elveszíti hozzá a jogot. Ez nem vonható vissza.' : 'A jegyzet lekerül a listádról és erről az eszközről. Újra csak új meghívóval csatlakozhatsz.',
    owner ? 'Törlés' : 'Eltávolítás');
  if (!ok) return;
  if (owner) updateAcl(e, b => { b.members = []; b.deleted = true; });
  else net.send({ t: 'n_leave', note: e.id });
  const d = docs.get(e.id);
  if (d) { d.aw.setLocalState(null); d.doc.destroy(); docs.delete(e.id); }
  INDEX = INDEX.filter(x => x !== e);
  saveIndex();
  store.del(safeKey(e.id)).catch(() => {});
  if (ACTIVE === e.id) {
    ACTIVE = null; editor?.destroy(); editor = null;
    $('#edMain').classList.add('hidden'); $('#edEmpty').classList.remove('hidden'); document.body.classList.remove('editing');
  }
  renderList();
  toast(owner ? 'Jegyzet törölve' : 'Eltávolítva', 'ok');
}

/* ================= új jegyzet ================= */
function newNote() {
  const { pk } = ownerKeys();
  const id = pk + '.' + b64url(nacl.randomBytes(9));
  const token = randTok();
  const e = { id, token, role: 'owner', title: '', updated: Date.now(), pinned: false, revoked: false, invites: [],
    acl: signAcl({ note: id, v: 1, members: [{ h: tokenHash(token), role: 'owner', name: ME.name, added: Date.now() }] }) };
  INDEX.push(e);
  saveIndex();
  openDoc(e, null);
  net.join(e);
  select(id);
  document.querySelector('.nav-btn[data-view=notes]').click();
}
$('#newBtn').onclick = newNote;
$('#newBtn2').onclick = newNote;

/* ================= megosztás ================= */
let SHOW_INVITE = null;
$('#shareBtn').onclick = () => { SHOW_INVITE = null; $('#inviteOut').classList.add('hidden'); renderShare(); openModal($('#shareModal')); };
function renderShare() {
  const e = INDEX.find(x => x.id === ACTIVE); if (!e) return;
  const owner = e.role === 'owner';
  $('#inviteBox').classList.toggle('hidden', !owner || e.revoked);
  $('#notOwner').classList.toggle('hidden', owner);
  const body = aclBody(e.acl);
  const myH = tokenHash(e.token);
  const live = new Set(peers(e.id).map(u => u.name));
  $('#members').innerHTML = (body.members || []).map(m => `
    <div class="member">
      <span class="pav" style="--c:${m.role === 'owner' ? '#7c5cff' : '#22d3ee'}">${esc(initials(m.name))}</span>
      <div class="mm"><b>${esc(m.name || 'Névtelen')}${m.h === myH ? ' (te)' : ''}</b><small>${m.role === 'owner' ? 'Tulajdonos' : m.pending ? 'Meghívó elküldve, még nem fogadta el' : 'Szerkesztheti'}${live.has(m.name) ? ' · <span class="on">itt van most</span>' : ''}</small></div>
      ${owner && m.role !== 'owner' ? `<button class="btn ghost danger-text" data-revoke="${esc(m.h)}">${m.pending ? 'Meghívó törlése' : 'Jog elvétele'}</button>` : ''}
    </div>`).join('') || '<p class="hint">Még nincs tag.</p>';
  $('#members').querySelectorAll('[data-revoke]').forEach(b => b.onclick = async () => {
    const m = body.members.find(x => x.h === b.dataset.revoke);
    if (!m.pending && !await confirmBox('Jog elvétele', `${m.name} azonnal elveszíti a hozzáférést ehhez a jegyzethez. Ami már az ő eszközén van, azt nem lehet törölni.`, 'Jog elvétele')) return;
    updateAcl(e, b2 => { b2.members = b2.members.filter(x => x.h !== m.h); });
    e.invites = (e.invites || []).filter(i => i.h !== m.h);
    saveIndex();
    if (SHOW_INVITE === m.h) { SHOW_INVITE = null; $('#inviteOut').classList.add('hidden'); }
    renderShare(); scheduleList();
    toast(m.pending ? 'Meghívó törölve' : `${m.name} jogát elvetted`, 'ok');
  });
}
$('#mkInvite').onclick = () => {
  const e = INDEX.find(x => x.id === ACTIVE); if (!e || e.role !== 'owner') return;
  if (!net.open) { toast('Most nincs kapcsolat a szerverrel – a meghívóhoz internet kell', 'bad'); return; }
  const token = randTok(), h = tokenHash(token);
  updateAcl(e, b => { b.members.push({ h, role: 'edit', name: 'Meghívott', pending: true, added: Date.now() }); });
  (e.invites ||= []).push({ token, h, code: null, created: Date.now() });
  saveIndex();
  SHOW_INVITE = h;
  net.send({ t: 'n_invite', note: e.id, token });
  $('#invCode').textContent = '…';
  $('#qr').innerHTML = '';
  $('#inviteOut').classList.remove('hidden');
  renderShare();
};
let INV_LINK = '';
function showInvite(code) {
  INV_LINK = `${PHONE && location.host ? location.origin + location.pathname : PUBLIC_PAGE}#join=${code}`;
  $('#invCode').textContent = code;
  const qr = qrcode(0, 'M');
  qr.addData(INV_LINK);
  qr.make();
  $('#qr').innerHTML = qr.createSvgTag({ cellSize: 5, margin: 2, scalable: true });
}
$('#copyCode').onclick = () => copyText($('#invCode').textContent, null, 'Meghívókód a vágólapon');
$('#copyLink').onclick = () => INV_LINK && copyText(INV_LINK, null, 'Meghívó link a vágólapon');

/* ================= csatlakozás kóddal ================= */
function openJoin(code) {
  $('#joinCode').value = code || '';
  $('#joinName').value = ME.name || '';
  openModal($('#joinModal'));
  setTimeout(() => (code ? $('#joinName') : $('#joinCode')).focus(), 80);
}
$('#joinBtn').onclick = () => openJoin();
$('#joinBtn2').onclick = () => openJoin();
$('#joinCode').oninput = e => {
  const v = e.target.value.toUpperCase().replace(/[^A-Z0-9]/g, '').slice(0, 8);
  e.target.value = v.length > 4 ? v.slice(0, 4) + '-' + v.slice(4) : v;
};
function joinBusy(on) { $('#joinGo').disabled = on; $('#joinGo .btn-label').textContent = on ? 'Csatlakozás…' : 'Csatlakozás'; }
$('#joinGo').onclick = () => {
  const code = $('#joinCode').value.replace(/[^A-Z0-9]/g, '');
  const name = $('#joinName').value.trim();
  if (code.length !== 8) { toast('A kód 8 karakter (pl. ABCD-EFGH)', 'bad'); return; }
  if (!name) { toast('Add meg a neved', 'bad'); return; }
  if (name !== ME.name) { ME.name = name; saveMe(); $('#setName').value = name; }
  joinBusy(true);
  net.send({ t: 'n_redeem', code, name }, true);
  setTimeout(() => { if ($('#joinGo').disabled) { joinBusy(false); if (!net.open) toast('Nincs kapcsolat a szerverrel, próbáld újra kicsit később', 'bad'); } }, 20000);
};
$('#joinName').onkeydown = e => { if (e.key === 'Enter') $('#joinGo').click(); };
$('#joinCode').onkeydown = e => { if (e.key === 'Enter') $('#joinName').focus(); };

/* ================= beállítások ================= */
function bindSettings() {
  $('#setName').value = ME.name;
  $('#setName').onchange = () => {
    ME.name = $('#setName').value.trim() || ME.name; $('#setName').value = ME.name; saveMe();
    const d = docs.get(ACTIVE); if (d && editor) { editor.commands.updateUser?.({ name: ME.name, color: ME.color }); d.aw.setLocalStateField('user', { name: ME.name, color: ME.color }); }
    // a saját nevünk a taglistákban (ahol tulajdonosok vagyunk)
    for (const e of INDEX) if (e.role === 'owner' && !e.revoked) { const h = tokenHash(e.token); const m = aclBody(e.acl).members.find(x => x.h === h); if (m && m.name !== ME.name) updateAcl(e, b => { const x = b.members.find(x => x.h === h); if (x) x.name = ME.name; }); }
  };
  const sw = $('#setColor');
  sw.innerHTML = COLORS.map(c => `<button style="--c:${c}" data-c="${c}"></button>`).join('');
  const mark = () => sw.querySelectorAll('button').forEach(b => b.classList.toggle('on', b.dataset.c === ME.color));
  mark();
  sw.querySelectorAll('button').forEach(b => b.onclick = () => {
    ME.color = b.dataset.c; saveMe(); mark();
    const d = docs.get(ACTIVE); if (d && editor) { editor.commands.updateUser?.({ name: ME.name, color: ME.color }); d.aw.setLocalStateField('user', { name: ME.name, color: ME.color }); }
  });
  $('#setServer').value = ME.server || '';
  $('#setServer').onchange = () => { ME.server = $('#setServer').value.trim(); saveMe(); net.reconnect(); };
  if (PHONE) $('#setServer').closest('article').querySelector('.field').classList.add('hidden');
  if (INFO.dir) { $('#notesDir').textContent = INFO.dir; $('#notesDir').title = INFO.dir; $('#openDir').onclick = () => store.open().catch(e => toast(String(e), 'bad')); }
  else $('#dirField').classList.add('hidden');
  $('#about').textContent = `GlassHub Notes · Yjs élő szinkron · ${PHONE ? 'telefonos nézet' : 'asztali'}`;
}

/* ================= navigáció ================= */
$$('.nav-btn').forEach((b, i) => b.onclick = () => {
  $$('.nav-btn').forEach(x => x.classList.toggle('active', x === b));
  $('.nav-indicator').style.transform = `translateY(${i * 60}px)`;
  $$('.view').forEach(v => v.classList.toggle('active', v.id === 'view-' + b.dataset.view));
});

/* ================= billentyűk ================= */
addEventListener('keydown', e => {
  if ((e.ctrlKey || e.metaKey) && e.altKey && e.key.toLowerCase() === 'n') { e.preventDefault(); newNote(); }
  if (e.key === 'Escape') $$('.modal:not(.hidden)').forEach(closeModal);
});

/* ================= indulás ================= */
(async () => {
  if (PHONE) document.body.classList.add('phone');
  try { INFO = await store.info(); } catch {}
  ME = safeJSON(await store.get('me').catch(() => null)) || {};
  if (!ME.name) ME.name = INFO.hostname || (PHONE ? 'Telefon' : 'Én');
  if (!ME.color) ME.color = COLORS[Math.floor(Math.random() * COLORS.length)];
  saveMe();
  INDEX = safeJSON(await store.get('index').catch(() => null)) || [];
  for (const e of INDEX) {
    let st = null;
    try { st = await store.get(safeKey(e.id)); } catch {}
    openDoc(e, st);
  }
  bindSettings();
  renderList();
  net.connect();
  // meghívó link: …/notes#join=ABCD-EFGH
  const m = /join=([A-Za-z0-9-]{8,9})/.exec(location.hash);
  if (m) { history.replaceState(null, '', location.pathname); openJoin(m[1].toUpperCase().replace(/^(\w{4})-?(\w{4})$/, '$1-$2')); }
  else {
    let last = null; try { last = localStorage.getItem('gn.active'); } catch {}
    if (last && INDEX.some(e => e.id === last) && !PHONE) select(last);
  }
})();
