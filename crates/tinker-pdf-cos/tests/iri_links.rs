//! Links to targets outside ASCII: an IRI written as the URI RFC 3987 3.1 maps
//! it to by every writer of a `/URI` action (12.6.4.7), and read back as it.

mod written_support;

use std::sync::Arc;

use tinker_pdf_cos::dest::uri_of;
use tinker_pdf_cos::{
    links, outline, pages, Action, CosDocument, Destination, DocumentBuilder, DocumentEditor,
    OutlineEntry, Target, WriteOptions,
};

/// IRIs and the URI each stands for, the octets of each character's UTF-8
/// worked out by hand.
const MAPPED: &[(&str, &str)] = &[
    // A host.
    (
        "http://r\u{e9}sum\u{e9}.example.org",
        "http://r%C3%A9sum%C3%A9.example.org",
    ),
    // A path, an escape already in it left as it is, and a fragment.
    (
        "http://www.example.org/red%09ros\u{e9}#red",
        "http://www.example.org/red%09ros%C3%A9#red",
    ),
    // Three octets each, in a host and a path.
    (
        "https://\u{65e5}\u{672c}.example/\u{30da}\u{30fc}\u{30b8}",
        "https://%E6%97%A5%E6%9C%AC.example/%E3%83%9A%E3%83%BC%E3%82%B8",
    ),
    // Four.
    (
        "http://example.com/\u{10300}\u{10301}\u{10302}",
        "http://example.com/%F0%90%8C%80%F0%90%8C%81%F0%90%8C%82",
    ),
    // A query, right to left, and a private-use character in one.
    (
        "https://example.com/?q=\u{5e9}\u{5dc}\u{5d5}\u{5dd}&r=\u{e000}",
        "https://example.com/?q=%D7%A9%D7%9C%D7%95%D7%9D&r=%EE%80%80",
    ),
    // A letter and its accent as they are, not composed first.
    (
        "https://example.com/e\u{301}",
        "https://example.com/e%CC%81",
    ),
    // An address.
    (
        "mailto:andr\u{e9}@example.com",
        "mailto:andr%C3%A9@example.com",
    ),
    // ASCII that no URI has, and the ASCII that is not to be touched.
    (
        " https://example.com/a b|c?\"<{^`\\}>\"#d ",
        "https://example.com/a%20b%7Cc?%22%3C%7B%5E%60%5C%7D%3E%22#d",
    ),
    (
        "https://[2001:db8::7]/a%20b;c='d'?e=[f]&g=~h!*(i)#j",
        "https://[2001:db8::7]/a%20b;c='d'?e=[f]&g=~h!*(i)#j",
    ),
];

/// Targets that stand for no URI: nothing, and characters no IRI has.
const REFUSED: &[&str] = &[
    "",
    "  ",
    "https://example.com/\u{7}",
    "https://example.com/\u{7f}",
    "https://example.com/\u{85}",
    "https://exa\u{fffd}ple.com/",
    "https://example.com/\u{fdd0}",
    "https://example.com/\u{1ffff}",
    "https://example.com/\u{e0001}",
];

fn entries(targets: &[(&str, &str)]) -> Vec<OutlineEntry> {
    let entry = |(iri, _): &(&str, &str)| OutlineEntry {
        title: "Entry".to_string(),
        target: Some(Target::Uri((*iri).to_string())),
        open: false,
        children: Vec::new(),
        ..OutlineEntry::default()
    };
    targets.iter().map(entry).collect()
}

/// The URIs the outline goes to, in order.
fn outlined(doc: &CosDocument) -> Vec<String> {
    let uri = |destination: Option<Destination>| match destination {
        Some(Destination::Uri(uri)) => String::from_utf8(uri).expect("ASCII"),
        other => panic!("a URI, not {other:?}"),
    };
    let entries = outline(doc);
    entries.into_iter().map(|e| uri(e.destination)).collect()
}

/// The URIs the first page's links open, in order.
fn linked(doc: &CosDocument) -> Vec<String> {
    let page = pages::collect(doc)[0].reference;
    let uri = |target: Option<Action>| match target {
        Some(Action::Uri(uri)) => String::from_utf8(uri).expect("ASCII"),
        other => panic!("a URI action, not {other:?}"),
    };
    let links = links(doc, page);
    links.into_iter().map(|link| uri(link.target)).collect()
}

/// Every IRI is written as the URI it stands for and reads back as it: by the
/// builder's links, an element's link and the outline, and by the editor's.
#[test]
fn non_ascii_targets_write_the_rfc_3987_mapping() {
    let uris: Vec<&str> = MAPPED.iter().map(|(_, uri)| *uri).collect();

    let mut builder = DocumentBuilder::new();
    builder.add_page(200.0, 400.0, |page| {
        for (at, (iri, _)) in MAPPED.iter().enumerate() {
            let y = 20.0 * at as f64;
            let target = Target::Uri((*iri).to_string());
            assert!(page.link(0.0, y, 50.0, y + 10.0, &target), "{iri}");
            assert!(page.link_for(1, 60.0, y, 90.0, y + 10.0, &target), "{iri}");
        }
    });
    assert!(builder.set_outline(entries(MAPPED)));
    let bytes = builder.finish();
    let built = written_support::authored("a page of links out", &bytes);
    let twice: Vec<&str> = uris.iter().flat_map(|uri| [*uri, *uri]).collect();
    assert_eq!(linked(&built), twice);
    assert_eq!(outlined(&built), uris);

    let mut blank = DocumentBuilder::new();
    blank.add_page(200.0, 400.0, |_| {});
    let blank = blank.finish();
    let document = written_support::authored("a blank page", &blank);
    let mut editor = DocumentEditor::new(Arc::new(document));
    for (at, (iri, _)) in MAPPED.iter().enumerate() {
        let y = 20.0 * at as f64;
        let quad = [0.0, y, 50.0, y, 50.0, y + 10.0, 0.0, y + 10.0];
        assert!(editor.add_uri_link(0, &[quad], iri).is_some(), "{iri}");
    }
    assert!(editor.set_outline(&entries(MAPPED)));
    let saved = editor.save(&WriteOptions::default());
    let edited = written_support::authored("a page given links out", &saved);
    assert_eq!(linked(&edited), uris);
    assert_eq!(outlined(&edited), uris);

    // A URI is an IRI, and its own mapping.
    for uri in uris {
        assert_eq!(uri_of(uri).as_deref(), Some(uri));
    }
}

/// A target that stands for no URI is written by none of them.
#[test]
fn a_target_that_is_no_iri_is_refused() {
    let mut builder = DocumentBuilder::new();
    builder.add_page(200.0, 400.0, |page| {
        for iri in REFUSED {
            let target = Target::Uri((*iri).to_string());
            assert!(!page.link(0.0, 0.0, 50.0, 10.0, &target), "{iri:?}");
        }
    });
    for iri in REFUSED {
        assert!(!builder.set_outline(entries(&[(iri, "")])), "{iri:?}");
    }
    let document = written_support::authored("a page of no links", builder.finish());
    assert!(linked(&document).is_empty());
    assert!(outline(&document).is_empty());

    let mut editor = DocumentEditor::new(Arc::new(document));
    let quad = [0.0, 0.0, 50.0, 0.0, 50.0, 10.0, 0.0, 10.0];
    for iri in REFUSED {
        assert!(editor.add_uri_link(0, &[quad], iri).is_none(), "{iri:?}");
        assert!(!editor.set_outline(&entries(&[(iri, "")])), "{iri:?}");
    }
    assert!(!editor.is_dirty());
}
