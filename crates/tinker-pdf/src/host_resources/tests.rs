//! The names a reference comes to, and what is taken of the host's answers.

#![cfg_attr(
    not(feature = "full"),
    allow(
        dead_code,
        unused_imports,
        unused_variables,
        reason = "a build that leaves some of the parts out runs the tests of the others"
    )
)]

use std::sync::Mutex;

use super::*;
use crate::paths::MAX_OCF_PATH_LEN;

/// A host that answers from a list, and remembers what it was asked for.
#[derive(Default)]
struct Shelf {
    held: Vec<(ResourceName, Vec<u8>)>,
    asked: Mutex<Vec<ResourceName>>,
}

impl Shelf {
    fn of(held: &[(ResourceName, &[u8])]) -> Arc<Shelf> {
        Arc::new(Shelf {
            held: held
                .iter()
                .map(|(name, bytes)| (name.clone(), bytes.to_vec()))
                .collect(),
            asked: Mutex::default(),
        })
    }

    fn asked(&self) -> Vec<ResourceName> {
        self.asked
            .lock()
            .expect("nothing panics holding it")
            .clone()
    }
}

impl ResourceProvider for Shelf {
    fn resource(&self, name: &ResourceName) -> Option<Vec<u8>> {
        self.asked
            .lock()
            .expect("nothing panics holding it")
            .push(name.clone());
        let (_, bytes) = self.held.iter().find(|(held, _)| held == name)?;
        Some(bytes.clone())
    }
}

fn path(name: &str) -> ResourceName {
    ResourceName::Beside(name.to_owned())
}

fn url(name: &str) -> ResourceName {
    ResourceName::Url(name.to_owned())
}

/// What `reference` comes to, written in the resource named `referring` of a
/// document at `address`.
fn name_of(address: Option<&str>, referring: &str, reference: &str) -> Option<ResourceName> {
    let place = match address {
        Some(address) => Place::at(address).expect("the address is one"),
        None => Place::of(Base::Path(String::new()), false),
    };
    place.name(referring, reference, MAX_OCF_PATH_LEN)
}

/// A reference beside a document is one path, however it is spelled.
#[test]
fn a_reference_beside_a_document_is_one_path() {
    for spelled in [
        "img/a b.png",
        "./img/a b.png",
        "img/a%20b.png",
        "img//a b.png",
        "img/./a b.png",
        "img/x/../a b.png",
        "img/x/%2E%2e/a b.png",
        "img\\a b.png",
        "  img/a b.png\n",
        "img/a\t b.png",
        "img/a%20b.png?v=3",
        "img/a%20b.png#top",
        "img/a%20b.png?v=3#top",
    ] {
        assert_eq!(
            name_of(None, "", spelled),
            Some(path("img/a b.png")),
            "{spelled:?}"
        );
    }
    // Its names are Unicode text and are not folded: a file system decides
    // what else a name matches.
    assert_eq!(
        name_of(None, "", "caf%C3%A9.css"),
        Some(path("caf\u{e9}.css"))
    );
    assert_eq!(name_of(None, "", "Cover.PNG"), Some(path("Cover.PNG")));
}

/// Nothing above the root, from the root of a document whose place is not
/// known, or that no file can be called, is ever a name.
#[test]
fn what_leaves_the_root_is_no_name() {
    for reference in [
        "",
        "#note",
        "?v=3",
        "   ",
        ".",
        "..",
        "../a.css",
        "a/../../b.css",
        "a\\..\\..\\b.css",
        "/a.css",
        "\\a.css",
        "//host/a.css",
        "\\\\host\\share\\a.css",
        "folder/",
        "folder/.",
        "folder/sub/..",
        "%2e%2e/a.css",
        "folder/%2e",
        // An escaped separator is no separator, and no file's name has one.
        "..%2fa.css",
        "a%2fb.css",
        "a%5Cb.css",
        "a%00.css",
        "a%3Ab.css",
        "a/b:c.css",
        "aux.",
    ] {
        assert_eq!(name_of(None, "", reference), None, "{reference:?}");
    }
    let long = "a".repeat(MAX_OCF_PATH_LEN + 1);
    assert_eq!(name_of(None, "", &long), None);
}

/// A resource's own references are resolved from its name, and where the
/// document lies moves only the document's.
#[test]
fn a_resource_refers_from_where_it_is() {
    for address in [None, Some("notes/2026/note.html")] {
        assert_eq!(
            name_of(address, "css/screen/a.css", "../../img/b.png"),
            Some(path("img/b.png"))
        );
        assert_eq!(name_of(address, "css/a.css", "../../b.png"), None);
        assert_eq!(
            name_of(address, "https://example.com/css/a.css", "../b.png?x#y"),
            Some(url("https://example.com/b.png?x"))
        );
        assert_eq!(
            name_of(address, "css/a.css", "https://example.com/b.png"),
            Some(url("https://example.com/b.png"))
        );
        // Nothing is beside what is written into a URL.
        assert_eq!(name_of(address, "data:text/css,a{}", "b.png"), None);
        assert_eq!(name_of(address, "data:/a/b,a{}", "b.png"), None);
        assert_eq!(name_of(address, "cid:sheet", "b.png"), None);
    }
}

/// Where the document lies is what its references are resolved from.
#[test]
fn an_address_places_the_document() {
    for address in [
        "notes/2026/note.html",
        "/notes/2026/note.html",
        "notes\\2026\\note.html",
        "./notes/x/../2026/note.html",
        "notes/2026/",
    ] {
        let from = |reference| name_of(Some(address), "", reference);
        assert_eq!(from("a.css"), Some(path("notes/2026/a.css")), "{address}");
        assert_eq!(from("../a.css"), Some(path("notes/a.css")), "{address}");
        assert_eq!(from("../../a.css"), Some(path("a.css")), "{address}");
        assert_eq!(from("../../../a.css"), None, "{address}");
        assert_eq!(from("/a.css"), Some(path("a.css")), "{address}");
    }
    // An address is names and not a reference, so nothing in it is an escape.
    assert_eq!(
        name_of(Some("100%25 cotton/note.html"), "", "a%20b.css"),
        Some(path("100%25 cotton/a b.css"))
    );
    let page = Some("https://example.com/notes/note.html?draft=1#top");
    assert_eq!(
        name_of(page, "", "a.css"),
        Some(url("https://example.com/notes/a.css"))
    );
    assert_eq!(
        name_of(page, "", "//cdn.example.com/a.css"),
        Some(url("https://cdn.example.com/a.css"))
    );
    assert_eq!(
        name_of(page, "", "\\a.css"),
        Some(url("https://example.com/a.css"))
    );
    for unusable in [
        "../note.html",
        "a/../../note.html",
        "a?b/note.html",
        "C:\\notes\\note.html",
        "data:text/html,x",
        "javascript:void(0)",
        "cid:note",
        "https://user@example.com/note.html",
        "https:///note.html",
        &format!("{}/note.html", "a".repeat(MAX_ZIP_NAME_LEN)),
    ] {
        assert!(Place::at(unusable).is_none(), "{unusable:?}");
    }
}

/// HTML §4.2.3: a document's `<base href>` is what its references are resolved
/// from, and is itself resolved from where the document lies.
#[cfg(feature = "html")]
#[test]
fn a_base_element_moves_what_references_resolve_against() {
    let based = |address: Option<&str>, href: &str, reference: &str| {
        let mut place = match address {
            Some(address) => Place::at(address).expect("the address is one"),
            None => Place::of(Base::Path(String::new()), false),
        };
        place.rebase(Some(href), MAX_OCF_PATH_LEN);
        place.name("", reference, MAX_OCF_PATH_LEN)
    };
    assert_eq!(based(None, "img/", "a.png"), Some(path("img/a.png")));
    assert_eq!(
        based(None, "img/x.html?q#f", "a.png"),
        Some(path("img/a.png"))
    );
    assert_eq!(based(None, "img", "a.png"), Some(path("a.png")));
    assert_eq!(based(None, "img/deep/..", "a.png"), Some(path("img/a.png")));
    assert_eq!(based(None, "img/", "../a.png"), Some(path("a.png")));
    assert_eq!(
        based(None, "https://example.com/img/", "a.png"),
        Some(url("https://example.com/img/a.png"))
    );
    // Out of the root, so nothing is beside the document any more; what states
    // a URL is still named.
    for away in ["../img/", "/img/", "//example.com/img/"] {
        assert_eq!(based(None, away, "a.png"), None, "{away}");
        assert_eq!(
            based(None, away, "https://example.com/a.png"),
            Some(url("https://example.com/a.png"))
        );
    }
    // No base at all, and the document's own address stands.
    for none in ["", "#top", "data:text/html,x", "javascript:void(0)"] {
        assert_eq!(based(None, none, "a.png"), Some(path("a.png")), "{none:?}");
    }
    let deep = Some("notes/2026/note.html");
    assert_eq!(
        based(deep, "../img/", "a.png"),
        Some(path("notes/img/a.png"))
    );
    assert_eq!(based(deep, "/img/", "a.png"), Some(path("img/a.png")));
    assert_eq!(based(deep, "/", "a.png"), Some(path("a.png")));
    assert_eq!(based(deep, "..", "a.png"), Some(path("notes/a.png")));
    assert_eq!(based(deep, "../..", "a.png"), Some(path("a.png")));
    assert_eq!(based(deep, "../../..", "a.png"), None);
    let page = Some("https://example.com/notes/note.html");
    assert_eq!(
        based(page, "../img/", "a.png"),
        Some(url("https://example.com/img/a.png"))
    );
}

/// The next document read is not based on the last one's `<base>`.
#[cfg(feature = "html")]
#[test]
fn a_base_is_one_document_s() {
    let mut place = Place::of(Base::Path(String::new()), false);
    place.rebase(Some("img/"), MAX_OCF_PATH_LEN);
    place.rebase(Some("css/"), MAX_OCF_PATH_LEN);
    assert_eq!(place.name("", "a", MAX_OCF_PATH_LEN), Some(path("css/a")));
    place.rebase(None, MAX_OCF_PATH_LEN);
    assert_eq!(place.name("", "a", MAX_OCF_PATH_LEN), Some(path("a")));
}

/// RFC 3986 §5.4's own examples, normal and abnormal, of references resolved
/// from `http://a/b/c/d;p?q`. A fragment is no part of what is asked for, and
/// an empty path is the root (§6.2.3).
#[test]
fn rfc_3986_s_examples_resolve_as_it_says() {
    for (reference, resolved) in [
        ("g:h", "g:h"),
        ("g", "http://a/b/c/g"),
        ("./g", "http://a/b/c/g"),
        ("g/", "http://a/b/c/g/"),
        ("/g", "http://a/g"),
        ("//g", "http://g/"),
        ("?y", "http://a/b/c/d;p?y"),
        ("g?y", "http://a/b/c/g?y"),
        ("g#s", "http://a/b/c/g"),
        ("g?y#s", "http://a/b/c/g?y"),
        (";x", "http://a/b/c/;x"),
        ("g;x", "http://a/b/c/g;x"),
        ("g;x?y#s", "http://a/b/c/g;x?y"),
        (".", "http://a/b/c/"),
        ("./", "http://a/b/c/"),
        ("..", "http://a/b/"),
        ("../", "http://a/b/"),
        ("../g", "http://a/b/g"),
        ("../..", "http://a/"),
        ("../../", "http://a/"),
        ("../../g", "http://a/g"),
        ("../../../g", "http://a/g"),
        ("../../../../g", "http://a/g"),
        ("/./g", "http://a/g"),
        ("/../g", "http://a/g"),
        ("g.", "http://a/b/c/g."),
        (".g", "http://a/b/c/.g"),
        ("g..", "http://a/b/c/g.."),
        ("..g", "http://a/b/c/..g"),
        ("./../g", "http://a/b/g"),
        ("./g/.", "http://a/b/c/g/"),
        ("g/./h", "http://a/b/c/g/h"),
        ("g/../h", "http://a/b/c/h"),
        ("g;x=1/./y", "http://a/b/c/g;x=1/y"),
        ("g;x=1/../y", "http://a/b/c/y"),
        ("g?y/./x", "http://a/b/c/g?y/./x"),
        ("g?y/../x", "http://a/b/c/g?y/../x"),
        ("g#s/../x", "http://a/b/c/g"),
    ] {
        assert_eq!(
            name_of(Some("http://a/b/c/d;p?q"), "", reference),
            Some(url(resolved)),
            "{reference:?}"
        );
    }
    // The document itself, which holds no resource of its own.
    for itself in ["", "#s"] {
        assert_eq!(name_of(Some("http://a/b/c/d;p?q"), "", itself), None);
    }
    // §5.2.2's strict reading: a scheme of its own makes a reference absolute,
    // and this one names no host.
    assert_eq!(name_of(Some("http://a/b/c/d;p?q"), "", "http:g"), None);
}

/// RFC 3986 §6.2: spellings of one URL are one name.
#[test]
fn spellings_of_one_url_are_one_name() {
    for spelled in [
        "http://example.com/~smith/a%2Fb.png?x=%20y",
        "HTTP://EXAMPLE.com/~smith/a%2Fb.png?x=%20y",
        "http://example.com:80/~smith/a%2Fb.png?x=%20y",
        "http://example.com:/~smith/a%2Fb.png?x=%20y",
        "http://ex%61mple.com/%7Esmith/a%2fb.png?x=%20y",
        "http://example.com/x/../%7esmith/./a%2Fb.png?x=%20y",
        "http://example.com/x/%2e%2e/~smith/a%2Fb.png?x=%20y",
        "http:\\\\example.com\\~smith\\a%2Fb.png?x=%20y",
        "http://example.com/~smith/a%2Fb.png?x= y",
        " http://example.com/~smith/\na%2Fb.png?x=%20y#part ",
    ] {
        assert_eq!(
            name_of(None, "", spelled),
            Some(url("http://example.com/~smith/a%2Fb.png?x=%20y")),
            "{spelled:?}"
        );
    }
    for (spelled, one) in [
        ("https://example.com", "https://example.com/"),
        ("https://example.com?a", "https://example.com/?a"),
        ("https://example.com:443/", "https://example.com/"),
        ("https://example.com:8443/", "https://example.com:8443/"),
        ("https://[2001:DB8::1]:443/", "https://[2001:db8::1]/"),
        (
            "https://b\u{fc}cher.example/\u{e9}",
            "https://b%C3%BCcher.example/%C3%A9",
        ),
        ("https://example.com/100%", "https://example.com/100%"),
        ("file:///a/../b.png", "file:///b.png"),
        ("file:/b.png", "file:///b.png"),
        ("FILE://LocalHost/b.png", "file:///b.png"),
        ("cid:Seal@Example.com", "cid:Seal@Example.com"),
        ("CID:se%61l", "cid:seal"),
        ("urn:isbn:1", "urn:isbn:1"),
        ("app:/a/../b.png", "app:/b.png"),
    ] {
        assert_eq!(name_of(None, "", spelled), Some(url(one)), "{spelled:?}");
    }
}

/// What reads as one host's URL and is another's, carries its own bytes, is a
/// script, or names no host, is never asked for.
#[test]
fn a_url_that_deceives_or_names_nothing_is_no_name() {
    for reference in [
        "https://example.com@evil.example/a.png",
        "https://user:pass@example.com/a.png",
        "https:///a.png",
        "https:a.png",
        "https://example.com:port/a.png",
        "https://example.com:65536/a.png",
        "https://exa mple.com/a.png",
        "https://example.com%2Fevil/a.png",
        "https://example.com%/a.png",
        "https://example.com%4/a.png",
        "https://example.com%c/a.png",
        "file://host:80/a.png",
        "app:/x/..//evil.example/a.png",
        "data:image/png,x",
        "DATA:image/png,x",
        "javascript:alert(1)",
        "JavaScript:alert(1)",
        "java\nscript:alert(1)",
    ] {
        assert_eq!(name_of(None, "", reference), None, "{reference:?}");
    }
}

/// A name is asked for once, answered or not, however often and however it is
/// spelled, and by whichever document names it.
#[cfg(feature = "html")]
#[test]
fn no_name_is_asked_for_twice() {
    let shelf = Shelf::of(&[(path("a.css"), b"a"), (url("https://example.com/b"), b"b")]);
    let mut host = HostResources::new(shelf.clone());
    let limits = Limits::DEFAULT;
    for _ in 0..3 {
        assert_eq!(
            host.fetch("", "a.css", &limits),
            Ok(("a.css".to_owned(), b"a".to_vec()))
        );
        assert_eq!(
            host.fetch("css/x.css", "../a.css#x", &limits),
            Ok(("a.css".to_owned(), b"a".to_vec()))
        );
        assert_eq!(
            host.fetch("", "https://EXAMPLE.com/b", &limits),
            Ok(("https://example.com/b".to_owned(), b"b".to_vec()))
        );
        assert_eq!(
            host.fetch("", "none.png", &limits),
            Err(Unavailable::Missing)
        );
        assert_eq!(
            host.fetch("", "../none.png", &limits),
            Err(Unavailable::Missing)
        );
    }
    assert_eq!(
        shelf.asked(),
        [
            path("a.css"),
            url("https://example.com/b"),
            path("none.png")
        ]
    );
    assert_eq!(
        host.tally(),
        HostTally {
            answered: 2,
            unanswered: 1,
            refused: 0
        }
    );
    assert_eq!(host.refusals(), []);
}

/// What is past a bound is refused by name, once, and what fits after it is
/// taken.
#[cfg(feature = "html")]
#[test]
fn an_answer_past_a_bound_is_not_taken() {
    let shelf = Shelf::of(&[
        (path("large"), &[0; 11]),
        (path("a"), &[1; 10]),
        (path("b"), &[2; 8]),
        (path("c"), &[3; 5]),
    ]);
    let mut host = HostResources::new(shelf.clone());
    host.limits.max_entry_bytes = 10;
    host.limits.max_inflated_total = 15;
    let limits = Limits::DEFAULT;
    for _ in 0..2 {
        assert_eq!(host.fetch("", "large", &limits), Err(Unavailable::Missing));
        assert!(host.fetch("", "a", &limits).is_ok());
        assert_eq!(host.fetch("", "b", &limits), Err(Unavailable::Missing));
        assert!(host.fetch("", "c", &limits).is_ok());
    }
    assert_eq!(
        host.refusals(),
        [
            (path("large"), HostRefusal::TooLarge { bytes: 11 }),
            (path("b"), HostRefusal::BudgetSpent { bytes: 8 }),
        ]
    );
    assert_eq!(
        host.tally(),
        HostTally {
            answered: 2,
            unanswered: 0,
            refused: 2
        }
    );
    assert_eq!(shelf.asked().len(), 4);
}

/// Past the count no name is asked for, and one refusal says so; a name asked
/// for before it still means what it did.
#[cfg(feature = "html")]
#[test]
fn a_document_asks_for_so_many_names() {
    let shelf = Shelf::of(&[(path("a"), b"a")]);
    let mut host = HostResources::new(shelf.clone());
    host.limits.max_entries = 2;
    let limits = Limits::DEFAULT;
    for name in ["a", "b", "c", "d", "c"] {
        assert_eq!(host.fetch("", name, &limits).is_ok(), name == "a", "{name}");
    }
    assert!(host.fetch("", "a", &limits).is_ok());
    assert_eq!(shelf.asked(), [path("a"), path("b")]);
    assert_eq!(host.refusals(), [(path("c"), HostRefusal::TooMany)]);
    assert_eq!(
        host.tally(),
        HostTally {
            answered: 1,
            unanswered: 1,
            refused: 3
        }
    );
}

/// A long base makes every name made from it long, so one is held to the
/// length of a container's names; a long query is no part of what a name
/// begins with.
#[test]
fn a_base_is_held_to_a_length() {
    let base = |folder: usize| format!("https://a/{}/x.css", "b".repeat(folder));
    let longest = MAX_ZIP_NAME_LEN - "https://a/".len() - 1;
    assert!(name_of(None, &base(longest), "a").is_some());
    assert_eq!(name_of(None, &base(longest + 1), "a"), None);
    let queried = format!("https://a/x.css?{}", "/".repeat(MAX_ZIP_NAME_LEN * 2));
    assert_eq!(name_of(None, &queried, "a"), Some(url("https://a/a")));

    let folder = |length: usize| format!("{}/x.css", "b".repeat(length));
    assert!(name_of(None, &folder(MAX_ZIP_NAME_LEN - 1), "a").is_some());
    assert_eq!(name_of(None, &folder(MAX_ZIP_NAME_LEN), "a"), None);
}

/// What a container holds is never asked of a host, and what it cannot hold
/// is.
#[cfg(feature = "epub")]
#[test]
fn a_reference_with_a_scheme_is_outside_a_container() {
    for (referring, reference, outside) in [
        ("OEBPS/a.xhtml", "b.png", false),
        ("OEBPS/a.xhtml", "../b.png", false),
        ("OEBPS/a.xhtml", "/b.png", false),
        ("OEBPS/a.xhtml", "//example.com/b.png", false),
        ("OEBPS/a.xhtml", "b/c:d.png", false),
        ("OEBPS/a.xhtml", "https://example.com/b.png", true),
        ("OEBPS/a.xhtml", " \nhttps://example.com/b.png", true),
        ("https://example.com/a.css", "b.png", true),
    ] {
        assert_eq!(is_outside(referring, reference), outside, "{reference:?}");
    }
}
