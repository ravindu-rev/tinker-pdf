//! Interned names (7.3.5).
//!
//! A [`Name`] is a `u32` symbol, so the content interpreter's hot loop compares
//! integers instead of byte strings. The names every PDF uses are pre-interned
//! at fixed ids by [`NameTable::new`], which is what makes the [`Name`]
//! constants below usable as compile-time values.
//!
//! Names are byte strings. 7.3.5 says nothing about their encoding and real
//! files carry names that are not valid UTF-8, so nothing here ever assumes it.

use std::collections::HashMap;
use std::sync::{Arc, RwLock};

/// An interned name, valid only against the [`NameTable`] that produced it.
///
/// Two names are one where their numbers are, and the table has the bytes of each. The
/// names that every file has are constants here, the same in every table:
///
/// ```
/// use tinker_pdf_cos::{Name, NameTable};
///
/// let names = NameTable::new();
/// let ink = names.intern(b"Reflex Blue");
/// assert_eq!(names.intern(b"Reflex Blue"), ink);
/// assert_eq!(names.bytes(ink).as_deref(), Some(&b"Reflex Blue"[..]));
///
/// assert_eq!(names.intern(b"Type"), Name::TYPE);
/// assert!(Name::TYPE.is_preinterned() && !ink.is_preinterned());
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Name(u32);

impl Name {
    /// The raw symbol id. Only meaningful to the table that issued it.
    ///
    /// A table's names are numbered from zero, so a set of them can be a list of marks, one
    /// for each:
    ///
    /// ```
    /// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, Name, ObjRef};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let doc = CosDocument::open(builder.finish())?;
    /// let mut is_used = vec![false; doc.names_table().len()];
    /// for num in 1..=doc.max_object_number() {
    ///     let object = doc.get(ObjRef::new(num, 0))?;
    ///     for (key, _) in object.as_dict().into_iter().flatten() {
    ///         is_used[key.id() as usize] = true;
    ///     }
    /// }
    /// assert!(is_used[Name::MEDIA_BOX.id() as usize]);
    /// assert!(!is_used[Name::ENCRYPT.id() as usize]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn id(self) -> u32 {
        self.0
    }

    /// Whether this is one of [`NAMES`], which every table holds at the id
    /// its constant names: a name a reader that looked it up by its bytes
    /// could have taken as a constant. What a counted lookup asks
    /// (`docs/design/performance.md`, P-02).
    pub fn is_preinterned(self) -> bool {
        usize::try_from(self.0).is_ok_and(|id| id < NAMES.len())
    }
}

/// The names pre-interned by every [`NameTable`], in id order.
///
/// The [`Name`] constants below are the indices into this list; the two are
/// kept in step by `preinterned_ids_match_constants`. Besides the file
/// structure's own keys, they are every key a page of text's interpretation
/// looks up at a glyph or an operator — the resource subdictionaries,
/// `/Subtype` and a Type 3 font's — and every key reading a font looks up, so
/// that none of those lookups goes through the table's lock and hash.
pub const NAMES: &[&[u8]] = &[
    b"Type",
    b"Pages",
    b"Kids",
    b"Count",
    b"Parent",
    b"Length",
    b"Filter",
    b"DecodeParms",
    b"Root",
    b"Info",
    b"Size",
    b"Prev",
    b"XRefStm",
    b"W",
    b"Index",
    b"First",
    b"N",
    b"Encrypt",
    b"ID",
    b"MediaBox",
    b"Contents",
    b"Resources",
    b"Font",
    b"XObject",
    b"ColorSpace",
    b"ExtGState",
    b"Pattern",
    b"Shading",
    b"Properties",
    b"Subtype",
    b"BaseFont",
    b"Encoding",
    b"BaseEncoding",
    b"Differences",
    b"FirstChar",
    b"Widths",
    b"ToUnicode",
    b"FontDescriptor",
    b"MissingWidth",
    b"Flags",
    b"FontFile",
    b"FontFile2",
    b"FontFile3",
    b"DescendantFonts",
    b"DW",
    b"DW2",
    b"W2",
    b"CIDToGIDMap",
    b"UseCMap",
    b"CharProcs",
    b"FontMatrix",
];

impl Name {
    /// `/Type`
    pub const TYPE: Name = Name(0);
    /// `/Pages`
    pub const PAGES: Name = Name(1);
    /// `/Kids`
    ///
    /// From the root of the page tree down to the first page:
    ///
    /// ```
    /// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, Name};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let doc = CosDocument::open(builder.finish())?;
    /// let catalog = doc.catalog().ok_or("no catalog")?;
    /// let mut node = doc.resolve_key(&catalog, Name::PAGES);
    /// let pages = node.as_dict().and_then(|tree| tree.get_int(Name::COUNT));
    /// assert_eq!(pages, Some(2));
    ///
    /// while let Some(kids) = node.as_dict().and_then(|node| node.get_array(Name::KIDS)) {
    ///     node = doc.resolve(kids.first().ok_or("a node without a page")?);
    /// }
    /// let kind = node.as_dict().and_then(|page| page.get_name(Name::TYPE));
    /// assert_eq!(kind, Some(doc.intern(b"Page")));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub const KIDS: Name = Name(2);
    /// `/Count`
    pub const COUNT: Name = Name(3);
    /// `/Parent`
    pub const PARENT: Name = Name(4);
    /// `/Length`
    pub const LENGTH: Name = Name(5);
    /// `/Filter`
    ///
    /// How a page's content is stored, and what that saves:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     pages, CosDocument, DocumentBuilder, DocumentEditor, Name, WriteOptions,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |page| page.raw(&b"0 0 10 10 re f\n".repeat(20)));
    /// # let editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// let options = WriteOptions { compress: true, ..WriteOptions::default() };
    /// let doc = CosDocument::open(editor.save(&options))?;
    /// let page = pages::at(&doc, 0).ok_or("no page")?;
    /// let content = *pages::contents(&doc, &page).first().ok_or("an empty page")?;
    ///
    /// let stream = doc.get(content)?;
    /// let dict = stream.as_dict().ok_or("no stream")?;
    /// assert_eq!(dict.get_name(Name::FILTER), Some(doc.intern(b"FlateDecode")));
    /// assert!(!dict.contains_key(Name::DECODE_PARMS), "it has no predictor");
    /// let stored = dict.get_int(Name::LENGTH).ok_or("no length")?;
    /// assert!(stored < 50 && doc.stream_decoded(content)?.len() > 300);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub const FILTER: Name = Name(6);
    /// `/DecodeParms`
    pub const DECODE_PARMS: Name = Name(7);
    /// `/Root`
    pub const ROOT: Name = Name(8);
    /// `/Info`
    pub const INFO: Name = Name(9);
    /// `/Size`
    pub const SIZE: Name = Name(10);
    /// `/Prev`
    ///
    /// What of a trailer goes into another file with the document: all but where in this one
    /// its tables are, and how many objects they have.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, Dict, DocumentBuilder, DocumentEditor, Name};
    /// # use tinker_pdf_cos::{WriteMode, WriteOptions};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.set_info(b"Title", "Report");
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// # editor.rotate_page(0, 90);
    /// # let update = WriteOptions { mode: WriteMode::Incremental, ..WriteOptions::default() };
    /// # let doc = CosDocument::open(editor.save(&update))?;
    /// let of_this_file = [Name::SIZE, Name::PREV, Name::XREF_STM];
    /// let trailer = doc.trailer();
    /// assert!(trailer.contains_key(Name::PREV), "the file was updated");
    ///
    /// let entries = trailer.iter().filter(|(key, _)| !of_this_file.contains(key));
    /// let kept: Dict = entries.cloned().collect();
    /// let keys: Vec<Name> = kept.iter().map(|(key, _)| *key).collect();
    /// assert_eq!(keys, [Name::ROOT, Name::INFO, Name::ID]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub const PREV: Name = Name(11);
    /// `/XRefStm`
    pub const XREF_STM: Name = Name(12);
    /// `/W`
    ///
    /// The columns of a table that is a stream (7.5.8.2): how many bytes each takes, and which
    /// objects have a row.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     CosDocument, DocumentBuilder, DocumentEditor, Name, Object, WriteOptions,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// let options = WriteOptions { object_streams: true, ..WriteOptions::default() };
    /// let doc = CosDocument::open(editor.save(&options))?;
    /// let table = doc.trailer(); // The dictionary of the stream, in a file that has one.
    ///
    /// let sum = |key| -> Option<i64> {
    ///     Some(table.get_array(key)?.iter().filter_map(Object::as_int).sum())
    /// };
    /// let row = sum(Name::W).ok_or("a table of text")?;
    /// let rows = sum(Name::INDEX).or(table.get_int(Name::SIZE)).ok_or("no size")?;
    /// assert_eq!(table.get_int(Name::LENGTH), Some(row * rows));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub const W: Name = Name(13);
    /// `/Index`
    pub const INDEX: Name = Name(14);
    /// `/First`
    ///
    /// The first of a document's bookmarks, and how many are shown when it opens:
    ///
    /// ```
    /// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, Name, OutlineEntry};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let entry = |title: &str| OutlineEntry { title: title.into(), ..OutlineEntry::default() };
    /// # builder.set_outline(vec![entry("Scope"), entry("Terms")]);
    /// # let doc = CosDocument::open(builder.finish())?;
    /// let catalog = doc.catalog().ok_or("no catalog")?;
    /// let outline = doc.resolve_key(&catalog, doc.intern(b"Outlines"));
    /// let outline = outline.as_dict().ok_or("no bookmarks")?;
    /// assert_eq!(outline.get_int(Name::COUNT), Some(2));
    ///
    /// let first = doc.resolve_key(outline, Name::FIRST);
    /// let title = first.as_dict().and_then(|item| item.get_string(doc.intern(b"Title")));
    /// assert_eq!(title.map(|title| &title.bytes[..]), Some(&b"Scope"[..]));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub const FIRST: Name = Name(15);
    /// `/N`
    ///
    /// How many channels the profile of a page's colour space has:
    ///
    /// ```
    /// # use tinker_pdf_cos::{pages, CosDocument, DocumentBuilder, Name};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_icc_color_space(b"Press", b"a profile", 4);
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let doc = CosDocument::open(builder.finish())?;
    /// # let page = pages::at(&doc, 0).ok_or("no page")?;
    /// # let resources = page.resources.as_deref().ok_or("no resources")?;
    /// let spaces = resources.get_dict(Name::COLOR_SPACE).ok_or("no colour spaces")?;
    /// let space = doc.resolve_key(spaces, doc.intern(b"Press"));
    /// let profile = space.as_array().and_then(|space| space.get(1)).ok_or("no profile")?;
    /// let profile = doc.resolve(profile);
    /// assert_eq!(profile.as_dict().and_then(|dict| dict.get_int(Name::N)), Some(4));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub const N: Name = Name(16);
    /// `/Encrypt`
    ///
    /// Whether anybody needs a password for a file:
    ///
    /// ```
    /// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, Name};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let plain = builder.finish();
    /// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/encrypted-aes256.pdf");
    /// # let sealed = std::fs::read(path)?;
    /// let is_sealed = |file: &CosDocument| file.trailer().contains_key(Name::ENCRYPT);
    /// assert!(!is_sealed(&CosDocument::open(plain)?));
    /// assert!(is_sealed(&CosDocument::open(sealed)?));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub const ENCRYPT: Name = Name(17);
    /// `/ID`
    pub const ID: Name = Name(18);
    /// `/MediaBox`
    ///
    /// A page that has no box of its own has the one of the node it is under (7.7.3.4):
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{pages, CosDocument, DocumentBuilder, DocumentEditor, Name, Object};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// # let sides = editor.remove_entry("/Root/Pages/Kids/0/MediaBox")?;
    /// # editor.set_entry("/Root/Pages/MediaBox", sides)?;
    /// # let doc = editor.view()?;
    /// # let page = pages::references(&doc)[0];
    /// let mut node = doc.get(page)?;
    /// let sides = loop {
    ///     let dict = node.as_dict().ok_or("no page")?;
    ///     if let Some(sides) = dict.get_array(Name::MEDIA_BOX) {
    ///         break sides.to_vec();
    ///     }
    ///     node = doc.resolve_key(dict, Name::PARENT);
    /// };
    /// assert_eq!(sides, [0, 0, 200, 100].map(Object::Int));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub const MEDIA_BOX: Name = Name(19);
    /// `/Contents`
    ///
    /// How many streams a page's content is in, which is one or a list of them (7.7.3.3), here
    /// before the page has a stamp and after:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     pages, CosDocument, Dict, DocumentBuilder, DocumentEditor, FormXObject,
    /// # };
    /// # use tinker_pdf_cos::{Name, StampPlacement};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |page| page.raw(b"0 0 100 50 re f"));
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// # let bbox = [0.0, 0.0, 9.0, 9.0];
    /// # let form = FormXObject { bbox, matrix: None, group: None, content: b"0 0 9 9 re f" };
    /// # let form = editor.add_form(&form, Dict::new()).ok_or("no form")?;
    /// let count = |file: &CosDocument| -> Option<usize> {
    ///     let page = file.get(*pages::references(file).first()?).ok()?;
    ///     let contents = file.resolve_key(page.as_dict()?, Name::CONTENTS);
    ///     Some(contents.as_array().map_or(1, |streams| streams.len()))
    /// };
    /// let plain = editor.view()?;
    /// editor.stamp(0, form, StampPlacement::Over);
    /// let stamped = editor.view()?;
    /// assert_eq!((count(&plain), count(&stamped)), (Some(1), Some(2)));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub const CONTENTS: Name = Name(20);
    /// `/Resources`
    ///
    /// How many things of each kind a page draws with:
    ///
    /// ```
    /// # use tinker_pdf_cos::{
    /// #     pages, BlendMode, CosDocument, Dict, DocumentBuilder, ExtGState, ImageData, Name,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_base_font(b"F1", b"Helvetica");
    /// # builder.add_base_font(b"F2", b"Times-Roman");
    /// # builder.add_image(b"I", &ImageData::Gray8 { width: 1, height: 1, data: &[0] });
    /// # let multiply =
    /// #     ExtGState { blend_mode: Some(BlendMode::Multiply), ..ExtGState::default() };
    /// # builder.add_ext_gstate(b"Multiply", &multiply);
    /// # let layer = builder.add_layer("Notes", true).ok_or("no layer")?;
    /// # builder.add_page(200.0, 100.0, |page| {
    /// #     page.optional(layer, |page| page.image(b"I", 0.0, 0.0, 9.0, 9.0));
    /// # });
    /// # let doc = CosDocument::open(builder.finish())?;
    /// # let page = doc.get(pages::references(&doc)[0])?;
    /// # let page = page.as_dict().ok_or("no page")?;
    /// let resources = doc.resolve_key(page, Name::RESOURCES);
    /// let resources = resources.as_dict().ok_or("a page that draws nothing")?;
    /// let count = |kind| doc.resolve_key(resources, kind).as_dict().map_or(0, Dict::len);
    ///
    /// assert_eq!((count(Name::FONT), count(Name::XOBJECT)), (2, 1));
    /// assert_eq!((count(Name::COLOR_SPACE), count(Name::EXT_G_STATE)), (0, 1));
    /// assert_eq!((count(Name::PATTERN), count(Name::SHADING)), (0, 0));
    /// assert_eq!(count(Name::PROPERTIES), 1, "its layer");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub const RESOURCES: Name = Name(21);
    /// `/Font`
    pub const FONT: Name = Name(22);
    /// `/XObject`
    pub const XOBJECT: Name = Name(23);
    /// `/ColorSpace`
    pub const COLOR_SPACE: Name = Name(24);
    /// `/ExtGState`
    pub const EXT_G_STATE: Name = Name(25);
    /// `/Pattern`
    pub const PATTERN: Name = Name(26);
    /// `/Shading`
    pub const SHADING: Name = Name(27);
    /// `/Properties`
    pub const PROPERTIES: Name = Name(28);
    /// `/Subtype`
    pub const SUBTYPE: Name = Name(29);
    /// `/BaseFont`
    pub const BASE_FONT: Name = Name(30);
    /// `/Encoding`
    pub const ENCODING: Name = Name(31);
    /// `/BaseEncoding`
    pub const BASE_ENCODING: Name = Name(32);
    /// `/Differences`
    ///
    /// An encoding that is a known one but for a code, in the dictionary of a font:
    ///
    /// ```
    /// # use tinker_pdf_cos::{font, CosDocument, Dict, DocumentBuilder, Name, Object};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let doc = CosDocument::open(builder.finish())?;
    /// let name = |bytes: &[u8]| Object::Name(doc.intern(bytes));
    /// let encoding = Dict::from_entries([
    ///     (Name::BASE_ENCODING, name(b"WinAnsiEncoding")),
    ///     (Name::DIFFERENCES, Object::Array(vec![Object::Int(1), name(b"alpha")])),
    /// ]);
    /// let font = Dict::from_entries([
    ///     (Name::SUBTYPE, name(b"Type1")),
    ///     (Name::BASE_FONT, name(b"Helvetica")),
    ///     (Name::ENCODING, Object::Dict(encoding)),
    /// ]);
    /// let font = font::read(&doc, &font);
    /// assert_eq!((font.text_of(1), font.text_of(0x80)), ("α".to_string(), "€".to_string()));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub const DIFFERENCES: Name = Name(33);
    /// `/FirstChar`
    pub const FIRST_CHAR: Name = Name(34);
    /// `/Widths`
    ///
    /// The advance of a code, as the dictionary of a simple font has it (9.6.2): out of its
    /// list, and past the ends of that what the descriptor says of every other code.
    ///
    /// ```
    /// # use tinker_pdf_cos::{Dict, Name, Object};
    /// # let descriptor = Dict::from_entries([(Name::MISSING_WIDTH, Object::Int(250))]);
    /// # let font = Dict::from_entries([
    /// #     (Name::FIRST_CHAR, Object::Int(65)),
    /// #     (Name::WIDTHS, Object::Array(vec![Object::Int(722), Object::Int(667)])),
    /// #     (Name::FONT_DESCRIPTOR, Object::Dict(descriptor)),
    /// # ]);
    /// let width = |code: i64| -> Option<f64> {
    ///     let place = usize::try_from(code - font.get_int(Name::FIRST_CHAR)?).ok();
    ///     let listed =
    ///         place.and_then(|place| font.get_array(Name::WIDTHS)?.get(place)?.as_number());
    ///     listed.or(font.get_dict(Name::FONT_DESCRIPTOR)?.get_number(Name::MISSING_WIDTH))
    /// };
    /// assert_eq!((width(66), width(67)), (Some(667.0), Some(250.0)));
    /// ```
    pub const WIDTHS: Name = Name(35);
    /// `/ToUnicode`
    pub const TO_UNICODE: Name = Name(36);
    /// `/FontDescriptor`
    pub const FONT_DESCRIPTOR: Name = Name(37);
    /// `/MissingWidth`
    pub const MISSING_WIDTH: Name = Name(38);
    /// `/Flags`
    ///
    /// Whether a font is a serif one, the second of the descriptor's flags (9.8.2):
    ///
    /// ```
    /// # use tinker_pdf_cos::{Dict, Name, Object};
    /// # let descriptor = Dict::from_entries([(Name::FLAGS, Object::Int(34))]);
    /// let flags = descriptor.get_int(Name::FLAGS).unwrap_or_default();
    /// assert!(flags & (1 << 1) != 0);
    /// ```
    pub const FLAGS: Name = Name(39);
    /// `/FontFile`
    ///
    /// The fonts of a page that come without their program, and that a reader needs one of its
    /// own for:
    ///
    /// ```
    /// # use tinker_pdf_cos::{pages, CosDocument, DocumentBuilder, Name};
    /// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
    /// # let program = std::fs::read(path)?;
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_embedded_font(b"F1", b"TwoColours", &program);
    /// # builder.add_base_font(b"F2", b"Helvetica");
    /// # builder.add_page(200.0, 100.0, |page| page.text(b"F1", 12.0, 20.0, 40.0, "A"));
    /// # let doc = CosDocument::open(builder.finish())?;
    /// # let page = pages::at(&doc, 0).ok_or("no page")?;
    /// # let resources = page.resources.as_deref().ok_or("no resources")?;
    /// let programs = [Name::FONT_FILE, Name::FONT_FILE2, Name::FONT_FILE3];
    /// let mut missing = Vec::new();
    /// for (_, font) in resources.get_dict(Name::FONT).ok_or("no fonts")? {
    ///     let font = doc.resolve(font);
    ///     let font = font.as_dict().ok_or("no font")?;
    ///     let descriptor = doc.resolve_key(font, Name::FONT_DESCRIPTOR);
    ///     let is_there =
    ///         |key: &Name| descriptor.as_dict().is_some_and(|dict| dict.contains_key(*key));
    ///     if !programs.iter().any(is_there) {
    ///         missing.push(font.get_name(Name::BASE_FONT));
    ///     }
    /// }
    /// assert_eq!(missing, [Some(doc.intern(b"Helvetica"))]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub const FONT_FILE: Name = Name(40);
    /// `/FontFile2`
    pub const FONT_FILE2: Name = Name(41);
    /// `/FontFile3`
    pub const FONT_FILE3: Name = Name(42);
    /// `/DescendantFonts`
    ///
    /// The dictionary of a font of two bytes a code that is written downwards, with an advance
    /// across and one down of its own for a glyph, and those of the rest (9.7.4.3):
    ///
    /// ```
    /// # use tinker_pdf_cos::{font, CosDocument, Dict, DocumentBuilder, Name, Object};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let doc = CosDocument::open(builder.finish())?;
    /// # let name = |bytes: &[u8]| Object::Name(doc.intern(bytes));
    /// let list =
    ///     |numbers: &[i64]| Object::Array(numbers.iter().copied().map(Object::Int).collect());
    /// let glyphs = Dict::from_entries([
    ///     (Name::SUBTYPE, name(b"CIDFontType2")),
    ///     (Name::CID_TO_GID_MAP, name(b"Identity")),
    ///     (Name::DW, Object::Int(1000)),
    ///     (Name::W, Object::Array(vec![Object::Int(7), list(&[500])])),
    ///     (Name::DW2, list(&[880, -1000])),
    ///     (Name::W2, Object::Array(vec![Object::Int(7), list(&[-600, 250, 700])])),
    /// ]);
    /// let font = Dict::from_entries([
    ///     (Name::SUBTYPE, name(b"Type0")),
    ///     (Name::ENCODING, name(b"Identity-V")),
    ///     (Name::DESCENDANT_FONTS, Object::Array(vec![Object::Dict(glyphs)])),
    /// ]);
    /// let font = font::read(&doc, &font);
    /// assert_eq!((font.width_of(7).0, font.width_of(8).0), (500.0, 1000.0));
    /// assert_eq!(font.vertical_metrics(7), (250.0, 700.0, -600.0));
    /// assert_eq!(font.vertical_metrics(8), (500.0, 880.0, -1000.0));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub const DESCENDANT_FONTS: Name = Name(43);
    /// `/DW`
    pub const DW: Name = Name(44);
    /// `/DW2`
    pub const DW2: Name = Name(45);
    /// `/W2`
    pub const W2: Name = Name(46);
    /// `/CIDToGIDMap`
    pub const CID_TO_GID_MAP: Name = Name(47);
    /// `/UseCMap`
    ///
    /// A CMap that has one code of its own, and every other from a known one (9.7.5.3), beside
    /// one that says what the code reads as:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::StreamData;
    /// # use tinker_pdf_cos::{
    /// #     font, CosDocument, Dict, DocumentBuilder, DocumentEditor, Name, Object,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// # let mut font =
    /// #     Dict::from_entries([(Name::SUBTYPE, Object::Name(editor.intern(b"Type0")))]);
    /// let identity = Object::Name(editor.intern(b"Identity-H"));
    /// let encoding = StreamData {
    ///     dict: Dict::from_entries([(Name::USE_CMAP, identity)]),
    ///     data: b"1 begincidchar <0041> 900 endcidchar".to_vec(),
    /// };
    /// let texts = StreamData {
    ///     dict: Dict::new(),
    ///     data: b"1 beginbfchar <0041> <00DF> endbfchar".to_vec(),
    /// };
    /// for (key, stream) in [(Name::ENCODING, encoding), (Name::TO_UNICODE, texts)] {
    ///     let r = editor.allocate();
    ///     editor.put_stream(r, stream);
    ///     font.insert(key, Object::Ref(r));
    /// }
    /// let font = font::read_in(&editor, &font);
    /// assert_eq!((font.cid_of(0x41), font.cid_of(0x42)), (900, 0x42));
    /// assert_eq!(font.text_of(0x41), "ß");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub const USE_CMAP: Name = Name(48);
    /// `/CharProcs`
    ///
    /// A font of one glyph, a square that operators draw (9.6.5), as an editor puts it into a
    /// document:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     font, CosDocument, Dict, DocumentBuilder, DocumentEditor, FontKind,
    /// # };
    /// # use tinker_pdf_cos::{Name, Object, StreamData};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// let glyph = editor.allocate();
    /// let data = b"750 0 0 0 750 750 d1 0 0 750 750 re f".to_vec();
    /// editor.put_stream(glyph, StreamData { dict: Dict::new(), data });
    ///
    /// let square = editor.intern(b"square");
    /// let matrix = [0.001, 0.0, 0.0, 0.001, 0.0, 0.0].map(Object::Real).to_vec();
    /// let codes = Object::Array(vec![Object::Int(97), Object::Name(square)]);
    /// let font = Dict::from_entries([
    ///     (Name::SUBTYPE, Object::Name(editor.intern(b"Type3"))),
    ///     (Name::FONT_MATRIX, Object::Array(matrix)),
    ///     (Name::CHAR_PROCS, Object::Dict(Dict::from_entries([(square, Object::Ref(glyph))]))),
    ///     (Name::ENCODING, Object::Dict(Dict::from_entries([(Name::DIFFERENCES, codes)]))),
    ///     (Name::FIRST_CHAR, Object::Int(97)),
    ///     (Name::WIDTHS, Object::Array(vec![Object::Int(750)])),
    /// ]);
    /// let font = font::read_in(&editor, &font);
    /// assert_eq!((font.kind(), font.glyph_name(97)), (FontKind::Type3, Some("square")));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub const CHAR_PROCS: Name = Name(49);
    /// `/FontMatrix`
    pub const FONT_MATRIX: Name = Name(50);
}

#[derive(Default)]
struct Interner {
    bytes: Vec<Arc<[u8]>>,
    ids: HashMap<Arc<[u8]>, u32>,
}

/// The per-document symbol table.
///
/// Interior-mutable and `Sync`: object loading interns from many threads at
/// once, and a `&self` API keeps the store's parse path lock-free above this
/// point. Lookups take a read lock and only a first sighting takes the write
/// lock.
pub struct NameTable {
    inner: RwLock<Interner>,
}

impl Default for NameTable {
    fn default() -> NameTable {
        NameTable::new()
    }
}

impl NameTable {
    /// A table with [`NAMES`] already interned at their constant ids.
    pub fn new() -> NameTable {
        let mut interner = Interner {
            bytes: Vec::with_capacity(NAMES.len()),
            ids: HashMap::with_capacity(NAMES.len()),
        };
        for bytes in NAMES {
            let key: Arc<[u8]> = Arc::from(*bytes);
            // Length is bounded by NAMES, which is far below u32::MAX.
            let id = interner.bytes.len() as u32;
            interner.bytes.push(Arc::clone(&key));
            interner.ids.insert(key, id);
        }
        NameTable {
            inner: RwLock::new(interner),
        }
    }

    /// The symbol for `bytes`, interning it if this is its first sighting.
    ///
    /// Names are compared as raw bytes: `/Lime#20Green` and `/Lime Green`
    /// cannot both occur, but a name and its `#`-escaped spelling decode to the
    /// same bytes and therefore to the same symbol.
    pub fn intern(&self, bytes: &[u8]) -> Name {
        if let Some(name) = self.lookup(bytes) {
            return name;
        }
        let mut inner = self.write();
        // Re-check: another thread may have interned it between the two locks.
        if let Some(id) = inner.ids.get(bytes) {
            return Name(*id);
        }
        // A table needing more than u32::MAX ids needs 4 G distinct names in
        // one document; no buffer holds them. Saturate rather than wrap.
        let Ok(id) = u32::try_from(inner.bytes.len()) else {
            return Name(u32::MAX);
        };
        let key: Arc<[u8]> = Arc::from(bytes);
        inner.bytes.push(Arc::clone(&key));
        inner.ids.insert(key, id);
        Name(id)
    }

    /// The symbol for `bytes` if it has been interned, without interning it.
    pub fn lookup(&self, bytes: &[u8]) -> Option<Name> {
        self.read().ids.get(bytes).copied().map(Name)
    }

    /// The bytes behind a symbol, or `None` if it came from another table.
    pub fn bytes(&self, name: Name) -> Option<Arc<[u8]>> {
        self.read().bytes.get(name.0 as usize).cloned()
    }

    /// How many distinct names are interned.
    pub fn len(&self) -> usize {
        self.read().bytes.len()
    }

    /// Always false: [`NAMES`] is interned at construction.
    pub fn is_empty(&self) -> bool {
        self.read().bytes.is_empty()
    }

    // Nothing in this module can panic while holding either lock, so poisoning
    // is unreachable; recovering the guard rather than unwrapping keeps that
    // true even if it ever stops being.
    fn read(&self) -> std::sync::RwLockReadGuard<'_, Interner> {
        self.inner.read().unwrap_or_else(|e| e.into_inner())
    }

    fn write(&self) -> std::sync::RwLockWriteGuard<'_, Interner> {
        self.inner.write().unwrap_or_else(|e| e.into_inner())
    }
}

impl std::fmt::Debug for NameTable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NameTable")
            .field("len", &self.len())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preinterned_ids_match_constants() {
        let table = NameTable::new();
        let consts = [
            (Name::TYPE, &b"Type"[..]),
            (Name::PAGES, b"Pages"),
            (Name::KIDS, b"Kids"),
            (Name::COUNT, b"Count"),
            (Name::PARENT, b"Parent"),
            (Name::LENGTH, b"Length"),
            (Name::FILTER, b"Filter"),
            (Name::DECODE_PARMS, b"DecodeParms"),
            (Name::ROOT, b"Root"),
            (Name::INFO, b"Info"),
            (Name::SIZE, b"Size"),
            (Name::PREV, b"Prev"),
            (Name::XREF_STM, b"XRefStm"),
            (Name::W, b"W"),
            (Name::INDEX, b"Index"),
            (Name::FIRST, b"First"),
            (Name::N, b"N"),
            (Name::ENCRYPT, b"Encrypt"),
            (Name::ID, b"ID"),
            (Name::MEDIA_BOX, b"MediaBox"),
            (Name::CONTENTS, b"Contents"),
            (Name::RESOURCES, b"Resources"),
            (Name::FONT, b"Font"),
            (Name::XOBJECT, b"XObject"),
            (Name::COLOR_SPACE, b"ColorSpace"),
            (Name::EXT_G_STATE, b"ExtGState"),
            (Name::PATTERN, b"Pattern"),
            (Name::SHADING, b"Shading"),
            (Name::PROPERTIES, b"Properties"),
            (Name::SUBTYPE, b"Subtype"),
            (Name::BASE_FONT, b"BaseFont"),
            (Name::ENCODING, b"Encoding"),
            (Name::BASE_ENCODING, b"BaseEncoding"),
            (Name::DIFFERENCES, b"Differences"),
            (Name::FIRST_CHAR, b"FirstChar"),
            (Name::WIDTHS, b"Widths"),
            (Name::TO_UNICODE, b"ToUnicode"),
            (Name::FONT_DESCRIPTOR, b"FontDescriptor"),
            (Name::MISSING_WIDTH, b"MissingWidth"),
            (Name::FLAGS, b"Flags"),
            (Name::FONT_FILE, b"FontFile"),
            (Name::FONT_FILE2, b"FontFile2"),
            (Name::FONT_FILE3, b"FontFile3"),
            (Name::DESCENDANT_FONTS, b"DescendantFonts"),
            (Name::DW, b"DW"),
            (Name::DW2, b"DW2"),
            (Name::W2, b"W2"),
            (Name::CID_TO_GID_MAP, b"CIDToGIDMap"),
            (Name::USE_CMAP, b"UseCMap"),
            (Name::CHAR_PROCS, b"CharProcs"),
            (Name::FONT_MATRIX, b"FontMatrix"),
        ];
        assert_eq!(consts.len(), NAMES.len());
        assert_eq!(table.len(), NAMES.len());
        for (name, bytes) in consts {
            assert_eq!(
                table.intern(bytes),
                name,
                "{:?}",
                core::str::from_utf8(bytes)
            );
            assert_eq!(table.bytes(name).as_deref(), Some(bytes));
        }
        assert_eq!(table.len(), NAMES.len());
    }

    #[test]
    fn interning_is_stable_and_reversible() {
        let table = NameTable::new();
        let a = table.intern(b"CustomThing");
        let b = table.intern(b"CustomThing");
        let c = table.intern(b"OtherThing");
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert_eq!(table.bytes(a).as_deref(), Some(&b"CustomThing"[..]));
        assert_eq!(table.len(), NAMES.len() + 2);
    }

    #[test]
    fn names_are_byte_strings_not_utf8() {
        let table = NameTable::new();
        let raw = table.intern(&[0xff, 0xfe, 0x00, 0x41]);
        assert_eq!(
            table.bytes(raw).as_deref(),
            Some(&[0xff, 0xfe, 0x00, 0x41][..])
        );
    }

    #[test]
    fn empty_name_is_a_name() {
        let table = NameTable::new();
        let empty = table.intern(b"");
        assert_eq!(table.bytes(empty).as_deref(), Some(&b""[..]));
        assert_ne!(empty, Name::TYPE);
    }

    #[test]
    fn lookup_does_not_intern() {
        let table = NameTable::new();
        assert_eq!(table.lookup(b"NeverSeen"), None);
        assert_eq!(table.len(), NAMES.len());
        assert_eq!(table.lookup(b"Type"), Some(Name::TYPE));
    }

    /// Every pre-interned name answers yes, the first and the last of them
    /// among them, and the first name a document interns after them no.
    #[test]
    fn a_name_knows_whether_it_is_preinterned() {
        let table = NameTable::new();
        for bytes in NAMES {
            assert!(table.intern(bytes).is_preinterned(), "{bytes:?}");
        }
        assert!(Name::TYPE.is_preinterned());
        assert!(Name::FONT_MATRIX.is_preinterned());
        let later = table.intern(b"F0");
        assert_eq!(later.id() as usize, NAMES.len());
        assert!(!later.is_preinterned());
        assert!(!Name(u32::MAX).is_preinterned());
    }

    #[test]
    fn unknown_symbol_has_no_bytes() {
        let table = NameTable::new();
        let other = NameTable::new();
        let only_in_other = other.intern(b"Elsewhere");
        assert_eq!(table.bytes(only_in_other), None);
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn interning_is_thread_safe() {
        let table = Arc::new(NameTable::new());
        let mut handles = Vec::new();
        for _ in 0..8 {
            let table = Arc::clone(&table);
            handles.push(std::thread::spawn(move || {
                let mut ids = Vec::new();
                for i in 0..200u32 {
                    ids.push(table.intern(format!("Name{i}").as_bytes()));
                }
                ids
            }));
        }
        let mut first: Option<Vec<Name>> = None;
        for h in handles {
            let ids = h.join().expect("interner thread must not panic");
            match &first {
                None => first = Some(ids),
                Some(expected) => assert_eq!(&ids, expected),
            }
        }
        assert_eq!(table.len(), NAMES.len() + 200);
    }
}
