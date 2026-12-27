//! A visible signature's normal appearance (12.7.4.5, 12.5.5): what a seal draws, and where in
//! its box, as [`SignatureAppearance`] asks; and the forms round it that older viewers look for.
//!
//! The box is shared out from its sides. The logo takes its part first, a quarter of the box, the
//! image its part of what is left, two fifths of the width or half of the height, and what is
//! written has the rest. One that stands behind takes nothing of it: it is drawn first, over all
//! that is not taken, and the others over it. What nothing is written beside has the room to
//! itself.
//!
//! The text is Helvetica in `WinAnsiEncoding`, carried in the appearance's own `/Resources` and
//! not in a form's `/DR`, because nobody regenerates a signature field's appearance from a `/DA`.
//! A character above the single-byte range is drawn as `?` and told of, for the caller to name
//! against the widget (ruling 10): the rule and the writer a filled field's value goes through.
//!
//! [`SignatureAppearance`]: crate::sign::SignatureAppearance

use crate::doc::CosDocument;
use crate::font::Font;
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};
use crate::pages::Rect;
use crate::sign::SignaturePlace;
use crate::write::StreamData;

use super::paint::{inset, op};

/// How much of the box the logo takes, across or down.
const LOGO: (f64, f64) = (0.25, 0.25);
/// How much the image takes of what the logo leaves.
const IMAGE: (f64, f64) = (0.4, 0.5);
/// How far one baseline is below the last, in sizes.
const LEADING: f64 = 1.2;
/// How far below the top of a line its baseline is, in sizes.
const RISE: f64 = 0.9;
/// The largest what is written beside a picture is set, in points.
const LARGEST: f64 = 12.0;

/// An image XObject, its size in pixels, and where in the box it goes.
#[derive(Clone, Copy)]
pub(crate) struct Picture {
    pub(crate) object: ObjRef,
    pub(crate) pixels: (u32, u32),
    pub(crate) place: SignaturePlace,
}

/// What a seal draws.
pub(crate) struct Seal<'a> {
    /// The size of its box, in points.
    pub(crate) size: (f64, f64),
    /// What is written, a line for each.
    pub(crate) lines: &'a [String],
    pub(crate) image: Option<Picture>,
    pub(crate) logo: Option<Picture>,
    /// A name that stands where the image would, as large as it fits there.
    pub(crate) name: Option<(&'a str, SignaturePlace)>,
}

/// The form that draws `seal`. What it cannot write is added to `unwritable`.
pub(crate) fn signature(
    doc: &CosDocument,
    seal: &Seal<'_>,
    unwritable: &mut Vec<char>,
) -> StreamData {
    let (w, h) = (seal.size.0.max(0.0), seal.size.1.max(0.0));
    let pad = (w.min(h) * 0.05).clamp(1.0, 4.0);
    let whole = Rect {
        x0: 0.0,
        y0: 0.0,
        x1: w,
        y1: h,
    };
    let has_text = !seal.lines.is_empty();

    // The part each has, and what is left for what comes after it.
    let mut rest = whole;
    let mut take = |place: SignaturePlace, share: (f64, f64), is_last: bool| {
        if is_last {
            return rest;
        }
        let (own, left) = parted(rest, place, share);
        rest = left;
        own
    };
    let beside_logo = has_text || seal.image.is_some() || seal.name.is_some();
    let logo = seal
        .logo
        .map(|logo| (logo, take(logo.place, LOGO, !beside_logo)));
    let image = seal
        .image
        .map(|image| (image, take(image.place, IMAGE, !has_text)));
    let name = seal.name.filter(|_| image.is_none());
    let name = name.map(|(name, place)| (name, take(place, IMAGE, !has_text)));

    let mut content = Vec::new();
    let mut xobjects = Dict::new();
    let pictures = [(&b"Logo0"[..], logo), (b"Img0", image)];
    for is_behind in [true, false] {
        for (called, picture) in &pictures {
            let Some((picture, part)) = picture else {
                continue;
            };
            if (picture.place == SignaturePlace::Behind) == is_behind {
                place(&mut content, called, picture.pixels, inset(*part, pad));
                xobjects.insert(doc.intern(called), Object::Ref(picture.object));
            }
        }
    }

    let font = helvetica(doc);
    let face = crate::font::read(doc, &font);
    if let Some((name, part)) = name {
        let part = inset(part, pad);
        let (size, lines) = largest(&face, name, part);
        let high = LEADING * size * lines.len() as f64;
        let top = part.y1 - ((part.y1 - part.y0) - high).max(0.0) / 2.0;
        let middle = (part.x0 + part.x1) / 2.0;
        let from = |line: &str| (middle - advance(&face, line) * size / 2.0).max(part.x0);
        write(&mut content, part, size, top, &lines, from, unwritable);
    }
    if has_text {
        let part = inset(rest, pad);
        let lines: Vec<&str> = seal.lines.iter().map(String::as_str).collect();
        let by_height = (part.y1 - part.y0) / (lines.len() as f64 * LEADING);
        let widest = lines
            .iter()
            .map(|line| advance(&face, line))
            .fold(0.0, f64::max);
        let by_width = match widest > 0.0 {
            true => (part.x1 - part.x0) / widest,
            false => by_height,
        };
        let size = by_height.min(by_width).clamp(1.0, LARGEST);
        write(
            &mut content,
            part,
            size,
            part.y1,
            &lines,
            |_| part.x0,
            unwritable,
        );
    }

    let mut resources = Dict::new();
    let mut fonts = Dict::new();
    fonts.insert(doc.intern(b"Helv"), Object::Dict(font));
    resources.insert(doc.intern(b"Font"), Object::Dict(fonts));
    if !xobjects.is_empty() {
        resources.insert(doc.intern(b"XObject"), Object::Dict(xobjects));
    }
    form(doc, (w, h), resources, content)
}

/// The part of `room` at `place` that a `share` of it is, across or down, and what is left.
fn parted(room: Rect, place: SignaturePlace, share: (f64, f64)) -> (Rect, Rect) {
    let (across, down) = ((room.x1 - room.x0) * share.0, (room.y1 - room.y0) * share.1);
    let (mut own, mut left) = (room, room);
    match place {
        SignaturePlace::Left => {
            own.x1 = room.x0 + across;
            left.x0 = own.x1;
        }
        SignaturePlace::Right => {
            own.x0 = room.x1 - across;
            left.x1 = own.x0;
        }
        SignaturePlace::Above => {
            own.y0 = room.y1 - down;
            left.y1 = own.y0;
        }
        SignaturePlace::Below => {
            own.y1 = room.y0 + down;
            left.y0 = own.y1;
        }
        SignaturePlace::Behind => {}
    }
    (own, left)
}

/// Draws the image called `name` as large as `part` holds it, in the middle, its aspect ratio
/// kept.
fn place(content: &mut Vec<u8>, name: &[u8], pixels: (u32, u32), part: Rect) {
    let (w, h) = (part.x1 - part.x0, part.y1 - part.y0);
    let (across, down) = (f64::from(pixels.0.max(1)), f64::from(pixels.1.max(1)));
    let scale = (w / across).min(h / down);
    let (across, down) = (across * scale, down * scale);
    let (x, y) = (part.x0 + (w - across) / 2.0, part.y0 + (h - down) / 2.0);
    content.extend_from_slice(b"q\n");
    op(content, &[across, 0.0, 0.0, down, x, y], b"cm");
    content.push(b'/');
    content.extend_from_slice(name);
    content.extend_from_slice(b" Do\nQ\n");
}

/// How wide `line` is at a size of one, as it is written: a code above the single-byte range is
/// drawn as `?`.
fn advance(face: &Font, line: &str) -> f64 {
    let width = |c: char| match u32::from(c) {
        code if code < 256 => face.width_of(code).0,
        _ => face.width_of(u32::from(b'?')).0,
    };
    line.chars().map(width).sum::<f64>() / 1000.0
}

/// Writes `lines` in black at `size`, the first of them under `top` and each from where `from`
/// has it, and nothing past `part`: a box too small for a line cuts it off, where the line would
/// be drawn over what is beside it.
fn write(
    content: &mut Vec<u8>,
    part: Rect,
    size: f64,
    top: f64,
    lines: &[&str],
    from: impl Fn(&str) -> f64,
    unwritable: &mut Vec<char>,
) {
    content.extend_from_slice(b"q\n");
    let (w, h) = (part.x1 - part.x0, part.y1 - part.y0);
    op(content, &[part.x0, part.y0, w, h], b"re");
    content.extend_from_slice(b"W n\nBT\n/Helv ");
    op(content, &[size], b"Tf");
    content.extend_from_slice(b"0 g\n");
    for (index, line) in lines.iter().enumerate() {
        let y = top - size * RISE - index as f64 * (size * LEADING);
        op(content, &[1.0, 0.0, 0.0, 1.0, from(line), y], b"Tm");
        content.push(b'(');
        crate::fill::escape(content, line, unwritable);
        content.extend_from_slice(b") Tj\n");
    }
    content.extend_from_slice(b"ET\nQ\n");
}

/// The largest size at which `part` holds `name`, on as many lines as that takes, and those: it
/// is broken at its spaces alone.
fn largest<'n>(face: &Font, name: &'n str, part: Rect) -> (f64, Vec<&'n str>) {
    let (w, h) = (part.x1 - part.x0, part.y1 - part.y0);
    let fits = |size: f64| {
        let lines = broken(face, name, w / size);
        let widest = lines
            .iter()
            .map(|line| advance(face, line))
            .fold(0.0, f64::max);
        let is_held = widest * size <= w && lines.len() as f64 * LEADING * size <= h;
        is_held.then_some(lines)
    };
    // Halved until what is left is less than a page can show of it.
    let (mut held, mut past) = (0.0, h / LEADING);
    let mut lines = vec![name];
    for _ in 0..24 {
        let size = (held + past) / 2.0;
        match (size > 0.0).then(|| fits(size)).flatten() {
            Some(broken) => (held, lines) = (size, broken),
            None => past = size,
        }
    }
    (held, lines)
}

/// `text` broken at its spaces so that no line of more than a word is wider than `width`, at a
/// size of one.
fn broken<'t>(face: &Font, text: &'t str, width: f64) -> Vec<&'t str> {
    let mut lines = Vec::new();
    let mut line: Option<(usize, usize)> = None;
    let mut at = 0;
    for word in text.split(' ') {
        let (start, end) = (at, at + word.len());
        at = end + 1;
        if word.is_empty() {
            continue;
        }
        line = match line {
            Some((from, _)) if advance(face, &text[from..end]) <= width => Some((from, end)),
            Some((from, to)) => {
                lines.push(&text[from..to]);
                Some((start, end))
            }
            None => Some((start, end)),
        };
    }
    lines.extend(line.map(|(from, to)| &text[from..to]));
    lines
}

/// The font of a seal (9.6.2.2).
fn helvetica(doc: &CosDocument) -> Dict {
    let name = |bytes: &[u8]| Object::Name(doc.intern(bytes));
    let mut font = Dict::new();
    font.insert(Name::TYPE, name(b"Font"));
    font.insert(doc.intern(b"Subtype"), name(b"Type1"));
    font.insert(doc.intern(b"BaseFont"), name(b"Helvetica"));
    font.insert(doc.intern(b"Encoding"), name(b"WinAnsiEncoding"));
    font
}

/// A form XObject (8.10.2) in a box of `size` at the origin.
fn form(doc: &CosDocument, size: (f64, f64), resources: Dict, data: Vec<u8>) -> StreamData {
    let mut dict = Dict::new();
    dict.insert(Name::TYPE, Object::Name(doc.intern(b"XObject")));
    dict.insert(doc.intern(b"Subtype"), Object::Name(doc.intern(b"Form")));
    let corner = [Object::Int(0), Object::Int(0)];
    let far = [size.0, size.1].map(Object::Real);
    let extent = corner.into_iter().chain(far).collect();
    dict.insert(doc.intern(b"BBox"), Object::Array(extent));
    dict.insert(Name::RESOURCES, Object::Dict(resources));
    StreamData { dict, data }
}

/// The form in a box of `size` that draws each of `layers`, by its name in the form's resources,
/// over the one before.
///
/// This is what a layered look is made of: the normal appearance draws one form, `FRM`, and that
/// draws the layers, which are called `n0` and on. The first is the ground, and is blank
/// ([`blank`]); `n2` is what the seal shows. `n1`, `n3` and `n4` were for a mark of whether the
/// signature is valid, which a viewer changed in the page: they are of no document that is made
/// now, and a page says nothing of that (ISO 32000-2 12.7.5.5).
pub(crate) fn layers(doc: &CosDocument, size: (f64, f64), layers: &[(&str, ObjRef)]) -> StreamData {
    let mut content = Vec::new();
    let mut xobjects = Dict::new();
    for (name, object) in layers {
        content.extend_from_slice(format!("q 1 0 0 1 0 0 cm /{name} Do Q\n").as_bytes());
        xobjects.insert(doc.intern(name.as_bytes()), Object::Ref(*object));
    }
    let mut resources = Dict::new();
    resources.insert(doc.intern(b"XObject"), Object::Dict(xobjects));
    form(doc, size, resources, content)
}

/// The layer that shows nothing: a form 100 points square whose content is a comment that says
/// so, which is how the viewers that look for the layers know it.
pub(crate) fn blank(doc: &CosDocument) -> StreamData {
    form(doc, (100.0, 100.0), Dict::new(), b"% DSBlank\n".to_vec())
}

#[cfg(test)]
mod tests {
    use super::super::tests::helvetica_form;
    use super::*;

    const PLACES: [SignaturePlace; 5] = [
        SignaturePlace::Left,
        SignaturePlace::Right,
        SignaturePlace::Above,
        SignaturePlace::Below,
        SignaturePlace::Behind,
    ];

    fn room(x0: f64, y0: f64, x1: f64, y1: f64) -> Rect {
        Rect { x0, y0, x1, y1 }
    }

    /// The part something takes and what is left are the room between them, but for what stands
    /// behind, which has all of it and takes none.
    #[test]
    fn a_part_is_taken_from_the_side_it_is_at() {
        let whole = room(10.0, 20.0, 110.0, 60.0);
        let parts = PLACES.map(|place| parted(whole, place, (0.25, 0.5)));
        let expected = [
            (room(10.0, 20.0, 35.0, 60.0), room(35.0, 20.0, 110.0, 60.0)),
            (room(85.0, 20.0, 110.0, 60.0), room(10.0, 20.0, 85.0, 60.0)),
            (room(10.0, 40.0, 110.0, 60.0), room(10.0, 20.0, 110.0, 40.0)),
            (room(10.0, 20.0, 110.0, 40.0), room(10.0, 40.0, 110.0, 60.0)),
            (whole, whole),
        ];
        assert_eq!(parts, expected);
    }

    /// A name is as large as it is held: on one line where the room is wide, and on more where
    /// it is high, and no larger size would be held.
    #[test]
    fn a_name_is_as_large_as_its_part_holds() {
        let doc = helvetica_form();
        let face = crate::font::read(&doc, &helvetica(&doc));
        let name = "Ada  King Lovelace";
        for (part, count) in [
            (room(0.0, 0.0, 400.0, 20.0), 1),
            (room(0.0, 0.0, 80.0, 40.0), 2),
            (room(0.0, 0.0, 40.0, 200.0), 3),
        ] {
            let (size, lines) = largest(&face, name, part);
            assert_eq!(lines.len(), count, "{lines:?}");
            let words: Vec<&str> = lines.iter().flat_map(|line| line.split(' ')).collect();
            assert_eq!(words.join(" ").replace("  ", " "), "Ada King Lovelace");
            let widest = lines
                .iter()
                .map(|line| advance(&face, line))
                .fold(0.0, f64::max);
            let (by_width, by_height) = (part.x1 / widest, part.y1 / (LEADING * count as f64));
            assert!(size <= by_width.min(by_height));
            assert!(size > by_width.min(by_height) * 0.999, "{size}");
        }
        // One that no size holds is written at none.
        let (size, lines) = largest(&face, name, room(0.0, 0.0, 0.0, 0.0));
        assert_eq!((size, lines), (0.0, vec![name]));
    }
}
