//! Files of Universal 3D for the tests of 3D annotations, written field by field
//! from the syntax tables of ECMA-363's clause 9 and not by anything of the
//! reader's.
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
    let mut data = Data::default();
    data.string(name).parents(parents);
    data.string(resource).words(&[3]).block(0xFFFF_FF22)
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

/// 9.8.3 and 9.8.4: a shader and its material, both of this name, which the
/// lights light in this colour, with nothing shining and nothing seen through.
pub fn paint(name: &str, colour: [f32; 3]) -> [Vec<u8>; 2] {
    let mut shader = Data::default();
    // Lit; the alpha test passes, though it is not asked for; laid over by its
    // alpha; in the first pass; and without a texture.
    shader.string(name).words(&[1]).floats(&[0.0]);
    shader.words(&[0x617, 0x606, 1, 0, 0]).string(name);
    let mut material = Data::default();
    // Every one of its six properties counts: ambient, diffuse, specular,
    // emissive, reflectivity and opacity.
    material.string(name).words(&[0x3F]);
    material.floats(&colour).floats(&colour).floats(&[0.0; 6]);
    material.floats(&[0.0, 1.0]);
    [shader.block(0xFFFF_FF53), material.block(0xFFFF_FF54)]
}

/// 9.7.5: what draws each part of a mesh, for a model's node or its resource.
fn shading(name: &str, at: u32, parts: &[&[&str]]) -> Vec<u8> {
    let mut data = Data::default();
    data.string(name).words(&[at, 1, parts.len() as u32]);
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

/// A mesh whose base is all there is of it, with a normal for each face.
pub struct Mesh<'m> {
    pub name: &'m str,
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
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
        let faces = self.faces.len() as u32;

        let mut data = Data::default();
        // A normal at each corner, and neither colours nor textures.
        data.string(self.name).words(&[0, 0, faces, positions]);
        data.words(&[normals, 0, 0, 0, self.parts.len() as u32]);
        for part in 0..self.parts.len() as u32 {
            data.words(&[0, 0, part]);
        }
        // All of it at every resolution, and the three factors of quality.
        data.words(&[positions, positions, 1000, 1000, 1000]);
        // Five steps, three numbers for the normals, and no bone.
        data.floats(&[1.0; 5]).floats(&[0.0, 1.0, 0.0]).words(&[0]);
        let declaration = data.block(0xFFFF_FF31);
        let shading = shading(self.name, 1, self.parts);

        data.string(self.name).words(&[0, faces, positions]);
        data.words(&[normals, 0, 0, 0]);
        for place in self.positions.iter().chain(&self.normals) {
            data.floats(place);
        }
        for (corners, normal, part) in &self.faces {
            data.words(&[*part]);
            for corner in corners {
                data.words(&[*corner, *normal]);
            }
        }
        vec![
            chain(self.name, 1, &[declaration, shading]),
            data.block(0xFFFF_FF3B),
        ]
    }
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
        faces,
        parts,
    }
}
