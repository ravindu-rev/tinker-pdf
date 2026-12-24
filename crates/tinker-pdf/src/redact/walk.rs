//! What a page draws beyond its own content, followed and measured: the forms its
//! operators draw, the groups of the soft masks they set, the cells of the tiling
//! patterns they paint with, and the appearances of its annotations.
//!
//! Nothing is written while it is walked. Every placement is cut from the stream as it
//! was, and only when all of them are known is it decided which of them share a stream
//! and which need one of their own ([`super::settle`]).

use std::cell::OnceCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

use tinker_pdf_cos::{Dict, DocumentEditor, Name, ObjRef, Rect, Resolve};
use tinker_pdf_render::MAX_PATTERN_DEPTH;

use super::cells::{resolve_tiling_cell, Lattice};
use super::images::{under, Covered, Readers};
use super::marked::Sequences;
use super::procedures::GoneGlyphs;
use super::words::Words;
use super::{
    carries, cut_stream, fonts_in, form_box, form_matrix, note, placement_key, quad_meets_rect,
    resolve_mask_group, resolve_xobject, scrub_image, state_key, AppearanceAt, GoneBy, ImageMode,
    LineArtMode, Matrix, Named, Parts, Pen, PlacementKey, Redaction, RedactionOptions,
    RedactionReport, RedactionWarning, StateKey, StreamPass, TextMode, XObjectUse,
    MAX_FORM_COPY_BYTES, MAX_FORM_DEPTH, MAX_PLACEMENTS,
};
use crate::content_filter::{bounds_of, corners, inverse, Bounds, EVERYWHERE};
use crate::drawers::Way;

/// What everything drawn from one root is measured against: the rectangles, and every
/// place on the page the root's own space is seen at.
///
/// The root is the page's content, an annotation's appearance or a tiling pattern's cell.
/// The page's content is seen as it is. An appearance that stands upright on a page that
/// is shown turned (12.5.3, `/NoRotate`) is seen where its `/Rect` puts it and turned
/// beside there, one that keeps its size however far the page is zoomed (`/NoZoom`) at
/// every size there is of the page's, and a cell at every tile of its lattice (8.7.3.1).
/// Each is one stream however often it is seen, so what is under a rectangle at any of
/// those places is cut.
pub(super) struct Frame {
    /// The root's space to the page's, at each place it is seen at.
    views: Vec<Matrix>,
    /// The point of the page about which it is seen there at every size, where it is.
    about: Option<(f64, f64)>,
    areas: Rc<[Rect]>,
    /// The box of the page.
    page: Bounds,
    /// What [`Frame::line_art`] says.
    line_art: OnceCell<Vec<Bounds>>,
    /// What becomes of what is under them.
    pub(super) options: RedactionOptions,
    /// What was found of the streams that are measured, for every frame.
    gone_by: Rc<GoneBy>,
    /// What the images are read in, for every frame.
    readers: Rc<Readers>,
    /// Whether the words are read of what is drawn.
    pub(super) is_read: bool,
}

impl Frame {
    /// The rectangles `areas` for what stands as it is on a page that shows the box `page`,
    /// what is under them treated as `options` say. Its words are read where any are to go.
    pub(super) fn page(areas: &[Redaction], page: Bounds, options: &RedactionOptions) -> Frame {
        Frame {
            views: vec![Matrix::IDENTITY],
            about: None,
            areas: areas.iter().map(Redaction::rect).collect(),
            page,
            line_art: OnceCell::new(),
            options: *options,
            gone_by: Rc::default(),
            readers: Rc::default(),
            is_read: options.text == TextMode::Remove && options.leave.asks_for_words(),
        }
    }

    /// One in which nothing is measured, and everything is read.
    fn read(page: Bounds) -> Frame {
        Frame {
            is_read: true,
            ..Frame::page(&[], page, &RedactionOptions::default())
        }
    }

    /// The rectangles that a path is measured by, in the root's space.
    ///
    /// Where it is seen at every size there is of the page's (`/NoZoom`), those it is under
    /// at its own: a word is told from its place, which is under a rectangle at some size,
    /// and a path from nothing there. At every size the icon of a note is under each
    /// rectangle that the point it hangs from is above and to the left of.
    pub(super) fn line_art(&self) -> &[Bounds] {
        self.line_art.get_or_init(|| {
            let areas = self
                .areas
                .iter()
                .map(|area| [area.x0, area.y0, area.x1, area.y1]);
            areas.flat_map(|area| self.seen_from(area)).collect()
        })
    }

    /// The box of what the page shows of the root's space.
    fn shown(&self) -> Option<Bounds> {
        let boxes = self.seen_from(self.page);
        bounds_of(boxes.into_iter().flat_map(corners))
    }

    /// Where the box `of` the page is in the root's space, from each place that is seen at.
    fn seen_from(&self, of: Bounds) -> Vec<Bounds> {
        let back = self
            .views
            .iter()
            .filter_map(|view| inverse(&view.of_content()));
        let seen = back.map(|back| {
            let corners = corners(of).map(|(x, y)| back.apply(x, y));
            let is_somewhere = |at: &Bounds| at.iter().all(|side| !side.is_nan());
            bounds_of(corners)
                .filter(is_somewhere)
                .unwrap_or(EVERYWHERE)
        });
        seen.collect()
    }

    /// One whose rectangle is all there is.
    pub(super) fn of_everything(&self) -> Frame {
        Frame {
            readers: Rc::clone(&self.readers),
            gone_by: Rc::clone(&self.gone_by),
            ..Frame::page(&[Redaction::everywhere()], self.page, &self.options)
        }
    }

    /// This, for whatever is painted where a rectangle touches it, whatever becomes of that.
    pub(super) fn of_all_that_is_painted(&self) -> Frame {
        Frame {
            views: self.views.clone(),
            about: self.about,
            areas: Rc::clone(&self.areas),
            page: self.page,
            line_art: OnceCell::new(),
            options: RedactionOptions {
                text: TextMode::Remove,
                images: ImageMode::Remove,
                line_art: LineArtMode::Touched,
                leave: self.options.leave,
            },
            gone_by: Rc::default(),
            readers: Rc::clone(&self.readers),
            is_read: false,
        }
    }

    pub(super) fn gone_by(&self) -> &GoneBy {
        &self.gone_by
    }

    pub(super) fn readers(&self) -> &Readers {
        &self.readers
    }

    /// Whether nothing is measured in it: there is no rectangle, or it is seen under none.
    pub(super) fn is_empty(&self) -> bool {
        self.areas.is_empty() || self.views.is_empty()
    }

    /// Whether one of the rectangles has no end, so that everything is under it wherever it
    /// stands.
    pub(super) fn covers_all(&self) -> bool {
        let everything = Redaction::everywhere().rect();
        self.areas.contains(&everything)
    }

    /// Whether the quadrilateral `quad` of the root's space is under a rectangle
    /// anywhere it is seen.
    pub(super) fn covers(&self, quad: &[(f64, f64); 4]) -> bool {
        self.covers_all()
            || self.views.iter().any(|view| {
                let quad = quad.map(|(x, y)| view.apply(x, y));
                self.is_under(&quad)
            })
    }

    /// Whether the quadrilateral `quad` of the page is under a rectangle.
    fn is_under(&self, quad: &[(f64, f64); 4]) -> bool {
        self.areas.iter().any(|area| match self.about {
            None => quad_meets_rect(quad, *area),
            Some(point) => meets_at_some_size(quad, *area, point),
        })
    }

    /// What goes of an image that is drawn in the state `pen`, by the mode that is asked
    /// for.
    pub(super) fn goes_of_image(&self, pen: &Pen) -> Covered {
        let is_gone = match self.options.images {
            ImageMode::Keep => false,
            ImageMode::Blank if self.covers_all() => true,
            ImageMode::Blank => return self.covered(pen.ctm, EVERYWHERE),
            ImageMode::Remove => self.covers_unit_square(pen.ctm),
            ImageMode::RemoveUnlessInvisible => {
                let seen = pen.clip.map(|seen| self.covered(pen.ctm, seen));
                seen.is_some_and(|seen| !seen.is_nothing())
            }
        };
        match is_gone {
            true => Covered::Whole,
            false => Covered::nothing(),
        }
    }

    /// What an image goes by of the state that it is drawn in, beside its transform.
    pub(super) fn image_goes_by(&self) -> Parts {
        match self.options.images {
            ImageMode::RemoveUnlessInvisible => Parts::CLIP,
            _ => Parts::NONE,
        }
    }

    /// What of an image that is drawn into the unit square under `ctm` (8.9.5.1), and seen
    /// within the box `seen` of the root's space, is under a rectangle, anywhere it is seen.
    fn covered(&self, ctm: Matrix, seen: Bounds) -> Covered {
        let mut covered = Covered::nothing();
        for view in &self.views {
            for area in self.areas.iter() {
                covered.join(under((&ctm, seen), view, *area, self.about));
            }
        }
        covered
    }

    /// Whether a rectangle covers the unit square an image was drawn into under `ctm`
    /// (8.9.5.2), anywhere it is seen.
    ///
    /// One that is turned or skewed counts as covered wherever it stands: over-removing
    /// it is the safe direction.
    fn covers_unit_square(&self, ctm: Matrix) -> bool {
        self.covers_all()
            || self.views.iter().any(|view| {
                let placed = ctm.then(*view);
                if placed.is_turned() {
                    return !self.areas.is_empty();
                }
                let (x0, x1) = (placed.e, placed.e + placed.a);
                let (y0, y1) = (placed.f, placed.f + placed.d);
                self.is_under(&[(x0, y0), (x1, y0), (x1, y1), (x0, y1)])
            })
    }
}

/// Whether `quad` is over `area` at some size about `point`, every one of which it is
/// seen at.
///
/// It is unless a line through the point has the one on this side of it and the other on
/// that; and where there is such a line, there is one through a corner of either.
fn meets_at_some_size(quad: &[(f64, f64); 4], area: Rect, point: (f64, f64)) -> bool {
    // Two of these are multiplied, and are finite then.
    let far = |at: f64| at.clamp(-1e100, 1e100);
    let from_point = |(x, y): (f64, f64)| (far(x - point.0), far(y - point.1));
    let Rect { x0, y0, x1, y1 } = area;
    let quad = quad.map(from_point);
    let area = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)].map(from_point);
    let sides = |shape: &[(f64, f64); 4], line: (f64, f64)| {
        let across = shape.map(|(x, y)| line.0 * y - line.1 * x);
        let is_left = across.iter().all(|at| *at >= 0.0);
        (is_left, across.iter().all(|at| *at <= 0.0))
    };
    let parts = |line: &(f64, f64)| {
        let (quad, area) = (sides(&quad, *line), sides(&area, *line));
        *line != (0.0, 0.0) && ((quad.0 && area.1) || (quad.1 && area.0))
    };
    !quad.iter().chain(&area).any(parts)
}

/// A stream the page draws, as it was before anything was written: a form, a soft mask's
/// group, a tiling pattern's cell or an image that is blanked in part.
pub(super) struct Drawn {
    pub(super) reference: ObjRef,
    /// Whether it is an image, whose content is not read and whose cuts are what is
    /// [`StreamCut::covered`] of it.
    pub(super) is_image: bool,
    /// The resource name that first drew it.
    ///
    /// The *first*, because one object can be reached by different names from
    /// different scopes and a caller needs a name that appears in the file,
    /// not a list of the ones that do.
    pub(super) name: Vec<u8>,
    /// How that drew it.
    pub(super) way: Way,
    /// Its stream dictionary, as the editor had it.
    pub(super) dict: Dict,
    /// Its decoded content, as the editor had it. Every placement is cut from
    /// **this**, never from what another placement's cut left.
    pub(super) content: Vec<u8>,
    /// The distinct outcomes of cutting `content`, one per outcome rather
    /// than per placement — most placements of most forms cut nothing, and
    /// all of those share one entry.
    pub(super) cuts: Vec<StreamCut>,
    /// Its placements, in the order they were entered.
    pub(super) nodes: Vec<usize>,
    /// A placement was refused because [`MAX_PLACEMENTS`] was reached, so at
    /// least one drawing of it was measured against nothing.
    pub(super) refused: bool,
    /// A distinct cut of it would have taken what the walk holds past
    /// [`MAX_FORM_COPY_BYTES`], so its cuts were let go and its placements are cut
    /// together, from `content`.
    pub(super) over_budget: bool,
    /// The tiles it was measured at, as the cell of a tiling pattern.
    pub(super) tiles: HashSet<PlacementKey>,
    /// What it goes by of the state it begins in, as far as it was entered, and what it
    /// draws does.
    goes_by: Parts,
}

/// One outcome of cutting a stream.
pub(super) struct StreamCut {
    pub(super) data: Vec<u8>,
    /// What each thing `data` draws is named by, and where, so that it can be pointed at
    /// a copy afterwards.
    pub(super) uses: Vec<Named>,
    /// Its marked-content sequences.
    pub(super) marks: Sequences,
    /// Its words, where they are read.
    pub(super) words: Words,
    /// What it took out: glyphs, paths and inline images (8.9.7), each of which is a change
    /// that has to be written, or what it was of stays in the file.
    pub(super) taken: RedactionReport,
    /// What goes of an image, and nothing of any other stream.
    pub(super) covered: Covered,
}

impl StreamCut {
    /// The image that `covered` goes of.
    pub(super) fn of_image(covered: Covered) -> StreamCut {
        StreamCut {
            data: Vec::new(),
            uses: Vec::new(),
            marks: Sequences::default(),
            words: Words::default(),
            taken: RedactionReport {
                images: usize::from(!covered.is_nothing()),
                ..RedactionReport::default()
            },
            covered,
        }
    }

    /// Whether the cut removed anything.
    pub(super) fn removed(&self) -> bool {
        self.taken.took()
    }

    /// The memory it is held in, or about that: its words are of what is written in its data,
    /// and count where they take more than that does.
    fn held(&self) -> usize {
        let places = |used: &Named| used.at.len() * size_of::<Range<usize>>();
        let uses = self.uses.iter().map(|used| used.name.len() + places(used));
        let written = self.data.len().max(self.words.held());
        written + uses.sum::<usize>() + self.marks.held() + self.covered.held()
    }
}

/// One placement of a stream: in which state, and what it drew.
pub(super) struct Placement {
    /// Index into [`Walk::streams`].
    pub(super) stream: usize,
    /// The state it begins in, whose transform maps the stream's space to its root's, its
    /// `/Matrix` included.
    pub(super) begins: Pen,
    /// The [`Frame`] it is measured in.
    pub(super) frame: usize,
    /// What its content names things in: its own `/Resources`, or the scope that
    /// drew it when it has none (8.10.1).
    pub(super) resources: Dict,
    /// Index into the stream's [`Drawn::cuts`].
    pub(super) cut: usize,
    /// The placement each thing it draws made, when the walk entered one.
    pub(super) children: Vec<Option<usize>>,
    /// Which stream is the tiling pattern's cell it is, or is drawn in, at every tile of
    /// that which is under the rectangles.
    pub(super) cell: Option<usize>,
}

/// How deep in what the page draws a stream is.
#[derive(Clone, Copy, Default)]
pub(super) struct Depth {
    forms: u32,
    /// The cells it is in. The forms are counted anew in each, as the renderer draws
    /// each as a page of its own.
    cells: u32,
}

/// Where a stream that is followed stands.
pub(super) struct Within {
    /// The state it begins in, whose transform maps its own space to its root's.
    pub(super) begins: Pen,
    pub(super) frame: usize,
    pub(super) depth: Depth,
    /// Whose resources its names stand in: the number of the stream that brings them, or
    /// [`OF_THE_PAGE`].
    pub(super) named_in: u32,
    /// As [`Placement::cell`].
    pub(super) cell: Option<usize>,
}

/// A stream about to be entered.
struct Placing<'a> {
    reference: ObjRef,
    dict: Dict,
    name: &'a [u8],
    way: Way,
    /// The resources of what draws it.
    scope: &'a Dict,
    at: Within,
}

/// What a [`Frame`] is seen at, bit for bit, as a placement is told from another: its
/// views and the point it is seen about.
type ViewsKey = (Vec<PlacementKey>, Option<(u64, u64)>);

/// A placement as it is told from another: the stream, the transform and the frame it is
/// under, whose resources its names stand in, and what the stream goes by of the state it
/// begins in.
type PlacedAt = (u32, PlacementKey, usize, u32, StateKey);

/// What stands in the page's resources, which no object is the number of.
pub(super) const OF_THE_PAGE: u32 = 0;
/// The [`Frame`] of the page's content.
pub(super) const PAGE: usize = 0;
/// The one whose rectangle is all there is, for what cannot be measured.
const EVERYTHING: usize = 1;

/// Every placement of every stream one page draws, measured and not yet written.
///
/// Placements are told apart by the object, the transform and the frame it is under, and by
/// what else decides where its glyphs stand ([`PlacedAt`]): a form drawn somewhere else
/// arrives under a different matrix and is a placement of its own, and so is one that is
/// drawn in the same place where another spacing is in force that it does not set itself.
/// A form that invokes itself arrives back at a placement that is being followed.
pub(super) struct Walk {
    /// Every stream met, in the order first met.
    pub(super) streams: Vec<Drawn>,
    /// Object number, and whether it is an image that is meant, to index into `streams`.
    by_number: HashMap<(u32, bool), usize>,
    /// Every placement, in the order entered.
    pub(super) nodes: Vec<Placement>,
    /// The placement guard.
    placed: HashMap<PlacedAt, usize>,
    /// The placements that are being followed, each drawn by the one before.
    open: Vec<usize>,
    /// The frames met, each once.
    pub(super) frames: Vec<Frame>,
    by_views: HashMap<ViewsKey, usize>,
    /// Images already scrubbed, so one image is reported once however many
    /// placements asked for it.
    scrubbed: HashSet<u32>,
    /// What the glyphs were drawn by that went.
    pub(super) gone: GoneGlyphs,
    /// The memory every cut held in [`Drawn::cuts`] takes, against
    /// [`MAX_FORM_COPY_BYTES`].
    held: usize,
    /// The words that everything met shows as it is met.
    pub(super) shown: BTreeSet<u64>,
}

impl Walk {
    /// Of a page that shows the box `page`.
    pub(super) fn new(areas: &[Redaction], page: Bounds, options: &RedactionOptions) -> Walk {
        Walk {
            streams: Vec::new(),
            by_number: HashMap::new(),
            nodes: Vec::new(),
            placed: HashMap::new(),
            open: Vec::new(),
            frames: vec![
                Frame::page(areas, page, options),
                Frame::page(&[Redaction::everywhere()], page, options),
            ],
            by_views: HashMap::from([((vec![placement_key(Matrix::IDENTITY)], None), PAGE)]),
            scrubbed: HashSet::new(),
            gone: GoneGlyphs::default(),
            held: 0,
            shown: BTreeSet::new(),
        }
    }

    /// Of one that shows the box `page` and of which nothing goes: for its words.
    pub(super) fn reading(page: Bounds) -> Walk {
        let mut walk = Walk::new(&[], page, &RedactionOptions::default());
        walk.frames[PAGE] = Frame::read(page);
        walk
    }

    /// The frame of a root that is seen at each of `views`, and at every size there about
    /// the point `about`, where there is one.
    fn frame(&mut self, views: Vec<Matrix>, about: Option<(f64, f64)>) -> usize {
        let key = views.iter().map(|view| placement_key(*view)).collect();
        let key = (key, about.map(|(x, y)| (x.to_bits(), y.to_bits())));
        let Frame {
            areas,
            page,
            options,
            gone_by,
            readers,
            is_read,
            ..
        } = &self.frames[PAGE];
        let (areas, gone_by) = (Rc::clone(areas), Rc::clone(gone_by));
        let (page, options, readers) = (*page, *options, Rc::clone(readers));
        let is_read = *is_read;
        *self.by_views.entry(key).or_insert_with(|| {
            self.frames.push(Frame {
                views,
                about,
                areas,
                page,
                line_art: OnceCell::new(),
                options,
                gone_by,
                readers,
                is_read,
            });
            self.frames.len() - 1
        })
    }

    /// Follows what the stream `within` draws by `uses`, returning for each the
    /// placement it made, if any.
    ///
    /// A form is cut the way the page was, with the state in force at the
    /// `Do` as its starting one — the rectangles stay in page space, so the
    /// form's own coordinates are brought into it rather than the other way
    /// round. An image that goes whole for whatever draws it is scrubbed here and now.
    pub(super) fn uses(
        &mut self,
        editor: &mut DocumentEditor,
        resources: &Dict,
        uses: &[XObjectUse],
        within: &Within,
        report: &mut RedactionReport,
    ) -> Vec<Option<usize>> {
        if within.depth.forms > MAX_FORM_DEPTH {
            return vec![None; uses.len()];
        }
        uses.iter()
            .map(|used| self.one(editor, resources, used, within, report))
            .collect()
    }

    fn one(
        &mut self,
        editor: &mut DocumentEditor,
        resources: &Dict,
        used: &XObjectUse,
        within: &Within,
        report: &mut RedactionReport,
    ) -> Option<usize> {
        let (reference, dict) = match used.named.way {
            Way::Cell => return self.cell(editor, resources, used, within, report),
            // 11.6.5.2: the group is a form, drawn where the state is set.
            Way::Masks => resolve_mask_group(editor, resources, &used.named.name)?,
            _ => {
                let (reference, dict) = resolve_xobject(editor, resources, &used.named.name)?;
                let subtype = Resolve::resolve_key(editor, &dict, Name::SUBTYPE).as_name();
                if subtype == Some(editor.intern(b"Image")) {
                    // Tested at **every** placement, and scrubbed once.
                    let frame = &self.frames[within.frame];
                    let covered = frame.goes_of_image(&used.pen);
                    let is_content = self.by_number.contains_key(&(reference.num, false));
                    if frame.options.images == ImageMode::Blank && !is_content {
                        let image = (reference, dict);
                        return self.image(editor, image, &used.named.name, covered, within.cell);
                    }
                    if !covered.is_nothing() {
                        self.scrub(editor, (reference, &dict), report);
                    }
                    return None;
                }
                if subtype != Some(editor.intern(b"Form")) {
                    return None;
                }
                (reference, dict)
            }
        };
        let begins = match used.named.way {
            Way::Masks => self.behind_mask(&used.pen, within.frame),
            _ => used.pen.clone(),
        };
        let at = Within {
            begins: begins.within(form_matrix(editor, &dict), form_box(editor, &dict)),
            ..*within
        };
        let placing = Placing {
            reference,
            dict,
            name: &used.named.name,
            way: used.named.way,
            scope: resources,
            at,
        };
        self.enter(editor, placing, report)
    }

    /// Enters the cell of the tiling pattern `used` selects, under every tile of its
    /// lattice a rectangle meets.
    ///
    /// 8.7.2 anchors the lattice to the default space of the stream that paints with it,
    /// which is where this engine's renderer has it, and a reader that anchors every one
    /// to the page's own space draws the cell there instead: the cell is measured at
    /// both. One with more than [`MAX_PLACEMENTS`] tiles under the rectangles, or that no
    /// lattice can be placed for, is cut as if it were under one whole, and named; and so
    /// is one whose lattice is seen at every size, with what paints with it.
    fn cell(
        &mut self,
        editor: &mut DocumentEditor,
        resources: &Dict,
        used: &XObjectUse,
        within: &Within,
        report: &mut RedactionReport,
    ) -> Option<usize> {
        if within.depth.cells >= MAX_PATTERN_DEPTH || self.frames[PAGE].is_empty() {
            return None;
        }
        let (reference, dict) = resolve_tiling_cell(editor, resources, &used.named.name)?;
        let drawn = (&used.named.name[..], Way::Cell);
        let index = self.stream_at(editor, (reference, &dict), drawn, report)?;
        let lattice = Lattice::read(editor, &dict);
        let painter = &self.frames[within.frame];
        let mut bases = Vec::new();
        if !painter.is_empty() {
            bases.push(Matrix::IDENTITY);
            let views = painter.views.iter();
            bases.extend(views.map(|view| within.begins.ctm.then(*view)));
        }
        let entry = self.streams.get_mut(index)?;
        let lattice = lattice.filter(|_| painter.about.is_none());
        let (views, is_measured) = lattice.map_or((Vec::new(), false), |lattice| {
            lattice.tiles(&bases, &painter.areas, &mut entry.tiles)
        });
        let is_known = is_measured || painter.covers_all();
        if !is_known && carries(&entry.content, &painter.options) {
            note(
                &mut report.warnings,
                RedactionWarning::PatternOrMask {
                    resource: entry.name.clone(),
                },
            );
        }
        let placing = Placing {
            reference,
            dict,
            name: &used.named.name,
            way: Way::Cell,
            scope: &Dict::new(),
            at: Within {
                // 8.7.3.1: a cell begins in the state the page does.
                begins: Pen::default(),
                frame: match is_measured {
                    true => self.frame(views, None),
                    false => EVERYTHING,
                },
                depth: Depth {
                    forms: 0,
                    cells: within.depth.cells + 1,
                },
                named_in: reference.num,
                // One that is not measured is cut as if it were under a rectangle whole.
                cell: is_measured.then_some(index),
            },
        };
        self.enter(editor, placing, report)
    }

    /// Enters one annotation appearance as a placement of its form, on a page that is
    /// shown turned by `rotation`.
    ///
    /// Its scope is the page's resources, for an appearance that has none of
    /// its own (8.10.1), and its name — for a report that has to name it — is
    /// `AP/` and the entry, with the state when there is one.
    pub(super) fn appearance(
        &mut self,
        editor: &mut DocumentEditor,
        appearance: &AppearanceAt,
        rotation: u16,
        page_resources: &Dict,
        report: &mut RedactionReport,
    ) -> Option<usize> {
        let mut name = b"AP/".to_vec();
        name.extend_from_slice(appearance.key);
        if let Some(state) = appearance.state {
            name.push(b'/');
            name.extend_from_slice(&editor.document().name_bytes(state).unwrap_or_default());
        }
        let frame = self.frame(appearance.views(rotation), appearance.seen_about());
        let matrix = appearance.matrix.then(appearance.fit);
        let own = form_box(editor, &appearance.dict);
        let placing = Placing {
            reference: appearance.stream,
            dict: appearance.dict.clone(),
            name: &name,
            way: Way::Appearance,
            scope: page_resources,
            at: Within {
                begins: Pen {
                    is_inner: false,
                    ..self.root(frame).within(matrix, own)
                },
                frame,
                depth: Depth::default(),
                named_in: OF_THE_PAGE,
                cell: None,
            },
        };
        self.enter(editor, placing, report)
    }

    /// Enters the image `reference`, whose dictionary is `dict` and which is drawn as `name`
    /// where `covered` of it goes.
    ///
    /// One that more is asked of than is written for is blanked at once wherever any of its
    /// places has it, as a form is cut whose copies take too much.
    fn image(
        &mut self,
        editor: &DocumentEditor,
        (reference, dict): (ObjRef, Dict),
        name: &[u8],
        covered: Covered,
        cell: Option<usize>,
    ) -> Option<usize> {
        let index = match self.by_number.get(&(reference.num, true)) {
            Some(index) => *index,
            None => self.meet(reference, &dict, (name, Way::Invoked), None),
        };
        let entry = self.streams.get_mut(index)?;
        let cuts = entry.cuts.iter();
        let known = cuts
            .zip(&entry.nodes)
            .find(|(cut, _)| cut.covered == covered);
        if let Some((_, node)) = known {
            let placement = self.nodes.get_mut(*node)?;
            placement.cell = placement.cell.or(cell);
            return Some(*node);
        }
        let side = |key: &[u8]| {
            let side = Resolve::resolve_key(editor, &dict, editor.intern(key));
            usize::try_from(side.as_int().unwrap_or(0)).unwrap_or(0)
        };
        let made = StreamCut::of_image(covered);
        // Of those that something goes of, the first is written in any case.
        let pixels = side(b"Width").saturating_mul(side(b"Height"));
        let is_first = !entry.cuts.iter().any(StreamCut::removed);
        let costs = match made.removed() && !is_first {
            true => made.held().saturating_add(pixels),
            false => made.held(),
        };
        let is_many = entry.cuts.len() + 1 >= MAX_PLACEMENTS;
        if is_many || self.held.saturating_add(costs) > MAX_FORM_COPY_BYTES {
            entry.over_budget = true;
            if let (Some(last), Some(node)) = (entry.cuts.last_mut(), entry.nodes.last()) {
                let mut covered = last.covered.clone();
                covered.join(made.covered);
                *last = StreamCut::of_image(covered);
                return Some(*node);
            }
        }
        self.held = self.held.saturating_add(costs);
        entry.cuts.push(made);
        let (cut, node) = (entry.cuts.len() - 1, self.nodes.len());
        entry.nodes.push(node);
        self.nodes.push(Placement {
            stream: index,
            begins: Pen::default(),
            frame: PAGE,
            resources: Dict::new(),
            cut,
            children: Vec::new(),
            cell,
        });
        Some(node)
    }

    /// The place of the stream `reference` among those met, before or now.
    ///
    /// One that is an image as well goes whole where anything of that does.
    fn stream_at(
        &mut self,
        editor: &mut DocumentEditor,
        (reference, dict): (ObjRef, &Dict),
        (name, way): (&[u8], Way),
        report: &mut RedactionReport,
    ) -> Option<usize> {
        if let Some(index) = self.by_number.get(&(reference.num, false)) {
            return Some(*index);
        }
        let image = self.by_number.get(&(reference.num, true));
        let image = image.and_then(|image| self.streams.get(*image));
        if image.is_some_and(|image| image.cuts.iter().any(StreamCut::removed)) {
            self.scrub(editor, (reference, dict), report);
        }
        // The bytes this editor has **now**, not the file's: an
        // earlier redaction of this page, or of another page that
        // draws the same form, is an edit this one must keep.
        let content = editor.stream_bytes(reference)?;
        Some(self.meet(reference, dict, (name, way), Some(content)))
    }

    /// Has the stream `reference`, whose `content` this is, or an image, which is none,
    /// among those met, and says at which place.
    fn meet(
        &mut self,
        reference: ObjRef,
        dict: &Dict,
        (name, way): (&[u8], Way),
        content: Option<Vec<u8>>,
    ) -> usize {
        let is_image = content.is_none();
        let content = content.unwrap_or_default();
        let index = self.streams.len();
        self.streams.push(Drawn {
            reference,
            is_image,
            name: name.to_vec(),
            way,
            dict: dict.clone(),
            content,
            cuts: Vec::new(),
            nodes: Vec::new(),
            refused: false,
            over_budget: false,
            tiles: HashSet::new(),
            goes_by: Parts::NONE,
        });
        self.by_number.insert((reference.num, is_image), index);
        index
    }

    /// Has the image `reference` go whole, wherever it is drawn.
    fn scrub(
        &mut self,
        editor: &mut DocumentEditor,
        (reference, dict): (ObjRef, &Dict),
        report: &mut RedactionReport,
    ) {
        if !self.scrubbed.insert(reference.num) {
            return;
        }
        scrub_image(editor, reference, dict);
        report.images += 1;
        // Its samples are the content of something as well where they are drawn as that,
        // and nothing is written of them again.
        for entry in &mut self.streams {
            if entry.reference.num == reference.num {
                entry.content = Vec::new();
                entry.cuts = Vec::new();
            }
        }
    }

    fn enter(
        &mut self,
        editor: &mut DocumentEditor,
        placing: Placing<'_>,
        report: &mut RedactionReport,
    ) -> Option<usize> {
        let Placing {
            reference,
            dict,
            name,
            way,
            scope,
            at,
        } = placing;
        let index = self.stream_at(editor, (reference, &dict), (name, way), report)?;

        // 8.10.1: a form's own `/Resources` is what its content names things
        // in. A form that omits the dictionary inherits the scope that
        // invoked it, which is why the fallback is the caller's rather than
        // the page's.
        let own = Resolve::resolve_key(editor, &dict, Name::RESOURCES);
        let own = own.as_dict().cloned();
        let named_in = own.as_ref().map_or(at.named_in, |_| reference.num);

        // A placement already entered is the same placement again — two
        // `Do`s under one transform, or a form that invokes itself arriving
        // back where it started, which is what ends that recursion: whatever state it
        // has made by then, for a form is not drawn inside itself. Either
        // way the link is recorded, and a form that links to itself is one
        // that cannot be settled before what it draws, which is how that is known.
        let entry = self.streams.get_mut(index)?;
        let place = placement_key(at.begins.ctm);
        let state = state_key(&at.begins, entry.goes_by);
        let known = self
            .placed
            .get(&(reference.num, place, at.frame, named_in, state));
        let is_open = |node: &&usize| {
            let open = self.nodes.get(**node);
            open.is_some_and(|open| {
                let is_there = open.frame == at.frame && placement_key(open.begins.ctm) == place;
                open.stream == index && is_there
            })
        };
        if let Some(&node) = known.or_else(|| self.open.iter().find(is_open)) {
            return Some(node);
        }
        if entry.nodes.len() >= MAX_PLACEMENTS {
            entry.refused = true;
            return None;
        }

        let resources = own.unwrap_or_else(|| scope.clone());
        let fonts = fonts_in(editor, &resources);
        let frame = &self.frames[at.frame];
        let StreamPass {
            data,
            report: pass,
            uses,
            goes_by,
            marks,
            gone,
            words,
            ..
        } = cut_stream(
            editor,
            &resources,
            &entry.content,
            frame,
            &fonts,
            &at.begins,
            &mut report.warnings,
        );
        self.gone.join(gone);
        self.shown.extend(&words.shown);
        for warning in &pass.warnings {
            note(&mut report.warnings, warning.clone());
        }
        report.paths_left += pass.paths_left;
        let made = StreamCut {
            data,
            uses: uses.iter().map(|used| used.named.clone()).collect(),
            marks,
            words,
            taken: RedactionReport {
                warnings: Vec::new(),
                ..pass
            },
            covered: Covered::nothing(),
        };
        // A stream over budget holds no cuts: its placements are cut together, from
        // its content, once every one is known, and none of them reads a cut.
        let same = |cut: &StreamCut| cut.data == made.data && cut.uses == made.uses;
        let cut = match entry.cuts.iter().position(same) {
            Some(index) => index,
            None if entry.over_budget => 0,
            None if self.held.saturating_add(made.held()) > MAX_FORM_COPY_BYTES => {
                let freed: usize = entry.cuts.iter().map(StreamCut::held).sum();
                self.held = self.held.saturating_sub(freed);
                entry.cuts = Vec::new();
                entry.over_budget = true;
                0
            }
            None => {
                self.held = self.held.saturating_add(made.held());
                entry.cuts.push(made);
                entry.cuts.len() - 1
            }
        };

        let node = self.nodes.len();
        entry.nodes.push(node);
        self.nodes.push(Placement {
            stream: index,
            begins: at.begins.clone(),
            frame: at.frame,
            resources: resources.clone(),
            cut,
            children: Vec::new(),
            cell: at.cell,
        });
        let forms = at.depth.forms + 1;
        let within = Within {
            depth: Depth { forms, ..at.depth },
            named_in,
            ..at
        };
        self.open.push(node);
        let children = self.uses(editor, &resources, &uses, &within, report);
        // What it draws goes by what it had not set itself by then.
        let drawn = uses.iter().zip(&children);
        let drawn = drawn.map(|(used, child)| self.goes_by(used, *child));
        let goes_by = drawn.fold(goes_by, |parts, part| parts | part);
        self.open.pop();
        let entry = self.streams.get_mut(index)?;
        entry.goes_by |= goes_by;
        let state = state_key(&within.begins, entry.goes_by);
        let key = (reference.num, place, within.frame, named_in, state);
        self.placed.insert(key, node);
        if let Some(placement) = self.nodes.get_mut(node) {
            placement.children = children;
        }
        Some(node)
    }

    /// The images that went whole, by the numbers of their objects.
    pub(super) fn scrubbed(&self) -> impl Iterator<Item = u32> + '_ {
        self.scrubbed.iter().copied()
    }

    /// Whether the image `image` went whole.
    pub(super) fn has_scrubbed(&self, image: ObjRef) -> bool {
        self.scrubbed.contains(&image.num)
    }

    /// Whether anything went of the stream `stream` at any of the places it was measured at.
    pub(super) fn has_cut(&self, stream: ObjRef) -> bool {
        let met = self.by_number.get(&(stream.num, false));
        let met = met.and_then(|index| self.streams.get(*index));
        met.is_some_and(|met| met.over_budget || met.cuts.iter().any(StreamCut::removed))
    }

    /// What of the state a stream began in the placement `child` goes by, which it made by
    /// `used`.
    fn goes_by(&self, used: &XObjectUse, child: Option<usize>) -> Parts {
        let Some(node) = child else {
            // An image among them, that is not a stream here.
            let parts = match used.named.way {
                Way::Invoked => self.frames[PAGE].image_goes_by(),
                _ => Parts::NONE,
            };
            return parts.but(used.pen.own);
        };
        let stream = self.nodes.get(node).map(|node| node.stream);
        let stream = stream.and_then(|stream| self.streams.get(stream));
        let parts = match (used.named.way, stream) {
            // 8.7.3.1: a cell begins in the state the page does.
            (Way::Cell, _) => Parts::NONE,
            // One that draws itself goes by more than is known yet.
            _ if self.open.contains(&node) => Parts::ALL,
            (_, stream) => stream.map_or(Parts::ALL, |stream| stream.goes_by),
        };
        let parts = match used.named.way {
            Way::Masks => parts.but(Parts::NONE_OF_A_MASK),
            _ => parts,
        };
        parts.but(used.pen.own)
    }

    /// The state that the content of the page begins in, or the appearance that `frame` is
    /// of.
    pub(super) fn root(&self, frame: usize) -> Pen {
        let frame = &self.frames[frame];
        Pen {
            clip: frame.shown(),
            art: frame.options.line_art,
            ..Pen::default()
        }
    }

    /// The state that the group of a soft mask begins in, which is set in `pen`. What is
    /// painted through the mask is clipped as it is painted, and the mask is not where it
    /// is set: the clip is none of it. And it stands beside the rectangles as well, so that
    /// a path of the group is there for more than what it covers itself.
    fn behind_mask(&self, pen: &Pen, frame: usize) -> Pen {
        Pen {
            clip: self.frames[frame].shown(),
            art: match pen.art {
                LineArtMode::Touched => LineArtMode::Covered,
                art => art,
            },
            ..pen.clone()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `quad` at `size` times its own about `point`.
    fn sized(quad: &[(f64, f64); 4], point: (f64, f64), size: f64) -> [(f64, f64); 4] {
        quad.map(|(x, y)| {
            let (x, y) = (x - point.0, y - point.1);
            (point.0 + x * size, point.1 + y * size)
        })
    }

    /// What is over a rectangle at one of many sizes is over it at some, wherever the
    /// two and the point are; and one that is over it at some is at one of those, but
    /// where it only grazes it.
    #[test]
    fn what_keeps_its_size_is_over_a_rectangle_at_some_zoom() {
        // A generator of the test's own (SplitMix64), for the same shapes everywhere.
        let mut state = 7u64;
        let mut next = |most: u64| {
            state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = state;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            ((z ^ (z >> 31)) % most) as f64
        };
        let (mut over, mut grazed) = (0, 0);
        for _ in 0..400 {
            let point = (next(100), next(100));
            let (x, y, w, h) = (next(100), next(100), 1.0 + next(30), 1.0 + next(30));
            let slant = next(20) - 10.0;
            let quad = [
                (x, y),
                (x + w, y),
                (x + w + slant, y + h),
                (x + slant, y + h),
            ];
            let (x0, y0) = (next(100), next(100));
            let area = Rect {
                x0,
                y0,
                x1: x0 + 1.0 + next(30),
                y1: y0 + 1.0 + next(30),
            };
            let mut size = 1e-2;
            let mut is_seen = false;
            while size < 2e2 {
                is_seen |= quad_meets_rect(&sized(&quad, point, size), area);
                size *= 1.002;
            }
            let meets = meets_at_some_size(&quad, area, point);
            assert!(meets || !is_seen, "{quad:?} {area:?} {point:?}");
            over += usize::from(is_seen);
            grazed += usize::from(meets && !is_seen);
        }
        assert!(over > 100 && over < 300, "both are met: {over}");
        assert!(grazed < 10, "{grazed}");
    }

    /// The edges of that: a rectangle beside the point, one that begins where the way to
    /// the shape ends, one round the point, and ones that have no end.
    #[test]
    fn a_rectangle_is_met_in_the_direction_it_is_in() {
        let quad = [(10.0, -20.0), (30.0, -20.0), (30.0, -10.0), (10.0, -10.0)];
        let meets = |x0: f64, y0: f64, x1: f64, y1: f64| {
            let area = Redaction {
                area: Rect { x0, y0, x1, y1 },
                mark: false,
            };
            meets_at_some_size(&quad, area.rect(), (0.0, 0.0))
        };
        assert!(meets(100.0, -100.0, 110.0, -90.0), "far down the way to it");
        assert!(meets(0.5, -0.6, 0.6, -0.5), "and near");
        assert!(!meets(-10.0, -100.0, 0.0, 100.0), "left of the point");
        assert!(!meets(0.0, 0.0, 100.0, 100.0), "above it");
        assert!(!meets(300.0, -100.0, 400.0, 0.0), "touched at a corner");
        assert!(meets(299.0, -100.0, 400.0, 0.0));
        assert!(meets(-1.0, -1.0, 1.0, 1.0), "all of it shrinks into this");
        let (below, end) = (f64::NEG_INFINITY, f64::INFINITY);
        assert!(!meets(below, below, 0.0, end));
        assert!(!meets(below, 0.0, end, end));
        assert!(meets(200.0, below, end, end));
    }
}
