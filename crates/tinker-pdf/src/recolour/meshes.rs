//! The colours that a mesh has at its vertices, in another device space (8.7.4.5.5 to
//! 8.7.4.5.8).
//!
//! Between them a colour goes evenly in the space of the mesh, and it does in the one asked
//! for: where that is another colour in between, by more than is let, the triangle or the
//! patch is divided, and has the right one at each vertex that makes. A mesh that needs none
//! keeps its geometry to the bit.

use std::collections::HashMap;

use tinker_pdf_color::ColorSpace;
use tinker_pdf_render::mesh::{
    read_mesh, Mesh, MAX_MESH_PATCHES, MAX_MESH_TRIANGLES, MAX_MESH_VERTICES,
};
use tinker_pdf_render::MeshParams;

use super::functions::{between, Way, Work, A_LEVEL, TOLERANCE};
use super::WhyLeft;

/// How far a colour halfway along an edge may be off. Within a triangle one is off by no more
/// than four thirds of that, where colours go as the product of two that go evenly.
const ON_AN_EDGE: f64 = 0.75 * TOLERANCE;

/// How many times in a row a piece is divided at most, and into how many triangles a mesh is:
/// each has vertices of its own as it is written.
const MOST_TIMES: u32 = 24;
const MOST_TRIANGLES: usize = {
    let most = MAX_MESH_VERTICES / 3;
    if most < MAX_MESH_TRIANGLES {
        most
    } else {
        MAX_MESH_TRIANGLES
    }
};

/// Where along an edge it is looked at, and where in a triangle: how much of each corner there
/// is.
const LOOKS: [f64; 5] = [0.08, 0.28, 0.5, 0.72, 0.92];
const WITHIN: [[f64; 3]; 4] = [
    [1.0 / 3.0; 3],
    [2.0 / 3.0, 1.0 / 6.0, 1.0 / 6.0],
    [1.0 / 6.0, 2.0 / 3.0, 1.0 / 6.0],
    [1.0 / 6.0, 1.0 / 6.0, 2.0 / 3.0],
];

/// How often a colour is reckoned for a triangle, and for a patch.
const OF_A_TRIANGLE: usize = 3 * LOOKS.len() + WITHIN.len();
const OF_A_PATCH: usize = 25 + 4 * LOOKS.len();

/// A mesh in the space asked for.
pub(super) struct Converted {
    /// How it is packed.
    pub(super) params: MeshParams,
    pub(super) data: Vec<u8>,
    /// How far a colour of it is off at most, in levels of 255.
    pub(super) off: f64,
}

/// The mesh that `data` is, packed as `params` has it, whose vertices state colours.
pub(super) fn converted(
    way: &Way<'_>,
    params: &MeshParams,
    data: &[u8],
    work: &Work,
) -> Result<Converted, WhyLeft> {
    let read = |params: &MeshParams, data: &[u8], space: &ColorSpace| {
        read_mesh(params, data, space.clone(), None).filter(|mesh| !mesh.is_empty())
    };
    let mesh = read(params, data, way.from).ok_or(WhyLeft::Unread)?;
    let looks = OF_A_PATCH * mesh.patches.len() + mesh.positions.len();
    work.takes(looks, way.from.components())?;
    let mut triangles = Triangles::of(way, &mesh);
    let mut patches = Patches::of(way, &mesh);
    let (halved, off) = triangles.looked_at(work)?;
    if halved.is_empty() && patches.off() <= TOLERANCE {
        let (params, data) = restated(way, params, data);
        // What the last vertices are short of is not there any more.
        let again = read(&params, &data, &way.to.space());
        let is_whole = again.is_some_and(|again| {
            again.positions == mesh.positions
                && again.triangles == mesh.triangles
                && again.patches.len() == mesh.patches.len()
        });
        if is_whole {
            let off = off.max(patches.off());
            return Ok(Converted { params, data, off });
        }
    }
    let off = triangles.divided(halved, off, work)?;
    let off = off.max(patches.divided(work)?);
    let (params, data) = packed(way, &triangles, &patches).ok_or(WhyLeft::Unread)?;
    Ok(Converted { params, data, off })
}

/// The `at`th colour of `values`, of `components` each: what is not there is none.
fn colour_at(values: &[f64], at: usize, components: usize) -> Vec<f64> {
    let first = at.saturating_mul(components);
    let value = |component| values.get(first.saturating_add(component));
    (0..components)
        .map(|component| value(component).copied().unwrap_or(0.0))
        .collect()
}

/// How far off what is between two colours is at most, where it goes evenly from what one comes
/// to, to what the other does.
fn along(way: &Way<'_>, ends: [&[f64]; 2], made: [&[f64]; 2]) -> f64 {
    if ends[0] == ends[1] {
        return 0.0;
    }
    let far = LOOKS.map(|far| {
        let wanted = between(ends[0], ends[1], far);
        way.apart(&wanted, &between(made[0], made[1], far))
    });
    far.into_iter().fold(0.0, f64::max)
}

/// The corner of a triangle: its colour as the mesh states it, and what that comes to.
struct Corner {
    at: (f64, f64),
    colour: Vec<f64>,
    made: Vec<f64>,
}

/// Two corners by their places among all, the lower first.
type Edge = [u32; 2];

/// Triangles by the corners that they share, so that one is halved along an edge where the one on
/// its other side is.
struct Triangles<'w> {
    way: &'w Way<'w>,
    corners: Vec<Corner>,
    /// Each by its corners, with how far off what is within it is once that was looked at.
    pieces: Vec<([u32; 3], Option<f64>)>,
    /// How far off the edges are that were looked at.
    edges: HashMap<Edge, f64>,
}

fn edges_of([a, b, c]: [u32; 3]) -> [Edge; 3] {
    [[a, b], [b, c], [c, a]].map(|[one, other]| [one.min(other), one.max(other)])
}

impl<'w> Triangles<'w> {
    fn of(way: &'w Way<'w>, mesh: &Mesh) -> Triangles<'w> {
        let mut triangles = Triangles {
            way,
            corners: Vec::new(),
            pieces: Vec::with_capacity(mesh.triangles.len()),
            edges: HashMap::new(),
        };
        // One corner for all that are in one place and of one colour.
        let mut known: HashMap<Vec<u64>, u32> = HashMap::new();
        let mut own = Vec::with_capacity(mesh.positions.len());
        for (at, place) in mesh.positions.iter().enumerate() {
            let colour = colour_at(&mesh.values, at, mesh.components);
            let values = [place.0, place.1].into_iter().chain(colour.iter().copied());
            let one = known.entry(values.map(f64::to_bits).collect());
            own.push(*one.or_insert_with(|| triangles.corner(*place, colour)));
        }
        for triangle in &mesh.triangles {
            let corner = |at: u32| own.get(at as usize).copied();
            if let [Some(a), Some(b), Some(c)] = triangle.map(corner) {
                triangles.pieces.push(([a, b, c], None));
            }
        }
        triangles
    }

    /// Puts another corner to the others, and says which it is.
    fn corner(&mut self, at: (f64, f64), colour: Vec<f64>) -> u32 {
        let made = self.way.colour(&colour);
        self.corners.push(Corner { at, colour, made });
        (self.corners.len() - 1) as u32
    }

    /// How far off `edge` is.
    fn along(&mut self, edge: Edge) -> f64 {
        if let Some(far) = self.edges.get(&edge) {
            return *far;
        }
        let far = match edge.map(|at| self.corners.get(at as usize)) {
            [Some(one), Some(other)] => along(
                self.way,
                [&one.colour, &other.colour],
                [&one.made, &other.made],
            ),
            _ => 0.0,
        };
        self.edges.insert(edge, far);
        far
    }

    /// How far off what is within a triangle is.
    fn within(&self, corners: [u32; 3]) -> f64 {
        let [Some(a), Some(b), Some(c)] = corners.map(|at| self.corners.get(at as usize)) else {
            return 0.0;
        };
        let far = WITHIN.map(|of_each| {
            let wanted = mixed([&a.colour, &b.colour, &c.colour], of_each);
            let found = mixed([&a.made, &b.made, &c.made], of_each);
            self.way.apart(&wanted, &found)
        });
        far.into_iter().fold(0.0, f64::max)
    }

    /// How far the colours at the ends of `edge` are from each other as the mesh states them.
    fn length(&self, edge: Edge) -> f64 {
        let [Some(one), Some(other)] = edge.map(|at| self.corners.get(at as usize)) else {
            return 0.0;
        };
        let values = one.colour.iter().zip(&other.colour);
        values
            .map(|(one, other)| (one - other) * (one - other))
            .sum()
    }

    /// The edges that are to be halved, and how far off anything is at most: each edge that is
    /// off, and the longest of a triangle that is so within, whose sides may each be near for
    /// the channels that are off one way being off the other.
    fn looked_at(&mut self, work: &Work) -> Result<(Vec<Edge>, f64), WhyLeft> {
        let new = self.pieces.iter().filter(|(_, within)| within.is_none());
        work.takes(OF_A_TRIANGLE * new.count(), self.way.from.components())?;
        let (mut halved, mut off) = (Vec::new(), 0.0f64);
        let mut pieces = std::mem::take(&mut self.pieces);
        for (corners, within) in &mut pieces {
            let edges = edges_of(*corners);
            let far = edges.map(|edge| self.along(edge));
            let within = *within.get_or_insert_with(|| self.within(*corners));
            off = far.into_iter().fold(off.max(within), f64::max);
            let each = edges.into_iter().zip(far);
            halved.extend(
                each.filter(|(_, far)| *far > ON_AN_EDGE)
                    .map(|(edge, _)| edge),
            );
            if within > TOLERANCE {
                let longer =
                    |one: &Edge, other: &Edge| self.length(*one).total_cmp(&self.length(*other));
                halved.extend(edges.into_iter().max_by(longer));
            }
        }
        self.pieces = pieces;
        Ok((halved, off))
    }

    /// Halves the edges of `halved`, where anything is `off` by so much at most, and what is to
    /// be then, until nothing is; and says how far off it is after that.
    fn divided(
        &mut self,
        mut halved: Vec<Edge>,
        mut off: f64,
        work: &Work,
    ) -> Result<f64, WhyLeft> {
        for _ in 0..MOST_TIMES {
            if halved.is_empty() || !self.halve(&halved) {
                break;
            }
            (halved, off) = self.looked_at(work)?;
        }
        let is_near = halved.is_empty() || off <= A_LEVEL;
        is_near.then_some(off).ok_or(WhyLeft::TooLarge)
    }

    /// Halves each edge of `halved` in all the triangles that have it; false where that makes
    /// too many of them.
    fn halve(&mut self, halved: &[Edge]) -> bool {
        let mut middles: HashMap<Edge, u32> = HashMap::new();
        for edge in halved {
            let [Some(one), Some(other)] = edge.map(|at| self.corners.get(at as usize)) else {
                continue;
            };
            if middles.contains_key(edge) {
                continue;
            }
            let colour = between(&one.colour, &other.colour, 0.5);
            let middle = self.corner(halfway(one.at, other.at), colour);
            middles.insert(*edge, middle);
        }
        let middles_of = |corners| edges_of(corners).map(|edge| middles.get(&edge).copied());
        let more = self
            .pieces
            .iter()
            .flat_map(|(corners, _)| middles_of(*corners));
        if self.pieces.len() + more.flatten().count() > MOST_TRIANGLES {
            return false;
        }
        for (corners, within) in std::mem::take(&mut self.pieces) {
            let [a, b, c] = corners;
            let pieces: &[[u32; 3]] = match middles_of(corners) {
                [None, None, None] => {
                    self.pieces.push((corners, within));
                    continue;
                }
                [Some(ab), None, None] => &[[a, ab, c], [ab, b, c]],
                [None, Some(bc), None] => &[[b, bc, a], [bc, c, a]],
                [None, None, Some(ca)] => &[[c, ca, b], [ca, a, b]],
                [Some(ab), Some(bc), None] => &[[ab, b, bc], [a, ab, bc], [a, bc, c]],
                [None, Some(bc), Some(ca)] => &[[bc, c, ca], [b, bc, ca], [b, ca, a]],
                [Some(ab), None, Some(ca)] => &[[ca, a, ab], [c, ca, ab], [c, ab, b]],
                [Some(ab), Some(bc), Some(ca)] => {
                    &[[a, ab, ca], [ab, b, bc], [bc, c, ca], [ab, bc, ca]]
                }
            };
            self.pieces
                .extend(pieces.iter().map(|corners| (*corners, None)));
        }
        true
    }
}

/// The control points of a patch, by `u` and then by `v` (8.7.4.5.8), and the colours of its
/// corners at `(0, 0)`, `(0, 1)`, `(1, 1)` and `(1, 0)`.
type Net = [[(f64, f64); 4]; 4];
type Four = [Vec<f64>; 4];

struct Patches<'w> {
    way: &'w Way<'w>,
    pieces: Vec<(Net, Four)>,
}

impl<'w> Patches<'w> {
    fn of(way: &'w Way<'w>, mesh: &Mesh) -> Patches<'w> {
        let patches = mesh.patches.iter().map(|patch| {
            let corner = |at| colour_at(&patch.corners, at, mesh.components);
            (patch.points, [0, 1, 2, 3].map(corner))
        });
        Patches {
            way,
            pieces: patches.collect(),
        }
    }

    /// How far off any is at most.
    fn off(&self) -> f64 {
        let far = self
            .pieces
            .iter()
            .map(|(_, colours)| self.across(colours).0);
        far.fold(0.0, f64::max)
    }

    /// Halves each that is off until it is not, and says how far off any is after that.
    fn divided(&mut self, work: &Work) -> Result<f64, WhyLeft> {
        let mut off = 0.0f64;
        // The next of them is the last.
        let whole = std::mem::take(&mut self.pieces).into_iter().rev();
        let mut left: Vec<((Net, Four), u32)> = whole.map(|patch| (patch, 0)).collect();
        while let Some((patch, times)) = left.pop() {
            work.takes(OF_A_PATCH, self.way.from.components())?;
            let (far, along_u, along_v) = self.across(&patch.1);
            if far <= TOLERANCE || times == MOST_TIMES {
                if self.pieces.len() >= MAX_MESH_PATCHES || far > A_LEVEL {
                    return Err(WhyLeft::TooLarge);
                }
                off = off.max(far);
                self.pieces.push(patch);
                continue;
            }
            // Off in the middle alone it is so in both.
            let is_even = along_u.max(along_v) <= TOLERANCE;
            let is_off = |along: f64| is_even || along > TOLERANCE / 2.0;
            let mut pieces = vec![patch];
            if is_off(along_u) {
                pieces = pieces.iter().flat_map(halved_in_u).collect();
            }
            if is_off(along_v) {
                pieces = pieces.iter().flat_map(halved_in_v).collect();
            }
            left.extend(pieces.into_iter().rev().map(|patch| (patch, times + 1)));
        }
        Ok(off)
    }

    /// How far off a patch of these corners is at most, and how far of that along the edges by
    /// `u` and by `v`.
    fn across(&self, colours: &Four) -> (f64, f64, f64) {
        let made = colours.each_ref().map(|colour| self.way.colour(colour));
        let mut far: f64 = 0.0;
        for u in [0.0, 0.25, 0.5, 0.75, 1.0] {
            for v in [0.0, 0.25, 0.5, 0.75, 1.0] {
                let at = |[c1, c2, c3, c4]: [&[f64]; 4]| {
                    between(&between(c1, c2, v), &between(c4, c3, v), u)
                };
                let wanted = at(colours.each_ref().map(|colour| &colour[..]));
                let found = at(made.each_ref().map(|colour| &colour[..]));
                far = far.max(self.way.apart(&wanted, &found));
            }
        }
        let [c1, c2, c3, c4] = colours;
        let [m1, m2, m3, m4] = &made;
        let along = |ends: [&[f64]; 2], made: [&[f64]; 2]| along(self.way, ends, made);
        let along_u = along([c1, c4], [m1, m4]).max(along([c2, c3], [m2, m3]));
        let along_v = along([c1, c2], [m1, m2]).max(along([c4, c3], [m4, m3]));
        (far.max(along_u).max(along_v), along_u, along_v)
    }
}

/// The pieces as a stream has them, each by itself: triangles as a mesh of type 4, and patches
/// as one of type 7. `None` where one of their points is nowhere.
fn packed(
    way: &Way<'_>,
    triangles: &Triangles<'_>,
    patches: &Patches<'_>,
) -> Option<(MeshParams, Vec<u8>)> {
    let corners = triangles.pieces.iter().flat_map(|(corners, _)| corners);
    let corners = corners.filter_map(|at| triangles.corners.get(*at as usize));
    let nets = patches.pieces.iter().map(|(net, _)| net);
    let points = nets.flat_map(|net| net.iter().flatten()).copied();
    let points = corners.clone().map(|corner| corner.at).chain(points);
    let start = (f64::INFINITY, f64::NEG_INFINITY);
    let holds = |(low, high): (f64, f64), value: f64| (low.min(value), high.max(value));
    let (across, up) = points.fold((start, start), |(across, up), (x, y)| {
        (holds(across, x), holds(up, y))
    });
    let ends = [across.0, across.1, up.0, up.1];
    if !ends.iter().all(|end| end.is_finite()) {
        return None;
    }
    let mut decode = vec![across, up];
    decode.resize(2 + way.to.components(), (0.0, 1.0));
    let params = MeshParams {
        kind: if patches.pieces.is_empty() { 4 } else { 7 },
        bits_per_coordinate: 32,
        bits_per_component: 16,
        bits_per_flag: 8,
        decode,
        vertices_per_row: 0,
        components: way.to.components(),
    };
    let mut out = Packed::default();
    let place = |out: &mut Packed, (x, y): (f64, f64)| {
        for (value, (low, high)) in [(x, across), (y, up)] {
            let far = if high > low {
                (value - low) / (high - low)
            } else {
                0.0
            };
            let most = f64::from(u32::MAX);
            out.write((far * most).round().clamp(0.0, most) as u64, 32);
        }
    };
    for corner in corners {
        out.write(0, 8);
        place(&mut out, corner.at);
        out.colour(&corner.made);
    }
    for (net, colours) in &patches.pieces {
        out.write(0, 8);
        for (u, v) in SPIRAL {
            place(&mut out, net[u][v]);
        }
        for colour in colours {
            out.colour(&way.colour(colour));
        }
    }
    Some((params, out.data))
}

/// The control points of a patch in the order that a stream has them in (8.7.4.5.8).
const SPIRAL: [(usize, usize); 16] = [
    (0, 0),
    (0, 1),
    (0, 2),
    (0, 3),
    (1, 3),
    (2, 3),
    (3, 3),
    (3, 2),
    (3, 1),
    (3, 0),
    (2, 0),
    (1, 0),
    (1, 1),
    (1, 2),
    (2, 2),
    (2, 1),
];

/// As much of each of three colours as `of_each` has it.
fn mixed(colours: [&[f64]; 3], of_each: [f64; 3]) -> Vec<f64> {
    let [a, b, c] = colours;
    let values = a.iter().zip(b).zip(c);
    values
        .map(|((a, b), c)| of_each[0] * a + of_each[1] * b + of_each[2] * c)
        .collect()
}

fn halfway(one: (f64, f64), other: (f64, f64)) -> (f64, f64) {
    ((one.0 + other.0) / 2.0, (one.1 + other.1) / 2.0)
}

/// The control points of either half of a curve (de Casteljau).
fn halves([a, b, c, d]: [(f64, f64); 4]) -> [[(f64, f64); 4]; 2] {
    let [ab, bc, cd] = [halfway(a, b), halfway(b, c), halfway(c, d)];
    let [abc, bcd] = [halfway(ab, bc), halfway(bc, cd)];
    let middle = halfway(abc, bcd);
    [[a, ab, abc, middle], [middle, bcd, cd, d]]
}

/// `net` with its `u` for its `v`.
fn turned(net: &Net) -> Net {
    [0, 1, 2, 3].map(|v| [0, 1, 2, 3].map(|u| net[u][v]))
}

fn halved_in_v((net, [c1, c2, c3, c4]): &(Net, Four)) -> [(Net, Four); 2] {
    let rows = net.map(halves);
    let [before, after] = [0, 1].map(|half| rows.map(|row| row[half]));
    let [low, high] = [between(c1, c2, 0.5), between(c4, c3, 0.5)];
    [
        (before, [c1.clone(), low.clone(), high.clone(), c4.clone()]),
        (after, [low, c2.clone(), c3.clone(), high]),
    ]
}

fn halved_in_u((net, [c1, c2, c3, c4]): &(Net, Four)) -> [(Net, Four); 2] {
    let rows = turned(net).map(halves);
    let [before, after] = [0, 1].map(|half| turned(&rows.map(|row| row[half])));
    let [low, high] = [between(c1, c4, 0.5), between(c2, c3, 0.5)];
    [
        (before, [c1.clone(), c2.clone(), high.clone(), low.clone()]),
        (after, [low, high, c3.clone(), c4.clone()]),
    ]
}

/// The mesh with every colour restated and all else as it was.
fn restated(way: &Way<'_>, params: &MeshParams, data: &[u8]) -> (MeshParams, Vec<u8>) {
    let mut decode = params.decode.clone();
    decode.truncate(2);
    decode.resize(2 + way.to.components(), (0.0, 1.0));
    let restated = MeshParams {
        bits_per_component: 16,
        decode,
        components: way.to.components(),
        ..params.clone()
    };
    let mut from = Unpacked { data, at: 0 };
    let mut to = Packed::default();
    while records(way, params, &mut from, &mut to).is_some() {}
    (restated, to.data)
}

/// The next vertex, or the next patch, of a mesh; `None` where there is no more.
fn records(
    way: &Way<'_>,
    params: &MeshParams,
    from: &mut Unpacked<'_>,
    to: &mut Packed,
) -> Option<()> {
    let mut record = Vec::new();
    let mut keeps = |from: &mut Unpacked<'_>, bits: u32| {
        let value = from.read(bits)?;
        record.push((value, bits));
        Some(value)
    };
    let (points, colours) = match params.kind {
        5 => (1, 1),
        4 => {
            keeps(from, params.bits_per_flag)?;
            (1, 1)
        }
        _ => {
            let is_continued = keeps(from, params.bits_per_flag)? != 0;
            let points = if params.kind == 7 { 16 } else { 12 };
            match is_continued {
                true => (points - 4, 2),
                false => (points, 4),
            }
        }
    };
    for _ in 0..2 * points {
        keeps(from, params.bits_per_coordinate)?;
    }
    let mut stated = Vec::with_capacity(colours);
    for _ in 0..colours {
        let mut colour = Vec::with_capacity(params.components);
        for (low, high) in params.decode.iter().skip(2).take(params.components) {
            let bits = params.bits_per_component;
            let most = ((1u64 << bits) - 1) as f64;
            colour.push(low + from.read(bits)? as f64 * (high - low) / most);
        }
        stated.push(way.colour(&colour));
    }
    for (value, bits) in record {
        to.write(value, bits);
    }
    for colour in stated {
        to.colour(&colour);
    }
    // A lattice has no space between its vertices.
    if params.kind != 5 {
        from.align();
        to.align();
    }
    Some(())
}

/// The bits of a stream, from the highest of its first byte.
struct Unpacked<'d> {
    data: &'d [u8],
    at: usize,
}

impl Unpacked<'_> {
    fn read(&mut self, bits: u32) -> Option<u64> {
        let end = self.at.checked_add(bits as usize)?;
        if end > self.data.len().saturating_mul(8) {
            return None;
        }
        let mut value = 0;
        for at in self.at..end {
            let byte = self.data.get(at / 8)?;
            value = value << 1 | u64::from(byte >> (7 - at % 8) & 1);
        }
        self.at = end;
        Some(value)
    }

    fn align(&mut self) {
        self.at = self.at.next_multiple_of(8);
    }
}

/// The same as they are written.
#[derive(Default)]
struct Packed {
    data: Vec<u8>,
    /// How many bits the last byte has.
    taken: u32,
}

impl Packed {
    fn write(&mut self, value: u64, bits: u32) {
        for bit in (0..bits).rev() {
            if self.taken % 8 == 0 {
                self.data.push(0);
                self.taken = 0;
            }
            if let Some(byte) = self.data.last_mut() {
                *byte |= ((value >> bit & 1) as u8) << (7 - self.taken);
            }
            self.taken += 1;
        }
    }

    /// Writes `colour` at sixteen bits a component.
    fn colour(&mut self, colour: &[f64]) {
        for value in colour {
            let value = (value.clamp(0.0, 1.0) * 65_535.0).round();
            self.write(value as u64, 16);
        }
    }

    fn align(&mut self) {
        self.taken = 0;
    }
}
