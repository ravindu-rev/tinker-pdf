//! Where a line of a paragraph ends, of words whose width is known
//! (`docs/design/text-editing.md`, "The lines"): each line holds as much as it has room
//! for, the spaces it ends in hanging past its edge, as `css-text-3` has a line of
//! preserved spaces (4.1.2, 5.3). It is the rule the layout crate fills a line by, which
//! a build that lays nothing out is without, and is held to that crate's own where it is
//! there.

use super::EditError;

/// The most atoms that the lines of one paragraph are looked for in, those that are
/// looked at for two lines counted twice: past what a page could show.
const MAX_ATOMS: usize = 2_097_152;

/// By how much more than its measure a line may hold: a width that is the sum of the same
/// widths in another order is no reason to end a line sooner.
const NEARLY: f64 = 1e-6;

/// Something a line holds or does not, and how wide it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Atom {
    /// Something to be seen, after which no line ends but where a space comes next.
    Word(f64),
    /// The same, after which one may end in a hyphen, as wide as the second says.
    Parted(f64, f64),
    /// What stands between two words, after which a line may end that it is then no part
    /// of.
    Space(f64),
}

impl Atom {
    /// The same in ems of `em`.
    pub(super) fn over(self, em: f64) -> Atom {
        match self {
            Atom::Word(wide) => Atom::Word(wide / em),
            Atom::Parted(wide, hyphen) => Atom::Parted(wide / em, hyphen / em),
            Atom::Space(wide) => Atom::Space(wide / em),
        }
    }

    fn wide(self) -> f64 {
        let (Atom::Word(wide) | Atom::Parted(wide, _) | Atom::Space(wide)) = self;
        wide
    }
}

/// What a line holds of the atoms there are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Held {
    /// How many, from the first on.
    pub(super) atoms: usize,
    /// Whether it ends in the hyphen of the last of them.
    pub(super) hyphen: bool,
}

/// What breaks the lines of one paragraph.
pub(super) struct Breaker {
    /// How many atoms its lines have been looked for in.
    looked_at: usize,
    /// How long its text is.
    bytes: usize,
}

impl Breaker {
    /// What breaks a text of `bytes`.
    pub(super) fn of(bytes: usize) -> Breaker {
        Breaker {
            looked_at: 0,
            bytes,
        }
    }

    /// What a line `measure` wide holds of the atoms `next` has, one after another: one at
    /// least, where there is any.
    ///
    /// # Errors
    ///
    /// What `next` refuses, and a text of more than [`MAX_ATOMS`].
    pub(super) fn line(
        &mut self,
        measure: f64,
        mut next: impl FnMut() -> Result<Option<Atom>, EditError>,
    ) -> Result<Held, EditError> {
        let mut atoms: Vec<Atom> = Vec::new();
        // What fills two lines says where the first of them ends, unless it goes back.
        let (mut wide, mut enough) = (0.0, 1);
        loop {
            let mut is_all = false;
            while atoms.len() < enough || wide <= 2.0 * measure {
                let Some(atom) = next()? else {
                    is_all = true;
                    break;
                };
                wide += atom.wide();
                atoms.push(atom);
            }
            self.looked_at += atoms.len();
            if self.looked_at > MAX_ATOMS {
                return Err(EditError::TooLarge { bytes: self.bytes });
            }
            let held = first(&atoms, measure);
            if held.atoms < atoms.len() || is_all {
                return Ok(held);
            }
            enough = 2 * atoms.len();
        }
    }
}

/// What the first line of a text `measure` wide holds, whose text `atoms` are: all up to
/// the last place it may end at that it has room for, or up to the first where it has room
/// for none.
fn first(atoms: &[Atom], measure: f64) -> Held {
    let room = measure.max(f64::MIN_POSITIVE) + NEARLY;
    // Up to the last place a line may end at, from there on, and of the spaces since the
    // last word.
    let (mut wide, mut since, mut hanging) = (0.0, 0.0, 0.0);
    let mut best = None;
    for (at, atom) in atoms.iter().enumerate() {
        since += atom.wide();
        hanging = match atom {
            Atom::Space(space) => hanging + space,
            Atom::Word(_) | Atom::Parted(..) => 0.0,
        };
        // A line ends behind the last of the spaces between two words, in the hyphen of a
        // word that another stands beside, or with the text.
        let hyphen = match (atom, atoms.get(at + 1)) {
            (Atom::Word(_), Some(_)) | (_, Some(Atom::Space(_))) => continue,
            (Atom::Parted(_, hyphen), Some(_)) => Some(*hyphen),
            (_, None) | (Atom::Space(_), Some(_)) => None,
        };
        wide += since;
        since = 0.0;
        let held = Held {
            atoms: at + 1,
            hyphen: hyphen.is_some(),
        };
        if wide - hanging + hyphen.unwrap_or(0.0) > room {
            return best.unwrap_or(held);
        }
        best = Some(held);
    }
    best.unwrap_or(Held {
        atoms: atoms.len(),
        hyphen: false,
    })
}

#[cfg(test)]
mod tests {
    use super::Atom::{Parted, Space, Word};
    use super::*;

    /// How many of `atoms` each line holds that is `measure` wide, and whether it ends in
    /// a hyphen.
    fn lines(atoms: &[Atom], measure: f64) -> Vec<(usize, bool)> {
        let mut breaker = Breaker::of(atoms.len());
        let mut from = 0;
        let mut out = Vec::new();
        while from < atoms.len() {
            let mut left = atoms[from..].iter().copied();
            let held = breaker.line(measure, || Ok(left.next()));
            let held = held.expect("it is small");
            out.push((held.atoms, held.hyphen));
            from += held.atoms;
        }
        out
    }

    /// **A line holds the words that fit it**, the space after the last of them outside
    /// of it, and one that fits none the first.
    #[test]
    fn a_line_holds_what_fits_it() {
        let (word, space) = (Word(3.0), Space(1.0));
        let three = [word, space, word, space, word];
        assert_eq!(lines(&three, 11.0), [(5, false)]);
        assert_eq!(lines(&three, 10.9), [(4, false), (1, false)]);
        // The space it ends in is wherever it comes to.
        assert_eq!(lines(&three, 7.0), [(4, false), (1, false)]);
        assert_eq!(lines(&three, 6.9), [(2, false), (2, false), (1, false)]);
        assert_eq!(lines(&three, 2.0), [(2, false), (2, false), (1, false)]);
        assert_eq!(lines(&three, -1.0), [(2, false), (2, false), (1, false)]);
        // As wide as the sum of what stands on it, however that is rounded.
        let tenths = [Word(0.1), Space(0.2), Word(0.3)];
        assert_eq!(lines(&tenths, 0.6), [(3, false)]);
    }

    /// Words with no space between them stand on one line, and go on together to the
    /// next.
    #[test]
    fn words_side_by_side_are_not_parted() {
        let atoms = [Word(3.0), Space(1.0), Word(2.0), Word(2.0), Word(2.0)];
        assert_eq!(lines(&atoms, 9.0), [(2, false), (3, false)]);
        assert_eq!(lines(&atoms, 10.0), [(5, false)]);
        // A space of no width, or drawn back over, is a place to end a line at like
        // another.
        let atoms = [Word(3.0), Space(0.0), Word(3.0), Space(-0.5), Word(3.0)];
        assert_eq!(lines(&atoms, 8.4), [(4, false), (1, false)]);
        assert_eq!(lines(&atoms, 8.5), [(5, false)]);
        assert_eq!(lines(&atoms, 5.0), [(2, false), (2, false), (1, false)]);
    }

    /// A line ends in a hyphen where there is room for one, and a hyphen inside a line
    /// takes up none.
    #[test]
    fn a_line_may_end_in_a_hyphen() {
        let atoms = [Word(3.0), Space(1.0), Parted(2.0, 0.5), Word(2.0)];
        assert_eq!(lines(&atoms, 8.0), [(4, false)]);
        assert_eq!(lines(&atoms, 7.9), [(3, true), (1, false)]);
        assert_eq!(lines(&atoms, 6.5), [(3, true), (1, false)]);
        assert_eq!(lines(&atoms, 6.4), [(2, false), (2, false)]);
        assert_eq!(lines(&atoms, 1.0), [(2, false), (1, true), (1, false)]);
        // Each has its own.
        let atoms = [Parted(1.0, 0.1), Parted(1.0, 0.5), Word(1.0)];
        assert_eq!(lines(&atoms, 2.3), [(1, true), (2, false)]);
    }

    /// A text of many lines is broken one at a time, and a line that goes back over itself
    /// is read to its end.
    #[test]
    fn a_long_text_is_broken_a_line_at_a_time() {
        let long: Vec<Atom> = [Word(2.0), Space(1.0)].repeat(5_000);
        let broken = lines(&long, 14.0);
        assert_eq!(broken.len(), 1_000);
        assert!(broken.iter().all(|line| *line == (10, false)));
        let back: Vec<Atom> = [Word(30.0), Space(-30.0)].repeat(50);
        assert_eq!(lines(&back, 30.0), [(100, false)]);
    }

    /// A paragraph past the bound is refused, however few of its atoms each line looks at.
    #[test]
    fn a_text_past_the_bound_is_refused() {
        let mut breaker = Breaker::of(7);
        breaker.looked_at = MAX_ATOMS - 1;
        let mut one = [Word(1.0)].into_iter();
        assert!(breaker.line(2.0, || Ok(one.next())).is_ok());
        let mut two = [Word(1.0)].into_iter();
        let refused = breaker.line(2.0, || Ok(two.next()));
        assert_eq!(refused, Err(EditError::TooLarge { bytes: 7 }));
    }

    /// **A line holds what the layout crate has it hold**, over many texts and measures.
    #[cfg(feature = "html")]
    #[test]
    fn a_line_is_the_layout_crates() {
        let mut seed = 0x2545_F491_4F6C_DD1D_u64;
        let mut upto = |most: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % most
        };
        for _ in 0..400 {
            let count = 1 + upto(24);
            let atoms: Vec<Atom> = (0..count)
                .map(|_| {
                    let wide = upto(40) as f64 / 7.0;
                    match upto(5) {
                        0 | 1 => Space(wide / 4.0 - f64::from(u8::from(upto(9) == 0))),
                        2 => Parted(wide, upto(9) as f64 / 11.0),
                        _ => Word(wide),
                    }
                })
                .collect();
            let measure = upto(120) as f64 / 5.0;
            assert_eq!(
                first(&atoms, measure),
                engine::first(&atoms, measure),
                "{atoms:?} at {measure}"
            );
        }
    }

    /// The layout crate asked for the same line.
    #[cfg(feature = "html")]
    mod engine {
        use tinker_pdf_css::cascade::ComputedStyle;
        use tinker_pdf_css::property::{Display, LineHeight, WhiteSpace};
        use tinker_pdf_layout::metrics::{FontRequest, Metrics, Vertical};
        use tinker_pdf_layout::{layout_with, BoxNode, Budget, Limits, Options};

        use super::super::{Atom, Held};

        /// How wide the text that stands for each atom is, which the size it is asked for at
        /// names.
        struct Widths<'a>(&'a [Atom]);

        impl Widths<'_> {
            /// The size the atom at `at` is asked for at.
            fn size(at: usize) -> f64 {
                (at + 1) as f64
            }

            fn of(&self, font: &FontRequest<'_>) -> Option<Atom> {
                let at = (font.size as usize).checked_sub(1)?;
                self.0.get(at).copied()
            }
        }

        impl Metrics for Widths<'_> {
            fn advance(&self, _: char, _: &FontRequest<'_>) -> f64 {
                0.0
            }

            fn vertical(&self, _: &FontRequest<'_>) -> Vertical {
                Vertical {
                    ascent: 1.0,
                    descent: 0.0,
                }
            }

            fn measure(&self, text: &str, font: &FontRequest<'_>) -> f64 {
                match (self.of(font), text) {
                    (Some(Atom::Parted(_, hyphen)), "-") => hyphen,
                    // A soft hyphen by itself is no part of the word it is after.
                    (Some(atom), text) if text.starts_with(['x', ' ']) => atom.wide(),
                    _ => 0.0,
                }
            }
        }

        pub(super) fn first(atoms: &[Atom], measure: f64) -> Held {
            let style = ComputedStyle {
                line_height: LineHeight::Px(1.0),
                white_space: WhiteSpace::PreWrap,
                ..ComputedStyle::initial()
            };
            let words = atoms
                .iter()
                .zip(0..)
                .enumerate()
                .map(|(at, (atom, anchor))| {
                    let text = match atom {
                        Atom::Word(_) => "x",
                        Atom::Parted(..) => "x\u{AD}",
                        Atom::Space(_) => " ",
                    };
                    let style = ComputedStyle {
                        font_size: Widths::size(at),
                        ..style.clone()
                    };
                    BoxNode::text(style, text).with_anchor(anchor)
                });
            let words = words.collect();
            let block = ComputedStyle {
                display: Display::Block,
                ..style.clone()
            };
            let block = BoxNode::element(block, words);
            let options = Options::new(measure.max(f64::MIN_POSITIVE), 1.0).unpaginated();
            let (limits, mut budget) = (&Limits::DEFAULT, Budget::new(&Limits::DEFAULT));
            let laid = layout_with(&block, &Widths(atoms), &options, limits, &mut budget);
            let laid = laid.expect("a text of a few words");
            let mut runs = laid.pages.iter().flat_map(|page| &page.runs).peekable();
            let first = runs.peek().map_or(0.0, |run| run.y);
            let last = runs.rfind(|run| run.y == first);
            let last = last.and_then(|run| Some((run.anchor?, run.hyphenated)));
            last.map_or(
                Held {
                    atoms: atoms.len(),
                    hyphen: false,
                },
                |(anchor, hyphen)| Held {
                    atoms: usize::try_from(anchor).map_or(atoms.len(), |last| last + 1),
                    hyphen,
                },
            )
        }
    }
}
