// What a document has on its pages and carries with it, without drawing any of it.

import { PdfDocument } from 'tinker-pdf-js';
import { load, print } from 'playground';

const doc = new PdfDocument(await load('testdata/annotations.pdf'));
print(`${doc.pdfVersion}, ${doc.pageCount} pages`);

// An address and a name are bytes, as the file has them.
const text = (bytes) => new TextDecoder().decode(bytes);

for (let page = 0; page < doc.pageCount; page += 1) {
  print(`\nPage ${page + 1}, ${doc.pageWidth(page)} by ${doc.pageHeight(page)} points`);
  print(doc.pageText(page).trimEnd());

  // What a link does is its action: go to a page of this document, or to an address.
  for (const { rect, action } of doc.links(page)) {
    const to = action.uri ? text(action.uri) : `page ${action.destination.pageIndex + 1}`;
    print(`a link at ${rect.join(' ')} to ${to}`);
  }
}

print();
for (const file of doc.attachments()) {
  print(`${file.filename}, ${file.size} bytes: ${text(file.data()).split('\n')[0]}`);
}

// Prints:
// PDF 1.7, 2 pages
//
// Page 1, 300 by 200 points
// The figures are overleaf
// The river was high at noon
// and fell by night
// a link at 20 158 170 176 to page 2
//
// Page 2, 300 by 200 points
// Levels by the hour
// a link at 20 158 130 176 to https://example.org/levels
//
// readings.csv, 32 bytes: hour,level
// remarks.txt, 27 bytes: Read at low tide, by hand.
