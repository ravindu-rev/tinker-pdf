// Shapes, by the operators of a page's content (ISO 32000-2 8.5): a pattern that
// repeats, and circles that are seen through each other.

import { PdfBuilder, PdfDocument, PdfExtGState } from 'tinker-pdf-js';
import { draw, print, save } from 'playground';

const bytes = (text) => new TextEncoder().encode(text);
const builder = new PdfBuilder();

// A cell of 12 by 12 points, that is repeated over whatever is filled with it.
const ground = '0.85 0.9 1 rg 0 0 12 12 re f';
const stroke = '0.3 0.5 0.9 RG 1.5 w 0 0 m 12 12 l S';
builder.addTilingPattern(
  bytes('Hatch'), 0, 0, 12, 12, 12, 12, 'constant-spacing', bytes(`${ground} ${stroke}`),
);

// Multiplied with what is below, as one glass over another is.
const glass = new PdfExtGState();
glass.setFillAlpha(0.8);
glass.setBlendMode('multiply');
builder.addExtGState(bytes('Glass'), glass);

// A circle is four curves, whose control points stand this far out of a radius.
const K = 0.5523;
const circle = (x, y, r) => {
  const at = (dx, dy) => `${(x + dx * r).toFixed(2)} ${(y + dy * r).toFixed(2)}`;
  return [
    `${at(1, 0)} m`,
    `${at(1, K)} ${at(K, 1)} ${at(0, 1)} c`,
    `${at(-K, 1)} ${at(-1, K)} ${at(-1, 0)} c`,
    `${at(-1, -K)} ${at(-K, -1)} ${at(0, -1)} c`,
    `${at(K, -1)} ${at(1, -K)} ${at(1, 0)} c h`,
  ].join(' ');
};

const page = builder.beginPage(300, 200);
page.setFillPattern(bytes('Hatch'));
page.raw(bytes('20 20 260 160 re f '));

page.setExtGState(bytes('Glass'));
const [cyan, magenta, yellow] = ['0 0.7 0.9', '0.95 0.2 0.6', '1 0.85 0.1'];
page.raw(bytes(`${cyan} rg ${circle(120, 115, 45)} f `));
page.raw(bytes(`${magenta} rg ${circle(180, 115, 45)} f `));
page.raw(bytes(`${yellow} rg ${circle(150, 70, 45)} f `));
builder.pushPage(page);

const file = builder.finish();
const doc = new PdfDocument(file);
print(`${doc.validate().length} defects, ${doc.warnings().length} warnings`);
draw(doc.renderPage(0, 2));
save('shapes.pdf', file);

// Prints:
// 0 defects, 0 warnings
