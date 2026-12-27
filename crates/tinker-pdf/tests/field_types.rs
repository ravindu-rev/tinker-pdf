//! The types of field a form is made of (12.7.4), each created by
//! [`DocumentEditor::add_field`], saved, read again and drawn.
//!
//! What a widget says of its look is read back by [`Document::field_look`] and
//! [`Document::button_face`] as it was given, and what is drawn is looked for by its
//! colours: a ground, a border, a text and an icon that share none are each found where
//! the layout has them. The fields name Helvetica, which nothing embeds, so the pages are
//! drawn with `render_support`'s synthetic face standing in for it.

#![cfg_attr(
    not(feature = "full"),
    allow(
        dead_code,
        unused_imports,
        unused_variables,
        reason = "a build that leaves some of the parts out runs the tests of the others"
    )
)]

use std::sync::Arc;

use tinker_pdf::{
    field_flags, form_data, AddFieldError, Bitmap, ButtonFace, CaptionPlace, ChoiceOption, Dict,
    DigestAlgorithm, Document, DocumentBuilder, DocumentEditor, Field, FieldBorder,
    FieldBorderStyle, FieldKind, FieldLook, FieldValue, FillError, FormXObject, ImageData,
    NewField, NewFieldKind, ObjRef, RadioButton, Rect, RenderOptions, SimpleFontProvider,
    WriteMode, WriteOptions,
};
#[cfg(feature = "signing")]
use tinker_pdf::{SignRefused, Signer, SigningRequest, SigningTarget};

mod render_support;
use render_support::{curvy_font, pixel};
mod written_support;
use written_support::authored;

/// How wide and how high the page of a form is.
const PAGE: f64 = 400.0;
/// How many pixels a unit of it is drawn as.
const SCALE: f64 = 2.0;

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Rect {
    Rect { x0, y0, x1, y1 }
}

/// A document of one empty page.
fn blank() -> Document {
    let mut builder = DocumentBuilder::new();
    builder.add_page(PAGE, PAGE, |_| {});
    authored("an empty page", builder.finish())
}

/// What `editor` holds, saved each way and held as a document this engine wrote alone.
fn saved(label: &str, editor: &DocumentEditor) -> [Document; 2] {
    [WriteMode::Incremental, WriteMode::Rewrite].map(|mode| {
        let options = WriteOptions {
            mode,
            ..WriteOptions::default()
        };
        authored(&format!("{label}, {mode:?}"), editor.save(&options))
    })
}

/// The page of a form as it is drawn.
struct Drawn(Bitmap);

impl Drawn {
    fn of(document: Document) -> Drawn {
        let face = SimpleFontProvider::new(curvy_font());
        let document = document.with_fonts(Arc::new(face));
        let options = RenderOptions {
            scale: SCALE,
            ..RenderOptions::default()
        };
        Drawn(document.page(0).expect("a page").render(&options))
    }

    /// The colour at a point of the page.
    fn at(&self, x: f64, y: f64) -> (u8, u8, u8) {
        pixel(&self.0, (x * SCALE) as u32, ((PAGE - y) * SCALE) as u32)
    }

    /// The box, in units of the page, round every pixel in `area` of a colour that `is` one
    /// looked for.
    fn find(&self, area: Rect, is: impl Fn((u8, u8, u8)) -> bool) -> Option<Rect> {
        let mut found: Option<Rect> = None;
        let [left, right] = [area.x0, area.x1].map(|x| (x * SCALE) as u32);
        let [top, foot] = [area.y1, area.y0].map(|y| ((PAGE - y) * SCALE) as u32);
        for row in top..foot {
            for column in left..right {
                if !is(pixel(&self.0, column, row)) {
                    continue;
                }
                let [x0, x1] = [column, column + 1].map(|x| f64::from(x) / SCALE);
                let [y0, y1] = [row + 1, row].map(|y| PAGE - f64::from(y) / SCALE);
                let so_far = found.unwrap_or(rect(x0, y0, x1, y1));
                found = Some(Rect {
                    x0: so_far.x0.min(x0),
                    y0: so_far.y0.min(y0),
                    x1: so_far.x1.max(x1),
                    y1: so_far.y1.max(y1),
                });
            }
        }
        found
    }
}

fn is_blue((r, g, b): (u8, u8, u8)) -> bool {
    r < 90 && g < 90 && b > 150
}

fn is_red((r, g, b): (u8, u8, u8)) -> bool {
    r > 200 && g < 60 && b < 60
}

/// Yellow with a green border two units wide, and blue in it.
fn coloured() -> FieldLook {
    FieldLook {
        background: Some(vec![1.0, 1.0, 0.0]),
        border: Some(FieldBorder {
            colour: vec![0.0, 0.5, 0.0],
            width: 2.0,
            style: FieldBorderStyle::Solid,
        }),
        text: vec![0.0, 0.0, 1.0],
        ..FieldLook::default()
    }
}

const YELLOW: (u8, u8, u8) = (255, 255, 0);
const GREEN: (u8, u8, u8) = (0, 128, 0);

/// The field `name`.
fn field(document: &Document, name: &str) -> Field {
    let mut fields = document.form_fields().into_iter();
    let field = fields.find(|field| field.name == name);
    field.unwrap_or_else(|| panic!("{name} is a field"))
}

/// A form that is a red square ten units wide.
fn red_square(editor: &mut DocumentEditor) -> ObjRef {
    let form = FormXObject {
        bbox: [0.0, 0.0, 10.0, 10.0],
        matrix: None,
        group: None,
        content: b"1 0 0 rg\n0 0 10 10 re\nf\n",
    };
    editor.add_form(&form, Dict::new()).expect("a form")
}

/// AN-14.1: a push button has a caption, an icon or both, the one where it is said to be
/// beside the other (12.5.6.19 Table 189); and a field of any type has a ground and a border
/// in the colours it is given.
#[test]
fn push_buttons_create_and_draw() {
    let mut editor = blank().editor();
    let icon = red_square(&mut editor);
    let caption = || "Save".to_owned();
    let both = |place: CaptionPlace| ButtonFace::Both {
        caption: caption(),
        icon,
        place,
    };
    let mut faces = vec![ButtonFace::Caption(caption()), ButtonFace::Icon(icon)];
    faces.extend(CaptionPlace::ALL.map(both));
    let place = |at: usize| {
        let (column, row) = ((at % 3) as f64, (at / 3) as f64);
        let (x, y) = (10.0 + 130.0 * column, 10.0 + 70.0 * row);
        rect(x, y, x + 120.0, y + 60.0)
    };
    for (at, face) in faces.iter().enumerate() {
        let kind = NewFieldKind::PushButton {
            page: 0,
            rect: place(at),
            face: face.clone(),
        };
        let mut button = NewField::new(format!("button{at}"), kind);
        button.look = coloured();
        editor.add_field(&button).expect("a button is made");
    }

    for document in saved("push buttons", &editor) {
        for (at, face) in faces.iter().enumerate() {
            let Field { widgets, kind, .. } = field(&document, &format!("button{at}"));
            assert_eq!((widgets.len(), kind), (1, FieldKind::PushButton));
            assert_eq!(document.button_face(widgets[0]).as_ref(), Some(face));
            assert_eq!(document.field_look(widgets[0]), Some(coloured()));
        }
        let drawn = Drawn::of(document);
        for (at, face) in faces.iter().enumerate() {
            let place = place(at);
            assert_eq!(drawn.at(place.x0 + 1.0, place.y0 + 30.0), GREEN, "{face:?}");
            assert_eq!(drawn.at(place.x0 + 3.0, place.y0 + 3.0), YELLOW, "{face:?}");
            let text = drawn.find(place, is_blue);
            let icon = drawn.find(place, is_red);
            assert_eq!(text.is_some(), face.caption().is_some(), "{face:?}");
            assert_eq!(icon.is_some(), face.icon().is_some(), "{face:?}");
            let middle = (place.x0 + 60.0, place.y0 + 30.0);
            let is_near = |a: f64, b: f64| (a - b).abs() < 2.5;
            let is_central = |found: Rect| {
                is_near((found.x0 + found.x1) / 2.0, middle.0)
                    && is_near((found.y0 + found.y1) / 2.0, middle.1)
            };
            match (face, text, icon) {
                (ButtonFace::Caption(_), Some(text), None) => assert!(is_central(text)),
                (ButtonFace::Icon(_), None, Some(icon)) => {
                    assert!(is_central(icon));
                    // As high as the box is inside its border, in proportion.
                    assert!(is_near(icon.y1 - icon.y0, 56.0) && is_near(icon.x1 - icon.x0, 56.0));
                }
                (ButtonFace::Both { place, .. }, Some(text), Some(icon)) => match place {
                    CaptionPlace::Below => assert!(text.y1 <= icon.y0, "{text:?} {icon:?}"),
                    CaptionPlace::Above => assert!(text.y0 >= icon.y1, "{text:?} {icon:?}"),
                    CaptionPlace::Right => assert!(text.x0 >= icon.x1, "{text:?} {icon:?}"),
                    CaptionPlace::Left => assert!(text.x1 <= icon.x0, "{text:?} {icon:?}"),
                    CaptionPlace::Over => assert!(is_central(text) && is_central(icon)),
                },
                found => panic!("{found:?}"),
            }
        }
    }
    an_image_is_an_icon();
    every_field_has_a_ground_and_a_border();
}

/// An image goes on a button as a form that draws it.
fn an_image_is_an_icon() {
    let mut editor = blank().editor();
    let image = ImageData::Rgb8 {
        width: 2,
        height: 1,
        data: &[255, 0, 0, 0, 0, 255],
    };
    let image = editor.add_image(&image).expect("an image");
    let place = rect(10.0, 10.0, 130.0, 70.0);
    let kind = NewFieldKind::PushButton {
        page: 0,
        rect: place,
        face: ButtonFace::Icon(image),
    };
    let made = editor.add_field(&NewField::new("picture", kind));
    made.expect("a button is made");
    for document in saved("an image on a button", &editor) {
        let widget = field(&document, "picture").widgets[0];
        let Some(ButtonFace::Icon(form)) = document.button_face(widget) else {
            panic!("an icon is read back");
        };
        assert_ne!(form, image, "the icon is a form, and draws the image");
        let drawn = Drawn::of(document);
        assert!(is_red(drawn.at(20.0, 40.0)));
        assert!(is_blue(drawn.at(120.0, 40.0)));
    }
}

/// Every type of field with the look [`coloured`] is, and none of a field that is given none.
fn every_field_has_a_ground_and_a_border() {
    let mut editor = blank().editor();
    let place = |at: usize| {
        let y = 10.0 + 40.0 * at as f64;
        rect(10.0, y, 110.0, y + 30.0)
    };
    let button = |at: usize, export: &str| RadioButton {
        export: export.to_owned(),
        page: 0,
        rect: place(at),
    };
    let value = || Some("Ada".to_owned());
    let choice = |at: usize, combo: bool| NewFieldKind::Choice {
        page: 0,
        rect: place(at),
        options: vec!["Ada".to_owned(), "Grace".to_owned()],
        combo,
        editable: false,
        value: value(),
    };
    let checkbox = |at: usize, checked: bool| NewFieldKind::Checkbox {
        page: 0,
        rect: place(at),
        export: "Yes".to_owned(),
        checked,
    };
    // Each with where its widgets are, and whether each shows something in blue.
    let kinds = [
        (
            NewFieldKind::Text {
                page: 0,
                rect: place(0),
                value: value(),
                max_len: None,
            },
            vec![(0, true)],
        ),
        (checkbox(1, true), vec![(1, true)]),
        (checkbox(2, false), vec![(2, false)]),
        (
            NewFieldKind::Radio {
                buttons: vec![button(3, "a"), button(4, "b")],
                selected: Some("b".to_owned()),
            },
            vec![(3, false), (4, true)],
        ),
        (choice(5, true), vec![(5, true)]),
        (choice(6, false), vec![(6, true)]),
    ];
    for (at, (kind, _)) in kinds.iter().enumerate() {
        let mut field = NewField::new(format!("field{at}"), kind.clone());
        field.look = coloured();
        editor.add_field(&field).expect("a field is made");
    }
    for document in saved("fields with grounds and borders", &editor) {
        for at in 0..kinds.len() {
            for widget in field(&document, &format!("field{at}")).widgets {
                assert_eq!(document.field_look(widget), Some(coloured()), "field{at}");
                assert_eq!(document.button_face(widget), None, "field{at}");
            }
        }
        let drawn = Drawn::of(document);
        for (kind, widgets) in &kinds {
            for (at, shows) in widgets {
                let place = place(*at);
                // A radio button is a circle in the middle of its box.
                let (edge, ground) = match kind {
                    NewFieldKind::Radio { .. } => ((36.0, 15.0), (39.0, 15.0)),
                    _ => ((1.0, 15.0), (3.0, 3.0)),
                };
                let colour = |(x, y): (f64, f64)| drawn.at(place.x0 + x, place.y0 + y);
                assert_eq!(colour(edge), GREEN, "{kind:?}");
                assert_eq!(colour(ground), YELLOW, "{kind:?}");
                let blue = drawn.find(place, is_blue);
                assert_eq!(blue.is_some(), *shows, "{kind:?}: {blue:?}");
            }
        }
    }
}

/// AN-25.4: what is filled in a field runs the way its look is turned (12.5.6.19 Table 189's
/// `/R`), from the side of its box where that begins and in the middle across it; and a check
/// box that is given a border of no width draws its mark and no frame.
#[test]
fn a_field_is_filled_the_way_it_is_turned() {
    let mut editor = blank().editor();
    let turns: [u16; 4] = [0, 90, 180, 270];
    let place = |at: usize| {
        let x = 10.0 + 70.0 * at as f64;
        rect(x, 100.0, x + 60.0, 160.0)
    };
    let look = |rotation: u16| FieldLook {
        text: vec![0.0, 0.0, 1.0],
        rotation,
        ..FieldLook::default()
    };
    for (at, rotation) in turns.into_iter().enumerate() {
        let kind = NewFieldKind::Text {
            page: 0,
            rect: place(at),
            value: None,
            max_len: None,
        };
        let mut text = NewField::new(format!("turned {rotation}"), kind);
        text.look = look(rotation);
        text.font_size = 10.0;
        editor.add_field(&text).expect("a text field is made");
        assert_eq!(editor.fill_field(&text.name, "AAAA"), Ok(vec![]));
    }
    // One that is off, and one that is on.
    let square = |at: usize| {
        let x = 10.0 + 30.0 * at as f64;
        rect(x, 20.0, x + 20.0, 40.0)
    };
    let no_line = FieldLook {
        border: Some(FieldBorder {
            width: 0.0,
            ..FieldBorder::new(vec![0.0])
        }),
        ..look(90)
    };
    for (at, checked) in [false, true].into_iter().enumerate() {
        let kind = NewFieldKind::Checkbox {
            page: 0,
            rect: square(at),
            export: "Yes".to_owned(),
            checked,
        };
        let mut check = NewField::new(format!("check {at}"), kind);
        check.look = no_line.clone();
        editor.add_field(&check).expect("a check box is made");
    }

    for document in saved("turned fields", &editor) {
        for rotation in turns {
            let widget = field(&document, &format!("turned {rotation}")).widgets[0];
            assert_eq!(document.field_look(widget), Some(look(rotation)));
        }
        let widget = field(&document, "check 0").widgets[0];
        assert_eq!(document.field_look(widget), Some(no_line.clone()));
        let drawn = Drawn::of(document);
        for (at, rotation) in turns.into_iter().enumerate() {
            let place = place(at);
            let ink = drawn.find(place, is_blue).expect("a text");
            let (left, right) = (ink.x0 - place.x0, place.x1 - ink.x1);
            let (foot, top) = (ink.y0 - place.y0, place.y1 - ink.y1);
            let (begins, ends, over, under) = match rotation {
                0 => (left, right, top, foot),
                90 => (foot, top, left, right),
                180 => (right, left, foot, top),
                _ => (top, foot, right, left),
            };
            let told = format!("{rotation}: {ink:?} in {place:?}");
            assert!((1.0..5.0).contains(&begins) && ends > 10.0, "{told}");
            assert!((over - under).abs() < 5.0 && over > 15.0, "{told}");
        }
        let is_ink = |colour: (u8, u8, u8)| colour != (255, 255, 255);
        assert_eq!(drawn.find(square(0), is_ink), None);
        assert!(drawn.find(square(1), is_blue).is_some());
    }
}

/// The options of a list, each a letter longer than the one before it, so that how long a row
/// is says which option it shows.
fn options() -> Vec<ChoiceOption> {
    let option = |letters: usize| {
        let option = ChoiceOption::new("A".repeat(letters));
        option.exported_as(format!("option {letters}"))
    };
    (1..=8).map(option).collect()
}

/// How high a row is at a size of ten units (`docs/design/annotation-looks.md`).
const ROW: f64 = 11.5;
/// How many rows the lists of this suite have room for.
const ROWS: usize = 4;
/// A quarter of the way from yellow to blue.
const BAND: (u8, u8, u8) = (191, 191, 64);

/// What each row of the list box at `place` shows, [`coloured`] as it is: how many letters the
/// option has, and whether it is on a band.
fn rows(drawn: &Drawn, place: Rect) -> Vec<(usize, bool)> {
    let row = |row: usize| {
        let top = place.y1 - 4.0 - ROW * row as f64;
        let text = drawn.find(rect(place.x0, top - ROW, place.x1, top), is_blue);
        let text = text.unwrap_or_else(|| panic!("row {row} is empty"));
        let letters = (text.x1 - place.x0 - 4.0) / 6.67;
        let beside = drawn.at(place.x1 - 3.0, top - ROW / 2.0);
        assert!([BAND, YELLOW].contains(&beside), "row {row}: {beside:?}");
        (letters.round() as usize, beside == BAND)
    };
    (0..ROWS).map(row).collect()
}

/// A choice field by its name, with its value, the places of what is selected, that of its
/// first row, and what it is exported as.
type Chosen = (&'static str, FieldValue, Vec<usize>, usize, FieldValue);

/// AN-14.2: a list box has its options in a column, those that are selected on bands, from the
/// one it says is the first. What is selected is said as the options' texts, told apart by
/// `/I`, and exported as their export values (12.7.4.4 Table 231).
#[test]
fn list_boxes_create_fill_and_draw() {
    let place = |at: usize| {
        let y = 10.0 + 70.0 * at as f64;
        rect(10.0, y, 110.0, y + 8.0 + ROW * ROWS as f64)
    };
    let list = |at: usize, selected: &[usize], top: usize| NewFieldKind::ListBox {
        page: 0,
        rect: place(at),
        options: options(),
        selected: selected.to_vec(),
        top,
    };
    let make = |name: &str, kind: NewFieldKind, flags: i64| {
        let mut field = NewField::new(name, kind);
        field.look = coloured();
        field.font_size = 10.0;
        field.flags = flags;
        field
    };
    let mut editor = blank().editor();
    let several = field_flags::MULTI_SELECT;
    for (field, refused) in [
        (
            make("list", list(0, &[8], 0), 0),
            AddFieldError::SelectionUnusable,
        ),
        (
            make("list", list(0, &[], 8), 0),
            AddFieldError::SelectionUnusable,
        ),
        (
            make("list", list(0, &[0, 1], 0), 0),
            AddFieldError::SelectionUnusable,
        ),
        (
            make("list", list(0, &[0], 0), field_flags::EDIT),
            AddFieldError::FlagsContradictKind,
        ),
    ] {
        assert_eq!(editor.add_field(&field), Err(refused));
        assert!(!editor.is_dirty());
    }
    let combo = NewFieldKind::ComboBox {
        page: 0,
        rect: rect(150.0, 10.0, 250.0, 30.0),
        options: options(),
        editable: false,
        value: Some("option 3".to_owned()),
    };
    for field in [
        make("one", list(0, &[1], 0), 0),
        make("many", list(1, &[4, 2], 2), several),
        make("none", list(2, &[], 5), 0),
        make("combo", combo, 0),
    ] {
        editor.add_field(&field).expect("a field is made");
    }

    let text = |letters: usize| FieldValue::Text("A".repeat(letters));
    let export = |letters: usize| FieldValue::Text(format!("option {letters}"));
    let texts = |letters: [usize; 2]| FieldValue::Many(letters.map(|l| "A".repeat(l)).to_vec());
    let exports = |letters: [usize; 2]| {
        FieldValue::Many(letters.map(|letters| format!("option {letters}")).to_vec())
    };
    let made: [Chosen; 4] = [
        ("one", text(2), vec![1], 0, export(2)),
        ("many", texts([3, 5]), vec![2, 4], 2, exports([3, 5])),
        ("none", FieldValue::None, vec![], 5, FieldValue::None),
        ("combo", text(3), vec![2], 0, export(3)),
    ];
    let shown = [
        [(1, false), (2, true), (3, false), (4, false)],
        [(3, true), (4, false), (5, true), (6, false)],
    ];
    let holds = |label: &str,
                 editor: &DocumentEditor,
                 said: &[Chosen; 4],
                 shown: &[[(usize, bool); ROWS]; 2]| {
        let documents = saved(label, editor);
        for document in &documents {
            for (name, value, selected, top, exported) in said {
                let is = field(document, name);
                let texts: Vec<String> = options().into_iter().map(|is| is.text).collect();
                assert_eq!(is.options, texts, "{name}");
                assert_eq!(is.export_of(0), Some("option 1"), "{name}");
                assert_eq!((&is.value, &is.selected), (value, selected), "{name}");
                assert_eq!(
                    (is.top_index, &is.exported_value()),
                    (*top, exported),
                    "{name}"
                );
            }
        }
        let [_, rewritten] = documents;
        let drawn = Drawn::of(rewritten.clone());
        for (at, shown) in shown.iter().enumerate() {
            assert_eq!(rows(&drawn, place(at)), *shown, "{label}: {at}");
        }
        rewritten
    };
    let document = holds("list boxes", &editor, &made, &shown);

    // What is not in sight is brought there, by no more than it takes: the first of those
    // selected to the foot of the list, or to its head.
    let mut editor = document.editor();
    assert_eq!(editor.fill_field("one", "option 7"), Ok(Vec::new()));
    assert_eq!(editor.select_options("many", &[7, 1]), Ok(Vec::new()));
    assert_eq!(editor.fill_field("none", "AAAAAA"), Ok(Vec::new()));
    assert_eq!(editor.select_options("combo", &[]), Ok(Vec::new()));
    let refused = Err(FillError::ValueRefused);
    assert_eq!(editor.select_options("one", &[0, 1]), refused);
    assert_eq!(editor.select_options("many", &[8]), refused);
    assert_eq!(editor.fill_field("none", "option 9"), refused);
    let filled = [
        ("one", text(7), vec![6], 3, export(7)),
        ("many", texts([2, 8]), vec![1, 7], 1, exports([2, 8])),
        ("none", text(6), vec![5], 5, export(6)),
        ("combo", FieldValue::None, vec![], 0, FieldValue::None),
    ];
    let scrolled = [
        [(4, false), (5, false), (6, false), (7, true)],
        [(2, true), (3, false), (4, false), (5, false)],
    ];
    let filled = holds("filled list boxes", &editor, &filled, &scrolled);

    // The data of the one goes into the other, several values and all, and a reset puts back
    // what each was made with. A list is scrolled no further than it was where that shows it.
    let data = form_data::FormData::from_fields(&document.form_fields());
    let mut editor = filled.editor();
    form_data::apply(&mut editor, &data).expect("it is taken");
    let mut back = made;
    back[0].3 = 1;
    back[1].3 = 1;
    let shown = [
        [(2, true), (3, false), (4, false), (5, false)],
        [(2, false), (3, true), (4, false), (5, true)],
    ];
    let mut imported = back.clone();
    imported[2] = ("none", text(6), vec![5], 5, export(6));
    let imported = holds("imported list boxes", &editor, &imported, &shown);
    let mut editor = imported.editor();
    assert!(editor.reset_form().is_empty());
    holds("reset list boxes", &editor, &back, &shown);
}

/// Signs whatever it is given with the digest of it, which is no signature.
struct Seal;

#[cfg(feature = "signing")]
impl Signer for Seal {
    fn digest_algorithm(&self) -> DigestAlgorithm {
        DigestAlgorithm::Sha256
    }

    fn sign(&self, digest: &[u8]) -> Result<Vec<u8>, SignRefused> {
        Ok(digest.to_vec())
    }
}

/// A rich text string of `lines`, as this engine writes one (12.7.3.4 Table 224).
fn rich(lines: &str) -> String {
    format!(
        "<?xml version=\"1.0\"?><body xmlns=\"http://www.w3.org/1999/xhtml\" \
         xmlns:xfa=\"http://www.xfa.org/schema/xfa-data/1.0/\" xfa:contentType=\"text/html\" \
         xfa:APIVersion=\"tinker-pdf:1.0\" xfa:spec=\"2.4\">{lines}</body>"
    )
}

/// AN-14.3: a text field is what its flags say (12.7.4.3 Table 228) — a comb with a character
/// to each of its cells, a password that is drawn as asterisks, the name of a file, or rich
/// text that is said beside its value — and a signature field is made without a signature and
/// signed where it is (12.7.4.5).
#[cfg(feature = "signing")]
#[test]
fn special_text_fields_create_fill_and_draw() {
    use field_flags::{COMB, FILE_SELECT, MULTILINE, PASSWORD, RICH_TEXT};
    /// How many cells the comb has, and how wide each is.
    const CELLS: (usize, f64) = (8, 15.0);
    /// How wide a letter of the comb is at ten units.
    const LETTER: f64 = 6.67;

    let place = |at: usize| {
        let y = 10.0 + 40.0 * at as f64;
        rect(10.0, y, 10.0 + CELLS.0 as f64 * CELLS.1, y + 24.0)
    };
    let text = |at: usize, value: &str, max_len: Option<u32>| NewFieldKind::Text {
        page: 0,
        rect: place(at),
        value: Some(value.to_owned()),
        max_len,
    };
    let make = |name: &str, kind: NewFieldKind, flags: i64| {
        let mut field = NewField::new(name, kind);
        field.look = coloured();
        field.font_size = 10.0;
        field.flags = flags;
        field
    };
    let mut editor = blank().editor();
    for (cells, flags) in [
        (None, 0),
        (Some(0), 0),
        (Some(8), MULTILINE),
        (Some(8), PASSWORD),
        (Some(8), FILE_SELECT),
    ] {
        let field = make("comb", text(0, "", cells), COMB | flags);
        let refused = Err(AddFieldError::FlagsContradictKind);
        assert_eq!(editor.add_field(&field), refused, "{cells:?} {flags}");
    }
    let sign = |rect: Rect| NewFieldKind::Signature { page: 0, rect };
    let flat = make("flat", sign(rect(10.0, 10.0, 10.0, 30.0)), 0);
    assert_eq!(editor.add_field(&flat), Err(AddFieldError::RectUnusable));
    assert!(!editor.is_dirty());

    for field in [
        make("letters", text(0, "AAA", None), 0),
        make("comb", text(1, "AAA", Some(8)), COMB),
        make("stars", text(2, "******", None), 0),
        make("password", text(3, "secret", None), PASSWORD),
        make("file", text(4, "/reports/A.pdf", None), FILE_SELECT),
        make("rich", text(5, "A & A", None), RICH_TEXT),
        make("seen", sign(place(6)), 0),
        make("unseen", sign(rect(0.0, 0.0, 0.0, 0.0)), 0),
    ] {
        editor.add_field(&field).expect("a field is made");
    }

    // The values of the text fields, what the one of rich text says, and how many cells of the
    // comb have a letter, in a document that is saved and read again.
    let holds = |document: &Document, values: [&str; 6], rich: &str, cells: usize| {
        let names = ["letters", "comb", "stars", "password", "file", "rich"];
        for (name, value) in names.into_iter().zip(values) {
            let is = field(document, name);
            assert_eq!(is.kind, FieldKind::Text, "{name}");
            assert_eq!(is.value, FieldValue::Text(value.to_owned()), "{name}");
            let said = (name == "rich").then_some(rich);
            assert_eq!(is.rich_value.as_deref(), said, "{name}");
            let style = "font-family:Helvetica;font-size:10pt;color:#0000FF";
            let style = (name == "rich").then_some(style);
            assert_eq!(is.default_style.as_deref(), style, "{name}");
        }
        for name in ["seen", "unseen"] {
            assert_eq!(field(document, name).kind, FieldKind::Signature);
        }
        let drawn = Drawn::of(document.clone());
        // A letter stands in the middle of its cell, wherever its ink is from its origin.
        let letters = place(0);
        let first = rect(
            letters.x0,
            letters.y0,
            letters.x0 + 4.0 + LETTER,
            letters.y1,
        );
        let ink = drawn.find(first, is_blue).expect("a letter").x0 - letters.x0 - 4.0;
        let comb = place(1);
        for cell in 0..CELLS.0 {
            let x = comb.x0 + CELLS.1 * cell as f64;
            let found = drawn.find(rect(x, comb.y0, x + CELLS.1, comb.y1), is_blue);
            assert_eq!(found.is_some(), cell < cells, "cell {cell}");
            if let Some(found) = found {
                let letter = x + (CELLS.1 - LETTER) / 2.0 + ink;
                assert!(
                    (found.x0 - letter).abs() <= 0.5,
                    "{found:?} is not at {letter}"
                );
            }
        }
        // A password is drawn as that many asterisks are.
        let (stars, password) = (place(2), place(3));
        for (down, across) in (0..48).flat_map(|down| (0..240).map(move |across| (down, across))) {
            let point = |place: Rect| {
                let (x, y) = (f64::from(across) / SCALE, f64::from(down) / SCALE);
                drawn.at(place.x0 + x + 0.25, place.y0 + y + 0.25)
            };
            assert_eq!(point(stars), point(password), "{across} {down}");
        }
        for at in [4, 5] {
            assert!(drawn.find(place(at), is_blue).is_some(), "{at}");
        }
        let seen = place(6);
        assert_eq!(drawn.at(seen.x0 + 1.0, seen.y0 + 12.0), GREEN);
        assert_eq!(drawn.at(seen.x0 + 60.0, seen.y0 + 12.0), YELLOW);
    };
    let made = ["AAA", "AAA", "******", "secret", "/reports/A.pdf", "A & A"];
    let said = rich("<p>A &amp; A</p>");
    let [document, again] = saved("special text fields", &editor);
    for document in [&document, &again] {
        holds(document, made, &said, 3);
    }

    let mut editor = document.editor();
    let refused = Err(FillError::ValueRefused);
    assert_eq!(editor.fill_field("comb", "AAAAAAAAA"), refused);
    assert_eq!(editor.fill_rich_text("file", "A", &said), refused);
    let filled = ["AAA", "AAAAAAAA", "****", "word", "A", "bold"];
    for (name, value) in ["comb", "stars", "password", "file"]
        .into_iter()
        .zip(&filled[1..5])
    {
        assert_eq!(editor.fill_field(name, value), Ok(Vec::new()), "{name}");
    }
    let bold = rich("<p><b>bold</b></p>");
    assert_eq!(editor.fill_rich_text("rich", "bold", &bold), Ok(Vec::new()));
    let [document, again] = saved("filled special text fields", &editor);
    for document in [&document, &again] {
        holds(document, filled, &bold, 8);
    }

    let mut signed = document;
    for name in ["seen", "unseen"] {
        let request = SigningRequest::new(SigningTarget::Field(name.to_owned()), &Seal);
        let options = WriteOptions {
            mode: WriteMode::Incremental,
            ..WriteOptions::default()
        };
        let bytes = signed.editor().save_signed(&options, &request);
        signed = authored(&format!("{name}, signed"), bytes.expect("it is signed"));
    }
    let fields = signed
        .signatures()
        .into_iter()
        .map(|signature| signature.field);
    let named = |name: &str| Some(name.to_owned());
    assert_eq!(fields.collect::<Vec<_>>(), [named("seen"), named("unseen")]);
    holds(&signed, filled, &bold, 8);

    let mut editor = signed.editor();
    assert!(editor.reset_form().is_empty());
    let [document, again] = saved("reset special text fields", &editor);
    for document in [&document, &again] {
        holds(document, made, &said, 3);
        assert!(document.signatures().is_empty());
    }
}

/// AN-14.4: a name made of a prefix is one that no field and no group of fields has, however
/// deep in the hierarchy it is (12.7.3.2): the prefix with the smallest number that is free
/// there. A field takes it, and it is taken once that is made.
#[test]
fn names_are_unique() {
    let text = |name: &str| {
        let kind = NewFieldKind::Text {
            page: 0,
            rect: rect(10.0, 10.0, 60.0, 30.0),
            value: None,
            max_len: None,
        };
        NewField::new(name, kind)
    };
    let mut editor = blank().editor();
    let mut names: Vec<String> = [
        "Text2",
        "Text3.first",
        "text1",
        "Text01",
        "Text",
        "group.Text1",
        "group.Text4.Text1",
        "group.inner.Text",
    ]
    .map(str::to_owned)
    .to_vec();
    for name in &names {
        editor.add_field(&text(name)).expect("a field is made");
    }
    for (prefix, refused) in [
        ("", AddFieldError::NameMalformed),
        ("group.", AddFieldError::NameMalformed),
        ("a..b", AddFieldError::NameMalformed),
        (
            "Text2.more",
            AddFieldError::AncestorIsTerminal("Text2".to_owned()),
        ),
        (
            "group.Text1.a.b",
            AddFieldError::AncestorIsTerminal("group.Text1".to_owned()),
        ),
    ] {
        assert_eq!(editor.unique_field_name(prefix), Err(refused), "{prefix}");
    }

    // A name is in use where a field has it, or where one is beneath it.
    let is_free = |names: &[String], name: &str| {
        let beneath = format!("{name}.");
        let mut in_use = names.iter();
        !in_use.any(|is| is == name || is.starts_with(&beneath))
    };
    let prefixes = [
        "Text",
        "group.Text",
        "group.inner.Text",
        "Text3.first",
        "new.group.Text",
        "text",
        "Übersicht",
    ];
    for round in 0..4 {
        for prefix in prefixes {
            let name = editor.unique_field_name(prefix).expect("a name");
            let smallest = (1..)
                .map(|n| format!("{prefix}{n}"))
                .find(|name| is_free(&names, name));
            assert_eq!(Some(&name), smallest.as_ref(), "{prefix} {round}");
            editor.add_field(&text(&name)).expect("a field is made");
            names.push(name);
        }
    }

    names.sort();
    for document in saved("numbered fields", &editor) {
        let fields = document.form_fields().into_iter();
        let mut found: Vec<String> = fields.map(|field| field.name).collect();
        found.sort();
        assert_eq!(found, names);
        for prefix in prefixes {
            let name = document.editor().unique_field_name(prefix);
            assert!(is_free(&names, &name.expect("a name")), "{prefix}");
        }
    }
}
