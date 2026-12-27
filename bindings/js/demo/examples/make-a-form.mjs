// A form of one page: a line of text, a choice, a box to tick and a pair of
// which one is chosen.

import {
  PdfBuilder, PdfDocument, PdfRadioButton, PdfWriteOptions,
} from 'tinker-pdf-js';
import { draw, load, print, save } from 'playground';

const name = (text) => new TextEncoder().encode(text);

// The page the fields go on, with what is printed beside each.
const builder = new PdfBuilder();
builder.addBaseFont(name('Sans'), name('Helvetica'));
const page = builder.beginPage(300, 200);
['Name', 'Boat', 'Moored', 'Bank'].forEach((label, row) => {
  page.text(name('Sans'), 11, 20, 164 - row * 32, label);
});
page.text(name('Sans'), 11, 122, 68, 'left');
page.text(name('Sans'), 11, 182, 68, 'right');
builder.pushPage(page);

// Each is given its page, its corners in points, its value, what `/Ff` says of
// it (nothing here) and the size of its text.
const editor = new PdfDocument(builder.finish()).editor();
editor.addTextField('name', 0, 100, 158, 280, 178, 'Ada', 40, 0n, 11);
const boats = ['Skiff', 'Punt', 'Barge'];
editor.addChoiceField('boat', 0, 100, 126, 280, 146, boats, true, false, 'Punt', 0n, 11);
editor.addCheckbox('moored', 0, 100, 96, 114, 110, 'Yes', true, 0n, 11);
editor.addRadioGroup('bank', [
  new PdfRadioButton('Left', 0, 100, 64, 114, 78),
  new PdfRadioButton('Right', 0, 160, 64, 174, 78),
], 'Right', 0n, 11);

const file = editor.save(new PdfWriteOptions());
const doc = new PdfDocument(file);
print(`${doc.validate().length} defects`);
for (const field of doc.formData().fields) print(field);

const fonts = 'crates/tinker-pdf-font/data/liberation';
doc.setFonts(await load(`${fonts}/LiberationSans-Regular.ttf`));
draw(doc.renderPage(0, 2));
save('form.pdf', file);

// Prints:
// 0 defects
// {"name":"name","kind":"text","values":["Ada"]}
// {"name":"boat","kind":"text","values":["Punt"]}
// {"name":"moored","kind":"state","values":["Yes"]}
// {"name":"bank","kind":"state","values":["Right"]}
