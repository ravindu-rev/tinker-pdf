//! A path as it is constructed (8.5.2): the current point, for a curve that begins
//! or ends on a control point; the sides of what may be a rectangle; and the close
//! that the painter after it can make.

use super::{by_decimals, numbers, spelled};
use crate::device::Operation;
use crate::emit::write_compact_operation;
use crate::filter::{Edits, Place};
use crate::tokenizer::Token;

type Point = (f64, f64);

/// What is known of the path at the operator at hand.
#[derive(Debug, Default)]
pub(super) struct Path {
    /// The current point and where its subpath began, as the stream has them, while
    /// the space is the one they were given in.
    current: Option<Point>,
    start: Option<Point>,
    /// The sides drawn since an `m` right before.
    sides: Option<Sides>,
    /// The `h` right before.
    closed: Option<Place>,
    painted: Option<Painted>,
}

/// Sides that go as those of an `re` do, from a corner.
#[derive(Debug)]
struct Sides {
    from: Point,
    to: Point,
    count: usize,
    place: Place,
    /// How many bytes they are.
    cost: usize,
}

/// A path that was closed and painted, written both ways: which of the two stands
/// shows what follows, for they leave another point current.
#[derive(Debug)]
struct Painted {
    by_two: Place,
    by_one: Place,
}

impl Sides {
    fn new(from: Point, place: Place, cost: usize) -> Sides {
        Sides {
            from,
            to: from,
            count: 0,
            place,
            cost,
        }
    }

    /// The same with a side to `to`, where one of a rectangle goes there next.
    fn then(mut self, to: Point, place: &Place, cost: usize) -> Option<Sides> {
        let is_next = match self.count {
            0 => to.1 == self.from.1,
            1 => to.0 == self.to.0,
            2 => to == (self.from.0, self.to.1),
            _ => false,
        };
        if self.count < 2 {
            self.to = to;
        }
        self.count += 1;
        self.place = self.place.to(place);
        self.cost += cost;
        is_next.then_some(self)
    }

    /// The `re` that they are with an `h` after them, where that is shorter.
    fn closed(self, is_rounded: bool) -> Option<(Vec<u8>, Place)> {
        let (x, y) = self.from;
        let extent = |from, to| extent(from, to, is_rounded);
        let sides = [extent(x, self.to.0)?, extent(y, self.to.1)?];
        let rectangle = spelled(&[x, y, sides[0], sides[1]], b"re");
        let is_shorter = self.count == 3 && rectangle.len() < self.cost + 1;
        is_shorter.then_some((rectangle, self.place))
    }
}

/// What is to be added to `from` for `to`, in the fewest decimals: to the last bit, or
/// where the two are rounded by as much as decimals that add up are off in their last
/// bits.
fn extent(from: f64, to: f64, is_rounded: bool) -> Option<f64> {
    let by = to - from;
    let off = match is_rounded {
        true => 2.0 * f64::EPSILON * (from.abs() + to.abs()),
        false => 0.0,
    };
    let mut tried = by_decimals(by).chain([by]);
    tried.find(|by| (from + by - to).abs() <= off)
}

impl Path {
    /// The operator at hand stands between two that construct the path, or between
    /// the last of them and its painter.
    pub(super) fn part(&mut self) {
        self.sides = None;
        self.closed = None;
    }

    /// The space changes that coordinates are in.
    pub(super) fn space_changes(&mut self) {
        self.current = None;
        self.start = None;
    }

    /// What comes next may begin with the current point as it was, and leave another.
    pub(super) fn end(&mut self, edits: &mut Edits) {
        self.settle(false, edits);
        self.space_changes();
    }

    /// Has a path closed and painted stand as it was, or by one operator where the
    /// current point `is_dead`: another is set before it is asked for.
    fn settle(&mut self, is_dead: bool, edits: &mut Edits) {
        if let Some(Painted { by_two, by_one }) = self.painted.take() {
            edits.take_back(if is_dead { by_two } else { by_one });
        }
    }

    /// Writes an operator that constructs the path (8.5.2.1), whose points may be rounded.
    /// How many more stand.
    pub(super) fn constructs(
        &mut self,
        operation: &Operation<'_>,
        is_rounded: bool,
        edits: &mut Edits,
    ) -> isize {
        let operands = operation.operands;
        let sides = self.sides.take();
        self.closed = None;
        match operation.operator {
            b"m" => {
                if let Some([x, y]) = numbers(operands) {
                    self.settle(true, edits);
                    let (place, cost) = write(edits, operands, b"m");
                    self.sides = Some(Sides::new((x, y), place, cost));
                    (self.current, self.start) = (Some((x, y)), Some((x, y)));
                    return 1;
                }
            }
            b"l" => {
                if let Some([x, y]) = numbers(operands) {
                    self.settle(true, edits);
                    let (place, cost) = write(edits, operands, b"l");
                    self.sides = sides.and_then(|sides| sides.then((x, y), &place, cost));
                    self.current = Some((x, y));
                    return 1;
                }
            }
            b"h" if operands.is_empty() => {
                self.settle(true, edits);
                self.current = self.start;
                let rectangle = sides.and_then(|sides| sides.closed(is_rounded));
                if let Some((rectangle, place)) = rectangle {
                    edits.take_back(place);
                    edits.write_with(|out| out.extend_from_slice(&rectangle));
                    // For the four operators there were.
                    return -3;
                }
                self.closed = Some(write(edits, operands, b"h").0);
                return 1;
            }
            b"re" => {
                if let Some([x, y, _, _]) = numbers(operands) {
                    self.settle(true, edits);
                    write(edits, operands, b"re");
                    (self.current, self.start) = (Some((x, y)), Some((x, y)));
                    return 1;
                }
            }
            b"c" => {
                if let Some([x1, y1, x2, y2, x3, y3]) = numbers(operands) {
                    self.settle(true, edits);
                    let begun = self.current.replace((x3, y3));
                    match operands {
                        [_, _, rest @ ..] if begun == Some((x1, y1)) => write(edits, rest, b"v"),
                        [first, second, _, _, rest @ ..] if (x2, y2) == (x3, y3) => {
                            let operands = [&[first.clone(), second.clone()], rest].concat();
                            write(edits, &operands, b"y")
                        }
                        _ => write(edits, operands, b"c"),
                    };
                    return 1;
                }
            }
            // The one that begins with the point that is current.
            b"v" => {
                if let Some([_, _, x3, y3]) = numbers(operands) {
                    self.settle(false, edits);
                    write(edits, operands, b"v");
                    self.current = Some((x3, y3));
                    return 1;
                }
            }
            b"y" => {
                if let Some([_, _, x3, y3]) = numbers(operands) {
                    self.settle(true, edits);
                    write(edits, operands, b"y");
                    self.current = Some((x3, y3));
                    return 1;
                }
            }
            _ => {}
        }
        // One that is not written as it should be.
        self.settle(false, edits);
        self.space_changes();
        write(edits, operands, operation.operator);
        1
    }

    /// Writes an operator that ends the path (8.5.3), whether it paints it or not.
    pub(super) fn paints(&mut self, operation: &Operation<'_>, edits: &mut Edits) {
        let closed = self.closed.take();
        let (by_two, _) = write(edits, operation.operands, operation.operator);
        let closing: Option<&[u8]> = match operation.operator {
            b"S" => Some(b"s"),
            b"B" => Some(b"b"),
            b"B*" => Some(b"b*"),
            _ => None,
        };
        if let (Some(closed), Some(closing), []) = (closed, closing, operation.operands) {
            let (by_one, _) = write(edits, &[], closing);
            self.painted = Some(Painted {
                by_two: closed.to(&by_two),
                by_one,
            });
        }
        self.sides = None;
        self.space_changes();
    }
}

/// Writes an operator in the place of the one at hand. Where it stands, and how many
/// bytes it is with what keeps it apart.
fn write(edits: &mut Edits, operands: &[Token], operator: &[u8]) -> (Place, usize) {
    let before = edits.place();
    let mut cost = 0;
    edits.write_with(|out| {
        let begun = out.len();
        write_compact_operation(out, operands, operator);
        cost = out.len() - begun + 1;
    });
    (edits.place().since(&before), cost)
}
