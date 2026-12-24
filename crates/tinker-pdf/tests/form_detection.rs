//! The places flat forms leave to be filled in, found and made fields of
//! (`Page::detected_fields`, `form_detect::create_fields`, `docs/design/form-detection.md`).
//!
//! The forms are generated (`flat_form_support`): each knows what was put on it, and
//! that is what is asked for (ruling 13). The floor is the design's.

mod flat_form_support;
mod written_support;

use std::collections::{BTreeMap, BTreeSet};

use flat_form_support::{form, forms, page_of, Construction, Form, Kind, Place, Script, Sort};
use tinker_pdf::form_detect::{
    create_fields, CreatedField, DetectedField, DetectedFields, DetectedKind, DetectionWarning,
};
use tinker_pdf::tables::MAX_TABLE_RULES;
use tinker_pdf::{
    field_flags, AddFieldError, Document, Field, FieldKind, FieldValue, NewField, NewFieldKind,
    Rect, WriteOptions,
};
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

/// What was found on a form: what it is of the generator's kinds, and where.
#[derive(Clone, Copy, Debug)]
struct Found {
    kind: Kind,
    rect: (f64, f64, f64, f64),
}

impl Found {
    fn of(field: &DetectedField) -> Found {
        let kind = match field.kind {
            DetectedKind::Text { .. } => Kind::Text,
            DetectedKind::Comb { cells } => Kind::Comb(cells),
            DetectedKind::CheckBox => Kind::Check,
            other => panic!("{other:?}"),
        };
        let rect = field.rect;
        Found { kind, rect }
    }
}

/// Whether `found`, on the sheet of `form`, is where `place` is and what it is.
fn is_at(form: &Form, found: &Found, place: &Place) -> bool {
    let (r, p) = (form.rect_on_sheet(found.rect), place.rect);
    let near = |a: f64, b: f64| (a - b).abs() <= EDGE;
    let top = match place.under {
        Some(under) => p.1 + 0.8 * form.em <= r.3 + 0.01 && r.3 <= under + 0.01,
        None => near(r.3, p.3),
    };
    found.kind == place.kind && near(r.0, p.0) && near(r.1, p.1) && near(r.2, p.2) && top
}

/// Which of `fields` are on the places of `form`: for each place the one on it, and those
/// that are on none.
fn matched(form: &Form, fields: &[Found]) -> (Vec<Option<usize>>, Vec<usize>) {
    let mut free: Vec<usize> = (0..fields.len()).collect();
    let mut found = Vec::with_capacity(form.places.len());
    for place in &form.places {
        let at = free.iter().position(|at| is_at(form, &fields[*at], place));
        found.push(at.map(|at| free.remove(at)));
    }
    (found, free)
}

/// How many of the places are found, and how many of what is found is a place, over each
/// group of forms and each kind of place.
#[derive(Default)]
struct Counted {
    recall: BTreeMap<String, Tally>,
    precision: BTreeMap<String, Tally>,
    /// What is not right.
    wrong: Vec<String>,
}

impl Counted {
    fn add(&mut self, form: &Form, fields: &[Found]) {
        let of_form = form.name();
        let (found, extra) = matched(form, fields);
        for group in groups(form) {
            let recall = self.recall.entry(group.clone()).or_default();
            let precision = self.precision.entry(group).or_default();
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
            if found.is_some() {
                self.precision.entry(kind.clone()).or_default().add(true);
            } else {
                self.wrong.push(format!("{of_form}: not found: {place:?}"));
            }
            self.recall.entry(kind).or_default().add(found.is_some());
        }
        for at in extra {
            let Found { kind, rect } = fields[at];
            let rect = form.rect_on_sheet(rect);
            self.wrong
                .push(format!("{of_form}: no place: {kind:?} {rect:?}"));
            let kind = sort_of(kind).to_owned();
            self.precision.entry(kind).or_default().add(false);
        }
    }

    /// Fails with what is below the floor, or in `short` already.
    fn hold(self, mut short: Vec<String>) {
        short.extend(below("recall", &self.recall));
        short.extend(below("precision", &self.precision));
        assert!(
            short.is_empty(),
            "below the floor:\n{}\n\nof these:\n{}",
            short.join("\n"),
            self.wrong.join("\n")
        );
    }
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
    let mut counted = Counted::default();
    let mut traps: BTreeMap<&str, Tally> = BTreeMap::new();
    for form in forms() {
        let detected = detected(form.bytes.clone());
        assert!(detected.warnings.is_empty(), "{:?}", detected.warnings);
        let found: Vec<Found> = detected.fields.iter().map(Found::of).collect();
        counted.add(&form, &found);
        for field in &detected.fields {
            assert_eq!(
                field.rotation,
                form.rotation(),
                "{}: {field:?}",
                form.name()
            );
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
    let taken = traps
        .iter()
        .filter(|(_, tally)| tally.right * 100 > tally.all * TRAPS);
    let taken = taken.map(|(sort, tally)| format!("{sort} taken for a place: {tally:?}"));
    counted.hold(taken.collect());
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
        let on: Vec<Found> = fields.iter().map(Found::of).collect();
        let (found, _) = matched(&form, &on);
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

/// What a field of a place is filled with: a character for each cell, a text, or the tick.
fn value_for(kind: DetectedKind) -> String {
    match kind {
        DetectedKind::Comb { cells } => {
            let digits = "3141592653".chars().cycle();
            digits.take(cells as usize).collect()
        }
        DetectedKind::CheckBox => "Yes".to_owned(),
        _ => "Ada36".to_owned(),
    }
}

/// What the field that was `made` of `place` is in the file, filled with `value`: what
/// `document` says of it and of its widget.
fn read_back(document: &Document, fields: &[Field], made: &CreatedField, value: &str) -> Found {
    let mut of_name = fields.iter().filter(|field| field.name == made.name);
    let field = of_name.next().expect("the field is in the file");
    assert!(of_name.next().is_none(), "{} is one field", made.name);
    assert_eq!(field.reference, made.reference);
    let is_comb = field.flags & field_flags::COMB != 0;
    let kind = match (field.kind, field.max_len) {
        (FieldKind::Text, Some(cells)) if is_comb => {
            Kind::Comb(u32::try_from(cells).expect("so many cells"))
        }
        (FieldKind::Text, None) if !is_comb => Kind::Text,
        (FieldKind::Checkbox, None) => Kind::Check,
        other => panic!("{}: {other:?}", made.name),
    };
    let value = match kind {
        Kind::Check => FieldValue::State(value.to_owned()),
        _ => FieldValue::Text(value.to_owned()),
    };
    assert_eq!(field.value, value, "{}", made.name);
    let widgets = document.page(0).expect("a page").annotations().into_iter();
    let mut widgets = widgets.filter(|on_page| on_page.reference == Some(field.widgets[0]));
    let rect = widgets.next().expect("its widget is on the page").rect;
    Found { kind, rect }
}

/// The characters printed on the first page of `document`, each with the middle of its box.
fn printed(document: &Document) -> Vec<(String, (f64, f64))> {
    let text = document.page(0).expect("a page").text();
    let lines = text.blocks().iter().flat_map(|block| &block.lines);
    let characters = lines.flat_map(|line| &line.chars).map(|c| {
        let (x0, y0, x1, y1) = c.quad.bounds();
        (c.text.clone(), ((x0 + x1) / 2.0, (y0 + y1) / 2.0))
    });
    characters.collect()
}

/// **The fields made of what is detected meet the design's floor, and each of them fills**:
/// recall and precision are those of the fields that the saved file has. What is filled in
/// stands in its place and runs the way that is written in, a comb's characters each in its
/// own cell; and nothing is found where a field stands.
#[test]
fn detected_fields_meet_the_floor() {
    let mut counted = Counted::default();
    for form in forms() {
        let of_form = form.name();
        let flat = Document::open(form.bytes.clone()).expect("the form opens");
        let places = flat.page(0).expect("a page").detected_fields().fields;
        let mut editor = flat.editor();
        let made = create_fields(&mut editor, 0, &places).expect("a field of each place");
        assert_eq!(made.len(), places.len(), "{of_form}");
        for (place, made) in places.iter().zip(&made) {
            assert_eq!(made.name, place.name, "{of_form}");
            let filled = editor.fill_field(&made.name, &value_for(place.kind));
            assert_eq!(filled, Ok(vec![]), "{of_form}: {}", made.name);
        }

        let saved = editor.save(&WriteOptions::default());
        let filled = rewritten(&of_form, &form.bytes, &saved);
        let fields = filled.form_fields();
        let found = places.iter().zip(&made).map(|(place, made)| {
            let found = read_back(&filled, &fields, made, &value_for(place.kind));
            let look = filled.field_look(made.reference).expect("a widget");
            assert_eq!(look.rotation, form.rotation(), "{of_form}: {}", made.name);
            found
        });
        counted.add(&form, &found.collect::<Vec<_>>());
        let again = filled.page(0).expect("a page").detected_fields().fields;
        assert!(again.is_empty(), "{of_form}: found again: {again:?}");

        // What the widgets show, as a part of the page.
        let mut editor = filled.editor();
        editor.flatten_annotations(0).expect("a page");
        let flattened = editor.save(&WriteOptions::default());
        let flattened = Document::open(flattened).expect("the flattened form opens");
        // Some lines to write on are characters themselves.
        let bits = |(x, y): (f64, f64)| (x.to_bits(), y.to_bits());
        let before = printed(&flat).into_iter().map(|(c, at)| (c, bits(at)));
        let before: BTreeSet<(String, (u64, u64))> = before.collect();
        let mut characters = printed(&flattened);
        characters.retain(|(c, at)| !before.contains(&(c.clone(), bits(*at))));
        for place in places.iter().filter(|p| p.kind != DetectedKind::CheckBox) {
            let (x0, y0, x1, y1) = place.rect;
            // How far along the place a point of it is.
            let along = |x: f64, y: f64| match place.rotation {
                0 => (x - x0) / (x1 - x0),
                90 => (y - y0) / (y1 - y0),
                180 => (x1 - x) / (x1 - x0),
                _ => (y1 - y) / (y1 - y0),
            };
            let within = characters
                .iter()
                .filter(|(_, (x, y))| (x0..=x1).contains(x) && (y0..=y1).contains(y));
            let within = within.map(|(c, (x, y))| (along(*x, *y), c.as_str()));
            let mut within: Vec<(f64, &str)> = within.collect();
            within.sort_by(|a, b| a.0.total_cmp(&b.0));
            let text: String = within.iter().map(|(_, c)| *c).collect();
            assert_eq!(text, value_for(place.kind), "{of_form}: {place:?}");
            if let DetectedKind::Comb { cells } = place.kind {
                for (cell, (at, _)) in within.iter().enumerate() {
                    let cell = cell as f64 / f64::from(cells);
                    let within = cell..cell + 1.0 / f64::from(cells);
                    assert!(within.contains(at), "{of_form}: {at} in {within:?}");
                }
            }
        }
    }
    counted.hold(Vec::new());
}

/// **The fields of two pages that ask for the same things each have a name of their own**, and
/// where one place is none that a field can be made of, none is made of any.
#[test]
fn fields_are_made_all_or_none_and_each_is_named_once() {
    let form = form(
        Sort::BoxesAndCombs,
        Construction::Stroked,
        0,
        Script::LeftToRight,
        1,
    );
    let one = Document::open(form.bytes.clone()).expect("the form opens");
    let mut editor = one.editor();
    editor.import_page(one.cos(), 0, 1).expect("the page again");
    let twice = editor.save(&WriteOptions::default());
    let document = Document::open(twice.clone()).expect("a form twice");
    let places = |page: u32| {
        let page = document.page(page).expect("a page");
        let mut places = page.detected_fields().fields;
        // One in a group, as a caller may have it.
        places[0].name = "person.first".to_owned();
        places
    };

    let mut editor = document.editor();
    let mut given: Vec<Vec<String>> = Vec::new();
    for page in 0..2 {
        let made = create_fields(&mut editor, page, &places(page)).expect("fields");
        given.push(made.into_iter().map(|made| made.name).collect());
    }
    let first: Vec<String> = places(0).into_iter().map(|place| place.name).collect();
    assert_eq!(given[0], first);
    // Each is that of its label, with the next number that is free.
    let mut times: BTreeMap<String, usize> = BTreeMap::new();
    let mut expected = Vec::new();
    for (place, name) in places(0).iter().zip(&first) {
        let own = match place.name.as_str() {
            "person.first" => "person.first".to_owned(),
            _ => made(place.label.as_deref(), place.kind),
        };
        let of_label = |name: &&String| {
            let rest = name.strip_prefix(own.as_str());
            rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('_'))
        };
        let next = times
            .entry(own.clone())
            .or_insert_with(|| first.iter().filter(of_label).count());
        *next += 1;
        expected.push(format!("{own}_{next}"));
        assert!(name.starts_with(&own));
    }
    assert_eq!(given[1], expected);
    let saved = editor.save(&WriteOptions::default());
    let saved = rewritten("a form twice, with its fields", &twice, &saved);
    let there = saved.form_fields().into_iter().map(|field| field.name);
    let there: BTreeSet<String> = there.collect();
    assert_eq!(there.len(), given[0].len() + given[1].len());

    let refused = |page: u32, change: fn(&mut DetectedField)| {
        let mut places = places(0);
        places.iter_mut().skip(3).take(1).for_each(change);
        let mut editor = document.editor();
        let refused = create_fields(&mut editor, page, &places).map_err(|refused| refused.reason);
        assert!(!editor.is_dirty(), "nothing is written");
        refused
    };
    for (page, change, reason) in [
        (
            2,
            (|_| {}) as fn(&mut DetectedField),
            AddFieldError::NoSuchPage(2),
        ),
        (
            0,
            |place| place.rect.2 = place.rect.0,
            AddFieldError::RectUnusable,
        ),
        (
            0,
            |place| place.rotation = 45,
            AddFieldError::RotationUnusable,
        ),
        (0, |place| place.name.clear(), AddFieldError::NameMalformed),
        (
            0,
            |place| place.kind = DetectedKind::Comb { cells: 0 },
            AddFieldError::FlagsContradictKind,
        ),
    ] {
        assert_eq!(refused(page, change), Err(reason));
    }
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
