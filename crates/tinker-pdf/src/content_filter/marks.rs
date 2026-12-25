//! What the operators of a stream mark: the box of each paint where the stream is drawn,
//! as far as the clips in force let it show (8.5.4, 9.3.6).

use tinker_pdf_content::text::rectangles;
use tinker_pdf_content::{Glyph, GraphicsState, Matrix, PathSegment, TextObjects};
use tinker_pdf_raster::fill::FillScratch;
use tinker_pdf_render::GlyphSource;

use super::bounds::{bounds_of, corners, holds, meet, union, Bounds, EVERYWHERE};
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

/// How many holes in a clip are held.
const MAX_HOLES: usize = 4;

/// What the clips in force let through, as far as boxes say it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Through {
    /// The box of that; `None` where it is nothing.
    bounds: Option<Bounds>,
    /// Boxes in which nothing of that is let through: of the clips by two rectangles, one in
    /// the other, that go by the even-odd rule (8.5.3.3.3).
    holes: [Option<Bounds>; MAX_HOLES],
}

impl Through {
    /// All there is.
    pub(super) const ALL: Through = Through {
        bounds: Some(EVERYWHERE),
        holes: [None; MAX_HOLES],
    };

    /// The box of what is let through; `None` where that is nothing.
    pub(crate) fn bounds(&self) -> Option<Bounds> {
        self.bounds
    }

    /// Whether nothing in `area` is let through, but for its sides, for that is left out.
    pub(crate) fn leaves_out(&self, area: Bounds) -> bool {
        self.holes.iter().flatten().any(|hole| holds(*hole, area))
    }

    /// The box of what shows of a paint in `own`; `None` where that is nothing. Where the
    /// side of a clip is in a pixel, that shows of what is on both sides: so all is taken to
    /// show of a paint as near as that to what is let through.
    fn shown(&self, own: Bounds) -> Option<Bounds> {
        let near = grown(own, (PIXEL, PIXEL));
        let bounds = self.bounds.filter(|_| !self.leaves_out(near))?;
        meet(bounds, near).map(|_| meet(bounds, own).unwrap_or(own))
    }

    /// Only what is in `path` is let through any more: nothing, where it is of points alone that
    /// no segment leads on from, for those enclose none and mark none (8.5.3.3.1).
    fn clip(&mut self, path: &[PathSegment], even_odd: bool) {
        let is_point = |segment: &PathSegment| matches!(segment, PathSegment::MoveTo { .. });
        self.meet(Marks::filled(path).filter(|_| !path.iter().all(is_point)));
        let hole = even_odd.then(|| hole(path)).flatten();
        let mut free = self.holes.iter_mut().filter(|held| held.is_none());
        if let (Some(free), Some(_)) = (free.next(), hole) {
            *free = hole;
        }
    }

    fn meet(&mut self, bounds: Option<Bounds>) {
        let both = self.bounds.zip(bounds);
        self.bounds = both.and_then(|(own, bounds)| meet(own, bounds));
    }
}

/// What a path of two rectangles leaves out of the one where the other is in that, under the
/// even-odd rule.
fn hole(path: &[PathSegment]) -> Option<Bounds> {
    let (rectangles, true) = rectangles(path) else {
        return None;
    };
    let [first, second] = <[_; 2]>::try_from(rectangles).ok()?.map(Bounds::from);
    match (holds(first, second), holds(second, first)) {
        (true, _) => Some(second),
        (_, true) => Some(first),
        _ => None,
    }
}

/// Where paints are let through, and whose they are.
#[derive(Clone, Copy, Debug)]
struct Clip {
    through: Through,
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
                through: Through::ALL,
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
        let shown = self.clip.through.shown(own);
        let shown = shown.map_or((own, false), |shown| (shown, true));
        (!self.clip.is_masking).then_some(shown)
    }

    /// What the clips in force let through.
    pub(super) fn through(&self) -> Through {
        self.clip.through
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
            through: Through::ALL,
            is_masking: self.clip.is_masking || is_untold,
        };
    }

    /// The last of those has run.
    pub(super) fn end_stream(&mut self) {
        self.clip = self.saved.pop().unwrap_or(self.clip);
        self.texts.leave();
    }

    /// What is painted from here on shows only inside `path` too.
    pub(super) fn clips(&mut self, path: &[PathSegment], even_odd: bool) {
        if !path.is_empty() {
            self.clip.through.clip(path, even_odd);
        }
    }

    pub(super) fn begin_text(&mut self) {
        self.texts.begin();
    }

    pub(super) fn end_text(&mut self) {
        let Clipping { is_asked, bounds } = self.texts.end();
        if is_asked {
            self.clip.through.meet(bounds);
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
        let bounds = match names.map(|names| names.outline(glyph.font_id, glyph.code)) {
            None => Some(past_em(em, m, PAST_UNNAMED)),
            Some(None) => Some(past_em(em, m, PAST_UNKNOWN)),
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

/// The box that a glyph is taken to paint in whose outline is not known.
pub(crate) fn unknown_box(glyph: &Glyph) -> Option<Bounds> {
    Some(past_em(em_box(glyph)?, &glyph.transform, PAST_UNKNOWN))
}

/// The box `em` of a glyph that `m` places, and `ems` ems more on every side.
fn past_em(em: Bounds, m: &Matrix, ems: f64) -> Bounds {
    let (across, up) = (m.a.abs() + m.c.abs(), m.b.abs() + m.d.abs());
    grown(em, (ems * across, ems * up))
}

/// A box that reaches `across` further to the left and the right, and `up` further up and
/// down.
fn grown([x0, y0, x1, y1]: Bounds, (across, up): (f64, f64)) -> Bounds {
    [x0 - across, y0 - up, x1 + across, y1 + up]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The path of `each`, one rectangle after another.
    fn path(each: &[Bounds]) -> Vec<PathSegment> {
        let segments = each.iter().flat_map(|bounds| {
            let [(x, y), rest @ ..] = corners(*bounds);
            let begins = std::iter::once(PathSegment::MoveTo { x, y });
            let lines = rest.map(|(x, y)| PathSegment::LineTo { x, y });
            begins.chain(lines).chain([PathSegment::Close])
        });
        segments.collect()
    }

    /// What is let through is the box of each clip, and under the even-odd rule not what is in
    /// it of a second rectangle (8.5.3.3.3); of a paint within a pixel of that all shows.
    #[test]
    fn a_clip_lets_a_box_through_and_leaves_one_out() {
        let through = |each: &[Bounds], even_odd: bool| {
            let mut through = Through::ALL;
            through.clip(&path(each), even_odd);
            through
        };
        let [outer, inner] = [[0.0, 0.0, 100.0, 100.0], [20.0, 20.0, 60.0, 60.0]];
        for each in [[outer, inner], [inner, outer]] {
            let ring = through(&each, true);
            assert_eq!(ring.bounds(), Some(outer));
            assert!(ring.leaves_out(inner) && ring.leaves_out([30.0, 20.0, 40.0, 60.0]));
            assert!(!ring.leaves_out([19.0, 20.0, 60.0, 60.0]));
            assert_eq!(ring.shown([22.0, 22.0, 58.0, 58.0]), None);
            for own in [inner, [20.5, 30.0, 40.0, 40.0], [10.0, 30.0, 40.0, 40.0]] {
                assert_eq!(ring.shown(own), Some(own));
            }
            // By the other rule there is no more to it than its box.
            let whole = through(&each, false);
            assert_eq!(whole.bounds(), Some(outer));
            assert!(!whole.leaves_out(inner));
        }
        // One rectangle, two of which neither is in the other, and three leave nothing out.
        let across = [50.0, 50.0, 150.0, 70.0];
        for each in [&[outer][..], &[outer, across], &[outer, inner, inner]] {
            assert!(!through(each, true).leaves_out(inner), "{each:?}");
        }

        let clip = through(&[outer], false);
        let shown = |x: f64| clip.shown([x, 10.0, x + 20.0, 20.0]);
        assert_eq!(shown(90.0), Some([90.0, 10.0, 100.0, 20.0]));
        assert_eq!(shown(100.6), Some([100.6, 10.0, 120.6, 20.0]));
        assert_eq!(shown(101.5), None);

        // What one clip leaves out another does not bring back, however many there are.
        let mut each = through(&[outer, inner], true);
        for at in 0..2 * MAX_HOLES {
            each.clip(&path(&[outer, [at as f64, 0.0, 90.0, 10.0]]), true);
        }
        assert!(each.leaves_out(inner));
        assert_eq!(each.bounds(), Some(outer));
        each.clip(&path(&[across]), false);
        assert_eq!(each.bounds(), Some([50.0, 50.0, 100.0, 70.0]));
        each.meet(None);
        assert_eq!((each.bounds(), each.shown(outer)), (None, None));

        // A point that nothing leads on from is no pixel of one that is closed, or drawn to.
        let point = PathSegment::MoveTo { x: 5.0, y: 5.0 };
        let through = |path: &[PathSegment]| {
            let mut through = Through::ALL;
            through.clip(path, false);
            through.shown(outer)
        };
        assert_eq!(through(&[point.clone(), point.clone()]), None);
        for more in [PathSegment::Close, PathSegment::LineTo { x: 5.0, y: 5.0 }] {
            assert_eq!(through(&[point.clone(), more]), Some([5.0; 4]));
        }
    }
}
