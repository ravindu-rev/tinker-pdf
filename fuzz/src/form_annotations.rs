//! What the `form_data` target asks of the annotations of a file (`docs/features/forms.md`,
//! *Exchanging annotations*): whatever the bytes are, those that are read of them are written
//! and read again as they were, and get into a document once.
//!
//! The file reads `std` and `tinker_pdf` alone, so `crates/tinker-pdf/tests/hostile_input.rs`
//! includes it by path and holds the seeds, and the seeds damaged, to it on stable, as the
//! target runs it.

use tinker_pdf::form_data::{
    export_annotations, import_annotations, read_fdf_annotations, AnnotationData, AnnotationExport,
    AnnotationImport, FormDataError, ImportOutcome, KnownAnnotations,
};
use tinker_pdf::{annotate, Annotation, Document, DocumentEditor, WriteOptions};

/// The document that the annotations are put into: a page that has a note and its window, a
/// comment that it holds in place, a link and a field, a page that is listed twice, and one that
/// has none. Each has a name that the seeds know, and so has its one layer.
const DOCUMENT: &[u8] = b"%PDF-1.7
1 0 obj << /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [9 0 R] >>
/OCProperties << /OCGs [11 0 R] /D << >> >> >> endobj
2 0 obj << /Type /Pages /Kids [3 0 R 4 0 R 4 0 R 5 0 R] /Count 4 /MediaBox [0 0 200 200] >> endobj
3 0 obj << /Type /Page /Parent 2 0 R /Annots [6 0 R 7 0 R << /Type /Annot /Subtype /Square
/Rect [20 20 60 60] /C [1 0 0] /Contents (Held) >> 8 0 R 9 0 R] >> endobj
4 0 obj << /Type /Page /Parent 2 0 R /Annots 10 0 R >> endobj
5 0 obj << /Type /Page /Parent 2 0 R >> endobj
6 0 obj << /Type /Annot /Subtype /Text /Rect [100 100 120 120] /NM (note) /T (Ada)
/Contents (There) /Popup 7 0 R /P 3 0 R >> endobj
7 0 obj << /Type /Annot /Subtype /Popup /Rect [120 100 190 150] /Parent 6 0 R >> endobj
8 0 obj << /Type /Annot /Subtype /Link /Rect [0 0 20 20] /NM (link) /Dest [5 0 R /Fit] >> endobj
9 0 obj << /Type /Annot /Subtype /Widget /FT /Tx /T (field) /Rect [0 180 90 199] /NM (field) >>
endobj
10 0 obj [<< /Type /Annot /Subtype /Text /Rect [0 0 20 20] /NM (note) /IRT 6 0 R >>] endobj
11 0 obj << /Type /OCG /Name (Layer) >> endobj
trailer << /Root 1 0 R >>
%%EOF
";

/// Reads the annotations of `file`, and holds what they are to what is made of them: written
/// and read again they are the same, in the same bytes; each is told of once when they are put
/// into a document, and those that are in it are on its pages; and the document that has them is
/// not changed by the same file again, nor by what it is itself taken out as.
///
/// How many there are, or why they are not read.
pub fn exercise(file: &[u8]) -> Result<usize, FormDataError> {
    let read = read_fdf_annotations(file)?;
    is_said_again(&read);
    let document = Document::open(DOCUMENT.to_vec()).expect("the document opens");
    for known in [KnownAnnotations::Keep, KnownAnnotations::Replace] {
        let mut editor = document.editor();
        let how = AnnotationImport { known };
        let Ok(told) = import_annotations(&mut editor, &read, &how) else {
            assert!(!editor.is_dirty(), "a refused import changes nothing");
            continue;
        };
        assert_eq!(told.len(), read.len() + read.refused().len());
        for one in &told {
            let is_there = one.reference.is_none_or(|own| editor.get(own).is_some());
            assert!(is_there, "{one:?}");
        }
        let added = told.iter().filter(|it| it.outcome == ImportOutcome::Added);
        let pages: Vec<Vec<Annotation>> = pages_of(&editor);
        for one in added {
            let own = one.reference;
            let page = one.page.and_then(|page| pages.get(page as usize));
            let is_listed = page.is_some_and(|page| page.iter().any(|it| it.reference == own));
            assert!(own.is_some() && is_listed, "{one:?}");
        }
        changes_nothing(&mut editor, &read);
        if let Ok(taken) = export_annotations(&editor, &AnnotationExport::default()) {
            is_said_again(&taken.data);
            changes_nothing(&mut editor, &taken.data);
        }
    }
    Ok(read.len())
}

/// What `data` is written as says it, and nothing else.
fn is_said_again(data: &AnnotationData) {
    let file = data.to_fdf();
    let again = read_fdf_annotations(&file).expect("what was written is read");
    assert_eq!(again.refused(), []);
    assert_eq!(again.len(), data.len());
    for (one, other) in data.annotations().zip(again.annotations()) {
        assert_eq!((one.page, one.answers), (other.page, other.answers));
        assert!(!other.is_cut, "what is said of nothing was left out");
    }
    assert!(again.to_fdf() == file, "it is written another way");
}

/// `data`, which the document has been given, or was taken out of it, is known there.
fn changes_nothing(editor: &mut DocumentEditor, data: &AnnotationData) {
    let before = editor.save(&WriteOptions::default());
    let told = import_annotations(editor, data, &AnnotationImport::default());
    for one in told.into_iter().flatten() {
        let is_known = matches!(one.outcome, ImportOutcome::Kept | ImportOutcome::Refused(_));
        assert!(is_known, "{one:?}");
    }
    assert!(editor.save(&WriteOptions::default()) == before);
}

fn pages_of(editor: &DocumentEditor) -> Vec<Vec<Annotation>> {
    let pages = (0..editor.page_count()).map(|page| annotate::on_page(editor, page));
    let pages = pages.map(|page| page.map(|page| page.annotations).unwrap_or_default());
    pages.collect()
}
