//! A face, a line or a point where it stands in the world, and who looks at it.

use crate::clod::{Corner, Mesh};
use crate::raster::{columns, cross, dot, moved, Viewpoint};
use crate::scene::Shape;

/// The same direction, one long. One that goes nowhere has none.
pub(crate) fn unit(way: &[f64; 3]) -> Option<[f64; 3]> {
    let long = dot(way, way).sqrt();
    (long > 0.0 && long.is_finite()).then(|| way.map(|part| part / long))
}

pub(crate) fn turned(way: [f64; 3]) -> [f64; 3] {
    way.map(|part| -part)
}

pub(crate) fn from_to(from: &[f64; 3], to: &[f64; 3]) -> [f64; 3] {
    std::array::from_fn(|axis| to[axis] - from[axis])
}

/// So much of each of three.
fn mixed(of: &[[f64; 3]; 3], shares: &[f64; 3]) -> [f64; 3] {
    std::array::from_fn(|part| {
        of[0][part] * shares[0] + of[1][part] * shares[1] + of[2][part] * shares[2]
    })
}

/// Who looks at a scene.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Eye {
    place: [f64; 3],
    /// To the right on the picture, up it, and out of it: each one long.
    axes: [[f64; 3]; 3],
    perspective: bool,
}

impl Eye {
    pub(crate) fn new(viewpoint: &Viewpoint, perspective: bool) -> Eye {
        let axis = |way: &[f64; 3]| unit(way).unwrap_or_default();
        Eye {
            place: viewpoint.place,
            axes: [
                axis(&viewpoint.right),
                axis(&viewpoint.up),
                turned(axis(&viewpoint.forward)),
            ],
            perspective,
        }
    }

    /// The way out of the picture.
    pub(crate) fn out(&self) -> [f64; 3] {
        self.axes[2]
    }

    /// The way to it from a place, one long.
    pub(crate) fn way_from(&self, at: &[f64; 3]) -> [f64; 3] {
        let straight = unit(&from_to(at, &self.place)).filter(|_| self.perspective);
        straight.unwrap_or(self.out())
    }

    /// A direction as it lies to it: to the right, up, and out of the picture.
    pub(crate) fn sees(&self, way: &[f64; 3]) -> [f64; 3] {
        self.axes.map(|axis| dot(&axis, way))
    }

    /// How far before it a place is, along the way it looks.
    pub(crate) fn far(&self, at: &[f64; 3]) -> f64 {
        dot(&from_to(at, &self.place), &self.out())
    }
}

/// A place on a face, a line or a point, by how much of each corner there is in
/// it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Place {
    pub(crate) here: [f64; 3],
    /// The same of the places a pixel to the right and one below show of the
    /// plane it is on, or nothing where they show none of that.
    pub(crate) beside: [Option<[f64; 3]>; 2],
}

/// What takes a normal of a model's to the world: the cofactors of the matrix
/// that takes places there, column by column.
pub(crate) fn cofactors(to_world: &[f64; 16]) -> [[f64; 3]; 3] {
    let [x, y, z, _] = columns(to_world);
    [cross(&y, &z), cross(&z, &x), cross(&x, &y)]
}

/// A face, a line or a point of a mesh where it stands in the world.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Facet<'m> {
    mesh: &'m Mesh,
    to_world: &'m [f64; 16],
    corners: [Option<Corner<'m>>; 3],
    /// How many numbers a texture coordinate of each of its layers has.
    layers: &'m [u32],
    /// Where its corners are in the model.
    at: [[f64; 3]; 3],
    /// Which way each faces in the world, and which way it does as a whole:
    /// nowhere where it does not say.
    normals: [[f64; 3]; 3],
    flat: [f64; 3],
    /// Whether these are on the side it is seen from. What has no sides is turned
    /// to the eye wherever it is looked at.
    sided: bool,
}

impl<'m> Facet<'m> {
    /// `cofactors` are those of `to_world`, and `layers` those of its part.
    pub(crate) fn new(
        mesh: &'m Mesh,
        element: usize,
        to_world: &'m [f64; 16],
        cofactors: &[[f64; 3]; 3],
        layers: &'m [u32],
        eye: &Eye,
    ) -> Facet<'m> {
        let corners = [0, 1, 2].map(|corner| mesh.corner(element, corner));
        let of = |list: &[[f32; 3]], index: Option<u32>| {
            let own = index.and_then(|index| list.get(index as usize));
            own.copied().unwrap_or_default().map(f64::from)
        };
        let at = corners.map(|corner| of(&mesh.positions, corner.map(|corner| corner.position)));
        let normals = corners.map(|corner| {
            let own = corner.and_then(|corner| corner.normal);
            mixed(cofactors, &of(&mesh.normals, own))
        });
        let mut facet = Facet {
            mesh,
            to_world,
            corners,
            layers,
            at,
            normals,
            flat: [0.0; 3],
            sided: false,
        };
        if mesh.shape != Shape::Mesh {
            return facet;
        }

        // Which side it is seen from is the same all over it, and its normals go
        // there together: one that bends round the side of a body goes past the
        // side it is seen from without turning back.
        let [a, b, c] = at.map(|at| moved(to_world, &at));
        let square = cross(&from_to(&a, &b), &from_to(&a, &c));
        let seen = dot(&square, &eye.way_from(&a));
        if unit(&square).is_some() && seen != 0.0 {
            facet.sided = true;
            facet.flat = if seen < 0.0 { turned(square) } else { square };
            let along = normals.iter().map(|normal| dot(normal, &facet.flat));
            if along.sum::<f64>() < 0.0 {
                facet.normals = normals.map(turned);
            }
        }
        facet
    }

    /// Where a place on it is in the model.
    pub(crate) fn in_model(&self, shares: &[f64; 3]) -> [f64; 3] {
        mixed(&self.at, shares)
    }

    /// Where a place on it is in the world.
    pub(crate) fn in_world(&self, shares: &[f64; 3]) -> [f64; 3] {
        moved(self.to_world, &self.in_model(shares))
    }

    /// Which way it faces at a place, one long, on the side it is seen from.
    /// `toward` is the way from there to the eye.
    pub(crate) fn normal(&self, shares: &[f64; 3], toward: &[f64; 3]) -> [f64; 3] {
        let own = unit(&mixed(&self.normals, shares)).or_else(|| unit(&self.flat));
        let normal = own.unwrap_or(*toward);
        if !self.sided && dot(&normal, toward) < 0.0 {
            turned(normal)
        } else {
            normal
        }
    }

    /// So much of what each corner has in a list, where each of them has
    /// something there.
    fn of_corners(
        &self,
        list: &[[f32; 4]],
        which: impl Fn(&Corner<'m>) -> Option<u32>,
        shares: &[f64; 3],
    ) -> Option<[f64; 4]> {
        let mut sum = [0.0; 4];
        let count = self.mesh.corners();
        for (corner, share) in self.corners.iter().zip(shares).take(count) {
            let own = list.get(which(corner.as_ref()?)? as usize)?;
            for (sum, part) in sum.iter_mut().zip(own) {
                *sum += share * f64::from(*part);
            }
        }
        Some(sum)
    }

    /// The first colour of its corners at a place, where they have one.
    pub(crate) fn diffuse(&self, shares: &[f64; 3]) -> Option<[f64; 4]> {
        self.of_corners(&self.mesh.diffuse, |corner| corner.diffuse, shares)
    }

    /// The second.
    pub(crate) fn specular(&self, shares: &[f64; 3]) -> Option<[f64; 4]> {
        self.of_corners(&self.mesh.specular, |corner| corner.specular, shares)
    }

    /// The coordinate it has in one of its layers at a place, where it has that
    /// layer. Of the numbers the layer does without the last is one and the
    /// others are nought.
    pub(crate) fn coordinate(&self, layer: usize, shares: &[f64; 3]) -> Option<[f64; 4]> {
        let stated = *self.layers.get(layer)?;
        let own = |corner: &Corner<'m>| corner.texture.get(layer).copied();
        let mut at = self.of_corners(&self.mesh.texture, own, shares)?;
        let rest = at.iter_mut().zip([0.0, 0.0, 0.0, 1.0]);
        for (part, without) in rest.skip(stated as usize) {
            *part = without;
        }
        Some(at)
    }
}
