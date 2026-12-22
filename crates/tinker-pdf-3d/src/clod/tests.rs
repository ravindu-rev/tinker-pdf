//! What is decoded here was written from the standard's syntax tables, by a
//! writer that keeps its shapes as plain lists and goes through all of them
//! whenever it looks for something.

use std::collections::BTreeSet;

use super::*;
use crate::budget::MAX_DECODED_BYTES;
use crate::write::{block, block_with, file, Noise, Writer};

/// What one step of each number is worth here: no two the same, and all exact.
const STEPS: Steps = Steps {
    position: 0.125,
    normal: 0.0625,
    texture: 0.25,
    diffuse: 0.03125,
    specular: 0.015625,
};

/// An adaptive context, by the name clause 9.6 gives it.
fn c(name: &str) -> Context {
    let number = name.bytes().fold(0u64, |sum, byte| {
        sum.wrapping_mul(257).wrapping_add(byte.into())
    });
    Context(number as usize)
}

/// A shape as lists.
#[derive(Clone, Debug, Default)]
struct Sample {
    shape: Shape,
    parts: Vec<Part>,
    without_normals: bool,
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    /// Diffuse colours, specular colours and texture coordinates.
    values: [Vec<[f32; 4]>; 3],
    elements: Vec<Element>,
}

/// A triangle, a point or a line.
#[derive(Clone, Debug)]
struct Element {
    part: u32,
    corners: Vec<End>,
}

#[derive(Clone, Debug)]
struct End {
    position: u32,
    normal: u32,
    /// What else it names, a number for each of its part's [`lists`].
    names: Vec<u32>,
}

/// Which of the three lists of values the corners of a part name, in the order
/// they do: a diffuse colour, a specular one and a coordinate for each layer.
fn lists(part: &Part) -> Vec<usize> {
    let mut lists = Vec::new();
    lists.extend(part.diffuse.then_some(0));
    lists.extend(part.specular.then_some(1));
    lists.extend(part.layers.iter().map(|_| 2));
    lists
}

/// An update of a mesh, in the words of 9.6.1.3.4.
#[derive(Clone, Debug, Default)]
struct Update {
    split: u32,
    /// The values it brings to each list, by steps from what is expected.
    brought: [Vec<[i32; 4]>; 3],
    faces: Vec<Fresh>,
    /// The faces that move, and what their corner there names afterwards.
    moved: Vec<(usize, Vec<u32>)>,
    to: [i32; 3],
    /// For each position round the new one, the largest first: its normals, by
    /// steps from what is expected, and which of them each face there has.
    normals: Vec<(Vec<[i32; 3]>, Vec<u32>)>,
}

#[derive(Clone, Debug)]
struct Fresh {
    part: u32,
    right: bool,
    third: u32,
    /// What its split corner, its new one and its third name.
    names: [Vec<u32>; 3],
}

/// A position of a set of points or of lines, in the words of 9.6.2.2.4 and
/// 9.6.3.2.4.
#[derive(Clone, Debug, Default)]
struct Dot {
    split: u32,
    to: [i32; 3],
    normals: Vec<[i32; 3]>,
    elements: Vec<Drawn>,
}

#[derive(Clone, Debug)]
struct Drawn {
    part: u32,
    /// The other end of a line.
    first: Option<u32>,
    /// For each of its ends, which of the normals it has, and for each list its
    /// part names a new value, or nothing for the last one again.
    ends: Vec<(u32, Vec<Option<[i32; 4]>>)>,
}

fn stepped_by<const N: usize>(from: [f32; N], by: [i32; N], step: f32) -> [f32; N] {
    let mut to = from;
    for (one, by) in to.iter_mut().zip(by) {
        *one += by as f32 * step;
    }
    to
}

impl Sample {
    /// The elements at a position, the last first, each with its first corner
    /// there.
    fn at(&self, position: u32) -> Vec<(usize, usize)> {
        let elements = self.elements.iter().enumerate().rev();
        let there = elements.filter_map(|(at, element)| {
            let mut corners = element.corners.iter();
            Some((at, corners.position(|corner| corner.position == position)?))
        });
        there.collect()
    }

    /// The positions of an element from one of its corners on.
    fn turned_to(&self, (element, corner): (usize, usize)) -> Vec<u32> {
        let corners = &self.elements[element].corners;
        let mut positions: Vec<u32> = corners.iter().map(|one| one.position).collect();
        positions.rotate_left(corner);
        positions
    }

    /// What the corners at a position name in their `which`th place of a list,
    /// each once and the largest first.
    fn named(&self, position: u32, list: usize, which: usize) -> Vec<u32> {
        let mut named = BTreeSet::new();
        for element in &self.elements {
            let part = &self.parts[element.part as usize];
            for corner in &element.corners {
                let names = corner.names.iter().zip(lists(part));
                let mut of = names.filter(|(_, one)| *one == list);
                if corner.position == position {
                    named.extend(of.nth(which).map(|(name, _)| *name));
                }
            }
        }
        named.into_iter().rev().collect()
    }

    fn middle(&self, position: u32, list: usize, which: usize) -> [f32; 4] {
        let named = self.named(position, list, which);
        let mut middle = [0.0; 4];
        for name in &named {
            for (one, value) in middle.iter_mut().zip(self.values[list][*name as usize]) {
                *one += value / named.len() as f32;
            }
        }
        middle
    }

    /// The positions round a new one, the largest first.
    fn round(&self, position: u32) -> Vec<u32> {
        let mut round = BTreeSet::from([position]);
        for at in self.at(position) {
            round.extend(self.turned_to(at));
        }
        round.into_iter().rev().collect()
    }

    /// The way an element looks (9.6.1.3.4.11.1's face normal).
    fn facing(&self, element: usize) -> [f64; 3] {
        let place = |corner: usize| {
            let position = self.elements[element].corners[corner].position;
            self.positions[position as usize].map(f64::from)
        };
        unit(cross(minus(place(2), place(1)), minus(place(0), place(1))))
    }

    /// Does an update of a mesh.
    fn update(&mut self, update: &Update) {
        let new = self.positions.len() as u32;
        let steps = [STEPS.diffuse, STEPS.specular, STEPS.texture];
        let expected = [0, 1, 2].map(|list| self.middle(update.split, list, 0));
        for (list, brought) in update.brought.iter().enumerate() {
            let values = brought
                .iter()
                .map(|by| stepped_by(expected[list], *by, steps[list]));
            self.values[list].extend(values);
        }
        for (element, names) in &update.moved {
            let corners = &mut self.elements[*element].corners;
            let mut corners = corners.iter_mut();
            let corner = corners.find(|one| one.position == update.split).unwrap();
            corner.position = new;
            corner.names.clone_from(names);
        }
        for face in &update.faces {
            let mut corners: Vec<End> = [update.split, new, face.third]
                .into_iter()
                .zip(&face.names)
                .map(|(position, names)| End {
                    position,
                    normal: 0,
                    names: names.clone(),
                })
                .collect();
            if face.right {
                corners.swap(0, 1);
            }
            let part = face.part;
            self.elements.push(Element { part, corners });
        }
        let from = self.positions.get(update.split as usize);
        let from = from.copied().unwrap_or_default();
        self.positions
            .push(stepped_by(from, update.to, STEPS.position));

        if self.without_normals {
            return;
        }
        for (position, (normals, chosen)) in self.round(new).into_iter().zip(&update.normals) {
            let there = self.at(position);
            let facing = there.iter().map(|(element, _)| self.facing(*element));
            let expected = nearest_merged(facing.collect(), normals.len());
            let first = self.normals.len() as u32;
            for (at, by) in normals.iter().enumerate() {
                let from = expected.get(at).copied().unwrap_or_default();
                let from = from.map(|one| one as f32);
                self.normals.push(stepped_by(from, *by, STEPS.normal));
            }
            for ((element, _), chosen) in there.iter().zip(chosen) {
                for corner in &mut self.elements[*element].corners {
                    if corner.position == position {
                        corner.normal = first + chosen;
                    }
                }
            }
        }
    }

    /// Adds a position of a set of points or of lines.
    fn dot(&mut self, dot: &Dot) {
        let before = self.clone();
        let new = self.positions.len() as u32;
        let from = self.positions.get(dot.split as usize);
        let from = from.copied().unwrap_or_default();
        self.positions
            .push(stepped_by(from, dot.to, STEPS.position));

        // The middle of the normals there, by the largest first: each takes
        // the share of one among those so far.
        let mut there = BTreeSet::new();
        for (element, _) in before.at(dot.split) {
            for corner in &before.elements[element].corners {
                if corner.position == dot.split && corner.normal != NONE {
                    there.insert(corner.normal);
                }
            }
        }
        let mut middle = [0.0; 3];
        for (at, normal) in there.into_iter().rev().enumerate() {
            let normal = unit(before.normals[normal as usize].map(f64::from));
            middle = along(middle, normal, 1.0 / (at + 1) as f64);
        }
        let first = self.normals.len() as u32;
        let middle = middle.map(|one| one as f32);
        let normals = dot.normals.iter();
        self.normals
            .extend(normals.map(|by| stepped_by(middle, *by, STEPS.normal)));

        let steps = [STEPS.diffuse, STEPS.specular, STEPS.texture];
        for drawn in &dot.elements {
            let lists = lists(&self.parts[drawn.part as usize]);
            let mut corners = Vec::new();
            let positions = drawn.first.into_iter().chain([new]);
            for (position, (normal, values)) in positions.zip(&drawn.ends) {
                let mut names = Vec::new();
                for (at, (list, value)) in lists.iter().zip(values).enumerate() {
                    let which = lists[..at].iter().filter(|one| *one == list).count();
                    if let Some(by) = value {
                        let middle = before.middle(dot.split, *list, which);
                        self.values[*list].push(stepped_by(middle, *by, steps[*list]));
                    }
                    names.push(self.values[*list].len() as u32 - 1);
                }
                corners.push(End {
                    position,
                    normal: if dot.normals.is_empty() {
                        NONE
                    } else {
                        first + normal
                    },
                    names,
                });
            }
            let part = drawn.part;
            self.elements.push(Element { part, corners });
        }
    }
}

/// The direction a share of the way from one to another: the first turned
/// towards the second.
fn along(from: [f64; 3], to: [f64; 3], share: f64) -> [f64; 3] {
    let cosine = dot(from, to);
    let side = minus(to, from.map(|one| one * cosine));
    let sine = dot(side, side).sqrt();
    if dot(from, from) == 0.0 {
        return to;
    }
    if dot(to, to) == 0.0 || sine < 1e-9 {
        return from;
    }
    let angle = share * math::atan2(sine, cosine);
    [0, 1, 2].map(|axis| from[axis] * math::cos(angle) + side[axis] / sine * math::sin(angle))
}

/// 9.6.1.3.4.11.1 as it is worded: while there are more than are wanted, the
/// two that are closest are merged.
fn nearest_merged(directions: Vec<[f64; 3]>, wanted: usize) -> Vec<[f64; 3]> {
    let mut all: Vec<_> = directions.into_iter().map(|one| (one, 1.0)).collect();
    while all.len() > wanted.max(1) {
        let mut nearest = (f64::NEG_INFINITY, 0, 1);
        for i in 0..all.len() {
            for j in i + 1..all.len() {
                let cosine = dot(all[i].0, all[j].0);
                if cosine > nearest.0 {
                    nearest = (cosine, i, j);
                }
            }
        }
        let (_, i, j) = nearest;
        let (other, others) = all.remove(j);
        let (one, ones) = all[i];
        all[i] = (along(one, other, others / (ones + others)), ones + others);
    }
    all.into_iter().map(|(one, _)| one).collect()
}

/// A mesh of its fewest positions, and what follows.
#[derive(Clone, Debug)]
struct Grown {
    base: Sample,
    updates: Vec<Update>,
    /// The mesh after each number of them.
    after: Vec<Sample>,
}

fn choice<T: Clone>(noise: &mut Noise, of: &[T]) -> T {
    of[noise.under(of.len() as u32) as usize].clone()
}

fn small<const N: usize>(noise: &mut Noise) -> [i32; N] {
    [0; N].map(|_| noise.under(9) as i32 - 4)
}

/// Four parts between which a corner has none, one, two and three of the things
/// it may.
fn some_parts() -> Vec<Part> {
    let part = |diffuse, specular, layers: &[u32]| Part {
        diffuse,
        specular,
        layers: layers.to_vec(),
        original: 0,
    };
    vec![
        part(true, false, &[2]),
        part(false, true, &[2, 3]),
        part(false, false, &[]),
        part(true, true, &[]),
    ]
}

/// A mesh of no meaning, whose base has so many positions.
fn random_base(noise: &mut Noise, positions: u32, without_normals: bool) -> Sample {
    let mut sample = Sample {
        parts: some_parts(),
        without_normals,
        ..Sample::default()
    };
    if positions == 0 {
        return sample;
    }
    for _ in 0..positions {
        let place = small(noise).map(|one: i32| one as f32 * 1.5);
        sample.positions.push(place);
    }
    if !without_normals {
        sample.normals = (0..positions).map(|at| [0.0, at as f32, 1.0]).collect();
    }
    for list in &mut sample.values {
        *list = (0..3).map(|at| [at as f32 * 0.25; 4]).collect();
    }
    for _ in 0..positions {
        let part = noise.under(4);
        let names = lists(&sample.parts[part as usize]).len();
        let corners = (0..3).map(|_| End {
            position: noise.under(positions),
            normal: noise.under(positions),
            names: (0..names).map(|_| noise.under(3)).collect(),
        });
        let corners = corners.collect();
        sample.elements.push(Element { part, corners });
    }
    sample
}

fn random_update(now: &Sample, noise: &mut Noise) -> Update {
    let count = now.positions.len() as u32;
    let split = if noise.under(3) > 0 {
        0
    } else {
        noise.under(count.max(1))
    };
    let mut update = Update {
        split,
        to: small(noise),
        ..Update::default()
    };
    for list in &mut update.brought {
        *list = (0..noise.under(3)).map(|_| small(noise)).collect();
    }
    let ends = [0, 1, 2].map(|list| (now.values[list].len() + update.brought[list].len()) as u32);
    let any = |noise: &mut Noise, names: &[usize]| -> Vec<u32> {
        names.iter().map(|list| noise.under(ends[*list])).collect()
    };
    let has = |part: u32| {
        let lists = lists(&now.parts[part as usize]);
        lists.iter().all(|list| ends[*list] > 0).then_some(lists)
    };

    let there = now.at(split);
    let round: Vec<u32> = there
        .iter()
        .flat_map(|at| now.turned_to(*at).split_off(1))
        .collect();
    for _ in 0..if count > 0 { noise.under(4) } else { 0 } {
        let part = noise.under(4);
        let Some(lists) = has(part) else { continue };
        let third = if round.is_empty() || noise.under(5) == 0 {
            noise.under(count)
        } else {
            choice(noise, &round)
        };
        update.faces.push(Fresh {
            part,
            right: noise.under(2) == 1,
            third,
            names: [0; 3].map(|_| any(noise, &lists)),
        });
    }
    for (element, corner) in there {
        if noise.under(6) == 0 {
            let element_there = &now.elements[element];
            let mut names = element_there.corners[corner].names.clone();
            let lists = lists(&now.parts[element_there.part as usize]);
            let others = any(noise, &lists);
            for (name, other) in names.iter_mut().zip(others) {
                if noise.under(2) == 0 {
                    *name = other;
                }
            }
            update.moved.push((element, names));
        }
    }

    if !now.without_normals {
        // How many faces are at each position round the new one is told by the
        // mesh the update makes.
        let mut then = now.clone();
        then.without_normals = true;
        then.update(&update);
        for position in then.round(count) {
            let faces = then.at(position).len() as u32;
            let normals = if faces == 0 {
                noise.under(2)
            } else {
                1 + noise.under(faces.min(3))
            };
            update.normals.push((
                (0..normals).map(|_| small(noise)).collect(),
                (0..faces).map(|_| noise.under(normals)).collect(),
            ));
        }
    }
    update
}

fn grown(seed: u64, positions: u32, updates: usize, without_normals: bool) -> Grown {
    let mut noise = Noise(seed);
    let base = random_base(&mut noise, positions, without_normals);
    let mut grown = Grown {
        after: vec![base.clone()],
        base,
        updates: Vec::new(),
    };
    for _ in 0..updates {
        let mut now = grown.after.last().unwrap().clone();
        let update = random_update(&now, &mut noise);
        now.update(&update);
        grown.updates.push(update);
        grown.after.push(now);
    }
    grown
}

/// The declaration of a shape that comes to `whole` (9.6.1.1, 9.6.2.1 and
/// 9.6.3.1), whose fewest positions are `least`.
fn declaration(called: &str, whole: &Sample, least: u32) -> Vec<u8> {
    let kind = match whole.shape {
        Shape::Mesh => 0xFFFF_FF31,
        Shape::Points => 0xFFFF_FF36,
        Shape::Lines => 0xFFFF_FF37,
    };
    block(kind, |out| {
        out.string(called).u32(0);
        out.u32(u32::from(whole.without_normals));
        out.u32(whole.elements.len() as u32);
        out.u32(whole.positions.len() as u32);
        out.u32(whole.normals.len() as u32);
        for list in &whole.values {
            out.u32(list.len() as u32);
        }
        out.u32(whole.parts.len() as u32);
        for part in &whole.parts {
            out.u32(u32::from(part.diffuse) | u32::from(part.specular) << 1);
            out.u32(part.layers.len() as u32);
            for numbers in &part.layers {
                out.u32(*numbers);
            }
            out.u32(part.original);
        }
        if whole.shape == Shape::Mesh {
            out.u32(least).u32(whole.positions.len() as u32);
        }
        // The quality factors, the steps, the normals' numbers or what stands
        // in their place, and no bone.
        out.u32(1000).u32(1000).u32(1000);
        out.floats(&[STEPS.position, STEPS.normal, STEPS.texture]);
        out.floats(&[STEPS.diffuse, STEPS.specular]);
        out.u32(0).u32(0).u32(0).u32(0);
    })
}

/// 9.6.1.2: a base mesh.
fn base_block(called: &str, base: &Sample, plain: bool) -> Vec<u8> {
    let mut out = Writer::new(plain);
    out.string(called).u32(0);
    let counts = [base.positions.len(), base.normals.len()];
    let counts = counts.map(|count| count as u32);
    let values = [0, 1, 2].map(|list| base.values[list].len() as u32);
    out.u32(base.elements.len() as u32);
    for count in counts.into_iter().chain(values) {
        out.u32(count);
    }
    for place in base.positions.iter().chain(&base.normals) {
        out.floats(place);
    }
    for value in base.values.iter().flatten() {
        out.floats(value);
    }
    for element in &base.elements {
        out.adaptive_u32(c("cShading"), element.part);
        let lists = lists(&base.parts[element.part as usize]);
        for corner in &element.corners {
            out.under(counts[0], corner.position);
            if !base.without_normals {
                out.under(counts[1], corner.normal);
            }
            for (name, list) in corner.names.iter().zip(&lists) {
                out.under(values[*list], *name);
            }
        }
    }
    block_with(0xFFFF_FF3B, &out.finish(), &[])
}

/// Numbers by their differences from what is expected: the signs, a bit for
/// each, and then how many steps.
fn differences<const N: usize>(out: &mut Writer, signs: &str, sizes: [&str; N], by: [i32; N]) {
    let negative = by.iter().enumerate();
    let negative = negative.map(|(at, by)| u8::from(*by < 0) << at).sum();
    out.adaptive_u8(c(signs), negative);
    for (size, by) in sizes.into_iter().zip(by) {
        out.adaptive_u32(c(size), by.unsigned_abs());
    }
}

const COLOUR: [&str; 4] = ["cColorDiffR", "cColorDiffG", "cColorDiffB", "cColorDiffA"];
const COORDINATE: [&str; 4] = ["cTexCDiffU", "cTexCDiffV", "cTexCDiffS", "cTexCDiffT"];

/// A value a file adds to one of the three lists.
fn value(out: &mut Writer, list: usize, by: [i32; 4]) {
    match list {
        0 => differences(out, "cDiffuseColorSign", COLOUR, by),
        1 => differences(out, "cSpecularColorSign", COLOUR, by),
        _ => differences(out, "cTexCoordSign", COORDINATE, by),
    }
}

fn normal(out: &mut Writer, by: [i32; 3]) {
    let sizes = ["cDiffNormalX", "cDiffNormalY", "cDiffNormalZ"];
    differences(out, "cDiffNormalSign", sizes, by);
}

/// Where a position goes, from the one it was split from (9.6.1.3.4.10).
fn place(out: &mut Writer, by: [i32; 3]) {
    let sizes = ["cPosDiffX", "cPosDiffY", "cPosDiffZ"];
    differences(out, "cPosDiffSign", sizes, by);
}

/// 9.6.1.3.4.7: which context tells whether each face stays or moves, by the
/// positions of its corners from the split one on.
fn told(faces: &[Vec<u32>], fresh: &[Fresh], reading: Reading) -> Vec<u8> {
    let directly: Vec<Option<u8>> = faces
        .iter()
        .map(|face| {
            let mut says = Vec::new();
            for one in fresh {
                if face[1] == one.third {
                    // The split position is before the third one.
                    says.push(if one.right { 2 } else { 1 });
                }
                if face[2] == one.third {
                    // And here after it.
                    says.push(if one.right { 1 } else { 2 });
                }
            }
            let (first, last) = (*says.first()?, *says.last()?);
            Some(match reading.several() {
                Several::Agreed if says.iter().any(|one| *one != first) => 0,
                Several::Nothing if says.len() > 1 => 0,
                Several::Last => last,
                _ => first,
            })
        })
        .collect();
    let mut told: Vec<u8> = directly.iter().map(|one| one.unwrap_or(0)).collect();
    loop {
        let before = told.clone();
        for (at, face) in faces.iter().enumerate() {
            if directly[at].is_some() || told[at] != 0 {
                continue;
            }
            let near = faces.iter().enumerate().filter(|(other, positions)| {
                *other != at && face[1..].iter().any(|one| positions[1..].contains(one))
            });
            let said = near.map(|(other, _)| match reading.spread() {
                Spread::Once => directly[other].unwrap_or(0),
                _ => told[other],
            });
            let said: BTreeSet<u8> = said.filter(|one| *one != 0).map(|one| one % 2).collect();
            told[at] = match said.iter().copied().collect::<Vec<_>>()[..] {
                [1] => 3,
                [0] => 4,
                _ => 0,
            };
        }
        if reading.spread() != Spread::Throughout || told == before {
            return told;
        }
    }
}

/// Writes updates of a mesh as 9.6.1.3.4 has them, one after another.
struct Updates<'s> {
    reading: Reading,
    /// What it chooses by where the same can be said in more than one way.
    noise: Noise,
    /// What the last new face with a thing of each list named at its split
    /// corner, its new one and its third.
    last: [[u32; 3]; 3],
    now: &'s Sample,
}

impl Updates<'_> {
    fn write(&mut self, out: &mut Writer, update: &Update) {
        let now = self.now;
        let count = now.positions.len() as u32;
        if count == 0 {
            out.adaptive_u32(c("cZero"), self.noise.under(5));
        } else {
            out.under(count, update.split);
        }
        let counts = ["cDiffuseCount", "cSpecularCount", "cTexCoordCount"];
        for (list, brought) in update.brought.iter().enumerate() {
            out.adaptive_u16(c(counts[list]), brought.len() as u16);
            for by in brought {
                value(out, list, *by);
            }
        }

        let there = now.at(update.split);
        let faces: Vec<Vec<u32>> = there.iter().map(|at| now.turned_to(*at)).collect();
        let mut round: BTreeSet<u32> = faces.iter().flatten().copied().collect();
        if !self.reading.lists_split() {
            round.remove(&update.split);
        }
        let round: Vec<u32> = round.into_iter().rev().collect();
        out.adaptive_u32(c("cFaceCnt"), update.faces.len() as u32);
        for face in &update.faces {
            out.adaptive_u32(c("cShading"), face.part);
            out.adaptive_u8(c("cFaceOrnt"), if face.right { 2 } else { 1 });
            let local = round.iter().position(|one| *one == face.third);
            match local.filter(|_| self.noise.under(4) > 0) {
                Some(local) => {
                    out.adaptive_u8(c("cThrdPosType"), 1);
                    out.adaptive_u32(c("cLocal3rdPos"), local as u32);
                }
                None => {
                    out.adaptive_u8(c("cThrdPosType"), 2);
                    out.under(count, face.third);
                }
            }
        }

        let told = told(&faces, &update.faces, self.reading);
        let moved = |element: usize| update.moved.iter().find(|one| one.0 == element);
        for ((element, _), told) in there.iter().zip(told) {
            let context = c(&format!("cStayMove{told}"));
            out.adaptive_u8(context, moved(*element).is_some().into());
        }
        for (element, corner) in &there {
            let Some((_, names)) = moved(*element) else {
                continue;
            };
            let element = &now.elements[*element];
            let had = &element.corners[*corner].names;
            let lists = lists(&now.parts[element.part as usize]);
            for (at, list) in lists.iter().enumerate() {
                let which = lists[..at].iter().filter(|one| *one == list).count();
                self.change(out, update, (*list, which), had[at], names[at]);
            }
        }
        for face in &update.faces {
            self.names(out, update, face);
        }

        place(out, update.to);
        for (normals, chosen) in &update.normals {
            out.adaptive_u32(c("cNormlCnt"), normals.len() as u32);
            for by in normals {
                normal(out, *by);
            }
            for chosen in chosen {
                out.adaptive_u32(c("cNormlIdx"), *chosen);
            }
        }
    }

    /// 9.6.1.3.4.8: what a corner that moves names from then on.
    fn change(
        &mut self,
        out: &mut Writer,
        update: &Update,
        (list, which): (usize, usize),
        had: u32,
        names: u32,
    ) {
        let of = ["cDiffuse", "cSpecular", "cTC"][list];
        let context = |rest: &str| c(&format!("{of}{rest}"));
        if names == had && self.noise.under(4) > 0 {
            out.adaptive_u8(context("KeepChange"), 2);
            return;
        }
        out.adaptive_u8(context("KeepChange"), 1);
        let mut ways = vec![(3, "ChangeIndexGlobal", names)];
        if let Some(new) = names.checked_sub(self.now.values[list].len() as u32) {
            ways.push((1, "ChangeIndexNew", new));
        }
        let named = self.now.named(update.split, list, which);
        let local = named.iter().position(|one| *one == names);
        ways.extend(local.map(|local| (2, "ChangeIndexLocal", local as u32)));
        let (way, index, place) = choice(&mut self.noise, &ways);
        out.adaptive_u8(context("ChangeType"), way);
        out.adaptive_u32(context(index), place);
    }

    /// 9.6.1.3.4.9: what the corners of a new face name.
    fn names(&mut self, out: &mut Writer, update: &Update, face: &Fresh) {
        let lists = lists(&self.now.parts[face.part as usize]);
        for (at, list) in lists.iter().enumerate() {
            let which = lists[..at].iter().filter(|one| *one == list).count();
            let [same, kind, local_at, global_at] = if *list == 2 {
                [
                    "cTexCDup",
                    "cTexCIndexType",
                    "cTextureIndexLocal",
                    "cTextureIndexGlobal",
                ]
            } else {
                [
                    "cColorDup",
                    "cColorIndexType",
                    "cColorIndexLocal",
                    "cColorIndexGlobal",
                ]
            };
            let names = [0, 1, 2].map(|corner| face.names[corner][at]);
            let mut again = 0;
            for (corner, (name, last)) in names.iter().zip(self.last[*list]).enumerate() {
                if *name == last && self.noise.under(4) > 0 {
                    again |= 1 << corner;
                }
            }
            out.adaptive_u8(c(same), again);
            let positions = [update.split, update.split, face.third];
            for (corner, position) in positions.into_iter().enumerate() {
                if again >> corner & 1 != 0 {
                    continue;
                }
                let named = self.now.named(position, *list, which);
                let local = named.iter().position(|one| *one == names[corner]);
                match local.filter(|_| self.noise.under(4) > 0) {
                    Some(local) => {
                        out.adaptive_u8(c(kind), 2);
                        out.adaptive_u32(c(local_at), local as u32);
                    }
                    None => {
                        out.adaptive_u8(c(kind), 3);
                        out.adaptive_u32(c(global_at), names[corner]);
                    }
                }
            }
            self.last[*list] = names;
        }
    }
}

/// How a mesh is put in a file.
#[derive(Clone, Copy, Debug)]
struct Kept {
    /// Whether the file compresses nothing.
    plain: bool,
    reading: Reading,
    /// How many updates a block has.
    each: usize,
}

/// The blocks of a mesh.
fn mesh_blocks(called: &str, grown: &Grown, kept: Kept) -> Vec<Vec<u8>> {
    let least = grown.base.positions.len() as u32;
    let mut blocks = vec![declaration(called, grown.after.last().unwrap(), least)];
    if least > 0 {
        blocks.push(base_block(called, &grown.base, kept.plain));
    }
    let mut writer = Updates {
        reading: kept.reading,
        noise: Noise(7),
        last: [[0; 3]; 3],
        now: &grown.base,
    };
    for (at, updates) in grown.updates.chunks(kept.each).enumerate() {
        let first = at * kept.each;
        let mut out = Writer::new(kept.plain);
        out.string(called).u32(0);
        out.u32(least + first as u32);
        out.u32(least + (first + updates.len()) as u32);
        for (update, now) in updates.iter().zip(&grown.after[first..]) {
            writer.now = now;
            writer.write(&mut out, update);
        }
        blocks.push(block_with(0xFFFF_FF3C, &out.finish(), &[]));
    }
    blocks
}

fn mesh_file(grown: &Grown, kept: Kept) -> Vec<u8> {
    let profile = if kept.plain { 4 } else { 0 };
    file(profile, &mesh_blocks("Mesh", grown, kept))
}

/// Holds a decoded shape to the one it was written from.
#[track_caller]
fn assert_same(mesh: &Mesh, sample: &Sample) {
    fn near<const N: usize>(a: [f32; N], b: [f32; N]) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-5)
    }
    assert_eq!(mesh.stopped, None);
    assert_eq!(mesh.shape, sample.shape);
    assert_eq!(mesh.positions, sample.positions);
    let decoded = [&mesh.diffuse, &mesh.specular, &mesh.texture];
    for (decoded, list) in decoded.into_iter().zip(&sample.values) {
        assert_eq!(decoded.len(), list.len());
        assert!(decoded.iter().zip(list).all(|(a, b)| near(*a, *b)));
    }
    assert_eq!(mesh.len(), sample.elements.len());
    for (at, element) in sample.elements.iter().enumerate() {
        assert_eq!(mesh.part(at), Some(element.part));
        let part = &sample.parts[element.part as usize];
        for (which, end) in element.corners.iter().enumerate() {
            let corner = mesh.corner(at, which).unwrap();
            assert_eq!(corner.position, end.position, "of {at}, {which}");
            let mut names: Vec<u32> = Vec::new();
            names.extend(corner.diffuse);
            names.extend(corner.specular);
            names.extend(corner.texture);
            assert_eq!(names, end.names, "of {at}, {which}");
            assert_eq!(corner.diffuse.is_some(), part.diffuse);
            assert_eq!(corner.specular.is_some(), part.specular);
            if sample.without_normals || end.normal == NONE {
                assert_eq!(corner.normal, None);
                continue;
            }
            let decoded = mesh.normals[corner.normal.unwrap() as usize];
            let stated = sample.normals[end.normal as usize];
            assert!(
                near(decoded, stated),
                "of {at}, {which}: {decoded:?}, {stated:?}"
            );
        }
        assert_eq!(mesh.corner(at, element.corners.len()), None);
    }
    assert_eq!(mesh.corner(mesh.len(), 0), None);
    assert_eq!(mesh.part(mesh.len()), None);
}

fn whole(scene: &Scene<'_>, called: &str) -> Result<Mesh, Refused> {
    let model = scene.models.find(called).unwrap();
    scene.mesh(model, u32::MAX, &mut Budget::new())
}

#[test]
fn an_update_says_what_its_tables_have() {
    // A triangle, and an update that makes it a square.
    let mut base = Writer::default();
    base.string("Square").u32(0);
    // One face, three positions, a normal, and no colour nor coordinate.
    base.u32(1).u32(3).u32(1).u32(0).u32(0).u32(0);
    base.floats(&[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
    base.floats(&[0.0, 0.0, 1.0]);
    base.adaptive_u32(c("cShading"), 0);
    for position in 0..3 {
        base.under(3, position).under(1, 0);
    }
    let mut more = Writer::default();
    more.string("Square").u32(0).u32(3).u32(4);
    // The second position is split, and nothing is brought.
    more.under(3, 1);
    more.adaptive_u16(c("cDiffuseCount"), 0);
    more.adaptive_u16(c("cSpecularCount"), 0);
    more.adaptive_u16(c("cTexCoordCount"), 0);
    // One new face, from the split position by way of the new one to the
    // third, which is the first of those round the split one.
    more.adaptive_u32(c("cFaceCnt"), 1);
    more.adaptive_u32(c("cShading"), 0);
    more.adaptive_u8(c("cFaceOrnt"), 1);
    more.adaptive_u8(c("cThrdPosType"), 1);
    more.adaptive_u32(c("cLocal3rdPos"), 0);
    // The face that is there goes from the split position to that third one, and
    // the new one is to the left: it is expected to move, and stays.
    more.adaptive_u8(c("cStayMove1"), 0);
    // Eight steps along the second axis from the split position.
    more.adaptive_u8(c("cPosDiffSign"), 0);
    more.adaptive_u32(c("cPosDiffX"), 0);
    more.adaptive_u32(c("cPosDiffY"), 8);
    more.adaptive_u32(c("cPosDiffZ"), 0);
    // One normal at each position round the new one, the last position first,
    // and a face's at each: they look the way that is expected of them.
    for faces in [1, 2, 2] {
        more.adaptive_u32(c("cNormlCnt"), 1);
        more.adaptive_u8(c("cDiffNormalSign"), 0);
        more.adaptive_u32(c("cDiffNormalX"), 0);
        more.adaptive_u32(c("cDiffNormalY"), 0);
        more.adaptive_u32(c("cDiffNormalZ"), 0);
        for _ in 0..faces {
            more.adaptive_u32(c("cNormlIdx"), 0);
        }
    }
    let declared = Sample {
        parts: vec![Part::default()],
        ..Sample::default()
    };
    let bytes = file(
        0,
        &[
            declaration("Square", &declared, 3),
            block_with(0xFFFF_FF3B, &base.finish(), &[]),
            block_with(0xFFFF_FF3C, &more.finish(), &[]),
        ],
    );
    let scene = Scene::parse(bytes).unwrap();
    assert_eq!(scene.warnings, []);
    let model = scene.models.get("Square");
    let faces = |mesh: &Mesh| -> Vec<[u32; 3]> {
        let corner = |face, corner| mesh.corner(face, corner).unwrap().position;
        (0..mesh.len())
            .map(|face| [0, 1, 2].map(|at| corner(face, at)))
            .collect()
    };
    let triangle = scene.mesh(model, 3, &mut Budget::new()).unwrap();
    assert_eq!(faces(&triangle), [[0, 1, 2]]);
    let square = scene.mesh(model, 4, &mut Budget::new()).unwrap();
    assert_eq!(faces(&square), [[0, 1, 2], [1, 3, 2]]);
    assert_eq!(square.positions[3], [1.0, 1.0, 0.0]);
    assert_eq!(square.stopped, None);
    for (face, corner) in [(0, 0), (0, 1), (0, 2), (1, 0), (1, 1), (1, 2)] {
        let normal = square.corner(face, corner).unwrap().normal.unwrap();
        assert_eq!(square.normals[normal as usize], [0.0, 0.0, 1.0]);
    }
}

#[test]
fn a_mesh_has_its_stated_counts_at_every_resolution() {
    // How many positions the base has, how many updates follow and how many a
    // block has of them.
    for (seed, (positions, updates, each)) in [
        (5, 40, 40),
        (3, 60, 7),
        (0, 30, 30),
        (0, 25, 4),
        (1, 20, 1),
        (6, 0, 1),
        (0, 0, 1),
    ]
    .into_iter()
    .enumerate()
    {
        for without_normals in [false, true] {
            let grown = grown(seed as u64, positions, updates, without_normals);
            for plain in [false, true] {
                let kept = Kept {
                    plain,
                    reading: Reading::LITERAL,
                    each,
                };
                let scene = Scene::parse(mesh_file(&grown, kept)).unwrap();
                assert_eq!(scene.warnings, []);
                let model = scene.models.get("Mesh");
                let last = grown.after.last().unwrap();
                assert_eq!(model.geometry.elements as usize, last.elements.len());
                assert_eq!(model.geometry.positions as usize, last.positions.len());
                let most = positions + updates as u32;
                assert_eq!(model.geometry.resolutions, [positions, most]);
                for resolution in 0..=most + 2 {
                    let mesh = scene.mesh(model, resolution, &mut Budget::new()).unwrap();
                    let there = resolution.clamp(positions, most) - positions;
                    assert_same(&mesh, &grown.after[there as usize]);
                }
                assert_same(&whole(&scene, "Mesh").unwrap(), last);
            }
        }
    }
}

/// A set of points or of lines of no meaning, at each number of positions.
fn random_set(seed: u64, shape: Shape, positions: usize) -> (Vec<Dot>, Vec<Sample>) {
    let mut noise = Noise(seed);
    let mut now = Sample {
        shape,
        parts: some_parts(),
        ..Sample::default()
    };
    let mut after = vec![now.clone()];
    let mut dots = Vec::new();
    for new in 0..positions as u32 {
        let mut dot = Dot {
            split: noise.under(new.max(1)),
            to: small(&mut noise),
            normals: (0..noise.under(3)).map(|_| small(&mut noise)).collect(),
            elements: Vec::new(),
        };
        // The values there are to be named again, once this one's are in.
        let mut values = [0, 1, 2].map(|list| now.values[list].len());
        let lines = shape == Shape::Lines;
        for _ in 0..if lines && new == 0 { 0 } else { noise.under(4) } {
            let part = noise.under(4);
            let ends = (0..1 + usize::from(lines)).map(|_| {
                let mut named = Vec::new();
                for list in lists(&now.parts[part as usize]) {
                    let again = values[list] > 0 && noise.under(3) == 0;
                    values[list] += usize::from(!again);
                    named.push((!again).then(|| small(&mut noise)));
                }
                (noise.under(dot.normals.len().max(1) as u32), named)
            });
            let ends = ends.collect();
            dot.elements.push(Drawn {
                part,
                first: lines.then(|| noise.under(new)),
                ends,
            });
        }
        now.dot(&dot);
        after.push(now.clone());
        dots.push(dot);
    }
    (dots, after)
}

/// The blocks of a set of points or of lines (9.6.2.2, 9.6.3.2), of so many
/// positions each.
fn set_blocks(
    called: &str,
    dots: &[Dot],
    whole: &Sample,
    plain: bool,
    each: usize,
) -> Vec<Vec<u8>> {
    let lines = whole.shape == Shape::Lines;
    let mut blocks = vec![declaration(called, whole, 0)];
    for (at, dots) in dots.chunks(each).enumerate() {
        let first = (at * each) as u32;
        let mut out = Writer::new(plain);
        out.string(called).u32(0);
        out.u32(first).u32(first + dots.len() as u32);
        for (dot, new) in dots.iter().zip(first..) {
            out.under(new.max(1), dot.split);
            place(&mut out, dot.to);
            out.adaptive_u32(c("cNormlCnt"), dot.normals.len() as u32);
            for by in &dot.normals {
                normal(&mut out, *by);
            }
            let count = if lines { "cLineCnt" } else { "cPointCnt" };
            out.adaptive_u32(c(count), dot.elements.len() as u32);
            for drawn in &dot.elements {
                out.adaptive_u32(c("cShading"), drawn.part);
                if let Some(first) = drawn.first {
                    out.under(new, first);
                }
                let lists = lists(&whole.parts[drawn.part as usize]);
                for (normal, values) in &drawn.ends {
                    out.adaptive_u32(c("cNormlIdx"), *normal);
                    for (list, by) in lists.iter().zip(values) {
                        let again = c(["cDiffDup", "cSpecDup", "cTexCDup"][*list]);
                        out.adaptive_u8(again, if by.is_some() { 0 } else { 2 });
                        if let Some(by) = by {
                            value(&mut out, *list, *by);
                        }
                    }
                }
            }
        }
        let kind = if lines { 0xFFFF_FF3F } else { 0xFFFF_FF3E };
        blocks.push(block_with(kind, &out.finish(), &[]));
    }
    blocks
}

#[test]
fn points_and_lines_have_their_stated_counts_at_every_resolution() {
    for shape in [Shape::Points, Shape::Lines] {
        for (seed, each) in [(1, 50), (2, 7), (3, 1)] {
            let (dots, after) = random_set(seed, shape, 50);
            for plain in [false, true] {
                let blocks = set_blocks("Set", &dots, &after[50], plain, each);
                let scene = Scene::parse(file(if plain { 4 } else { 0 }, &blocks)).unwrap();
                assert_eq!(scene.warnings, []);
                let model = scene.models.get("Set");
                assert_eq!(model.geometry.resolutions, [0, 50]);
                for resolution in 0..52 {
                    let set = scene.mesh(model, resolution, &mut Budget::new()).unwrap();
                    assert_same(&set, &after[resolution.min(50) as usize]);
                }
            }
        }
    }
}

#[test]
fn the_block_says_how_its_updates_are_read() {
    let grown = grown(11, 4, 120, false);
    let last = grown.after.last().unwrap();
    let mut written = BTreeSet::new();
    for reading in Reading::all() {
        let kept = Kept {
            plain: false,
            reading,
            each: 50,
        };
        let bytes = mesh_file(&grown, kept);
        let scene = Scene::parse(bytes.clone()).unwrap();
        assert_same(&whole(&scene, "Mesh").unwrap(), last);
        assert_eq!(scene.reading.get(), Some(&reading));
        // And at a resolution that needs only the first block.
        let scene = Scene::parse(bytes.clone()).unwrap();
        let model = scene.models.get("Mesh");
        let mesh = scene.mesh(model, 24, &mut Budget::new()).unwrap();
        assert_same(&mesh, &grown.after[20]);
        assert_eq!(scene.reading.get(), Some(&reading));
        written.insert(bytes);
    }
    // Each reading put other numbers in the file.
    assert_eq!(written.len(), Reading::all().count());
}

#[test]
fn a_short_run_of_updates_is_read_as_the_longest_is() {
    // Of the readings the second is the file's, under which the split position
    // is not in the list round it.
    let kept = Kept {
        plain: false,
        reading: Reading(1),
        each: 50,
    };
    let short = grown(10, 4, 4, true);
    let long = grown(3, 4, 40, true);
    let longest = grown(4, 4, 60, true);
    let blocks = |called, grown| mesh_blocks(called, grown, kept);
    let of = |all: &[Vec<Vec<u8>>]| Scene::parse(file(0, &all.concat())).unwrap();
    let source = short.after.last().unwrap();

    // Alone it comes out even as the standard's words stand, and wrongly: the
    // file says nothing against it.
    let alone = of(&[blocks("Short", &short)]);
    let mesh = whole(&alone, "Short").unwrap();
    assert_eq!((mesh.stopped, mesh.len()), (None, source.elements.len()));
    assert_eq!(alone.reading.get(), Some(&Reading::LITERAL));
    let positions = (0..mesh.len()).map(|at| mesh.corner(at, 2).unwrap().position);
    let stated = source.elements.iter().map(|one| one.corners[2].position);
    assert!(!positions.eq(stated));

    // Beside a longer one it is read as that one is, whichever comes first.
    let both = [blocks("Short", &short), blocks("Long", &long)];
    assert_same(&whole(&of(&both), "Short").unwrap(), source);
    let scene = of(&both);
    assert_same(&whole(&scene, "Long").unwrap(), long.after.last().unwrap());
    assert_same(&whole(&scene, "Short").unwrap(), source);

    // And where the longest of all is broken the next one says.
    let mut torn = blocks("Longest", &longest);
    let last = torn.pop().unwrap();
    torn.push(cut(&last, last.len() / 2));
    let scene = of(&[both.concat(), torn]);
    assert_same(&whole(&scene, "Short").unwrap(), source);
    assert_eq!(scene.reading.get(), Some(&Reading(1)));
}

/// A block with no more than the first bytes of its data.
fn cut(block: &[u8], most: usize) -> Vec<u8> {
    let word = |at: usize| u32::from_le_bytes(block[at..at + 4].try_into().unwrap());
    let data = &block[12..12 + word(4) as usize];
    block_with(word(0), &data[..most.min(data.len())], &[])
}

#[test]
fn a_broken_block_leaves_the_mesh_before_it() {
    let grown = grown(21, 4, 30, false);
    for reading in [Reading::LITERAL, Reading(9)] {
        let kept = Kept {
            plain: false,
            reading,
            each: 10,
        };
        let blocks = mesh_blocks("Mesh", &grown, kept);
        let [_, base, first, second, third] = &blocks[..] else {
            panic!("a declaration, a base and three blocks of updates");
        };
        let of = |blocks: &[&Vec<u8>]| {
            let blocks: Vec<Vec<u8>> = blocks.iter().copied().cloned().collect();
            Scene::parse(file(0, &blocks)).unwrap()
        };
        let declared = &blocks[0];
        let stopped = |scene: Scene<'_>, at: usize| {
            let mut mesh = whole(&scene, "Mesh").unwrap();
            let why = mesh.stopped.take().expect("a reason");
            assert_same(&mesh, &grown.after[at]);
            why
        };
        // Cut anywhere, its last block costs the mesh no more than that block.
        for most in (0..third.len() - 16).step_by(5) {
            let torn = cut(third, most);
            stopped(of(&[declared, base, first, second, &torn]), 20);
        }
        // One missing, the next does not follow.
        let why = stopped(of(&[declared, base, first, third]), 10);
        assert_eq!(why, Refused::Broken);
        // What comes after it is not asked for where the mesh is wanted with no
        // more than stand before it.
        let scene = of(&[declared, base, first, third]);
        let model = scene.models.get("Mesh");
        let mesh = scene.mesh(model, 14, &mut Budget::new()).unwrap();
        assert_same(&mesh, &grown.after[10]);
        // Without its base there is no mesh.
        let scene = of(&[declared, &cut(base, 200), first, second, third]);
        assert_eq!(whole(&scene, "Mesh").err(), Some(Refused::CutOff));
        let scene = of(&[declared, first, second, third]);
        assert_eq!(whole(&scene, "Mesh").err(), Some(Refused::Broken));
    }

    let (dots, after) = random_set(5, Shape::Lines, 20);
    let mut blocks = set_blocks("Set", &dots, &after[20], false, 10);
    let last = blocks.pop().unwrap();
    blocks.push(cut(&last, 40));
    let scene = Scene::parse(file(0, &blocks)).unwrap();
    let mut set = whole(&scene, "Set").unwrap();
    assert_eq!(set.stopped.take(), Some(Refused::CutOff));
    assert_same(&set, &after[10]);
}

#[test]
fn updates_end_where_their_data_does() {
    let grown = grown(2, 4, 12, true);
    let last = grown.after.last().unwrap();
    // How the block ends after its last update, and whether that is an end.
    let ends: [(bool, &[u8], bool); 8] = [
        (false, &[], true),
        // As much as fills up a word.
        (false, &[0; 3], true),
        (false, &[0; 4], false),
        (true, &[], true),
        // Nothing is compressed, so there is nothing to bring out.
        (true, &[0; 4], true),
        (true, &[0; 8], false),
        (true, &[0, 0, 1, 0], false),
        (true, &[7], false),
    ];
    for (plain, after, even) in ends {
        let kept = Kept {
            plain,
            reading: Reading::LITERAL,
            each: 50,
        };
        let mut blocks = mesh_blocks("Mesh", &grown, kept);
        let updates = blocks.pop().unwrap();
        let size = u32::from_le_bytes(updates[4..8].try_into().unwrap()) as usize;
        // The writer ends a block with a nought of four bytes.
        let whole_size = if plain { size - 4 } else { size };
        let data = [&updates[12..12 + whole_size], after].concat();
        blocks.push(block_with(0xFFFF_FF3C, &data, &[]));
        let scene = Scene::parse(file(if plain { 4 } else { 0 }, &blocks)).unwrap();
        let mesh = whole(&scene, "Mesh").unwrap();
        if even {
            assert_same(&mesh, last);
        } else {
            assert_eq!(mesh.stopped, Some(Refused::Broken), "{plain}, {after:?}");
            assert_eq!(mesh.positions.len(), 4);
        }
    }
}

#[test]
fn the_nearest_normals_are_merged_first() {
    // Ten degrees apart, and one square to both.
    let turned = |degrees: f64| {
        let angle = math::to_radians(degrees);
        [math::cos(angle), math::sin(angle), 0.0]
    };
    let three = vec![turned(0.0), [0.0, 0.0, 1.0], turned(10.0)];
    let near = |a: [f64; 3], b: [f64; 3]| dot(minus(a, b), minus(a, b)).sqrt() < 1e-12;
    let merge = |most| merged(three.clone(), most, &mut Budget::new()).unwrap();
    assert_eq!(merge(3), three);
    // The two that are near are one half way between, in the first's place.
    let two = merge(2);
    assert_eq!(two.len(), 2);
    assert!(near(two[0], turned(5.0)) && near(two[1], [0.0, 0.0, 1.0]));
    // That one stands for two, so the last goes a third of the way: thirty
    // degrees up from it.
    let one = merge(1);
    let up = math::cos(math::to_radians(30.0));
    let [x, y, _] = turned(5.0).map(|part| part * up);
    assert!(one.len() == 1 && near(one[0], [x, y, 0.5]), "{one:?}");
    // Where none is wanted there is nothing to be told, and one is left.
    assert_eq!(merge(0), one);

    // As the standard words it, whatever is merged: with directions the same,
    // opposite, square and none at all among them.
    let mut noise = Noise(17);
    for _ in 0..300 {
        let directions: Vec<[f64; 3]> = (0..noise.under(12))
            .map(|_| {
                let whole = [0; 3].map(|_| f64::from(noise.under(3)) - 1.0);
                let part = [0; 3].map(|_| f64::from(noise.under(1000)) / 1000.0);
                unit(if noise.under(2) == 0 { whole } else { part })
            })
            .collect();
        for most in 1..=directions.len() {
            let stated = nearest_merged(directions.clone(), most);
            let found = merged(directions.clone(), most, &mut Budget::new()).unwrap();
            assert_eq!(found.len(), stated.len());
            for (one, other) in found.iter().zip(&stated) {
                assert!(near(*one, *other), "{directions:?} to {most}");
            }
        }
    }
}

/// A triangle, and an update that says it has the most faces there can be, each
/// written as the one before it. After the first few they take next to no room,
/// so what the block holds of them is far past its size.
fn crowded(faces: u32) -> Vec<u8> {
    let declared = Sample {
        parts: vec![Part::default()],
        without_normals: true,
        ..Sample::default()
    };
    let corner = |position| End {
        position,
        normal: 0,
        names: Vec::new(),
    };
    let base = Sample {
        positions: vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        elements: vec![Element {
            part: 0,
            corners: [0, 1, 2].map(corner).to_vec(),
        }],
        ..declared.clone()
    };
    let mut out = Writer::default();
    out.string("Crowd").u32(0).u32(3).u32(4);
    out.under(3, 0);
    for count in ["cDiffuseCount", "cSpecularCount", "cTexCoordCount"] {
        out.adaptive_u16(c(count), 0);
    }
    out.adaptive_u32(c("cFaceCnt"), u32::MAX);
    for _ in 0..faces {
        out.adaptive_u32(c("cShading"), 0);
        out.adaptive_u8(c("cFaceOrnt"), 1);
        out.adaptive_u8(c("cThrdPosType"), 1);
        out.adaptive_u32(c("cLocal3rdPos"), 0);
    }
    let blocks = [
        declaration("Crowd", &declared, 3),
        base_block("Crowd", &base, false),
        block_with(0xFFFF_FF3C, &out.finish(), &[]),
    ];
    file(0, &blocks)
}

#[test]
fn a_mesh_stops_at_its_ceilings() {
    let bytes = crowded(5000);
    let face = size_of::<NewFace>() as u64;
    assert!((bytes.len() as u64) < 5000 * face / 50);
    let scene = Scene::parse(bytes).unwrap();
    let model = scene.models.get("Crowd");
    let within = |bytes, steps| {
        let mut budget = Budget::of(bytes, steps);
        let mesh = scene.mesh(model, u32::MAX, &mut budget);
        // What is refused gives its bytes back.
        let held = mesh.as_ref().map_or(0, Mesh::size);
        assert_eq!(budget.bytes(), bytes - held);
        mesh.map(|mesh| (mesh.len(), mesh.stopped))
    };
    // Too large is too large under any reading, so one is tried and no more.
    assert_eq!(within(200 * face, 2000), Err(Refused::TooLarge));
    assert_eq!(within(1 << 24, 2000), Err(Refused::TooLong));
    // Where there is room for all of it, the block breaks off and the base
    // stands.
    let base = Ok((1, Some(Refused::CutOff)));
    assert_eq!(within(1 << 24, 1 << 24), base);
    // A base that says it has more than there is room for is cut off where its
    // data are, and takes no room before that.
    let positions = block_with(
        0xFFFF_FF3B,
        &crate::write::data(|out| {
            out.string("Mesh").u32(0);
            out.u32(u32::MAX).u32(u32::MAX).u32(0).u32(0).u32(0).u32(0);
            out.floats(&[0.0; 300]);
        }),
        &[],
    );
    let declared = declaration("Mesh", &Sample::default(), 1);
    let scene = Scene::parse(file(0, &[declared, positions])).unwrap();
    let model = scene.models.get("Mesh");
    let cut = |bytes| {
        scene
            .mesh(model, u32::MAX, &mut Budget::of(bytes, 1 << 20))
            .err()
    };
    // The hundred positions there are, and the one that is not.
    assert_eq!(cut(101 * 12), Some(Refused::CutOff));
    assert_eq!(cut(101 * 12 - 1), Some(Refused::TooLarge));

    // What a mesh takes is what is held of it, and not what was held to read it.
    let grown = grown(8, 5, 30, false);
    let kept = Kept {
        plain: false,
        reading: Reading::LITERAL,
        each: 50,
    };
    let scene = Scene::parse(mesh_file(&grown, kept)).unwrap();
    let model = scene.models.get("Mesh");
    let mut budget = Budget::new();
    let mut held = 0;
    for _ in 0..3 {
        held += scene.mesh(model, u32::MAX, &mut budget).unwrap().size();
        assert_eq!(budget.bytes(), MAX_DECODED_BYTES - held);
    }
}

/// Seeds of the `u3d` fuzz target with shapes to decode, by their names as
/// `u3d/tests.rs` has the others.
pub(crate) fn seeds() -> Vec<(&'static str, Vec<u8>)> {
    let mesh = grown(1, 4, 16, false);
    let without_a_base = grown(2, 0, 16, true);
    let kept = |plain, reading| Kept {
        plain,
        reading: Reading(reading),
        each: 8,
    };
    let (points, points_after) = random_set(3, Shape::Points, 12);
    let (lines, lines_after) = random_set(4, Shape::Lines, 12);
    let mut sets = set_blocks("Points", &points, &points_after[12], false, 8);
    sets.extend(set_blocks("Lines", &lines, &lines_after[12], false, 8));
    let mut torn = mesh_blocks("Mesh", &mesh, kept(false, 0));
    let last = torn.pop().unwrap();
    torn.push(cut(&last, 60));
    let mut baseless = mesh_blocks("Mesh", &mesh, kept(false, 0));
    baseless.remove(1);
    vec![
        ("mesh", mesh_file(&mesh, kept(false, 0))),
        ("mesh-not-compressed", mesh_file(&mesh, kept(true, 0))),
        ("mesh-of-another-reading", mesh_file(&mesh, kept(false, 23))),
        (
            "mesh-without-a-base",
            mesh_file(&without_a_base, kept(false, 0)),
        ),
        ("points-and-lines", file(0, &sets)),
        ("short-mesh-block-torn", file(0, &torn)),
        ("short-mesh-of-faces-without-end", crowded(500)),
        ("spoilt-mesh-whose-base-is-missing", file(0, &baseless)),
    ]
}
