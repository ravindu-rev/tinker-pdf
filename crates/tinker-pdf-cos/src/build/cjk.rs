//! A CJK font a document names and does not embed (9.7.5.2).
//!
//! Its codes are the text itself, in UTF-16: one of the CMaps a reader has
//! ready made maps each to a CID, a glyph's number in a character collection
//! the registry publishes, and the font's `/CIDSystemInfo` says which. The
//! reader draws the glyph from the font named or from another of the
//! collection. The document holds no outline, so it can say where text is and
//! not what it looks like: it states an advance for each CID it draws, the
//! collection's own where the collection gives one.
//!
//! What a code reads as is found through the collection too (9.10.2), and the
//! font says it itself, in `/ToUnicode`, only where it shows a character the
//! collection answers another for: a no-break space reads as the space whose
//! glyph it is, and a radical as the ideograph drawn the same.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use tinker_pdf_font::base14::Standard14;
use tinker_pdf_font::cmap::{collection_character, CMap, CodespaceRange};

use super::text::{unicode_sections, Code};
use super::{
    to_unicode_stream, Dict, DocumentBuilder, Figures, FontNumber, Glyph, Name, ObjRef, Object,
    PdfString, PlacedGlyph, StreamData, SERIF, SYMBOLIC,
};
use crate::font::CharacterCollection;

/// The registry every collection of 9.7.5.2 is Adobe's of.
const REGISTRY: &str = "Adobe";

/// How wide a collection's glyph is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Width {
    /// As wide as the font named draws it, which no document knows of a font
    /// it does not hold: the Latin letters set among ideographs.
    Proportional,
    /// So many thousandths of an em.
    Fixed(u16),
}

/// One of the character collections a predefined CMap of Unicode codes is
/// over (Tables 118 and 119).
#[derive(Debug)]
struct Collection {
    ordering: &'static str,
    /// The predefined CMap whose codes are UTF-16, for horizontal writing.
    cmap: &'static str,
    /// The CIDs whose glyphs are not an em wide, each stretch's first and last
    /// and how wide they are, as the collection's own specification lists
    /// them. Every other glyph is an em wide.
    narrow: &'static [(u16, u16, Width)],
}

const HALF: Width = Width::Fixed(500);

static COLLECTIONS: [Collection; 4] = [
    Collection {
        ordering: "GB1",
        cmap: "UniGB-UTF16-H",
        narrow: &[
            (1, 95, Width::Proportional),
            (814, 939, HALF),
            (7_712, 7_715, Width::Proportional),
            (7_716, 7_716, HALF),
            (22_353, 22_354, Width::Proportional),
            (22_355, 22_357, HALF),
        ],
    },
    Collection {
        ordering: "CNS1",
        cmap: "UniCNS-UTF16-H",
        narrow: &[
            (1, 98, Width::Proportional),
            (13_648, 13_742, HALF),
            (17_601, 17_601, Width::Proportional),
            (17_603, 17_603, HALF),
        ],
    },
    Collection {
        ordering: "Japan1",
        cmap: "UniJIS-UTF16-H",
        narrow: &[
            (1, 230, Width::Proportional),
            (231, 632, HALF),
            (8_718, 8_719, HALF),
            (9_354, 9_737, Width::Proportional),
            (9_738, 9_757, Width::Fixed(250)),
            (9_758, 9_778, Width::Fixed(333)),
            (12_063, 12_087, HALF),
            (15_449, 15_975, Width::Proportional),
            (20_317, 20_426, Width::Proportional),
        ],
    },
    Collection {
        ordering: "Korea1",
        cmap: "UniKS-UTF16-H",
        narrow: &[(1, 100, Width::Proportional), (8_094, 8_190, HALF)],
    },
];

/// A CJK font a document names and does not embed: its name, and the
/// registry, ordering and supplement of the character collection its glyphs
/// are numbered in (9.7.3).
///
/// [`DocumentBuilder::cjk_font`] registers it, and
/// [`DocumentBuilder::glyph_run`] draws in it, a [`Glyph::id`] there a CID of
/// the collection. The document is small whatever it says, and what it shows
/// depends on the fonts its reader has.
///
/// A line of Japanese in a font that the document names and leaves to its reader:
///
/// ```
/// # use tinker_pdf_cos::{font, pages, CosDocument};
/// use tinker_pdf_cos::{CharacterCollection, CjkFont, DocumentBuilder, Glyph, PlacedGlyph};
///
/// let japanese = CharacterCollection {
///     registry: "Adobe".to_string(),
///     ordering: "Japan1".to_string(),
///     supplement: Some(6),
/// };
/// let font = CjkFont::new("Ryumin-Light", &japanese)?.with_serifs();
/// assert_eq!((font.name(), font.collection()), ("Ryumin-Light", japanese));
///
/// let mut builder = DocumentBuilder::new();
/// let name = builder.cjk_font(&font).ok_or("no font may be named here")?;
/// let (mut line, mut x) = (Vec::new(), 0.0);
/// for text in ["港", "の", "規", "則"] {
///     let id = text.chars().next().and_then(|c| font.glyph(c)).ok_or("no such glyph")?;
///     line.push(PlacedGlyph { glyph: Glyph { id, text }, x, rise: 0.0 });
///     x += font.advance(id) / 1000.0 * 24.0;
/// }
/// assert_eq!(x, 96.0); // Four ems.
///
/// let mut content = Vec::new();
/// assert!(builder.glyph_run(&mut content, &name, 24.0, [1.0, 0.0, 0.0, 1.0, 20.0, 40.0], &line));
/// builder.add_page(200.0, 100.0, |page| page.raw(&content));
/// # let doc = CosDocument::open(builder.finish())?;
/// # let page = pages::at(&doc, 0).ok_or("no page")?;
/// # let resources = page.resources.as_deref().ok_or("no resources")?;
/// # let fonts = font::from_resources(&doc, resources);
/// # let read = fonts.get(&doc.intern(&name)).ok_or("no font")?;
/// # let read = read.decode(&[0x6e, 0x2f]);
/// # assert_eq!((read[0].text.as_str(), read[0].width), ("港", 1000.0));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone)]
pub struct CjkFont {
    name: String,
    collection: &'static Collection,
    supplement: u32,
    serifs: bool,
    /// The predefined CMap: a character's UTF-16 code to its CID.
    codes: Arc<CMap>,
    /// The CIDs of the supplement and of those before it.
    held: Arc<CMap>,
}

impl PartialEq for CjkFont {
    fn eq(&self, other: &CjkFont) -> bool {
        self.name == other.name
            && core::ptr::eq(self.collection, other.collection)
            && self.supplement == other.supplement
            && self.serifs == other.serifs
    }
}

impl Eq for CjkFont {}

impl core::fmt::Debug for CjkFont {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("CjkFont")
            .field("name", &self.name)
            .field("collection", &self.collection())
            .field("serifs", &self.serifs)
            .finish_non_exhaustive()
    }
}

/// Why no document can name a CJK font without embedding it.
///
/// What a document cannot leave to its reader, since none would know which font it is:
///
/// ```
/// use tinker_pdf_cos::{CharacterCollection, CjkFont, CjkFontError};
///
/// let mut of_the_house = CharacterCollection {
///     registry: "Acme".to_string(),
///     ordering: "Signs".to_string(),
///     supplement: Some(0),
/// };
/// let refused = CjkFont::new("AcmeSigns", &of_the_house);
/// assert_eq!(refused, Err(CjkFontError::Collection));
///
/// of_the_house = CharacterCollection {
///     registry: "Adobe".to_string(),
///     ordering: "GB1".to_string(),
///     supplement: None,
/// };
/// assert_eq!(CjkFont::new("STSong", &of_the_house), Err(CjkFontError::Supplement));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum CjkFontError {
    /// The font's name is empty.
    ///
    /// Remedy: give the font a name.
    Name,
    /// The registry and ordering are of no collection a predefined CMap of
    /// Unicode codes is over: Adobe's GB1, CNS1, Japan1 and Korea1 (9.7.5.2
    /// Table 118).
    ///
    /// Remedy: name one of the four collections: Adobe's GB1, CNS1, Japan1 or
    /// Korea1.
    Collection,
    /// No supplement is given, or one the collection does not have.
    ///
    /// Remedy: give a supplement that the collection has.
    Supplement,
    /// This build carries no CMap tables (the font crate's `cmap-predefined`
    /// feature is off), so it cannot tell which glyph a character has.
    ///
    /// Remedy: build the engine with the feature `cmap-predefined`, or embed
    /// the font.
    NoTables,
}

impl core::fmt::Display for CjkFontError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            CjkFontError::Name => "the font's name is empty",
            CjkFontError::Collection => {
                "no predefined CMap of Unicode codes is over the character collection"
            }
            CjkFontError::Supplement => "the character collection has no such supplement",
            CjkFontError::NoTables => "this build carries no predefined CMap's table",
        })
    }
}

impl std::error::Error for CjkFontError {}

impl CjkFont {
    /// The font `name`, whose glyphs are `collection`'s: one of the
    /// collections a predefined CMap of Unicode codes is over, at the
    /// supplement the font holds.
    ///
    /// # Errors
    ///
    /// [`CjkFontError`], for a name or a collection no reader could find the
    /// font by.
    pub fn new(name: &str, collection: &CharacterCollection) -> Result<CjkFont, CjkFontError> {
        if name.is_empty() {
            return Err(CjkFontError::Name);
        }
        let known = COLLECTIONS
            .iter()
            .find(|known| collection.registry == REGISTRY && known.ordering == collection.ordering)
            .ok_or(CjkFontError::Collection)?;
        let supplement = collection.supplement.ok_or(CjkFontError::Supplement)?;
        let codes = CMap::predefined(known.cmap.as_bytes()).ok_or(CjkFontError::NoTables)?;
        // The registry publishes the CIDs of each supplement as a CMap too.
        let held = format!("{REGISTRY}-{}-{supplement}", known.ordering);
        let held = CMap::predefined(held.as_bytes()).ok_or(CjkFontError::Supplement)?;
        if codes.is_approximate() || held.is_approximate() {
            return Err(CjkFontError::NoTables);
        }
        Ok(CjkFont {
            name: name.to_owned(),
            collection: known,
            supplement,
            serifs: false,
            codes: Arc::new(codes),
            held: Arc::new(held),
        })
    }

    /// The same font, its strokes ending in serifs — a Mincho, a Song, a Ming
    /// or a Batang — which its descriptor says for a reader choosing another
    /// in its place (Table 123), and its Latin letters spaced as a serif
    /// face's are.
    #[must_use]
    pub fn with_serifs(mut self) -> CjkFont {
        self.serifs = true;
        self
    }

    /// The font's name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The collection its glyphs are numbered in, at its supplement.
    #[must_use]
    pub fn collection(&self) -> CharacterCollection {
        CharacterCollection {
            registry: REGISTRY.to_owned(),
            ordering: self.collection.ordering.to_owned(),
            supplement: Some(self.supplement),
        }
    }

    /// The CID of the glyph that draws `c`: `None` where the CMap maps the
    /// character to none, or to one of a later supplement than the font's.
    #[must_use]
    pub fn glyph(&self, c: char) -> Option<u16> {
        // The CMaps give a control character the space.
        if c.is_control() {
            return None;
        }
        let cid = self.codes.cid(utf16_code(c))?;
        u16::try_from(cid)
            .ok()
            .filter(|cid| *cid != 0 && self.has(*cid))
    }

    /// Whether the font has a CID, by its supplement.
    fn has(&self, cid: u16) -> bool {
        self.held.cid(u32::from(cid)).is_some()
    }

    /// How far a glyph moves the pen, in thousandths of an em, which is what
    /// the document states for it.
    ///
    /// An em, or the part of one the collection draws the glyph in. A glyph
    /// it leaves to the font, as it does the Latin letters, is as wide as the
    /// standard sans-serif face draws its character, or the standard serif one
    /// under [`CjkFont::with_serifs`], and as a digit where those metrics have
    /// no such character.
    #[must_use]
    pub fn advance(&self, glyph: u16) -> f64 {
        let narrow = self
            .collection
            .narrow
            .iter()
            .find(|(first, last, _)| (*first..=*last).contains(&glyph));
        let thousandths = match narrow {
            None => 1000,
            Some((_, _, Width::Fixed(thousandths))) => *thousandths,
            Some((_, _, Width::Proportional)) => {
                let face = if self.serifs {
                    Standard14::TimesRoman
                } else {
                    Standard14::Helvetica
                };
                self.reads(glyph)
                    .and_then(|c| face.advance_of(c))
                    .map_or(face.advance('0').0, |(advance, _)| advance)
            }
        };
        f64::from(thousandths)
    }

    /// The character a reader finds for a CID through the collection (9.10.2).
    fn reads(&self, cid: u16) -> Option<char> {
        collection_character(REGISTRY, self.collection.ordering, false, u32::from(cid))?.characters
            [0]
    }

    /// The character whose code draws `glyph`: the one it is drawn for, where
    /// that is one character and the font draws it by the glyph — or has no
    /// glyph for it and the glyph is `.notdef` — and otherwise the one the
    /// collection gives the CID.
    fn character(&self, glyph: &Glyph<'_>) -> Option<char> {
        let mut characters = glyph.text.chars();
        let alone = characters.next().filter(|_| characters.next().is_none());
        if let Some(c) = alone.filter(|c| self.glyph(*c).unwrap_or(0) == glyph.id) {
            return Some(c);
        }
        collection_character(
            REGISTRY,
            self.collection.ordering,
            false,
            u32::from(glyph.id),
        )?
        .characters
        .into_iter()
        .flatten()
        .find(|c| self.glyph(*c) == Some(glyph.id))
    }

    /// What `glyph` reads as, where the font has a code for it: the character
    /// its code is.
    pub(super) fn text_of(&self, glyph: &Glyph<'_>) -> Option<String> {
        self.character(glyph).map(String::from)
    }

    /// `glyph`'s code and how far it moves the pen, where it has one.
    pub(super) fn shown(&self, glyph: &Glyph<'_>) -> Option<(Code, f64)> {
        let c = self.character(glyph)?;
        Some((Code::utf16(c), self.stated_advance(self.cid(c))))
    }

    /// The CID the CMap gives `c`'s code, whether or not the font has it.
    fn cid(&self, c: char) -> u16 {
        self.codes
            .cid(utf16_code(c))
            .and_then(|cid| u16::try_from(cid).ok())
            .unwrap_or(0)
    }

    /// The advance the document states for a CID its codes give: one the font
    /// does not have takes `/DW`, an em.
    fn stated_advance(&self, cid: u16) -> f64 {
        if cid != 0 && self.has(cid) {
            self.advance(cid)
        } else {
            1000.0
        }
    }
}

/// A character's UTF-16 as one number, the high surrogate of a pair first,
/// which is how the CMaps of Unicode codes read it.
fn utf16_code(c: char) -> u32 {
    let mut units = [0u16; 2];
    c.encode_utf16(&mut units)
        .iter()
        .fold(0, |code, unit| code << 16 | u32::from(*unit))
}

/// A CJK font registered, held until `finish`.
pub(super) struct RegisteredCjk {
    font: CjkFont,
    resource: Vec<u8>,
    font_ref: ObjRef,
    /// The characters drawn, in the order of their codes' bytes: a character
    /// of one unit as the unit, one of two as the pair.
    drawn: BTreeMap<u32, char>,
}

impl RegisteredCjk {
    /// Whether `font` is this one.
    pub(super) fn is(&self, font: FontNumber) -> bool {
        self.font_ref.num == font
    }
}

impl DocumentBuilder {
    /// The composite font `font` names, registered the first time it is asked
    /// for, and its resource name: unembedded, under the predefined CMap of
    /// UTF-16 codes over its collection (9.7.5.2), its `/W` the advances of
    /// the glyphs the document draws in it ([`CjkFont::advance`]).
    ///
    /// [`DocumentBuilder::glyph_run`] draws in it, each [`Glyph::id`] a CID
    /// ([`CjkFont::glyph`]) and each [`Glyph::text`] the character it is drawn
    /// for: the code shown is the character's, so a glyph reads as what it
    /// was drawn for. The name is this builder's own choice, as
    /// [`DocumentBuilder::text_font`]'s is.
    ///
    /// `None`, registering nothing, under an [`super::ArchivalProfile`]: ISO
    /// 19005 has every font embedded. [`DocumentBuilder::refusals`] says so.
    ///
    /// One font however often it is asked for, and none in a document for an archive:
    ///
    /// ```
    /// # use tinker_pdf_cos::{
    /// #     ArchivalLevel, ArchivalPart, ArchivalProfile, CharacterCollection, CjkFont,
    /// #     DeviceSpace, DocumentBuilder,
    /// # };
    /// # let chinese = CharacterCollection {
    /// #     registry: "Adobe".to_string(),
    /// #     ordering: "GB1".to_string(),
    /// #     supplement: Some(5),
    /// # };
    /// # let profile = ArchivalProfile {
    /// #     part: ArchivalPart::Two,
    /// #     level: Some(ArchivalLevel::B),
    /// #     destination_profile: b"an ICC profile".to_vec(),
    /// #     destination_space: DeviceSpace::Rgb,
    /// #     output_condition: "sRGB".to_string(),
    /// #     language: None,
    /// # };
    /// let song = CjkFont::new("STSong-Light", &chinese)?.with_serifs();
    /// let mut builder = DocumentBuilder::new();
    /// let name = builder.cjk_font(&song).ok_or("no font may be named here")?;
    /// assert_eq!(builder.cjk_font(&song), Some(name));
    ///
    /// let mut archive = DocumentBuilder::archival(profile);
    /// assert_eq!(archive.cjk_font(&song), None);
    /// assert_eq!(archive.refusals().len(), 1);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn cjk_font(&mut self, font: &CjkFont) -> Option<Vec<u8>> {
        let held = self.cjk_fonts.iter().position(|held| held.font == *font);
        if let Some(at) = held {
            let held = self.cjk_fonts.get(at)?;
            let resource = held.resource.clone();
            let resource = self.name_of_font(&resource, held.font_ref, None);
            self.cjk_fonts.get_mut(at)?.resource.clone_from(&resource);
            return Some(resource);
        }
        let resource = self.text_font_name();
        if self.refuses_unembedded_font(&resource) {
            return None;
        }
        let font_ref = self.held_cjk(font, &resource);
        self.name_font(&resource, font_ref, None);
        Some(resource)
    }

    /// The one font of the document that `font` is, registered now where none
    /// is yet: `resource` is then the name it is found under again.
    pub(super) fn held_cjk(&mut self, font: &CjkFont, resource: &[u8]) -> ObjRef {
        if let Some(held) = self.cjk_fonts.iter().find(|held| held.font == *font) {
            return held.font_ref;
        }
        let font_ref = self.allocate();
        self.cjk_fonts.push(RegisteredCjk {
            font: font.clone(),
            resource: resource.to_vec(),
            font_ref,
            drawn: BTreeMap::new(),
        });
        font_ref
    }

    /// Where the CJK font `resource` stands for is held.
    fn cjk_at(&self, resource: &[u8]) -> Option<usize> {
        if self.cjk_fonts.is_empty() {
            return None;
        }
        let font = self.resources.font(resource)?;
        self.cjk_fonts.iter().position(|held| held.is(font))
    }

    /// The CJK font `resource` stands for.
    pub(super) fn cjk(&self, resource: &[u8]) -> Option<&CjkFont> {
        let held = self.cjk_fonts.get(self.cjk_at(resource)?)?;
        Some(&held.font)
    }

    /// Records what a run in `resource` draws, where that is a CJK font.
    pub(super) fn record_cjk(&mut self, resource: &[u8], glyphs: &[PlacedGlyph<'_>]) {
        let at = self.cjk_at(resource);
        let Some(held) = at.and_then(|at| self.cjk_fonts.get_mut(at)) else {
            return;
        };
        for placed in glyphs {
            if let Some(c) = held.font.character(&placed.glyph) {
                held.drawn.insert(utf16_code(c), c);
            }
        }
    }

    /// Records what operators a caller wrote itself show in the CJK fonts:
    /// each font's characters, and those shown in whatever font the content is
    /// drawn in, which may be any of these.
    pub(super) fn join_shown_cjk(
        &mut self,
        shown: &BTreeMap<FontNumber, BTreeSet<u32>>,
        inherited: &BTreeSet<u32>,
    ) {
        for held in &mut self.cjk_fonts {
            let own = shown.get(&held.font_ref.num).into_iter().flatten();
            let characters = own.chain(inherited).copied().filter_map(char::from_u32);
            held.drawn.extend(characters.map(|c| (utf16_code(c), c)));
        }
    }

    /// Writes every CJK font the document names (9.7.6, 9.7.4, 9.8).
    pub(super) fn write_cjk_fonts(&mut self) {
        for held in std::mem::take(&mut self.cjk_fonts) {
            self.flush();
            self.write_cjk_font(&held);
        }
    }

    fn write_cjk_font(&mut self, held: &RegisteredCjk) {
        let font = &held.font;
        let name =
            |builder: &DocumentBuilder, bytes: &[u8]| Object::Name(builder.names.intern(bytes));

        // The em box an ideograph is drawn in: 9.7.4.3 puts its top 880
        // thousandths above the baseline.
        let flags = if font.serifs {
            SYMBOLIC | SERIF
        } else {
            SYMBOLIC
        };
        let descriptor = self.font_descriptor(
            font.name.as_bytes(),
            &Figures {
                flags,
                bbox: [0, -120, 1000, 880],
                italic_angle: Object::Int(0),
                ascent: 880,
                descent: -120,
                cap_height: 720,
                stem_v: 0,
            },
            None,
        );
        let descriptor_ref = self.allocate();
        self.objects
            .insert(descriptor_ref.num, Object::Dict(descriptor));

        let mut system = Dict::new();
        for (key, value) in [
            (&b"Registry"[..], REGISTRY),
            (b"Ordering", font.collection.ordering),
        ] {
            system.insert(
                self.names.intern(key),
                Object::String(PdfString::literal(value.as_bytes().to_vec())),
            );
        }
        system.insert(
            self.names.intern(b"Supplement"),
            Object::Int(i64::from(font.supplement)),
        );

        let mut descendant = Dict::new();
        descendant.insert(Name::TYPE, name(self, b"Font"));
        descendant.insert(self.names.intern(b"Subtype"), name(self, b"CIDFontType0"));
        descendant.insert(
            self.names.intern(b"BaseFont"),
            name(self, font.name.as_bytes()),
        );
        descendant.insert(self.names.intern(b"CIDSystemInfo"), Object::Dict(system));
        descendant.insert(
            self.names.intern(b"FontDescriptor"),
            Object::Ref(descriptor_ref),
        );
        descendant.insert(self.names.intern(b"DW"), Object::Int(1000));
        let mut cids: Vec<u16> = held.drawn.values().map(|c| font.cid(*c)).collect();
        crate::sort::ascending(&mut cids);
        cids.dedup();
        let mut widths: Vec<(u16, Vec<Object>)> = Vec::new();
        for cid in cids {
            let advance = font.stated_advance(cid);
            if advance == 1000.0 {
                continue;
            }
            let width = Object::Int(advance as i64);
            match widths.last_mut() {
                Some((first, run)) if usize::from(*first) + run.len() == usize::from(cid) => {
                    run.push(width);
                }
                _ => widths.push((cid, vec![width])),
            }
        }
        if !widths.is_empty() {
            descendant.insert(
                self.names.intern(b"W"),
                Object::Array(
                    widths
                        .into_iter()
                        .flat_map(|(first, run)| {
                            [Object::Int(i64::from(first)), Object::Array(run)]
                        })
                        .collect(),
                ),
            );
        }
        let descendant_ref = self.allocate();
        self.objects
            .insert(descendant_ref.num, Object::Dict(descendant));

        let mut dict = Dict::new();
        dict.insert(Name::TYPE, name(self, b"Font"));
        dict.insert(self.names.intern(b"Subtype"), name(self, b"Type0"));
        // Table 121: a Type 0 CIDFont's name, a hyphen and the CMap's.
        let base_font = format!("{}-{}", font.name, font.collection.cmap);
        dict.insert(
            self.names.intern(b"BaseFont"),
            name(self, base_font.as_bytes()),
        );
        dict.insert(
            self.names.intern(b"Encoding"),
            name(self, font.collection.cmap.as_bytes()),
        );
        dict.insert(
            self.names.intern(b"DescendantFonts"),
            Object::Array(vec![Object::Ref(descendant_ref)]),
        );
        // Every code, since a font with a `/ToUnicode` is read by it alone.
        if held
            .drawn
            .values()
            .any(|c| font.reads(font.cid(*c)) != Some(*c))
        {
            let texts: Vec<(Code, String)> = held
                .drawn
                .values()
                .map(|c| (Code::utf16(*c), String::from(*c)))
                .collect();
            let sections =
                unicode_sections(texts.iter().map(|(code, text)| (*code, text.as_str())));
            let reference = self.allocate();
            self.objects.insert_stream(
                reference.num,
                StreamData {
                    dict: Dict::new(),
                    data: to_unicode_stream(&UTF16_CODES, &sections),
                },
            );
            dict.insert(self.names.intern(b"ToUnicode"), Object::Ref(reference));
        }
        self.objects.insert(held.font_ref.num, Object::Dict(dict));
    }
}

/// The codespace ranges of UTF-16: a unit that is no surrogate, and a pair.
const UTF16_CODES: [CodespaceRange; 3] = [
    CodespaceRange {
        bytes: 2,
        low: 0,
        high: 0xD7FF,
    },
    CodespaceRange {
        bytes: 4,
        low: 0xD800_DC00,
        high: 0xDBFF_DFFF,
    },
    CodespaceRange {
        bytes: 2,
        low: 0xE000,
        high: 0xFFFF,
    },
];

#[cfg(all(test, feature = "cmap-predefined"))]
mod tests {
    use super::*;
    use crate::{CosDocument, FontKind};

    fn collection(ordering: &str, supplement: u32) -> CharacterCollection {
        CharacterCollection {
            registry: REGISTRY.to_owned(),
            ordering: ordering.to_owned(),
            supplement: Some(supplement),
        }
    }

    fn font(ordering: &str, supplement: u32) -> CjkFont {
        CjkFont::new("Fixture", &collection(ordering, supplement)).expect("a collection")
    }

    /// The collections and their supplements are the registry's: each has a
    /// CMap of Unicode codes, and the supplements up to its last.
    #[test]
    fn a_font_is_named_by_a_collection_the_registry_publishes() {
        for (ordering, last) in [("GB1", 6), ("CNS1", 7), ("Japan1", 7), ("Korea1", 2)] {
            for supplement in 0..=last {
                let named = font(ordering, supplement);
                assert_eq!(named.collection(), collection(ordering, supplement));
                assert!(named.glyph('\u{4E00}').is_some(), "{ordering}-{supplement}");
            }
            assert_eq!(
                CjkFont::new("Fixture", &collection(ordering, last + 1)).err(),
                Some(CjkFontError::Supplement),
                "{ordering}"
            );
        }
        // KR has CMaps of Unicode codes, and none a reader is told to have.
        for ordering in ["KR", "Identity", "japan1", ""] {
            assert_eq!(
                CjkFont::new("Fixture", &collection(ordering, 0)).err(),
                Some(CjkFontError::Collection),
                "{ordering:?}"
            );
        }
        let other = CharacterCollection {
            registry: "Other".to_owned(),
            ..collection("Japan1", 2)
        };
        assert_eq!(
            CjkFont::new("Fixture", &other).err(),
            Some(CjkFontError::Collection)
        );
        let unstated = CharacterCollection {
            supplement: None,
            ..collection("Japan1", 2)
        };
        assert_eq!(
            CjkFont::new("Fixture", &unstated).err(),
            Some(CjkFontError::Supplement)
        );
        assert_eq!(
            CjkFont::new("", &collection("Japan1", 2)).err(),
            Some(CjkFontError::Name)
        );
    }

    /// A font has the glyphs of its supplement and of those before it: the
    /// euro sign came to Japan1 with its fourth, and an ideograph past
    /// U+FFFF is a character like any other.
    #[test]
    fn a_font_has_the_glyphs_of_its_supplement() {
        assert_eq!(font("Japan1", 3).glyph('\u{20AC}'), None);
        assert_eq!(font("Japan1", 4).glyph('\u{20AC}'), Some(9_354));
        assert_eq!(font("Japan1", 3).glyph('\u{20B9F}'), None);
        assert_eq!(font("Japan1", 4).glyph('\u{20B9F}'), Some(13_803));
        // A control character has no glyph, though the CMaps give it one.
        assert_eq!(font("Japan1", 4).glyph('\u{1}'), None);
        assert!(font("Japan1", 4).glyph('\u{E9}').is_some());
        assert_eq!(font("GB1", 4).glyph('\u{E3}'), None);
    }

    /// An ideograph, the space of one, and a full-width letter are an em
    /// wide, a half-width letter half of one, and a Latin letter as wide as
    /// the standard face draws it. The registry's own CMaps of half-width
    /// Latin letters land in the half-width stretches.
    #[test]
    fn a_glyph_is_as_wide_as_its_collection_draws_it() {
        for (ordering, supplement, half) in [
            ("GB1", 4, "GB-EUC-H"),
            ("CNS1", 3, "ETen-B5-H"),
            ("Japan1", 4, "H"),
            ("Korea1", 1, "KSC-EUC-H"),
        ] {
            let named = font(ordering, supplement);
            let advance = |font: &CjkFont, c: char| {
                font.advance(font.glyph(c).unwrap_or_else(|| panic!("{ordering}: {c:?}")))
            };
            for wide in ['\u{3000}', '\u{4E00}', '\u{FF21}', '\u{3002}'] {
                assert_eq!(advance(&named, wide), 1000.0, "{ordering}: {wide:?}");
            }
            assert_eq!(advance(&named, 'A'), 667.0, "{ordering}");
            assert_eq!(advance(&named, 'i'), 222.0, "{ordering}");
            assert_eq!(advance(&named, ' '), 278.0, "{ordering}");
            let serif = named.clone().with_serifs();
            assert_eq!(advance(&serif, 'A'), 722.0, "{ordering}");
            let half = CMap::predefined(half.as_bytes()).expect("a CMap");
            for code in 0x21..0x7F {
                let Some(cid) = half.cid(code).and_then(|cid| u16::try_from(cid).ok()) else {
                    // JIS's `H` has no one-byte codes.
                    assert_eq!(ordering, "Japan1");
                    continue;
                };
                assert_eq!(named.advance(cid), 500.0, "{ordering}: code {code:#x}");
            }
        }
        let japanese = font("Japan1", 4);
        for katakana in '\u{FF61}'..='\u{FF9F}' {
            let glyph = japanese.glyph(katakana).expect("a glyph");
            assert_eq!(japanese.advance(glyph), 500.0, "{katakana:?}");
        }
    }

    const AT: [f64; 6] = [1.0, 0.0, 0.0, 1.0, 10.0, 20.0];

    /// A document of one page that sets `text` in `font`, a character a
    /// glyph, and the operators that do.
    fn drawn(font: &CjkFont, text: &str) -> (CosDocument, Vec<u8>) {
        let mut builder = DocumentBuilder::new();
        let mut page = builder.begin_page(400.0, 60.0);
        let name = builder.cjk_font(font).expect("registered");
        assert_eq!(name, b"Text.0");
        assert_eq!(builder.cjk_font(font), Some(name.clone()), "found again");
        let characters: Vec<String> = text.chars().map(String::from).collect();
        let mut x = 0.0;
        let glyphs: Vec<PlacedGlyph<'_>> = characters
            .iter()
            .map(|text| {
                let id = text.chars().next().and_then(|c| font.glyph(c)).unwrap_or(0);
                let placed = PlacedGlyph {
                    glyph: Glyph { id, text },
                    x,
                    rise: 0.0,
                };
                x += font.advance(id) / 1000.0 * 10.0;
                placed
            })
            .collect();
        let mut run = Vec::new();
        assert!(builder.glyph_run(&mut run, &name, 10.0, AT, &glyphs));
        assert!(builder.draw_on(&mut page, &run));
        builder.push_page(page);
        let doc = crate::written_support::authored("a named font", builder.finish());
        (doc, run)
    }

    fn read(doc: &CosDocument) -> (Dict, crate::font::Font) {
        let pages = crate::pages::collect(doc);
        let resources = pages[0].resources.as_ref().expect("resources");
        let fonts = doc.resolve_key(resources, doc.intern(b"Font"));
        let dict = doc
            .resolve_key(fonts.as_dict().expect("fonts"), doc.intern(b"Text.0"))
            .as_dict()
            .cloned()
            .expect("the font");
        let font = crate::font::read(doc, &dict);
        (dict, font)
    }

    /// **The document says which CMap and which collection, and no more**:
    /// UTF-16 codes, no program, no `/ToUnicode`, the widths that are not an
    /// em, and an ideograph past U+FFFF as its surrogate pair.
    #[test]
    fn a_named_font_is_a_cmap_and_a_collection() {
        let (doc, run) = drawn(&font("Japan1", 4).with_serifs(), "\u{4EBA}A\u{20B9F}");
        let run = String::from_utf8_lossy(&run).into_owned();
        assert!(run.contains("Tj"), "one string: {run}");
        let (dict, font) = read(&doc);
        let name = |of: &Dict, key: &[u8]| {
            let value = doc.resolve_key(of, doc.intern(key));
            let name = value.as_name().and_then(|name| doc.name_bytes(name));
            String::from_utf8_lossy(name.as_deref().unwrap_or(b"none")).into_owned()
        };
        assert_eq!(name(&dict, b"BaseFont"), "Fixture-UniJIS-UTF16-H");
        assert_eq!(name(&dict, b"Encoding"), "UniJIS-UTF16-H");
        assert!(doc.resolve_key(&dict, doc.intern(b"ToUnicode")).is_null());
        assert_eq!(font.kind(), FontKind::Type0);
        assert_eq!(font.character_collection(), Some(&collection("Japan1", 4)));
        let descendants = doc.resolve_key(&dict, doc.intern(b"DescendantFonts"));
        let descendant = doc.resolve(&descendants.as_array().expect("one")[0]);
        let descendant = descendant.as_dict().expect("a dictionary");
        assert_eq!(name(descendant, b"BaseFont"), "Fixture");
        assert_eq!(name(descendant, b"Subtype"), "CIDFontType0");
        let widths = doc.resolve_key(descendant, doc.intern(b"W"));
        let [first, advances] = widths.as_array().expect("widths") else {
            panic!("one run of widths: {widths:?}");
        };
        assert_eq!(first.as_int(), Some(34), "the A alone");
        assert_eq!(advances.as_array().map(<[Object]>::len), Some(1));
        let descriptor = doc.resolve_key(descendant, doc.intern(b"FontDescriptor"));
        let descriptor = descriptor.as_dict().expect("a descriptor");
        let flags = doc.resolve_key(descriptor, doc.intern(b"Flags")).as_int();
        assert_eq!(flags, Some(SYMBOLIC | SERIF));
        for key in [&b"FontFile"[..], b"FontFile2", b"FontFile3"] {
            assert!(doc.resolve_key(descriptor, doc.intern(key)).is_null());
        }
        // A reader finds each code's character through the collection.
        let codes = [0x4E, 0xBA, 0x00, 0x41, 0xD8, 0x42, 0xDF, 0x9F];
        let read: Vec<(String, f64)> = font
            .decode(&codes)
            .into_iter()
            .map(|code| (code.text, code.width))
            .collect();
        assert_eq!(
            read,
            [
                ("\u{4EBA}".to_owned(), 1000.0),
                ("A".to_owned(), 722.0),
                ("\u{20B9F}".to_owned(), 1000.0),
            ]
        );
    }

    /// **What a caller's own operators show in it is drawn in it like any
    /// text**: the same document as a run's, whichever way the operators
    /// reach a page, on it, or in a form that names the font or is drawn in
    /// it.
    #[test]
    fn a_callers_own_operators_state_what_they_show() {
        // A character each way of being said: an advance that is no em, a
        // surrogate pair, and one its collection reads otherwise.
        let text = "\u{4EBA}A\u{20B9F}i\u{A0}";
        let named = font("Japan1", 4);
        let said = |doc: &CosDocument| {
            let (dict, font) = read(doc);
            let descendants = doc.resolve_key(&dict, doc.intern(b"DescendantFonts"));
            let descendant = doc.resolve(&descendants.as_array().expect("one")[0]);
            let descendant = descendant.as_dict().expect("a dictionary");
            let widths = doc.resolve_key(descendant, doc.intern(b"W"));
            let codes: Vec<u8> = text.encode_utf16().flat_map(u16::to_be_bytes).collect();
            let read = font.decode(&codes).into_iter();
            let read: Vec<(String, f64)> = read.map(|code| (code.text, code.width)).collect();
            (format!("{:?}", (*widths).clone()), read)
        };
        let (run, _) = drawn(&named, text);
        let as_run = said(&run);
        assert_eq!(as_run.1.len(), 5, "{as_run:?}");

        let codes: String = text
            .encode_utf16()
            .map(|unit| format!("{unit:04X}"))
            .collect();
        let in_font = format!("BT /Text.0 10 Tf <{codes}> Tj ET");
        let in_any = format!("BT <{codes}> Tj ET");
        type Draw<'a> = &'a dyn Fn(&mut DocumentBuilder) -> Vec<u8>;
        let form = |builder: &mut DocumentBuilder, content: &str| {
            assert!(builder.add_form(
                b"Fm",
                &crate::build::FormXObject {
                    bbox: [0.0, 0.0, 400.0, 60.0],
                    matrix: None,
                    group: None,
                    content: content.as_bytes(),
                },
            ));
        };
        let ways: [(&str, Draw<'_>); 3] = [
            ("on the page", &|_| in_font.clone().into_bytes()),
            ("in a form that names the font", &|builder| {
                form(builder, &in_font);
                b"/Fm Do".to_vec()
            }),
            ("in a form drawn in it", &|builder| {
                form(builder, &in_any);
                b"BT /Text.0 10 Tf ET /Fm Do".to_vec()
            }),
        ];
        for (way, draw) in ways {
            let mut builder = DocumentBuilder::new();
            assert_eq!(builder.cjk_font(&named).as_deref(), Some(&b"Text.0"[..]));
            let operators = draw(&mut builder);
            builder.add_page(400.0, 60.0, |page| page.raw(&operators));
            let doc = crate::written_support::authored("its own operators", builder.finish());
            assert_eq!(said(&doc), as_run, "{way}");
        }
    }

    /// **A character the collection answers another for is stated**: a
    /// no-break space, a radical drawn as its ideograph, and a character the
    /// font has no glyph for at all, each its own code; and then every code
    /// is, in ranges where they run on.
    #[test]
    fn a_character_its_collection_reads_otherwise_is_stated() {
        for text in ["\u{A0}", "\u{2F00}", "\u{20BD}", "\u{1}"] {
            let text = format!("\u{4E00}\u{4E01}{text}\u{20B9F}");
            let (doc, _) = drawn(&font("Japan1", 4), &text);
            let (dict, font) = read(&doc);
            assert!(!doc.resolve_key(&dict, doc.intern(b"ToUnicode")).is_null());
            let codes: Vec<u8> = text.encode_utf16().flat_map(u16::to_be_bytes).collect();
            let read: String = font.decode(&codes).into_iter().map(|c| c.text).collect();
            assert_eq!(read, text);
        }
    }

    /// A glyph is shown by the character it is drawn for where the font draws
    /// that by it, and otherwise by the one the collection gives the CID; and
    /// a CID nothing reaches has no code.
    #[test]
    fn a_glyph_is_shown_by_a_character_that_draws_it() {
        let named = font("Japan1", 4);
        let one = named.glyph('\u{4E00}').expect("a glyph");
        let text_of = |id: u16, text: &str| named.text_of(&Glyph { id, text });
        assert_eq!(text_of(one, "\u{4E00}").as_deref(), Some("\u{4E00}"));
        assert_eq!(text_of(one, "\u{2F00}").as_deref(), Some("\u{2F00}"));
        // Drawn for nothing, for another character, and for two.
        for text in ["", "A", "\u{4E00}\u{FE00}"] {
            assert_eq!(text_of(one, text).as_deref(), Some("\u{4E00}"), "{text:?}");
        }
        assert_eq!(text_of(0, "\u{20BD}").as_deref(), Some("\u{20BD}"));
        assert_eq!(text_of(0, ""), None, "a missing glyph for no character");
        assert_eq!(text_of(u16::MAX, "A"), None, "no such CID");
    }

    /// An archival document embeds every font, so it names none.
    #[test]
    fn an_archival_document_names_no_font() {
        let mut builder = DocumentBuilder::archival(crate::build::ArchivalProfile {
            part: crate::build::ArchivalPart::Two,
            level: Some(crate::build::ArchivalLevel::B),
            destination_profile: vec![0; 128],
            destination_space: crate::build::DeviceSpace::Rgb,
            output_condition: "Custom".to_owned(),
            language: None,
        });
        assert_eq!(builder.cjk_font(&font("Japan1", 4)), None);
        assert!(matches!(
            builder.refusals(),
            [crate::build::ArchivalRefusal::UnembeddedFont { .. }]
        ));
    }
}
