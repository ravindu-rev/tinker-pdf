//! Kashida: a joining run elongated at its joins by extender glyphs
//! (`docs/design/shaping.md`, *Kashida: opportunities and their ranking*).
//!
//! The last step of a justify call (`crate::Shaper::justify`), taking what
//! the face's `JSTF` priorities left of the width. The rules are the design's,
//! read from W3C's *Text Layout Requirements for the Arabic Script*, §7.2.5,
//! and Elyaakoubi and Lazrek's statement of the calligraphic rules (JEP 2010):
//!
//! - **An opportunity** is the join between two letters of one word of the
//!   run — the first in a form that joins forward (initial or medial,
//!   [`arabic::forms`]), the next joining backward (medial or final) — that
//!   are in different glyphs, a ligature's components having no join between
//!   them to elongate, with no cursive attachment between them. The inserted
//!   glyphs go after every glyph of the first letter's cluster, its marks
//!   included, so a mark stays on its letter. A word is a stretch of the run
//!   between characters that do not join (`Joining_Type` `U`); its letters are
//!   its characters of `Joining_Type` `D`, `R` and `L`.
//! - **Never elongated**: a word of two letters, and a letter of Beh's
//!   skeleton — `Joining_Group` `BEH`, `NOON` or `YEH` — before one of `AIN`,
//!   `SEEN`, `SAD`, `FEH`, `QAF` or `KAF`.
//! - **The ranking**, a key compared field by field, the smallest first: the
//!   approval (0 for Beh's skeleton before `TAH`, 2 for it before `ALEF`,
//!   `HAH`, `DAL`, `REH` or `LAM`, 1 for every other join), the word's length
//!   (0 for four letters or more, 1 for three), the distance from the join
//!   after the word's second letter, the word's place counted from the run's
//!   logical end, and the first letter's offset.
//! - **The fill**: one elongation a word, at its best opportunity, the words
//!   in their best opportunities' order; an elongation takes extender glyphs
//!   — the longest that fits first, the lower glyph id on a tie — while the
//!   next keeps its own length within the em and the run's gain within the
//!   width, and the next word is elongated only once the one before is full.
//!
//! Every number is an integer, a font unit, as the rest of the crate's are.

use crate::arabic::{self, Form};
use crate::buffer::ShapedGlyph;
use crate::unicode::{joining_group, joining_type, JoiningGroup, JoiningType};

/// One join a run may be elongated at, with the key it is ranked by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Opportunity {
    /// The ranking's key: approval, the word's length, the place in the
    /// word, the word's place from the run's logical end, and the first
    /// letter's offset.
    key: (u8, u8, usize, usize, u32),
    /// The glyph the inserted glyphs go before.
    at: usize,
}

/// Whether a letter is of Beh's skeleton: `BEH`, `NOON` or `YEH`.
fn of_behs_skeleton(c: char) -> bool {
    matches!(
        joining_group(c),
        Some(JoiningGroup::Beh | JoiningGroup::Noon | JoiningGroup::Yeh)
    )
}

/// The approval a join takes from the letter after it, where the letter
/// before is of Beh's skeleton; `None` for a join that is never elongated.
fn approval(first: char, second: char) -> Option<u8> {
    if !of_behs_skeleton(first) {
        return Some(1);
    }
    match joining_group(second) {
        Some(JoiningGroup::Tah) => Some(0),
        Some(
            JoiningGroup::Alef
            | JoiningGroup::Hah
            | JoiningGroup::Dal
            | JoiningGroup::Reh
            | JoiningGroup::Lam,
        ) => Some(2),
        Some(
            JoiningGroup::Ain
            | JoiningGroup::Seen
            | JoiningGroup::Sad
            | JoiningGroup::Feh
            | JoiningGroup::Qaf
            | JoiningGroup::Kaf,
        ) => None,
        _ => Some(1),
    }
}

/// Each word's best opportunity in a run, in the order the fill takes them:
/// `text` the run's own text, starting at byte `base` of the paragraph its
/// glyphs' clusters index, `glyphs` the run as shaped, in logical order, and
/// `joined` the pairs of glyph positions a cursive attachment joined.
pub(crate) fn opportunities(
    text: &str,
    base: usize,
    glyphs: &[ShapedGlyph],
    joined: &[(u32, u32)],
) -> Vec<Opportunity> {
    let characters: Vec<(usize, char)> = text
        .char_indices()
        .map(|(at, c)| (base.saturating_add(at), c))
        .collect();
    let forms = arabic::forms("", text, "");
    let end = base.saturating_add(text.len());
    // Each word's letters, by their place in `characters`.
    let mut words: Vec<Vec<usize>> = Vec::new();
    let mut word: Vec<usize> = Vec::new();
    for (at, (_, c)) in characters.iter().enumerate() {
        match joining_type(*c) {
            JoiningType::U => {
                if !word.is_empty() {
                    words.push(core::mem::take(&mut word));
                }
            }
            JoiningType::D | JoiningType::R | JoiningType::L => word.push(at),
            JoiningType::C | JoiningType::T => {}
        }
    }
    if !word.is_empty() {
        words.push(word);
    }
    let count = words.len();
    let mut best: Vec<Opportunity> = Vec::new();
    for (index, letters) in words.iter().enumerate() {
        // "Strictly prohibited" in a word of two letters, and a word of one
        // has no join.
        if letters.len() < 3 {
            continue;
        }
        let length = u8::from(letters.len() == 3);
        let mut found: Option<Opportunity> = None;
        for (place, pair) in letters.windows(2).enumerate() {
            let (first, second) = (pair[0], pair[1]);
            let joins = matches!(forms.get(first), Some(Form::Initial | Form::Medial))
                && matches!(forms.get(second), Some(Form::Medial | Form::Final));
            let (Some((offset, before)), Some((next_offset, after))) =
                (characters.get(first), characters.get(second))
            else {
                continue;
            };
            let Some(approved) = approval(*before, *after).filter(|_| joins) else {
                continue;
            };
            // Past the first letter and the marks written after it.
            let mut past = first.saturating_add(1);
            while characters
                .get(past)
                .is_some_and(|(_, c)| joining_type(*c) == JoiningType::T)
            {
                past += 1;
            }
            let after_marks = characters.get(past).map_or(end, |(at, _)| *at);
            let at = glyphs.partition_point(|glyph| {
                usize::try_from(glyph.cluster).is_ok_and(|cluster| cluster < after_marks)
            });
            // The second letter starts a glyph of its own there, or a typed
            // join-causing character between the two does; a cluster that
            // starts before is a ligature reaching across the join.
            let separate = at > 0
                && glyphs.get(at).is_some_and(|glyph| {
                    usize::try_from(glyph.cluster).is_ok_and(|cluster| cluster <= *next_offset)
                });
            let attached = joined.iter().any(|(low, high)| {
                usize::try_from(*low).is_ok_and(|low| low < at)
                    && usize::try_from(*high).is_ok_and(|high| high >= at)
            });
            if !separate || attached {
                continue;
            }
            let candidate = Opportunity {
                key: (
                    approved,
                    length,
                    place.abs_diff(1),
                    count - 1 - index,
                    u32::try_from(*offset).unwrap_or(u32::MAX),
                ),
                at,
            };
            if found.is_none_or(|kept| candidate.key < kept.key) {
                found = Some(candidate);
            }
        }
        best.extend(found);
    }
    crate::sort::by_key(&mut best, |opportunity| opportunity.key);
    best
}

/// What filling a run's opportunities gave.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Fill {
    /// The run's glyphs with the extenders inserted.
    pub(crate) glyphs: Vec<ShapedGlyph>,
    /// The units the extenders took.
    pub(crate) taken: i32,
    /// Where each was inserted: its place in [`Fill::glyphs`].
    pub(crate) inserted: Vec<usize>,
    /// The first extender the glyph ceiling refused, and the cluster it
    /// would have carried.
    pub(crate) refused: Option<(u16, u32)>,
}

/// Fills `opportunities`, in their order, with `extenders` — each a glyph
/// and its advance, the longest first and the lower glyph id on a tie,
/// every advance above zero — each elongation kept within `em` and the run's
/// gain within `width`, and the run held to `ceiling` glyphs. Each inserted
/// glyph takes its advance and no offset, is marked inserted and carries the
/// cluster of the glyph before it: its letter's, or its letter's last mark's,
/// so the run's clusters stay in logical order and the glyph before it, not
/// it, takes the text they stand for.
pub(crate) fn fill(
    glyphs: &[ShapedGlyph],
    opportunities: &[Opportunity],
    extenders: &[(u16, i32)],
    em: i32,
    width: i32,
    ceiling: usize,
) -> Fill {
    let shortest = extenders.iter().map(|(_, advance)| *advance).min();
    let mut taken = 0i32;
    let mut refused = None;
    // Each insertion: the glyph it goes before, the extender and its advance.
    let mut insertions: Vec<(usize, u16, i32)> = Vec::new();
    'words: for opportunity in opportunities {
        let mut length = 0i32;
        while let Some((glyph, advance)) = extenders.iter().copied().find(|(_, advance)| {
            length.saturating_add(*advance) <= em && taken.saturating_add(*advance) <= width
        }) {
            if glyphs.len().saturating_add(insertions.len()) >= ceiling {
                let cluster = opportunity
                    .at
                    .checked_sub(1)
                    .and_then(|before| glyphs.get(before))
                    .map_or(0, |before| before.cluster);
                refused = Some((glyph, cluster));
                break 'words;
            }
            insertions.push((opportunity.at, glyph, advance));
            length = length.saturating_add(advance);
            taken = taken.saturating_add(advance);
        }
        if shortest.is_none_or(|shortest| taken.saturating_add(shortest) > width) {
            break;
        }
    }
    crate::sort::by_key(&mut insertions, |(at, _, _)| *at);
    let mut out: Vec<ShapedGlyph> = Vec::with_capacity(glyphs.len() + insertions.len());
    let mut inserted: Vec<usize> = Vec::with_capacity(insertions.len());
    let mut pending = insertions.iter().peekable();
    for (at, glyph) in glyphs.iter().enumerate() {
        while let Some((_, extender, advance)) = pending.next_if(|(before, _, _)| *before == at) {
            let cluster = out.last().map_or(glyph.cluster, |before| before.cluster);
            inserted.push(out.len());
            out.push(ShapedGlyph {
                glyph: *extender,
                cluster,
                x_advance: *advance,
                inserted: true,
                ..ShapedGlyph::default()
            });
        }
        out.push(*glyph);
    }
    Fill {
        glyphs: out,
        taken,
        inserted,
        refused,
    }
}

#[cfg(test)]
mod tests {
    use super::{approval, fill, opportunities, Opportunity};
    use crate::buffer::ShapedGlyph;

    /// A run of one glyph a character, each its own cluster.
    fn one_a_character(text: &str) -> Vec<ShapedGlyph> {
        text.char_indices()
            .map(|(at, _)| ShapedGlyph {
                glyph: 1,
                cluster: u32::try_from(at).expect("short"),
                x_advance: 300,
                ..ShapedGlyph::default()
            })
            .collect()
    }

    /// The rules' prohibitions and approvals, by `Joining_Group`.
    #[test]
    fn behs_skeleton_is_approved_authorised_and_prohibited_by_what_follows() {
        let (beh, noon, yeh, meem) = ('\u{0628}', '\u{0646}', '\u{064A}', '\u{0645}');
        assert_eq!(approval(beh, '\u{0637}'), Some(0), "before tah");
        for second in ['\u{0627}', '\u{062D}', '\u{062F}', '\u{0631}', '\u{0644}'] {
            assert_eq!(approval(noon, second), Some(2), "{second:?}");
        }
        for second in [
            '\u{0639}', '\u{0633}', '\u{0635}', '\u{0641}', '\u{0642}', '\u{0643}',
        ] {
            assert_eq!(approval(yeh, second), None, "{second:?}");
        }
        assert_eq!(approval(beh, meem), Some(1));
        assert_eq!(approval(meem, '\u{0643}'), Some(1), "not of the skeleton");
    }

    /// One opportunity a word, the best: a word of four letters before one
    /// of three, the join after the second letter before the others, the
    /// word nearest the run's end first, and a word of two letters none.
    #[test]
    fn each_word_offers_its_best_join() {
        // سلام (seen lam alef meem): alef joins nothing forward, so seen–lam
        // and lam–alef; كتب (kaf teh beh): kaf–teh, teh–beh; في (feh yeh):
        // two letters.
        let text = "\u{0633}\u{0644}\u{0627}\u{0645} \u{0643}\u{062A}\u{0628} \u{0641}\u{064A}";
        let glyphs = one_a_character(text);
        let found = opportunities(text, 0, &glyphs, &[]);
        let keys: Vec<(u8, u8, usize, usize, u32)> = found.iter().map(|o| o.key).collect();
        // سلام's best is lam–alef, after its second letter (place 0), and
        // کتب's teh–beh, Beh's skeleton before beh's own group: approval 1.
        assert_eq!(keys, [(1, 0, 0, 2, 2), (1, 1, 0, 1, 11)]);
        let at: Vec<usize> = found.iter().map(|o| o.at).collect();
        assert_eq!(at, [2, 7], "before alef's glyph and beh's");
    }

    /// A ligature reaching across a join, and a cursive attachment across
    /// one, take it out.
    #[test]
    fn a_ligature_or_a_cursive_join_takes_no_kashida() {
        let text = "\u{0644}\u{0644}\u{0644}\u{0644}";
        let mut glyphs = one_a_character(text);
        // The second and third lams one glyph.
        glyphs.remove(2);
        let found = opportunities(text, 0, &glyphs, &[]);
        assert!(found.iter().all(|o| o.at != 2), "{found:?}");
        assert_eq!(found.len(), 1);
        let every: Vec<(u32, u32)> = vec![(0, 1), (1, 2)];
        assert!(opportunities(text, 0, &glyphs, &every).is_empty());
    }

    /// The fill: the longest extender that fits first, within an em and the
    /// width, one word filled before the next, the glyph ceiling refusing
    /// the first past it, each inserted glyph carrying the cluster before it.
    #[test]
    fn extenders_fill_a_word_to_its_em_before_the_next() {
        let glyphs: Vec<ShapedGlyph> = (0..4u32)
            .map(|cluster| ShapedGlyph {
                glyph: 1,
                cluster: cluster * 2,
                x_advance: 300,
                ..ShapedGlyph::default()
            })
            .collect();
        let two = [
            Opportunity {
                key: (0, 0, 0, 0, 0),
                at: 1,
            },
            Opportunity {
                key: (1, 0, 0, 0, 0),
                at: 3,
            },
        ];
        let extenders = [(9, 400), (8, 150)];
        // 400 and 400 in the first word, where a third 400 passes the em and
        // a 150 does not; full at 950, the second word takes a 150, and the
        // next 150 would pass the width.
        let filled = fill(&glyphs, &two, &extenders, 1_000, 1_200, 64);
        assert_eq!(filled.taken, 1_100);
        let ids: Vec<u16> = filled.glyphs.iter().map(|g| g.glyph).collect();
        assert_eq!(ids, [1, 9, 9, 8, 1, 1, 8, 1]);
        assert_eq!(filled.inserted, [1, 2, 3, 6]);
        assert!(filled.glyphs[1..4]
            .iter()
            .all(|g| g.inserted && g.cluster == 0 && g.x_offset == 0));
        assert_eq!(
            filled.glyphs[6].cluster, 4,
            "the cluster of the glyph before"
        );
        // The width met in the first word leaves the second as it was.
        let short = fill(&glyphs, &two, &extenders, 1_000, 400, 64);
        assert_eq!(
            (short.taken, short.inserted.as_slice()),
            (400, [1usize].as_slice())
        );
        // A ceiling of five glyphs takes one and refuses the next.
        let capped = fill(&glyphs, &two, &extenders, 1_000, 1_200, 5);
        assert_eq!((capped.taken, capped.refused), (400, Some((9, 0))));
        assert_eq!(capped.glyphs.len(), 5);
    }
}
