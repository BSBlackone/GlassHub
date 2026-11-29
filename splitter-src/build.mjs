// a Splitter felület összeállítása (esbuild): ui/m/splitter/
// Az unblend modell-listáját kiegészítjük a saját modelljeinkkel (src/extra-models.json),
// a fő csomagban és a workerekben is.
import * as esbuild from 'esbuild';
import fs from 'fs';
const O = '../ui/m/splitter';
const extra = JSON.parse(fs.readFileSync('src/extra-models.json', 'utf8'));
const patch = {
  name: 'extra-models',
  setup(b) {
    b.onLoad({ filter: /unblend[\\/]dist[\\/](constants|model-artifacts)\.js$/ }, args => {
      let src = fs.readFileSync(args.path, 'utf8');
      if (args.path.endsWith('constants.js')) {
        if (!src.includes('deepFreeze(MODEL_CONFIGS);')) throw new Error('unblend constants.js megváltozott');
        src = src.replace('deepFreeze(MODEL_CONFIGS);', `Object.assign(MODEL_CONFIGS, ${JSON.stringify(extra.configs)});\ndeepFreeze(MODEL_CONFIGS);`);
      } else {
        if (!src.includes('deepFreeze(MODEL_ARTIFACTS);')) throw new Error('unblend model-artifacts.js megváltozott');
        src = src.replace('deepFreeze(MODEL_ARTIFACTS);', `Object.assign(MODEL_ARTIFACTS, ${JSON.stringify(extra.artifacts)});\ndeepFreeze(MODEL_ARTIFACTS);`);
      }
      return { contents: src, loader: 'js' };
    });
  },
};
const common = { bundle: true, minify: true, format: 'esm', target: ['chrome113', 'safari17'], logLevel: 'warning', plugins: [patch] };
await esbuild.build({ ...common, entryPoints: ['src/app.js'], outfile: `${O}/splitter.js` });
await esbuild.build({ ...common, entryPoints: ['src/analysis-worker.js'], outfile: `${O}/analysis-worker.js` });
for (const w of ['stft-worker', 'istft-worker', 'onnx-worker'])
  await esbuild.build({ ...common, entryPoints: [`node_modules/unblend/dist/workers/${w}.js`], outfile: `${O}/workers/${w}.js` });
