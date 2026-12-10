// The npm package's entry: wasm-bindgen's glue for the engine, and the choice
// of which of the package's two builds to load (H-44, ruling 23). The package
// carries one build compiled with `-C target-feature=+simd128` and one
// without; a host whose WebAssembly validates a SIMD instruction loads the
// first, and any other host the second. No threaded build ships.
//
// The two builds are one source: their glue is one file, which `pack.mjs`
// refuses to package if the builds ever disagree on it, and a page renders to
// the same bytes through either (ruling 4), which `tests/node_smoke.mjs`
// holds on the installed package.

import glueInit from './tinker_pdf_js.js';

export * from './tinker_pdf_js.js';

// The smallest module that uses a SIMD instruction: one function returning
// `v128.const 0`. An engine without SIMD does not validate it.
const PROBE = new Uint8Array([
  0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, // magic, version 1
  0x01, 0x05, 0x01, 0x60, 0x00, 0x01, 0x7b, // types: () -> v128
  0x03, 0x02, 0x01, 0x00, // functions: one of that type
  0x0a, 0x16, 0x01, 0x14, 0x00, 0xfd, 0x0c, // code: no locals, v128.const
  0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
  0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
  0x0b, // end
]);

/** Whether this host's WebAssembly runs SIMD: it validates a SIMD module. */
export function simdSupported() {
  return WebAssembly.validate(PROBE);
}

/**
 * The file name of the build to load, beside this file: the `+simd128` build
 * where `simd` holds, the plain build otherwise. A host that reads the bytes
 * itself, as Node does, reads this file.
 */
export function wasmFile(simd = simdSupported()) {
  return simd ? 'tinker_pdf_js_bg.wasm' : 'tinker_pdf_js_plain_bg.wasm';
}

/**
 * Initialises the engine. With no `input` it loads the build `wasmFile(simd)`
 * names from beside this file, as the glue's own `init` loads its one build;
 * with one (bytes, a `Response`, a compiled module, or `{ module_or_path }`)
 * it hands that to the glue unchanged, and the caller has picked the build,
 * through `wasmFile()` where it reads the file itself.
 */
export default function init(input, simd = simdSupported()) {
  if (input === undefined) {
    return glueInit({ module_or_path: new URL(wasmFile(simd), import.meta.url) });
  }
  return glueInit(input);
}
