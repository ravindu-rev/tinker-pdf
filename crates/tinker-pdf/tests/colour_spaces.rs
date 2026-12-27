//! Colour spaces and patterns produce the right pixels (8.6, 8.7).
//!
//! Four separate defects lived here, and each one rendered plausibly wrong
//! rather than obviously broken, which is why none had a test:
//!
//! - a `/Function` array was truncated to its first element, so an RGB
//!   gradient became a red ramp;
//! - a `/Separation` tint transform was hardcoded to the identity, so spot
//!   colours came out as whatever the alternate space made of a raw tint;
//! - `/Lab` was aliased to `/DeviceRGB`, which clamps L (0..100) into 0..1 and
//!   renders nearly the whole space black;
//! - a pattern fill painted `/Pattern`'s nominal black, so every gradient fill
//!   from a real design tool became an opaque black rectangle.

use tinker_pdf::{Document, RenderOptions};

/// A one-page document whose content and resources are given verbatim.
fn page(resources: &str, content: &str) -> tinker_pdf::Bitmap {
    page_with_objects(resources, content, "")
}

/// The same, with indirect objects appended after the content stream.
///
/// A tiling pattern is a *stream* (8.7.3.2, Table 75) — its cell is the
/// stream's bytes — so unlike a shading pattern it cannot be written inline in
/// the resource dictionary. Objects here start at 5.
fn page_with_objects(resources: &str, content: &str, objects: &str) -> tinker_pdf::Bitmap {
    Document::open(page_bytes(resources, content, objects))
        .expect("it opens")
        .page(0)
        .expect("a page")
        .render(&RenderOptions::default())
}

/// The bytes of [`page_with_objects`]'s document.
fn page_bytes(resources: &str, content: &str, objects: &str) -> Vec<u8> {
    format!(
        "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 40]\n\
   /Resources << {resources} >> /Contents 4 0 R >>\nendobj\n\
4 0 obj\n<< /Length {} >>\nstream\n{content}\nendstream\nendobj\n\
{objects}\
trailer\n<< /Size 20 /Root 1 0 R >>\n%%EOF\n",
        content.len() + 1
    )
    .into_bytes()
}

/// A tiling pattern as object 5: the keys that vary, and the cell's content.
fn tiling(keys: &str, cell: &str) -> String {
    format!(
        "5 0 obj\n<< /PatternType 1 /TilingType 1 /Resources << >> {keys}\n\
   /Length {} >>\nstream\n{cell}\nendstream\nendobj\n",
        cell.len() + 1
    )
}

/// Whether a render reported a pattern it could not paint.
fn reported_unpainted(bitmap: &tinker_pdf::Bitmap) -> bool {
    bitmap
        .warnings
        .iter()
        .any(|w| matches!(w, tinker_pdf::RenderWarning::UnsupportedPattern { .. }))
}

fn pixel(bitmap: &tinker_pdf::Bitmap, x: u32, y: u32) -> (u8, u8, u8) {
    let at = (y as usize) * bitmap.stride + (x as usize) * bitmap.components();
    let p = bitmap.data.get(at..at + 3).unwrap_or(&[0, 0, 0]);
    (p[0], p[1], p[2])
}

/// A pixel two renders disagree about: `(x, y, left, right)`.
type Difference = (u32, u32, (u8, u8, u8), (u8, u8, u8));

/// Where two renders of the same size first disagree, and what they say
/// there.
///
/// `assert_eq!` on the buffers is the assertion these tests want, but its
/// failure message is several thousand bytes of decimal with the interesting
/// pixel somewhere inside it. This says which pixel moved, which is the
/// question the person reading the failure has.
fn first_difference(a: &tinker_pdf::Bitmap, b: &tinker_pdf::Bitmap) -> Option<Difference> {
    if (a.width, a.height) != (b.width, b.height) {
        return Some((0, 0, pixel(a, 0, 0), pixel(b, 0, 0)));
    }
    for y in 0..a.height {
        for x in 0..a.width {
            let (left, right) = (pixel(a, x, y), pixel(b, x, y));
            if left != right {
                return Some((x, y, left, right));
            }
        }
    }
    None
}

/// Three one-output functions, one per component, must all be read. Taking
/// only the first leaves green and blue at zero for the whole ramp.
#[test]
fn a_function_array_supplies_every_component() {
    let bitmap = page(
        "/Shading << /S0 << /ShadingType 2 /ColorSpace /DeviceRGB \
           /Coords [0 0 40 0] /Extend [true true] \
           /Function [ \
             << /FunctionType 2 /Domain [0 1] /C0 [0] /C1 [1] /N 1 >> \
             << /FunctionType 2 /Domain [0 1] /C0 [0] /C1 [1] /N 1 >> \
             << /FunctionType 2 /Domain [0 1] /C0 [0] /C1 [1] /N 1 >> \
           ] >> >>",
        "q 0 0 40 40 re W n /S0 sh Q",
    );

    // At the far end every component is 1, so the ramp ends white — not red.
    let (r, g, b) = pixel(&bitmap, 38, 20);
    assert!(r > 200, "red reaches full: {r}");
    assert!(
        g > 200 && b > 200,
        "and so do green and blue: {g}, {b} — a truncated array leaves them at 0"
    );
}

/// A one-ink Separation over DeviceCMYK. Full tint through the transform is
/// black; the identity would feed the tint in as cyan.
#[test]
fn a_separation_runs_its_tint_transform() {
    let bitmap = page(
        "/ColorSpace << /Spot [ /Separation /Black /DeviceCMYK \
           << /FunctionType 2 /Domain [0 1] /C0 [0 0 0 0] /C1 [0 0 0 1] /N 1 >> ] >>",
        "/Spot cs 1 scn 0 0 40 40 re f",
    );

    let (r, g, b) = pixel(&bitmap, 20, 20);
    assert!(
        r < 40 && g < 40 && b < 40,
        "full tint of a black ink is black, got ({r}, {g}, {b}) — \
         cyan means the transform was skipped"
    );
}

/// Every pixel of a `/DeviceN` image is its own tint transform's colour,
/// however often its samples repeat and in whatever order — the decoder
/// remembers conversions by their samples, and a colour it has seen must never
/// answer for one it has not. The transform is `{ 0 }`, so the two colorants
/// are red and green: four columns of full A, full B, full A again, and both —
/// which shares its first sample with A and must not be taken for it.
#[test]
fn a_device_n_images_pixels_are_each_their_own_tint() {
    let program = "{ 0 }";
    let bitmap = page_with_objects(
        "/XObject << /Im 5 0 R >>",
        "q 40 0 0 40 0 0 cm /Im Do Q",
        &format!(
            "5 0 obj\n<< /Type /XObject /Subtype /Image /Width 4 /Height 1 \
               /BitsPerComponent 8 /ColorSpace [/DeviceN [/A /B] /DeviceRGB 6 0 R] \
               /Filter /ASCIIHexDecode /Length 17 >>\nstream\nFF0000FFFF00FFFF>\nendstream\nendobj\n\
             6 0 obj\n<< /FunctionType 4 /Domain [0 1 0 1] /Range [0 1 0 1 0 1] \
               /Length {} >>\nstream\n{program}\nendstream\nendobj\n",
            program.len()
        ),
    );
    let columns = [5, 15, 25, 35].map(|x| pixel(&bitmap, x, 20));
    assert_eq!(
        columns,
        [(255, 0, 0), (0, 255, 0), (255, 0, 0), (255, 255, 0)],
        "red, green, red again, and yellow"
    );
}

/// The same space at zero tint is white, which proves the transform is being
/// evaluated rather than the answer being black regardless.
#[test]
fn a_separation_at_zero_tint_is_blank() {
    let bitmap = page(
        "/ColorSpace << /Spot [ /Separation /Black /DeviceCMYK \
           << /FunctionType 2 /Domain [0 1] /C0 [0 0 0 0] /C1 [0 0 0 1] /N 1 >> ] >>",
        "/Spot cs 0 scn 0 0 40 40 re f",
    );

    let (r, g, b) = pixel(&bitmap, 20, 20);
    assert!(r > 220 && g > 220 && b > 220, "got ({r}, {g}, {b})");
}

/// **`cs` resets a spot space to full tint.** 8.6.8 resets the colour to the
/// space's initial value, and for `/Separation` that is a tint of 1.0
/// (8.6.6.4) and for `/DeviceN` 1.0 in every component (8.6.6.5) — not the
/// zeros of the device spaces. Each space here is black at full tint and
/// white at none, so `cs` then a fill with no `sc` is black; it was white,
/// no colorant at all. The stroke slot (`CS`) is reset the same way.
#[test]
fn cs_resets_a_spot_space_to_full_tint() {
    let program = "{ add 2 div 1 exch sub }";
    let objects = format!(
        "5 0 obj\n<< /FunctionType 4 /Domain [0 1 0 1] /Range [0 1] /Length {} >>\n\
         stream\n{program}\nendstream\nendobj\n",
        program.len()
    );
    let resources = "/ColorSpace << \
           /Spot [ /Separation /Ink /DeviceGray \
             << /FunctionType 2 /Domain [0 1] /C0 [1] /C1 [0] /N 1 >> ] \
           /Two [ /DeviceN [/A /B] /DeviceGray 5 0 R ] >>";
    let bitmap = page_with_objects(
        resources,
        "/Spot cs 0 0 10 40 re f \
         /Two cs 10 0 10 40 re f \
         /Spot CS 10 w 25 0 m 25 40 l S \
         /Spot cs 0 scn 30 0 10 40 re f",
        &objects,
    );
    assert_eq!(pixel(&bitmap, 5, 20), (0, 0, 0), "/Separation: tint 1.0");
    assert_eq!(pixel(&bitmap, 15, 20), (0, 0, 0), "/DeviceN: 1.0 each");
    assert_eq!(pixel(&bitmap, 25, 20), (0, 0, 0), "and the stroke slot");
    assert_eq!(
        pixel(&bitmap, 35, 20),
        (255, 255, 255),
        "the space's tint 0 is white, so the black above is the reset's"
    );
}

/// **A `/Lab` `/Range` written backwards draws as the range it spans**
/// rather than panicking (ruling 1). `[10 -10 -100 100]` is four numbers a
/// file may write, and the colour crate handed them to `f64::clamp` as its
/// minimum and maximum, which panics when the first is above the second.
#[test]
fn an_unordered_lab_range_draws_as_the_range_it_spans() {
    let lab = |range: &str| {
        page(
            &format!(
                "/ColorSpace << /Lb [ /Lab << /WhitePoint [0.9642 1 0.8249] \
                   /Range [{range}] >> ] >>"
            ),
            "/Lb cs 50 40 0 scn 0 0 40 40 re f",
        )
    };
    let backwards = lab("10 -10 -100 100");
    let forwards = lab("-10 10 -100 100");
    assert_eq!(pixel(&backwards, 20, 20), pixel(&forwards, 20, 20));
    // Ruling 10: the leniency is named, once, by the space's resource name.
    assert_eq!(
        backwards.warnings,
        vec![tinker_pdf::RenderWarning::RepairedColorSpace {
            name: "Lb".to_string(),
            reason: "LabRangeUnordered".to_string(),
        }],
    );
    assert!(forwards.warnings.is_empty(), "{:?}", forwards.warnings);
}

/// **A `/Lab` `/Range` written backwards is named wherever it is read**: by
/// a `cs` resource, by an image XObject's own `/ColorSpace` and by an inline
/// image's, each under the name it was reached by — on a render, on every
/// replay of a display list (the `cs` was resolved once, when the list was
/// recorded, and the image's decode is cached after the first replay), and
/// on a page written as SVG. Until the third review of lane 8A the space was
/// read as the span it covers and nothing said so.
#[test]
fn an_unordered_lab_range_is_named_wherever_it_is_read() {
    let lab = |range: &str| format!("[/Lab << /WhitePoint [0.9642 1 0.8249] /Range [{range}] >>]");
    let document = |a: &str, b: &str| {
        let content = format!(
            "/Lb cs 50 40 0 scn 0 0 10 40 re f \
             q 10 0 0 40 10 0 cm /Im0 Do Q \
             q 10 0 0 40 20 0 cm BI /W 1 /H 1 /BPC 8 /CS {} ID \u{80}\u{80}\u{80} EI Q",
            lab(b)
        );
        let image = "\u{80}\u{80}\u{80}";
        let bytes = format!(
            "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 40]\n\
   /Resources << /ColorSpace << /Lb {} >> /XObject << /Im0 5 0 R >> >> \
   /Contents 4 0 R >>\nendobj\n\
4 0 obj\n<< /Length {} >>\nstream\n{content}\nendstream\nendobj\n\
5 0 obj\n<< /Type /XObject /Subtype /Image /Width 1 /Height 1 \
   /BitsPerComponent 8 /ColorSpace {} /Length 3 >>\nstream\n{image}\nendstream\nendobj\n\
trailer\n<< /Size 6 /Root 1 0 R >>\n%%EOF\n",
            lab(a),
            content.len() + 1,
            lab(b),
        );
        // `\u{80}` is two bytes in a Rust string and one in the stream.
        let bytes: Vec<u8> = bytes
            .chars()
            .map(|c| u8::try_from(u32::from(c)).expect("one byte"))
            .collect();
        Document::open(bytes).expect("it opens")
    };
    let repaired = |name: &str| tinker_pdf::RenderWarning::RepairedColorSpace {
        name: name.to_string(),
        reason: "LabRangeUnordered".to_string(),
    };
    let named = |warnings: &[tinker_pdf::RenderWarning]| -> Vec<String> {
        let mut names: Vec<String> = warnings
            .iter()
            .filter_map(|w| match w {
                tinker_pdf::RenderWarning::RepairedColorSpace { name, reason } => {
                    assert_eq!(reason, "LabRangeUnordered");
                    Some(name.clone())
                }
                _ => None,
            })
            .collect();
        names.sort();
        names
    };
    let all = vec!["Im0".to_string(), "Lb".to_string(), "inline".to_string()];

    let backwards = document("10 -10 -100 100", "-10 10 100 -100");
    let page = backwards.page(0).expect("a page");
    let direct = page.render(&RenderOptions::default());
    assert_eq!(named(&direct.warnings), all, "{:?}", direct.warnings);
    assert!(direct.warnings.contains(&repaired("Lb")));

    let list = page.display_list();
    assert!(list.is_retained());
    for replay in 0..2 {
        let bitmap = list.render(&RenderOptions::default());
        assert_eq!(named(&bitmap.warnings), all, "replay {replay}");
        assert_eq!(bitmap.data, direct.data, "replay {replay}");
    }

    let svg = page.to_svg(&tinker_pdf::SvgOptions::default());
    let in_svg: Vec<tinker_pdf::RenderWarning> = svg
        .warnings
        .iter()
        .filter_map(|w| match w {
            tinker_pdf::SvgWarning::Render(w) => Some(w.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(named(&in_svg), all, "{:?}", svg.warnings);

    let forwards = document("-10 10 -100 100", "-10 10 -100 100");
    let bitmap = forwards
        .page(0)
        .expect("a page")
        .render(&RenderOptions::default());
    assert!(named(&bitmap.warnings).is_empty(), "{:?}", bitmap.warnings);
}

/// L* of 100 with no chroma is white. Read as RGB it clamps to (1, 0, 0) after
/// the 0..1 clamp — and a mid-grey L* of 50 clamps to black.
#[test]
fn lab_lightness_is_not_clamped_into_zero_to_one() {
    let white = page(
        "/ColorSpace << /Lb [ /Lab << /WhitePoint [0.9642 1 0.8249] \
           /Range [-100 100 -100 100] >> ] >>",
        "/Lb cs 100 0 0 scn 0 0 40 40 re f",
    );
    let (r, g, b) = pixel(&white, 20, 20);
    assert!(
        r > 220 && g > 220 && b > 220,
        "L*=100 is white, got ({r}, {g}, {b})"
    );

    let mid = page(
        "/ColorSpace << /Lb [ /Lab << /WhitePoint [0.9642 1 0.8249] \
           /Range [-100 100 -100 100] >> ] >>",
        "/Lb cs 50 0 0 scn 0 0 40 40 re f",
    );
    let (r, g, b) = pixel(&mid, 20, 20);
    assert!(
        (90..=180).contains(&r) && (90..=180).contains(&g) && (90..=180).contains(&b),
        "L*=50 is a mid grey, got ({r}, {g}, {b})"
    );
}

/// A shading pattern fill paints the gradient, not black.
#[test]
fn a_shading_pattern_paints_its_shading() {
    let bitmap = page(
        "/Pattern << /P0 << /PatternType 2 /Shading \
           << /ShadingType 2 /ColorSpace /DeviceRGB /Coords [0 0 40 0] \
              /Extend [true true] \
              /Function << /FunctionType 2 /Domain [0 1] \
                           /C0 [1 0 0] /C1 [0 0 1] /N 1 >> >> >> >>",
        "/Pattern cs /P0 scn 0 0 40 40 re f",
    );

    let left = pixel(&bitmap, 2, 20);
    let right = pixel(&bitmap, 37, 20);
    assert!(
        left.0 > 180 && left.2 < 80,
        "the left end is red, got {left:?}"
    );
    assert!(
        right.2 > 180 && right.0 < 80,
        "the right end is blue, got {right:?} — black means the pattern was ignored"
    );
}

/// 8.7.2: a tiling pattern's matrix maps pattern space to the *default* space
/// of the content stream it is painted in — here the page's — so the CTM in
/// force when the fill happens is not part of it and the cell does not move
/// with it.
///
/// *Rewritten August 2026, with gap 09.* This assertion used to be
/// `a_tiling_pattern_is_reported_rather_than_blacked_out`, and it was pinning
/// correct behaviour: the engine warned and left the area blank. Tiles paint
/// now, so it had to become something, and this is what gap 09's own "worse
/// than none" section names as the failure to guard against — a lattice
/// anchored to the paint-time CTM is *there*, just not where it belongs, which
/// reads as a small offset rather than as a defect and is therefore never
/// reported. Deleting the test would have left that hole unwatched.
///
/// All three pages put the same shape over the same device pixels and get
/// there differently: plainly, through a doubled CTM with halved coordinates,
/// and through a three-point translation. The scaled one catches a lattice
/// whose *cells* follow the transform; the translated one catches a lattice
/// whose **phase** does, which is the subtler and more common half — three
/// points is not a whole step, so the hatch simply sits three pixels over,
/// and that reads as a design choice rather than as a defect. The bytes are
/// the assertion in both.
#[test]
fn a_tiling_pattern_fill_does_not_move_with_the_transform() {
    let plain = page_with_objects(
        "/Pattern << /P0 5 0 R >>",
        "/Pattern cs /P0 scn 4 4 32 32 re f",
        &tiling(HATCH_KEYS, HATCH),
    );
    let scaled = page_with_objects(
        "/Pattern << /P0 5 0 R >>",
        "/Pattern cs /P0 scn q 2 0 0 2 0 0 cm 2 2 16 16 re f Q",
        &tiling(HATCH_KEYS, HATCH),
    );
    let shifted = page_with_objects(
        "/Pattern << /P0 5 0 R >>",
        "/Pattern cs /P0 scn q 1 0 0 1 3 3 cm 1 1 32 32 re f Q",
        &tiling(HATCH_KEYS, HATCH),
    );

    // Three blank pages would agree and prove nothing, so the lattice has to
    // be on the page first — and it has to be a lattice rather than one cell,
    // or "the pattern moved" and "the pattern was scaled" are the same
    // picture.
    assert!(
        pixel(&plain, 6, 32).2 > 180 && pixel(&plain, 22, 16).2 > 180,
        "at least two cells paint, got {:?} and {:?}",
        pixel(&plain, 6, 32),
        pixel(&plain, 22, 16)
    );
    assert!(!reported_unpainted(&plain), "{:?}", plain.warnings);

    assert_eq!(
        first_difference(&plain, &scaled),
        None,
        "the lattice sits in the same place under a scaled CTM — \
         a difference here is the pattern following it"
    );
    assert_eq!(
        first_difference(&plain, &shifted),
        None,
        "and under a translated one, which moves the lattice's phase \
         rather than its scale"
    );
}

/// The same guarantee on a *stroke*, which gap 07 could only assert for a
/// shading pattern because a tiling one warned rather than painted.
///
/// *Rewritten August 2026, with gap 09.* This was
/// `a_tiling_pattern_stroke_is_reported_rather_than_blacked_out`. Gap 07
/// routed `stroke_path` through `fill_with_pattern`, so tiles started painting
/// on strokes the day this gap's cells did, with no separate wiring and
/// therefore nothing forcing a stroke-side anchoring test to exist. This is
/// that test, and it is deliberately the twin of the fill one above rather
/// than a weaker relative: the two routes share a function and the way they
/// diverge is by one of them growing a transform the other does not have.
#[test]
fn a_tiling_pattern_stroke_does_not_move_with_the_transform() {
    let plain = page_with_objects(
        "/Pattern << /P0 5 0 R >>",
        "/Pattern CS /P0 SCN 16 w 4 20 m 36 20 l S",
        &tiling(HATCH_KEYS, HATCH),
    );
    let scaled = page_with_objects(
        "/Pattern << /P0 5 0 R >>",
        "/Pattern CS /P0 SCN q 2 0 0 2 0 0 cm 8 w 2 10 m 18 10 l S Q",
        &tiling(HATCH_KEYS, HATCH),
    );
    let shifted = page_with_objects(
        "/Pattern << /P0 5 0 R >>",
        "/Pattern CS /P0 SCN q 1 0 0 1 3 3 cm 16 w 1 17 m 33 17 l S Q",
        &tiling(HATCH_KEYS, HATCH),
    );

    assert!(
        pixel(&plain, 6, 16).2 > 180 && pixel(&plain, 22, 16).2 > 180,
        "the rule carries at least two cells, got {:?} and {:?}",
        pixel(&plain, 6, 16),
        pixel(&plain, 22, 16)
    );
    assert!(!reported_unpainted(&plain), "{:?}", plain.warnings);

    assert_eq!(
        first_difference(&plain, &scaled),
        None,
        "the lattice sits in the same place under a scaled CTM — \
         a difference here is the stroke's transform reaching the pattern"
    );
    assert_eq!(
        first_difference(&plain, &shifted),
        None,
        "and under a translated one"
    );
}

/// The lattice belongs to the *pattern*, not to the shape being filled, so two
/// shapes filled with one pattern are in phase with each other.
///
/// This is what 8.7.3.1's anchoring buys a reader, and it is the assertion an
/// implementation that indexes the lattice from each shape's own bounding box
/// fails: each shape looks perfectly reasonable on its own, and the two
/// together do not line up. That is the failure nobody reports, on a page
/// where two adjacent panels carry the same hatch.
#[test]
fn two_shapes_share_one_pattern_lattice() {
    let together = page_with_objects(
        "/Pattern << /P0 5 0 R >>",
        "/Pattern cs /P0 scn 2 2 12 36 re f 21 2 13 36 re f",
        &tiling(HATCH_KEYS, HATCH),
    );
    // The same lattice, painted in one go, then cut to the same two shapes by
    // the clip. If the lattice is the pattern's, these are the same picture.
    let whole = page_with_objects(
        "/Pattern << /P0 5 0 R >>",
        "q 2 2 12 36 re 21 2 13 36 re W n \
         /Pattern cs /P0 scn 0 0 40 40 re f Q",
        &tiling(HATCH_KEYS, HATCH),
    );

    assert!(
        pixel(&together, 6, 32).2 > 180,
        "the first shape carries the hatch, got {:?}",
        pixel(&together, 6, 32)
    );
    assert_eq!(
        first_difference(&together, &whole),
        None,
        "two shapes filled separately are in phase with one lattice cut to \
         the same two shapes — a lattice indexed from each shape's own box \
         is not"
    );
}

/// The gradient this file's stroke tests paint with: red at x=0, blue at
/// x=40, extended past both ends so every pixel of a 40 pt page has a colour.
const GRADIENT: &str = "/Pattern << /P0 << /PatternType 2 /Shading \
       << /ShadingType 2 /ColorSpace /DeviceRGB /Coords [0 0 40 0] \
          /Extend [true true] \
          /Function << /FunctionType 2 /Domain [0 1] \
                       /C0 [1 0 0] /C1 [0 0 1] /N 1 >> >> >> >>";

/// One cell covering the whole page, so a placement test can measure the
/// cell's position without a lattice index confusing the picture.
const CELL_KEYS: &str = "/PaintType 1 /BBox [0 0 40 40] /XStep 40 /YStep 40";
const CELL: &str = "0 0 1 rg 8 8 24 24 re f";

/// A real lattice: an 8 pt cell with a 4 pt square in one corner, so the phase
/// of the lattice is visible and not only its scale.
const HATCH_KEYS: &str = "/PaintType 1 /BBox [0 0 8 8] /XStep 8 /YStep 8";
const HATCH: &str = "0 0 1 rg 0 0 4 4 re f";

/// A tiling pattern with a cell that has no readable content stream at all.
///
/// It carries the keys and no stream, so there is nothing to rasterize. That
/// is still a pattern this build cannot paint, and it must still be reported
/// rather than blacked out — the same degradation, now reached by a different
/// route.
const CELLLESS: &str = "/Pattern << /P0 << /PatternType 1 /PaintType 1 \
       /TilingType 1 /BBox [0 0 8 8] /XStep 8 /YStep 8 \
       /Resources << >> /Length 0 >> >>";

/// A pattern whose cell cannot be read is reported, not blacked out. Filling
/// it with black would hide the gap behind something that reads as content.
#[test]
fn a_pattern_with_no_cell_is_reported_rather_than_blacked_out() {
    let bitmap = page(CELLLESS, "/Pattern cs /P0 scn 0 0 40 40 re f");

    let (r, g, b) = pixel(&bitmap, 20, 20);
    assert!(
        r > 220 && g > 220 && b > 220,
        "the area is left alone, got ({r}, {g}, {b})"
    );
    assert!(
        reported_unpainted(&bitmap),
        "and the gap is reported: {:?}",
        bitmap.warnings
    );
}

/// The same on a stroke, because gap 07 made the two share one route and this
/// is the assertion that keeps them from diverging again.
#[test]
fn a_pattern_with_no_cell_is_reported_on_a_stroke_too() {
    let bitmap = page(CELLLESS, "/Pattern CS /P0 SCN 8 w 0 20 m 40 20 l S");

    let (r, g, b) = pixel(&bitmap, 20, 20);
    assert!(
        r > 220 && g > 220 && b > 220,
        "the rule is left alone, got ({r}, {g}, {b}) — black is the defect"
    );
    assert!(
        reported_unpainted(&bitmap),
        "and the gap is reported: {:?}",
        bitmap.warnings
    );
}

/// A name that the resources have no pattern for, and a shading pattern that
/// has not the `/Shading` that Table 76 requires of it, paint nothing, and each
/// is named, once, as a pattern that cannot be painted is.
#[test]
fn a_pattern_that_is_not_there_is_reported() {
    for resources in [
        "",
        "/Pattern << /Other << /PatternType 2 >> >>",
        "/Pattern << /P0 << /PatternType 2 >> >>",
        "/Pattern << /P0 << /PatternType 2 /Shading null >> >>",
    ] {
        for content in [
            "/Pattern cs /P0 scn 0 0 40 20 re f 0 20 40 20 re f",
            "/Pattern CS /P0 SCN 8 w 0 20 m 40 20 l S",
        ] {
            let bitmap = page(resources, content);
            let lacking = tinker_pdf::RenderWarning::UnsupportedPattern {
                name: "P0".to_owned(),
            };
            assert_eq!(bitmap.warnings, [lacking], "{resources}: {content}");
            assert!(bitmap.data.iter().all(|sample| *sample == 255));
        }
    }
}

/// Milestone 1: the cell is rasterized once into a buffer of its own, so a
/// one-cell pattern has to paint exactly what the same content painted
/// directly.
///
/// Byte-for-byte, because that is the only comparison that catches the cell
/// landing half a pixel out — which is what an offscreen buffer sized or
/// placed by a different rounding than the page's does, and which reads as
/// slightly soft edges rather than as a bug.
#[test]
fn a_one_cell_pattern_paints_what_its_cell_draws() {
    let tiled = page_with_objects(
        "/Pattern << /P0 5 0 R >>",
        "/Pattern cs /P0 scn 0 0 40 40 re f",
        &tiling(CELL_KEYS, CELL),
    );
    let direct = page("", CELL);

    assert!(
        pixel(&tiled, 20, 20).2 > 180,
        "the cell painted, got {:?}",
        pixel(&tiled, 20, 20)
    );
    assert_eq!(
        first_difference(&tiled, &direct),
        None,
        "a cell blitted from its own buffer paints the pixels the same \
         content painted directly"
    );
}

/// 8.7.3.2: the cell is clipped to its `/BBox`, and the step is not the box.
///
/// The risk this closes is structural rather than arithmetic. A cell whose
/// box is smaller than its step leaves gaps between cells, and a neighbour
/// must not fill them — so the buffer is the box and nothing else, which is
/// what makes spill impossible rather than merely prevented. The cell here
/// draws a square four points larger than its box on every side, which is how
/// a real hatch is written: the overshoot is deliberate, so that neighbouring
/// cells join when the step *is* the box.
#[test]
fn a_cell_cannot_spill_into_the_gap_its_step_leaves() {
    let bitmap = page_with_objects(
        "/Pattern << /P0 5 0 R >>",
        "/Pattern cs /P0 scn 0 0 40 40 re f",
        &tiling(
            "/PaintType 1 /BBox [0 0 8 8] /XStep 16 /YStep 16",
            "0 0 1 rg -4 -4 16 16 re f",
        ),
    );

    assert!(
        pixel(&bitmap, 4, 36).2 > 180,
        "the cell itself paints, got {:?}",
        pixel(&bitmap, 4, 36)
    );
    assert_eq!(
        pixel(&bitmap, 12, 36),
        (255, 255, 255),
        "and the 8 pt gap the step asks for stays paper — the overshoot is \
         clipped to the box rather than landing in the next cell's gap"
    );
    assert_eq!(pixel(&bitmap, 4, 28), (255, 255, 255), "vertically too");
}

/// The `/BBox` clip inside the cell's own render, which the test above cannot
/// see and this one is written for.
///
/// With an axis-aligned `/Matrix` the buffer *is* the box, so an overshoot
/// falls off the buffer's own edge and the clip changes nothing: spill really
/// is impossible by construction there. Rotate the matrix and it stops being
/// impossible — the buffer is the axis-aligned hull of a rotated square, which
/// is half again as large, and the corners of that hull are outside the cell
/// entirely. Without the clip they fill, and a lattice of diamonds comes out
/// as a grid of squares.
///
/// Measured rather than assumed: deleting the clip fails this and the `tiling`
/// fingerprint, and nothing else in the workspace.
#[test]
fn a_rotated_cell_is_still_clipped_to_its_box() {
    let bitmap = page_with_objects(
        "/Pattern << /P0 5 0 R >>",
        "/Pattern cs /P0 scn 0 0 40 40 re f",
        &tiling(
            "/PaintType 1 /BBox [0 0 8 8] /XStep 40 /YStep 40 \
             /Matrix [0.7071 0.7071 -0.7071 0.7071 20 10]",
            "0 0 1 rg -6 -6 20 20 re f",
        ),
    );

    // The rotated box is a diamond centred near (20, 24) with half-diagonals
    // of about 5.7 device pixels; its buffer is the 12 x 12 square around it.
    assert!(
        pixel(&bitmap, 20, 24).2 > 180,
        "the middle of the diamond paints, got {:?}",
        pixel(&bitmap, 20, 24)
    );
    assert_eq!(
        pixel(&bitmap, 15, 20),
        (255, 255, 255),
        "and the corner of the buffer that is outside the box does not — \
         a square here is the cell painting its whole buffer"
    );
}

/// The lattice repeats end to end, through a real content stream: three
/// columns and three rows of an 8 pt cell stepped by 16 across a 40 pt page.
#[test]
fn a_hatch_repeats_across_what_it_fills() {
    let bitmap = page_with_objects(
        "/Pattern << /P0 5 0 R >>",
        "/Pattern cs /P0 scn 0 0 40 40 re f",
        &tiling(
            "/PaintType 1 /BBox [0 0 8 8] /XStep 16 /YStep 16",
            "0 0 1 rg 0 0 8 8 re f",
        ),
    );

    for (x, y) in [(4, 36), (20, 36), (36, 36), (4, 20), (20, 20), (36, 4)] {
        assert!(
            pixel(&bitmap, x, y).2 > 180,
            "a cell covers ({x}, {y}), got {:?}",
            pixel(&bitmap, x, y)
        );
    }
    for (x, y) in [(12, 36), (28, 36), (4, 28), (12, 28)] {
        assert_eq!(
            pixel(&bitmap, x, y),
            (255, 255, 255),
            "and ({x}, {y}) is between cells"
        );
    }
}

/// Nothing paints outside the filled path, through the same route.
#[test]
fn a_tiled_fill_stops_at_its_path() {
    let bitmap = page_with_objects(
        "/Pattern << /P0 5 0 R >>",
        "/Pattern cs /P0 scn 10 10 20 20 re f",
        &tiling(
            "/PaintType 1 /BBox [0 0 8 8] /XStep 8 /YStep 8",
            "0 0 1 rg 0 0 8 8 re f",
        ),
    );

    assert!(pixel(&bitmap, 20, 20).2 > 180, "inside the rectangle");
    for (x, y) in [(4, 20), (36, 20), (20, 4), (20, 36)] {
        assert_eq!(
            pixel(&bitmap, x, y),
            (255, 255, 255),
            "({x}, {y}) is outside the path the pattern filled"
        );
    }
}

/// 8.7.3.3: a `PaintType 2` cell is a *shape*. Colour operators inside it
/// mean nothing, and the paint is the colour the `SCN` operands supplied.
///
/// The cell here paints green, loudly, and the operands say red. Green
/// anywhere on this page is the cell's own colour surviving.
#[test]
fn an_uncoloured_cell_takes_the_operands_colour_and_ignores_its_own() {
    let bitmap = page_with_objects(
        "/Pattern << /P0 5 0 R >> /ColorSpace << /Cs1 [/Pattern /DeviceRGB] >>",
        "/Cs1 cs 1 0 0 /P0 scn 0 0 40 40 re f",
        &tiling(
            "/PaintType 2 /BBox [0 0 8 8] /XStep 16 /YStep 16",
            "0 1 0 rg 0 0 8 8 re f",
        ),
    );

    let (r, g, b) = pixel(&bitmap, 4, 36);
    assert!(
        r > 200 && g < 60 && b < 60,
        "the cell paints in the operands' red, got ({r}, {g}, {b}) — \
         green is the cell's own `rg` surviving"
    );
    assert_eq!(
        pixel(&bitmap, 12, 36),
        (255, 255, 255),
        "and it is still a shape: the step's gap is untouched, which a \
         recoloured *rectangle* rather than a recoloured shape would fill"
    );
}

/// The same on the stroke slot, and this is the assertion nothing in this
/// engine has ever been able to make.
///
/// Gap 07 stored the `SCN` components for the stroking slot as well as the
/// filling one, and nothing ever rendered them: a shading pattern supplies its
/// own colour, so the slot's colour was dead data on both routes. An
/// uncoloured tiling pattern is the first thing that reads it, and a stroke is
/// the first thing that can read the *wrong* one.
///
/// Both slots are set, to different colours, and only one of them is correct
/// here. Every other pattern assertion in this file is satisfied by a cell
/// that paints in *some* colour.
#[test]
fn an_uncoloured_pattern_stroke_takes_the_stroking_slots_colour() {
    let bitmap = page_with_objects(
        "/Pattern << /P0 5 0 R >> /ColorSpace << /Cs1 [/Pattern /DeviceRGB] >>",
        "/Cs1 cs 1 0 0 /P0 scn /Cs1 CS 0 0 1 /P0 SCN \
         16 w 4 20 m 36 20 l S",
        &tiling(
            "/PaintType 2 /BBox [0 0 8 8] /XStep 8 /YStep 8",
            "0 1 0 rg 0 0 8 8 re f",
        ),
    );

    let (r, g, b) = pixel(&bitmap, 20, 20);
    assert!(
        b > 200 && r < 60,
        "the rule takes the stroking slot's blue, got ({r}, {g}, {b}) — \
         red is the fill slot's colour on a stroke, green is the cell's own"
    );
}

/// And the fill slot's twin, with both slots set the other way round, so
/// neither test can pass by reading a slot that happens to hold the right
/// answer.
#[test]
fn an_uncoloured_pattern_fill_takes_the_filling_slots_colour() {
    let bitmap = page_with_objects(
        "/Pattern << /P0 5 0 R >> /ColorSpace << /Cs1 [/Pattern /DeviceRGB] >>",
        "/Cs1 cs 0 0 1 /P0 scn /Cs1 CS 1 0 0 /P0 SCN 4 4 32 32 re f",
        &tiling(
            "/PaintType 2 /BBox [0 0 8 8] /XStep 8 /YStep 8",
            "0 1 0 rg 0 0 8 8 re f",
        ),
    );

    let (r, g, b) = pixel(&bitmap, 20, 20);
    assert!(
        b > 200 && r < 60,
        "the fill takes the filling slot's blue, got ({r}, {g}, {b})"
    );
}

/// A `PaintType 1` cell keeps its own colours, which is the other half of the
/// same decision: recolouring a coloured pattern would flatten every
/// multi-colour logo watermark in the corpus to one ink.
#[test]
fn a_coloured_cell_keeps_the_colours_it_drew_with() {
    let bitmap = page_with_objects(
        "/Pattern << /P0 5 0 R >> /ColorSpace << /Cs1 [/Pattern /DeviceRGB] >>",
        "/Cs1 cs 1 0 0 /P0 scn 0 0 40 40 re f",
        &tiling(
            "/PaintType 1 /BBox [0 0 8 8] /XStep 8 /YStep 8",
            "0 1 0 rg 0 0 4 8 re f 0 0 1 rg 4 0 4 8 re f",
        ),
    );

    let left = pixel(&bitmap, 2, 36);
    let right = pixel(&bitmap, 6, 36);
    assert!(
        left.1 > 200 && left.0 < 60,
        "the cell's own green survives, got {left:?}"
    );
    assert!(
        right.2 > 200 && right.0 < 60,
        "and so does its blue, got {right:?} — one flat colour is a coloured \
         cell being recoloured"
    );
}

/// A pattern that fills with itself terminates.
///
/// The plan's risk table says to reuse the form-recursion depth cap. It does
/// not apply: a cell is run by a *fresh* interpretation, so the interpreter's
/// own depth counter starts at zero again every time, and this document would
/// recurse until the stack was gone. The cap the renderer threads through the
/// tile request is what stops it, and the innermost level that was refused is
/// reported rather than silently dropped.
#[test]
fn a_pattern_that_fills_with_itself_terminates() {
    let cell = "0 0 1 rg 0 0 3 3 re f\n/Pattern cs /P0 scn 3 3 5 5 re f";
    let bitmap = page_with_objects(
        "/Pattern << /P0 5 0 R >>",
        "/Pattern cs /P0 scn 0 0 40 40 re f",
        &format!(
            "5 0 obj\n<< /PatternType 1 /PaintType 1 /TilingType 1 \
             /BBox [0 0 8 8] /XStep 8 /YStep 8\n\
   /Resources << /Pattern << /P0 5 0 R >> >> /Length {} >>\n\
stream\n{cell}\nendstream\nendobj\n",
            cell.len() + 1
        ),
    );

    assert!(
        pixel(&bitmap, 1, 39).2 > 180,
        "the outer levels still paint, got {:?}",
        pixel(&bitmap, 1, 39)
    );
    assert!(
        reported_unpainted(&bitmap),
        "and the level that was refused is reported: {:?}",
        bitmap.warnings
    );
}

/// 8.7.3.2: a cell is drawn against the *pattern's* `/Resources`, not the
/// page's.
///
/// Gap 11 recorded that a form XObject's own `/Resources` are consulted
/// nowhere in this engine. A pattern's are, and this is the assertion that
/// says so: the `/ExtGState` the cell uses exists only inside the pattern, so
/// a build that read the page's resources instead paints the cell at full
/// strength.
#[test]
fn a_cell_is_drawn_against_the_patterns_own_resources() {
    let cell = "/GS0 gs 0 0 1 rg 0 0 8 8 re f";
    let bitmap = page_with_objects(
        "/Pattern << /P0 5 0 R >>",
        "/Pattern cs /P0 scn 0 0 40 40 re f",
        &format!(
            "5 0 obj\n<< /PatternType 1 /PaintType 1 /TilingType 1 \
             /BBox [0 0 8 8] /XStep 8 /YStep 8\n\
   /Resources << /ExtGState << /GS0 << /ca 0.5 >> >> >> /Length {} >>\n\
stream\n{cell}\nendstream\nendobj\n",
            cell.len() + 1
        ),
    );

    let (r, g, b) = pixel(&bitmap, 20, 20);
    assert!(
        b > 200 && (100..=160).contains(&r) && (100..=160).contains(&g),
        "the cell's own `/ExtGState` halves it over white, got \
         ({r}, {g}, {b}) — (0, 0, 255) means the pattern's `/Resources` were \
         not consulted"
    );
}

/// A cell drawn through a pattern `/Matrix` lands where the matrix puts it,
/// not where the cell's own coordinates would.
#[test]
fn a_pattern_matrix_moves_the_cell() {
    let moved = page_with_objects(
        "/Pattern << /P0 5 0 R >>",
        "/Pattern cs /P0 scn 0 0 40 40 re f",
        &tiling(
            "/PaintType 1 /BBox [0 0 40 40] /XStep 400 /YStep 400 \
             /Matrix [1 0 0 1 6 6]",
            CELL,
        ),
    );

    // The cell draws 8..32; the matrix shifts it to 14..38 in PDF space, which
    // is y 2..26 from the top.
    assert!(
        pixel(&moved, 20, 20).2 > 180,
        "inside the moved cell, got {:?}",
        pixel(&moved, 20, 20)
    );
    assert_eq!(
        pixel(&moved, 10, 34),
        (255, 255, 255),
        "and where the cell would have been without the matrix, nothing"
    );
}

/// A shading pattern named by `SCN` paints the stroke, not `/Pattern`'s
/// nominal black.
#[test]
fn a_shading_pattern_strokes_with_its_shading() {
    let bitmap = page(GRADIENT, "/Pattern CS /P0 SCN 8 w 0 20 m 40 20 l S");

    let left = pixel(&bitmap, 2, 20);
    let right = pixel(&bitmap, 37, 20);
    assert!(
        left.0 > 180 && left.2 < 80,
        "the left end of the rule is red, got {left:?} — \
         black means the stroke ignored the pattern"
    );
    assert!(
        right.2 > 180 && right.0 < 80,
        "the right end is blue, got {right:?}"
    );

    // The rule is 8 pt of a 40 pt page, so everything outside it is untouched.
    // Without this a pattern painted over the whole canvas would pass above.
    let above = pixel(&bitmap, 20, 4);
    assert_eq!(
        above,
        (255, 255, 255),
        "outside the rule nothing is painted"
    );
}

/// The same band filled and stroked must come out the same. A stroke is a
/// fill of its outline, so anything that makes the two disagree — a different
/// fill rule, a different anchoring, a different alpha — shows up here and
/// nowhere else.
#[test]
fn a_pattern_fills_and_strokes_the_same_band_identically() {
    let filled = page(GRADIENT, "/Pattern cs /P0 scn 0 16 40 8 re f");
    let stroked = page(GRADIENT, "/Pattern CS /P0 SCN 8 w 0 20 m 40 20 l S");

    // Proof the comparison is about something: the band is painted and it is
    // not one flat colour.
    let left = pixel(&stroked, 2, 20);
    let right = pixel(&stroked, 37, 20);
    assert!(
        left.0 > 180 && right.2 > 180,
        "the band carries the gradient"
    );

    assert_eq!(
        first_difference(&filled, &stroked),
        None,
        "the same 8 pt band filled and stroked paints the same pixels"
    );
}

/// 8.4.5: painting has two alphas, and a stroke uses `CA`. Reaching the
/// pattern paint through the fill path is the obvious way to build this, and
/// the obvious way carries `ca` with it — so a page that sets them apart is
/// the only thing that can tell the two apart.
#[test]
fn a_pattern_stroke_takes_the_stroking_alpha() {
    let resources = format!("{GRADIENT} /ExtGState << /GS0 << /ca 1 /CA 0.4 >> >>");
    let bitmap = page(
        &resources,
        "/GS0 gs /Pattern CS /P0 SCN 8 w 0 20 m 40 20 l S",
    );

    // The ramp is red at this end, so 40 % of it over white leaves green and
    // blue at about 153. Full opacity — which is what `ca` would give — leaves
    // them at 0.
    let (r, g, b) = pixel(&bitmap, 2, 20);
    assert!(r > 220, "red stays saturated over white, got {r}");
    assert!(
        (120..=185).contains(&g) && (120..=185).contains(&b),
        "the stroke is 40 % opaque, got ({r}, {g}, {b}) — \
         near 0 means it took `ca` instead of `CA`"
    );
}

/// 8.7.2: a pattern's matrix maps pattern space to the *default* space of the
/// content stream it is painted in — here the page's — so the CTM in force
/// when the stroke happens is not part of it.
///
/// Both pages draw the same 8 pt rule across the same pixels; the second gets
/// there through a doubled CTM and halved coordinates. Anchoring the pattern
/// to the CTM would stretch the second page's gradient by two — its right end
/// would reach only the middle of the ramp — so the bytes are the assertion.
#[test]
fn a_stroked_pattern_does_not_move_with_the_transform() {
    let plain = page(GRADIENT, "/Pattern CS /P0 SCN 8 w 4 20 m 36 20 l S");
    let scaled = page(
        GRADIENT,
        "/Pattern CS /P0 SCN q 2 0 0 2 0 0 cm 4 w 2 10 m 18 10 l S Q",
    );

    // The ramp has to actually run across the rule, or two blank pages would
    // agree and prove nothing.
    let left = pixel(&plain, 5, 20);
    let right = pixel(&plain, 34, 20);
    assert!(
        left.0 > 180 && left.2 < 80,
        "the left end is red, got {left:?}"
    );
    assert!(
        right.2 > 150 && right.0 < 110,
        "the right end is blue, got {right:?}"
    );

    assert_eq!(
        first_difference(&plain, &scaled),
        None,
        "the gradient sits in the same place under both transforms — \
         a difference here is the pattern following the CTM"
    );
}

/// A shading pattern of [`GRADIENT`]'s ramp — red at x = 0, blue at x = 40 of
/// its pattern space — under `/Matrix` `matrix`, as a direct dictionary.
fn ramp(matrix: &str) -> String {
    format!(
        "<< /PatternType 2 /Matrix [{matrix}] /Shading \
           << /ShadingType 2 /ColorSpace /DeviceRGB /Coords [0 0 40 0] \
              /Extend [true true] \
              /Function << /FunctionType 2 /Domain [0 1] \
                           /C0 [1 0 0] /C1 [0 0 1] /N 1 >> >> >>"
    )
}

/// A form XObject as object `number`: its `/Matrix`, its `/Resources` and its
/// content, a box of the 40 pt square.
fn form(number: u32, matrix: &str, resources: &str, content: &str) -> String {
    format!(
        "{number} 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 40 40] \
         /Matrix [{matrix}] /Resources << {resources} >> /Length {} >>\n\
         stream\n{content}\nendstream\nendobj\n",
        content.len() + 1
    )
}

/// The page twin of a pattern painted in another stream: the same square
/// filled in the page's content by the same ramp, its `/Matrix` the space
/// 8.7.2 places the other in, composed by hand.
fn twin(matrix: &str, square: &str) -> tinker_pdf::Bitmap {
    page(
        &format!("/Pattern << /P1 {} >>", ramp(matrix)),
        &format!("/Pattern cs /P1 scn {square} re f"),
    )
}

/// Asserts `drawn` is `twin`'s pixels, its ramp running red to blue across
/// the square from `x0` to `x1` (page points, on the pixel row through its
/// middle, `row`), and not the picture of the page-anchored reading,
/// `page_anchored`.
#[track_caller]
fn placed_as(
    drawn: &tinker_pdf::Bitmap,
    twin: &tinker_pdf::Bitmap,
    page_anchored: &tinker_pdf::Bitmap,
    (x0, x1): (u32, u32),
    row: u32,
) {
    let (left, right) = (pixel(drawn, x0 + 1, row), pixel(drawn, x1 - 2, row));
    assert!(
        left.0 > 180 && left.2 < 80 && right.2 > 180 && right.0 < 80,
        "the ramp runs red to blue across the square: {left:?} to {right:?}"
    );
    assert_eq!(
        first_difference(drawn, twin),
        None,
        "the pattern is where 8.7.2 places it"
    );
    assert!(
        first_difference(drawn, page_anchored).is_some(),
        "and a pattern anchored at the page's space would draw otherwise"
    );
}

/// **A pattern in a form is placed in the form's space at its `Do`** (8.7.2
/// NOTE 1, "the form coordinate space at the time the form is painted with
/// the Do operator"): a form scaled by half through its `/Matrix`, drawn ten
/// points up and over by a `cm`, fills its box with a ramp across its own 40
/// units — the page's square from 10 to 30 — and draws what the page draws
/// filling that square with the ramp under the composed `/Matrix`, where the
/// page's space would put only the ramp's middle half there.
#[test]
fn a_pattern_in_a_form_is_placed_in_the_forms_space_at_its_do() {
    let drawn = page_with_objects(
        "/XObject << /Fm0 6 0 R >>",
        "q 1 0 0 1 10 10 cm /Fm0 Do Q",
        &form(
            6,
            "0.5 0 0 0.5 0 0",
            &format!("/Pattern << /P0 {} >>", ramp("1 0 0 1 0 0")),
            "/Pattern cs /P0 scn 0 0 40 40 re f",
        ),
    );
    let anchored = twin("1 0 0 1 0 0", "10 10 20 20");
    placed_as(
        &drawn,
        &twin("0.5 0 0 0.5 10 10", "10 10 20 20"),
        &anchored,
        (10, 30),
        20,
    );
}

/// **A form inside a form places its pattern in its own space**: each `Do`
/// composes its `cm` and its form's `/Matrix` onto the space it is made in,
/// so the inner form's ramp runs across its own box — x = 0.25 u + 8, the
/// page's square from 8 to 18 — whatever the outer form's space was.
#[test]
fn a_pattern_in_a_nested_form_is_placed_in_the_inner_forms_space() {
    let objects = form(
        6,
        "0.5 0 0 0.5 0 0",
        "/XObject << /Fm1 7 0 R >>",
        "q 1 0 0 1 8 8 cm /Fm1 Do Q",
    ) + &form(
        7,
        "0.5 0 0 0.5 0 0",
        &format!("/Pattern << /P0 {} >>", ramp("1 0 0 1 0 0")),
        "/Pattern cs /P0 scn 0 0 40 40 re f",
    );
    let drawn = page_with_objects(
        "/XObject << /Fm0 6 0 R >>",
        "q 1 0 0 1 4 4 cm /Fm0 Do Q",
        &objects,
    );
    let anchored = twin("1 0 0 1 0 0", "8 8 10 10");
    placed_as(
        &drawn,
        &twin("0.25 0 0 0.25 8 8", "8 8 10 10"),
        &anchored,
        (8, 18),
        27,
    );
}

/// **A pattern in a Type 3 glyph is placed in the glyph's space as it is
/// shown** (9.6.5: the description runs under "the concatenation of the font
/// matrix ... and the text space that was in effect at the time the
/// text-showing operator was invoked", and its patterns are its font's
/// resources): a sixteenth-unit font matrix at 8 points is half a point a
/// unit, so the glyph's 40-unit square, shown at (10, 10), is the page's
/// square from 10 to 30 with the ramp across it. The pattern is in the
/// font's `/Resources`, where Table 112 puts a description's names, and in
/// the page's, where this engine resolves them: placed in the glyph's space
/// from either.
#[test]
fn a_pattern_in_a_type3_glyph_is_placed_in_the_glyphs_space() {
    let glyph = "40 0 d0 /Pattern cs /P0 scn 0 0 40 40 re f";
    let objects = format!(
        "8 0 obj\n<< /Type /Font /Subtype /Type3 /FontBBox [0 0 40 40] \
         /FontMatrix [0.0625 0 0 0.0625 0 0] /CharProcs << /g 9 0 R >> \
         /Encoding << /Type /Encoding /Differences [65 /g] >> \
         /FirstChar 65 /LastChar 65 /Widths [40] \
         /Resources << /Pattern << /P0 {} >> >> >>\nendobj\n\
         9 0 obj\n<< /Length {} >>\nstream\n{glyph}\nendstream\nendobj\n",
        ramp("1 0 0 1 0 0"),
        glyph.len() + 1
    );
    let drawn = page_with_objects(
        &format!(
            "/Font << /F0 8 0 R >> /Pattern << /P0 {} >>",
            ramp("1 0 0 1 0 0")
        ),
        "BT /F0 8 Tf 10 10 Td (A) Tj ET",
        &objects,
    );
    let anchored = twin("1 0 0 1 0 0", "10 10 20 20");
    placed_as(
        &drawn,
        &twin("0.5 0 0 0.5 10 10", "10 10 20 20"),
        &anchored,
        (10, 30),
        20,
    );
}

/// **The SVG writer places a form's gradient as the renderer does**: the
/// form page's gradient is its twin's, the same `<linearGradient>` written
/// for the ramp the composed `/Matrix` places.
#[test]
fn the_svg_writer_places_a_forms_gradient_in_the_forms_space() {
    let gradient = |bytes: Vec<u8>| -> String {
        let svg = Document::open(bytes)
            .expect("it opens")
            .page(0)
            .expect("a page")
            .to_svg(&tinker_pdf::SvgOptions::default())
            .markup;
        let start = svg.find("<linearGradient").expect("a gradient is written");
        let end = svg[start..].find('>').expect("its tag ends") + start;
        // Past its id, which counts what the page wrote before it.
        let tag = &svg[start..=end];
        let id = tag.find(" gradientUnits").expect("its units follow its id");
        tag[id..].to_owned()
    };
    let in_form = gradient(page_bytes(
        "/XObject << /Fm0 6 0 R >>",
        "q 1 0 0 1 10 10 cm /Fm0 Do Q",
        &form(
            6,
            "0.5 0 0 0.5 0 0",
            &format!("/Pattern << /P0 {} >>", ramp("1 0 0 1 0 0")),
            "/Pattern cs /P0 scn 0 0 40 40 re f",
        ),
    ));
    let on_page = gradient(page_bytes(
        &format!("/Pattern << /P1 {} >>", ramp("0.5 0 0 0.5 10 10")),
        "/Pattern cs /P1 scn 10 10 20 20 re f",
        "",
    ));
    assert_eq!(in_form, on_page);
}

/// Choosing an ordinary colour after a pattern has to clear it, or every
/// later fill keeps painting the gradient.
#[test]
fn setting_a_colour_clears_the_pattern() {
    let bitmap = page(
        "/Pattern << /P0 << /PatternType 2 /Shading \
           << /ShadingType 2 /ColorSpace /DeviceRGB /Coords [0 0 40 0] \
              /Extend [true true] \
              /Function << /FunctionType 2 /Domain [0 1] \
                           /C0 [1 0 0] /C1 [0 0 1] /N 1 >> >> >> >>",
        "/Pattern cs /P0 scn 0 0 40 20 re f 0 1 0 rg 0 20 40 20 re f",
    );

    let patterned = pixel(&bitmap, 2, 30);
    let plain = pixel(&bitmap, 2, 10);
    assert!(
        patterned.0 > 180,
        "the lower half is the gradient's red end"
    );
    assert!(
        plain.1 > 180 && plain.0 < 80,
        "the upper half is plain green, got {plain:?}"
    );
}

// ---- ICCBased, with the profile actually read (8.6.5.5) ---------------------

/// An ICC profile with sRGB's primaries and the gamma given.
///
/// Built here rather than committed, because what matters is that the *engine*
/// reads it: a fixture whose bytes came from a real profile would prove the
/// same thing and be harder to vary.
fn icc_profile(gamma: f64) -> Vec<u8> {
    fn s15(value: f64) -> [u8; 4] {
        (((value * 65536.0).round() as i32) as u32).to_be_bytes()
    }
    fn xyz(x: f64, y: f64, z: f64) -> Vec<u8> {
        let mut out = b"XYZ ".to_vec();
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(&s15(x));
        out.extend_from_slice(&s15(y));
        out.extend_from_slice(&s15(z));
        out
    }
    let curve = {
        let mut out = b"curv".to_vec();
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(&1u32.to_be_bytes());
        out.extend_from_slice(&((gamma * 256.0).round() as u16).to_be_bytes());
        out
    };
    let tags: Vec<([u8; 4], Vec<u8>)> = vec![
        (*b"rXYZ", xyz(0.436_065, 0.222_488, 0.013_916)),
        (*b"gXYZ", xyz(0.385_147, 0.716_873, 0.097_076)),
        (*b"bXYZ", xyz(0.143_066, 0.060_607, 0.714_096)),
        (*b"rTRC", curve.clone()),
        (*b"gTRC", curve.clone()),
        (*b"bTRC", curve),
        (*b"wtpt", xyz(0.9642, 1.0, 0.8249)),
    ];

    let mut header = vec![0u8; 128];
    header[12..16].copy_from_slice(b"mntr");
    header[16..20].copy_from_slice(b"RGB ");
    header[20..24].copy_from_slice(b"XYZ ");
    header[36..40].copy_from_slice(b"acsp");
    header[8..12].copy_from_slice(&0x0200_0000u32.to_be_bytes());

    let mut table = (tags.len() as u32).to_be_bytes().to_vec();
    let mut body = Vec::new();
    let start = 132 + tags.len() * 12;
    for (signature, data) in &tags {
        table.extend_from_slice(signature);
        table.extend_from_slice(&((start + body.len()) as u32).to_be_bytes());
        table.extend_from_slice(&(data.len() as u32).to_be_bytes());
        body.extend_from_slice(data);
    }
    let mut out = header;
    out.extend_from_slice(&table);
    out.extend_from_slice(&body);
    let size = out.len() as u32;
    out[0..4].copy_from_slice(&size.to_be_bytes());
    out
}

/// A page filling the whole area through an `ICCBased` space carrying
/// `profile`.
///
/// Built as **bytes** rather than through `page_with_objects`, because a
/// profile is binary and a stream is not a string: the first draft of this
/// helper octal-escaped the profile the way `(...)` string syntax would, wrote
/// that text into the stream, and the engine — correctly — declined to find a
/// profile in it. Both tests passed the fallback's answer and read as the
/// feature not working.
fn iccbased_fill(profile: &[u8], components: &str) -> tinker_pdf::Bitmap {
    let content = format!("/CS0 cs {components} scn 0 0 40 40 re f");
    let mut bytes: Vec<u8> = Vec::new();
    bytes.extend_from_slice(
        b"%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 40]\n   /Resources << /ColorSpace << /CS0 [/ICCBased 5 0 R] >> >> /Contents 4 0 R >>\nendobj\n",
    );
    bytes.extend_from_slice(
        format!(
            "4 0 obj\n<< /Length {} >>\nstream\n{content}\nendstream\nendobj\n",
            content.len() + 1
        )
        .as_bytes(),
    );
    bytes.extend_from_slice(
        format!("5 0 obj\n<< /N 3 /Length {} >>\nstream\n", profile.len()).as_bytes(),
    );
    bytes.extend_from_slice(profile);
    bytes.extend_from_slice(b"\nendstream\nendobj\n");
    bytes.extend_from_slice(b"trailer\n<< /Size 20 /Root 1 0 R >>\n%%EOF\n");

    tinker_pdf::Document::open(bytes)
        .expect("it opens")
        .page(0)
        .expect("a page")
        .render(&RenderOptions::default())
}

/// **An `ICCBased` space is converted through its profile**, not by counting
/// its components.
///
/// The discriminating fixture is a profile with a gamma of **1.0**: its
/// components are linear light, so a half is 0.5 of the light rather than of
/// the encoding, and sRGB puts that at about 188. The component-count
/// approximation this replaces reads the same operands as `/DeviceRGB` and
/// paints 128. Sixty levels apart, so a build that ignored the profile cannot
/// pass by being close.
#[test]
fn an_iccbased_space_is_converted_through_its_profile() {
    let linear = iccbased_fill(&icc_profile(1.0), "0.5 0.5 0.5");
    let at = |b: &tinker_pdf::Bitmap| {
        let base = (b.height / 2) as usize * b.stride + (b.width / 2) as usize * b.components();
        b.data[base]
    };
    let got = at(&linear);
    assert!(
        (186..=190).contains(&got),
        "a linear-light half should encode to about 188, got {got}"
    );

    // And the ends are still the ends: a profile cannot move black or white.
    assert_eq!(at(&iccbased_fill(&icc_profile(1.0), "0 0 0")), 0);
    assert_eq!(at(&iccbased_fill(&icc_profile(1.0), "1 1 1")), 255);
}

/// **A profile that will not parse leaves the page exactly as it was.**
///
/// This is the half of the capability a caller relies on: reading profiles must
/// never make a page worse than not reading them. A stream that is not a
/// profile falls back to 8.6.5.5's alternate-space reading, which for three
/// components is `/DeviceRGB` — so a half paints 128, the answer this engine
/// gave before profiles were read at all.
#[test]
fn a_profile_that_will_not_parse_falls_back_to_the_component_count() {
    let rubbish = vec![0u8; 300];
    let got = {
        let bitmap = iccbased_fill(&rubbish, "0.5 0.5 0.5");
        let base = (bitmap.height / 2) as usize * bitmap.stride
            + (bitmap.width / 2) as usize * bitmap.components();
        bitmap.data[base]
    };
    assert_eq!(
        got, 128,
        "a refused profile must read as DeviceRGB, which is what it did before"
    );
}

/// A profile's gamma reaches the page, which is the simplest statement that
/// the curve is read rather than defaulted.
///
/// A gamma of 1.0 and a gamma of 2.2 disagree by a wide margin at a half, and
/// a build that compiled the identity for every curve would paint the same
/// byte for both.
#[test]
fn two_profiles_differing_only_in_gamma_paint_differently() {
    let at = |b: tinker_pdf::Bitmap| {
        let base = (b.height / 2) as usize * b.stride + (b.width / 2) as usize * b.components();
        b.data[base]
    };
    let linear = at(iccbased_fill(&icc_profile(1.0), "0.5 0.5 0.5"));
    let encoded = at(iccbased_fill(&icc_profile(2.2), "0.5 0.5 0.5"));
    assert!(
        linear.abs_diff(encoded) > 40,
        "gamma 1.0 gave {linear} and gamma 2.2 gave {encoded}: the curve is not being read"
    );
}

/// A page whose only content fills a square in the given colour space.
///
/// `space` is written into `/ColorSpace /CS0` verbatim, so a caller states the
/// whole array — which is the point for a CIE-based space, where the array's
/// second element is the dictionary that carries the parameters.
fn fill_in_space(space: &str, components: &str) -> tinker_pdf::Bitmap {
    let content = format!("/CS0 cs {components} scn 0 0 40 40 re f");
    let mut bytes: Vec<u8> = Vec::new();
    bytes.extend_from_slice(
        format!(
            "%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
             2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
             3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 40]\n\
             /Resources << /ColorSpace << /CS0 {space} >> >> /Contents 4 0 R >>\nendobj\n"
        )
        .as_bytes(),
    );
    bytes.extend_from_slice(
        format!(
            "4 0 obj\n<< /Length {} >>\nstream\n{content}\nendstream\nendobj\n",
            content.len() + 1
        )
        .as_bytes(),
    );
    bytes.extend_from_slice(b"trailer\n<< /Size 20 /Root 1 0 R >>\n%%EOF\n");

    tinker_pdf::Document::open(bytes)
        .expect("it opens")
        .page(0)
        .expect("a page")
        .render(&RenderOptions::default())
}

/// **A `/CalGray` gamma is read** (8.6.5.2), which is the assertion that fails
/// if the space is aliased to `/DeviceGray`.
///
/// The same component through two different gammas must not produce the same
/// grey. Aliasing satisfies every other property a test might check — the
/// component count, the initial colour, black staying black — so this is the
/// one that tells the two apart.
#[test]
fn a_cal_gray_reads_its_gamma_rather_than_aliasing_to_device_gray() {
    let d50 = "0.9642 1.0 0.8249";
    let linear = fill_in_space(
        &format!("[/CalGray << /WhitePoint [{d50}] /Gamma 1.0 >>]"),
        "0.5",
    );
    let steep = fill_in_space(
        &format!("[/CalGray << /WhitePoint [{d50}] /Gamma 2.2 >>]"),
        "0.5",
    );
    let flat = pixel(&linear, 20, 20);
    let dark = pixel(&steep, 20, 20);
    assert!(
        dark.0 < flat.0,
        "a gamma of 2.2 must darken 0.5 relative to a gamma of 1: \
         {dark:?} against {flat:?}"
    );

    // And black and white are fixed points whatever the gamma, which is what
    // says the curve is a gamma rather than an arbitrary shift.
    let black = pixel(
        &fill_in_space(
            &format!("[/CalGray << /WhitePoint [{d50}] /Gamma 2.2 >>]"),
            "0",
        ),
        20,
        20,
    );
    let white = pixel(
        &fill_in_space(
            &format!("[/CalGray << /WhitePoint [{d50}] /Gamma 2.2 >>]"),
            "1",
        ),
        20,
        20,
    );
    assert!(black.0 < 12, "0 is black: {black:?}");
    assert!(white.0 > 243, "1 is white: {white:?}");
}

/// **A `/CalRGB` matrix is read** (8.6.5.3), and Table 64 writes it column by
/// column.
///
/// The matrix below is the identity with its *A* and *C* columns exchanged, so
/// a pure A component lands on Z where the identity would put it on X. A build
/// that read the nine numbers row-wise would swap a different pair and produce
/// a different colour, and a build that ignored the matrix would produce red.
#[test]
fn a_cal_rgb_matrix_is_read_column_by_column() {
    let d50 = "0.9642 1.0 0.8249";
    let identity = fill_in_space(
        &format!(
            "[/CalRGB << /WhitePoint [{d50}] /Gamma [1 1 1] \
             /Matrix [1 0 0  0 1 0  0 0 1] >>]"
        ),
        "1 0 0",
    );
    let swapped = fill_in_space(
        &format!(
            "[/CalRGB << /WhitePoint [{d50}] /Gamma [1 1 1] \
             /Matrix [0 0 1  0 1 0  1 0 0] >>]"
        ),
        "1 0 0",
    );
    let straight = pixel(&identity, 20, 20);
    let exchanged = pixel(&swapped, 20, 20);
    assert_ne!(
        straight, exchanged,
        "exchanging the matrix's A and C columns must change the colour"
    );
    // X alone is a red-ish primary and Z alone a blue-ish one, whatever the
    // adaptation: the assertion is the ordering, not an exact triple.
    assert!(
        straight.0 > straight.2,
        "the identity puts A on X, which is the red axis: {straight:?}"
    );
    assert!(
        exchanged.2 > exchanged.0,
        "the exchange puts A on Z, which is the blue axis: {exchanged:?}"
    );
}
