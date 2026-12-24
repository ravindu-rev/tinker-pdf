//! The colours a stream sets and paints nothing in (8.6.8): each operator that
//! sets one is followed until something is painted, and taken out where another
//! was set first, or where the colour already was the one it sets.
//!
//! What sets a colour depends on more than its operands: a name on the
//! resources, `sc` on the space in force, all of them on the rendering intent.
//! None of it is looked up. Two colours are the same where the same operators
//! set them, with nothing between that could have changed what those mean; and
//! `sc` is never taken to end the colour before it, since one that does not
//! resolve leaves that in force.

use std::rc::Rc;

use crate::device::Operation;
use crate::filter::{Edits, Place};
use crate::interpret::MAX_SAVED_STATES;
use crate::tokenizer::Token;

/// How many settings one colour is known by. More `sc`s than this in one space
/// are known by the last.
const MAX_SETTINGS: usize = 16;

/// One operator that sets a colour, or the space of one.
#[derive(Debug, PartialEq)]
struct Setting {
    operator: Vec<u8>,
    operands: Vec<Token>,
}

impl Setting {
    /// Whether it sets the whole of a colour, whatever that was: `cs` does, to
    /// the space's initial one (8.6.8).
    fn is_whole(&self) -> bool {
        !matches!(self.operator.as_slice(), b"sc" | b"SC" | b"scn" | b"SCN")
    }
}

/// What set a colour, in order. Each `q` saves what it was set by.
type Settings = Rc<Vec<Rc<Setting>>>;

/// What a colour operator says.
enum Said {
    /// It sets a colour of the paint that fills, or of the other.
    Sets(bool, Setting),
    /// Nothing that is known, but of a colour.
    Unclear,
    /// Nothing of a colour, and it paints nothing.
    Nothing,
    /// It paints, or has something painted.
    Paints,
}

/// The colour of one of the two paints.
#[derive(Debug, Default)]
struct Paint {
    /// What set the colour something was last painted in, from the last operator
    /// that set the whole of it. Where it begins with an `sc`, what stood before
    /// that is not known; `None` where nothing is.
    painted: Option<Settings>,
    /// What was set since, and where.
    unread: Vec<(Rc<Setting>, Place)>,
}

impl Paint {
    /// Notes `setting`, which stands at `place`. How many were taken out.
    fn set(&mut self, setting: Setting, place: Place, edits: &mut Edits) -> usize {
        if setting.is_whole() {
            let ended = self.take_back(edits);
            self.unread.push((Rc::new(setting), place));
            return ended;
        }
        let unread = self.unread.last().map(|(last, _)| last);
        let painted = self.painted.as_ref().and_then(|painted| painted.last());
        if unread.or(painted).is_some_and(|last| **last == setting) {
            edits.take_back(place);
            return 1;
        }
        self.unread.push((Rc::new(setting), place));
        if self.unread.len() > MAX_SETTINGS {
            self.forget();
        }
        0
    }

    /// Takes out what was set and nothing painted in. How many it was.
    fn take_back(&mut self, edits: &mut Edits) -> usize {
        let unread = self.unread.drain(..);
        let taken = unread.map(|(_, place)| edits.take_back(place));
        taken.count()
    }

    /// Has something painted in the colour that is set. How many settings were
    /// taken out, being those it already had.
    fn read(&mut self, edits: &mut Edits) -> usize {
        let Some((first, _)) = self.unread.first() else {
            return 0;
        };
        let set = self.unread.iter().map(|(setting, _)| setting);
        let mut colour = Vec::new();
        if first.is_whole() {
            let was = self.painted.iter().flat_map(|painted| painted.iter());
            if was.eq(set.clone()) {
                return self.take_back(edits);
            }
        } else {
            colour.extend(
                self.painted
                    .iter()
                    .flat_map(|painted| painted.iter())
                    .cloned(),
            );
        }
        colour.extend(set.cloned());
        if colour.len() > MAX_SETTINGS {
            colour.drain(..colour.len() - 1);
        }
        self.painted = Some(Rc::new(colour));
        self.unread.clear();
        0
    }

    /// Lets everything set so far stand, and knows no colour from here on.
    fn forget(&mut self) {
        self.painted = None;
        self.unread.clear();
    }
}

/// The two colours of a stream as it goes on.
#[derive(Debug, Default)]
pub(crate) struct Colours {
    fill: Paint,
    stroke: Paint,
    /// What the two were painted in at each `q`.
    saved: Vec<[Option<Settings>; 2]>,
    /// Whether the stream was saved deeper than it is followed.
    is_lost: bool,
}

impl Colours {
    /// Follows `operation`, and takes out of what is written what it shows was
    /// set for nothing. How many operators that was.
    pub(crate) fn follow(&mut self, operation: &Operation<'_>, edits: &mut Edits) -> usize {
        if self.is_lost {
            return 0;
        }
        match operation.operator {
            // What is set here is there again at the `Q`.
            b"q" => {
                let taken = self.read(edits);
                if self.saved.len() >= MAX_SAVED_STATES {
                    self.forget();
                    self.is_lost = true;
                }
                let painted = [&self.fill, &self.stroke].map(|paint| paint.painted.clone());
                self.saved.push(painted);
                taken
            }
            b"Q" => match self.saved.pop() {
                Some([fill, stroke]) => {
                    let taken = self.take_back(edits);
                    (self.fill.painted, self.stroke.painted) = (fill, stroke);
                    taken
                }
                None => {
                    self.forget();
                    0
                }
            },
            // The stream's end.
            b"" => self.take_back(edits),
            _ => match said(operation) {
                Said::Sets(true, setting) => self.fill.set(setting, edits.place(), edits),
                Said::Sets(false, setting) => self.stroke.set(setting, edits.place(), edits),
                Said::Paints => self.read(edits),
                Said::Unclear => {
                    self.forget();
                    0
                }
                Said::Nothing => 0,
            },
        }
    }

    fn read(&mut self, edits: &mut Edits) -> usize {
        self.fill.read(edits) + self.stroke.read(edits)
    }

    fn take_back(&mut self, edits: &mut Edits) -> usize {
        self.fill.take_back(edits) + self.stroke.take_back(edits)
    }

    fn forget(&mut self) {
        self.fill.forget();
        self.stroke.forget();
    }
}

/// What `operation` says of the colours.
fn said(operation: &Operation<'_>) -> Said {
    let (operator, operands) = (operation.operator, operation.operands);
    let numbers = |count: usize| {
        let is_finite = |token: &Token| matches!(token, Token::Number(n) if n.is_finite());
        operands.len() == count && operands.iter().all(is_finite)
    };
    let is_fill = operator.first().is_some_and(u8::is_ascii_lowercase);
    let is_clear = match operator {
        b"g" | b"G" => numbers(1),
        b"rg" | b"RG" => numbers(3),
        b"k" | b"K" => numbers(4),
        b"cs" | b"CS" => matches!(operands, [Token::Name(_)]),
        b"sc" | b"SC" | b"scn" | b"SCN" => operation.complete,
        // Nothing of these paints, or changes what sets a colour.
        b"w" | b"J" | b"j" | b"M" | b"d" | b"i" | b"cm" | b"m" | b"l" | b"c" | b"v" | b"y"
        | b"h" | b"re" | b"n" | b"W" | b"W*" | b"BT" | b"ET" | b"Tc" | b"Tw" | b"Tz" | b"TL"
        | b"Tf" | b"Tr" | b"Ts" | b"Td" | b"TD" | b"Tm" | b"T*" | b"BMC" | b"BDC" | b"EMC"
        | b"MP" | b"DP" | b"BX" | b"EX" => return Said::Nothing,
        b"S" | b"s" | b"f" | b"F" | b"f*" | b"B" | b"B*" | b"b" | b"b*" | b"Tj" | b"TJ" | b"'"
        | b"\"" | b"sh" | b"Do" | b"BI" => return Said::Paints,
        // Among them `gs` and `ri`, which have a colour converted another way,
        // and `d1`, after which none is set (9.6.4).
        _ => return Said::Unclear,
    };
    match is_clear {
        true => Said::Sets(
            is_fill,
            Setting {
                operator: operator.to_vec(),
                operands: operands.to_vec(),
            },
        ),
        false => Said::Unclear,
    }
}
