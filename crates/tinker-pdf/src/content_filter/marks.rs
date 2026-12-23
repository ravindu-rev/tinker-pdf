//! What the operators of a stream mark: the box of each paint where the stream is drawn,
//! as far as the clips in force let it show (8.5.4, 9.3.6).

use tinker_pdf_content::{Glyph, GraphicsState, PathSegment, TextObjects};
use tinker_pdf_raster::fill::FillScratch;
use tinker_pdf_render::GlyphSource;

use super::bounds::{bounds_of, corners, meet, union, Bounds, EVERYWHERE};
use crate::analysis::{
    mesh_box, outline_box, outline_path, path_box, pen_box, raster_path, stroke_style,
    STROKE_TOLERANCE,
};
use crate::resources::PageResources;

/// A pixel of a render at 72 dots to the inch, in points. One draws a stroke no thinner
/// than that (8.4.3.2), and what it paints of a glyph reaches less than one past its
/// outline: a mask of one stands on sixteenths of a pixel, and text drawn in the stripes
/// of a panel is spread over the two beside each.
const PIXEL: f64 = 1.0;

/// How far past its em box a glyph is taken to reach whose outline is not known, in ems:
/// one that no face is found for, and one of a font whose names are not at hand.
const PAST_UNKNOWN: f64 = 0.2;
const PAST_UNNAMED: f64 = 1.0;

/// Where paints are let through, and whose they are.
#[derive(Clone, Copy, Debug)]
struct Clip {
    /// The box of the clip, `None` of one that lets nothing through.
    bounds: Option<Bounds>,
    /// Whether what is painted is a mask's, of a stream that nothing is told of: it is
    /// no paint of the operator at hand, which draws that.
    is_masking: bool,
}

/// What the glyphs a text object shows in the clipping modes clip by at its `ET` (9.3.6).
#[derive(Clone, Copy, Debug, Default)]
struct Clipping {
    is_asked: bool,
    bounds: Option<Bounds>,
}

/// The boxes of what is painted, one paint after another.
pub(super) struct Marks {
    clip: Clip,
    /// The clip at each save, form and mask that is open.
    saved: Vec<Clip>,
    texts: TextObjects<Clipping>,
    scratch: FillScratch,
}

impl Marks {
    pub(super) fn new() -> Marks {
        Marks {
            clip: Clip {
                bounds: Some(EVERYWHERE),
                is_masking: false,
            },
            saved: Vec::new(),
            texts: TextObjects::default(),
            scratch: FillScratch::new(),
        }
    }

    /// The box of what shows of a paint in `own`, and whether anything does: `own` itself
    /// where the clip lets nothing of that through. `None` of one that is of no operator at
    /// hand.
    pub(super) fn shows(&self, own: Bounds) -> Option<(Bounds, bool)> {
        let shown = self.clip.bounds.and_then(|clip| meet(clip, own));
        let shown = shown.map_or((own, false), |shown| (shown, true));
        (!self.clip.is_masking).then_some(shown)
    }

    /// The box of what the clips in force let through; `None` where that is nothing.
    pub(super) fn clip(&self) -> Option<Bounds> {
        self.clip.bounds
    }

    pub(super) fn save(&mut self) {
        self.saved.push(self.clip);
        self.texts.save();
    }

    pub(super) fn restore(&mut self) {
        self.clip = self.saved.pop().unwrap_or(self.clip);
        self.texts.restore();
    }

    /// A form is about to run (8.10.1).
    pub(super) fn begin_form(&mut self) {
        self.saved.push(self.clip);
        self.texts.enter();
    }

    /// The group of a mask is (11.6.5.2), which no clip around it is of; one that a stream
    /// sets nothing is told of where that `is_untold`.
    pub(super) fn begin_mask(&mut self, is_untold: bool) {
        self.begin_form();
        self.clip = Clip {
            bounds: Some(EVERYWHERE),
            is_masking: self.clip.is_masking || is_untold,
        };
    }

    /// The last of those has run.
    pub(super) fn end_stream(&mut self) {
        self.clip = self.saved.pop().unwrap_or(self.clip);
        self.texts.leave();
    }

    /// What is painted from here on shows only inside `path` too.
    pub(super) fn clips(&mut self, path: &[PathSegment]) {
        if !path.is_empty() {
            self.clips_to(Marks::filled(path));
        }
    }

    fn clips_to(&mut self, bounds: Option<Bounds>) {
        let clip = self.clip.bounds.zip(bounds);
        self.clip.bounds = clip.and_then(|(clip, bounds)| meet(clip, bounds));
    }

    pub(super) fn begin_text(&mut self) {
        self.texts.begin();
    }

    pub(super) fn end_text(&mut self) {
        let Clipping { is_asked, bounds } = self.texts.end();
        if is_asked {
            self.clips_to(bounds);
        }
    }

    /// The box of a glyph shown in `state`, whose font is of `names` where those are at
    /// hand: its em box, whether or not it paints, and all of its outline.
    pub(super) fn glyph(
        &mut self,
        glyph: &Glyph,
        state: &GraphicsState,
        names: Option<&PageResources>,
    ) -> Option<Bounds> {
        let em = em_box(glyph)?;
        let mode = state.text.render_mode;
        if !mode.paints() && !mode.clips() {
            return Some(em);
        }
        let m = &glyph.transform;
        let past = |ems: f64| (ems * (m.a.abs() + m.c.abs()), ems * (m.b.abs() + m.d.abs()));
        let bounds = match names.map(|names| names.outline(glyph.font_id, glyph.code)) {
            None => Some(grown(em, past(PAST_UNNAMED))),
            Some(None) => Some(grown(em, past(PAST_UNKNOWN))),
            Some(Some(outline)) => {
                let own = outline_box(&outline, m);
                let pen = own.filter(|_| mode.strokes()).and_then(|_| {
                    let path = outline_path(&outline, m);
                    let style = stroke_style(state);
                    pen_box(&mut self.scratch, &path, own, style, state, PIXEL)
                });
                let painted = [own, pen].into_iter().flatten();
                let past = |own| grown(Bounds::from(own), (PIXEL, PIXEL));
                Some(painted.map(past).fold(em, union))
            }
        };
        if mode.clips() {
            let clipping = self.texts.gathered();
            clipping.is_asked = true;
            clipping.bounds = match (clipping.bounds, bounds) {
                (Some(clip), Some(bounds)) => Some(union(clip, bounds)),
                (clip, bounds) => clip.or(bounds),
            };
        }
        bounds
    }

    /// The box of a glyph that a procedure draws (9.6.5), beside what that paints.
    pub(super) fn procedure(glyph: &Glyph) -> Option<Bounds> {
        em_box(glyph)
    }

    /// The box of `path` as it is filled. One that nothing begins (8.5.2.1) goes on from
    /// wherever a render does, which is nowhere on the page that is known here.
    pub(super) fn filled(path: &[PathSegment]) -> Option<Bounds> {
        match path.first() {
            None | Some(PathSegment::MoveTo { .. }) => path_box(path).map(Bounds::from),
            Some(_) => Some(EVERYWHERE),
        }
    }

    /// The box of `path` as it is stroked in `state`.
    pub(super) fn stroked(
        &mut self,
        path: &[PathSegment],
        state: &GraphicsState,
    ) -> Option<Bounds> {
        if Marks::filled(path) == Some(EVERYWHERE) {
            return Some(EVERYWHERE);
        }
        let (own, path) = (path_box(path), raster_path(path));
        let style = stroke_style(state);
        let bounds = pen_box(&mut self.scratch, &path, own, style, state, PIXEL);
        // One with neither a length nor a cap paints nothing where it is.
        let bounds = bounds.or(own)?;
        // Its points are moved to the grid of the pixels, half a one at most, and its width
        // is made whole ones (10.7.5).
        let is_adjusted = state.stored_parameters().stroke_adjustment == Some(true);
        let past = STROKE_TOLERANCE + if is_adjusted { PIXEL } else { 0.0 };
        Some(grown(bounds.into(), (past, past)))
    }

    /// The box of the unit square of `state`, which an image is drawn in (8.9.5.2).
    pub(super) fn image(state: &GraphicsState) -> Option<Bounds> {
        let square = corners([0.0, 0.0, 1.0, 1.0]);
        let square = square.map(|(x, y)| state.ctm.apply(x, y));
        bounds_of(square).filter(|_| state.ctm.is_finite())
    }

    /// The box of what `sh` paints (8.7.4.2): all the clip lets through, and of a mesh what
    /// that is made of. `names` has the shading, where it is at hand.
    pub(super) fn shading(
        name: &[u8],
        state: &GraphicsState,
        names: Option<&PageResources>,
    ) -> Option<Bounds> {
        let shading = names.and_then(|names| names.shading(name).ok().flatten());
        match shading.as_ref().and_then(|shading| shading.mesh()) {
            Some(mesh) => mesh_box(mesh, &state.ctm).map(Bounds::from),
            None => Some(EVERYWHERE),
        }
    }
}

/// The em box of `glyph` where it is drawn; `None` of one that is nowhere.
fn em_box(glyph: &Glyph) -> Option<Bounds> {
    let quad = glyph.em_box();
    let bounds = bounds_of([quad.ll, quad.lr, quad.ur, quad.ul]);
    bounds.filter(|_| quad.is_finite())
}

/// A box that reaches `across` further to the left and the right, and `up` further up and
/// down.
fn grown([x0, y0, x1, y1]: Bounds, (across, up): (f64, f64)) -> Bounds {
    [x0 - across, y0 - up, x1 + across, y1 + up]
}
