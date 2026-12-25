//! What the `form_data` target asks of the annotations of a file (`docs/features/forms.md`,
//! *Exchanging annotations*): whatever the bytes are, those that are read of them are written
//! and read again as they were, and get into a document once, onto the pages that they are meant
//! for; and a file of what they changed there makes the document that was before the same.
//!
//! The file reads `std` and `tinker_pdf` alone, so `crates/tinker-pdf/tests/hostile_input.rs`
//! includes it by path and holds the seeds, and the seeds damaged, to it on stable, as the
//! target runs it.

use std::collections::BTreeMap;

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
/// into a document, and those that are in it are on its pages; the document that has them is
/// not changed by the same file again, nor by what it is itself taken out as; and what has
/// changed of it is what makes the one that was before say the same.
///
/// How many there are, or why they are not read.
pub fn exercise(file: &[u8]) -> Result<usize, FormDataError> {
    let read = read_fdf_annotations(file)?;
    is_said_again(&read);
    let document = Document::open(DOCUMENT.to_vec()).expect("the document opens");
    let keep = AnnotationImport::default();
    let replace = AnnotationImport {
        known: KnownAnnotations::Replace,
        pages: None,
    };
    // One onto a page that has none, one onto the first, one nowhere and one past the last.
    let elsewhere = AnnotationImport {
        pages: Some(BTreeMap::from([(0, 3), (1, 0), (3, 4)])),
        ..replace.clone()
    };
    for how in [&keep, &replace, &elsewhere] {
        let mut editor = document.editor();
        let Ok(told) = import_annotations(&mut editor, &read, how) else {
            assert!(!editor.is_dirty(), "a refused import changes nothing");
            continue;
        };
        assert_eq!(told.len(), read.len() + read.refused().len());
        for one in &told {
            let is_there = one.reference.is_none_or(|own| editor.get(own).is_some());
            let is_refused = matches!(one.outcome, ImportOutcome::Refused(_));
            assert!(is_there && one.onto.is_none() == is_refused, "{one:?}");
            let onto = one.page.and_then(|page| match &how.pages {
                Some(pages) => pages.get(&page).copied(),
                None => Some(page),
            });
            // The second and the third of its pages are one.
            let onto = onto.map(|page| if page == 2 { 1 } else { page });
            assert!(is_refused || one.onto == onto, "{one:?}");
        }
        let added = told.iter().filter(|it| it.outcome == ImportOutcome::Added);
        let pages: Vec<Vec<Annotation>> = pages_of(&editor);
        for one in added {
            let own = one.reference;
            let page = one.onto.and_then(|page| pages.get(page as usize));
            let is_listed = page.is_some_and(|page| page.iter().any(|it| it.reference == own));
            assert!(own.is_some() && is_listed, "{one:?}");
        }
        changes_nothing(&mut editor, &read, how);
        if let Ok(taken) = export_annotations(&editor, &AnnotationExport::default()) {
            is_said_again(&taken.data);
            is_what_changed(&document, &editor, &taken.data);
            changes_nothing(&mut editor, &taken.data, &keep);
        }
    }
    Ok(read.len())
}

/// The first revision of `document` without those of its annotations that are gone in `editor`,
/// and with those that are not as they were there, has `now`, those that this has.
fn is_what_changed(document: &Document, editor: &DocumentEditor, now: &AnnotationData) {
    let since = AnnotationExport {
        since: Some(1),
        ..AnnotationExport::default()
    };
    let Ok(delta) = export_annotations(editor, &since) else {
        return;
    };
    is_said_again(&delta.data);
    let mut before = document.editor();
    annotate::remove_from(&mut before, &delta.removed).expect("they are there");
    let replace = AnnotationImport {
        known: KnownAnnotations::Replace,
        pages: None,
    };
    if import_annotations(&mut before, &delta.data, &replace).is_ok() {
        let after = export_annotations(&before, &AnnotationExport::default());
        let after = after.expect("the other was taken out").data;
        assert_eq!(said(&after), said(now), "since {:?}", said(&delta.data));
    }
}

/// What the annotations of `data` say, in no order. One that has an empty name has none.
fn said(data: &AnnotationData) -> Vec<String> {
    let each = data.annotations().map(|it| {
        let one = it.annotation;
        let says = (it.page, one.kind, one.rect, one.contents, one.title);
        let name = one.unique_name.unwrap_or_default();
        format!("{says:?} {name:?} {:?}", one.colour)
    });
    let mut each: Vec<String> = each.collect();
    each.sort();
    each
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

/// `data`, which the document has been given as `how` has it, or was taken out of it, is known
/// there.
fn changes_nothing(editor: &mut DocumentEditor, data: &AnnotationData, how: &AnnotationImport) {
    let before = editor.save(&WriteOptions::default());
    let keep = AnnotationImport {
        known: KnownAnnotations::Keep,
        ..how.clone()
    };
    let told = import_annotations(editor, data, &keep);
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
