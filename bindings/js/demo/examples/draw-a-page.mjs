// A page drawn to a bitmap: eight bits each of red, green, blue and alpha.

import { PdfDocument } from 'tinker-pdf-js';
import { draw, load, print } from 'playground';

const doc = new PdfDocument(await load('testdata/simple-text.pdf'));

// The document names Helvetica and has no font with it, and the engine brings
// none. Its text can be read, and until it is given a font none of it is drawn.
print(doc.pageText(0).trimEnd());
draw(doc.renderPage(0, 0.5), 'without a font');

const fonts = 'crates/tinker-pdf-font/data/liberation';
doc.setFonts(await load(`${fonts}/LiberationSans-Regular.ttf`));
draw(doc.renderPage(0, 0.5), 'with one');

// A scale of 1 has a pixel to a point, which is 72 of them to the inch.
const large = doc.renderPage(0, 150 / 72);
print(`${large.width} by ${large.height} pixels, at 150 to the inch`);
draw(large);

// Prints:
// Tinker fixture, page 1 of 3
// 1240 by 1755 pixels, at 150 to the inch
