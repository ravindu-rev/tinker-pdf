// The types of `loader.mjs`, the package's entry: the glue's own, and the
// choice of build the loader adds (H-44).
import type { InitInput, InitOutput } from './tinker_pdf_js.js';

export * from './tinker_pdf_js.js';

/** Whether this host's WebAssembly runs SIMD: it validates a SIMD module. */
export function simdSupported(): boolean;

/**
 * The file name of the build to load, beside the loader: the `+simd128`
 * build where `simd` holds, the plain build otherwise.
 */
export function wasmFile(simd?: boolean): string;

/**
 * Initialises the engine: with no `input`, the build `wasmFile(simd)` names,
 * loaded from beside the loader; with one, that input, as the glue takes it.
 */
export default function init(
  input?: { module_or_path: InitInput | Promise<InitInput> } | InitInput | Promise<InitInput>,
  simd?: boolean,
): Promise<InitOutput>;
