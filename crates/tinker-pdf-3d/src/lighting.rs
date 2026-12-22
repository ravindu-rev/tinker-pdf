//! What a surface looks like where it is seen.

use crate::clod::Mesh;
use crate::mode::{whole, Ink};
use crate::scene::{Name, Scene};

/// What draws one part of a model: its faces, its lines or its points.
#[derive(Clone, Debug)]
pub(crate) struct Surface {
    /// The colour it has by itself.
    diffuse: [f64; 3],
    /// How opaque it is.
    opacity: f64,
    /// Whether the colours of its corners stand for the colour.
    by_corner: bool,
    /// Whether anything behind it can be seen.
    seen_through: bool,
}

impl Surface {
    /// One colour, so opaque.
    pub(crate) fn flat(colour: [f64; 3], opacity: f64) -> Surface {
        Surface {
            diffuse: colour,
            opacity,
            by_corner: false,
            seen_through: opacity < 1.0,
        }
    }

    /// What draws a part of a model, by the names of its shaders and whether any
    /// colour of the mesh's own can be seen through. A part without a shader is
    /// not drawn.
    pub(crate) fn of_part(
        scene: &Scene<'_>,
        shaders: &[Name],
        veiled: bool,
        ink: Ink,
    ) -> Option<Surface> {
        let shader = scene.shaders.get(shaders.last()?);
        let more = match ink {
            Ink::Flat(colour, opacity) => return Some(Surface::flat(colour, opacity)),
            Ink::Own(opacity) => opacity,
        };
        let material = scene.materials.get(&shader.material);
        let opacity = whole(f64::from(material.opacity.unwrap_or(1.0))) * more;
        let by_corner = shader.vertex_colours;
        Some(Surface {
            diffuse: material.diffuse.unwrap_or_default().map(f64::from),
            opacity,
            by_corner,
            seen_through: opacity < 1.0 || (by_corner && veiled),
        })
    }

    /// Whether anything behind it can be seen.
    pub(crate) fn seen_through(&self) -> bool {
        self.seen_through
    }

    /// Its colour and how opaque it is on a triangle, a line or a point of the
    /// mesh, in a place that has so much of each corner in it.
    pub(crate) fn colour(&self, mesh: &Mesh, element: usize, shares: &[f64; 3]) -> [f64; 4] {
        let [red, green, blue] = self.diffuse;
        let own = [red, green, blue, self.opacity];
        if !self.by_corner {
            return own;
        }
        let mut colour = [0.0; 4];
        for (corner, share) in shares.iter().enumerate().take(mesh.corners()) {
            let of = mesh.corner(element, corner);
            let of = of.and_then(|corner| corner.diffuse);
            let Some(corner) = of.and_then(|own| mesh.diffuse.get(own as usize)) else {
                return own;
            };
            for (sum, part) in colour.iter_mut().zip(corner) {
                *sum += share * f64::from(*part);
            }
        }
        let [red, green, blue, opacity] = colour;
        [red, green, blue, whole(opacity) * self.opacity]
    }
}
