// A document read before all of it is here, by the ranges that it asks for.

import { PdfBuilder, PdfDocument, PdfSource } from 'tinker-pdf-js';
import { draw, load, print } from 'playground';

// A document of some size, which stands for one on a server. There a range is a
// request with the header `Range: bytes=start-last`.
const remote = await large(20);
const range = async (start, end) => remote.subarray(start, end);

const source = new PdfSource(remote.length);
const here = () => `${source.bytesFed < remote.length / 4 ? 'less' : 'more'} than a quarter`;

/** Does `work` again until no byte that it reads is missing. */
async function whole(work) {
  for (;;) {
    let given;
    let failed;
    try {
      given = work();
    } catch (error) {
      failed = error;
    }
    // Pairs: where each range starts, and where it ends.
    const needed = source.takeNeeded();
    if (needed.length === 0) {
      if (failed) throw failed;
      return given;
    }
    const ranges = new Map();
    for (let at = 0; at < needed.length; at += 2) ranges.set(needed[at], needed[at + 1]);
    for (const [start, end] of ranges) source.feed(start, await range(start, end));
  }
}

// What is not here yet is asked for by an open, and by each call after it.
const doc = await whole(() => PdfDocument.openStreaming(source));
print(`${doc.pageCount} pages, with ${here()} of the file here`);

const text = await whole(() => doc.pageText(12));
print(`${text.trimEnd()}, with ${here()}`);

draw(await whole(() => doc.renderPage(12, 1)));
print(`drawn, with ${here()}`);

/** A document of `pages` pages, with a picture of its own on each. */
async function large(pages) {
  const name = (own) => new TextEncoder().encode(own);
  const builder = new PdfBuilder();
  const fonts = 'crates/tinker-pdf-font/data/liberation';
  const face = await load(`${fonts}/LiberationSans-Regular.ttf`);
  builder.addEmbeddedFont(name('Sans'), name('LiberationSans'), face);
  for (let own = 1; own <= pages; own += 1) {
    const samples = new Uint8Array(100 * 100 * 3);
    for (let at = 0; at < samples.length; at += 1) samples[at] = (at * at * own) >> 7;
    builder.addImage(name(`Picture${own}`), samples, 'rgb8', 100, 100);
    const page = builder.beginPage(300, 200);
    page.image(name(`Picture${own}`), 20, 20, 160, 160);
    page.text(name('Sans'), 14, 200, 95, `Page ${own}`);
    builder.pushPage(page);
  }
  return builder.finish();
}

// Prints:
// 20 pages, with less than a quarter of the file here
// Page 13, with less than a quarter
// drawn, with less than a quarter
