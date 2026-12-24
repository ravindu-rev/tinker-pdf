//! The types of field a form is made of (12.7.4), each created by
//! [`DocumentEditor::add_field`], saved, read again and drawn.
//!
//! What a widget says of its look is read back by [`Document::field_look`] and
//! [`Document::button_face`] as it was given, and what is drawn is looked for by its
//! colours: a ground, a border, a text and an icon that share none are each found where
//! the layout has them. The fields name Helvetica, which nothing embeds, so the pages are
//! drawn with `render_support`'s synthetic face standing in for it.

use std::sync::Arc;

use tinker_pdf::{
    field_flags, form_data, AddFieldError, Bitmap, ButtonFace, CaptionPlace, ChoiceOption, Dict,
    Document, DocumentBuilder, DocumentEditor, Field, FieldBorder, FieldBorderStyle, FieldKind,
    FieldLook, FieldValue, FillError, FormXObject, ImageData, NewField, NewFieldKind, ObjRef,
    RadioButton, Rect, RenderOptions, SimpleFontProvider,
};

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
    use tinker_pdf::{WriteMode, WriteOptions};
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
