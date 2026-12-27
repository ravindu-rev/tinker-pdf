// Proves an *installed* npm package is the engine, and demonstrates the one
// footgun plan 13 requires be documented.
//
//   cd <a directory where `npm install <tarball>` has run>
//   node <this file> <path to a PDF> <path to a TrueType face>
//
// Two things are asserted that a weaker smoke test would miss.
//
// **Ink, not dimensions.** `testdata/simple-text.pdf` names Helvetica and
// embeds no font program; the engine bundles no faces and a browser has no
// font directory, so rendering it without `setFonts` returns a correctly
// sized, entirely blank bitmap. "A bitmap of the right size came back" passes
// on a package whose renderer does nothing. So the render is asserted twice,
// blank and then inked, which also exercises `setFonts` — the call every
// browser host must make.
//
// **The view really is invalidated.** `viewUnsafeUntilNextAllocation()`
// returns a `Uint8Array` aliasing wasm linear memory. Growing that memory
// *detaches* the JavaScript ArrayBuffer that was wrapping it, and every view
// into it becomes zero length — silently, at whatever later moment an
// allocation happens to cross a page boundary. This test makes that happen on
// purpose and asserts it, so the documentation is describing observed
// behaviour rather than a warning somebody wrote from memory.

import { createRequire } from 'node:module';
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import process from 'node:process';

const [pdfPath, facePath] = process.argv.slice(2);
if (!pdfPath || !facePath) {
  console.error('usage: node node_smoke.mjs <file.pdf> <face.ttf>');
  process.exit(2);
}

// Resolved by package name from the *current directory*, not by a path
// relative to this file: that is what makes this a test of the install rather
// than of the build directory. `import.meta.resolve` would resolve against
// this script's own location, which is inside the repository and has no
// `node_modules` — so the resolution is anchored to the cwd deliberately.
const require = createRequire(pathToFileURL(path.join(process.cwd(), 'package.json')));
const entry = pathToFileURL(require.resolve('tinker-pdf-js')).href;
console.log(`resolved tinker-pdf-js to ${entry}`);
const module_ = await import(entry);
const init = module_.default;
const { PdfDocument, PdfSource, version, simdSupported, wasmFile } = module_;

// The package carries a `+simd128` build and a plain one, and its entry,
// `loader.mjs`, picks the first where the host's WebAssembly validates a SIMD
// instruction (H-44). Every Node this package supports runs SIMD, so the
// probe must find it here; the plain build is drawn below, as a host whose
// probe fails gets it.
if (!simdSupported()) {
  throw new Error('the SIMD probe failed on a Node whose WebAssembly runs SIMD');
}
console.log(`loading ${wasmFile()}`);

// The `web` target's default init fetches its build relative to its own URL.
// Node's fetch does not do file: URLs, so the bytes are handed over directly
// — the same entry point, one argument different. This is why the package
// needs no second CommonJS build: see bindings/js/README.md.
const wasmUrl = new URL(wasmFile(), entry);
await init({ module_or_path: readFileSync(fileURLToPath(wasmUrl)) });

const ink = (bitmap, bytes) => {
  let painted = 0;
  for (let i = 0; i < bytes.length; i += 4) {
    if (bytes[i] !== 0xff) painted += 1;
  }
  return painted;
};

console.log(`engine version ${version()}`);

const pdf = readFileSync(pdfPath);
const face = readFileSync(facePath);
const doc = new PdfDocument(pdf);
console.log(
  `pages=${doc.pageCount} encrypted=${doc.isEncrypted} ` +
    `size=${doc.pageWidth(0)}x${doc.pageHeight(0)}`,
);
if (doc.pageCount !== 3) throw new Error(`pageCount ${doc.pageCount}`);

const text = doc.pageText(0);
if (!text.includes('Tinker fixture')) throw new Error(`text ${JSON.stringify(text)}`);
console.log(`text=${JSON.stringify(text.trim().slice(0, 40))}`);

const bare = doc.renderPage(0, 1.0);
if (ink(bare, bare.data()) !== 0) {
  throw new Error('this fixture embeds no font, so it must draw nothing yet');
}

doc.setFonts(face, undefined, undefined, undefined);
const drawn = doc.renderPage(0, 1.0);
const copied = drawn.data();
const painted = ink(drawn, copied);
console.log(`bitmap ${drawn.width}x${drawn.height} bytes=${copied.length} ink=${painted}`);
if (painted < 100) throw new Error(`only ${painted} pixels of ink with a face supplied`);
if (copied.length !== drawn.width * drawn.height * 4) {
  throw new Error(`pixel buffer is ${copied.length}`);
}

// The documented footgun, demonstrated rather than asserted from memory.
const view = drawn.viewUnsafeUntilNextAllocation();
if (view.length !== copied.length) {
  throw new Error(`the view is ${view.length} bytes and the copy is ${copied.length}`);
}
if (view[0] !== copied[0]) throw new Error('the view and the copy disagree');

// Force the wasm heap to grow. Rendering the same page four times larger
// allocates roughly sixteen times the pixels, which crosses a page boundary on
// any heap this engine starts with.
doc.renderPage(0, 4.0);
console.log(`after an allocation, the view is ${view.length} bytes`);
if (view.length !== 0) {
  throw new Error(
    'the view survived an allocation that grew wasm memory. Either the heap did ' +
      'not grow — in which case this test no longer demonstrates anything and ' +
      'must be made to allocate more — or the aliasing contract has changed and ' +
      'the documentation in src/lib.rs and README.md is now wrong.',
  );
}
// And the copy is untouched, which is the whole reason `data()` is the short
// name and the view has the long one.
if (copied.length === 0 || ink(drawn, copied) !== painted) {
  throw new Error('the copy was disturbed by an allocation');
}

// ---- Opening by ranges, which is the wasm host loop -----------------------
//
// The engine performs no transport. A host that has the bytes hands them over;
// a host that has to fetch them feeds what it is asked for and calls again.
// This drives that loop with the file already on disk, which is the shape a
// browser uses over HTTP range requests with `fetch` in place of `subarray`.
//
// Two things are asserted that a weaker version would miss. **It converges in
// a bounded number of turns**: a loop that could not finish would hang here
// rather than fail, so the turn count is capped and the cap is an assertion.
// And **the page it draws is the page the whole-buffer open draws**, pixel for
// pixel -- because where the bytes came from is not an input to what they mean.

const source = new PdfSource(pdf.length);
let streamed = null;
let turns = 0;
while (streamed === null) {
  turns += 1;
  if (turns > 32) throw new Error(`the host loop has not converged in ${turns} turns`);
  try {
    streamed = PdfDocument.openStreaming(source);
  } catch (e) {
    const needed = source.takeNeeded();
    if (needed.length === 0) {
      throw new Error(`refused without naming a range: ${e}`);
    }
    for (let i = 0; i < needed.length; i += 2) {
      const [start, end] = [needed[i], needed[i + 1]];
      source.feed(start, pdf.subarray(start, end));
    }
  }
}
console.log(
  `streamed open converged in ${turns} turns, ` +
    `${source.bytesFed} of ${pdf.length} bytes fed`,
);
if (turns < 2) throw new Error('the first call must have missed: nothing was fed yet');
if (streamed.pageCount !== doc.pageCount) {
  throw new Error(`streamed pageCount ${streamed.pageCount}`);
}

// A range that several reads miss is asked for once, and bytes that lie over others that
// are here already add what those lack and hide none of it.
{
  const pieces = new PdfSource(pdf.length);
  const middle = Math.floor(pdf.length / 2);
  pieces.feed(middle, pdf.subarray(middle, middle + 1));
  pieces.feed(0, pdf);
  pieces.feed(middle - 5, pdf.subarray(middle - 5, middle + 5));
  if (pieces.bytesFed !== pdf.length) throw new Error(`${pieces.bytesFed} bytes were kept`);
  const whole = PdfDocument.openStreaming(pieces);
  if (whole.pageText(0) !== doc.pageText(0)) throw new Error('fed in pieces, it reads otherwise');
  if (pieces.takeNeeded().length !== 0) throw new Error('all of it was there');
  const missing = new PdfSource(pdf.length);
  for (let i = 0; i < 3; i += 1) {
    try {
      PdfDocument.openStreaming(missing);
    } catch (e) {
      // Nothing is fed: each open misses what the one before it missed.
    }
  }
  const needed = missing.takeNeeded();
  const ranges = new Set();
  for (let i = 0; i < needed.length; i += 2) ranges.add(`${needed[i]}-${needed[i + 1]}`);
  if (ranges.size === 0 || ranges.size !== needed.length / 2) {
    throw new Error(`${needed.length / 2} ranges for ${ranges.size}`);
  }
}

streamed.setFonts(face, undefined, undefined, undefined);
const streamedPage = streamed.renderPage(0, 1.0);
const streamedPixels = streamedPage.data();
if (streamedPage.width !== drawn.width || streamedPage.height !== drawn.height) {
  throw new Error('the streamed render is a different size');
}
if (streamedPixels.length !== copied.length) {
  throw new Error('the streamed render is a different length');
}
for (let i = 0; i < streamedPixels.length; i += 1) {
  if (streamedPixels[i] !== copied[i]) {
    throw new Error(`the streamed render differs from the buffered one at byte ${i}`);
  }
}
console.log(`streamed render is byte-identical to the buffered one (${painted} ink)`);

// ---- The plain build, as a host without SIMD gets it ----------------------
//
// The loader with its probe forced to fail names the plain build. The glue
// keeps one instance per module, so the plain build is loaded through a
// second instance of the same glue file, and both builds are live in this
// process at once. One source and two target features draw the same page to
// the same bytes (ruling 4).

const plainGlue = await import(new URL('tinker_pdf_js.js?plain', entry).href);
await plainGlue.default({
  module_or_path: readFileSync(fileURLToPath(new URL(wasmFile(false), entry))),
});
const plainDoc = new plainGlue.PdfDocument(pdf);
plainDoc.setFonts(face, undefined, undefined, undefined);
const plainPage = plainDoc.renderPage(0, 1.0);
const plainPixels = plainPage.data();
if (plainPage.width !== drawn.width || plainPage.height !== drawn.height) {
  throw new Error('the plain build drew the page at another size');
}
if (plainPixels.length !== copied.length) {
  throw new Error('the plain build drew a different number of bytes');
}
for (let i = 0; i < plainPixels.length; i += 1) {
  if (plainPixels[i] !== copied[i]) {
    throw new Error(`the plain build differs from the +simd128 build at byte ${i}`);
  }
}
console.log(`${wasmFile(false)} draws the page byte-identical to ${wasmFile(true)}`);

console.log(
  'NODE-SMOKE: RAN, rendered, inked, the view was invalidated, and both builds drew one page',
);
