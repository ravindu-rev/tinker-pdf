// A document locked with a password, and opened with it.

import { PdfDocument, PdfWriteOptions } from 'tinker-pdf-js';
import { draw, load, print, save } from 'playground';

const doc = new PdfDocument(await load('testdata/simple-text.pdf'));

// The key is made of bytes that nobody can guess. The engine has no source of
// any, so its caller gives them: 48, and new ones for each file.
const chance = crypto.getRandomValues(new Uint8Array(48));

// One password opens the document, and the other lifts what is asked of whoever
// has the first. That is in bits (ISO 32000-2 Table 22), and the third of them,
// for printing, is 0 here.
const permissions = ~0b100;
const options = new PdfWriteOptions();
options.setEncryption('open-sesame', 'owner-secret', permissions, chance);
const file = doc.editor().save(options);

const locked = new PdfDocument(file);
print(`encrypted: ${locked.isEncrypted}, its text: ${JSON.stringify(locked.pageText(0))}`);

for (const password of ['sesame', 'open-sesame']) {
  try {
    print(`${password}: opens it for its ${locked.authenticate(password)}`);
  } catch (error) {
    print(`${password}: ${error}`);
  }
}
print(`may be printed: ${locked.mayPrint()}`);
print(locked.pageText(0).trimEnd());

const fonts = 'crates/tinker-pdf-font/data/liberation';
locked.setFonts(await load(`${fonts}/LiberationSans-Regular.ttf`));
draw(locked.renderPage(0, 0.5));
save('locked.pdf', file);

// Prints:
// encrypted: true, its text: ""
// sesame: Error: WrongPassword
// open-sesame: opens it for its user
// may be printed: false
// Tinker fixture, page 1 of 3
