//! What a surface looks like where it is seen.

use crate::clod::Mesh;
use crate::scene::Scene;
use crate::shown::Shown;

/// What draws one part of a model.
#[derive(Clone, Debug, Default)]
pub(crate) struct Surface {
    /// The colour it has by itself.
    diffuse: [f64; 3],
    /// Whether the colours of its corners stand for that.
    by_corner: bool,
}

impl Surface {
    /// What draws each part of a model, by the part's number.
    pub(crate) fn of_parts(scene: &Scene<'_>, shown: &Shown<'_>) -> Vec<Surface> {
        let parts = 0..shown.model.geometry.parts.len() as u32;
        let surface = |part| {
            let shader = scene.shaders.get(shown.shaders(part).last()?);
            let material = scene.materials.get(&shader.material);
            Some(Surface {
                diffuse: material.diffuse.unwrap_or_default().map(f64::from),
                by_corner: shader.vertex_colours,
            })
        };
        parts
            .map(|part| surface(part).unwrap_or_default())
            .collect()
    }

    /// Its colour on a face, in a place that has so much of each corner in it.
    pub(crate) fn colour(&self, mesh: &Mesh, face: usize, shares: &[f64; 3]) -> [f64; 3] {
        if !self.by_corner {
            return self.diffuse;
        }
        let mut colour = [0.0; 3];
        for (corner, share) in shares.iter().enumerate() {
            let of = mesh.corner(face, corner).and_then(|corner| corner.diffuse);
            let Some(own) = of.and_then(|own| mesh.diffuse.get(own as usize)) else {
                return self.diffuse;
            };
            for (sum, own) in colour.iter_mut().zip(own) {
                *sum += share * f64::from(*own);
            }
        }
        colour
    }
}
