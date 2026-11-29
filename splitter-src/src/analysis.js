// GlassHub Splitter – hangnem- és tempófelismerés (tiszta JS, Web Workerben és Node-ban is fut)
//
// Tempó: spektrális fluxus alapú ütésgörbe → autokorreláció (harmonikus súlyozással) → finomítás
//        fázisillesztéses fésűszűrővel 0,01 BPM lépésben. Ha van dobsáv, abból dolgozunk (sokkal tisztább).
// Hangnem: logaritmikus frekvenciájú kromagram a dob nélküli sávokból (külön a basszusból is, mert az
//        a legerősebben jelzi az alaphangot) → korreláció több kutatott hangnemprofillal (Krumhansl–Kessler,
//        Temperley, Shaath/EDM) mind a 24 dúr/moll hangnemre.

/* ---------- FFT (valós bemenet, radix-2) ---------- */
function makeFFT(n) {
  const levels = Math.log2(n) | 0;
  if (1 << levels !== n) throw new Error('FFT méret 2 hatványa legyen');
  const cos = new Float64Array(n / 2), sin = new Float64Array(n / 2);
  for (let i = 0; i < n / 2; i++) { cos[i] = Math.cos(2 * Math.PI * i / n); sin[i] = Math.sin(2 * Math.PI * i / n); }
  const rev = new Uint32Array(n);
  for (let i = 0; i < n; i++) { let r = 0; for (let b = 0; b < levels; b++) r |= ((i >> b) & 1) << (levels - 1 - b); rev[i] = r; }
  const re = new Float64Array(n), im = new Float64Array(n);
  // bemenet: valós jel → kimenet: |X[k]| k = 0..n/2
  return function mag(input, out) {
    for (let i = 0; i < n; i++) { re[rev[i]] = input[i]; im[rev[i]] = 0; }
    for (let size = 2; size <= n; size <<= 1) {
      const half = size >> 1, step = n / size;
      for (let i = 0; i < n; i += size) {
        for (let j = 0, k = 0; j < half; j++, k += step) {
          const a = i + j, b = a + half;
          const tr = re[b] * cos[k] + im[b] * sin[k];
          const ti = -re[b] * sin[k] + im[b] * cos[k];
          re[b] = re[a] - tr; im[b] = im[a] - ti;
          re[a] += tr; im[a] += ti;
        }
      }
    }
    for (let k = 0; k <= n / 2; k++) out[k] = Math.hypot(re[k], im[k]);
    return out;
  };
}
const hann = n => { const w = new Float32Array(n); for (let i = 0; i < n; i++) w[i] = 0.5 - 0.5 * Math.cos(2 * Math.PI * i / n); return w; };

/** sztereó (L,R,L,R…) vagy mono → mono, és egész szorzós alulmintavételezés aluláteresztő szűréssel */
export function toMono(interleaved, channels = 2) {
  if (channels === 1) return interleaved;
  const n = interleaved.length / channels | 0, out = new Float32Array(n);
  for (let i = 0; i < n; i++) { let s = 0; for (let c = 0; c < channels; c++) s += interleaved[i * channels + c]; out[i] = s / channels; }
  return out;
}
export function decimate(x, factor) {
  if (factor <= 1) return x;
  // ablakozott sinc aluláteresztő (vágás a Nyquist 90%-ánál)
  const taps = factor * 16 + 1, h = new Float32Array(taps), fc = 0.45 / factor, mid = (taps - 1) / 2;
  let sum = 0;
  for (let i = 0; i < taps; i++) {
    const t = i - mid;
    const s = t === 0 ? 2 * fc : Math.sin(2 * Math.PI * fc * t) / (Math.PI * t);
    h[i] = s * (0.42 - 0.5 * Math.cos(2 * Math.PI * i / (taps - 1)) + 0.08 * Math.cos(4 * Math.PI * i / (taps - 1)));
    sum += h[i];
  }
  for (let i = 0; i < taps; i++) h[i] /= sum;
  const n = Math.floor(x.length / factor), out = new Float32Array(n);
  for (let o = 0; o < n; o++) {
    const c = o * factor; let s = 0;
    for (let k = 0; k < taps; k++) { const i = c + k - mid; if (i >= 0 && i < x.length) s += x[i] * h[k]; }
    out[o] = s;
  }
  return out;
}

/* ---------- TEMPÓ ---------- */
/** ütésgörbe (onset strength) – visszaad: { env: Float32Array, fps } */
export function onsetEnvelope(mono, sr) {
  const factor = Math.max(1, Math.round(sr / 11025));
  const x = decimate(mono, factor), fs = sr / factor;
  const N = 1024, hop = 64, fft = makeFFT(N), win = hann(N);
  const frames = Math.max(0, Math.floor((x.length - N) / hop) + 1);
  const buf = new Float64Array(N), mag = new Float64Array(N / 2 + 1);
  let prev = new Float64Array(N / 2 + 1), cur = new Float64Array(N / 2 + 1);
  const env = new Float32Array(frames);
  const kMax = Math.min(N / 2, Math.round(8000 / fs * N));
  for (let f = 0; f < frames; f++) {
    const o = f * hop;
    for (let i = 0; i < N; i++) buf[i] = x[o + i] * win[i];
    fft(buf, mag);
    let flux = 0;
    for (let k = 1; k <= kMax; k++) {
      cur[k] = Math.log1p(1000 * mag[k]);
      const d = cur[k] - prev[k];
      if (d > 0 && f > 0) flux += d;
    }
    env[f] = flux;
    const t = prev; prev = cur; cur = t;
  }
  // helyi átlag levonása (~0,4 mp), egyenirányítás, normálás
  const fps = fs / hop, w = Math.round(fps * 0.2);
  const out = new Float32Array(frames);
  let acc = 0; const pre = new Float64Array(frames + 1);
  for (let i = 0; i < frames; i++) { acc += env[i]; pre[i + 1] = acc; }
  let mx = 1e-9;
  for (let i = 0; i < frames; i++) {
    const a = Math.max(0, i - w), b = Math.min(frames, i + w + 1);
    const v = env[i] - (pre[b] - pre[a]) / (b - a);
    out[i] = v > 0 ? v : 0;
    if (out[i] > mx) mx = out[i];
  }
  for (let i = 0; i < frames; i++) out[i] /= mx;
  return { env: out, fps };
}

function autocorr(env, minLag, maxLag) {
  const n = env.length, ac = new Float64Array(maxLag + 2);
  let mean = 0; for (let i = 0; i < n; i++) mean += env[i]; mean /= n || 1;
  for (let lag = minLag; lag <= maxLag + 1; lag++) {
    let s = 0;
    for (let i = 0; i + lag < n; i++) s += (env[i] - mean) * (env[i + lag] - mean);
    ac[lag] = s / (n - lag);
  }
  return ac;
}

/** fésűszűrő-pontszám adott BPM-re: a legjobb fázison az ütéshelyek görbeértékeinek átlaga */
function combScore(env, fps, bpm) {
  const period = fps * 60 / bpm, phases = Math.max(8, Math.round(period));
  let best = 0, bestPh = 0;
  for (let p = 0; p < phases; p++) {
    const ph = p * period / phases;
    let s = 0, c = 0;
    for (let t = ph; t < env.length - 1; t += period) {
      const i = Math.floor(t), fr = t - i;
      s += env[i] * (1 - fr) + env[i + 1] * fr; c++;
    }
    s = c ? s / c : 0;
    if (s > best) { best = s; bestPh = ph; }
  }
  return { score: best, phase: bestPh / fps };
}

/**
 * Tempó: { bpm, confidence (0..1), candidates: [{bpm, score}], beatOffset (mp) }
 * mono: Float32Array, sr: mintavétel
 */
export function detectTempo(mono, sr, { min = 60, max = 200 } = {}) {
  const { env, fps } = onsetEnvelope(mono, sr);
  if (env.length < fps * 4) return { bpm: 0, confidence: 0, candidates: [], beatOffset: 0 };
  const minLag = Math.floor(fps * 60 / (max * 2)), maxLag = Math.ceil(fps * 60 / (min / 2));
  const ac = autocorr(env, Math.max(1, minLag), maxLag);
  const acAt = lag => { const i = Math.floor(lag), f = lag - i; return i + 1 < ac.length ? ac[i] * (1 - f) + ac[i + 1] * f : 0; };
  // jelöltek: a tartomány minden lépésére harmonikus összeg × enyhe log-normál előfeltevés (120 BPM körül)
  const cands = [];
  for (let bpm = min; bpm <= max; bpm += 0.5) {
    const lag = fps * 60 / bpm;
    const s = acAt(lag) + 0.5 * acAt(lag * 2) + 0.33 * acAt(lag * 3) + 0.25 * acAt(lag * 4) + 0.25 * acAt(lag / 2);
    const prior = Math.exp(-0.5 * (Math.log2(bpm / 120) / 1.0) ** 2);
    cands.push({ bpm, s: s * (0.6 + 0.4 * prior) });
  }
  // helyi maximumok
  const peaks = cands.filter((c, i) => i > 0 && i < cands.length - 1 && c.s >= cands[i - 1].s && c.s >= cands[i + 1].s && c.s > 0)
    .sort((a, b) => b.s - a.s).slice(0, 6);
  if (!peaks.length) return { bpm: 0, confidence: 0, candidates: [], beatOffset: 0 };
  // finomítás fésűszűrővel ±1,5 BPM-en belül, 0,01 lépésekben (durva → finom)
  const refined = peaks.map(p => {
    let best = { bpm: p.bpm, score: -1, phase: 0 };
    for (let b = p.bpm - 1.5; b <= p.bpm + 1.5; b += 0.1) { const r = combScore(env, fps, b); if (r.score > best.score) best = { bpm: b, ...r }; }
    const c = best.bpm;
    for (let b = c - 0.12; b <= c + 0.12; b += 0.01) { const r = combScore(env, fps, b); if (r.score > best.score) best = { bpm: b, ...r }; }
    return { bpm: best.bpm, score: best.score * Math.sqrt(p.s / peaks[0].s), comb: best.score, phase: best.phase };
  }).sort((a, b) => b.score - a.score);
  let top = refined[0];
  // oktávválasztás: ha a fele/dupla tempó is erős és a 70–180 tartományba esik, azt preferáljuk
  const inRange = b => b >= 70 && b <= 180;
  if (!inRange(top.bpm)) {
    const alt = refined.find(r => inRange(r.bpm) && (Math.abs(r.bpm * 2 - top.bpm) < 2 || Math.abs(r.bpm / 2 - top.bpm) < 1) && r.score > top.score * 0.5);
    if (alt) top = alt;
    else {
      const t2 = top.bpm < 70 ? top.bpm * 2 : top.bpm / 2;
      if (inRange(t2)) top = { ...top, bpm: t2 };
    }
  }
  let bpm = top.bpm;
  const near = Math.round(bpm);
  if (Math.abs(bpm - near) <= 0.2) bpm = near; else bpm = Math.round(bpm * 10) / 10;
  const second = refined.find(r => Math.abs(r.bpm - top.bpm) > 2 && Math.abs(r.bpm - top.bpm * 2) > 2 && Math.abs(r.bpm - top.bpm / 2) > 1);
  const confidence = Math.max(0, Math.min(1, second ? 1 - second.score / top.score : 0.9));
  return {
    bpm,
    confidence,
    beatOffset: top.phase,
    candidates: refined.slice(0, 4).map(r => ({ bpm: Math.round(r.bpm * 10) / 10, score: r.score / refined[0].score })),
  };
}

/* ---------- HANGNEM ---------- */
export const NOTE_NAMES = ['C', 'C#', 'D', 'D#', 'E', 'F', 'F#', 'G', 'G#', 'A', 'A#', 'B'];
const FLAT_NAMES = ['C', 'Db', 'D', 'Eb', 'E', 'F', 'Gb', 'G', 'Ab', 'A', 'Bb', 'B'];
// dúr hangnemeknél b-s írásmód: F, Bb, Eb, Ab, Db, Gb; mollnál: D, G, C, F, Bb, Eb
const MAJOR_FLATS = new Set([1, 3, 5, 8, 10]), MINOR_FLATS = new Set([0, 2, 5, 7, 10, 3]);
const PROFILES = [
  // Krumhansl–Kessler (1982)
  { maj: [6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88], min: [6.33, 2.68, 3.52, 5.38, 2.6, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17], w: 1 },
  // Temperley (Kostka–Payne korpusz, 2007)
  { maj: [0.748, 0.06, 0.488, 0.082, 0.67, 0.46, 0.096, 0.715, 0.104, 0.366, 0.057, 0.4], min: [0.712, 0.084, 0.474, 0.618, 0.049, 0.46, 0.105, 0.747, 0.404, 0.067, 0.133, 0.33], w: 1 },
  // Shaath / EDM-hez hangolt (Faraldo et al. 2016, "edma")
  { maj: [7.0, 2.0, 3.6, 2.2, 4.8, 4.4, 2.2, 5.8, 2.4, 3.9, 2.4, 3.2], min: [7.0, 2.6, 3.4, 5.6, 2.4, 3.6, 2.4, 5.4, 4.6, 2.6, 4.0, 3.0], w: 1 },
];
function corr(a, b) {
  let ma = 0, mb = 0; for (let i = 0; i < 12; i++) { ma += a[i]; mb += b[i]; } ma /= 12; mb /= 12;
  let s = 0, sa = 0, sb = 0;
  for (let i = 0; i < 12; i++) { const x = a[i] - ma, y = b[i] - mb; s += x * y; sa += x * x; sb += y * y; }
  return sa && sb ? s / Math.sqrt(sa * sb) : 0;
}

/** kromagram: 12 hangosztály összesített súlya (fMin..fMax tartományból) */
export function chroma(mono, sr, { fMin = 55, fMax = 2000 } = {}) {
  const factor = Math.max(1, Math.floor(sr / 8000));
  const x = decimate(mono, factor), fs = sr / factor;
  const N = 8192, hop = 2048, fft = makeFFT(N), win = hann(N);
  const bins = N / 2 + 1, buf = new Float64Array(N), mag = new Float64Array(bins);
  // bin → (hangosztály, súly) előre kiszámolva; csak a félhang közepéhez közeli binek számítanak
  const map = [];
  for (let k = 1; k < bins; k++) {
    const f = k * fs / N;
    if (f < fMin || f > fMax) continue;
    const midi = 69 + 12 * Math.log2(f / 440);
    const near = Math.round(midi), dev = Math.abs(midi - near);
    if (dev > 0.4) continue;
    // a mély hangoknál egy bin több félhangot is lefed: ott kisebb súly
    const width = 12 * Math.log2((f + fs / N) / f);
    map.push([k, ((near % 12) + 12) % 12, Math.cos(dev / 0.4 * Math.PI / 2) ** 2 / Math.max(1, width * 2)]);
  }
  const total = new Float64Array(12);
  const frames = Math.max(0, Math.floor((x.length - N) / hop) + 1);
  const avg = new Float64Array(bins);
  // 1. kör: átlagspektrum (fehérítéshez)
  const spectra = [];
  for (let f = 0; f < frames; f++) {
    const o = f * hop;
    let e = 0;
    for (let i = 0; i < N; i++) { buf[i] = x[o + i] * win[i]; e += buf[i] * buf[i]; }
    if (e < 1e-6) continue;
    fft(buf, mag);
    const s = new Float32Array(bins);
    for (let k = 0; k < bins; k++) { s[k] = mag[k]; avg[k] += mag[k]; }
    spectra.push(s);
  }
  if (!spectra.length) return total;
  // spektrum-fehérítés: a hosszú távú átlag szerinti normálás (a hangszín ne torzítsa a hangosztályokat),
  // képkockánként logaritmikus tömörítés és egységnyi energia
  const smooth = new Float64Array(bins);
  for (let k = 0; k < bins; k++) {
    let s = 0, c = 0;
    const r = Math.max(2, Math.round(k * 0.06));
    for (let j = Math.max(0, k - r); j <= Math.min(bins - 1, k + r); j++) { s += avg[j]; c++; }
    smooth[k] = s / c / spectra.length + 1e-9;
  }
  const pc = new Float64Array(12);
  for (const s of spectra) {
    pc.fill(0);
    for (const [k, p, w] of map) {
      // csúcsok kiemelése: csak a szomszédainál nagyobb binek
      if (s[k] < s[k - 1] || s[k] < s[k + 1]) continue;
      pc[p] += w * Math.log1p(10 * s[k] / smooth[k]);
    }
    let n = 0; for (let i = 0; i < 12; i++) n += pc[i] * pc[i];
    n = Math.sqrt(n) || 1;
    for (let i = 0; i < 12; i++) total[i] += pc[i] / n;
  }
  return total;
}

export function keyName(tonic, minor, flats = true) {
  const useFlat = flats && (minor ? MINOR_FLATS.has(tonic) : MAJOR_FLATS.has(tonic));
  return (useFlat ? FLAT_NAMES : NOTE_NAMES)[tonic] + (minor ? ' moll' : ' dúr');
}
export function keyShort(tonic, minor) {
  const useFlat = minor ? MINOR_FLATS.has(tonic) : MAJOR_FLATS.has(tonic);
  return (useFlat ? FLAT_NAMES : NOTE_NAMES)[tonic] + (minor ? 'm' : '');
}
/** Camelot-kód (DJ-keveréshez): pl. A-moll = 8A, C-dúr = 8B */
export function camelot(tonic, minor) {
  const majorNum = [8, 3, 10, 5, 12, 7, 2, 9, 4, 11, 6, 1];
  if (!minor) return majorNum[tonic] + 'B';
  return majorNum[(tonic + 3) % 12] + 'A';
}

/**
 * Hangnem: { tonic (0=C), minor, name, short, camelot, confidence, candidates }
 * harmonic: dob nélküli keverék (mono), bass: basszussáv (mono, opcionális)
 */
export function detectKey(harmonic, sr, bass = null) {
  const ch = chroma(harmonic, sr, { fMin: 80, fMax: 2000 });
  if (bass) {
    const cb = chroma(bass, sr, { fMin: 30, fMax: 300 });
    let a = 0, b = 0; for (let i = 0; i < 12; i++) { a += ch[i]; b += cb[i]; }
    if (b > 0 && a > 0) for (let i = 0; i < 12; i++) ch[i] += 0.35 * cb[i] * a / b;
  }
  const scores = [];
  for (let t = 0; t < 12; t++) {
    for (const minor of [false, true]) {
      let s = 0, ws = 0;
      for (const p of PROFILES) {
        const prof = minor ? p.min : p.maj;
        const rot = new Array(12);
        for (let i = 0; i < 12; i++) rot[(i + t) % 12] = prof[i];
        s += p.w * corr(ch, rot); ws += p.w;
      }
      scores.push({ tonic: t, minor, score: s / ws });
    }
  }
  scores.sort((a, b) => b.score - a.score);
  const best = scores[0], second = scores[1];
  const total = ch.reduce((a, b) => a + b, 0);
  const conf = total > 0 ? Math.max(0, Math.min(1, (best.score - second.score) * 4 + Math.max(0, best.score - 0.5))) : 0;
  const pack = s => ({ tonic: s.tonic, minor: s.minor, name: keyName(s.tonic, s.minor), short: keyShort(s.tonic, s.minor), camelot: camelot(s.tonic, s.minor), score: s.score });
  return { ...pack(best), confidence: total > 0 ? conf : 0, chroma: [...ch].map(v => total ? v / total : 0), candidates: scores.slice(0, 4).map(pack) };
}

/** a hangnem összes megadható értéke (kézi javításhoz) */
export function allKeys() {
  const out = [];
  for (let t = 0; t < 12; t++) for (const minor of [false, true]) out.push({ tonic: t, minor, name: keyName(t, minor), short: keyShort(t, minor), camelot: camelot(t, minor) });
  return out;
}
