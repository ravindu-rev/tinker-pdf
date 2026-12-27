//! The programs of the standard fonts taken out, where a save asks for it
//! (`docs/design/optimisation.md`, *A standard font's program*).
//!
//! Every reader has the fourteen fonts of 9.6.2.2 or faces of their metrics, and
//! a program embedded under one of their names says again what the reader knows,
//! but for the shapes, of which the reader then has its own. So a program goes
//! where nothing else is lost with it: every code that a page shows through a
//! font that names it draws a glyph that has a name, that the standard font has,
//! and that is as wide there as the font and the program say. A name that only
//! the program gave a code is written into the font's encoding. What is written
//! is read first as a reader will read it, and each code asked again.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use tinker_pdf_cos::{
    font as cos_font, CosDocument, Dict, DocumentEditor, Name, ObjRef, Object, Resolve,
};
use tinker_pdf_font::{
    base_glyph_name, glyph_name_to_char, BaseEncoding, Standard14, Type1, Type42,
};
use tinker_pdf_xml::{Event, Source};

use super::unify::{face_of, selected};
use super::{collect, jobs_of, objects, strip_tag, Job, Site, UntouchedReason, Usage};
use crate::glyph_match::FaceOutlines;
use crate::pdfa::fonts::WIDTH_TOLERANCE;
use crate::resources::{type1_selection, Operation};
use crate::stats::Work;
use crate::Parallelism;

/// What a save did with the programs a document embeds under the names of the
/// standard 14 fonts ([`crate::write::SaveOptions::standard_14`]), in object
/// order. A program under any other name is in neither list.
///
/// How much smaller a document is without the fonts that every reader has:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder};
/// use tinker_pdf::subset::Standard14Report;
/// use tinker_pdf::write::{save, SaveOptions, Standard14Programs};
///
/// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
/// # let face = std::fs::read(path)?;
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_embedded_font(b"F", b"Helvetica", &face);
/// # builder.add_page(200.0, 100.0, |page| page.text(b"F", 12.0, 20.0, 40.0, "A"));
/// # let document = Document::open(builder.finish())?;
/// let options = SaveOptions { standard_14: Standard14Programs::Drop, ..SaveOptions::default() };
/// let saved = save(&mut document.editor(), &options);
/// let report: &Standard14Report = saved.standard_14.report().ok_or("none was asked for")?;
/// let gone: usize = report.dropped.iter().map(|font| font.bytes).sum();
/// // This one is not what its name says, and stays.
/// assert_eq!((gone, report.kept.len()), (0, 1));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Standard14Report {
    /// The programs that are gone, and whose fonts are references to a standard
    /// font now.
    pub dropped: Vec<DroppedProgram>,
    /// The programs that stay, each with the reason.
    pub kept: Vec<KeptProgram>,
}

/// One program of a standard font that is gone.
///
/// A line for each font that a document does without now:
///
/// ```
/// use tinker_pdf::subset::DroppedProgram;
/// use tinker_pdf::ObjRef;
///
/// let font = DroppedProgram {
///     program: ObjRef::new(9, 0),
///     base_font: "Times-Roman".to_string(),
///     bytes: 31_000,
/// };
/// let told =
///     format!("{} is the reader's own now: {} KB less.", font.base_font, font.bytes / 1000);
/// assert_eq!(told, "Times-Roman is the reader's own now: 31 KB less.");
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DroppedProgram {
    /// The stream it was in.
    pub program: ObjRef,
    /// The standard font that the first of its fonts names.
    pub base_font: String,
    /// How many bytes the program was.
    pub bytes: usize,
}

/// One program under a standard font's name that stays, and why.
///
/// A line for each font that has the name of one that every reader has, and stays:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder};
/// use tinker_pdf::subset::KeptProgram;
/// use tinker_pdf::write::{save, SaveOptions, Standard14Programs};
///
/// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
/// # let face = std::fs::read(path)?;
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_embedded_font(b"F", b"Helvetica", &face);
/// # builder.add_page(200.0, 100.0, |page| page.text(b"F", 12.0, 20.0, 40.0, "A"));
/// # let document = Document::open(builder.finish())?;
/// let options = SaveOptions { standard_14: Standard14Programs::Drop, ..SaveOptions::default() };
/// let saved = save(&mut document.editor(), &options);
/// let report = saved.standard_14.report().ok_or("none was asked for")?;
/// let lines: Vec<String> = report.kept.iter().map(KeptProgram::to_string).collect();
/// assert!(lines[0].contains("+Helvetica keeps its program: "));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct KeptProgram {
    /// The stream the program is in.
    pub program: ObjRef,
    /// The name of a standard font that one of its fonts has, with its tag.
    pub base_font: String,
    /// Why it stays.
    pub reason: KeptReason,
}

impl core::fmt::Display for KeptProgram {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "/{} keeps its program: {}", self.base_font, self.reason)
    }
}

/// Why a program under a standard font's name stays.
///
/// Whether a font only has a well known name, and is another than the one every reader has:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder};
/// use tinker_pdf::subset::KeptReason;
/// use tinker_pdf::write::{save, SaveOptions, Standard14Programs};
///
/// let is_another = |reason: KeptReason| match reason {
///     KeptReason::OtherGlyph { .. } | KeptReason::OtherText { .. } => true,
///     KeptReason::OtherWidth { .. } => true,
///     _ => false,
/// };
/// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
/// # let face = std::fs::read(path)?;
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_embedded_font(b"F", b"Helvetica", &face);
/// # builder.add_page(200.0, 100.0, |page| page.text(b"F", 12.0, 20.0, 40.0, "A"));
/// # let document = Document::open(builder.finish())?;
/// let options = SaveOptions { standard_14: Standard14Programs::Drop, ..SaveOptions::default() };
/// let saved = save(&mut document.editor(), &options);
/// let report = saved.standard_14.report().ok_or("none was asked for")?;
/// assert_eq!(report.kept[0].reason, KeptReason::OtherWidth { code: 65 });
/// assert!(is_another(report.kept[0].reason));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum KeptReason {
    /// The document claims to conform to PDF/A, PDF/UA, PDF/X or PDF/E, which
    /// have each font that a page is drawn with embed its program.
    ///
    /// Remedy: none is needed: the standard asks for the program. Take the
    /// claim out of the document's metadata first, where it is to go.
    Claimed,
    /// The save embeds faces ([`crate::write::SaveOptions::embed`]), which asks
    /// for the opposite.
    ///
    /// Remedy: ask for one of the two alone: to embed faces, or to take the
    /// standard ones out.
    FacesEmbedded,
    /// Another font names the program too: a composite one, or one that has no
    /// standard font's name.
    ///
    /// Remedy: none is needed: the other font is drawn with the program.
    OtherFont,
    /// What is drawn through it is not known, for the reason a cut would leave it
    /// whole.
    Unbounded(UntouchedReason),
    /// It is a program, or its font a dictionary, that is not read here.
    ///
    /// Remedy: get a whole copy of the file, or keep the program.
    Unreadable,
    /// The glyph of this code has no name: the font gives none, and the program
    /// none or another.
    ///
    /// Remedy: none is needed: the program stays, and the page looks as it did.
    Unnamed {
        /// The code.
        code: u32,
    },
    /// The glyph of this code is none that the standard font has, or none whose
    /// advance there is known.
    ///
    /// Remedy: none is needed: the program stays, and the page looks as it did.
    OtherGlyph {
        /// The code.
        code: u32,
    },
    /// The font states a text for this code that is not that of its glyph.
    ///
    /// Remedy: none is needed: the program stays, and the text reads as it did.
    OtherText {
        /// The code.
        code: u32,
    },
    /// The width that the font states for this code, or the advance of its glyph
    /// in the program, is not the standard font's.
    ///
    /// Remedy: none is needed: the program stays, and the page looks as it did.
    OtherWidth {
        /// The code.
        code: u32,
    },
}

impl core::fmt::Display for KeptReason {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            KeptReason::Claimed => f.write_str("the document claims to embed every font"),
            KeptReason::FacesEmbedded => f.write_str("the save embeds the faces it lacks"),
            KeptReason::OtherFont => f.write_str("a font of another kind names it too"),
            KeptReason::Unbounded(reason) => write!(f, "{reason}"),
            KeptReason::Unreadable => f.write_str("it is not read"),
            KeptReason::Unnamed { code } => write!(f, "the glyph of code {code} has no name"),
            KeptReason::OtherGlyph { code } => {
                write!(
                    f,
                    "the standard font has no such glyph as that of code {code}"
                )
            }
            KeptReason::OtherText { code } => {
                write!(f, "code {code} reads as another character than its glyph")
            }
            KeptReason::OtherWidth { code } => {
                write!(f, "code {code} is not as wide as in the standard font")
            }
        }
    }
}

/// The names of the standard fonts (9.6.2.2), each with the face whose advances
/// it has.
const NAMES: [(&str, Standard14); 14] = [
    ("Times-Roman", Standard14::TimesRoman),
    ("Times-Bold", Standard14::TimesBold),
    ("Times-Italic", Standard14::TimesItalic),
    ("Times-BoldItalic", Standard14::TimesBoldItalic),
    ("Helvetica", Standard14::Helvetica),
    ("Helvetica-Bold", Standard14::HelveticaBold),
    ("Helvetica-Oblique", Standard14::Helvetica),
    ("Helvetica-BoldOblique", Standard14::HelveticaBold),
    ("Courier", Standard14::Courier),
    ("Courier-Bold", Standard14::Courier),
    ("Courier-Oblique", Standard14::Courier),
    ("Courier-BoldOblique", Standard14::Courier),
    ("Symbol", Standard14::Symbol),
    ("ZapfDingbats", Standard14::ZapfDingbats),
];

/// The standard font that a `/BaseFont` names, its subset tag aside.
fn standard(base_font: &[u8]) -> Option<(&'static str, Standard14)> {
    let name = strip_tag(base_font);
    NAMES.into_iter().find(|(of, _)| of.as_bytes() == name)
}

/// Takes the programs of the standard fonts out of the document, where nothing
/// but the shapes of their glyphs goes with them.
pub(crate) fn apply(
    editor: &mut DocumentEditor,
    is_embedding: bool,
    work: Option<&Arc<Work>>,
    parallelism: Parallelism,
) -> Standard14Report {
    let op = Operation::new(work.cloned());
    let (usage, is_claimed) = match editor.view() {
        Ok(view) => {
            let usage = collect(&view, &op, parallelism, true);
            (usage, claims_conformance(&view, work))
        }
        Err(_) => (Usage::default(), false),
    };
    let all = match (is_embedding, is_claimed) {
        (true, _) => Some(KeptReason::FacesEmbedded),
        (_, true) => Some(KeptReason::Claimed),
        _ => None,
    };
    let doc = editor.shared_document();
    let numbers = objects(editor);
    let mut report = Standard14Report::default();
    for (program, mut job) in jobs_of(editor, &doc, &numbers, &usage, &BTreeSet::new()) {
        let names = job.sites.iter().map(|site| &site.base_font);
        let named = [&job.base_font].into_iter().chain(names);
        let named = named.filter_map(|name| Some((name.clone(), standard(name)?.0)));
        let Some((base_font, name)) = named.into_iter().next() else {
            continue;
        };
        let Some(bytes) = job.read(editor, program, &op) else {
            continue;
        };
        let restated = match all {
            Some(reason) => Err(reason),
            None => restated(editor, &job, &bytes, &usage),
        };
        match restated {
            Ok(dicts) => {
                for (at, dict) in dicts {
                    editor.put(at, Object::Dict(dict));
                }
                editor.delete(program);
                report.dropped.push(DroppedProgram {
                    program,
                    base_font: name.to_string(),
                    bytes: bytes.len(),
                });
            }
            Err(reason) => report.kept.push(KeptProgram {
                program,
                base_font: String::from_utf8_lossy(&base_font).into_owned(),
                reason,
            }),
        }
    }
    report
}

/// The entries of `/Info`, or the properties of the XMP packet, by which a
/// document says that it conforms to PDF/X and to PDF/E.
const VERSIONS: [&str; 2] = ["GTS_PDFXVersion", "ISO_PDFEVersion"];

/// Whether a document says that it conforms to a standard that has each font
/// embedded: PDF/A (ISO 19005-1 6.3.4), PDF/UA (ISO 14289-1 7.21.4.1), PDF/X or
/// PDF/E.
fn claims_conformance(view: &CosDocument, work: Option<&Arc<Work>>) -> bool {
    let is_stated = |info: &Dict| {
        let mut keys = VERSIONS.iter().map(|key| view.intern(key.as_bytes()));
        keys.any(|key| info.contains_key(key))
    };
    if crate::pdfx::info(view).is_some_and(|(info, _)| is_stated(&info)) {
        return true;
    }
    let packet = crate::stats::xmp(view, work).unwrap_or_default();
    let limits = &crate::limits::of(view).xml;
    if crate::pdfa::is_claimed(&packet, limits) || crate::pdfua::is_claimed(&packet, limits) {
        return true;
    }
    let packet = crate::pdfa::readable(&packet);
    let Ok(source) = Source::new(&packet) else {
        return false;
    };
    let mut events = source.reader(limits).map_while(Result::ok);
    events.any(|event| match event {
        Event::Start(element) => {
            let attributes = element.attributes().iter();
            let names = attributes.map(|attribute| attribute.name().local());
            let mut names = names.chain([element.name().local()]);
            names.any(|name| VERSIONS.contains(&name))
        }
        _ => false,
    })
}

/// The dictionaries of the fonts of `job` as references to a standard font, and
/// of their descriptors, by the objects they are.
fn restated(
    editor: &DocumentEditor,
    job: &Job,
    bytes: &[u8],
    usage: &Usage,
) -> Result<Vec<(ObjRef, Dict)>, KeptReason> {
    if let Some(reason) = job.refused {
        return Err(KeptReason::Unbounded(reason));
    }
    if Type42::is_type42(bytes) {
        return Err(KeptReason::Unreadable);
    }
    let is_type1 = job.key() == Some(cos_font::ProgramKey::FontFile);
    let type1 = is_type1.then(|| Type1::parse(bytes)).flatten();
    let face = match &type1 {
        Some(type1) => Some(FaceOutlines::Type1(type1)),
        None => face_of(bytes),
    };
    let face = face.ok_or(KeptReason::Unreadable)?;
    let mut out = Vec::with_capacity(job.sites.len() * 2);
    for site in &job.sites {
        let named = standard(&site.base_font).filter(|_| site.descendant.is_none());
        let named = named.ok_or(KeptReason::OtherFont)?;
        let (font, descriptor) = as_standard(editor, site, named, &face, usage)?;
        out.push((site.font, font));
        out.push((site.descriptor, descriptor));
    }
    Ok(out)
}

/// One font as a reference to the standard font `name`, and its descriptor.
fn as_standard(
    editor: &DocumentEditor,
    site: &Site,
    (name, standard): (&'static str, Standard14),
    face: &FaceOutlines<'_>,
    usage: &Usage,
) -> Result<(Dict, Dict), KeptReason> {
    let dict = |at: ObjRef| match editor.get(at) {
        Some(Object::Dict(dict)) => Ok(dict),
        _ => Err(KeptReason::Unreadable),
    };
    let own = dict(site.font)?;
    let was = cos_font::read_in(editor, &own);
    if was.kind() == cos_font::FontKind::Type0 {
        return Err(KeptReason::OtherFont);
    }
    let mut names: BTreeMap<u32, String> = BTreeMap::new();
    for &code in usage.codes.get(&site.font).into_iter().flatten() {
        let (glyph, advance) = drawn(face, &was, code).ok_or(KeptReason::Unnamed { code })?;
        let there = standard
            .published_advance(&glyph)
            .zip(character(standard, &glyph));
        let (published, character) = there.ok_or(KeptReason::OtherGlyph { code })?;
        let is_text = |text: String| reads_as(&text, character);
        if !was.to_unicode_text(code).is_none_or(is_text) {
            return Err(KeptReason::OtherText { code });
        }
        let is_published = |width: f64| (width - f64::from(published)).abs() <= WIDTH_TOLERANCE;
        if !(is_published(was.width_of(code).0) && is_published(advance)) {
            return Err(KeptReason::OtherWidth { code });
        }
        names.insert(code, glyph);
    }

    let name = Object::Name(editor.intern(name.as_bytes()));
    let gone = [&b"FontFile"[..], b"FontFile2", b"FontFile3", b"CharSet"];
    let gone = gone.map(|key| editor.intern(key));
    let mut descriptor = Dict::new();
    for (key, value) in dict(site.descriptor)?.iter() {
        if !gone.contains(key) {
            descriptor.insert(*key, value.clone());
        }
    }
    descriptor.insert(editor.intern(b"FontName"), name.clone());
    // Table 121: whether its glyphs are those of the standard Latin set, which is
    // the standard font's to say now.
    let flags = editor.resolve_key(&descriptor, Name::FLAGS).as_int();
    if let Some(flags) = flags {
        let (symbolic, nonsymbolic) = (1 << 2, 1 << 5);
        let flags = flags & !(symbolic | nonsymbolic);
        let kind = match standard.built_in_encoding() {
            Some(_) => symbolic,
            None => nonsymbolic,
        };
        descriptor.insert(Name::FLAGS, Object::Int(flags | kind));
    }

    let mut font = own;
    font.insert(Name::SUBTYPE, Object::Name(editor.intern(b"Type1")));
    font.insert(Name::BASE_FONT, name);
    let read = |font: &Dict| {
        let mut font = font.clone();
        font.insert(Name::FONT_DESCRIPTOR, Object::Dict(descriptor.clone()));
        cos_font::read_in(editor, &font)
    };
    let said = read(&font);
    let unsaid = names.iter().filter(|(code, glyph)| {
        named_by(&said, **code).is_none_or(|named| named != glyph.as_str())
    });
    let unsaid = unsaid.map(|(code, glyph)| (*code, editor.intern(glyph.as_bytes())));
    let unsaid: BTreeMap<u32, Name> = crate::sort::map(unsaid);
    if !unsaid.is_empty() {
        let encoding = crate::embed::encoding_with(editor, &font, unsaid);
        font.insert(Name::ENCODING, encoding);
    }

    let is = read(&font);
    let is_kept = |(code, glyph): (&u32, &String)| {
        named_by(&is, *code) == Some(glyph.as_str())
            && is.width_of(*code).0 == was.width_of(*code).0
            && was
                .stated_text(*code)
                .is_none_or(|text| is.text_of(*code) == text)
    };
    if !names.iter().all(is_kept) {
        return Err(KeptReason::Unreadable);
    }
    Ok((font, descriptor))
}

/// The name of the glyph that a code of a simple font draws, and its advance in
/// 1/1000 em. A CFF and a Type 1 program name their glyphs. In a TrueType face
/// the name is the font's, and the glyph has to be the one the face has for it.
fn drawn(face: &FaceOutlines<'_>, font: &cos_font::Font, code: u32) -> Option<(String, f64)> {
    let (name, advance) = match face {
        FaceOutlines::Glyf(sfnt) => {
            let glyph = selected(face, font, code)?;
            let name = font.glyph_name(code)?;
            let named = glyph_name_to_char(name).and_then(|named| sfnt.glyph_for_char(named));
            let units = f64::from(sfnt.units_per_em.max(1));
            let advance = f64::from(sfnt.advance(glyph)?) / units;
            (name.to_string(), (named == Some(glyph)).then_some(advance)?)
        }
        FaceOutlines::Cff(cff) if !cff.is_cid() => {
            let glyph = selected(face, font, code)?;
            let advance = cff.advance(glyph)? * cff.font_matrix_for(glyph)[0];
            (cff.glyph_name(glyph)?.to_string(), advance)
        }
        FaceOutlines::Type1(type1) => {
            let selection = type1_selection(type1, font, code)?;
            // One that another reader takes for another glyph has no one name.
            let is_one = selection.stated && selection.also.is_none();
            let glyph = is_one.then_some(selection.glyph)?;
            let name = core::str::from_utf8(type1.glyph_name(usize::from(glyph))?).ok()?;
            (
                name.to_string(),
                type1.advance(glyph)? * type1.font_matrix[0],
            )
        }
        _ => return None,
    };
    Some((name, advance * 1000.0))
}

/// The name of the glyph that a font without a program has for a code: the one
/// the document gives it, or that of the standard font's own encoding (9.6.5.2).
fn named_by(font: &cos_font::Font, code: u32) -> Option<&str> {
    if font.built_in_encoding().is_some() {
        return font.symbolic_glyph_name(code);
    }
    font.glyph_name(code)
        .or_else(|| base_glyph_name(BaseEncoding::Standard, u8::try_from(code).ok()?))
}

/// The character of a glyph of a standard font.
fn character(face: Standard14, glyph: &str) -> Option<char> {
    match face.built_in_encoding() {
        Some(own) => own.unicode_of(glyph),
        None => glyph_name_to_char(glyph),
    }
}

/// Whether a text that a font states for a code is that of the glyph of `named`:
/// the character, or one that the same glyph stands for.
fn reads_as(text: &str, named: char) -> bool {
    let alike = |ch: char| match ch {
        '\u{A0}' => ' ',
        '\u{AD}' | '\u{2010}' | '\u{2011}' => '-',
        '\u{B5}' => '\u{3BC}',
        '\u{2126}' => '\u{3A9}',
        '\u{2206}' => '\u{394}',
        ch => ch,
    };
    match (named, text) {
        ('\u{FB01}', "fi") | ('\u{FB02}', "fl") => true,
        _ => text.chars().map(alike).eq([alike(named)]),
    }
}
