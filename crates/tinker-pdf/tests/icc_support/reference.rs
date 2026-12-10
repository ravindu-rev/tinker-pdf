//! ICC.1's and IEC 61966-2-1's equations in `f64`, for the tests that hold a
//! render through a profile to them: the soft proofs' (`soft_proof.rs`) and
//! the destinations' (`render_options.rs`). A profile's legs recomputed from
//! its stated figures — [`super::rgb_profile`]'s matrix and curves,
//! [`super::grey_profile`]'s curve, [`super::cmyk_proof_profile`]'s nodes —
//! never through the engine.

use super::{grid_corner, node16, proof_ink_lab, proof_separate, PROOF_PAPER};

/// Linear sRGB to D50 XYZ, Bradford-adapted: the engine's matrix.
pub const SRGB_TO_XYZ: [[f64; 3]; 3] = [
    [0.436_035_143, 0.385_067_848, 0.143_066_613],
    [0.222_481_132, 0.716_877_077, 0.060_610_132],
    [0.013_926_979, 0.097_091_202, 0.714_099_436],
];

/// D50 XYZ to linear sRGB, its inverse.
pub const XYZ_TO_SRGB: [[f64; 3]; 3] = [
    [3.134_136, -1.617_036, -0.490_662],
    [-0.978_755, 1.916_143, 0.033_454],
    [0.071_95, -0.228_988, 1.405_386],
];

/// The D50 white 8.6.5.4's relation reads against, `Y` at one.
pub const D50: [f64; 3] = [0.964_212, 1.0, 0.825_188];

/// The connection space's white an ICC-absolute conversion scales against
/// (ICC.1 6.2.3), as a profile stores it.
pub const PCS_WHITE: [f64; 3] = [0.9642, 1.0, 0.8249];

/// A level of 255: what a leg's own error is held to — half for its
/// rounding to a byte, under half more for its tables away from black.
pub const LEG: f64 = 1.0;

/// IEC 61966-2-1's decode of an encoded value in `0..=1`.
pub fn decode(encoded: f64) -> f64 {
    if encoded <= 0.040_45 {
        encoded / 12.92
    } else {
        ((encoded + 0.055) / 1.055).powf(2.4)
    }
}

/// IEC 61966-2-1's encode of linear light, held to `0..=1`.
pub fn encode(linear: f64) -> f64 {
    let v = linear.clamp(0.0, 1.0);
    if v <= 0.003_130_8 {
        12.92 * v
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

/// `matrix` times `v`.
pub fn times(matrix: &[[f64; 3]; 3], v: [f64; 3]) -> [f64; 3] {
    matrix.map(|row| row.iter().zip(v).map(|(m, x)| m * x).sum())
}

/// The inverse of a 3×3 matrix, by its cofactors.
pub fn inverse(m: &[[f64; 3]; 3]) -> [[f64; 3]; 3] {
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
pub fn srgb_xyz(rgb: [u8; 3]) -> [f64; 3] {
    times(&SRGB_TO_XYZ, rgb.map(|v| decode(f64::from(v) / 255.0)))
}

/// D50 XYZ shown on the display: encoded sRGB in `0..=1`.
pub fn shown(xyz: [f64; 3]) -> [f64; 3] {
    times(&XYZ_TO_SRGB, xyz).map(encode)
}

/// D50 XYZ as CIE L*a*b* (8.6.5.4).
pub fn lab_of(xyz: [f64; 3]) -> [f64; 3] {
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
pub fn xyz_of(lab: [f64; 3]) -> [f64; 3] {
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
pub fn legacy(lab: [f64; 3]) -> [f64; 3] {
    let scale = 65280.0 / 65535.0;
    [
        lab[0] / 100.0 * scale,
        (lab[1] + 128.0) / 255.0 * scale,
        (lab[2] + 128.0) / 255.0 * scale,
    ]
}

/// [`legacy`] run backwards.
pub fn unlegacy(p: [f64; 3]) -> [f64; 3] {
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
pub fn corners(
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
pub trait Model {
    /// The device's components, each `0..=1`, of D50 XYZ `xyz` at relative
    /// colorimetric.
    fn device(&self, xyz: [f64; 3]) -> Vec<f64>;
    /// The display's encoded sRGB, each `0..=1`, of device components each
    /// `0..=1`.
    fn display(&self, device: &[f64]) -> [f64; 3];
}

/// The matrix/TRC RGB proof, `rgb_profile`'s columns and gamma as stored.
pub struct MatrixProof {
    pub columns: [[f64; 3]; 3],
    pub gamma: f64,
}

impl MatrixProof {
    pub fn new() -> MatrixProof {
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
    pub fn connection(&self, components: [f64; 3]) -> [f64; 3] {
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
pub struct TableProof {
    pub paper: bool,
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

/// The grey display profile, [`super::grey_profile`]: one gamma of 2.2 over
/// D50's white, as stored.
pub struct GreyProof {
    pub gamma: f64,
}

impl GreyProof {
    pub fn new() -> GreyProof {
        GreyProof {
            gamma: (2.2f64 * 256.0).round() / 256.0,
        }
    }
}

impl Model for GreyProof {
    fn device(&self, xyz: [f64; 3]) -> Vec<f64> {
        // The output direction of a grey model: the luminance against the
        // white's, through the curve's inverse.
        vec![(xyz[1] / PCS_WHITE[1])
            .clamp(0.0, 1.0)
            .powf(1.0 / self.gamma)]
    }

    fn display(&self, device: &[f64]) -> [f64; 3] {
        let y = device[0].clamp(0.0, 1.0).powf(self.gamma);
        shown(PCS_WHITE.map(|w| w * y))
    }
}
