//! How a visible signature is laid out (12.7.4.5, 12.5.5): what `SignatureAppearance` asks for,
//! where each thing stands and what is written.
//!
//! Each layout has a golden of its own under `tests/goldens/signatures/`, held by the mechanism
//! that `surface_goldens.rs` holds the surfaces by, whose `visible-signature` is the layout that
//! is not repeated here: an image to the left of the text. None has been read by a person yet
//! (H-73). Beside the goldens the places are held to the numbers `SignatureAppearance` states,
//! by the colours of what is drawn.
//!
//! The text is set in the test's own face, which every build asks before any face it bundles, so
//! one golden is every build's.

#![cfg(feature = "signing")]

mod golden_support;
mod render_support;
mod written_support;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use golden_support::{
    assert_small_enough, disagreement, goldens_in, ppm_mismatch, ppm_samples, read_header,
    reviewer_and_date, to_ppm, Golden, UNREVIEWED_MARK,
};
use render_support::curvy_font;
use tinker_pdf::{
    Bitmap, Certification, Date, DigestAlgorithm, Document, DocumentBuilder, ObjRef, Rect,
    RenderOptions, RenderWarning, SignError, SignRefused, SignatureAppearance, SignatureImage,
    SignatureLine, SignaturePlace, Signer, SigningRequest, SigningTarget, SimpleFontProvider,
    WriteMode, WriteOptions,
};
use written_support::{authored, rewritten};

/// The page's size in points, and so in pixels at 72 dpi.
const PAGE: (f64, f64) = (136.0, 60.0);

/// Where the seal is on it.
const SEAL: Rect = Rect {
    x0: 4.0,
    y0: 4.0,
    x1: 132.0,
    y1: 56.0,
};

/// A signer whose signature is no signature: what is held here is the look, which is the same
/// whatever `/Contents` holds.
struct Unsigned;

impl Signer for Unsigned {
    fn digest_algorithm(&self) -> DigestAlgorithm {
        DigestAlgorithm::Sha256
    }

    fn sign(&self, _digest: &[u8]) -> Result<Vec<u8>, SignRefused> {
        Ok(Vec::new())
    }
}

/// A picture `width` by `height` of a disc in `disc` on a ground in `ground`.
fn picture((width, height): (u32, u32), disc: [u8; 3], ground: [u8; 3]) -> SignatureImage {
    let middle = |side: u32| (f64::from(side) - 1.0) / 2.0;
    let reach = f64::from(width.min(height)) * 0.375;
    let mut data = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let (dx, dy) = (f64::from(x) - middle(width), f64::from(y) - middle(height));
            let is_in = dx * dx + dy * dy < reach * reach;
            data.extend(if is_in { disc } else { ground });
        }
    }
    SignatureImage::Rgb8 {
        width,
        height,
        data,
    }
}

const BLUE: [u8; 3] = [30, 60, 200];
const PALE_BLUE: [u8; 3] = [190, 210, 250];
const ORANGE: [u8; 3] = [240, 120, 20];
const PALE_ORANGE: [u8; 3] = [255, 225, 190];

fn image() -> SignatureImage {
    picture((24, 16), BLUE, PALE_BLUE)
}

fn logo() -> SignatureImage {
    picture((16, 16), ORANGE, PALE_ORANGE)
}

fn look(ask: impl FnOnce(&mut SignatureAppearance)) -> SignatureAppearance {
    let mut look = SignatureAppearance::new();
    ask(&mut look);
    look
}

// ---- the layouts --------------------------------------------------------------

/// A layout, which is a family of goldens of one.
struct Layout {
    /// The family, which is the golden's file name.
    name: &'static str,
    look: fn() -> SignatureAppearance,
    /// About half of the pixels it paints: a blank golden matches a blank render for ever.
    least_ink: usize,
}

const LAYOUTS: [Layout; 8] = [
    Layout {
        name: "text",
        look: SignatureAppearance::new,
        least_ink: 820,
    },
    Layout {
        name: "image-right",
        look: || image_at(SignaturePlace::Right),
        least_ink: 1120,
    },
    Layout {
        name: "image-above",
        look: || image_at(SignaturePlace::Above),
        least_ink: 650,
    },
    Layout {
        name: "image-below",
        look: || image_at(SignaturePlace::Below),
        least_ink: 650,
    },
    Layout {
        name: "image-behind",
        look: || image_at(SignaturePlace::Behind),
        least_ink: 2050,
    },
    Layout {
        name: "logo-behind",
        look: || {
            look(|look| {
                look.image = Some(image());
                look.logo = Some(logo());
            })
        },
        least_ink: 1890,
    },
    Layout {
        name: "logo-beside",
        look: || {
            look(|look| {
                look.image = Some(image());
                look.logo = Some(logo());
                look.logo_place = SignaturePlace::Right;
            })
        },
        least_ink: 1020,
    },
    Layout {
        name: "large-name",
        look: || {
            look(|look| {
                look.large_name = true;
                look.labels = false;
                look.lines = vec![
                    SignatureLine::Reason,
                    SignatureLine::Location,
                    SignatureLine::Date,
                ];
            })
        },
        least_ink: 460,
    },
];

/// The clause every one of them is read against, with the doc of what is asked for.
const CLAUSE: &str = "ISO 32000-1 12.7.4.5, 12.5.5; SignatureAppearance";

/// The layouts whose golden no person has read yet: exactly those whose header reads
/// `reviewer: unreviewed`. One leaves this list when a person has read its golden and put their
/// name in it (H-73).
const UNREVIEWED: [&str; 8] = [
    "text",
    "image-right",
    "image-above",
    "image-below",
    "image-behind",
    "logo-behind",
    "logo-beside",
    "large-name",
];

fn image_at(place: SignaturePlace) -> SignatureAppearance {
    look(|look| {
        look.image = Some(image());
        look.image_place = place;
    })
}

fn incremental() -> WriteOptions {
    WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    }
}

fn blank() -> Document {
    let mut builder = DocumentBuilder::new();
    builder.add_page(PAGE.0, PAGE.1, |_| {});
    authored("a blank page", builder.finish())
}

/// What the request says, all of it.
fn stated(request: &mut SigningRequest<'_>) {
    request.name = Some("Ada Lovelace".to_owned());
    request.reason = Some("I agree".to_owned());
    request.location = Some("London".to_owned());
    request.contact = Some("ada@example.org".to_owned());
    request.signed_at = Some(Date {
        year: 2026,
        month: 12,
        day: 27,
        hour: 10,
        minute: 30,
        second: 0,
        utc_offset_minutes: Some(0),
    });
}

/// `document` signed under a seal that is laid out as `look` has it, over what `ask` states.
#[track_caller]
fn sealed_as(
    document: &Document,
    look: SignatureAppearance,
    ask: impl FnOnce(&mut SigningRequest<'_>),
) -> Document {
    let target = SigningTarget::NewVisibleField {
        name: "Seal".to_owned(),
        page: 0,
        rect: SEAL,
        appearance: look,
    };
    let signer = Unsigned;
    let mut request = SigningRequest::new(target, &signer);
    request.reserve = 16;
    ask(&mut request);
    let signed = document.editor().save_signed(&incremental(), &request);
    let signed = signed.expect("the seal is drawn");
    let signed = rewritten("a page under a seal", document.cos().bytes(), signed);
    signed.with_fonts(Arc::new(SimpleFontProvider::new(curvy_font())))
}

#[track_caller]
fn sealed(look: SignatureAppearance) -> Document {
    sealed_as(&blank(), look, stated)
}

fn drawn(document: &Document) -> Bitmap {
    let page = document.page(0).expect("the page");
    page.render(&RenderOptions::default())
}

// ---- the goldens --------------------------------------------------------------

/// The most bytes one golden may be, and all of them together: a page of these is read whole.
const PER_LAYOUT: u64 = 32 * 1024;
const ALL_LAYOUTS: u64 = 256 * 1024;

fn goldens() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/goldens/signatures")
}

fn golden_path(layout: &Layout) -> PathBuf {
    goldens().join(format!("{}.ppm", layout.name))
}

/// The layout as this build draws it, with every glyph and enough of it.
#[track_caller]
fn shown(layout: &Layout) -> Bitmap {
    let bitmap = drawn(&sealed((layout.look)()));
    let is_ink = |pixel: &&[u8]| pixel.iter().any(|value| *value != 255);
    let pixels = bitmap.data.chunks_exact(bitmap.components());
    let ink = pixels.filter(is_ink).count();
    assert!(
        ink >= layout.least_ink,
        "{}: {ink} pixels of ink",
        layout.name
    );
    let unreadable = RenderWarning::UnreadableFont;
    assert!(!bitmap.warnings.contains(&unreadable), "{}", layout.name);
    bitmap
}

/// Each layout is its golden byte for byte, and one byte changed in a golden is told of.
#[test]
fn each_layout_is_its_golden() {
    let mut wrong = Vec::new();
    for layout in &LAYOUTS {
        let bitmap = shown(layout);
        let mut committed = std::fs::read(golden_path(layout)).expect("the golden reads");
        wrong.extend(ppm_mismatch(layout.name, &committed, &bitmap));
        let samples = ppm_samples(&committed).len();
        let middle = committed.len() - samples / 2;
        committed[middle] ^= 1;
        assert!(ppm_mismatch(layout.name, &committed, &bitmap).is_some());
    }
    assert!(wrong.is_empty(), "{}", disagreement(&wrong));
}

/// Every layout has a golden that says which it is and that no person has read it, the
/// directory has no other, and they are small enough to be read.
#[test]
fn each_layout_has_a_golden_that_waits_for_its_reader() {
    let mut unreviewed = Vec::new();
    for layout in &LAYOUTS {
        let bytes = std::fs::read(golden_path(layout)).expect("the golden reads");
        let header = read_header(&bytes);
        let header = header.unwrap_or_else(|error| panic!("{}: {error:?}", layout.name));
        assert_eq!(
            (header.family.as_str(), header.clause.as_str()),
            (layout.name, CLAUSE)
        );
        if header.reviewer == UNREVIEWED_MARK {
            unreviewed.push(layout.name);
        }
    }
    assert_eq!(unreviewed, UNREVIEWED);
    let mut names: Vec<String> = LAYOUTS
        .iter()
        .map(|layout| layout.name.to_owned())
        .collect();
    names.sort();
    assert_eq!(goldens_in(&goldens(), &["ppm"]), names);
    let paths = LAYOUTS
        .iter()
        .map(|layout| (layout.name.to_owned(), golden_path(layout)));
    let paths: Vec<(String, PathBuf)> = paths.collect();
    assert_small_enough(&paths, PER_LAYOUT, ALL_LAYOUTS);
}

/// Writes the goldens. Run with `--ignored` when a change moves a picture and has been checked
/// against what its header names (ruling 24), and commit what it writes in that change.
#[test]
#[ignore = "writes the committed goldens"]
fn write_the_layouts() {
    let (reviewer, reviewed) = reviewer_and_date();
    std::fs::create_dir_all(goldens()).expect("the directory");
    for layout in &LAYOUTS {
        let golden = Golden {
            family: layout.name,
            clause: CLAUSE,
            built_by: &format!("signature_appearances.rs::{}", layout.name),
        };
        let bytes = to_ppm(&shown(layout), golden, &reviewer, &reviewed);
        std::fs::write(golden_path(layout), bytes).expect("the golden writes");
    }
}

// ---- where things stand -------------------------------------------------------

/// What a pixel is of.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Of {
    Image,
    Logo,
    Text,
}

/// The box, in points from the seal's own corner, round the pixels of `bitmap` that are of
/// `what`, or `None` where there are none.
fn found(bitmap: &Bitmap, scale: f64, what: Of) -> Option<Rect> {
    let near = |pixel: &[u8], colour: [u8; 3]| {
        let apart = pixel.iter().zip(colour).map(|(is, of)| is.abs_diff(of));
        apart.max().is_some_and(|apart| apart < 12)
    };
    let of = |pixel: &[u8]| match what {
        Of::Image => near(pixel, BLUE) || near(pixel, PALE_BLUE),
        Of::Logo => near(pixel, ORANGE) || near(pixel, PALE_ORANGE),
        Of::Text => near(pixel, [0; 3]),
    };
    let width = bitmap.width as usize;
    let mut round: Option<Rect> = None;
    for (at, pixel) in bitmap.data.chunks_exact(bitmap.components()).enumerate() {
        if !of(pixel) {
            continue;
        }
        let (x, y) = ((at % width) as f64 / scale, (at / width) as f64 / scale);
        let (x, y) = (x - SEAL.x0, PAGE.1 - y - 1.0 / scale - SEAL.y0);
        let (far_x, far_y) = (x + 1.0 / scale, y + 1.0 / scale);
        round = Some(round.map_or(
            Rect {
                x0: x,
                y0: y,
                x1: far_x,
                y1: far_y,
            },
            |round| Rect {
                x0: round.x0.min(x),
                y0: round.y0.min(y),
                x1: round.x1.max(far_x),
                y1: round.y1.max(far_y),
            },
        ));
    }
    round
}

const PLACES: [SignaturePlace; 5] = [
    SignaturePlace::Left,
    SignaturePlace::Right,
    SignaturePlace::Above,
    SignaturePlace::Below,
    SignaturePlace::Behind,
];

/// What `SignatureAppearance` states: the part of `room` that something at `place` has, `across`
/// of its width or `down` of its height, and what it leaves.
fn shared(room: Rect, place: SignaturePlace, across: f64, down: f64) -> (Rect, Rect) {
    let x = |of: f64| room.x0 + (room.x1 - room.x0) * of;
    let y = |of: f64| room.y0 + (room.y1 - room.y0) * of;
    let to_x = |x0: f64, x1: f64| Rect { x0, x1, ..room };
    let to_y = |y0: f64, y1: f64| Rect { y0, y1, ..room };
    match place {
        SignaturePlace::Left => (to_x(room.x0, x(across)), to_x(x(across), room.x1)),
        SignaturePlace::Right => {
            let at = x(1.0 - across);
            (to_x(at, room.x1), to_x(room.x0, at))
        }
        SignaturePlace::Above => {
            let at = y(1.0 - down);
            (to_y(at, room.y1), to_y(room.y0, at))
        }
        SignaturePlace::Below => (to_y(room.y0, y(down)), to_y(y(down), room.y1)),
        SignaturePlace::Behind => (room, room),
    }
}

/// Whether `inner` lies in `outer`, but for the width of a pixel.
fn is_in(inner: Rect, outer: Rect) -> bool {
    let slack = 0.5;
    inner.x0 >= outer.x0 - slack
        && inner.y0 >= outer.y0 - slack
        && inner.x1 <= outer.x1 + slack
        && inner.y1 <= outer.y1 + slack
}

/// The logo has a quarter of the seal, at each of its places, the image two fifths across or half
/// down of what that leaves, at each of its own, each as large as its part holds it and in the
/// middle of it, and the text is in the rest and nowhere else.
#[test]
fn each_thing_stands_where_it_is_asked_to() {
    let whole = Rect {
        x0: 0.0,
        y0: 0.0,
        x1: SEAL.x1 - SEAL.x0,
        y1: SEAL.y1 - SEAL.y0,
    };
    let blank = blank();
    let scale = 4.0;
    let options = RenderOptions {
        scale,
        ..RenderOptions::default()
    };
    // The margin round each part: a twentieth of the shorter side.
    let margin = whole.y1 * 0.05;
    let fills = |own: Rect, part: Rect, shape: f64| {
        assert!(is_in(own, part), "{own:?} is not in {part:?}");
        let (w, h) = (
            part.x1 - part.x0 - 2.0 * margin,
            part.y1 - part.y0 - 2.0 * margin,
        );
        let width = w.min(h * shape);
        assert!((own.x1 - own.x0 - width).abs() < 0.6, "{own:?} in {part:?}");
        let middle = |of: Rect| ((of.x0 + of.x1) / 2.0, (of.y0 + of.y1) / 2.0);
        let (is, should) = (middle(own), middle(part));
        assert!((is.0 - should.0).abs() < 0.5 && (is.1 - should.1).abs() < 0.5);
    };
    for logo_place in PLACES {
        let (logo_part, left) = shared(whole, logo_place, 0.25, 0.25);
        for image_place in PLACES {
            let what = format!("the logo {logo_place:?}, the image {image_place:?}");
            let (image_part, rest) = shared(left, image_place, 0.4, 0.5);
            let look = look(|look| {
                look.image = Some(image());
                look.image_place = image_place;
                look.logo = Some(logo());
                look.logo_place = logo_place;
            });
            let document = sealed_as(&blank, look, stated);
            let page = document.page(0).expect("the page");
            let bitmap = page.render(&options);

            let image = found(&bitmap, scale, Of::Image).expect("the image");
            fills(image, image_part, 1.5);
            // What stands behind the others may be covered by them.
            let logo = found(&bitmap, scale, Of::Logo);
            match logo_place {
                SignaturePlace::Behind => {
                    assert!(logo.is_none_or(|logo| is_in(logo, logo_part)), "{what}");
                }
                _ => fills(logo.expect("the logo"), logo_part, 1.0),
            }
            let text = found(&bitmap, scale, Of::Text).expect("the text");
            assert!(is_in(text, rest), "{what}: {text:?} is not in {rest:?}");
        }
    }
}

/// What nothing is written beside has the room to itself, and so has the text that nothing
/// stands beside.
#[test]
fn what_is_alone_has_the_whole_seal() {
    let options = RenderOptions {
        scale: 4.0,
        ..RenderOptions::default()
    };
    let height = |look: SignatureAppearance, of: Of| {
        let document = sealed(look);
        let bitmap = document.page(0).expect("the page").render(&options);
        assert_eq!(found(&bitmap, 4.0, Of::Text).is_some(), of == Of::Text);
        let own = found(&bitmap, 4.0, of).expect("it is drawn");
        own.y1 - own.y0
    };
    let whole = (SEAL.y1 - SEAL.y0) * 0.9;
    for place in PLACES {
        let alone = |ask: fn(&mut SignatureAppearance)| {
            look(|look| {
                look.lines.clear();
                look.image_place = place;
                look.logo_place = place;
                ask(look);
            })
        };
        let image = height(alone(|look| look.image = Some(image())), Of::Image);
        let logo = height(alone(|look| look.logo = Some(logo())), Of::Logo);
        assert!(
            (image - whole).abs() < 0.6 && (logo - whole).abs() < 0.6,
            "{place:?}"
        );
    }
    // Four lines at the most twelve points each: the seal is lower than that.
    let text = height(SignatureAppearance::new(), Of::Text);
    assert!(text > whole * 0.7, "{text}");
}

// ---- what is written ----------------------------------------------------------

/// The normal look of the seal of `document`, and what it draws.
#[track_caller]
fn normal(document: &Document) -> (ObjRef, String) {
    let page = document.page(0).expect("the page");
    let widget = page.annotations()[0].reference.expect("an object");
    let cos = document.cos();
    let object = cos.get(widget).expect("the widget");
    let looks = cos.resolve_key(object.as_dict().expect("it"), cos.intern(b"AP"));
    let normal = looks
        .as_dict()
        .expect("its looks")
        .get_ref(cos.intern(b"N"));
    let normal = normal.expect("a normal look");
    (normal, operators(document, normal))
}

#[track_caller]
fn operators(document: &Document, form: ObjRef) -> String {
    let drawn = document.cos().stream_decoded(form).expect("a stream");
    String::from_utf8(drawn.to_vec()).expect("operators")
}

/// The strings `operators` shows.
fn strings(operators: &str) -> Vec<&str> {
    let shown = operators
        .lines()
        .filter_map(|line| line.strip_suffix(") Tj"));
    shown.filter_map(|line| line.strip_prefix('(')).collect()
}

/// The lines are those asked for, in their order, that the request states, with what each is and
/// without.
#[test]
fn what_is_written_is_what_the_request_states() {
    use SignatureLine::{Contact, Date, Location, Name, Reason};
    let written = |lines: &[SignatureLine], labels: bool, ask: fn(&mut SigningRequest<'_>)| {
        let look = look(|look| {
            look.lines = lines.to_vec();
            look.labels = labels;
        });
        let (_, operators) = normal(&sealed_as(&blank(), look, ask));
        let written = strings(&operators).into_iter().map(str::to_owned);
        written.collect::<Vec<String>>()
    };
    let default = SignatureAppearance::default().lines;
    assert_eq!(default, [Name, Date, Reason, Location]);
    assert_eq!(
        written(&default, true, stated),
        [
            "Digitally signed by Ada Lovelace",
            "Date: 2026-12-27 10:30:00Z",
            "Reason: I agree",
            "Location: London",
        ]
    );
    let others = [Contact, Location, Name, Contact];
    let bare = [
        "ada@example.org",
        "London",
        "Ada Lovelace",
        "ada@example.org",
    ];
    assert_eq!(written(&others, false, stated), bare);
    let labelled = ["Contact: ada@example.org", "Location: London"];
    assert_eq!(written(&others[..2], true, stated), labelled);

    // What is not stated has no line, but for that this is a signature.
    let unsaid: fn(&mut SigningRequest<'_>) = |request| request.reason = Some("a\nb\tc".into());
    assert_eq!(
        written(&default, true, unsaid),
        ["Digitally signed", "Reason: a b c"]
    );
    assert_eq!(written(&default, false, unsaid), ["a b c"]);
    assert!(written(&[], true, stated).is_empty());
}

/// The sizes `operators` sets text at, in order.
fn sizes(operators: &str) -> Vec<f64> {
    let set = operators
        .lines()
        .filter_map(|line| line.strip_prefix("/Helv "));
    let size = |set: &str| set.trim_end_matches(" Tf").parse().expect("a size");
    set.map(size).collect()
}

/// A name in the place of an image is larger than what is written beside it, is there where the
/// request has one and there is no image, and never stands under the text.
#[test]
fn a_large_name_stands_where_an_image_would() {
    let named = |place: SignaturePlace| {
        look(|look| {
            look.large_name = true;
            look.image_place = place;
        })
    };
    let text = |look: SignatureAppearance| normal(&sealed(look)).1;
    let beside = text(named(SignaturePlace::Left));
    let shown = strings(&beside);
    assert_eq!(
        shown[..2],
        ["Ada", "Lovelace"],
        "broken at its space: {shown:?}"
    );
    assert_eq!(shown.len(), 2 + 4);
    let set = sizes(&beside);
    assert!(set.len() == 2 && set[0] > 1.5 * set[1], "{set:?}");
    assert_eq!(text(named(SignaturePlace::Behind)), beside);
    for place in PLACES {
        assert!(
            strings(&text(named(place))).concat().starts_with("Ada"),
            "{place:?}"
        );
        // An image has the place.
        let both = |large_name: bool| {
            let mut look = image_at(place);
            look.large_name = large_name;
            text(look)
        };
        assert_eq!(both(true), both(false));
    }
    let nobody: fn(&mut SigningRequest<'_>) = |request| request.reason = Some("Why".to_owned());
    let (_, unnamed) = normal(&sealed_as(&blank(), named(SignaturePlace::Left), nobody));
    let (_, plain) = normal(&sealed_as(&blank(), SignatureAppearance::new(), nobody));
    assert_eq!(unnamed, plain);
}

// ---- the layers ---------------------------------------------------------------

/// The layered form: the normal look draws `FRM` and nothing else, that draws `n0`, which is
/// blank, and over it `n2`, which is the look there is without the layers. It is drawn the same.
#[test]
fn a_layered_look_is_the_same_look_in_its_layers() {
    for layout in &LAYOUTS {
        let layered = look_in_layers((layout.look)());
        let document = sealed(layered);
        let plain = sealed((layout.look)());
        assert_eq!(drawn(&document).data, drawn(&plain).data, "{}", layout.name);

        let cos = document.cos();
        let within = |form: ObjRef| {
            let object = cos.get(form).expect("a form");
            let resources = object.as_dict().expect("its dictionary");
            let resources = cos.resolve_key(resources, cos.intern(b"Resources"));
            let forms = resources.as_dict().expect("its resources");
            let forms = cos.resolve_key(forms, cos.intern(b"XObject"));
            let forms = forms.as_dict().expect("the forms it draws").iter();
            let named = forms.map(|(name, form)| {
                let name = cos.name_bytes(*name).expect("a name");
                let name = String::from_utf8_lossy(&name).into_owned();
                (name, form.as_objref().expect("an object"))
            });
            let mut named: Vec<(String, ObjRef)> = named.collect();
            named.sort_unstable();
            named
        };
        let (whole, draws) = normal(&document);
        assert_eq!(draws, "q 1 0 0 1 0 0 cm /FRM Do Q\n");
        let [(name, layers)] = &within(whole)[..] else {
            panic!("one form");
        };
        assert_eq!(name, "FRM");
        assert_eq!(
            operators(&document, *layers),
            "q 1 0 0 1 0 0 cm /n0 Do Q\nq 1 0 0 1 0 0 cm /n2 Do Q\n"
        );
        let [(ground, blank), (above, own)] = &within(*layers)[..] else {
            panic!("two layers");
        };
        assert_eq!((ground.as_str(), above.as_str()), ("n0", "n2"));
        assert_eq!(operators(&document, *blank), "% DSBlank\n");
        assert_eq!(operators(&document, *own), normal(&plain).1);
    }
}

fn look_in_layers(mut look: SignatureAppearance) -> SignatureAppearance {
    look.layered = true;
    look
}

/// A seal is of the field, with the images and the layers it is made of, so a certification that
/// permits signing permits it (12.8.2.2).
#[test]
fn a_certification_that_permits_signing_permits_each_layout() {
    let signer = Unsigned;
    let mut request = SigningRequest::new(
        SigningTarget::NewInvisibleField {
            name: "Author".to_owned(),
        },
        &signer,
    );
    request.reserve = 16;
    request.certification = Some(Certification::FormFillAndSigning);
    let blank = blank();
    let certified = blank.editor().save_signed(&incremental(), &request);
    let certified = certified.expect("it is certified");
    let certified = rewritten("a page, certified", blank.cos().bytes(), certified);
    for layout in &LAYOUTS {
        for look in [(layout.look)(), look_in_layers((layout.look)())] {
            let document = sealed_as(&certified, look, stated);
            let signatures = document.signatures();
            let mut certifies = signatures.iter().filter(|of| of.certification.is_some());
            let report = certifies.next().expect("the certification");
            let report = report.modifications(&document);
            assert!(!report.is_unmodified());
            let refused: Vec<_> = report.disallowed().collect();
            assert!(refused.is_empty(), "{}: {refused:?}", layout.name);
        }
    }
}

/// A logo that is no image is refused as an image is, before anything is written.
#[test]
fn a_logo_that_is_no_image_is_refused() {
    let signer = Unsigned;
    let look = look(|look| {
        look.image = Some(image());
        look.logo = Some(SignatureImage::Jpeg(b"no picture".to_vec()));
    });
    let target = SigningTarget::NewVisibleField {
        name: "Seal".to_owned(),
        page: 0,
        rect: SEAL,
        appearance: look,
    };
    let mut editor = blank().editor();
    let untouched = editor.save(&incremental());
    let refused = editor.save_signed(&incremental(), &SigningRequest::new(target, &signer));
    assert_eq!(refused, Err(SignError::ImageUnusable));
    assert!(editor.save(&incremental()) == untouched);
}
