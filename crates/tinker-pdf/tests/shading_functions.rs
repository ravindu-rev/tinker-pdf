//! A shading's one `/Function`, when it is a **stream**.
//!
//! 7.10.2's sampled function and 7.10.5's calculator are streams, and a
//! shading names its function by reference. This reader used to resolve the
//! `/Function` entry before handing it on, and the parser for those two types
//! reaches the stream through its reference — so it found none, read nothing,
//! and the shading painted as `Function::Identity`: the parameter itself, as a
//! grey ramp, with no warning. A function stated *inline* as a dictionary (type
//! 2 or 3) and one inside an array were unaffected, which is every shading the
//! suite had.
//!
//! Every expected colour here is the function's own value at the sampled
//! parameter, worked out beside the assertion.
//!
//! # Counted injection
//!
//! | Defect injected | Tests that failed |
//! | --- | ---: |
//! | the single `/Function` is resolved before it is parsed (the old reader) | 2 |
//! | a two-input sampled table is read along its first input alone (the old reader) | 1 |
//! | the table's last input varies fastest | 1 |

use tinker_pdf::{CalculatorToken, Document, RenderOptions, WarningKind};

/// A one-page document, 100 by 100 points, whose page shades its whole box
/// with `/Sh0` — object 5 — whose function is object 6, written as `function`.
fn pdf(shading: &str, function: &[u8]) -> Vec<u8> {
    let content = "/Sh0 sh";
    let objects: [Vec<u8>; 6] = [
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] \
          /Resources << /Shading << /Sh0 5 0 R >> >> /Contents 4 0 R >>"
            .to_vec(),
        format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        )
        .into_bytes(),
        shading.as_bytes().to_vec(),
        function.to_vec(),
    ];
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (index, object) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
        out.extend_from_slice(object);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = out.len();
    out.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
    );
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    out
}

/// A stream object of `dict` entries around `data`.
fn stream(dict: &str, data: &[u8]) -> Vec<u8> {
    let mut out = format!("<< {dict} /Length {} >>\nstream\n", data.len()).into_bytes();
    out.extend_from_slice(data);
    out.extend_from_slice(b"\nendstream");
    out
}

/// The colour at a fraction of the page's width, on its middle row.
fn colour_at(bytes: Vec<u8>, x: f64) -> [u8; 3] {
    let doc = Document::open(bytes).expect("it opens");
    let bitmap = doc
        .page(0)
        .expect("a page")
        .render(&RenderOptions::default());
    let components = bitmap.components();
    let width = bitmap.width as usize;
    let row = bitmap.height as usize / 2;
    let column = ((width as f64 * x) as usize).min(width - 1);
    let at = (row * width + column) * components;
    [bitmap.data[at], bitmap.data[at + 1], bitmap.data[at + 2]]
}

fn near(got: [u8; 3], want: [u8; 3], what: &str) {
    assert!(
        got.iter()
            .zip(want)
            .all(|(g, w)| (i32::from(*g) - i32::from(w)).abs() <= 3),
        "{what}: {got:?}, not {want:?}"
    );
}

const AXIAL: &str = "<< /ShadingType 2 /ColorSpace /DeviceRGB /Coords [0 0 100 0] \
                     /Extend [true true] /Function 6 0 R >>";

/// 7.10.5's calculator: `{ dup 0 exch 1 exch sub }` takes t to (t, 0, 1 − t),
/// so a quarter of the way across is (0.25, 0, 0.75) — `(64, 0, 191)` — and
/// not the grey `(64, 64, 64)` the identity paints.
#[test]
fn a_calculator_function_shades_its_own_colours() {
    let function = stream(
        "/FunctionType 4 /Domain [0 1] /Range [0 1 0 1 0 1]",
        b"{ dup 0 exch 1 exch sub }",
    );
    near(
        colour_at(pdf(AXIAL, &function), 0.25),
        [64, 0, 191],
        "a quarter across",
    );
}

/// **A two-input sampled function is read across both inputs.** A type 1
/// shading hands its function `(x, y)`, and 2 x 2 samples — red at (0, 0),
/// green at (1, 0), blue at (0, 1), white at (1, 1), the first input varying
/// fastest as 7.10.2 lays a table out — blend bilinearly: on the middle row a
/// quarter across is `(128, 64, 128)`. A reader that read along `x` alone
/// paints the bottom edge's `(191, 64, 0)` at every height.
#[test]
fn a_two_input_sampled_function_shades_across_both_inputs() {
    let function = stream(
        "/FunctionType 0 /Domain [0 100 0 100] /Range [0 1 0 1 0 1] /Size [2 2] /BitsPerSample 8",
        &[0xFF, 0, 0, 0, 0xFF, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF],
    );
    // Over the page's own 100 x 100, with no `/Matrix`: the domain is the
    // target space itself.
    let shading = "<< /ShadingType 1 /ColorSpace /DeviceRGB /Domain [0 100 0 100] \
                   /Function 6 0 R >>";
    near(
        colour_at(pdf(shading, &function), 0.25),
        [128, 64, 128],
        "a quarter across, halfway up",
    );
}

/// **A function-based shading's `/Matrix` maps its domain into the page**
/// (8.7.4.5.2, Table 79): the same 2 x 2 table over a unit domain, scaled
/// onto the page by `[100 0 0 100 0 0]`, paints what the table over the
/// page's own 100 x 100 paints, `(128, 64, 128)` a quarter across and halfway
/// up; turned a quarter by `[0 100 -100 0 100 0]`, which takes `(u, v)` to
/// `(100 − 100v, 100u)`, the same point is `(u, v) = (0.5, 0.75)`, so
/// `(128, 128, 191)`; and squeezed onto the page's left half by
/// `[50 0 0 100 0 0]`, a quarter across is the domain's middle and three
/// quarters across is outside it, where the shading paints nothing.
#[test]
fn a_function_based_shading_maps_its_domain_through_its_matrix() {
    let function = stream(
        "/FunctionType 0 /Domain [0 1 0 1] /Range [0 1 0 1 0 1] /Size [2 2] /BitsPerSample 8",
        &[0xFF, 0, 0, 0, 0xFF, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF],
    );
    let shading = |matrix: &str| {
        format!(
            "<< /ShadingType 1 /ColorSpace /DeviceRGB /Domain [0 1 0 1] /Matrix [{matrix}] \
             /Function 6 0 R >>"
        )
    };
    let at = |matrix: &str, x: f64| colour_at(pdf(&shading(matrix), &function), x);
    near(
        at("100 0 0 100 0 0", 0.25),
        [128, 64, 128],
        "scaled onto the page",
    );
    near(
        at("0 100 -100 0 100 0", 0.25),
        [128, 128, 191],
        "turned a quarter",
    );
    near(
        at("50 0 0 100 0 0", 0.25),
        [128, 128, 128],
        "the left half's middle",
    );
    assert_eq!(
        at("50 0 0 100 0 0", 0.75),
        [255, 255, 255],
        "past the domain, nothing"
    );
}

/// **An axial or a radial shading's parameter runs over its `/Domain`** (8.7.4.5.3 and
/// 8.7.4.5.4), `[0 1]` where it states none: a function of a quarter of its input is read
/// over `[1 3]` from 0.25 at the start to 0.75 at the end, so at 0.375 a quarter of the way,
/// and over `[3 1]` the other way round; and past the ends, where the shading extends, it
/// is what it is at them. So is one that a program states and one of samples.
#[test]
fn an_axial_or_a_radial_shading_reads_its_function_over_its_domain() {
    let shading = |geometry: &str, domain: &str| {
        format!(
            "<< {geometry} /ColorSpace /DeviceGray /Extend [true true] {domain} /Function 6 0 R >>"
        )
    };
    let axial = "/ShadingType 2 /Coords [20 0 60 0]";
    let radial = "/ShadingType 3 /Coords [0 50 20 0 50 60]";
    let quarter = b"<< /FunctionType 2 /Domain [0 4] /C0 [0] /C1 [0.25] /N 1 >>".to_vec();
    let program = stream(
        "/FunctionType 4 /Domain [0 4] /Range [0 1]",
        b"{ 0.25 mul }",
    );
    let samples = stream(
        "/FunctionType 0 /Domain [0 4] /Range [0 1] /Size [2] /BitsPerSample 8",
        &[0, 255],
    );
    for (what, function) in [
        ("an exponential", quarter),
        ("a program", program),
        ("samples", samples),
    ] {
        for (geometry, where_it_is) in [(axial, "axial"), (radial, "radial")] {
            for (domain, values) in [
                ("", [0.0, 0.0625, 0.25]),
                ("/Domain [0 1]", [0.0, 0.0625, 0.25]),
                ("/Domain [1 3]", [0.25, 0.375, 0.75]),
                ("/Domain [3 1]", [0.75, 0.625, 0.25]),
                ("/Domain [2 2]", [0.5; 3]),
            ] {
                let drawn = pdf(&shading(geometry, domain), &function);
                for (x, value) in [0.1, 0.3, 0.8].into_iter().zip(values) {
                    let level = (value * 255.0f64).round() as u8;
                    near(
                        colour_at(drawn.clone(), x),
                        [level; 3],
                        &format!("{where_it_is}, {what}, {domain}, at {x}"),
                    );
                }
            }
        }
    }
}

/// 7.10.2's sampled function, two samples of eight-bit RGB — red, then blue —
/// interpolated: a quarter of the way across is three quarters red and a
/// quarter blue, `(191, 0, 64)`.
#[test]
fn a_sampled_function_shades_its_own_colours() {
    let function = stream(
        "/FunctionType 0 /Domain [0 1] /Range [0 1 0 1 0 1] /Size [2] /BitsPerSample 8",
        &[0xFF, 0, 0, 0, 0, 0xFF],
    );
    near(
        colour_at(pdf(AXIAL, &function), 0.25),
        [191, 0, 64],
        "a quarter across",
    );
}

/// What one render of `bytes` at `scale`, its counts asked for, evaluated of
/// shading functions.
fn evaluated(bytes: Vec<u8>, scale: f64) -> u64 {
    Document::open(bytes)
        .expect("the document opens")
        .page(0)
        .expect("a page")
        .render(&RenderOptions {
            scale,
            stats: true,
            ..RenderOptions::default()
        })
        .stats
        .expect("asked")
        .shading_functions_evaluated
}

/// **P-14.5's exit.** A shading whose function a table stands in for
/// evaluates it at most once a table entry, whatever the pixel count: an
/// axial shading of a type 2 function, a radial one of a stitch, and an axial
/// one of a stream's sampled table, each over the page at sixteen times the
/// pixels as well. A type 4 program, which no table stands in for, is
/// evaluated once a pixel, so its count grows with the page.
#[test]
fn a_shading_evaluates_its_function_at_most_once_per_table_entry() {
    let entries = tinker_pdf_render::TABLE_ENTRIES as u64;
    let exponential = pdf(
        AXIAL,
        b"<< /FunctionType 2 /Domain [0 1] /C0 [0 0.1 0.6] /C1 [1 0.9 0.2] /N 1.8 >>",
    );
    let stitched = pdf(
        "<< /ShadingType 3 /ColorSpace /DeviceRGB /Coords [50 50 5 50 50 60] \
         /Extend [true true] /Function 6 0 R >>",
        b"<< /FunctionType 3 /Domain [0 1] /Bounds [0.5] /Encode [0 1 0 1] /Functions \
          [<< /FunctionType 2 /Domain [0 1] /C0 [1 1 1] /C1 [0.9 0.2 0.1] /N 1 >> \
           << /FunctionType 2 /Domain [0 1] /C0 [0.9 0.2 0.1] /C1 [0 0 0.3] /N 1 >>] >>",
    );
    let ramp: Vec<u8> = (0..=255u8)
        .flat_map(|level| [level, 255 - level, level / 2])
        .collect();
    let sampled = pdf(
        AXIAL,
        &stream(
            "/FunctionType 0 /Domain [0 1] /Range [0 1 0 1 0 1] /Size [256] /BitsPerSample 8",
            &ramp,
        ),
    );
    for (what, bytes) in [
        ("a type 2 function", exponential),
        ("a stitch", stitched),
        ("a sampled table", sampled),
    ] {
        let small = evaluated(bytes.clone(), 1.0);
        let large = evaluated(bytes, 4.0);
        assert!(
            small >= 1 && small <= entries && large <= entries,
            "{what}: {small} evaluations on 100 by 100 pixels and {large} on 400 by 400, \
             against a table of {entries}"
        );
        assert_eq!(
            small, large,
            "{what}: the count follows the table, not the pixels"
        );
    }

    let calculator = pdf(
        AXIAL,
        &stream(
            "/FunctionType 4 /Domain [0 1] /Range [0 1 0 1 0 1]",
            b"{ dup 0 exch 1 exch sub }",
        ),
    );
    assert_eq!(
        evaluated(calculator.clone(), 1.0),
        100 * 100,
        "a type 4 program, once a pixel"
    );
    assert_eq!(
        evaluated(calculator, 2.0),
        200 * 200,
        "and four times over at twice the scale"
    );
}

/// **A calculator holding a token outside 7.10.5.1's subset is refused, by
/// name**: an axial shading whose type 4 function computes with `min`, which
/// Table 42 does not list, paints as the same shading under a function no
/// reader can read, `/FunctionType 9` — the grey ramp of
/// `Function::Identity` — and the document says so once, however many times
/// the page is drawn, at the function's object, naming the token; a literal
/// name and a string are refused alike, each by its own kind.
#[test]
fn a_calculator_holding_a_token_outside_the_subset_is_refused_by_name() {
    let refused = |program: &[u8]| {
        pdf(
            AXIAL,
            &stream(
                "/FunctionType 4 /Domain [0 1] /Range [0 1 0 1 0 1]",
                program,
            ),
        )
    };
    let unreadable = pdf(AXIAL, b"<< /FunctionType 9 /Domain [0 1] >>");
    let render = |bytes: Vec<u8>| {
        let document = Document::open(bytes).expect("it opens");
        let first = document
            .page(0)
            .expect("a page")
            .render(&RenderOptions::default());
        let second = document
            .page(0)
            .expect("a page")
            .render(&RenderOptions::default());
        assert_eq!(first.data, second.data);
        (document, first)
    };
    let (_, plain) = render(unreadable);
    for (program, token, name) in [
        (
            b"{ dup 0 exch 1 min }".as_slice(),
            CalculatorToken::Operator,
            "min",
        ),
        (b"{ /x pop dup dup }", CalculatorToken::Name, "/x"),
        (b"{ (r) pop dup dup }", CalculatorToken::String, "(r)"),
    ] {
        let (document, drawn) = render(refused(program));
        assert_eq!(drawn.data, plain.data, "{name}: drawn as unreadable");
        let named: Vec<(Option<u32>, CalculatorToken, String)> = document
            .warnings()
            .iter()
            .filter_map(|warning| match warning.kind {
                WarningKind::CalculatorTokenRefused(kind, token) => Some((
                    warning.object.map(|object| object.num),
                    kind,
                    String::from_utf8_lossy(&document.cos().name_bytes(token)?).into_owned(),
                )),
                _ => None,
            })
            .collect();
        assert_eq!(
            named,
            vec![(Some(6), token, name.to_string())],
            "{name}: once, at the function, by name"
        );
    }
}
