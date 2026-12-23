//! The light of a colour before it is rounded.
//!
//! What a colour is drawn in is held to a byte. What a gradient is between two colours is
//! read here instead, where it goes from one to the next as evenly as their space has it; and
//! by the steps of a calculator function (7.10.5), so that a function whose values are colours
//! can have their light for its values.

use crate::function::{parse_postscript, PsOp};
use crate::{
    cal_gray_xyz, cal_rgb_xyz, icc, lab_components, lab_to_linear_srgb, palette_entry,
    srgb_transfer, xyz_to_linear_srgb, ColorSpace, XYZ_D50_TO_SRGB,
};

impl ColorSpace {
    /// [`ColorSpace::to_light_in`] with nothing of it rounded: what a CIE-based space's closed
    /// forms come to (8.6.5.2 to 8.6.5.4), what a profile's transform does before it is
    /// encoded in bytes, and that of the space which a palette, or a tint transform, leads to.
    #[must_use]
    pub fn to_unrounded_light_in(
        &self,
        components: &[f64],
        conversion: icc::Conversion,
    ) -> [f64; 3] {
        let at = |i: usize| components.get(i).copied().unwrap_or(0.0).clamp(0.0, 1.0);
        let linear = match self {
            ColorSpace::CalGray { white, gamma } => {
                xyz_to_linear_srgb(cal_gray_xyz(*white, *gamma, at(0)), *white)
            }
            ColorSpace::CalRgb {
                white,
                gamma,
                matrix,
            } => {
                let xyz = cal_rgb_xyz(*gamma, matrix, [at(0), at(1), at(2)]);
                xyz_to_linear_srgb(xyz, *white)
            }
            ColorSpace::Lab { range } => {
                let [l, a, b] = lab_components(range, components);
                lab_to_linear_srgb(l, a, b)
            }
            ColorSpace::Icc { transforms, .. } => {
                transforms.get(conversion.intent).linear(components)
            }
            ColorSpace::Indexed { base, lookup, high } => {
                let entry = palette_entry(base, lookup, *high, components);
                return base.to_unrounded_light_in(&entry, conversion);
            }
            ColorSpace::Separation {
                alternate, tint, ..
            } => return alternate.to_unrounded_light_in(&tint.eval(components), conversion),
            _ => return self.to_light_in(components, conversion),
        };
        linear.map(|channel| match channel.is_finite() {
            true => srgb_transfer(channel),
            false => 0.0,
        })
    }

    /// The numbers that each component of a colour lies between, as the space reads it.
    #[must_use]
    pub fn ranges(&self) -> Vec<(f64, f64)> {
        match self {
            ColorSpace::Lab {
                range: [a, b, c, d],
            } => {
                let sorted = |one: f64, other: f64| (one.min(other), one.max(other));
                vec![(0.0, 100.0), sorted(*a, *b), sorted(*c, *d)]
            }
            ColorSpace::Indexed { high, .. } => vec![(0.0, f64::from(*high))],
            _ => vec![(0.0, 1.0); self.components()],
        }
    }

    /// What a calculator function (7.10.5) does with the components of a colour, the last on
    /// top of its stack and each within its [range](ColorSpace::ranges), to have the red, the
    /// green and the blue of [`ColorSpace::to_unrounded_light_in`] there instead. `None` where
    /// it cannot reckon those: of a palette, of a profile, of colorants and of a pattern.
    #[must_use]
    pub fn light_steps(&self) -> Option<Vec<PsOp>> {
        let steps = match self {
            ColorSpace::DeviceGray | ColorSpace::Approximated { components: 1 } => {
                "dup dup".to_owned()
            }
            ColorSpace::DeviceCmyk | ColorSpace::Approximated { components: 4 } => {
                // What the black leaves goes under the inks, and each is what they do of that.
                let channel = "1 exch sub 3 index mul 3 1 roll ".repeat(3);
                format!("1 exch sub 4 1 roll {channel} 4 -1 roll pop")
            }
            ColorSpace::DeviceRgb | ColorSpace::Approximated { .. } => String::new(),
            ColorSpace::CalGray { white, gamma } => {
                let [red, green, blue] = xyz_to_linear_srgb(*white, *white);
                format!(
                    "{gamma} exp dup {red} mul exch dup {green} mul exch {blue} mul {}",
                    encoded()
                )
            }
            ColorSpace::CalRgb {
                white,
                gamma: [a, b, c],
                matrix,
            } => {
                let column = |at: usize| {
                    let column = [matrix[at], matrix[at + 1], matrix[at + 2]];
                    xyz_to_linear_srgb(column, *white)
                };
                let columns = [column(0), column(3), column(6)];
                let raised = format!("{c} exp 3 1 roll {b} exp 3 1 roll {a} exp 3 1 roll");
                format!("{raised} {} {}", mixed(columns), encoded())
            }
            ColorSpace::Lab { .. } => {
                // The curve that each of the three goes by, and what is as light as it can be.
                const KNEE: f64 = 6.0 / 29.0;
                let slope = 3.0 * KNEE * KNEE;
                let start = 4.0 / 29.0;
                let curve = format!(
                    "dup {KNEE} gt {{ dup dup mul mul }} {{ {start} sub {slope} mul }} ifelse 3 1 roll "
                );
                let white = crate::lab_to_xyz(100.0, 0.0, 0.0);
                let column = |at: usize| XYZ_D50_TO_SRGB.map(|row| row[at] * white[at]);
                let columns = [column(0), column(1), column(2)];
                format!(
                    "3 -1 roll 16 add 116 div 3 1 roll 200 div 2 index exch sub \
                     exch 500 div 2 index add 3 1 roll {} {} {}",
                    curve.repeat(3),
                    mixed(columns),
                    encoded()
                )
            }
            ColorSpace::Indexed { .. }
            | ColorSpace::Separation { .. }
            | ColorSpace::Icc { .. }
            | ColorSpace::Pattern { .. } => return None,
        };
        parse_postscript(format!("{{ {steps} }}").as_bytes()).ok()
    }
}

/// The steps that have three numbers be the sum of `columns`, each as often as one of them
/// says.
fn mixed(columns: [[f64; 3]; 3]) -> String {
    let [first, second, third] = columns;
    let row = |at: usize| {
        let (first, second, third) = (first[at], second[at], third[at]);
        format!("{third} mul exch {second} mul add exch {first} mul add")
    };
    // Each row goes under the three while there is another to come.
    format!(
        "3 copy {} 4 1 roll 3 copy {} 4 1 roll {}",
        row(0),
        row(1),
        row(2)
    )
}

/// The steps that have three lights be encoded, as [`srgb_transfer`] encodes one.
fn encoded() -> String {
    let power = 1.0 / 2.4;
    let one = format!(
        "dup 0 lt {{ pop 0 }} if dup 1 gt {{ pop 1 }} if dup 0.0031308 le {{ 12.92 mul }} \
         {{ {power} exp 1.055 mul 0.055 sub }} ifelse 3 1 roll "
    );
    one.repeat(3)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Function;

    fn spaces() -> Vec<ColorSpace> {
        let white = [0.9505, 1.0, 1.089];
        let matrix = [
            0.4124, 0.2126, 0.0193, 0.3576, 0.7152, 0.1192, 0.1805, 0.0722, 0.9505,
        ];
        vec![
            ColorSpace::DeviceGray,
            ColorSpace::DeviceRgb,
            ColorSpace::DeviceCmyk,
            ColorSpace::Approximated { components: 4 },
            ColorSpace::CalGray { white, gamma: 2.2 },
            // A white that has none of one of the three, and a curve that has no slope.
            ColorSpace::CalGray {
                white: [0.9, 1.0, 0.0],
                gamma: 1.0,
            },
            ColorSpace::CalRgb {
                white,
                gamma: [2.2, 1.0, 1.8],
                matrix,
            },
            ColorSpace::Lab {
                range: [-128.0, 127.0, 100.0, -100.0],
            },
        ]
    }

    /// Colours all over a space, its corners among them.
    fn colours(space: &ColorSpace) -> Vec<Vec<f64>> {
        let ranges = space.ranges();
        let steps = [64u32, 0, 12, 6][ranges.len() - 1] + 1;
        let count = steps.pow(ranges.len() as u32);
        let colour = |mut at: u32| {
            let component = |(low, high): &(f64, f64)| {
                let far = f64::from(at % steps) / f64::from(steps - 1);
                at /= steps;
                low + far * (high - low)
            };
            ranges.iter().map(component).collect()
        };
        (0..count).map(colour).collect()
    }

    /// **The light is what the bytes are rounded from**, and what a calculator reckons it as.
    #[test]
    fn a_calculator_has_the_light_that_a_colour_is_drawn_in() {
        let conversion = icc::Conversion::default();
        for space in spaces() {
            let reckoned = Function::PostScript {
                domain: space.ranges(),
                range: vec![(0.0, 1.0); 3],
                program: space.light_steps().expect("it can be reckoned"),
            };
            for colour in colours(&space) {
                let light = space.to_unrounded_light_in(&colour, conversion);
                let bytes = light.map(|channel| (channel * 255.0).round() as u8);
                assert_eq!(
                    <[u8; 3]>::from(space.to_rgb(&colour)),
                    bytes,
                    "{space:?} {colour:?}"
                );
                let found = reckoned.eval(&colour);
                for (channel, wanted) in light.into_iter().enumerate() {
                    let off = (found[channel] - wanted).abs();
                    assert!(off < 1e-12, "{space:?} {colour:?}: {found:?} is {light:?}");
                }
            }
        }
    }

    /// What leads to another space has the light of what it leads to there, and no calculator
    /// has it.
    #[test]
    fn what_leads_to_another_space_has_its_light() {
        let conversion = icc::Conversion::default();
        let white = [0.9505, 1.0, 1.089];
        let grey = ColorSpace::CalGray { white, gamma: 2.2 };
        let palette = ColorSpace::Indexed {
            base: Box::new(grey.clone()),
            lookup: vec![0, 51, 200],
            high: 2,
        };
        let spot = ColorSpace::Separation {
            components: 1,
            alternate: Box::new(grey.clone()),
            tint: Box::new(Function::Exponential {
                domain: (0.0, 1.0),
                c0: vec![0.0],
                c1: vec![0.2],
                n: 1.0,
            }),
            colorants: crate::Colorants::default(),
        };
        let wanted = grey.to_unrounded_light_in(&[0.2], conversion);
        for (space, colour) in [(palette, 1.0), (spot, 1.0)] {
            assert_eq!(space.light_steps(), None);
            assert_eq!(space.to_unrounded_light_in(&[colour], conversion), wanted);
        }
    }
}
