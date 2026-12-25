// What the parity scripts of bindings/parity write down on the whole-surface
// build of the package (docs/design/bindings-write.md, "Parity scripts" and
// "JavaScript's profile"). projected.mjs, which `cargo xtask bindings-project`
// writes, has the scripts.
//
//   node bindings/js/tests/projected_parity.mjs
//
// Run from a directory whose node_modules holds that build, as
// `cargo xtask bindings-parity` does: the package is found by its name.

import { readFileSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import path from 'node:path';
import process from 'node:process';
import { fileURLToPath, pathToFileURL } from 'node:url';

import { SCRIPTS } from './projected.mjs';

// Resolved by package name from the current directory, so this tests the
// install rather than the build directory, as write_parity.mjs does.
const require = createRequire(pathToFileURL(path.join(process.cwd(), 'package.json')));
const entry = pathToFileURL(require.resolve('tinker-pdf-js')).href;
const pdf = await import(entry);
// The package of two builds says which to load; wasm-pack's own has one.
const wasm = new URL(pdf.wasmFile?.() ?? 'tinker_pdf_js_bg.wasm', entry);
await pdf.default({ module_or_path: readFileSync(fileURLToPath(wasm)) });

for (const [name, script] of Object.entries(SCRIPTS)) {
  const lines = [];
  script(pdf, {
    line: (text) => lines.push(`${text}\n`),
    // A file of the checkout.
    file: (own) => new Uint8Array(readFileSync(path.join(process.env.TINKER_PDF_ROOT, own))),
    // What is there, once, and nothing where it is not.
    there: (one) => (one === undefined ? [] : [one]),
  });
  writeFileSync(path.join(process.env.TINKER_PDF_PARITY_OUT, `${name}.txt`), lines.join(''));
  console.log(`SHOWN ${name}`);
}
