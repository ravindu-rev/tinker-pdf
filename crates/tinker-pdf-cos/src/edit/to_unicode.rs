//! What a font says its codes stand for (9.10.3), added to.

use std::collections::{BTreeMap, BTreeSet};

use super::DocumentEditor;
use crate::build::to_unicode_cmap_over;
use crate::font::{self, FontKind};
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};
use crate::resolve::Resolve;
use crate::write::StreamData;

/// The most codes a `/ToUnicode` written here maps: every code of two bytes,
/// and as many as a font has glyphs.
const MAX_CODES: usize = 1 << 16;

/// The most UTF-16 units of text it holds between them.
const MAX_UNITS: usize = 1 << 20;

/// The most entries of the font's CMaps read to find what it states: what a
/// CMap whose ranges are out of order costs a code is every one of them.
const MAX_STEPS: u64 = 1 << 27;

/// What [`DocumentEditor::add_to_unicode`] did.
///
/// ```
/// # use std::collections::{BTreeMap, BTreeSet};
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     CosDocument, Dict, DocumentBuilder, DocumentEditor, Object, ToUnicodeAdded,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_base_font(b"F", b"Helvetica");
/// # builder.add_page(200.0, 100.0, |page| page.raw(b"BT /F 12 Tf 20 40 Td <0141> Tj ET"));
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # let font = editor.entry_at("/Root/Pages/Kids/0/Resources/Font/F")?;
/// # let font = font.as_objref().ok_or("no font")?;
/// # let named = vec![Object::Int(1), Object::Name(editor.intern(b"g1"))];
/// # let own = Dict::from_entries([(editor.intern(b"Differences"), Object::Array(named))]);
/// # editor.set_entry("/Root/Pages/Kids/0/Resources/Font/F/Encoding", Object::Dict(own))?;
/// // A font whose code 1 shows a glyph that is called `g1`, and code 65 an A.
/// let texts = [(1, "\u{2713}"), (65, "a"), (300, "\u{2713}")];
/// let texts = texts.map(|(code, text)| (code, text.to_string()));
/// let done = editor.add_to_unicode(font, &BTreeMap::from(texts))?;
/// let ToUnicodeAdded { added, undefined } = done;
/// assert_eq!(added, BTreeSet::from([1]), "what 65 is was known");
/// assert_eq!(undefined, BTreeSet::from([300]), "no code of this font is so large");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ToUnicodeAdded {
    /// The codes the font states a text of now and stated none of before.
    pub added: BTreeSet<u32>,
    /// The codes no codespace range of the font's encoding admits, which no
    /// entry of a CMap can name (9.7.6.2), and which are as they were.
    pub undefined: BTreeSet<u32>,
}

/// Why [`DocumentEditor::add_to_unicode`] wrote nothing.
///
/// ```
/// # use std::collections::BTreeMap;
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor, ToUnicodeError};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// let page = editor.page_ref(0).ok_or("no page")?;
/// let texts = BTreeMap::from([(1, "\u{2713}".to_string())]);
/// assert_eq!(editor.add_to_unicode(page, &texts), Err(ToUnicodeError::NotAFont));
/// assert!(!editor.is_dirty());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ToUnicodeError {
    /// The object is no font a content stream selects (9.5): it is no
    /// dictionary, or its `/Subtype` is not that of a simple font or of a
    /// Type 0 font. A composite font's descendant is one of these.
    ///
    /// Remedy: name the font's own object, not that of its descendant or of its
    /// program.
    NotAFont,
    /// The font is a composite one whose `/Encoding` is no CMap this build
    /// reads (9.7.5), so that which codes a string of it shows is not known,
    /// and neither is what a CMap over them would say.
    ///
    /// Remedy: none in the engine: what the font's strings show is not known.
    EncodingUnread,
    /// What the font would state is more than a `/ToUnicode` is written with:
    /// more than 65 536 codes, or a million UTF-16 units of text; or finding
    /// out what it states already is too dear.
    ///
    /// Remedy: none in the engine, which writes no larger map.
    TooLarge,
}

impl core::fmt::Display for ToUnicodeError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            ToUnicodeError::NotAFont => "the object is no font a content stream selects",
            ToUnicodeError::EncodingUnread => {
                "the composite font's /Encoding is no CMap that reads"
            }
            ToUnicodeError::TooLarge => "the font states too much for one /ToUnicode",
        })
    }
}

impl std::error::Error for ToUnicodeError {}

impl DocumentEditor {
    /// Has the font `font` state the text of the codes of `texts` it states
    /// none of, in its `/ToUnicode` (9.10.3).
    ///
    /// What the font states already stays: each text its `/ToUnicode` gives a
    /// code and, for a simple font, each its encoding gives one
    /// ([`crate::Font::stated_text`]), which is written into the `/ToUnicode`
    /// too, since a reader that finds one need look no further (9.10.2). A
    /// code of `texts` that has such a text keeps it, and one given no text is
    /// passed over. A control character is no text an encoding gives: Annex D
    /// names no glyph for its code.
    ///
    /// The CMap is a new stream, of the font's own: another font may name the
    /// one it had. Its codespace is the font's encoding's, as 9.10.3 asks.
    /// Nothing else of the font changes, and nothing at all where no code is
    /// added.
    ///
    /// A composite font under a predefined CMap other than the identity ones,
    /// or of a published character collection, has its codes' text from the
    /// collection's map (9.10.2), which this neither reads nor writes: a
    /// reader that finds a `/ToUnicode` need not ask for that text, so such a
    /// font is given every code the document shows through it, or none.
    ///
    /// A tick drawn with a font that says nothing of its glyphs is one that can be searched for:
    ///
    /// ```
    /// # use std::collections::BTreeMap;
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     font, CosDocument, Dict, DocumentBuilder, DocumentEditor, Object,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_base_font(b"F", b"Helvetica");
    /// # builder.add_page(200.0, 100.0, |page| page.raw(b"BT /F 12 Tf 20 40 Td <01> Tj ET"));
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// # let object = editor.entry_at("/Root/Pages/Kids/0/Resources/Font/F")?;
    /// # let object = object.as_objref().ok_or("no font")?;
    /// # let named = vec![Object::Int(1), Object::Name(editor.intern(b"g1"))];
    /// # let own = Dict::from_entries([(editor.intern(b"Differences"), Object::Array(named))]);
    /// # editor.set_entry("/Root/Pages/Kids/0/Resources/Font/F/Encoding", Object::Dict(own))?;
    /// editor.add_to_unicode(object, &BTreeMap::from([(1, "\u{2713}".to_string())]))?;
    /// let Some(Object::Dict(read)) = editor.get(object) else { return Err("no font".into()) };
    /// let read = font::read(&*editor.view()?, &read);
    /// assert_eq!(read.to_unicode_text(1).as_deref(), Some("\u{2713}"));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// [`ToUnicodeError`], and nothing is written.
    pub fn add_to_unicode(
        &mut self,
        font: ObjRef,
        texts: &BTreeMap<u32, String>,
    ) -> Result<ToUnicodeAdded, ToUnicodeError> {
        let _entry = self.enter("add_to_unicode");
        let (done, stream) = self.to_unicode_with(font, texts)?;
        if let (Some(stream), Some(Object::Dict(mut dict))) = (stream, self.get(font)) {
            let cmap = self.allocate();
            self.put_stream(cmap, stream);
            dict.insert(Name::TO_UNICODE, Object::Ref(cmap));
            self.put(font, Object::Dict(dict));
        }
        Ok(done)
    }

    /// What [`DocumentEditor::add_to_unicode`] writes, and nothing written: the
    /// stream the font is to name as its `/ToUnicode`, where any code is added.
    ///
    /// For a caller that works an edit out whole before it changes anything.
    ///
    /// # Errors
    ///
    /// [`ToUnicodeError`].
    #[doc(hidden)]
    pub fn to_unicode_with(
        &self,
        font: ObjRef,
        texts: &BTreeMap<u32, String>,
    ) -> Result<(ToUnicodeAdded, Option<StreamData>), ToUnicodeError> {
        let Some(Object::Dict(dict)) = self.get(font) else {
            return Err(ToUnicodeError::NotAFont);
        };
        let selected = Resolve::resolve_key(self, &dict, Name::SUBTYPE)
            .as_name()
            .and_then(|subtype| self.doc.name_bytes(subtype))
            .is_some_and(|subtype| {
                [&b"Type0"[..], b"Type1", b"MMType1", b"TrueType", b"Type3"]
                    .contains(&subtype.as_ref())
            });
        if !selected {
            return Err(ToUnicodeError::NotAFont);
        }

        let read = font::read_in(self, &dict);
        if read.kind() == FontKind::Type0 && !read.has_encoding_cmap() {
            return Err(ToUnicodeError::EncodingUnread);
        }
        let codespaces = read.codespaces();
        let mapped = match read.kind() {
            FontKind::Type0 => read.to_unicode_codes(MAX_CODES + 1),
            _ => (0..=0xFF).collect(),
        };
        // Each code is looked up in the CMaps, and tried in every codespace
        // range at each of the four lengths a code may have.
        let each = read.lookup_steps() + 4 * codespaces.len() as u64;
        let asked = mapped.len() + texts.len();
        if mapped.len() > MAX_CODES || each.saturating_mul(asked as u64) > MAX_STEPS {
            return Err(ToUnicodeError::TooLarge);
        }

        let mut stated: BTreeMap<u32, (u8, String)> = BTreeMap::new();
        for code in mapped {
            let encoded = || {
                let text = read.stated_text(code)?;
                (!text.chars().all(char::is_control)).then_some(text)
            };
            let text = read.to_unicode_text(code).or_else(encoded);
            // An entry for a code the font has no string of states nothing.
            if let (Some(bytes), Some(text)) = (read.code_width(code), text) {
                stated.insert(code, (bytes, text));
            }
        }
        let mut done = ToUnicodeAdded::default();
        for (&code, text) in texts {
            let Some(bytes) = read.code_width(code) else {
                done.undefined.insert(code);
                continue;
            };
            if !text.is_empty() && !stated.contains_key(&code) {
                stated.insert(code, (bytes, text.clone()));
                done.added.insert(code);
            }
        }
        let units: usize = stated
            .values()
            .map(|(_, text)| text.encode_utf16().count())
            .sum();
        if stated.len() > MAX_CODES || units > MAX_UNITS {
            return Err(ToUnicodeError::TooLarge);
        }

        let entries = stated
            .iter()
            .map(|(&code, (bytes, text))| (code, *bytes, text.as_str()));
        let data = to_unicode_cmap_over(&codespaces, entries).filter(|_| !done.added.is_empty());
        let stream = data.map(|data| StreamData {
            dict: Dict::new(),
            data,
        });
        Ok((done, stream))
    }
}
