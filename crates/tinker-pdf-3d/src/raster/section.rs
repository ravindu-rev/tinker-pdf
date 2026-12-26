//! Planes a scene is cut open by (ISO 32000-1 13.6.4.6).

#[cfg(test)]
mod tests;

use tinker_pdf_math::{cos, sin, to_radians};

use super::cut::Plane;
use super::{dot, Viewpoint};
use crate::facet::from_to;
use crate::mode::whole;
use crate::surface::Surface;

/// A plane that cuts a scene open. What lies on one side of it is not drawn, and
/// nothing is put in its place.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Section {
    /// A place in the world that the plane goes through.
    pub centre: [f64; 3],
    /// Three directions in the world, each one long and square to the others.
    /// The first goes out of the plane, to the side that is cut away, and the
    /// other two lie in it.
    pub axes: [[f64; 3]; 3],
    /// The colour of a square that shows the plane, and how opaque that is, or
    /// `None` for no square. Its middle is the centre, its sides go along the
    /// second and the third axis, and it is as wide as the diagonal of the box
    /// round the scene, all of it, whether or not it is drawn. Other sections do
    /// not cut it.
    pub square: Option<([f64; 3], f64)>,
    /// The colour of the lines in which the plane cuts what is drawn, or `None`
    /// where they are not drawn.
    pub lines: Option<[f64; 3]>,
}

impl Section {
    /// A plane through a place, which nothing shows yet (ISO 32000-1 Table 311).
    ///
    /// It is square at first to the axis of the world that has no turn here, and
    /// what is on that one's positive side is cut away. Then it is turned by so
    /// many degrees about each of the other two, one after the other as they
    /// stand here, by the right hand. There is no plane where not just one of the
    /// three is without a turn.
    #[must_use]
    pub fn new(centre: [f64; 3], turns: [Option<f64>; 3]) -> Option<Section> {
        let mut square = (0..3).filter(|axis| turns[*axis].is_none());
        let (Some(first), None) = (square.next(), square.next()) else {
            return None;
        };
        let mut axes = [0, 1, 2].map(|next| {
            let mut axis = [0.0; 3];
            axis[(first + next) % 3] = 1.0;
            axis
        });
        for (axis, turn) in turns.iter().enumerate() {
            let Some(turn) = turn else { continue };
            let angle = to_radians(*turn);
            let (sin, cos) = (sin(angle), cos(angle));
            let [along, across] = [(axis + 1) % 3, (axis + 2) % 3];
            for way in &mut axes {
                let [one, other] = [way[along], way[across]];
                way[along] = one * cos - other * sin;
                way[across] = one * sin + other * cos;
            }
        }
        let mut parts = axes.iter().chain([&centre]).flatten();
        let is_whole = parts.all(|part| part.is_finite());
        is_whole.then(|| Section::of(centre, axes))
    }

    /// The plane through `centre` that `axes` stand on, as [`Self::axes`] has
    /// them, which nothing shows yet.
    #[must_use]
    pub fn of(centre: [f64; 3], axes: [[f64; 3]; 3]) -> Section {
        Section {
            centre,
            axes,
            square: None,
            lines: None,
        }
    }

    /// The plane before a camera, so far out of its place to the side that is cut
    /// away.
    pub(super) fn plane(&self, from: &Viewpoint, out: f64) -> Plane {
        let within = |way: &[f64; 3]| -dot(&self.axes[0], way);
        Plane {
            normal: [&from.right, &from.up, &from.forward].map(within),
            offset: within(&from_to(&self.centre, &from.place)) + out,
        }
    }

    /// What its square is drawn with, where there is anything to be seen of it.
    pub(super) fn surface(&self) -> Option<Surface> {
        let (colour, opacity) = self.square?;
        let opacity = whole(opacity);
        (opacity > 0.0).then(|| Surface::flat(colour, opacity))
    }

    /// The corners of its square in the world, one after another round it, where
    /// that is so wide.
    pub(super) fn corners(&self, wide: f64) -> [[f64; 3]; 4] {
        let [_, across, up] = &self.axes;
        [[-0.5, -0.5], [0.5, -0.5], [0.5, 0.5], [-0.5, 0.5]].map(|[x, y]| {
            let part = |axis: usize| across[axis] * x + up[axis] * y;
            [0, 1, 2].map(|axis| self.centre[axis] + part(axis) * wide)
        })
    }

    /// A place so far out of its plane to the side that is cut away.
    pub(super) fn out_of(&self, at: [f64; 3], out: f64) -> [f64; 3] {
        [0, 1, 2].map(|axis| at[axis] + self.axes[0][axis] * out)
    }
}
