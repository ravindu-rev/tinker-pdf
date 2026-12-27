// A form filled, and what could not be drawn of it.

import { PdfDocument, PdfWriteOptions } from 'tinker-pdf-js';
import { draw, load, print, save } from 'playground';

const doc = new PdfDocument(await load('testdata/form-fields.pdf'));
const editor = doc.editor();
print('fields:', editor.fieldNames());

// A field may stand in several places, its widgets, and a call that writes its
// value gives those that it could not be drawn in: one of `name`'s does not say
// where on the page it is.
const values = { name: 'Ada', notes: 'Filled in a browser' };
for (const [field, value] of Object.entries(values)) {
  const skipped = editor.fillField(field, value);
  print(`${field}: ${skipped.length ? skipped.join() : 'drawn wherever it stands'}`);
}
editor.setCheckbox('agree', true);

// What a call refuses is an error that says why.
try {
  editor.selectRadio('colour', 'Mauve');
} catch (error) {
  print(error);
}

const file = editor.save(new PdfWriteOptions());
const filled = new PdfDocument(file);
for (const field of filled.formData().fields) print(field);

const fonts = 'crates/tinker-pdf-font/data/liberation';
filled.setFonts(await load(`${fonts}/LiberationSans-Regular.ttf`));
draw(filled.renderPage(0, 2));
save('filled.pdf', file);

// Prints:
// fields: ["name","agree","colour","notes"]
// name: 7 0 R: no usable /Rect (12.5.2)
// notes: drawn wherever it stands
// Error: selectRadio refused: field "colour", option "Mauve"
// {"name":"name","kind":"text","values":["Ada"]}
// {"name":"agree","kind":"state","values":["On"]}
// {"name":"colour","kind":"state","values":["Off"]}
// {"name":"notes","kind":"text","values":["Filled in a browser"]}
