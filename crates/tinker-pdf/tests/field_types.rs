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
    Bitmap, ButtonFace, CaptionPlace, Dict, Document, DocumentBuilder, DocumentEditor, FieldBorder,
    FieldBorderStyle, FieldKind, FieldLook, FormXObject, ImageData, NewField, NewFieldKind, ObjRef,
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

/// The widgets of the field `name`, and its kind.
fn field(document: &Document, name: &str) -> (Vec<ObjRef>, FieldKind) {
    let fields = document.form_fields().into_iter();
    let field = fields.into_iter().find(|field| field.name == name);
    let field = field.unwrap_or_else(|| panic!("{name} is a field"));
    (field.widgets, field.kind)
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
            let (widgets, kind) = field(&document, &format!("button{at}"));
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
        let widget = field(&document, "picture").0[0];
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
            for widget in field(&document, &format!("field{at}")).0 {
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
