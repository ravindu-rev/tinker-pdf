// A document of two pages: text in a font of its own, a picture, a link and an
// outline.

import { PdfBuilder, PdfDocument, PdfOutlineEntry } from 'tinker-pdf-js';
import { draw, load, print, save } from 'playground';

// A name in a PDF is bytes.
const name = (text) => new TextEncoder().encode(text);

const builder = new PdfBuilder();
builder.setInfo(name('Title'), 'The river, hour by hour');

// Only the glyphs that are drawn go into the document.
const fonts = 'crates/tinker-pdf-font/data/liberation';
const face = await load(`${fonts}/LiberationSans-Regular.ttf`);
builder.addEmbeddedFont(name('Sans'), name('LiberationSans'), face);

// A picture of 64 by 32 samples, three bytes each: a sky over water.
const [width, height] = [64, 32];
const samples = new Uint8Array(width * height * 3);
for (let y = 0; y < height; y += 1) {
  for (let x = 0; x < width; x += 1) {
    const wave = Math.abs(((x + y * 5) % 16) - 8) * 6;
    const sky = [110 + y * 6, 170 + y * 3, 235];
    samples.set(y < 20 ? sky : [30, 80 + wave, 130 + wave], (y * width + x) * 3);
  }
}
builder.addImage(name('River'), samples, 'rgb8', width, height);

// Points from the lower left corner of the page, 72 to the inch.
const front = builder.beginPage(300, 200);
front.text(name('Sans'), 20, 20, 165, 'The river, hour by hour');
front.image(name('River'), 20, 45, 260, 105);
front.setFillRgb(0.1, 0.3, 0.7);
front.text(name('Sans'), 11, 20, 22, 'The levels are overleaf');
front.linkToPage(18, 18, 140, 34, 1);
builder.pushPage(front);

const levels = [2.1, 2.4, 3.2, 3.9, 3.5, 2.8];
const table = builder.beginPage(300, 200);
levels.forEach((level, hour) => {
  const x = 30 + hour * 42;
  table.fillRect(x, 50, 26, level * 25, 0.6);
  table.setFillRgb(0, 0, 0);
  table.text(name('Sans'), 10, x + 6, 54 + level * 25, String(level));
  table.text(name('Sans'), 10, x + 1, 36, `${10 + hour}:00`);
});
builder.pushPage(table);

const top = new PdfOutlineEntry('The river');
top.setPageTarget(0);
const below = new PdfOutlineEntry('Levels');
below.setPageTarget(1);
top.addChild(below);
builder.setOutline([top]);

// What was made opens as any document does.
const file = builder.finish();
const doc = new PdfDocument(file);
print(`"${doc.metadata.title}", ${doc.pageCount} pages`);
print(`${doc.validate().length} defects`);
for (const entry of doc.outline()) {
  print(entry.title, entry.children.map((child) => child.title));
}

for (let page = 0; page < doc.pageCount; page += 1) draw(doc.renderPage(page, 1.5));
save('river.pdf', file);

// Prints:
// "The river, hour by hour", 2 pages
// 0 defects
// The river ["Levels"]
