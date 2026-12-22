//! What a view makes of a scene's nodes: which of them are seen, how opaque they
//! are, where they stand and how they are drawn (ISO 32000-1 13.6.4.7).

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use crate::mode::{whole, RenderMode};
use crate::scene::{Instance, Instances, Scene, Sides, MAX_INSTANCES};

/// What a view makes of a node, in place of what the scene has (ISO 32000-1
/// 13.6.4.7).
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct NodeOverride {
    /// The node, by its place in [`Scene::nodes`]. The last there is for a node
    /// is all there is.
    pub node: usize,
    /// Whether what it shows is drawn, and whether it lights anything. A model
    /// neither side of which the scene draws has both of them drawn where this
    /// says so. `None` has a node go by what is said of the one it hangs from,
    /// and by the scene where nothing is said of any.
    pub visible: Option<bool>,
    /// How opaque it is, on top of what its materials say: one leaves glass as
    /// glass. Where it is nought the node is as if it were not visible. `None` is
    /// as above.
    pub opacity: Option<f64>,
    /// How it is laid in what it hangs from, whichever that is, or `None` for as
    /// the scene has it. What hangs from it goes with it.
    pub matrix: Option<[f64; 16]>,
    /// How it is drawn, whatever [`Shot::mode`](crate::Shot::mode) says. What
    /// hangs from it does not go by this.
    pub mode: Option<RenderMode>,
}

impl NodeOverride {
    /// One that leaves a node as it is.
    #[must_use]
    pub fn new(node: usize) -> NodeOverride {
        NodeOverride {
            node,
            visible: None,
            opacity: None,
            matrix: None,
            mode: None,
        }
    }
}

/// What a view says of what stands at a place, there or higher up.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Stance<'n> {
    visible: Option<bool>,
    opacity: Option<f64>,
    pub(crate) mode: Option<&'n RenderMode>,
}

impl Stance<'_> {
    pub(crate) fn opacity(&self) -> f64 {
        self.opacity.map_or(1.0, whole)
    }

    pub(crate) fn hidden(&self) -> bool {
        self.visible == Some(false) || self.opacity() <= 0.0
    }

    /// Which sides are drawn of the faces of a model that has these drawn.
    pub(crate) fn sides(&self, own: Sides) -> Sides {
        match own {
            Sides::Neither if self.visible == Some(true) => Sides::Both,
            own => own,
        }
    }
}

/// What a view says of each of these places.
pub(crate) fn stances<'n>(nodes: &'n [NodeOverride], places: &[Instance]) -> Vec<Stance<'n>> {
    let nodes = by_node(nodes);
    let mut stances: Vec<Stance<'_>> = Vec::with_capacity(places.len());
    for place in places {
        let above = place.parent.and_then(|at| stances.get(at));
        let above = above.copied().unwrap_or_default();
        let own = nodes.get(&place.node);
        stances.push(Stance {
            visible: own.and_then(|own| own.visible).or(above.visible),
            opacity: own.and_then(|own| own.opacity).or(above.opacity),
            mode: own.and_then(|own| own.mode.as_ref()),
        });
    }
    stances
}

/// The last there is for each node.
fn by_node(nodes: &[NodeOverride]) -> BTreeMap<usize, &NodeOverride> {
    nodes.iter().map(|own| (own.node, own)).collect()
}

impl Scene<'_> {
    /// [`Scene::instances`] as a view has them, which lays some of the nodes
    /// otherwise than the scene does.
    pub fn posed(&self, nodes: &[NodeOverride]) -> Instances {
        let nodes = by_node(nodes);
        self.instances_within(MAX_INSTANCES, |node| nodes.get(&node)?.matrix)
    }
}
