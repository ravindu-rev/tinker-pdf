//! Reading font dictionaries (9.5–9.8).
//!
//! This is the join between a PDF font dictionary and the leaf font crate: it
//! decides, for every byte a content stream shows, which code it is, which
//! CID and glyph that code selects, how wide it is, and what character it
//! means. Nothing here parses a font program — that is `tinker-pdf-font`'s
//! job, and it never sees a COS type.
//!
//! `/CIDToGIDMap` is read here rather than in the leaf crate for the same
//! reason (ruling 8): it is an entry in a PDF font dictionary, so a font
//! parser that knew about it would have learned PDF vocabulary. The leaf
//! crate is handed a glyph index and asked for an outline, which is a
//! question about a font program and nothing else.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, OnceLock};

use tinker_pdf_font::cmap::{collection_character, CMap, CodespaceRange};
use tinker_pdf_font::{
    base_char, base_glyph_name, glyph_name_reading, glyph_name_text, mac_os_roman_char,
    BaseEncoding, BuiltInEncoding, Standard14,
};

use crate::doc::CosDocument;
use crate::limits;
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};
use crate::resolve::{behind, Resolve};
use crate::warn::{WarningKind, WarningSink};

/// Which of 9.6/9.7's font families a dictionary belongs to.
///
/// Whether a code of a font's strings is a byte, which it is in all but a composite one:
///
/// ```
/// # use tinker_pdf_cos::{CosDocument, Dict, DocumentBuilder, Name, Object};
/// use tinker_pdf_cos::{font, FontKind};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let doc = CosDocument::open(builder.finish())?;
/// # let of_kind =
/// #     |kind: &[u8]| Dict::from_entries([(Name::SUBTYPE, Object::Name(doc.intern(kind)))]);
/// let is_by_bytes = |font: &Dict| match font::read(&doc, font).kind() {
///     FontKind::Type1 | FontKind::TrueType | FontKind::Type3 => true,
///     FontKind::Type0 => false,
/// };
/// assert!(is_by_bytes(&of_kind(b"TrueType")) && !is_by_bytes(&of_kind(b"Type0")));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FontKind {
    /// Type 1, including the standard 14 (9.6.2).
    Type1,
    /// TrueType (9.6.3).
    TrueType,
    /// Type 3, whose glyphs are content streams (9.6.5).
    Type3,
    /// Type 0, composite, with a descendant CIDFont (9.7).
    Type0,
}

/// Which `/FontFile*` key of a font descriptor carried an embedded program
/// (9.9, Table 126).
///
/// The key and not the program's shape, because the two are separate claims: a
/// `/FontFile3` says "there is a program here and its own `/Subtype` says what
/// it is", and reading its bytes is what settles which. A caller that wants an
/// sfnt asks the leaf crate to parse one and finds out.
///
/// What a font's program is saved as, where a document has it:
///
/// ```
/// # use tinker_pdf_cos::{pages, CosDocument, DocumentBuilder};
/// use tinker_pdf_cos::{font, ProgramKey};
///
/// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
/// # let program = std::fs::read(path)?;
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_embedded_font(b"F", b"TwoColours", &program);
/// # builder.add_page(200.0, 100.0, |page| page.text(b"F", 12.0, 20.0, 40.0, "A"));
/// # let doc = CosDocument::open(builder.finish())?;
/// # let page = pages::at(&doc, 0).ok_or("no page")?;
/// # let resources = page.resources.as_deref().ok_or("no resources")?;
/// # let fonts = font::from_resources(&doc, resources);
/// # let font = fonts.get(&doc.intern(b"F")).ok_or("no font")?;
/// let program = font.program().ok_or("the font is not in the document")?;
/// let extension = match program.key {
///     ProgramKey::FontFile => "pfb",
///     ProgramKey::FontFile2 => "ttf",
///     ProgramKey::FontFile3 => "cff",
/// };
/// assert_eq!(extension, "ttf");
/// assert!(doc.stream_decoded(program.stream)?.starts_with(&[0, 1, 0, 0]));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ProgramKey {
    /// `/FontFile`: a Type 1 program.
    FontFile,
    /// `/FontFile2`: an sfnt, `glyf` outlines.
    FontFile2,
    /// `/FontFile3`: CFF (`/Type1C`, `/CIDFontType0C`) or a whole sfnt
    /// (`/OpenType`), per the stream's own `/Subtype`.
    FontFile3,
}

/// Where a font's embedded program is, and which key named it.
///
/// # Why this is a reference and not the bytes
///
/// [`read`] runs on every font dictionary a content stream mentions, and a
/// font program is routinely a megabyte. Holding one in every [`Font`] would
/// put the whole of a document's embedded type into memory the moment its
/// resources were read, for the benefit of the one caller — form-field
/// appearance generation — that actually wants it. So what is stored is the
/// address, which costs eight bytes, and the caller decodes the stream when it
/// has a reason to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct EmbeddedProgram {
    /// The stream object holding the program.
    pub stream: ObjRef,
    /// Which descriptor key pointed at it.
    pub key: ProgramKey,
}

/// One code decoded from a string, ready to lay out.
#[derive(Clone, Debug, PartialEq)]
pub struct DecodedCode {
    /// The character code, as the CMap or byte gave it.
    pub code: u32,
    /// The CID this code selects, through the encoding CMap (9.7.4).
    ///
    /// A composite font's code is a byte sequence its CMap turns into a CID,
    /// and the CID — not the code — is what selects both the advance and the
    /// glyph. Until August 2026 only the advance was told: this field exists
    /// so that a caller holding one holds the other, because the two reading
    /// different numbers is what made a CJK page lay out perfectly and draw
    /// the wrong characters.
    ///
    /// For a simple font, and for a composite font whose CMap does not map
    /// the code, this is the code. For `Identity-H` it is *also* the code, by
    /// definition, which is why carrying it cannot move the common case.
    ///
    /// It comes from [`Font::cid_of`], which is the same call
    /// [`Font::width_of`] makes, so the width and the glyph cannot disagree
    /// about which CID they are talking about.
    pub cid: u32,
    /// How many bytes the code occupied.
    pub bytes: u8,
    /// The advance in text-space units (1/1000 em).
    pub width: f64,
    /// The text this code stands for, empty when nothing maps it.
    pub text: String,
    /// Whether the width came from the document rather than a fallback.
    pub width_is_exact: bool,
}

impl DecodedCode {
    /// Whether word spacing moves the pen after it: 9.3.3 applies it to a code
    /// 32 of a single byte, and not to one of more that is 32.
    #[must_use]
    pub fn takes_word_spacing(&self) -> bool {
        self.code == 32 && self.bytes == 1
    }
}

/// The character collection a CIDFont numbers its glyphs in (9.7.3): who
/// registered it, which ordering, and which supplement — Table 114's
/// `/CIDSystemInfo`, as `Adobe`, `Japan1` and `7`.
///
/// What a substituted face is chosen and addressed by
/// (`docs/design/fallback-faces.md`): a CID is a number in this collection,
/// and the registry's CMaps say which character it stands for.
///
/// Which of a reader's own fonts a document without its fonts is shown in:
///
/// ```
/// # use tinker_pdf_cos::{font, pages, CjkFont, CosDocument, DocumentBuilder};
/// use tinker_pdf_cos::CharacterCollection;
///
/// let japanese = CharacterCollection {
///     registry: "Adobe".to_string(),
///     ordering: "Japan1".to_string(),
///     supplement: Some(7),
/// };
/// # let mut builder = DocumentBuilder::new();
/// # let mincho = CjkFont::new("Mincho", &japanese)?;
/// # let name = builder.cjk_font(&mincho).ok_or("no font")?;
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let doc = CosDocument::open(builder.finish())?;
/// # let page = pages::at(&doc, 0).ok_or("no page")?;
/// # let resources = page.resources.as_deref().ok_or("no resources")?;
/// # let fonts = font::from_resources(&doc, resources);
/// # let font = fonts.get(&doc.intern(&name)).ok_or("no font")?;
/// let face = |wanted: &CharacterCollection| match wanted.ordering.as_str() {
///     "Japan1" => "a Japanese face",
///     "GB1" | "CNS1" => "a Chinese face",
///     "Korea1" | "KR" => "a Korean face",
///     _ => "any face",
/// };
/// let wanted = font.character_collection().ok_or("a font of no collection")?;
/// assert_eq!((wanted, face(wanted)), (&japanese, "a Japanese face"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct CharacterCollection {
    /// `/Registry`.
    pub registry: String,
    /// `/Ordering`.
    pub ordering: String,
    /// `/Supplement`; `None` where it is missing, or is not an integer from
    /// zero up.
    pub supplement: Option<u32>,
}

/// A font dictionary, read.
pub struct Font {
    kind: FontKind,
    /// `/BaseFont`, for diagnostics and standard-14 matching.
    base_font: String,
    /// Simple fonts: the width of each code, from `/Widths`.
    widths: HashMap<u32, f64>,
    /// `/MissingWidth` from the descriptor, or zero.
    missing_width: f64,
    /// Simple fonts: the glyph name each code maps to, after `/Differences`.
    differences: HashMap<u32, String>,
    base_encoding: BaseEncoding,
    /// Whether the dictionary *named* a base encoding, rather than
    /// `base_encoding` being this struct's default.
    ///
    /// 9.6.6 turns on the difference: where the document names an encoding it
    /// wins, and where it does not the font program's own built-in encoding
    /// is what applies. A `/Differences` array with no `/BaseEncoding` names
    /// the codes it lists and leaves every other code to the font.
    base_encoding_named: bool,
    /// Composite fonts: how bytes become codes, and codes become CIDs.
    encoding_cmap: Option<CMap>,
    /// `/ToUnicode`, when the document supplies one.
    to_unicode: Option<CMap>,
    /// Composite fonts: `/W` widths by CID, and `/DW`'s default.
    cid_widths: ByCid<f64>,
    default_width: f64,
    /// Composite fonts: `/W2`'s per-CID vertical metrics, as
    /// `(v_x, v_y, w1_y)` — the order [`Font::vertical_metrics`] returns them
    /// in, so that storing and reading them cannot disagree about which
    /// component is which.
    cid_vertical: ByCid<(f64, f64, f64)>,
    /// `/DW2` as `(v_y, w1_y)`, or 9.7.4.3's `[880 -1000]` default.
    ///
    /// Only two components, because the third is not a constant: 9.7.4.3
    /// derives `v_x` from the glyph's own horizontal width rather than from
    /// any default, so there is nothing to store for it here.
    default_vertical: (f64, f64),
    /// Composite fonts: `/CIDToGIDMap` as a stream of two-byte GIDs (9.7.4.2).
    ///
    /// `None` covers `/Identity`, an absent entry, and anything unreadable —
    /// all three mean the CID is the glyph index.
    cid_to_gid: Option<Vec<u8>>,
    /// `/CIDToGIDMap` inverted: the lowest CID reaching each glyph.
    ///
    /// Built on the first backwards lookup and never for a font nobody asks
    /// one of. [`Font::cids_for_gid`] scans the whole table per glyph, which
    /// is fine for the one-off question it was written for and quadratic for
    /// a writer that asks it once per glyph of a shaped line: a 128 KB map
    /// and a forty-character value is two and a half million comparisons for
    /// forty answers.
    gid_to_cid: OnceLock<HashMap<u16, u32>>,
    /// A standard face's built-in metrics, when the font names one and gives
    /// no widths of its own.
    standard: Option<Standard14>,
    /// Simple fonts: the built-in encoding of the symbolic standard face the
    /// font names ([`Font::built_in_encoding`]), told from the name once: every
    /// glyph's width asks for it.
    built_in: Option<BuiltInEncoding>,
    /// Vertical writing, from the encoding CMap (9.7.4.3).
    vertical: bool,
    /// [`Font::bytes_read`].
    bytes_read: usize,
    /// Composite fonts: the descendant's `/CIDSystemInfo`, where it reads
    /// ([`Font::character_collection`]).
    collection: Option<CharacterCollection>,
    /// True when the font is symbolic, which changes how codes are read.
    symbolic: bool,
    /// 9.7.5.2: the encoding CMap's code-to-CID mapping is assumed rather
    /// than known — a registry CMap whose table this build did not compile
    /// in, or an embedded CMap that inherits from one.
    ///
    /// Stored rather than derived on demand because the reason it is true can
    /// be several links up a `usecmap` chain, and because a caller deciding
    /// whether to trust an extracted string should not have to walk one.
    encoding_approximate: bool,
    /// 9.9: where the descriptor's embedded font program is, if there is one.
    ///
    /// For a composite font this is the *descendant's* descriptor, which is
    /// where 9.7.4 puts it — the Type 0 dictionary has no descriptor of its
    /// own — so a caller never has to know which of the two dictionaries it
    /// started from.
    program: Option<EmbeddedProgram>,
}

impl Font {
    /// Which family this font belongs to.
    #[must_use]
    pub fn kind(&self) -> FontKind {
        self.kind
    }

    /// `/BaseFont`, as written.
    #[must_use]
    pub fn base_font(&self) -> &str {
        &self.base_font
    }

    /// Whether the writing mode is vertical.
    #[must_use]
    pub fn is_vertical(&self) -> bool {
        self.vertical
    }

    /// The character collection a composite font's descendant names
    /// (9.7.3), read as rendering reads it: `/Registry` and `/Ordering` each
    /// a string, or a name where a producer wrote one, and `/Supplement` an
    /// integer from zero up or none. `None` for a simple font, and for a
    /// descendant with no readable dictionary, registry or ordering.
    ///
    /// Lenient where PDF/A's check is strict (`pdfa/fonts.rs` judges the
    /// same entries as written): a collection named by a name rather than a
    /// string still says which characters the CIDs are.
    #[must_use]
    pub fn character_collection(&self) -> Option<&CharacterCollection> {
        self.collection.as_ref()
    }

    /// Whether this font's codes reach their CIDs through a mapping that is
    /// assumed rather than known (9.7.5.2).
    ///
    /// False for every font in a default build. True only when the encoding
    /// is a predefined CMap whose table `cmap-predefined` left out, directly
    /// or through a `usecmap` chain: the codespaces are the registry's, so
    /// the string splits correctly and the advances are right, and every code
    /// maps to no CID at all rather than to a guessed one. A consumer that
    /// ranks extracted text by confidence wants this; so does anyone asking
    /// why a CJK page is blank.
    #[must_use]
    pub fn encoding_is_approximate(&self) -> bool {
        self.encoding_approximate
    }

    /// Whether the font is marked symbolic in its descriptor (9.8.2).
    #[must_use]
    pub fn is_symbolic(&self) -> bool {
        self.symbolic
    }

    /// Splits a string into codes and resolves each one.
    ///
    /// A simple font's codes are single bytes (9.6.6); a composite font's come
    /// from its encoding CMap, which is why a two-byte font cannot be read
    /// byte at a time.
    #[must_use]
    pub fn decode(&self, bytes: &[u8]) -> Vec<DecodedCode> {
        let raw: Vec<(u32, u8)> = match self.coding() {
            Some(cmap) => cmap.decode_codes(bytes),
            None => bytes.iter().map(|&b| (u32::from(b), 1u8)).collect(),
        };

        raw.into_iter()
            .map(|(code, len)| {
                let (width, exact) = self.width_of(code);
                DecodedCode {
                    code,
                    cid: self.cid_of(code),
                    bytes: len,
                    width,
                    text: self.text_of(code),
                    width_is_exact: exact,
                }
            })
            .collect()
    }

    /// How many bytes each code of `bytes` takes, in the order
    /// [`Font::decode`] gives them; `None` where each byte is a code.
    #[must_use]
    pub fn code_lengths(&self, bytes: &[u8]) -> Option<Vec<u8>> {
        let codes = self.coding()?.decode_codes(bytes);
        Some(codes.into_iter().map(|(_, length)| length).collect())
    }

    /// Whether `shown` is whole codes of the font, so that what comes after it in one
    /// string is read as it is in a string of its own: always in a font whose codes are
    /// bytes, and as its CMap has it in one that has a CMap (9.7.6.2).
    #[must_use]
    pub fn are_whole(&self, shown: &[u8]) -> bool {
        self.coding().is_none_or(|cmap| cmap.are_whole(shown))
    }

    /// The CMap that splits the font's strings into codes, a composite
    /// font's encoding; `None` where each byte is a code, in a simple font
    /// and in a composite one whose encoding did not read.
    fn coding(&self) -> Option<&CMap> {
        self.encoding_cmap
            .as_ref()
            .filter(|_| self.kind == FontKind::Type0)
    }

    /// The codespace ranges the font's codes lie in, which 9.10.3 has its
    /// `/ToUnicode` declare: those of its encoding ([`CMap::codespaces`]),
    /// and every code of one byte where each byte is a code.
    pub(crate) fn codespaces(&self) -> Vec<CodespaceRange> {
        let byte = CodespaceRange {
            bytes: 1,
            low: 0,
            high: 0xFF,
        };
        self.coding().map_or_else(|| vec![byte], CMap::codespaces)
    }

    /// How many bytes a string of the font's shows `code` with
    /// ([`CMap::code_width`]); `None` for a code no string can show.
    pub(crate) fn code_width(&self, code: u32) -> Option<u8> {
        match self.coding() {
            Some(cmap) => cmap.code_width(code),
            None => (code <= 0xFF).then_some(1),
        }
    }

    /// The CID a code selects, through the encoding CMap (9.7.4).
    ///
    /// A code the CMap does not map is its own CID, which is what
    /// `Identity-H` says and what a broken CMap degrades to.
    #[must_use]
    pub fn cid_of(&self, code: u32) -> u32 {
        self.encoding_cmap
            .as_ref()
            .and_then(|c| c.cid(code))
            .unwrap_or(code)
    }

    /// The glyph a CID selects in a TrueType-backed descendant (9.7.4.2).
    ///
    /// `/CIDToGIDMap` is either `/Identity` — where the CID *is* the glyph
    /// index — or a stream of two-byte big-endian glyph indices indexed by
    /// CID. A subsetter writes the stream form because subsetting renumbers
    /// glyphs and the CIDs must not move with them, which is why almost every
    /// embedded CJK font in the wild has a non-identity map and why reading
    /// the CID without reading this would draw a *different* wrong glyph.
    ///
    /// A CID the stream does not reach is glyph 0, `.notdef`: the map is
    /// exhaustive by construction, so a CID it does not name is one the font
    /// does not have. Never a wrap and never a panic — the index is
    /// document-controlled (ruling 1).
    ///
    /// Only a CIDFontType2 has such a map; a CID-keyed CFF resolves its CID
    /// through the charset instead, and a caller on that path must not ask.
    #[must_use]
    pub fn gid_for_cid(&self, cid: u32) -> u16 {
        let Some(table) = self.cid_to_gid.as_ref() else {
            // /Identity: a CID past what a glyph index can hold names no
            // glyph, so it is `.notdef` rather than the low sixteen bits.
            return u16::try_from(cid).unwrap_or(0);
        };
        let at = (cid as usize).saturating_mul(2);
        match (table.get(at), table.get(at + 1)) {
            (Some(hi), Some(lo)) => u16::from_be_bytes([*hi, *lo]),
            _ => 0,
        }
    }

    /// Whether `/CIDToGIDMap` was a stream rather than `/Identity`.
    ///
    /// Exposed because "the CID is the glyph" and "the CID indexes a table
    /// that happens to be the identity" are the same picture and different
    /// documents, and a test that cannot tell them apart proves nothing about
    /// which one was read.
    #[must_use]
    pub fn has_cid_to_gid_map(&self) -> bool {
        self.cid_to_gid.is_some()
    }

    /// How much was gone through to read the font, in bytes: what the CMaps and the map of its
    /// glyphs decode to, and [`LISTED`] for each number of its lists.
    ///
    /// Any number of fonts may name one stream or one list, so whoever reads every font of a
    /// document pays for them by this.
    #[doc(hidden)]
    #[must_use]
    pub fn bytes_read(&self) -> usize {
        self.bytes_read
    }

    /// Where this font's embedded program is (9.9), if it embeds one.
    ///
    /// The address rather than the bytes; [`EmbeddedProgram`] says why. A
    /// caller decodes it with [`CosDocument::stream_decoded`].
    ///
    /// This exists for one reason and it is worth naming: without it there is
    /// nothing for a *producing* path to shape against. A form-field
    /// appearance is built from the `/DA` font, which is reached through the
    /// AcroForm `/DR`, and a `Font` that knew every width and no outline could
    /// only ever write one glyph per byte.
    #[must_use]
    pub fn program(&self) -> Option<EmbeddedProgram> {
        self.program
    }

    /// Every CID that reaches `glyph`, in ascending order (9.7.4.2).
    ///
    /// The inverse of [`Font::gid_for_cid`], and it has to be a set rather
    /// than a value: `/CIDToGIDMap` is a function from CIDs onto glyphs and
    /// nothing forbids two CIDs sharing one — a face that unifies two
    /// characters onto one outline does exactly that. A caller writing a
    /// string picks the smallest, which is what [`Font::cid_for_gid`] does.
    ///
    /// Under `/Identity` the answer is the glyph's own number and the search
    /// is skipped, which is the overwhelmingly common case and the one that
    /// would otherwise scan a 128 KB table per glyph.
    #[must_use]
    pub fn cids_for_gid(&self, glyph: u16) -> Vec<u32> {
        let Some(table) = self.cid_to_gid.as_ref() else {
            return vec![u32::from(glyph)];
        };
        let mut out = Vec::new();
        for (cid, pair) in table.chunks_exact(2).enumerate() {
            if u16::from_be_bytes([pair[0], pair[1]]) == glyph {
                if let Ok(cid) = u32::try_from(cid) {
                    out.push(cid);
                }
            }
        }
        out
    }

    /// The lowest CID that reaches `glyph`, or `None` where none does.
    ///
    /// `.notdef` is deliberately answerable: a caller that shaped a run and
    /// got glyph 0 back needs to be able to *write* the missing glyph, and
    /// under `/Identity` CID 0 is what draws it.
    ///
    /// Answers exactly what `self.cids_for_gid(glyph).first()` does, through
    /// an index built once instead of a table scan per glyph. The index is
    /// keyed by glyph and holds the *lowest* CID reaching it, which is what
    /// ascending insertion with `or_insert` gives and what the scan's
    /// `first()` gave.
    #[must_use]
    pub fn cid_for_gid(&self, glyph: u16) -> Option<u32> {
        let Some(table) = self.cid_to_gid.as_ref() else {
            // /Identity: no table to invert, and no index worth building.
            return Some(u32::from(glyph));
        };
        self.gid_to_cid
            .get_or_init(|| {
                let mut out: HashMap<u16, u32> = HashMap::new();
                for (cid, pair) in table.chunks_exact(2).enumerate() {
                    let Ok(cid) = u32::try_from(cid) else {
                        break;
                    };
                    out.entry(u16::from_be_bytes([pair[0], pair[1]]))
                        .or_insert(cid);
                }
                out
            })
            .get(&glyph)
            .copied()
    }

    /// Whether this font's `/Encoding` resolved to a CMap at all (9.7.5).
    ///
    /// False for a composite font whose `/Encoding` names something outside
    /// 9.7.5.2's registry, or whose embedded CMap stream would not read. The
    /// distinction matters to a *writer*: a font with no CMap has no codes to
    /// write, and "the CMap says nothing about this CID" and "there is no
    /// CMap" are different refusals with different fixes (ruling 10).
    #[must_use]
    pub fn has_encoding_cmap(&self) -> bool {
        self.encoding_cmap.is_some()
    }

    /// The code that selects `cid` under this font's encoding CMap, and how
    /// many bytes it occupies (9.7.4, read backwards).
    ///
    /// The inverse of [`Font::cid_of`], and the entry a producer needs:
    /// shaping answers in glyphs, `/CIDToGIDMap` turns a glyph into a CID,
    /// and a content stream carries neither — it carries a code.
    ///
    /// `None` is a refusal to write, never a licence to write the CID raw.
    /// It covers a font with no encoding CMap, a CID the CMap cannot express,
    /// and — the case a build has to be honest about — every registry CMap in
    /// a build without `cmap-predefined`, where the code-to-CID tables that
    /// would be inverted here were never compiled in and
    /// [`Font::encoding_is_approximate`] says so.
    #[must_use]
    pub fn code_for_cid(&self, cid: u32) -> Option<(u32, u8)> {
        self.encoding_cmap.as_ref()?.code_for_cid(cid)
    }

    /// The glyph name the *document* gives a code, where it gives one.
    ///
    /// `/Differences` first, then the base encoding the dictionary named
    /// (9.6.6). `None` means the document named nothing for this code, which
    /// is not the same as naming a glyph the font turns out not to have: the
    /// first sends a caller to the font program's own encoding, the second
    /// does not.
    ///
    /// This is a glyph *name* rather than a character on purpose. Type 1 and
    /// CFF fonts address their glyphs by name and by nothing else, so going
    /// through a character — which is what [`Font::text_of`] gives — loses
    /// every glyph whose name has no Unicode meaning, and that is most of a
    /// subset font's.
    #[must_use]
    pub fn glyph_name(&self, code: u32) -> Option<&str> {
        if let Some(name) = self.differences.get(&code) {
            return Some(name);
        }
        if !self.base_encoding_named {
            return None;
        }
        base_glyph_name(self.base_encoding, u8::try_from(code).ok()?)
    }

    /// The built-in encoding of the symbolic standard font this simple font
    /// names, Symbol's or ZapfDingbats' (Annex D.5, D.6), by
    /// [`Standard14::built_in_encoding_of`]: what a face substituted for it is
    /// read by and its codes are measured by (`docs/design/symbol-faces.md`).
    /// `None` for every other font, a composite or Type 3 one among them.
    #[must_use]
    pub fn built_in_encoding(&self) -> Option<BuiltInEncoding> {
        self.built_in
    }

    /// The glyph name a code of a Symbol or ZapfDingbats font has: the one the
    /// document gives it — `/Differences`, then a base encoding the
    /// dictionary names ([`Font::glyph_name`]) — and otherwise the one the
    /// font's built-in encoding gives it. `None` for a code none of them
    /// names, and for every font [`Font::built_in_encoding`] answers `None`
    /// for.
    #[must_use]
    pub fn symbolic_glyph_name(&self, code: u32) -> Option<&str> {
        let encoding = self.built_in_encoding()?;
        self.glyph_name(code)
            .or_else(|| encoding.glyph_name(u8::try_from(code).ok()?))
    }

    /// The advance of one code, in 1/1000 em, and whether it is exact: the
    /// document's own number, or a published one.
    ///
    /// A simple font with no `/Widths` that names a standard face takes the
    /// face's published metrics: by character for the twelve text faces, and
    /// for Symbol and ZapfDingbats by the code's glyph name
    /// ([`Font::symbolic_glyph_name`]), whose advance Adobe's Core 14 metrics
    /// give, a name they do not list taking 600, inexact.
    #[must_use]
    pub fn width_of(&self, code: u32) -> (f64, bool) {
        if self.kind == FontKind::Type0 {
            let cid = self.cid_of(code);
            if let Some(w) = self.cid_widths.get(cid) {
                return (w, true);
            }
            // 9.7.4.3: /DW defaults to 1000 when absent.
            return (self.default_width, false);
        }

        if let Some(w) = self.widths.get(&code) {
            return (*w, true);
        }

        // A standard face supplies its own metrics when the document does not.
        if let Some(std) = self.standard {
            // Symbol and ZapfDingbats by the code's name, which no text
            // encoding knows (Annex D.5, D.6); a code with no name keeps the
            // character reading below.
            if let Some((w, exact)) = self
                .symbolic_glyph_name(code)
                .and_then(|name| std.advance_of_name(name))
            {
                return (f64::from(w), exact);
            }
            if let Some(c) = self.char_of(code) {
                let (w, exact) = std.advance(c);
                return (f64::from(w), exact);
            }
        }

        (self.missing_width, false)
    }

    /// One CID's vertical metrics, in 1/1000 em: `(v_x, v_y, w1_y)`.
    ///
    /// 9.7.4.3. `w1_y` is the vertical displacement — how far down the pen
    /// moves after this glyph — and is **negative** for text that runs
    /// downward, because text space has y upward. `(v_x, v_y)` is the position
    /// vector: it points from the glyph's horizontal origin to the origin
    /// vertical setting uses, so the glyph is drawn displaced by *minus* v.
    /// That is what puts a comma in a different corner of the em box
    /// vertically than horizontally.
    ///
    /// All three components rather than the advance alone, deliberately. The
    /// position vector was the half of 9.7.4.3 this engine had missed
    /// entirely, and an accessor shaped like `width_of` would have invited
    /// exactly the same omission a second time.
    ///
    /// Keyed by CID rather than by code, unlike [`Font::width_of`], because
    /// 9.7.4.3 keys `/W2` by CID and [`DecodedCode::cid`] already carries one.
    ///
    /// Three fallbacks, in order: `/W2` for this CID; failing that `/DW2`'s
    /// two components; failing that `[880 -1000]`. `v_x` is never defaulted —
    /// 9.7.4.3 says it is half the glyph's horizontal displacement, so it is
    /// derived from `/W` and `/DW`, which is the same pair of numbers
    /// [`Font::width_of`] answers from.
    #[must_use]
    pub fn vertical_metrics(&self, cid: u32) -> (f64, f64, f64) {
        if let Some(metrics) = self.cid_vertical.get(cid) {
            return metrics;
        }
        let (v_y, w1_y) = self.default_vertical;
        let w0 = self.cid_widths.get(cid).unwrap_or(self.default_width);
        (w0 / 2.0, v_y, w1_y)
    }

    /// Whether `/W2` named this CID, rather than the answer coming from
    /// `/DW2`.
    ///
    /// Exposed for the same reason [`Font::has_cid_to_gid_map`] is: "the file
    /// gave these metrics" and "the file gave nothing and the default happens
    /// to match" are the same three numbers and different documents.
    #[must_use]
    pub fn has_vertical_metrics(&self, cid: u32) -> bool {
        self.cid_vertical.get(cid).is_some()
    }

    /// The character a code stands for, before `/ToUnicode` is consulted: the
    /// one its `/Differences` name reads as, where that is one alone, and
    /// otherwise the base encoding's.
    ///
    /// A code MacRomanEncoding does not encode — Mac OS Roman's fifteen
    /// characters outside the standard Latin set (ISO 32000-2 Table 113) —
    /// reads as Mac OS Roman reads it: the mapping of its own choosing
    /// 9.6.5.4 leaves a reader for a code no table maps.
    fn char_of(&self, code: u32) -> Option<char> {
        let byte = u8::try_from(code).ok()?;
        if let Some(name) = self.differences.get(&code) {
            return glyph_name_reading(name);
        }
        base_char(self.base_encoding, byte).or_else(|| {
            (self.base_encoding == BaseEncoding::MacRoman)
                .then(|| mac_os_roman_char(byte))
                .flatten()
        })
    }

    /// All the text a code's encoding gives it: [`Font::lettered_text`], but
    /// in a font named Symbol or ZapfDingbats a code the document names no
    /// glyph for reads as the one the font's own encoding gives it (Table 114,
    /// Annex D.5 and D.6), and as nothing where that has none; and a name of
    /// ZapfDingbats' own list reads by it.
    fn encoded_text(&self, code: u32) -> Option<String> {
        let Some(own) = self.built_in else {
            return self.lettered_text(code);
        };
        let read = |name: &str| own.text_of(name).map(String::from);
        match self.glyph_name(code) {
            Some(name) => self.lettered_text(code).or_else(|| read(name)),
            None => read(own.glyph_name(u8::try_from(code).ok()?)?),
        }
    }

    /// All the text the encodings of text give a code: the whole of what its
    /// name in `/Differences` stands for, which for a pointed Hebrew letter's
    /// or an Arabic ligature's is more than one character, and otherwise the
    /// base encoding's, where one name of MacExpertEncoding's, `rupiah`, is
    /// more too.
    fn lettered_text(&self, code: u32) -> Option<String> {
        let named = self.differences.get(&code).map(String::as_str);
        let named = named.or_else(|| {
            let expert = self.base_encoding == BaseEncoding::MacExpert;
            let byte = u8::try_from(code).ok().filter(|_| expert)?;
            base_glyph_name(self.base_encoding, byte)
        });
        match named {
            Some(name) => glyph_name_text(name),
            None => self.char_of(code).map(String::from),
        }
    }

    /// The character a simple font's code draws, for a writer choosing the
    /// byte to show a character with: the character its encoding (9.6.6)
    /// gives the code, when `/ToUnicode` — where it maps the code at all —
    /// says the same.
    ///
    /// `None` for a code the two disagree on, since which of them a reader
    /// draws by depends on the font program; for a composite or Type 3 font,
    /// whose codes are not one byte through an encoding; and for every code
    /// of a symbolic font — the descriptor's flag, or the standard `Symbol`
    /// and `ZapfDingbats` — whose codes name the program's own glyphs
    /// (9.6.6.4) rather than characters an encoding table here knows.
    pub(crate) fn char_drawn_by(&self, code: u8) -> Option<char> {
        if !matches!(self.kind, FontKind::Type1 | FontKind::TrueType) || self.symbolic {
            return None;
        }
        if matches!(
            Standard14::from_base_font(&self.base_font),
            Some(Standard14::Symbol | Standard14::ZapfDingbats)
        ) {
            return None;
        }
        let c = self.char_of(u32::from(code))?;
        let mapped = self
            .to_unicode
            .as_ref()
            .and_then(|cmap| cmap.to_unicode_string(u32::from(code)))
            .filter(|text| !text.is_empty());
        match mapped {
            Some(text) if text.chars().ne(std::iter::once(c)) => None,
            _ => Some(c),
        }
    }

    /// Whether the document gave this font a `/ToUnicode` that read.
    #[must_use]
    pub fn has_to_unicode(&self) -> bool {
        self.to_unicode.is_some()
    }

    /// The text this font's `/ToUnicode` gives a code, where it gives any:
    /// `None` for a font with none, and for a code it maps to nothing.
    ///
    /// Unlike [`Font::text_of`], nothing falls back to the encoding: a
    /// composite font's one-byte code read through a simple font's base
    /// encoding is no statement of the producer's, and a reader drawing a
    /// substituted face by character (`docs/design/fallback-faces.md`) must
    /// not take it for one.
    #[must_use]
    pub fn to_unicode_text(&self, code: u32) -> Option<String> {
        self.to_unicode
            .as_ref()?
            .to_unicode_string(code)
            .filter(|text| !text.is_empty())
    }

    /// The text the document states for a code: the one its `/ToUnicode`
    /// gives it, or, for a simple font, the character its encoding gives it —
    /// through `/Differences`, through a base encoding the dictionary names,
    /// or through the standard encoding, which a font that is not symbolic is
    /// read by where it names none (9.6.5.1, Table 112) — or, for a composite
    /// font with no `/ToUnicode` that reads as a CMap, the character its
    /// descendant's collection gives the code's CID (9.10.2). `None` where none
    /// of them gives any, as at the codes ASCII has for its control characters:
    /// no encoding of Annex D names a glyph there.
    ///
    /// Unlike [`Font::text_of`], a reading of last resort is not taken: a
    /// code of a symbolic font — by the descriptor's flag — through the
    /// standard encoding, where the code names a glyph of the program's own;
    /// one of a program named Symbol or ZapfDingbats through the encoding
    /// Annex D gives the standard font of that name, where the program has its
    /// own (Table 114); and a composite font's code through a simple font's
    /// encoding. No entry of the document says any of them, so a reader that
    /// has another way to tell what the glyph is
    /// (`docs/design/glyph-matching.md`) asks this first.
    #[must_use]
    pub fn stated_text(&self, code: u32) -> Option<String> {
        self.to_unicode_text(code).or_else(|| {
            if self.kind == FontKind::Type0 {
                let spoken = self.to_unicode.as_ref().is_some_and(CMap::states_codes);
                let own = (!spoken).then(|| self.collection_char(code)).flatten();
                return own.map(String::from);
            }
            let implied = match self.built_in {
                Some(_) => self.program.is_none(),
                None => !self.symbolic,
            };
            let has_a_base = implied || self.base_encoding_named;
            let is_control = matches!(code, 0x00..=0x1F | 0x7F);
            let encoded = (has_a_base && !is_control) || self.differences.contains_key(&code);
            encoded.then(|| self.encoded_text(code)).flatten()
        })
    }

    /// The most steps looking one code up in the font's CMaps takes, its text
    /// in the `/ToUnicode` and its CID in the encoding
    /// ([`CMap::lookup_steps`]); none for a font with neither.
    ///
    /// [`CMap::lookup_steps`]: tinker_pdf_font::cmap::CMap::lookup_steps
    #[must_use]
    pub fn lookup_steps(&self) -> u64 {
        [&self.to_unicode, &self.encoding_cmap]
            .into_iter()
            .flatten()
            .map(CMap::lookup_steps)
            .fold(0, u64::saturating_add)
    }

    /// The codes this font's `/ToUnicode` maps, ascending, each once, the
    /// lowest `most` of them ([`CMap::unicode_codes`]): the codes whose text
    /// [`Font::to_unicode_text`] states, for a reader that asks what a font's
    /// codes stand for with no string to decode. None for a font with no
    /// `/ToUnicode`.
    ///
    /// [`CMap::unicode_codes`]: tinker_pdf_font::cmap::CMap::unicode_codes
    #[must_use]
    pub fn to_unicode_codes(&self, most: usize) -> Vec<u32> {
        self.to_unicode
            .as_ref()
            .map_or_else(Vec::new, |cmap| cmap.unicode_codes(most))
    }

    /// The CID the encoding CMap gives a code, where it gives one (9.7.5):
    /// `None` for a code it does not map, for a composite font with no
    /// encoding CMap that read, and for a simple font.
    ///
    /// [`Font::cid_of`] answers those with the code itself, a reading of last
    /// resort for the advance; this is the CID the document named, which is
    /// what a substituted face is addressed through.
    #[must_use]
    pub fn mapped_cid(&self, code: u32) -> Option<u32> {
        self.encoding_cmap.as_ref()?.cid(code)
    }

    /// The lowest code that the font's `/ToUnicode` reads as exactly `c`
    /// ([`CMap::code_for_unicode`]: read backwards,
    /// checked forwards).
    ///
    /// The writer's direction, for a font whose program cannot answer it: a
    /// bare CFF carries no `cmap`, so the only statement in a document of
    /// which code means which character is the font's own `/ToUnicode`. `None`
    /// for a font with none, or a character it never maps.
    #[must_use]
    pub fn code_for_char(&self, c: char) -> Option<u32> {
        self.to_unicode.as_ref()?.code_for_unicode(c)
    }

    /// The character a composite font's code stands for in its descendant's
    /// character collection (9.10.2): the one that reaches the code's CID
    /// through the collection's CMaps of Unicode codes, the better of two
    /// where several do. `None` for a simple font, for a collection the
    /// registry publishes no such CMap of, `Identity` among them, and for a
    /// CID none of them reaches.
    fn collection_char(&self, code: u32) -> Option<char> {
        let collection = self.collection.as_ref()?;
        let encoding = self.encoding_cmap.as_ref()?;
        let [character, _] = collection_character(
            &collection.registry,
            &collection.ordering,
            encoding.is_vertical(),
            encoding.cid(code)?,
        )?
        .characters;
        character
    }

    /// The text a code stands for.
    ///
    /// `/ToUnicode` wins where it exists, because it is the producer's own
    /// statement of what the glyph means; the encoding is the fallback, for
    /// Symbol and ZapfDingbats their own (Annex D.5, D.6) where the document
    /// names no other. An empty result means nothing could map the code, which
    /// a caller reports rather than papering over with a replacement character.
    ///
    /// A composite font has no encoding to fall back to: its codes select
    /// CIDs through a CMap (9.7.5), and no simple font's encoding (9.6.5)
    /// names them. A code its `/ToUnicode` leaves out stands for nothing,
    /// however low it is: the later glyphs of a cluster a writer states once
    /// are such codes, and code 0x41 among them is the glyph at 65 and not an
    /// `A`. Where the font has no `/ToUnicode` that read as a CMap, a code
    /// reads as the character its CID stands for in the descendant's
    /// character collection, where that is one the registry's CMaps say it of
    /// (9.10.2's second method); and otherwise a code below 256 reads as the
    /// byte StandardEncoding gives it, a character of a processor's own
    /// choosing.
    #[must_use]
    pub fn text_of(&self, code: u32) -> String {
        self.text_by(code, Font::encoded_text)
    }

    /// The text by which a program the font embeds is asked for `code`'s
    /// glyph where the document names none: [`Font::text_of`]'s, but that a
    /// font named Symbol or ZapfDingbats is read as any other. Its program has
    /// an encoding of its own (Table 114), and the name Annex D gives a code
    /// may be one the program has for another.
    #[doc(hidden)]
    #[must_use]
    pub fn text_asked_by(&self, code: u32) -> String {
        self.text_by(code, Font::lettered_text)
    }

    /// The text `code` stands for, by `encoded` where neither the font's
    /// `/ToUnicode` nor its descendant's collection says.
    fn text_by(&self, code: u32, encoded: fn(&Font, u32) -> Option<String>) -> String {
        if let Some(cmap) = &self.to_unicode {
            if let Some(text) = cmap.to_unicode_string(code) {
                if !text.is_empty() {
                    return text;
                }
            }
            if self.kind == FontKind::Type0 && cmap.states_codes() {
                return String::new();
            }
        }
        if let Some(c) = self.collection_char(code) {
            return String::from(c);
        }
        encoded(self, code).unwrap_or_default()
    }
}

/// What a `/W` or a `/W2` says of the CIDs, in its order: of each run of them one value.
///
/// A run is two numbers however many CIDs it is of, and any number of runs may be of the
/// same ones, so what is said is kept by the runs: a map with every CID that a list speaks of
/// is as large as the list likes.
struct Stated<T> {
    runs: Vec<(i64, i64, T)>,
    /// How many numbers were gone through for it.
    gone: usize,
}

impl<T: Copy> Stated<T> {
    /// What nothing was said in yet, by an array of `long` items.
    fn by(long: usize) -> Stated<T> {
        Stated {
            runs: Vec::new(),
            gone: long,
        }
    }

    /// Goes through a list of `long` numbers beside the others: whether they are together no
    /// more than an array has. Any number of entries may name one list that is an object of its
    /// own, and a CID has its width once.
    fn goes_through(&mut self, long: usize) -> bool {
        self.gone = self.gone.saturating_add(long);
        self.gone <= limits::MAX_ARRAY_LEN
    }

    /// Takes in that the CIDs from `first` to `last` have `value`.
    fn say(&mut self, first: i64, last: i64, value: T) {
        let (first, last) = (first.max(0), last.min(i64::from(u32::MAX)));
        if first <= last {
            self.runs.push((first, last, value));
        }
    }

    /// What each CID has: what was said of it last.
    fn by_cid(self) -> ByCid<T> {
        let mut runs = self.runs;
        // As a writer has them: each after the one before it.
        if runs
            .windows(2)
            .all(|two| matches!(two, [one, next] if one.1 < next.0))
        {
            return ByCid(runs);
        }
        // From the last that was said to the first, each run where none that was said after it
        // has the CIDs already. What those have is kept in runs that do not meet, and each that
        // a new one runs over becomes part of it, so that none is gone through again.
        let mut taken: BTreeMap<i64, i64> = BTreeMap::new();
        let mut own: BTreeMap<i64, (i64, T)> = BTreeMap::new();
        while let Some((first, last, value)) = runs.pop() {
            let (mut from, mut to, mut next) = (first, last, first);
            if let Some((begins, ends)) = taken.range(..first).next_back() {
                if *ends >= first {
                    (from, to, next) = (*begins, last.max(*ends), *ends + 1);
                }
            }
            while next <= last {
                let Some((begins, ends)) = taken.range(next..=last).next() else {
                    own.insert(next, (last, value));
                    break;
                };
                let (begins, ends) = (*begins, *ends);
                if next < begins {
                    own.insert(next, (begins - 1, value));
                }
                taken.remove(&begins);
                to = to.max(ends);
                next = ends + 1;
            }
            taken.insert(from, to);
        }
        let own = own.into_iter();
        ByCid(
            own.map(|(first, (last, value))| (first, last, value))
                .collect(),
        )
    }
}

/// What each CID of a font has, by the runs of them that have the same: in their order, and no
/// two of one CID.
#[derive(Clone, Debug)]
struct ByCid<T>(Vec<(i64, i64, T)>);

impl<T> Default for ByCid<T> {
    fn default() -> ByCid<T> {
        ByCid(Vec::new())
    }
}

impl<T: Copy> ByCid<T> {
    /// What `cid` has, where something was said of it.
    fn get(&self, cid: u32) -> Option<T> {
        let cid = i64::from(cid);
        let after = self.0.partition_point(|(first, ..)| *first <= cid);
        let (_, last, value) = self.0.get(after.checked_sub(1)?)?;
        (cid <= *last).then_some(*value)
    }
}

/// What a number in a list of a font's counts, in [`Font::bytes_read`].
const LISTED: usize = 8;

/// Parses the CMap stream at `r`, following its `usecmap` chain (9.7.5.3), and says how many bytes
/// its streams decode to.
///
/// The closure is how a chain that starts in a leaf crate reaches a document
/// stream. `tinker-pdf-font` can see that a CMap wants a parent and can name
/// it, but it knows no COS types and could not fetch one (ruling 8) — the
/// same reason `streams::build_chain` is handed a resolver for the indirect
/// references in `/DecodeParms`.
///
/// Every source on the chain is remembered beside the stream it came from, so
/// a parent's own `/UseCMap` can be answered too, and every leniency comes
/// back attributed to the CMap stream that caused it rather than to the font.
fn read_cmap<R: Resolve + ?Sized>(
    doc: &R,
    r: ObjRef,
    sink: &mut WarningSink,
) -> Option<(CMap, usize)> {
    let bytes = doc.stream_decoded(r).ok()?;

    use tinker_pdf_font::cmap::{ParentRef, ParentSource, Warning as CMapWarning};

    // Which stream each source came from. Bounded by the chain cap, so this
    // holds at most a handful of entries however hostile the file is.
    let mut sources: Vec<(Vec<u8>, ObjRef)> = vec![(bytes.clone(), r)];

    // A `/UseCMap` that names something unfetchable is not the same as no
    // `/UseCMap` at all, and only this side of the seam can tell them apart:
    // the closure answers both with `None`, so the reporting happens here.
    let mut refused: Vec<WarningKind> = Vec::new();

    let mut resolve = |want: ParentRef<'_>| {
        let source = match want {
            ParentRef::Dictionary(source) => source,
            // A name has no address in a document. 9.7.5.2's predefined set
            // is the only place one can come from, and the leaf crate has
            // already looked there — gap 03 makes what it finds real.
            ParentRef::Named(name) => {
                refused.push(WarningKind::PredefinedCMapUnknown(doc.intern(name)));
                return None;
            }
        };
        let at = sources.iter().find(|(s, _)| s == source).map(|(_, r)| *r)?;
        let object = doc.get(at).ok()?;
        let stream_dict = object.as_dict()?;
        let key = Name::USE_CMAP;

        // Table 120: `/UseCMap` is a name or a stream, and only a stream is
        // an indirect reference.
        if let Some(parent) = stream_dict.get_ref(key) {
            let Ok(source) = doc.stream_decoded(parent) else {
                refused.push(WarningKind::CMap(CMapWarning::ParentUnresolved));
                return None;
            };
            sources.push((source.clone(), parent));
            return Some(ParentSource::Source(source));
        }

        // 7.3.9: a key whose value is null is a key that is not there.
        let value = doc.resolve_key(stream_dict, key);
        if value.is_null() {
            return None;
        }
        match value.as_name().and_then(|n| doc.name_bytes(n)) {
            Some(name) => Some(ParentSource::Named(name.to_vec())),
            None => {
                refused.push(WarningKind::CMap(CMapWarning::ParentUnresolved));
                None
            }
        }
    };

    let parsed = tinker_pdf_font::cmap::parse_embedded(&bytes, &mut resolve);

    // The warning's offset is where the CMap's own bytes begin. It cannot be
    // the byte inside the CMap that caused the trouble, because those bytes
    // are decoded and no longer have a position in the file.
    let at = doc
        .get(r)
        .ok()
        .and_then(|o| o.as_stream().map(|s| s.data_start))
        .unwrap_or(0);
    for kind in refused
        .into_iter()
        .chain(parsed.warnings.into_iter().map(WarningKind::CMap))
    {
        sink.warn_at(at, Some(r), kind);
    }
    let bytes_read = sources.iter().map(|(source, _)| source.len()).sum();
    Some((parsed.cmap, bytes_read))
}

/// Reads a font dictionary.
#[must_use]
pub fn read(doc: &CosDocument, dict: &Dict) -> Font {
    read_in(doc, dict)
}

/// [`read`] through any view of the document: every object the font
/// dictionary reaches — its descriptor, `/Widths`, `/Encoding`, CMaps and
/// descendant — read through `view`, so a font an editor allocated or
/// changed is read as the editor has it. [`crate::edit::DocumentEditor`] is a
/// [`Resolve`]; through the document it is [`read`] exactly.
///
/// The leniencies a CMap needed are recorded against `view`'s document
/// (ruling 10), as [`read`] records them.
#[must_use]
pub fn read_in<R: Resolve + ?Sized>(doc: &R, dict: &Dict) -> Font {
    let subtype = doc
        .resolve_key(dict, Name::SUBTYPE)
        .as_name()
        .and_then(|n| doc.name_bytes(n))
        .map(|b| b.to_vec())
        .unwrap_or_default();

    let kind = match subtype.as_slice() {
        b"Type0" => FontKind::Type0,
        b"TrueType" => FontKind::TrueType,
        b"Type3" => FontKind::Type3,
        _ => FontKind::Type1,
    };

    let base_font = doc
        .resolve_key(dict, Name::BASE_FONT)
        .as_name()
        .and_then(|n| doc.name_bytes(n))
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_default();

    // Reading a CMap is lenient, and every leniency is a typed warning
    // against the stream it happened in (ruling 10). The sink is drained into
    // the document, which is where a caller looks for them.
    let mut sink = doc.document().sink();

    let (to_unicode, bytes_read) = read_to_unicode(doc, dict, &mut sink).unzip();
    let mut font = Font {
        kind,
        built_in: match kind {
            FontKind::Type1 | FontKind::TrueType => Standard14::built_in_encoding_of(&base_font),
            FontKind::Type0 | FontKind::Type3 => None,
        },
        base_font: base_font.clone(),
        widths: HashMap::new(),
        missing_width: 0.0,
        differences: HashMap::new(),
        base_encoding: BaseEncoding::Standard,
        base_encoding_named: false,
        encoding_cmap: None,
        to_unicode,
        cid_widths: ByCid::default(),
        default_width: 1000.0,
        cid_vertical: ByCid::default(),
        // 9.7.4.3: the default default, before any /DW2 is read. A simple
        // font never writes vertically and never reaches it, but a font whose
        // descendant dictionary could not be read does, and the spec's number
        // is a better answer there than a zero displacement.
        default_vertical: (880.0, -1000.0),
        cid_to_gid: None,
        gid_to_cid: OnceLock::new(),
        standard: None,
        vertical: false,
        bytes_read: bytes_read.unwrap_or(0),
        collection: None,
        symbolic: false,
        encoding_approximate: false,
        program: None,
    };

    read_encoding(doc, dict, &mut font, &mut sink);

    match kind {
        FontKind::Type0 => read_composite(doc, dict, &mut font, &mut sink),
        _ => read_simple(doc, dict, &mut font, &base_font),
    }

    doc.document().absorb(sink);
    font
}

fn read_to_unicode<R: Resolve + ?Sized>(
    doc: &R,
    dict: &Dict,
    sink: &mut WarningSink,
) -> Option<(CMap, usize)> {
    let r = dict.get_ref(Name::TO_UNICODE)?;
    read_cmap(doc, r, sink)
}

/// `/Encoding` is a name, or a dictionary with `/BaseEncoding` and
/// `/Differences` (9.6.6), or for a composite font a predefined CMap name or
/// an embedded CMap stream (9.7.5).
fn read_encoding<R: Resolve + ?Sized>(
    doc: &R,
    dict: &Dict,
    font: &mut Font,
    sink: &mut WarningSink,
) {
    let key = Name::ENCODING;

    let named = |bytes: &[u8], font: &mut Font, sink: &mut WarningSink| match bytes {
        b"WinAnsiEncoding" => {
            font.base_encoding = BaseEncoding::WinAnsi;
            font.base_encoding_named = true;
        }
        b"MacRomanEncoding" => {
            font.base_encoding = BaseEncoding::MacRoman;
            font.base_encoding_named = true;
        }
        b"MacExpertEncoding" => {
            font.base_encoding = BaseEncoding::MacExpert;
            font.base_encoding_named = true;
        }
        b"StandardEncoding" => {
            font.base_encoding = BaseEncoding::Standard;
            font.base_encoding_named = true;
        }
        other => match CMap::predefined(other) {
            Some(cmap) => {
                font.vertical = cmap.is_vertical();
                font.encoding_approximate = cmap.is_approximate();
                if font.encoding_approximate {
                    // Offset zero and no object: `read` is handed a
                    // dictionary rather than a reference, so the address this
                    // warning carries is the CMap's *name* (ruling 10). That
                    // is the useful half anyway -- "which CMap" is the
                    // question, and two fonts naming the same one have the
                    // same answer.
                    sink.warn(0, WarningKind::PredefinedCMapApproximate(doc.intern(other)));
                }
                font.encoding_cmap = Some(cmap);
            }
            // 9.7.5.2's set is closed, and a Type 0 font whose `/Encoding`
            // names something outside it has said nothing this engine can
            // act on. Reporting the name is the whole of what can be done —
            // and it is a great deal more than substituting a codespace and
            // handing the code back as its own CID, which is what happened
            // here until this gap. A simple font is not warned about: its
            // `/Encoding` name space is Annex D's, the three names above are
            // all of it, and anything else there is a different question.
            None => {
                if font.kind == FontKind::Type0 {
                    sink.warn(0, WarningKind::PredefinedCMapUnknown(doc.intern(other)));
                }
            }
        },
    };

    // An embedded CMap stream, for a composite font.
    if let Some(r) = dict.get_ref(key) {
        if let Some((cmap, bytes_read)) = read_cmap(doc, r, sink) {
            font.bytes_read += bytes_read;
            font.vertical = cmap.is_vertical();
            // 9.7.5.3 merges the parent's flag in, so an embedded CMap that
            // inherits from a table this build left out is approximate too.
            font.encoding_approximate = cmap.is_approximate();
            font.encoding_cmap = Some(cmap);
            return;
        }
    }

    let value = doc.resolve_key(dict, key);
    if let Some(n) = value.as_name() {
        if let Some(bytes) = doc.name_bytes(n) {
            named(&bytes, font, sink);
        }
        return;
    }

    let Some(enc) = value.as_dict() else { return };

    if let Some(base) = doc
        .resolve_key(enc, Name::BASE_ENCODING)
        .as_name()
        .and_then(|n| doc.name_bytes(n))
    {
        named(&base, font, sink);
    }

    // 9.6.6.1: /Differences is a flat array of numbers and names, where each
    // number restarts the code counter.
    let diffs = doc.resolve_key(enc, Name::DIFFERENCES);
    if let Some(items) = diffs.as_array() {
        font.bytes_read += LISTED * items.len();
        let mut code = 0u32;
        for item in items {
            behind(doc, item, |item| match item {
                Object::Int(n) => code = u32::try_from(*n).unwrap_or(code),
                Object::Real(r) => code = (*r).max(0.0) as u32,
                Object::Name(n) => {
                    if let Some(bytes) = doc.name_bytes(*n) {
                        font.differences
                            .insert(code, String::from_utf8_lossy(&bytes).into_owned());
                    }
                    code = code.saturating_add(1);
                }
                _ => {}
            });
        }
    }
}

fn read_simple<R: Resolve + ?Sized>(doc: &R, dict: &Dict, font: &mut Font, base_font: &str) {
    let first = doc
        .resolve_key(dict, Name::FIRST_CHAR)
        .as_int()
        .unwrap_or(0);

    let widths = doc.resolve_key(dict, Name::WIDTHS);
    if let Some(items) = widths.as_array() {
        font.bytes_read += LISTED * items.len();
        for (i, item) in items.iter().enumerate() {
            let resolved = doc.resolve(item);
            if let Some(w) = resolved.as_number() {
                if let Ok(code) = u32::try_from(first + i as i64) {
                    font.widths.insert(code, w);
                }
            }
        }
    }

    if let Some(desc) = descriptor(doc, dict) {
        font.missing_width = doc
            .resolve_key(&desc, Name::MISSING_WIDTH)
            .as_number()
            .unwrap_or(0.0);
        // 9.8.2 Table 121: bit 3 is the symbolic flag.
        if let Some(flags) = doc.resolve_key(&desc, Name::FLAGS).as_int() {
            font.symbolic = flags & 0b100 != 0;
        }
        font.program = embedded_program(&desc);
    }

    // Standard-14 metrics only matter when the document gave none of its own.
    if font.widths.is_empty() {
        font.standard = Standard14::from_base_font(base_font);
        // 9.6.2.2: a standard font with no /Encoding is Standard-encoded, but
        // a non-symbolic one is almost always intended as WinAnsi by
        // producers that omit it. Standard stays the default; only the
        // symbolic faces need their own handling, which they get by name.
    }
}

fn read_composite<R: Resolve + ?Sized>(
    doc: &R,
    dict: &Dict,
    font: &mut Font,
    sink: &mut WarningSink,
) {
    // 9.7.1: exactly one descendant, in an array.
    let descendants = doc.resolve_key(dict, Name::DESCENDANT_FONTS);
    let Some(first) = descendants.as_array().and_then(<[Object]>::first).cloned() else {
        return;
    };
    let descendant = doc.resolve(&first);
    let Some(cid_font) = descendant.as_dict() else {
        return;
    };

    font.collection = character_collection(doc, cid_font);

    font.default_width = doc
        .resolve_key(cid_font, Name::DW)
        .as_number()
        .unwrap_or(1000.0);

    // 9.7.4.3: /W is [ c [w1 w2 ...] ] or [ cfirst clast w ], mixed freely.
    let w = doc.resolve_key(cid_font, Name::W);
    if let Some(items) = w.as_array() {
        let values: Vec<Arc<Object>> = items.iter().map(|o| doc.resolve(o)).collect();
        let mut stated = Stated::by(items.len());
        let mut i = 0usize;
        while i < values.len() {
            let Some(start) = values.get(i).and_then(|o| o.as_int()) else {
                break;
            };
            match values.get(i + 1).map(|o| o.as_ref()) {
                Some(Object::Array(list)) => {
                    if !stated.goes_through(list.len()) {
                        sink.warn(0, WarningKind::FontWidthsTruncated);
                        break;
                    }
                    for (k, item) in list.iter().enumerate() {
                        if let Some(width) = doc.resolve(item).as_number() {
                            let cid = start.saturating_add(k as i64);
                            stated.say(cid, cid, width);
                        }
                    }
                    i += 2;
                }
                Some(_) => {
                    let (Some(end), Some(width)) = (
                        values.get(i + 1).and_then(|o| o.as_int()),
                        values.get(i + 2).and_then(|o| o.as_number()),
                    ) else {
                        break;
                    };
                    stated.say(start, end, width);
                    // Three values, `c_first c_last w`, so the next entry
                    // starts at the fourth. `/W2`'s range form holds five, and
                    // each form is stepped by its own stride.
                    i += 3;
                }
                None => break,
            }
        }
        font.bytes_read += LISTED * stated.gone;
        font.cid_widths = stated.by_cid();
    }

    // 9.7.4.3 Table 116: /DW2 is [v_y w1_y] — the *y* of the position vector
    // and the vertical displacement, in that order. Its default is
    // [880 -1000], which is why a font that gives no vertical metrics at all
    // still has them: falling back to the horizontal advance is not one of
    // the options the spec offers.
    let dw2 = doc.resolve_key(cid_font, Name::DW2);
    if let Some(items) = dw2.as_array() {
        let at = |i: usize| {
            items
                .get(i)
                .map(|o| doc.resolve(o))
                .and_then(|o| o.as_number())
        };
        if let (Some(v_y), Some(w1_y)) = (at(0), at(1)) {
            font.default_vertical = (v_y, w1_y);
        }
    }

    // 9.7.4.3 Table 117: /W2 is [ c [w1y v1x v1y ...] ] or
    // [ cfirst clast w1y v1x v1y ], mixed freely — the same two shapes as /W,
    // but with **three** numbers per CID where /W has one. Reading it with
    // /W's stride does not fail; it silently assigns each CID the number
    // belonging to a third of the way into some later one's entry, and every
    // CID after the first entry gets metrics that are not its own.
    let w2 = doc.resolve_key(cid_font, Name::W2);
    if let Some(items) = w2.as_array() {
        let values: Vec<Arc<Object>> = items.iter().map(|o| doc.resolve(o)).collect();
        let mut stated = Stated::by(items.len());
        let mut i = 0usize;
        while i < values.len() {
            let Some(start) = values.get(i).and_then(|o| o.as_int()) else {
                break;
            };
            match values.get(i + 1).map(|o| o.as_ref()) {
                Some(Object::Array(list)) => {
                    if !stated.goes_through(list.len()) {
                        sink.warn(0, WarningKind::FontWidthsTruncated);
                        break;
                    }
                    // A trailing partial triple is not a fourth CID's metrics
                    // and cannot be guessed at, so `chunks_exact` drops it.
                    for (k, triple) in list.chunks_exact(3).enumerate() {
                        let at = |i: usize| {
                            triple
                                .get(i)
                                .map(|o| doc.resolve(o))
                                .and_then(|o| o.as_number())
                        };
                        let (Some(w1_y), Some(v_x), Some(v_y)) = (at(0), at(1), at(2)) else {
                            continue;
                        };
                        let cid = start.saturating_add(k as i64);
                        stated.say(cid, cid, (v_x, v_y, w1_y));
                    }
                    i += 2;
                }
                Some(_) => {
                    let at = |i: usize| values.get(i).and_then(|o| o.as_number());
                    let (Some(end), Some(w1_y), Some(v_x), Some(v_y)) = (
                        values.get(i + 1).and_then(|o| o.as_int()),
                        at(i + 2),
                        at(i + 3),
                        at(i + 4),
                    ) else {
                        break;
                    };
                    stated.say(start, end, (v_x, v_y, w1_y));
                    i += 5;
                }
                None => break,
            }
        }
        font.bytes_read += LISTED * stated.gone;
        font.cid_vertical = stated.by_cid();
    }

    // 9.7.4.2: /CIDToGIDMap is /Identity or a stream, and only a stream is an
    // indirect reference — the name form and an absent entry both mean the
    // identity, which is what `None` here stands for. A reference that does
    // not decode is the identity too: a font that draws its glyphs off by an
    // unknown permutation would be worse than one that draws them in order.
    if let Some(reference) = cid_font.get_ref(Name::CID_TO_GID_MAP) {
        if let Ok(mut bytes) = doc.stream_decoded(reference) {
            font.bytes_read += bytes.len();
            // The table is indexed by a CID and yields a two-byte glyph
            // index, so nothing past CID 65535 can ever be looked up. A
            // hostile stream is truncated rather than held whole.
            bytes.truncate((usize::from(u16::MAX) + 1) * 2);
            font.cid_to_gid = Some(bytes);
        }
    }

    if let Some(desc) = descriptor(doc, cid_font) {
        if let Some(flags) = doc.resolve_key(&desc, Name::FLAGS).as_int() {
            font.symbolic = flags & 0b100 != 0;
        }
        // 9.7.4: the descendant carries the descriptor, so this is the only
        // place a composite font's program can be found. `Font::program`
        // answers for either kind without the caller knowing which.
        font.program = embedded_program(&desc);
    }
}

/// A CIDFont's `/CIDSystemInfo` (9.7.3, Table 114): `/Registry` and
/// `/Ordering`, each a string or a name, and `/Supplement` where it is an
/// integer from zero up. A dictionary missing either of the first two, or
/// holding something else there, is no collection.
///
/// `cid_font` is the descendant dictionary, which is where 9.7.3 puts the
/// entry; [`Font::character_collection`] is this, read once with the font.
#[must_use]
pub fn character_collection<R: Resolve + ?Sized>(
    doc: &R,
    cid_font: &Dict,
) -> Option<CharacterCollection> {
    let info = doc.resolve_key(cid_font, doc.intern(b"CIDSystemInfo"));
    let info = info.as_dict()?;
    let text = |key: &[u8]| -> Option<String> {
        let value = doc.resolve_key(info, doc.intern(key));
        let bytes = match value.as_ref() {
            Object::String(string) => string.bytes.clone(),
            Object::Name(name) => doc.name_bytes(*name)?.to_vec(),
            _ => return None,
        };
        Some(String::from_utf8_lossy(&bytes).into_owned())
    };
    let registry = text(b"Registry")?;
    let ordering = text(b"Ordering")?;
    let supplement = doc
        .resolve_key(info, doc.intern(b"Supplement"))
        .as_int()
        .and_then(|value| u32::try_from(value).ok());
    Some(CharacterCollection {
        registry,
        ordering,
        supplement,
    })
}

fn descriptor<R: Resolve + ?Sized>(doc: &R, dict: &Dict) -> Option<Arc<Dict>> {
    let value = doc.resolve_key(dict, Name::FONT_DESCRIPTOR);
    value.as_dict().map(|d| Arc::new(d.clone()))
}

/// The one `/FontFile*` entry of a descriptor, as a reference (9.9 Table 126).
///
/// The order is `/FontFile2`, `/FontFile3`, `/FontFile`, and it is not
/// arbitrary: a descriptor may legally carry only one, so where a damaged file
/// carries two the sfnt is the one this engine can do the most with. A key
/// present with a null value is a key absent — `get_ref` answers `None` for
/// anything that is not an indirect reference, and a font program is always
/// one because it is a stream.
fn embedded_program(desc: &Dict) -> Option<EmbeddedProgram> {
    for (name, key) in [
        (Name::FONT_FILE2, ProgramKey::FontFile2),
        (Name::FONT_FILE3, ProgramKey::FontFile3),
        (Name::FONT_FILE, ProgramKey::FontFile),
    ] {
        if let Some(stream) = desc.get_ref(name) {
            return Some(EmbeddedProgram { stream, key });
        }
    }
    None
}

/// The font dictionaries in one resource dictionary, by resource name.
#[must_use]
pub fn from_resources(doc: &CosDocument, resources: &Dict) -> HashMap<Name, Arc<Font>> {
    from_resources_in(doc, resources)
}

/// [`from_resources`] through any view of the document, each font read by
/// [`read_in`]: a resource dictionary an editor holds names fonts the file
/// may not have, and through the editor they resolve.
#[must_use]
pub fn from_resources_in<R: Resolve + ?Sized>(
    doc: &R,
    resources: &Dict,
) -> HashMap<Name, Arc<Font>> {
    let mut out = HashMap::new();
    let value = doc.resolve_key(resources, Name::FONT);
    let Some(fonts) = value.as_dict() else {
        return out;
    };

    for (key, entry) in fonts.iter() {
        let resolved = doc.resolve(entry);
        if let Some(dict) = resolved.as_dict() {
            out.insert(*key, Arc::new(read_in(doc, dict)));
        }
    }
    out
}

/// Reads the font dictionary at `r`.
#[must_use]
pub fn at(doc: &CosDocument, r: ObjRef) -> Option<Font> {
    let object = doc.get(r).ok()?;
    let dict = object.as_dict()?;
    Some(read_in(doc, dict))
}
