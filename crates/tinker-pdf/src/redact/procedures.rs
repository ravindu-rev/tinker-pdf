//! What a Type 3 glyph that a redaction takes out is drawn by (9.6.5): its procedure, which
//! is the font's and draws the same glyph wherever else text shows it, and the forms, masks,
//! patterns and images that the procedure draws.
//!
//! None of it may keep the words that went with the glyph, and nothing may look any other
//! where no rectangle is. So the words of a procedure that text still shows become the
//! outlines of their glyphs, in the procedure ([`crate::outline_text`]), and a procedure that
//! no text shows any more draws nothing. What it drew by that nothing draws any more is
//! emptied with it.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};

use tinker_pdf_content::{GraphicsState, Operation};
use tinker_pdf_cos::{Dict, DocumentEditor, Name, ObjRef, Object, Resolve, StreamData};

use tinker_pdf_render::MAX_PATTERN_DEPTH;

use super::cells::resolve_tiling_cell;
use super::marked::Unsaid;
use super::showings::{look, Found, Shown};
use super::words::Words;
use super::{
    draws_under, fonts_in, note, plain_stream_dict, scrub_image, Budget, ImageMode, Measure, Pen,
    RedactionOptions, RedactionReport, RedactionWarning,
};
use crate::content_filter::{
    ByThemselves, CameOut, CameTo, Drawn, DrawnFilter, How, Objects, Running,
};
use crate::fonts::Faces;
use crate::outline_text::Outlines;
use crate::subset::EMPTY_PROCEDURE;

/// What one use of a glyph is drawn by, as far as it was measured.
#[derive(Default)]
pub(super) struct DrawnBy {
    /// Its procedure, and those of the glyphs that shows.
    pub(super) procedures: BTreeSet<ObjRef>,
    /// The forms, the groups of masks and the images they draw.
    pub(super) streams: BTreeSet<ObjRef>,
    /// The cells of the patterns they paint with, one that another paints with before that.
    pub(super) cells: Vec<ObjRef>,
    /// Whether any of it says something: whether it shows text, draws an image that is an
    /// object, or was not measured whole. A glyph that is painted, or drawn as an image that
    /// is written into its procedure, is a letter's shape.
    pub(super) says: bool,
    /// The words of the text it shows.
    pub(super) words: Words,
}

/// What the glyphs were drawn by that went, each with what the text calls its font.
#[derive(Default)]
pub(super) struct GoneGlyphs {
    procedures: BTreeMap<ObjRef, Vec<u8>>,
    streams: BTreeMap<ObjRef, Vec<u8>>,
    cells: Vec<ObjRef>,
}

impl GoneGlyphs {
    /// Takes in what a glyph of `font` is drawn by. One that says nothing leaves nothing
    /// behind that any other of its font does not.
    pub(super) fn takes(&mut self, by: DrawnBy, font: &[u8]) {
        if !by.says {
            return;
        }
        let of_font = |stream: ObjRef| (stream, font.to_vec());
        let cells = by.cells.iter().copied();
        self.join(GoneGlyphs {
            procedures: crate::sort::map(by.procedures.into_iter().map(of_font)),
            streams: crate::sort::map(by.streams.into_iter().chain(cells).map(of_font)),
            cells: by.cells,
        });
    }

    pub(super) fn join(&mut self, other: GoneGlyphs) {
        for (known, more) in [
            (&mut self.procedures, other.procedures),
            (&mut self.streams, other.streams),
        ] {
            for (stream, font) in more {
                known.entry(stream).or_insert(font);
            }
        }
        for cell in other.cells {
            if !self.cells.contains(&cell) {
                self.cells.push(cell);
            }
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.procedures.is_empty()
    }
}

/// Whether what the tiling pattern `name` paints with says anything: whether its cell shows
/// text or draws an image, itself or by what it draws.
///
/// Wherever that is: its lattice has no end, and what is seen of it is what is painted with it.
/// What the cell is drawn by goes with the glyph as well.
pub(super) fn cell_says(
    measure: &Measure<'_>,
    name: &[u8],
    warnings: &mut Vec<RedactionWarning>,
    budget: &mut Budget,
) -> bool {
    let editor = measure.editor;
    let mut scopes = measure.scopes.iter();
    let cell = scopes.find_map(|scope| resolve_tiling_cell(editor, scope, name));
    // Past that deep in others the renderer draws none.
    let Some((cell, dict)) = cell.filter(|_| measure.cells < MAX_PATTERN_DEPTH) else {
        return false;
    };
    let own = Resolve::resolve_key(editor, &dict, Name::RESOURCES);
    let own = own.as_dict();
    let fonts = own.map(|own| fonts_in(editor, own));
    let within = Measure {
        scopes: own.map_or_else(|| measure.scopes.clone(), |own| vec![own]),
        fonts: fonts
            .as_ref()
            .map_or_else(|| measure.fonts.clone(), |own| vec![own]),
        frame: &measure.frame.of_everything(),
        cells: measure.cells + 1,
        ..*measure
    };
    let paints_words = std::mem::take(&mut budget.paints_words);
    let says = match budget.exhausted() {
        true => true,
        false => editor.stream_bytes(cell).is_some_and(|content| {
            let is_drawn = draws_under(&within, &content, &Pen::default(), warnings, budget);
            is_drawn || budget.paints_words
        }),
    };
    budget.paints_words = paints_words;
    budget.drawn.says |= says;
    if !budget.drawn.cells.contains(&cell) {
        budget.drawn.cells.push(cell);
    }
    says
}

/// Takes the words out of what the glyphs of `gone` were drawn by. The text of the document is
/// to be as it stays.
pub(super) fn see_to(
    editor: &mut DocumentEditor,
    gone: &GoneGlyphs,
    options: &RedactionOptions,
    report: &mut RedactionReport,
) {
    let wanted = crate::sort::set(gone.procedures.keys().copied());
    let streams = crate::sort::set(gone.streams.keys().copied());
    let found = look(editor, &wanted, &streams);
    let mut lost: BTreeSet<&[u8]> = BTreeSet::new();
    match ByThemselves::new(editor, Faces::of(None, false)) {
        Ok(runs) => {
            let mut rewriting = Rewriting::new(runs, &found, options.leave.structure);
            if !found.shown.is_empty() {
                gone.cells.iter().for_each(|cell| rewriting.cell(*cell));
            }
            for (procedure, font) in &gone.procedures {
                if rewriting.procedure(*procedure) {
                    lost.insert(font);
                }
            }
            for cell in &rewriting.lost {
                lost.extend(gone.streams.get(cell).map(Vec::as_slice));
            }
            report.scrubbed.marks += rewriting.marks;
            rewriting.finish();
        }
        // It does not read back, and what else shows them is not known.
        Err(_) => {
            for (procedure, font) in &gone.procedures {
                empty(editor, *procedure, EMPTY_PROCEDURE);
                lost.insert(font);
            }
        }
    }

    // Once the procedures draw copies.
    let found = look(editor, &BTreeSet::new(), &streams);
    for (stream, font) in &gone.streams {
        if found.drawn.contains(stream) {
            continue;
        }
        let Some(dict) = editor.get(*stream).and_then(|held| held.as_dict().cloned()) else {
            continue;
        };
        let subtype = Resolve::resolve_key(editor, &dict, Name::SUBTYPE);
        let is_image = subtype.as_name() == Some(editor.intern(b"Image"));
        match is_image {
            true if options.images == ImageMode::Keep => continue,
            true => scrub_image(editor, *stream, &dict),
            false => empty(editor, *stream, b""),
        }
        if found.is_short {
            lost.insert(font);
        }
    }
    for font in lost {
        let font = font.to_vec();
        note(&mut report.warnings, RedactionWarning::LostGlyph { font });
    }
}

/// Has the content stream `stream` be `content`.
fn empty(editor: &mut DocumentEditor, stream: ObjRef, content: &[u8]) {
    let held = editor.get(stream);
    let dict = held.as_ref().and_then(Object::as_dict);
    let dict = plain_stream_dict(editor, dict.unwrap_or(&Dict::new()));
    let data = content.to_vec();
    editor.put_stream_stated(stream, StreamData { dict, data });
}

/// The procedures and the cells while their words are taken out.
struct Rewriting<'e, 'f> {
    runs: ByThemselves<'e>,
    found: &'f Found,
    /// The resources in which the procedures of each font found name things, where those are
    /// the same ones for all of them; and those of each that are to have more.
    named: Vec<Option<Dict>>,
    grown: BTreeMap<usize, Dict>,
    /// The cells that lost words they were painted with.
    lost: Vec<ObjRef>,
    /// Whether their property lists go on saying what they say, and how many say no words
    /// any more.
    is_said: bool,
    marks: usize,
}

impl<'e, 'f> Rewriting<'e, 'f> {
    fn new(runs: ByThemselves<'e>, found: &'f Found, is_said: bool) -> Rewriting<'e, 'f> {
        Rewriting {
            runs,
            found,
            named: found.fonts.iter().map(|font| font.resources()).collect(),
            grown: BTreeMap::new(),
            lost: Vec::new(),
            is_said,
            marks: 0,
        }
    }

    /// Takes the words out of what the procedures paint with by `cell`, in a copy of it: what
    /// else paints with that has it as it is.
    fn cell(&mut self, cell: ObjRef) {
        let editor = self.runs.editor();
        let dict = editor.get(cell).and_then(|held| held.as_dict().cloned());
        let own = dict.map(|dict| Resolve::resolve_key(editor, &dict, Name::RESOURCES));
        let own = own.as_ref().and_then(|own| own.as_dict()).cloned();
        let resources = own.unwrap_or_default();
        // 8.7.3.1: it begins in the state the page does.
        let begins = GraphicsState::new(tinker_pdf_content::Matrix::IDENTITY);
        let how = (cell, How::Alone);
        let mut outlines = Unsaid::new(Outlines::default(), (self.is_said, true));
        let mut came_out = self
            .runs
            .run(how, &resources, begins.clone(), &mut outlines);
        let mut marks = outlines.marks;
        if outlines.filter().leaves_text() || came_out.is_none() {
            self.lost.push(cell);
            let mut wordless = Unsaid::new(Wordless, (self.is_said, true));
            came_out = self.runs.run(how, &resources, begins, &mut wordless);
            marks = wordless.marks;
        }
        self.marks += marks;
        match came_out {
            Some(came_out) if !came_out.is_changed => {}
            Some(came_out) => self
                .runs
                .stands_for(cell, came_out.content, came_out.resources),
            None => self.runs.stands_for(cell, Vec::new(), None),
        }
    }

    /// Takes the words out of `procedure`. Whether any went that text shows somewhere yet.
    fn procedure(&mut self, procedure: ObjRef) -> bool {
        let Some(shown) = self.found.shown.get(&procedure) else {
            self.runs.writes(procedure, EMPTY_PROCEDURE.to_vec());
            return self.found.is_short;
        };
        let outlined = match shown.is_unclear {
            true => None,
            false => self.comes_to(procedure, shown, Outlines::default, |outlines| {
                !outlines.leaves_text()
            }),
        };
        if let Some(outlined) = outlined {
            self.runs.writes(procedure, outlined);
            return self.found.is_short;
        }
        let wordless = self.comes_to(procedure, shown, || Wordless, |_| true);
        let content = wordless.unwrap_or_else(|| EMPTY_PROCEDURE.to_vec());
        self.runs.writes(procedure, content);
        true
    }

    /// What `procedure` comes to by a `filter` in each way that text shows it: `None` where
    /// that is not one thing, or one that is not `told` whole, or that names something which
    /// its font cannot be given.
    fn comes_to<F: DrawnFilter>(
        &mut self,
        procedure: ObjRef,
        shown: &Shown,
        filter: impl Fn() -> F,
        told: impl Fn(&F) -> bool,
    ) -> Option<Vec<u8>> {
        let mut content: Option<Vec<u8>> = None;
        let mut marks = 0;
        let mut by_font: BTreeMap<usize, (Dict, CameOut)> = BTreeMap::new();
        for ((font, _), showing) in &shown.ways {
            let named = self.named.get(*font).cloned().flatten();
            let can_grow = named.is_some() && self.found.fonts[*font].object.is_some();
            let stated = || showing.names.dictionary().cloned().unwrap_or_default();
            let resources = named.unwrap_or_else(stated);
            let mut begins = showing.begins.clone();
            if shown.lets_through {
                // Painted so that it may be let through anywhere.
                begins.fill_alpha = begins.fill_alpha.min(0.5);
                begins.stroke_alpha = begins.stroke_alpha.min(0.5);
            }
            let mut filter = Unsaid::new(filter(), (self.is_said, can_grow));
            let how = (procedure, How::Procedure);
            let came_out = self.runs.run(how, &resources, begins, &mut filter)?;
            marks = filter.marks;
            let is_one =
                *content.get_or_insert_with(|| came_out.content.clone()) == came_out.content;
            let is_let = can_grow || came_out.resources.is_none();
            if !told(filter.filter()) || !is_one || !is_let {
                return None;
            }
            match by_font.entry(*font) {
                Entry::Vacant(first) => drop(first.insert((resources, came_out))),
                Entry::Occupied(first) if first.get().1.resources == came_out.resources => {}
                Entry::Occupied(_) => return None,
            }
        }
        for (font, (resources, came_out)) in by_font {
            self.runs.keeps(&resources, &came_out);
            if let Some(resources) = came_out.resources {
                self.grown.insert(font, resources);
            }
        }
        self.marks += marks;
        content
    }

    /// Has each font name what its procedures have been given.
    fn finish(mut self) {
        for (font, resources) in std::mem::take(&mut self.grown) {
            let editor = self.runs.editor();
            let font = self.found.fonts[font].object;
            let held = font.and_then(|font| Some((font, editor.get(font)?)));
            if let Some((font, Object::Dict(mut dict))) = held {
                dict.insert(Name::RESOURCES, Object::Dict(resources));
                editor.put_dict_stated(font, dict);
            }
        }
    }
}

/// Takes every word out of what it is run over. Everything else is painted as it was, but that
/// nothing is where words that went were a clip (9.3.6).
struct Wordless;

impl DrawnFilter for Wordless {
    /// Whether words went that are a clip from the end of their text object on.
    type Held = bool;

    fn begin(&mut self, _how: How, _around: Option<&mut Running<bool>>) -> bool {
        false
    }

    fn operation(
        &mut self,
        at: &mut Running<bool>,
        operation: &Operation<'_>,
        state: &GraphicsState,
        _objects: &mut Objects<'_>,
    ) {
        match operation.operator {
            b"Tj" | b"TJ" | b"'" | b"\"" => {
                at.held |= state.text.render_mode.clips();
                at.edits.remove();
            }
            b"ET" if std::mem::take(&mut at.held) => {
                at.edits.keep();
                at.edits.write_bytes(b"0 0 0 0 re W n");
            }
            _ => {}
        }
    }

    fn draws(&mut self, _at: &mut Running<bool>, _drawn: Drawn<'_>) {}

    fn ran(&mut self, _at: &mut Running<bool>, _passed_over: bool) {}

    fn ended(&mut self, _held: bool, _came_to: CameTo, _around: Option<&mut Running<bool>>) {}
}
