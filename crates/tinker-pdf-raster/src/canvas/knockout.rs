//! Knockout made exact (11.4.6): one element of a knockout group composited
//! by the clause's formula, its shape apart from its opacity.
//!
//! 11.4.6 composites an element of shape `f` and opacity `q` with the
//! group's *initial* backdrop at its opacity alone, and then weights that
//! result against what the earlier elements left by its shape:
//!
//! ```text
//! αt = Union(αg0, q)
//! Ct = (1 − q)·α0·C0 + q·((1 − α0)·Cs + α0·B(C0, Cs))
//! αg = (1 − f)·αg_prev + f·αt
//! C  = ((1 − f)·α_prev·C_prev + f·Ct) / Union(α0, αg)
//! ```
//!
//! An element composited by the ordinary arithmetic at `f·q` over the initial
//! state `I` leaves `T = f·Ct + (1 − f)·I`, premultiplied, so the clause's
//! result is `T + (1 − f)·(prev − I)`, the alphas alike. That is how it is
//! made here, for every kind of paint alike: [`Canvas::begin_knockout`] keeps
//! the pixels the shape reaches and puts the initial state back wherever the
//! shape is not zero; the caller composites the element as it composites any
//! paint; and [`Canvas::end_knockout`] adds back `(1 − f)·(prev − I)` at each
//! pixel the shape covers in part. A pixel the shape covers whole is the
//! paint over the initial state, as it always was; one it misses is never
//! touched.
//!
//! The initial state is the group buffer's own — a non-isolated group's
//! backdrop colour at no alpha, read from its parent, or the transparent
//! pixel an isolated one was made as — or, for an implicit knockout group
//! that keeps no buffer of its own (9.3.8's text object), the pixels of the
//! canvas as they stood when it began, kept in a [`Backdrop`] as its elements
//! first reach them. A non-isolated group's buffer holds its colour over its
//! backdrop and its own alpha apart, so the formula is taken over the union
//! alpha `αg + α0·(1 − αg)`, `α0` the parent's alpha beneath, as
//! `blend` takes it.
//!
//! A 16-bit canvas computes the same at sixteen bits and holds each sample
//! into the byte the 8-bit arithmetic gives on its top bytes (H-140, ruling
//! 23), so its top bytes are an 8-bit canvas's.

use super::wide::{hold, mul16, read_across, sample, set_sample, tops, widen};
use super::{
    color_channels, encode_in, mul255, plate_pixel_into, plate_word, Canvas, Color, Mask,
    PixelFormat, MAX_SPOT_PLATES,
};
use crate::stripes::{mean_coverage, StripeMask};

/// The most components a pixel carries: a plates pixel at the spot cap.
const MAX_COMPONENTS: usize = 5 + MAX_SPOT_PLATES;

/// One element of a knockout group being composited: what
/// [`Canvas::begin_knockout`] kept for [`Canvas::end_knockout`] to finish it
/// with.
#[derive(Clone, Debug)]
pub struct Knockout {
    /// The canvas pixels the shape reaches, `(x0, y0, x1, y1)`, the far
    /// edges exclusive.
    rect: (u32, u32, u32, u32),
    /// The element's shape, in device pixels.
    shape: Mask,
    /// The stored bytes of those pixels before the element, row by row.
    before: Vec<u8>,
    /// The initial state at those pixels, as stored bytes, where the shape
    /// is not zero.
    initial: Vec<u8>,
    /// A paint drawn in stripes (`docs/design/lcd-text.md`): its three
    /// coverages a pixel, each colour channel's own shape, `shape` the
    /// reach of the three.
    stripes: Option<StripeMask>,
}

/// The side of the squares a [`Backdrop`] keeps a canvas's pixels in.
const SIDE: u32 = 32;

/// A canvas's pixels as they stood when an implicit knockout group began
/// (9.3.8): each square of [`SIDE`] pixels kept the first time an element
/// reaches it, so an object that paints a few glyphs keeps the squares they
/// reach and not the page.
///
/// It belongs to the one canvas it was first handed, at that size and place;
/// handed another, it keeps that one from then on.
#[derive(Clone, Debug, Default)]
pub struct Backdrop {
    /// The canvas kept: its origin, its size and its bytes a pixel.
    origin: (i32, i32),
    width: u32,
    height: u32,
    pixel_bytes: usize,
    /// Squares across a row of the canvas.
    across: u32,
    /// Each square's bytes, row by row, where it is kept.
    squares: Vec<Option<Box<[u8]>>>,
}

impl Backdrop {
    /// A backdrop that has kept nothing yet.
    #[must_use]
    pub fn new() -> Backdrop {
        Backdrop::default()
    }

    /// Keeps every square of `canvas` the canvas pixels `rect` reach that is
    /// not kept already, as it stands now.
    fn keep(&mut self, canvas: &Canvas, (x0, y0, x1, y1): (u32, u32, u32, u32)) {
        let pixel_bytes = canvas.format.pixel_bytes();
        if self.squares.is_empty()
            || self.origin != canvas.origin
            || self.width != canvas.width
            || self.height != canvas.height
            || self.pixel_bytes != pixel_bytes
        {
            let across = canvas.width.div_ceil(SIDE);
            let down = canvas.height.div_ceil(SIDE);
            *self = Backdrop {
                origin: canvas.origin,
                width: canvas.width,
                height: canvas.height,
                pixel_bytes,
                across,
                squares: vec![None; (across as usize).saturating_mul(down as usize)],
            };
        }
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        for sy in y0 / SIDE..=(y1 - 1) / SIDE {
            for sx in x0 / SIDE..=(x1 - 1) / SIDE {
                let index = (sy as usize) * (self.across as usize) + sx as usize;
                let Some(slot) = self.squares.get_mut(index) else {
                    continue;
                };
                if slot.is_some() {
                    continue;
                }
                let left = sx * SIDE;
                let top = sy * SIDE;
                let right = (left + SIDE).min(canvas.width);
                let bottom = (top + SIDE).min(canvas.height);
                let span = (right - left) as usize * pixel_bytes;
                let mut bytes = Vec::with_capacity(span * (bottom - top) as usize);
                for row in top..bottom {
                    let base = (row as usize) * canvas.stride + (left as usize) * pixel_bytes;
                    if let Some(line) = canvas.data.get(base..base + span) {
                        bytes.extend_from_slice(line);
                    }
                }
                *slot = Some(bytes.into_boxed_slice());
            }
        }
    }

    /// The kept bytes of canvas pixel `(col, row)`, where its square is kept.
    fn pixel(&self, col: u32, row: u32) -> Option<&[u8]> {
        if col >= self.width || row >= self.height {
            return None;
        }
        let (sx, sy) = (col / SIDE, row / SIDE);
        let square = self
            .squares
            .get((sy as usize) * (self.across as usize) + sx as usize)?
            .as_deref()?;
        let width = ((sx * SIDE + SIDE).min(self.width) - sx * SIDE) as usize;
        let at =
            ((row - sy * SIDE) as usize * width + (col - sx * SIDE) as usize) * self.pixel_bytes;
        square.get(at..at + self.pixel_bytes)
    }
}

/// One element of an implicit knockout group made of several paints
/// ([`Canvas::extend_knockout`]): the canvas pixels as they stood before the
/// element, kept square by square as its paints first reach them, and the
/// union of its paints' shapes so far, square by square.
#[derive(Clone, Debug, Default)]
pub struct ElementScope {
    before: Backdrop,
    /// The canvas the shape is over: its origin and size.
    canvas: ((i32, i32), u32, u32),
    /// Each square's shape, `SIDE × SIDE` levels row by row, where a paint
    /// has reached it.
    shape: Vec<Option<Box<[u8]>>>,
}

impl ElementScope {
    /// An element that has no paint yet.
    #[must_use]
    pub fn new() -> ElementScope {
        ElementScope::default()
    }

    /// Sizes the shape's squares to `canvas`, the one `before` keeps; handed
    /// another, the element starts again on that one, as `before` does.
    fn fit(&mut self, canvas: &Canvas) {
        let this = (canvas.origin, canvas.width, canvas.height);
        if self.canvas != this || self.shape.is_empty() {
            let across = canvas.width.div_ceil(SIDE) as usize;
            let down = canvas.height.div_ceil(SIDE) as usize;
            self.canvas = this;
            self.shape = vec![None; across.saturating_mul(down)];
        }
    }

    /// The square holding canvas pixel `(col, row)` and the pixel's place in
    /// it.
    fn place(&self, col: u32, row: u32) -> (usize, usize) {
        let across = self.before.across.max(1) as usize;
        let square = (row / SIDE) as usize * across + (col / SIDE) as usize;
        let at = (row % SIDE) as usize * SIDE as usize + (col % SIDE) as usize;
        (square, at)
    }

    /// The element's shape so far at canvas pixel `(col, row)`.
    fn at(&self, col: u32, row: u32) -> u8 {
        let (square, at) = self.place(col, row);
        self.shape
            .get(square)
            .and_then(Option::as_deref)
            .and_then(|levels| levels.get(at))
            .copied()
            .unwrap_or(0)
    }

    /// Sets the element's shape at canvas pixel `(col, row)`.
    fn set(&mut self, col: u32, row: u32, value: u8) {
        let (square, at) = self.place(col, row);
        if let Some(slot) = self.shape.get_mut(square) {
            let levels =
                slot.get_or_insert_with(|| vec![0u8; (SIDE * SIDE) as usize].into_boxed_slice());
            if let Some(level) = levels.get_mut(at) {
                *level = value;
            }
        }
    }
}

impl Canvas {
    /// Begins one element of a knockout group of shape `shape` (11.4.6), this
    /// canvas the group's buffer: keeps the pixels the shape reaches and puts
    /// the buffer's initial state back wherever the shape is not zero — a
    /// non-isolated group's backdrop colour at no alpha, read from the parent
    /// it holds, and otherwise the transparent pixel it was made as.
    ///
    /// The element is then composited as any paint is, at its shape times its
    /// opacity, and [`Canvas::end_knockout`] finishes it. **The initial state
    /// is a function, not a snapshot**, so a knockout group keeps no second
    /// buffer.
    #[must_use]
    pub fn begin_knockout(&mut self, shape: &Mask) -> Knockout {
        self.begin(shape, None)
    }

    /// As [`Canvas::begin_knockout`], for an implicit knockout group that
    /// keeps no buffer of its own (9.3.8's text object): its initial state is
    /// this canvas as it stood when the group began, which `backdrop` keeps
    /// as the group's elements first reach it.
    #[must_use]
    pub fn begin_knockout_over(&mut self, shape: &Mask, backdrop: &mut Backdrop) -> Knockout {
        let rect = shape.overlap_at(self.origin, self.width, self.height);
        backdrop.keep(self, rect);
        self.begin(shape, Some(backdrop))
    }

    /// Finishes the element [`Canvas::begin_knockout`] began, once it has
    /// been composited: at each pixel its shape `f` covers in part, the
    /// clause's `C = ((1 − f)·α_prev·C_prev + f·Ct) / α`, which is what the
    /// paint left plus `(1 − f)` of the difference between what was there
    /// before it and the initial state — premultiplied by their union
    /// alphas, each alpha alike.
    pub fn end_knockout(&mut self, knockout: Knockout) {
        let Knockout {
            rect: (x0, y0, x1, y1),
            shape,
            before,
            initial,
            stripes,
        } = knockout;
        let pixel_bytes = self.format.pixel_bytes();
        let span = (x1.saturating_sub(x0)) as usize;
        let (ox, oy) = self.origin;
        let channels = color_channels(self.format.narrow());
        for row in y0..y1 {
            for col in x0..x1 {
                let (x, y) = (ox.saturating_add(col as i32), oy.saturating_add(row as i32));
                let at = ((row - y0) as usize * span + (col - x0) as usize) * pixel_bytes;
                let (Some(was), Some(from)) = (
                    before.get(at..at + pixel_bytes),
                    initial.get(at..at + pixel_bytes),
                ) else {
                    continue;
                };
                match &stripes {
                    // Each colour channel weighed by its own coverage, and the
                    // alpha by their mean, as a stripe composites them.
                    Some(stripes) => {
                        let coverages = stripes.at(x, y);
                        if coverages.iter().all(|&c| c == 255) || coverages.iter().all(|&c| c == 0)
                        {
                            continue;
                        }
                        let mean = u32::from(mean_coverage(coverages));
                        self.knock_pixel_by(
                            col,
                            row,
                            &|component| {
                                coverages
                                    .get(component)
                                    .filter(|_| component < channels)
                                    .map_or(mean, |&c| u32::from(c))
                            },
                            was,
                            from,
                        );
                    }
                    None => {
                        let f = u32::from(shape.at(x, y));
                        if f == 0 || f == 255 {
                            continue;
                        }
                        self.knock_pixel(col, row, f, was, from);
                    }
                }
            }
        }
    }

    /// [`Canvas::begin_knockout_over`] for a paint drawn in stripes
    /// (`docs/design/lcd-text.md`), an element of an implicit knockout group:
    /// its shape is three coverages a pixel, each colour channel's own, so
    /// the initial state is put back wherever any of the three is not zero,
    /// and [`Canvas::end_knockout`] weighs each colour channel by its own
    /// coverage and the alpha by their mean, as a stripe composites them.
    #[must_use]
    pub fn begin_knockout_over_stripes(
        &mut self,
        stripes: &StripeMask,
        backdrop: &mut Backdrop,
    ) -> Knockout {
        let reach = Mask {
            x0: stripes.x0,
            y0: stripes.y0,
            width: stripes.width,
            height: stripes.height,
            data: stripes
                .data
                .iter()
                .map(|coverages| coverages.iter().copied().max().unwrap_or(0))
                .collect(),
            outside: 0,
        };
        let mut knockout = self.begin_knockout_over(&reach, backdrop);
        knockout.stripes = Some(stripes.clone());
        knockout
    }

    /// 11.4.6 at canvas pixel `(col, row)`, which the element of shape `f`
    /// (in 255ths, neither none nor whole) has composited over the initial
    /// state `from`, the pixel having held `was` before it: [`knocked`], or
    /// at sixteen bits [`knocked16`] held to the bytes [`knocked`] gives on
    /// the top bytes.
    fn knock_pixel(&mut self, col: u32, row: u32, f: u32, was: &[u8], from: &[u8]) {
        self.knock_pixel_by(col, row, &|_| f, was, from);
    }

    /// [`Canvas::knock_pixel`] with a shape of its own for each component,
    /// `f_of(i)` the shape of component `i` — a striped paint's colour
    /// channels each their coverage, its alpha their mean: each component is
    /// the one 11.4.6's composite at its shape gives.
    fn knock_pixel_by(
        &mut self,
        col: u32,
        row: u32,
        f_of: &dyn Fn(usize) -> u32,
        was: &[u8],
        from: &[u8],
    ) {
        let wide = self.format.is_wide();
        let format = self.format.narrow();
        let channels = color_channels(format);
        let components = format.components();
        let has_alpha = format.has_alpha();
        let pixel_bytes = self.format.pixel_bytes();
        let backdrop = self.backdrop_alpha(col, row);
        let backdrop16 = if wide {
            self.backdrop_alpha16(col, row)
        } else {
            0
        };
        let base = (row as usize) * self.stride + (col as usize) * pixel_bytes;
        let Some(pixel) = self.data.get_mut(base..base + pixel_bytes) else {
            return;
        };
        let mut after8 = [0u8; MAX_COMPONENTS];
        let mut before8 = [0u8; MAX_COMPONENTS];
        let mut initial8 = [0u8; MAX_COMPONENTS];
        let mut out8 = [0u8; MAX_COMPONENTS];
        let (Some(after8), Some(before8), Some(initial8), Some(out8)) = (
            after8.get_mut(..components),
            before8.get_mut(..components),
            initial8.get_mut(..components),
            out8.get_mut(..components),
        ) else {
            return;
        };
        if was.len() != pixel_bytes || from.len() != pixel_bytes {
            return;
        }
        if wide {
            tops(pixel, after8);
            tops(was, before8);
            tops(from, initial8);
        } else {
            after8.copy_from_slice(pixel);
            before8.copy_from_slice(was);
            initial8.copy_from_slice(from);
        }
        // Each distinct shape composited once, each component taken from the
        // composite at its own.
        let mut whole8 = [0u8; MAX_COMPONENTS];
        let mut done: Option<u32> = None;
        for component in 0..components {
            let f = f_of(component);
            if done != Some(f) {
                if let Some(whole8) = whole8.get_mut(..components) {
                    knocked(
                        [after8, before8, initial8],
                        whole8,
                        channels,
                        has_alpha,
                        f,
                        backdrop,
                    );
                }
                done = Some(f);
            }
            if let (Some(slot), Some(&value)) = (out8.get_mut(component), whole8.get(component)) {
                *slot = value;
            }
        }
        if !wide {
            pixel.copy_from_slice(out8);
            return;
        }
        let mut samples = [[0u32; MAX_COMPONENTS]; 3];
        for (i, slot) in samples[0].iter_mut().enumerate().take(components) {
            *slot = sample(pixel, i);
        }
        for (i, slot) in samples[1].iter_mut().enumerate().take(components) {
            *slot = sample(was, i);
        }
        for (i, slot) in samples[2].iter_mut().enumerate().take(components) {
            *slot = sample(from, i);
        }
        let mut out16 = [0u32; MAX_COMPONENTS];
        let mut whole16 = [0u32; MAX_COMPONENTS];
        let mut done: Option<u32> = None;
        for component in 0..components {
            let f = f_of(component);
            if done != Some(f) {
                knocked16(
                    &samples,
                    &mut whole16,
                    channels,
                    has_alpha,
                    u32::from(widen(f.min(255) as u8)),
                    backdrop16,
                );
                done = Some(f);
            }
            if let (Some(slot), Some(&value)) = (out16.get_mut(component), whole16.get(component)) {
                *slot = value;
            }
        }
        for (i, (value, today)) in out16.iter().zip(out8.iter()).enumerate() {
            if i >= components {
                break;
            }
            set_sample(pixel, i, hold(*value, *today));
        }
    }

    /// Adds a paint of shape `shape` to the element `scope` gathers, an
    /// element of the implicit knockout group `backdrop` keeps the initial
    /// state of: what [`Canvas::begin_knockout_over`] does for a paint that
    /// is an element alone, for an element made of several paints — a Type 3
    /// glyph's procedure (9.3.8) — which composite among themselves as any
    /// paints do. Where the shape reaches a pixel the element has not, the
    /// pixel is kept and the initial state put back; where the element has
    /// painted already, the paint composites over what it painted. The paint
    /// is then composited as any paint is, and [`Canvas::end_knockout_scope`]
    /// finishes the element by the union of its paints' shapes (11.4.8).
    pub fn extend_knockout(
        &mut self,
        scope: &mut ElementScope,
        backdrop: &mut Backdrop,
        shape: &Mask,
    ) {
        let rect = shape.overlap_at(self.origin, self.width, self.height);
        backdrop.keep(self, rect);
        scope.before.keep(self, rect);
        scope.fit(self);
        let (x0, y0, x1, y1) = rect;
        let pixel_bytes = self.format.pixel_bytes();
        let (ox, oy) = self.origin;
        for row in y0..y1 {
            for col in x0..x1 {
                let f = u32::from(
                    shape.at(ox.saturating_add(col as i32), oy.saturating_add(row as i32)),
                );
                if f == 0 {
                    continue;
                }
                let held = u32::from(scope.at(col, row));
                if held == 0 {
                    let base = (row as usize) * self.stride + (col as usize) * pixel_bytes;
                    if let (Some(initial), Some(pixel)) = (
                        backdrop.pixel(col, row),
                        self.data.get_mut(base..base + pixel_bytes),
                    ) {
                        if initial.len() == pixel_bytes {
                            pixel.copy_from_slice(initial);
                        }
                    }
                }
                scope.set(col, row, (held + mul255(f, 255 - held)).min(255) as u8);
            }
        }
    }

    /// Finishes the element `scope` gathered ([`Canvas::extend_knockout`]),
    /// once its last paint has composited: at each pixel the union of its
    /// paints' shapes covers in part, 11.4.6's weighing against what was
    /// there before the element, as [`Canvas::end_knockout`] weighs a paint
    /// that is an element alone.
    pub fn end_knockout_scope(&mut self, scope: ElementScope, backdrop: &Backdrop) {
        if scope.before.squares.is_empty() || scope.shape.is_empty() {
            return;
        }
        let pixel_bytes = self.format.pixel_bytes();
        let mut was = vec![0u8; pixel_bytes];
        let mut from = vec![0u8; pixel_bytes];
        for (index, square) in scope.shape.iter().enumerate() {
            let Some(square) = square else {
                continue;
            };
            let across = scope.before.across.max(1) as usize;
            let left = (index % across) as u32 * SIDE;
            let top = (index / across) as u32 * SIDE;
            for (at, &f) in square.iter().enumerate() {
                let f = u32::from(f);
                if f == 0 || f == 255 {
                    continue;
                }
                let (col, row) = (left + at as u32 % SIDE, top + at as u32 / SIDE);
                if col >= self.width || row >= self.height {
                    continue;
                }
                let (Some(before), Some(initial)) =
                    (scope.before.pixel(col, row), backdrop.pixel(col, row))
                else {
                    continue;
                };
                if before.len() != pixel_bytes || initial.len() != pixel_bytes {
                    continue;
                }
                was.copy_from_slice(before);
                from.copy_from_slice(initial);
                self.knock_pixel(col, row, f, &was, &from);
            }
        }
    }

    /// [`Canvas::begin_knockout`] and [`Canvas::begin_knockout_over`]: the
    /// initial state the buffer's own, or `backdrop`'s pixels.
    fn begin(&mut self, shape: &Mask, backdrop: Option<&Backdrop>) -> Knockout {
        let rect = shape.overlap_at(self.origin, self.width, self.height);
        let (x0, y0, x1, y1) = rect;
        let pixel_bytes = self.format.pixel_bytes();
        let span = (x1.saturating_sub(x0)) as usize * pixel_bytes;
        let rows = (y1.saturating_sub(y0)) as usize;
        let mut before = Vec::with_capacity(span * rows);
        for row in y0..y1 {
            let base = (row as usize) * self.stride + (x0 as usize) * pixel_bytes;
            if let Some(line) = self.data.get(base..base + span) {
                before.extend_from_slice(line);
            }
        }
        let mut initial = vec![0u8; before.len()];
        let clear = self.clear_bytes();
        let (ox, oy) = self.origin;
        let mut word = vec![0u8; pixel_bytes];
        for row in y0..y1 {
            for col in x0..x1 {
                if shape.at(ox.saturating_add(col as i32), oy.saturating_add(row as i32)) == 0 {
                    continue;
                }
                let at =
                    ((row - y0) as usize * (x1 - x0) as usize + (col - x0) as usize) * pixel_bytes;
                match (backdrop, backdrop.and_then(|kept| kept.pixel(col, row))) {
                    (_, Some(kept)) if kept.len() == pixel_bytes => word.copy_from_slice(kept),
                    // A pixel the backdrop did not keep, which `keep` never
                    // leaves inside the rectangle it was handed, is its own
                    // initial state: the element composites over it.
                    (Some(_), _) => match before.get(at..at + pixel_bytes) {
                        Some(was) => word.copy_from_slice(was),
                        None => continue,
                    },
                    (None, _) => self.initial_into(col, row, &clear, &mut word),
                }
                if let Some(slot) = initial.get_mut(at..at + pixel_bytes) {
                    slot.copy_from_slice(&word);
                }
                let base = (row as usize) * self.stride + (col as usize) * pixel_bytes;
                if let Some(pixel) = self.data.get_mut(base..base + pixel_bytes) {
                    pixel.copy_from_slice(&word);
                }
            }
        }
        Knockout {
            rect,
            shape: shape.clone(),
            before,
            initial,
            stripes: None,
        }
    }

    /// The stored bytes of the transparent pixel `Canvas::new` cleared this
    /// buffer to, with no tables: a 16-bit canvas's widened.
    fn clear_bytes(&self) -> Vec<u8> {
        let format = self.format.narrow();
        let components = format.components();
        let clear8: Vec<u8> = match format {
            PixelFormat::Plates { spots } => plate_word(Color::TRANSPARENT, spots, None),
            _ => encode_in(format, Color::TRANSPARENT, None)
                .get(..components)
                .map(<[u8]>::to_vec)
                .unwrap_or_default(),
        };
        if !self.format.is_wide() {
            return clear8;
        }
        clear8
            .iter()
            .flat_map(|byte| widen(*byte).to_be_bytes())
            .collect()
    }

    /// The initial state at canvas pixel `(col, row)`, as stored bytes, into
    /// `out`: a non-isolated group's backdrop read across from its parent at
    /// no alpha, as adoption read it, and otherwise `clear`.
    fn initial_into(&self, col: u32, row: u32, clear: &[u8], out: &mut [u8]) {
        out.copy_from_slice(clear);
        if !self.backdrop {
            return;
        }
        let Some((parent, px, py)) = self.beneath(col, row) else {
            return;
        };
        let format = self.format.narrow();
        let components = format.components();
        let channels = color_channels(format);
        if self.format.is_wide() {
            let mut word8 = [0u8; MAX_COMPONENTS];
            let mut word16 = [0u32; MAX_COMPONENTS];
            let (Some(word8), Some(word16)) =
                (word8.get_mut(..components), word16.get_mut(..components))
            else {
                return;
            };
            if read_across(parent, px, py, format, None, word8, word16).is_none() {
                return;
            }
            if format.has_alpha() {
                if let Some(alpha) = word16.get_mut(channels) {
                    *alpha = 0;
                }
            }
            for (i, value) in word16.iter().enumerate() {
                set_sample(out, i, *value);
            }
            return;
        }
        if matches!(format, PixelFormat::Plates { .. }) {
            if plate_pixel_into(parent, px, py, format, None, out) {
                if let Some(alpha) = out.last_mut() {
                    *alpha = 0;
                }
            } else {
                out.copy_from_slice(clear);
            }
            return;
        }
        let mut word = [0u8; 5];
        if let Some(head) = word.get_mut(..components) {
            head.copy_from_slice(clear);
        }
        let word = self.initial_state(col, row, &word);
        if let Some(head) = word.get(..components) {
            out.copy_from_slice(head);
        }
    }
}

/// `a·b / 255` for `b` of either sign, rounded to nearest: 255 is odd, so a
/// quotient is never a half.
fn signed255(a: i64, b: i64) -> i64 {
    let product = a * b;
    if product >= 0 {
        (product + 127) / 255
    } else {
        -((-product + 127) / 255)
    }
}

/// `a·b / 65 535` for `b` of either sign, rounded to nearest.
fn signed16(a: i64, b: i64) -> i64 {
    let product = a * b;
    if product >= 0 {
        (product + 32_767) / 65_535
    } else {
        -((-product + 32_767) / 65_535)
    }
}

/// 11.4.6 at one pixel of a buffer of `channels` colour channels, in bytes:
/// `after` what the element's composite over the initial state left, `before`
/// what was there before it, `initial` the initial state, `f` the shape in
/// 255ths and `backdrop` the parent's alpha beneath, zero where the buffer
/// reads none. The result, into `out`:
///
/// - the own alpha `αa + (1 − f)·(αb − αi)`, rounded once and held to a
///   byte;
/// - each colour channel `(255·ua·Ca + (255 − f)·(ub·Cb − ui·Ci)) / (255·u)`,
///   each `u` the union of an own alpha with the backdrop's, `αg + α0·(1 −
///   αg)` in 255ths as `blend` takes it, rounded once; where the union is
///   zero nothing is painted there at all and the colour stays as the
///   composite left it.
///
/// A format without alpha is opaque everywhere, and the formula is then a
/// straight weighting of the colours.
fn knocked(
    [after, before, initial]: [&[u8]; 3],
    out: &mut [u8],
    channels: usize,
    has_alpha: bool,
    f: u32,
    backdrop: u32,
) {
    let alpha = |pixel: &[u8]| {
        if has_alpha {
            u32::from(pixel.get(channels).copied().unwrap_or(0))
        } else {
            255
        }
    };
    let (ga, gb, gi) = (alpha(after), alpha(before), alpha(initial));
    let keep = i64::from(255 - f);
    let own = (i64::from(ga) + signed255(keep, i64::from(gb) - i64::from(gi))).clamp(0, 255) as u32;
    let union = |g: u32| i64::from(g + mul255(backdrop, 255 - g));
    let (ua, ub, ui, un) = (union(ga), union(gb), union(gi), union(own));
    for i in 0..channels {
        let byte = |pixel: &[u8]| i64::from(pixel.get(i).copied().unwrap_or(0));
        let Some(slot) = out.get_mut(i) else {
            continue;
        };
        if un == 0 {
            *slot = after.get(i).copied().unwrap_or(0);
            continue;
        }
        let premultiplied =
            (255 * ua * byte(after) + keep * (ub * byte(before) - ui * byte(initial))).max(0);
        let den = 255 * un;
        *slot = ((premultiplied + den / 2) / den).min(255) as u8;
    }
    if has_alpha {
        if let Some(slot) = out.get_mut(channels) {
            *slot = own as u8;
        }
    }
}

/// [`knocked`] at sixteen bits: `samples` the composite's, the earlier and
/// the initial pixel's samples, `f` and `backdrop` in 65 535ths, into `out`.
fn knocked16(
    samples: &[[u32; MAX_COMPONENTS]; 3],
    out: &mut [u32; MAX_COMPONENTS],
    channels: usize,
    has_alpha: bool,
    f: u32,
    backdrop: u32,
) {
    let [after, before, initial] = samples;
    let alpha = |pixel: &[u32; MAX_COMPONENTS]| {
        if has_alpha {
            pixel.get(channels).copied().unwrap_or(0).min(65_535)
        } else {
            65_535
        }
    };
    let (ga, gb, gi) = (alpha(after), alpha(before), alpha(initial));
    let keep = i64::from(65_535 - f.min(65_535));
    let own =
        (i64::from(ga) + signed16(keep, i64::from(gb) - i64::from(gi))).clamp(0, 65_535) as u32;
    let union = |g: u32| i64::from(g + mul16(backdrop, 65_535 - g));
    let (ua, ub, ui, un) = (union(ga), union(gb), union(gi), union(own));
    for i in 0..channels {
        let value = |pixel: &[u32; MAX_COMPONENTS]| i64::from(pixel.get(i).copied().unwrap_or(0));
        let Some(slot) = out.get_mut(i) else {
            continue;
        };
        if un == 0 {
            *slot = after.get(i).copied().unwrap_or(0);
            continue;
        }
        let premultiplied =
            (65_535 * ua * value(after) + keep * (ub * value(before) - ui * value(initial))).max(0);
        let den = 65_535 * un;
        *slot = ((premultiplied + den / 2) / den).min(65_535) as u32;
    }
    if has_alpha {
        if let Some(slot) = out.get_mut(channels) {
            *slot = own;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Canvas, Color, PixelFormat, Spots};
    use super::{Backdrop, ElementScope, SIDE};
    use crate::blend::BlendMode;
    use crate::fill::Mask;

    /// A run of pseudo-random numbers, the same on every target.
    fn numbers(seed: u32) -> impl FnMut() -> u32 {
        let mut state = seed;
        move || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state
        }
    }

    /// A mask over device pixels `(x0, y0)` onward, each pixel none, whole or
    /// a coverage between.
    fn varied(x0: i32, y0: i32, width: u32, height: u32, next: &mut impl FnMut() -> u32) -> Mask {
        let mut mask = Mask::empty(x0, y0, width, height);
        for value in &mut mask.data {
            *value = match next() % 4 {
                0 => 0,
                1 => 255,
                _ => (next() % 254 + 1) as u8,
            };
        }
        mask
    }

    /// A canvas of `format` whose every byte is random, its alphas none,
    /// whole or between.
    fn random(
        width: u32,
        height: u32,
        format: PixelFormat,
        next: &mut impl FnMut() -> u32,
    ) -> Canvas {
        let mut canvas = Canvas::new(width, height, format, Color::WHITE);
        let components = format.components();
        let channels = components - 1;
        for pixel in canvas.data.chunks_exact_mut(components) {
            for byte in pixel.iter_mut() {
                *byte = next() as u8;
            }
            pixel[channels] = match next() % 3 {
                0 => 0,
                1 => 255,
                _ => next() as u8,
            };
        }
        canvas
    }

    /// 11.3.5's separable function on two channels in `0..=1`.
    fn mixed(mode: BlendMode, cb: f64, cs: f64) -> f64 {
        match mode {
            BlendMode::Multiply => cb * cs,
            BlendMode::Screen => cb + cs - cb * cs,
            _ => cs,
        }
    }

    /// **An element of a knockout group composites by 11.4.6's formula, its
    /// shape apart from its opacity**: over a group's buffer that earlier
    /// paints left in part, an element of shape `f` — a coverage none,
    /// whole or between — and opacity `q` — the fill's alpha — under
    /// `Normal`, `Multiply` and `Screen`, in an isolated group and a
    /// non-isolated one over a page of every alpha, leaves at every pixel
    /// `αg = (1 − f)·αg_prev + f·q` and `C = ((1 − f)·α_prev·C_prev + f·Ct) /
    /// α`, `Ct = (1 − q)·α0·C0 + q·((1 − α0)·Cs + α0·B(C0, Cs))`, each alpha
    /// the union with the backdrop's, computed here from the clause in
    /// floating point: within a level of 255 for the alpha, and two for each
    /// colour premultiplied by its union alpha — the paint's own straight
    /// colour is a quotient by its alpha, which at a low alpha rounds wide
    /// and which the union weighs back down. Where the
    /// shape is whole the result is the paint over the initial state, byte
    /// for byte, and where it is none the buffer is untouched. And the
    /// one-number restore the clause replaced — the initial state weighted
    /// back in by the coverage, then the paint at the coverage times the
    /// alpha — is farther than that from the clause at some pixel of every
    /// case, so the comparison tells the two apart.
    #[test]
    fn an_element_composites_by_the_clause_s_formula() {
        let mut next = numbers(0x0c0f_fee5);
        let mut cases = 0;
        for format in [PixelFormat::GrayA8, PixelFormat::Rgba8] {
            let channels = format.components() - 1;
            for isolated in [true, false] {
                for (mode, alpha) in [
                    (BlendMode::Normal, 0.5),
                    (BlendMode::Normal, 0.85),
                    (BlendMode::Multiply, 0.6),
                    (BlendMode::Screen, 1.0),
                ] {
                    let what = format!("{format:?}, isolated {isolated}, {mode:?} at {alpha}");
                    let page = random(20, 16, format, &mut next);
                    let made = Canvas::new(14, 12, format, Color::TRANSPARENT).at_origin(3, 2);
                    let open = |page: &Canvas| {
                        let mut group = made.clone();
                        if isolated {
                            group.hold_parent(page.clone());
                        } else {
                            group.adopt_backdrop(page.clone());
                        }
                        group
                    };
                    let mut group = open(&page);
                    let initial = group.data.clone();
                    // What earlier elements left.
                    let earlier = varied(3, 2, 14, 12, &mut next);
                    group.fill_mask_inked(&earlier, Color::rgb(30, 200, 90), None, 0.7, mode);
                    let before = group.data.clone();

                    let shape = varied(5, 3, 10, 9, &mut next);
                    let source = Color::rgb(220, 40, 160);
                    let element = group.begin_knockout(&shape);
                    group.fill_mask_inked(&shape, source, None, alpha, mode);
                    group.end_knockout(element);
                    let source_bytes = group.encode(source);

                    let q = (alpha * 255.0_f64).round() / 255.0;
                    let mut far = 0;
                    for row in 0..12u32 {
                        for col in 0..14u32 {
                            let at = (row as usize * 14 + col as usize) * (channels + 1);
                            let got = &group.data[at..at + channels + 1];
                            let was = &before[at..at + channels + 1];
                            let f = f64::from(shape.at(3 + col as i32, 2 + row as i32)) / 255.0;
                            if f == 0.0 {
                                assert_eq!(got, was, "{what}: ({col}, {row}) untouched");
                                continue;
                            }
                            let a0 = if isolated {
                                0.0
                            } else {
                                f64::from(page.alpha_at(col + 3, row + 2)) / 255.0
                            };
                            let union = |g: f64| g + a0 * (1.0 - g);
                            let gp = f64::from(was[channels]) / 255.0;
                            let own = (1.0 - f) * gp + f * q;
                            let total_prev = union(gp);
                            let total_got = union(f64::from(got[channels]) / 255.0);
                            assert!(
                                (f64::from(got[channels]) - own * 255.0).abs() <= 1.0,
                                "{what}: ({col}, {row}) alpha {} against {}",
                                got[channels],
                                own * 255.0
                            );
                            for i in 0..channels {
                                let c0 = f64::from(initial[at + i]) / 255.0;
                                let cs = f64::from(source_bytes[i]) / 255.0;
                                let cp = f64::from(was[i]) / 255.0;
                                let ct = (1.0 - q) * a0 * c0
                                    + q * ((1.0 - a0) * cs + a0 * mixed(mode, c0, cs));
                                // Premultiplied, in levels of 255.
                                let want = ((1.0 - f) * total_prev * cp + f * ct) * 255.0;
                                let have = f64::from(got[i]) * total_got;
                                assert!(
                                    (have - want).abs() <= 2.0,
                                    "{what}: ({col}, {row}) channel {i} {have} against {want}"
                                );
                                // The one-number restore: the initial state
                                // weighted back in by the coverage, then the
                                // paint at the coverage times the alpha.
                                let restored_alpha = (1.0 - f) * gp;
                                let restored = f * c0 + (1.0 - f) * cp;
                                let e = f * q;
                                let u_r = union(restored_alpha);
                                let blended = (1.0 - u_r) * cs + u_r * mixed(mode, restored, cs);
                                let then = (e * blended + u_r * (1.0 - e) * restored) * 255.0;
                                if (then - want).abs() > 3.0 {
                                    far += 1;
                                }
                            }
                            if f == 1.0 {
                                // Whole: the paint over the initial state.
                                let mut whole = open(&page);
                                let pixel =
                                    Mask::uniform(3 + col as i32, 2 + row as i32, 1, 1, 255);
                                whole.fill_mask_inked(&pixel, source, None, alpha, mode);
                                assert_eq!(
                                    got,
                                    &whole.data[at..at + channels + 1],
                                    "{what}: ({col}, {row}) whole"
                                );
                            }
                        }
                    }
                    assert!(
                        far > 0,
                        "{what}: the one-number restore agrees with the clause"
                    );
                    cases += 1;
                }
            }
        }
        assert_eq!(cases, 2 * 2 * 4, "every case ran");
    }

    /// **An element of several paints composites them and knocks out as one**
    /// (9.3.8's Type 3 glyph): over an opaque page, a red element of one
    /// paint, then an element of two paints — blue and then green, each at
    /// half alpha — gathered by an [`ElementScope`]. Where the second
    /// element's shape is whole, the red is knocked out and the green
    /// composites over the blue over white, `0.5·G + 0.25·B + 0.25·W`; where
    /// only the blue reaches, it is the blue over white; where it covers
    /// part of a pixel, the pixel is 11.4.6's weighing of that by the union of
    /// the two shapes against the red, computed here in `f64` and held within
    /// two levels; where it misses, the red stays. In every format, a 16-bit
    /// one among them, whose top bytes are the 8-bit result's.
    #[test]
    fn an_element_of_several_paints_composites_them_and_knocks_out_as_one() {
        for format in [PixelFormat::Rgb8, PixelFormat::Rgba8, PixelFormat::Rgba16] {
            let white = Color::rgb(255, 255, 255);
            let narrow = Canvas::new(6, 1, format.narrow(), white);
            let mut canvas = if format.is_wide() {
                narrow.widened()
            } else {
                narrow
            };
            let mut backdrop = Backdrop::new();
            // Columns 0 to 3: red, whole.
            let red = Mask::uniform(0, 0, 4, 1, 255);
            let element = canvas.begin_knockout_over(&red, &mut backdrop);
            canvas.fill_mask_inked(&red, Color::rgb(255, 0, 0), None, 1.0, BlendMode::Normal);
            canvas.end_knockout(element);
            // The two paints: blue over columns 1 to 4, column 4 half
            // covered; green over columns 1 and 2.
            let mut blue = Mask::uniform(1, 0, 4, 1, 255);
            blue.data[3] = 128;
            let green = Mask::uniform(1, 0, 2, 1, 255);
            let mut scope = ElementScope::new();
            canvas.extend_knockout(&mut scope, &mut backdrop, &blue);
            canvas.fill_mask_inked(&blue, Color::rgb(0, 0, 255), None, 0.5, BlendMode::Normal);
            canvas.extend_knockout(&mut scope, &mut backdrop, &green);
            canvas.fill_mask_inked(&green, Color::rgb(0, 255, 0), None, 0.5, BlendMode::Normal);
            canvas.end_knockout_scope(scope, &backdrop);

            let level = |x: u32, c: usize| {
                let pixel = format.pixel_bytes() * x as usize;
                f64::from(if format.is_wide() {
                    canvas.data[pixel + 2 * c]
                } else {
                    canvas.data[pixel + c]
                })
            };
            // [r, g, b] each column should hold, in levels: green, then blue,
            // then white, a quarter, a half and a quarter of the pixel's light.
            let whole_two = [0.25 * 255.0, 0.75 * 255.0, 0.5 * 255.0];
            let blue_only = [0.5 * 255.0, 0.5 * 255.0, 255.0];
            let red_whole = [255.0, 0.0, 0.0];
            // Column 4: the blue at half alpha over the initial white through
            // a coverage `f`, `T = f·q·B + (1 − f·q)·W`; 11.4.6 adds
            // `(1 − f)·(prev − I)`, and the pixel held white before too.
            let f = 128.0 / 255.0;
            let edge: [f64; 3] =
                core::array::from_fn(|c| f * 0.5 * [0.0, 0.0, 255.0][c] + (1.0 - f * 0.5) * 255.0);
            let want = [red_whole, whole_two, whole_two, blue_only, edge, [255.0; 3]];
            for (x, columns) in want.iter().enumerate() {
                for (c, value) in columns.iter().enumerate() {
                    let got = level(x as u32, c);
                    assert!(
                        (got - value).abs() <= 2.0,
                        "{format:?}: column {x} component {c} is {got}, not {value}"
                    );
                }
            }
            if format.is_wide() {
                let mut tops = Canvas::new(6, 1, PixelFormat::Rgba8, white);
                let mut backdrop = Backdrop::new();
                let element = tops.begin_knockout_over(&red, &mut backdrop);
                tops.fill_mask_inked(&red, Color::rgb(255, 0, 0), None, 1.0, BlendMode::Normal);
                tops.end_knockout(element);
                let mut scope = ElementScope::new();
                tops.extend_knockout(&mut scope, &mut backdrop, &blue);
                tops.fill_mask_inked(&blue, Color::rgb(0, 0, 255), None, 0.5, BlendMode::Normal);
                tops.extend_knockout(&mut scope, &mut backdrop, &green);
                tops.fill_mask_inked(&green, Color::rgb(0, 255, 0), None, 0.5, BlendMode::Normal);
                tops.end_knockout_scope(scope, &backdrop);
                let top_bytes: Vec<u8> = canvas.data.iter().step_by(2).copied().collect();
                assert_eq!(
                    top_bytes, tops.data,
                    "the 16-bit element tops out at the 8-bit one"
                );
            }
        }
    }

    /// **Elements over a kept backdrop knock out to the canvas as it stood**
    /// (9.3.8's implicit group): two overlapping elements composited onto a
    /// canvas through one [`Backdrop`], at whole and partial shapes, leave
    /// what two elements of a non-isolated knockout group over the same
    /// canvas leave once the group is composited back, within the two
    /// levels a removal and a composite round — in every format, a plates
    /// and a 16-bit one among them, the second element reaching squares the
    /// first did not and squares the first did. A backdrop handed a canvas
    /// of another size keeps that one from then on.
    #[test]
    fn elements_over_a_kept_backdrop_knock_out_to_the_canvas_as_it_stood() {
        let mut next = numbers(0x5eed_ba5e);
        let plates = PixelFormat::Plates {
            spots: Spots::new(2).expect("under the cap"),
        };
        for format in [
            PixelFormat::GrayA8,
            PixelFormat::Rgba8,
            PixelFormat::CmykA8,
            plates,
            PixelFormat::Rgba16,
        ] {
            let narrow = format.narrow();
            let mut page = Canvas::new(70, 40, narrow, Color::rgb(250, 240, 220));
            page.fill_mask_inked(
                &varied(0, 0, 70, 40, &mut next),
                Color::rgb(20, 90, 200),
                None,
                0.8,
                BlendMode::Normal,
            );
            let page = if format.is_wide() {
                page.widened()
            } else {
                page
            };
            let shapes = [
                varied(2, 3, 40, 20, &mut next),
                varied(25, 10, 40, 25, &mut next),
            ];
            let paints = [
                (Color::rgb(200, 30, 30), 0.5, BlendMode::Normal),
                (Color::rgb(30, 160, 60), 0.7, BlendMode::Multiply),
            ];

            // Directly on the page, through a kept backdrop.
            let mut direct = page.clone();
            let mut backdrop = Backdrop::new();
            for (shape, (colour, alpha, mode)) in shapes.iter().zip(paints) {
                let element = direct.begin_knockout_over(shape, &mut backdrop);
                direct.fill_mask_inked(shape, colour, None, alpha, mode);
                direct.end_knockout(element);
            }

            // In a non-isolated knockout group over the page, composited back.
            let mut group = Canvas::new(70, 40, format, Color::TRANSPARENT);
            group.adopt_backdrop(page.clone());
            for (shape, (colour, alpha, mode)) in shapes.iter().zip(paints) {
                let element = group.begin_knockout(shape);
                group.fill_mask_inked(shape, colour, None, alpha, mode);
                group.end_knockout(element);
            }
            let mut composited = group.release_parent().expect("the group holds its page");
            group.remove_backdrop(&composited);
            composited.composite(&group, (0, 0), 1.0, BlendMode::Normal, None, None);

            let components = format.narrow().components();
            let pixel_bytes = format.pixel_bytes();
            let step = if format.is_wide() { 2 } else { 1 };
            let mut moved = 0;
            for (at, ((a, b), c)) in direct
                .data
                .chunks_exact(pixel_bytes)
                .zip(composited.data.chunks_exact(pixel_bytes))
                .zip(page.data.chunks_exact(pixel_bytes))
                .enumerate()
            {
                for i in 0..components {
                    let (x, y) = (a[step * i], b[step * i]);
                    assert!(
                        x.abs_diff(y) <= 2,
                        "{format:?}: pixel {at} component {i}, {x} directly against {y} in a group"
                    );
                    moved += usize::from(x != c[step * i]);
                }
            }
            assert!(moved > 0, "{format:?}: the elements painted");
        }

        // Handed another canvas, the backdrop keeps that one.
        let mut small = Canvas::new(SIDE + 3, 5, PixelFormat::Rgba8, Color::rgb(10, 20, 30));
        let mut backdrop = Backdrop::new();
        let element =
            small.begin_knockout_over(&Mask::uniform(0, 0, SIDE + 3, 5, 128), &mut backdrop);
        small.end_knockout(element);
        let mut other = Canvas::new(7, 7, PixelFormat::Rgba8, Color::rgb(200, 100, 50));
        let before = other.data.clone();
        let element = other.begin_knockout_over(&Mask::uniform(0, 0, 7, 7, 255), &mut backdrop);
        assert_eq!(
            other.data, before,
            "the other canvas's own pixels are its backdrop"
        );
        other.end_knockout(element);
    }
}
