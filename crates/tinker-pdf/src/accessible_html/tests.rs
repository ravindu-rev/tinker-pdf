use super::*;

/// An address is one that a reader goes to by its scheme, however that is spelled, or by
/// having none.
#[test]
fn an_address_is_followed_by_its_scheme() {
    for address in [
        "http://a",
        "HTTPS://a",
        "mailto:a@b",
        "tel:1",
        "ftp://a",
        "a.html",
        "a/b:c",
        "?a:b",
        "#a:b",
        "//a:80/",
    ] {
        assert!(is_followed(address), "{address}");
    }
    for address in [
        "",
        " ",
        "javascript:a",
        "JAVASCRIPT:a",
        " javascript:a",
        "\u{1}javascript:a",
        "java\tscript:a",
        "java\nscript:a",
        "javascript\u{a0}:a",
        "data:,a",
        "blob:a",
        "file:///a",
        "about:blank",
        ":a",
    ] {
        assert!(!is_followed(address), "{address:?}");
    }
}

/// Most of the letters of a text say which way it is read, and digits and marks nothing.
#[test]
fn a_text_is_read_as_most_of_its_letters_are() {
    assert!(is_from_the_right("\u{5D0}\u{5D1}\u{5D2} ab 1234567"));
    assert!(is_from_the_right("\u{627}"));
    assert!(!is_from_the_right("\u{5D0} ab"));
    assert!(!is_from_the_right("\u{5D0} a"));
    assert!(!is_from_the_right("123 ..."));
}

/// What attributes say in words is copied for each element that they are of, as far as
/// there is room for it; and that some of it was not is said.
#[test]
fn what_is_copied_has_a_budget() {
    // Three cells with one attribute object, which a reader finds without a table of them.
    let cell = "<< /S /TH /Pg 3 0 R /K 0 /A 5 0 R >>";
    let file = format!(
        "%PDF-1.7\n\
         1 0 obj << /Type /Catalog /Pages 2 0 R /StructTreeRoot 4 0 R >> endobj\n\
         2 0 obj << /Type /Pages /Kids [3 0 R] /Count 1 >> endobj\n\
         3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] >> endobj\n\
         4 0 obj << /Type /StructTreeRoot /K << /S /Table /K << /S /TR /K [{cell} {cell} {cell}] \
         >> >> >> endobj\n\
         5 0 obj << /O /Table /Short (ten  bytes) >> endobj\n\
         trailer << /Root 1 0 R >>\n"
    );
    let document = Document::open(file.into_bytes()).expect("it opens");
    let html = |words: usize| {
        let html = document.accessible_html_within(&AccessibleHtmlOptions::default(), words);
        let html = html.expect("it is tagged");
        (
            html.markup.matches("<th abbr=\"ten  bytes\">").count(),
            html.warnings,
        )
    };
    // The object is read once, and written for each of the cells.
    assert_eq!(html(40), (3, vec![]));
    assert_eq!(html(30), (2, vec![AccessibleHtmlWarning::TextLeftOut]));
    assert_eq!(html(9), (0, vec![AccessibleHtmlWarning::TextLeftOut]));
}
