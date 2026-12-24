//! Page templates (12.7.7): the pages a document has under a name, and the pages that are
//! made of them (`docs/features/forms.md`, *Page templates*).

mod render_support;

use render_support::raw_pdf;
use tinker_pdf::{Document, ObjRef, PageTemplate};

fn template(name: &[u8], num: u32, page: Option<u32>) -> PageTemplate {
    PageTemplate {
        name: name.to_vec(),
        reference: ObjRef { num, gen: 0 },
        page,
    }
}

/// A document of two pages, whose names dictionary says `names`, with a page that is in no
/// page tree as its object 5, and `objects` after that.
fn named(names: &str, objects: &[&str]) -> Document {
    let mut all = vec![
        format!("<< /Type /Catalog /Pages 2 0 R {names} >>"),
        "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 /MediaBox [0 0 200 200] >>".to_string(),
        "<< /Type /Page /Parent 2 0 R >>".to_string(),
        "<< /Type /Page /Parent 2 0 R >>".to_string(),
        "<< /Type /Template /MediaBox [0 0 200 200] >>".to_string(),
    ];
    all.extend(objects.iter().map(|object| object.to_string()));
    let all: Vec<Vec<u8>> = all.into_iter().map(String::into_bytes).collect();
    Document::open(raw_pdf(&all)).expect("it opens")
}

/// The templates that a document shows are listed before those it does not, each tree by
/// its names, and each says which page it is or that it is on none.
#[test]
fn templates_are_listed() {
    let document = named(
        "/Names << /Pages << /Names [(ORDER) 4 0 R] >> /Templates 6 0 R >>",
        &[
            "<< /Kids [7 0 R 8 0 R] >>",
            "<< /Limits [(BLANK) (LISTED)] /Names [(BLANK) 10 0 R (LISTED) 3 0 R] >>",
            "<< /Limits [(NONE) <FEFF00FC>] /Names [(NONE) 7 (NULL) 99 0 R (TREE) [5 0 R] \
             <FEFF00FC> 9 0 R] >>",
            "<< /Type /Template /MediaBox [0 0 100 100] >>",
            // 7.3.10: a reference to a reference.
            "5 0 R",
        ],
    );
    let expected = [
        template(b"ORDER", 4, Some(1)),
        template(b"BLANK", 5, None),
        // Under the name of one that is hidden, and shown.
        template(b"LISTED", 3, Some(0)),
        template(b"\xfe\xff\x00\xfc", 9, None),
    ];
    let templates = document.page_templates();
    assert_eq!(templates, expected);
    let hidden: Vec<bool> = templates.iter().map(PageTemplate::is_hidden).collect();
    assert_eq!(hidden, [false, true, false, true]);
    assert_eq!(document.editor().page_templates(), expected);
    // One that is hidden is no page of the document.
    assert_eq!(document.page_count(), 2);
    assert!(document.warnings().is_empty(), "{:?}", document.warnings());

    for names in [
        "",
        "/Names 7",
        "/Names << /Pages 3 0 R >>",
        "/Names << /Templates [5 0 R] >>",
    ] {
        assert!(named(names, &[]).page_templates().is_empty(), "{names}");
    }
}

/// What an editor has made of the pages is what its templates are told by.
#[test]
fn templates_are_of_the_document_as_it_is_edited() {
    let document = named(
        "/Names << /Pages << /Names [(ONE) 3 0 R (TWO) 4 0 R] >> >>",
        &[],
    );
    let mut editor = document.editor();
    assert!(editor.move_page(0, 1));
    let expected = [template(b"ONE", 3, Some(1)), template(b"TWO", 4, Some(0))];
    assert_eq!(editor.page_templates(), expected);
}
