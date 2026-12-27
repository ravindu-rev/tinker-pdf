// A file that lost its end, where the table of its objects was. It opens all the
// same, and says what had to be mended.

import { PdfDocument, PdfWriteOptions } from 'tinker-pdf-js';
import { load, print, save } from 'playground';

const whole = await load('testdata/simple-text.pdf');
const doc = new PdfDocument(whole.subarray(0, whole.length - 400));

print(`${doc.pageCount} pages, the first with "${doc.pageText(0).trimEnd()}"`);

// docs/warnings.md says what each of these means, and what to do about it.
for (const warning of doc.warnings()) print(warning.kind);

// A copy that is saved has nothing left to mend.
const mended = doc.editor().save(new PdfWriteOptions());
const copy = new PdfDocument(mended);
print(`the copy: ${copy.warnings().length} warnings, ${copy.validate().length} defects`);
save('mended.pdf', mended);

// Prints:
// 3 pages, the first with "Tinker fixture, page 1 of 3"
// startxref-missing
// document-rescanned
// root-synthesized
// the copy: 0 warnings, 0 defects
