//! The path under construction in a stream that is rewritten (8.5.2), and where it goes on
//! from once operators around it are others than they were.

use tinker_pdf_content::{Operation, Token};

/// Whether `operation` adds to the path under construction: one that does has its operands.
pub(crate) fn constructs(operation: &Operation<'_>) -> bool {
    let takes = match operation.operator {
        b"h" => 0,
        b"m" | b"l" => 2,
        b"v" | b"y" | b"re" => 4,
        b"c" => 6,
        _ => return false,
    };
    takes_numbers(operation, takes)
}

/// Whether `operator` paints the path under construction, and ends it (8.5.3).
pub(crate) fn paints_path(operator: &[u8]) -> bool {
    matches!(
        operator,
        b"f" | b"F" | b"f*" | b"B" | b"B*" | b"b" | b"b*" | b"S" | b"s"
    )
}

/// Whether `operator` ends the path under construction, painted or not.
pub(crate) fn ends_path(operator: &[u8]) -> bool {
    paints_path(operator) || operator == b"n"
}

/// Whether the last `count` operands of `operation` are there, and are numbers.
pub(crate) fn takes_numbers(operation: &Operation<'_>, count: usize) -> bool {
    let operands = operation.operands;
    let taken = operands.len().checked_sub(count);
    let taken = taken.and_then(|from| operands.get(from..));
    let is_number = |token: &Token| matches!(token, Token::Number(v) if v.is_finite());
    taken.is_some_and(|taken| taken.iter().all(is_number))
}

/// Whether the current point is another than it was, and whether where the last subpath
/// begins is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Moved {
    pen: bool,
    start: bool,
}

impl Moved {
    /// Both, as a path leaves them that was written there, or that is gone.
    pub(crate) const BOTH: Moved = Moved {
        pen: true,
        start: true,
    };

    /// `operator`, which adds to the path, goes on from there. Whether what it adds turns on
    /// a point that is another.
    pub(crate) fn goes_on(&mut self, operator: &[u8]) -> bool {
        let is_read = match operator {
            b"v" => self.pen,
            // Back to where the subpath begins (8.5.2.1).
            b"h" => self.start,
            _ => false,
        };
        self.pen = false;
        self.start &= !matches!(operator, b"m" | b"re");
        is_read
    }
}
