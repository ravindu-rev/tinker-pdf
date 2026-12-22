//! What a surface looks like where it is seen: what its shaders make of it one
//! after another, in the light and behind the fog (ECMA-363 8.9 and 9.8.3).
//!
//! It is worked out once for each face, line or point that a pixel shows.

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::budget::Budget;
use crate::facet::{Facet, Place};
use crate::lighting::{Setting, Substance};
use crate::mode::{whole, Ink};
use crate::scene::{AlphaTest, Blend, Fog, Name, Refused, Scene, Shader, TextureBlend};
use crate::texture::{Layer, Sheet};

/// A part of a colour as a screen has it: from nought to one, and nought where
/// it is no number.
fn held(part: f64) -> f64 {
    if part.is_nan() {
        0.0
    } else {
        part.clamp(0.0, 1.0)
    }
}

/// What a picture keeps of whatever is behind something, and what that adds, for
/// each part of a colour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Look {
    through: [f64; 3],
    own: [f64; 3],
}

impl Look {
    /// Of what is not there.
    const NOTHING: Look = Look {
        through: [1.0; 3],
        own: [0.0; 3],
    };

    /// One colour, so opaque.
    fn of(colour: [f64; 3], opacity: f64) -> Look {
        Look {
            through: [1.0 - opacity; 3],
            own: colour.map(|part| part * opacity),
        }
    }

    /// The picture, where a colour is behind it.
    pub(crate) fn over(&self, under: &[f64; 3]) -> [f64; 3] {
        std::array::from_fn(|part| held(under[part] * self.through[part] + self.own[part]))
    }

    /// The two of them together, the other laid over it.
    fn under(&self, over: &Look) -> Look {
        Look {
            through: std::array::from_fn(|part| self.through[part] * over.through[part]),
            own: over.over(&self.own),
        }
    }

    /// The same behind fog, of which so much of a colour is left. What is seen
    /// through it is behind the fog too, so it has as much of the fog's colour as
    /// it hides.
    fn behind(&self, fog: &Fog, left: f64) -> Look {
        let own = std::array::from_fn(|part| {
            let hides = 1.0 - self.through[part];
            self.own[part] * left + f64::from(fog.colour[part]) * hides * (1.0 - left)
        });
        Look { own, ..*self }
    }

    /// The same, only so opaque.
    fn thinned(&self, opacity: f64) -> Look {
        Look {
            through: self.through.map(|part| 1.0 - opacity + opacity * part),
            own: self.own.map(|part| part * opacity),
        }
    }
}

/// A shader made ready to be drawn with.
#[derive(Clone, Debug)]
struct Coat {
    lit: bool,
    /// Whether the colours of a surface's corners stand for the material's.
    by_corner: bool,
    /// What its alpha has to pass to be drawn, and against what.
    test: Option<(AlphaTest, f32)>,
    blend: Blend,
    substance: Substance,
    opacity: f64,
    layers: Vec<Layer>,
}

impl Coat {
    /// Whether it hides whatever is behind it wherever it is drawn, `veiled`
    /// saying whether any corner's colour can be seen through.
    fn hides(&self, veiled: bool) -> bool {
        self.blend == Blend::Alpha
            && self.test.is_none()
            && self.opacity >= 1.0
            && !(self.by_corner && veiled)
            && !self.layers.iter().any(Layer::thins)
    }

    /// What it looks like at a place, where so much of a surface's diffuse colour
    /// is given off by itself.
    fn look(&self, facet: &Facet<'_>, place: &Place, setting: &Setting, glow: f64) -> Look {
        let mut alpha = self.opacity;
        let mut of = self.substance;
        if self.by_corner {
            if let Some([colour @ .., own]) = facet.diffuse(&place.here) {
                of.diffuse = colour;
                alpha *= whole(own);
            }
            if let Some([colour @ .., _]) = facet.specular(&place.here) {
                of.specular = colour;
            }
        }
        let mut colour = of.diffuse;
        if self.lit {
            for (own, diffuse) in of.emissive.iter_mut().zip(of.diffuse) {
                *own += diffuse * glow;
            }
            let at = facet.in_world(&place.here);
            let toward = setting.eye.way_from(&at);
            let normal = facet.normal(&place.here, &toward);
            colour = setting.lit(&of, &at, &normal, &toward);
        }
        let mut colour = colour.map(held);
        for layer in &self.layers {
            let Some([own @ .., opacity]) = layer.read(facet, place, &setting.eye) else {
                continue;
            };
            let share = layer.constant.unwrap_or(opacity);
            for (colour, own) in colour.iter_mut().zip(own) {
                let own = own * layer.intensity;
                *colour = match layer.blend {
                    TextureBlend::Multiply => own * *colour,
                    TextureBlend::Add => own + *colour,
                    TextureBlend::Replace => own,
                    TextureBlend::Blend => own * share + *colour * (1.0 - share),
                };
            }
            if !layer.spends_its_alpha() {
                alpha *= opacity;
            }
        }
        let colour = colour.map(held);
        let test = |(test, other): (AlphaTest, f32)| test.passes(alpha as f32, other);
        if !self.test.is_none_or(test) {
            return Look::NOTHING;
        }
        match self.blend {
            Blend::Alpha => Look::of(colour, alpha),
            Blend::InverseAlpha => Look::of(colour, 1.0 - alpha),
            Blend::Add => Look {
                own: colour,
                ..Look::NOTHING
            },
            Blend::Multiply => Look {
                through: colour,
                ..Look::NOTHING
            },
        }
    }
}

impl AlphaTest {
    /// Whether an alpha is drawn, by what it is compared with.
    fn passes(self, alpha: f32, other: f32) -> bool {
        match self {
            AlphaTest::Never => false,
            AlphaTest::Less => alpha < other,
            AlphaTest::Greater => alpha > other,
            AlphaTest::Equal => alpha == other,
            AlphaTest::NotEqual => alpha != other,
            AlphaTest::LessOrEqual => alpha <= other,
            AlphaTest::GreaterOrEqual => alpha >= other,
            AlphaTest::Always => true,
        }
    }
}

/// What draws one part of a model: its faces, its lines or its points.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Surface {
    /// One colour, whatever lights it.
    Flat { look: Look, seen_through: bool },
    /// What its shaders make of it, one after another.
    Coated(Coated),
}

/// The coats of a surface, and what a render mode does to them.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Coated {
    /// Where in [`Paints::lists`] its coats begin, and where they end.
    coats: [u32; 2],
    opacity: f64,
    glow: f64,
    seen_through: bool,
    /// How many samples its colour takes at a place.
    pub(crate) cost: u64,
}

impl Surface {
    /// One colour, so opaque.
    pub(crate) fn flat(colour: [f64; 3], opacity: f64) -> Surface {
        Surface::Flat {
            look: Look::of(colour, opacity),
            seen_through: opacity < 1.0,
        }
    }

    /// The same, only so opaque.
    pub(crate) fn thinned(self, opacity: f64) -> Surface {
        let thin = opacity < 1.0;
        match self {
            Surface::Flat { look, seen_through } => Surface::Flat {
                look: look.thinned(opacity),
                seen_through: seen_through || thin,
            },
            Surface::Coated(coated) => Surface::Coated(Coated {
                opacity: coated.opacity * opacity,
                seen_through: coated.seen_through || thin,
                ..coated
            }),
        }
    }

    /// Whether anything behind it can be seen.
    pub(crate) fn seen_through(&self) -> bool {
        match self {
            Surface::Flat { seen_through, .. } => *seen_through,
            Surface::Coated(coated) => coated.seen_through,
        }
    }
}

/// What a file says draws a part of a model where it stands.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Shaders<'s> {
    pub(crate) names: &'s [Name],
    /// A bit for each pass of a view that draws the model there: a shader draws
    /// it once in each of those that it is for too. `None` where no view is
    /// asked, and each of them draws it once.
    pub(crate) passes: Option<u32>,
    /// Whether any colour of the mesh's own can be seen through.
    pub(crate) veiled: bool,
}

/// A thing of one of the scene's lists, by its place there: the default's is
/// none.
type At = Option<usize>;

/// The shaders of a scene made ready, each when it is first asked for, with
/// their textures.
#[derive(Default)]
pub(crate) struct Paints {
    coats: Vec<Coat>,
    /// Which coat a shader is, with its textures and without.
    made: BTreeMap<(At, bool), u32>,
    /// The coats of one surface after another.
    lists: Vec<u32>,
    /// The textures, with their alpha and without. One that cannot be put
    /// together is none.
    sheets: BTreeMap<(At, bool), Option<Arc<Sheet>>>,
    /// Those that are none, and why.
    pub(crate) bare: Vec<(Name, Refused)>,
}

impl Paints {
    /// What draws a part of a model in an ink. What no shader draws is not
    /// drawn.
    pub(crate) fn surface(
        &mut self,
        scene: &Scene<'_>,
        of: &Shaders<'_>,
        ink: Ink,
        setting: &Setting,
        budget: &mut Budget,
    ) -> Result<Option<Surface>, Refused> {
        let first = self.lists.len();
        let (mut cost, mut hides) = (0, false);
        let passes = of.passes.unwrap_or(1);
        for pass in (0..u32::BITS).map(|pass| 1 << pass) {
            if passes & pass == 0 {
                continue;
            }
            for name in of.names {
                budget.sample(1)?;
                let shader = scene.shaders.get(name);
                if of.passes.is_some() && shader.passes & pass == 0 {
                    continue;
                }
                let textured = match ink {
                    Ink::Flat(colour, opacity) => return Ok(Some(Surface::flat(colour, opacity))),
                    Ink::Own { textured, .. } => textured,
                };
                let which = self.coat(scene, name, shader, textured, budget)?;
                let Some(coat) = self.coats.get(which as usize) else {
                    continue;
                };
                if coat.hides(of.veiled) {
                    // Nothing is seen of those before it.
                    self.lists.truncate(first);
                    (cost, hides) = (0, true);
                }
                budget.keep::<u32>()?;
                self.lists.push(which);
                let lamps = if coat.lit { setting.lamps() } else { 0 };
                cost += 1 + (lamps + coat.layers.len()) as u64;
            }
        }
        let coats = [first, self.lists.len()].map(|place| place as u32);
        Ok(match ink {
            Ink::Own { opacity, glow, .. } if coats[0] < coats[1] => {
                Some(Surface::Coated(Coated {
                    coats,
                    opacity,
                    glow,
                    seen_through: !hides || opacity < 1.0,
                    cost,
                }))
            }
            _ => None,
        })
    }

    /// A shader made ready, by its place among the coats.
    fn coat(
        &mut self,
        scene: &Scene<'_>,
        name: &Name,
        shader: &Shader,
        textured: bool,
        budget: &mut Budget,
    ) -> Result<u32, Refused> {
        let key = (scene.shaders.place(name), textured);
        if let Some(made) = self.made.get(&key) {
            return Ok(*made);
        }
        let material = scene.materials.get(&shader.material);
        let colour = |own: Option<[f32; 3]>| own.unwrap_or_default().map(f64::from);
        let mut coat = Coat {
            lit: shader.lit,
            by_corner: shader.vertex_colours,
            test: Some((shader.alpha_test, shader.alpha_reference))
                .filter(|(test, _)| shader.alpha_tested && *test != AlphaTest::Always),
            blend: shader.blend,
            substance: Substance {
                ambient: colour(material.ambient),
                diffuse: colour(material.diffuse),
                specular: colour(material.specular),
                emissive: colour(material.emissive),
                exponent: 128.0 * held(f64::from(material.reflectivity.unwrap_or_default())),
            },
            opacity: whole(f64::from(material.opacity.unwrap_or(1.0))),
            layers: Vec::new(),
        };
        for own in shader.textures.iter().filter(|_| textured) {
            let Some(sheet) = self.sheet(scene, &own.texture, own.alpha, budget)? else {
                continue;
            };
            if let Some(layer) = Layer::new(own, sheet) {
                budget.keep::<Layer>()?;
                coat.layers.push(layer);
            }
        }
        budget.keep::<Coat>()?;
        let place = self.coats.len() as u32;
        self.coats.push(coat);
        self.made.insert(key, place);
        Ok(place)
    }

    /// A texture put together, or nothing where it cannot be. Why that is so is
    /// kept, once for each texture.
    fn sheet(
        &mut self,
        scene: &Scene<'_>,
        name: &Name,
        alpha: bool,
        budget: &mut Budget,
    ) -> Result<Option<Arc<Sheet>>, Refused> {
        let place = scene.textures.place(name);
        if let Some(sheet) = self.sheets.get(&(place, alpha)) {
            return Ok(sheet.clone());
        }
        let sheet = match scene.sheet(scene.textures.get(name), alpha, budget) {
            Ok(sheet) => Some(Arc::new(sheet)),
            Err(why) => {
                why.spent()?;
                if !matches!(self.sheets.get(&(place, !alpha)), Some(None)) {
                    self.bare.push((name.clone(), why));
                }
                None
            }
        };
        self.sheets.insert((place, alpha), sheet.clone());
        Ok(sheet)
    }

    /// What a surface looks like at a place on a face, a line or a point of it.
    pub(crate) fn look(
        &self,
        surface: &Coated,
        facet: &Facet<'_>,
        place: &Place,
        setting: &Setting,
    ) -> Look {
        let [first, last] = surface.coats.map(|place| place as usize);
        let coats = self.lists.get(first..last).unwrap_or(&[]).iter();
        let coats = coats.filter_map(|which| self.coats.get(*which as usize));
        let mut look = coats.fold(Look::NOTHING, |look, coat| {
            look.under(&coat.look(facet, place, setting, surface.glow))
        });
        if let Some(fog) = &setting.fog {
            let far = setting.eye.far(&facet.in_world(&place.here));
            look = look.behind(fog, fog.left(far));
        }
        if surface.opacity < 1.0 {
            look = look.thinned(surface.opacity);
        }
        look
    }
}
