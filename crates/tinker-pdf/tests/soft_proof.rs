//! Soft proofing (RC-05; `docs/design/icc.md`, "Soft proofing (RC-05)"): a
//! page rendered through a proof profile shows each colour as the proof's
//! device reproduces it.
//!
//! Each colour is taken to the device where it is read — a device colour of
//! the device's own family as it stands, every other through the profile's
//! output direction — the page composites in the device's space, and each
//! finished pixel is shown through the profile's input direction. The tests
//! recompute that composition from the profiles' equations in `f64` —
//! IEC 61966-2-1's sRGB, 8.6.5.4's Lab relation, a matrix/TRC profile's
//! matrix and curves, a lookup table's multilinear interpolation of its
//! nodes — and hold every sample to the bound the design derives
//! (`docs/design/icc.md`, "The proof's integer form, its tables, and the
//! bound"): a leg's own error of a level of 255 — half for its rounding to a
//! byte and under half more for its tables away from black — and the error
//! of each leg before it carried through the slopes of those after it, at
//! that sample.

mod icc_support;

use icc_support::{
    cmyk_proof_profile, grid_corner, node16, proof_ink_lab, proof_separate, rgb_profile,
    PROOF_PAPER,
};
use tinker_pdf::{
    Bitmap, Document, IntentProof, Parallelism, ProofDisplay, ProofError, ProofUnavailable,
    RenderOptions, RenderWarning, SoftProof,
};

// ---- IEC 61966-2-1, 8.6.5.4 and ICC.1, in `f64` --------------------------

/// Linear sRGB to D50 XYZ, Bradford-adapted: the engine's matrix.
const SRGB_TO_XYZ: [[f64; 3]; 3] = [
    [0.436_035_143, 0.385_067_848, 0.143_066_613],
    [0.222_481_132, 0.716_877_077, 0.060_610_132],
    [0.013_926_979, 0.097_091_202, 0.714_099_436],
];

/// D50 XYZ to linear sRGB, its inverse.
const XYZ_TO_SRGB: [[f64; 3]; 3] = [
    [3.134_136, -1.617_036, -0.490_662],
    [-0.978_755, 1.916_143, 0.033_454],
    [0.071_95, -0.228_988, 1.405_386],
];

/// The D50 white 8.6.5.4's relation reads against, `Y` at one.
const D50: [f64; 3] = [0.964_212, 1.0, 0.825_188];

/// The connection space's white an ICC-absolute conversion scales against
/// (ICC.1 6.2.3), as a profile stores it.
const PCS_WHITE: [f64; 3] = [0.9642, 1.0, 0.8249];

/// A level of 255: what a leg's own error is held to — half for its
/// rounding to a byte, under half more for its tables away from black.
const LEG: f64 = 1.0;

/// IEC 61966-2-1's decode of an encoded value in `0..=1`.
fn decode(encoded: f64) -> f64 {
    if encoded <= 0.040_45 {
        encoded / 12.92
    } else {
        ((encoded + 0.055) / 1.055).powf(2.4)
    }
}

/// IEC 61966-2-1's encode of linear light, held to `0..=1`.
fn encode(linear: f64) -> f64 {
    let v = linear.clamp(0.0, 1.0);
    if v <= 0.003_130_8 {
        12.92 * v
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

/// `matrix` times `v`.
fn times(matrix: &[[f64; 3]; 3], v: [f64; 3]) -> [f64; 3] {
    matrix.map(|row| row.iter().zip(v).map(|(m, x)| m * x).sum())
}

/// The inverse of a 3×3 matrix, by its cofactors.
fn inverse(m: &[[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let cofactor = |r: usize, c: usize| {
        let (r0, r1) = ((r + 1) % 3, (r + 2) % 3);
        let (c0, c1) = ((c + 1) % 3, (c + 2) % 3);
        m[r0][c0] * m[r1][c1] - m[r0][c1] * m[r1][c0]
    };
    let det: f64 = (0..3).map(|c| m[0][c] * cofactor(0, c)).sum();
    let mut out = [[0.0; 3]; 3];
    for (r, row) in out.iter_mut().enumerate() {
        for (c, slot) in row.iter_mut().enumerate() {
            *slot = cofactor(c, r) / det;
        }
    }
    out
}

/// The D50 XYZ of an sRGB colour of bytes `rgb`.
fn srgb_xyz(rgb: [u8; 3]) -> [f64; 3] {
    times(&SRGB_TO_XYZ, rgb.map(|v| decode(f64::from(v) / 255.0)))
}

/// D50 XYZ shown on the display: encoded sRGB in `0..=1`.
fn shown(xyz: [f64; 3]) -> [f64; 3] {
    times(&XYZ_TO_SRGB, xyz).map(encode)
}

/// D50 XYZ as CIE L*a*b* (8.6.5.4).
fn lab_of(xyz: [f64; 3]) -> [f64; 3] {
    let delta = 6.0f64 / 29.0;
    let f = |t: f64| {
        if t > delta * delta * delta {
            t.cbrt()
        } else {
            t / (3.0 * delta * delta) + 4.0 / 29.0
        }
    };
    let [fx, fy, fz] = [0, 1, 2].map(|i| f(xyz[i] / D50[i]));
    [116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz)]
}

/// CIE L*a*b* as D50 XYZ, 8.6.5.4's relation run backwards.
fn xyz_of(lab: [f64; 3]) -> [f64; 3] {
    let delta = 6.0f64 / 29.0;
    let inv = |t: f64| {
        if t > delta {
            t * t * t
        } else {
            3.0 * delta * delta * (t - 4.0 / 29.0)
        }
    };
    let fy = (lab[0] + 16.0) / 116.0;
    let f = [fy + lab[1] / 500.0, fy, fy - lab[2] / 200.0];
    [0, 1, 2].map(|i| inv(f[i]) * D50[i])
}

/// Lab in `mft2`'s legacy encoding, over `0..=1` of the currency.
fn legacy(lab: [f64; 3]) -> [f64; 3] {
    let scale = 65280.0 / 65535.0;
    [
        lab[0] / 100.0 * scale,
        (lab[1] + 128.0) / 255.0 * scale,
        (lab[2] + 128.0) / 255.0 * scale,
    ]
}

/// [`legacy`] run backwards.
fn unlegacy(p: [f64; 3]) -> [f64; 3] {
    let scale = 65535.0 / 65280.0;
    [
        p[0] * scale * 100.0,
        p[1] * scale * 255.0 - 128.0,
        p[2] * scale * 255.0 - 128.0,
    ]
}

/// A grid of two points an axis over `inputs` inputs at `x`, each held to
/// `0..=1`: its corners as `node` gives them, stored at sixteen bits, each
/// weighted by the product of its fractions — ICC.1's lookup table at two
/// points an axis, which is every point's multilinear interpolation.
fn corners(
    inputs: usize,
    outputs: usize,
    node: impl Fn(&[f64]) -> Vec<f64>,
    x: &[f64],
) -> Vec<f64> {
    let mut out = vec![0.0; outputs];
    for corner in 0..1usize << inputs {
        let at = grid_corner(corner, inputs);
        let weight: f64 = at
            .iter()
            .zip(x)
            .map(|(&high, &v)| {
                let v = v.clamp(0.0, 1.0);
                if high == 1.0 {
                    v
                } else {
                    1.0 - v
                }
            })
            .product();
        let values = node(&at);
        for (slot, value) in out.iter_mut().zip(values) {
            *slot += weight * f64::from(node16(value)) / 65535.0;
        }
    }
    out
}

/// A proof's two legs in `f64`, from its profile's equations.
trait Model {
    /// The device's components, each `0..=1`, of D50 XYZ `xyz` at relative
    /// colorimetric.
    fn device(&self, xyz: [f64; 3]) -> Vec<f64>;
    /// The display's encoded sRGB, each `0..=1`, of device components each
    /// `0..=1`.
    fn display(&self, device: &[f64]) -> [f64; 3];
}

/// The matrix/TRC RGB proof, `rgb_profile`'s columns and gamma as stored.
struct MatrixProof {
    columns: [[f64; 3]; 3],
    gamma: f64,
}

impl MatrixProof {
    fn new() -> MatrixProof {
        let s15 = |v: f64| (v * 65536.0).round() / 65536.0;
        let [r, g, b] = [
            [0.436_065, 0.222_488, 0.013_916],
            [0.385_147, 0.716_873, 0.097_076],
            [0.143_066, 0.060_607, 0.714_096],
        ]
        .map(|column| column.map(s15));
        MatrixProof {
            columns: [[r[0], g[0], b[0]], [r[1], g[1], b[1]], [r[2], g[2], b[2]]],
            gamma: (1.8f64 * 256.0).round() / 256.0,
        }
    }

    /// The connection value of a colour of the profile's own space:
    /// `components` through its curves and columns.
    fn connection(&self, components: [f64; 3]) -> [f64; 3] {
        times(&self.columns, components.map(|v| v.powf(self.gamma)))
    }
}

impl Model for MatrixProof {
    fn device(&self, xyz: [f64; 3]) -> Vec<f64> {
        times(&inverse(&self.columns), xyz)
            .iter()
            .map(|v| v.clamp(0.0, 1.0).powf(1.0 / self.gamma))
            .collect()
    }

    fn display(&self, device: &[f64]) -> [f64; 3] {
        shown(self.connection([device[0], device[1], device[2]]))
    }
}

/// The LUT CMYK proof, [`cmyk_proof_profile`]: `B2A1` at relative
/// colorimetric, the `A2B0` back, the paper shown where `paper`.
struct TableProof {
    paper: bool,
}

impl Model for TableProof {
    fn device(&self, xyz: [f64; 3]) -> Vec<f64> {
        let p = legacy(lab_of(xyz));
        corners(
            3,
            4,
            |at| proof_separate([at[0], at[1], at[2]], 1).to_vec(),
            &p,
        )
    }

    fn display(&self, device: &[f64]) -> [f64; 3] {
        let p = corners(
            4,
            3,
            |at| proof_ink_lab([at[0], at[1], at[2], at[3]]).to_vec(),
            device,
        );
        let mut xyz = xyz_of(unlegacy([p[0], p[1], p[2]]));
        if self.paper {
            for i in 0..3 {
                xyz[i] *= PROOF_PAPER[i] / PCS_WHITE[i];
            }
        }
        shown(xyz)
    }
}

// ---- the expected samples and their bounds -------------------------------

/// A sample's expected value, a level of 255 a channel, and how far the
/// render may be from it: the design's per-sample bound.
struct Expected {
    value: [f64; 3],
    bound: [f64; 3],
}

/// `display` at device bytes `device`, a channel's value in levels, and the
/// bound a device off by `device_error` levels a component carries to it
/// through the slopes there, on top of the leg's own.
fn displayed(model: &dyn Model, device: &[f64], device_error: f64) -> Expected {
    let at = |device: &[f64]| model.display(&device.iter().map(|v| v / 255.0).collect::<Vec<_>>());
    let value = at(device).map(|v| v * 255.0);
    let mut bound = [LEG; 3];
    for j in 0..device.len() {
        let (mut low, mut high) = (device.to_vec(), device.to_vec());
        low[j] = (low[j] - 0.5).max(0.0);
        high[j] = (high[j] + 0.5).min(255.0);
        let (lo, hi) = (at(&low), at(&high));
        let step = high[j] - low[j];
        for c in 0..3 {
            bound[c] += device_error * ((hi[c] - lo[c]) * 255.0 / step).abs();
        }
    }
    Expected { value, bound }
}

/// The device bytes `model` takes D50 XYZ `xyz` to, each rounded.
fn device_bytes(model: &dyn Model, xyz: [f64; 3]) -> Vec<f64> {
    model
        .device(xyz)
        .iter()
        .map(|v| (v * 255.0).round())
        .collect()
}

/// A colour reaching the device through its device leg: `xyz` there, then
/// shown, the device's own error a leg's.
fn through_device(model: &dyn Model, xyz: [f64; 3]) -> Expected {
    displayed(model, &device_bytes(model, xyz), LEG)
}

/// A colour of the device's own family: its own bytes, shown.
fn own(model: &dyn Model, device: &[u8]) -> Expected {
    let device: Vec<f64> = device.iter().map(|&v| f64::from(v)).collect();
    displayed(model, &device, 0.0)
}

/// An sRGB light turned into the device's components and back into the
/// light it shows as, twice — a colour of a `/DeviceRGB` group on a CMYK
/// proof, whose light at the group's close is taken through the device leg
/// again: each stage's error carried through the slopes of the stages after
/// it.
fn through_group(model: &dyn Model, rgb: [u8; 3]) -> Expected {
    let first = through_device(model, srgb_xyz(rgb));
    let light = first.value.map(|v| v.round().clamp(0.0, 255.0) as u8);
    let light_error = first.bound.iter().copied().fold(0.0, f64::max);
    // The device leg's slope at that light: a level of light moves the inks
    // by at most this many levels.
    let device_at = |rgb: [f64; 3]| {
        model
            .device(times(&SRGB_TO_XYZ, rgb.map(|v| decode(v / 255.0))))
            .iter()
            .map(|v| v * 255.0)
            .collect::<Vec<_>>()
    };
    let centre = light.map(f64::from);
    let mut slope = 0.0f64;
    for j in 0..3 {
        let (mut low, mut high) = (centre, centre);
        low[j] = (low[j] - 0.5).max(0.0);
        high[j] = (high[j] + 0.5).min(255.0);
        let (lo, hi) = (device_at(low), device_at(high));
        let step = high[j] - low[j];
        for c in 0..lo.len() {
            slope = slope.max(((hi[c] - lo[c]) / step).abs());
        }
    }
    let inks = device_bytes(model, srgb_xyz(light));
    displayed(model, &inks, LEG + 3.0 * slope * light_error)
}

/// The sRGB bytes `pixel` of `bitmap` holds, an `Rgb8` bitmap's.
fn pixel(bitmap: &Bitmap, x: u32, y: u32) -> [u8; 3] {
    let at = y as usize * bitmap.stride + x as usize * 3;
    [bitmap.data[at], bitmap.data[at + 1], bitmap.data[at + 2]]
}

/// Asserts `sample` is `expected` within its bound, channel by channel.
#[track_caller]
fn holds(sample: [u8; 3], expected: &Expected, what: &str) {
    for c in 0..3 {
        let off = (f64::from(sample[c]) - expected.value[c]).abs();
        assert!(
            off <= expected.bound[c],
            "{what}: channel {c} is {} where the proof's equations give {:.3}, {off:.3} levels \
             off, past the bound of {:.3} its legs give it ({sample:?})",
            sample[c],
            expected.value[c],
            expected.bound[c],
        );
    }
}

// ---- the page ------------------------------------------------------------

/// A PDF of `objects`, object `i + 1` the `i`th, the first the catalog: its
/// header, its objects, its cross-reference table and its trailer.
fn pdf(objects: &[Vec<u8>]) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::with_capacity(objects.len());
    for (i, object) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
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

/// A stream object of `dict`'s entries and `data`.
fn stream(dict: &str, data: &[u8]) -> Vec<u8> {
    let mut out = format!("<< {dict} /Length {} >>\nstream\n", data.len()).into_bytes();
    out.extend_from_slice(data);
    out.extend_from_slice(b"\nendstream");
    out
}

/// The ICC colour the page paints: these bytes' values of [`rgb_profile`],
/// whose own value it is on the RGB proof.
const ICC_BYTES: [u8; 3] = [180, 70, 120];

/// The DeviceCMYK colour the page paints, as bytes: the fill's and the
/// shading's components are these over 255, so an image of these samples is
/// the same colour.
const CMYK_BYTES: [u8; 4] = [26, 128, 77, 13];

/// `bytes`' values over 255, as a content stream writes them: each the
/// shortest decimal that reads back as the same number.
fn components(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|&v| format!("{}", f64::from(v) / 255.0))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The page: 250 by 20 points, a 20-point patch each of a DeviceRGB, a
/// DeviceGray, a DeviceCMYK and an `ICCBased` fill from 0 to 80, a
/// `/DeviceRGB` transparency group's DeviceRGB fill from 80 to 100, the paper
/// from 100 to 110, from 110 to 130 a square annotation whose appearance
/// fills DeviceCMYK; and the twins — the fills' colours drawn another way —
/// from 130: a one-sample DeviceRGB, DeviceCMYK and `ICCBased` image, an
/// axial shading of the DeviceRGB colour and one of the DeviceCMYK colour,
/// each of one colour, and an inline one-sample DeviceGray image.
fn page() -> Vec<u8> {
    page_with("", "", Vec::new())
}

/// [`page`], its catalog's entries and its page's entries ending with
/// `catalog` and `on_page`, and `more` objects after its own, the first
/// object 12.
fn page_with(catalog: &str, on_page: &str, more: Vec<Vec<u8>>) -> Vec<u8> {
    let mut content = format!(
        "0.2 0.6 0.4 rg 0 0 20 20 re f\n\
         0.55 g 20 0 20 20 re f\n\
         {cmyk} k 40 0 20 20 re f\n\
         /Icc cs {} {} {} sc 60 0 20 20 re f\n\
         /Fm0 Do\n\
         q 20 0 0 20 130 0 cm /ImRgb Do Q\n\
         q 20 0 0 20 150 0 cm /ImCmyk Do Q\n\
         q 20 0 0 20 170 0 cm /ImIcc Do Q\n\
         q 190 0 20 20 re W n /ShRgb sh Q\n\
         q 210 0 20 20 re W n /ShCmyk sh Q\n\
         q 20 0 0 20 230 0 cm BI /W 1 /H 1 /CS /G /BPC 8 ID ",
        f64::from(ICC_BYTES[0]) / 255.0,
        f64::from(ICC_BYTES[1]) / 255.0,
        f64::from(ICC_BYTES[2]) / 255.0,
        cmyk = components(&CMYK_BYTES),
    )
    .into_bytes();
    content.push(140);
    content.extend_from_slice(b"\nEI Q\n");
    let image = |space: &str, samples: &[u8]| {
        stream(
            &format!("/Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace {space} /BitsPerComponent 8"),
            samples,
        )
    };
    let cmyk = components(&CMYK_BYTES);
    let page = format!(
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 250 20] \
         /Resources << /ColorSpace << /Icc [/ICCBased 5 0 R] >> \
         /XObject << /Fm0 6 0 R /ImRgb 9 0 R /ImCmyk 10 0 R /ImIcc 11 0 R >> \
         /Shading << /ShRgb << /ShadingType 2 /ColorSpace /DeviceRGB /Coords [190 0 210 0] \
         /Function << /FunctionType 2 /Domain [0 1] /C0 [0.2 0.6 0.4] /C1 [0.2 0.6 0.4] /N 1 >> >> \
         /ShCmyk << /ShadingType 2 /ColorSpace /DeviceCMYK /Coords [210 0 230 0] \
         /Function << /FunctionType 2 /Domain [0 1] /C0 [{cmyk}] /C1 [{cmyk}] /N 1 >> >> >> >> \
         /Contents 4 0 R /Annots [7 0 R] {on_page} >>"
    );
    let mut objects = vec![
        format!("<< /Type /Catalog /Pages 2 0 R {catalog} >>").into_bytes(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        page.into_bytes(),
        stream("", &content),
        stream("/N 3", &rgb_profile()),
        stream(
            "/Type /XObject /Subtype /Form /BBox [80 0 100 20] \
             /Group << /S /Transparency /CS /DeviceRGB >>",
            b"0.9 0.2 0.1 rg 80 0 20 20 re f",
        ),
        b"<< /Type /Annot /Subtype /Square /Rect [110 0 130 20] /F 4 /AP << /N 8 0 R >> >>"
            .to_vec(),
        stream(
            "/Type /XObject /Subtype /Form /BBox [0 0 20 20]",
            b"0.6 0.1 0.2 0 k 0 0 20 20 re f",
        ),
        image("/DeviceRGB", &[51, 153, 102]),
        image("/DeviceCMYK", &CMYK_BYTES),
        image("[/ICCBased 5 0 R]", &ICC_BYTES),
    ];
    objects.extend(more);
    pdf(&objects)
}

/// The page's first page, opened.
fn opened() -> tinker_pdf::Page {
    Document::open(page())
        .expect("the page opens")
        .page(0)
        .expect("a page")
}

/// The render options of a render through `proof`.
fn through(proof: &SoftProof) -> RenderOptions {
    RenderOptions {
        proof: Some(proof.clone()),
        ..RenderOptions::default()
    }
}

/// Each patch's centre on the render, by what it holds.
const RGB_AT: u32 = 10;
const GREY_AT: u32 = 30;
const CMYK_AT: u32 = 50;
const ICC_AT: u32 = 70;
const GROUP_AT: u32 = 90;
const PAPER_AT: u32 = 105;
const ANNOTATION_AT: u32 = 120;

/// Each twin's centre, and the fill whose colour it draws another way.
const TWINS: [(u32, u32, &str); 6] = [
    (140, RGB_AT, "a DeviceRGB image"),
    (160, CMYK_AT, "a DeviceCMYK image"),
    (180, ICC_AT, "an ICCBased image"),
    (200, RGB_AT, "a DeviceRGB shading"),
    (220, CMYK_AT, "a DeviceCMYK shading"),
    (240, GREY_AT, "an inline DeviceGray image"),
];

/// Asserts each twin on `drawn` is its fill's bytes: an image's sample and a
/// shading's colour are taken to the proof device as a fill's colour is.
#[track_caller]
fn twins(drawn: &Bitmap, what: &str) {
    for (twin, fill, name) in TWINS {
        assert_eq!(
            pixel(drawn, twin, 10),
            pixel(drawn, fill, 10),
            "{name} draws its fill's colour, {what}"
        );
    }
}

/// **A proofed page shows its colours through the proof transform**
/// (RC-05.3): through the matrix/TRC RGB proof and the LUT CMYK one, a
/// DeviceRGB, a DeviceGray, a DeviceCMYK and an `ICCBased` fill each render
/// the composition recomputed from the profiles' equations, within the bound
/// its legs give it — a colour of the device's own family its own value
/// shown (DeviceRGB on the RGB proof, DeviceCMYK on the CMYK one), DeviceGray
/// on the CMYK proof 10.4.2.3's black ink alone, every other through the
/// device leg; the `ICCBased` colour from its own connection value, which on
/// the RGB proof whose profile it is in is its own value back; a `/DeviceRGB`
/// group's colour on the CMYK proof taken through the device leg again at
/// the group's close; the annotation's DeviceCMYK as a fill's; the paper
/// white under relative colorimetric and the profile's own paper under
/// ICC-absolute. A display list, a render in bands, the form and the
/// annotation rendered alone draw the page's bytes, and the page rendered
/// with no proof is the page's render, whatever was proofed before it.
#[test]
fn a_proofed_page_shows_its_colours_through_the_proof_transform() {
    let page = opened();
    let middle = 10;
    let rgb_bytes = [51u8, 153, 102];
    let cmyk = CMYK_BYTES.map(|v| f64::from(v) / 255.0);
    let cmyk_bytes = CMYK_BYTES;
    let cmyk_light = [0, 1, 2].map(|c| (((1.0 - cmyk[c]) * (1.0 - cmyk[3])) * 255.0).round() as u8);
    let annotation_cmyk = [0.6, 0.1, 0.2, 0.0];
    let annotation_bytes = annotation_cmyk.map(|v: f64| (v * 255.0).round() as u8);
    let annotation_light = [0, 1, 2]
        .map(|c| (((1.0 - annotation_cmyk[c]) * (1.0 - annotation_cmyk[3])) * 255.0).round() as u8);
    let grey = (0.55f64 * 255.0).round() as u8;
    let icc = ICC_BYTES.map(|v| f64::from(v) / 255.0);

    // The RGB proof.
    let matrix = MatrixProof::new();
    let proof = SoftProof::new(&rgb_profile(), ProofDisplay::Relative).expect("the RGB proof");
    let drawn = page.render(&through(&proof));
    let at = |x| pixel(&drawn, x, middle);
    holds(
        at(RGB_AT),
        &own(&matrix, &rgb_bytes),
        "DeviceRGB on the RGB proof",
    );
    holds(
        at(GREY_AT),
        &through_device(&matrix, srgb_xyz([grey; 3])),
        "DeviceGray on the RGB proof",
    );
    holds(
        at(CMYK_AT),
        &through_device(&matrix, srgb_xyz(cmyk_light)),
        "DeviceCMYK on the RGB proof",
    );
    holds(
        at(ICC_AT),
        &through_device(&matrix, matrix.connection(icc)),
        "an ICC colour on the RGB proof",
    );
    holds(
        at(GROUP_AT),
        &own(&matrix, &[230, 51, 26]),
        "a DeviceRGB group on the RGB proof",
    );
    holds(
        at(PAPER_AT),
        &own(&matrix, &[255, 255, 255]),
        "the RGB proof's paper",
    );
    holds(
        at(ANNOTATION_AT),
        &through_device(&matrix, srgb_xyz(annotation_light)),
        "the annotation on the RGB proof",
    );
    twins(&drawn, "on the RGB proof");
    let unproofed = page.render(&RenderOptions::default());
    twins(&unproofed, "with no proof");
    assert_ne!(drawn.data, unproofed.data, "the proof changes the page");
    alike(&page, &proof, &drawn);

    // The CMYK proof, the paper the display's white and then its own.
    for paper in [false, true] {
        let table = TableProof { paper };
        let display = if paper {
            ProofDisplay::Paper
        } else {
            ProofDisplay::Relative
        };
        let proof = SoftProof::new(&cmyk_proof_profile(), display).expect("the CMYK proof");
        assert_eq!((proof.channels(), proof.display()), (4, display));
        let drawn = page.render(&through(&proof));
        let at = |x| pixel(&drawn, x, middle);
        let what = |thing: &str| format!("{thing} on the CMYK proof, paper shown: {paper}");
        holds(
            at(RGB_AT),
            &through_device(&table, srgb_xyz(rgb_bytes)),
            &what("DeviceRGB"),
        );
        holds(
            at(GREY_AT),
            &own(&table, &[0, 0, 0, 255 - grey]),
            &what("DeviceGray, its black ink alone"),
        );
        holds(
            at(CMYK_AT),
            &own(&table, &cmyk_bytes),
            &what("DeviceCMYK, its own inks"),
        );
        holds(
            at(ICC_AT),
            &through_device(&table, matrix.connection(icc)),
            &what("an ICC colour"),
        );
        holds(
            at(GROUP_AT),
            &through_group(&table, [230, 51, 26]),
            &what("a DeviceRGB group, through D at its close"),
        );
        holds(
            at(PAPER_AT),
            &own(&table, &[0, 0, 0, 0]),
            &what("the paper"),
        );
        holds(
            at(ANNOTATION_AT),
            &own(&table, &annotation_bytes),
            &what("the annotation's DeviceCMYK"),
        );
        twins(&drawn, &what("the twins"));
        if paper {
            assert_ne!(
                at(PAPER_AT),
                [255; 3],
                "under ICC-absolute colorimetry the paper shows its own colour"
            );
        } else {
            assert_eq!(
                at(PAPER_AT),
                [255; 3],
                "relative colorimetry shows the paper white"
            );
        }
        alike(&page, &proof, &drawn);
    }

    // With no proof, the page's render, whatever was proofed before it —
    // directly, through a list and through a document's cache.
    assert_eq!(
        opened().render(&RenderOptions::default()).data,
        unproofed.data
    );
    let list = page.display_list();
    let _ = list.render(&through(&proof));
    assert_eq!(list.render(&RenderOptions::default()).data, unproofed.data);
}

/// Asserts every other way of drawing `page` through `proof` draws `drawn`'s
/// bytes: a display list, a render in bands on threads, and the form and the
/// annotation rendered alone, each its rectangle of the page.
#[track_caller]
fn alike(page: &tinker_pdf::Page, proof: &SoftProof, drawn: &Bitmap) {
    let options = through(proof);
    assert_eq!(
        page.display_list().render(&options).data,
        drawn.data,
        "a display list"
    );
    let banded = RenderOptions {
        parallelism: Parallelism::Threads(3),
        ..options.clone()
    };
    assert_eq!(page.render(&banded).data, drawn.data, "a render in bands");
    let form = page
        .render_form(b"Fm0", &options)
        .expect("the form renders");
    assert_eq!(
        pixel(&form, 10, 10),
        pixel(drawn, GROUP_AT, 10),
        "the form alone"
    );
    let annotation = page
        .render_annotation(0, &options)
        .expect("the annotation renders");
    assert_eq!(
        pixel(&annotation, 10, 10),
        pixel(drawn, ANNOTATION_AT, 10),
        "the annotation alone"
    );
}

/// **A profile that makes no proof is refused when the proof is built**
/// (ruling 2): bytes that are no profile, and an input profile carrying no
/// output direction, each by its reason.
#[test]
fn a_profile_that_makes_no_proof_is_refused_by_name() {
    assert!(matches!(
        SoftProof::new(b"not a profile", ProofDisplay::Relative),
        Err(ProofError::Profile(_))
    ));
    assert_eq!(
        SoftProof::new(&icc_support::cmyk_profile(), ProofDisplay::Relative).err(),
        Some(ProofError::NoOutputDirection),
        "a printer profile of an A2B0 alone has nothing taking colours to its device"
    );
}

// ---- proofing through the document's own output intent (RC-05.4) --------

/// An output intent dictionary of subtype `subtype`, condition
/// `condition`, and its `/DestOutputProfile` the object `profile` where
/// there is one.
fn intent(subtype: &str, condition: &str, profile: Option<u32>) -> String {
    let profile = profile.map_or(String::new(), |object| {
        format!("/DestOutputProfile {object} 0 R")
    });
    format!(
        "<< /Type /OutputIntent /S /{subtype} /OutputConditionIdentifier ({condition}) {profile} >>"
    )
}

/// The objects the intents name, from object 12: the CMYK proof profile,
/// and bytes that are no profile. The RGB proof profile is object 5.
fn profiles() -> Vec<Vec<u8>> {
    vec![
        stream("/N 4", &cmyk_proof_profile()),
        stream("/N 3", b"not a profile at all"),
    ]
}

/// The object numbers [`profiles`] and the page give each profile.
const CMYK: u32 = 12;
const BROKEN: u32 = 13;
const RGB: u32 = 5;

/// The first page of `bytes`.
fn first(bytes: Vec<u8>) -> tinker_pdf::Page {
    Document::open(bytes)
        .expect("it opens")
        .page(0)
        .expect("a page")
}

/// A render asking for the output intent of `subtype`'s proof.
fn by_intent(subtype: Option<&str>) -> RenderOptions {
    RenderOptions {
        proof_intent: Some(IntentProof {
            subtype: subtype.map(str::to_string),
            display: ProofDisplay::Relative,
        }),
        ..RenderOptions::default()
    }
}

/// **A page proofed through its output intent is proofed through that
/// profile** (RC-05.4; `docs/design/icc.md`, "Which output intent proofs a
/// page"): a page carrying a `GTS_PDFX` intent renders byte for byte what it
/// renders proofed through the same profile handed over by the caller, with
/// no warning, through the document's cache as without it; a PDF 2.0 page's
/// own candidate is chosen over the catalog's, the catalog's for a page
/// whose intents are all of another subtype, every entry a candidate where no
/// subtype is named, and the first candidate with a profile over one
/// without; no candidate, no profile and a refused profile — not passed over
/// for the next — each render the page unproofed, saying why; and the
/// caller's own proof is drawn through before any intent's.
#[test]
fn a_page_proofed_through_its_output_intent_is_proofed_through_that_profile() {
    let cmyk = SoftProof::new(&cmyk_proof_profile(), ProofDisplay::Relative).expect("CMYK");
    let rgb = SoftProof::new(&rgb_profile(), ProofDisplay::Relative).expect("RGB");
    let proofed_cmyk = opened().render(&through(&cmyk));
    let proofed_rgb = opened().render(&through(&rgb));
    let unproofed = opened().render(&RenderOptions::default());
    let pdfx = |profile: Option<u32>, condition: &str| intent("GTS_PDFX", condition, profile);
    let catalog = |intents: &[String]| format!("/OutputIntents [{}]", intents.join(" "));

    // The catalog's intent, by name and by every entry; through the cache.
    let document = page_with(&catalog(&[pdfx(Some(CMYK), "Press")]), "", profiles());
    for (subtype, what) in [(Some("GTS_PDFX"), "named"), (None, "every entry")] {
        let drawn = first(document.clone()).render(&by_intent(subtype));
        assert_eq!(
            drawn.data, proofed_cmyk.data,
            "the catalog's intent, {what}"
        );
        assert!(drawn.warnings.is_empty(), "{what}: {:?}", drawn.warnings);
    }
    let cached = Document::open(document.clone())
        .expect("it opens")
        .with_cache_limits(tinker_pdf::CacheLimits::new(64 << 20));
    for _ in 0..2 {
        let drawn = cached
            .page(0)
            .expect("a page")
            .render(&by_intent(Some("GTS_PDFX")));
        assert_eq!(
            drawn.data, proofed_cmyk.data,
            "through the document's cache"
        );
    }

    // A PDF 2.0 page's own candidate over the catalog's; the catalog's for a
    // page whose own are all of another subtype.
    let own = intent("GTS_PDFX", "Screen", Some(RGB));
    let other = intent("GTS_PDFA1", "Archive", Some(RGB));
    let document = page_with(
        &catalog(&[pdfx(Some(CMYK), "Press")]),
        &format!("/OutputIntents [{own}]"),
        profiles(),
    );
    let drawn = first(document).render(&by_intent(Some("GTS_PDFX")));
    assert_eq!(drawn.data, proofed_rgb.data, "the page's own intent");
    let document = page_with(
        &catalog(&[pdfx(Some(CMYK), "Press")]),
        &format!("/OutputIntents [{other}]"),
        profiles(),
    );
    assert_eq!(
        first(document.clone())
            .render(&by_intent(Some("GTS_PDFX")))
            .data,
        proofed_cmyk.data,
        "the catalog's, the page's own being of another subtype"
    );
    assert_eq!(
        first(document).render(&by_intent(None)).data,
        proofed_rgb.data,
        "the page's own, every entry a candidate"
    );

    // The first candidate carrying a profile.
    let document = page_with(
        &catalog(&[pdfx(None, "Bare"), pdfx(Some(CMYK), "Press")]),
        "",
        profiles(),
    );
    assert_eq!(
        first(document).render(&by_intent(Some("GTS_PDFX"))).data,
        proofed_cmyk.data,
        "the first candidate with a profile"
    );

    // No candidate, no profile and a refused profile: unproofed, and said.
    for (intents, asked, condition, reason) in [
        (
            vec![pdfx(Some(CMYK), "Press")],
            Some("ISO_PDFE1"),
            None,
            ProofUnavailable::NoOutputIntent,
        ),
        (
            vec![pdfx(None, "Bare")],
            Some("GTS_PDFX"),
            Some("Bare"),
            ProofUnavailable::NoDestinationProfile,
        ),
        (
            vec![pdfx(Some(BROKEN), "Broken"), pdfx(Some(CMYK), "Press")],
            Some("GTS_PDFX"),
            Some("Broken"),
            ProofUnavailable::Refused(ProofError::Profile(tinker_pdf::IccError::TooShort)),
        ),
    ] {
        let document = page_with(&catalog(&intents), "", profiles());
        let plain = first(document.clone()).render(&RenderOptions::default());
        assert_eq!(
            plain.data, unproofed.data,
            "the intents draw nothing of their own"
        );
        let drawn = first(document).render(&by_intent(asked));
        assert_eq!(drawn.data, unproofed.data, "{reason:?}: the page unproofed");
        assert_eq!(
            drawn.warnings,
            [RenderWarning::ProofUnavailable {
                condition: condition.map(str::to_string),
                reason,
            }],
            "and said"
        );
    }

    // The caller's own proof before any intent's.
    let document = page_with(&catalog(&[pdfx(Some(CMYK), "Press")]), "", profiles());
    let both = RenderOptions {
        proof: Some(rgb.clone()),
        ..by_intent(Some("GTS_PDFX"))
    };
    assert_eq!(first(document).render(&both).data, proofed_rgb.data);
}

// ---- fingerprints (RC-05.5) ----------------------------------------------

/// The SHA-256 of a bitmap's width, height and bytes, as `determinism.rs`
/// hashes a page.
fn fingerprint(bitmap: &Bitmap) -> String {
    let mut input = Vec::with_capacity(bitmap.data.len() + 8);
    input.extend_from_slice(&bitmap.width.to_be_bytes());
    input.extend_from_slice(&bitmap.height.to_be_bytes());
    input.extend_from_slice(&bitmap.data);
    tinker_pdf_crypto::sha2::sha256(&input)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The proofed pages' fingerprints: the page through the LUT CMYK proof
/// handed over, through its own `GTS_PDFX` output intent carrying the same
/// profile, through that proof showing its paper, and through the
/// matrix/TRC RGB proof. A pair of targets that disagree is a determinism
/// bug, never a table to update.
const PROOFED: [(&str, &str); 4] = [
    (
        "cmyk",
        "3a992d1581cd915082c32e00a30966ffaaa856ea5eadd2bf7568939dadc0502e",
    ),
    (
        "intent",
        "3a992d1581cd915082c32e00a30966ffaaa856ea5eadd2bf7568939dadc0502e",
    ),
    (
        "paper",
        "f25485a422b380d698b09fa65bf3f19e5e0f707f8ce223d8783bf62d9c73c59c",
    ),
    (
        "rgb",
        "4fbf466b16f590c90d7a3758f0c19a98354953d621f73d5d3f377360cc3c3275",
    ),
];

/// **Proofed pages are stable across targets** (RC-05.5; ruling 4): the
/// page drawn through each proof hashes to its pinned fingerprint on every
/// target — the device leg's tables, the integer display leg and the
/// composite on plates are the same bits on each.
#[test]
fn proofed_pages_are_stable_across_targets() {
    let document = page_with(
        &format!(
            "/OutputIntents [{}]",
            intent("GTS_PDFX", "Press", Some(CMYK))
        ),
        "",
        profiles(),
    );
    let page = first(document);
    let cmyk = SoftProof::new(&cmyk_proof_profile(), ProofDisplay::Relative).expect("CMYK");
    let paper = SoftProof::new(&cmyk_proof_profile(), ProofDisplay::Paper).expect("paper");
    let rgb = SoftProof::new(&rgb_profile(), ProofDisplay::Relative).expect("RGB");
    let drawn = [
        ("cmyk", page.render(&through(&cmyk))),
        ("intent", page.render(&by_intent(Some("GTS_PDFX")))),
        ("paper", page.render(&through(&paper))),
        ("rgb", page.render(&through(&rgb))),
    ];
    let mut wrong = Vec::new();
    for (name, bitmap) in &drawn {
        assert!(bitmap.warnings.is_empty(), "{name}: {:?}", bitmap.warnings);
        let actual = fingerprint(bitmap);
        let want = PROOFED
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, hash)| *hash)
            .unwrap_or_default();
        if actual != want {
            wrong.push(format!("    (\"{name}\", \"{actual}\"),"));
        }
    }
    assert!(
        wrong.is_empty(),
        "a proofed page does not hash to its fingerprint. If two targets disagree, this is a \
         determinism bug: find the arithmetic that is not target-stable, do not update the \
         table. If the proof changed on purpose, paste these in:\n\n{}\n",
        wrong.join("\n")
    );
}
