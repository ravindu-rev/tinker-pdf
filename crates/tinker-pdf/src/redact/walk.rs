//! What a page draws beyond its own content, followed and measured: the forms its
//! operators draw, the groups of the soft masks they set, the cells of the tiling
//! patterns they paint with, and the appearances of its annotations.
//!
//! Nothing is written while it is walked. Every placement is cut from the stream as it
//! was, and only when all of them are known is it decided which of them share a stream
//! and which need one of their own ([`super::settle`]).

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

use tinker_pdf_cos::{Dict, DocumentEditor, Name, ObjRef, Rect, Resolve};
use tinker_pdf_render::MAX_PATTERN_DEPTH;

use super::cells::{resolve_tiling_cell, Lattice};
use super::{
    carries, cut_stream, fonts_in, form_matrix, note, placement_key, quad_meets_rect,
    resolve_mask_group, resolve_xobject, scrub_image, AppearanceAt, Matrix, Named, PlacementKey,
    Redaction, RedactionReport, RedactionWarning, XObjectUse, MAX_FORM_COPY_BYTES, MAX_FORM_DEPTH,
    MAX_PLACEMENTS,
};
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
}

impl Frame {
    /// The rectangles `areas` for what stands on the page as it is.
    pub(super) fn page(areas: &[Redaction]) -> Frame {
        Frame {
            views: vec![Matrix::IDENTITY],
            about: None,
            areas: areas.iter().map(Redaction::rect).collect(),
        }
    }

    /// Whether nothing is measured in it: there is no rectangle, or it is seen under none.
    pub(super) fn is_empty(&self) -> bool {
        self.areas.is_empty() || self.views.is_empty()
    }

    /// Whether the quadrilateral `quad` of the root's space is under a rectangle
    /// anywhere it is seen.
    pub(super) fn covers(&self, quad: &[(f64, f64); 4]) -> bool {
        self.views.iter().any(|view| {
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

    /// Whether a rectangle covers the unit square an image was drawn into under `ctm`
    /// (8.9.5.2), anywhere it is seen.
    ///
    /// One that is turned or skewed counts as covered wherever it stands: over-removing
    /// it is the safe direction.
    pub(super) fn covers_unit_square(&self, ctm: Matrix) -> bool {
        self.views.iter().any(|view| {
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
/// group or a tiling pattern's cell.
pub(super) struct Drawn {
    pub(super) reference: ObjRef,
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
}

/// One outcome of cutting a stream.
pub(super) struct StreamCut {
    pub(super) data: Vec<u8>,
    /// What each thing `data` draws is named by, and where, so that it can be pointed at
    /// a copy afterwards.
    pub(super) uses: Vec<Named>,
    pub(super) glyphs: usize,
    pub(super) operations: usize,
    /// Inline images the cut scrubbed (8.9.7). A change as much as a glyph
    /// removed: a cut that scrubbed one and removed no glyph still has to be
    /// written, or the samples stay in the file.
    pub(super) images: usize,
}

impl StreamCut {
    /// Whether the cut removed anything — a glyph or an inline image.
    pub(super) fn removed(&self) -> bool {
        self.glyphs > 0 || self.images > 0
    }

    /// The memory it is held in.
    fn held(&self) -> usize {
        let places = |used: &Named| used.at.len() * size_of::<Range<usize>>();
        let uses = self.uses.iter().map(|used| used.name.len() + places(used));
        self.data.len() + uses.sum::<usize>()
    }
}

/// One placement of a stream: under which transform, and what it drew.
pub(super) struct Placement {
    /// Index into [`Walk::streams`].
    pub(super) stream: usize,
    /// The transform mapping the stream's space to its root's, its `/Matrix`
    /// included.
    pub(super) ctm: Matrix,
    /// The [`Frame`] it is measured in.
    pub(super) frame: usize,
    /// What its content names things in: its own `/Resources`, or the scope that
    /// drew it when it has none (8.10.1).
    pub(super) resources: Dict,
    /// Index into the stream's [`Drawn::cuts`].
    pub(super) cut: usize,
    /// The placement each thing it draws made, when the walk entered one.
    pub(super) children: Vec<Option<usize>>,
    pub(super) kind: Kind,
}

/// What a stream was entered as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    /// A form, a soft mask's group or an appearance.
    Form,
    /// The cell of a tiling pattern, at every tile under a rectangle.
    Cell,
    /// A cell whose tiles under the rectangles could not be told, or were too many, cut
    /// as if it were under one whole.
    WholeCell,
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
#[derive(Clone, Copy)]
pub(super) struct Within {
    /// Its own space to its root's.
    pub(super) ctm: Matrix,
    pub(super) frame: usize,
    pub(super) depth: Depth,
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
    kind: Kind,
}

/// What a [`Frame`] is seen at, bit for bit, as a placement is told from another: its
/// views and the point it is seen about.
type ViewsKey = (Vec<PlacementKey>, Option<(u64, u64)>);

/// The [`Frame`] of the page's content.
pub(super) const PAGE: usize = 0;
/// The one whose rectangle is all there is, for what cannot be measured.
const EVERYTHING: usize = 1;

/// Every placement of every stream one page draws, measured and not yet written.
///
/// Placements are told apart by the object, the transform and the frame it is under: a
/// form that invokes itself arrives back at a placement already entered, and a form drawn
/// somewhere else arrives under a different matrix and is a placement of its own.
pub(super) struct Walk {
    /// Every stream met, in the order first met.
    pub(super) streams: Vec<Drawn>,
    /// Object number to index into `streams`.
    by_number: HashMap<u32, usize>,
    /// Every placement, in the order entered.
    pub(super) nodes: Vec<Placement>,
    /// The placement guard.
    placed: HashMap<(u32, PlacementKey, usize), usize>,
    /// The frames met, each once.
    pub(super) frames: Vec<Frame>,
    by_views: HashMap<ViewsKey, usize>,
    /// Images already scrubbed, so one image is reported once however many
    /// placements asked for it.
    scrubbed: HashSet<u32>,
    /// The memory every cut held in [`Drawn::cuts`] takes, against
    /// [`MAX_FORM_COPY_BYTES`].
    held: usize,
}

impl Walk {
    pub(super) fn new(areas: &[Redaction]) -> Walk {
        let everything = Redaction {
            area: Rect {
                x0: f64::MIN,
                y0: f64::MIN,
                x1: f64::MAX,
                y1: f64::MAX,
            },
            mark: false,
        };
        Walk {
            streams: Vec::new(),
            by_number: HashMap::new(),
            nodes: Vec::new(),
            placed: HashMap::new(),
            frames: vec![Frame::page(areas), Frame::page(&[everything])],
            by_views: HashMap::from([((vec![placement_key(Matrix::IDENTITY)], None), PAGE)]),
            scrubbed: HashSet::new(),
            held: 0,
        }
    }

    /// The frame of a root that is seen at each of `views`, and at every size there about
    /// the point `about`, where there is one.
    fn frame(&mut self, views: Vec<Matrix>, about: Option<(f64, f64)>) -> usize {
        let key = views.iter().map(|view| placement_key(*view)).collect();
        let key = (key, about.map(|(x, y)| (x.to_bits(), y.to_bits())));
        let areas = Rc::clone(&self.frames[PAGE].areas);
        *self.by_views.entry(key).or_insert_with(|| {
            self.frames.push(Frame {
                views,
                about,
                areas,
            });
            self.frames.len() - 1
        })
    }

    /// Follows what the stream `within` draws by `uses`, returning for each the
    /// placement it made, if any.
    ///
    /// A form is cut the way the page was, with the transform in force at the
    /// `Do` as its starting one — the rectangles stay in page space, so the
    /// form's own coordinates are brought into it rather than the other way
    /// round. An image the redaction covers is scrubbed here and now: it is
    /// replaced whole or not at all, so its placements need no copies.
    pub(super) fn uses(
        &mut self,
        editor: &mut DocumentEditor,
        resources: &Dict,
        uses: &[XObjectUse],
        within: Within,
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
        within: Within,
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
                    let covered = self.frames[within.frame].covers_unit_square(used.ctm);
                    if covered && self.scrubbed.insert(reference.num) {
                        scrub_image(editor, reference, &dict);
                        report.images += 1;
                    }
                    return None;
                }
                if subtype != Some(editor.intern(b"Form")) {
                    return None;
                }
                (reference, dict)
            }
        };
        let ctm = form_matrix(editor, &dict).then(used.ctm);
        let placing = Placing {
            reference,
            dict,
            name: &used.named.name,
            way: used.named.way,
            scope: resources,
            at: Within { ctm, ..within },
            kind: Kind::Form,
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
        within: Within,
        report: &mut RedactionReport,
    ) -> Option<usize> {
        if within.depth.cells >= MAX_PATTERN_DEPTH || self.frames[PAGE].is_empty() {
            return None;
        }
        let (reference, dict) = resolve_tiling_cell(editor, resources, &used.named.name)?;
        let index = self.stream_at(editor, reference, &dict, (&used.named.name, Way::Cell))?;
        let lattice = Lattice::read(editor, &dict);
        let painter = &self.frames[within.frame];
        let mut bases = Vec::new();
        if !painter.is_empty() {
            bases.push(Matrix::IDENTITY);
            bases.extend(painter.views.iter().map(|view| within.ctm.then(*view)));
        }
        let entry = self.streams.get_mut(index)?;
        let lattice = lattice.filter(|_| painter.about.is_none());
        let (views, is_measured) = lattice.map_or((Vec::new(), false), |lattice| {
            lattice.tiles(&bases, &painter.areas, &mut entry.tiles)
        });
        if !is_measured && carries(&entry.content) {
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
                ctm: Matrix::IDENTITY,
                frame: match is_measured {
                    true => self.frame(views, None),
                    false => EVERYTHING,
                },
                depth: Depth {
                    forms: 0,
                    cells: within.depth.cells + 1,
                },
            },
            kind: match is_measured {
                true => Kind::Cell,
                false => Kind::WholeCell,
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
        let placing = Placing {
            reference: appearance.stream,
            dict: appearance.dict.clone(),
            name: &name,
            way: Way::Appearance,
            scope: page_resources,
            at: Within {
                ctm: appearance.matrix.then(appearance.fit),
                frame,
                depth: Depth::default(),
            },
            kind: Kind::Form,
        };
        self.enter(editor, placing, report)
    }

    /// The place of the stream `reference` among those met, before or now.
    fn stream_at(
        &mut self,
        editor: &DocumentEditor,
        reference: ObjRef,
        dict: &Dict,
        (name, way): (&[u8], Way),
    ) -> Option<usize> {
        if let Some(index) = self.by_number.get(&reference.num) {
            return Some(*index);
        }
        // The bytes this editor has **now**, not the file's: an
        // earlier redaction of this page, or of another page that
        // draws the same form, is an edit this one must keep.
        let content = editor.stream_bytes(reference)?;
        let index = self.streams.len();
        self.streams.push(Drawn {
            reference,
            name: name.to_vec(),
            way,
            dict: dict.clone(),
            content,
            cuts: Vec::new(),
            nodes: Vec::new(),
            refused: false,
            over_budget: false,
            tiles: HashSet::new(),
        });
        self.by_number.insert(reference.num, index);
        Some(index)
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
            kind,
        } = placing;
        let index = self.stream_at(editor, reference, &dict, (name, way))?;

        // A placement already entered is the same placement again — two
        // `Do`s under one transform, or a form that invokes itself arriving
        // back where it started, which is what ends that recursion. Either
        // way the link is recorded, and a form that links to itself is one
        // that cannot be settled before what it draws, which is how that is known.
        let key = (reference.num, placement_key(at.ctm), at.frame);
        if let Some(&node) = self.placed.get(&key) {
            return Some(node);
        }
        let entry = self.streams.get_mut(index)?;
        if entry.nodes.len() >= MAX_PLACEMENTS {
            entry.refused = true;
            return None;
        }

        // 8.10.1: a form's own `/Resources` is what its content names things
        // in. A form that omits the dictionary inherits the scope that
        // invoked it, which is why the fallback is the caller's rather than
        // the page's.
        let resources = Resolve::resolve_key(editor, &dict, Name::RESOURCES)
            .as_dict()
            .cloned()
            .unwrap_or_else(|| scope.clone());
        let fonts = fonts_in(editor, &resources);
        let (data, pass, uses) = cut_stream(
            editor,
            &resources,
            &entry.content,
            &self.frames[at.frame],
            &fonts,
            at.ctm,
            &mut report.warnings,
        );
        for warning in pass.warnings {
            note(&mut report.warnings, warning);
        }
        let made = StreamCut {
            data,
            uses: uses.iter().map(|used| used.named.clone()).collect(),
            glyphs: pass.glyphs,
            operations: pass.operations,
            images: pass.images,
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
            ctm: at.ctm,
            frame: at.frame,
            resources: resources.clone(),
            cut,
            children: Vec::new(),
            kind,
        });
        self.placed.insert(key, node);

        let forms = at.depth.forms + 1;
        let within = Within {
            depth: Depth { forms, ..at.depth },
            ..at
        };
        let children = self.uses(editor, &resources, &uses, within, report);
        if let Some(placement) = self.nodes.get_mut(node) {
            placement.children = children;
        }
        Some(node)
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
