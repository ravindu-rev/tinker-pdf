//! Substitute fonts, supplied by the host (plans 05, 15).
//!
//! Most documents do not embed the standard 14 fonts, because a reader is
//! required to have them. This engine reads no font directories — that is an
//! operating-system dependency and `wasm32-unknown-unknown` has no filesystem
//! at all — so the seam goes here instead. A host that has fonts — a desktop
//! application, a server with a font package installed, a web page with a
//! face already loaded — supplies them through [`FontProvider`], and the
//! engine asks for one only when a document does not embed its own.
//!
//! Without a provider, such a document extracts its text perfectly (the
//! metrics are built in) and draws none of it. That is a visible gap rather
//! than a silent one: the render reports `UnreadableFont`.
//!
//! `BundledFonts` is the answer for a host that has no faces to supply, and
//! it is off by default: `bundled-fonts` carries twelve Liberation faces,
//! asked *after* whatever the host provided. What it is worth was measured
//! rather than argued — 52 % of the corpus's reported degradation was the
//! absence of a face — and the default stays off because a host that has
//! better faces should not carry 4.2 MB of these. `cjk-fonts`, which
//! `bundled-fonts` turns on, carries the four CJK fallback faces, and
//! `BundledFonts` answers a composite font of the registry's CJK collections
//! with its region's face before the Latin families are asked
//! (`docs/design/fallback-faces.md`).
//!
//! A host provider that chooses among faces of its own describes each with
//! [`describe_faces`] — bytes in, values out, every member of a collection
//! described — and hands back a collection's member as a face of its own
//! with [`face_of_member`] (`docs/design/system-fonts.md`, *A face, described
//! through the facade*).

use std::collections::BTreeMap;
use std::sync::Arc;

use tinker_pdf_cos::{CharacterCollection, CosDocument, Dict, Font, Name, ObjRef, Object, Resolve};

/// What is known about a font that needs substituting.
///
/// Everything here comes from the font dictionary and its descriptor, so a
/// provider can pick a face without parsing anything itself.
///
/// What a document asks for that has text in a font and does not bring it:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder};
/// use tinker_pdf::FontRequest;
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_base_font(b"F", b"Courier-BoldOblique");
/// # builder.add_page(200.0, 100.0, |page| page.text(b"F", 12.0, 20.0, 40.0, "Tides"));
/// let document = Document::open(builder.finish())?;
/// let font = document.fonts()[0].reference.ok_or("it has no object")?;
/// let font = document.cos().get(font)?;
/// let request = FontRequest::read(document.cos(), font.as_dict().ok_or("it is no font")?);
/// assert_eq!(request.base_font, "Courier-BoldOblique");
/// assert!(request.bold && request.italic && !request.symbolic);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FontRequest {
    /// `/BaseFont` with any subset prefix removed — `Helvetica-Bold` rather
    /// than `ABCDEF+Helvetica-Bold`.
    pub base_font: String,
    /// Whether the font declares serifs (`/Flags` bit 2).
    pub serif: bool,
    /// Whether every glyph is the same width (`/Flags` bit 1).
    pub fixed_pitch: bool,
    /// Whether it uses its own encoding rather than a standard one
    /// (`/Flags` bit 3). A symbolic font substituted with a text face draws
    /// the wrong glyphs, so a provider may reasonably decline these.
    pub symbolic: bool,
    /// Whether it is a bold weight: `/Flags` bit 19 (`ForceBold`), a name
    /// that says bold, black or heavy, or a `/StemV` of 120 or more. The
    /// descriptor's `/FontWeight` is [`FontRequest::weight`], which this does
    /// not read, so the face a substitute is chosen by is what it was.
    pub bold: bool,
    /// Whether it is italic or oblique, from `/Flags` bit 7 or the name.
    pub italic: bool,
    /// The character collection a composite font's descendant names (9.7.3,
    /// `/CIDSystemInfo`): `Adobe`, `Japan1` and its supplement, say. A
    /// composite font's codes select CIDs in this collection, so it is what a
    /// provider chooses a face by for one (`docs/design/fallback-faces.md`).
    /// Read leniently, as [`tinker_pdf_cos::Font::character_collection`]
    /// reads it; `None` for a simple font, and for a descendant that names
    /// none readably.
    pub character_collection: Option<CharacterCollection>,
    /// The family class the descriptor's `/Style` states (9.8.3.2): the
    /// first two bytes of its twelve-byte `/Panose`, which are the `OS/2`
    /// table's `sFamilyClass` — the class in the high byte, the subclass in
    /// the low — so a provider compares it with a face's own.
    ///
    /// `Some` exactly when [`FontRequest::panose`] is: the two are one
    /// string, and a `/Style` that is not a dictionary, or a `/Panose` that
    /// is not a string of twelve bytes, states neither — a classification
    /// read from part of a string is one the font did not make. Read from
    /// the descriptor the flags are read from, a composite font's
    /// descendant's.
    pub family_class: Option<u16>,
    /// The PANOSE classification the descriptor's `/Style` states (9.8.3.2):
    /// the ten bytes after the family class, in the order the `OS/2` table's
    /// `panose` field holds them.
    pub panose: Option<[u8; 10]>,
    /// Whether the font is composite, a Type 0 font (9.7): one whose
    /// substitute face is read through its character collection or its
    /// `/ToUnicode` and never by CID, so that a composite font whose
    /// descendant names no collection readably is still told apart from a
    /// simple one (`docs/design/system-fonts.md`).
    pub composite: bool,
    /// The Unicode scripts the font's mapped text covers, by their ISO
    /// 15924 codes (`Latn`, `Arab`), the script most of its characters are
    /// in first, a tie going to the script its lowest code reaches first;
    /// `Common`, `Inherited` and `Unknown` are no script a face is made for,
    /// and are not named. Classified by `tinker_pdf_shape::unicode::script`.
    ///
    /// The mapped text is what a substituted face is read by
    /// (`docs/design/fallback-faces.md`): a simple font's each code it states
    /// a width for, read through its `/ToUnicode` or else its encoding; a
    /// composite font's `/ToUnicode`, its lowest 65 536 codes at most
    /// (ruling 1); and nothing for a simple font whose codes name glyphs
    /// rather than characters — a symbolic one (9.6.6.4), and Symbol and
    /// ZapfDingbats, read by glyph name. Read once, with the request.
    pub scripts: Vec<[u8; 4]>,
    /// Whether that text holds an emoji: a character of `Emoji_Presentation`
    /// not followed by U+FE0E, or an `Extended_Pictographic` one followed by
    /// U+FE0F, as the fallback lookup reads one.
    pub emoji: bool,
    /// The characters that text names that draw something — every one but
    /// white space, a control, a default-ignorable character and one no
    /// script holds, as a private-use or unassigned code point is — each
    /// once, in ascending order: what a provider may require a face to draw
    /// (`docs/design/system-fonts.md`, "The order of evidence").
    pub characters: Vec<char>,
    /// The weight the descriptor's `/FontWeight` states (9.8.1): from 100 to
    /// 900, 400 normal and 700 bold, rounded to a whole number; `None` where
    /// it states none, or a number outside that range. Read from the
    /// descriptor the flags are read from, a composite font's descendant's.
    pub weight: Option<u16>,
}

/// 9.8.2 table 123.
const FIXED_PITCH: i64 = 1;
const SERIF: i64 = 1 << 1;
const SYMBOLIC: i64 = 1 << 2;
const ITALIC: i64 = 1 << 6;
const FORCE_BOLD: i64 = 1 << 18;

impl FontRequest {
    /// Reads what a font dictionary says about itself.
    #[must_use]
    pub fn read(doc: &CosDocument, font: &Dict) -> FontRequest {
        FontRequest::read_font(doc, font, &tinker_pdf_cos::font::read(doc, font))
    }

    /// [`FontRequest::read`] of the font dictionary `font`, given `read`, the
    /// font `tinker_pdf_cos::font::read` reads from it: the scope's font, so
    /// that its `/ToUnicode` and encoding are not read a second time.
    pub(crate) fn read_font(doc: &CosDocument, font: &Dict, read: &Font) -> FontRequest {
        let mut request = FontRequest::described(doc, font);
        let text = MappedText::of(read, request.symbolic);
        request.composite = read.kind() == tinker_pdf_cos::FontKind::Type0;
        request.scripts = text.scripts;
        request.emoji = text.emoji;
        request.characters = text.characters;
        request
    }

    /// What the font dictionary and its descriptor say of the font: its name,
    /// its flags, its collection and its classification.
    fn described(doc: &dyn Resolve, font: &Dict) -> FontRequest {
        // A composite font keeps its descriptor on the descendant, and its
        // character collection.
        let mut font = font.clone();
        let mut character_collection = None;
        let descendants = doc.resolve_key(&font, Name::DESCENDANT_FONTS);
        if let Some(first) = descendants.as_array().and_then(<[Object]>::first) {
            if let Some(dict) = doc.resolve(first).as_dict() {
                font = dict.clone();
                character_collection = tinker_pdf_cos::font::character_collection(doc, &font);
            }
        }

        let base_font = doc
            .resolve_key(&font, Name::BASE_FONT)
            .as_name()
            .and_then(|n| doc.name_bytes(n))
            .map(|b| String::from_utf8_lossy(&b).into_owned())
            .unwrap_or_default();

        // 9.6.4: a subset is named `ABCDEF+RealName`, and the tag is exactly
        // six capitals. Anything else before a plus is part of the name.
        let base_font = match base_font.split_once('+') {
            Some((tag, rest)) if tag.len() == 6 && tag.bytes().all(|b| b.is_ascii_uppercase()) => {
                rest.to_string()
            }
            _ => base_font,
        };

        let descriptor = doc.resolve_key(&font, Name::FONT_DESCRIPTOR);
        let stated = |key: Name| Some(doc.resolve_key(descriptor.as_dict()?, key));
        let number = |key: &[u8]| stated(doc.intern(key)).and_then(|number| number.as_number());
        let flags = stated(Name::FLAGS)
            .and_then(|flags| flags.as_int())
            .unwrap_or(0);

        // The name is consulted as well as the flags, because plenty of
        // producers set neither the weight nor the italic flag and encode both
        // in the name alone.
        let lowered = base_font.to_ascii_lowercase();
        let named_bold =
            lowered.contains("bold") || lowered.contains("black") || lowered.contains("heavy");
        let named_italic = lowered.contains("italic") || lowered.contains("oblique");

        let weight = number(b"StemV");

        let (family_class, panose) = descriptor
            .as_dict()
            .and_then(|d| style_panose(doc, d))
            .map_or((None, None), |(class, panose)| (Some(class), Some(panose)));

        // 9.8.1: one of 100 to 900, 400 normal and 700 bold.
        let font_weight = number(b"FontWeight")
            .filter(|w| (100.0..=900.0).contains(w))
            .map(|w| w.round() as u16);

        FontRequest {
            serif: flags & SERIF != 0,
            fixed_pitch: flags & FIXED_PITCH != 0,
            symbolic: flags & SYMBOLIC != 0,
            // A stem width past about 120 is a bold face whatever the flags
            // say; it is the only numeric signal a descriptor reliably gives.
            bold: flags & FORCE_BOLD != 0 || named_bold || weight.is_some_and(|v| v >= 120.0),
            italic: flags & ITALIC != 0 || named_italic,
            base_font,
            character_collection,
            family_class,
            panose,
            weight: font_weight,
            ..FontRequest::default()
        }
    }
}

/// Whether a font states a bold weight (`docs/design/structured-text.md`,
/// "Real bold from the font"): its request's [`FontRequest::bold`] — the
/// `ForceBold` flag, a name that says bold, black or heavy, a `/StemV` of 120
/// or more — or a [`FontRequest::weight`] of 600 or more, the semibold
/// weights and heavier, which a reader reads as bold. Reads the dictionary
/// and its descriptor alone, not the font's mapped text.
pub(crate) fn states_bold(doc: &CosDocument, font: &Dict) -> bool {
    let described = FontRequest::described(doc, font);
    described.bold || described.weight.is_some_and(|weight| weight >= 600)
}

/// Whether a font states that it is an italic: its request's
/// [`FontRequest::italic`] — the `Italic` flag, or a name that says italic or
/// oblique — or a descriptor's `/ItalicAngle` that is not zero (9.8.1), which
/// a face of mathematics often states alone. Reads the dictionary and its
/// descriptor alone.
pub(crate) fn states_italic(doc: &dyn Resolve, font: &Dict) -> bool {
    let descendants = doc.resolve_key(font, Name::DESCENDANT_FONTS);
    let descendant = descendants
        .as_array()
        .and_then(<[Object]>::first)
        .map(|first| doc.resolve(first));
    let holder = descendant
        .as_deref()
        .and_then(Object::as_dict)
        .unwrap_or(font);
    let descriptor = doc.resolve_key(holder, Name::FONT_DESCRIPTOR);
    FontRequest::described(doc, font).italic
        || descriptor
            .as_dict()
            .and_then(|descriptor| {
                doc.resolve_key(descriptor, doc.intern(b"ItalicAngle"))
                    .as_number()
            })
            .is_some_and(|angle| angle.is_finite() && angle != 0.0)
}

/// The weight a font asks a substitute for, on `OS/2`'s scale
/// (`docs/design/metric-substitution.md`, "What the font asks"): its
/// descriptor's `/FontWeight` where it states one from 100 to 900
/// ([`FontRequest::weight`]), else 700 where it asks for bold as
/// [`FontRequest::bold`] reads it — the `ForceBold` flag, a name that says
/// bold, black or heavy, a `/StemV` of 120 or more — else none. Reads the
/// dictionary and its descriptor alone.
pub(crate) fn asked_weight(doc: &dyn Resolve, font: &Dict) -> Option<u16> {
    let described = FontRequest::described(doc, font);
    described.weight.or(described.bold.then_some(700))
}

/// The most codes of a composite font's `/ToUnicode` read for its mapped
/// text ([`FontRequest::scripts`], and an edit's text shown in its codes): the
/// lowest this many, every code a two-byte code space holds, so a range that
/// spans four billion codes is read as far as this and no further (ruling 1). A
/// simple font has 256.
pub(crate) const MAX_MAPPED_CODES: usize = 1 << 16;

/// The text a font's codes map to, read for its request
/// ([`FontRequest::scripts`], [`FontRequest::emoji`] and
/// [`FontRequest::characters`]).
struct MappedText {
    scripts: Vec<[u8; 4]>,
    emoji: bool,
    characters: Vec<char>,
}

impl MappedText {
    /// The text `font` maps, `symbolic` its descriptor's flag: what a
    /// substituted face is read by (`docs/design/fallback-faces.md`).
    fn of(font: &Font, symbolic: bool) -> MappedText {
        use tinker_pdf_cos::FontKind;

        let texts: Vec<String> = match font.kind() {
            // A composite font's substitute is read by the character its
            // `/ToUnicode` names a code; its encoding maps codes to CIDs.
            FontKind::Type0 => font
                .to_unicode_codes(MAX_MAPPED_CODES)
                .into_iter()
                .filter_map(|code| font.to_unicode_text(code))
                .collect(),
            // A symbolic font's codes name its program's own glyphs
            // (9.6.6.4), and Symbol's and ZapfDingbats' are read by glyph
            // name: neither is read by a character.
            _ if symbolic || font.built_in_encoding().is_some() => Vec::new(),
            // A simple font's codes it states a width for, each as text
            // extraction reads it: `/ToUnicode`, else the encoding.
            _ => (0..=255u32)
                .filter(|&code| font.width_of(code).1)
                .map(|code| font.text_of(code))
                .filter(|text| !text.is_empty())
                .collect(),
        };
        MappedText::read(&texts)
    }

    /// The scripts, emoji and characters of `texts`, each a code's text, in
    /// the order of their codes.
    fn read(texts: &[String]) -> MappedText {
        use tinker_pdf_shape::unicode::{default_ignorable, script, Script};
        use tinker_pdf_unicode::unicode::{is_emoji_presentation, is_extended_pictographic};

        // Each script, in the order it was first met, and how many of the
        // characters are in it.
        let mut counts: Vec<([u8; 4], usize)> = Vec::new();
        let mut characters: Vec<char> = Vec::new();
        let mut emoji = false;
        for text in texts {
            let mut chars = text.chars().peekable();
            while let Some(c) = chars.next() {
                let next = chars.peek().copied();
                emoji |= next != Some('\u{FE0E}')
                    && (is_emoji_presentation(c)
                        || (is_extended_pictographic(c) && next == Some('\u{FE0F}')));
                let own = script(c);
                if c.is_whitespace()
                    || c.is_control()
                    || default_ignorable(c)
                    || own == Script::Unknown
                {
                    continue;
                }
                characters.push(c);
                if matches!(own, Script::Common | Script::Inherited) {
                    continue;
                }
                let code = own.iso15924();
                match counts.iter_mut().find(|(named, _)| *named == code) {
                    Some((_, count)) => *count += 1,
                    None => counts.push((code, 1)),
                }
            }
        }
        // Most first; the sort is stable, so a tie keeps the order met.
        crate::sort::by(&mut counts, |a, b| b.1.cmp(&a.1));
        crate::sort::ascending(&mut characters);
        characters.dedup();
        MappedText {
            scripts: counts.into_iter().map(|(code, _)| code).collect(),
            emoji,
            characters,
        }
    }
}

/// 9.8.3.2: `/Style`'s one entry, `/Panose`, a twelve-byte string — the two
/// bytes of the `OS/2` table's `sFamilyClass`, class then subclass, and the
/// ten of the PANOSE classification. Table 122 lists `/Style` among a
/// CIDFont's descriptor entries, and a simple font's descriptor that carries
/// one is read the same way.
///
/// `None` for a `/Style` that is not a dictionary, a `/Panose` that is not a
/// string, and a string of any other length: none of them states a
/// classification, and part of one is not one.
fn style_panose(doc: &dyn Resolve, descriptor: &Dict) -> Option<(u16, [u8; 10])> {
    let style = doc.resolve_key(descriptor, doc.intern(b"Style"));
    let panose = doc.resolve_key(style.as_dict()?, doc.intern(b"Panose"));
    let all = <[u8; 12]>::try_from(panose.as_string()?.bytes.as_slice()).ok()?;
    let [class, subclass, rest @ ..] = all;
    Some((u16::from_be_bytes([class, subclass]), rest))
}

/// Supplies font programs the document does not embed.
///
/// Implementations must be cheap to call repeatedly or do their own caching:
/// the engine asks once per font per page.
///
/// A program that has a face for the names it knows, and leaves every other name to others:
///
/// ```
/// # use std::collections::BTreeMap;
/// use std::sync::Arc;
/// use tinker_pdf::{FontProvider, FontRequest};
///
/// struct Faces(BTreeMap<String, Arc<Vec<u8>>>);
///
/// impl FontProvider for Faces {
///     fn substitute(&self, request: &FontRequest) -> Option<Arc<Vec<u8>>> {
///         self.0.get(&request.base_font.to_lowercase()).cloned()
///     }
/// }
///
/// let house = Arc::new(vec![0, 1, 0, 0]); // The bytes of its file.
/// let faces = Faces(BTreeMap::from([("harbour-sans".to_string(), house.clone())]));
/// let mut request = FontRequest::default();
/// request.base_font = "Harbour-Sans".to_string();
/// assert_eq!(faces.substitute(&request), Some(house));
/// request.base_font = "Harbour-Serif".to_string();
/// assert!(faces.substitute(&request).is_none());
/// ```
pub trait FontProvider: Send + Sync {
    /// A TrueType or bare CFF program for this request, or `None` to leave the
    /// glyphs undrawn.
    ///
    /// Returning `None` is a legitimate answer — declining to substitute a
    /// symbolic font is better than drawing confidently wrong glyphs — and it
    /// leaves the render reporting `UnreadableFont` exactly as it would
    /// without a provider at all.
    fn substitute(&self, request: &FontRequest) -> Option<Arc<Vec<u8>>>;
}

/// A provider backed by a fixed set of faces, chosen by weight and slope.
///
/// Enough for the common case: a host that has one family available and wants
/// the engine to use it. Faces left empty are filled from whichever is set,
/// so a host with only a regular face still gets text on the page — wrongly
/// weighted, which is better than absent.
///
/// One family for every document that does not bring its fonts:
///
/// ```
/// use tinker_pdf::{FontProvider, FontRequest, SimpleFontProvider};
///
/// # let [regular, bold, italic, bold_italic] = [vec![1], vec![2], vec![3], vec![4]];
/// let family = SimpleFontProvider::new(regular)
///     .with_bold(bold)
///     .with_italic(italic)
///     .with_bold_italic(bold_italic.clone());
/// let mut request = FontRequest::default();
/// (request.bold, request.italic) = (true, true);
/// assert_eq!(family.substitute(&request).as_deref(), Some(&bold_italic));
///
/// // Arrows and mathematics are not letters of the family, unless it is said that they are.
/// request.symbolic = true;
/// assert!(family.substitute(&request).is_none());
/// assert!(family.substituting_symbolic().substitute(&request).is_some());
/// ```
#[derive(Clone, Default)]
pub struct SimpleFontProvider {
    regular: Option<Arc<Vec<u8>>>,
    bold: Option<Arc<Vec<u8>>>,
    italic: Option<Arc<Vec<u8>>>,
    bold_italic: Option<Arc<Vec<u8>>>,
    /// Whether to answer for symbolic fonts, which is usually wrong.
    substitute_symbolic: bool,
}

impl SimpleFontProvider {
    /// A provider with one face, used for everything.
    #[must_use]
    pub fn new(regular: Vec<u8>) -> SimpleFontProvider {
        SimpleFontProvider {
            regular: Some(Arc::new(regular)),
            ..SimpleFontProvider::default()
        }
    }

    /// Adds a bold face.
    #[must_use]
    pub fn with_bold(mut self, bytes: Vec<u8>) -> SimpleFontProvider {
        self.bold = Some(Arc::new(bytes));
        self
    }

    /// Adds an italic face.
    #[must_use]
    pub fn with_italic(mut self, bytes: Vec<u8>) -> SimpleFontProvider {
        self.italic = Some(Arc::new(bytes));
        self
    }

    /// Adds a bold italic face.
    #[must_use]
    pub fn with_bold_italic(mut self, bytes: Vec<u8>) -> SimpleFontProvider {
        self.bold_italic = Some(Arc::new(bytes));
        self
    }

    /// Answers for symbolic fonts too.
    ///
    /// Off by default. A symbolic font defines its own meaning for every code,
    /// so a text face substituted for one draws confidently wrong glyphs —
    /// a page of letters where there should be arrows or mathematics, which
    /// reads as correct and is not.
    #[must_use]
    pub fn substituting_symbolic(mut self) -> SimpleFontProvider {
        self.substitute_symbolic = true;
        self
    }
}

impl FontProvider for SimpleFontProvider {
    fn substitute(&self, request: &FontRequest) -> Option<Arc<Vec<u8>>> {
        if request.symbolic && !self.substitute_symbolic {
            return None;
        }

        let exact = match (request.bold, request.italic) {
            (true, true) => &self.bold_italic,
            (true, false) => &self.bold,
            (false, true) => &self.italic,
            (false, false) => &self.regular,
        };

        exact
            .as_ref()
            .or(self.regular.as_ref())
            .or(self.bold.as_ref())
            .or(self.italic.as_ref())
            .or(self.bold_italic.as_ref())
            .map(Arc::clone)
    }
}

// ---- a font selected by reference (8.4.5's `/Font [font size]`) ----------

/// The first byte of a reserved text-font name. 7.3.5 allows any byte in a
/// name but NUL, so no conforming resource dictionary binds one and no
/// conforming `Tf` writes one.
const RESERVED: u8 = 0;

/// The text-font name a graphics state that sets `/Font [font size]` gives the
/// font in a scope: the scope's own name for the object, when its `/Font`
/// binds one to that reference — the first such entry in file order — so the
/// state and its `Tf` twin select the same name; otherwise the reserved name
/// that spells the reference ([`reserved_name`]), which means the same object
/// in every scope.
pub(crate) fn state_font<R: Resolve + ?Sized>(
    doc: &R,
    resources: &Dict,
    reference: ObjRef,
) -> Vec<u8> {
    let table = doc.resolve_key(resources, Name::FONT);
    let bound = table.as_dict().and_then(|table| {
        table
            .iter()
            .find(|(_, value)| value.as_objref() == Some(reference))
            .and_then(|(name, _)| doc.name_bytes(*name))
    });
    match bound {
        Some(name) => name.to_vec(),
        None => reserved_name(reference),
    }
}

/// The text font and size the `/ExtGState` a scope names `state` sets, under
/// the name [`state_font`] gives it; `None` where it sets none, or sets one a
/// reader cannot read (Table 58: an indirect reference and a finite size).
pub(crate) fn font_of_state<R: Resolve + ?Sized>(
    doc: &R,
    resources: &Dict,
    state: &[u8],
) -> Option<(Vec<u8>, f64)> {
    let table = doc.resolve_key(resources, Name::EXT_G_STATE);
    let entry = doc.resolve(table.as_dict()?.get(doc.intern(state))?);
    let value = doc.resolve(entry.as_dict()?.get(Name::FONT)?);
    let [font, size] = value.as_array()? else {
        return None;
    };
    let reference = font.as_objref()?;
    let size = doc
        .resolve(size)
        .as_number()
        .filter(|size| size.is_finite())?;
    Some((state_font(doc, resources, reference), size))
}

/// The reserved name for a font object: a NUL byte, then its object and
/// generation numbers in decimal.
pub(crate) fn reserved_name(reference: ObjRef) -> Vec<u8> {
    let mut name = vec![RESERVED];
    name.extend_from_slice(format!("{} {}", reference.num, reference.gen).as_bytes());
    name
}

/// The object a reserved name spells, or `None` for any other name.
///
/// Every reader of the text font asks the scope's `/Font` for a name first and
/// this only for one it does not bind, so no name that resolves through `/Font`
/// resolves differently.
pub(crate) fn reserved_reference(name: &[u8]) -> Option<ObjRef> {
    let rest = name.strip_prefix(&[RESERVED])?;
    let (num, gen) = core::str::from_utf8(rest).ok()?.split_once(' ')?;
    Some(ObjRef::new(num.parse().ok()?, gen.parse().ok()?))
}

/// What a warning calls a text-font name: the reference a reserved name
/// spells, `5 0 R` (ruling 10: the warning names the object), or the name
/// itself.
pub(crate) fn shown(name: &[u8]) -> Vec<u8> {
    match reserved_reference(name) {
        Some(reference) => format!("{} {} R", reference.num, reference.gen).into_bytes(),
        None => name.to_vec(),
    }
}

/// A reserved name's font id: its reference with the top bit set, which no
/// interned name's id (a `u32`) can be, and the same in every scope.
pub(crate) fn reserved_id(reference: ObjRef) -> u64 {
    (1 << 63) | (u64::from(reference.num) << 16) | u64::from(reference.gen)
}

/// The reference a reserved name's font id carries, or `None` for any other
/// id.
pub(crate) fn reserved_id_reference(id: u64) -> Option<ObjRef> {
    (id >> 63 == 1).then(|| ObjRef::new(((id >> 16) & 0xFFFF_FFFF) as u32, (id & 0xFFFF) as u16))
}

/// Whether a character collection (9.7.3) is one Adobe publishes a `…-UCS2`
/// map of, which gives each of its CIDs its text whether or not the file
/// spells it out (9.10.2).
///
/// The list is data about the registry rather than about any file, and
/// `Adobe-Identity` is deliberately absent: a CID in it has no published
/// meaning.
pub(crate) fn published_collection(registry: &[u8], ordering: &[u8]) -> bool {
    const COLLECTIONS: [&[u8]; 6] = [b"Japan1", b"Japan2", b"GB1", b"CNS1", b"Korea1", b"KR"];
    registry == b"Adobe" && COLLECTIONS.contains(&ordering)
}

/// Whether a font is one whose glyphs a substitute can stand in for.
///
/// A Type 3 font's glyphs are content streams in the document itself, so
/// there is nothing to substitute: it either draws from its own procedures or
/// not at all.
#[must_use]
pub(crate) fn is_substitutable(font: &Font) -> bool {
    !matches!(font.kind(), tinker_pdf_cos::FontKind::Type3)
}

/// The faces the build carries: the four CJK fallback faces with
/// `cjk-fonts`, and the twelve Liberation faces with `bundled-fonts`, which
/// turns `cjk-fonts` on.
///
/// Not something a caller has to install: it is the *last* place a request
/// goes, after whatever provider the host supplied. A host that has better
/// faces keeps them and this answers only what that one declines, which is
/// what makes the feature additive rather than a policy change.
///
/// **A composite font of the registry's CJK collections is answered by its
/// region's face, and by nothing else** (`docs/design/fallback-faces.md`):
/// Adobe-Japan1 by Source Han Sans JP, Adobe-GB1 by CN, Adobe-CNS1 by TW,
/// Adobe-Korea1 and Adobe-KR by KR. Its name and its descriptor's flags are
/// not read for it — a CJK font's descriptor says it is symbolic, and its
/// name is often a Latin family's — and a Latin face is never its answer:
/// its CIDs stand for characters no Liberation face draws, so a request whose
/// region's face cannot be made ready is declined, not passed on. The face is
/// read by character, through the collection's inverted CMaps
/// (`resources.rs`'s `substitute_choice`), as a host's face is.
///
/// Off by default, and off is still the right default. What it is worth was
/// measured rather than argued — `corpus/ratchet-fonts.json` against
/// `corpus/ratchet.json`, and 52 % of all reported degradation was the absence
/// of a face — but a desktop application, a server with a font package or a
/// web page with a face already loaded all have something better than
/// Liberation and a way to hand it over.
///
/// The face that this build has for Japanese, for something else than a document:
///
/// ```
/// use tinker_pdf::fonts::BundledFonts;
/// use tinker_pdf::{CharacterCollection, FontProvider, FontRequest};
///
/// let mut request = FontRequest::default();
/// request.character_collection = Some(CharacterCollection {
///     registry: "Adobe".to_string(),
///     ordering: "Japan1".to_string(),
///     supplement: Some(7),
/// });
/// assert!(BundledFonts.substitute(&request).is_some());
/// ```
#[cfg(any(feature = "bundled-fonts", feature = "cjk-fonts"))]
#[derive(Clone, Copy, Debug, Default)]
pub struct BundledFonts;

/// The faces this build carries, as a provider: a `BundledFonts` with
/// `bundled-fonts` or `cjk-fonts`, and `None` in a build without either.
///
/// A document asks them by itself, after its host's own; this is for a host
/// that wants one of them for something else, or asks which build it has.
///
/// Whether a program has to look for fonts by itself, or has some with it:
///
/// ```
/// use tinker_pdf::{fonts, FontRequest};
///
/// let mut request = FontRequest::default();
/// request.base_font = "Helvetica".to_string();
/// let has_one = fonts::bundled().is_some_and(|faces| faces.substitute(&request).is_some());
/// let told = if has_one { "Ready." } else { "Install a font, or name a folder of them." };
/// assert_eq!(told == "Ready.", has_one);
/// ```
#[must_use]
pub fn bundled() -> Option<Arc<dyn FontProvider>> {
    effective(None)
}

#[cfg(any(feature = "bundled-fonts", feature = "cjk-fonts"))]
impl FontProvider for BundledFonts {
    fn substitute(&self, request: &FontRequest) -> Option<Arc<Vec<u8>>> {
        #[cfg(feature = "cjk-fonts")]
        if let Some(region) = cjk_region(request) {
            return tinker_pdf_font::bundled::cjk_face(region);
        }
        #[cfg(feature = "bundled-fonts")]
        {
            latin_face(request)
        }
        #[cfg(not(feature = "bundled-fonts"))]
        {
            None
        }
    }
}

/// The CJK region whose face answers `request`: a composite font's character
/// collection, where it is one of the registry's five CJK collections.
#[cfg(feature = "cjk-fonts")]
fn cjk_region(request: &FontRequest) -> Option<tinker_pdf_font::bundled::Region> {
    let collection = request.character_collection.as_ref()?;
    tinker_pdf_font::bundled::Region::of(&collection.registry, &collection.ordering)
}

/// The Liberation face for a request, by its name and flags, or `None` where
/// `family_for` declines it: a symbolic font, by its flag or its name.
#[cfg(feature = "bundled-fonts")]
fn latin_face(request: &FontRequest) -> Option<Arc<Vec<u8>>> {
    let family = tinker_pdf_font::bundled::family_for(
        &request.base_font,
        request.serif,
        request.fixed_pitch,
        request.symbolic,
    )?;
    liberation(family, request.bold, request.italic)
}

/// The Liberation face of `family` that is cut so.
#[cfg(feature = "bundled-fonts")]
pub(crate) fn liberation(
    family: tinker_pdf_font::bundled::Family,
    bold: bool,
    italic: bool,
) -> Option<Arc<Vec<u8>>> {
    use tinker_pdf_font::bundled::{face, Family};

    let index = match family {
        Family::Sans => 0,
        Family::Serif => 4,
        Family::Mono => 8,
    } + usize::from(bold)
        + (usize::from(italic) << 1);

    // One heap copy per face that is actually asked for, kept forever.
    // The trait hands back an `Arc<Vec<u8>>` and the faces are
    // `&'static [u8]`, so a copy is unavoidable; what is avoidable is
    // making it per page, and making all twelve when a document uses one.
    static FACES: [std::sync::OnceLock<Arc<Vec<u8>>>; 12] =
        [const { std::sync::OnceLock::new() }; 12];
    let slot = FACES.get(index)?;
    Some(Arc::clone(slot.get_or_init(|| {
        Arc::new(face(family, bold, italic).to_vec())
    })))
}

/// Two providers in order: the host's, then whatever answers for it.
#[cfg(any(feature = "bundled-fonts", feature = "cjk-fonts"))]
struct Chain {
    first: Arc<dyn FontProvider>,
    then: Arc<dyn FontProvider>,
}

#[cfg(any(feature = "bundled-fonts", feature = "cjk-fonts"))]
impl FontProvider for Chain {
    fn substitute(&self, request: &FontRequest) -> Option<Arc<Vec<u8>>> {
        // Per request, not per document. A host provider that has a face for
        // the body text and none for the monospaced code sample must be able
        // to answer one and decline the other, which a document-level "did the
        // host supply a provider?" test cannot express.
        self.first
            .substitute(request)
            .or_else(|| self.then.substitute(request))
    }
}

/// What the engine will actually ask, given what the caller supplied.
///
/// The one place the bundled faces are attached, so `open_with` and
/// `with_fonts` cannot disagree about whether they apply. With neither
/// `bundled-fonts` nor `cjk-fonts` this is the identity and compiles to
/// nothing; with `cjk-fonts` alone, the faces attached answer CJK requests
/// only.
#[must_use]
pub(crate) fn effective(supplied: Option<Arc<dyn FontProvider>>) -> Option<Arc<dyn FontProvider>> {
    #[cfg(not(any(feature = "bundled-fonts", feature = "cjk-fonts")))]
    {
        supplied
    }
    #[cfg(any(feature = "bundled-fonts", feature = "cjk-fonts"))]
    {
        Some(match supplied {
            None => Arc::new(BundledFonts),
            Some(first) => Arc::new(Chain {
                first,
                then: Arc::new(BundledFonts),
            }),
        })
    }
}

/// The faces a document draws the fonts it does not embed with: the
/// provider it asks — the host's, chained before the bundled faces in a
/// build that carries them ([`effective`]) — and whether a face the provider
/// substitutes is drawn metric-matched (`docs/design/metric-substitution.md`,
/// "The switch").
///
/// What every page and every resource scope of the document is handed in
/// place of the bare provider, so a scope that draws a substituted glyph
/// draws it under the document's setting, and a scope a cache keeps keeps the
/// setting its glyphs were drawn under.
pub(crate) struct Faces {
    /// The provider, made effective.
    provider: Arc<dyn FontProvider>,
    /// Whether a substituted glyph is fitted, sheared, scaled and emboldened.
    metric_matching: bool,
}

impl Faces {
    /// The faces a document with `supplied` draws by, `metric_matching` its
    /// switch: `None` where no provider answers at all.
    pub(crate) fn of(
        supplied: Option<Arc<dyn FontProvider>>,
        metric_matching: bool,
    ) -> Option<Arc<Faces>> {
        effective(supplied).map(|provider| {
            Arc::new(Faces {
                provider,
                metric_matching,
            })
        })
    }

    /// These faces with the switch set to `metric_matching`.
    pub(crate) fn matching(&self, metric_matching: bool) -> Faces {
        Faces {
            provider: Arc::clone(&self.provider),
            metric_matching,
        }
    }

    /// Whether a substituted glyph is drawn metric-matched.
    pub(crate) fn metric_matching(&self) -> bool {
        self.metric_matching
    }
}

impl FontProvider for Faces {
    fn substitute(&self, request: &FontRequest) -> Option<Arc<Vec<u8>>> {
        self.provider.substitute(request)
    }
}

/// The most bytes a WOFF or WOFF 2.0 container is unpacked to before its
/// faces are described: the bound [`crate::FontMetrics`] and the EPUB reader
/// hold a container to.
const MAX_UNPACKED_FACE: usize = 16 << 20;

/// The most members of one collection [`describe_faces`] describes. A
/// collection's header may name as many directories as it holds offsets,
/// and each may name the same large tables, so a few bytes could ask for a
/// description of millions of faces (ruling 1); a collection a system ships
/// holds a few dozen, and the members past these are not described.
///
/// Whether there may be more faces in a file than are described of it:
///
/// ```
/// use tinker_pdf::{describe_faces, MAX_DESCRIBED_FACES};
///
/// let is_cut_off = |file: &[u8]| describe_faces(file).len() >= MAX_DESCRIBED_FACES as usize;
/// assert!(!is_cut_off(b"no font"));
/// ```
pub const MAX_DESCRIBED_FACES: u32 = 256;

/// `glyf`, `CFF ` and `CFF2`, the outline tables a face may draw from.
const TAG_GLYF: u32 = u32::from_be_bytes(*b"glyf");
const TAG_CFF: u32 = u32::from_be_bytes(*b"CFF ");
const TAG_CFF2: u32 = u32::from_be_bytes(*b"CFF2");
/// `OS/2`.
const TAG_OS2: u32 = u32::from_be_bytes(*b"OS/2");

/// One face of a font file, described from its own tables, for a host that
/// chooses among faces (`docs/design/system-fonts.md`, *A face, described
/// through the facade*).
///
/// Every field is what the face's own tables state: a table the face lacks,
/// or one too short to hold the field, gives `None` for what it holds, never
/// a guess.
///
/// The first of a folder's faces that has every letter of a name:
///
/// ```
/// use tinker_pdf::{describe_faces, FaceDescription};
///
/// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
/// # let files = [std::fs::read(path)?];
/// let faces: Vec<FaceDescription> = files.iter().flat_map(|file| describe_faces(file)).collect();
/// let face_for = |name: &str| faces.iter().find(|face| name.chars().all(|c| face.draws(c)));
/// let family = face_for("AAA").and_then(|face| face.family.as_deref());
/// assert_eq!(family, Some("Two Colours"));
/// assert!(face_for("Ada").is_none());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FaceDescription {
    /// Which member of its file the face is: its index in a collection's
    /// `ttcf` header, 0 for a lone face.
    pub index: u32,
    /// The family: the typographic family, `name` ID 16, where the face has
    /// one, else ID 1 ([`tinker_pdf_font::Sfnt::name`] says which record).
    pub family: Option<String>,
    /// The subfamily: the typographic subfamily, ID 17, where the face has
    /// one, else ID 2.
    pub subfamily: Option<String>,
    /// The full name, ID 4.
    pub full_name: Option<String>,
    /// The PostScript name, ID 6.
    pub postscript_name: Option<String>,
    /// `OS/2`'s `usWeightClass`.
    pub weight_class: Option<u16>,
    /// Whether the face is italic: `OS/2`'s `fsSelection` bit 0, or, where
    /// the face has no `OS/2` at all, `head`'s `macStyle` bit 1.
    pub italic: Option<bool>,
    /// Whether every glyph is one width: `post`'s `isFixedPitch` set, or a
    /// PANOSE of the Latin Text family (2) whose proportion is Monospaced (9).
    /// `None` where the face has neither table to say.
    pub fixed_pitch: Option<bool>,
    /// `OS/2`'s ten PANOSE digits, family kind first.
    pub panose: Option<[u8; 10]>,
    /// `OS/2`'s `sFamilyClass`: the class in the high byte, the subclass in
    /// the low, as [`FontRequest::family_class`] states a document's.
    pub family_class: Option<u16>,
    /// `OS/2`'s `ulCodePageRange1` and `ulCodePageRange2`, which version 1
    /// added.
    pub code_page_ranges: Option<[u32; 2]>,
    /// `OS/2`'s `ulUnicodeRange1` to `ulUnicodeRange4`.
    pub unicode_ranges: Option<[u32; 4]>,
    /// The characters the face draws, as sorted, disjoint inclusive ranges:
    /// those its `cmap` maps to a glyph other than `.notdef` that has an
    /// outline in `glyf`, `CFF ` or `CFF2`. Drawing is what the engine does
    /// with a substituted face — it draws none of a substituted face's colour
    /// tables — so a character whose glyph lives only in `sbix` or `CBDT`, or
    /// one whose glyph is blank, as a space's is, is not among them.
    pub drawn: Vec<(char, char)>,
}

impl FaceDescription {
    /// Whether the face draws `c` ([`FaceDescription::drawn`]).
    #[must_use]
    pub fn draws(&self, c: char) -> bool {
        self.drawn
            .binary_search_by(|(first, last)| {
                if *last < c {
                    std::cmp::Ordering::Less
                } else if *first > c {
                    std::cmp::Ordering::Greater
                } else {
                    std::cmp::Ordering::Equal
                }
            })
            .is_ok()
    }
}

/// Every face `bytes` holds, each described from its own tables: the one
/// face of an sfnt, each member of a TrueType or OpenType collection, in
/// header order and under [`MAX_DESCRIBED_FACES`], and a WOFF or WOFF 2.0
/// container's after it is unpacked. Pure: bytes in, values out.
///
/// A member whose table directory does not read is not described, and the
/// others are; bytes no reader takes as a font, or a container that does not
/// unpack, describe nothing.
///
/// A menu of the faces in a file, by the names that people know them by:
///
/// ```
/// use tinker_pdf::describe_faces;
///
/// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
/// # let file = std::fs::read(path)?;
/// let mut menu = Vec::new();
/// for face in describe_faces(&file) {
///     let family = face.family.unwrap_or_else(|| "Unnamed".to_string());
///     menu.push(format!("{family} {}", face.subfamily.unwrap_or_default()));
/// }
/// assert_eq!(menu, ["Two Colours Regular"]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[must_use]
pub fn describe_faces(bytes: &[u8]) -> Vec<FaceDescription> {
    let Some(data) = unpacked(bytes) else {
        return Vec::new();
    };
    let faces = tinker_pdf_font::Sfnt::faces(&data).min(MAX_DESCRIBED_FACES);
    (0..faces)
        .filter_map(|index| {
            let sfnt = tinker_pdf_font::Sfnt::parse_face(&data, index)?;
            Some(describe(&sfnt, index))
        })
        .collect()
}

/// Member `member` of the collection `bytes` holds, written out as a face of
/// its own — its table directory and every table it names, as
/// [`tinker_pdf_font::Sfnt::write_face`] writes them — so that a reader that
/// takes a collection's first member, as this engine reads a document's
/// embedded collection, reads the member chosen. A lone face is member 0,
/// and a WOFF or WOFF 2.0 container is unpacked first. Pure: bytes in, bytes
/// out.
///
/// `None` for a member past the file's, one whose directory does not read or
/// one of whose tables runs past the bytes, and for bytes that are no font.
///
/// The second face of a file that holds several, as a file of its own:
///
/// ```
/// use tinker_pdf::{describe_faces, face_of_member};
///
/// # fn collection(face: &[u8]) -> Vec<u8> {
/// #     // Two members, both of them the one face behind the header.
/// #     let mut file = b"ttcf\0\x01\0\0\0\0\0\x02\0\0\0\x14\0\0\0\x14".to_vec();
/// #     file.extend(face);
/// #     for table in 0..usize::from(face[5]) {
/// #         let at = 20 + 12 + 16 * table + 8;
/// #         let offset =
/// #             file[at..at + 4].iter().fold(0, |sum, &byte| 256 * sum + u32::from(byte));
/// #         let offset: u32 = offset + 20;
/// #         file[at..at + 4].copy_from_slice(&offset.to_be_bytes());
/// #     }
/// #     file
/// # }
/// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
/// # let file = collection(&std::fs::read(path)?);
/// assert_eq!(describe_faces(&file).len(), 2);
/// let second = face_of_member(&file, 1).ok_or("there is no second")?;
/// assert_eq!(describe_faces(&second)[0].family.as_deref(), Some("Two Colours"));
/// assert!(face_of_member(&file, 2).is_none());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[must_use]
pub fn face_of_member(bytes: &[u8], member: u32) -> Option<Vec<u8>> {
    let data = unpacked(bytes)?;
    tinker_pdf_font::Sfnt::parse_face(&data, member)?.write_face()
}

/// `bytes`, a WOFF or WOFF 2.0 container unpacked; `None` for one that does
/// not unpack within [`MAX_UNPACKED_FACE`].
fn unpacked(bytes: &[u8]) -> Option<std::borrow::Cow<'_, [u8]>> {
    if tinker_pdf_font::woff::packaging(bytes).is_some() {
        return tinker_pdf_font::woff::decode(bytes, MAX_UNPACKED_FACE)
            .ok()
            .map(std::borrow::Cow::Owned);
    }
    Some(std::borrow::Cow::Borrowed(bytes))
}

/// One face, described; see [`FaceDescription`].
fn describe(sfnt: &tinker_pdf_font::Sfnt<'_>, index: u32) -> FaceDescription {
    let style = sfnt.style();
    let named =
        |preferred: u16, fallback: u16| sfnt.name(preferred).or_else(|| sfnt.name(fallback));
    // `fsSelection` bit 0; `macStyle` bit 1 only where the face has no
    // `OS/2`, so that one cut before `fsSelection` says nothing rather than
    // `head` saying it in its place.
    let italic = if sfnt.table(TAG_OS2).is_some() {
        style.selection.map(|selection| selection & 0x0001 != 0)
    } else {
        style.mac_style.map(|mac| mac & 0x0002 != 0)
    };
    // PANOSE's Latin Text family (2), proportion (the fourth digit)
    // Monospaced (9).
    let monospaced = style.panose.map(|panose| panose[0] == 2 && panose[3] == 9);
    let fixed_pitch = match (style.fixed_pitch, monospaced) {
        (None, None) => None,
        (post, panose) => Some(post.unwrap_or(false) || panose.unwrap_or(false)),
    };
    FaceDescription {
        index,
        family: named(16, 1),
        subfamily: named(17, 2),
        full_name: sfnt.name(4),
        postscript_name: sfnt.name(6),
        weight_class: style.weight_class,
        italic,
        fixed_pitch,
        panose: style.panose,
        family_class: style.family_class.map(|class| class as u16),
        code_page_ranges: style.code_page_ranges,
        unicode_ranges: style.unicode_ranges,
        drawn: drawn(sfnt),
    }
}

/// The characters `sfnt` draws, as sorted, disjoint inclusive ranges: those
/// its `cmap` maps to a glyph other than `.notdef` whose outline — from
/// `glyf` where the face has it, else `CFF `, else `CFF2` at its default — is
/// not empty. Each glyph's outline is read once, however many characters map
/// to it.
fn drawn(sfnt: &tinker_pdf_font::Sfnt<'_>) -> Vec<(char, char)> {
    let cff = sfnt.table(TAG_CFF).and_then(tinker_pdf_font::Cff::parse);
    let cff2 = sfnt
        .table(TAG_CFF2)
        .and_then(|table| tinker_pdf_font::Cff2::parse(table).ok());
    let glyf = sfnt.table(TAG_GLYF).is_some();
    let mut outlined: BTreeMap<u16, bool> = BTreeMap::new();
    let mut draws = |glyph: u16| -> bool {
        *outlined.entry(glyph).or_insert_with(|| {
            let outline = if glyf {
                tinker_pdf_font::glyf::outline(sfnt, glyph)
            } else if let Some(cff) = &cff {
                cff.outline(glyph)
            } else {
                cff2.as_ref().and_then(|cff2| cff2.outline(glyph).ok())
            };
            outline.is_some_and(|outline| !outline.is_empty())
        })
    };
    let mut ranges: Vec<(char, char)> = Vec::new();
    for (c, glyph) in sfnt.char_map() {
        if glyph == 0 || !draws(glyph) {
            continue;
        }
        match ranges.last_mut() {
            Some((_, last)) if char::from_u32(u32::from(*last) + 1) == Some(c) => *last = c,
            _ => ranges.push((c, c)),
        }
    }
    ranges
}

#[cfg(test)]
mod tests {
    use super::*;
    use tinker_pdf_cos::CosDocument;

    fn doc_with(font: &str) -> (CosDocument, Dict) {
        let bytes = format!(
            "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n\
3 0 obj\n{font}\nendobj\n\
trailer\n<< /Size 4 /Root 1 0 R >>\n%%EOF\n"
        );
        let doc = CosDocument::open(bytes.into_bytes()).expect("it opens");
        let dict = doc
            .get(tinker_pdf_cos::ObjRef::new(3, 0))
            .expect("the font loads")
            .as_dict()
            .cloned()
            .expect("a dictionary");
        (doc, dict)
    }

    #[test]
    fn a_subset_prefix_is_stripped() {
        let (doc, dict) = doc_with("<< /Type /Font /BaseFont /ABCDEF+Helvetica >>");
        assert_eq!(FontRequest::read(&doc, &dict).base_font, "Helvetica");
    }

    /// The tag is exactly six capitals. A plus in an ordinary name is part of
    /// the name, and stripping it would lose half of it.
    #[test]
    fn something_that_only_looks_like_a_subset_prefix_is_kept() {
        for name in ["/Abc+Helvetica", "/TOOLONGX+Helvetica", "/abcdef+Helvetica"] {
            let (doc, dict) = doc_with(&format!("<< /Type /Font /BaseFont {name} >>"));
            let read = FontRequest::read(&doc, &dict).base_font;
            assert!(read.contains('+'), "{name} became {read}");
        }
    }

    #[test]
    fn the_descriptor_flags_are_read() {
        let (doc, dict) = doc_with(
            "<< /Type /Font /BaseFont /Times /FontDescriptor \
             << /Flags 7 /StemV 40 >> >>",
        );
        let request = FontRequest::read(&doc, &dict);
        assert!(request.fixed_pitch, "bit 1");
        assert!(request.serif, "bit 2");
        assert!(request.symbolic, "bit 3");
        assert!(!request.bold);
    }

    /// Plenty of producers set neither flag and put both in the name.
    #[test]
    fn weight_and_slope_are_taken_from_the_name_as_well() {
        let (doc, dict) = doc_with("<< /Type /Font /BaseFont /Helvetica-BoldOblique >>");
        let request = FontRequest::read(&doc, &dict);
        assert!(request.bold, "from the name");
        assert!(request.italic, "oblique counts");
    }

    /// A face of mathematics often states its slant alone, under a name that
    /// says nothing of it; a composite font's is its descendant's.
    #[test]
    fn a_slant_alone_states_an_italic() {
        let states = |font: &str| {
            let (doc, dict) = doc_with(font);
            states_italic(&doc, &dict)
        };
        let descriptor = "/FontDescriptor << /ItalicAngle -14.04 >>";
        assert!(states(&format!(
            "<< /Type /Font /BaseFont /CMMI10 {descriptor} >>"
        )));
        assert!(states(&format!(
            "<< /Type /Font /Subtype /Type0 /BaseFont /CMMI10 \
             /DescendantFonts [<< /Type /Font /BaseFont /CMMI10 {descriptor} >>] >>"
        )));
        assert!(states("<< /Type /Font /BaseFont /Times-Italic >>"));
        assert!(states(
            "<< /Type /Font /BaseFont /Plain /FontDescriptor << /Flags 64 >> >>"
        ));
        for upright in [
            "<< /Type /Font /BaseFont /CMR10 /FontDescriptor << /ItalicAngle 0 >> >>",
            "<< /Type /Font /BaseFont /CMR10 >>",
        ] {
            assert!(!states(upright), "{upright}");
        }
    }

    #[test]
    fn a_wide_stem_reads_as_bold() {
        let (doc, dict) =
            doc_with("<< /Type /Font /BaseFont /Plain /FontDescriptor << /StemV 160 >> >>");
        assert!(FontRequest::read(&doc, &dict).bold);
    }

    /// The descriptor of a composite font is on its descendant, and looking
    /// only at the parent finds nothing at all.
    #[test]
    fn a_composite_fonts_descriptor_is_found_on_the_descendant() {
        let bytes: &[u8] = b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n\
3 0 obj\n<< /Type /Font /Subtype /Type0 /BaseFont /GHIJKL+Noto-Bold\n\
   /DescendantFonts [4 0 R] >>\nendobj\n\
4 0 obj\n<< /Type /Font /Subtype /CIDFontType2 /BaseFont /Noto-Bold\n\
   /FontDescriptor << /Flags 2 >> >>\nendobj\n\
trailer\n<< /Size 5 /Root 1 0 R >>\n%%EOF\n";
        let doc = CosDocument::open(bytes).expect("it opens");
        let dict = doc
            .get(tinker_pdf_cos::ObjRef::new(3, 0))
            .expect("loads")
            .as_dict()
            .cloned()
            .expect("a dictionary");

        let request = FontRequest::read(&doc, &dict);
        assert!(request.serif, "the descendant's flags are read");
        assert!(request.bold, "and the name still applies");
        assert_eq!(request.base_font, "Noto-Bold");
    }

    /// 9.8.3.2: the family class and the ten PANOSE bytes, from a simple
    /// font's descriptor and from a composite font's descendant's, which is
    /// where the flags are read from too.
    #[test]
    fn the_descriptor_panose_is_read() {
        // Class 8 (sans serif), subclass 1, then a PANOSE of a sans face.
        let (doc, dict) = doc_with(
            "<< /Type /Font /Subtype /TrueType /BaseFont /Sans /FontDescriptor \
             << /Flags 32 /Style << /Panose <0801020B0604020202020204> >> >> >>",
        );
        let request = FontRequest::read(&doc, &dict);
        assert_eq!(request.family_class, Some(0x0801));
        assert_eq!(request.panose, Some([2, 0x0B, 6, 4, 2, 2, 2, 2, 2, 4]));

        let bytes: &[u8] = b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n\
3 0 obj\n<< /Type /Font /Subtype /Type0 /BaseFont /Mincho-Identity-H\n\
   /Encoding /Identity-H /DescendantFonts [4 0 R]\n\
   /FontDescriptor << /Style << /Panose <000000000000000000000000> >> >> >>\nendobj\n\
4 0 obj\n<< /Type /Font /Subtype /CIDFontType0 /BaseFont /Mincho\n\
   /FontDescriptor << /Flags 6 /Style << /Panose <01 05 02 02 03 00 00 00 00 00 00 00> >> >> >>\nendobj\n\
trailer\n<< /Size 5 /Root 1 0 R >>\n%%EOF\n";
        let doc = CosDocument::open(bytes).expect("it opens");
        let dict = doc
            .get(tinker_pdf_cos::ObjRef::new(3, 0))
            .expect("loads")
            .as_dict()
            .cloned()
            .expect("a dictionary");
        let request = FontRequest::read(&doc, &dict);
        assert_eq!(
            request.family_class,
            Some(0x0105),
            "the descendant's descriptor, as 9.8.3.2's own example writes it, \
             and not the one a Type 0 dictionary has no business carrying"
        );
        assert_eq!(request.panose, Some([2, 2, 3, 0, 0, 0, 0, 0, 0, 0]));
    }

    /// A string of eleven or thirteen bytes, a name, a `/Style` with no
    /// `/Panose`, one that is not a dictionary and a descriptor with no
    /// `/Style` at all: each states no classification, and none is made up
    /// from what is there — neither the family class nor the PANOSE.
    #[test]
    fn a_malformed_panose_is_absent_not_guessed() {
        for style in [
            "/Style << /Panose <0801020B06040202020202> >>",
            "/Style << /Panose <0801020B060402020202020400> >>",
            "/Style << /Panose /Sans >>",
            "/Style << /Panose [8 1 2 11 6 4 2 2 2 2 2 4] >>",
            "/Style << >>",
            "/Style 7",
            "/Style [<0801020B0604020202020204>]",
            "",
        ] {
            let (doc, dict) = doc_with(&format!(
                "<< /Type /Font /Subtype /TrueType /BaseFont /Sans \
                 /FontDescriptor << /Flags 32 {style} >> >>"
            ));
            let request = FontRequest::read(&doc, &dict);
            assert_eq!(request.family_class, None, "{style:?} gave a family class");
            assert_eq!(request.panose, None, "{style:?} gave a PANOSE");
        }

        // A font with no descriptor, which the standard 14 are, has nothing
        // to state either.
        let (doc, dict) = doc_with("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>");
        let request = FontRequest::read(&doc, &dict);
        assert_eq!((request.family_class, request.panose), (None, None));
    }

    fn request(bold: bool, italic: bool, symbolic: bool) -> FontRequest {
        FontRequest {
            base_font: "Whatever".to_string(),
            bold,
            italic,
            symbolic,
            ..FontRequest::default()
        }
    }

    #[test]
    fn the_closest_face_is_chosen() {
        let provider = SimpleFontProvider::new(b"regular".to_vec())
            .with_bold(b"bold".to_vec())
            .with_italic(b"italic".to_vec())
            .with_bold_italic(b"both".to_vec());

        let of = |b, i| {
            provider
                .substitute(&request(b, i, false))
                .map(|f| String::from_utf8_lossy(&f).into_owned())
        };
        assert_eq!(of(false, false).as_deref(), Some("regular"));
        assert_eq!(of(true, false).as_deref(), Some("bold"));
        assert_eq!(of(false, true).as_deref(), Some("italic"));
        assert_eq!(of(true, true).as_deref(), Some("both"));
    }

    /// A host with only one face still gets text on the page. Wrongly
    /// weighted text is better than none.
    #[test]
    fn a_missing_face_falls_back_rather_than_declining() {
        let provider = SimpleFontProvider::new(b"regular".to_vec());
        assert!(provider.substitute(&request(true, true, false)).is_some());
    }

    /// A text face standing in for a symbolic font draws letters where there
    /// should be arrows, which reads as correct and is not.
    #[test]
    fn symbolic_fonts_are_declined_unless_asked_for() {
        let provider = SimpleFontProvider::new(b"regular".to_vec());
        assert!(provider.substitute(&request(false, false, true)).is_none());

        let willing = SimpleFontProvider::new(b"regular".to_vec()).substituting_symbolic();
        assert!(willing.substitute(&request(false, false, true)).is_some());
    }

    #[test]
    fn a_provider_with_nothing_declines() {
        let provider = SimpleFontProvider::default();
        assert!(provider.substitute(&request(false, false, false)).is_none());
    }

    /// A request for an unembedded composite font of `registry` and
    /// `ordering`, named `base_font`, symbolic or not.
    #[cfg(feature = "cjk-fonts")]
    fn composite(base_font: &str, registry: &str, ordering: &str, symbolic: bool) -> FontRequest {
        FontRequest {
            base_font: base_font.to_string(),
            symbolic,
            character_collection: Some(CharacterCollection {
                registry: registry.to_string(),
                ordering: ordering.to_string(),
                supplement: Some(0),
            }),
            ..FontRequest::default()
        }
    }

    /// **A CJK collection is answered by its region's face** (FT-01.9),
    /// whatever its name or its symbolic flag says: the program
    /// `tinker_pdf_font::bundled::cjk_face` made ready for the region, the
    /// one every request shares. A name the Latin families would claim, and
    /// the bold and italic flags, change nothing.
    #[cfg(feature = "cjk-fonts")]
    #[test]
    fn a_cjk_collection_is_answered_by_its_regions_face() {
        use tinker_pdf_font::bundled::{cjk_face, Region};

        for (ordering, region) in [
            ("Japan1", Region::Japan),
            ("GB1", Region::SimplifiedChinese),
            ("CNS1", Region::TraditionalChinese),
            ("Korea1", Region::Korea),
            ("KR", Region::Korea),
        ] {
            let face = cjk_face(region).expect("the region's face is made ready");
            for name in [
                "KozMinPr6N-Regular",
                "Helvetica-Bold",
                "TimesNewRoman",
                "Courier",
            ] {
                for symbolic in [true, false] {
                    let mut request = composite(name, "Adobe", ordering, symbolic);
                    request.bold = name.contains("Bold");
                    let answer = BundledFonts
                        .substitute(&request)
                        .unwrap_or_else(|| panic!("{ordering} {name} symbolic={symbolic}"));
                    assert!(
                        Arc::ptr_eq(&answer, &face),
                        "{ordering} {name} symbolic={symbolic}: its region's face"
                    );
                }
            }
        }
    }

    /// **A CJK request is never answered with a Latin face**, in a build that
    /// carries both: the Liberation face its name would choose is not what
    /// comes back.
    #[cfg(feature = "bundled-fonts")]
    #[test]
    fn a_cjk_request_is_answered_by_no_latin_face() {
        use tinker_pdf_font::bundled::{face, Family};

        let request = composite("Helvetica", "Adobe", "Japan1", false);
        let answer = BundledFonts.substitute(&request).expect("an answer");
        for family in [Family::Sans, Family::Serif, Family::Mono] {
            for bold in [false, true] {
                for italic in [false, true] {
                    assert_ne!(
                        answer.as_slice(),
                        face(family, bold, italic),
                        "{family:?} bold={bold} italic={italic}"
                    );
                }
            }
        }
    }

    /// **A collection of no region is no CJK request**: `Identity`, another
    /// registry and the registry's Manga1 are read as the font's name and
    /// flags read it — Liberation Sans for `Helvetica`, nothing for a
    /// symbolic font.
    #[cfg(feature = "bundled-fonts")]
    #[test]
    fn a_collection_of_no_region_falls_to_the_latin_families() {
        use tinker_pdf_font::bundled::{face, Family};

        for (registry, ordering) in [
            ("Adobe", "Identity"),
            ("Acme", "Japan1"),
            ("Adobe", "Manga1"),
        ] {
            let latin = composite("Helvetica", registry, ordering, false);
            assert_eq!(
                BundledFonts
                    .substitute(&latin)
                    .as_deref()
                    .map(Vec::as_slice),
                Some(face(Family::Sans, false, false)),
                "{registry}-{ordering}"
            );
            let symbolic = composite("Helvetica", registry, ordering, true);
            assert!(
                BundledFonts.substitute(&symbolic).is_none(),
                "{registry}-{ordering}, symbolic"
            );
        }
    }

    /// A build says what it carries: the provider every document asks last, or
    /// none.
    #[test]
    fn a_build_hands_over_the_faces_it_carries() {
        let carries = cfg!(any(feature = "bundled-fonts", feature = "cjk-fonts"));
        assert_eq!(bundled().is_some(), carries);
    }

    /// **With `cjk-fonts` and no `bundled-fonts`, only a CJK request is
    /// answered**: the wasm CJK profile carries no Latin face, so a base-14
    /// request, and a composite font of no region, are declined.
    #[cfg(all(feature = "cjk-fonts", not(feature = "bundled-fonts")))]
    #[test]
    fn without_the_latin_faces_only_a_cjk_request_is_answered() {
        assert!(BundledFonts
            .substitute(&request(false, false, false))
            .is_none());
        let identity = composite("Helvetica", "Adobe", "Identity", false);
        assert!(BundledFonts.substitute(&identity).is_none());
        let japan1 = composite("Helvetica", "Adobe", "Japan1", false);
        assert!(BundledFonts.substitute(&japan1).is_some());
    }

    // ---- A face, described (FT-13.2) -------------------------------------

    /// A table of big-endian `u16`s.
    fn words(values: &[u16]) -> Vec<u8> {
        values.iter().flat_map(|v| v.to_be_bytes()).collect()
    }

    /// An sfnt directory of `tables`, in tag order, each 4-byte aligned.
    fn sfnt(version: u32, tables: &[([u8; 4], Vec<u8>)]) -> Vec<u8> {
        let mut sorted = tables.to_vec();
        sorted.sort_by_key(|(tag, _)| *tag);
        let mut out = version.to_be_bytes().to_vec();
        out.extend(words(&[sorted.len() as u16, 0, 0, 0]));
        let mut offset = 12 + 16 * sorted.len();
        let mut body = Vec::new();
        for (tag, data) in &sorted {
            out.extend_from_slice(tag);
            out.extend(0u32.to_be_bytes());
            out.extend((offset as u32).to_be_bytes());
            out.extend((data.len() as u32).to_be_bytes());
            body.extend_from_slice(data);
            while body.len() % 4 != 0 {
                body.push(0);
            }
            offset = 12 + 16 * sorted.len() + body.len();
        }
        out.extend(body);
        out
    }

    /// A `name` table of Windows US English records, `(name ID, text)`.
    fn names(records: &[(u16, &str)]) -> Vec<u8> {
        let count = records.len() as u16;
        let mut out = words(&[0, count, 6 + 12 * count]);
        let mut strings = Vec::new();
        for (id, text) in records {
            let bytes: Vec<u8> = text.encode_utf16().flat_map(u16::to_be_bytes).collect();
            out.extend(words(&[
                3,
                1,
                0x0409,
                *id,
                bytes.len() as u16,
                strings.len() as u16,
            ]));
            strings.extend(bytes);
        }
        out.extend(strings);
        out
    }

    /// An `OS/2` of version 4: `usWeightClass`, `sFamilyClass`, PANOSE,
    /// `fsSelection`, Unicode ranges 1 to 4 and code-page ranges 5 and 6.
    fn os2(weight: u16, class: u16, panose: [u8; 10], selection: u16) -> Vec<u8> {
        let mut os2 = vec![0u8; 96];
        os2[0..2].copy_from_slice(&4u16.to_be_bytes());
        os2[4..6].copy_from_slice(&weight.to_be_bytes());
        os2[30..32].copy_from_slice(&class.to_be_bytes());
        os2[32..42].copy_from_slice(&panose);
        for (n, at) in [42usize, 46, 50, 54, 78, 82].iter().enumerate() {
            os2[*at..*at + 4].copy_from_slice(&(n as u32 + 1).to_be_bytes());
        }
        os2[62..64].copy_from_slice(&selection.to_be_bytes());
        os2
    }

    /// A `head` at 1000 units, its `macStyle` `style`, `loca` short, and a
    /// `checkSumAdjustment` the file does not sum to.
    fn head(style: u16) -> Vec<u8> {
        let mut head = vec![0u8; 54];
        head[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
        head[8..12].copy_from_slice(&0x0102_0304u32.to_be_bytes());
        head[12..16].copy_from_slice(&0x5F0F_3CF5u32.to_be_bytes());
        head[18..20].copy_from_slice(&1000u16.to_be_bytes());
        head[44..46].copy_from_slice(&style.to_be_bytes());
        head
    }

    /// A `post` of version 3 whose `isFixedPitch` is `fixed`.
    fn post(fixed: bool) -> Vec<u8> {
        let mut post = vec![0u8; 32];
        post[0..4].copy_from_slice(&0x0003_0000u32.to_be_bytes());
        post[12..16].copy_from_slice(&u32::from(fixed).to_be_bytes());
        post
    }

    /// The fixture's outlines and their `cmap`: glyph 1 a triangle drawn by
    /// `A` and `E`, glyph 4 one drawn by `C` and `D`; glyph 2, the space's,
    /// and glyph 3, `B`'s, blank.
    fn outline_tables() -> Vec<([u8; 4], Vec<u8>)> {
        let mut triangle = words(&[1, 0, 0, 500, 700, 2]);
        triangle.extend(words(&[0]));
        triangle.extend([1, 1, 1]);
        for coordinate in [0i16, 500, -250, 0, 700, -700] {
            triangle.extend(coordinate.to_be_bytes());
        }
        triangle.push(0);
        let mut glyf = Vec::new();
        let mut loca = vec![0u16];
        for glyph in 0..5 {
            if glyph == 1 || glyph == 4 {
                glyf.extend(&triangle);
            }
            loca.push((glyf.len() / 2) as u16);
        }
        let mapped = [
            (' ', 2u32),
            ('A', 1),
            ('B', 3),
            ('C', 4),
            ('D', 4),
            ('E', 1),
        ];
        let mut cmap = words(&[0, 1, 3, 10, 0, 12]);
        let groups = mapped.len() as u32;
        cmap.extend(words(&[12, 0]));
        cmap.extend((16 + 12 * groups).to_be_bytes());
        cmap.extend(0u32.to_be_bytes());
        cmap.extend(groups.to_be_bytes());
        for (c, glyph) in mapped {
            cmap.extend(u32::from(c).to_be_bytes());
            cmap.extend(u32::from(c).to_be_bytes());
            cmap.extend(glyph.to_be_bytes());
        }
        let mut hhea = vec![0u8; 36];
        hhea[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
        hhea[34..36].copy_from_slice(&5u16.to_be_bytes());
        let mut maxp = 0x0000_5000u32.to_be_bytes().to_vec();
        maxp.extend(5u16.to_be_bytes());
        vec![
            (*b"cmap", cmap),
            (*b"glyf", glyf),
            (*b"hhea", hhea),
            (*b"hmtx", words(&[600, 0, 500, 0, 250, 0, 500, 0, 600, 0])),
            (*b"loca", words(&loca)),
            (*b"maxp", maxp),
        ]
    }

    /// The fixture face: a Semibold Italic of the typographic family
    /// `Fixture Text`, whose `name` ID 1 is the style-linked `Fixture Text
    /// Semibold`, weight 600, sans serif (class 8, subclass 5), its PANOSE
    /// proportional, italic by `OS/2` and upright by `head`.
    fn fixture_tables() -> Vec<([u8; 4], Vec<u8>)> {
        let mut tables = outline_tables();
        tables.extend([
            (
                *b"OS/2",
                os2(600, 0x0805, [2, 11, 6, 3, 5, 4, 5, 2, 3, 4], 0x0001),
            ),
            (*b"head", head(0)),
            (
                *b"name",
                names(&[
                    (1, "Fixture Text Semibold"),
                    (2, "Italic"),
                    (4, "Fixture Text Semibold Italic"),
                    (6, "FixtureText-SemiboldItalic"),
                    (16, "Fixture Text"),
                    (17, "Semibold Italic"),
                ]),
            ),
            (*b"post", post(false)),
        ]);
        tables
    }

    /// What the fixture face is described as, at member `index`.
    fn fixture_description(index: u32) -> FaceDescription {
        FaceDescription {
            index,
            family: Some("Fixture Text".to_string()),
            subfamily: Some("Semibold Italic".to_string()),
            full_name: Some("Fixture Text Semibold Italic".to_string()),
            postscript_name: Some("FixtureText-SemiboldItalic".to_string()),
            weight_class: Some(600),
            italic: Some(true),
            fixed_pitch: Some(false),
            panose: Some([2, 11, 6, 3, 5, 4, 5, 2, 3, 4]),
            family_class: Some(0x0805),
            code_page_ranges: Some([5, 6]),
            unicode_ranges: Some([1, 2, 3, 4]),
            drawn: vec![('A', 'A'), ('C', 'E')],
        }
    }

    /// `font` as a WOFF 1.0 container whose tables are stored as they are
    /// (WOFF 1.0 §5: a `compLength` equal to the `origLength`).
    fn woff(font: &[u8]) -> Vec<u8> {
        let face = tinker_pdf_font::Sfnt::parse(font).expect("the face parses");
        let tags = face.tags();
        let table_sum = |tag: &[u8; 4], data: &[u8]| -> u32 {
            let mut data = data.to_vec();
            if tag == b"head" {
                data[8..12].fill(0);
            }
            data.chunks(4).fold(0u32, |sum, word| {
                let mut padded = [0u8; 4];
                padded[..word.len()].copy_from_slice(word);
                sum.wrapping_add(u32::from_be_bytes(padded))
            })
        };
        let mut entries = Vec::new();
        let mut body = Vec::new();
        let data_at = 44 + 20 * tags.len();
        let mut total = 12 + 16 * tags.len();
        for tag in &tags {
            let data = face.table(u32::from_be_bytes(*tag)).expect("a table");
            entries.extend_from_slice(tag);
            entries.extend(((data_at + body.len()) as u32).to_be_bytes());
            entries.extend((data.len() as u32).to_be_bytes());
            entries.extend((data.len() as u32).to_be_bytes());
            entries.extend(table_sum(tag, data).to_be_bytes());
            body.extend_from_slice(data);
            while body.len() % 4 != 0 {
                body.push(0);
            }
            total += (data.len() + 3) & !3;
        }
        let mut out = b"wOFF".to_vec();
        out.extend_from_slice(&font[0..4]);
        out.extend(((data_at + body.len()) as u32).to_be_bytes());
        out.extend(words(&[tags.len() as u16, 0]));
        out.extend((total as u32).to_be_bytes());
        out.extend([0u8; 24]);
        out.extend(entries);
        out.extend(body);
        out
    }

    /// **FT-13.2.** A face is described from its own tables: the
    /// typographic family and subfamily, `name` IDs 16 and 17, preferred to
    /// IDs 1 and 2; the full and PostScript names; `OS/2`'s weight, PANOSE,
    /// family class and ranges; italic by `fsSelection`, where `OS/2` says,
    /// and by `macStyle` only where there is none; fixed pitch by `post` or a
    /// monospaced PANOSE; and the characters a glyph with an outline draws,
    /// not a blank glyph's. A WOFF container is described as the face inside
    /// it. A table cut short gives nothing for what it holds — not the next
    /// table's guess — a face with none of the tables describes nothing of
    /// them, and bytes that are no font, or a member whose directory does not
    /// read, are not described at all.
    #[test]
    fn a_face_is_described_from_its_own_tables() {
        let font = sfnt(0x0001_0000, &fixture_tables());
        let described = describe_faces(&font);
        assert_eq!(described, vec![fixture_description(0)]);
        let face = &described[0];
        for (c, drawn) in [
            ('A', true),
            ('B', false),
            (' ', false),
            ('D', true),
            ('F', false),
        ] {
            assert_eq!(face.draws(c), drawn, "{c:?}");
        }
        assert_eq!(describe_faces(&woff(&font)), vec![fixture_description(0)]);

        // Without `OS/2`, `macStyle` says italic; a monospaced PANOSE is
        // fixed pitch whatever `post` says; and without `post` or `OS/2`
        // nothing says whether the face is fixed.
        let without = |tags: &[&[u8; 4]], add: Vec<([u8; 4], Vec<u8>)>| {
            let mut tables: Vec<([u8; 4], Vec<u8>)> = fixture_tables()
                .into_iter()
                .filter(|(tag, _)| !tags.contains(&tag))
                .collect();
            tables.extend(add);
            describe_faces(&sfnt(0x0001_0000, &tables))
                .pop()
                .expect("described")
        };
        let mac = without(&[b"OS/2", b"head"], vec![(*b"head", head(0x0002))]);
        assert_eq!(mac.italic, Some(true));
        assert_eq!(
            (mac.weight_class, mac.panose, mac.family_class),
            (None, None, None)
        );
        assert_eq!((mac.unicode_ranges, mac.code_page_ranges), (None, None));
        assert_eq!(mac.fixed_pitch, Some(false), "post's");
        let mono = without(
            &[b"OS/2"],
            vec![(*b"OS/2", os2(400, 0, [2, 11, 6, 9, 5, 4, 5, 2, 3, 4], 0))],
        );
        assert_eq!(mono.fixed_pitch, Some(true));
        assert_eq!(mono.italic, Some(false));
        // `head` stays: `glyf` is read through it.
        let neither = without(&[b"OS/2", b"post", b"name"], Vec::new());
        assert_eq!(
            neither,
            FaceDescription {
                italic: Some(false),
                drawn: vec![('A', 'A'), ('C', 'E')],
                ..FaceDescription::default()
            }
        );

        // `OS/2` cut before `fsSelection` and the ranges, and `name` whose
        // strings run past it: nothing for what each held, and `macStyle`
        // not taken in `OS/2`'s place.
        let mut cut_os2 = os2(600, 0x0805, [2, 11, 6, 3, 5, 4, 5, 2, 3, 4], 0x0001);
        cut_os2.truncate(42);
        let mut cut_name = names(&[(1, "Fixture"), (16, "Fixture Text")]);
        cut_name.truncate(cut_name.len() - 4);
        let damaged = without(
            &[b"OS/2", b"head", b"name"],
            vec![
                (*b"OS/2", cut_os2),
                (*b"head", head(0x0002)),
                (*b"name", cut_name),
            ],
        );
        assert_eq!(damaged.italic, None);
        assert_eq!(
            (damaged.unicode_ranges, damaged.code_page_ranges),
            (None, None)
        );
        assert_eq!(damaged.panose, Some([2, 11, 6, 3, 5, 4, 5, 2, 3, 4]));
        assert_eq!(
            damaged.family,
            Some("Fixture".to_string()),
            "ID 16 cut short"
        );

        assert!(describe_faces(b"not a font at all").is_empty());
        assert!(describe_faces(b"wOFF and nothing after").is_empty());
    }

    /// A collection of `members`: the `ttcf` header, then each member, its
    /// table offsets moved by where it now stands.
    fn collection(members: &[Vec<u8>]) -> Vec<u8> {
        let header = 12 + 4 * members.len();
        let mut out = b"ttcf".to_vec();
        out.extend(0x0001_0000u32.to_be_bytes());
        out.extend((members.len() as u32).to_be_bytes());
        let mut at = header;
        let mut placed = Vec::new();
        for member in members {
            out.extend((at as u32).to_be_bytes());
            let mut moved = member.clone();
            let count = usize::from(u16::from_be_bytes([moved[4], moved[5]]));
            for record in 0..count {
                let field = 12 + 16 * record + 8;
                let offset = u32::from_be_bytes(moved[field..field + 4].try_into().expect("four"));
                moved[field..field + 4].copy_from_slice(&(offset + at as u32).to_be_bytes());
            }
            at += moved.len();
            placed.push(moved);
        }
        for member in placed {
            out.extend(member);
        }
        out
    }

    /// **FT-13.2.** A member of a collection written out is the face it was:
    /// a lone face, its `sfntVersion` the member's, every table the member's
    /// byte for byte but `head`'s `checkSumAdjustment`, read and described
    /// as the member is, and taken by a reader that takes a collection's
    /// first member. Each member of a two-member collection is described in
    /// header order, a member whose directory does not read is not, and a
    /// member past the file's is none.
    #[test]
    fn a_member_written_out_is_the_face_it_was() {
        let regular = {
            let mut tables = outline_tables();
            tables.extend([
                (
                    *b"OS/2",
                    os2(400, 0x0805, [2, 11, 5, 3, 5, 4, 5, 2, 3, 4], 0x0040),
                ),
                (*b"head", head(0)),
                (*b"name", names(&[(1, "Fixture Text"), (2, "Regular")])),
                (*b"post", post(false)),
            ]);
            sfnt(0x0001_0000, &tables)
        };
        let italic = sfnt(0x0001_0000, &fixture_tables());
        let both = collection(&[regular.clone(), italic.clone()]);
        let described = describe_faces(&both);
        assert_eq!(described.len(), 2);
        assert_eq!(described[1], fixture_description(1));
        assert_eq!(
            (
                described[0].index,
                described[0].family.as_deref(),
                described[0].subfamily.as_deref(),
                described[0].italic
            ),
            (0, Some("Fixture Text"), Some("Regular"), Some(false))
        );
        for (member, lone) in [(0u32, &regular), (1, &italic)] {
            let written = face_of_member(&both, member).expect("the member is written");
            let face = tinker_pdf_font::Sfnt::parse(&written).expect("a lone face");
            let original = tinker_pdf_font::Sfnt::parse(lone).expect("the member alone");
            assert_eq!(tinker_pdf_font::Sfnt::faces(&written), 1);
            assert_eq!(face.version(), original.version());
            assert_eq!(face.tags(), original.tags());
            for tag in original.tags() {
                let (got, want) = (
                    face.table(u32::from_be_bytes(tag)).expect("written"),
                    original
                        .table(u32::from_be_bytes(tag))
                        .expect("the member's"),
                );
                if &tag == b"head" {
                    assert_eq!((&got[..8], &got[12..]), (&want[..8], &want[12..]));
                } else {
                    assert_eq!(got, want, "member {member}");
                }
            }
            let mut alone = describe_faces(&written);
            assert_eq!(alone.len(), 1);
            alone[0].index = member;
            assert_eq!(alone[0], described[member as usize], "member {member}");
        }
        assert!(face_of_member(&both, 2).is_none());
        assert_eq!(
            face_of_member(&italic, 0).map(|bytes| describe_faces(&bytes)),
            Some(vec![fixture_description(0)])
        );
        assert!(face_of_member(&italic, 1).is_none());
        assert!(face_of_member(b"no font", 0).is_none());

        // A second member whose directory offset lands on nothing.
        let mut broken = both.clone();
        broken[16..20].copy_from_slice(&(both.len() as u32 + 64).to_be_bytes());
        let described = describe_faces(&broken);
        assert_eq!(described.len(), 1);
        assert_eq!(described[0].index, 0);
        assert!(face_of_member(&broken, 1).is_none());
    }
}
