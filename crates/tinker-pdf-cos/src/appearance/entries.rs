//! Reading an annotation's dictionary: each entry as its table says it is, or
//! [`Malformed`].

use std::collections::HashSet;
use std::ops::Deref;
use std::sync::Arc;

use crate::build::BlendMode;
use crate::limits;
use crate::object::{Dict, ObjRef, Object};
use crate::pages::Rect;
use crate::resolve::{behind, Resolve};

use super::paint::Point;

/// An annotation's `/Rect` (12.5.2), or `None` where nothing can be drawn in
/// it ([`drawable`]).
pub(crate) fn rect_of(doc: &dyn Resolve, dict: &Dict) -> Option<Rect> {
    Rect::read(doc, dict, doc.intern(b"Rect")).and_then(drawable)
}

/// `rect`, where an appearance can be its size: it encloses something, and its
/// corners are finite numbers within [`MAX_NUMBER`].
pub(super) fn drawable(rect: Rect) -> Option<Rect> {
    let sane = [rect.x0, rect.y0, rect.x1, rect.y1].into_iter().all(sane);
    (sane && !rect.is_empty()).then_some(rect)
}

/// The blend mode an annotation is painted onto its page in, by its `/BM` (ISO 32000-2
/// Table 166), a name: `Normal` where it has none, or none of a mode (11.3.5).
///
/// It is for whoever paints the appearance to paint it so, as one object (12.5.5).
pub(crate) fn blend_of(doc: &dyn Resolve, annotation: &Dict) -> BlendMode {
    doc.resolve_key(annotation, doc.intern(b"BM"))
        .as_name()
        .and_then(|name| doc.name_bytes(name))
        .and_then(|name| BlendMode::from_name(&name))
        .unwrap_or(BlendMode::Normal)
}

/// The largest magnitude a number read here may have: Annex C's limit on a
/// real (ISO 32000-1 Table C.1, ±3.403 × 10³⁸).
///
/// A coordinate past it is not one a conforming writer emits, and it is
/// read as [`Malformed`]. That keeps everything this module computes from
/// the dictionary far inside an `f64`, so no sum or product of what it reads
/// reaches infinity, and every number it writes is one a reader takes back
/// whole.
pub(super) const MAX_NUMBER: f64 = 3.403e38;

/// Whether a number read from the dictionary is finite and within
/// [`MAX_NUMBER`].
pub(super) fn sane(v: f64) -> bool {
    v.is_finite() && v.abs() <= MAX_NUMBER
}

/// An entry that is present and is not what its table says it is.
///
/// Every reader below that can meet one returns it rather than reading past
/// it, and the subtype being drawn then declines the appearance: dropping one
/// bad element of `/L` and pairing what is left moves every later
/// coordinate, an `/RD` that is not read draws the shape somewhere its
/// producer did not put it, and an ending Table 176 does not list drawn as
/// none is an arrow left off. A wrong appearance is worse than none, and
/// declining repairs nothing, so nothing here is a leniency to warn about
/// (ruling 10): the annotation is left as it came, as an unknown subtype is.
#[derive(Debug, PartialEq)]
pub(super) struct Malformed;

/// What a strict reader makes of an optional entry: absent (`None`), read,
/// or [`Malformed`].
pub(super) type Entry<T> = Result<Option<T>, Malformed>;

/// How many numbers a list has that its table gives no length, `/Vertices` and the like: as
/// many as an array is read to have.
pub(super) const ANY: usize = limits::MAX_ARRAY_LEN;

/// An entry that is an array of at most `most` finite numbers, each element a
/// number or a reference to one (7.3.10). An absent or null entry is `Ok(None)`;
/// one that is not an array, has more elements, or holds one that is not a finite
/// number within [`MAX_NUMBER`], is [`Malformed`].
///
/// Any number of annotations may refer to one array, so nothing is copied to be
/// read, and nothing is read of one that is longer than its table has it.
pub(super) fn numbers_of(
    doc: &dyn Resolve,
    dict: &Dict,
    key: &[u8],
    most: usize,
) -> Entry<Vec<f64>> {
    let Some(value) = dict.get(doc.intern(key)) else {
        return Ok(None);
    };
    behind(doc, value, |value| match value {
        Object::Null => Ok(None),
        value => numbers_in(doc, value, most).map(Some),
    })
}

/// The numbers an array object holds, or [`Malformed`] when it is not an array of
/// at most `most` elements or one of them is not a finite number within
/// [`MAX_NUMBER`].
pub(super) fn numbers_in(
    doc: &dyn Resolve,
    array: &Object,
    most: usize,
) -> Result<Vec<f64>, Malformed> {
    let items = array.as_array().filter(|items| items.len() <= most);
    let numbers = items.ok_or(Malformed)?.iter().map(|item| {
        let number = behind(doc, item, Object::as_number);
        number.filter(|v| sane(*v)).ok_or(Malformed)
    });
    numbers.collect()
}

/// A number entry: absent or null is `Ok(None)`, and anything but a finite
/// number within [`MAX_NUMBER`] is [`Malformed`].
pub(super) fn number_of(doc: &dyn Resolve, dict: &Dict, key: &[u8]) -> Entry<f64> {
    let value = doc.resolve_key(dict, doc.intern(key));
    if value.is_null() {
        return Ok(None);
    }
    match value.as_number() {
        Some(v) if sane(v) => Ok(Some(v)),
        _ => Err(Malformed),
    }
}

/// A name entry: absent or null is `Ok(None)`, and anything but a name is
/// [`Malformed`].
pub(super) fn name_of(doc: &dyn Resolve, dict: &Dict, key: &[u8]) -> Entry<Vec<u8>> {
    let value = doc.resolve_key(dict, doc.intern(key));
    if value.is_null() {
        return Ok(None);
    }
    value
        .as_name()
        .and_then(|name| doc.name_bytes(name))
        .map(|name| Some(name.to_vec()))
        .ok_or(Malformed)
}

/// A text string entry (7.9.2.2), decoded: absent or null is `Ok(None)`, and
/// anything but a string is [`Malformed`].
pub(super) fn text_in(doc: &dyn Resolve, dict: &Dict, key: &[u8]) -> Entry<String> {
    let value = doc.resolve_key(dict, doc.intern(key));
    if value.is_null() {
        return Ok(None);
    }
    let string = value.as_string().ok_or(Malformed)?;
    Ok(Some(crate::decode_text_string(&string.bytes)))
}

/// A dictionary that an annotation has, or a stream's, as it lies where it is an object of
/// its own: any number of them may refer to one.
#[derive(Debug)]
pub(super) struct HeldDict(Arc<Object>);

impl HeldDict {
    /// `value`, or [`Malformed`] where that is no dictionary and no stream.
    pub(super) fn of(value: Arc<Object>) -> Result<HeldDict, Malformed> {
        let is_one = value.as_dict().is_some();
        is_one.then_some(HeldDict(value)).ok_or(Malformed)
    }
}

impl Default for HeldDict {
    fn default() -> HeldDict {
        HeldDict(Arc::new(Object::Dict(Dict::new())))
    }
}

impl Deref for HeldDict {
    type Target = Dict;

    fn deref(&self) -> &Dict {
        static NONE: Dict = Dict::new();
        self.0.as_dict().unwrap_or(&NONE)
    }
}

/// An array that an annotation has, as [`HeldDict`] is a dictionary.
#[derive(Debug)]
pub(super) struct HeldArray(Arc<Object>);

impl Default for HeldArray {
    fn default() -> HeldArray {
        HeldArray(Arc::new(Object::Array(Vec::new())))
    }
}

impl Deref for HeldArray {
    type Target = [Object];

    fn deref(&self) -> &[Object] {
        self.0.as_array().unwrap_or_default()
    }
}

/// A dictionary entry, or a stream's dictionary: absent or null is `Ok(None)`,
/// and anything else is [`Malformed`].
pub(super) fn dict_in(doc: &dyn Resolve, dict: &Dict, key: &[u8]) -> Entry<HeldDict> {
    let value = doc.resolve_key(dict, doc.intern(key));
    if value.is_null() {
        return Ok(None);
    }
    HeldDict::of(value).map(Some)
}

/// An array entry's elements as they stand there: absent or null is
/// `Ok(None)`, and anything but an array is [`Malformed`].
pub(super) fn items_in(doc: &dyn Resolve, dict: &Dict, key: &[u8]) -> Entry<HeldArray> {
    let value = doc.resolve_key(dict, doc.intern(key));
    if value.is_null() {
        return Ok(None);
    }
    let is_one = value.as_array().is_some();
    is_one.then_some(Some(HeldArray(value))).ok_or(Malformed)
}

/// What `item` of an array is, wherever that is: followed through each reference there is
/// to it, each of which is followed once by all that share `followed`. `Ok(None)` where one
/// of them has been, since it is what was found then, and [`Malformed`] where they lead
/// nowhere.
pub(super) fn followed_once(
    doc: &dyn Resolve,
    item: &Object,
    followed: &mut HashSet<ObjRef>,
) -> Entry<Arc<Object>> {
    let Some(mut next) = item.as_objref() else {
        return Ok(Some(Arc::new(item.clone())));
    };
    let mut own = Vec::new();
    let most = doc.document().limits().objects.max_resolve_depth as usize;
    while own.len() < most && !own.contains(&next) {
        if !followed.insert(next) {
            return Ok(None);
        }
        own.push(next);
        let object = doc.get(next).map_err(|_| Malformed)?;
        match object.as_objref() {
            Some(further) => next = further,
            None => return Ok(Some(object)),
        }
    }
    Err(Malformed)
}

/// A boolean entry, false when it is absent; [`Malformed`] for anything else.
pub(super) fn flag_in(doc: &dyn Resolve, dict: &Dict, key: &[u8]) -> Result<bool, Malformed> {
    match *doc.resolve_key(dict, doc.intern(key)) {
        Object::Null => Ok(false),
        Object::Bool(value) => Ok(value),
        _ => Err(Malformed),
    }
}

/// An annotation colour entry (12.5.2 `/C`, and `/IC`): grey, RGB or CMYK,
/// as RGB. `Ok(None)` when it is absent or empty — 12.5.2's
/// "transparent", which is not a colour — and [`Malformed`] when it is not
/// an array of none, one, three or four finite numbers. A component outside
/// 0 to 1 is clamped into it, which is what a renderer handed it does.
pub(super) fn color_of(doc: &dyn Resolve, dict: &Dict, key: &[u8]) -> Entry<[f64; 3]> {
    let Some(n) = numbers_of(doc, dict, key, 4)? else {
        return Ok(None);
    };
    let n: Vec<f64> = n.iter().map(|v| v.clamp(0.0, 1.0)).collect();
    if n.is_empty() {
        return Ok(None);
    }
    rgb_of(&n).map(Some).ok_or(Malformed)
}

/// The colour that one number is as a grey, three as an RGB one or four as a CMYK
/// one, as RGB: `None` for any other count of them.
pub(crate) fn rgb_of(components: &[f64]) -> Option<[f64; 3]> {
    match *components {
        [g] => Some([g; 3]),
        [r, g, b] => Some([r, g, b]),
        [c, m, y, k] => Some([c, m, y].map(|ink| (1.0 - ink) * (1.0 - k))),
        _ => None,
    }
}

/// The colour a line-like annotation strokes with: `/C`, or black when the
/// entry is absent — the convention `Underline` and `StrikeOut` already
/// follow here. An empty `/C` is 12.5.2's "transparent", and strokes nothing.
pub(super) fn stroke_color_of(doc: &dyn Resolve, dict: &Dict) -> Entry<[f64; 3]> {
    color_or(doc, dict, [0.0, 0.0, 0.0])
}

/// `/C` as a look's one colour: `default` when the entry is absent, and `None`
/// when it is empty, 12.5.2's "transparent".
pub(super) fn color_or(doc: &dyn Resolve, dict: &Dict, default: [f64; 3]) -> Entry<[f64; 3]> {
    color_at(doc, dict, b"C", Some(default))
}

/// A colour entry ([`color_of`]) that something else stands in for where it is
/// absent: `default` then, and `None` where it is there and empty.
pub(super) fn color_at(
    doc: &dyn Resolve,
    dict: &Dict,
    key: &[u8],
    default: Option<[f64; 3]>,
) -> Entry<[f64; 3]> {
    match *doc.resolve_key(dict, doc.intern(key)) {
        Object::Null => Ok(default),
        _ => color_of(doc, dict, key),
    }
}

/// The border width, from `/BS /W` or the legacy `/Border` array (12.5.4),
/// one by default. [`Malformed`]: a `/BS` that is not a dictionary, a width
/// that is not a finite number at least zero, and a `/Border` that is not
/// three numbers and an optional dash array (Table 164).
pub(super) fn border_width(doc: &dyn Resolve, dict: &Dict) -> Result<f64, Malformed> {
    let style = doc.resolve_key(dict, doc.intern(b"BS"));
    if !style.is_null() {
        let style = style.as_dict().ok_or(Malformed)?;
        if let Some(width) = number_of(doc, style, b"W")? {
            return if width >= 0.0 {
                Ok(width)
            } else {
                Err(Malformed)
            };
        }
    }
    let border = doc.resolve_key(dict, doc.intern(b"Border"));
    if border.is_null() {
        return Ok(1.0);
    }
    let items = border.as_array().ok_or(Malformed)?;
    let (Some(head), true) = (items.get(..3), items.len() <= 4) else {
        return Err(Malformed);
    };
    let head = numbers_in(doc, &Object::Array(head.to_vec()), 3)?;
    // /Border is [hradius vradius width], so the width is the third entry.
    match head.get(2) {
        Some(width) if *width >= 0.0 => Ok(*width),
        _ => Err(Malformed),
    }
}

/// The style of a border (12.5.4 Table 166's `/BS /S`): `S`, `D`, `B`, `I` or
/// `U`, `None` where there is no such entry. [`Malformed`]: a `/BS` that is not a
/// dictionary, and a name the table does not list.
pub(super) fn style_name(doc: &dyn Resolve, dict: &Dict) -> Entry<Vec<u8>> {
    let Some(style) = dict_in(doc, dict, b"BS")? else {
        return Ok(None);
    };
    match name_of(doc, &style, b"S")? {
        Some(name) if !matches!(name.as_slice(), b"S" | b"D" | b"B" | b"I" | b"U") => {
            Err(Malformed)
        }
        name => Ok(name),
    }
}

/// The radii of a border's corners, across and up, the first two numbers of
/// `/Border` (12.5.2 Table 164): zero, a square corner, where there is no
/// `/Border`, and where a `/BS` stands in for it (12.5.4), which has none.
pub(super) fn corner_radii(doc: &dyn Resolve, dict: &Dict) -> Result<(f64, f64), Malformed> {
    let border = doc.resolve_key(dict, doc.intern(b"Border"));
    if border.is_null() || !doc.resolve_key(dict, doc.intern(b"BS")).is_null() {
        return Ok((0.0, 0.0));
    }
    let head = border.as_array().and_then(|items| items.get(..2));
    match numbers_in(doc, &Object::Array(head.ok_or(Malformed)?.to_vec()), 2)?.as_slice() {
        &[across, up] => Ok((across, up)),
        _ => Err(Malformed),
    }
}

/// The dash pattern a border is drawn with (12.5.4 Table 166): `/BS /D` when
/// `/BS /S` is `/D`, defaulting to `[3]`; otherwise the legacy `/Border`'s
/// optional fourth element. `Ok(None)` is a solid line, and so is an empty
/// pattern, as 8.4.3.6's `[] 0 d` is.
///
/// [`Malformed`]: what [`style_name`] refuses, a `/Border` that is not an array,
/// and a pattern 8.4.3.6 refuses — an element that is not a finite number, a
/// negative one, or every one zero, which a viewer handed `[0 0] 0 d` draws as
/// nothing at all — or one of more than the document is held to
/// ([`limits::MAX_DASH_ELEMENTS`]).
pub(super) fn dash_of(doc: &dyn Resolve, dict: &Dict) -> Entry<Vec<f64>> {
    let most = doc.document().limits().model.max_dash_elements;
    let pattern = if let Some(style) = dict_in(doc, dict, b"BS")? {
        if style_name(doc, dict)?.as_deref() != Some(b"D") {
            return Ok(None);
        }
        numbers_of(doc, &style, b"D", most)?.unwrap_or_else(|| vec![3.0])
    } else {
        let border = doc.resolve_key(dict, doc.intern(b"Border"));
        if border.is_null() {
            return Ok(None);
        }
        match border.as_array().ok_or(Malformed)?.get(3) {
            None => return Ok(None),
            Some(items) => behind(doc, items, |items| numbers_in(doc, items, most))?,
        }
    };
    if pattern.is_empty() {
        return Ok(None);
    }
    let valid = pattern.iter().all(|v| *v >= 0.0) && pattern.iter().any(|v| *v > 0.0);
    if valid {
        Ok(Some(pattern))
    } else {
        Err(Malformed)
    }
}

/// The constant opacity a markup annotation is painted with (12.5.6.2
/// Table 170 `/CA`, and ISO 32000-2's `/ca` for what is filled), as
/// `(stroking, non-stroking)`, when either is below one.
///
/// The appearance carries it as an `ExtGState`, because the renderer — this
/// one and every other — reads opacity from the content, not from the
/// annotation. It is applied per operator, so where a fill and a stroke
/// overlap (the inner half of a border) the two compose; that is the same
/// appearance every producer that writes `/CA` into a `gs` makes.
///
/// A value outside 0 to 1 is clamped into it, as a colour component is: it
/// is the value a renderer handed it would use. One that is not a number is
/// [`Malformed`].
pub(super) fn opacity_of(doc: &dyn Resolve, dict: &Dict) -> Entry<(f64, f64)> {
    let stroking = number_of(doc, dict, b"CA")?.map_or(1.0, |v| v.clamp(0.0, 1.0));
    let filling = number_of(doc, dict, b"ca")?.map_or(stroking, |v| v.clamp(0.0, 1.0));
    Ok((stroking < 1.0 || filling < 1.0).then_some((stroking, filling)))
}

/// The rectangle a shape is drawn in: `/Rect` less `/RD` (12.5.6.8
/// Table 177, and the caret's and free text's tables), whose four numbers
/// are the differences at the left, top, right and bottom.
///
/// No `/RD` is the whole of `/Rect`. Table 177 asks for four differences,
/// each at least zero, that leave the shape some width and height; an `/RD`
/// that is anything else — a count other than four, an element that is not
/// a finite number, a negative difference, two that meet across the
/// rectangle — is [`Malformed`], since the shape it puts somewhere is a
/// guess at where its producer meant.
pub(super) fn drawn_rect(doc: &dyn Resolve, dict: &Dict, rect: Rect) -> Result<Rect, Malformed> {
    let Some(rd) = numbers_of(doc, dict, b"RD", 4)? else {
        return Ok(rect);
    };
    let &[left, top, right, bottom] = rd.as_slice() else {
        return Err(Malformed);
    };
    let valid = [left, top, right, bottom].iter().all(|v| *v >= 0.0)
        && left + right < rect.x1 - rect.x0
        && top + bottom < rect.y1 - rect.y0;
    if !valid {
        return Err(Malformed);
    }
    Ok(Rect {
        x0: rect.x0 + left,
        y0: rect.y0 + bottom,
        x1: rect.x1 - right,
        y1: rect.y1 - top,
    })
}

/// The `/QuadPoints` of a markup annotation, none when the entry is absent;
/// [`Malformed`] when it is not a whole number of quads of finite numbers.
///
/// Each quad's corners come back in the order nearly every producer writes
/// them and this crate's own constructors do: the upper left, the upper right,
/// the lower left and the lower right of the text it marks ([`by_rows`]).
pub(super) fn quads_of(doc: &dyn Resolve, dict: &Dict) -> Result<Vec<[f64; 8]>, Malformed> {
    let numbers = numbers_of(doc, dict, b"QuadPoints", ANY)?.unwrap_or_default();
    if numbers.len() % 8 != 0 {
        return Err(Malformed);
    }
    Ok(numbers
        .chunks_exact(8)
        .map(|c| by_rows([c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7]]))
        .collect())
}

/// A quad's corners as the upper left, the upper right, the lower left and the
/// lower right of its text, whichever of two orders it was written in.
///
/// 12.5.6.10 says the vertices go round the quad counter-clockwise, the text
/// standing on the edge from the first to the second. What files hold goes by
/// rows instead, neither clockwise nor counter-clockwise, and a quad of either
/// kind drawn as the other is a bow tie. The two are told apart by their first
/// and their last pair of corners: by rows both run along the text, the same
/// way, and round the outline they run opposite ways. An outline that goes
/// round clockwise is one written from the upper left on, since its first edge
/// is then the text's top.
fn by_rows(quad: [f64; 8]) -> [f64; 8] {
    let [x1, y1, x2, y2, x3, y3, x4, y4] = quad;
    if (x2 - x1) * (x4 - x3) + (y2 - y1) * (y4 - y3) >= 0.0 {
        return quad;
    }
    // Twice the area the outline encloses, positive when it is
    // counter-clockwise: half the cross product of its diagonals, twice.
    if (x3 - x1) * (y4 - y2) - (y3 - y1) * (x4 - x2) > 0.0 {
        [x4, y4, x3, y3, x1, y1, x2, y2]
    } else {
        [x1, y1, x2, y2, x4, y4, x3, y3]
    }
}

/// An array of alternating x and y coordinates, as points (12.5.6.9's
/// `/Vertices`, each path of 12.5.6.13's `/InkList`, and Table 174's `/CL`).
/// An odd count is [`Malformed`]: its last number names no point, and which
/// number is the one too many is not knowable.
pub(super) fn points_of(numbers: &[f64]) -> Result<Vec<Point>, Malformed> {
    if numbers.len() % 2 != 0 {
        return Err(Malformed);
    }
    Ok(numbers.chunks_exact(2).map(|c| (c[0], c[1])).collect())
}
