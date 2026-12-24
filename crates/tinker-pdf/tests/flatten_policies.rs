//! Flattening: annotations painted into what their page draws (12.5.5).

mod look_support;
mod render_support;
mod written_support;

use std::collections::BTreeSet;

use look_support::{curvy_objects, edited, pdf_file, stream_object};
use tinker_pdf::{
    Document, FlattenPolicy, FlattenUsage, Flattened, KeptAnnotation, LayerOptions, RenderOptions,
    RenderWarning, StructKid, Usage, WhyKept,
};
use tinker_pdf_cos::{Dict, DocumentEditor, Name, ObjRef, Object, WriteMode, WriteOptions};

/// The pixels of a page with its annotations drawn, at scales that put edges on the
/// lines between pixels and across them.
fn pixels(document: &Document) -> Vec<Vec<u8>> {
    let page = document.page(0).expect("the page");
    let at = |scale: f64| page.render(&RenderOptions::at_dpi(72.0 * scale)).data;
    [1.0, 1.5, 4.0].map(at).to_vec()
}

/// The resources of the one form that the content of a flattened page is given, which
/// paints its annotations.
fn painted_with(flattened: &Document) -> Dict {
    let cos = flattened.cos();
    let table = |resources: &Dict| {
        let table = cos.resolve_key(resources, cos.intern(b"XObject"));
        table.as_dict().cloned().unwrap_or_default()
    };
    let page = &tinker_pdf_cos::pages::collect(cos)[0];
    let forms = table(page.resources.as_ref().expect("the page's resources"));
    let mut forms = forms.iter().filter_map(|(_, form)| form.as_objref());
    let form = cos.get(forms.next().expect("a form")).expect("it reads");
    assert_eq!(forms.next(), None, "the page draws one form");
    let form = form.as_dict().expect("a form");
    let resources = cos.resolve_key(form, Name::RESOURCES);
    resources.as_dict().expect("its resources").clone()
}

/// The options of a render for each use of a page, with its layers as the file has them,
/// with `layer` turned one way and the other, and as the first of the document's other
/// configurations has them.
fn uses(layer: ObjRef) -> Vec<RenderOptions> {
    let usages = [
        None,
        Some(Usage::View),
        Some(Usage::Print),
        Some(Usage::Export),
    ];
    let turned = |on| LayerOptions {
        overrides: vec![(layer, on)],
        ..LayerOptions::default()
    };
    let layers = [
        LayerOptions::default(),
        turned(false),
        turned(true),
        LayerOptions {
            configuration: Some(0),
            ..LayerOptions::default()
        },
    ];
    let each = usages.into_iter().flat_map(|usage| {
        layers.iter().map(move |layers| RenderOptions {
            usage,
            layers: layers.clone(),
            ..RenderOptions::at_dpi(108.0)
        })
    });
    each.collect()
}

/// An array of a rectangle's corners.
fn rectangle(corners: [f64; 4]) -> Object {
    Object::Array(corners.map(Object::Real).to_vec())
}

/// **A page draws the same once its annotations are part of its content.** This one
/// draws with resources it inherits, one of them under a name flattening gives; its
/// `/Contents` is an array that is an object of its own; and its content ends with
/// a clip, the space scaled and a colour set outside any `q`, a save open, and a sequence
/// open whose layer is hidden. The annotation's rectangle is an object of its own that the
/// editor has moved, and a second annotation is added and flattened after the first.
#[test]
fn a_flattened_page_draws_what_it_drew() {
    const RECT: ObjRef = ObjRef { num: 7, gen: 0 };
    const LOOK: ObjRef = ObjRef { num: 10, gen: 0 };
    let file = || {
        let object = |text: &str| text.as_bytes().to_vec();
        pdf_file(&[
            object(
                "<< /Type /Catalog /Pages 2 0 R \
                 /OCProperties << /OCGs [11 0 R] /D << /OFF [11 0 R] >> >> >>",
            ),
            object(
                "<< /Type /Pages /Count 1 /Kids [3 0 R] /MediaBox [0 0 100 100] /Resources \
                 << /XObject << /TpdfFlat0 8 0 R >> /Properties << /Off 11 0 R >> >> >>",
            ),
            object("<< /Type /Page /Parent 2 0 R /Contents 4 0 R /Annots 12 0 R >>"),
            object("[5 0 R 6 0 R]"),
            stream_object(
                "",
                b"0.9 0.9 0.5 rg 0 0 100 50 re f /TpdfFlat0 Do 0 0 35 100 re W n \
                  2 0 0 2 0 0 cm 0 0 1 rg",
            ),
            stream_object("", b"q 5 5 10 10 re f /OC /Off BDC"),
            object("[10 60 50 90]"),
            stream_object(
                "/Type /XObject /Subtype /Form /BBox [0 0 100 100]",
                b"1 0 0 rg 40 40 20 20 re f",
            ),
            object("<< /Type /Annot /Subtype /Square /Rect 7 0 R /F 4 /AP << /N 10 0 R >> >>"),
            stream_object(
                "/Type /XObject /Subtype /Form /BBox [0 0 20 10]",
                b"0 0.6 0 rg 0 0 20 10 re f 1 1 1 rg 5 2.5 10 5 re f",
            ),
            object("<< /Type /OCG /Name (Off) >>"),
            object("[9 0 R]"),
        ])
    };
    let second = |editor: &DocumentEditor| {
        let mut look = Dict::new();
        look.insert(Name::N, Object::Ref(LOOK));
        let mut dict = Dict::new();
        dict.insert(Name::TYPE, Object::Name(editor.intern(b"Annot")));
        let subtype = Object::Name(editor.intern(b"Square"));
        dict.insert(editor.intern(b"Subtype"), subtype);
        dict.insert(editor.intern(b"Rect"), rectangle([55.0, 45.0, 95.0, 75.0]));
        dict.insert(editor.intern(b"AP"), Object::Dict(look));
        dict
    };
    let [kept, flattened] = [false, true].map(|flattens| {
        edited("a page of two annotations", file(), |editor| {
            editor.put(RECT, rectangle([20.0, 60.0, 60.0, 80.0]));
            if flattens {
                assert_eq!(editor.flatten_annotations(0), Some(1), "the first");
            }
            let annotation = second(editor);
            editor.add_annotation(0, annotation).expect("it is added");
            if flattens {
                assert_eq!(editor.flatten_annotations(0), Some(1), "the second");
            }
        })
    });
    let count = |document: &Document| document.page(0).expect("the page").annotations().len();
    assert_eq!((count(&kept), count(&flattened)), (2, 0));
    assert!(pixels(&kept) == pixels(&flattened), "the pixels differ");
}

/// **A flattened annotation is still painted in its blend mode** (ISO 32000-2
/// 12.5.5), as the group its form's `/Group` makes it, or the one a form without one
/// is. Annotations share an appearance that paints past its box and over itself, at
/// rectangles that lie over one another, fitted as they are and turned and scaled: two
/// in one mode, one in another, and after them one with none and one with `Normal`'s
/// other name. Those two are painted an object at a time where the group is neither
/// isolated nor a knockout group, which it comes to but for how it rounds.
#[test]
fn a_flattened_annotation_keeps_its_blend_mode() {
    const ANNOTATIONS: [(&str, &str); 5] = [
        ("10 10 50 30", "/BM /Multiply"),
        ("30.3 20.7 88.1 61.9", "/BM /Screen"),
        ("5 40 45 90", "/BM /Multiply"),
        ("60 5 95 45", ""),
        ("40 50 70 95", "/BM /Compatible"),
    ];
    // The form's group, how many of the annotations are on the page, how many forms
    // they are painted by, and how many levels of a colour rounding may make.
    let kinds = [
        ("", 5, 2, 0),
        ("/Group << /S /Transparency >>", 3, 1, 0),
        ("/Group << /S /Transparency >>", 5, 1, 2),
        ("/Group << /S /Transparency /I true >>", 5, 1, 0),
        ("/Group << /S /Transparency /K true >>", 5, 1, 0),
    ];
    for (group, count, forms, levels) in kinds {
        for matrix in ["", "/Matrix [0 2 -2 0 3 1]"] {
            let what = format!("{group} {matrix}");
            let annotations = &ANNOTATIONS[..count];
            let annots: Vec<_> = (0..count).map(|at| format!("{} 0 R", 6 + at)).collect();
            let mut objects = vec![
                b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
                b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
                format!(
                    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Resources << >> \
                     /Contents 4 0 R /Annots [{}] >>",
                    annots.join(" ")
                )
                .into_bytes(),
                stream_object(
                    "",
                    b"0.4 0.8 0.6 rg 0 0 100 55 re f 0.9 0.7 0.2 rg 35 0 30 100 re f",
                ),
                stream_object(
                    &format!(
                        "/Type /XObject /Subtype /Form /BBox [4 2 44 22] {group} {matrix} \
                         /Resources << /ExtGState << /GS << /BM /Multiply /ca 0.5 >> >> >>"
                    ),
                    b"0.6 0.4 0.8 rg -30 -30 60 200 re f /GS gs 0.2 1 0.4 rg 20 -30 200 200 re f",
                ),
            ];
            objects.extend(annotations.iter().map(|(rect, mode)| {
                format!(
                    "<< /Type /Annot /Subtype /Square /Rect [{rect}] {mode} /AP << /N 5 0 R >> >>"
                )
                .into_bytes()
            }));
            let file = pdf_file(&objects);
            let kept = Document::open(file.clone()).expect("it opens");
            let flattened = edited(&what, file, |editor| {
                assert_eq!(editor.flatten_annotations(0), Some(count), "{what}");
            });
            for (kept, flattened) in pixels(&kept).iter().zip(pixels(&flattened)) {
                let differ = kept.iter().zip(&flattened).map(|(a, b)| a.abs_diff(*b));
                assert!(differ.max() <= Some(levels), "{what}: the pixels");
            }

            // One graphics state a mode, and one name for what paints several, which is
            // one copy at most of the form.
            let (cos, resources) = (flattened.cos(), painted_with(&flattened));
            let table = |category: &[u8]| {
                let table = cos.resolve_key(&resources, cos.intern(category));
                table.as_dict().cloned().expect("its table")
            };
            assert_eq!(table(b"ExtGState").len(), 2, "{what}");
            let table = table(b"XObject");
            let drawn: BTreeSet<_> = table.iter().filter_map(|(_, r)| r.as_objref()).collect();
            assert_eq!((table.len(), drawn.len()), (forms, forms), "{what}");
        }
    }
}

/// **What is flattened is what is drawn**, of an appearance a file says less of than the
/// tables ask, or more: a stream that does not say it is a form, a form without a box or
/// without resources, the one state there is where no `/AS` chooses, a matrix with a
/// number too many; and what nothing is drawn of is not painted. What the page then draws
/// with says all a form is asked to.
#[test]
fn an_appearance_is_flattened_as_it_is_drawn() {
    let one = "<< /N 5 0 R >>";
    let boxed = "/Subtype /Form /Resources << >> /BBox [0 0 40 20]";
    // What each is painted by: its own object, a copy that says the rest, or nothing.
    let (own, copy) = (Some(true), Some(false));
    for (appearance, form, painted) in [
        (one, "/Subtype /Form", copy),
        (one, "/Subtype /Form /Matrix [1.5 1 -1 1.5 30.5 -20]", copy),
        (one, "/BBox [0 0 40 20] /Resources << >>", copy),
        (one, "/Subtype /Form /BBox [0 0 40 20]", copy),
        (one, "/Subtype /Image /Matrix [1 0 0 1 20 30]", copy),
        ("<< /N << /On 5 0 R >> >>", boxed, own),
        ("<< /N << /On 5 0 R /Off 5 0 R >> >>", boxed, None),
        (one, &format!("{boxed} /Matrix [0 1 -1 0 0 0 9]"), copy),
        (one, &format!("{boxed} /Matrix [0 1 -1 0 0 0]"), own),
        (one, "/Subtype /Form /BBox [0 0 40 0]", None),
        (one, &format!("{boxed} /Matrix [1 0 0 0 0 0]"), None),
        (one, "/Subtype /Form /Matrix [1 0 0 0 0 0]", None),
    ] {
        let what = format!("{appearance} {form}");
        let object = |text: String| text.into_bytes();
        let file = pdf_file(&[
            object("<< /Type /Catalog /Pages 2 0 R >>".into()),
            object("<< /Type /Pages /Count 1 /Kids [3 0 R] >>".into()),
            object(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Resources << >> \
                 /Contents 4 0 R /Annots [6 0 R] >>"
                    .into(),
            ),
            stream_object("", b"0.9 g 0 0 100 50 re f"),
            stream_object(
                &format!("/Type /XObject {form}"),
                b"0 0 1 rg -9 0 60 20 re f 1 0 0 rg 0 0 10 5 re f",
            ),
            object(format!(
                "<< /Type /Annot /Subtype /Square /Rect [40 10 80 70] /AP {appearance} >>"
            )),
        ]);
        let kept = Document::open(file.clone()).expect("it opens");
        let flattened = edited(&what, file, |editor| {
            let count = usize::from(painted.is_some());
            assert_eq!(editor.flatten_annotations(0), Some(count), "{what}");
        });
        let kept = pixels(&kept);
        assert!(kept == pixels(&flattened), "{what}: the pixels differ");
        let bare = kept[0].chunks_exact(3).all(|pixel| pixel[0] == pixel[2]);
        assert_eq!(bare, painted.is_none(), "{what}: what is drawn");
        if let Some(own) = painted {
            let (cos, resources) = (flattened.cos(), painted_with(&flattened));
            let drawn = cos.resolve_key(&resources, cos.intern(b"XObject"));
            let mut drawn = drawn.as_dict().expect("its forms").iter();
            let form = drawn.next().and_then(|(_, form)| form.as_objref());
            assert_eq!(form.map(|form| form.num == 5), Some(own), "{what}");
        }
    }
}

/// An annotation of [`every_kind`]: its `/NM`, `/Subtype` and `/F`, what else its
/// dictionary has, where it is, and whether it has a picture of its colour.
type Kind = (
    &'static str,
    &'static str,
    u32,
    &'static str,
    [u32; 4],
    bool,
);

/// One annotation, or one and another that lies over it, for whatever a flattening asks
/// of one.
const KINDS: &[Kind] = &[
    ("both", "Square", 4, "", [5, 100, 20, 115], true),
    ("screen", "Square", 0, "", [30, 100, 50, 115], true),
    ("print", "Square", 36, "", [56, 100, 70, 115], true),
    ("hidden", "Square", 6, "", [80, 100, 95, 115], true),
    ("nowhere", "Square", 32, "", [100, 100, 115, 115], true),
    // `Invisible` says something of a subtype that the standard does not have.
    ("strange", "Sparkle", 5, "", [5, 80, 20, 95], true),
    ("known", "Square", 5, "", [30, 80, 45, 96], true),
    ("sparkle", "Sparkle", 4, "", [55, 80, 70, 95], true),
    // It stands upright about its upper left corner on a page that is turned.
    ("upright", "Square", 20, "", [80, 85, 110, 95], true),
    ("layer", "Square", 0, "/OC 6 0 R", [5, 60, 20, 75], true),
    ("link", "Link", 4, "", [30, 60, 45, 75], true),
    ("bare", "Square", 4, "", [55, 60, 70, 75], false),
    ("under", "Square", 4, "", [80, 40, 100, 60], true),
    (
        "text",
        "Widget",
        4,
        "/T (text) /FT /Tx",
        [5, 40, 20, 55],
        true,
    ),
    (
        "shown",
        "Widget",
        0,
        "/T (shown) /FT /Tx",
        [30, 40, 45, 55],
        true,
    ),
    (
        "box",
        "Widget",
        4,
        "/T (box) /FT /Btn /AS /Off /AP << /N << /On 5 0 R >> >>",
        [55, 40, 70, 55],
        false,
    ),
    (
        "signed",
        "Widget",
        4,
        "/T (signed) /FT /Sig",
        [76, 35, 96, 55],
        true,
    ),
    ("over", "Stamp", 4, "", [85, 30, 105, 50], true),
    // One that shares an edge with it; one that only a print has over one that only a
    // screen shows; and one over that, beside others. A shared edge is an even number of
    // points, where one of the pixels' is too: those of an edge that cuts them are
    // blended in the order that the two are drawn in.
    ("beside", "Stamp", 4, "", [60, 25, 76, 45], true),
    ("apart", "Square", 36, "", [35, 104, 45, 110], true),
    ("above", "Square", 4, "", [40, 96, 56, 104], true),
];

/// A page of [`KINDS`], which is shown turned, as `entries` have it.
fn every_kind(entries: &str) -> Vec<u8> {
    let numbers = |numbers: Vec<usize>| {
        let numbers = numbers.iter().map(|num| format!("{num} 0 R"));
        numbers.collect::<Vec<_>>().join(" ")
    };
    // An annotation, and its picture after it.
    let all = |of: fn(&Kind) -> bool| {
        let each = KINDS.iter().enumerate().filter(|(_, kind)| of(kind));
        numbers(each.map(|(at, _)| 7 + 2 * at).collect())
    };
    let mut objects = vec![
        format!(
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [{}] /SigFlags 1 >> \
             /OCProperties << /OCGs [6 0 R] /D << /Order [6 0 R] >> \
             /Configs [<< /Name (Other) /BaseState /OFF >>] >> >>",
            all(|(_, subtype, ..)| *subtype == "Widget")
        )
        .into_bytes(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] /Rotate 90 >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 120 120] /Resources << >> \
             /Contents 4 0 R /Annots [{}] {entries} >>",
            all(|_| true)
        )
        .into_bytes(),
        stream_object("", b"0.8 0.9 0.7 rg 0 0 120 65 re f"),
        stream_object(
            "/Type /XObject /Subtype /Form /BBox [0 0 9 9]",
            b"0 0 9 9 re f",
        ),
        b"<< /Type /OCG /Name (Layer) >>".to_vec(),
    ];
    for (at, (name, subtype, flags, more, rect, drawn)) in KINDS.iter().enumerate() {
        let [x0, y0, x1, y1] = rect;
        let look = if *drawn {
            format!("/AP << /N {} 0 R >>", 8 + 2 * at)
        } else {
            String::new()
        };
        objects.push(
            format!(
                "<< /Type /Annot /Subtype /{subtype} /NM ({name}) /F {flags} \
                 /Rect [{x0} {y0} {x1} {y1}] {more} {look} >>"
            )
            .into_bytes(),
        );
        let (red, blue) = (at % 5, at / 5);
        objects.push(stream_object(
            &format!(
                "/Type /XObject /Subtype /Form /BBox [0 0 {} {}] \
                 /Resources << /ExtGState << /Half << /ca 0.5 >> >> >>",
                x1 - x0,
                y1 - y0
            ),
            format!(
                "{} 0.1 {} rg 0 0 90 90 re f /Half gs 1 1 0 rg 2 2 5 90 re f",
                red as f64 / 5.0,
                blue as f64 / 5.0
            )
            .as_bytes(),
        ));
    }
    pdf_file(&objects)
}

/// What a flattening by `policy` leaves of [`KINDS`], by what its flags and what is said
/// of it there make of each (12.5.3 Table 165): which stay, and why where it was asked for.
fn left_by(policy: FlattenPolicy) -> Vec<(&'static str, Option<WhyKept>)> {
    let mut left = Vec::new();
    let mut standing: Vec<([u32; 4], [bool; 2])> = Vec::new();
    for (name, subtype, flags, _, rect, drawn) in KINDS {
        let hidden = flags & 2 != 0 || flags & 1 != 0 && *subtype == "Sparkle";
        // On a screen, and in a print.
        let seen = [!hidden && flags & 32 == 0, !hidden && flags & 4 != 0];
        let is_asked = match *subtype {
            "Widget" => policy.widgets,
            _ => policy.others,
        };
        let is_used = match policy.usage {
            FlattenUsage::All => seen != [false; 2],
            FlattenUsage::Screen => seen[0],
            FlattenUsage::Print => seen[1],
        };
        let is_over = standing.iter().any(|(under, by)| {
            let [x0, y0, x1, y1] = rect;
            let apart = under[2] <= *x0 || *x1 <= under[0] || under[3] <= *y0 || *y1 <= under[1];
            !apart && (seen[0] && by[0] || seen[1] && by[1])
        });
        let stays = if !is_asked {
            Some(None)
        } else if !is_used {
            let unseen = policy.usage == FlattenUsage::All;
            Some(unseen.then_some(WhyKept::Unseen))
        } else {
            let why = match *name {
                "signed" => Some(WhyKept::Signature),
                "link" => Some(WhyKept::Link),
                "bare" => Some(WhyKept::NoAppearance),
                "box" => None,
                _ => (is_over && !policy.covering).then_some(WhyKept::Covers),
            };
            why.map(Some)
        };
        if let Some(why) = stays {
            left.push((*name, why));
            if *drawn && seen != [false; 2] {
                standing.push((*rect, seen));
            }
        }
    }
    left
}

/// **What a flattening leaves is what its policy and the flags leave, and the page draws
/// what it drew**: on a screen, in a print and for an export, with its layer on and off and
/// in a configuration that has every group off, in the colour space of its own group too.
/// The annotations of one use go and the others
/// stay, the widgets and the rest go apart from each other, a signature stays signed and a
/// link is there to be followed whatever is asked; and so does one that lies over one that
/// stays where both are seen.
#[test]
fn each_policy_keeps_its_survivors() {
    let layer = ObjRef { num: 6, gen: 0 };
    let blends = "/Group << /S /Transparency /CS /DeviceCMYK >>";
    let mut seen = BTreeSet::new();
    for entries in ["", blends] {
        let file = every_kind(entries);
        let kept = Document::open(file.clone()).expect("it opens");
        let draw = |document: &Document, options: &RenderOptions| {
            document.page(0).expect("the page").render(options).data
        };
        let uses = uses(layer);
        let before: Vec<_> = uses.iter().map(|options| draw(&kept, options)).collect();
        seen.extend(before.iter().cloned());
        for usage in [FlattenUsage::All, FlattenUsage::Print, FlattenUsage::Screen] {
            for (widgets, others) in [(true, true), (true, false), (false, true), (false, false)] {
                let policy = FlattenPolicy {
                    usage,
                    widgets,
                    others,
                    ..FlattenPolicy::default()
                };
                let what = format!("{entries} {policy:?}");
                let mut done = Flattened::default();
                let flattened = edited(&what, file.clone(), |editor| {
                    done = editor.flatten(&[0], policy).expect("there is a page");
                });
                let left = left_by(policy);
                let page = flattened.page(0).expect("the page");
                let stay = page.annotations();
                let stay = stay.iter().map(|stays| stays.unique_name.as_deref());
                let names = left.iter().map(|(name, _)| Some(*name));
                assert!(stay.eq(names), "{what}: {left:?}");
                let kept_for = left.iter().enumerate().filter_map(|(index, (_, why))| {
                    let why = (*why)?;
                    Some(KeptAnnotation {
                        page: 0,
                        index,
                        why,
                    })
                });
                assert_eq!(done.kept, kept_for.collect::<Vec<_>>(), "{what}");
                assert_eq!(done.painted, KINDS.len() - left.len(), "{what}");
                assert_eq!(done.taken, 0, "{what}");

                let fields = flattened.form_fields();
                let fields = fields.iter().map(|field| field.name.as_str());
                let widgets = left.iter().filter_map(|(name, _)| {
                    let mut kinds = KINDS.iter();
                    let is_one = kinds.any(|kind| kind.0 == *name && kind.1 == "Widget");
                    is_one.then_some(*name)
                });
                assert!(fields.eq(widgets), "{what}: the fields");

                for (options, before) in uses.iter().zip(&before) {
                    let (usage, layers) = (options.usage, &options.layers);
                    assert!(
                        draw(&flattened, options) == *before,
                        "{what}: {usage:?}, {layers:?}"
                    );
                }
            }
        }
    }
    // A screen and a print, each with the layer and without it, in either space.
    assert_eq!(seen.len(), 6, "a print has nothing in the layer");
}

/// **One that lies over one that stays is flattened where that is asked for**, and is
/// under it then. What is left is what else there is to leave.
#[test]
fn what_lies_over_a_survivor_goes_when_it_is_asked_to() {
    let policy = FlattenPolicy {
        covering: true,
        ..FlattenPolicy::default()
    };
    let file = every_kind("");
    let kept = Document::open(file.clone()).expect("it opens");
    let mut done = Flattened::default();
    let flattened = edited("covering", file, |editor| {
        done = editor.flatten(&[0], policy).expect("there is a page");
    });
    assert_eq!(done.painted, KINDS.len() - left_by(policy).len());
    assert!(done.kept.iter().all(|kept| kept.why != WhyKept::Covers));
    // Two points of the stamp, the second of the field under it too, on a page that is
    // turned a quarter to the right.
    let pixels = |document: &Document| {
        let page = document.page(0).expect("the page");
        let drawn = page.render(&RenderOptions::at_dpi(72.0));
        [32, 48].map(|x| {
            let at = 92 * drawn.stride + x * drawn.components();
            drawn.data[at..at + 3].to_vec()
        })
    };
    let (before, after) = (pixels(&kept), pixels(&flattened));
    assert_eq!(before[0], after[0], "beside the field");
    assert_ne!(before[1], after[1], "the field is over the stamp now");
}

/// **With an annotation goes what is there only for it**: its window, and what replies to
/// it, with its windows, whatever the `/F` and the look of a reply are: it is shown in the
/// thread it is in and not by itself (Table 170). A subordinate of its group is seen, and
/// is painted for itself or stays, answering nothing. A save that collects garbage has
/// nothing of what went.
#[test]
fn what_is_only_there_for_an_annotation_goes_with_it() {
    let object = |text: &str| text.as_bytes().to_vec();
    let file = pdf_file(&[
        object("<< /Type /Catalog /Pages 2 0 R >>"),
        object("<< /Type /Pages /Count 1 /Kids [3 0 R] >>"),
        object(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Resources << >>              /Annots [5 0 R 6 0 R 7 0 R 8 0 R 9 0 R 10 0 R] >>",
        ),
        stream_object(
            "/Type /XObject /Subtype /Form /BBox [0 0 20 20] /Resources << >>",
            b"1 0.5 0 rg 0 0 20 20 re f",
        ),
        object(
            "<< /Type /Annot /Subtype /Text /NM (note) /Contents (A question) /F 4              /Rect [10 10 30 30] /Popup 6 0 R /AP << /N 4 0 R >> >>",
        ),
        object("<< /Type /Annot /Subtype /Popup /NM (window) /Rect [40 10 90 50] /Parent 5 0 R >>"),
        object(
            "<< /Type /Annot /Subtype /Text /NM (answer) /Contents (Hidden by its flags) /F 30              /Rect [10 10 30 30] /IRT 5 0 R /Popup 8 0 R /AP << /N 4 0 R >> >>",
        ),
        object("<< /Type /Annot /Subtype /Popup /NM (its) /Rect [40 50 90 90] /Parent 7 0 R >>"),
        object(
            "<< /Type /Annot /Subtype /Text /NM (looks) /Contents (With a look) /F 0              /Rect [10 60 30 80] /IRT 7 0 R /RT /R /AP << /N 4 0 R >> >>",
        ),
        object(
            "<< /Type /Annot /Subtype /Square /NM (grouped) /F 0 /Rect [60 60 80 80]              /IRT 5 0 R /RT /Group >>",
        ),
    ]);
    // The square of the group is part of it and is seen, though nothing says how.
    for (usage, painted, taken, left) in [
        (FlattenUsage::All, 1, 4, &["grouped"][..]),
        (FlattenUsage::Print, 1, 4, &["grouped"]),
        (FlattenUsage::Screen, 1, 4, &["grouped"]),
    ] {
        let policy = FlattenPolicy {
            usage,
            ..FlattenPolicy::default()
        };
        let what = format!("{usage:?}");
        let document = Document::open(file.clone()).expect("it opens");
        let mut editor = document.editor();
        let done = editor.flatten(&[0], policy).expect("there is a page");
        assert_eq!((done.painted, done.taken), (painted, taken), "{what}");
        for mode in [WriteMode::Rewrite, WriteMode::Incremental] {
            let saved = editor.save(&WriteOptions {
                mode,
                garbage_collect: mode == WriteMode::Rewrite,
                ..WriteOptions::default()
            });
            let flattened = written_support::rewritten(&what, &file[..], &saved);
            let page = flattened.page(0).expect("the page");
            let stay = page.annotations();
            let names = stay.iter().map(|stays| stays.unique_name.as_deref());
            assert!(names.eq(left.iter().map(|name| Some(*name))), "{what}");
            for stays in &stay {
                let ties = (stays.in_reply_to, stays.popup);
                assert_eq!(ties, (None, None), "{what}: {:?}", stays.unique_name);
            }
            if mode == WriteMode::Rewrite {
                let says = |text: &[u8]| {
                    let cos = flattened.cos();
                    let mut objects = 0..=cos.max_object_number();
                    objects.any(|num| {
                        let object = cos.get(ObjRef { num, gen: 0 }).ok();
                        let dict = object.as_deref().and_then(Object::as_dict);
                        let said = dict.and_then(|dict| dict.get_string(cos.intern(b"Contents")));
                        said.is_some_and(|said| said.bytes == text)
                    })
                };
                let said = [&b"A question"[..], b"Hidden by its flags", b"With a look"];
                assert!(!said.into_iter().any(says), "{what}");
            }
            let draw = |document: &Document| {
                let page = document.page(0).expect("the page");
                let options = |usage| RenderOptions {
                    usage,
                    ..RenderOptions::at_dpi(108.0)
                };
                [None, Some(Usage::Print)].map(|usage| page.render(&options(usage)).data)
            };
            assert!(draw(&document) == draw(&flattened), "{what}: the pixels");
        }
    }
}

/// **What only a screen shows, or only a print has, is in a layer that says so**, which is
/// made once for the document: every configuration has it as it is, no reader's user is
/// shown it, and a render that is told to turn it says that it is locked.
#[test]
fn a_layer_says_where_what_is_flattened_is_seen() {
    let policy = |usage| FlattenPolicy {
        usage,
        ..FlattenPolicy::default()
    };
    let flattened = edited("a use at a time", every_kind(""), |editor| {
        for usage in [FlattenUsage::Print, FlattenUsage::Screen, FlattenUsage::All] {
            editor
                .flatten(&[0], policy(usage))
                .expect("there is a page");
        }
    });
    let layers = flattened.layers();
    let names: Vec<_> = layers
        .iter()
        .map(|layer| (layer.name.as_str(), layer.visible))
        .collect();
    let expected = [
        ("Layer", true),
        ("Print only", false),
        ("Screen only", true),
    ];
    assert_eq!(names, expected);
    for configuration in [None, Some(0)] {
        let tree = format!("{:?}", flattened.layer_tree(configuration));
        assert!(!tree.contains("only"), "{tree}");
    }
    let page = flattened.page(0).expect("the page");
    let draw = |overrides: Vec<_>| {
        page.render(&RenderOptions {
            layers: LayerOptions {
                overrides,
                ..LayerOptions::default()
            },
            ..RenderOptions::at_dpi(72.0)
        })
    };
    let as_it_is = draw(Vec::new());
    for layer in &layers[1..] {
        let turned = draw(vec![(layer.reference, !layer.visible)]);
        assert!(turned.data == as_it_is.data, "{}", layer.name);
        let locked = |warning: &RenderWarning| matches!(warning, RenderWarning::LockedLayer { .. });
        assert!(turned.warnings.iter().any(locked), "{:?}", turned.warnings);
    }
}

/// The structure of `document` in short: each element's type with what it has in brackets,
/// which is a sequence of the page's, `#n`, one of a form's, `+n`, and one of an
/// annotation's own look, `~n`; an object, `@`; and elements.
fn structure(document: &Document) -> String {
    fn all(kids: &[StructKid]) -> String {
        let kids = kids.iter().map(|kid| match kid {
            StructKid::Element(element) => {
                let words = element.alt.iter().map(|words| format!(" {words:?}"));
                let words: String = words.collect();
                format!("{}{words}({})", element.standard_type, all(&element.kids))
            }
            StructKid::Content {
                stream: None, mcid, ..
            } => format!("#{mcid}"),
            StructKid::Content {
                stream_owner: None,
                mcid,
                ..
            } => format!("+{mcid}"),
            StructKid::Content { mcid, .. } => format!("~{mcid}"),
            StructKid::Object(_) => "@".to_owned(),
        });
        kids.collect::<Vec<_>>().join(" ")
    }
    all(&document.structure().expect("a structure tree").kids)
}

/// **What is flattened in a tagged document is in its structure where the annotation was**
/// (14.7.4.2), and is read there: the text of a field and of a free text annotation, and
/// the text that a look had marked for itself. A field's element says what it was
/// (14.8.5.6), a drawing is a figure with the words of its annotation, what is there for
/// the printer alone is no part of the document, and the page is what it was.
#[test]
fn a_tagged_page_is_flattened_into_its_structure() {
    let object = |text: &str| text.as_bytes().to_vec();
    let mut objects = vec![
        object(
            "<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 7 0 R /MarkInfo << /Marked true >> \
             /AcroForm << /Fields [21 0 R 22 0 R 23 0 R] >> >>",
        ),
        object("<< /Type /Pages /Count 1 /Kids [3 0 R] >>"),
        object(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /StructParents 0 \
             /Resources << /Font << /Cv 4 0 R >> >> /Contents 8 0 R /Tabs /S \
             /Annots [20 0 R 21 0 R 22 0 R 23 0 R 24 0 R 25 0 R 26 0 R 27 0 R 28 0 R] >>",
        ),
    ];
    objects.extend(curvy_objects());
    objects.extend([
        object(
            "<< /Type /StructTreeRoot /K 9 0 R /ParentTree << /Nums [0 [10 0 R 10 0 R 17 0 R] \
             1 11 0 R 2 12 0 R 3 13 0 R 4 14 0 R 5 15 0 R 6 16 0 R 7 17 0 R 8 18 0 R \
             9 [19 0 R]] >> >>",
        ),
        stream_object(
            "",
            b"/P << /MCID 0 >> BDC BT /Cv 8 Tf 10 80 Td (Marked) Tj ET EMC \
              /P << /MCID 1 >> BDC BT /Cv 8 Tf 60 80 Td (text) Tj ET EMC \
              /Link << /MCID 2 >> BDC BT /Cv 8 Tf 10 20 Td (Home) Tj ET EMC",
        ),
        object(
            "<< /S /Document /P 7 0 R /K [10 0 R 12 0 R 13 0 R 14 0 R 15 0 R 16 0 R 17 0 R \
             18 0 R] >>",
        ),
    ]);
    // The elements, 10 to 19, by the entries each has beside its parent and its page.
    for (parent, entries) in [
        (9, "/S /P /K [0 11 0 R 1]"),
        (10, "/S /Annot /K @20"),
        (9, "/S /Form /K @21"),
        (9, "/S /Form /K @22"),
        (9, "/S /Form /K @23"),
        (9, "/S /Annot /K @24"),
        (9, "/S /Annot /K @25"),
        (9, "/S /Link /K [2 @26]"),
        (9, "/S /Annot /K [@27 19 0 R]"),
        (
            18,
            "/S /P /K << /Type /MCR /Stm 35 0 R /StmOwn 27 0 R /MCID 0 >>",
        ),
    ] {
        let mut entries = entries.to_owned();
        if let Some((before, rest)) = entries.split_once('@') {
            let (num, after) = rest.split_at(2);
            entries = format!("{before}<< /Type /OBJR /Obj {num} 0 R >>{after}");
        }
        objects.push(object(&format!(
            "<< /Type /StructElem /P {parent} 0 R /Pg 3 0 R {entries} >>"
        )));
    }
    // The annotations, 20 to 28.
    for (at, entries) in [
        "/Subtype /Highlight /Rect [10 78 90 90] /Contents (Look) /AP << /N 29 0 R >>",
        "/Subtype /Widget /Rect [10 60 50 72] /T (name) /FT /Tx /TU (Your name) \
         /AP << /N 30 0 R >>",
        "/Subtype /Widget /Rect [60 60 70 72] /T (one) /FT /Btn /TU (The one) /AS /On \
         /AP << /N << /On 31 0 R >> >>",
        "/Subtype /Widget /Rect [80 60 90 72] /T (other) /FT /Btn /AS /Off \
         /AP << /N << /On 31 0 R >> >>",
        "/Subtype /Square /Rect [100 60 130 72] /Contents (A frame) /AP << /N 32 0 R >>",
        "/Subtype /FreeText /Rect [140 60 180 72] /Contents (Said) /DA (/Cv 8 Tf) \
         /AP << /N 33 0 R >>",
        "/Subtype /Link /Rect [10 18 50 30] /Contents (Home) /Dest [3 0 R /Fit]",
        "/Subtype /Stamp /Rect [60 18 100 30] /AP << /N 35 0 R >>",
        "/Subtype /PrinterMark /Rect [150 2 190 14] /AP << /N 34 0 R >>",
    ]
    .into_iter()
    .enumerate()
    {
        let key = match at {
            8 => String::new(),
            _ => format!("/StructParent {}", at + 1),
        };
        objects.push(object(&format!("<< /Type /Annot /F 4 {key} {entries} >>")));
    }
    // What they look like, 29 to 35.
    let text = |text: &str| format!("BT /Cv 8 Tf 2 2 Td ({text}) Tj ET");
    for (more, content) in [
        ("", "1 1 0 rg 0 0 80 3 re f".to_owned()),
        ("", text("Ada")),
        ("", "0 0 1 rg 2 2 6 6 re f".to_owned()),
        ("", "1 0 0 RG 1 1 28 10 re S".to_owned()),
        ("", text("Said")),
        ("", text("Cut")),
        (
            "/StructParents 9",
            format!("/P << /MCID 0 >> BDC {} EMC", text("Paid")),
        ),
    ] {
        let form = "/Type /XObject /Subtype /Form /BBox [0 0 80 12] \
                    /Resources << /Font << /Cv 4 0 R >> >>";
        // Each as wide as its rectangle.
        let form = match content.as_bytes().first() {
            Some(b'0') => form.replace("80 12", "10 12"),
            Some(b'1') if content.contains("RG") => form.replace("80 12", "30 12"),
            Some(b'1') => form.to_owned(),
            _ => form.replace("80 12", "40 12"),
        };
        objects.push(stream_object(&format!("{form} {more}"), content.as_bytes()));
    }
    let file = pdf_file(&objects);
    let read = |document: &Document| {
        let text = document.page(0).expect("the page").structured_text();
        let text = text.expect("a structure tree");
        let said = text.nodes.iter().filter(|node| !node.text.is_empty());
        let said = said.map(|node| (node.standard_type.clone(), node.text.clone()));
        let said: Vec<_> = said.collect();
        assert_eq!(
            (text.orphans, text.unmarked),
            (0, 0),
            "all is in an element"
        );
        assert!(text.warnings.is_empty(), "{:?}", text.warnings);
        said
    };
    let kept = Document::open(file.clone()).expect("it opens");
    let of = |said: &[(&str, &str)]| -> Vec<(String, String)> {
        let said = said.iter();
        said.map(|(kind, text)| (kind.to_string(), text.to_string()))
            .collect()
    };
    assert_eq!(
        structure(&kept),
        "Document(P(#0 Annot(@) #1) Form(@) Form(@) Form(@) Annot(@) Annot(@) Link(#2 @) \
         Annot(@ P(~0)))"
    );
    let own = [
        ("P", "Marked"),
        ("P", "text"),
        ("Link", "Home"),
        ("P", "Paid"),
    ];
    assert_eq!(read(&kept), of(&own));

    let mut done = Flattened::default();
    let flattened = edited("a tagged page", file, |editor| {
        let flattened = editor.flatten(&[0], FlattenPolicy::default());
        done = flattened.expect("there is a page");
    });
    assert_eq!((done.painted, done.kept.len()), (8, 1), "all but the link");
    assert_eq!(
        structure(&flattened),
        "Document(P(#0 Figure \"Look\"(+0) #1) Form(+1) Form(+2) Form() Figure \"A frame\"(+3) \
         Span(+4) Link(#2 @) Span(P(+0)))"
    );
    let all = [
        ("P", "Marked"),
        ("P", "text"),
        ("Form", "Ada"),
        ("Span", "Said"),
        ("Link", "Home"),
        ("P", "Paid"),
    ];
    assert_eq!(read(&flattened), of(&all));

    // What each of the fields says it was.
    let cos = flattened.cos();
    let said = |num: u32| {
        let element = cos.get(ObjRef { num, gen: 0 }).expect("the element");
        let element = element.as_dict().expect("an element");
        let own = cos.resolve_key(element, cos.intern(b"A"));
        let own = own.as_array().expect("its attributes")[0].clone();
        let own = own.as_dict().expect("of a field").clone();
        let name = |key: &[u8]| {
            let name = own.get_name(cos.intern(key));
            let name = name.and_then(|name| cos.name_bytes(name));
            name.map(|name| String::from_utf8_lossy(&name).into_owned())
        };
        let words = own.get_string(cos.intern(b"Desc"));
        let words = words.map(|words| String::from_utf8_lossy(&words.bytes).into_owned());
        [name(b"O"), name(b"Role"), name(b"checked"), words]
    };
    let field = |role: &str, checked: Option<&str>, words: Option<&str>| {
        [Some("PrintField"), Some(role), checked, words].map(|said| said.map(str::to_owned))
    };
    assert_eq!(said(12), field("tv", None, Some("Your name")));
    assert_eq!(said(13), field("cb", Some("on"), Some("The one")));
    assert_eq!(said(14), field("cb", Some("off"), None));
    assert!(
        pixels(&kept) == pixels(&flattened),
        "the page is what it was"
    );
    assert!(flattened.form_fields().is_empty());
}

/// **A flattening of nothing changes nothing**: one of a page there is not, one that is
/// for no annotation of its page, and one that leaves all of them.
#[test]
fn a_flattening_that_paints_nothing_leaves_the_document_as_it_is() {
    let document = Document::open(every_kind("")).expect("it opens");
    let mut editor = document.editor();
    let none = FlattenPolicy {
        widgets: false,
        others: false,
        ..FlattenPolicy::default()
    };
    assert_eq!(editor.flatten(&[0, 1], FlattenPolicy::default()), None);
    assert_eq!(
        editor.flatten(&[], FlattenPolicy::default()),
        Some(Flattened::default())
    );
    assert_eq!(editor.flatten(&[0], none), Some(Flattened::default()));
    assert!(!editor.is_dirty());
    editor
        .flatten(&[0, 0], FlattenPolicy::default())
        .expect("there is a page");
    let once = editor.changed_numbers();
    let again = editor
        .flatten(&[0], FlattenPolicy::default())
        .expect("there is a page");
    assert_eq!((again.painted, again.taken), (0, 0));
    assert_eq!(editor.changed_numbers(), once);
}

/// **What says how an annotation is drawn may be an object of its own** (7.3.10), and it
/// is flattened by what that says: the state it is in, the corners of its `/Rect` and of
/// its form's `/BBox`, and the flag that hides the second of the two there are.
#[test]
fn an_annotation_is_flattened_as_objects_of_their_own_describe_it() {
    let object = |text: &str| text.as_bytes().to_vec();
    let form = |colour: &str| {
        stream_object(
            "/Type /XObject /Subtype /Form /BBox [0 0 9 0 R 20]",
            format!("{colour} rg -9 -9 99 99 re f 0 0 1 rg 0 0 3 4 re f").as_bytes(),
        )
    };
    let file = pdf_file(&[
        object("<< /Type /Catalog /Pages 2 0 R >>"),
        object("<< /Type /Pages /Count 1 /Kids [3 0 R] >>"),
        object(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Resources << >> \
             /Contents 4 0 R /Annots [5 0 R 6 0 R] >>",
        ),
        stream_object("", b"0.9 g 0 0 100 50 re f"),
        object(
            "<< /Type /Annot /Subtype /Square /Rect [40 9 0 R 80 70] /F 4 /AS 10 0 R \
             /AP << /N << /On 7 0 R /Off 8 0 R >> >> >>",
        ),
        object(
            "<< /Type /Annot /Subtype /Square /Rect [10 40 60 60] /F 11 0 R \
             /AP << /N 8 0 R >> >>",
        ),
        form("1 0 0"),
        form("0 1 0"),
        object("12"),
        object("/On"),
        object("2"),
    ]);
    let kept = Document::open(file.clone()).expect("it opens");
    let flattened = edited("entries that are objects", file, |editor| {
        assert_eq!(
            editor.flatten_annotations(0),
            Some(1),
            "the one that is seen"
        );
    });
    let kept = pixels(&kept);
    assert!(kept == pixels(&flattened), "the pixels differ");
    let has = |colour: [u8; 3]| {
        let mut pixels = kept[0].chunks_exact(3);
        pixels.any(|pixel| pixel == colour)
    };
    assert!(
        has([255, 0, 0]) && !has([0, 255, 0]),
        "what is seen of them"
    );
}

/// **An appearance that is in a layer stays in it** (Table 95, 8.11.3.3): what content
/// paints it by is the form it was, so the page draws the same for whoever sees it,
/// whether the file has the layer on or off and whatever a render is told of it.
#[test]
fn an_appearance_in_a_layer_is_flattened_in_it() {
    let object = |text: &str| text.as_bytes().to_vec();
    let form = |group: u32, colour: &str| {
        stream_object(
            &format!("/Type /XObject /Subtype /Form /BBox [0 0 20 10] /OC {group} 0 R"),
            format!("{colour} rg 0 0 20 10 re f").as_bytes(),
        )
    };
    let file = pdf_file(&[
        object(
            "<< /Type /Catalog /Pages 2 0 R \
             /OCProperties << /OCGs [7 0 R 8 0 R] /D << /OFF [8 0 R] >> >> >>",
        ),
        object("<< /Type /Pages /Count 1 /Kids [3 0 R] >>"),
        object(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Resources << >> \
             /Contents 4 0 R /Annots [5 0 R 6 0 R] >>",
        ),
        stream_object("", b"0.9 g 0 0 100 50 re f"),
        object("<< /Type /Annot /Subtype /Square /Rect [10 40 60 60] /F 4 /AP << /N 9 0 R >> >>"),
        object("<< /Type /Annot /Subtype /Square /Rect [40 45 90 70] /F 4 /AP << /N 10 0 R >> >>"),
        object("<< /Type /OCG /Name (On) >>"),
        object("<< /Type /OCG /Name (Off) >>"),
        form(7, "1 0 0"),
        form(8, "0 0 1"),
    ]);
    let kept = Document::open(file.clone()).expect("it opens");
    let flattened = edited("appearances in layers", file, |editor| {
        assert_eq!(editor.flatten_annotations(0), Some(2));
    });
    let mut seen = BTreeSet::new();
    for turned in [
        [None, None],
        [Some(false), None],
        [None, Some(true)],
        [Some(false), Some(true)],
    ] {
        let groups = [7, 8].map(|num| ObjRef { num, gen: 0 });
        let turned = groups.into_iter().zip(turned);
        let overrides: Vec<_> = turned.filter_map(|(r, on)| Some((r, on?))).collect();
        for usage in [
            None,
            Some(Usage::View),
            Some(Usage::Print),
            Some(Usage::Export),
        ] {
            let options = RenderOptions {
                usage,
                layers: LayerOptions {
                    overrides: overrides.clone(),
                    ..LayerOptions::default()
                },
                ..RenderOptions::at_dpi(108.0)
            };
            let draw = |document: &Document| document.page(0).expect("the page").render(&options);
            let (before, after) = (draw(&kept), draw(&flattened));
            assert!(before.data == after.data, "{overrides:?}, {usage:?}");
            seen.insert(before.data);
        }
    }
    assert_eq!(
        seen.len(),
        4,
        "each choice of layers is a picture of its own"
    );
}
