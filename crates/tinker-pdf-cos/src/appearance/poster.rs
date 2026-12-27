//! What stands where a medium would play — a movie (12.5.6.17), a screen
//! (12.5.6.18), a 3D artwork (13.6.2), rich media (ISO 32000-2 13.7.2) — by the
//! design `docs/design/annotation-looks.md` states: the medium's own picture
//! where its dictionary holds one, and a mark that says what plays there where
//! it holds none.

use std::sync::Arc;

use crate::name::NameTable;
use crate::object::{Dict, Object};
use crate::pages::Rect;
use crate::resolve::Resolve;

use super::border::Border;
use super::entries::{
    color_at, color_or, dict_in, flag_in, items_in, name_of, numbers_of, sane, text_in, Entry,
    HeldDict, Malformed,
};
use super::icons::{cube, play, speaker, Picture, UNITS};
use super::paint::{boxed, contrast, op, set_up, Paint};
use super::stamp::size_of;
use super::Look;

/// The ground of a poster whose dictionary gives none: a dark slate.
const GROUND: [f64; 3] = [0.20, 0.22, 0.26];
/// The border of one, and the outline of every icon.
const EDGE: [f64; 3] = [0.0; 3];

/// What plays where a poster stands, which is what its mark says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Medium {
    Moving,
    Sound,
    Solid,
}

/// A box a picture is drawn in after a turn by quarters: its size as the
/// picture has it, and the matrix that carries that onto the page.
pub(super) struct Turned {
    pub(super) width: f64,
    pub(super) height: f64,
    pub(super) matrix: [f64; 6],
}

impl Turned {
    /// `rect`, what is in it turned counter-clockwise by `quarters`.
    pub(super) fn of(rect: Rect, quarters: u8) -> Self {
        let Rect { x0, y0, x1, y1 } = rect;
        let (across, up) = (x1 - x0, y1 - y0);
        let (width, height, matrix) = match quarters % 4 {
            0 => (across, up, [1.0, 0.0, 0.0, 1.0, x0, y0]),
            1 => (up, across, [0.0, 1.0, -1.0, 0.0, x1, y0]),
            2 => (across, up, [-1.0, 0.0, 0.0, -1.0, x1, y1]),
            _ => (up, across, [0.0, -1.0, 1.0, 0.0, x0, y1]),
        };
        Self {
            width,
            height,
            matrix,
        }
    }

    /// The matrix that scales a picture by `scale` and stands its origin at
    /// `at` in the box.
    fn placed(&self, scale: (f64, f64), at: (f64, f64)) -> [f64; 6] {
        let [a, b, c, d, e, f] = self.matrix;
        [
            a * scale.0,
            b * scale.0,
            c * scale.1,
            d * scale.1,
            a * at.0 + c * at.1 + e,
            b * at.0 + d * at.1 + f,
        ]
    }

    /// Draws the XObject `named`, whose own box is `picture`, scaled by `scale`,
    /// what is left over of this one shared by `share`: the parts of it at the
    /// left and under the picture.
    pub(super) fn show(
        &self,
        named: &Object,
        picture: Rect,
        scale: (f64, f64),
        share: (f64, f64),
        look: &mut Look,
    ) {
        let width = (picture.x1 - picture.x0) * scale.0;
        let height = (picture.y1 - picture.y0) * scale.1;
        let at = (
            (self.width - width) * share.0 - picture.x0 * scale.0,
            (self.height - height) * share.1 - picture.y0 * scale.1,
        );
        look.out.extend_from_slice(b"q\n");
        op(&mut look.out, &self.placed(scale, at), b"cm");
        look.out.extend_from_slice(b"/Im0 Do\nQ\n");
        look.resource(b"XObject", b"Im0", named.clone());
    }

    /// Draws the mark of `medium` in the middle, in the colour that shows on
    /// `ground`.
    fn mark(&self, medium: Medium, ground: Option<[f64; 3]>, out: &mut Vec<u8>) {
        let side = self.width.min(self.height) / 2.0;
        let unit = side / UNITS;
        let at = ((self.width - side) / 2.0, (self.height - side) / 2.0);
        let ink = contrast(ground);
        let matrix = self.placed((unit, unit), at);
        let filled = medium == Medium::Sound;
        let mut picture = Picture::in_one(matrix, side, ink, filled, out);
        match medium {
            Medium::Moving => play(&mut picture),
            Medium::Sound => speaker(&mut picture),
            Medium::Solid => cube(&mut picture, 2.0),
        }
        picture.end();
    }
}

/// Fills each of `grounds`, those that have a colour, draws a border of `edge`
/// just inside `rect`, as the annotation's `/BS` or `/Border` says, and returns
/// what is inside the border.
fn framed(
    doc: &dyn Resolve,
    annotation: &Dict,
    rect: Rect,
    grounds: &[(Rect, Option<[f64; 3]>)],
    edge: Option<[f64; 3]>,
    out: &mut Vec<u8>,
) -> Option<Rect> {
    let border = Border::of(doc, annotation).ok()?;
    let mut interior = None;
    for &(around, ground) in grounds {
        if let Some(ground) = ground {
            op(out, &ground, b"rg");
            if around == rect {
                border.ground(out, around);
                interior = Some(ground);
            } else {
                boxed(out, around);
            }
            out.extend_from_slice(b"f\n");
        }
    }
    let paint = Paint {
        stroke: edge,
        fill: None,
        width: border.width,
    };
    out.extend_from_slice(b"q\n");
    set_up(doc, annotation, &paint, out)?;
    if paint.strokes() {
        border.draw(out, rect, interior);
    }
    out.extend_from_slice(b"Q\n");
    Some(if paint.strokes() {
        border.inside(rect, 0.0)
    } else {
        rect
    })
}

/// A number of degrees that is a whole number of quarter turns, as how many of
/// them, none where there is no entry.
pub(super) fn quarters_in(doc: &dyn Resolve, dict: &Dict, key: &[u8]) -> Result<u8, Malformed> {
    match *doc.resolve_key(dict, doc.intern(key)) {
        Object::Null => Ok(0),
        Object::Int(degrees) if degrees % 90 == 0 => {
            u8::try_from((degrees / 90).rem_euclid(4)).map_err(|_| Malformed)
        }
        _ => Err(Malformed),
    }
}

/// A movie's poster (12.5.6.17): its movie dictionary's `/Poster` image (13.4
/// Table 295), and the play mark where that names no picture.
pub(super) fn movie(
    doc: &dyn Resolve,
    annotation: &Dict,
    rect: Rect,
    look: &mut Look,
) -> Option<()> {
    let movie = dict_in(doc, annotation, b"Movie").ok()?.unwrap_or_default();
    let clockwise = quarters_in(doc, &movie, b"Rotate").ok()?;
    let aspect = match numbers_of(doc, &movie, b"Aspect", 2).ok()?.as_deref() {
        None => None,
        Some(&[width, height]) if width > 0.0 && height > 0.0 => Some((width, height)),
        Some(_) => return None,
    };
    let poster = movie.get(doc.intern(b"Poster"));
    let image = match poster.map(|poster| (poster, doc.resolve(poster))) {
        None => None,
        Some((_, value)) if matches!(*value, Object::Null | Object::Bool(_)) => None,
        Some((poster, _)) => Some((poster, size_of(doc, poster.as_objref()?)?)),
    };
    let ground = color_or(doc, annotation, GROUND).ok()?;
    let grounds = [(rect, ground)];
    let inside = framed(doc, annotation, rect, &grounds, Some(EDGE), &mut look.out)?;

    let quarters = 4 - clockwise;
    let Some((image, own)) = image else {
        Turned::of(rect, quarters).mark(Medium::Moving, ground, &mut look.out);
        return Some(());
    };
    if inside.is_empty() {
        return Some(());
    }
    let within = Turned::of(inside, quarters);
    let (width, height) = aspect.unwrap_or(own);
    let scale = (within.width / width).min(within.height / height);
    // An image is drawn over the unit square (8.9.5).
    let unit = Rect {
        x0: 0.0,
        y0: 0.0,
        x1: 1.0,
        y1: 1.0,
    };
    let scale = (width * scale, height * scale);
    within.show(image, unit, scale, (0.5, 0.5), look);
    Some(())
}

/// How the icon of a push button or of a screen is fitted into its box (12.5.6.19 Table 189):
/// the icon fit dictionary (12.7.7.3.2 Table 247) that the `/MK` of its annotation has as its
/// `/IF`.
///
/// ```
/// # use tinker_pdf_cos::appearance::IconFit;
/// # use tinker_pdf_cos::write::write_object;
/// # use tinker_pdf_cos::{NameTable, Object};
/// # fn dictionary(fit: &IconFit) -> String {
/// #     let (names, mut written) = (NameTable::new(), Vec::new());
/// #     write_object(&mut written, &Object::Dict(fit.entries(&names)), &names);
/// #     String::from_utf8_lossy(&written).into_owned()
/// # }
/// // A logo stays as large as it is, in the lower left corner of its button.
/// let logo = IconFit { grows: false, shrinks: false, share: (0.0, 0.0), ..IconFit::default() };
/// assert_eq!(dictionary(&logo), "<</SW /N/S /P/A [0 0]>>");
/// // A picture fills all of its own, whatever that does to it.
/// let ground = IconFit { in_proportion: false, whole: true, ..IconFit::default() };
/// assert_eq!(dictionary(&ground), "<</SW /A/S /A/A [0.5 0.5]/FB true>>");
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IconFit {
    /// Whether an icon that is smaller than the box is scaled up: a `/SW` of `A` or `S`.
    pub grows: bool,
    /// Whether one that is larger is scaled down: a `/SW` of `A` or `B`.
    pub shrinks: bool,
    /// Whether it is as wide for its height as it was, a `/S` of `P`, and does not fill the
    /// box whatever that is, as `A` has it.
    pub in_proportion: bool,
    /// How much of the room that it leaves is at the left of it, and how much under it, each
    /// from 0 to 1 (`/A`).
    pub share: (f64, f64),
    /// Whether the box is all of the annotation's, its border's room too (`/FB`).
    pub whole: bool,
}

/// An icon fit dictionary that says nothing: in the middle of the box, as large as fits.
impl Default for IconFit {
    fn default() -> Self {
        Self {
            grows: true,
            shrinks: true,
            in_proportion: true,
            share: (0.5, 0.5),
            whole: false,
        }
    }
}

impl IconFit {
    /// What the `/IF` of `holder` says, a widget's `/MK` or a field of an FDF file, or that of
    /// one that says nothing where it has none; and `None` for one that is not as its table
    /// has it.
    #[doc(hidden)]
    #[must_use]
    pub fn stated(doc: &dyn Resolve, holder: &Dict) -> Option<IconFit> {
        IconFit::of(doc, holder).ok()
    }

    /// The entries of its dictionary, whose names are of `names`.
    #[doc(hidden)]
    #[must_use]
    pub fn entries(&self, names: &NameTable) -> Dict {
        let name = |name: &[u8]| Object::Name(names.intern(name));
        let circumstances: &[u8] = match (self.grows, self.shrinks) {
            (true, true) => b"A",
            (false, true) => b"B",
            (true, false) => b"S",
            (false, false) => b"N",
        };
        let scaling: &[u8] = if self.in_proportion { b"P" } else { b"A" };
        let share = [self.share.0, self.share.1].map(Object::Real);
        let mut entries: Dict = [
            (names.intern(b"SW"), name(circumstances)),
            (names.intern(b"S"), name(scaling)),
            (names.intern(b"A"), Object::Array(share.to_vec())),
        ]
        .into_iter()
        .collect();
        if self.whole {
            entries.insert(names.intern(b"FB"), Object::Bool(true));
        }
        entries
    }

    pub(super) fn of(doc: &dyn Resolve, looks: &Dict) -> Result<Self, Malformed> {
        let fit = dict_in(doc, looks, b"IF")?.unwrap_or_default();
        let (grows, shrinks) = match name_of(doc, &fit, b"SW")?.as_deref() {
            None | Some(b"A") => (true, true),
            Some(b"B") => (false, true),
            Some(b"S") => (true, false),
            Some(b"N") => (false, false),
            Some(_) => return Err(Malformed),
        };
        let in_proportion = match name_of(doc, &fit, b"S")?.as_deref() {
            None | Some(b"P") => true,
            Some(b"A") => false,
            Some(_) => return Err(Malformed),
        };
        let share = match numbers_of(doc, &fit, b"A", 2)?.as_deref() {
            None => (0.5, 0.5),
            Some(&[left, under]) => {
                let valid = (0.0..=1.0).contains(&left) && (0.0..=1.0).contains(&under);
                valid.then_some((left, under)).ok_or(Malformed)?
            }
            Some(_) => return Err(Malformed),
        };
        Ok(Self {
            grows,
            shrinks,
            in_proportion,
            share,
            whole: flag_in(doc, &fit, b"FB")?,
        })
    }

    /// The scales that fit an icon `size` in a box `room`.
    pub(super) fn scale(&self, size: (f64, f64), room: (f64, f64)) -> (f64, f64) {
        let (x, y) = (room.0 / size.0, room.1 / size.1);
        // Too large is past the box either way, and too small inside it both.
        let changes = if x < 1.0 || y < 1.0 {
            self.shrinks
        } else {
            self.grows
        };
        match (changes, self.in_proportion) {
            (false, _) => (1.0, 1.0),
            (true, true) => (x.min(y), x.min(y)),
            (true, false) => (x, y),
        }
    }
}

/// The box the form XObject `form` draws in, on the space it is drawn in: its
/// `/BBox` carried by its `/Matrix` and the smallest upright rectangle around
/// that (8.10.1, 12.5.5).
pub(super) fn box_of(doc: &dyn Resolve, form: &Object) -> Result<Rect, Malformed> {
    let object = doc.resolve(form);
    let dict = object.as_dict().ok_or(Malformed)?;
    if name_of(doc, dict, b"Subtype")?.as_deref() != Some(b"Form") {
        return Err(Malformed);
    }
    let bbox = numbers_of(doc, dict, b"BBox", 4)?.ok_or(Malformed)?;
    let &[x0, y0, x1, y1] = bbox.as_slice() else {
        return Err(Malformed);
    };
    let matrix =
        numbers_of(doc, dict, b"Matrix", 6)?.unwrap_or_else(|| vec![1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
    let &[a, b, c, d, e, f] = matrix.as_slice() else {
        return Err(Malformed);
    };
    let corners = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
        .map(|(x, y)| (a * x + c * y + e, b * x + d * y + f));
    let around = corners.iter().fold(
        Rect {
            x0: f64::MAX,
            y0: f64::MAX,
            x1: f64::MIN,
            y1: f64::MIN,
        },
        |r, &(x, y)| Rect {
            x0: r.x0.min(x),
            y0: r.y0.min(y),
            x1: r.x1.max(x),
            y1: r.y1.max(y),
        },
    );
    let within = [around.x0, around.y0, around.x1, around.y1]
        .into_iter()
        .all(sane);
    if within && !around.is_empty() {
        Ok(around)
    } else {
        Err(Malformed)
    }
}

/// A screen's poster (12.5.6.18): its `/MK`'s icon on its `/MK`'s colours
/// (Table 189), and the play mark where there is no icon.
pub(super) fn screen(
    doc: &dyn Resolve,
    annotation: &Dict,
    rect: Rect,
    look: &mut Look,
) -> Option<()> {
    let looks = dict_in(doc, annotation, b"MK").ok()?.unwrap_or_default();
    let quarters = quarters_in(doc, &looks, b"R").ok()?;
    let icon = match looks.get(doc.intern(b"I")) {
        Some(icon) if !doc.resolve(icon).is_null() => {
            // A stream is an object of its own (7.3.8).
            icon.as_objref()?;
            Some((icon, box_of(doc, icon).ok()?))
        }
        _ => None,
    };
    let fit = IconFit::of(doc, &looks).ok()?;
    // The icon is the look, and what is not said round it is not drawn.
    let ground = icon.is_none().then_some(GROUND);
    let edge = icon.is_none().then_some(EDGE);
    let ground = color_at(doc, annotation, b"C", ground).ok()?;
    let ground = color_at(doc, &looks, b"BG", ground).ok()?;
    let edge = color_at(doc, &looks, b"BC", edge).ok()?;
    let grounds = [(rect, ground)];
    let inside = framed(doc, annotation, rect, &grounds, edge, &mut look.out)?;

    let Some((icon, own)) = icon else {
        Turned::of(rect, quarters).mark(Medium::Moving, ground, &mut look.out);
        return Some(());
    };
    let room = if fit.whole { rect } else { inside };
    if room.is_empty() {
        return Some(());
    }
    let within = Turned::of(room, quarters);
    let size = (own.x1 - own.x0, own.y1 - own.y0);
    let scale = fit.scale(size, (within.width, within.height));
    within.show(icon, own, scale, fit.share, look);
    Some(())
}

/// The background a 3D view is drawn over (13.6.4 Table 306): its colour, and
/// whether it is the whole annotation's and not the view box's alone. `None`
/// for a view with no `/BG`.
fn background_of(doc: &dyn Resolve, view: &Dict) -> Entry<([f64; 3], bool)> {
    let Some(background) = dict_in(doc, view, b"BG")? else {
        return Ok(None);
    };
    let only = |key: &[u8], value: &[u8]| match name_of(doc, &background, key)?.as_deref() {
        None => Ok(()),
        Some(name) if name == value => Ok(()),
        Some(_) => Err(Malformed),
    };
    only(b"Subtype", b"SC")?;
    only(b"CS", b"DeviceRGB")?;
    let color = match numbers_of(doc, &background, b"C", 3)?.as_deref() {
        None => [1.0; 3],
        Some(&[r, g, b]) => [r, g, b].map(|v| v.clamp(0.0, 1.0)),
        Some(_) => return Err(Malformed),
    };
    Ok(Some((color, flag_in(doc, &background, b"EA")?)))
}

/// The view a 3D annotation opens with (13.6.2 Table 298, `/3DV`): its own, or
/// the artwork's `/DV`, or the first of the artwork's `/VA` (Table 300).
fn view_of(doc: &dyn Resolve, annotation: &Dict) -> Entry<HeldDict> {
    let artwork = dict_in(doc, annotation, b"3DD")?.unwrap_or_default();
    // A 3D reference dictionary (Table 303) names the stream in turn.
    let artwork = dict_in(doc, &artwork, b"3DD")?.unwrap_or(artwork);
    let views = items_in(doc, &artwork, b"VA")?.unwrap_or_default();
    let view = |item: Option<&Object>| HeldDict::of(doc.resolve(item.ok_or(Malformed)?));
    let named = |value: Arc<Object>| -> Entry<HeldDict> {
        match &*value {
            Object::Dict(_) => HeldDict::of(value).map(Some),
            Object::Int(index) => {
                let index = usize::try_from(*index).map_err(|_| Malformed)?;
                view(views.get(index)).map(Some)
            }
            Object::String(name) => {
                let name = crate::decode_text_string(&name.bytes);
                for item in views.iter() {
                    let item = view(Some(item))?;
                    if text_in(doc, &item, b"IN")?.as_deref() == Some(name.as_str()) {
                        return Ok(Some(item));
                    }
                }
                Err(Malformed)
            }
            Object::Name(name) => match doc.name_bytes(*name).as_deref() {
                Some(b"F") => view(views.first()).map(Some),
                Some(b"L") => view(views.last()).map(Some),
                Some(b"D") => Ok(None),
                _ => Err(Malformed),
            },
            Object::Null => Ok(None),
            _ => Err(Malformed),
        }
    };
    if let Some(own) = named(doc.resolve_key(annotation, doc.intern(b"3DV")))? {
        return Ok(Some(own));
    }
    if let Some(default) = named(doc.resolve_key(&artwork, doc.intern(b"DV")))? {
        return Ok(Some(default));
    }
    views.first().map(|first| view(Some(first))).transpose()
}

/// A 3D annotation's view box (Table 298, `/3DB`) on the page: its numbers are
/// from the middle of `/Rect`, and what of it is outside `/Rect` is not drawn.
fn view_box(doc: &dyn Resolve, annotation: &Dict, rect: Rect) -> Result<Rect, Malformed> {
    let Some(numbers) = numbers_of(doc, annotation, b"3DB", 4)? else {
        return Ok(rect);
    };
    let &[ax, ay, bx, by] = numbers.as_slice() else {
        return Err(Malformed);
    };
    let (cx, cy) = ((rect.x0 + rect.x1) / 2.0, (rect.y0 + rect.y1) / 2.0);
    let around = Rect {
        x0: (cx + ax.min(bx)).max(rect.x0),
        y0: (cy + ay.min(by)).max(rect.y0),
        x1: (cx + ax.max(bx)).min(rect.x1),
        y1: (cy + ay.max(by)).min(rect.y1),
    };
    if around.is_empty() {
        return Err(Malformed);
    }
    Ok(around)
}

/// A 3D artwork's poster (13.6.2): the cube, in its view box, on the background
/// of the view it opens with.
pub(super) fn artwork(
    doc: &dyn Resolve,
    annotation: &Dict,
    rect: Rect,
    look: &mut Look,
) -> Option<()> {
    let view = view_of(doc, annotation).ok()?.unwrap_or_default();
    let seen = view_box(doc, annotation, rect).ok()?;
    solid(doc, annotation, rect, seen, &view, look)
}

/// The cube in the middle of `seen` on the background of `view`, or on the
/// annotation's own ground where the view has none.
fn solid(
    doc: &dyn Resolve,
    annotation: &Dict,
    rect: Rect,
    seen: Rect,
    view: &Dict,
    look: &mut Look,
) -> Option<()> {
    let grounds = match background_of(doc, view).ok()? {
        None => vec![(rect, color_or(doc, annotation, GROUND).ok()?)],
        Some((color, whole)) if whole || seen == rect => vec![(rect, Some(color))],
        // What the view's does not reach is the annotation's, if it has one.
        Some((color, _)) => vec![
            (rect, color_at(doc, annotation, b"C", None).ok()?),
            (seen, Some(color)),
        ],
    };
    framed(doc, annotation, rect, &grounds, Some(EDGE), &mut look.out)?;
    let ground = grounds.last().and_then(|(_, ground)| *ground);
    Turned::of(seen, 0).mark(Medium::Solid, ground, &mut look.out);
    Some(())
}

/// The mark of a content type as rich media's tables name it (ISO 32000-2
/// 13.7.2).
fn medium_named(name: &[u8]) -> Result<Medium, Malformed> {
    match name {
        b"Video" | b"Flash" => Ok(Medium::Moving),
        b"Sound" => Ok(Medium::Sound),
        b"3D" => Ok(Medium::Solid),
        _ => Err(Malformed),
    }
}

/// What a rich media configuration plays: its `/Subtype`, or its first
/// instance's, or what the media type of that instance's asset says.
fn medium_of(doc: &dyn Resolve, configuration: &Dict) -> Result<Medium, Malformed> {
    if let Some(name) = name_of(doc, configuration, b"Subtype")? {
        return medium_named(&name);
    }
    let Some(instance) = first_in(doc, configuration, b"Instances")? else {
        return Ok(Medium::Moving);
    };
    if let Some(name) = name_of(doc, &instance, b"Subtype")? {
        return medium_named(&name);
    }
    let asset = dict_in(doc, &instance, b"Asset")?.unwrap_or_default();
    let embedded = dict_in(doc, &asset, b"EF")?.unwrap_or_default();
    let file = match dict_in(doc, &embedded, b"UF")? {
        Some(file) => file,
        None => dict_in(doc, &embedded, b"F")?.unwrap_or_default(),
    };
    let kind = name_of(doc, &file, b"Subtype")?.unwrap_or_default();
    Ok(if kind.starts_with(b"audio/") {
        Medium::Sound
    } else if kind.starts_with(b"model/") {
        Medium::Solid
    } else {
        Medium::Moving
    })
}

/// The first of an array entry's dictionaries, or `None` where there is none.
fn first_in(doc: &dyn Resolve, dict: &Dict, key: &[u8]) -> Entry<HeldDict> {
    let items = items_in(doc, dict, key)?.unwrap_or_default();
    let first = items.first().map(|first| HeldDict::of(doc.resolve(first)));
    first.transpose()
}

/// Rich media's poster (ISO 32000-2 13.7.2): the mark of what the configuration
/// it is activated with plays, the one its settings name or its first.
pub(super) fn rich(
    doc: &dyn Resolve,
    annotation: &Dict,
    rect: Rect,
    look: &mut Look,
) -> Option<()> {
    let settings = dict_in(doc, annotation, b"RichMediaSettings")
        .ok()?
        .unwrap_or_default();
    let activation = dict_in(doc, &settings, b"Activation")
        .ok()?
        .unwrap_or_default();
    let content = dict_in(doc, annotation, b"RichMediaContent")
        .ok()?
        .unwrap_or_default();
    let configuration = match dict_in(doc, &activation, b"Configuration").ok()? {
        Some(named) => Some(named),
        None => first_in(doc, &content, b"Configurations").ok()?,
    };
    let medium = medium_of(doc, &configuration.unwrap_or_default()).ok()?;
    if medium == Medium::Solid {
        let view = match dict_in(doc, &activation, b"View").ok()? {
            Some(named) => Some(named),
            None => first_in(doc, &content, b"Views").ok()?,
        };
        return solid(doc, annotation, rect, rect, &view.unwrap_or_default(), look);
    }
    let ground = color_or(doc, annotation, GROUND).ok()?;
    let grounds = [(rect, ground)];
    framed(doc, annotation, rect, &grounds, Some(EDGE), &mut look.out)?;
    Turned::of(rect, 0).mark(medium, ground, &mut look.out);
    Some(())
}

#[cfg(test)]
mod tests {
    use super::super::tests::{content_of, form_doc, parsed};
    use super::*;

    /// A document whose object 4 is an image twice as wide as high, 5 a form
    /// forty by twenty, 6 one twenty square whose matrix turns and moves it,
    /// and 7 and 8 forms nothing can be fitted to.
    fn media() -> crate::doc::CosDocument {
        form_doc(
            "",
            &[
                "<< /Type /XObject /Subtype /Image /Width 200 /Height 100 >>",
                "<< /Type /XObject /Subtype /Form /BBox [0 0 40 20] >>",
                "<< /Subtype /Form /BBox [-10 -10 10 10] /Matrix [0 1 -1 0 5 5] >>",
                "<< /Subtype /Form /BBox [0 0 0 20] >>",
                "<< /Subtype /Form /BBox [0 0 9 9] /Matrix [0 0 0 0 1 1] >>",
            ],
        )
    }

    /// The `cm` a poster draws its picture under, and its whole content.
    fn drawn(subtype: &str, rect: &str, entries: &str) -> Option<(String, String)> {
        let annotation = format!("<< /Subtype /{subtype} /Rect [{rect}] {entries} >>");
        let content = content_of(&media(), &annotation)?;
        let placed = content
            .lines()
            .rev()
            .find(|line| line.ends_with(" cm"))
            .unwrap_or("")
            .to_owned();
        Some((placed, content))
    }

    /// An icon fit dictionary reads as what Table 247 has each entry mean, one that says
    /// nothing as their defaults, and as the same when it is written again; one with an entry
    /// that is none of those reads as none.
    #[test]
    fn an_icon_fit_is_what_its_table_has() {
        let doc = media();
        let read = |fit: &str| IconFit::stated(&doc, &parsed(&doc, &format!("<< /IF {fit} >>")));
        let own = IconFit::default();
        let none = IconFit::stated(&doc, &Dict::new());
        assert_eq!((none, read("<< >>")), (Some(own), Some(own)));
        let turned = |grows, shrinks| IconFit {
            grows,
            shrinks,
            ..own
        };
        for (said, expected) in [
            ("/SW /A /S /P /A [0.5 0.5] /FB false", own),
            ("/SW /B", turned(false, true)),
            ("/SW /S", turned(true, false)),
            ("/SW /N", turned(false, false)),
            (
                "/S /A /A [0 1] /FB true",
                IconFit {
                    in_proportion: false,
                    share: (0.0, 1.0),
                    whole: true,
                    ..own
                },
            ),
        ] {
            assert_eq!(read(&format!("<< {said} >>")), Some(expected), "{said}");
            let entries = expected.entries(doc.names_table());
            let holder = [(doc.intern(b"IF"), Object::Dict(entries))];
            let holder = holder.into_iter().collect();
            assert_eq!(IconFit::stated(&doc, &holder), Some(expected), "{said}");
        }
        for malformed in [
            "(a)",
            "<< /SW /X >>",
            "<< /S /S >>",
            "<< /A [0.5] >>",
            "<< /A [0 2] >>",
            "<< /FB 1 >>",
        ] {
            assert_eq!(read(malformed), None, "{malformed}");
        }
    }

    /// The ground, the border just inside it, and a ring with a triangle in it
    /// on a square half the shorter side: twenty of forty, 0.8333 a unit.
    #[test]
    fn a_movie_without_a_poster_is_the_play_mark() {
        let (_, content) = drawn("Movie", "10 20 110 60", "/Movie << /F (a) >>").expect("drawn");
        let head = "0.2 0.22 0.26 rg\n10 20 100 40 re\nf\n\
                    q\n0 0 0 RG\n1 w\n10.5 20.5 99 39 re\nS\nQ\n\
                    q\n0.8333 0 0 0.8333 50 30 cm\n1 1 1 RG\n1.2 w\n1 J\n1 j\n22 12 m\n";
        assert!(content.starts_with(head), "{content}");
        let tail = "h\nS\n1 1 1 rg\n8.5 6 m\n8.5 18 l\n18.5 12 l\nh\nf\nQ\n";
        assert!(content.ends_with(tail), "{content}");

        let whole = |entries: &str| drawn("Movie", "10 20 110 60", entries).map(|d| d.1);
        for same in [
            "",
            "/Movie << /F (a) /Poster false >>",
            "/Movie << /Poster true >>",
            "/Movie << /Poster null /Rotate 360 >>",
        ] {
            assert_eq!(whole(same).as_deref(), Some(content.as_str()), "{same}");
        }
        // Black on a light ground and on none; and no border at no width.
        let light = whole("/C [0.9]").expect("drawn");
        assert!(light.contains(" cm\n0 0 0 RG\n1.2 w\n"));
        let bare = whole("/C [] /BS << /W 0 >>").expect("drawn");
        assert!(bare.starts_with("q\n0 0 0 RG\nQ\nq\n0.8333 0 0 0.8333 50 30 cm\n0 0 0 RG\n"));
        // Turned clockwise the mark points down the page.
        let (placed, _) = drawn("Movie", "10 20 110 60", "/Movie << /Rotate 90 >>").expect("drawn");
        assert_eq!(placed, "0 -0.8333 0.8333 0 50 50 cm");

        for malformed in [
            "/Movie (a)",
            "/Movie << /Rotate 45 >>",
            "/Movie << /Rotate 90.0 >>",
            "/Movie << /Aspect [4] >>",
            "/Movie << /Aspect [4 0] >>",
            "/Movie << /Poster 5 0 R >>",
            "/Movie << /Poster << /Subtype /Image >> >>",
            "/C [1 0]",
            "/BS << /W -1 >>",
        ] {
            assert_eq!(whole(malformed), None, "{malformed} is no poster");
        }
    }

    /// A poster image is as large as goes inside the border, a hundred by
    /// forty less two units here, in its own proportions or in `/Aspect`'s,
    /// which are the movie's before it is turned.
    #[test]
    fn a_movies_poster_keeps_its_proportions() {
        let shown = |entries: &str| {
            let entries = format!("/BS << /W 2 >> /Movie << /Poster 4 0 R {entries} >>");
            drawn("Movie", "10 20 110 60", &entries).map(|d| d.0)
        };
        for (entries, want) in [
            // 96 by 36 inside: two to one is 72 by 36.
            ("", "72 0 0 36 24 22 cm"),
            ("/Aspect [1 1]", "36 0 0 36 42 22 cm"),
            ("/Aspect [96 12]", "96 0 0 12 12 34 cm"),
            // Turned it has 36 along it and 96 across: 36 by 18.
            ("/Rotate 90", "0 -36 18 0 51 58 cm"),
            ("/Rotate -90", "0 36 -18 0 69 22 cm"),
            ("/Rotate 180", "-72 0 0 -36 96 58 cm"),
        ] {
            assert_eq!(shown(entries).as_deref(), Some(want), "{entries}");
        }
        // Inside a border that leaves no room there is nothing to see.
        let content = drawn(
            "Movie",
            "10 20 110 60",
            "/BS << /W 30 >> /Movie << /Poster 4 0 R >>",
        );
        assert!(content.is_some_and(|(_, content)| !content.contains(" Do")));
    }

    /// Table 247, over a box a hundred by sixty with no border.
    #[test]
    fn a_screens_icon_is_fitted_as_its_icon_fit_says() {
        let shown = |rect: &str, entries: &str| {
            drawn("Screen", rect, &format!("/MK << {entries} >>")).map(|d| d.0)
        };
        let fitted = |rect: &str, fit: &str| shown(rect, &format!("/I 5 0 R /IF << {fit} >>"));
        for (rect, fit, want) in [
            ("0 0 100 60", "", "2.5 0 0 2.5 0 5 cm"),
            ("0 0 100 60", "/SW /A /S /P", "2.5 0 0 2.5 0 5 cm"),
            ("0 0 100 60", "/SW /N", "1 0 0 1 30 20 cm"),
            ("0 0 100 60", "/SW /B", "1 0 0 1 30 20 cm"),
            ("0 0 100 60", "/SW /S", "2.5 0 0 2.5 0 5 cm"),
            ("0 0 100 60", "/S /A", "2.5 0 0 3 0 0 cm"),
            ("0 0 100 60", "/A [0 1]", "2.5 0 0 2.5 0 10 cm"),
            ("0 0 100 60", "/SW /N /A [1 0]", "1 0 0 1 60 0 cm"),
            // Too wide and not too high is too large.
            ("0 0 20 60", "/SW /B", "0.5 0 0 0.5 0 25 cm"),
            ("0 0 20 60", "/SW /S", "1 0 0 1 -10 20 cm"),
        ] {
            let got = fitted(rect, fit);
            assert_eq!(got.as_deref(), Some(want), "{fit} in [{rect}]");
        }
        // A form whose own matrix turns it and moves it: [-5 -5 15 15] once it
        // has, three times as large in sixty.
        let turned = shown("0 0 100 60", "/I 6 0 R");
        assert_eq!(turned.as_deref(), Some("3 0 0 3 35 15 cm"));
        // Turned a quarter the icon has sixty along it and a hundred across.
        let turned = shown("0 0 100 60", "/I 5 0 R /R 90");
        assert_eq!(turned.as_deref(), Some("0 1.5 -1.5 0 65 0 cm"));

        for malformed in [
            "/I 4 0 R",
            "/I 7 0 R",
            "/I 8 0 R",
            "/I << /Subtype /Form /BBox [0 0 9 9] >>",
            "/I 5 0 R /IF /P",
            "/I 5 0 R /IF << /SW /X >>",
            "/I 5 0 R /IF << /S /X >>",
            "/I 5 0 R /IF << /A [0.5] >>",
            "/I 5 0 R /IF << /A [0.5 2] >>",
            "/I 5 0 R /IF << /FB 1 >>",
            "/R 30",
            "/BG [1 0]",
            "/BC /Red",
        ] {
            assert_eq!(shown("0 0 100 60", malformed), None, "{malformed}");
        }
    }

    /// `/BG` is the ground and `/BC` the border; without an icon the design's
    /// stand in for them, and with one nothing does.
    #[test]
    fn a_screens_colours_are_its_characteristics() {
        let content = |entries: &str| drawn("Screen", "0 0 100 60", entries).map(|d| d.1);
        let looks = "/BS << /W 5 >> /MK << /I 5 0 R /BG [0 1 0] /BC [1 0 0]";
        assert_eq!(
            content(&format!("{looks} >>")).as_deref(),
            Some(
                "0 1 0 rg\n0 0 100 60 re\nf\nq\n1 0 0 RG\n5 w\n2.5 2.5 95 55 re\nS\nQ\n\
                 q\n2.25 0 0 2.25 5 7.5 cm\n/Im0 Do\nQ\n"
            )
        );
        // /FB takes the border's room too.
        let whole = content(&format!("{looks} /IF << /FB true >> >>")).expect("drawn");
        assert!(whole.ends_with("q\n2.5 0 0 2.5 0 5 cm\n/Im0 Do\nQ\n"));
        // Nothing round an icon but what is said.
        assert_eq!(
            content("/MK << /I 5 0 R >>").as_deref(),
            Some("q\nQ\nq\n2.5 0 0 2.5 0 5 cm\n/Im0 Do\nQ\n")
        );
        let ground = content("/C [0 0 1] /MK << /I 5 0 R >>").expect("drawn");
        assert!(ground.starts_with("0 0 1 rg\n0 0 100 60 re\nf\nq\nQ\n"));
        // Without one, the design's, and an empty colour is still none.
        for (entries, ground, edge, mark) in [
            ("", Some("0.2 0.22 0.26"), Some("0 0 0"), "1 1 1"),
            ("/C [1 1 0]", Some("1 1 0"), Some("0 0 0"), "0 0 0"),
            (
                "/C [1 1 0] /MK << /BG [0 0 1] /BC [1] >>",
                Some("0 0 1"),
                Some("1 1 1"),
                "1 1 1",
            ),
            ("/MK << /BG [] /BC [] >>", None, None, "0 0 0"),
        ] {
            let ground = ground.map_or(String::new(), |g| format!("{g} rg\n0 0 100 60 re\nf\n"));
            let edge = edge.map_or("q\nQ\n".to_owned(), |e| {
                format!("q\n{e} RG\n1 w\n0.5 0.5 99 59 re\nS\nQ\n")
            });
            let content = content(entries).expect("drawn");
            let head = format!("{ground}{edge}q\n1.25 0 0 1.25 35 15 cm\n{mark} RG\n");
            assert!(content.starts_with(&head), "{entries}: {content}");
        }
    }

    /// The view a 3D artwork opens with (Tables 298 and 300) and what its
    /// background says (Table 306).
    #[test]
    fn a_3d_artwork_opens_on_its_views_background() {
        let ground = |entries: &str| {
            drawn("3D", "0 0 100 60", entries)
                .map(|(_, content)| content.lines().next().unwrap_or("").to_owned())
        };
        let view = |name: &str, c: &str| format!("<< /IN ({name}) /BG << /C [{c}] >> >>");
        let views = format!(
            "/VA [{} {} {}]",
            view("a", "1 0 0"),
            view("b", "0 1 0"),
            view("c", "0 0 1")
        );
        for (own, artworks, want) in [
            ("", "", "1 0 0 rg"),
            ("", "/DV 1", "0 1 0 rg"),
            ("", "/DV (c)", "0 0 1 rg"),
            ("", "/DV /L", "0 0 1 rg"),
            ("", "/DV << /BG << /C [0.5 0.5 0.5] >> >>", "0.5 0.5 0.5 rg"),
            ("/3DV 2", "/DV 1", "0 0 1 rg"),
            ("/3DV /F", "/DV 1", "1 0 0 rg"),
            ("/3DV /D", "/DV 1", "0 1 0 rg"),
            ("/3DV (b)", "", "0 1 0 rg"),
            // Every entry of a background has a default, and a view with none
            // is over the annotation's own ground.
            ("/3DV << /BG << >> >>", "", "1 1 1 rg"),
            (
                "/3DV << /BG << /Subtype /SC /CS /DeviceRGB /EA true >> >>",
                "",
                "1 1 1 rg",
            ),
            ("/3DV << /IN (x) >> /C [0.5]", "", "0.5 0.5 0.5 rg"),
            ("/3DV << /IN (x) >>", "", "0.2 0.22 0.26 rg"),
        ] {
            let entries = format!("{own} /3DD << {views} {artworks} >>");
            assert_eq!(ground(&entries).as_deref(), Some(want), "{own} {artworks}");
            // Through a 3D reference dictionary (Table 303) it is the same.
            let entries = format!("{own} /3DD << /Type /3DRef /3DD << {views} {artworks} >> >>");
            assert_eq!(ground(&entries).as_deref(), Some(want), "{own} {artworks}");
        }
        for entries in [
            "/3DD (a)",
            "/3DD << /VA 1 >>",
            "/3DD << /VA [1] >>",
            "/3DV 1 /3DD << /VA [<< >>] >>",
            "/3DV -1 /3DD << /VA [<< >>] >>",
            "/3DV (x) /3DD << /VA [<< /IN (a) >>] >>",
            "/3DV /X /3DD << /VA [<< >>] >>",
            "/3DV /F /3DD << >>",
            "/3DV 1.5",
            "/3DV << /BG /White >>",
            "/3DV << /BG << /C [1] >> >>",
            "/3DV << /BG << /CS /DeviceCMYK >> >>",
            "/3DV << /BG << /Subtype /Image >> >>",
            "/3DV << /BG << /EA 1 >> >>",
            "/3DB [0 0 1]",
            "/3DB [5 5 5 9]",
            "/3DB [60 0 90 10]",
        ] {
            assert_eq!(ground(entries), None, "{entries} is no poster");
        }
    }

    /// A view's background is the view box's, whose numbers are from the middle
    /// of `/Rect`, and the annotation's where `/EA` says so; and the cube is in
    /// the middle of the view box.
    #[test]
    fn a_3d_artwork_is_in_its_view_box() {
        let content = |entries: &str| {
            let entries = format!("/BS << /W 0 >> {entries}");
            let (_, content) = drawn("3D", "10 20 110 80", &entries).expect("drawn");
            let head = content.split("RG\n1.2").next().unwrap_or("").to_owned();
            head
        };
        let view = |more: &str| format!("/3DV << /BG << /C [1 1 0] {more} >> >>");
        // Forty by forty in from the right of a hundred by sixty.
        let around = "/3DB [10 -20 50 20] /C [0 0 1]";
        let border = "q\n0 0 0 RG\nQ\n";
        let mark = "q\n0.8333 0 0 0.8333 80 40 cm\n0 0 0 ";
        assert_eq!(
            content(&format!("{around} {}", view(""))),
            format!("0 0 1 rg\n10 20 100 60 re\nf\n1 1 0 rg\n70 30 40 40 re\nf\n{border}{mark}")
        );
        assert_eq!(
            content(&format!("{around} {}", view("/EA true"))),
            format!("1 1 0 rg\n10 20 100 60 re\nf\n{border}{mark}")
        );
        // With no /C there is nothing round the box, and a box of all of /Rect
        // has nothing round it.
        assert_eq!(
            content(&format!("/3DB [10 -20 50 20] {}", view(""))),
            format!("1 1 0 rg\n70 30 40 40 re\nf\n{border}{mark}")
        );
        let whole = format!("1 1 0 rg\n10 20 100 60 re\nf\n{border}");
        for around in ["", "/3DB [-50 -30 50 30]", "/3DB [50 30 -50 -30]"] {
            let content = content(&format!("{around} /C [0 0 1] {}", view("")));
            assert!(content.starts_with(&whole), "{around}: {content}");
        }
    }

    /// The mark says what the configuration plays: its own `/Subtype`, its
    /// first instance's, or its asset's media type.
    #[test]
    fn rich_media_is_marked_by_what_it_plays() {
        let doc = media();
        let medium =
            |configuration: &str| medium_of(&doc, &parsed(&doc, &format!("<< {configuration} >>")));
        let asset = |kind: &str, key: &str| {
            format!("/Instances [<< /Asset << /EF << /{key} << /Subtype /{kind} >> >> >> >>]")
        };
        for (configuration, want) in [
            ("/Subtype /Video".to_owned(), Medium::Moving),
            ("/Subtype /Flash".to_owned(), Medium::Moving),
            ("/Subtype /Sound".to_owned(), Medium::Sound),
            ("/Subtype /3D".to_owned(), Medium::Solid),
            (
                "/Instances [<< /Subtype /Sound >> << /Subtype /3D >>]".to_owned(),
                Medium::Sound,
            ),
            (asset("audio#2Fmpeg", "F"), Medium::Sound),
            (asset("model#2Fu3d", "UF"), Medium::Solid),
            (asset("video#2Fmp4", "F"), Medium::Moving),
            ("/Instances [<< >>]".to_owned(), Medium::Moving),
            ("/Instances []".to_owned(), Medium::Moving),
            (String::new(), Medium::Moving),
        ] {
            assert_eq!(medium(&configuration), Ok(want), "{configuration}");
        }
        for malformed in ["/Subtype /Smell", "/Subtype (3D)", "/Instances [1]"] {
            assert_eq!(medium(malformed), Err(Malformed), "{malformed}");
        }

        // The configuration its activation names comes before the first, and a
        // 3D one is on the background of the view the activation names.
        let content = |entries: &str| drawn("RichMedia", "0 0 100 60", entries).expect("drawn").1;
        let sound = content("/RichMediaContent << /Configurations [<< /Subtype /Sound >>] >>");
        assert!(sound.contains("\n1 1 1 rg\n1 1 1 RG\n1.2 w\n1 J\n1 j\n2 9 m\n"));
        let all = "/RichMediaContent << /Configurations [<< /Subtype /Sound >>] \
                   /Views [<< /BG << /C [1 0 0] >> >>] >>";
        let named = "/Configuration << /Subtype /3D >>";
        let solid = content(&format!(
            "{all} /RichMediaSettings << /Activation << {named} >> >>"
        ));
        assert!(solid.starts_with("1 0 0 rg\n0 0 100 60 re\nf\n"));
        assert!(solid.contains("\n12 20 m\n19 16 l\n"));
        let solid = content(&format!(
            "{all} /RichMediaSettings << /Activation << {named} \
             /View << /BG << /C [0 1 0] >> >> >> >>"
        ));
        assert!(solid.starts_with("0 1 0 rg\n"));
    }
}
