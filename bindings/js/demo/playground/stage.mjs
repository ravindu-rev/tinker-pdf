// What an example of the playground imports as `playground`: where it gets the
// documents it opens, and where it puts what it makes of them.
//
// Nothing here is the package's. In a project of your own `load` is however
// you come by a file's bytes, and the other three are whatever is done with
// what the package gives.
//
// The page stands behind these calls, and so does `verify-playground.mjs`,
// which runs the same examples without one to compare what each gives.

let stage = null;

/** Puts `own` behind the calls below, for the example that is run next. */
export function attach(own) {
  stage = own;
}

/**
 * The bytes of a file: one that was handed to the page, by its name, or one of
 * the repository, by its path from the root.
 */
export function load(path) {
  return stage.load(path);
}

/** Prints a line of values, with a space between two of them. */
export function print(...values) {
  stage.print(values.map(said).join(' '));
}

/** Shows a bitmap that the package has drawn. */
export function draw(bitmap, caption = '') {
  const { width, height } = bitmap;
  stage.draw({ width, height, pixels: bitmap.data(), caption });
}

/** Offers bytes as a file to be saved. */
export function save(name, bytes) {
  stage.save(name, bytes);
}

/** A value as a line of text has it. */
function said(value) {
  if (ArrayBuffer.isView(value)) return `[${value.join(', ')}]`;
  const kind = value && Object.getPrototypeOf(value);
  if (kind !== Object.prototype && kind !== Array.prototype) return String(value);
  return JSON.stringify(value, (_, own) => (typeof own === 'bigint' ? String(own) : own));
}
