//! Models as nodes show them, and where they stand.
//!
//! A model is a resource, shown by as many nodes as name it, and a node stands
//! in the world as many times as there are ways to it. What a node shows is its
//! model after two chains: the resource's own, and then the node's
//! (ECMA-363 8.6).

use std::collections::BTreeMap;
use std::sync::{Arc, LazyLock};

use crate::budget::Budget;
use crate::clod::Mesh;
use crate::scene::{
    Content, Instance, LevelOfDetail, Model, Modifier, Name, Node, Refused, Scene, Shading, Shape,
    Sides,
};

/// What draws a part that no list of shaders is for: the default shader alone.
static DEFAULT_SHADER: LazyLock<[Name; 1]> = LazyLock::new(|| [Name::default()]);

/// A model as a node shows it.
#[derive(Clone, Copy, Debug)]
pub struct Shown<'s> {
    /// The name of the model's resource.
    pub name: &'s Name,
    /// The model: the default one, which has nothing in it, where the file has
    /// none of the name.
    pub model: &'s Model,
    pub sides: Sides,
    /// The resolution it is shown at, for [`Scene::mesh`]: all there is of it
    /// where nothing asks for less, or where whoever draws it is to choose.
    pub resolution: u32,
    /// The lists of shaders its parts are drawn by ([`Shown::shaders`]), or
    /// `None` where nothing says one.
    pub shading: Option<&'s Shading>,
}

impl<'s> Shown<'s> {
    /// The names of the shaders that draw a part of the model, one after
    /// another, by the part's number: the default one alone where the file has
    /// no list for it (ECMA-363 9.7.5.4).
    pub fn shaders(&self, part: u32) -> &'s [Name] {
        let list = self
            .shading
            .and_then(|shading| shading.parts.get(part as usize));
        list.map_or(&*DEFAULT_SHADER, Vec::as_slice)
    }
}

/// A model where it stands in the world.
#[derive(Clone, Debug)]
pub struct Placed<'s> {
    /// The node that shows it. One that stands in the world more than once has
    /// an entry for each time.
    pub node: &'s Name,
    pub shown: Shown<'s>,
    /// Takes a place of the mesh's to the world's, as
    /// [`Matrix`](crate::Matrix) does.
    pub to_world: [f64; 16],
    /// The triangles, points or lines, the same ones wherever the model is shown
    /// at the same resolution; or why there are none.
    pub mesh: Result<Arc<Mesh>, Refused>,
}

/// Every model of a scene where it stands.
#[derive(Clone, Debug, Default)]
pub struct Placement<'s> {
    /// In the order of [`Scene::instances`].
    pub models: Vec<Placed<'s>>,
    /// Whether there are more, past [`MAX_INSTANCES`](crate::MAX_INSTANCES).
    pub cut: bool,
}

impl Scene<'_> {
    /// What a node shows, where that is a model.
    pub fn shown<'s>(&'s self, node: &'s Node) -> Option<Shown<'s>> {
        let Content::Model { resource, sides } = &node.content else {
            return None;
        };
        let model = self.models.get(resource);
        let mut shading = None;
        let mut resolution = u32::MAX;
        for modifier in model.modifiers.iter().chain(&node.modifiers) {
            match modifier {
                Modifier::Shading(group) if group.draws(model.geometry.shape) => {
                    shading = Some(group);
                }
                Modifier::LevelOfDetail(level) => {
                    resolution = level.resolution(model.geometry.resolutions);
                }
                _ => {}
            }
        }
        Some(Shown {
            name: resource,
            model,
            sides: *sides,
            resolution,
            shading,
        })
    }

    /// Every model of the scene where it stands, its mesh decoded.
    ///
    /// The budget is for all of them together, and a mesh that several places
    /// share is decoded once. One that the budget has no room for is refused,
    /// and those after it that it has room for are not.
    pub fn placed(&self, budget: &mut Budget) -> Placement<'_> {
        let found = self.instances();
        let models = self.models_at(&found.places, |_| true, budget);
        Placement {
            models: models.into_iter().map(|(_, placed)| placed).collect(),
            cut: found.cut,
        }
    }

    /// The models that stand at those of these places that are wanted, by which
    /// of them each stands at. The budget is [`Scene::placed`]'s.
    pub(crate) fn models_at(
        &self,
        places: &[Instance],
        wanted: impl Fn(usize) -> bool,
        budget: &mut Budget,
    ) -> Vec<(usize, Placed<'_>)> {
        let mut meshes: BTreeMap<(&Name, u32), Result<Arc<Mesh>, Refused>> = BTreeMap::new();
        let mut models = Vec::new();
        for (at, place) in places.iter().enumerate().filter(|(at, _)| wanted(*at)) {
            let Some((name, node)) = self.nodes.at(place.node) else {
                continue;
            };
            let Some(shown) = self.shown(node) else {
                continue;
            };
            let mesh = meshes
                .entry((shown.name, shown.resolution))
                .or_insert_with(|| {
                    self.mesh(shown.model, shown.resolution, budget)
                        .map(Arc::new)
                })
                .clone();
            let placed = Placed {
                node: name,
                shown,
                to_world: place.to_world,
                mesh,
            };
            models.push((at, placed));
        }
        models
    }
}

impl Shading {
    /// Whether it says what draws a shape of this kind (ECMA-363 9.7.5.3).
    fn draws(&self, shape: Shape) -> bool {
        match shape {
            Shape::Mesh => self.mesh,
            Shape::Points => self.points,
            Shape::Lines => self.lines,
        }
    }
}

impl LevelOfDetail {
    /// The resolution it asks for of a shape that has from the first to the
    /// second (ECMA-363 9.7.6).
    fn resolution(&self, [least, most]: [u32; 2]) -> u32 {
        if self.automatic {
            return u32::MAX;
        }
        let share = f64::from(self.level.clamp(0.0, 1.0)) * f64::from(most);
        (share as u32).max(least)
    }
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;

    use super::*;
    use crate::scene::{Geometry, Matrix, Parent, IDENTITY};

    fn names(list: &[&str]) -> Vec<Name> {
        list.iter().map(|name| Name::from(*name)).collect()
    }

    /// A shading modifier for one kind of shape.
    fn shading(shape: Shape, parts: &[&[&str]]) -> Modifier {
        Modifier::Shading(Shading {
            mesh: shape == Shape::Mesh,
            lines: shape == Shape::Lines,
            points: shape == Shape::Points,
            glyphs: false,
            parts: parts.iter().map(|part| names(part)).collect(),
        })
    }

    fn level(automatic: bool, level: f32) -> Modifier {
        Modifier::LevelOfDetail(LevelOfDetail {
            automatic,
            bias: 0.5,
            level,
        })
    }

    fn model(resolutions: [u32; 2], modifiers: Vec<Modifier>) -> Model {
        Model {
            geometry: Geometry {
                resolutions,
                ..Geometry::default()
            },
            modifiers,
            ..Model::default()
        }
    }

    /// A node that shows `resource`, and hangs from each of `parents`.
    fn node(resource: &str, parents: &[(&str, Matrix)], modifiers: Vec<Modifier>) -> Node {
        Node {
            parents: parents
                .iter()
                .map(|(name, matrix)| Parent {
                    name: Name::from(*name),
                    matrix: *matrix,
                })
                .collect(),
            content: Content::Model {
                resource: Name::from(resource),
                sides: Sides::Front,
            },
            modifiers,
            ..Node::default()
        }
    }

    #[test]
    fn the_last_modifier_that_covers_a_shape_draws_it() {
        let mut scene = Scene::new(Cow::Borrowed(&[]));
        let own = vec![shading(Shape::Mesh, &[&["one"], &["two", "three"]])];
        scene.models.declare(Name::from("M"), model([0, 0], own));

        // A node that says nothing leaves the model's own.
        let plain = node("M", &[("", IDENTITY)], Vec::new());
        let shown = scene.shown(&plain).unwrap();
        assert_eq!(shown.shaders(0), names(&["one"]));
        assert_eq!(shown.shaders(1), names(&["two", "three"]));
        // 9.7.5.4: a part past the lists has the default shader.
        assert_eq!(shown.shaders(2), names(&[""]));

        // One for lines has nothing to say of a mesh, and one for meshes stands
        // in for all the model says.
        let lines = shading(Shape::Lines, &[&["four"]]);
        let mesh = shading(Shape::Mesh, &[&["five"]]);
        let own = node("M", &[("", IDENTITY)], vec![mesh, lines]);
        let shown = scene.shown(&own).unwrap();
        assert_eq!(shown.shaders(0), names(&["five"]));
        assert_eq!(shown.shaders(1), names(&[""]));

        // A list with nothing in it draws nothing.
        let none = node("M", &[("", IDENTITY)], vec![shading(Shape::Mesh, &[&[]])]);
        assert_eq!(scene.shown(&none).unwrap().shaders(0), names(&[]));

        assert!(scene.shown(&Node::default()).is_none());
    }

    /// A matrix that only moves things along the first axis.
    fn moved(along: f32) -> Matrix {
        let mut matrix = IDENTITY;
        matrix[12] = along;
        matrix
    }

    #[test]
    fn every_place_of_a_model_has_the_one_mesh() {
        let mut seeds = crate::clod::tests::seeds().into_iter();
        let (_, file) = seeds.find(|(name, _)| *name == "mesh").unwrap();
        let mut scene = Scene::parse(file).unwrap();
        let (name, model) = scene.models.at(0).unwrap();
        let (name, [least, most]) = (name.text().into_owned(), model.geometry.resolutions);
        assert!(least < most);
        let nodes = [
            (
                "twice",
                node(&name, &[("", moved(1.0)), ("", moved(2.0))], vec![]),
            ),
            ("once", node(&name, &[("", moved(3.0))], vec![])),
            (
                "coarse",
                node(&name, &[("", moved(4.0))], vec![level(false, 0.0)]),
            ),
            ("nothing", node("nobody", &[("", moved(5.0))], vec![])),
            (
                "bare",
                Node {
                    content: Content::Group,
                    ..node("", &[("", IDENTITY)], vec![])
                },
            ),
        ];
        for (name, node) in nodes {
            assert!(scene.nodes.declare(Name::from(name), node));
        }

        let placed = scene.placed(&mut Budget::new());
        assert!(!placed.cut);
        let there: Vec<_> = placed
            .models
            .iter()
            .map(|model| (model.node.to_string(), model.to_world[12]))
            .collect();
        let at = |name: &str, along| (name.to_string(), along);
        assert_eq!(
            there,
            [
                at("twice", 1.0),
                at("twice", 2.0),
                at("once", 3.0),
                at("coarse", 4.0),
                at("nothing", 5.0)
            ]
        );
        let mesh = |at: usize| placed.models[at].mesh.as_ref().unwrap();
        assert!(Arc::ptr_eq(mesh(0), mesh(1)) && Arc::ptr_eq(mesh(0), mesh(2)));
        let positions = [0, 3, 4].map(|at| mesh(at).positions.len() as u32);
        assert_eq!(positions, [most, least, 0]);

        // Room for the coarse one alone leaves the coarse one.
        let small = mesh(3).positions.len() as u64 * 12;
        let most = (small..).map(|bytes| Budget::of(bytes, u64::MAX));
        let short = most
            .map(|mut budget| scene.placed(&mut budget))
            .find(|placed| placed.models[3].mesh.is_ok())
            .unwrap();
        let whether: Vec<_> = short
            .models
            .iter()
            .map(|model| model.mesh.is_ok())
            .collect();
        assert_eq!(whether, [false, false, false, true, true]);
        assert_eq!(short.models[0].mesh, Err(Refused::TooLarge));
    }

    #[test]
    fn a_level_of_detail_is_a_share_of_the_most() {
        let mut scene = Scene::new(Cow::Borrowed(&[]));
        scene
            .models
            .declare(Name::from("M"), model([100, 1000], Vec::new()));
        let wanted = |modifiers: Vec<Modifier>| {
            let node = node("M", &[("", IDENTITY)], modifiers);
            scene.shown(&node).unwrap().resolution
        };
        assert_eq!(wanted(Vec::new()), u32::MAX);
        assert_eq!(wanted(vec![level(false, 0.25)]), 250);
        assert_eq!(wanted(vec![level(false, 0.01)]), 100);
        assert_eq!(wanted(vec![level(false, 7.0)]), 1000);
        assert_eq!(wanted(vec![level(false, f32::NAN)]), 100);
        assert_eq!(wanted(vec![level(true, 0.25)]), u32::MAX);
        // The last one has its way.
        assert_eq!(wanted(vec![level(false, 0.5), level(false, 0.25)]), 250);
    }
}
