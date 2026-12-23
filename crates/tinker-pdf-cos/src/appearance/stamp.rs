//! A rubber stamp (12.5.6.12): its words in a frame, or an image, by the design
//! `docs/design/annotation-looks.md` states.

use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};
use crate::pages::Rect;
use crate::resolve::Resolve;

use super::entries::{color_of, color_or, name_of};
use super::lettering::{arranged, letter_lines, words};
use super::paint::{boxed, inset, op, rounded};
use super::Look;

/// The ink of a stamp whose `/C` names none.
const INK: [f64; 3] = [0.70, 0.10, 0.12];

/// The frame of a stamp whose shorter side is `side`: how thick its outer rule
/// is, a twentieth of the side within bounds that keep it visible on a small
/// stamp and light on a large one.
fn rule(side: f64) -> f64 {
    (side / 20.0).clamp(0.75, 3.0)
}

/// A rubber stamp that says its `/Name`: the words lettered inside a double
/// frame, all in `/C`.
///
/// `None` — no appearance — for an empty `/C`, which is no ink; for an `/IT`
/// of ISO 32000-2's `StampImage` or `StampSnapshot`, whose look is a picture
/// this dictionary does not hold; and for a `/Name` that is not lettered
/// ([`words`]).
pub(super) fn stamp(
    doc: &dyn Resolve,
    annotation: &Dict,
    rect: Rect,
    out: &mut Vec<u8>,
) -> Option<()> {
    if !matches!(
        name_of(doc, annotation, b"IT").ok()?.as_deref(),
        None | Some(b"Stamp")
    ) {
        return None;
    }
    let ink = color_or(doc, annotation, INK).ok()??;
    let name = name_of(doc, annotation, b"Name").ok()?;
    let words = words(name.as_deref().unwrap_or(b"Draft"))?;

    let side = (rect.x1 - rect.x0).min(rect.y1 - rect.y0);
    let (rule, radius) = (rule(side), side / 5.0);
    op(out, &ink, b"RG");
    op(out, &[rule], b"w");
    rounded(out, inset(rect, rule / 2.0), (radius, radius));
    out.extend_from_slice(b"S\n");
    op(out, &[rule / 3.0], b"w");
    let within = (radius - 1.5 * rule).max(0.0);
    rounded(out, inset(rect, 2.0 * rule), (within, within));
    out.extend_from_slice(b"S\n");

    let room = inset(rect, 3.5 * rule);
    let lines = arranged(&words, 3, room.x1 - room.x0, room.y1 - room.y0);
    letter_lines(&lines, room, out);
    Some(())
}

/// The resource name an image drawn whole is given.
const IMAGE: &[u8] = b"Im0";

/// An image XObject's size in samples, or `None` for an object that is not one
/// (8.9.5 Table 89).
pub(super) fn size_of(doc: &dyn Resolve, image: ObjRef) -> Option<(f64, f64)> {
    let object = doc.resolve(&Object::Ref(image));
    let dict = object.as_dict()?;
    if doc.resolve_key(dict, Name::SUBTYPE).as_name() != Some(doc.intern(b"Image")) {
        return None;
    }
    let side = |key: &[u8]| {
        doc.resolve_key(dict, doc.intern(key))
            .as_int()
            .filter(|v| *v > 0)
            .map(|v| v as f64)
    };
    Some((side(b"Width")?, side(b"Height")?))
}

/// The image that [`image`] drew as `form`, the appearance of a stamp that is one
/// (`/IT /StampImage`): the only XObject the form names, by the name it is given there.
/// The annotation has no entry that says which it is.
pub(super) fn image_in(doc: &dyn Resolve, annotation: &Dict, form: ObjRef) -> Option<ObjRef> {
    let is = |key: &[u8], value: &[u8]| {
        let name = doc.resolve_key(annotation, doc.intern(key));
        name.as_name() == Some(doc.intern(value))
    };
    if !is(b"Subtype", b"Stamp") || !is(b"IT", b"StampImage") {
        return None;
    }
    let form = doc.get(form).ok()?;
    let resources = doc.resolve_key(form.as_dict()?, Name::RESOURCES);
    let pictures = doc.resolve_key(resources.as_dict()?, doc.intern(b"XObject"));
    let [(name, picture)] = pictures.as_dict()?.entries() else {
        return None;
    };
    let picture = picture.as_objref().filter(|_| *name == doc.intern(IMAGE))?;
    size_of(doc, picture).map(|_| picture)
}

/// A stamp that is an image (ISO 32000-2 12.5.6.12, `/IT /StampImage`): as
/// large as fits `/Rect` in its own proportions, centred, over `/C` where there
/// is one.
pub(super) fn image(
    doc: &dyn Resolve,
    annotation: &Dict,
    rect: Rect,
    image: ObjRef,
    look: &mut Look,
) -> Option<()> {
    let (width, height) = size_of(doc, image)?;
    if let Some(ground) = color_of(doc, annotation, b"C").ok()? {
        op(&mut look.out, &ground, b"rg");
        boxed(&mut look.out, rect);
        look.out.extend_from_slice(b"f\n");
    }
    let scale = ((rect.x1 - rect.x0) / width).min((rect.y1 - rect.y0) / height);
    let (w, h) = (width * scale, height * scale);
    let (x, y) = ((rect.x0 + rect.x1 - w) / 2.0, (rect.y0 + rect.y1 - h) / 2.0);
    look.out.extend_from_slice(b"q\n");
    op(&mut look.out, &[w, 0.0, 0.0, h, x, y], b"cm");
    look.out.extend_from_slice(b"/Im0 Do\nQ\n");
    look.resource(b"XObject", IMAGE, Object::Ref(image));
    Some(())
}

#[cfg(test)]
mod tests {
    use super::super::tests::{content_of, form_doc, parsed};
    use super::super::{image_stamp, synthesize};
    use super::*;
    use crate::doc::CosDocument;

    fn doc() -> CosDocument {
        form_doc("", &[])
    }

    fn stamped(doc: &CosDocument, entries: &str) -> Option<String> {
        content_of(
            doc,
            &format!("<< /Subtype /Stamp /Rect [100 200 260 250] {entries} >>"),
        )
    }

    /// The frame is where the design puts it, in the ink `/C` gives or the
    /// stated one: a stamp fifty high has a rule 2.5 thick and corners of
    /// radius ten.
    #[test]
    fn a_stamps_frame_is_as_the_design_states_it() {
        let doc = doc();
        let content = stamped(&doc, "/Name /Approved").expect("a stamp draws");
        assert!(content.starts_with("0.7 0.1 0.12 RG\n2.5 w\n111.25 201.25 m\n248.75 201.25 l\n"));
        // The inner rule: two and a half thirds thick, five inside /Rect, its
        // radius 10 less a rule and a half.
        assert!(content.contains("\n0.8333 w\n111.25 205 m\n248.75 205 l\n"));
        let blue = stamped(&doc, "/Name /Approved /C [0 0 1]").expect("a stamp draws");
        assert_eq!(
            blue,
            content.replacen("0.7 0.1 0.12 RG", "0 0 1 RG", 1),
            "/C is the ink of all of it, and of nothing else"
        );
    }

    /// Table 181's default, and what a stamp with no look of its own is.
    #[test]
    fn a_stamp_says_its_name_or_is_not_drawn() {
        let doc = doc();
        assert_eq!(
            stamped(&doc, ""),
            stamped(&doc, "/Name /Draft"),
            "no /Name is Draft"
        );
        assert_eq!(
            stamped(&doc, "/Name /TopSecret"),
            stamped(&doc, "/Name /TOP_SECRET /IT /Stamp"),
            "a name is its words"
        );
        for entries in [
            "/C []",
            "/IT /StampImage",
            "/IT /StampSnapshot",
            "/IT /Other",
            "/IT (Stamp)",
            "/Name (Approved)",
            "/Name /Gepr#fcft",
            "/Name /_",
            "/C [1 0]",
        ] {
            assert_eq!(stamped(&doc, entries), None, "{entries} draws nothing");
        }
    }

    /// An image is as large as fits, in its own proportions and centred, over
    /// `/C`; anything that is not an image is refused.
    #[test]
    fn an_image_stamp_is_its_image() {
        let doc = form_doc(
            "",
            &[
                "<< /Type /XObject /Subtype /Image /Width 400 /Height 100 >>",
                "<< /Type /XObject /Subtype /Form /Width 400 /Height 100 >>",
                "<< /Type /XObject /Subtype /Image /Width 0 /Height 100 >>",
            ],
        );
        let image = |num: u32| ObjRef { num, gen: 0 };
        let drawn = |entries: &str, num: u32| {
            let annotation = parsed(
                &doc,
                &format!("<< /Subtype /Stamp /Rect [100 200 260 250] {entries} >>"),
            );
            image_stamp(&doc, &annotation, image(num)).map(|drawn| drawn.form)
        };
        let first = 4;
        let look = drawn("", first).expect("an image draws");
        assert_eq!(look.data, b"q\n160 0 0 40 100 205 cm\n/Im0 Do\nQ\n");
        let named = look
            .dict
            .get_dict(crate::name::Name::RESOURCES)
            .and_then(|r| r.get_dict(doc.intern(b"XObject")))
            .and_then(|x| x.get_ref(doc.intern(b"Im0")));
        assert_eq!(named, Some(image(first)), "the image is the resource");
        let look = drawn("/C [0.5] /CA 0.25", first).expect("an image draws");
        assert_eq!(
            look.data,
            b"/GS0 gs\n0.5 0.5 0.5 rg\n100 200 160 50 re\nf\nq\n160 0 0 40 100 205 cm\n/Im0 Do\nQ\n"
        );
        for refused in [first + 1, first + 2, 3, 99] {
            assert!(drawn("", refused).is_none(), "{refused} is no image");
        }
        assert!(drawn("/C (red)", first).is_none(), "a malformed /C");
        let intent = parsed(
            &doc,
            "<< /Subtype /Stamp /IT /StampImage /Rect [100 200 260 250] >>",
        );
        assert!(
            synthesize(&doc, &intent).is_none(),
            "the dictionary alone does not say which image"
        );
    }
}
