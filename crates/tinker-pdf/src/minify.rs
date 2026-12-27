//! Content written in fewer bytes, for [`crate::write::SaveOptions::content`]
//! (`docs/design/optimisation.md`, *Content*).
//!
//! Every stream of content that a page reaches goes through [`Minifier`], by the
//! pass that every rewriting of content runs on ([`crate::content_filter`]), and is
//! written anew where the file then has fewer bytes of it. Where a caller names a
//! distance on the page, coordinates are rounded by it first, as far as it is known how
//! large the stream is drawn ([`Sizes`]).

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use tinker_pdf_content::minify::{Codes, Drawn, Minifier, Rounding};
use tinker_pdf_cos::{
    font as cos_font, pages, CosDocument, Dict, DocumentEditor, Name, ObjRef, Object, Resolve,
    StreamCoding, StreamData, WriteOptions,
};

use crate::content_filter::Pass;
use crate::nested::Nested;
use crate::page_objects::write::{is_drawn_too, named_streams, PartsWritten};
use crate::redact::plain_stream_dict;
use crate::stats::Work;

mod sizes;

use sizes::Sizes;

/// What a save did with the content of a document
/// ([`crate::write::SaveOptions::content`]).
///
/// How much smaller the drawing of a plan became, each of its points where it was to a hundredth
/// of a point:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder};
/// use tinker_pdf::write::{save, ContentPolicy, ContentReport, SaveOptions};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| {
/// #     let line = |n: u32| format!("{}.123456 20.654321 m {n}.5000 80.000 l S\n", n + 20);
/// #     page.raw((0..100).map(line).collect::<String>().as_bytes());
/// # });
/// # let mut editor = Document::open(builder.finish())?.editor();
/// let mut options = SaveOptions::default();
/// options.content = ContentPolicy::MinifyWithin(0.01);
/// let saved = save(&mut editor, &options);
/// let report: &ContentReport = saved.content.report().ok_or("nothing was looked at")?;
/// let given: usize = report.minified.iter().map(|stream| stream.before - stream.after).sum();
/// assert!(given > 0 && report.minified.iter().all(|stream| stream.is_rounded));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ContentReport {
    /// The streams that were written anew.
    pub minified: Vec<MinifiedStream>,
    /// The streams that stay as they were: they would take no fewer bytes, or are more
    /// than their pages say. A filter does not read them whole, they are something else
    /// besides, or they come out as different things for different pages; or they would be
    /// changed in more places than are told apart
    /// ([`tinker_pdf_content::filter::MAX_PLACES`]), or are past what a run over a document
    /// may hold ([`crate::content_filter::MAX_DRAWN_BYTES`]).
    pub kept: Vec<ObjRef>,
}

/// A stream of content that takes fewer bytes than it did.
///
/// The part of a document that gave most, as a share of what it was:
///
/// ```
/// use tinker_pdf::write::MinifiedStream;
/// use tinker_pdf::ObjRef;
///
/// let share = |stream: &MinifiedStream| 1.0 - stream.after as f64 / stream.before as f64;
/// let of = |num, before, after| MinifiedStream {
///     stream: ObjRef::new(num, 0),
///     before,
///     after,
///     is_rounded: false,
/// };
/// let minified = [of(4, 1000, 900), of(9, 200, 100)];
/// let most = minified.iter().max_by(|one, other| share(one).total_cmp(&share(other)));
/// assert_eq!(most.map(|stream| stream.stream.num), Some(9));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MinifiedStream {
    /// The stream.
    pub stream: ObjRef,
    /// How many bytes the file would have of it as it was: as many as it had where it
    /// was stored under a filter that the save does not undo, and otherwise as many as
    /// the save would have written.
    pub before: usize,
    /// How many it has now.
    pub after: usize,
    /// Whether its coordinates were rounded
    /// ([`MinifyWithin`](crate::write::ContentPolicy::MinifyWithin)): not where nothing
    /// says how large the stream is drawn, nor where that takes no fewer bytes than it
    /// does with every number as it was.
    pub is_rounded: bool,
}

/// Writes in fewer bytes the content of every page and of every stream the pages
/// name ([`Nested`]), each once and where it is, for a save that writes by `options`;
/// its coordinates rounded by the distance `within`, where that is one.
pub(crate) fn apply(
    editor: &mut DocumentEditor,
    within: Option<f64>,
    options: &WriteOptions,
    work: Option<&Arc<Work>>,
) -> ContentReport {
    // Which is what of them content is for (`WriteOptions::roles`).
    let changes_filters = options.roles.others;
    let options = &WriteOptions {
        compress: options.compress && changes_filters,
        undo_filters: options.undo_filters && changes_filters,
        ..options.clone()
    };
    run(Pass::counting(editor, work.cloned()), within, options)
}

/// [`apply`] by `pass`.
fn run(mut pass: Pass<'_>, within: Option<f64>, options: &WriteOptions) -> ContentReport {
    let within = within.filter(|within| *within > 0.0 && within.is_finite());
    // Before anything is written.
    let rounding = within.and_then(|within| Some((within, Sizes::of(&mut pass)?)));
    let mut minifying = Minifying {
        pass,
        options,
        fonts: HashMap::new(),
        rounding,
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
    /// What the save writes by.
    options: &'e WriteOptions,
    /// The fonts met that are objects of their own, by number.
    fonts: HashMap<u32, Option<Font>>,
    /// How far on the page a coordinate may go, and how large each stream is drawn
    /// there; where the caller names a distance.
    rounding: Option<(f64, Sizes)>,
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

    fn is_vertical(&self, font: &[u8]) -> Option<bool> {
        let font = self.0.get(font)?.as_ref();
        Some(font.is_some_and(|font| font.is_vertical()))
    }
}

/// What a stream comes to, each `None` where that is what it was.
#[derive(Default)]
struct Made {
    /// With every number as it was.
    exact: Option<Vec<u8>>,
    /// With its coordinates rounded, where they are.
    rounded: Option<Vec<u8>>,
}

impl Made {
    /// How many bytes it is.
    fn bytes(&self) -> usize {
        let each = [&self.exact, &self.rounded].into_iter().flatten();
        each.map(Vec::len).sum()
    }
}

/// What a stream that several pages draw comes to: only what it does for all of them.
struct Shared {
    stream: ObjRef,
    made: Made,
}

impl Minifying<'_> {
    /// Writes the content of every page, each stream of it named by the pages as often as
    /// `named` counts.
    fn pages(&mut self, named: &HashMap<u32, usize>) {
        let mut shared: BTreeMap<u32, Shared> = BTreeMap::new();
        let mut held = 0;
        let mut read = HashSet::new();
        for index in 0..self.pass.editor().page_count() {
            // A page may stand in the document twice.
            let page = self.pass.editor().page_ref(index);
            let Some(page) = page.filter(|page| read.insert(page.num)) else {
                continue;
            };
            let codes = self.codes(self.pass.editor().page_resources(page));
            let codes = codes.as_ref().map(|codes| codes as &dyn Codes);
            let mut exact = self.written(index, false, Minifier::new(codes));
            let mut rounded = match self.rounding_on(page) {
                Some(by) => self.written(index, true, Minifier::new(codes).rounding(by)),
                None => PartsWritten::default(),
            };
            let streams = self.pass.editor().page_contents(page);
            for (place, stream) in streams.into_iter().enumerate() {
                let made = Made {
                    exact: exact.take(place),
                    rounded: rounded.take(place),
                };
                if named.get(&stream.num) == Some(&1) {
                    self.put_content(stream, made);
                    continue;
                }
                match shared.entry(stream.num) {
                    // Held until every page is read.
                    Entry::Vacant(entry) => {
                        let made = match self.pass.takes(made.bytes()) {
                            Ok(()) => made,
                            Err(_) => Made::default(),
                        };
                        held += made.bytes();
                        entry.insert(Shared { stream, made });
                    }
                    // Another page may have it end what a stream before it began, or name
                    // another font by the same name.
                    Entry::Occupied(mut known) => {
                        let known = &mut known.get_mut().made;
                        known
                            .exact
                            .take_if(|known| made.exact.as_ref() != Some(known));
                        known
                            .rounded
                            .take_if(|known| made.rounded.as_ref() != Some(known));
                    }
                }
            }
        }
        self.pass.gives_back(held);
        for Shared { stream, made } in shared.into_values() {
            self.put_content(stream, made);
        }
    }

    /// What the streams of page `index` come to by `by`, which `reads_state`. A page that
    /// is refused stays whole.
    fn written(&mut self, index: u32, reads_state: bool, mut by: Minifier<'_>) -> PartsWritten {
        match self.pass.filtered(index, reads_state, &mut by) {
            Ok((_, _, parts)) => parts,
            Err(_) => PartsWritten::default(),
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
                let mut by = Minifier::nested(codes);
                let exact = self.pass.filtered_stream(stream, false, &mut by);
                let rounded = self.rounding_of(stream).map(|by| {
                    let mut by = Minifier::nested(codes).rounding(by);
                    self.pass.filtered_stream(stream, true, &mut by)
                });
                let made = Made {
                    exact: exact.unwrap_or_default(),
                    rounded: rounded.and_then(Result::unwrap_or_default),
                };
                self.put(stream, made);
            }
        }
    }

    /// How the content of `page` is rounded.
    fn rounding_on(&mut self, page: ObjRef) -> Option<Rounding> {
        let (within, _) = self.rounding.as_ref()?;
        let view = self.pass.view().ok()?;
        let unit = unit_of(&view, page);
        Some(Rounding::new(*within, Drawn::on_a_page(unit)))
    }

    /// How `stream` is, which is no page's own; `None` where its numbers stay.
    fn rounding_of(&self, stream: ObjRef) -> Option<Rounding> {
        let (within, sizes) = self.rounding.as_ref()?;
        Some(Rounding::new(*within, sizes.get(stream)?))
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
    fn put_content(&mut self, stream: ObjRef, made: Made) {
        // One that says it is something else besides may be read as that.
        match is_drawn_too(self.pass.editor(), stream) {
            true => self.report.kept.push(stream),
            false => self.put(stream, made),
        }
    }

    /// Has what was `made` of `stream` stand for what it holds, where the file then has
    /// fewer bytes.
    fn put(&mut self, stream: ObjRef, made: Made) {
        let made = self.pass.has_read_whole(stream).then_some(made);
        let editor = self.pass.editor();
        let made = made.and_then(|made| in_fewer_bytes(editor, stream, made, self.options));
        let made = made.filter(|(data, _)| self.pass.takes(data.data.len()).is_ok());
        match made {
            Some((data, minified)) => {
                self.pass.editor_mut().put_stream_stated(stream, data);
                self.report.minified.push(minified);
            }
            None => self.report.kept.push(stream),
        }
    }
}

/// The stream that has what was `made` in the place of what `stream` holds, as a save by
/// `options` writes it, and how many bytes the file has of it. `None` where that is no
/// fewer than it would have of the stream as it is.
fn in_fewer_bytes(
    editor: &DocumentEditor,
    stream: ObjRef,
    made: Made,
    options: &WriteOptions,
) -> Option<(StreamData, MinifiedStream)> {
    let was = editor.stored_stream(stream)?;
    let dict = plain_stream_dict(editor, &was.dict);
    // One that keeps its filters is under one again in a save that compresses nothing.
    let stays_coded = was.dict.contains_key(Name::FILTER) && !options.undo_filters;
    let coding = (stays_coded && !options.compress).then(|| WriteOptions {
        compress: true,
        coding: StreamCoding::Flate,
        ..options.clone()
    });
    let each = [(made.exact, false), (made.rounded, true)].into_iter();
    let each = each.filter_map(|(data, is_rounded)| {
        let dict = dict.clone();
        let made = StreamData { dict, data: data? };
        let made = editor.as_written(made, coding.as_ref().unwrap_or(options));
        Some((made, is_rounded))
    });
    // Of two that are as long the one whose numbers are as they were.
    let (made, is_rounded) = each.min_by_key(|(made, _)| made.data.len())?;
    let minified = MinifiedStream {
        stream,
        before: editor.as_written(was, options).data.len(),
        after: made.data.len(),
        is_rounded,
    };
    (minified.after < minified.before).then_some((made, minified))
}

/// How many points a unit of `page` is ([`crate::Page::user_unit`]), 1 where it states
/// none.
fn unit_of(view: &CosDocument, page: ObjRef) -> f64 {
    let page = view.get(page).ok();
    let page = page.as_deref().and_then(Object::as_dict);
    page.and_then(|page| pages::user_unit(view, page))
        .unwrap_or(1.0)
}

/// The font that `value` is, where it is one.
fn read(editor: &DocumentEditor, value: &Object) -> Option<Font> {
    let font = editor.resolve(value);
    let font = font.as_dict()?;
    let kind = editor.resolve_key(font, Name::SUBTYPE).as_name();
    let is_composite = kind == Some(editor.intern(b"Type0"));
    Some(is_composite.then(|| Arc::new(cos_font::read_in(editor, font))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content_filter::tests_support::drawing;

    /// What several pages draw is held until each of them is read: a stream past what a run
    /// may hold in all stays as it was, and is among those that did.
    #[test]
    fn what_is_past_what_a_run_may_hold_is_kept() {
        let line = "0.0 0 m 1.0 1 l S ".repeat(50);
        let closed = line.replace('S', "s");
        let streams = [&line[..], &closed];
        let ran = |most: usize| {
            let (mut editor, streams) = drawing(&[&[0, 1], &[0, 1]], &streams);
            let pass = Pass::new(&mut editor).within(most);
            let report = run(pass, None, &WriteOptions::default());
            let minified = report.minified.iter().map(|minified| minified.stream);
            (minified.collect::<Vec<_>>(), report.kept, streams)
        };
        let (minified, kept, streams) = ran(line.len());
        assert_eq!((&minified[..], &kept[..]), (&streams[..1], &streams[1..]));
        let (minified, kept, streams) = ran(4 * line.len());
        assert_eq!((minified, kept), (streams, Vec::new()));
    }
}
