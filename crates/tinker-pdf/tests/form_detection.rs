//! The places flat forms leave to be filled in, found (`Page::detected_fields`,
//! `docs/design/form-detection.md`).
//!
//! The forms are generated (`flat_form_support`): each knows what was put on it, and
//! that is what is asked for (ruling 13). The floor is the design's.

mod flat_form_support;

use std::collections::{BTreeMap, BTreeSet};

mod written_support;

use flat_form_support::{form, forms, page_of, Construction, Form, Kind, Place, Script, Sort};
use tinker_pdf::form_detect::{DetectedField, DetectedFields, DetectedKind, DetectionWarning};
use tinker_pdf::tables::MAX_TABLE_RULES;
use tinker_pdf::{Document, NewField, NewFieldKind, Rect, WriteOptions};
use written_support::rewritten;

/// The floor, in a hundred, over any set of the forms, on every form by itself, and the most
/// of a sort of thing that is no place that may be taken for one.
const FLOOR: usize = 95;
const FORM_FLOOR: usize = 90;
const TRAPS: usize = 5;

/// How far an edge may be from where it was drawn, in points.
const EDGE: f64 = 2.0;

/// How many there were, and how many of them were right.
#[derive(Clone, Copy, Debug, Default)]
struct Tally {
    all: usize,
    right: usize,
}

impl Tally {
    fn add(&mut self, right: bool) {
        self.all += 1;
        self.right += usize::from(right);
    }

    fn meets(self, floor: usize) -> bool {
        self.right * 100 >= self.all * floor
    }
}

/// Whether `field`, on the sheet of `form`, is where `place` is and what it is.
fn is_at(form: &Form, field: &DetectedField, place: &Place) -> bool {
    let kind = match field.kind {
        DetectedKind::Text { .. } => Kind::Text,
        DetectedKind::Comb { cells } => Kind::Comb(cells),
        DetectedKind::CheckBox => Kind::Check,
        _ => return false,
    };
    let (r, p) = (form.rect_on_sheet(field.rect), place.rect);
    let near = |a: f64, b: f64| (a - b).abs() <= EDGE;
    let top = match place.under {
        Some(under) => p.1 + 0.8 * form.em <= r.3 + 0.01 && r.3 <= under + 0.01,
        None => near(r.3, p.3),
    };
    kind == place.kind && near(r.0, p.0) && near(r.1, p.1) && near(r.2, p.2) && top
}

/// What a detection of `form` found: for each place the field on it, and the fields that
/// are on none.
fn matched(form: &Form, fields: &[DetectedField]) -> (Vec<Option<usize>>, Vec<usize>) {
    let mut free: Vec<usize> = (0..fields.len()).collect();
    let mut found = Vec::with_capacity(form.places.len());
    for place in &form.places {
        let at = free.iter().position(|at| is_at(form, &fields[*at], place));
        found.push(at.map(|at| free.remove(at)));
    }
    (found, free)
}

/// What is found on the first page of `bytes`.
fn detected(bytes: Vec<u8>) -> DetectedFields {
    let doc = Document::open(bytes).expect("the document opens");
    let page = doc.page(0).expect("it has a page");
    page.detected_fields()
}

/// What the places of one kind are called.
fn sort_of(kind: Kind) -> &'static str {
    match kind {
        Kind::Text => "places for text",
        Kind::Comb(_) => "combs",
        Kind::Check => "squares",
    }
}

/// The groups a form is counted in, the last of them itself.
fn groups(form: &Form) -> [String; 6] {
    [
        "all".to_owned(),
        format!("{:?}", form.sort),
        format!("{:?}", form.construction),
        format!("turned {}", form.turn * 90),
        format!("{:?}", form.script),
        form.name(),
    ]
}

/// Those of `tallies` that are below the floor, each as the `share` it is.
fn below(share: &str, tallies: &BTreeMap<String, Tally>) -> Vec<String> {
    let short = tallies.iter().filter(|(group, tally)| {
        // A form's name says all of what it is one of.
        let floor = if group.contains(", ") {
            FORM_FLOOR
        } else {
            FLOOR
        };
        !tally.meets(floor)
    });
    let short = short.map(|(group, tally)| format!("{share} of {group}: {tally:?}"));
    short.collect()
}

/// **The places of the generated forms are found with recall and precision at or above the
/// design's floor**: over all of them, over those of each sheet, construction, turn and
/// script, over the places of each kind, and on each form; and what is no place is not
/// taken for one.
#[test]
fn candidates_are_found() {
    let mut recall: BTreeMap<String, Tally> = BTreeMap::new();
    let mut precision: BTreeMap<String, Tally> = BTreeMap::new();
    let mut traps: BTreeMap<&str, Tally> = BTreeMap::new();
    let mut wrong: Vec<String> = Vec::new();
    for form in forms() {
        let detected = detected(form.bytes.clone());
        assert!(detected.warnings.is_empty(), "{:?}", detected.warnings);
        let (found, extra) = matched(&form, &detected.fields);

        let of_form = form.name();
        for group in groups(&form) {
            let (recall, precision) = (
                recall.entry(group.clone()).or_default(),
                precision.entry(group).or_default(),
            );
            for found in &found {
                recall.add(found.is_some());
                if found.is_some() {
                    precision.add(true);
                }
            }
            extra.iter().for_each(|_| precision.add(false));
        }
        for (place, found) in form.places.iter().zip(&found) {
            let kind = sort_of(place.kind).to_owned();
            recall.entry(kind).or_default().add(found.is_some());
            if found.is_none() {
                wrong.push(format!("{of_form}: not found: {place:?}"));
            }
        }
        for at in &extra {
            let field = &detected.fields[*at];
            let rect = form.rect_on_sheet(field.rect);
            wrong.push(format!("{of_form}: no place: {:?} {rect:?}", field.kind));
            let kind = match field.kind {
                DetectedKind::Text { .. } => "places for text",
                DetectedKind::Comb { .. } => "combs",
                _ => "squares",
            };
            precision.entry(kind.to_owned()).or_default().add(false);
        }
        for field in &detected.fields {
            assert_eq!(field.rotation, form.rotation(), "{of_form}: {field:?}");
        }
        for trap in &form.traps {
            let taken = detected.fields.iter().any(|field| {
                let r = form.rect_on_sheet(field.rect);
                let (x, y) = ((r.0 + r.2) / 2.0, (r.1 + r.3) / 2.0);
                let t = trap.rect;
                t.0 <= x && x <= t.2 && t.1 - 1.0 <= y && y <= t.3 + form.em
            });
            traps.entry(trap.sort).or_default().add(taken);
        }
    }

    let mut short = below("recall", &recall);
    short.extend(below("precision", &precision));
    for (sort, tally) in &traps {
        if tally.right * 100 > tally.all * TRAPS {
            short.push(format!("{sort} taken for a place: {tally:?}"));
        }
    }
    assert!(
        short.is_empty(),
        "below the floor:\n{}\n\nof these:\n{}",
        short.join("\n"),
        wrong.join("\n")
    );
}

/// The name `label` makes, by the design's own words for it: its letters and digits in lower
/// case, in words with a low line between them, as many of the words as forty characters have
/// room for; and without one, what the place is.
fn made(label: Option<&str>, kind: DetectedKind) -> String {
    let label = label.unwrap_or_default().to_lowercase();
    let words = label.split(|c: char| !c.is_alphanumeric());
    let mut name = String::new();
    for word in words.filter(|word| !word.is_empty()) {
        let longer = [name.as_str(), word].join(if name.is_empty() { "" } else { "_" });
        if longer.chars().count() > 40 {
            break;
        }
        name = longer;
    }
    let without = match kind {
        DetectedKind::CheckBox => "check",
        _ => "text",
    };
    if name.is_empty() {
        without.to_owned()
    } else {
        name
    }
}

/// **The labels of the places on the generated forms are found at or above the design's
/// floor**: over all of them, over those of each sheet, construction, turn and script, over
/// the places of each kind, and on each form, a place that is not found having none that is
/// right. Every field's name is the one its label makes, followed by a number where another
/// has it already.
#[test]
fn labels_name_their_fields() {
    let mut labels: BTreeMap<String, Tally> = BTreeMap::new();
    let mut wrong: Vec<String> = Vec::new();
    for form in forms() {
        let fields = detected(form.bytes.clone()).fields;
        let (found, _) = matched(&form, &fields);
        let of_form = form.name();
        for (place, at) in form.places.iter().zip(found) {
            let label = at.map(|at| fields[at].label.as_deref());
            let right = label == Some(place.label.as_deref());
            let kind = sort_of(place.kind).to_owned();
            for group in groups(&form).into_iter().chain([kind]) {
                labels.entry(group).or_default().add(right);
            }
            if !right {
                wrong.push(format!("{of_form}: {:?}, not {label:?}", place.label));
            }
        }

        let mut given: BTreeSet<&str> = BTreeSet::new();
        let mut times: BTreeMap<String, usize> = BTreeMap::new();
        for field in &fields {
            let name = made(field.label.as_deref(), field.kind);
            let times = times.entry(name.clone()).or_default();
            *times += 1;
            let name = match *times {
                1 => name,
                n => format!("{name}_{n}"),
            };
            assert_eq!(field.name, name, "{of_form}: {field:?}");
            assert!(given.insert(&field.name), "{of_form}: {name} twice");
        }
    }
    let short = below("labels", &labels);
    assert!(
        short.is_empty(),
        "below the floor:\n{}\n\nof these:\n{}",
        short.join("\n"),
        wrong.join("\n")
    );
}

/// **A name that the document's form has in use is given to no place**: a field's, or that of
/// a group of them.
#[test]
fn a_name_in_use_is_given_to_no_place() {
    let form = form(
        Sort::BoxesAndCombs,
        Construction::Stroked,
        0,
        Script::LeftToRight,
        1,
    );
    let names = |bytes: Vec<u8>| -> Vec<String> {
        let fields = detected(bytes).fields.into_iter();
        fields.map(|field| field.name).collect()
    };
    let before = names(form.bytes.clone());
    let mut editor = Document::open(form.bytes.clone())
        .expect("the form opens")
        .editor();
    let corner = |n: f64| Rect {
        x0: 2.0 + 12.0 * n,
        y0: 2.0,
        x1: 12.0 + 12.0 * n,
        y1: 12.0,
    };
    for (n, name) in [before[0].clone(), format!("{}.first", before[1])]
        .into_iter()
        .enumerate()
    {
        let kind = NewFieldKind::Text {
            page: 0,
            rect: corner(n as f64),
            value: None,
            max_len: None,
        };
        editor
            .add_field(&NewField::new(&name, kind))
            .expect("the field is added");
    }
    let saved = editor.save(&WriteOptions::default());
    rewritten("a form with two fields", &form.bytes, &saved);
    let mut expected = before;
    for name in expected.iter_mut().take(2) {
        name.push_str("_2");
    }
    assert_eq!(names(saved), expected);
}

/// A box to write in, drawn in the page's lower left corner, and where it is.
const BOX: &str = "0.5 w 40 20 200 30 re S\n";
const INSIDE: (f64, f64, f64, f64) = (40.25, 20.25, 239.75, 49.75);

/// **A page that draws more lines than are read has nothing found on it, and says so**; one
/// that draws just as many is read.
#[test]
fn a_page_that_draws_too_much_says_so() {
    // Rows of short upright lines, none of which goes on in the next row.
    let crowded = |lines: usize| {
        let mut content = BOX.to_owned();
        for n in 0..lines - 4 {
            let x = 5.0 + 4.5 * (n % 128) as f64;
            let y = 80.0 + 5.5 * (n / 128) as f64;
            content += &format!("{x} {y} m {x} {} l S\n", y + 4.5);
        }
        detected(page_of(&content))
    };
    let read = crowded(MAX_TABLE_RULES);
    assert_eq!(read.warnings, []);
    let rects: Vec<_> = read.fields.iter().map(|field| field.rect).collect();
    assert_eq!(rects, [INSIDE]);
    let read = crowded(MAX_TABLE_RULES + 1);
    assert_eq!(read.warnings, [DetectionWarning::TooMuchDrawn]);
    assert!(read.fields.is_empty());
}

/// **A net finer than millimetre paper has no boxes, and the page says that it has one**;
/// what else is on the page is found.
#[test]
fn a_net_too_fine_to_read_is_passed_over() {
    let netted = |lines: usize| {
        let mut content = format!("{BOX}0.2 w\n");
        let end = 100.0 + 1.5 * (lines - 1) as f64;
        for n in 0..lines {
            let at = 100.0 + 1.5 * n as f64;
            content += &format!("100 {at} m {end} {at} l S {at} 100 m {at} {end} l S\n");
        }
        detected(page_of(&content))
    };
    // The box is a slot, and each square between the lines is one.
    let too_many = vec![DetectionWarning::TooManySlots];
    for (lines, warnings) in [(256, vec![]), (257, too_many)] {
        let read = netted(lines);
        assert_eq!(read.warnings, warnings, "{lines} lines each way");
        let rects: Vec<_> = read.fields.iter().map(|field| field.rect).collect();
        assert_eq!(rects, [INSIDE], "{lines} lines each way");
    }
}
