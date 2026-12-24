//! What of an image is under the rectangles, and the image with that blanked (8.9).
//!
//! An image is painted in the unit square of the space it is drawn in, whatever its size
//! in samples (8.9.5.1), and so is each of its masks, in a size of its own. So what is
//! covered of it is told in that square, place by place, and is then every sample of the
//! picture and of its masks that any of a rectangle is over.
//!
//! The rest is written again as it was read, without loss. A blanked sample is white, as
//! near as its space can say it, and of a mask it is one that lets nothing be seen: a
//! signature can be nothing but the outline that its mask has.

use std::borrow::Cow;
use std::cell::{OnceCell, RefCell};
use std::collections::HashSet;
use std::ops::Range;

use tinker_pdf_content::filter::Edits;
use tinker_pdf_content::{write_token, Operation as ContentOperation, Token, Tokenizer};
use tinker_pdf_cos::{Dict, DocumentEditor, Name, ObjRef, Object, Rect, Resolve as _};

use super::marked::Fate;
use super::{note, Cutter, Matrix, RedactionWarning};
use crate::content_filter::Bounds;
use crate::images::{sample_at, set_sample, ImageSpace, PageImage, SampleCodec};
use crate::patch::references_in;
use crate::recode::{read_exactly, write_exactly, Found, Source};
use crate::resources::Operation;
use crate::samples::{space_components, ImageSamples};

/// A part of the unit square that has no dent: its corners, one after the other.
type Part = Vec<(f64, f64)>;

/// What of an image goes at one place it is drawn at.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Covered {
    /// These parts of its square.
    Parts(Vec<Part>),
    Whole,
}

/// As much of a sample as may be under a rectangle and is not said to be: what a side that
/// stands between two samples is off by.
const SLIVER: f64 = 1e-6;

/// The least part of the unit square there is, less than a hundredth of a sample of the
/// largest image.
const SPECK: f64 = 1e-12;

impl Covered {
    pub(super) fn nothing() -> Covered {
        Covered::Parts(Vec::new())
    }

    pub(super) fn is_nothing(&self) -> bool {
        matches!(self, Covered::Parts(parts) if parts.is_empty())
    }

    /// Covers what `other` does as well.
    pub(super) fn join(&mut self, other: Covered) {
        match (&mut *self, other) {
            (Covered::Whole, _) => {}
            (_, Covered::Whole) => *self = Covered::Whole,
            (Covered::Parts(parts), Covered::Parts(others)) => parts.extend(others),
        }
    }

    /// What becomes of the image.
    pub(super) fn fate(&self) -> Fate {
        Fate {
            lost: !self.is_nothing(),
            stays: *self != Covered::Whole,
        }
    }

    /// The memory it is held in.
    pub(super) fn held(&self) -> usize {
        match self {
            Covered::Parts(parts) => parts.iter().map(|part| size_of_val(part.as_slice())).sum(),
            Covered::Whole => 0,
        }
    }

    /// Calls `with` for every run of samples that goes of a picture of `width` by `height`:
    /// its row, from the top, and its columns.
    fn runs(&self, (width, height): (usize, usize), mut with: impl FnMut(usize, Range<usize>)) {
        let parts = match self {
            Covered::Parts(parts) => parts,
            Covered::Whole => return (0..height).for_each(|row| with(row, 0..width)),
        };
        let row_height = 1.0 / height as f64;
        for part in parts {
            let Some((low, high)) = span(part.iter().map(|(_, v)| *v)) else {
                continue;
            };
            // 8.9.5.1: the first row is the one at the top.
            for row in cells(1.0 - high, 1.0 - low, height) {
                let top = 1.0 - row as f64 * row_height;
                let bottom = top - (1.0 - SLIVER) * row_height;
                let top = top - SLIVER * row_height;
                if let Some((from, to)) = across(part, bottom, top) {
                    let columns = cells(from, to, width);
                    if !columns.is_empty() {
                        with(row, columns);
                    }
                }
            }
        }
    }
}

/// The least and the most of `numbers`.
fn span(numbers: impl Iterator<Item = f64>) -> Option<(f64, f64)> {
    numbers.fold(None, |span, at| match span {
        None => Some((at, at)),
        Some((least, most)) => Some((least.min(at), most.max(at))),
    })
}

/// Which of the `count` equal parts of the way from 0 to 1 any of is between `from` and `to`.
fn cells(from: f64, to: f64, count: usize) -> Range<usize> {
    let first = (from * count as f64 + SLIVER).floor().max(0.0) as usize;
    let last = (to * count as f64 - SLIVER).ceil().max(0.0) as usize;
    first..last.min(count).max(first)
}

/// How far to the left and to the right `part` goes between the heights `low` and `high`.
fn across(part: &Part, low: f64, high: f64) -> Option<(f64, f64)> {
    let next = part.iter().cycle().skip(1);
    let sides = part.iter().zip(next).filter_map(|(one, other)| {
        let (from, to) = if one.1 <= other.1 {
            (one, other)
        } else {
            (other, one)
        };
        if to.1 < low || from.1 > high {
            return None;
        }
        let rise = to.1 - from.1;
        let at = |height: f64| {
            let way = ((height - from.1) / rise).clamp(0.0, 1.0);
            from.0 + (to.0 - from.0) * way
        };
        match rise > 0.0 {
            true => Some([at(low), at(high)]),
            false => Some([from.0, to.0]),
        }
    });
    span(sides.flatten())
}

/// One side of a part of the unit square: what of it has `u * a + v * b + c` above 0.
#[derive(Clone, Copy)]
struct Side {
    a: f64,
    b: f64,
    c: f64,
}

impl Side {
    /// One that everything is on the inside of.
    const NONE: Side = Side {
        a: 0.0,
        b: 0.0,
        c: 1.0,
    };

    fn height(&self, (u, v): (f64, f64)) -> f64 {
        self.a * u + self.b * v + self.c
    }
}

/// The corners of the square that an image is painted in.
const SQUARE: [(f64, f64); 4] = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];

/// The four sides of `area`, a box of the space that `placed` maps the unit square into.
fn sides_of([x0, y0, x1, y1]: Bounds, placed: &Matrix) -> [Side; 4] {
    let Matrix { a, b, c, d, e, f } = *placed;
    let side = |a, b, c| Side { a, b, c };
    [
        side(a, c, e - x0),
        side(-a, -c, x1 - e),
        side(b, d, f - y0),
        side(-b, -d, y1 - f),
    ]
}

/// The two sides of all that is over `area` at some size about `point`, of the space that
/// `placed` maps the unit square into: what is seen from the point in the direction the
/// area is in. `None` where that is everything, the point being in it.
fn sides_about(point: (f64, f64), area: Rect, placed: &Matrix) -> Option<[Side; 2]> {
    // Two of these are multiplied, and are finite then.
    let far = |at: f64| at.clamp(-1e100, 1e100);
    let Rect { x0, y0, x1, y1 } = area;
    let corners = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)];
    let corners = corners.map(|(x, y)| (far(x - point.0), far(y - point.1)));
    let ends_at = |is_right: bool| {
        let is_end = |line: &&(f64, f64)| {
            let across = corners.map(|(x, y)| line.0 * y - line.1 * x);
            let is_beside = |at: &f64| if is_right { *at >= 0.0 } else { *at <= 0.0 };
            **line != (0.0, 0.0) && across.iter().all(is_beside)
        };
        corners.iter().find(is_end).copied()
    };
    let (right, left) = (ends_at(true)?, ends_at(false)?);
    let Matrix { a, b, c, d, e, f } = *placed;
    let side = |(x, y): (f64, f64), way: f64| Side {
        a: way * (x * b - y * a),
        b: way * (x * d - y * c),
        c: way * (x * (f - point.1) - y * (e - point.0)),
    };
    Some([side(right, 1.0), side(left, -1.0)])
}

/// What of the unit square is on the inside of each of `sides`, where that is anything.
fn part_within(sides: &[Side]) -> Covered {
    let is_beside = |side: &Side| SQUARE.iter().all(|corner| side.height(*corner) < 0.0);
    if sides.iter().any(is_beside) {
        return Covered::nothing();
    }
    let mut part = SQUARE.to_vec();
    for side in sides {
        let height = |at: (f64, f64)| side.height(at);
        let mut left = Vec::with_capacity(part.len() + 1);
        let next = part.iter().cycle().skip(1);
        for (&corner, &next) in part.iter().zip(next) {
            let (here, there) = (height(corner), height(next));
            // One that is no number is of a side that is nowhere, which leaves nothing out.
            if here >= 0.0 || here.is_nan() {
                left.push(corner);
            }
            if (here < 0.0 && there > 0.0) || (here > 0.0 && there < 0.0) {
                let way = here / (here - there);
                let way = if way.is_nan() { 1.0 } else { way };
                let between = |from: f64, to: f64| from + (to - from) * way;
                left.push((between(corner.0, next.0), between(corner.1, next.1)));
            }
        }
        part = left;
    }
    let next = part.iter().cycle().skip(1);
    let twice = part.iter().zip(next);
    let twice: f64 = twice
        .map(|(one, next)| one.0 * next.1 - next.0 * one.1)
        .sum();
    match twice / 2.0 {
        size if size <= SPECK => Covered::nothing(),
        size if size >= 1.0 - SPECK => Covered::Whole,
        _ => Covered::Parts(vec![part]),
    }
}

/// What of the unit square is under `area`, a box of the page: it is drawn by the matrix of
/// `drawn` into a space of which the box beside that is seen, and `view` maps that space into
/// the page's, seen there at every size about the point `about` where there is one. All of it
/// where the matrices are of numbers that place nothing.
pub(super) fn under(
    (ctm, seen): (&Matrix, Bounds),
    view: &Matrix,
    area: Rect,
    about: Option<(f64, f64)>,
) -> Covered {
    let placed = ctm.then(*view);
    if !placed.is_finite() {
        return Covered::Whole;
    }
    let mut sides = [Side::NONE; 8];
    match about {
        None => {
            let area = [area.x0, area.y0, area.x1, area.y1];
            sides[..4].copy_from_slice(&sides_of(area, &placed));
        }
        Some(point) => {
            if let Some(about) = sides_about(point, area, &placed) {
                sides[..2].copy_from_slice(&about);
            }
        }
    }
    sides[4..].copy_from_slice(&sides_of(seen, ctm));
    part_within(&sides)
}

/// Has every sample of `samples` that `covered` has, of rows as an image of the size and
/// the depth of `of` has them, be the pixel `fill`.
fn blank(samples: &mut [u8], of: &ImageSamples, fill: &[u16], covered: &Covered) {
    let (width, height) = (of.width as usize, of.height as usize);
    let bits = of.bits_per_component;
    let stride = (width * fill.len() * usize::from(bits)).div_ceil(8);
    covered.runs((width, height), |row, columns| {
        let Some(row) = samples.get_mut(row * stride..(row + 1) * stride) else {
            return;
        };
        for column in columns {
            for (component, value) in fill.iter().enumerate() {
                set_sample(row, column * fill.len() + component, bits, *value);
            }
        }
    });
}

/// Whether every pixel of a row of `samples` and every row is the same, as an image of the
/// size and the depth of `of` has them with one component.
fn is_even(samples: &[u8], of: &ImageSamples) -> bool {
    let (width, bits) = (of.width as usize, of.bits_per_component);
    let stride = (width * usize::from(bits)).div_ceil(8).max(1);
    let first = sample_at(samples, 0, bits);
    let mut rows = samples.chunks(stride).take(of.height as usize);
    rows.all(|row| (0..width).all(|column| sample_at(row, column, bits) == first))
}

/// The sample of `component` that `/Decode` has say `wanted`, or the nearest to it there is
/// (8.9.5.2); `ends` is what it says where the image has none.
fn sample_of(of: &ImageSamples, component: usize, wanted: f64, ends: (f64, f64)) -> u16 {
    let (first, last) = of.decode.get(component).copied().unwrap_or(ends);
    let most = f64::from((1u32 << of.precision.clamp(1, 16)) - 1);
    let sample = (wanted - first) / (last - first) * most;
    // Where every sample says the same this is no number, which is the first.
    sample.round().clamp(0.0, most) as u16
}

/// The pixel that says nothing in the space of `of`: white, no ink, and for a stencil one
/// that is not painted (8.9.6.2).
fn blank_pixel(of: &ImageSamples) -> Vec<u16> {
    let unit = (0.0, 1.0);
    let all = |wanted: f64| {
        let components = 0..usize::from(of.components);
        components
            .map(|at| sample_of(of, at, wanted, unit))
            .collect()
    };
    match &of.color_space {
        None => all(1.0),
        Some(ImageSpace::Lab { range, .. }) => {
            let [a0, a1, b0, b1] = *range;
            let light = [(100.0, (0.0, 100.0)), (0.0, (a0, a1)), (0.0, (b0, b1))];
            let light = light.iter().enumerate();
            let light = light.map(|(at, (wanted, ends))| sample_of(of, at, *wanted, *ends));
            light.collect()
        }
        Some(ImageSpace::Indexed { base, high, lookup }) => {
            let most = (1u32 << of.precision.clamp(1, 16)) - 1;
            let entry = lightest(base, usize::from(*high).min(most as usize), lookup);
            vec![sample_of(of, 0, entry as f64, (0.0, f64::from(most)))]
        }
        Some(space) if is_of_inks(space) => all(0.0),
        Some(_) => all(1.0),
    }
}

/// Whether more of a component of `space` is less light.
fn is_of_inks(space: &ImageSpace) -> bool {
    match space {
        ImageSpace::Separation { .. } | ImageSpace::DeviceN { .. } => true,
        space => space_components(space) == Some(4),
    }
}

/// The entry of a palette of `base` that is the lightest of those up to `high` (8.6.6.3),
/// the first of several.
fn lightest(base: &ImageSpace, high: usize, lookup: &[u8]) -> usize {
    let components = space_components(base).map_or(1, usize::from).max(1);
    let entries = lookup.chunks_exact(components).take(high + 1);
    let light = entries.map(|entry| {
        let sum: u32 = entry.iter().map(|value| u32::from(*value)).sum();
        match base {
            // Of its lightness alone: the other two are colours.
            ImageSpace::Lab { .. } => entry.first().map_or(0, |value| u32::from(*value)),
            base if is_of_inks(base) => 255 * components as u32 - sum,
            _ => sum,
        }
    });
    let light = light.enumerate();
    let (entry, _) = light.fold((0, None), |best, (entry, light)| match best.1 {
        Some(most) if most >= light => best,
        _ => (entry, Some(light)),
    });
    entry
}

/// An image and what masks it, read whole.
pub(super) struct Picture {
    /// Without what another writer has put with it.
    dict: Dict,
    samples: ImageSamples,
    /// The masks, each under the key that has the image name it.
    masks: Vec<(Name, Dict, ImageSamples)>,
}

/// The document `editor` has, to read images in: as it was opened for those that are as
/// they were then, which is most of them, and as it is for the others.
#[derive(Default)]
pub(super) struct Readers {
    opened: OnceCell<Source>,
    edited: OnceCell<Option<Source>>,
    /// The objects that were looked at and are as they were.
    unchanged: RefCell<HashSet<u32>>,
}

impl Readers {
    fn of(&self, editor: &DocumentEditor, needed: Vec<ObjRef>) -> Option<&Source> {
        let operation = || Operation::new(None);
        if self.is_as_opened(editor, needed) {
            let opened = || Source::opened(editor, operation());
            return Some(self.opened.get_or_init(opened));
        }
        let edited = || Source::edited(editor, operation());
        self.edited.get_or_init(edited).as_ref()
    }

    /// Whether every one of `needed`, and what they name at any remove, is as the document
    /// was opened with.
    fn is_as_opened(&self, editor: &DocumentEditor, mut needed: Vec<ObjRef>) -> bool {
        let mut unchanged = self.unchanged.borrow_mut();
        while let Some(object) = needed.pop() {
            if unchanged.contains(&object.num) {
                continue;
            }
            if editor.has_changed(object) {
                return false;
            }
            unchanged.insert(object.num);
            if let Some(object) = editor.get(object) {
                references_in(&object, &mut needed);
            }
        }
        true
    }
}

impl Picture {
    /// The image `reference`, whose dictionary is `dict`; `None` where it cannot be read, or
    /// no stream of samples would be drawn as it is.
    pub(super) fn read(
        editor: &DocumentEditor,
        readers: &Readers,
        (reference, dict): (ObjRef, &Dict),
    ) -> Option<Picture> {
        let dict = plainly(editor, dict);
        let mut needed = vec![reference];
        for (_, value) in dict.iter() {
            references_in(value, &mut needed);
        }
        let source = readers.of(editor, needed)?;
        let read = |reference: ObjRef, dict: &Dict, is_mask: bool| {
            let dict = dict.clone();
            let found = Found { reference, dict };
            read_exactly(editor, source, &found, is_mask).ok()
        };
        let mut masks = Vec::new();
        for key in [b"SMask".as_slice(), b"Mask"] {
            let key = editor.intern(key);
            let Some(mask) = dict.get(key).and_then(|mask| editor.stream_named(mask)) else {
                continue;
            };
            let object = editor.get(mask)?;
            let of_mask = plainly(editor, object.as_dict()?);
            let samples = read(mask, &of_mask, true)?;
            masks.push((key, of_mask, samples));
        }
        Some(Picture {
            samples: read(reference, &dict, false)?,
            dict,
            masks,
        })
    }

    /// Writes the image at `at` with what is `covered` of it blanked, and its masks at
    /// numbers of their own: something else may name those.
    ///
    /// A mask that lets the same be seen everywhere says nothing of what is covered, and
    /// stays.
    pub(super) fn write(&self, editor: &mut DocumentEditor, at: ObjRef, covered: &Covered) {
        let mut dict = self.dict.clone();
        for (key, of_mask, samples) in &self.masks {
            if is_even(&samples.samples, samples) {
                continue;
            }
            // An alpha of 0 lets nothing be seen (11.6.5.3), and a stencil does not where it
            // does not paint (8.9.6.3).
            let unseen = f64::from(u8::from(samples.stencil));
            let unseen = [sample_of(samples, 0, unseen, (0.0, 1.0))];
            let mut left = samples.clone();
            blank(&mut left.samples, samples, &unseen, covered);
            let reference = editor.allocate();
            let found = Found {
                reference,
                dict: of_mask.clone(),
            };
            write_exactly(editor, &found, &left);
            dict.insert(*key, Object::Ref(reference));
        }
        let mut left = self.samples.clone();
        blank(
            &mut left.samples,
            &self.samples,
            &blank_pixel(&self.samples),
            covered,
        );
        if let Some(opacity) = &mut left.opacity {
            if !is_even(&opacity.samples, &self.samples) {
                blank(&mut opacity.samples, &self.samples, &[0], covered);
            }
        }
        let found = Found {
            reference: at,
            dict,
        };
        write_exactly(editor, &found, &left);
    }
}

/// `dict`, of an image, without what says anything of the picture beside its samples and
/// its masks: the same in other sizes, and what other writers have put with it.
fn plainly(editor: &DocumentEditor, dict: &Dict) -> Dict {
    let others = [
        b"Alternates".as_slice(),
        b"OPI",
        b"Metadata",
        b"PieceInfo",
        b"AF",
    ];
    let others = others.map(|key| editor.intern(key));
    let kept = dict.iter().filter(|(key, _)| !others.contains(key));
    kept.cloned().collect()
}

/// The inline image that replaces one a redaction covered: a single blank
/// sample, as [`scrub_image`](super::scrub_image) writes for an XObject, and a stencil mask
/// kept a stencil mask whose one sample paints nothing (8.9.6.2).
///
/// `span` is the original's, from after `BI` through `EI`; only its
/// dictionary is read, for `/IM` (or `/ImageMask`), and none of it is kept.
fn blank_inline_image(span: &[u8]) -> &'static [u8] {
    let dictionary = span
        .windows(2)
        .position(|w| w == b"ID")
        .and_then(|end| span.get(..end))
        .unwrap_or(span);
    let mut tokens = Tokenizer::new(dictionary);
    let mut previous: Option<Token> = None;
    let mut mask = false;
    while let Some(token) = tokens.next_token() {
        if let (Some(Token::Name(key)), Token::Bool(true)) = (&previous, &token) {
            if key.as_slice() == b"IM" || key.as_slice() == b"ImageMask" {
                mask = true;
            }
        }
        previous = Some(token);
    }
    if mask {
        b"BI /IM true /W 1 /H 1 /BPC 1 ID \x80 EI"
    } else {
        b"BI /W 1 /H 1 /CS /G /BPC 8 ID \xFF EI"
    }
}

/// The inline image (8.9.7) of the entries `dict` and the samples `data`, both as they are
/// written, with what is `covered` of it blanked, from its `BI` through its `EI`. `None` as
/// for [`Picture::read`].
///
/// The samples are written in hexadecimal digits, which hold no `EI`.
pub(super) fn inline_blanked(
    editor: &DocumentEditor,
    readers: &Readers,
    resources: &Dict,
    (dict, data): (&[u8], &[u8]),
    covered: &Covered,
) -> Option<Vec<u8>> {
    // Its colour space is all that it names in them.
    let mut needed = Vec::new();
    if let Some(spaces) = resources.get(Name::COLOR_SPACE) {
        references_in(spaces, &mut needed);
    }
    let source = readers.of(editor, needed)?;
    let mut image = told(source.inline(resources, dict, data)?)?;
    let pixel = blank_pixel(&image);
    let mut samples = std::mem::take(&mut image.samples);
    blank(&mut samples, &image, &pixel, covered);
    let ImageSamples {
        width,
        height,
        bits_per_component,
        ..
    } = image;
    let mut out =
        format!("BI /W {width} /H {height} /BPC {bits_per_component} /F [/AHx /Fl]").into_bytes();
    other_entries(dict, &mut out);
    out.extend_from_slice(b" ID ");
    for byte in tinker_pdf_filters::zlib_compress(&samples) {
        let digit = |half: u8| b"0123456789ABCDEF"[usize::from(half & 0xf)];
        out.extend([digit(byte >> 4), digit(byte)]);
    }
    out.extend_from_slice(b"> EI");
    Some(out)
}

/// The samples of the inline image `image`, where every one was read and a stream of them is
/// drawn as it is.
fn told(image: PageImage) -> Option<ImageSamples> {
    let bits = image.bits_per_component;
    let is_codec_told = match image.codec {
        SampleCodec::Stream | SampleCodec::CcittFax => true,
        SampleCodec::Dct => bits == 8,
        _ => false,
    };
    let of_row = image.width as usize * usize::from(image.components) * usize::from(bits);
    let of_space = image.color_space.as_ref().and_then(space_components);
    let is_whole = image.refused.is_none()
        && image.warnings.is_empty()
        && (image.stencil || of_space == Some(image.components))
        && !image.samples.is_empty()
        && image.samples.len() == of_row.div_ceil(8) * image.height as usize;
    (is_codec_told && is_whole).then(|| ImageSamples {
        width: image.width,
        height: image.height,
        components: image.components,
        bits_per_component: bits,
        precision: bits,
        samples: image.samples,
        color_space: image.color_space,
        space_stated: true,
        decode: image.decode,
        stencil: image.stencil,
        codec: image.codec,
        opacity: None,
        warnings: Vec::new(),
    })
}

/// Writes the entries of `dict`, of an inline image, onto `out`, but those that say how
/// many samples it has and how they are coded.
fn other_entries(dict: &[u8], out: &mut Vec<u8>) {
    const ANEW: [&[u8]; 13] = [
        b"W",
        b"Width",
        b"H",
        b"Height",
        b"BPC",
        b"BitsPerComponent",
        b"F",
        b"Filter",
        b"DP",
        b"DecodeParms",
        b"L",
        b"Length",
        b"DL",
    ];
    let mut tokens = Tokenizer::new(dict);
    while let Some(key) = tokens.next_token() {
        let Token::Name(name) = &key else {
            continue;
        };
        let from = tokens.position();
        let mut open = 0usize;
        while let Some(token) = tokens.next_token() {
            match token {
                Token::ArrayOpen | Token::DictOpen => open += 1,
                Token::ArrayClose | Token::DictClose => open = open.saturating_sub(1),
                _ => {}
            }
            if open == 0 {
                break;
            }
        }
        if !ANEW.contains(&name.as_slice()) {
            let value = dict.get(from..tokens.position()).unwrap_or_default();
            out.push(b' ');
            write_token(out, &key);
            out.push(b' ');
            out.extend_from_slice(value.trim_ascii());
        }
    }
}

impl Cutter<'_> {
    /// What becomes of an inline image (8.9.7), which is painted in the unit square of the
    /// transform in force as one that is an object is.
    ///
    /// Its samples are no tokens, and end where the interpreter says. One that nothing goes
    /// of is written back byte for byte.
    pub(super) fn cuts_image(&mut self, operation: &ContentOperation<'_>, edits: &mut Edits) {
        self.reads(self.frame.image_goes_by());
        let span = operation.inline_image().unwrap_or_default();
        let covered = self.frame.goes_of_image(&self.pen);
        let blank = Cow::Borrowed(blank_inline_image(span));
        let left = match &covered {
            covered if covered.is_nothing() => None,
            Covered::Whole => Some(blank),
            Covered::Parts(_) => {
                let parts = operation.inline_image_parts();
                let left = parts.and_then(|parts| (self.scope.inline_image)(parts, &covered));
                if left.is_none() {
                    let image = Vec::new();
                    let whole = RedactionWarning::WholeImage { image, images: 1 };
                    note(&mut self.report.warnings, whole);
                }
                Some(left.map_or(blank, Cow::Owned))
            }
        };
        self.marks.came(covered.fate());
        let Some(left) = left else {
            edits.write_with(|out| {
                out.extend_from_slice(b"BI");
                out.extend_from_slice(span);
                out.push(b'\n');
            });
            return;
        };
        // One that is this already, which an earlier pass wrote, is not cut again: nothing
        // goes, so nothing is counted, and places that are cut one after another in one
        // stream do not count one image twice.
        let is_cut = left.get(2..).map(<[u8]>::trim_ascii_start) == Some(span.trim_ascii_start());
        self.report.images += usize::from(!is_cut);
        edits.write_with(|out| {
            out.extend_from_slice(&left);
            out.push(b'\n');
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content_filter::EVERYWHERE;

    const EVERYTHING: Rect = Rect {
        x0: f64::MIN,
        y0: f64::MIN,
        x1: f64::MAX,
        y1: f64::MAX,
    };

    fn rect([x0, y0, x1, y1]: [f64; 4]) -> Rect {
        Rect { x0, y0, x1, y1 }
    }

    /// What of the unit square, which `placed` maps onto the page, all of it seen, is under
    /// `area`.
    fn on_page(placed: &Matrix, area: Rect, about: Option<(f64, f64)>) -> Covered {
        under((placed, EVERYWHERE), &Matrix::IDENTITY, area, about)
    }

    /// Which samples of a picture of `size` go, row by row from the top.
    fn gone(covered: &Covered, size: (usize, usize)) -> Vec<Vec<bool>> {
        let mut gone = vec![vec![false; size.0]; size.1];
        covered.runs(size, |row, columns| gone[row][columns].fill(true));
        gone
    }

    /// A generator of the tests' own (SplitMix64), for the same shapes everywhere: numbers
    /// from 0 to 1.
    fn numbers() -> impl FnMut() -> f64 {
        let mut state = 11u64;
        move || {
            state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mixed = (state ^ (state >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            let mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            ((mixed ^ (mixed >> 31)) >> 11) as f64 / (1u64 << 53) as f64
        }
    }

    /// Every sample that has a point under the rectangle that is seen goes, and none of those
    /// that are well beside it or out of sight, however the image is turned, skewed and
    /// flipped, at whatever size about a point it is seen, and however what it is drawn in
    /// stands on the page.
    #[test]
    fn a_sample_goes_where_any_of_it_is_under_the_rectangle() {
        let mut number = numbers();
        let size = (9usize, 7usize);
        for round in 0..400 {
            let mut within = |most: f64| (number() * 2.0 - 1.0) * most;
            let placed = Matrix {
                a: within(60.0),
                b: within(60.0),
                c: within(60.0),
                d: within(60.0),
                e: within(40.0),
                f: within(40.0),
            };
            let (x, y) = (within(50.0), within(50.0));
            let area = rect([x, y, x + 5.0 + within(4.0), y + 9.0 + within(8.0)]);
            let about = (round % 2 == 1).then(|| (within(50.0), within(50.0)));
            let (mut view, mut seen) = (Matrix::IDENTITY, EVERYWHERE);
            if round % 3 == 2 {
                let (x, y) = (within(50.0), within(50.0));
                seen = [x, y, x + 25.0 + within(9.0), y + 25.0 + within(9.0)];
                (view.a, view.b, view.c, view.d) = (0.6, 0.8, -0.8, 0.6);
                (view.e, view.f) = (within(9.0), within(9.0));
            }
            let gone = gone(&under((&placed, seen), &view, area, about), size);
            // How far beside the box a point is.
            let outside = |(x, y): (f64, f64), [x0, y0, x1, y1]: Bounds| {
                let beside = |at: f64, low: f64, high: f64| (low - at).max(at - high);
                beside(x, x0, x1).max(beside(y, y0, y1))
            };
            // How far beside the rectangle or out of sight one is, at the size at which that
            // is least.
            let beside = |(u, v): (f64, f64)| {
                let drawn = placed.apply(u, v);
                let (x, y) = view.apply(drawn.0, drawn.1);
                let at = |size: f64| {
                    let from = about.unwrap_or((0.0, 0.0));
                    let on = (from.0 + (x - from.0) * size, from.1 + (y - from.1) * size);
                    let area = [area.x0, area.y0, area.x1, area.y1];
                    outside(on, area).max(outside(drawn, seen))
                };
                let sizes = 1..if about.is_some() { 4000 } else { 2 };
                let sizes =
                    sizes.map(|step| f64::from(step) / if about.is_some() { 200.0 } else { 1.0 });
                sizes.map(at).fold(f64::INFINITY, f64::min)
            };
            for (row, columns) in gone.iter().enumerate() {
                for (column, is_gone) in columns.iter().enumerate() {
                    let points = (0..25).map(|at| (f64::from(at % 5), f64::from(at / 5)));
                    let points = points.map(|(x, y)| {
                        let u = (column as f64 + 0.01 + x * 0.245) / size.0 as f64;
                        (u, 1.0 - (row as f64 + 0.01 + y * 0.245) / size.1 as f64)
                    });
                    let nearest = points.map(beside).fold(f64::INFINITY, f64::min);
                    let what =
                        format!("{round}: {placed:?} {seen:?} {area:?} {about:?} {row} {column}");
                    assert!(*is_gone || nearest > -0.01, "{what}: {nearest} and stays");
                    // The points are no further apart than this, turned as they are.
                    let apart = 60.0 * 0.5 / size.1 as f64;
                    let is_far = nearest > apart * if about.is_some() { 20.0 } else { 1.0 };
                    assert!(!(*is_gone && is_far), "{what}: {nearest} and goes");
                }
            }
        }
    }

    /// A rectangle whose sides are between samples takes those and none beside; one that is
    /// over everything, or in which the image is seen at every size, takes it whole; one
    /// beside it nothing; and so it is where nothing can be told, of numbers that are none.
    #[test]
    fn what_is_covered_ends_where_the_rectangle_does() {
        let placed = Matrix {
            a: 30.0,
            b: 0.0,
            c: 0.0,
            d: 20.0,
            e: 7.0,
            f: 3.0,
        };
        let covered = on_page(&placed, rect([10.0, 5.0, 16.0, 9.0]), None);
        // Three points a sample across and two up: from the second column and the first row.
        let mut expected = vec![vec![false; 10]; 10];
        for row in &mut expected[7..9] {
            row[1..3].fill(true);
        }
        assert_eq!(gone(&covered, (10, 10)), expected);
        assert_eq!(on_page(&placed, EVERYTHING, None), Covered::Whole);
        let beside = on_page(&placed, rect([37.0, 0.0, 90.0, 90.0]), None);
        assert!(beside.is_nothing(), "{beside:?}");
        let inside = rect([0.0, 0.0, 40.0, 30.0]);
        assert_eq!(on_page(&placed, inside, Some((8.0, 8.0))), Covered::Whole);
        // As far as the image can be seen: up to the rectangle, and one sample into it.
        for (to, count) in [(10.0, 0), (12.0, 2)] {
            let seen = (&placed, [0.0, 0.0, to, 90.0]);
            let area = rect([10.0, 5.0, 16.0, 9.0]);
            let covered = under(seen, &Matrix::IDENTITY, area, None);
            let gone = gone(&covered, (10, 10));
            assert_eq!(gone.concat().iter().filter(|gone| **gone).count(), count);
        }
        let nowhere = Matrix {
            a: f64::NAN,
            ..placed
        };
        assert_eq!(on_page(&nowhere, inside, None), Covered::Whole);
        let far = Matrix {
            e: f64::INFINITY,
            ..placed
        };
        assert_eq!(on_page(&far, inside, None), Covered::Whole);

        let mut both = on_page(&placed, rect([10.0, 5.0, 16.0, 9.0]), None);
        both.join(on_page(&placed, rect([7.0, 3.0, 9.0, 4.0]), None));
        expected[9][0] = true;
        assert_eq!(gone(&both, (10, 10)), expected);
        both.join(Covered::Whole);
        assert_eq!(both, Covered::Whole);
    }

    fn image(space: Option<ImageSpace>, components: u8, bits: u8) -> ImageSamples {
        ImageSamples {
            width: 1,
            height: 1,
            components,
            bits_per_component: bits,
            precision: bits,
            samples: Vec::new(),
            stencil: space.is_none(),
            color_space: space,
            space_stated: true,
            decode: Vec::new(),
            codec: SampleCodec::Stream,
            opacity: None,
            warnings: Vec::new(),
        }
    }

    /// A blank pixel is white in every space, or of no ink, whatever `/Decode` makes of the
    /// samples.
    #[test]
    fn a_blank_pixel_says_nothing_in_its_space() {
        let gray = || Box::new(ImageSpace::DeviceGray);
        let separation = ImageSpace::Separation {
            colorant: b"Spot".to_vec(),
            alternate: gray(),
        };
        let palette = |base: ImageSpace, high: u8, lookup: &[u8]| ImageSpace::Indexed {
            base: Box::new(base),
            high,
            lookup: lookup.to_vec(),
        };
        let lab = || ImageSpace::Lab {
            white: [0.95, 1.0, 1.09],
            range: [-100.0, 100.0, -50.0, 150.0],
        };
        for (space, components, bits, pixel) in [
            (None, 1, 1, vec![1]),
            (Some(ImageSpace::DeviceGray), 1, 4, vec![15]),
            (Some(ImageSpace::DeviceRgb), 3, 16, vec![0xffff; 3]),
            (Some(ImageSpace::DeviceCmyk), 4, 8, vec![0; 4]),
            (Some(separation), 1, 8, vec![0]),
            // Nothing of either colour: half of the one range and a quarter of the other.
            (Some(lab()), 3, 8, vec![255, 128, 64]),
            (
                Some(palette(
                    ImageSpace::DeviceRgb,
                    2,
                    &[9, 9, 9, 90, 90, 90, 80, 80, 99],
                )),
                1,
                8,
                vec![1],
            ),
            // The lightest is one that a sample of two bits cannot say.
            (
                Some(palette(ImageSpace::DeviceGray, 4, &[1, 7, 7, 2, 9])),
                1,
                2,
                vec![1],
            ),
            (
                Some(palette(
                    ImageSpace::DeviceCmyk,
                    1,
                    &[9, 0, 0, 9, 0, 9, 0, 0],
                )),
                1,
                1,
                vec![1],
            ),
            (
                Some(palette(lab(), 1, &[50, 255, 255, 60, 0, 0])),
                1,
                1,
                vec![1],
            ),
        ] {
            let what = format!("{space:?}");
            assert_eq!(
                blank_pixel(&image(space, components, bits)),
                pixel,
                "{what}"
            );
        }
        let decoded = |space, components: u8, decode: &[(f64, f64)]| {
            let mut image = image(space, components, 8);
            image.decode = decode.to_vec();
            blank_pixel(&image)
        };
        assert_eq!(decoded(None, 1, &[(1.0, 0.0)]), [0]);
        let inverted = [(1.0, 0.0); 4];
        assert_eq!(
            decoded(Some(ImageSpace::DeviceCmyk), 4, &inverted),
            [255; 4]
        );
        let gray = |decode| decoded(Some(ImageSpace::DeviceGray), 1, &[decode]);
        // As near as it gets, and the first where every sample says the same.
        assert_eq!(gray((0.0, 0.5)), [255]);
        assert_eq!(gray((0.0, 2.0)), [128]);
        assert_eq!(gray((0.3, 0.3)), [255]);
        assert_eq!(gray((1.0, 1.0)), [0]);
    }

    /// The entries of an inline image but those that say how its samples are coded, as they
    /// were written.
    #[test]
    fn an_inline_image_keeps_its_other_entries() {
        let mut out = Vec::new();
        let dict = b" /W 9 /H 3 /BPC 8 /CS [/I /RGB 1 <ff00>] /F [/AHx /Fl] /DP [null <</K -1>>]\
            /D[1 0]/Mask [ 1 2 ]/A#20B (x) /IM\n false /L 12 /I true";
        other_entries(dict, &mut out);
        let kept = " /CS [/I /RGB 1 <ff00>] /D [1 0] /Mask [ 1 2 ] /A#20B (x) /IM false /I true";
        assert_eq!(String::from_utf8_lossy(&out), kept);
        for broken in [&b"/CS"[..], b"/CS [", b"9 (x /CS", b"/W", b"", b"]] >> /D"] {
            other_entries(broken, &mut Vec::new());
        }
    }
}
