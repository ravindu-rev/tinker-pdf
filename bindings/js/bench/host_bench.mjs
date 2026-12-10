// The host leg of the wasm benchmarks (P-19.3): the operations of MS-04's set
// the JavaScript binding reaches, timed in Node, whose WebAssembly engine is a
// browser's, through the installed npm package — its `+simd128` build, or its
// plain one with `--plain` — so `cargo xtask bench-check --wasm` can print each
// operation's wasm/native ratio and SIMD gain in a browser-class host beside
// the standalone runtime's (docs/verification.md, "The wasm legs").
//
//   cd <a directory where `npm install <tarball>` has run>
//   node host_bench.mjs <fixtures dir> <out tree> [--plain] [--once]
//
// `<fixtures dir>` is the directory a run's `TINKER_BENCH_FIXTURES` names,
// where the native leg's group files stored each input under the name this
// table gives, so the host reads the same bytes. Each operation makes the
// calls one iteration of its native twin makes, and its mean over a timed
// stretch is written as criterion writes one,
// `<out tree>/<group>/<name>/new/estimates.json`, so the tree is read as a
// leg's. `--once` runs each operation one iteration and writes nothing: the
// harness held to the package without timing it.
//
// The host runs the code and judges nothing (ruling 13). `cargo xtask
// baseline` holds every id here to an operation of the set that the wasm legs
// time, and `bench-check --wasm` holds a host tree to every one of them.

import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import path from 'node:path';
import process from 'node:process';
import { fileURLToPath, pathToFileURL } from 'node:url';

const args = process.argv.slice(2);
const flags = new Set(args.filter((arg) => arg.startsWith('--')));
const [fixtures, out] = args.filter((arg) => !arg.startsWith('--'));
if (!fixtures || !out || [...flags].some((flag) => flag !== '--plain' && flag !== '--once')) {
  console.error('usage: node host_bench.mjs <fixtures dir> <out tree> [--plain] [--once]');
  process.exit(2);
}
const simd = !flags.has('--plain');
const once = flags.has('--once');

// The package as installed beside the current directory, as node_smoke.mjs
// resolves it, through its loader's choice of build.
const require = createRequire(pathToFileURL(path.join(process.cwd(), 'package.json')));
const entry = pathToFileURL(require.resolve('tinker-pdf-js')).href;
const engine = await import(entry);
if (simd && !engine.simdSupported()) {
  throw new Error('this host does not run SIMD, so it has no +simd128 leg');
}
const wasm = engine.wasmFile(simd);
await engine.default({ module_or_path: readFileSync(fileURLToPath(new URL(wasm, entry))) });

const fixture = (name) => readFileSync(path.join(fixtures, name));

// Each operation: its id in the set, and a setup that returns one iteration
// of the native operation's calls, made through the binding. The ids are
// double-quoted literals handed to `.operation(`, which `cargo xtask baseline`
// reads as it reads a group file's names.
const host = {
  operations: [],
  operation(id, setup) {
    this.operations.push({ id, setup });
  },
};

host.operation("open/open a 3-page document", () => {
  const bytes = fixture('three-pages.pdf');
  return () => new engine.PdfDocument(bytes).free();
});

host.operation("text/extract a page of text", () => {
  const doc = new engine.PdfDocument(fixture('three-pages.pdf'));
  return () => doc.pageText(0);
});

host.operation("text/text of 5 dense pages", () => {
  const bytes = fixture('dense-5.pdf');
  return () => {
    const doc = new engine.PdfDocument(bytes);
    let read = 0;
    for (let index = 0; index < doc.pageCount; index += 1) {
      read += doc.pageText(index).length;
    }
    doc.free();
    return read;
  };
});

host.operation("render/the text page at 150 dpi", () => {
  const doc = new engine.PdfDocument(fixture('dense-1.pdf'));
  return () => {
    for (let call = 0; call < 2; call += 1) {
      doc.renderPage(0, 150 / 72).free();
    }
  };
});

host.operation("write/rewrite 100 pages", () => {
  const doc = new engine.PdfDocument(fixture('small-100.pdf'));
  const options = new engine.PdfWriteOptions();
  return () => {
    for (let call = 0; call < 200; call += 1) {
      const editor = doc.editor();
      editor.save(options);
      editor.free();
    }
  };
});

const now = () => process.hrtime.bigint();
const WARM_UP_NS = 1_000_000_000n;
const MEASURE_NS = 3_000_000_000n;

console.log(`host-bench: ${wasm}, ${host.operations.length} operations${once ? ', once each' : ''}`);
for (const { id, setup } of host.operations) {
  const iteration = setup();
  if (once) {
    const started = now();
    iteration();
    console.log(`  ${id}: one iteration in ${Number(now() - started) / 1e6} ms`);
    continue;
  }
  for (const started = now(); now() - started < WARM_UP_NS; ) iteration();
  let iterations = 0;
  const started = now();
  let elapsed = 0n;
  while (elapsed < MEASURE_NS) {
    iteration();
    iterations += 1;
    elapsed = now() - started;
  }
  const mean = Number(elapsed) / iterations;
  const [group, ...name] = id.split('/');
  const dir = path.join(out, group, name.join('/'), 'new');
  mkdirSync(dir, { recursive: true });
  writeFileSync(
    path.join(dir, 'estimates.json'),
    `${JSON.stringify({ mean: { point_estimate: mean, standard_error: 0 } })}\n`,
  );
  console.log(`  ${id}: ${(mean / 1e6).toFixed(3)} ms an iteration over ${iterations}`);
}
console.log(
  once
    ? `HOST-BENCH: RAN once, ${host.operations.length} operations through ${wasm}`
    : `HOST-BENCH: RAN ${host.operations.length} operations through ${wasm} into ${out}`,
);
