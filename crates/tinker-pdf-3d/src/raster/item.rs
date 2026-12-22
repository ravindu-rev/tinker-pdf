//! A model where it stands, as it is drawn: its faces, and its lines and dots.

use std::sync::Arc;

use super::cover::{Extent, Spot, Triangle};
use super::cut::{cut, met, settle, Corner, Plane};
use super::marks::Mark;
use super::stroke::{Line, Stroke};
use super::{Stage, LAST_PLANE, NOWHERE};
use crate::clod::Mesh;
use crate::facet::{Eye, Facet};
use crate::scene::{Part, Sides};
use crate::surface::Surface;

/// A position of a mesh, before the camera and on the picture.
#[derive(Clone, Copy, Debug)]
pub(super) struct Seen {
    pub(super) at: [f64; 3],
    /// The planes it lies beyond. It has a spot where there are none.
    pub(super) beyond: u64,
    pub(super) spot: Spot,
}

/// A model where it stands, or its box, to be drawn; or what shows a section.
pub(super) struct Item {
    pub(super) mesh: Arc<Mesh>,
    /// What the corners of each of its parts have.
    pub(super) parts: Arc<[Part]>,
    /// Takes a place of the mesh's to the world, and these a normal of it.
    pub(super) to_world: [f64; 16],
    pub(super) cofactors: [[f64; 3]; 3],
    /// Which sides of its faces are drawn.
    pub(super) sides: Sides,
    /// How many of the stage's planes it is cut by.
    pub(super) planes: usize,
    /// Its positions.
    pub(super) seen: Vec<Seen>,
    /// What draws the faces of each part, or nothing where no part's are.
    pub(super) faces: Vec<Option<Surface>>,
    /// Its lines and its dots, what draws those of each part, and half of how
    /// wide they are, in parts of a pixel.
    pub(super) marks: Vec<Mark>,
    pub(super) inks: Vec<Option<Surface>>,
    pub(super) half: i64,
}

/// One of the triangles a face comes down to.
#[derive(Clone, Copy, Debug)]
pub(super) struct Piece {
    pub(super) triangle: Triangle,
    pub(super) shares: Shares,
}

impl Piece {
    /// A face no plane cuts.
    fn whole(corners: [Spot; 3]) -> Option<Piece> {
        let (triangle, order) = Triangle::new(corners)?;
        Some(Piece {
            triangle,
            shares: Shares::Whole(order),
        })
    }

    /// Whether the planes left less of the face than there is.
    pub(super) fn is_cut(&self) -> bool {
        matches!(self.shares, Shares::Cut(_))
    }
}

/// How much of each corner of a face there is in each corner of a triangle of
/// it.
#[derive(Clone, Copy, Debug)]
pub(super) enum Shares {
    /// The triangle is the face, and its corners are these of the face's.
    Whole([u8; 3]),
    Cut([[f64; 3]; 3]),
}

impl Shares {
    /// How much of each corner of the face there is in a place, by how much of
    /// each of the triangle's there is.
    pub(super) fn of(&self, share: &[f64; 3]) -> [f64; 3] {
        let mut out = [0.0; 3];
        match self {
            Shares::Whole(which) => {
                for (corner, share) in which.iter().zip(share) {
                    out[usize::from(*corner % 3)] = *share;
                }
            }
            Shares::Cut(corners) => {
                for (corner, share) in corners.iter().zip(share) {
                    for (out, own) in out.iter_mut().zip(corner) {
                        *out += own * share;
                    }
                }
            }
        }
        out
    }
}

/// Room to cut a face in, and what is left of it.
#[derive(Debug, Default)]
pub(super) struct Cutting {
    left: Vec<Corner>,
    room: Vec<Corner>,
}

impl Cutting {
    /// One of the triangles what is left of a face is divided into.
    fn piece(&self, stage: &Stage, which: usize) -> Option<Piece> {
        let (first, rest) = self.left.split_first()?;
        let corners = [first, rest.get(which)?, rest.get(which + 1)?];
        let spots = corners.map(|corner| stage.spot(&corner.at));
        let (triangle, order) = Triangle::new(spots)?;
        Some(Piece {
            triangle,
            shares: Shares::Cut(order.map(|which| corners[usize::from(which)].share)),
        })
    }
}

/// What is left of a face that is shown.
enum Left {
    /// All of it, with its corners here on the picture.
    Whole([Spot; 3]),
    /// So many triangles, of the corners in a [`Cutting`].
    Cut(usize),
}

impl Item {
    /// The corners of a face, before the camera.
    fn corners(&self, face: usize) -> Option<[&Seen; 3]> {
        let at = |corner: usize| {
            let corner = self.mesh.corner(face, corner)?;
            self.seen.get(corner.position as usize)
        };
        Some([at(0)?, at(1)?, at(2)?])
    }

    /// What draws a face of it.
    pub(super) fn surface(&self, face: usize) -> Option<&Surface> {
        let part = self.mesh.part(face)?;
        self.faces.get(part as usize)?.as_ref()
    }

    /// What draws a line of it.
    pub(super) fn ink(&self, mark: &Mark) -> Option<&Surface> {
        let part = self.mesh.part(mark.element as usize)?;
        self.inks.get(part as usize)?.as_ref()
    }

    /// Whether anything is drawn of a face, a line or a point of it.
    pub(super) fn draws(&self, element: usize) -> bool {
        let part = self.mesh.part(element).unwrap_or(0) as usize;
        let mut inks = [&self.faces, &self.inks].into_iter();
        inks.any(|of| of.get(part).is_some_and(Option::is_some))
    }

    /// Where a plane that is so far out of its place meets a face, a line or a
    /// point of it.
    pub(super) fn met(&self, element: usize, plane: &Plane, out: f64) -> Option<[[f64; 3]; 2]> {
        let mut corners = [[0.0; 3]; 3];
        let count = self.mesh.corners();
        for (which, at) in corners.iter_mut().enumerate().take(count) {
            let corner = self.mesh.corner(element, which)?;
            let seen = self.seen.get(corner.position as usize)?;
            if seen.beyond & NOWHERE != 0 {
                return None;
            }
            *at = seen.at;
        }
        met(corners.get(..count)?, plane, out)
    }

    /// Whether the side of a face is drawn that is seen.
    pub(super) fn shows(&self, stage: &Stage, face: usize) -> bool {
        let corners = self.corners(face).filter(|_| self.surface(face).is_some());
        let front = corners.and_then(|corners| stage.front(&corners.map(|corner| corner.at)));
        front.is_some_and(|front| self.sides.shows(front))
    }

    /// What is left of a face behind and before the planes, where the side of it
    /// is drawn that is seen.
    fn left(&self, stage: &Stage, face: usize, cutting: &mut Cutting) -> Option<Left> {
        let corners = self.corners(face)?;
        let [a, b, c] = corners.map(|corner| corner.beyond);
        let any = a | b | c;
        // The planes that have none in common say nothing here.
        let all = a & b & c & !(1 << LAST_PLANE);
        if any & NOWHERE != 0 || all != 0 {
            return None;
        }
        let front = stage.front(&corners.map(|corner| corner.at))?;
        if !self.sides.shows(front) {
            return None;
        }
        if any == 0 {
            return Some(Left::Whole(corners.map(|corner| corner.spot)));
        }
        let Cutting { left, room } = cutting;
        left.clear();
        left.extend(corners.iter().enumerate().map(|(which, corner)| Corner {
            at: corner.at,
            share: std::array::from_fn(|own| if own == which { 1.0 } else { 0.0 }),
        }));
        for (which, plane) in stage.planes.iter().enumerate().take(self.planes) {
            if any >> which.min(LAST_PLANE) & 1 == 1 {
                cut(left, plane, room);
            }
        }
        settle(left);
        Some(Left::Cut(left.len().saturating_sub(2)))
    }

    /// Goes over the triangles that are shown of a face and have something in
    /// some pixels, each with its place among all that the face comes down to.
    pub(super) fn pieces(
        &self,
        stage: &Stage,
        face: usize,
        within: &Extent,
        cutting: &mut Cutting,
        mut each: impl FnMut(usize, &Piece),
    ) {
        let mut found = |which: usize, piece: Option<Piece>| {
            if let Some(piece) = piece.filter(|piece| piece.triangle.extent().meets(within)) {
                each(which, &piece);
            }
        };
        match self.left(stage, face, cutting) {
            None => {}
            Some(Left::Whole(corners)) => {
                if Extent::around(corners.map(|spot| spot.at), 0).meets(within) {
                    found(0, Piece::whole(corners));
                }
            }
            Some(Left::Cut(count)) => {
                (0..count).for_each(|which| found(which, cutting.piece(stage, which)));
            }
        }
    }

    /// The triangle of a face at a place among all that it comes down to.
    pub(super) fn piece(
        &self,
        stage: &Stage,
        face: usize,
        which: usize,
        cutting: &mut Cutting,
    ) -> Option<Piece> {
        match self.left(stage, face, cutting)? {
            Left::Whole(corners) => Piece::whole(corners),
            Left::Cut(_) => cutting.piece(stage, which),
        }
    }

    /// A line of it on the picture.
    pub(super) fn stroke(&self, stage: &Stage, mark: &Mark) -> Option<Stroke> {
        let end = |end: u8| {
            let corner = self.mesh.corner(mark.element as usize, usize::from(end))?;
            self.seen.get(corner.position as usize)
        };
        let stroke = |ends: [Spot; 2], along: [f64; 2]| {
            let half = self.half;
            Stroke::new(Line { ends, half }, along)
        };
        let ends = [end(mark.ends[0])?, end(mark.ends[1])?];
        let [from, to] = ends;
        if (from.beyond | to.beyond) & NOWHERE != 0 {
            return None;
        }
        if from.beyond | to.beyond == 0 {
            return Some(stroke(ends.map(|end| end.spot), [0.0, 1.0]));
        }
        let along = stage.within(ends.map(|end| &end.at), self.planes)?;
        let spot = |share: f64| {
            let part = |axis: usize| from.at[axis] + (to.at[axis] - from.at[axis]) * share;
            stage.spot(&[part(0), part(1), part(2)])
        };
        Some(stroke(along.map(spot), along))
    }

    /// One of its faces, lines or points as it stands in the world.
    pub(super) fn facet(&self, element: usize, eye: &Eye) -> Facet<'_> {
        let part = self.mesh.part(element);
        let part = part.and_then(|part| self.parts.get(part as usize));
        let layers = part.map_or(&[][..], |part| &part.layers);
        Facet::new(
            &self.mesh,
            element,
            &self.to_world,
            &self.cofactors,
            layers,
            eye,
        )
    }
}

impl Sides {
    /// Whether a face is drawn that is seen from its front, or from its back.
    fn shows(self, front: bool) -> bool {
        match self {
            Sides::Neither => false,
            Sides::Front => front,
            Sides::Back => !front,
            Sides::Both => true,
        }
    }
}
