//! What stands at a path of a document, and the way to each of its objects
//! ([`tinker_pdf::inspect`]), held to walks of the same documents that are made here: over every
//! document the tree commits, and over one that has what none of them does.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt::Write;

use tinker_pdf::inspect::{find, spelled, Found, Labels};
use tinker_pdf::{Dict, Document, ObjRef, Object, ObjectPath, ObjectPathError};

mod written_support;

mod committed_support;
use committed_support::{committed, Source};

/// A key as a step of a path spells it: what is not a letter, a digit or a mark that no syntax
/// takes by its code (7.3.5), and the first digit of one that would be a position.
fn step(key: &[u8]) -> String {
    let is_number = !key.is_empty()
        && key.iter().all(u8::is_ascii_digit)
        && (key.len() == 1 || key[0] != b'0')
        && key.len() < 11;
    let mut out = String::from("/");
    for (at, byte) in key.iter().enumerate() {
        let is_plain = byte.is_ascii_graphic() && !b"#/%()<>[]{}".contains(byte);
        if is_plain && !(is_number && at == 0) {
            out.push(char::from(*byte));
        } else {
            write!(out, "#{byte:02X}").expect("a string takes it");
        }
    }
    out
}

/// What stands somewhere in a document.
#[derive(Clone, Debug, PartialEq)]
struct Place {
    path: String,
    object: Option<ObjRef>,
    value: Object,
    /// How many references the path passes.
    passed: usize,
}

/// The value `object` is, a reference followed, and the object it is where it is one.
fn followed(doc: &Document, object: &Object) -> (Option<ObjRef>, Object) {
    let mut object = object.clone();
    let mut named = None;
    for _ in 0..32 {
        let Object::Ref(r) = object else {
            return (named, object);
        };
        named = Some(r);
        object = doc
            .cos()
            .get(r)
            .map_or(Object::Null, |object| (*object).clone());
    }
    (named, Object::Null)
}

/// What is in `value`, by the step to it.
fn inside(doc: &Document, value: &Object) -> Vec<(String, Object)> {
    let dict = |dict: &Dict| {
        let entry = |(key, value): &(_, Object)| {
            let key = doc
                .cos()
                .name_bytes(*key)
                .expect("a name of the document's");
            (step(&key), value.clone())
        };
        dict.iter().map(entry).collect()
    };
    match value {
        Object::Dict(own) => dict(own),
        Object::Stream(own) => dict(&own.dict),
        Object::Array(items) => {
            let items = items.iter().enumerate();
            items
                .map(|(at, item)| (format!("/{at}"), item.clone()))
                .collect()
        }
        _ => Vec::new(),
    }
}

/// Everything that the trailer leads to: each object by the first of the ways that pass the
/// fewest references, and what is in it, in the order it stands there.
fn walked(doc: &Document) -> Vec<Place> {
    let trailer = Object::Dict(doc.cos().trailer().clone());
    let mut seen = BTreeSet::new();
    let mut places = Vec::new();
    let mut waiting = VecDeque::from([(String::new(), trailer, 0)]);
    while let Some((path, object, passed)) = waiting.pop_front() {
        let mut within = vec![(path, object)];
        while let Some((path, value)) = within.pop() {
            let mut inner = Vec::new();
            for (step, stated) in inside(doc, &value) {
                let path = format!("{path}{step}");
                let (object, value) = followed(doc, &stated);
                if value.is_null() {
                    continue;
                }
                places.push(Place {
                    path: path.clone(),
                    object,
                    value: value.clone(),
                    passed: passed + usize::from(object.is_some()),
                });
                match object {
                    Some(r) if seen.insert(r.num) => waiting.push_back((path, value, passed + 1)),
                    Some(_) => {}
                    None => inner.push((path, value)),
                }
            }
            within.extend(inner.into_iter().rev());
        }
    }
    places
}

/// The one place that `path` leads to.
fn found(doc: &Document, path: &str) -> Found {
    let findings = find(doc, path).unwrap_or_else(|why| panic!("{path}: {why}"));
    let count = findings.found.len();
    let [found] = <[Found; 1]>::try_from(findings.found).unwrap_or_else(|_| {
        panic!("{path} leads to {count} places");
    });
    assert!(!findings.is_cut, "{path}");
    found
}

/// **Each path of each committed document leads to what a walk of the document finds there**, the
/// same as it leads the editor to, and every object that the walk comes to has a label: a path that
/// leads to it, by as few references as there are.
#[test]
fn each_path_of_a_committed_document_leads_to_what_stands_there() {
    let mut checked = 0usize;
    for name in committed() {
        let source = Source::open(&name);
        let doc = &source.doc;
        let editor = doc.editor();
        let labels = Labels::of(doc);
        let mut nearest: BTreeMap<u32, usize> = BTreeMap::new();
        for place in walked(doc) {
            let found = found(doc, &place.path);
            assert_eq!(found.label, place.path, "{name}");
            assert_eq!(found.path.to_string(), place.path, "{name}");
            assert_eq!(found.object, place.object, "{name}: {}", place.path);
            assert!(found.value == place.value, "{name}: {}", place.path);
            let edited = editor.object_at(&place.path);
            assert!(
                edited.is_ok_and(|value| value == place.value),
                "{name}: {}",
                place.path
            );
            if let Some(object) = place.object {
                let nearest = nearest.entry(object.num).or_insert(place.passed);
                *nearest = place.passed.min(*nearest);
            }
            checked += 1;
        }
        let objects: Vec<u32> = labels.objects().iter().map(|object| object.num).collect();
        let walked: Vec<u32> = nearest.keys().copied().collect();
        assert_eq!(objects, walked, "{name}");
        for object in labels.objects() {
            let label = labels.path(object).expect("it has one").to_string();
            let found = found(doc, &label);
            assert_eq!(
                found.object.map(|r| r.num),
                Some(object.num),
                "{name}: {label}"
            );
            let passed = references_passed(doc, &label);
            assert_eq!(Some(&passed), nearest.get(&object.num), "{name}: {label}");
        }
    }
    let least = if cfg!(feature = "full") { 5_000 } else { 500 };
    assert!(checked > least, "{checked} paths");
}

/// How many references the path `label` passes.
fn references_passed(doc: &Document, label: &str) -> usize {
    let steps = label.match_indices('/').skip(1).map(|(at, _)| at);
    let ends = steps.chain([label.len()]);
    ends.filter(|end| found(doc, &label[..*end]).object.is_some())
        .count()
}

/// The entry `key` of the page `page`, its own or the nearest of the page tree's above it.
fn of_page(doc: &Document, page: ObjRef, key: &str) -> Option<(ObjRef, Object)> {
    let entry = |value: &Object, key: &str| {
        let own = inside(doc, value).into_iter().find(|(own, _)| own == key);
        own.map(|(_, value)| value).filter(|value| !value.is_null())
    };
    let mut at = page;
    for _ in 0..64 {
        let (_, node) = followed(doc, &Object::Ref(at));
        if let Some(value) = entry(&node, key) {
            return Some((at, value));
        }
        let Some(Object::Ref(parent)) = entry(&node, "/Parent") else {
            return None;
        };
        at = parent;
    }
    None
}

/// **A `*` is everything there is**, in the document's order, over every committed document: the
/// fonts of its pages, what its pages are drawn in, and the kids of its page tree; and what a page
/// inherits it has.
#[test]
fn a_star_is_everything_there_is() {
    let mut fonts = 0;
    for name in committed() {
        let source = Source::open(&name);
        let doc = &source.doc;
        let mut named = Vec::new();
        let mut boxes = Vec::new();
        for (page, at) in doc.editor().page_refs().into_iter().enumerate() {
            let label = format!("pages/{}", page + 1);
            if let Some((node, stated)) = of_page(doc, at, "/MediaBox") {
                let path = format!("{node}/MediaBox");
                boxes.push((format!("{label}/MediaBox"), path, followed(doc, &stated).1));
            }
            let Some((_, resources)) = of_page(doc, at, "/Resources") else {
                continue;
            };
            let (_, resources) = followed(doc, &resources);
            let own = inside(doc, &resources);
            let own = own.iter().find(|(key, _)| key == "/Font");
            let own = own.map(|(_, own)| inside(doc, &followed(doc, own).1));
            for (key, font) in own.into_iter().flatten() {
                let font = inside(doc, &followed(doc, &font).1);
                let base = font.into_iter().find(|(key, _)| key == "/BaseFont");
                if let Some((_, base)) = base {
                    let label = format!("{label}/Resources/Font{key}/BaseFont");
                    named.push((label, followed(doc, &base).1));
                }
            }
        }
        fonts += named.len();
        let of = |pattern: &str| {
            let findings = find(doc, pattern).unwrap_or_else(|why| panic!("{name}: {why}"));
            assert!(!findings.is_cut, "{name}: {pattern}");
            findings.found
        };
        let all = of("pages/*/Resources/Font/*/BaseFont").into_iter();
        let all: Vec<_> = all.map(|found| (found.label, found.value)).collect();
        assert_eq!(all, named, "{name}");
        let all = of("pages/*/MediaBox").into_iter();
        let all: Vec<_> = all
            .map(|found| (found.label, found.path.to_string(), found.value))
            .collect();
        assert_eq!(all, boxes, "{name}");

        let kids = found(doc, "Root/Pages/Kids").value;
        let kids: Vec<_> = kids.as_array().unwrap_or_default().to_vec();
        let all = of("Root/Pages/Kids/*").into_iter();
        let all: Vec<_> = all.map(|found| found.object).collect();
        let kids: Vec<_> = kids.iter().map(|kid| followed(doc, kid).0).collect();
        assert_eq!(all, kids, "{name}");
        let all: Vec<_> = of("/*").into_iter().map(|found| found.label).collect();
        let trailer = Object::Dict(doc.cos().trailer().clone());
        let keys: Vec<_> = inside(doc, &trailer)
            .into_iter()
            .map(|(key, _)| key)
            .collect();
        assert_eq!(all, keys, "{name}");
    }
    let least = if cfg!(feature = "full") { 100 } else { 10 };
    assert!(fonts > least, "{fonts} fonts");
}

/// A document of these objects, from 1 on, whose catalog is the first of them.
fn hand_built(objects: &[&str]) -> Document {
    let mut out = String::from("%PDF-1.7\n");
    let mut offsets = Vec::new();
    for (at, object) in objects.iter().enumerate() {
        offsets.push(out.len());
        writeln!(out, "{} 0 obj\n{object}\nendobj", at + 1).expect("a string takes it");
    }
    let table = out.len();
    write!(out, "xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).expect("it does");
    for offset in offsets {
        writeln!(out, "{offset:010} 00000 n ").expect("it does");
    }
    let size = objects.len() + 1;
    write!(
        out,
        "trailer\n<< /Size {size} /Root 1 0 R /pages (own) /12 [true] >>\n\
         startxref\n{table}\n%%EOF\n"
    )
    .expect("it does");
    Document::open(out.into_bytes()).expect("it opens")
}

/// What no committed document has: keys that spell something else, a page of a node above, nulls,
/// references to nothing, a stream, a generation and ways that lead round.
#[test]
fn what_a_path_may_meet() {
    let doc = hand_built(&[
        "<< /Type /Catalog /Pages 2 0 R /A#2FB << /* 1 /12 2 /7 null /9 9 0 R >> >>",
        "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 /MediaBox [0 0 9 9] /Rotate 90 >>",
        "<< /Type /Page /Parent 2 0 R /Contents 5 0 R /Rotate null >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 5 5] >>",
        "<< /Length 2 /Round [[6 0 R] 6 0 R] >>\nstream\nq \nendstream",
        "[[[5 0 R]] [] /Name (\\001\\)) 0.5]",
    ]);
    let is = |path: &str, label: &str, at: &str, text: &str| {
        let found = found(&doc, path);
        assert_eq!(found.label, label);
        assert_eq!(found.path.to_string(), at, "{path}");
        assert_eq!(spelled(&doc, &found.value), text, "{path}");
    };
    is("/pages", "/pages", "/pages", "(own)");
    is("/#31#32/0", "/#312/0", "/#312/0", "true");
    is("Root/A#2FB/#2A", "/Root/A#2FB/*", "/Root/A#2FB/*", "1");
    is("Root/A#2FB/12", "/Root/A#2FB/12", "/Root/A#2FB/12", "2");
    is(
        "Root/A#2FB/#312",
        "/Root/A#2FB/#312",
        "/Root/A#2FB/#312",
        "2",
    );
    // A page has the box and the turn of the node above it, for its own turn is null.
    is(
        "pages/1/MediaBox/2",
        "pages/1/MediaBox/2",
        "2 0 R/MediaBox/2",
        "9",
    );
    is("pages/1/Rotate", "pages/1/Rotate", "2 0 R/Rotate", "90");
    is(
        "pages/2/MediaBox/2",
        "pages/2/MediaBox/2",
        "4 0 R/MediaBox/2",
        "5",
    );
    is(
        "pages/1/Contents",
        "pages/1/Contents",
        "3 0 R/Contents",
        "<< /Length 2 /Round [[6 0 R] 6 0 R] >>",
    );
    is("6 0 R", "6 0 R", "6 0 R", "[[[5 0 R]] [] /Name <0129> 0.5]");
    let round = "5 0 R/Round/1/0/0/0/Round/0/0/3";
    is(round, round, round, "<0129>");
    let stated = "trailer";
    let trailer = "<< /Size 7 /Root 1 0 R /pages (own) /12 [true] >>";
    is(stated, stated, stated, trailer);

    let labels = |pattern: &str| -> Vec<String> {
        let findings = find(&doc, pattern).expect("a path");
        assert!(!findings.is_cut, "{pattern}");
        findings
            .found
            .into_iter()
            .map(|found| found.label)
            .collect()
    };
    // What is null is no entry, and neither is a reference to nothing.
    let keys = ["/Root/A#2FB/*", "/Root/A#2FB/#312"];
    assert_eq!(labels("Root/A#2FB/*"), keys);
    assert_eq!(labels("pages"), ["pages/1", "pages/2"]);
    assert_eq!(
        labels("pages/*/Rotate"),
        ["pages/1/Rotate", "pages/2/Rotate"]
    );
    assert_eq!(labels("6 0 R/*/*"), ["6 0 R/0/0"]);
    assert_eq!(labels("pages/3/*"), [""; 0]);
    assert_eq!(labels("/*/Nothing"), [""; 0]);

    let missing = |at: &str| {
        let at: ObjectPath = at.parse().expect("a path");
        Err(ObjectPathError::Missing { at })
    };
    for (path, at) in [
        ("Root/Nothing/There", "/Root/Nothing"),
        ("Root/A#2FB/7", "/Root/A#2FB/7"),
        ("Root/A#2FB/9/Any", "/Root/A#2FB/9"),
        ("6 0 R/5", "6 0 R/5"),
        ("9 0 R/Kids", "9 0 R"),
        ("pages/3", "/pages/3"),
        ("pages/1/CropBox", "3 0 R/CropBox"),
    ] {
        assert_eq!(find(&doc, path), missing(at), "{path}");
    }
    let nothing = ObjectPathError::NothingInside {
        at: "/Root/Type".parse().expect("a path"),
    };
    assert_eq!(find(&doc, "Root/Type/Any"), Err(nothing));
    let malformed = ObjectPathError::Malformed { at: 5 };
    assert_eq!(find(&doc, "Root/#"), Err(malformed));

    // By number alone, and none for what the trailer does not lead to.
    let labels = Labels::of(&doc);
    let path = |num, gen| {
        labels
            .path(ObjRef::new(num, gen))
            .map(|path| path.to_string())
    };
    assert_eq!(path(3, 7).as_deref(), Some("/Root/Pages/Kids/0"));
    assert_eq!(
        path(6, 0).as_deref(),
        Some("/Root/Pages/Kids/0/Contents/Round/0/0")
    );
    assert_eq!((path(9, 0), path(0, 0)), (None, None));
}

/// **A path that leads round, or into very much, ends**, and says that there is more: with a `*`
/// for each step of a document whose objects all lead to each other, with one that is of an array
/// of a million, with one over many entries that lead nowhere, and with ways that all lead to one
/// long value.
#[test]
fn a_path_of_too_many_places_is_cut() {
    let kids: String = (3..40).map(|num| format!("{num} 0 R ")).collect();
    let nowhere: String = (100..3100).map(|num| format!("{num} 0 R ")).collect();
    let long = "0 ".repeat(9_000);
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [] /Count 0 >>".to_string(),
    ];
    objects.extend((3..40).map(|_| format!("[{kids} [{nowhere}] [{long}]]")));
    let objects: Vec<&str> = objects.iter().map(String::as_str).collect();
    let doc = hand_built(&objects);
    for (pattern, most) in [
        ("3 0 R/*/*/*/*/*/*/*/*", 1 << 16),
        ("3 0 R/*/*/*/*", 1 << 16),
        // The thirty-eighth of each leads nowhere three thousand times.
        ("3 0 R/*/*/*/37/*", 0),
        // Nine thousand values each, of thirteen hundred of them.
        ("3 0 R/*/*/38", 37 * 37),
    ] {
        let findings = find(&doc, pattern).expect("a path");
        assert!(findings.is_cut, "{pattern}");
        let found = findings.found.iter();
        assert!(found.len() <= most, "{pattern}: {}", found.len());
        let values = found.map(|found| 1 + found.value.as_array().map_or(0, <[_]>::len));
        let values: usize = values.sum();
        assert!(values <= 1 << 22, "{pattern}: {values} values");
    }
}
