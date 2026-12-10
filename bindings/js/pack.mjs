// Makes the npm package of the two builds H-44 ships (ruling 23):
//
//   node bindings/js/pack.mjs <simd pkg> <plain pkg>
//
// after `wasm-pack build --release --target web` wrote `<simd pkg>` with
// `-C target-feature=+simd128` in `RUSTFLAGS` and `<plain pkg>` without it.
// The first directory becomes the package: the plain build's `.wasm` joins it
// as `tinker_pdf_js_plain_bg.wasm`, `loader.mjs` and its types join it, and
// its `package.json` names the loader as the entry and the three files among
// those it ships. The two builds are one source, so their glue is one file:
// two builds whose `tinker_pdf_js.js` or `.d.ts` differ are refused rather
// than packaged with one glue for both.

import { copyFileSync, readFileSync, statSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import process from 'node:process';
import { fileURLToPath } from 'node:url';

const [simdDir, plainDir] = process.argv.slice(2);
if (!simdDir || !plainDir) {
  console.error('usage: node pack.mjs <simd pkg> <plain pkg>');
  process.exit(2);
}
const here = path.dirname(fileURLToPath(import.meta.url));

for (const file of ['tinker_pdf_js.js', 'tinker_pdf_js.d.ts']) {
  const simd = readFileSync(path.join(simdDir, file));
  const plain = readFileSync(path.join(plainDir, file));
  if (!simd.equals(plain)) {
    console.error(
      `JS-PACK: ${file} differs between the +simd128 build and the plain one; ` +
        'one source makes one glue, so this is not the same engine twice',
    );
    process.exit(1);
  }
}

const PLAIN = 'tinker_pdf_js_plain_bg.wasm';
copyFileSync(path.join(plainDir, 'tinker_pdf_js_bg.wasm'), path.join(simdDir, PLAIN));
for (const file of ['loader.mjs', 'loader.d.ts']) {
  copyFileSync(path.join(here, file), path.join(simdDir, file));
}

const manifestPath = path.join(simdDir, 'package.json');
const manifest = JSON.parse(readFileSync(manifestPath, 'utf8'));
manifest.main = 'loader.mjs';
if ('module' in manifest) manifest.module = 'loader.mjs';
manifest.types = 'loader.d.ts';
manifest.files = [...new Set([...(manifest.files ?? []), 'loader.mjs', 'loader.d.ts', PLAIN])];
writeFileSync(manifestPath, `${JSON.stringify(manifest, null, 2)}\n`);

const size = (file) => statSync(path.join(simdDir, file)).size;
console.log(
  `JS-PACK: two builds, tinker_pdf_js_bg.wasm (+simd128) ${size('tinker_pdf_js_bg.wasm')} ` +
    `bytes and ${PLAIN} ${size(PLAIN)} bytes, the entry loader.mjs`,
);
