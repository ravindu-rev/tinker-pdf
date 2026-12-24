//! Content written in fewer bytes, for [`crate::write::SaveOptions::content`]
//! (`docs/design/optimisation.md`, *Content*).
//!
//! Every stream of content that a page reaches goes through [`Minifier`], by the
//! pass that every rewriting of content runs on ([`crate::content_filter`]), and is
//! written anew where the file then has fewer bytes of it.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use tinker_pdf_content::minify::{Codes, Minifier};
use tinker_pdf_cos::write::StreamCoding;
use tinker_pdf_cos::{
    font as cos_font, Dict, DocumentEditor, Name, ObjRef, Object, Resolve, StreamData, WriteMode,
    WriteOptions,
};

use crate::content_filter::Pass;
use crate::nested::Nested;
use crate::page_objects::write::{is_drawn_too, named_streams};
use crate::redact::plain_stream_dict;
use crate::stats::Work;

/// What a save did with the content of a document
/// ([`crate::write::SaveOptions::content`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ContentReport {
    /// The streams that were written anew.
    pub minified: Vec<MinifiedStream>,
    /// The streams that stay as they were: they would take no fewer bytes, or are more
    /// than their pages say. A filter does not read them whole, they are something else
    /// besides, or they come out as different things for different pages.
    pub kept: Vec<ObjRef>,
}

/// A stream of content that takes fewer bytes than it did.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MinifiedStream {
    /// The stream.
    pub stream: ObjRef,
    /// How many bytes the file would have of it as it was: as many as it had where it
    /// was stored under a filter, and otherwise as many as the save would have written.
    pub before: usize,
    /// How many it has now.
    pub after: usize,
}

/// Writes in fewer bytes the content of every page and of every stream the pages
/// name ([`Nested`]), each once and where it is, for a save that writes by `options`.
pub(crate) fn apply(
    editor: &mut DocumentEditor,
    options: &WriteOptions,
    work: Option<&Arc<Work>>,
) -> ContentReport {
    let coding = match options.mode {
        WriteMode::Rewrite => options.coding,
        // An update is written with no extension's.
        WriteMode::Incremental => StreamCoding::Flate,
    };
    let mut minifying = Minifying {
        pass: Pass::counting(editor, work.cloned()),
        coding: options.compress.then_some(coding),
        fonts: HashMap::new(),
        report: ContentReport::default(),
    };
    let named = named_streams(minifying.pass.editor());
    minifying.pages(&named);
    minifying.nested(&named);
    minifying.report
}

/// One run of [`apply`].
struct Minifying<'e> {
    pass: Pass<'e>,
    /// What the save compresses a stream with that has no filter.
    coding: Option<StreamCoding>,
    /// The fonts met that are objects of their own, by number.
    fonts: HashMap<u32, Option<Font>>,
    report: ContentReport,
}

/// A font as far as its strings are codes: `None` where each byte of one is.
type Font = Option<Arc<cos_font::Font>>;

/// The fonts that some resources name.
struct Named(BTreeMap<Vec<u8>, Font>);

impl Codes for Named {
    fn are_whole(&self, font: &[u8], shown: &[u8]) -> bool {
        let font = self.0.get(font);
        font.is_some_and(|font| font.as_ref().is_none_or(|font| font.are_whole(shown)))
    }
}

/// What a stream that several pages draw comes to.
struct Shared {
    stream: ObjRef,
    /// `None` where it stays as it was, for one of them or for all.
    data: Option<Vec<u8>>,
}

impl Minifying<'_> {
    /// Writes the content of every page, each stream of it named by the pages as often as
    /// `named` counts.
    fn pages(&mut self, named: &HashMap<u32, usize>) {
        let mut shared: BTreeMap<u32, Shared> = BTreeMap::new();
        let mut read = HashSet::new();
        for index in 0..self.pass.editor().page_count() {
            // A page may stand in the document twice.
            let page = self.pass.editor().page_ref(index);
            let Some(page) = page.filter(|page| read.insert(page.num)) else {
                continue;
            };
            let codes = self.codes(self.pass.editor().page_resources(page));
            let by = &mut Minifier::new(codes.as_ref().map(|codes| codes as &dyn Codes));
            // A page that is refused stays whole.
            let mut parts = match self.pass.filtered(index, false, by) {
                Ok((_, _, parts)) => parts,
                Err(_) => Default::default(),
            };
            let streams = self.pass.editor().page_contents(page);
            for (place, stream) in streams.into_iter().enumerate() {
                let data = parts.take(place);
                if named.get(&stream.num) == Some(&1) {
                    self.put_content(stream, data);
                    continue;
                }
                let known = shared.entry(stream.num).or_insert_with(|| Shared {
                    stream,
                    data: data.clone(),
                });
                // Another page may have it end what a stream before it began, or name
                // another font by the same name.
                if known.data != data {
                    known.data = None;
                }
            }
        }
        for Shared { stream, data } in shared.into_values() {
            self.put_content(stream, data);
        }
    }

    /// Writes the streams that the pages name and that are the content of none.
    fn nested(&mut self, named: &HashMap<u32, usize>) {
        let mut nested = Nested::default();
        for index in 0..self.pass.editor().page_count() {
            let Some(page) = self.pass.editor().page_ref(index) else {
                continue;
            };
            for stream in nested.reached_by(self.pass.editor(), page) {
                // What a page's own content sets is there for the stream after it.
                if named.contains_key(&stream.num) {
                    continue;
                }
                let codes = self.codes(self.pass.brings(stream).as_deref().cloned());
                let codes = codes.as_ref().map(|codes| codes as &dyn Codes);
                let made = self
                    .pass
                    .filtered_stream(stream, false, &mut Minifier::nested(codes));
                self.put(stream, made.unwrap_or_default());
            }
        }
    }

    /// The fonts of `resources`, for a minifier to ask.
    fn codes(&mut self, resources: Option<Dict>) -> Option<Named> {
        let editor = self.pass.editor();
        let fonts = editor.resolve_key(&resources?, Name::FONT);
        let mut named = BTreeMap::new();
        for (name, value) in fonts.as_dict()?.iter() {
            let font = match value {
                Object::Ref(r) => {
                    let known = self.fonts.entry(r.num);
                    known.or_insert_with(|| read(editor, value)).clone()
                }
                value => read(editor, value),
            };
            if let (Some(name), Some(font)) = (editor.name_bytes(*name), font) {
                named.insert(name.to_vec(), font);
            }
        }
        Some(Named(named))
    }

    /// [`Minifying::put`] for a stream that is the content of a page.
    fn put_content(&mut self, stream: ObjRef, data: Option<Vec<u8>>) {
        // One that says it is something else besides may be read as that.
        let data = data.filter(|_| !is_drawn_too(self.pass.editor(), stream));
        self.put(stream, data);
    }

    /// Has `data` stand for what `stream` holds, where the file then has fewer bytes.
    fn put(&mut self, stream: ObjRef, data: Option<Vec<u8>>) {
        let data = data.filter(|_| self.pass.has_read_whole(stream));
        let editor = self.pass.editor();
        let made = data.and_then(|data| in_fewer_bytes(editor, stream, data, self.coding));
        match made {
            Some((made, before, after)) => {
                self.pass.editor_mut().put_stream_stated(stream, made);
                self.report.minified.push(MinifiedStream {
                    stream,
                    before,
                    after,
                });
            }
            None => self.report.kept.push(stream),
        }
    }
}

/// The stream that has `data` in the place of what `stream` holds, for a save that
/// compresses with `coding`; how many bytes the file would have of the one, and of the
/// other. `None` where that is no fewer.
fn in_fewer_bytes(
    editor: &DocumentEditor,
    stream: ObjRef,
    data: Vec<u8>,
    coding: Option<StreamCoding>,
) -> Option<(StreamData, usize, usize)> {
    let object = editor.get(stream)?;
    let dict = object.as_dict()?;
    let was_coded = dict.contains_key(Name::FILTER);
    // As the writer has it, which leaves plain what a coding makes no smaller.
    let coded = |data: &[u8], coding: StreamCoding| {
        let (coded, _) = coding.code(data);
        (coded.len() < data.len()).then_some(coded)
    };
    let before = match coding {
        Some(coding) if !was_coded => {
            let was = editor.stream_bytes(stream)?;
            coded(&was, coding).unwrap_or(was).len()
        }
        _ => editor.stored_len(stream)?,
    };
    // One that was coded is so again in a save that compresses nothing.
    let coding = coding.or(was_coded.then_some(StreamCoding::Flate));
    let made = coding.and_then(|coding| coded(&data, coding));
    let after = made.as_ref().unwrap_or(&data).len();
    if after >= before {
        return None;
    }
    let mut dict = plain_stream_dict(editor, dict);
    let data = match (coding, made) {
        (Some(StreamCoding::Flate), Some(made)) => {
            dict.insert(Name::FILTER, Object::Name(editor.intern(b"FlateDecode")));
            made
        }
        // An extension's is the writer's to declare, which codes it as this did.
        _ => data,
    };
    Some((StreamData { dict, data }, before, after))
}

/// The font that `value` is, where it is one.
fn read(editor: &DocumentEditor, value: &Object) -> Option<Font> {
    let font = editor.resolve(value);
    let font = font.as_dict()?;
    let kind = editor.resolve_key(font, Name::SUBTYPE).as_name();
    let is_composite = kind == Some(editor.intern(b"Type0"));
    Some(is_composite.then(|| Arc::new(cos_font::read_in(editor, font))))
}
