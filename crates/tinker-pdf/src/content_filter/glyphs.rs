//! A Type 3 glyph drawn by what shows it (9.6.5): its procedure written out where the
//! glyph stands, or a form that is one (`docs/design/page-objects.md`, "The filter").

use tinker_pdf_content::{
    write_operation, GraphicsState, Matrix, Operation, PathSegment, Token, MAX_SAVED_STATES,
};
use tinker_pdf_cos::{Dict, DocumentEditor, Name, ObjRef, Object};

use super::bounds::{bounds_of, inverse, is_bounded, Bounds, EVERYWHERE};

/// How long a procedure may be that is written out wherever its glyph is shown, in
/// bytes: as long as 8.9.7 has an inline image be. A longer one is a form.
const MAX_WRITTEN_OUT: usize = 1 << 12;

/// How many ems the box of a form reaches past what is painted in it, at the least; and
/// how many from the origin where that is not known to end.
const EMS_AROUND: f64 = 4.0;
const EMS_EVERYWHERE: f64 = 65_536.0;

/// How far one drawing of a glyph is from another of the same, by rounding alone.
const NEAR: f64 = 1e-6;

/// What draws, where a glyph stands, what its procedure drew there.
pub(crate) struct Flat {
    /// Its operators, which leave the graphics state as it was; none where nothing is
    /// drawn.
    pub(crate) content: Vec<u8>,
    /// The form they draw it by, where they do: it is kept where they stand
    /// ([`Running::keeps`](super::Running::keeps)).
    pub(crate) form: Option<ObjRef>,
    /// What takes the space of the glyph to that of the stream, the box in it of all
    /// that is painted, and in how many paints.
    pub(crate) to_user: Matrix,
    pub(crate) bounds: Option<Bounds>,
    pub(crate) paints: usize,
}

/// The procedure of a glyph, as it runs in a stream of its own.
pub(super) struct Procedure {
    to_user: Matrix,
    /// What takes the space that paths are told in to that of the glyph.
    back: Option<Matrix>,
    /// How many units of its space an em has.
    em: f64,
    /// The resources its font brings, by the object they are, or `None` within it where
    /// they are written in the font; `None` where it brings none, and its names stand in
    /// those of what shows it.
    pub(super) resources: Option<Option<ObjRef>>,
    /// Whether the device spaces are what they are to what shows it (8.6.5.6).
    is_alike: bool,
    /// Whether its operators do the same written where the glyph stands.
    is_plain: bool,
    /// Whether a path or a clip waits for an operator that paints.
    is_path: bool,
    paints: usize,
    bounds: Option<Bounds>,
}

impl Procedure {
    /// Of a glyph shown in `state`, whose font has the matrix `units`.
    pub(super) fn new(
        to_user: Matrix,
        units: Option<Matrix>,
        state: &GraphicsState,
        resources: Option<Option<ObjRef>>,
        is_alike: bool,
    ) -> Procedure {
        let least = |m: Matrix| m.a.abs().max(m.b.abs()).min(m.c.abs().max(m.d.abs()));
        let em = units.map(least).map_or(0.0, f64::recip);
        // A pattern the text is painted with stands in the space of the stream that
        // paints with it (8.7.3.1).
        let has_pattern = state.fill_pattern.is_some() || state.stroke_pattern.is_some();
        Procedure {
            to_user,
            back: inverse(&state.ctm),
            em: match em.is_normal() {
                true => em,
                false => 1000.0,
            },
            resources,
            is_alike,
            is_plain: !has_pattern,
            is_path: false,
            paints: 0,
            bounds: None,
        }
    }

    /// Its next operator is `operation`, where `saves` saves are open in it, and is
    /// taken out unless it `stays`.
    pub(super) fn reads(&mut self, operation: &Operation<'_>, saves: usize, stays: bool) {
        let is_plain = match operation.operator {
            b"q" => saves < MAX_SAVED_STATES,
            b"Q" => saves > 0,
            b"cm" | b"w" | b"J" | b"j" | b"M" | b"d" | b"i" | b"BI" => true,
            b"m" | b"l" | b"c" | b"v" | b"y" | b"h" | b"re" | b"W" | b"W*" => {
                self.is_path = true;
                true
            }
            b"f" | b"F" | b"f*" | b"B" | b"B*" | b"b" | b"b*" | b"S" | b"s" | b"n" => {
                self.is_path = false;
                true
            }
            b"g" | b"G" | b"rg" | b"RG" | b"k" | b"K" => self.is_alike || !stays,
            b"" => saves == 0 && !self.is_path && operation.written.trim_ascii().is_empty(),
            _ => !stays,
        };
        self.is_plain &= is_plain && operation.complete;
    }

    /// Whether its font has resources of its own.
    pub(super) fn has_own(&self) -> bool {
        self.resources.is_some()
    }

    /// It draws an image that is no stencil mask, whose colours stand in the spaces of
    /// its own resources.
    pub(super) fn draws_colours(&mut self) {
        self.is_plain = false;
    }

    /// It paints in `state` with a pen that reaches `pen`: what has its corners at
    /// `points`, or anything where there are none given.
    pub(super) fn paints(
        &mut self,
        points: Option<&[(f64, f64)]>,
        pen: f64,
        state: &GraphicsState,
    ) {
        let bounds = match self.back.zip(points) {
            Some((back, points)) => {
                let to_glyph = state.ctm.then(&back);
                let across = pen * (to_glyph.a.abs() + to_glyph.c.abs());
                let up = pen * (to_glyph.b.abs() + to_glyph.d.abs());
                let bounds = bounds_of(points.iter().map(|&(x, y)| back.apply(x, y)));
                let Some([x0, y0, x1, y1]) = bounds else {
                    return;
                };
                [x0 - across, y0 - up, x1 + across, y1 + up]
            }
            None => EVERYWHERE,
        };
        self.paints = self.paints.saturating_add(1);
        let [x0, y0, x1, y1] = match is_bounded(&bounds) {
            true => bounds,
            false => EVERYWHERE,
        };
        let [u0, v0, u1, v1] = self.bounds.unwrap_or([x0, y0, x1, y1]);
        self.bounds = Some([u0.min(x0), v0.min(y0), u1.max(x1), v1.max(y1)]);
    }

    /// Whether nothing takes the space the glyph is shown in back to its own, so that
    /// no area of that is any there.
    pub(super) fn is_flat(&self) -> bool {
        self.back.is_none()
    }

    /// Whether `data`, what it comes to, is written out where the glyph stands.
    pub(super) fn is_written_out(&self, data: &[u8]) -> bool {
        self.is_plain && data.len() <= MAX_WRITTEN_OUT
    }

    /// `content`, which draws it, and what is known of what it paints.
    pub(super) fn drawn_by(&self, content: Vec<u8>, form: Option<ObjRef>) -> Flat {
        Flat {
            content,
            form,
            to_user: self.to_user,
            bounds: self.bounds,
            paints: self.paints,
        }
    }

    /// Writes `draws` where the glyph stands, between a save and its restore.
    pub(super) fn placed(&self, draws: &[u8]) -> Vec<u8> {
        let Matrix { a, b, c, d, e, f } = self.to_user;
        let mut out = b"q\n".to_vec();
        write_operation(&mut out, &[a, b, c, d, e, f].map(Token::Number), b"cm");
        out.extend_from_slice(draws);
        if !draws.ends_with(b"\n") {
            out.push(b'\n');
        }
        out.extend_from_slice(b"Q\n");
        out
    }

    /// The dictionary of a form that is it, but for its resources; one that `is_placed`
    /// stands by itself where the glyph does.
    pub(super) fn form(&self, editor: &DocumentEditor, is_placed: bool) -> Dict {
        let numbers = |numbers: &[f64]| {
            let number = |v: &f64| match v.fract() == 0.0 && v.abs() < f64::from(i32::MAX) {
                true => Object::Int(*v as i64),
                false => Object::Real(*v),
            };
            Object::Array(numbers.iter().map(number).collect())
        };
        let mut dict = Dict::new();
        dict.insert(Name::TYPE, Object::Name(Name::XOBJECT));
        dict.insert(Name::SUBTYPE, Object::Name(editor.intern(b"Form")));
        dict.insert(editor.intern(b"BBox"), numbers(&self.bbox()));
        if is_placed {
            let Matrix { a, b, c, d, e, f } = self.to_user;
            dict.insert(editor.intern(b"Matrix"), numbers(&[a, b, c, d, e, f]));
        }
        dict
    }

    /// The box its form is clipped to (8.10.2). It holds what is painted and as much
    /// again on every side, four ems at the least, so that no edge of it is where
    /// something is painted at any size a glyph is read at; and it stands on powers of
    /// two, for every drawing of one glyph to come to the same.
    fn bbox(&self) -> Bounds {
        let [x0, y0, x1, y1] = self.bounds.unwrap_or([0.0; 4]);
        let unit = power_of_two((x1 - x0).max(y1 - y0).max(EMS_AROUND * self.em));
        let below = |v: f64| ((v / unit + NEAR).floor() - 1.0) * unit;
        let above = |v: f64| ((v / unit - NEAR).ceil() + 1.0) * unit;
        let bbox = [below(x0), below(y0), above(x1), above(y1)];
        if is_bounded(&bbox) {
            return bbox;
        }
        let far = power_of_two(EMS_EVERYWHERE * self.em);
        [-far, -far, far, far]
    }
}

/// The least power of two that is no less than `length`, but for rounding.
fn power_of_two(length: f64) -> f64 {
    let length = length * (1.0 - NEAR);
    if !length.is_normal() {
        return length;
    }
    let mut power = 1.0;
    while power < length {
        power *= 2.0;
    }
    while power / 2.0 >= length {
        power /= 2.0;
    }
    power
}

/// The points of `path`, those that a curve bends by among them.
pub(super) fn points_of(path: &[PathSegment]) -> Vec<(f64, f64)> {
    let mut points = Vec::with_capacity(path.len());
    for segment in path {
        match *segment {
            PathSegment::MoveTo { x, y } | PathSegment::LineTo { x, y } => points.push((x, y)),
            PathSegment::CurveTo {
                x1,
                y1,
                x2,
                y2,
                x3,
                y3,
            } => points.extend([(x1, y1), (x2, y2), (x3, y3)]),
            PathSegment::Close => {}
        }
    }
    points
}
