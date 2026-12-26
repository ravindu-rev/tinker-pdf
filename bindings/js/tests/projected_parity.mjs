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
    // A call that is refused: its sentence and its error.
    fails: (run, letters) => {
      try {
        run();
      } catch (refused) {
        const sentence = pdf.showValue(refused.message, 't');
        lines.push(`[${sentence}, ${pdf.showValue(refused.error, letters)}]\n`);
        return;
      }
      throw new Error('a call the script says fails does not');
    },
    // A call that may be refused: what it answers, or that.
    tries: (run, answer, letters) => {
      let own;
      try {
        own = run();
      } catch (refused) {
        const sentence = pdf.showValue(refused.message, 't');
        lines.push(`[${sentence}, ${pdf.showValue(refused.error, letters)}]\n`);
        return;
      }
      lines.push(`${pdf.showValue(own, answer)}\n`);
    },
    // What a script asks of every harness.
    givenOpen: (bytes) => new pdf.PdfDocument(bytes),
    givenUnlock: (doc, password) => {
      try {
        doc.authenticate(password);
        return true;
      } catch {
        return false;
      }
    },
    givenEdit: (doc) => doc.editor(),
    givenSaved: (editor) => editor.save(new pdf.PdfWriteOptions()),
    givenBuild: () => new pdf.PdfBuilder(),
    givenBuild20: () => pdf.PdfBuilder.withVersion(2, 0),
    givenBegin: (builder, width, height) => builder.beginPage(width, height),
    givenPush: (builder, page) => builder.pushPage(page),
    givenFinish: (builder) => builder.finish(),
    givenTag: (kind) => new pdf.PdfTag(kind),
    givenOpened: (page, tag) => page.openTag(tag),
    givenClosed: (page) => page.closeTag(),
    givenTrusting: (certificate) => {
      const anchors = new pdf.PdfTrustAnchors();
      anchors.add(certificate);
      return anchors;
    },
  });
  writeFileSync(path.join(process.env.TINKER_PDF_PARITY_OUT, `${name}.txt`), lines.join(''));
  console.log(`SHOWN ${name}`);
}

// A source the host feeds, behind one that counts what is asked of it: the loop
// node_smoke.mjs drives, over the projected half.
const data = new Uint8Array(
  readFileSync(path.join(process.env.TINKER_PDF_ROOT, 'testdata/simple-text.pdf')),
);
const fed = new pdf.PdfSource(data.length);
const counting = pdf.PdfCountingSource.new(fed.asByteSource());
let streamed;
for (let turn = 0; streamed === undefined; turn += 1) {
  if (turn > 32) throw new Error(`a fed source has not converged in ${turn} turns`);
  try {
    streamed = pdf.PdfDocument.openStreamingValue(counting.asByteSource());
  } catch (refused) {
    if (refused.error?.kind !== 'source_unavailable') throw refused;
    const needed = fed.takeNeeded();
    for (let at = 0; at < needed.length; at += 2) {
      fed.feed(needed[at], data.subarray(needed[at], needed[at + 1]));
    }
  }
}
if (streamed.pageText(0) !== new pdf.PdfDocument(data).pageText(0)) {
  throw new Error('a document over a fed source reads as its bytes do');
}
if (!(counting.bytesRead() > 0)) throw new Error('a source that counts says what was read');

// A function handed to a call is called where the engine calls it, and what it
// throws comes out of the call, which calls it no more.
const paged = new pdf.PdfDocument(data);
const kept = [];
paged.walkPages(
  [2, 0, 9, 1],
  { kind: 'threads', value: 2 },
  (index, page) => BigInt(index * 10 + (page?.index() ?? 5)),
  (index, answer) => kept.push(`${index}:${answer}`),
);
if (kept.join(' ') !== '2:22 0:0 9:95 1:11') {
  throw new Error(`what the pages answer comes in their order: ${kept.join(' ')}`);
}
let calls = 0;
try {
  paged.renderPages([0, 1, 2], { scale: 0.1 }, (index) => {
    calls += 1;
    throw new RangeError(`not page ${index}`);
  });
  throw new Error('what a function throws comes out of the call');
} catch (thrown) {
  if (thrown.message !== 'not page 0' || calls !== 1) throw thrown;
}
try {
  paged.walkPages([0], { kind: 'serial' }, () => 'text', () => {});
  throw new Error('an answer of another kind is refused');
} catch (refused) {
  if (!refused.message.startsWith('work')) throw refused;
}

// A function the engine keeps is asked after the call that took it, and what it
// throws has nobody to be thrown to: it is shown, and has answered nothing.
const picture = new Uint8Array(
  readFileSync(path.join(process.env.TINKER_PDF_ROOT, 'testdata/formats/picture.png')),
);
const asked = [];
const files = pdf.PdfHostResources.new(
  pdf.PdfResourceProvider.of((name) => {
    asked.push(`${name.kind} ${name.value}`);
    if (name.value === 'broken.png') throw new RangeError('no such file');
    return name.value === 'one.png' ? picture : undefined;
  }),
);
const shownErrors = [];
const shownBy = console.error;
console.error = (...all) => shownErrors.push(all.map(String).join(' '));
try {
  const names = ['one.png', 'broken.png', 'none.png'];
  const markup = names.map((name) => `<img src="${name}" alt="">`).join('');
  pdf.PdfBuilder.fromHtmlWith(new TextEncoder().encode(markup), '', { size: [240, 200] }, files);
  const wanted = names.map((name) => `beside ${name}`).join(', ');
  if (asked.join(', ') !== wanted) throw new Error(`each is asked for: ${asked.join(', ')}`);
} finally {
  console.error = shownBy;
}
if (shownErrors.length !== 1 || !shownErrors[0].includes('no such file')) {
  throw new Error(`what a kept function throws is shown: ${shownErrors.join('; ')}`);
}
const tally = files.tally();
if (tally.answered !== 1 || tally.unanswered !== 2) {
  throw new Error(`what came of them: ${tally.answered}, ${tally.unanswered}`);
}

// A value is changed by a copy of it, and an editor that a value took is
// refused by its name, in both halves.
const square = pdf.annotationSquare([20, 20, 80, 60]);
const note = { ...square, contents: 'Here' };
if (note.contents !== 'Here' || square.contents !== undefined) {
  throw new Error(`a copy is changed: ${note.contents}`);
}
const form = new pdf.PdfDocument(
  new Uint8Array(readFileSync(path.join(process.env.TINKER_PDF_ROOT, 'testdata/form-fields.pdf'))),
);
const filled = pdf.formBatchFill(form, pdf.PdfFormTable.fromCsv('name\nAda\n').row(0));
const editor = filled.editor;
pdf.formBatchJoin([filled], {});
for (const call of [() => editor.deletePage(0), () => editor.catalog()]) {
  try {
    call();
  } catch (refused) {
    if (!String(refused.message ?? refused).includes('consumed')) throw refused;
    continue;
  }
  throw new Error('an editor that is used up answers no call');
}
