//! Shadings in another device space, and the patterns that paint them (8.7.4), with all that
//! the resources of a stream name in another.

use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

use tinker_pdf_color::{icc, ColorSpace, Function};
use tinker_pdf_content::RenderingIntent;
use tinker_pdf_cos::{Dict, Name, ObjRef, Object, StreamData};
use tinker_pdf_crypto::sha2::sha256;
use tinker_pdf_filters::zlib_compress;

use super::colour::{self, DeviceSpace};
use super::functions::{Way, Work};
use super::images::{but_for, choice};
use super::spots::Spots;
use super::{meshes, Kept, WhyLeft};
use crate::content_filter::{Another, Objects};
use crate::resources::PageResources;
use crate::DocumentEditor;

/// What a shading, or a colour, is painted in where it is named: the names of that, the intent
/// in force, and what the space asked for is by default there, which goes.
pub(super) struct Place<'p> {
    pub(super) names: &'p PageResources,
    pub(super) intent: RenderingIntent,
    pub(super) default: Option<&'p Object>,
}

/// What came of the shadings that a stream names, and of its colour spaces.
#[derive(Clone, Debug, Default)]
pub(super) struct Came {
    /// The objects that are to be written with what names them.
    pub(super) draws: Vec<ObjRef>,
    /// Those in another space than they were, or that hold one that is.
    pub(super) shadings: BTreeSet<ObjRef>,
    /// How many are that the resources of the stream hold themselves.
    pub(super) direct: usize,
    /// The spaces that have something else stand for their colorants, each by what is written
    /// of it and what its colours turn on.
    pub(super) spots: BTreeSet<[u8; 32]>,
    /// How far a colour of any is off at most, in levels of 255.
    pub(super) off: f64,
    /// Why some stay: in an object, or in the resources of the stream.
    pub(super) left: Vec<(Option<ObjRef>, WhyLeft)>,
}

impl Came {
    /// Adds what came of what is named in the object `of`, or in the resources of the stream.
    pub(super) fn adds(&mut self, other: &Came, of: Option<ObjRef>) {
        self.draws.extend(&other.draws);
        self.shadings.extend(&other.shadings);
        self.direct += other.direct;
        self.spots.extend(&other.spots);
        self.off = self.off.max(other.off);
        let left = other.left.iter();
        self.left.extend(left.map(|(at, why)| (at.or(of), *why)));
    }
}

/// What a stream's own resources name that comes to something else, by the names there: its
/// colour spaces, its shadings, and its patterns.
#[derive(Default)]
pub(super) struct Named {
    pub(super) spaces: HashMap<Name, Object>,
    pub(super) shadings: HashMap<Name, Object>,
    pub(super) patterns: HashMap<Name, Object>,
    pub(super) came: Came,
}

/// A shading in another space.
struct Converted {
    dict: Dict,
    /// Its data, where that is another.
    data: Option<Vec<u8>>,
    /// The objects it names that were made for it.
    draws: Vec<ObjRef>,
    off: f64,
}

impl Converted {
    fn of(dict: Dict) -> Converted {
        Converted {
            dict,
            data: None,
            draws: Vec::new(),
            off: 0.0,
        }
    }
}

/// The shadings of a document that is recoloured.
pub(super) struct Shadings {
    to: DeviceSpace,
    spots: Spots,
    work: Work,
    /// What the resources of each stream name that is drawn in others, and how much had been
    /// let go of when that was made.
    known: HashMap<ObjRef, (usize, Rc<Named>)>,
}

impl Shadings {
    pub(super) fn new(to: DeviceSpace) -> Shadings {
        Shadings {
            to,
            spots: Spots::new(to),
            work: Work::new(),
            known: HashMap::new(),
        }
    }

    /// What the resources at `place` name in the space asked for, whose colour spaces, shadings
    /// and patterns are these: those of the stream `of`, where that is one that has them itself.
    pub(super) fn named(
        &mut self,
        of: Option<ObjRef>,
        [spaces, shadings, patterns]: [Vec<(Name, Object)>; 3],
        place: &Place<'_>,
        objects: &mut Objects<'_>,
    ) -> Rc<Named> {
        let let_go = objects.let_go();
        let known = of.and_then(|of| self.known.get(&of));
        if let Some((_, named)) = known.filter(|(when, _)| *when == let_go) {
            return Rc::clone(named);
        }
        let mut named = Named::default();
        for (name, space) in spaces {
            let space = self.space(&space, place, objects, &mut named.came);
            named.spaces.extend(space.map(|space| (name, space)));
        }
        for (name, shading) in shadings {
            let shading = self.shading(&shading, place, objects, &mut named.came);
            named
                .shadings
                .extend(shading.map(|shading| (name, shading)));
        }
        for (name, pattern) in patterns {
            let pattern = self.pattern(&pattern, place, objects, &mut named.came);
            named
                .patterns
                .extend(pattern.map(|pattern| (name, pattern)));
        }
        let named = Rc::new(named);
        if let Some(of) = of {
            self.known.insert(of, (let_go, Rc::clone(&named)));
        }
        named
    }

    /// What is to stand for the colour space `value` at `place`, for what stands for its
    /// colorants is to be of the space asked for; nothing where it stands for itself.
    pub(super) fn space(
        &self,
        value: &Object,
        place: &Place<'_>,
        objects: &mut Objects<'_>,
        came: &mut Came,
    ) -> Option<Object> {
        self.spots.space(value, place, &self.work, objects, came)
    }

    /// What is to stand for the shading `value`, which is one or names one, at `place`;
    /// nothing where it stands for itself.
    pub(super) fn shading(
        &self,
        value: &Object,
        place: &Place<'_>,
        objects: &mut Objects<'_>,
        came: &mut Came,
    ) -> Option<Object> {
        let object = objects.resolve(value);
        let dict = object.as_dict()?;
        let (conversion, turns_on) = place.names.shaded_in(dict, place.intent);
        let of = value.as_objref();
        let mut within = Came::default();
        let mut converted = |objects: &mut Objects<'_>| {
            let made = self.converted((dict, of), place, conversion, objects, &mut within);
            let mut made = made.unwrap_or_else(|why| {
                within.left.push((None, why));
                None
            });
            if let Some(made) = &mut made {
                made.draws.append(&mut within.draws);
                within.off = within.off.max(made.off);
            }
            made
        };
        let new = match of {
            Some(of) => {
                let make = |objects: &mut Objects<'_>| {
                    let Some(made) = converted(objects) else {
                        return (None, Vec::new());
                    };
                    let another = match made.data {
                        Some(data) => {
                            let dict = made.dict;
                            Another::Stream(StreamData { dict, data }, None)
                        }
                        None => Another::Dict(made.dict),
                    };
                    (Some(another), made.draws)
                };
                let (to, is_made) = objects.version(of, Some(sha256(&turns_on)), true, make);
                came.draws.push(to);
                if is_made {
                    came.shadings.insert(to);
                }
                (to != of).then_some(Object::Ref(to))
            }
            None => converted(objects).map(|made| {
                came.draws.extend(made.draws);
                came.direct += 1;
                Object::Dict(made.dict)
            }),
        };
        came.adds(&within, of);
        new
    }

    /// The same of the pattern `value`, where that paints a shading (8.7.4.2).
    pub(super) fn pattern(
        &self,
        value: &Object,
        place: &Place<'_>,
        objects: &mut Objects<'_>,
        came: &mut Came,
    ) -> Option<Object> {
        let object = objects.resolve(value);
        let dict = object.as_dict()?;
        let painted = painted(dict, objects)?;
        let shading = objects.resolve(painted);
        let (_, turns_on) = place.names.shaded_in(shading.as_dict()?, place.intent);
        let another = |shading: Object| {
            let mut dict = dict.clone();
            dict.insert(Name::SHADING, shading);
            dict
        };
        let Some(of) = value.as_objref() else {
            let shading = self.shading(painted, place, objects, came)?;
            return Some(Object::Dict(another(shading)));
        };
        let mut within = Came::default();
        let make = |objects: &mut Objects<'_>| {
            let shading = self.shading(painted, place, objects, &mut within);
            let draws = std::mem::take(&mut within.draws);
            (
                shading.map(|shading| Another::Dict(another(shading))),
                draws,
            )
        };
        let (to, _) = objects.version(of, Some(sha256(&turns_on)), true, make);
        came.draws.push(to);
        if std::mem::take(&mut within.direct) > 0 {
            came.shadings.insert(to);
        }
        came.adds(&within, Some(of));
        (to != of).then_some(Object::Ref(to))
    }

    /// The shading `dict`, the object `of` where it is one, in the space asked for; nothing
    /// where its colours stay. What comes of the space it is of goes to `came`.
    fn converted(
        &self,
        (dict, of): (&Dict, Option<ObjRef>),
        place: &Place<'_>,
        conversion: icc::Conversion,
        objects: &mut Objects<'_>,
        came: &mut Came,
    ) -> Result<Option<Converted>, WhyLeft> {
        let names = place.names;
        let Some(shades) = names.shades(dict) else {
            return Ok(None);
        };
        let space = Name::COLOR_SPACE;
        let mut new = dict.clone();
        if colour::is_spot(&shades.space) || DeviceSpace::of(&shades.space) == Some(self.to) {
            let kept = match super::kept(self.to, dict, place.default, objects) {
                Kept::As(kept) => Some(kept),
                _ => dict
                    .get(space)
                    .and_then(|stated| self.space(stated, place, objects, came)),
            };
            return Ok(kept.map(|kept| {
                new.insert(space, kept);
                Converted::of(new)
            }));
        }
        if let ColorSpace::Indexed { high, .. } = &shades.space {
            // What chooses among the colours chooses as it did (8.6.6.3).
            let colour = |index: u32| {
                let (r, g, b) = shades.space.to_rgb_in(&[f64::from(index)], conversion);
                [r, g, b]
            };
            let colours: Vec<[u8; 3]> = (0..=(*high).min(255)).map(colour).collect();
            new.insert(space, choice(objects.editor(), self.to, &colours));
            return Ok(Some(Converted::of(new)));
        }
        let way = Way {
            from: &shades.space,
            conversion,
            to: self.to,
        };
        new.insert(space, Object::Name(objects.intern(self.to.name())));
        let background = objects.intern(b"Background");
        if let Some(stated) = dict.get(background) {
            let colour = numbers(&objects.resolve(stated), objects);
            let is_one = colour.len() == shades.space.components();
            if is_one {
                new.insert(background, array(&way.colour(&colour)));
            }
        }
        if shades.has_function {
            let function = shades.function.as_ref().ok_or(WhyLeft::Unread)?;
            let (made, off) = way.function(function, &shades.inputs, &self.work)?;
            let mut draws = Vec::new();
            let made = written(&made, objects, &mut draws).ok_or(WhyLeft::Unread)?;
            new.insert(objects.intern(b"Function"), made);
            return Ok(Some(Converted {
                draws,
                off,
                ..Converted::of(new)
            }));
        }
        let of = of.filter(|_| shades.kind >= 4).ok_or(WhyLeft::Unread)?;
        let by = (shades.kind, shades.space.components());
        let packed = names.packed_mesh(dict, of, by);
        let (params, data) = packed.ok_or(WhyLeft::Unread)?;
        let mesh = meshes::converted(&way, &params, &data, &self.work)?;
        let (dict, data) = pack(objects.editor(), &new, &mesh);
        Ok(Some(Converted {
            data: Some(data),
            off: mesh.off,
            ..Converted::of(dict)
        }))
    }
}

/// The shading that the pattern `dict` paints, as it states that; nothing where it paints none.
pub(super) fn painted<'d>(dict: &'d Dict, objects: &Objects<'_>) -> Option<&'d Object> {
    let kind = dict.get(objects.intern(b"PatternType"))?;
    let is_one = objects.resolve(kind).as_int() == Some(2);
    dict.get(Name::SHADING).filter(|_| is_one)
}

/// `mesh` as the stream under `dict`, which says how the one it was made of was packed.
fn pack(editor: &DocumentEditor, dict: &Dict, mesh: &meshes::Converted) -> (Dict, Vec<u8>) {
    let params = &mesh.params;
    let mut stale = vec![Name::FILTER, Name::DECODE_PARMS, Name::LENGTH];
    stale.extend([&b"DL"[..], b"BitsPerFlag", b"VerticesPerRow"].map(|key| editor.intern(key)));
    let mut dict = but_for(dict, &stale);
    let mut state = |key: &[u8], value: i64| {
        dict.insert(editor.intern(key), Object::Int(value));
    };
    state(b"ShadingType", params.kind);
    state(b"BitsPerCoordinate", params.bits_per_coordinate.into());
    state(b"BitsPerComponent", params.bits_per_component.into());
    match params.kind {
        5 => state(b"VerticesPerRow", params.vertices_per_row.into()),
        _ => state(b"BitsPerFlag", params.bits_per_flag.into()),
    }
    dict.insert(editor.intern(b"Decode"), pairs(&params.decode));
    let data = compressed(editor, &mut dict, &mesh.data);
    (dict, data)
}

/// `data` as it is stored under `dict`: compressed, where it takes less room so.
fn compressed(editor: &DocumentEditor, dict: &mut Dict, data: &[u8]) -> Vec<u8> {
    let small = zlib_compress(data);
    if small.len() >= data.len() {
        return data.to_vec();
    }
    dict.insert(Name::FILTER, Object::Name(editor.intern(b"FlateDecode")));
    small
}

fn number(value: f64) -> Object {
    match value.fract() == 0.0 && value.abs() < 1e15 {
        true => Object::Int(value as i64),
        false => Object::Real(value),
    }
}

fn array(values: &[f64]) -> Object {
    Object::Array(values.iter().copied().map(number).collect())
}

fn pairs(ranges: &[(f64, f64)]) -> Object {
    let values: Vec<f64> = ranges
        .iter()
        .flat_map(|(low, high)| [*low, *high])
        .collect();
    array(&values)
}

/// The numbers of the array `object`.
fn numbers(object: &Object, objects: &Objects<'_>) -> Vec<f64> {
    let items = object.as_array().unwrap_or_default().iter();
    items
        .filter_map(|item| objects.resolve(item).as_number())
        .collect()
}

/// `function` as a dictionary states it (7.10), each of its streams an object of its own that
/// `draws` is given. `None` of what cannot be stated.
pub(super) fn written(
    function: &Function,
    objects: &mut Objects<'_>,
    draws: &mut Vec<ObjRef>,
) -> Option<Object> {
    let mut dict = Dict::new();
    let mut state = |objects: &Objects<'_>, key: &[u8], value: Object| {
        dict.insert(objects.intern(key), value);
    };
    let data = match function {
        Function::Exponential { domain, c0, c1, n } => {
            state(objects, b"FunctionType", Object::Int(2));
            state(objects, b"Domain", pairs(&[*domain]));
            state(objects, b"C0", array(c0));
            state(objects, b"C1", array(c1));
            state(objects, b"N", number(*n));
            return Some(Object::Dict(dict));
        }
        Function::Stitching {
            domain,
            functions,
            bounds,
            encode,
        } => {
            state(objects, b"FunctionType", Object::Int(3));
            state(objects, b"Domain", pairs(&[*domain]));
            state(objects, b"Bounds", array(bounds));
            state(objects, b"Encode", pairs(encode));
            let mut pieces = Vec::with_capacity(functions.len());
            for piece in functions {
                pieces.push(written(piece, objects, draws)?);
            }
            state(objects, b"Functions", Object::Array(pieces));
            return Some(Object::Dict(dict));
        }
        Function::Sampled {
            domain,
            range,
            size,
            bits,
            encode,
            decode,
            samples,
        } => {
            state(objects, b"FunctionType", Object::Int(0));
            state(objects, b"Domain", pairs(domain));
            state(objects, b"Range", pairs(range));
            let sizes: Vec<f64> = size.iter().map(|size| *size as f64).collect();
            state(objects, b"Size", array(&sizes));
            state(objects, b"BitsPerSample", Object::Int((*bits).into()));
            let whole = size.iter().map(|size| (0.0, (size - 1) as f64));
            if !whole.eq(encode.iter().copied()) {
                state(objects, b"Encode", pairs(encode));
            }
            if !decode.is_empty() && decode != range {
                state(objects, b"Decode", pairs(decode));
            }
            samples.clone()
        }
        Function::PostScript {
            domain,
            range,
            program,
        } => {
            state(objects, b"FunctionType", Object::Int(4));
            state(objects, b"Domain", pairs(domain));
            state(objects, b"Range", pairs(range));
            super::functions::spelled(program)
        }
        Function::Array(_) | Function::Identity => return None,
    };
    let data = compressed(objects.editor(), &mut dict, &data);
    let object = objects.made(StreamData { dict, data });
    draws.push(object);
    Some(Object::Ref(object))
}
