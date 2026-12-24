//! The cell of a tiling pattern (8.7.3.1), and the tiles of its lattice under the
//! rectangles.

use std::collections::{BTreeSet, HashSet};

use tinker_pdf_cos::{first_numbers_at, Dict, DocumentEditor, ObjRef, Object, Rect, Resolve};

use super::{placement_key, Matrix, PlacementKey, MAX_PLACEMENTS};

/// The tiling pattern `name` selects in `scope`: a pattern stream with
/// `/PatternType 1` (8.7.3.1), and its dictionary. A shading pattern is a
/// dictionary and draws no content, and answers `None`.
pub(super) fn resolve_tiling_cell(
    editor: &DocumentEditor,
    scope: &Dict,
    name: &[u8],
) -> Option<(ObjRef, Dict)> {
    let table = Resolve::resolve_key(editor, scope, editor.intern(b"Pattern"));
    let reference = table.as_dict()?.get_ref(editor.intern(name))?;
    // A stream the editor wrote reads back as its dictionary, and one in the
    // file as a stream; either way the content is `stream_bytes`'.
    let object = editor.get(reference)?;
    let dict = match &object {
        Object::Stream(stream) => stream.dict.clone(),
        other => other.as_dict()?.clone(),
    };
    let kind = Resolve::resolve_key(editor, &dict, editor.intern(b"PatternType")).as_int();
    (kind == Some(1)).then_some((reference, dict))
}

/// What places a cell's lattice.
pub(super) struct Lattice {
    /// The pattern's own `/Matrix`, from its space to that of what paints with it.
    matrix: Matrix,
    bbox: Rect,
    step: (f64, f64),
}

impl Lattice {
    /// The lattice of the pattern `dict`; `None` where a number it is placed by is
    /// missing, is none, or places nothing.
    pub(super) fn read(editor: &DocumentEditor, dict: &Dict) -> Option<Lattice> {
        let number = |key: &[u8]| {
            Resolve::resolve_key(editor, dict, editor.intern(key))
                .as_number()
                .filter(|v| v.is_finite() && *v != 0.0)
        };
        let key = editor.intern(b"Matrix");
        let matrix = match Resolve::resolve_key(editor, dict, key).is_null() {
            true => Matrix::IDENTITY,
            false => Matrix::from_operands(&first_numbers_at::<6, _>(editor, dict, key)?)?,
        };
        Some(Lattice {
            matrix,
            bbox: Rect::read(editor, dict, editor.intern(b"BBox"))?,
            step: (number(b"XStep")?, number(b"YStep")?),
        })
    }

    /// Where each tile under a rectangle puts the cell, its lattice anchored to each of
    /// `bases`, and whether that is every one of them ([`cell_tiles`]).
    pub(super) fn tiles(
        &self,
        bases: &[Matrix],
        areas: &[Rect],
        seen: &mut HashSet<PlacementKey>,
    ) -> (Vec<Matrix>, bool) {
        let Rect { x0, y0, x1, y1 } = self.bbox;
        cell_tiles(self.matrix, bases, [x0, y0, x1, y1], self.step, areas, seen)
    }
}

/// The inverse of an affine map, when it has one.
pub(super) fn invert(m: Matrix) -> Option<Matrix> {
    let det = m.a * m.d - m.b * m.c;
    if det == 0.0 || !det.is_finite() {
        return None;
    }
    let inverse = Matrix {
        a: m.d / det,
        b: -m.b / det,
        c: -m.c / det,
        d: m.a / det,
        e: (m.c * m.f - m.d * m.e) / det,
        f: (m.b * m.e - m.a * m.f) / det,
    };
    inverse.is_finite().then_some(inverse)
}

/// The lattice indices `k` whose tile `[b0 + k·step, b1 + k·step]` meets
/// `[lo, hi]`, as an inclusive range — empty when `first > last` — or `None`
/// when the step or the numbers cannot index a lattice at all.
fn lattice_range(lo: f64, hi: f64, b0: f64, b1: f64, step: f64) -> Option<(i64, i64)> {
    if step == 0.0 || !step.is_finite() {
        return None;
    }
    let (p, q) = ((lo - b1) / step, (hi - b0) / step);
    let (first, last) = (p.min(q).ceil(), p.max(q).floor());
    // A lattice index past a billion is a tile no page reaches, and a count
    // that cannot be held as an integer is not one this walk can bound.
    let limit = 1e9;
    if !first.is_finite() || !last.is_finite() || first.abs() > limit || last.abs() > limit {
        return None;
    }
    Some((first as i64, last as i64))
}

/// The transforms of every tile of a cell's lattice whose `/BBox` meets a
/// rectangle — pattern space carried to the page by `to_page`, the tile's
/// translation first (8.7.3.1) — or `None` when there are more than
/// [`MAX_PLACEMENTS`] of them or the lattice cannot be measured.
///
/// Every tile meeting a rectangle, whether or not the area the pattern fills
/// reaches it: this module does not follow paths, and a tile the fill does
/// not reach draws nothing, so measuring it can only remove more. That is the
/// direction this module errs in.
fn tiles(to_page: Matrix, bbox: [f64; 4], step: (f64, f64), areas: &[Rect]) -> Option<Vec<Matrix>> {
    let back = invert(to_page)?;
    let [bx0, by0, bx1, by1] = bbox;
    let mut seen: BTreeSet<(i64, i64)> = BTreeSet::new();
    let mut out = Vec::new();
    for area in areas {
        let corners = [
            back.apply(area.x0, area.y0),
            back.apply(area.x1, area.y0),
            back.apply(area.x0, area.y1),
            back.apply(area.x1, area.y1),
        ];
        let (mut px0, mut px1, mut py0, mut py1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
        for (x, y) in corners {
            px0 = px0.min(x);
            px1 = px1.max(x);
            py0 = py0.min(y);
            py1 = py1.max(y);
        }
        let (i0, i1) = lattice_range(px0, px1, bx0, bx1, step.0)?;
        let (j0, j1) = lattice_range(py0, py1, by0, by1, step.1)?;
        if i0 > i1 || j0 > j1 {
            continue;
        }
        let count = (i1 - i0 + 1).saturating_mul(j1 - j0 + 1);
        if count > MAX_PLACEMENTS as i64 {
            return None;
        }
        for i in i0..=i1 {
            for j in j0..=j1 {
                if seen.insert((i, j)) {
                    if seen.len() > MAX_PLACEMENTS {
                        return None;
                    }
                    out.push(Matrix::translate(i as f64 * step.0, j as f64 * step.1).then(to_page));
                }
            }
        }
    }
    Some(out)
}

/// Every tile one cell is measured at, over every space its lattice is
/// anchored to (`bases`), each transform once, and whether every
/// anchoring was measured: its lattice placeable, and its tiles within
/// what the cell has left of [`MAX_PLACEMENTS`], which `seen`, the tiles it
/// was measured at before, tells.
///
/// **The bound is the cell's, not an anchoring's.** A cell keeps up to
/// [`MAX_PLACEMENTS`] placements and [`tiles`] gives each anchoring up to as many
/// tiles, so bounding each anchoring alone would let one cell be measured at some
/// four thousand. An anchoring whose tiles would take the cell past the bound is
/// not measured at all.
pub(super) fn cell_tiles(
    matrix: Matrix,
    bases: &[Matrix],
    bbox: [f64; 4],
    step: (f64, f64),
    areas: &[Rect],
    seen: &mut HashSet<PlacementKey>,
) -> (Vec<Matrix>, bool) {
    let mut out: Vec<Matrix> = Vec::new();
    let mut here: HashSet<PlacementKey> = HashSet::new();
    let mut is_measured = true;
    for base in bases {
        let Some(placed) = tiles(matrix.then(*base), bbox, step, areas) else {
            is_measured = false;
            continue;
        };
        let unseen = |tile: &&Matrix| !seen.contains(&placement_key(**tile));
        if seen
            .len()
            .saturating_add(placed.iter().filter(unseen).count())
            > MAX_PLACEMENTS
        {
            is_measured = false;
            continue;
        }
        for tile in placed {
            seen.insert(placement_key(tile));
            if here.insert(placement_key(tile)) {
                out.push(tile);
            }
        }
    }
    (out, is_measured)
}
