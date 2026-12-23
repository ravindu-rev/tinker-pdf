//! What a colorant looks like where there is no plate for it, in another device space: the
//! alternate space of a `/Separation` or a `/DeviceN` and the tint transform into that
//! (8.6.6.4, 8.6.6.5), wherever one is what a colour space leads to. The colorants themselves
//! are what they were, and so is how much of each is painted.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use tinker_pdf_color::{icc, ColorSpace, Colorant};
use tinker_pdf_cos::Object;
use tinker_pdf_crypto::sha2::sha256;

use super::colour::{is_spot, DeviceSpace};
use super::functions::{Way, Work};
use super::shadings::{written, Came, Place};
use super::WhyLeft;
use crate::content_filter::Objects;
use crate::page_objects::scope::spell;

/// What a colour space comes to.
struct Stands {
    /// The space with other stand-ins in it; nothing where it stays.
    space: Option<Object>,
    /// What came of making that.
    came: Came,
}

/// What each space came to by what is written of it and what its colours turn on, and how much
/// had been let go of when that was made.
type Known = HashMap<[u8; 32], (usize, Rc<Stands>)>;

/// The colour spaces of a document that is recoloured which lead to colorants.
pub(super) struct Spots {
    to: DeviceSpace,
    known: RefCell<Known>,
}

impl Spots {
    pub(super) fn new(to: DeviceSpace) -> Spots {
        Spots {
            to,
            known: RefCell::default(),
        }
    }

    /// What is to stand for the colour space `value`, which is one or names one, at `place`;
    /// nothing where it stands for itself.
    pub(super) fn space(
        &self,
        value: &Object,
        place: &Place<'_>,
        work: &Work,
        objects: &mut Objects<'_>,
        came: &mut Came,
    ) -> Option<Object> {
        let object = objects.resolve(value);
        object.as_array()?;
        let (space, conversion, turns_on) = place.names.spaced_in(&object, place.intent)?;
        leads_to_colorants(&space).then_some(())?;
        let mut key = turns_on;
        spell(&mut key, &object);
        let key = sha256(&key);

        let let_go = objects.let_go();
        let known = self.known.borrow().get(&key).cloned();
        let stands = match known.filter(|(when, _)| *when == let_go) {
            Some((_, stands)) => stands,
            None => {
                let mut within = Came::default();
                let by = (place, conversion, work);
                let space = match self.converted((&object, &space), by, objects, &mut within) {
                    Ok(space) => space,
                    Err(why) => {
                        within = Came::default();
                        within.left.push((None, why));
                        None
                    }
                };
                within.spots.extend(space.is_some().then_some(key));
                let came = within;
                let stands = Rc::new(Stands { space, came });
                let kept = (objects.let_go(), Rc::clone(&stands));
                self.known.borrow_mut().insert(key, kept);
                stands
            }
        };
        came.adds(&stands.came, value.as_objref());
        let new = stands.space.clone()?;
        Some(match value {
            Object::Ref(_) => {
                let object = objects.stated(new);
                came.draws.push(object);
                Object::Ref(object)
            }
            _ => new,
        })
    }

    /// The space `object`, which reads as `space`, with what stands for its colorants in the
    /// one asked for; nothing where that is of it already. What it takes goes to `came`.
    fn converted(
        &self,
        (object, space): (&Object, &ColorSpace),
        by: (&Place<'_>, icc::Conversion, &Work),
        objects: &mut Objects<'_>,
        came: &mut Came,
    ) -> Result<Option<Object>, WhyLeft> {
        let object = objects.resolve(object);
        let mut items = object.as_array().unwrap_or_default().to_vec();
        let is_another = match space {
            ColorSpace::Indexed { base, .. } | ColorSpace::Pattern { base: Some(base) } => {
                let stated = items.get_mut(1).ok_or(WhyLeft::Unread)?;
                let base = self.converted((stated, base), by, objects, came)?;
                base.map(|base| *stated = base).is_some()
            }
            ColorSpace::Separation {
                components,
                alternate,
                tint,
                ..
            } => {
                let is_of_it = !is_spot(alternate) && DeviceSpace::of(alternate) == Some(self.to);
                if !is_of_it {
                    let [_, _, base, stated, ..] = &mut items[..] else {
                        return Err(WhyLeft::Unread);
                    };
                    let (_, conversion, work) = by;
                    let way = Way {
                        from: alternate,
                        conversion,
                        to: self.to,
                    };
                    let inputs = vec![(0.0, 1.0); *components];
                    let (made, off) = way.function(tint, &inputs, work)?;
                    came.off = came.off.max(off);
                    let made = written(&made, objects, &mut came.draws).ok_or(WhyLeft::Unread)?;
                    *base = Object::Name(objects.intern(self.to.name()));
                    *stated = made;
                }
                let attributes = is_of(&object, b"DeviceN", objects).then(|| items.get_mut(4));
                let defines = attributes.flatten().is_some_and(|attributes| {
                    let new = self.defined(attributes, by, objects, came);
                    new.map(|new| *attributes = new).is_some()
                });
                !is_of_it || defines
            }
            _ => false,
        };
        Ok(is_another.then_some(Object::Array(items)))
    }

    /// The attributes of a `/DeviceN`, with other colours for the colorants that they define
    /// by spaces of their own (Table 71); nothing where none is another.
    fn defined(
        &self,
        attributes: &Object,
        (place, _, work): (&Place<'_>, icc::Conversion, &Work),
        objects: &mut Objects<'_>,
        came: &mut Came,
    ) -> Option<Object> {
        let key = objects.intern(b"Colorants");
        let mut attributes = objects.resolve(attributes).as_dict()?.clone();
        let mut colorants = objects.resolve(attributes.get(key)?).as_dict()?.clone();
        let mut new = Vec::new();
        for (name, value) in colorants.iter() {
            if is_of(&objects.resolve(value), b"Separation", objects) {
                let space = self.space(value, place, work, objects, came);
                new.extend(space.map(|space| (*name, space)));
            }
        }
        if new.is_empty() {
            return None;
        }
        for (name, space) in new {
            colorants.insert(name, space);
        }
        attributes.insert(key, Object::Dict(colorants));
        Some(Object::Dict(attributes))
    }
}

/// Whether `object` is a colour space of the family `family`.
fn is_of(object: &Object, family: &[u8], objects: &Objects<'_>) -> bool {
    let items = object.as_array().unwrap_or_default();
    let stated = items.first().map(|stated| objects.resolve(stated));
    stated.is_some_and(|stated| *stated == Object::Name(objects.intern(family)))
}

/// Whether `space` leads to colorants that something is painted of.
fn leads_to_colorants(space: &ColorSpace) -> bool {
    match space {
        ColorSpace::Indexed { base, .. } | ColorSpace::Pattern { base: Some(base) } => {
            leads_to_colorants(base)
        }
        ColorSpace::Separation { colorants, .. } => {
            let mut names = colorants.names.iter();
            names.len() == 0 || !names.all(|name| *name == Colorant::None)
        }
        _ => false,
    }
}
