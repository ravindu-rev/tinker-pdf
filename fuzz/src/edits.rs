//! What `page_objects` drives: a page of the input's own content read into
//! objects, edited as the input says, saved and read again.
//!
//! An input is a page's content up to its first zero byte, and past it the edits
//! to make, a few bytes each. Every byte means something wherever it stands and
//! one that is not there is a zero, so an input cut or changed anywhere is an
//! input, and one that is content alone reads, saves and reads again.
//!
//! The target is one call to [`check`], which reads nothing but `std`, the facade
//! and the tests' face builder, so `crates/tinker-pdf/tests/fuzz_seeds.rs`
//! includes this file by path and replays the committed seeds on stable through
//! the run the target makes. `paragraphs.rs` reads its inputs as this one does.

use std::collections::hash_map::DefaultHasher;
use std::fmt::{self, Write as _};
use std::hash::Hasher;
use std::sync::OnceLock;

use tinker_pdf::page_objects::{self, Edit, Inserted, ObjectColor, ObjectId, PageObjects};
use tinker_pdf::{
    BlendMode, DeviceSpace, Document, DocumentBuilder, DocumentEditor, ExtGState, FormXObject,
    Function, Glyph, ImageData, Shading, TransparencyGroup, WriteOptions,
};

#[allow(dead_code, reason = "a builder of more faces than the one drawn here")]
#[path = "../../crates/tinker-pdf/tests/epub_support/typeface.rs"]
pub(super) mod typeface;

/// The most of an input that is content: a page of a few hundred operators, past
/// which a longer one repeats what a shorter one asked.
const MAX_CONTENT: usize = 1 << 11;

/// The most of the content that is a form's as well.
const MAX_INSIDE: usize = 1 << 9;

/// The most lists of edits one input makes, each to the page the one before left.
const MAX_LISTS: usize = 4;

/// The most edits of a list.
const MAX_EDITS: usize = 6;

/// The most operators written by an edit, in bytes.
const MAX_WRITTEN: usize = 64;

/// What the edits choose among. Each list ends in one that is refused.
const FONTS: [&[u8]; 4] = [b"F0", b"C0", b"H0", b"None"];
const SPACES: [&[u8]; 4] = [b"Cs0", b"DeviceRGB", b"Pattern", b"None"];
const MODES: [BlendMode; 3] = [BlendMode::Multiply, BlendMode::Normal, BlendMode::Hue];
const LETTERS: [char; 8] = ['n', 'o', 'd', 'e', 's', 'c', ' ', '\u{3bb}'];

/// What the fonts with a program draw: each of the letters but the last.
const COVERED: [&str; 7] = ["n", "o", "d", "e", "s", "c", " "];

/// What one input came to.
pub struct Run {
    /// The document it makes, as it was built.
    pub built: Vec<u8>,
    /// The editor that made the edits.
    pub editor: DocumentEditor,
    /// The document saved with them.
    pub saved: Vec<u8>,
    /// Each edit it asked for: of what kind, whether of an object a form draws,
    /// and whether the list it stands in was made. The edits themselves would
    /// keep every page a copy was taken from.
    pub edits: Vec<(&'static str, bool, bool)>,
}

/// What `edit` does, by name.
fn kind(edit: &Edit) -> &'static str {
    match edit {
        Edit::Remove { .. } => "remove",
        Edit::Matrix { .. } => "matrix",
        Edit::Fill { .. } => "fill",
        Edit::Stroke { .. } => "stroke",
        Edit::Blend { .. } => "blend",
        Edit::Dash { .. } => "dash",
        Edit::Text { .. } => "text",
        Edit::Font { .. } => "font",
        Edit::Move { .. } => "move",
        Edit::Insert {
            content: Inserted::Object(_),
            ..
        } => "copy",
        Edit::Insert { .. } => "operators",
        _ => "another",
    }
}

/// What an input asks for, read front to back.
pub(super) struct Choices<'a>(pub(super) &'a [u8]);

impl Choices<'_> {
    pub(super) fn byte(&mut self) -> u8 {
        let Some((&byte, rest)) = self.0.split_first() else {
            return 0;
        };
        self.0 = rest;
        byte
    }

    pub(super) fn below(&mut self, n: usize) -> usize {
        usize::from(self.byte()) % n.max(1)
    }

    pub(super) fn pick<T: Copy>(&mut self, of: &[T]) -> T {
        of[self.below(of.len())]
    }

    /// From -8 to just under 8, in sixteenths.
    pub(super) fn number(&mut self) -> f64 {
        f64::from(self.byte() as i8) / 16.0
    }

    /// The identity where the choices are zeros.
    fn matrix(&mut self) -> [f64; 6] {
        let [a, b, c, d] = std::array::from_fn(|_| self.number());
        let [e, f] = std::array::from_fn(|_| 8.0 * self.number());
        [1.0 + a, b, c, 1.0 + d, e, f]
    }

    fn color(&mut self) -> ObjectColor {
        match self.below(4) {
            0 => ObjectColor::Rgb(std::array::from_fn(|_| self.number().abs())),
            1 => ObjectColor::Gray(self.number().abs()),
            2 => ObjectColor::Cmyk(std::array::from_fn(|_| self.number().abs())),
            _ => ObjectColor::In {
                space: self.pick(&SPACES).to_vec(),
                components: (0..self.below(4)).map(|_| self.number().abs()).collect(),
                pattern: (self.below(2) == 1).then(|| b"P0".to_vec()),
            },
        }
    }

    /// One of `drawn`, or a name that names nothing where there is none.
    fn object(&mut self, drawn: &[ObjectId]) -> ObjectId {
        let at = self.below(drawn.len());
        drawn.get(at).cloned().unwrap_or_else(|| 0.into())
    }

    /// Before one of `drawn`, or in one place of two past it.
    fn place(&mut self, drawn: &[ObjectId]) -> ObjectId {
        let before = self.object(drawn);
        let past = self.below(3);
        let mut path = before.path().iter().copied();
        let last = path.next_back().unwrap_or(0) + past;
        match path.next() {
            None => last.into(),
            Some(first) => path
                .fold(ObjectId::from(first), |form, place| form.child(place))
                .child(last),
        }
    }

    fn edit(&mut self, page: &PageObjects, drawn: &[ObjectId]) -> Edit {
        let kind = self.below(11);
        if kind == 10 {
            let length = self.below(MAX_WRITTEN).min(self.0.len());
            let (operators, rest) = self.0.split_at(length);
            self.0 = rest;
            return Edit::Insert {
                before: self.place(drawn),
                content: Inserted::Operators(operators.to_vec()),
            };
        }
        let object = self.object(drawn);
        match kind {
            0 => Edit::Remove { object },
            1 => Edit::Matrix {
                object,
                matrix: self.matrix(),
            },
            2 => Edit::Fill {
                object,
                color: self.color(),
            },
            3 => Edit::Stroke {
                object,
                color: self.color(),
            },
            4 => Edit::Blend {
                object,
                mode: self.pick(&MODES),
            },
            5 => Edit::Dash {
                object,
                dashes: (0..self.below(4)).map(|_| self.number()).collect(),
                phase: self.number(),
            },
            6 => Edit::Text {
                object,
                text: (0..self.below(8)).map(|_| self.pick(&LETTERS)).collect(),
            },
            7 => Edit::Font {
                object,
                font: self.pick(&FONTS).to_vec(),
                size: (self.below(2) == 1).then(|| 4.0 * self.number()),
            },
            8 => Edit::Move {
                object,
                before: self.place(drawn),
            },
            _ => {
                let copy = page.copy(&object).map(|copy| match self.below(2) {
                    0 => copy,
                    _ => copy.under(self.matrix()),
                });
                let before = self.place(drawn);
                match copy {
                    Some(copy) => Edit::Insert {
                        before,
                        content: Inserted::Object(copy),
                    },
                    None => Edit::Remove { object },
                }
            }
        }
    }
}

/// The document of an input: `content` on its first page, over a font each way
/// text is coded, one that embeds no program, an image, a shading, a graphics
/// state, a colour space, a form, and one more that is `content` again; and a
/// second page, which both forms draw on and an edit inside either on the first
/// leaves as it was, with a run of the composite font that gives it its codes.
fn document(content: &[u8]) -> Vec<u8> {
    static FACE: OnceLock<(Vec<u8>, Vec<u16>)> = OnceLock::new();
    let (face, ids) = FACE.get_or_init(|| {
        let face = typeface::Face::new("Boxes", &COVERED.concat());
        let ids = COVERED.iter().flat_map(|text| text.chars());
        let ids = ids.filter_map(|letter| face.glyph_of(letter)).collect();
        (face.build(), ids)
    });
    let spelled: Vec<Glyph<'_>> = ids
        .iter()
        .zip(COVERED)
        .map(|(&id, text)| Glyph { id, text })
        .collect();
    let ramp = |c1: [f64; 3]| Function::Exponential {
        domain: [0.0, 1.0],
        c0: vec![1.0; 3],
        c1: c1.to_vec(),
        n: 1.0,
    };
    let mut builder = DocumentBuilder::new();
    builder.set_subset_fonts(false);
    let mut held = builder.add_embedded_font(b"F0", b"Boxes", face);
    held &= builder.add_cid_font(b"C0", b"BoxesCid", face);
    builder.add_base_font(b"H0", b"Helvetica");
    held &= builder.add_image(
        b"Im0",
        &ImageData::Rgb8 {
            width: 1,
            height: 1,
            data: &[255, 0, 0],
        },
    );
    held &= builder.add_shading(
        b"Sh0",
        &Shading::Axial {
            color_space: DeviceSpace::Rgb,
            coords: [0.0, 0.0, 200.0, 200.0],
            function: ramp([0.0, 0.0, 1.0]),
            extend: (true, true),
        },
    );
    held &= builder.add_ext_gstate(
        b"GS0",
        &ExtGState {
            fill_alpha: Some(0.5),
            blend_mode: Some(BlendMode::Multiply),
            ..ExtGState::default()
        },
    );
    held &= builder.add_separation_color_space(
        b"Cs0",
        b"Spot",
        DeviceSpace::Rgb,
        &ramp([0.0, 0.0, 0.5]),
    );
    held &= builder.add_form(
        b"Fm0",
        &FormXObject {
            bbox: [0.0, 0.0, 60.0, 40.0],
            matrix: Some([2.0, 0.0, 0.0, 2.0, 50.0, 20.0]),
            group: None,
            content: b"0 0.5 0 rg 5 5 20 10 re f BT /F0 8 Tf 5 25 Td (node) Tj ET",
        },
    );
    held &= builder.add_form(
        b"Fm1",
        &FormXObject {
            bbox: [0.0, 0.0, 200.0, 200.0],
            matrix: Some([0.5, 0.0, 0.0, 0.5, 90.0, 10.0]),
            group: Some(TransparencyGroup {
                color_space: DeviceSpace::Rgb,
                isolated: true,
                knockout: false,
            }),
            content: &content[..content.len().min(MAX_INSIDE)],
        },
    );
    builder.add_page(200.0, 200.0, |page| page.raw(content));
    builder.add_page(200.0, 200.0, |page| {
        held &= page.glyphs(b"C0", 9.0, 5.0, 185.0, &spelled);
        page.raw(b"/Fm0 Do /Fm1 Do");
    });
    assert!(held, "the resources are registered");
    builder.finish()
}

/// What is written to it, digested: a page of a few hundred bytes can draw
/// objects that are megabytes spelled out.
struct Digest(DefaultHasher);

impl fmt::Write for Digest {
    fn write_str(&mut self, written: &str) -> fmt::Result {
        self.0.write(written.as_bytes());
        Ok(())
    }
}

/// `written`, digested.
pub(super) fn digest(written: fmt::Arguments<'_>) -> u64 {
    let mut digest = Digest(DefaultHasher::new());
    let taken = digest.write_fmt(written);
    taken.expect("a digest takes what it is given");
    digest.0.finish()
}

/// What the page at `index` of `editor` draws, as a digest of it spelled out.
fn drawn(editor: &DocumentEditor, index: u32) -> u64 {
    let page = page_objects::read(editor, index).expect("an edited page reads");
    let (objects, clips, scopes) = (page.objects(), page.clips(), page.scopes());
    digest(format_args!("{objects:?} {clips:?} {scopes:?}"))
}

/// Reads, edits, saves and reads again what `data` makes, and holds each to what
/// the target asserts.
pub fn check(data: &[u8]) -> Run {
    let end = data.iter().position(|&byte| byte == 0);
    let (content, rest) = data.split_at(end.unwrap_or(data.len()));
    let mut choices = Choices(rest.get(1..).unwrap_or_default());
    let built = document(&content[..content.len().min(MAX_CONTENT)]);
    let document = Document::open(built.clone()).expect("a built document opens");
    let mut editor = document.editor();

    let page = page_objects::read(&editor, 0).expect("a built page reads");
    let applied = page_objects::apply(&mut editor, &page, &[]).expect("nothing is asked");
    assert!(applied.written.is_empty(), "{applied:?}");
    assert!(!editor.is_dirty(), "an empty list writes nothing");
    drop(page);
    let other = drawn(&editor, 1);

    let mut edits = Vec::new();
    for _ in 0..MAX_LISTS {
        if choices.0.is_empty() {
            break;
        }
        let page = page_objects::read(&editor, 0).expect("an edited page reads");
        let ids: Vec<ObjectId> = page.walk().into_iter().map(|(id, _)| id).collect();
        let count = 1 + choices.below(MAX_EDITS);
        let list: Vec<Edit> = (0..count).map(|_| choices.edit(&page, &ids)).collect();
        let revision = editor.revision();
        let made = page_objects::apply(&mut editor, &page, &list);
        let wrote = made
            .as_ref()
            .is_ok_and(|applied| !applied.written.is_empty());
        assert_eq!(
            editor.revision() != revision,
            wrote,
            "the editor is changed where a list says it wrote: {made:?} of {list:?}"
        );
        edits.extend(list.iter().map(|edit| {
            let inside = edit.object().path().len() > 1;
            (kind(edit), inside, made.is_ok())
        }));
    }
    assert_eq!(
        drawn(&editor, 1),
        other,
        "the page not edited draws what it did"
    );

    let saved = editor.save(&WriteOptions::default());
    let again = Document::open(saved.clone()).expect("a saved document opens");
    assert_eq!(again.page_count(), 2);
    assert_eq!(
        drawn(&again.editor(), 0),
        drawn(&editor, 0),
        "a saved page reads as the editor has it"
    );
    Run {
        built,
        editor,
        saved,
        edits,
    }
}
