//! The parts of the reader that no package shows by itself: where a location leads, what
//! a value is of its type, and how deep a page may go.

use super::*;

/// The examples of 7.3, and what else a location may be.
#[test]
fn a_location_leads_from_the_root_or_from_the_directory() {
    let inside = |directory: &str, location: &str| resolved(directory, location);
    let to = |path: &str| Some(path.to_owned());
    // Table 2: from the root, from here, from the parent, and from here again.
    assert_eq!(
        inside("a/b", "/Pages/P1/Content.xml"),
        to("Pages/P1/Content.xml")
    );
    assert_eq!(inside("a/b", "./Res/Book1.jpg"), to("a/b/Res/Book1.jpg"));
    assert_eq!(
        inside("a/b", "../Pages/P1/Res.xml"),
        to("a/Pages/P1/Res.xml")
    );
    assert_eq!(
        inside("a/b", "Pages/P1/Res.xml"),
        to("a/b/Pages/P1/Res.xml")
    );
    // A directory is one with a stroke behind it or without, and the root has no name.
    for location in ["", ".", "./", "c/..", "../b/"] {
        assert_eq!(inside("a/b", location), to("a/b"), "{location}");
    }
    for location in ["/", "../..", "/a/..", "../../"] {
        assert_eq!(inside("a/b", location), to(""), "{location}");
    }
    for location in ["../../..", "/..", "/a/../..", "../../../a/b"] {
        assert_eq!(inside("a/b", location), None, "{location}");
    }
    // None is longer than the name of a file in a ZIP may be: the longest, and one more.
    let longest = "x".repeat(tinker_pdf_zip::limits::MAX_ZIP_NAME_LEN - 4);
    assert_eq!(inside("a/b", &longest), to(&format!("a/b/{longest}")));
    assert_eq!(inside("a/bb", &longest), None);
    for (location, is_one) in [
        ("a", true),
        ("../a.xml ", true),
        ("...", true),
        ("a/", false),
        ("a/.", false),
        ("..", false),
        ("", false),
    ] {
        assert_eq!(is_of_a_file(location), is_one, "{location}");
    }
}

#[test]
fn a_namespace_is_the_drafts_or_below_it() {
    for namespace in [
        "http://www.ofdspec.org",
        "http://www.ofdspec.org/",
        "http://www.ofdspec.org/2016",
    ] {
        assert!(is_ofd(namespace), "{namespace}");
    }
    for namespace in [
        "",
        "http://www.ofdspec.or",
        "http://www.ofdspec.org.cn",
        "urn:a",
    ] {
        assert!(!is_ofd(namespace), "{namespace}");
    }
}

/// Every shape is of names that are apart, those that it extends with it, so that none
/// hides another.
#[test]
fn a_shape_has_each_name_once() {
    for shape in [
        &shapes::LAYER,
        &shapes::TEXT,
        &shapes::PATH,
        &shapes::IMAGE,
        &shapes::VIDEO,
        &shapes::COMPOSITE,
        &shapes::DOC_INFO,
        &shapes::FONT,
        &shapes::DRAW_PARAM,
    ] {
        let (attributes, elements) = shape.names();
        for names in [attributes, elements] {
            let apart: BTreeSet<&str> = names.iter().copied().collect();
            assert_eq!(apart.len(), names.len(), "{names:?}");
        }
    }
    let required: Vec<&str> = shapes::VIDEO.required_attributes().collect();
    assert_eq!(required, ["ResourceID", "Boundary", "ID"]);
}

/// Blocks in one another as deep as XML goes here are read on a stack that is a quarter of
/// a thread's, and so is an element that nobody knows.
#[test]
fn what_is_deep_is_read_on_a_small_stack() {
    let nested = |name: &str, depth: usize| {
        let open = format!("<{name} ID=\"1\">").repeat(depth);
        format!(
            "<Page xmlns=\"{NAMESPACE}\"><Content><Layer ID=\"1\">{open}{}</Layer></Content>\
             </Page>",
            format!("</{name}>").repeat(depth)
        )
    };
    let read = move || {
        for (name, unknown) in [("PageBlock", 0), ("Deep", 1)] {
            let root = tree(nested(name, 250).as_bytes()).expect("it is as deep as XML goes");
            let mut file = Reading {
                directory: String::new(),
                place: root.name.clone(),
                warnings: Vec::new(),
                more: 0,
                unknown: Vec::new(),
            };
            let page = file.page(&root);
            assert_eq!(file.place, "Page", "the reader is where it began");
            assert_eq!(file.unknown.len(), unknown);
            let mut depth = 0;
            let mut objects = &page.layers[0].objects;
            while let Some(object) = objects.first() {
                depth += 1;
                objects = &object.objects;
            }
            assert_eq!(depth, if unknown == 0 { 250 } else { 0 });
        }
        assert!(tree(nested("PageBlock", 300).as_bytes()).is_none());
    };
    let thread = std::thread::Builder::new().stack_size(512 << 10);
    let done = thread.spawn(read).expect("a thread").join();
    assert!(done.is_ok(), "the thread ran out of its stack or failed");
}
