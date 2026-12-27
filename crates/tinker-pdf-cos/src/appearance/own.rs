//! The fonts an appearance carries a program for itself, and the indirect objects a
//! look brings with it.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;
use std::sync::Arc;

use crate::build::{subset_smaller_than, subset_tag, to_unicode_cmap, Codes, FontProgram};
use crate::fill::{Placed, ShapedLine};
use crate::font::{Font, ProgramKey};
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object, PdfString};
use crate::resolve::Resolve;
use crate::write::{StreamData, Written};
use tinker_pdf_font::{face_facts, type1_to_cff, FaceFacts, Sfnt};
use tinker_pdf_shape::bidi::Level;
use tinker_pdf_shape::shape::Run;
use tinker_pdf_shape::Plans;

use super::faces::{codes_for, draws_shaped, is_text, set_by_codes, set_by_shaping, Code, Face};

/// The indirect objects a look brings with it (7.3.10), each numbered from the
/// first number its document does not use.
#[derive(Default)]
pub(super) struct Objects {
    pub(super) made: Vec<(ObjRef, Written)>,
}

impl Objects {
    /// `object` as an indirect object of the look's own.
    pub(super) fn add(&mut self, doc: &dyn Resolve, object: Written) -> ObjRef {
        let before = u32::try_from(self.made.len()).unwrap_or(u32::MAX);
        let own = ObjRef::new(doc.unused_number().saturating_add(before), 0);
        self.made.push((own, object));
        own
    }

    /// A dictionary of `entries` as an indirect object of the look's own.
    pub(super) fn dict(&mut self, doc: &dyn Resolve, entries: &[(&[u8], Object)]) -> ObjRef {
        let object = Object::Dict(dictionary(doc, entries));
        self.add(doc, Written::Object(object))
    }
}

/// A dictionary of `entries`.
pub(super) fn dictionary(doc: &dyn Resolve, entries: &[(&[u8], Object)]) -> Dict {
    let mut dict = Dict::with_capacity(entries.len());
    for (key, value) in entries {
        dict.insert(doc.intern(key), value.clone());
    }
    dict
}

/// A composite font of the appearance's own (9.7), `Identity-H` over a program that
/// the file embeds already or that is embedded with it, its widths the program's and
/// its `/ToUnicode` what its glyphs were drawn for.
pub(super) struct Own {
    name: Vec<u8>,
    /// `/BaseFont`, without a subset's tag where it is embedded here.
    base_font: Vec<u8>,
    program: Arc<Vec<u8>>,
    /// The stream the file has the program in, where a font of this kind can name it.
    stream: Option<(ObjRef, ProgramKey)>,
    codes: Codes,
    plans: Plans,
    /// Whether the program is a face the view stood in, rather than the document's.
    stood_in: bool,
    /// The glyphs drawn, by code, and the first text each stood for.
    drawn: RefCell<BTreeMap<u16, String>>,
    /// The width of every code asked for, and the code of every character: a program
    /// is not read again for each of a long text's.
    widths: RefCell<HashMap<u16, f64>>,
    known: RefCell<HashMap<char, Option<Code>>>,
}

impl Own {
    /// `program` as a font named `base_font`.
    pub(super) fn new(name: &[u8], base_font: &[u8], program: Arc<Vec<u8>>) -> Option<Self> {
        let codes = FontProgram::parse(&program)?.codes()?;
        Some(Self {
            name: name.to_vec(),
            base_font: base_font.to_vec(),
            program,
            stream: None,
            codes,
            plans: Plans::new(),
            stood_in: false,
            drawn: RefCell::default(),
            widths: RefCell::default(),
            known: RefCell::default(),
        })
    }

    /// A font over the program `font` of the document's embeds, every glyph of which it
    /// reaches: `font` reaches those its encoding has codes for.
    ///
    /// A Type 1 program is embedded converted to CFF, since no composite font takes one
    /// (9.9 Table 126), and so is a name-keyed CFF of a simple font's, whose stream is
    /// not one a composite font can name.
    pub(super) fn over(doc: &dyn Resolve, name: &[u8], font: &Font) -> Option<Self> {
        let embedded = font.program()?;
        let program = doc.stream_decoded(embedded.stream).ok()?;
        let shared = match embedded.key {
            ProgramKey::FontFile => None,
            ProgramKey::FontFile2 => Some(()),
            ProgramKey::FontFile3 => {
                let subtype = doc.get(embedded.stream).ok()?;
                let subtype = doc.resolve_key(subtype.as_dict()?, Name::SUBTYPE);
                let shared = [b"OpenType".as_slice(), b"CIDFontType0C"]
                    .iter()
                    .any(|name| subtype.as_name() == Some(doc.intern(name)));
                shared.then_some(())
            }
        };
        let program = if embedded.key == ProgramKey::FontFile {
            type1_to_cff(&program).ok()?.program
        } else {
            program
        };
        if Sfnt::parse(&program).is_some_and(|face| !is_text(&face)) {
            return None;
        }
        let whole = font.base_font().as_bytes();
        let base_font = if shared.is_some() {
            whole
        } else {
            untagged(whole)
        };
        let mut own = Self::new(name, base_font, Arc::new(program))?;
        own.stream = shared.map(|()| (embedded.stream, embedded.key));
        Some(own)
    }

    /// The code that draws `c` in a program with no `cmap` to shape through.
    fn code_of(&self, c: char) -> Option<Code> {
        *self.known.borrow_mut().entry(c).or_insert_with(|| {
            let program = FontProgram::parse(&self.program)?;
            let glyph = program.glyph_for_char(c).filter(|glyph| *glyph != 0)?;
            Some(Code {
                code: u32::from(self.codes.code(glyph)),
                bytes: 2,
                advance: program.width(glyph)?,
            })
        })
    }
}

/// A font name without the tag a subset's has (9.6.4).
fn untagged(base_font: &[u8]) -> &[u8] {
    match base_font.split_at_checked(7) {
        Some((tag, name)) if tag.ends_with(b"+") && !name.is_empty() => {
            if tag.iter().take(6).all(u8::is_ascii_uppercase) {
                name
            } else {
                base_font
            }
        }
        _ => base_font,
    }
}

impl Face for Own {
    fn name(&self) -> &[u8] {
        &self.name
    }

    fn draws(&self, cluster: &str) -> bool {
        if Sfnt::parse(&self.program).is_some() {
            draws_shaped(self, cluster)
        } else {
            codes_for(cluster, Level::LTR, &|c| self.code_of(c)).is_some()
        }
    }

    fn set(&self, text: &str, run: &Run, size: f64) -> Option<ShapedLine> {
        let Some(face) = Sfnt::parse(&self.program) else {
            return set_by_codes(text, run, &|c| self.code_of(c));
        };
        set_by_shaping(text, run, size, (&face, &self.plans), |glyph| {
            (glyph != 0).then(|| (u32::from(self.codes.code(glyph)), 2))
        })
    }

    fn width(&self, code: u32) -> f64 {
        let Ok(code) = u16::try_from(code) else {
            return 0.0;
        };
        *self.widths.borrow_mut().entry(code).or_insert_with(|| {
            FontProgram::parse(&self.program)
                .and_then(|program| program.width(program.glyph_for_code(code)))
                .unwrap_or(0.0)
        })
    }

    fn reads(&self, code: u32) -> String {
        u16::try_from(code)
            .ok()
            .and_then(|code| self.drawn.borrow().get(&code).cloned())
            .unwrap_or_default()
    }

    fn keep(&self, glyph: &Placed, says: &str) {
        if let Ok(code) = u16::try_from(glyph.code) {
            let mut drawn = self.drawn.borrow_mut();
            let said = drawn.entry(code).or_default();
            if said.is_empty() {
                says.clone_into(said);
            }
        }
    }

    fn stands_in(&self) -> Option<&str> {
        self.stood_in
            .then(|| std::str::from_utf8(&self.base_font).ok())
            .flatten()
    }

    fn resource(&self, doc: &dyn Resolve, objects: &mut Objects) -> Object {
        let drawn = self.drawn.borrow();
        let Some(program) = FontProgram::parse(&self.program) else {
            return Object::Null;
        };
        let name = |bytes: &[u8]| Object::Name(doc.intern(bytes));
        let string = |text: &[u8]| Object::String(PdfString::literal(text.to_vec()));

        let (key, stream, base_font) = match self.stream {
            Some((stream, ProgramKey::FontFile2)) => {
                (b"FontFile2".as_slice(), stream, self.base_font.clone())
            }
            Some((stream, _)) => (b"FontFile3".as_slice(), stream, self.base_font.clone()),
            None => {
                let glyphs: BTreeSet<u16> = drawn
                    .keys()
                    .map(|code| program.glyph_for_code(*code))
                    .collect();
                let (bytes, tagged) = match subset_smaller_than(&self.program, &glyphs) {
                    Ok(subset) => {
                        let mut tagged = subset_tag(&subset);
                        tagged.extend_from_slice(&self.base_font);
                        (subset, tagged)
                    }
                    Err(_) => (self.program.as_ref().clone(), self.base_font.clone()),
                };
                let (key, subtype) = program.file_entry(true);
                let entry = match subtype {
                    Some(subtype) => (b"Subtype".as_slice(), name(subtype)),
                    None => (b"Length1".as_slice(), Object::Int(bytes.len() as i64)),
                };
                let dict = dictionary(doc, &[entry]);
                let stream = objects.add(doc, Written::Stream(StreamData { dict, data: bytes }));
                (key, stream, tagged)
            }
        };
        let base_font = name(&base_font);

        let mut descriptor = metrics(doc, &face_facts(&self.program).unwrap_or_default());
        descriptor.insert(doc.intern(b"FontName"), base_font.clone());
        descriptor.insert(doc.intern(key), Object::Ref(stream));
        let descriptor = objects.add(doc, Written::Object(Object::Dict(descriptor)));

        let mut descendant = dictionary(
            doc,
            &[
                (b"Type", name(b"Font")),
                (b"Subtype", name(program.descendant_subtype())),
                (b"BaseFont", base_font.clone()),
                (
                    b"CIDSystemInfo",
                    Object::Dict(dictionary(
                        doc,
                        &[
                            (b"Registry", string(b"Adobe")),
                            (b"Ordering", string(b"Identity")),
                            (b"Supplement", Object::Int(0)),
                        ],
                    )),
                ),
                (b"FontDescriptor", Object::Ref(descriptor)),
                (b"DW", Object::Int(1000)),
            ],
        );
        let widths: Vec<Object> = drawn
            .keys()
            .flat_map(|code| {
                let width = Object::Real(self.width(u32::from(*code)));
                [Object::Int(i64::from(*code)), Object::Array(vec![width])]
            })
            .collect();
        if !widths.is_empty() {
            descendant.insert(doc.intern(b"W"), Object::Array(widths));
        }
        if program.descendant_subtype() == b"CIDFontType2" {
            descendant.insert(doc.intern(b"CIDToGIDMap"), name(b"Identity"));
        }
        let descendant = objects.add(doc, Written::Object(Object::Dict(descendant)));

        let mut font = dictionary(
            doc,
            &[
                (b"Type", name(b"Font")),
                (b"Subtype", name(b"Type0")),
                (b"BaseFont", base_font),
                (b"Encoding", name(b"Identity-H")),
                (
                    b"DescendantFonts",
                    Object::Array(vec![Object::Ref(descendant)]),
                ),
            ],
        );
        if let Some(data) = to_unicode_cmap(&drawn) {
            let dict = Dict::new();
            let stream = objects.add(doc, Written::Stream(StreamData { dict, data }));
            font.insert(Name::TO_UNICODE, Object::Ref(stream));
        }
        Object::Ref(objects.add(doc, Written::Object(Object::Dict(font))))
    }
}

/// A font descriptor's metrics (9.8 Table 122) as `facts` states them, and for one it
/// does not, what the face's box or an ordinary text face says.
fn metrics(doc: &dyn Resolve, facts: &FaceFacts) -> Dict {
    let whole = |value: f64| Object::Int(value.round() as i64);
    let bbox = facts.bbox.unwrap_or([0.0, -250.0, 1000.0, 750.0]);
    let ascent = facts.ascent.unwrap_or(bbox[3]);
    // 9.8.2: a font addressed by glyph rather than by character is symbolic.
    let mut flags = 1 << 2;
    if facts.fixed_pitch == Some(true) {
        flags |= 1;
    }
    if facts.italic == Some(true) {
        flags |= 1 << 6;
    }
    dictionary(
        doc,
        &[
            (b"Type", Object::Name(doc.intern(b"FontDescriptor"))),
            (b"Flags", Object::Int(flags)),
            (b"FontBBox", Object::Array(bbox.map(whole).to_vec())),
            (
                b"ItalicAngle",
                Object::Real(facts.italic_angle.unwrap_or(0.0)),
            ),
            (b"Ascent", whole(ascent)),
            (b"Descent", whole(facts.descent.unwrap_or(bbox[1]))),
            (b"CapHeight", whole(facts.cap_height.unwrap_or(ascent))),
            (b"StemV", whole(facts.stem_v.unwrap_or(80.0))),
        ],
    )
}

/// What a look's text asks for where neither a font of its document's nor a standard
/// one draws some of it.
///
/// What of a document's notes no font at hand draws, asked of an editor that is lent nothing:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::appearance::StandInAsked;
/// # use tinker_pdf_cos::{
/// #     encode_text_string, CosDocument, Dict, DocumentBuilder, DocumentEditor, Name, Object,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # let text = |text: &str| Object::String(encode_text_string(text, editor.text_version()));
/// # let note = Dict::from_entries([
/// #     (Name::SUBTYPE, Object::Name(editor.intern(b"FreeText"))),
/// #     (editor.intern(b"Rect"), Object::Array([20, 20, 180, 60].map(Object::Int).to_vec())),
/// #     (Name::CONTENTS, text("Glyph \u{416}")),
/// #     (editor.intern(b"DA"), text("/Helv 12 Tf 0 g")),
/// #     (editor.intern(b"Lang"), text("ru")),
/// # ]);
/// let (found, undrawn) = std::sync::mpsc::channel();
/// editor.set_stand_ins(Arc::new(move |asked: &StandInAsked<'_>| {
///     let language = asked.language.unwrap_or_default();
///     found.send(format!("{} in {}, {language}", asked.drawn, asked.base_font)).ok()?;
///     None
/// }));
/// editor.add_annotation(0, note).ok_or("no page")?;
/// assert_eq!(undrawn.recv()?, "\u{416} in Helvetica, ru");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug)]
pub struct StandInAsked<'a> {
    /// The characters to draw: an extended grapheme cluster, or a word of them whose
    /// letters join or form conjuncts.
    pub drawn: &'a str,
    /// The text they are in.
    pub text: &'a str,
    /// The byte of `text` they begin at.
    pub at: usize,
    /// The annotation's language, or else its document's, a BCP 47 tag (14.9.2).
    pub language: Option<&'a str>,
    /// The registry and ordering of the character collection the font the text asks
    /// for, its language or its script points to (9.7.3).
    pub collection: Option<(&'a str, &'a str)>,
    /// The font the text asks for by name, without a subset's tag.
    pub base_font: &'a str,
    /// Whether that font has serifs.
    pub serif: bool,
    /// Whether every glyph of that font is as wide as the next.
    pub fixed_pitch: bool,
    /// Whether that font is bold.
    pub bold: bool,
    /// Whether that font is italic.
    pub italic: bool,
}

/// A face for a look's text ([`StandIns::stand_in`]).
///
/// The face is in the file that is saved, under the name it was given:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::appearance::{StandIn, StandInAsked};
/// # use tinker_pdf_cos::{
/// #     encode_text_string, CosDocument, Dict, DocumentBuilder, DocumentEditor, Name, Object,
/// #     WriteOptions,
/// # };
/// # // A face of two letters, as a bare CFF.
/// # let program = Arc::new(
/// #     b"\x01\0\x04\x01\0\x01\x01\x01\x05Lent\0\x01\x01\x01\x14\x1d\0\0\0;\x0f\x1d\0\0\0@\x11\
/// #       \x8d\x1d\0\0\0f\x12\0\x02\x01\x01\x08\x0funi0416uni0436\0\0\0\x01\x87\x01\x88\0\x03\
/// #       \x01\x01\x02\x11 \x0e\xfa\x18\xef\x8b\x15\xf9P\x06\xf9P\x07\xfdP\x06\x0e\xf8\xec\xef\
/// #       \x8b\x15\xf8$\x06\xf9P\x07\xfc$\x06\x0e\x8b\x15"
/// #         .to_vec(),
/// # );
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # let text = |text: &str| Object::String(encode_text_string(text, editor.text_version()));
/// # let note = Dict::from_entries([
/// #     (Name::SUBTYPE, Object::Name(editor.intern(b"FreeText"))),
/// #     (editor.intern(b"Rect"), Object::Array([20, 20, 180, 60].map(Object::Int).to_vec())),
/// #     (Name::CONTENTS, text("\u{416}\u{436}")),
/// #     (editor.intern(b"DA"), text("/Helv 12 Tf 0 g")),
/// # ]);
/// let face = StandIn { base_font: "Lent".to_string(), program };
/// editor.set_stand_ins(Arc::new(move |_: &StandInAsked<'_>| Some(face.clone())));
/// editor.add_annotation(0, note).ok_or("no page")?;
/// let saved = editor.save(&WriteOptions::default());
/// let named = b"/BaseFont /Lent";
/// assert!(saved.windows(named.len()).any(|bytes| bytes == named));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug)]
pub struct StandIn {
    /// Its name, as `/BaseFont` gives it: one name is one program.
    pub base_font: String,
    /// Its program, `glyf` or CFF outlines in an sfnt, or a bare CFF, which the file
    /// is free to embed a subset of.
    pub program: Arc<Vec<u8>>,
}

/// Faces to draw a look's text in where no font of its document's has a glyph for it,
/// each embedded in the file it is drawn into, cut down to what is drawn.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::appearance::{StandIn, StandInAsked, StandIns};
/// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor};
/// /// The face a program has for Cyrillic.
/// struct Cyrillic(Arc<Vec<u8>>);
///
/// impl StandIns for Cyrillic {
///     fn stand_in(&self, asked: &StandInAsked<'_>) -> Option<StandIn> {
///         let is_there = |letter| ('\u{400}'..='\u{4FF}').contains(&letter);
///         asked.drawn.chars().all(is_there).then(|| StandIn {
///             base_font: "Lent".to_string(),
///             program: Arc::clone(&self.0),
///         })
///     }
/// }
/// # fn asked(drawn: &str) -> StandInAsked<'_> {
/// #     StandInAsked {
/// #         drawn,
/// #         text: drawn,
/// #         at: 0,
/// #         language: None,
/// #         collection: None,
/// #         base_font: "Helvetica",
/// #         serif: false,
/// #         fixed_pitch: false,
/// #         bold: false,
/// #         italic: false,
/// #     }
/// # }
///
/// let faces = Cyrillic(Arc::new(Vec::new()));
/// assert!(faces.stand_in(&asked("\u{416}")).is_some());
/// assert!(faces.stand_in(&asked("\u{3A9}")).is_none());
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// editor.set_stand_ins(Arc::new(faces));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub trait StandIns: Send + Sync {
    /// A face that has a glyph for every character `asked` is to draw, or `None` where
    /// there is none.
    fn stand_in(&self, asked: &StandInAsked<'_>) -> Option<StandIn>;
}

/// A function that takes what [`StandIns::stand_in`] is asked is one.
impl<F: Fn(&StandInAsked<'_>) -> Option<StandIn> + Send + Sync> StandIns for F {
    fn stand_in(&self, asked: &StandInAsked<'_>) -> Option<StandIn> {
        self(asked)
    }
}

/// A face [`StandIns`] gave, under `name`.
pub(super) fn stood_in(name: &[u8], face: &StandIn) -> Option<Rc<dyn Face>> {
    let mut own = Own::new(name, face.base_font.as_bytes(), face.program.clone())?;
    own.stood_in = true;
    Some(Rc::new(own))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Six capitals and a plus sign are a subset's tag (9.6.4), and nothing else is.
    #[test]
    fn a_subsets_tag_is_no_part_of_its_name() {
        for (name, want) in [
            ("ABCDEF+Garamond", "Garamond"),
            ("Garamond", "Garamond"),
            ("Abcdef+Garamond", "Abcdef+Garamond"),
            ("ABCDE+Garamond", "ABCDE+Garamond"),
            ("ABCDEF+", "ABCDEF+"),
            ("", ""),
        ] {
            assert_eq!(untagged(name.as_bytes()), want.as_bytes(), "{name}");
        }
    }
}
