//! The encodings of red, green and blue that formats name and carry no profile
//! of: sRGB (IEC 61966-2-1) and Adobe RGB (1998) (*Adobe RGB (1998) Color Image
//! Encoding*, version 2005-05).

use crate::icc::{Intent, Profile};
use crate::{lab_to_xyz, math, srgb_decode, SRGB_TO_XYZ_D50};

/// An encoding by its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoding {
    /// sRGB.
    Srgb,
    /// Adobe RGB (1998).
    AdobeRgb,
}

/// Adobe RGB (1998)'s gamma, 2 and 51/256 (4.3.1.2).
const ADOBE_GAMMA: f64 = 2.199_218_75;

/// Linear Adobe RGB (1998) as XYZ relative to D50 (4.3.7.3).
const ADOBE_TO_XYZ_D50: [[f64; 3]; 3] = [
    [0.609_74, 0.205_28, 0.149_19],
    [0.311_11, 0.625_67, 0.063_22],
    [0.019_47, 0.060_87, 0.744_57],
];

/// Linear sRGB as linear Adobe RGB (1998): the matrix of the one's primaries
/// and white into XYZ and out of it by the other's, both of them stated as
/// chromaticities of one white (IEC 61966-2-1; 4.3.1.1), so that white is
/// white and a grey stays one. Red and blue have the same chromaticity in the
/// two, which is what the zeros say.
const SRGB_TO_ADOBE: [[f64; 3]; 3] = [
    [0.715_125_606_855_625, 0.284_874_393_144_375, 0.0],
    [0.0, 1.0, 0.0],
    [0.0, 0.041_161_948_450_118, 0.958_838_051_549_882],
];

fn times(matrix: [[f64; 3]; 3], v: [f64; 3]) -> [f64; 3] {
    matrix.map(|row| row[0] * v[0] + row[1] * v[1] + row[2] * v[2])
}

/// A colour of sRGB, each channel its encoded value in `0..=1`, as Adobe RGB
/// (1998), encoded in `0..=1` likewise (4.3.4): the same light, all of which
/// the wider encoding holds.
#[must_use]
pub fn srgb_to_adobe_rgb(srgb: [f64; 3]) -> [f64; 3] {
    times(SRGB_TO_ADOBE, srgb.map(srgb_decode))
        .map(|v| math::pow(v.clamp(0.0, 1.0), 1.0 / ADOBE_GAMMA))
}

impl Encoding {
    /// A value of the encoding, each channel in `0..=1`, as XYZ relative to
    /// D50 with white's `Y` at one.
    #[must_use]
    pub fn light(self, value: [f64; 3]) -> [f64; 3] {
        match self {
            Encoding::Srgb => times(SRGB_TO_XYZ_D50, value.map(srgb_decode)),
            Encoding::AdobeRgb => times(
                ADOBE_TO_XYZ_D50,
                value.map(|v| math::pow(v.clamp(0.0, 1.0), ADOBE_GAMMA)),
            ),
        }
    }

    /// Whether the device values of `profile` are this encoding's: of red, green
    /// and blue where the profile has the encoding's light, to within what the
    /// profiles that are made of one encoding differ by, for each primary, for
    /// white and for the greys between, and of one channel where it has for
    /// every grey.
    #[must_use]
    pub fn is_of(self, profile: &Profile) -> bool {
        const PROBES: [[f64; 3]; 8] = [
            [0.0; 3],
            [0.25; 3],
            [0.5; 3],
            [0.75; 3],
            [1.0; 3],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
        ];
        /// How far apart two such profiles lie: their matrices are rounded and
        /// their white is, and a curve of few points is off a power by this.
        const APART: f64 = 0.004;
        let greys = match &profile.space {
            b"GRAY" => true,
            b"RGB " => false,
            _ => return false,
        };
        let probes = PROBES.iter().take(if greys { 5 } else { PROBES.len() });
        let lab = &profile.pcs == b"Lab ";
        probes.into_iter().all(|probe| {
            let device = if greys { &probe[..1] } else { &probe[..] };
            let Some([x, y, z]) = profile.connection_value(Intent::RelativeColorimetric, device)
            else {
                return false;
            };
            let held = if lab { lab_to_xyz(x, y, z) } else { [x, y, z] };
            let asked = self.light(*probe);
            held.iter()
                .zip(asked)
                .all(|(held, asked)| (held - asked).abs() <= APART)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The matrix of an encoding's primaries into XYZ: each column a primary of
    /// the chromaticity stated, scaled so that together they are the white.
    fn into_xyz(primaries: [[f64; 2]; 3], white: [f64; 2]) -> [[f64; 3]; 3] {
        let xyz = |[x, y]: [f64; 2]| [x / y, 1.0, (1.0 - x - y) / y];
        let [r, g, b] = primaries.map(xyz);
        let columns = [0, 1, 2].map(|row| [r[row], g[row], b[row]]);
        let scale = times(inverse(columns), xyz(white));
        columns.map(|row| [row[0] * scale[0], row[1] * scale[1], row[2] * scale[2]])
    }

    /// A matrix's inverse, by its cofactors.
    fn inverse(m: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
        let minor = |r: usize, c: usize| {
            let (r1, r2) = ((r + 1) % 3, (r + 2) % 3);
            let (c1, c2) = ((c + 1) % 3, (c + 2) % 3);
            m[r1][c1] * m[r2][c2] - m[r1][c2] * m[r2][c1]
        };
        let whole: f64 = (0..3).map(|c| m[0][c] * minor(0, c)).sum();
        [0, 1, 2].map(|r| [0, 1, 2].map(|c| minor(c, r) / whole))
    }

    /// The matrix out of sRGB is the one its primaries and Adobe RGB's have,
    /// and the two matrices the specifications print are theirs too.
    #[test]
    fn the_matrix_is_that_of_the_chromaticities() {
        const D65: [f64; 2] = [0.3127, 0.3290];
        let srgb = into_xyz([[0.64, 0.33], [0.30, 0.60], [0.15, 0.06]], D65);
        let adobe = into_xyz([[0.64, 0.33], [0.21, 0.71], [0.15, 0.06]], D65);
        // 4.3.5.3, as printed.
        let printed = [
            [0.576_67, 0.185_56, 0.188_23],
            [0.297_34, 0.627_36, 0.075_29],
            [0.027_03, 0.070_69, 0.991_34],
        ];
        let out = inverse(adobe);
        for row in 0..3 {
            for column in 0..3 {
                assert!((adobe[row][column] - printed[row][column]).abs() < 0.000_005_1);
                let made: f64 = (0..3).map(|k| out[row][k] * srgb[k][column]).sum();
                assert!((made - SRGB_TO_ADOBE[row][column]).abs() < 1e-12, "{made}");
            }
        }
    }

    /// White is white, a grey stays a grey, black is black, and the primaries
    /// are the bytes known for them.
    #[test]
    fn srgb_in_adobe_rgb() {
        let bytes = |srgb: [u8; 3]| {
            srgb_to_adobe_rgb(srgb.map(|v| f64::from(v) / 255.0)).map(|v| (v * 255.0 + 0.5) as u8)
        };
        assert_eq!(bytes([255; 3]), [255; 3]);
        assert_eq!(bytes([0; 3]), [0; 3]);
        for v in 0..=255 {
            let [r, g, b] = bytes([v; 3]);
            assert!(r == g && g == b, "{v}");
        }
        assert_eq!(bytes([255, 0, 0]), [219, 0, 0]);
        assert_eq!(bytes([0, 255, 0]), [144, 255, 60]);
        assert_eq!(bytes([0, 0, 255]), [0, 0, 250]);
    }

    /// The light of each encoding's white is D50, and one colour's light is the
    /// same through both.
    #[test]
    fn one_colour_has_one_light() {
        let near =
            |a: [f64; 3], b: [f64; 3], by: f64| a.iter().zip(b).all(|(a, b)| (a - b).abs() < by);
        for encoding in [Encoding::Srgb, Encoding::AdobeRgb] {
            assert!(near(
                encoding.light([1.0; 3]),
                [0.9642, 1.0, 0.8249],
                0.0005
            ));
        }
        for colour in [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.2, 0.6, 0.9], [0.5; 3]] {
            let through = Encoding::AdobeRgb.light(srgb_to_adobe_rgb(colour));
            assert!(
                near(Encoding::Srgb.light(colour), through, 0.001),
                "{colour:?}"
            );
        }
    }
}
