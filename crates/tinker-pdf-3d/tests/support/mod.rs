//! Files of Universal 3D for the tests of what is drawn of one and of 3D
//! annotations, written field by field from the syntax tables of ECMA-363's
//! clause 9 and not by anything of the reader's.
//!
//! They are in the mode without compression (9.4.1.2), where a number that a
//! table has compressed is written as it is.

#![allow(dead_code)]

/// A matrix as a node has it: its columns one after another, the last of them
/// where the node stands (9.5.1.2.3).
pub type Matrix = [f32; 16];

pub const HERE: Matrix = [
    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
];

/// A move along the three axes.
pub fn moved(by: [f32; 3]) -> Matrix {
    let mut matrix = HERE;
    matrix[12..15].copy_from_slice(&by);
    matrix
}

/// The data of a block.
#[derive(Default)]
struct Data(Vec<u8>);

impl Data {
    fn words(&mut self, words: &[u32]) -> &mut Data {
        for word in words {
            self.0.extend(word.to_le_bytes());
        }
        self
    }

    fn floats(&mut self, floats: &[f32]) -> &mut Data {
        for float in floats {
            self.0.extend(float.to_le_bytes());
        }
        self
    }

    /// 9.2.1.4: how many bytes, and the bytes.
    fn string(&mut self, text: impl AsRef<[u8]>) -> &mut Data {
        let text = text.as_ref();
        self.0.extend((text.len() as u16).to_le_bytes());
        self.0.extend(text);
        self
    }

    /// 9.5.1.2: whom a node hangs from, and how it is laid there.
    fn parents(&mut self, parents: &[(&str, Matrix)]) -> &mut Data {
        self.words(&[parents.len() as u32]);
        for (name, matrix) in parents {
            self.string(name).floats(matrix);
        }
        self
    }

    /// 9.2: the block's kind, the sizes of its data and its metadata, and the
    /// data up to a multiple of four bytes.
    fn block(&mut self, kind: u32) -> Vec<u8> {
        let mut block = Data::default();
        block.words(&[kind, self.0.len() as u32, 0]);
        block.0.append(&mut self.0);
        block.0.resize(block.0.len().next_multiple_of(4), 0);
        block.0
    }
}

/// A file of these blocks (9.4.1).
pub fn file(blocks: &[Vec<u8>]) -> Vec<u8> {
    let header = |size: u32| {
        // The version, no compression, the declarations' size and the file's,
        // and UTF-8.
        let mut data = Data::default();
        data.words(&[0, 4, size, size, 0, 106]).block(0x0044_3355)
    };
    let size = header(0).len() + blocks.iter().map(Vec::len).sum::<usize>();
    let mut file = header(size as u32);
    file.extend(blocks.iter().flatten());
    file
}

/// 9.5.1: a node that only holds others together.
pub fn group(name: impl AsRef<[u8]>, parents: &[(&str, Matrix)]) -> Vec<u8> {
    let mut data = Data::default();
    data.string(name).parents(parents).block(0xFFFF_FF21)
}

/// 9.5.2: a node that shows a model, both sides of its faces.
pub fn model(name: &str, parents: &[(&str, Matrix)], resource: &str) -> Vec<u8> {
    model_from(name, parents, resource, 3)
}

/// The same, of these sides: the front is 1, the back 2, and both together 3.
pub fn model_from(name: &str, parents: &[(&str, Matrix)], resource: &str, sides: u32) -> Vec<u8> {
    let mut data = Data::default();
    data.string(name).parents(parents);
    data.string(resource).words(&[sides]).block(0xFFFF_FF22)
}

/// 9.5.4: a node to see from, sixty degrees wide.
pub fn view(name: &str, parents: &[(&str, Matrix)]) -> Vec<u8> {
    let mut data = Data::default();
    data.string(name).parents(parents);
    // The default resource, three-point perspective, and the two planes.
    data.string("").words(&[0]).floats(&[0.1, 1000.0]);
    // How wide it sees, all of the window, no backdrop and no overlay.
    data.floats(&[60.0, 1.0, 1.0, 0.0, 0.0]).words(&[0, 0]);
    data.block(0xFFFF_FF24)
}

/// 9.5.4 and 9.8.2: the same, with what it is shown in a resource of the same
/// name: a pass of each of these nodes, and fog of a mode, a colour and two
/// distances.
pub fn view_of(
    name: &str,
    parents: &[(&str, Matrix)],
    passes: &[&str],
    fog: (u32, [f32; 4], [f32; 2]),
) -> [Vec<u8>; 2] {
    let mut data = Data::default();
    data.string(name).parents(parents);
    data.string(name).words(&[0]).floats(&[0.1, 1000.0]);
    data.floats(&[60.0, 1.0, 1.0, 0.0, 0.0]).words(&[0, 0]);
    let node = data.block(0xFFFF_FF24);
    data.string(name).words(&[passes.len() as u32]);
    for root in passes {
        data.string(root);
    }
    let (mode, colour, distances) = fog;
    data.words(&[1, mode]).floats(&colour).floats(&distances);
    [node, data.block(0xFFFF_FF52)]
}

/// A light: its node and its resource, both of one name (9.5.3, 9.8.1).
pub struct Light<'l> {
    pub name: &'l str,
    pub parents: Vec<(&'l str, Matrix)>,
    /// Ambient, directional, point or spot, from nought.
    pub kind: u8,
    pub enabled: bool,
    /// Whether it makes highlights.
    pub shines: bool,
    /// Whether a spot's edge is smooth.
    pub smooth: bool,
    pub colour: [f32; 3],
    /// The constant, the linear and the square factor.
    pub weakens: [f32; 3],
    pub angle: f32,
    pub intensity: f32,
}

impl<'l> Light<'l> {
    /// A white one of a kind, somewhere in the world, which nothing weakens and
    /// which makes no highlights.
    pub fn new(name: &'l str, kind: u8, at: Matrix) -> Light<'l> {
        Light {
            name,
            parents: vec![("", at)],
            kind,
            enabled: true,
            shines: false,
            smooth: false,
            colour: [1.0; 3],
            weakens: [1.0, 0.0, 0.0],
            angle: 90.0,
            intensity: 1.0,
        }
    }

    pub fn blocks(&self) -> [Vec<u8>; 2] {
        let mut data = Data::default();
        data.string(self.name).parents(&self.parents);
        let node = data.string(self.name).block(0xFFFF_FF23);
        let flags = [self.enabled, self.shines, self.smooth].map(u32::from);
        data.string(self.name);
        data.words(&[flags[0] | flags[1] << 1 | flags[2] << 2]);
        data.0.push(self.kind);
        // The fourth part of the colour is always one.
        data.floats(&self.colour).floats(&[1.0]);
        data.floats(&self.weakens);
        data.floats(&[self.angle, self.intensity]);
        [node, data.block(0xFFFF_FF51)]
    }
}

/// 9.8.5: a texture of this kind and size, put together from images of these
/// channels, each a file in the format of this number.
pub fn texture(
    name: &str,
    [width, height]: [u32; 2],
    kind: u8,
    images: &[(u8, u8, &[u8])],
) -> Vec<Vec<u8>> {
    let mut data = Data::default();
    data.string(name).words(&[height, width]).0.push(kind);
    data.words(&[images.len() as u32]);
    for (format, channels, bytes) in images {
        // Every one is in the file.
        data.0.extend([*format, *channels, 0, 0]);
        data.words(&[bytes.len() as u32]);
    }
    let mut blocks = vec![data.block(0xFFFF_FF55)];
    for (index, (_, _, bytes)) in (0u32..).zip(images) {
        data.string(name).words(&[index]).0.extend(*bytes);
        blocks.push(data.block(0xFFFF_FF5C));
    }
    blocks
}

/// The same with one image, which is at an address and not in the file.
pub fn texture_at(
    name: &str,
    [width, height]: [u32; 2],
    channels: u8,
    format: u8,
    address: &str,
) -> Vec<Vec<u8>> {
    let mut data = Data::default();
    data.string(name).words(&[height, width]).0.push(channels);
    data.words(&[1]).0.extend([format, channels, 1, 0]);
    data.words(&[1]).string(address);
    vec![data.block(0xFFFF_FF55)]
}

/// An image in a format of the tests' own, which [`Paint`]s are drawn with: how
/// wide and how high it is, how many numbers a pixel has, and all of them from
/// the top.
pub fn plain([width, height]: [u8; 2], each: u8, samples: &[u8]) -> Vec<u8> {
    let mut image = vec![width, height, each];
    image.extend(samples);
    image
}

/// A texture as a shader lays it on (9.8.3.10).
pub struct Layer<'l> {
    /// Which of a mesh's layers of coordinates it goes by.
    pub channel: u32,
    pub texture: &'l str,
    /// Whether its alpha counts.
    pub alpha: bool,
    pub intensity: f32,
    /// Multiply, add, replace or blend, from nought.
    pub blend: u8,
    /// What it is blended by, where that is not its alpha.
    pub constant: Option<f32>,
    /// None, planar, cylindrical, spherical or reflection, from nought.
    pub mode: u8,
    pub matrix: Matrix,
    pub wrap: Matrix,
    /// Whether it goes on past its edges, across and down.
    pub repeated: [bool; 2],
}

impl<'l> Layer<'l> {
    /// One that stands for whatever is under it, by the mesh's first layer of
    /// coordinates.
    pub fn new(texture: &'l str) -> Layer<'l> {
        Layer {
            channel: 0,
            texture,
            alpha: false,
            intensity: 1.0,
            blend: 2,
            constant: None,
            mode: 0,
            matrix: HERE,
            wrap: HERE,
            repeated: [false; 2],
        }
    }
}

/// 9.8.3 and 9.8.4: a shader and its material, both of this name, which the
/// lights light in this colour, with nothing shining and nothing seen through.
pub fn paint(name: &str, colour: [f32; 3]) -> [Vec<u8>; 2] {
    Paint::new(name, colour).blocks()
}

/// A shader and its material, both of one name.
pub struct Paint<'p> {
    pub name: &'p str,
    /// Whether lights light it.
    pub lit: bool,
    /// Whether the colours of a mesh's corners stand for the material's.
    pub by_corner: bool,
    /// The number of a test its alpha has to pass, and what it is held to.
    pub test: Option<(u32, f32)>,
    /// How it goes into the picture: add, multiply, by its alpha, or by what
    /// that leaves of one, from 0x604.
    pub blend: u32,
    /// A bit for each pass it draws in.
    pub passes: u32,
    /// By the channels they go by.
    pub layers: Vec<Layer<'p>>,
    pub ambient: [f32; 3],
    pub diffuse: [f32; 3],
    pub specular: [f32; 3],
    pub emissive: [f32; 3],
    pub reflectivity: f32,
    pub opacity: f32,
}

impl<'p> Paint<'p> {
    /// What the lights light in this colour, with nothing shining and nothing
    /// seen through.
    pub fn new(name: &'p str, colour: [f32; 3]) -> Paint<'p> {
        Paint {
            name,
            lit: true,
            by_corner: false,
            test: None,
            blend: 0x606,
            passes: 1,
            layers: Vec::new(),
            ambient: colour,
            diffuse: colour,
            specular: [0.0; 3],
            emissive: [0.0; 3],
            reflectivity: 0.0,
            opacity: 1.0,
        }
    }

    pub fn blocks(&self) -> [Vec<u8>; 2] {
        let mut shader = Data::default();
        let flags = [self.lit, self.test.is_some(), self.by_corner].map(u32::from);
        let flags = flags[0] | flags[1] << 1 | flags[2] << 2;
        // Where no test is asked for, it is one that nothing passes.
        let (test, reference) = self.test.unwrap_or((0x610, 0.0));
        let channels = self.layers.iter().map(|layer| 1 << layer.channel).sum();
        let alphas = self.layers.iter().filter(|layer| layer.alpha);
        let alphas = alphas.map(|layer| 1 << layer.channel).sum();
        shader
            .string(self.name)
            .words(&[flags])
            .floats(&[reference]);
        shader.words(&[test, self.blend, self.passes, channels, alphas]);
        shader.string(self.name);
        for layer in &self.layers {
            shader.string(layer.texture).floats(&[layer.intensity]);
            shader.0.push(layer.blend);
            shader.0.push(u8::from(layer.constant.is_some()));
            shader.floats(&[layer.constant.unwrap_or(0.0)]);
            shader.0.push(layer.mode);
            shader.floats(&layer.matrix).floats(&layer.wrap);
            let [across, down] = layer.repeated.map(u8::from);
            shader.0.push(across | down << 1);
        }
        let mut material = Data::default();
        // Every one of its six properties counts.
        material.string(self.name).words(&[0x3F]);
        for colour in [self.ambient, self.diffuse, self.specular, self.emissive] {
            material.floats(&colour);
        }
        material.floats(&[self.reflectivity, self.opacity]);
        [shader.block(0xFFFF_FF53), material.block(0xFFFF_FF54)]
    }
}

/// 9.7.5: what draws each part of a mesh (1), of a line set (2) or of a point
/// set (4), for a model's node or its resource.
fn shading(name: &str, at: u32, of: u32, parts: &[&[&str]]) -> Vec<u8> {
    let mut data = Data::default();
    data.string(name).words(&[at, of, parts.len() as u32]);
    for shaders in parts {
        data.words(&[shaders.len() as u32]);
        for shader in *shaders {
            data.string(shader);
        }
    }
    data.block(0xFFFF_FF45)
}

/// 9.4.3: a chain of one name, of nodes (0) or of a model (1).
fn chain(name: &str, of: u32, blocks: &[Vec<u8>]) -> Vec<u8> {
    let mut data = Data::default();
    data.string(name).words(&[of, 0]);
    data.0.resize(data.0.len().next_multiple_of(4), 0);
    data.words(&[blocks.len() as u32]);
    data.0.extend(blocks.iter().flatten());
    data.block(0xFFFF_FF14)
}

/// A mesh whose base is all there is of it.
pub struct Mesh<'m> {
    pub name: &'m str,
    pub positions: Vec<[f32; 3]>,
    /// One for each face, or none at all.
    pub normals: Vec<[f32; 3]>,
    /// Whether they are one for each position in the place of that.
    pub smooth: bool,
    /// The colour the corners at each position have, or nothing where they have
    /// none.
    pub colours: Vec<[f32; 4]>,
    /// The second colour they have, the same way.
    pub highlights: Vec<[f32; 4]>,
    /// For each layer of texture coordinates how many numbers of one count, and
    /// the one that the corners at each position have.
    pub layers: Vec<(u32, Vec<[f32; 4]>)>,
    /// The corners of each face, against the clock from outside it, with the
    /// place of its normal and the part it is of.
    pub faces: Vec<([u32; 3], u32, u32)>,
    /// The shaders of each part.
    pub parts: &'m [&'m [&'m str]],
}

impl Mesh<'_> {
    /// Its declaration, in the chain that says what draws it (9.6.1.1), and its
    /// base (9.6.1.2).
    pub fn blocks(&self) -> Vec<Vec<u8>> {
        let counts = [&self.positions, &self.normals].map(|list| list.len() as u32);
        let [positions, normals] = counts;
        let lists = [&self.colours, &self.highlights];
        let [colours, highlights] = lists.map(|list| list.len() as u32);
        let coloured = u32::from(colours > 0) | u32::from(highlights > 0) << 1;
        let coordinates = self.layers.iter().map(|(_, own)| own.len() as u32);
        let coordinates = coordinates.sum();
        let faces = self.faces.len() as u32;
        let counts = [normals, colours, highlights, coordinates];

        let mut data = Data::default();
        // Whether its corners do without normals.
        let bare = u32::from(normals == 0);
        data.string(self.name);
        data.words(&[0, bare, faces, positions]);
        data.words(&counts).words(&[self.parts.len() as u32]);
        for part in 0..self.parts.len() as u32 {
            data.words(&[coloured, self.layers.len() as u32]);
            for (numbers, _) in &self.layers {
                data.words(&[*numbers]);
            }
            data.words(&[part]);
        }
        // All of it at every resolution, and the three factors of quality.
        data.words(&[positions, positions, 1000, 1000, 1000]);
        // Five steps, three numbers for the normals, and no bone.
        data.floats(&[1.0; 5]).floats(&[0.0, 1.0, 0.0]).words(&[0]);
        let declaration = data.block(0xFFFF_FF31);
        let shading = shading(self.name, 1, 1, self.parts);

        data.string(self.name).words(&[0, faces, positions]);
        data.words(&counts);
        for place in self.positions.iter().chain(&self.normals) {
            data.floats(place);
        }
        let layers = self.layers.iter().map(|(_, own)| own);
        for four in lists.into_iter().chain(layers).flatten() {
            data.floats(four);
        }
        for (corners, normal, part) in &self.faces {
            data.words(&[*part]);
            for corner in corners {
                data.words(&[*corner]);
                if normals > 0 {
                    data.words(&[if self.smooth { *corner } else { *normal }]);
                }
                for list in lists.iter().filter(|list| !list.is_empty()) {
                    // By the position it is at, as whatever a corner has here.
                    debug_assert_eq!(list.len(), self.positions.len());
                    data.words(&[*corner]);
                }
                let mut first = 0;
                for (_, own) in &self.layers {
                    data.words(&[first + corner]);
                    first += own.len() as u32;
                }
            }
        }
        vec![
            chain(self.name, 1, &[declaration, shading]),
            data.block(0xFFFF_FF3B),
        ]
    }
}

/// How far apart the places are that a set's positions may lie at.
const STEP: f32 = 1.0 / 1024.0;

/// A line set, or a point set where it has no lines, all of it of one part and
/// without normals.
pub struct Set<'m> {
    pub name: &'m str,
    /// Each a whole number of 1024ths along every axis.
    pub positions: Vec<[f32; 3]>,
    /// The ends of each line, the second of them the later position.
    pub lines: Vec<[u32; 2]>,
    pub shader: &'m str,
}

impl Set<'_> {
    /// Its declaration, in the chain that says what draws it (9.6.2.1, 9.6.3.1),
    /// and its positions one after another (9.6.2.2, 9.6.3.2).
    pub fn blocks(&self) -> Vec<Vec<u8>> {
        let positions = self.positions.len() as u32;
        let lines = self.lines.len() as u32;
        // The last of a kind's blocks is its continuation.
        let [of, kinds, count] = if lines == 0 {
            [[4, 0], [0xFFFF_FF36, 0xFFFF_FF3E], [positions, 0]]
        } else {
            [[2, 0], [0xFFFF_FF37, 0xFFFF_FF3F], [lines, 0]]
        };

        let mut data = Data::default();
        // Nothing but positions, for a part of neither colours nor textures.
        data.string(self.name).words(&[0, 0, count[0], positions]);
        data.words(&[0, 0, 0, 0, 1]).words(&[0, 0, 0]);
        // The three factors of quality, the five steps, three numbers of no
        // meaning, and no bone.
        data.words(&[1000; 3]).floats(&[STEP, 1.0, 1.0, 1.0, 1.0]);
        let declaration = data.words(&[0; 4]).block(kinds[0]);
        let shading = shading(self.name, 1, of[0], &[&[self.shader]]);

        data.string(self.name).words(&[0, 0, positions]);
        for (new, at) in (0u32..).zip(&self.positions) {
            // It is told from the first position, which is told from nought: the
            // signs, a bit each, and how many steps.
            let from = if new == 0 {
                [0.0; 3]
            } else {
                self.positions[0]
            };
            let by = [0, 1, 2].map(|axis: usize| ((at[axis] - from[axis]) / STEP) as i32);
            let signs = (0..3).map(|axis| u8::from(by[axis] < 0) << axis).sum();
            data.words(&[0]).0.push(signs);
            data.words(&by.map(i32::unsigned_abs));
            // No normal, and each line or point of part nought with the normal
            // that would be the first at each end.
            data.words(&[0]);
            if lines == 0 {
                data.words(&[1, 0, 0]);
                continue;
            }
            let own = self.lines.iter().filter(|line| line[1] == new);
            data.words(&[own.clone().count() as u32]);
            for [first, _] in own {
                data.words(&[0, *first, 0, 0]);
            }
        }
        vec![
            chain(self.name, 1, &[declaration, shading]),
            data.block(kinds[1]),
        ]
    }
}

/// One face in the plane of the first two axes, which faces along the third. It
/// has all of a square there, `side` long round the middle of its space: it is
/// twice as wide and as high, from the corner where both are least.
pub fn sheet<'m>(name: &'m str, side: f32, parts: &'m [&'m [&'m str]]) -> Mesh<'m> {
    let half = side / 2.0;
    let mut mesh = cube(name, side, parts);
    mesh.positions = [[-1.0, -1.0], [3.0, -1.0], [-1.0, 3.0]]
        .map(|[x, y]| [x * half, y * half, 0.0])
        .to_vec();
    mesh.normals = vec![[0.0, 0.0, 1.0]];
    mesh.faces = vec![([0, 1, 2], 0, 0)];
    mesh
}

/// A cube `side` long round the middle of its space: eight positions, six
/// normals and twelve faces, all of one part.
pub fn cube<'m>(name: &'m str, side: f32, parts: &'m [&'m [&'m str]]) -> Mesh<'m> {
    let half = side / 2.0;
    let at = |bit: u32, corner: u32| if corner >> bit & 1 == 1 { half } else { -half };
    let mut faces = Vec::new();
    let mut normals = Vec::new();
    for axis in 0..3 {
        // The two axes that come after this one, so that the three of them go
        // round by the right hand.
        let [u, v] = [(axis + 1) % 3, (axis + 2) % 3].map(|axis| 1u32 << axis);
        for (side, sign) in [(0, -1.0), (1u32 << axis, 1.0)] {
            let normal = normals.len() as u32;
            let mut out = [0.0; 3];
            out[axis] = sign;
            normals.push(out);
            let round = [side, side | u, side | u | v, side | v];
            let round = if side == 0 {
                [round[0], round[3], round[2], round[1]]
            } else {
                round
            };
            faces.push(([round[0], round[1], round[2]], normal, 0));
            faces.push(([round[0], round[2], round[3]], normal, 0));
        }
    }
    Mesh {
        name,
        positions: (0..8).map(|c| [at(0, c), at(1, c), at(2, c)]).collect(),
        normals,
        smooth: false,
        colours: Vec::new(),
        highlights: Vec::new(),
        layers: Vec::new(),
        faces,
        parts,
    }
}
