// hangnem- és tempóelemzés külön szálon (a felület közben nem akad)
import { detectTempo, detectKey } from './analysis.js';
self.onmessage = e => {
  const { id, drums, mix, harm, bass, sr } = e.data;
  try {
    const tempo = detectTempo(drums || mix || harm, sr);
    const key = harm ? detectKey(harm, sr, bass) : null;
    self.postMessage({ id, result: { tempo, key } });
  } catch (err) { self.postMessage({ id, error: String(err && err.message || err) }); }
};
