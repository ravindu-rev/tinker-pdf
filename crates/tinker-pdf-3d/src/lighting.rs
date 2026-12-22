//! What lights a scene, and what fog there is before it (ECMA-363 9.8.1, 9.8.2
//! and 9.8.4, ISO 32000-1 13.6.4.5). All of it is worked out in the world.

#[cfg(test)]
mod tests;

use tinker_pdf_math::{cos, exp, pow, to_radians};

use crate::budget::Budget;
use crate::facet::{from_to, turned, unit, Eye};
use crate::mode::whole;
use crate::raster::{columns, dot, Shot};
use crate::scene::{Content, Fog, FogCurve, Instance, LightSource, Refused, Scene};

/// What lights an artwork (ISO 32000-1 13.6.4.5, Table 310).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum LightingScheme {
    /// The artwork's own lights.
    Artwork,
    /// `/None`: no light at all.
    Unlit,
    /// Three of a bluish grey.
    White,
    /// Three of a light grey.
    Day,
    /// A yellow, a greenish and a blue one.
    Night,
    /// Three of grey, and light from everywhere.
    Hard,
    /// A red, a green and a blue one.
    Primary,
    /// Three of blue.
    Blue,
    /// Three of red.
    Red,
    /// Six of grey, along the axes.
    Cube,
    /// Three of grey, and one that goes with the camera.
    Cad,
    /// One that goes with the camera, and a little light from everywhere.
    Headlamp,
}

/// A light of a scheme: its colour, and which way it goes in the world. One that
/// goes no way is fastened to the camera.
type Far = ([f64; 3], [f64; 3]);

impl LightingScheme {
    /// Its lights and its ambient term, or nothing where they are the artwork's.
    fn lights(self) -> Option<(&'static [Far], f64)> {
        let (lights, ambient): (&[Far], f64) = match self {
            LightingScheme::Artwork => return None,
            LightingScheme::Unlit => (&[], 0.0),
            LightingScheme::White => (
                &[
                    ([0.38, 0.38, 0.45], [-2.0, -1.5, -0.5]),
                    ([0.6, 0.6, 0.67], [2.0, 1.1, -2.5]),
                    ([0.5, 0.5, 0.57], [-0.5, 0.0, 2.0]),
                ],
                0.0,
            ),
            LightingScheme::Day => (
                &[
                    ([0.5, 0.5, 0.5], [-2.0, -1.5, -0.5]),
                    ([0.8, 0.8, 0.9], [2.0, 1.1, -2.5]),
                    ([0.9, 0.9, 0.9], [0.02, 0.01, 2.0]),
                ],
                0.0,
            ),
            LightingScheme::Night => (
                &[
                    ([1.0, 0.75, 0.39], [-2.0, -1.5, -0.5]),
                    ([0.31, 0.47, 0.55], [2.0, 1.1, -2.5]),
                    ([0.5, 0.5, 1.0], [0.0, 0.0, 2.0]),
                ],
                0.0,
            ),
            LightingScheme::Hard => (
                &[
                    ([0.5, 0.5, 0.5], [-1.5, -1.5, -1.5]),
                    ([0.8, 0.8, 0.9], [1.5, 1.5, -1.5]),
                    ([0.9, 0.9, 0.9], [-0.5, 0.0, 2.0]),
                ],
                0.5,
            ),
            LightingScheme::Primary => (
                &[
                    ([1.0, 0.2, 0.5], [-2.0, -1.5, -0.5]),
                    ([0.2, 1.0, 0.5], [2.0, 1.1, -2.5]),
                    ([0.0, 0.0, 1.0], [0.0, 0.0, 2.0]),
                ],
                0.0,
            ),
            LightingScheme::Blue => (
                &[
                    ([0.4, 0.4, 0.7], [-2.0, -1.5, -0.5]),
                    ([0.75, 0.75, 0.95], [2.0, 1.1, -2.5]),
                    ([0.7, 0.7, 0.95], [0.0, 0.0, 2.0]),
                ],
                0.0,
            ),
            LightingScheme::Red => (
                &[
                    ([0.8, 0.3, 0.4], [-2.0, -1.5, -0.5]),
                    ([0.95, 0.5, 0.7], [2.0, 1.1, -2.5]),
                    ([0.95, 0.4, 0.5], [0.0, 0.0, 2.0]),
                ],
                0.0,
            ),
            LightingScheme::Cube => (
                &[
                    ([0.4, 0.4, 0.4], [1.0, 0.01, 0.01]),
                    ([0.4, 0.4, 0.4], [0.01, 1.0, 0.01]),
                    ([0.4, 0.4, 0.4], [0.01, 0.01, 1.0]),
                    ([0.4, 0.4, 0.4], [-1.0, 0.01, 0.01]),
                    ([0.4, 0.4, 0.4], [0.01, -1.0, 0.01]),
                    ([0.4, 0.4, 0.4], [0.01, 0.01, -1.0]),
                ],
                0.0,
            ),
            LightingScheme::Cad => (
                &[
                    ([0.72, 0.72, 0.81], [0.0, 0.0, 0.0]),
                    ([0.2, 0.2, 0.2], [-2.0, -1.5, -0.5]),
                    ([0.32, 0.32, 0.32], [2.0, 1.1, -2.5]),
                    ([0.36, 0.36, 0.36], [0.04, 0.01, 2.0]),
                ],
                0.0,
            ),
            LightingScheme::Headlamp => (&[([0.8, 0.8, 0.9], [0.0, 0.0, 0.0])], 0.1),
        };
        Some((lights, ambient))
    }
}

/// A light where it stands in the world.
#[derive(Clone, Copy, Debug)]
struct Lamp {
    colour: [f64; 3],
    /// Whether it makes highlights.
    highlights: bool,
    from: Origin,
}

/// Where the light of a lamp comes from.
#[derive(Clone, Copy, Debug)]
enum Origin {
    /// So far away that it comes one way everywhere: the way to it, one long.
    Afar([f64; 3]),
    /// A place, and how its light weakens with the distance.
    Place {
        at: [f64; 3],
        weakens: [f64; 3],
        cone: Option<Cone>,
    },
}

/// What a spot light shines in.
#[derive(Clone, Copy, Debug)]
struct Cone {
    /// The way out of it along its middle, one long.
    axis: [f64; 3],
    /// The cosine of the angle between its middle and its side.
    edge: f64,
    /// Whether its light falls to nought at the side.
    smooth: bool,
}

impl Lamp {
    /// The way to it from a place, one long, and how strong it is there. It may
    /// not shine there.
    fn on(&self, place: &[f64; 3]) -> Option<([f64; 3], f64)> {
        let (at, weakens, cone) = match &self.from {
            Origin::Afar(way) => return Some((*way, 1.0)),
            Origin::Place { at, weakens, cone } => (at, weakens, cone),
        };
        let way = from_to(place, at);
        let to = unit(&way)?;
        let far = dot(&way, &way).sqrt();
        let [constant, linear, square] = weakens;
        let weaker = constant + linear * far + square * far * far;
        let mut strength = if weaker > 0.0 { 1.0 / weaker } else { 1.0 };
        if let Some(cone) = cone {
            let along = (-dot(&to, &cone.axis)).clamp(-1.0, 1.0);
            let inside = cone.edge < 1.0 && along >= cone.edge;
            if !inside {
                return None;
            }
            if cone.smooth {
                strength *= (along - cone.edge) / (1.0 - cone.edge);
            }
        }
        Some((to, strength))
    }
}

/// What a surface does with light, at one place on it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Substance {
    pub(crate) ambient: [f64; 3],
    pub(crate) diffuse: [f64; 3],
    pub(crate) specular: [f64; 3],
    pub(crate) emissive: [f64; 3],
    /// What the cosine that a highlight goes by is raised to, or nought where
    /// there is none.
    pub(crate) exponent: f64,
}

/// What the surfaces of a picture are seen by: its eye, the lights and the fog.
#[derive(Clone, Debug)]
pub(crate) struct Setting {
    pub(crate) eye: Eye,
    lamps: Vec<Lamp>,
    /// The light that comes from everywhere.
    ambient: [f64; 3],
    /// What a scheme adds to the diffuse colour of every material.
    added: f64,
    pub(crate) fog: Option<Fog>,
}

impl Setting {
    /// What a shot has of these, in a scene of whose nodes those that stand at
    /// these places are there.
    pub(crate) fn new<'p>(
        scene: &Scene<'_>,
        places: impl Iterator<Item = &'p Instance>,
        shot: &Shot,
        budget: &mut Budget,
    ) -> Result<Setting, Refused> {
        let mut setting = Setting {
            eye: Eye::new(&shot.viewpoint, shot.perspective),
            lamps: Vec::new(),
            ambient: [0.0; 3],
            added: 0.0,
            fog: shot.view.as_ref().and_then(|view| view.fog),
        };
        if let Some((lights, ambient)) = shot.lighting.lights() {
            let out = setting.eye.out();
            setting.added = ambient;
            setting
                .lamps
                .extend(lights.iter().map(|(colour, goes)| Lamp {
                    colour: *colour,
                    highlights: true,
                    from: Origin::Afar(unit(goes).map_or(out, turned)),
                }));
            return Ok(setting);
        }
        for place in places {
            let Some((_, node)) = scene.nodes.at(place.node) else {
                continue;
            };
            let Content::Light { resource } = &node.content else {
                continue;
            };
            let light = scene.lights.get(resource);
            if !light.enabled {
                continue;
            }
            let colour = light.colour.map(f64::from);
            if light.source == LightSource::Ambient {
                for (sum, part) in setting.ambient.iter_mut().zip(colour) {
                    *sum += part;
                }
                continue;
            }
            // It shines the way a view's node looks, along its third axis
            // backwards.
            let [_, _, behind, at] = columns(&place.to_world);
            let behind = unit(&behind);
            let weakens = light.attenuation.map(f64::from);
            let from = match (light.source, behind) {
                (LightSource::Point, _) => Origin::Place {
                    at,
                    weakens,
                    cone: None,
                },
                (LightSource::Directional, Some(behind)) => Origin::Afar(behind),
                (LightSource::Spot { angle, smooth }, Some(behind)) => Origin::Place {
                    at,
                    weakens,
                    cone: Some(Cone {
                        axis: turned(behind),
                        edge: cos(to_radians(f64::from(angle).clamp(0.0, 360.0) / 2.0)),
                        smooth,
                    }),
                },
                _ => continue,
            };
            budget.keep::<Lamp>()?;
            setting.lamps.push(Lamp {
                colour: colour.map(|part| part * f64::from(light.intensity)),
                highlights: light.specular,
                from,
            });
        }
        Ok(setting)
    }

    /// How many lights there are that a surface is lit by one after another.
    pub(crate) fn lamps(&self) -> usize {
        self.lamps.len()
    }

    /// The colour a surface has in the light, at a place that faces one way and
    /// is seen from another, both one long.
    pub(crate) fn lit(
        &self,
        of: &Substance,
        at: &[f64; 3],
        normal: &[f64; 3],
        toward: &[f64; 3],
    ) -> [f64; 3] {
        let mut sum: [f64; 3] =
            std::array::from_fn(|part| of.emissive[part] + of.ambient[part] * self.ambient[part]);
        for lamp in &self.lamps {
            let Some((to, strength)) = lamp.on(at) else {
                continue;
            };
            let faces = dot(normal, &to);
            let away = faces.is_nan() || faces <= 0.0;
            if away {
                continue;
            }
            // Halfway between the way to the light and the way to the eye.
            let half = from_to(&turned(to), toward);
            let shines = lamp.highlights && of.exponent > 0.0;
            let shine = unit(&half)
                .filter(|_| shines)
                .map_or(0.0, |half| pow(dot(normal, &half).max(0.0), of.exponent));
            for (part, sum) in sum.iter_mut().enumerate() {
                let falls = (of.diffuse[part] + self.added) * faces + of.specular[part] * shine;
                *sum += strength * lamp.colour[part] * falls;
            }
        }
        sum
    }
}

impl Fog {
    /// How much of a colour is left that lies so far before the eye.
    pub(crate) fn left(&self, far: f64) -> f64 {
        let [near, end] = [self.near, self.far].map(f64::from);
        // A hundredth of it at the far end.
        let hundred = 2.0 * std::f64::consts::LN_10;
        let clear = match self.curve {
            FogCurve::Linear => (end - far) / (end - near),
            FogCurve::Exponential => exp(-(far * hundred / end)),
            FogCurve::Square => exp(-(far * far * hundred / (end * end))),
        };
        let [.., opacity] = self.colour;
        1.0 - (1.0 - whole(clear)) * whole(f64::from(opacity))
    }
}
