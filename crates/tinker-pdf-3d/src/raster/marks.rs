//! The edges and the vertices of a mesh.

use crate::budget::Budget;
use crate::clod::Mesh;
use crate::scene::Refused;

/// An edge or a line, or a vertex or a point where both its ends are one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Mark {
    /// The triangle, the line or the point of its mesh that it is of. Its
    /// shaders and its colours are that one's.
    pub(super) element: u32,
    /// The corners of that one that it goes from and to.
    pub(super) ends: [u8; 2],
}

/// The side of a triangle that goes from one of its corners to the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Side {
    /// The places at its ends, the lower first.
    pub(super) places: [u32; 2],
    pub(super) face: u32,
    pub(super) from: u8,
    /// The place of the corner across from it.
    pub(super) across: u32,
}

impl Side {
    /// The corner it goes to.
    pub(super) fn to(&self) -> u8 {
        (self.from + 1) % 3
    }

    fn mark(&self) -> Mark {
        Mark {
            element: self.face,
            ends: [self.from, self.to()],
        }
    }
}

/// For each position of a mesh the first that lies where it does. A file may
/// have a position once for every face at it, and they are one place all the
/// same.
pub(super) fn places(mesh: &Mesh, budget: &mut Budget) -> Result<Vec<u32>, Refused> {
    let count = mesh.positions.len();
    let (before, each) = (budget.bytes(), (count * size_of::<u32>()) as u64);
    budget.sample(count as u64)?;
    budget.hold(2 * each)?;
    let at = |position: &u32| {
        let at = mesh.positions.get(*position as usize);
        // The two noughts are one place.
        at.copied().unwrap_or_default().map(|part| part + 0.0)
    };
    let mut order: Vec<u32> = (0..count as u32).collect();
    order.sort_unstable_by(|one, other| {
        let mut parts = at(one).into_iter().zip(at(other));
        let differ = parts.find_map(|(a, b)| Some(a.total_cmp(&b)).filter(|order| order.is_ne()));
        differ.unwrap_or_else(|| one.cmp(other))
    });
    let mut places = vec![0; count];
    let mut first = None;
    for position in &order {
        let same = |first: &u32| at(first).map(f32::to_bits) == at(position).map(f32::to_bits);
        let place = *first.filter(same).get_or_insert(*position);
        first = Some(place);
        if let Some(slot) = places.get_mut(*position as usize) {
            *slot = place;
        }
    }
    budget.settle(before, each);
    Ok(places)
}

/// The edges of a mesh's faces: of the sides that lie on one another the one
/// that `choose` takes, if it takes any.
///
/// They are handed to it in the order of the faces. A side both ends of which
/// are in one place is none.
pub(super) fn edges(
    mesh: &Mesh,
    places: &[u32],
    budget: &mut Budget,
    mut choose: impl FnMut(&[Side]) -> Option<usize>,
) -> Result<Vec<Mark>, Refused> {
    budget.sample(3 * mesh.len() as u64)?;
    let before = budget.bytes();
    budget.hold(3 * mesh.len() as u64 * size_of::<Side>() as u64)?;
    let mut sides = Vec::with_capacity(3 * mesh.len());
    for face in 0..mesh.len() {
        let place = |corner: usize| {
            let corner = mesh.corner(face, corner)?;
            places.get(corner.position as usize).copied()
        };
        let (Some(a), Some(b), Some(c)) = (place(0), place(1), place(2)) else {
            continue;
        };
        for (from, [a, b, across]) in (0..).zip([[a, b, c], [b, c, a], [c, a, b]]) {
            if a != b {
                sides.push(Side {
                    places: [a.min(b), a.max(b)],
                    face: face as u32,
                    from,
                    across,
                });
            }
        }
    }
    sides.sort_unstable();
    let mut marks = Vec::new();
    for edge in sides.chunk_by(|one, other| one.places == other.places) {
        if let Some(side) = choose(edge).and_then(|which| edge.get(which)) {
            budget.keep::<Mark>()?;
            marks.push(side.mark());
        }
    }
    budget.settle(before, size_of_val(&marks[..]) as u64);
    Ok(marks)
}

/// The vertices of a mesh, each place once, by the first corner that is there.
pub(super) fn vertices(
    mesh: &Mesh,
    places: &[u32],
    budget: &mut Budget,
) -> Result<Vec<Mark>, Refused> {
    budget.sample((mesh.len() * mesh.corners()) as u64)?;
    let mut had = vec![false; places.len()];
    let mut marks = Vec::new();
    for element in 0..mesh.len() {
        for end in 0..mesh.corners() {
            let place = mesh.corner(element, end).and_then(|corner| {
                let place = places.get(corner.position as usize)?;
                had.get_mut(*place as usize)
            });
            if place.is_some_and(|had| !std::mem::replace(had, true)) {
                budget.keep::<Mark>()?;
                marks.push(Mark {
                    element: element as u32,
                    ends: [end as u8; 2],
                });
            }
        }
    }
    Ok(marks)
}

/// The lines of a line set, or the points of a point set.
pub(super) fn elements(mesh: &Mesh, budget: &mut Budget) -> Result<Vec<Mark>, Refused> {
    budget.sample(mesh.len() as u64)?;
    budget.hold(mesh.len() as u64 * size_of::<Mark>() as u64)?;
    let last = mesh.corners() as u8 - 1;
    let mark = |element| Mark {
        element,
        ends: [0, last],
    };
    Ok((0..mesh.len() as u32).map(mark).collect())
}
