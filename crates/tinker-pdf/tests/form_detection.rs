//! The places flat forms leave to be filled in, found (`Page::detected_fields`,
//! `docs/design/form-detection.md`).
//!
//! The forms are generated (`flat_form_support`): each knows what was put on it, and
//! that is what is asked for (ruling 13). The floor is the design's.

mod flat_form_support;

use std::collections::BTreeMap;

use flat_form_support::{forms, page_of, Form, Kind, Place};
use tinker_pdf::form_detect::{DetectedField, DetectedFields, DetectedKind, DetectionWarning};
use tinker_pdf::tables::MAX_TABLE_RULES;
use tinker_pdf::Document;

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

/// The groups a form is counted in.
fn groups(form: &Form) -> [String; 5] {
    [
        "all".to_owned(),
        format!("{:?}", form.sort),
        format!("{:?}", form.construction),
        format!("turned {}", form.turn * 90),
        format!("{:?}", form.script),
    ]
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
        for group in groups(&form).into_iter().chain([of_form.clone()]) {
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
            let kind = match place.kind {
                Kind::Text => "places for text",
                Kind::Comb(_) => "combs",
                Kind::Check => "squares",
            };
            recall
                .entry(kind.to_owned())
                .or_default()
                .add(found.is_some());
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

    let mut short = Vec::new();
    for (name, tallies) in [("recall", &recall), ("precision", &precision)] {
        for (group, tally) in tallies {
            let floor = if group.contains(", ") {
                FORM_FLOOR
            } else {
                FLOOR
            };
            if !tally.meets(floor) {
                short.push(format!("{name} of {group}: {tally:?}"));
            }
        }
    }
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
