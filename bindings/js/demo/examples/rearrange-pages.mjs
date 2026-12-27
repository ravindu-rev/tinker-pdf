// Pages moved, turned, cropped, added and taken out, with an outline that goes
// on pointing at them.

import { PdfDocument, PdfWriteOptions } from 'tinker-pdf-js';
import { draw, load, print, save } from 'playground';

/** The outline's entries, each a line that says which page it goes to. */
const contents = (entries, depth = 0) => entries.flatMap((entry) => {
  const page = entry.destination?.pageIndex;
  const to = page === undefined ? 'nowhere' : `page ${page + 1}`;
  const line = `${'  '.repeat(depth)}${entry.title}, ${to}`;
  return [line, ...contents(entry.children, depth + 1)];
});

const doc = new PdfDocument(await load('testdata/outline-3level.pdf'));
print(contents(doc.outline()).join('\n'));

const editor = doc.editor();
editor.movePage(4, 0);

// What is done after a checkpoint can be undone.
const before = editor.checkpoint();
editor.deletePage(0);
editor.restore(before);

editor.deletePage(3);
editor.rotatePage(1, 90n);
editor.setCropBox(2, 0, 642, 400, 842);
editor.insertPage(5, 595, 842);

const file = editor.save(new PdfWriteOptions());
const changed = new PdfDocument(file);
const fonts = 'crates/tinker-pdf-font/data/liberation';
changed.setFonts(await load(`${fonts}/LiberationSans-Regular.ttf`));
print(`\n${changed.pageCount} pages:`);
for (let page = 0; page < changed.pageCount; page += 1) {
  print(`${page + 1}: ${changed.pageText(page).trimEnd() || 'nothing on it'}`);
  draw(changed.renderPage(page, 0.25), `page ${page + 1}`);
}
print(`\n${contents(changed.outline()).join('\n')}`);
save('rearranged.pdf', file);

// Prints:
// Part One, page 1
//   Chapter 1, page 2
//     Section 1.1, page 3
// Part Two, page 5
//
// 6 pages:
// 1: Outline fixture, page 5
// 2: Outline fixture, page 1
// 3: Outline fixture, page 2
// 4: Outline fixture, page 4
// 5: Outline fixture, page 6
// 6: nothing on it
//
// Part One, page 2
//   Chapter 1, page 3
// Part Two, page 1
