//! Where on a page each element of a content document is.
//!
//! Feature documentation: `docs/features/creation.md`, *HTML in a box*.

use std::collections::BTreeMap;

use tinker_pdf_css::cascade::StyleTree;
use tinker_pdf_css::property::{Display, Float, Position};
use tinker_pdf_layout::{FrameKind, Page as LayoutPage, TextRun};

use super::paint::{run_reach, OnPage};
use super::read::PX_TO_PT;
use super::xhtml::Dom;

/// How far apart two pieces of a line are, in points, that meet.
const NEAR: f64 = 1e-6;

/// Where on one page each element of a document is ([`Places::of`]).
///
/// An element that is a box is at its border box (`css-box-3` §4), or at the part
/// of it in each column that it is cut into. One that is none, a `<b>` or an `<a>`
/// in a line, is where what is in it is: a rectangle for each line, round its text,
/// as high as a link's over it is ([`super::paint::run_rect`]), and round the boxes
/// that are set there. A formula is one thing on its line, and so is a part of one.
///
/// Each is its left, its bottom, its right and its top, in points from the page's
/// lower left corner, round what the clips above it leave of it where the
/// transforms above it take it.
///
/// What is on the page is held once, whatever it is in: an element that is no box is
/// put together when it is asked for, so that a word in a hundred of them is one
/// word.
#[derive(Clone, Debug, Default)]
pub(crate) struct Places {
    /// What is in lines, and in no box there, in the order of the elements it is of.
    pieces: Vec<Piece>,
    /// Each part of the box of each element that is one, in their order.
    boxes: Vec<(usize, [f64; 4])>,
    /// For each element, one past the last that is in it.
    ends: Vec<usize>,
}

/// Something that is in a line, and in each element round it there that is no box.
#[derive(Clone, Copy, Debug)]
struct Piece {
    /// The element that it is the box of, or that its text is in.
    node: usize,
    /// The innermost element round it that is a box, whose line it is in: those
    /// round that one do not have it.
    within: Option<usize>,
    /// The `<math>` of the formula that it is a part of.
    formula: Option<usize>,
    /// Its stamp in the order of the document ([`TextRun::order`]).
    order: usize,
    rect: [f64; 4],
}

impl Places {
    /// Where the elements of `dom`, whose styles are `styles`, are on `laid`, a page
    /// that says where its boxes are and is drawn `on`.
    pub(crate) fn of(dom: &Dom, styles: &StyleTree, laid: &LayoutPage, on: &OnPage<'_>) -> Places {
        let frames = laid.frames.as_deref().unwrap_or_default();
        let node = |anchor: Option<u32>| {
            let node = usize::try_from(anchor?).ok()?;
            (node < dom.nodes.len()).then_some(node)
        };
        let pictures = laid
            .replaced
            .iter()
            .filter_map(|picture| node(picture.anchor));
        let pictures = crate::sort::set(pictures);
        // The boxes of an element's `::before` and `::after` have its anchor as well,
        // and later stamps than its own.
        let mut own: BTreeMap<usize, usize> = BTreeMap::new();
        for frame in frames {
            if let (FrameKind::Box { order }, Some(node)) = (frame.kind, node(frame.anchor)) {
                if pictures.contains(&node) || is_a_box(dom, styles, node) {
                    let least = own.entry(node).or_insert(order);
                    *least = order.min(*least);
                }
            }
        }

        // An element comes after the one it is in, so what that is in is known.
        let mut within: Vec<Option<usize>> = Vec::with_capacity(dom.nodes.len());
        let mut formulas: Vec<Option<usize>> = Vec::with_capacity(dom.nodes.len());
        for (at, node) in dom.nodes.iter().enumerate() {
            let above = |of: &[Option<usize>]| of.get(node.parent?).copied().flatten();
            within.push(own.contains_key(&at).then_some(at).or(above(&within)));
            formulas.push(above(&formulas).or(node.is_mathml().then_some(at)));
        }
        let mut ends: Vec<usize> = (1..=dom.nodes.len()).collect();
        for (at, node) in dom.nodes.iter().enumerate().rev() {
            let end = ends.get(at).copied().unwrap_or_default();
            if let Some(parent) = node.parent.and_then(|parent| ends.get_mut(parent)) {
                *parent = end.max(*parent);
            }
        }
        let of = |list: &[Option<usize>], node: usize| list.get(node).copied().flatten();

        // Where in the text a box on a line is, and a formula, whose bars say nothing
        // of it.
        let atomics = laid.atomics.iter();
        let set = crate::sort::map(
            atomics.filter_map(|atomic| Some((node(atomic.anchor)?, atomic.unit.order))),
        );
        let mut stamps: BTreeMap<usize, usize> = BTreeMap::new();
        for run in &laid.runs {
            if let Some(formula) = node(run.anchor).and_then(|node| of(&formulas, node)) {
                stamps.entry(formula).or_insert(run.order);
            }
        }

        let mut boxes = Vec::new();
        let mut pieces = Vec::new();
        for frame in frames {
            let Some(node) = node(frame.anchor) else {
                continue;
            };
            let formula = of(&formulas, node);
            let (whose, order) = match (frame.kind, own.get(&node)) {
                (FrameKind::Box { order }, Some(own)) if order == *own => {
                    let parent = dom.nodes.get(node).and_then(|node| node.parent);
                    let outer = parent.and_then(|parent| of(&within, parent));
                    (Some(outer), set.get(&node).copied().unwrap_or(order))
                }
                (FrameKind::Box { order }, None) => (Some(of(&within, node)), order),
                (FrameKind::Drawing, None) if formula.is_some() => {
                    let stamp = formula.and_then(|formula| stamps.get(&formula));
                    (
                        Some(of(&within, node)),
                        stamp.copied().unwrap_or(usize::MAX),
                    )
                }
                // A line, or what is generated in a box or drawn for it.
                _ => continue,
            };
            let place = [frame.x, frame.y, frame.width, frame.height];
            let Some(rect) = around(&on.shown(frame.anchor, false, place)) else {
                continue;
            };
            let is_own = own.contains_key(&node);
            if is_own {
                boxes.push((node, rect));
            }
            if let Some(within) = whose.filter(|_| !is_own || in_flow(styles, node)) {
                pieces.push(Piece {
                    node,
                    within,
                    formula,
                    order,
                    rect,
                });
            }
        }
        for run in &laid.runs {
            let Some(node) = node(run.anchor) else {
                continue;
            };
            let within = of(&within, node);
            // Text in a box, and in nothing else there, is in no element but that.
            if within == Some(node) {
                continue;
            }
            if let Some(rect) = around(&on.shown(run.anchor, true, reach(run))) {
                pieces.push(Piece {
                    node,
                    within,
                    formula: of(&formulas, node),
                    order: run.order,
                    rect,
                });
            }
        }
        crate::sort::by(&mut boxes, |(a, _), (b, _)| a.cmp(b));
        crate::sort::by(&mut pieces, |a, b| a.node.cmp(&b.node));
        Places {
            pieces,
            boxes,
            ends,
        }
    }

    /// Calls `each` with each element that is on the page, in the order of the
    /// document, and the rectangles where it is.
    pub(crate) fn each(&self, mut each: impl FnMut(usize, &[[f64; 4]])) {
        let mut boxes = self.boxes.as_slice();
        let mut inside: Vec<Piece> = Vec::new();
        let mut rects: Vec<[f64; 4]> = Vec::new();
        for (node, end) in self.ends.iter().enumerate() {
            rects.clear();
            let own = boxes.iter().take_while(|(of, _)| *of == node).count();
            if own > 0 {
                let (own, rest) = boxes.split_at(own);
                rects.extend(own.iter().map(|(_, rect)| *rect));
                boxes = rest;
            } else {
                let from = self.pieces.partition_point(|piece| piece.node < node);
                let to = self.pieces.partition_point(|piece| piece.node < *end);
                let pieces = self.pieces.get(from..to).unwrap_or_default().iter();
                inside.clear();
                inside.extend(pieces.filter(|piece| piece.within.is_none_or(|of| of < node)));
                crate::sort::by(&mut inside, |a, b| a.order.cmp(&b.order));
                put_together(&inside, node, &mut rects);
            }
            if !rects.is_empty() {
                each(node, &rects);
            }
        }
    }
}

/// The rectangles of an element that is no box, of what is in it, which is in the
/// order of the document.
fn put_together(inside: &[Piece], node: usize, rects: &mut Vec<[f64; 4]>) {
    // A formula round the element, which is a part of it then, or one in it.
    let formula = |piece: &Piece| piece.formula.map(|formula| formula.max(node));
    for part in inside.chunk_by(|a, b| formula(a).is_some() && formula(a) == formula(b)) {
        let whole = part.iter().map(|piece| piece.rect).reduce(both);
        let Some(mut next) = whole else {
            continue;
        };
        // One with the last where both are on one line and nothing is between them,
        // and that with the one before it.
        while let Some(last) = rects.last().copied().filter(|last| meet(last, &next)) {
            next = both(last, next);
            rects.pop();
        }
        rects.push(next);
    }
}

/// Whether the first of the boxes with an element's anchor is its own. One that is in
/// a line, or shown nowhere, makes none, and those it has are generated before and
/// after what is in it.
fn is_a_box(dom: &Dom, styles: &StyleTree, node: usize) -> bool {
    let style = |node: usize| styles.styles.get(node);
    let Some(own) = style(node) else {
        return false;
    };
    let parent = dom.nodes.get(node).and_then(|node| node.parent);
    // An item of a flex container is a block (`css-display-3` §2.7).
    let item = parent
        .and_then(style)
        .is_some_and(|parent| matches!(parent.display, Display::Flex | Display::InlineFlex));
    match own.display {
        Display::Inline => item || !in_flow(styles, node),
        _ => true,
    }
}

/// Whether an element is where it is in the text: neither a float nor put somewhere
/// by its `position`, which is no part of what is round it.
fn in_flow(styles: &StyleTree, node: usize) -> bool {
    styles.styles.get(node).is_none_or(|style| {
        style.float == Float::None
            && !matches!(style.position, Position::Absolute | Position::Fixed)
    })
}

/// How far a run of text reaches: its left, its top, its width and its height, as
/// layout has them.
fn reach(run: &TextRun) -> [f64; 4] {
    let (below, above) = run_reach(run);
    let (below, above) = (below / PX_TO_PT, above / PX_TO_PT);
    [run.x, run.y - above, run.width, above + below]
}

/// The rectangle round a shape: its left, its bottom, its right and its top. `None`
/// for one with no area.
fn around(shape: &[(f64, f64)]) -> Option<[f64; 4]> {
    let points = shape.iter().map(|(x, y)| [*x, *y, *x, *y]);
    let sides = points.reduce(both)?;
    (sides[0] < sides[2] && sides[1] < sides[3]).then_some(sides)
}

/// The rectangle round two of them.
fn both(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}

/// Whether two rectangles are side by side on one line: they touch, and one is beside
/// more than half of the other.
fn meet(a: &[f64; 4], b: &[f64; 4]) -> bool {
    let beside = a[3].min(b[3]) - a[1].max(b[1]);
    let lower = (a[3] - a[1]).min(b[3] - b[1]);
    a[0].max(b[0]) <= a[2].min(b[2]) + NEAR && beside > lower / 2.0
}
