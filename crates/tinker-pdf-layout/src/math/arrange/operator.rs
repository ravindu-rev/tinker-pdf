//! Operators, and how one grows to the size of what it stands beside (MathML
//! Core 3.2.4.3, 3.3.1.1, 3.4.2.2).

use std::sync::Arc;

use tinker_pdf_css::property::{Direction, MathStyle};
use tinker_pdf_unicode::math::FARTHEST;

use super::stretch::{along, build, display_size, shape, Shaped};
use super::{extents, Core, Drawn, Engine, Ink, Item, Kid, Laid, Properties, Size};
use crate::math::{is_invisible_operator, operators, Operator};
use crate::metrics::{Assembly, AssemblyPart, Growth, MathGlyph, StretchAxis};
use crate::style::Consumed;
use crate::{MathPart, MathRun, Refusal, TextRun, Warning};

/// What an operator is asked to cover (3.1.2's stretch size constraints).
#[derive(Clone, Copy, Debug)]
pub(super) enum Stretch {
    /// This width.
    Inline(f64),
    /// This ink above and below the baseline.
    Block { ascent: f64, descent: f64 },
}

/// A glyph at the size it has grown to.
pub(super) struct Grown {
    /// The glyph it was.
    pub glyph: MathGlyph,
    pub shaped: Shaped,
    /// How much larger than the text of its element what draws it is set.
    pub scale: f64,
}

impl Grown {
    /// The glyph itself, whose box is `size`.
    pub fn own(glyph: MathGlyph, size: Size) -> Grown {
        Grown {
            glyph,
            shaped: Shaped::own(size),
            scale: 1.0,
        }
    }
}

impl Engine<'_> {
    /// 3.2.4.3, an operator: grown to what it is asked to cover, drawn at its
    /// display size, or set as its text is.
    ///
    /// Where the formula reads from right to left it is the character's mirror
    /// image that is drawn, whatever its size.
    pub(super) fn operator(
        &mut self,
        laid: &mut Laid<'_>,
        operator: &Operator,
        stretch: Option<Stretch>,
    ) -> Result<Size, Refusal> {
        let text = operator.text.as_str();
        let mut chars = text.chars();
        let only = match (chars.next(), chars.next()) {
            (Some(only), None) if !is_invisible_operator(only) => only,
            _ => return Ok(self.token(laid, text)),
        };
        let glyph = self.facing(only, &laid.style);
        let larger = laid
            .core
            .and_then(|core| self.larger(laid, operator, core, glyph, stretch));
        let (grown, down) = match larger {
            Some(larger) => larger,
            None if glyph == MathGlyph::Char(only) => return Ok(self.token(laid, text)),
            None => (Grown::own(glyph, self.glyph(glyph, &laid.style)), 0.0),
        };
        self.place(laid, text, grown, (0.0, down))
    }

    /// The glyph that draws `c`, facing the way its formula reads (UAX #9's
    /// rule L4).
    pub(super) fn facing(&self, c: char, style: &Consumed) -> MathGlyph {
        match style.direction {
            Direction::Ltr => MathGlyph::Char(c),
            Direction::Rtl => self.face(|face| face.mirrored(c, &style.font())),
        }
    }

    /// What draws an operator that is not set as text is, and how far its
    /// baseline is below the element's.
    fn larger(
        &self,
        laid: &Laid<'_>,
        operator: &Operator,
        core: Properties,
        glyph: MathGlyph,
        stretch: Option<Stretch>,
    ) -> Option<(Grown, f64)> {
        let style = &laid.style;
        if core.stretchy {
            // The size to grow to and, along the block axis, how much more of
            // it is above the baseline than below.
            let (target, over) = match (core.axis, stretch?) {
                (StretchAxis::Inline, Stretch::Inline(width)) => (width, None),
                (StretchAxis::Block, Stretch::Block { ascent, descent }) => {
                    let asked = Asked {
                        ascent: ascent.clamp(-FARTHEST, FARTHEST),
                        descent: descent.clamp(-FARTHEST, FARTHEST),
                        axis: self.constants(style).axis_height,
                        own: along(self.glyph(glyph, style), StretchAxis::Block),
                        em: style.font_size,
                    };
                    let (target, over) = asked.target(operator, core.symmetric);
                    (target, Some(over))
                }
                _ => return None,
            };
            let grown = self.grow(glyph, core.axis, style, target)?;
            // The middle of the glyph on the middle of the target.
            let size = grown.shaped.size;
            let down = over.map_or(0.0, |over| (size.ascent - size.descent - over) / 2.0);
            return Some((grown, down));
        }
        if !core.largeop || laid.node.style.math_style != MathStyle::Normal {
            return None;
        }
        let growth = self.face(|face| face.growth(glyph, StretchAxis::Block, &style.font()));
        let Growth::Stated(construction) = growth else {
            return None;
        };
        let least = self.constants(style).display_operator_min_height;
        let boxes = |glyph| self.glyph(glyph, style);
        let grown = Grown {
            glyph,
            shaped: display_size(&construction, glyph, least, &boxes)?,
            scale: 1.0,
        };
        Some((grown, 0.0))
    }

    /// Writes down that an element draws its character `text` as it has grown,
    /// its left edge at `x` and its baseline `y` below the element's, and
    /// returns its box.
    pub(super) fn place(
        &mut self,
        laid: &mut Laid<'_>,
        text: &str,
        grown: Grown,
        (x, y): (f64, f64),
    ) -> Result<Size, Refusal> {
        for _ in &grown.shaped.parts {
            self.host.spend()?;
        }
        let size = grown.shaped.size;
        laid.ink.push(Ink {
            x,
            y,
            width: size.width,
            drawn: Drawn::Grown(text.to_owned(), grown),
        });
        Ok(Size {
            ascent: size.ascent - y,
            descent: size.descent + y,
            ink_ascent: size.ink_ascent - y,
            ink_descent: size.ink_descent + y,
            accent: size.accent.map(|accent| match laid.style.direction {
                Direction::Ltr => accent,
                Direction::Rtl => size.width - accent,
            }),
            ..size
        })
    }

    /// The run that draws a grown character, from `run`, the one its text would
    /// be: at the size of its glyphs, with no spacing, which none of them was
    /// measured with, and no line under it or over, whose place is by the
    /// baseline of the text beside it.
    pub(super) fn grown(&mut self, run: TextRun, grown: Grown) -> (TextRun, MathRun) {
        let Grown {
            glyph,
            shaped,
            scale,
        } = grown;
        let Shaped {
            mut parts,
            size,
            capped,
        } = shaped;
        if capped {
            self.host.warn(Warning::OperatorPartsCapped);
        }
        let as_text = |glyph| matches!(glyph, MathGlyph::Char(c) if run.text.chars().eq([c]));
        if parts.is_empty() && !as_text(glyph) {
            parts.push(MathPart {
                glyph,
                x: 0.0,
                y: 0.0,
            });
        }
        let math = if parts.is_empty() {
            MathRun::Text
        } else {
            MathRun::Grown {
                parts,
                ascent: size.ascent,
                descent: size.descent,
            }
        };
        let run = TextRun {
            font_size: run.font_size * scale,
            letter_spacing: 0.0,
            word_spacing: 0.0,
            decorations: Arc::default(),
            ..run
        };
        (run, math)
    }

    /// `glyph` grown to `target` along `axis` (5.3.2), or `None` where its face
    /// says how others grow and not how it does.
    pub(super) fn grow(
        &self,
        glyph: MathGlyph,
        axis: StretchAxis,
        style: &Consumed,
        target: f64,
    ) -> Option<Grown> {
        let own = self.glyph(glyph, style);
        match self.face(|face| face.growth(glyph, axis, &style.font())) {
            Growth::Stated(construction) => {
                let boxes = |glyph| self.glyph(glyph, style);
                Some(Grown {
                    glyph,
                    shaped: shape(
                        &construction,
                        (glyph, own),
                        axis,
                        target,
                        self.host.max_assembly_glyphs(),
                        &boxes,
                    ),
                    scale: 1.0,
                })
            }
            Growth::Fixed => None,
            Growth::Unstated if along(own, axis) >= target => Some(Grown::own(glyph, own)),
            Growth::Unstated => self.enlarged((glyph, own), axis, style, target),
        }
    }

    /// `glyph` grown to `target` in a face that says nothing of growing: 5.3.2's
    /// note leaves how to this engine, *"such as the one suggested in B.4"*.
    ///
    /// It is set larger, or B.4's characters are put end to end and set
    /// smaller, whichever is nearer the size of the text about it: the strokes
    /// of either are then nearly as thick as the text's, and either way it
    /// covers the target and no more. Along the line the glyph is set larger
    /// only where the characters are there too, since one that is wider for
    /// being larger is as much taller.
    fn enlarged(
        &self,
        (glyph, own): (MathGlyph, Size),
        axis: StretchAxis,
        style: &Consumed,
        target: f64,
    ) -> Option<Grown> {
        let larger = target / along(own, axis);
        let boxes = |glyph| self.glyph(glyph, style);
        let built = self.pieces(glyph, axis, style).and_then(|assembly| {
            let most = self.host.max_assembly_glyphs();
            build(&assembly, axis, target, most, &boxes)
        });
        if built.is_none() && axis == StretchAxis::Inline {
            return None;
        }
        let (shaped, scale) = match built {
            Some(built) if along(built.size, axis) / target < larger => {
                let scale = target / along(built.size, axis);
                (built, scale)
            }
            _ => (Shaped::own(own), larger),
        };
        scale.is_finite().then(|| Grown {
            glyph,
            shaped: Shaped {
                capped: false,
                ..shaped.scaled(scale)
            },
            scale,
        })
    }

    /// B.4's assembly of a character, where the faces have every one of it:
    /// *"All the glyph IDs and metrics have to be deduced from Unicode code
    /// points"*, and no part of it overlaps another.
    fn pieces(&self, glyph: MathGlyph, axis: StretchAxis, style: &Consumed) -> Option<Assembly> {
        let MathGlyph::Char(c) = glyph else {
            return None;
        };
        let pieces = operators::pieces(c).filter(|pieces| pieces.axis == axis)?;
        let part = |c: char, extender: bool| {
            let there = self.face(|face| face.covers(c, &style.font()));
            let glyph = MathGlyph::Char(c);
            there.then(|| AssemblyPart {
                glyph,
                measure: along(self.glyph(glyph, style), axis),
                start: 0.0,
                end: 0.0,
                extender,
            })
        };
        let extender = part(pieces.extender, true)?;
        let mut parts = vec![part(pieces.start, false)?, extender];
        if let Some(middle) = pieces.middle {
            parts.extend([part(middle, false)?, extender]);
        }
        if let Some(end) = pieces.end {
            parts.push(part(end, false)?);
        }
        Some(Assembly {
            parts,
            min_overlap: 0.0,
            italic: 0.0,
        })
    }

    /// 3.3.1.1, stretching along the block axis: the operators among a row's
    /// children that stretch across the line, to the ink of the rest. A size
    /// asked of the row itself is asked of the child that makes it an operator.
    pub(super) fn stretch_row(
        &mut self,
        laid: &mut Laid<'_>,
        stretch: Option<Stretch>,
    ) -> Result<(), Refusal> {
        match (stretch, laid.node.core) {
            (None, _) => self.stretch_among(&mut laid.kids, StretchAxis::Block),
            (Some(stretch), Core::Child(at)) => self.restretch(&mut laid.kids[at], stretch),
            (Some(_), _) => Ok(()),
        }
    }

    /// 3.4.2.2, stretching along the inline axis: the operators of a stack that
    /// stretch along the line, to the widest of the rest. A base laid out as
    /// the stack was asked to be is neither stretched so nor measured.
    pub(super) fn stretch_stack(
        &mut self,
        laid: &mut Laid<'_>,
        stretch: Option<Stretch>,
    ) -> Result<(), Refusal> {
        self.stretch_first(laid, stretch)?;
        let rest = usize::from(stretch.is_some());
        self.stretch_among(&mut laid.kids[rest..], StretchAxis::Inline)
    }

    /// The steps those two share: what stretches along `axis` is asked to cover
    /// what does not, or, where everything does, the largest of what they are
    /// when asked to cover nothing.
    fn stretch_among(&mut self, kids: &mut [Kid<'_>], axis: StretchAxis) -> Result<(), Refusal> {
        let stretches = |kid: &Kid<'_>| {
            let core = kid.item.core();
            core.is_some_and(|core| core.stretchy && core.axis == axis)
        };
        if !kids.iter().any(stretches) {
            return Ok(());
        }
        let alone = kids.iter().all(stretches);
        if alone {
            let nothing = match axis {
                StretchAxis::Inline => Stretch::Inline(0.0),
                StretchAxis::Block => Stretch::Block {
                    ascent: 0.0,
                    descent: 0.0,
                },
            };
            for kid in &mut *kids {
                self.restretch(kid, nothing)?;
            }
        }
        let measured = kids
            .iter()
            .filter(|kid| alone || !stretches(kid))
            .map(|kid| kid.item.size());
        let target = match axis {
            StretchAxis::Inline => {
                Stretch::Inline(measured.map(|size| size.width).fold(0.0, f64::max))
            }
            StretchAxis::Block => {
                let ink = |size: &Size| (size.ink_ascent, size.ink_descent);
                let (ascent, descent) = extents(measured, ink);
                Stretch::Block { ascent, descent }
            }
        };
        for kid in kids.iter_mut().filter(|kid| stretches(kid)) {
            self.restretch(kid, target)?;
        }
        Ok(())
    }

    /// Asks the size asked of an element of the operator its first child
    /// embellishes, which is how 3.3.2 and 3.4 lay out a numerator and a base.
    pub(super) fn stretch_first(
        &mut self,
        laid: &mut Laid<'_>,
        stretch: Option<Stretch>,
    ) -> Result<(), Refusal> {
        match stretch {
            Some(stretch) => self.restretch(&mut laid.kids[0], stretch),
            None => Ok(()),
        }
    }

    /// Arranges a child again, a size asked of the operator it embellishes.
    fn restretch(&mut self, kid: &mut Kid<'_>, stretch: Stretch) -> Result<(), Refusal> {
        match &mut kid.item {
            Item::Math(laid) => self.settle(laid, Some(stretch)),
            Item::Box { .. } => Ok(()),
        }
    }
}

/// What an operator stretched across the line is asked to cover, and what that
/// is measured against (3.2.4.3).
struct Asked {
    /// The ink of its row above the baseline.
    ascent: f64,
    /// The ink below.
    descent: f64,
    /// How high the mathematical axis is.
    axis: f64,
    /// How tall its own glyph is, which `minsize` and `maxsize` are
    /// percentages of.
    own: f64,
    em: f64,
}

impl Asked {
    /// The size to grow to: evenly about the axis where the operator is
    /// symmetric, and no smaller than its `minsize` nor larger than its
    /// `maxsize`; and how much further it reaches above the baseline than
    /// below.
    fn target(&self, operator: &Operator, symmetric: bool) -> (f64, f64) {
        let axis = self.axis;
        let (ascent, descent) = if symmetric {
            let half = (self.ascent - axis).max(self.descent + axis);
            (half + axis, half - axis)
        } else {
            (self.ascent, self.descent)
        };
        let least = operator
            .minsize
            .map_or(self.own, |length| length.resolve(self.em, self.own))
            .max(0.0);
        let most = operator
            .maxsize
            .map(|length| length.resolve(self.em, self.own).max(least));
        let whole = ascent + descent;
        let reaching = |size: f64, ascent: f64| (size, ascent - (size - ascent));
        let scaled = |size: f64| reaching(size, ((ascent - axis) * size / whole + axis).max(0.0));
        if whole <= 0.0 {
            reaching(least, least / 2.0 + axis)
        } else if whole < least {
            scaled(least)
        } else {
            match most {
                Some(most) if most < whole => scaled(most),
                _ => reaching(whole, ascent),
            }
        }
    }
}
