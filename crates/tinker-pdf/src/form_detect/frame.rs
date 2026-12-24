//! The frame a page is read in: its lines running to the right and following each
//! other downwards, whichever way they do on the page.
//!
//! A frame is a quarter turn, and a mirror where the page is read from the right, so
//! a point is carried into it and back by changing signs and order, and is the same
//! point again.

use tinker_pdf_content::{CharFlags, Quad, TextChar, TextPage, WritingMode};

use super::sweep::Rect;
use crate::observe::Observed;

/// A quarter turn, and which way the turned page is read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Frame {
    /// The quarter turns, counted counter-clockwise from the page's `x` axis, that
    /// its lines run at: 0 to 3.
    pub quarters: u8,
    /// Whether its lines are read from the right, so that what comes before a thing
    /// on its line is to the right of it on the page and to the left in the frame.
    pub mirrored: bool,
}

impl Frame {
    /// The frame of `page`, which `/Rotate` shows turned by `rotation` degrees: the
    /// quarter turn most of its printed characters' lines run at, or the one it is
    /// shown at where nothing is printed. Whether it is read from the right is said
    /// once the text stands in it ([`Frame::read_from_the_right`]).
    pub fn of(page: &TextPage, rotation: u16) -> Frame {
        let mut votes = [0usize; 4];
        for line in page.blocks().iter().flat_map(|block| &block.lines) {
            for c in line.chars.iter().filter(|c| printed(c)) {
                if let Some(vote) = quarter(&c.quad, line.wmode).and_then(|q| votes.get_mut(q)) {
                    *vote += 1;
                }
            }
        }
        let most = votes.iter().copied().max().unwrap_or(0);
        let quarters = if most == 0 {
            // A page shown turned clockwise is read along what was up on it.
            rotation / 90 % 4
        } else {
            let first = votes.iter().position(|votes| *votes == most);
            first.map_or(0, |q| u16::try_from(q).unwrap_or(0))
        };
        Frame {
            quarters: u8::try_from(quarters).unwrap_or(0),
            mirrored: false,
        }
    }

    /// The frame, mirrored where most of the lines of `page`, which stands in it, read
    /// right to left.
    pub fn read_from_the_right(self, page: &TextPage) -> Frame {
        let lines = page.blocks().iter().flat_map(|block| &block.lines);
        let printed = lines.filter(|line| !line.text.trim().is_empty());
        let (mut from_the_right, mut all) = (0usize, 0usize);
        for line in printed {
            all += 1;
            from_the_right += usize::from(line.rtl);
        }
        Frame {
            mirrored: from_the_right * 2 > all,
            ..self
        }
    }

    /// A point of the page, in the frame.
    pub fn point(self, (x, y): (f64, f64)) -> (f64, f64) {
        let (x, y) = match self.quarters {
            0 => (x, y),
            1 => (y, -x),
            2 => (-x, -y),
            _ => (-y, x),
        };
        if self.mirrored {
            (-x, y)
        } else {
            (x, y)
        }
    }

    /// A point of the frame, on the page.
    pub fn back(self, (x, y): (f64, f64)) -> (f64, f64) {
        let x = if self.mirrored { -x } else { x };
        let (x, y) = match self.quarters {
            0 => (x, y),
            1 => (-y, x),
            2 => (-x, -y),
            _ => (y, -x),
        };
        // No −0, which a zero that changed its sign is.
        (x + 0.0, y + 0.0)
    }

    /// A rectangle of the page, in the frame.
    pub fn rect(self, rect: Rect) -> Rect {
        ordered(self.point((rect.0, rect.1)), self.point((rect.2, rect.3)))
    }

    /// A rectangle of the frame, on the page.
    pub fn rect_back(self, rect: Rect) -> Rect {
        ordered(self.back((rect.0, rect.1)), self.back((rect.2, rect.3)))
    }

    /// What `observed` read off the page, turned into the frame and not mirrored, for
    /// the reading order and its tables: every character, line, rule, shade and image
    /// where the turn carries it, and vertical lines that run along the frame's lines
    /// as horizontal ones, each character's quad with its lower edge along the line.
    pub fn turned(self, observed: &Observed) -> Observed {
        let turn = Frame {
            mirrored: false,
            ..self
        };
        let mut out = observed.clone();
        for block in out.text.blocks_mut() {
            for line in &mut block.lines {
                let first = line.chars.iter().find_map(|c| quarter(&c.quad, line.wmode));
                let down = line.wmode == WritingMode::Vertical
                    && first == Some(usize::from(self.quarters));
                for c in &mut line.chars {
                    c.quad = turn.quad(&c.quad, down);
                    c.origin = turn.point(c.origin);
                }
                line.quad = turn.quad(&line.quad, down);
                if down {
                    line.wmode = WritingMode::Horizontal;
                }
            }
            block.quad = turn.quad(&block.quad, false);
        }
        for rule in &mut out.rules {
            let (along, across) = if rule.horizontal {
                ((rule.from, rule.at), (rule.to, rule.at))
            } else {
                ((rule.at, rule.from), (rule.at, rule.to))
            };
            let (x0, y0, x1, y1) = ordered(turn.point(along), turn.point(across));
            rule.horizontal = rule.horizontal == (self.quarters % 2 == 0);
            (rule.at, rule.from, rule.to) = if rule.horizontal {
                (y0, x0, x1)
            } else {
                (x0, y0, y1)
            };
        }
        for fill in &mut out.fills {
            fill.rect = turn.rect(fill.rect);
        }
        for image in &mut out.images {
            *image = turn.rect(*image);
        }
        out
    }

    /// A quad of the page in the frame, its lower edge along the lines: a vertical
    /// line's quad, whose glyphs stand upright while the line runs `down`, has its
    /// left side there.
    fn quad(self, quad: &Quad, down: bool) -> Quad {
        let [ll, lr, ul, ur] = if down {
            [quad.ul, quad.ll, quad.ur, quad.lr]
        } else {
            [quad.ll, quad.lr, quad.ul, quad.ur]
        };
        Quad {
            ul: self.point(ul),
            ur: self.point(ur),
            ll: self.point(ll),
            lr: self.point(lr),
        }
    }
}

/// The rectangle two points are corners of.
pub(super) fn ordered(a: (f64, f64), b: (f64, f64)) -> Rect {
    (a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1))
}

/// Whether a character is on the page: a glyph that is painted, says something and is
/// not cut away.
pub(super) fn printed(c: &TextChar) -> bool {
    let painted = c.flags.contains(CharFlags::FILLED) || c.flags.contains(CharFlags::STROKED);
    painted
        && !c.flags.contains(CharFlags::CLIPPED)
        && c.quad.is_finite()
        && !c.text.trim().is_empty()
}

/// The quarter turn, 0 to 3, a line in `mode` runs at where one of its glyphs has
/// `quad`: along the glyph's lower edge, or down its left side where the line is
/// vertical. `None` for one that runs at another angle.
fn quarter(quad: &Quad, mode: WritingMode) -> Option<usize> {
    let (from, to) = match mode {
        WritingMode::Horizontal => (quad.ll, quad.lr),
        WritingMode::Vertical => (quad.ul, quad.ll),
    };
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    // Within about six degrees, as the reading order has it.
    let near = |along: f64, across: f64| along > 0.0 && across.abs() <= along * 0.1;
    if near(dx, dy) {
        Some(0)
    } else if near(dy, dx) {
        Some(1)
    } else if near(-dx, dy) {
        Some(2)
    } else if near(-dy, dx) {
        Some(3)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_carries_a_point_there_and_back() {
        let points = [(3.0, 5.0), (0.0, 0.0), (-2.5, 71.25)];
        for quarters in 0..4 {
            for mirrored in [false, true] {
                let frame = Frame { quarters, mirrored };
                for point in points {
                    assert_eq!(frame.back(frame.point(point)), point);
                }
                let rect = (1.0, 2.0, 30.0, 40.0);
                assert_eq!(frame.rect_back(frame.rect(rect)), rect);
            }
        }
        // A line that runs up the page runs to the right in its frame, and what is left
        // of it on the page is over it.
        let up = Frame {
            quarters: 1,
            mirrored: false,
        };
        assert_eq!(up.point((0.0, 10.0)), (10.0, 0.0));
        assert_eq!(up.point((-4.0, 0.0)), (0.0, 4.0));
    }
}
