//! Blend modes (PDF 32000-1 11.3.5), in integers.
//!
//! A blend mode decides how a source colour combines with the backdrop it
//! lands on. `Normal` ignores the backdrop; every other mode is a function of
//! both, applied per channel for the twelve separable modes and across all
//! three at once for the four non-separable ones.
//!
//! **Everything here is integer arithmetic on 0..=255.** The spec writes these
//! in floating point over 0..=1, and translating them is where the mistakes
//! live — but ruling 4 wants byte-identical output across targets, and
//! `cargo xtask libm` cannot see a float that merely rounds differently. The
//! integers are not an optimisation; they are the determinism.
//!
//! This crate knows no PDF types (ruling 8), so the names here are its own
//! and the mapping from `/BM` lives in the content layer.
//!
//! **At sixteen bits** (`docs/design/sixteen-bit.md`, "The sixteen blend
//! modes") each mode is the same formula over 0..=65 535 — `mul16` for `mul`,
//! 65 535 for 255, the same branches and the same integer square root — and
//! its answer is held into the interval of the 8-bit mode's answer over the
//! top bytes ([`BlendMode::apply16`], [`BlendMode::apply_nonseparable16`]),
//! so its top byte is that answer and its low byte refines it.

/// How a source colour combines with its backdrop.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BlendMode {
    /// The source replaces the backdrop. The default, and the only mode
    /// that does not look at what is underneath.
    #[default]
    Normal,
    /// Darkens: the product of the two.
    Multiply,
    /// Lightens: the complement of the product of the complements.
    Screen,
    /// `Multiply` or `Screen`, depending on the *backdrop*.
    Overlay,
    /// The darker of the two.
    Darken,
    /// The lighter of the two.
    Lighten,
    /// Brightens the backdrop to reflect the source.
    ColorDodge,
    /// Darkens the backdrop to reflect the source.
    ColorBurn,
    /// `Multiply` or `Screen`, depending on the *source*.
    HardLight,
    /// A softer `HardLight`.
    SoftLight,
    /// The absolute difference.
    Difference,
    /// Like `Difference`, lower contrast.
    Exclusion,
    /// The source's hue, the backdrop's saturation and luminosity.
    Hue,
    /// The source's saturation, the backdrop's hue and luminosity.
    Saturation,
    /// The source's hue and saturation, the backdrop's luminosity.
    Color,
    /// The source's luminosity, the backdrop's hue and saturation.
    Luminosity,
}

/// `a * b / 255`, rounded.
fn mul(a: u32, b: u32) -> u32 {
    let product = a * b + 128;
    (product + (product >> 8)) >> 8
}

/// `a * b / 65 535`, rounded to nearest: [`mul`] at sixteen bits. 65 535 is
/// odd and `2·a·b` even, so the quotient is never a half. In `u64`.
fn mul16(a: u32, b: u32) -> u32 {
    ((u64::from(a) * u64::from(b) + 32_767) / 65_535) as u32
}

/// `value` held into the interval of the byte `today`,
/// `256·today ..= 256·today + 255`: the design's (A) at one answer.
fn hold(value: u32, today: u32) -> u32 {
    let low = 256 * today.min(255);
    value.clamp(low, low + 255)
}

/// A 16-bit value's top byte.
fn top(value: u32) -> u32 {
    value.min(65_535) >> 8
}

impl BlendMode {
    /// Whether this mode needs all three channels at once (11.3.5.3).
    #[must_use]
    pub fn is_nonseparable(self) -> bool {
        matches!(
            self,
            BlendMode::Hue | BlendMode::Saturation | BlendMode::Color | BlendMode::Luminosity
        )
    }

    /// One channel of a separable mode (11.3.5.2).
    ///
    /// `cb` is the backdrop, `cs` the source, both 0..=255. A non-separable
    /// mode returns the source here and is handled by
    /// [`BlendMode::apply_nonseparable`].
    #[must_use]
    pub fn apply(self, cb: u32, cs: u32) -> u32 {
        let (cb, cs) = (cb.min(255), cs.min(255));
        match self {
            BlendMode::Normal => cs,
            BlendMode::Multiply => mul(cb, cs),
            BlendMode::Screen => cb + cs - mul(cb, cs),
            // 11.3.5.2: Overlay is HardLight with the arguments swapped, and
            // writing it that way is how the two stay consistent.
            BlendMode::Overlay => BlendMode::HardLight.apply(cs, cb),
            BlendMode::Darken => cb.min(cs),
            BlendMode::Lighten => cb.max(cs),
            BlendMode::ColorDodge => {
                if cb == 0 {
                    0
                } else if cs >= 255 {
                    255
                } else {
                    (cb * 255 / (255 - cs)).min(255)
                }
            }
            BlendMode::ColorBurn => {
                if cb >= 255 {
                    255
                } else {
                    // 11.3.5: 1 - min(1, (1 - cb) / cs). A source of zero
                    // makes that quotient infinite, so the min is 1 and the
                    // result is 0 — the formula's own limit rather than a
                    // special case, which is why it is spelled as the
                    // division having no answer rather than as a branch.
                    255 - ((255 - cb) * 255).checked_div(cs).unwrap_or(255).min(255)
                }
            }
            BlendMode::HardLight => {
                if cs <= 127 {
                    mul(cb, 2 * cs)
                } else {
                    let s = 2 * cs - 255;
                    cb + s - mul(cb, s)
                }
            }
            BlendMode::SoftLight => soft_light(cb, cs),
            BlendMode::Difference => cb.abs_diff(cs),
            BlendMode::Exclusion => cb + cs - 2 * mul(cb, cs),
            _ => cs,
        }
    }

    /// All three channels of a non-separable mode (11.3.5.3).
    #[must_use]
    pub fn apply_nonseparable(self, cb: [u32; 3], cs: [u32; 3]) -> [u32; 3] {
        match self {
            BlendMode::Hue => set_lum(set_sat(cs, sat(cb)), lum(cb)),
            BlendMode::Saturation => set_lum(set_sat(cb, sat(cs)), lum(cb)),
            BlendMode::Color => set_lum(cs, lum(cb)),
            BlendMode::Luminosity => set_lum(cb, lum(cs)),
            _ => cs,
        }
    }

    /// One channel of a separable mode at sixteen bits
    /// (`docs/design/sixteen-bit.md`, "The sixteen blend modes"): 11.3.5.2's
    /// formula over `0..=65 535` — `mul16` for `mul`, 65 535 for 255,
    /// `HardLight` branching at `cs ≤ 32 767` where [`BlendMode::apply`]
    /// branches at `cs ≤ 127`, both the clause's `cs ≤ 0.5`, `ColorDodge`
    /// and `ColorBurn` dividing in `u64` with a zero divisor the formula's own
    /// limit — held to [`BlendMode::apply`] over the top bytes.
    #[must_use]
    pub fn apply16(self, cb: u32, cs: u32) -> u32 {
        let (cb, cs) = (cb.min(65_535), cs.min(65_535));
        hold(self.separable16(cb, cs), self.apply(top(cb), top(cs)))
    }

    /// [`BlendMode::apply16`]'s formula, before it is held.
    fn separable16(self, cb: u32, cs: u32) -> u32 {
        match self {
            BlendMode::Normal => cs,
            BlendMode::Multiply => mul16(cb, cs),
            BlendMode::Screen => cb + cs - mul16(cb, cs),
            BlendMode::Overlay => BlendMode::HardLight.separable16(cs, cb),
            BlendMode::Darken => cb.min(cs),
            BlendMode::Lighten => cb.max(cs),
            BlendMode::ColorDodge => {
                if cb == 0 {
                    0
                } else if cs >= 65_535 {
                    65_535
                } else {
                    (u64::from(cb) * 65_535 / u64::from(65_535 - cs)).min(65_535) as u32
                }
            }
            BlendMode::ColorBurn => {
                if cb >= 65_535 {
                    65_535
                } else {
                    let quotient = (u64::from(65_535 - cb) * 65_535)
                        .checked_div(u64::from(cs))
                        .unwrap_or(65_535)
                        .min(65_535);
                    65_535 - quotient as u32
                }
            }
            BlendMode::HardLight => {
                if cs <= 32_767 {
                    mul16(cb, 2 * cs)
                } else {
                    let s = 2 * cs - 65_535;
                    cb + s - mul16(cb, s)
                }
            }
            BlendMode::SoftLight => soft_light16(cb, cs),
            BlendMode::Difference => cb.abs_diff(cs),
            BlendMode::Exclusion => cb + cs - 2 * mul16(cb, cs),
            _ => cs,
        }
    }

    /// All three channels of a non-separable mode at sixteen bits
    /// (11.3.5.3): `Lum` with the clause's 0.3, 0.59 and 0.11 as 300, 590
    /// and 110 over 1 000, never `Color::luma`'s weights; `ClipColor`,
    /// `SetLum`, `Sat` and `SetSat` in `i64`, bounded by 65 535 — each
    /// channel held to [`BlendMode::apply_nonseparable`] over the top bytes.
    #[must_use]
    pub fn apply_nonseparable16(self, cb: [u32; 3], cs: [u32; 3]) -> [u32; 3] {
        let (cb, cs) = (cb.map(|v| v.min(65_535)), cs.map(|v| v.min(65_535)));
        let today = self.apply_nonseparable(cb.map(top), cs.map(top));
        let wide = match self {
            BlendMode::Hue => set_lum16(set_sat16(cs, sat16(cb)), lum16(cb)),
            BlendMode::Saturation => set_lum16(set_sat16(cb, sat16(cs)), lum16(cb)),
            BlendMode::Color => set_lum16(cs, lum16(cb)),
            BlendMode::Luminosity => set_lum16(cb, lum16(cs)),
            _ => cs,
        };
        [
            hold(wide[0], today[0]),
            hold(wide[1], today[1]),
            hold(wide[2], today[2]),
        ]
    }
}

/// [`soft_light`] at sixteen bits: `D(x)`'s cubic with its constants at
/// 65 535, below a quarter, and `isqrt(x·65 535)` above it, integer Newton
/// as at eight bits. In `u64`: the cubic's product is under `2^51`.
fn soft_light16(cb: u32, cs: u32) -> u32 {
    let d = |x: u32| -> u32 {
        if x <= 16_383 {
            let (x, one) = (u64::from(x), 65_535u64);
            let quadratic = 16 * x * x + 4 * one * one - 12 * one * x;
            ((quadratic * x + one * one / 2) / (one * one)) as u32
        } else {
            isqrt64(u64::from(x) * 65_535) as u32
        }
    };
    if cs <= 32_767 {
        let s = 65_535 - 2 * cs;
        cb.saturating_sub(mul16(mul16(s, cb), 65_535 - cb))
    } else {
        let s = 2 * cs - 65_535;
        cb + mul16(s, d(cb).saturating_sub(cb))
    }
}

/// [`isqrt`] over `u64`.
fn isqrt64(value: u64) -> u64 {
    if value == 0 {
        return 0;
    }
    let mut guess = value;
    let mut next = guess.div_ceil(2);
    while next < guess {
        guess = next;
        next = (guess + value / guess) / 2;
    }
    guess
}

/// [`lum`] at sixteen bits.
fn lum16(c: [u32; 3]) -> u32 {
    ((300 * u64::from(c[0]) + 590 * u64::from(c[1]) + 110 * u64::from(c[2]) + 500) / 1000) as u32
}

/// [`clip_color`] at sixteen bits, in `i64`.
fn clip_color16(mut c: [i64; 3]) -> [u32; 3] {
    let l = (300 * c[0] + 590 * c[1] + 110 * c[2] + 500) / 1000;
    let n = c[0].min(c[1]).min(c[2]);
    let x = c[0].max(c[1]).max(c[2]);
    if n < 0 && l != n {
        for v in &mut c {
            *v = l + (*v - l) * l / (l - n);
        }
    }
    if x > 65_535 && x != l {
        for v in &mut c {
            *v = l + (*v - l) * (65_535 - l) / (x - l);
        }
    }
    c.map(|v| v.clamp(0, 65_535) as u32)
}

/// [`set_lum`] at sixteen bits.
fn set_lum16(c: [u32; 3], l: u32) -> [u32; 3] {
    let d = i64::from(l) - i64::from(lum16(c));
    clip_color16(c.map(|v| i64::from(v) + d))
}

/// [`sat`] at sixteen bits.
fn sat16(c: [u32; 3]) -> u32 {
    c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2])
}

/// [`set_sat`] at sixteen bits, the middle channel's quotient in `u64`.
fn set_sat16(c: [u32; 3], s: u32) -> [u32; 3] {
    let mut order = [0usize, 1, 2];
    order.sort_by_key(|&i| c[i]);
    let (min, mid, max) = (order[0], order[1], order[2]);
    let mut out = [0u32; 3];
    if c[max] > c[min] {
        out[mid] = (u64::from(c[mid] - c[min]) * u64::from(s) / u64::from(c[max] - c[min])) as u32;
        out[max] = s;
    }
    out
}

/// 11.3.5.2's `B(cb, cs)` for SoftLight.
fn soft_light(cb: u32, cs: u32) -> u32 {
    // The spec's D(x) has a square root in one branch. Integer Newton is used
    // rather than `f64::sqrt` — which *is* correctly rounded and would be
    // legal — so that this file has no floating point at all and cannot
    // acquire any by accident.
    let d = |x: u32| -> u32 {
        if x <= 63 {
            // ((16x − 12)x + 4)x, with x in 0..=1 scaled to 0..=255: over
            // 255³, (16x² − 12·255·x + 4·255²)·x. `16x − 12` is negative for
            // every x here, so it cannot stand alone in unsigned arithmetic —
            // held at zero it made D(x) 4x — but the quadratic it sits in has
            // a negative discriminant and is positive for every x.
            let quadratic = 16 * x * x + 4 * 255 * 255 - 12 * 255 * x;
            (quadratic * x + 255 * 255 / 2) / (255 * 255)
        } else {
            isqrt(x * 255)
        }
    };

    if cs <= 127 {
        let s = 255 - 2 * cs;
        cb.saturating_sub(mul(mul(s, cb), 255 - cb))
    } else {
        let s = 2 * cs - 255;
        cb + mul(s, d(cb).saturating_sub(cb))
    }
}

/// Integer square root, so this module needs no floating point.
fn isqrt(value: u32) -> u32 {
    if value == 0 {
        return 0;
    }
    let mut guess = value;
    let mut next = guess.div_ceil(2);
    while next < guess {
        guess = next;
        next = (guess + value / guess) / 2;
    }
    guess
}

/// 11.3.5.3 `Lum`.
///
/// The coefficients are the spec's own 0.3 / 0.59 / 0.11, not Rec.601's
/// 0.299 / 0.587 / 0.114. They differ in the third digit, which is invisible
/// on any one pixel and is the difference between matching a reference
/// renderer and not.
fn lum(c: [u32; 3]) -> u32 {
    (300 * c[0] + 590 * c[1] + 110 * c[2] + 500) / 1000
}

/// 11.3.5.3 `ClipColor`, which pulls an out-of-range colour back without
/// changing its luminosity.
fn clip_color(mut c: [i32; 3]) -> [u32; 3] {
    let l = (300 * c[0] + 590 * c[1] + 110 * c[2] + 500) / 1000;
    let n = c[0].min(c[1]).min(c[2]);
    let x = c[0].max(c[1]).max(c[2]);

    if n < 0 && l != n {
        for v in &mut c {
            *v = l + (*v - l) * l / (l - n);
        }
    }
    if x > 255 && x != l {
        for v in &mut c {
            *v = l + (*v - l) * (255 - l) / (x - l);
        }
    }
    [
        c[0].clamp(0, 255) as u32,
        c[1].clamp(0, 255) as u32,
        c[2].clamp(0, 255) as u32,
    ]
}

/// 11.3.5.3 `SetLum`.
fn set_lum(c: [u32; 3], l: u32) -> [u32; 3] {
    let d = l as i32 - lum(c) as i32;
    clip_color([c[0] as i32 + d, c[1] as i32 + d, c[2] as i32 + d])
}

/// 11.3.5.3 `Sat`: the spread between the largest and smallest channel.
fn sat(c: [u32; 3]) -> u32 {
    c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2])
}

/// 11.3.5.3 `SetSat`.
fn set_sat(c: [u32; 3], s: u32) -> [u32; 3] {
    // The spec names the channels by rank rather than by index, so the
    // indices are recovered first and written back at the end.
    let mut order = [0usize, 1, 2];
    order.sort_by_key(|&i| c[i]);
    let (min, mid, max) = (order[0], order[1], order[2]);

    let mut out = [0u32; 3];
    if c[max] > c[min] {
        out[mid] = (c[mid] - c[min]) * s / (c[max] - c[min]);
        out[max] = s;
    }
    // `out[min]` stays zero, which is what the spec sets it to.
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `Normal` must be exactly the source, or every existing golden moves.
    #[test]
    fn normal_ignores_the_backdrop() {
        for cb in [0u32, 1, 127, 254, 255] {
            for cs in [0u32, 1, 127, 254, 255] {
                assert_eq!(BlendMode::Normal.apply(cb, cs), cs);
            }
        }
    }

    /// The endpoints every separable mode has to honour: blending with white
    /// or black is where a mistranslated formula shows up as a visible
    /// inversion rather than as a subtle shift.
    #[test]
    fn the_separable_modes_hold_at_their_endpoints() {
        use BlendMode::*;
        assert_eq!(Multiply.apply(255, 128), 128, "white backdrop is neutral");
        assert_eq!(Multiply.apply(0, 200), 0, "black backdrop absorbs");
        assert_eq!(Screen.apply(0, 128), 128, "black backdrop is neutral");
        assert_eq!(Screen.apply(255, 40), 255, "white backdrop saturates");

        assert_eq!(Darken.apply(60, 200), 60);
        assert_eq!(Lighten.apply(60, 200), 200);
        assert_eq!(Difference.apply(200, 60), 140);
        assert_eq!(Difference.apply(60, 200), 140, "and it is symmetric");
        assert_eq!(Exclusion.apply(255, 255), 0);
        assert_eq!(Exclusion.apply(0, 0), 0);

        assert_eq!(ColorDodge.apply(0, 200), 0, "a black backdrop stays black");
        assert_eq!(ColorDodge.apply(100, 255), 255, "a white source blows out");
        assert_eq!(ColorBurn.apply(255, 100), 255, "a white backdrop stays");
        assert_eq!(ColorBurn.apply(100, 0), 0, "a black source burns to black");
    }

    /// 11.3.5.2 defines Overlay as HardLight with the arguments swapped. If
    /// the two ever disagree, one of them has been rewritten by hand.
    #[test]
    fn overlay_is_hardlight_with_its_arguments_swapped() {
        for cb in (0..=255).step_by(5) {
            for cs in (0..=255).step_by(5) {
                assert_eq!(
                    BlendMode::Overlay.apply(cb, cs),
                    BlendMode::HardLight.apply(cs, cb),
                    "at backdrop {cb}, source {cs}"
                );
            }
        }
    }

    /// Every mode must stay inside the representable range for every input.
    /// An overflow here is a wrapped channel, which looks like a completely
    /// different colour rather than a slightly wrong one.
    #[test]
    fn no_mode_leaves_the_range() {
        let modes = [
            BlendMode::Normal,
            BlendMode::Multiply,
            BlendMode::Screen,
            BlendMode::Overlay,
            BlendMode::Darken,
            BlendMode::Lighten,
            BlendMode::ColorDodge,
            BlendMode::ColorBurn,
            BlendMode::HardLight,
            BlendMode::SoftLight,
            BlendMode::Difference,
            BlendMode::Exclusion,
        ];
        for mode in modes {
            for cb in 0..=255u32 {
                for cs in 0..=255u32 {
                    let out = mode.apply(cb, cs);
                    assert!(out <= 255, "{mode:?} at ({cb}, {cs}) gave {out}");
                }
            }
        }
    }

    /// A grey source blended into a grey backdrop with SoftLight must stay
    /// grey and must not invert — the branch boundary at 127 is where the
    /// spec's two cases meet and where an off-by-one shows as a seam.
    #[test]
    fn soft_light_is_continuous_across_its_branch() {
        let below = BlendMode::SoftLight.apply(128, 127);
        let above = BlendMode::SoftLight.apply(128, 128);
        assert!(
            below.abs_diff(above) <= 2,
            "no seam at the branch: {below} then {above}"
        );
        assert_eq!(
            BlendMode::SoftLight.apply(128, 127),
            128,
            "a mid source leaves the backdrop alone"
        );
    }

    /// SoftLight's `D(x)` up to a quarter is 11.3.5.2's polynomial,
    /// `((16x − 12)x + 4)x`, whose first factor is negative there: under a
    /// source above a half, every dark backdrop blends to within a level of
    /// `cb + (2cs − 1)(D(cb) − cb)` worked out exactly, the factor's sign kept
    /// as the formula writes it.
    #[test]
    fn soft_light_follows_the_polynomial_on_a_dark_backdrop() {
        let whole = 255 * 255 * 255i64;
        for cb in 0..=63i64 {
            // D(cb / 255) · 255³, as written.
            let d = ((16 * cb - 12 * 255) * cb + 4 * 255 * 255) * cb;
            for cs in 128..=255i64 {
                // B · 255 · 255³ = cb · 255³ + (2cs − 255)(D · 255³ − cb · 255²).
                let scaled = cb * whole + (2 * cs - 255) * (d - cb * 255 * 255);
                let expected = (scaled + whole / 2) / whole;
                let got = i64::from(BlendMode::SoftLight.apply(cb as u32, cs as u32));
                assert!(
                    (got - expected).abs() <= 1,
                    "backdrop {cb}, source {cs}: {got}, not {expected}"
                );
            }
        }
    }

    #[test]
    fn luminosity_uses_the_specs_coefficients_not_rec_601() {
        // Pure blue: 0.11 rather than 0.114.
        assert_eq!(lum([0, 0, 255]), 28);
        assert_eq!(lum([255, 255, 255]), 255);
        assert_eq!(lum([0, 0, 0]), 0);
    }

    /// The four non-separable modes each take some attributes from the source
    /// and the rest from the backdrop. Taking the wrong ones produces a
    /// plausible image in the wrong colours.
    #[test]
    fn the_non_separable_modes_take_what_they_should() {
        let backdrop = [200u32, 100, 50];
        let source = [50u32, 100, 200];

        let luminosity = BlendMode::Luminosity.apply_nonseparable(backdrop, source);
        assert_eq!(
            lum(luminosity),
            lum(source),
            "Luminosity takes the source's brightness"
        );

        let color = BlendMode::Color.apply_nonseparable(backdrop, source);
        assert_eq!(
            lum(color),
            lum(backdrop),
            "Color keeps the backdrop's brightness"
        );

        let saturation = BlendMode::Saturation.apply_nonseparable(backdrop, source);
        assert_eq!(
            lum(saturation),
            lum(backdrop),
            "Saturation keeps it as well"
        );
    }

    #[test]
    fn non_separable_modes_stay_in_range() {
        for &cb in &[[0u32, 0, 0], [255, 255, 255], [200, 30, 90], [1, 254, 128]] {
            for &cs in &[
                [0u32, 0, 0],
                [255, 255, 255],
                [10, 240, 60],
                [128, 128, 128],
            ] {
                for mode in [
                    BlendMode::Hue,
                    BlendMode::Saturation,
                    BlendMode::Color,
                    BlendMode::Luminosity,
                ] {
                    let out = mode.apply_nonseparable(cb, cs);
                    assert!(
                        out.iter().all(|v| *v <= 255),
                        "{mode:?} on {cb:?} / {cs:?} gave {out:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_integer_square_root_is_the_square_root() {
        for value in [0u32, 1, 2, 3, 4, 100, 255, 65_025, 1_000_000] {
            let root = isqrt(value);
            assert!(root * root <= value, "{root}^2 <= {value}");
            assert!(
                (root + 1) * (root + 1) > value,
                "and ({root}+1)^2 > {value}"
            );
        }
    }

    /// The twelve separable modes.
    const SEPARABLE: [BlendMode; 12] = [
        BlendMode::Normal,
        BlendMode::Multiply,
        BlendMode::Screen,
        BlendMode::Overlay,
        BlendMode::Darken,
        BlendMode::Lighten,
        BlendMode::ColorDodge,
        BlendMode::ColorBurn,
        BlendMode::HardLight,
        BlendMode::SoftLight,
        BlendMode::Difference,
        BlendMode::Exclusion,
    ];

    /// The four non-separable modes.
    const NONSEPARABLE: [BlendMode; 4] = [
        BlendMode::Hue,
        BlendMode::Saturation,
        BlendMode::Color,
        BlendMode::Luminosity,
    ];

    /// **Every mode at sixteen bits tops out at its 8-bit value**
    /// (`docs/design/sixteen-bit.md`, RC-07.4): over every pair of 8-bit
    /// operands, widened as the design widens a byte (`257·b`) and with
    /// other low bytes beneath them, each separable mode's top byte is
    /// [`BlendMode::apply`]'s answer; and over a grid of colours a fifth of
    /// the range apart, each non-separable mode's top bytes are
    /// [`BlendMode::apply_nonseparable`]'s.
    #[test]
    fn every_mode_at_sixteen_bits_tops_out_at_its_eight_bit_value() {
        let widen = |v: u32| 257 * v;
        for mode in SEPARABLE {
            for cb in 0..=255u32 {
                for cs in 0..=255u32 {
                    let today = mode.apply(cb, cs);
                    for (low_b, low_s) in [(cb, cs), (0, 255), (255, 0), (128, 77)] {
                        let wide = mode.apply16(256 * cb + low_b, 256 * cs + low_s);
                        assert_eq!(
                            wide >> 8,
                            today,
                            "{mode:?} at {cb}, {cs} (low bytes {low_b}, {low_s})"
                        );
                    }
                    assert_eq!(mode.apply16(widen(cb), widen(cs)) >> 8, today);
                }
            }
        }
        let grid = [0u32, 1, 51, 102, 127, 128, 153, 204, 254, 255];
        let mut colours: Vec<[u32; 3]> = Vec::new();
        for &r in &grid {
            for &g in &grid {
                for &b in &grid {
                    colours.push([r, g, b]);
                }
            }
        }
        for mode in NONSEPARABLE {
            for cb in &colours {
                for cs in colours.iter().step_by(7) {
                    let today = mode.apply_nonseparable(*cb, *cs);
                    let wide = mode.apply_nonseparable16(cb.map(widen), cs.map(widen));
                    assert_eq!(wide.map(|v| v >> 8), today, "{mode:?} at {cb:?}, {cs:?}");
                }
            }
        }
    }

    /// 11.3.5.2's separable `B(cb, cs)` over `0..=1`, in `f64`, as the
    /// clause writes it.
    fn clause(mode: BlendMode, cb: f64, cs: f64) -> f64 {
        let hard_light = |cb: f64, cs: f64| {
            if cs <= 0.5 {
                cb * 2.0 * cs
            } else {
                let s = 2.0 * cs - 1.0;
                cb + s - cb * s
            }
        };
        match mode {
            BlendMode::Normal => cs,
            BlendMode::Multiply => cb * cs,
            BlendMode::Screen => cb + cs - cb * cs,
            BlendMode::Overlay => hard_light(cs, cb),
            BlendMode::Darken => cb.min(cs),
            BlendMode::Lighten => cb.max(cs),
            BlendMode::ColorDodge => {
                if cb == 0.0 {
                    0.0
                } else if cs >= 1.0 {
                    1.0
                } else {
                    (cb / (1.0 - cs)).min(1.0)
                }
            }
            BlendMode::ColorBurn => {
                if cb >= 1.0 {
                    1.0
                } else if cs == 0.0 {
                    0.0
                } else {
                    1.0 - ((1.0 - cb) / cs).min(1.0)
                }
            }
            BlendMode::HardLight => hard_light(cb, cs),
            BlendMode::SoftLight => {
                let d = |x: f64| {
                    if x <= 0.25 {
                        ((16.0 * x - 12.0) * x + 4.0) * x
                    } else {
                        x.sqrt()
                    }
                };
                if cs <= 0.5 {
                    cb - (1.0 - 2.0 * cs) * cb * (1.0 - cb)
                } else {
                    cb + (2.0 * cs - 1.0) * (d(cb) - cb)
                }
            }
            BlendMode::Difference => (cb - cs).abs(),
            BlendMode::Exclusion => cb + cs - 2.0 * cb * cs,
            _ => cs,
        }
    }

    /// 11.3.5.3's non-separable modes over `0..=1`, in `f64`, as the clause
    /// writes them, `SetLum`'s difference moved by `shift`: the common shift
    /// an integer evaluation's roundings before `ClipColor` amount to.
    fn clause_nonseparable(mode: BlendMode, cb: [f64; 3], cs: [f64; 3], shift: f64) -> [f64; 3] {
        let lum = |c: [f64; 3]| 0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2];
        let clip = |c: [f64; 3]| {
            let l = lum(c);
            let n = c[0].min(c[1]).min(c[2]);
            let x = c[0].max(c[1]).max(c[2]);
            let mut c = c;
            if n < 0.0 {
                c = c.map(|v| l + (v - l) * l / (l - n));
            }
            if x > 1.0 {
                c = c.map(|v| l + (v - l) * (1.0 - l) / (x - l));
            }
            c
        };
        let set_lum = |c: [f64; 3], l: f64| {
            let d = l - lum(c) + shift;
            clip(c.map(|v| v + d))
        };
        let sat = |c: [f64; 3]| c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2]);
        let set_sat = |c: [f64; 3], s: f64| {
            let mut order = [0usize, 1, 2];
            order.sort_by(|&a, &b| c[a].total_cmp(&c[b]));
            let (min, mid, max) = (order[0], order[1], order[2]);
            let mut out = [0.0; 3];
            if c[max] > c[min] {
                out[mid] = (c[mid] - c[min]) * s / (c[max] - c[min]);
                out[max] = s;
            }
            out
        };
        match mode {
            BlendMode::Hue => set_lum(set_sat(cs, sat(cb)), lum(cb)),
            BlendMode::Saturation => set_lum(set_sat(cb, sat(cs)), lum(cb)),
            BlendMode::Color => set_lum(cs, lum(cb)),
            BlendMode::Luminosity => set_lum(cb, lum(cs)),
            _ => cs,
        }
    }

    /// **The 16-bit modes follow 11.3.5's formulas**: at 16-bit operands —
    /// the ends, the branch points of `HardLight`, `SoftLight` and its
    /// `D(x)`, and a sweep across the range — each mode's answer is the
    /// clause's formula evaluated here in `f64`, rounded to sixteen bits and
    /// held to the 8-bit mode's answer over the top bytes, within the
    /// rounding its integer steps take: a unit for the products and
    /// quotients and two for `SoftLight`'s cubic and square root. A
    /// non-separable mode's roundings before `ClipColor` — `Lum`'s, each half
    /// a unit, and `SetSat`'s quotient, under one — move the colour it clips
    /// by at most three units together, and `ClipColor` scales such a shift
    /// by `(C − L)/(L − n)` or `(C − L)/(x − L)` at that colour: the bound is
    /// that shift carried through the clause at the sample, evaluated here,
    /// and a unit for each of `ClipColor`'s two quotients.
    #[test]
    fn the_sixteen_bit_modes_follow_11_3_5_s_formulas() {
        let mut operands: Vec<u32> = vec![
            0, 1, 255, 256, 4_097, 16_383, 16_384, 32_767, 32_768, 40_000, 65_279, 65_534, 65_535,
        ];
        operands.extend((0..=65_535).step_by(1_021));
        let held = |value: f64, today: u32| {
            let low = 256 * today;
            (value.round().clamp(0.0, 65_535.0) as u32).clamp(low, low + 255)
        };
        for mode in SEPARABLE {
            let tolerance = if mode == BlendMode::SoftLight { 2 } else { 1 };
            for &cb in &operands {
                for &cs in &operands {
                    let exact = clause(mode, f64::from(cb) / 65_535.0, f64::from(cs) / 65_535.0);
                    let expected = held(exact * 65_535.0, mode.apply(cb >> 8, cs >> 8));
                    let got = mode.apply16(cb, cs);
                    assert!(
                        got.abs_diff(expected) <= tolerance,
                        "{mode:?} at {cb}, {cs}: {got}, the clause {expected}"
                    );
                }
            }
        }
        let levels = [0u32, 5_000, 16_384, 32_767, 40_000, 52_000, 65_535];
        let mut colours: Vec<[u32; 3]> = Vec::new();
        for &r in &levels {
            for &g in &levels {
                for &b in &levels {
                    colours.push([r, g, b]);
                }
            }
        }
        for mode in NONSEPARABLE {
            for cb in &colours {
                for cs in &colours {
                    let unit = |c: [u32; 3]| c.map(|v| f64::from(v) / 65_535.0);
                    let exact = clause_nonseparable(mode, unit(*cb), unit(*cs), 0.0);
                    let carried = [-3.0, 3.0].map(|units: f64| {
                        clause_nonseparable(mode, unit(*cb), unit(*cs), units / 65_535.0)
                    });
                    let today = mode.apply_nonseparable(cb.map(|v| v >> 8), cs.map(|v| v >> 8));
                    let got = mode.apply_nonseparable16(*cb, *cs);
                    for c in 0..3 {
                        let expected = held(exact[c] * 65_535.0, today[c]);
                        let shift = carried
                            .iter()
                            .map(|moved| (moved[c] - exact[c]).abs() * 65_535.0)
                            .fold(0.0, f64::max);
                        let bound = (shift + 2.0).ceil() as u32;
                        assert!(
                            got[c].abs_diff(expected) <= bound,
                            "{mode:?} at {cb:?}, {cs:?}: channel {c} is {}, the clause {expected}, \
                             past the bound of {bound}",
                            got[c]
                        );
                    }
                }
            }
        }
    }
}
