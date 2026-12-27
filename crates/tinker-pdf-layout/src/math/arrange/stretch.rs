//! Growing a glyph to a size: MathML Core 5.3, over what a face states of it
//! ([`Construction`]).

use super::Size;
use crate::metrics::{Assembly, AssemblyPart, Construction, MathGlyph, StretchAxis};
use crate::MathPart;

/// What a glyph was grown to, its left edge and its baseline at nought.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Shaped {
    /// The glyphs drawn, or none where it is the glyph itself.
    pub parts: Vec<MathPart>,
    pub size: Size,
    /// Whether it stops short of what it was grown to at the cap on its
    /// glyphs.
    pub capped: bool,
}

impl Shaped {
    /// The glyph itself, whose box is `size`.
    pub fn own(size: Size) -> Shaped {
        Shaped {
            parts: Vec::new(),
            size,
            capped: false,
        }
    }

    /// The same drawn `by` times as large.
    pub fn scaled(mut self, by: f64) -> Shaped {
        for part in &mut self.parts {
            part.x *= by;
            part.y *= by;
        }
        self.size = Size {
            width: self.size.width * by,
            ascent: self.size.ascent * by,
            descent: self.size.descent * by,
            ink_ascent: self.size.ink_ascent * by,
            ink_descent: self.size.ink_descent * by,
            italic: self.size.italic * by,
            accent: self.size.accent.map(|accent| accent * by),
        };
        self
    }
}

/// How large a box is along an axis.
pub(super) fn along(size: Size, axis: StretchAxis) -> f64 {
    match axis {
        StretchAxis::Inline => size.width,
        StretchAxis::Block => size.ascent + size.descent,
    }
}

/// One of the sizes the face has of `glyph`, whose own box is `own`.
fn ready(
    glyph: MathGlyph,
    size: MathGlyph,
    own: Size,
    boxes: &dyn Fn(MathGlyph) -> Size,
) -> Shaped {
    if size == glyph {
        return Shaped::own(own);
    }
    Shaped {
        parts: vec![MathPart {
            glyph: size,
            x: 0.0,
            y: 0.0,
        }],
        size: boxes(size),
        capped: false,
    }
}

/// 5.3.2's algorithm to shape a stretchy glyph to the dimension `target`: the
/// glyph itself, whose box is `own`, where it reaches; the first of the face's
/// sizes that does; the assembly; or the last of those there was.
pub(super) fn shape(
    construction: &Construction,
    (glyph, own): (MathGlyph, Size),
    axis: StretchAxis,
    target: f64,
    most: usize,
    boxes: &dyn Fn(MathGlyph) -> Size,
) -> Shaped {
    if along(own, axis) >= target {
        return Shaped::own(own);
    }
    let size = |(size, _): &(MathGlyph, f64)| ready(glyph, *size, own, boxes);
    let sizes = &construction.sizes;
    if let Some(reaches) = sizes.iter().find(|(_, measure)| *measure >= target) {
        return size(reaches);
    }
    construction
        .assembly
        .as_ref()
        .and_then(|assembly| build(assembly, axis, target, most, boxes))
        .or_else(|| sizes.last().map(size))
        .unwrap_or_else(|| Shaped::own(own))
}

/// 3.2.4.3's large operator: the first size at least `least` tall, or the
/// largest that is not the glyph itself. `None` where that is what to draw.
pub(super) fn display_size(
    construction: &Construction,
    glyph: MathGlyph,
    least: f64,
    boxes: &dyn Fn(MathGlyph) -> Size,
) -> Option<Shaped> {
    let sizes = &construction.sizes;
    let (size, _) = sizes
        .iter()
        .find(|(_, measure)| *measure >= least)
        .or_else(|| sizes.iter().rev().find(|(size, _)| *size != glyph))?;
    (*size != glyph).then(|| ready(glyph, *size, Size::default(), boxes))
}

/// 5.3.1's assembly for the stretch size `target`: each extender repeated as
/// often as reaches it with the least overlap the joints may have, and then
/// every joint overlapped alike by as much as still does, of `most` glyphs at the
/// most. `None` for one that repeating its extenders does not make larger.
///
/// The overlap is bounded by the connectors that meet, which an assembly's
/// outer ends are not among, and one shorter than the least overlap overlaps by
/// what it has (`docs/design/mathml.md`, the table of readings).
pub(super) fn build(
    assembly: &Assembly,
    axis: StretchAxis,
    target: f64,
    most: usize,
    boxes: &dyn Fn(MathGlyph) -> Size,
) -> Option<Shaped> {
    let measure = |extender: bool| {
        let parts = assembly.parts.iter();
        parts
            .filter(|part| part.extender == extender)
            .fold((0usize, 0.0), |(count, size), part| {
                (count + 1, size + part.measure)
            })
    };
    let (extenders, extender_size) = measure(true);
    let (others, other_size) = measure(false);
    if extenders == 0 || others > most {
        return None;
    }
    // The shortest connector that meets another, each extender drawn so often.
    let connector = |times: usize| {
        let drawn = assembly
            .parts
            .iter()
            .filter(|part| times > 0 || !part.extender);
        let itself = |part: &&AssemblyPart| times > 1 && part.extender;
        let repeated = drawn.clone().filter(itself).map(|part| (part, part));
        drawn
            .clone()
            .zip(drawn.skip(1))
            .chain(repeated)
            .map(|(before, after)| before.end.min(after.start))
            .fold(f64::INFINITY, f64::min)
            .max(0.0)
    };
    let joints = |times: usize| (others + times * extenders).saturating_sub(1) as f64;
    let laid_out = |times: usize| other_size + times as f64 * extender_size;
    let least = |times: usize| assembly.min_overlap.min(connector(times));
    // What one more of each extender adds.
    let adds = extender_size - least(2) * extenders as f64;
    if !(adds > 0.0 && adds.is_finite()) {
        return None;
    }
    // The fewest that reach: one or none, which have joints of their own, or
    // what is short of the target over what each more adds. Some of it is
    // drawn, whatever the target.
    let first = usize::from(others == 0);
    let few = (first..2).find(|&times| laid_out(times) - least(times) * joints(times) >= target);
    let needed = match few {
        Some(times) => times as f64,
        None => {
            let short = target - other_size + least(2) * (others as f64 - 1.0);
            (short / adds).ceil().max(2.0)
        }
    };
    let most = (most - others) / extenders;
    let capped = needed > most as f64;
    let times = if capped { most } else { needed as usize };

    let order: Vec<usize> = assembly
        .parts
        .iter()
        .enumerate()
        .flat_map(|(at, part)| std::iter::repeat_n(at, if part.extender { times } else { 1 }))
        .collect();
    if order.is_empty() {
        return None;
    }
    let overlap = if order.len() > 1 {
        ((laid_out(times) - target) / joints(times))
            .max(least(times))
            .min(connector(times))
    } else {
        0.0
    };
    let reach = laid_out(times) - overlap * joints(times);

    let sizes: Vec<Size> = assembly
        .parts
        .iter()
        .map(|part| boxes(part.glyph))
        .collect();
    let mut parts = Vec::with_capacity(order.len());
    let mut from = 0.0;
    for at in order {
        let part = assembly.parts[at];
        let (x, y) = match axis {
            StretchAxis::Inline => (from, 0.0),
            // From the bottom up, by the glyph's own lower edge.
            StretchAxis::Block => (0.0, -(from + sizes[at].descent)),
        };
        parts.push(MathPart {
            glyph: part.glyph,
            x,
            y,
        });
        from += part.measure - overlap;
    }
    let most = |of: fn(&Size) -> f64| sizes.iter().map(of).fold(f64::NEG_INFINITY, f64::max);
    let size = match axis {
        StretchAxis::Inline => Size::plain(reach, most(|s| s.ascent), most(|s| s.descent)),
        StretchAxis::Block => Size::plain(most(|s| s.width), reach, 0.0),
    };
    Some(Shaped {
        parts,
        size: Size {
            italic: assembly.italic,
            ..size
        },
        capped,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::limits::MAX_MATH_ASSEMBLY_GLYPHS;

    /// What grows, and what it grows into.
    const OWN: MathGlyph = MathGlyph::Char('(');

    fn glyph(id: u16) -> MathGlyph {
        MathGlyph::Glyph { of: '(', id }
    }

    fn id(glyph: MathGlyph) -> u16 {
        match glyph {
            MathGlyph::Glyph { id, .. } => id,
            MathGlyph::Char(c) => panic!("{c:?} is drawn with no glyph of its own"),
        }
    }

    fn part(id: u16, measure: f64, (start, end): (f64, f64), extender: bool) -> AssemblyPart {
        AssemblyPart {
            glyph: glyph(id),
            measure,
            start,
            end,
            extender,
        }
    }

    /// A fence: a foot, a repeated bar and a head, the outer ends meeting
    /// nothing.
    fn fence() -> Assembly {
        Assembly {
            parts: vec![
                part(1, 10.0, (0.0, 4.0), false),
                part(2, 8.0, (6.0, 6.0), true),
                part(3, 10.0, (4.0, 0.0), false),
            ],
            min_overlap: 1.0,
            italic: 0.5,
        }
    }

    /// Each glyph is five wide, a quarter of its measure below the baseline.
    fn boxes(glyph: MathGlyph) -> Size {
        let measure = match id(glyph) {
            1 | 3 => 10.0,
            2 => 8.0,
            8 => 12.0,
            9 => 16.0,
            other => panic!("{other:?} is in no construction"),
        };
        Size {
            italic: if measure == 16.0 { 0.75 } else { 0.0 },
            ..Size::plain(5.0, measure * 0.75, measure * 0.25)
        }
    }

    fn own() -> Size {
        Size::plain(4.0, 7.0, 2.0)
    }

    fn ids(shaped: &Shaped) -> Vec<u16> {
        shaped.parts.iter().map(|part| id(part.glyph)).collect()
    }

    /// The sizes in turn, then the assembly, by arithmetic from the figures
    /// above: with `r` bars the parts at the least overlap reach
    /// `20 + 8r - (1 + r)`, `19 + 7r`, so a target of 30 takes two, whose 36
    /// is brought back to 30 by three joints of 2 each.
    #[test]
    fn a_glyph_grows_through_its_sizes_and_then_its_parts() {
        let construction = Construction {
            sizes: vec![(OWN, 9.0), (glyph(8), 12.0), (glyph(9), 16.0)],
            assembly: Some(fence()),
        };
        let grown = |target| {
            shape(
                &construction,
                (OWN, own()),
                StretchAxis::Block,
                target,
                MAX_MATH_ASSEMBLY_GLYPHS,
                &boxes,
            )
        };
        assert_eq!(grown(9.0), Shaped::own(own()), "the glyph itself reaches");
        assert_eq!(ids(&grown(9.1)), [8]);
        let second = grown(16.0);
        assert_eq!(ids(&second), [9]);
        assert_eq!((second.size.ascent, second.size.descent), (12.0, 4.0));
        assert_eq!(second.size.italic, 0.75);

        let built = grown(30.0);
        assert_eq!(ids(&built), [1, 2, 2, 3]);
        assert_eq!((built.size.ascent, built.size.descent), (30.0, 0.0));
        assert_eq!((built.size.width, built.size.italic), (5.0, 0.5));
        // Each part's foot, from the bottom: 0, 8, 14 and 20, and its baseline
        // a quarter of it above that.
        let ys: Vec<f64> = built.parts.iter().map(|part| part.y).collect();
        assert_eq!(ys, [-2.5, -10.0, -16.0, -22.5]);
        assert!(!built.capped);

        // No bar is needed for 18, and the ends overlap by the 2 that leaves;
        // for 14 they overlap by their connectors' 4 and are 16 tall.
        assert_eq!(ids(&grown(18.0)), [1, 3]);
        assert_eq!(grown(18.0).size.ascent, 18.0);
        let short = build(
            &fence(),
            StretchAxis::Block,
            14.0,
            MAX_MATH_ASSEMBLY_GLYPHS,
            &boxes,
        )
        .expect("built");
        assert_eq!((ids(&short), short.size.ascent), (vec![1, 3], 16.0));
    }

    /// Along the line, the same parts from left to right, their inks' extents
    /// the whole's.
    #[test]
    fn an_arrow_is_built_along_the_line() {
        let built = build(
            &fence(),
            StretchAxis::Inline,
            30.0,
            MAX_MATH_ASSEMBLY_GLYPHS,
            &boxes,
        )
        .expect("built");
        assert_eq!(built.size.width, 30.0);
        assert_eq!((built.size.ascent, built.size.descent), (7.5, 2.5));
        let xs: Vec<f64> = built.parts.iter().map(|part| part.x).collect();
        assert_eq!(xs, [0.0, 8.0, 14.0, 20.0]);
        assert!(built.parts.iter().all(|part| part.y == 0.0));
    }

    /// An arrow as faces state one: a shaft that repeats and a head, the
    /// shaft's outer end stated as nought. One shaft meets the head by both
    /// their connectors; of more, each meets the last by an end that has nothing
    /// to overlap, so they stand end to end, no more of them than reach, and
    /// the arrow is longer than it was asked to be.
    #[test]
    fn a_connector_shorter_than_the_least_overlap_overlaps_by_what_it_has() {
        let arrow = Assembly {
            parts: vec![
                part(2, 8.0, (0.0, 6.0), true),
                part(1, 10.0, (4.0, 0.0), false),
            ],
            min_overlap: 1.0,
            italic: 0.0,
        };
        let built = |target| {
            build(
                &arrow,
                StretchAxis::Inline,
                target,
                MAX_MATH_ASSEMBLY_GLYPHS,
                &boxes,
            )
            .expect("built")
        };
        assert_eq!(
            (ids(&built(16.0)), built(16.0).size.width),
            (vec![2, 1], 16.0)
        );
        assert_eq!(
            (ids(&built(20.0)), built(20.0).size.width),
            (vec![2, 2, 1], 26.0)
        );
        let xs: Vec<f64> = built(20.0).parts.iter().map(|part| part.x).collect();
        assert_eq!(xs, [0.0, 8.0, 16.0]);
        // Three are 34 long, where at the least overlap they would be 31.
        assert_eq!(built(33.0).size.width, 34.0);
    }

    /// What repeating makes no larger is not built: no extender, and one that
    /// adds nothing past the least overlap. The largest size stands instead,
    /// and with none the glyph itself.
    #[test]
    fn an_assembly_that_cannot_grow_is_not_used() {
        let mut none = fence();
        none.parts[1].extender = false;
        let mut idle = fence();
        idle.parts[1].measure = 1.0;
        for bad in [none, idle] {
            assert_eq!(
                build(
                    &bad,
                    StretchAxis::Block,
                    500.0,
                    MAX_MATH_ASSEMBLY_GLYPHS,
                    &boxes
                ),
                None
            );
            let mut construction = Construction {
                sizes: vec![(glyph(9), 16.0)],
                assembly: Some(bad),
            };
            let grown = |of: &Construction| {
                shape(
                    of,
                    (OWN, own()),
                    StretchAxis::Block,
                    500.0,
                    MAX_MATH_ASSEMBLY_GLYPHS,
                    &boxes,
                )
            };
            assert_eq!(ids(&grown(&construction)), [9]);
            construction.sizes.clear();
            assert_eq!(grown(&construction), Shaped::own(own()));
        }
        // One that is all extender is one of them at the least.
        let mut bar = fence();
        bar.parts.retain(|part| part.extender);
        let built = build(
            &bar,
            StretchAxis::Block,
            0.5,
            MAX_MATH_ASSEMBLY_GLYPHS,
            &boxes,
        )
        .expect("built");
        assert_eq!((ids(&built), built.size.ascent), (vec![2], 8.0));
    }

    #[test]
    fn an_assembly_stops_at_the_cap_on_its_glyphs() {
        for target in [1e12, f64::INFINITY] {
            let far = build(
                &fence(),
                StretchAxis::Block,
                target,
                MAX_MATH_ASSEMBLY_GLYPHS,
                &boxes,
            )
            .expect("built");
            assert!(far.capped);
            assert_eq!(far.parts.len(), MAX_MATH_ASSEMBLY_GLYPHS);
            // At the least overlap, which is as far as it goes.
            let bars = (MAX_MATH_ASSEMBLY_GLYPHS - 2) as f64;
            assert_eq!(far.size.ascent, 19.0 + 7.0 * bars);
        }
        // Parts there is no room for at all.
        let mut crowded = fence();
        let head = crowded.parts[2];
        crowded.parts.resize(MAX_MATH_ASSEMBLY_GLYPHS + 2, head);
        assert_eq!(
            build(
                &crowded,
                StretchAxis::Block,
                30.0,
                MAX_MATH_ASSEMBLY_GLYPHS,
                &boxes
            ),
            None
        );
    }

    /// The first size tall enough, else the largest that is not the glyph's
    /// own.
    #[test]
    fn a_large_operator_is_the_first_size_tall_enough() {
        let mut construction = Construction {
            sizes: vec![(OWN, 9.0), (glyph(8), 12.0), (glyph(9), 16.0)],
            assembly: None,
        };
        let large = |of: &Construction, least| {
            display_size(of, OWN, least, &boxes).map(|shaped| ids(&shaped))
        };
        assert_eq!(large(&construction, 5.0), None, "its own glyph is");
        assert_eq!(large(&construction, 10.0), Some(vec![8]));
        assert_eq!(large(&construction, 16.0), Some(vec![9]));
        assert_eq!(large(&construction, 50.0), Some(vec![9]), "the largest");
        construction.sizes.truncate(1);
        assert_eq!(large(&construction, 50.0), None, "only itself");
    }
}
