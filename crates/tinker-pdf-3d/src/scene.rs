//! What a file of 3D artwork holds, whichever format it came in.
//!
//! Everything a scene holds is found by name in one list for each kind
//! (ECMA-363 8.2). A name no list holds stands for the default of its kind
//! (8.3 to 8.5), so what names it is drawn as the standard says and the scene
//! says that the name was missing.

use std::borrow::{Borrow, Cow};
use std::collections::BTreeMap;
use std::fmt;
use std::ops::Range;
use std::sync::{Arc, OnceLock};

use crate::clod::Reading;
use crate::texture::ImageDecoder;

/// The most places the nodes of one scene are listed at.
///
/// A node stands once for each way to it from the world, and a scene of a few
/// dozen nodes can have more ways through it than there is time to follow. Past
/// the cap [`Scene::instances`] stops and says that it did.
///
/// | | Places |
/// | --- | --- |
/// | The most any fixture in this repository spends: the one built to pass it | 262 144 |
/// | A 200-page comic archive | 0 |
/// | A dense fixed document | 0 |
/// | A 300-page reflowable book | 0 |
/// | **This cap** | **262 144** |
///
/// The three zeros are facts about those formats: none of them holds 3D
/// artwork.
pub const MAX_INSTANCES: usize = 1 << 18;

/// A name, or another string, of a file of 3D artwork.
///
/// ECMA-363 has its strings in UTF-8 (9.4.1.5) and not every writer does, so a
/// name is the bytes the file has.
#[derive(Clone, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Name(Box<[u8]>);

impl Name {
    /// The name of these bytes.
    #[must_use]
    pub fn from_bytes(bytes: Vec<u8>) -> Name {
        Name::from(bytes)
    }

    /// The bytes of the name, as the file has them.
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    /// Whether the name is empty, which names the default of its kind and,
    /// among nodes, the world.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The name as text, with whatever is not UTF-8 in it replaced.
    pub fn text(&self) -> Cow<'_, str> {
        String::from_utf8_lossy(&self.0)
    }
}

impl From<Vec<u8>> for Name {
    fn from(bytes: Vec<u8>) -> Name {
        Name(bytes.into_boxed_slice())
    }
}

impl From<&[u8]> for Name {
    fn from(bytes: &[u8]) -> Name {
        Name(bytes.into())
    }
}

impl From<&str> for Name {
    fn from(text: &str) -> Name {
        Name(text.as_bytes().into())
    }
}

impl AsRef<[u8]> for Name {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

impl Borrow<[u8]> for Name {
    fn borrow(&self) -> &[u8] {
        &self.0
    }
}

impl fmt::Debug for Name {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "{:?}", self.text())
    }
}

impl fmt::Display for Name {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(&self.text())
    }
}

/// What a scene holds of one kind, by name.
///
/// The entries keep the order the file declares them in. A later declaration
/// of a name takes the place of the earlier one, and a name that has no entry
/// stands for the default of the kind, which cannot be declared anew.
#[derive(Clone, Debug)]
pub struct Palette<T> {
    entries: Vec<(Name, T)>,
    places: BTreeMap<Name, usize>,
    default: T,
}

impl<T> Palette<T> {
    pub(crate) fn new(default: T) -> Palette<T> {
        Palette {
            entries: Vec::new(),
            places: BTreeMap::new(),
            default,
        }
    }

    /// Declares an entry. The empty name is the default's, and nothing else
    /// takes it.
    pub(crate) fn declare(&mut self, name: Name, entry: T) -> bool {
        if name.is_empty() {
            return false;
        }
        match self.places.get(&name) {
            Some(place) => {
                if let Some(slot) = self.entries.get_mut(*place) {
                    slot.1 = entry;
                }
            }
            None => {
                self.places.insert(name.clone(), self.entries.len());
                self.entries.push((name, entry));
            }
        }
        true
    }

    /// How many entries there are, the default not among them.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the file declares nothing of this kind.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The entry of a name, or the default of the kind where there is none.
    pub fn get(&self, name: impl AsRef<[u8]>) -> &T {
        self.find(name).unwrap_or(&self.default)
    }

    /// The entry of a name, where the file declares it.
    pub fn find(&self, name: impl AsRef<[u8]>) -> Option<&T> {
        let place = self.place(name)?;
        self.entries.get(place).map(|(_, entry)| entry)
    }

    /// The entry of a name, to change it.
    pub fn find_mut(&mut self, name: impl AsRef<[u8]>) -> Option<&mut T> {
        let place = self.place(name)?;
        self.entries.get_mut(place).map(|(_, entry)| entry)
    }

    /// Where the entry of a name is in the order of the file.
    pub fn place(&self, name: impl AsRef<[u8]>) -> Option<usize> {
        self.places.get(name.as_ref()).copied()
    }

    /// The entry at a place in the order of the file, with its name.
    pub fn at(&self, place: usize) -> Option<(&Name, &T)> {
        self.entries.get(place).map(|(name, entry)| (name, entry))
    }

    /// What stands for a name that has no entry.
    pub fn default_entry(&self) -> &T {
        &self.default
    }

    /// Every entry with its name, in the order of the file.
    pub fn iter(&self) -> impl Iterator<Item = (&Name, &T)> {
        self.entries.iter().map(|(name, entry)| (name, entry))
    }
}

/// The kinds of thing a scene holds by name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Node,
    Model,
    Light,
    View,
    Shader,
    Material,
    Texture,
    Motion,
}

impl fmt::Display for Kind {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(match self {
            Kind::Node => "node",
            Kind::Model => "model",
            Kind::Light => "light",
            Kind::View => "view",
            Kind::Shader => "shader",
            Kind::Material => "material",
            Kind::Texture => "texture",
            Kind::Motion => "motion",
        })
    }
}

/// Why bytes are no scene.
///
/// Remedy: look at what the bytes are: the stream says that they are a U3D
/// file, and they are none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SceneError {
    /// They do not begin with the header of a U3D file (ECMA-363 9.4.1).
    NoHeader,
}

impl fmt::Display for SceneError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SceneError::NoHeader => {
                out.write_str("the bytes do not begin with the header of a U3D file")
            }
        }
    }
}

impl std::error::Error for SceneError {}

/// Why one thing of a scene was not decoded. The rest of the scene stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Refused {
    /// Its data breaks off.
    ///
    /// Remedy: get the artwork again from where it came, or have the program
    /// that made it write it again.
    CutOff,
    /// Its data contradicts itself or points outside its own lists.
    ///
    /// Remedy: get the artwork again from where it came, or have the program
    /// that made it write it again.
    Broken,
    /// It holds more than its [`Budget`](crate::Budget) has left, which is
    /// [`MAX_DECODED_BYTES`](crate::MAX_DECODED_BYTES) at the most.
    ///
    /// Remedy: raise the budget (`three_d::scene::Budget`), for the artwork of
    /// a page `artwork.max_decoded_bytes`, of `OpenOptions::limits`, or have
    /// the thing drawn with fewer points.
    TooLarge,
    /// It takes more steps than its [`Budget`](crate::Budget) has left, which
    /// is [`MAX_DECODE_STEPS`](crate::MAX_DECODE_STEPS) at the most, or a
    /// picture more samples, which is
    /// [`MAX_DRAWN_SAMPLES`](crate::MAX_DRAWN_SAMPLES).
    ///
    /// Remedy: raise the budget (`three_d::scene::Budget`), for the artwork of
    /// a page `artwork.max_decode_steps` or `artwork.max_drawn_samples`, of
    /// `OpenOptions::limits`, or have the thing drawn with fewer points.
    TooLong,
    /// It is in another file, which is not opened.
    ///
    /// Remedy: have the artwork written into one file, with all that it is made
    /// of.
    Elsewhere,
    /// It is in a format that nothing here decodes. See
    /// [`Scene::with_decoder`].
    ///
    /// Remedy: have the program that made the artwork write it in a format that
    /// is read, as a picture in PNG.
    Undecoded,
}

impl Refused {
    /// Tells a reason that is not one thing's, the budget of all of them being
    /// spent, from one that is.
    pub(crate) fn spent(self) -> Result<(), Refused> {
        match self {
            Refused::TooLarge | Refused::TooLong => Err(self),
            Refused::CutOff | Refused::Broken | Refused::Elsewhere | Refused::Undecoded => Ok(()),
        }
    }
}

impl fmt::Display for Refused {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(match self {
            Refused::CutOff => "the data breaks off",
            Refused::Broken => "the data contradicts itself",
            Refused::TooLarge => "it holds more than its budget has left",
            Refused::TooLong => "it takes longer than its budget has left",
            Refused::Elsewhere => "it is in another file",
            Refused::Undecoded => "nothing here decodes its format",
        })
    }
}

impl std::error::Error for Refused {}

/// Something of a file that was passed over, or that something else stands in
/// for.
///
/// A kind of block is the number the file gives it, `0xFFFFFF21` for a group.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Warning {
    /// A block was dropped, because its data breaks off or contradicts itself.
    Block {
        kind: u32,
        name: Name,
        reason: Refused,
    },
    /// The file breaks off, or stops being blocks, this many bytes in. Nothing
    /// after was read.
    ///
    /// Remedy: get the artwork again from where it came, or have the program
    /// that made it write it again.
    CutOff { at: usize },
    /// The metadata of a block break off. What came before the break is kept,
    /// and the block stands.
    ///
    /// Remedy: none is needed: the scene is whole without them.
    Metadata { kind: u32, name: Name },
    /// A kind of block the standard does not describe, passed over wherever it
    /// stands, with the extension that declares it if one does.
    ///
    /// Remedy: none is needed where the scene looks as it should: the block is
    /// an extension of the program that wrote it.
    Unread { kind: u32, extension: Name },
    /// A block that carries on something the file had not declared.
    ///
    /// Remedy: none is needed where the scene looks as it should. Otherwise
    /// have the program that made it write it again.
    Unheralded { kind: u32, name: Name },
    /// The default of a kind declared anew, which is not done (ECMA-363 8.2).
    ///
    /// Remedy: none is needed where the scene looks as it should. Otherwise
    /// have each thing state what it is.
    Default { kind: Kind },
    /// A name that nothing of its kind has. The default stands for it.
    ///
    /// Remedy: have the program that made the artwork write what is missing
    /// into it.
    Missing { kind: Kind, name: Name },
    /// A node that hangs from itself. It is not followed into itself.
    ///
    /// Remedy: none is needed: each node is drawn once. The program that made
    /// the artwork has to write its nodes again.
    Circle { node: Name },
}

impl fmt::Display for Warning {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Warning::Block { kind, name, reason } => {
                write!(
                    out,
                    "the block {kind:#010X} of {name:?} was dropped: {reason}"
                )
            }
            Warning::CutOff { at } => {
                write!(out, "the file breaks off {at} bytes in")
            }
            Warning::Metadata { kind, name } => write!(
                out,
                "the metadata of the block {kind:#010X} of {name:?} break off"
            ),
            Warning::Unread { kind, extension } if extension.is_empty() => {
                write!(
                    out,
                    "blocks of the unknown kind {kind:#010X} were passed over"
                )
            }
            Warning::Unread { kind, extension } => write!(
                out,
                "blocks {kind:#010X} of the extension {extension:?} were passed over"
            ),
            Warning::Unheralded { kind, name } => write!(
                out,
                "a block {kind:#010X} carries on {name:?}, which is not declared"
            ),
            Warning::Default { kind } => {
                write!(out, "a {kind} without a name was passed over")
            }
            Warning::Missing { kind, name } => {
                write!(
                    out,
                    "there is no {kind} {name:?}, and the default stands for it"
                )
            }
            Warning::Circle { node } => write!(out, "the node {node:?} hangs from itself"),
        }
    }
}

/// A 4 by 4 matrix, its first four numbers its first column.
///
/// It takes a place, written as a column, to where the matrix puts it: the
/// last column holds how far things are moved.
pub type Matrix = [f32; 16];

/// The matrix that leaves everything where it is.
pub const IDENTITY: Matrix = [
    1.0, 0.0, 0.0, 0.0, //
    0.0, 1.0, 0.0, 0.0, //
    0.0, 0.0, 1.0, 0.0, //
    0.0, 0.0, 0.0, 1.0,
];

/// What a file says that a thing's shape lies in. It is an estimate, of use
/// before the shape is there (ECMA-363 9.4.3.4).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bounds {
    /// A ball that holds it.
    pub sphere: Option<Sphere>,
    /// The least and the greatest corner of a box that holds it.
    pub corners: Option<[[f32; 3]; 2]>,
}

/// A ball.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sphere {
    pub centre: [f32; 3],
    pub radius: f32,
}

/// A key and a value a file keeps with a block for whoever knows what they are
/// for (ECMA-363 9.2.6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Metadata {
    /// What the file asks of a reader that shows it (9.2.6.2).
    pub attributes: u32,
    pub key: Name,
    /// The value, a string or, where the attributes' lowest bit is set, bytes
    /// of any kind.
    pub value: Vec<u8>,
}

/// A node: a place in the scene, and what stands there (ECMA-363 9.5).
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    /// What it hangs from. It stands in the world once for each way there is
    /// up through these to the world, whose name is empty.
    pub parents: Vec<Parent>,
    pub content: Content,
    /// What its chain does to what stands there, in order.
    pub modifiers: Vec<Modifier>,
    pub metadata: Vec<Metadata>,
    pub bounds: Bounds,
}

impl Default for Node {
    /// The world: a group at the origin.
    fn default() -> Node {
        Node {
            parents: Vec::new(),
            content: Content::Group,
            modifiers: Vec::new(),
            metadata: Vec::new(),
            bounds: Bounds::default(),
        }
    }
}

/// What a node hangs from, and how it is laid there.
#[derive(Clone, Debug, PartialEq)]
pub struct Parent {
    pub name: Name,
    /// Takes a place of the node's to the parent's.
    pub matrix: Matrix,
}

/// What stands at a node.
#[derive(Clone, Debug, PartialEq)]
pub enum Content {
    /// Nothing but what hangs from it.
    Group,
    /// A model, by its resource's name.
    Model { resource: Name, sides: Sides },
    /// A light, by its resource's name.
    Light { resource: Name },
    /// A camera, and by its resource's name what it is shown.
    View { resource: Name, camera: Box<Camera> },
}

/// Which sides of a model's faces are drawn (ECMA-363 9.5.2.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sides {
    /// Neither: the model is not shown.
    Neither,
    Front,
    Back,
    Both,
}

/// How a view node looks at the scene and where its picture goes (ECMA-363
/// 9.5.4).
#[derive(Clone, Debug, PartialEq)]
pub struct Camera {
    /// Whether places and sizes on the screen are shares of it, and not pixels.
    pub shares: bool,
    pub projection: Projection,
    /// Nothing nearer than this is drawn, and nothing past the next.
    pub near: f32,
    pub far: f32,
    /// How wide and high the picture is, and how far from the screen's left
    /// edge and its top.
    pub size: [f32; 2],
    pub corner: [f32; 2],
    /// Textures drawn behind the scene, the first the furthest back.
    pub backdrops: Vec<Panel>,
    /// Textures drawn before it, the last the nearest.
    pub overlays: Vec<Panel>,
}

/// How a camera brings the scene onto its picture (ECMA-363 9.5.4.6).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Projection {
    /// Three-point perspective, with a field of view in degrees.
    Perspective { angle: f32 },
    /// Parallel, of a picture this high in the units of the scene.
    Orthographic { height: f32 },
    /// Two-point perspective, with the direction that is up.
    TwoPoint { up: [f32; 3] },
    /// One-point perspective, with the direction that is square to the picture.
    OnePoint { normal: [f32; 3] },
}

/// A texture laid behind a camera's scene or before it (ECMA-363 9.5.4.9).
#[derive(Clone, Debug, PartialEq)]
pub struct Panel {
    pub texture: Name,
    /// How much of the texture shows.
    pub blend: f32,
    /// How far it is turned against the clock, in radians.
    pub rotation: f32,
    /// Where its registration point goes, from the screen's upper left corner.
    pub location: [f32; 2],
    /// The point of the texture that goes there, in its pixels from its upper
    /// left corner.
    pub registration: [i32; 2],
    pub scale: [f32; 2],
}

/// A model: a shape and what its own chain does to it (ECMA-363 9.6).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Model {
    pub geometry: Geometry,
    /// What its chain does to it, in order and before what a node's chain does.
    pub modifiers: Vec<Modifier>,
    pub metadata: Vec<Metadata>,
    pub bounds: Bounds,
    /// The blocks that carry the shape on, by kind and by where their data is.
    pub(crate) blocks: Vec<(u32, Range<usize>)>,
}

/// What a model is made of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shape {
    /// Triangles.
    #[default]
    Mesh,
    Points,
    Lines,
}

/// A shape as its generator declares it (ECMA-363 9.6.1.1, 9.6.2.1, 9.6.3.1).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Geometry {
    pub shape: Shape,
    /// How many triangles, points or lines there are at full resolution.
    pub elements: u32,
    pub positions: u32,
    pub normals: u32,
    pub diffuse: u32,
    pub specular: u32,
    pub texture: u32,
    /// Whether the corners of its triangles do without normals.
    pub without_normals: bool,
    /// What the corners of each of its parts have, by the part's number. A
    /// part is what one list of shaders draws.
    pub parts: Arc<[Part]>,
    /// The fewest and the most positions it can be had with.
    pub resolutions: [u32; 2],
    /// How finely positions, normals and texture coordinates were kept, on a
    /// scale of the writer's own (9.6.1.1.5.1).
    pub quality: [u32; 3],
    pub steps: Steps,
    /// Normals nearer to one another than this, by the cosine between them, are
    /// one (9.6.1.1.5.3.1).
    pub crease: f32,
    /// How much a normal had to miss its prediction by to be written, and how
    /// near two are that a reader may take for one.
    pub update: f32,
    pub tolerance: f32,
    pub skeleton: Vec<Bone>,
}

/// What the corners of one part of a shape have beside a position and a normal
/// (ECMA-363 9.6.1.1.3.9).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Part {
    pub diffuse: bool,
    pub specular: bool,
    /// How many numbers a texture coordinate of each layer has.
    pub layers: Vec<u32>,
    /// The number the part had before the file was written.
    pub original: u32,
}

/// How much one step of a number the file keeps in whole steps is worth
/// (ECMA-363 9.6.1.1.5.2).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Steps {
    pub position: f32,
    pub normal: f32,
    pub texture: f32,
    pub diffuse: f32,
    pub specular: f32,
}

/// A bone of a shape's skeleton (ECMA-363 9.6.1.1.6).
#[derive(Clone, Debug, PartialEq)]
pub struct Bone {
    pub name: Name,
    /// The bone it hangs from, or nothing for the root.
    pub parent: Name,
    pub length: f32,
    /// From the end of its parent to its own start.
    pub displacement: [f32; 3],
    /// How it is turned from its parent: a quaternion, the real part first.
    pub orientation: [f32; 4],
    /// The small bones put in between it and its parent: how many, and how long
    /// each is.
    pub links: Option<(u32, f32)>,
    /// The ellipses round its start and its end, each the two coordinates of its
    /// middle and its two half axes.
    pub joints: Option<[[f32; 4]; 2]>,
    /// How far it may turn about each axis.
    pub limits: [Limit; 3],
}

/// How far a bone may turn about one axis (ECMA-363 9.6.1.1.6.12).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limit {
    /// Whether it may turn about the axis at all.
    pub active: bool,
    /// Whether the two numbers hold.
    pub limited: bool,
    pub greatest: f32,
    pub least: f32,
}

/// Something a chain does to what it is given (ECMA-363 9.7).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Modifier {
    Glyphs(Glyphs),
    Subdivision(Subdivision),
    Animation(Animation),
    BoneWeights(BoneWeights),
    Shading(Shading),
    LevelOfDetail(LevelOfDetail),
    /// One of an extension the file declares, or of none it does.
    Unread {
        kind: u32,
        extension: Name,
    },
}

impl Modifier {
    /// The weights it holds, where it is that one: for [`Scene::weights`].
    ///
    /// [`Scene::weights`]: crate::Scene::weights
    #[must_use]
    pub fn bone_weights(&self) -> Option<&BoneWeights> {
        match self {
            Modifier::BoneWeights(weights) => Some(weights),
            _ => None,
        }
    }
}

/// Shapes drawn flat, such as letters (ECMA-363 9.7.1).
#[derive(Clone, Debug, PartialEq)]
pub struct Glyphs {
    /// Whether they are turned to whoever looks.
    pub billboard: bool,
    /// Whether one list of shaders draws all of them, and not one each.
    pub one_shading: bool,
    pub commands: Vec<GlyphCommand>,
    /// Lays them in the world.
    pub matrix: Matrix,
}

/// One step of drawing glyphs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GlyphCommand {
    StartString,
    StartGlyph,
    StartPath,
    MoveTo([f32; 2]),
    LineTo([f32; 2]),
    /// Two control points and the end.
    CurveTo([[f32; 2]; 3]),
    EndPath,
    /// The glyph ends, and the next starts this far from where it did.
    EndGlyph([f32; 2]),
    EndString,
}

/// Faces divided into smaller ones (ECMA-363 9.7.2).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Subdivision {
    pub enabled: bool,
    /// Whether faces are divided by what they are and whether they are seen, and
    /// not all alike.
    pub adaptive: bool,
    pub depth: u32,
    pub tension: f32,
    pub error: f32,
}

/// Motions that move a node or the bones of a shape (ECMA-363 9.7.3).
#[derive(Clone, Debug, PartialEq)]
pub struct Animation {
    /// Whether it starts by itself.
    pub playing: bool,
    /// Whether the root bone keeps its place.
    pub root_locked: bool,
    pub single_track: bool,
    /// Whether bones pass smoothly from one motion to the next.
    pub blended: bool,
    pub time_scale: f32,
    pub motions: Vec<MotionUse>,
    /// How long passing from one motion to the next takes, in milliseconds.
    pub blend_time: f32,
}

/// A motion an animation plays.
#[derive(Clone, Debug, PartialEq)]
pub struct MotionUse {
    pub motion: Name,
    pub repeated: bool,
    /// Whether it ends when the others played with it do.
    pub synchronised: bool,
    /// How much later than the animation it starts, in milliseconds.
    pub offset: f32,
    pub time_scale: f32,
}

/// How much each bone moves each position of a shape (ECMA-363 9.7.4).
#[derive(Clone, Debug, PartialEq)]
pub struct BoneWeights {
    pub mesh: bool,
    pub lines: bool,
    pub points: bool,
    /// How many positions they are given for.
    pub positions: u32,
    pub(crate) step: f32,
    pub(crate) data: Range<usize>,
}

/// The shaders that draw each part of a shape (ECMA-363 9.7.5).
#[derive(Clone, Debug, PartialEq)]
pub struct Shading {
    pub mesh: bool,
    pub lines: bool,
    pub points: bool,
    pub glyphs: bool,
    /// The names of the shaders that draw each part, by the part's number.
    pub parts: Vec<Vec<Name>>,
}

/// The resolution a shape is drawn at (ECMA-363 9.7.6).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LevelOfDetail {
    /// Whether whoever draws it chooses the resolution.
    pub automatic: bool,
    /// How much detail is wanted where it does, from nought to one.
    pub bias: f32,
    /// The share of the most positions it has, where it does not.
    pub level: f32,
}

/// A light (ECMA-363 9.8.1).
#[derive(Clone, Debug, PartialEq)]
pub struct Light {
    pub enabled: bool,
    /// Whether it makes highlights.
    pub specular: bool,
    pub source: LightSource,
    pub colour: [f32; 3],
    /// How its strength falls with the distance `d`: by the constant, the
    /// linear and the square factor of `1 / (c + l d + q d d)`.
    pub attenuation: [f32; 3],
    pub intensity: f32,
}

impl Default for Light {
    /// Ambient, of three quarters of full grey (ECMA-363 8.3.2).
    fn default() -> Light {
        Light {
            enabled: true,
            specular: false,
            source: LightSource::Ambient,
            colour: [0.75; 3],
            attenuation: [1.0, 0.0, 0.0],
            intensity: 1.0,
        }
    }
}

/// Where a light comes from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LightSource {
    /// From everywhere alike.
    Ambient,
    /// From one direction.
    Directional,
    /// From its node's place, every way.
    Point,
    /// From its node's place in a cone as wide as the angle, with an edge that is
    /// smooth or sharp. ECMA-363 names no unit for the angle; its others are in
    /// degrees.
    Spot { angle: f32, smooth: bool },
}

/// What a view is shown of the scene (ECMA-363 9.8.2).
#[derive(Clone, Debug, PartialEq)]
pub struct View {
    /// The node each pass draws, with all that hangs from it.
    pub passes: Vec<Name>,
    pub fog: Option<Fog>,
}

impl Default for View {
    /// One pass over the world, without fog (ECMA-363 8.3.3).
    fn default() -> View {
        View {
            passes: vec![Name::default()],
            fog: None,
        }
    }
}

/// Fog (ECMA-363 9.8.2.5).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fog {
    pub curve: FogCurve,
    pub colour: [f32; 4],
    /// Where it begins, for fog that thickens evenly.
    pub near: f32,
    /// Where it is thickest.
    pub far: f32,
}

/// How fog thickens with distance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FogCurve {
    Linear,
    Exponential,
    /// By the exponential of the square.
    Square,
}

/// How a surface is drawn: its material, and the textures laid over it one
/// after another (ECMA-363 9.8.3).
#[derive(Clone, Debug, PartialEq)]
pub struct Shader {
    /// Whether the scene's lights light it.
    pub lit: bool,
    /// Whether the colours of its corners take the place of the material's.
    pub vertex_colours: bool,
    /// Whether a pixel is drawn only where its alpha passes the test.
    pub alpha_tested: bool,
    pub alpha_test: AlphaTest,
    pub alpha_reference: f32,
    pub blend: Blend,
    /// The passes of a view it draws in, a bit each.
    pub passes: u32,
    pub material: Name,
    pub textures: Vec<TextureUse>,
}

impl Default for Shader {
    /// Lit, in the first pass, of the default material (ECMA-363 8.4.3).
    fn default() -> Shader {
        Shader {
            lit: true,
            vertex_colours: false,
            alpha_tested: false,
            alpha_test: AlphaTest::Always,
            alpha_reference: 0.0,
            blend: Blend::Alpha,
            passes: 1,
            material: Name::default(),
            textures: Vec::new(),
        }
    }
}

/// How a pixel's alpha is compared with a shader's reference for the pixel to be
/// drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlphaTest {
    Never,
    Less,
    Greater,
    Equal,
    NotEqual,
    LessOrEqual,
    GreaterOrEqual,
    Always,
}

/// How a shader's pixels go into the picture so far (ECMA-363 9.8.3.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blend {
    Add,
    Multiply,
    /// By the pixel's alpha.
    Alpha,
    /// By what the pixel's alpha leaves of one.
    InverseAlpha,
}

/// A texture as one shader lays it on (ECMA-363 9.8.3.10).
#[derive(Clone, Debug, PartialEq)]
pub struct TextureUse {
    /// Which of a shape's layers of texture coordinates it goes by.
    pub layer: u8,
    pub texture: Name,
    /// Whether the texture's alpha counts.
    pub alpha: bool,
    /// What its colours are multiplied by.
    pub intensity: f32,
    pub blend: TextureBlend,
    /// Whether it is blended by `constant`, and not by each pixel's own alpha.
    pub by_constant: bool,
    pub constant: f32,
    pub mapping: TextureMapping,
    /// What its coordinates are put through.
    pub matrix: Matrix,
    /// Lays the plane, the cylinder or the ball it is wrapped round in the model.
    pub wrap: Matrix,
    /// Whether it goes on past its edges, across and down.
    pub repeated: [bool; 2],
}

/// How a texture is put together with what lies under it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextureBlend {
    Multiply,
    Add,
    Replace,
    /// By alpha.
    Blend,
}

/// Where the coordinates of a texture come from (ECMA-363 9.8.3.10.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextureMapping {
    /// The shape has them.
    Own,
    Planar,
    /// Round the third axis.
    Cylindrical,
    /// With its poles on the third axis.
    Spherical,
    /// By how the surface would mirror what is round it.
    Reflection,
}

/// What a surface does with light (ECMA-363 9.8.4). A part the file does not
/// give is nothing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Material {
    pub ambient: Option<[f32; 3]>,
    pub diffuse: Option<[f32; 3]>,
    pub specular: Option<[f32; 3]>,
    pub emissive: Option<[f32; 3]>,
    /// How sharp its highlights are, from nought to one.
    pub reflectivity: Option<f32>,
    /// From nought, which is not seen, to one.
    pub opacity: Option<f32>,
}

/// A picture laid on surfaces (ECMA-363 9.8.5).
#[derive(Clone, Debug, PartialEq)]
pub struct Texture {
    pub width: u32,
    pub height: u32,
    pub channels: TextureChannels,
    /// The images it is put together from, each giving some of its channels.
    pub images: Vec<TextureImage>,
    pub modifiers: Vec<Modifier>,
    pub metadata: Vec<Metadata>,
}

/// The channels of a texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextureChannels {
    Alpha,
    Rgb,
    Rgba,
    Grey,
    GreyAlpha,
}

/// One image a texture is put together from.
#[derive(Clone, Debug, PartialEq)]
pub struct TextureImage {
    pub format: ImageFormat,
    /// Which channels of the texture it gives: 1 alpha, 2 blue, 4 green, 8 red,
    /// 16 grey.
    pub channels: u8,
    pub source: ImageSource,
}

/// What an image is written in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageFormat {
    /// JPEG, of colours.
    Jpeg,
    Png,
    /// JPEG, of greys.
    GreyJpeg,
    Tiff,
    /// Rows from the top, a byte for each of the texture's channels: the default
    /// texture's.
    Rows,
    /// A number ECMA-363 gives no format to.
    Other(u8),
}

/// Where the bytes of an image are.
#[derive(Clone, Debug, PartialEq)]
pub enum ImageSource {
    /// In the file: [`Scene::image`] has them.
    Held(HeldImage),
    /// At one of these addresses. None is opened.
    Addresses(Vec<Name>),
}

impl ImageSource {
    /// The image, where the file holds it: for [`Scene::image`].
    #[must_use]
    pub fn held(&self) -> Option<&HeldImage> {
        match self {
            ImageSource::Held(image) => Some(image),
            ImageSource::Addresses(_) => None,
        }
    }
}

/// An image whose bytes a scene has.
#[derive(Clone, Debug, PartialEq)]
pub struct HeldImage {
    /// How many bytes the file says it has.
    pub stated: u32,
    pub(crate) bytes: HeldBytes,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum HeldBytes {
    /// Parts of the file, one after another.
    Parts(Vec<Range<usize>>),
    Own(Vec<u8>),
}

impl Default for Texture {
    /// Eight pixels a side, white in the upper left and lower right quarters and
    /// orange in the others (ECMA-363 8.4.1).
    fn default() -> Texture {
        let mut rows = Vec::with_capacity(8 * 8 * 3);
        for y in 0..8 {
            for x in 0..8 {
                // 1.0, 0.40 and 0.20 of 255.
                let pixel = if (x < 4) == (y < 4) {
                    [255, 255, 255]
                } else {
                    [255, 102, 51]
                };
                rows.extend(pixel);
            }
        }
        Texture {
            width: 8,
            height: 8,
            channels: TextureChannels::Rgb,
            images: vec![TextureImage {
                format: ImageFormat::Rows,
                channels: 0x0E,
                source: ImageSource::Held(HeldImage {
                    stated: rows.len() as u32,
                    bytes: HeldBytes::Own(rows),
                }),
            }],
            modifiers: Vec::new(),
            metadata: Vec::new(),
        }
    }
}

/// A motion of a node or of bones (ECMA-363 9.8.6). [`Scene::tracks`] decodes
/// its tracks.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Motion {
    /// How many tracks the file says it has.
    pub tracks: u32,
    pub(crate) time_step: f32,
    pub(crate) rotation_step: f32,
    pub(crate) data: Range<usize>,
}

/// One track of a motion: where one thing is as time passes.
#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    pub name: Name,
    pub frames: Vec<KeyFrame>,
}

/// Where a track has its thing at one time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeyFrame {
    pub time: f32,
    pub displacement: [f32; 3],
    /// A quaternion, the real part first.
    pub rotation: [f32; 4],
    pub scale: [f32; 3],
}

/// How much one bone moves a position.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Weight {
    /// Its place in the shape's skeleton.
    pub bone: u32,
    pub weight: f32,
}

/// The weights of the bones that move each position of a shape.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Weights {
    pub(crate) all: Vec<Weight>,
    /// How many of them come before the end of each position's.
    pub(crate) ends: Vec<u32>,
}

impl Weights {
    /// How many positions there are weights for.
    pub fn positions(&self) -> usize {
        self.ends.len()
    }

    /// The bones that move a position. Their weights come to one.
    pub fn of(&self, position: usize) -> &[Weight] {
        let Some(end) = self.ends.get(position) else {
            return &[];
        };
        let start = match position.checked_sub(1) {
            Some(before) => self.ends.get(before).copied().unwrap_or(0),
            None => 0,
        };
        self.all.get(start as usize..*end as usize).unwrap_or(&[])
    }
}

/// Another file the scene is to be read with (ECMA-363 9.4.2). It is named, and
/// not opened.
#[derive(Clone, Debug, PartialEq)]
pub struct FileReference {
    pub scope: Name,
    pub bounds: Bounds,
    /// Where it is, one place as good as another.
    pub addresses: Vec<Name>,
    /// What of it is wanted: what passes any of these, or all of it where there
    /// is none.
    pub filters: Vec<Filter>,
    pub collision: Collision,
    /// The node that is the other file's world.
    pub world: Name,
}

/// What is wanted of another file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Filter {
    /// By name, where `?` is any one character and `*` any number of them.
    Name(Name),
    /// By the kind of block that declares it.
    Kind(u32),
}

/// What happens where the other file has a name this one has too (ECMA-363
/// 9.4.2.11).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Collision {
    /// The other file's takes its place.
    Replace,
    /// The other file's is dropped.
    Discard,
    /// Every name of the other file has the scope's name put before it.
    ScopeAll,
    /// Those that this file has too.
    ScopeCollided,
    /// Those that this file has too are numbered.
    Number,
}

/// An extension of the format a file declares (ECMA-363 9.4.5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Extension {
    pub name: Name,
    /// What identifies it in every file: a GUID, as its bytes stand in the file.
    pub id: [u8; 16],
    /// The kinds of block that declare something of it and that carry it on.
    pub declares: u32,
    pub continues: Vec<u32>,
    pub vendor: Name,
    /// Where more is told of it.
    pub addresses: Vec<Name>,
    pub information: Name,
}

/// A node as it stands in the world, once for each way to it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Instance {
    /// The node, by its place in [`Scene::nodes`].
    pub node: usize,
    /// Which instance it hangs from, or none where that is the world.
    pub parent: Option<usize>,
    /// Takes a place of the node's to the world's, as [`Matrix`] does.
    pub to_world: [f64; 16],
}

/// Every place the nodes of a scene stand.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Instances {
    /// Each after the one it hangs from.
    pub places: Vec<Instance>,
    /// Whether there are more, past [`MAX_INSTANCES`].
    pub cut: bool,
}

/// A file of 3D artwork: what it declares, by name.
///
/// Reading one costs its declarations. A mesh, a motion or an image is decoded
/// when it is asked for, out of the bytes the scene borrows or owns.
#[derive(Clone, Debug)]
pub struct Scene<'a> {
    pub(crate) bytes: Cow<'a, [u8]>,
    /// Whether every number of the file is written plainly.
    pub(crate) plain: bool,
    /// How the updates of its meshes are read, once that is known.
    pub(crate) reading: OnceLock<Reading>,
    /// What decodes the images of its textures.
    pub(crate) decoder: Option<ImageDecoder>,
    /// How many places its nodes are listed at at the most.
    pub(crate) places: usize,
    /// The version of the format and of whatever wrote the file.
    pub version: [i16; 2],
    /// How many metres one unit of the file is, where it says.
    pub units: Option<f64>,
    /// What the file keeps with its header.
    pub metadata: Vec<Metadata>,
    pub nodes: Palette<Node>,
    pub models: Palette<Model>,
    pub lights: Palette<Light>,
    pub views: Palette<View>,
    pub shaders: Palette<Shader>,
    pub materials: Palette<Material>,
    pub textures: Palette<Texture>,
    pub motions: Palette<Motion>,
    pub references: Vec<FileReference>,
    pub extensions: Vec<Extension>,
    /// What of the file was passed over, and what something stands in for.
    pub warnings: Vec<Warning>,
}

impl<'a> Scene<'a> {
    /// A scene of nothing, over the bytes of a file.
    pub(crate) fn new(bytes: Cow<'a, [u8]>) -> Scene<'a> {
        Scene {
            bytes,
            plain: false,
            reading: OnceLock::new(),
            decoder: None,
            places: MAX_INSTANCES,
            version: [0; 2],
            units: None,
            metadata: Vec::new(),
            nodes: Palette::new(Node::default()),
            models: Palette::new(Model::default()),
            lights: Palette::new(Light::default()),
            views: Palette::new(View::default()),
            shaders: Palette::new(Shader::default()),
            materials: Palette::new(Material {
                // ECMA-363 8.4.2.
                ambient: Some([0.75; 3]),
                diffuse: Some([0.0; 3]),
                specular: Some([0.0; 3]),
                emissive: Some([0.0; 3]),
                reflectivity: Some(0.0),
                opacity: Some(1.0),
            }),
            textures: Palette::new(Texture::default()),
            motions: Palette::new(Motion::default()),
            references: Vec::new(),
            extensions: Vec::new(),
            warnings: Vec::new(),
        }
    }

    /// The scene with its bytes its own.
    pub fn into_owned(self) -> Scene<'static> {
        Scene {
            bytes: Cow::Owned(self.bytes.into_owned()),
            plain: self.plain,
            reading: self.reading,
            decoder: self.decoder,
            places: self.places,
            version: self.version,
            units: self.units,
            metadata: self.metadata,
            nodes: self.nodes,
            models: self.models,
            lights: self.lights,
            views: self.views,
            shaders: self.shaders,
            materials: self.materials,
            textures: self.textures,
            motions: self.motions,
            references: self.references,
            extensions: self.extensions,
            warnings: self.warnings,
        }
    }

    /// The same scene with a decoder for the images of its textures, each of
    /// which is a file of its own in a format this crate does not read. Without
    /// one a picture has none of them, and [`Picture::bare`] says so.
    ///
    /// Plumbing: whoever reads artwork out of a document gives the scene its
    /// own decoders.
    ///
    /// [`Picture::bare`]: crate::Picture::bare
    #[doc(hidden)]
    #[must_use]
    pub fn with_decoder(mut self, decoder: ImageDecoder) -> Scene<'a> {
        self.decoder = Some(decoder);
        self
    }

    /// The same scene with its nodes listed at no more than so many places, in place of
    /// [`MAX_INSTANCES`].
    ///
    /// Plumbing: whoever reads artwork out of a document holds the scene to what the
    /// document is held to.
    #[doc(hidden)]
    #[must_use]
    pub fn with_places(mut self, most: usize) -> Scene<'a> {
        self.places = most;
        self
    }

    /// The bytes of an image, as the file has them.
    pub fn image<'s>(&'s self, image: &'s HeldImage) -> Cow<'s, [u8]> {
        let part = |range: &Range<usize>| self.bytes.get(range.clone()).unwrap_or(&[]);
        match &image.bytes {
            HeldBytes::Own(bytes) => Cow::Borrowed(bytes),
            HeldBytes::Parts(parts) => match parts.as_slice() {
                [one] => Cow::Borrowed(part(one)),
                several => Cow::Owned(several.iter().flat_map(part).copied().collect()),
            },
        }
    }

    /// Every place a node stands in the world, each after the one it hangs
    /// from, and what hangs from one before what stands beside it.
    ///
    /// A node nothing hangs in the world is not among them. One that hangs from
    /// itself is not followed into itself.
    pub fn instances(&self) -> Instances {
        self.instances_within(self.places, |_| None)
    }

    /// [`Scene::instances`] under a ceiling on the links it follows, and with
    /// some of the nodes laid as `laid` has it in whatever they hang from.
    pub(crate) fn instances_within(
        &self,
        most: usize,
        laid: impl Fn(usize) -> Option<[f64; 16]>,
    ) -> Instances {
        let hangs = self.links();
        let mut found = Instances::default();
        let mut on_the_way = vec![false; self.nodes.len()];
        // The links still to follow from the world down to the last place.
        let mut open: Vec<(Option<usize>, std::slice::Iter<'_, Link>)> =
            vec![(None, hangs.from_world.iter())];
        let mut followed = 0;
        while let Some((parent, links)) = open.last_mut() {
            let parent = *parent;
            let Some(link) = links.next() else {
                open.pop();
                if let Some(place) = parent.and_then(|at| found.places.get(at)) {
                    if let Some(on) = on_the_way.get_mut(place.node) {
                        *on = false;
                    }
                }
                continue;
            };
            if followed == most {
                found.cut = true;
                break;
            }
            followed += 1;
            let (Some(on), Some((_, node))) =
                (on_the_way.get_mut(link.node), self.nodes.at(link.node))
            else {
                continue;
            };
            let Some(hung) = node.parents.get(link.parent) else {
                continue;
            };
            if std::mem::replace(on, true) {
                continue;
            }
            let own = laid(link.node).unwrap_or_else(|| hung.matrix.map(f64::from));
            let to_world = match parent.and_then(|at| found.places.get(at)) {
                Some(place) => product(&place.to_world, &own),
                None => own,
            };
            let at = found.places.len();
            found.places.push(Instance {
                node: link.node,
                parent,
                to_world,
            });
            let below = hangs.from_node.get(link.node);
            open.push((
                Some(at),
                below.map(|links| links.iter()).unwrap_or_default(),
            ));
        }
        found
    }

    /// What hangs from the world and from each node. A parent no node has the
    /// name of is the world.
    pub(crate) fn links(&self) -> Links {
        let mut links = Links {
            from_world: Vec::new(),
            from_node: vec![Vec::new(); self.nodes.len()],
        };
        for (place, (_, node)) in self.nodes.iter().enumerate() {
            for (at, parent) in node.parents.iter().enumerate() {
                let from = match self.nodes.place(&parent.name) {
                    Some(above) => links.from_node.get_mut(above),
                    None => Some(&mut links.from_world),
                };
                if let Some(from) = from {
                    from.push(Link {
                        node: place,
                        parent: at,
                    });
                }
            }
        }
        links
    }
}

/// A node as something hangs from it: which node, and which of its parents
/// this is.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Link {
    pub(crate) node: usize,
    parent: usize,
}

/// The nodes a scene's nodes hang from, the other way round.
#[derive(Debug)]
pub(crate) struct Links {
    from_world: Vec<Link>,
    pub(crate) from_node: Vec<Vec<Link>>,
}

/// The matrix that does what `inner` does and then what `outer` does.
pub(crate) fn product(outer: &[f64; 16], inner: &[f64; 16]) -> [f64; 16] {
    let mut out = [0.0; 16];
    for column in 0..4 {
        for row in 0..4 {
            let mut sum = 0.0;
            for along in 0..4 {
                sum += outer[along * 4 + row] * inner[column * 4 + along];
            }
            out[column * 4 + row] = sum;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A matrix that only moves things.
    fn moved(x: f32, y: f32, z: f32) -> Matrix {
        let mut matrix = IDENTITY;
        matrix[12..15].copy_from_slice(&[x, y, z]);
        matrix
    }

    /// A group that hangs from each of `parents` as each matrix lays it.
    fn group(parents: &[(&str, Matrix)]) -> Node {
        Node {
            parents: parents
                .iter()
                .map(|(name, matrix)| Parent {
                    name: Name::from(*name),
                    matrix: *matrix,
                })
                .collect(),
            ..Node::default()
        }
    }

    fn scene(nodes: &[(&str, Node)]) -> Scene<'static> {
        let mut scene = Scene::new(Cow::Borrowed(&[]));
        for (name, node) in nodes {
            assert!(scene.nodes.declare(Name::from(*name), node.clone()));
        }
        scene
    }

    /// Each place as its node's name, the way up from it, and where its origin
    /// is.
    fn places(scene: &Scene<'_>) -> Vec<(String, String, [f64; 3])> {
        let found = scene.instances();
        assert!(!found.cut);
        let name = |place: &Instance| scene.nodes.at(place.node).unwrap().0.to_string();
        found
            .places
            .iter()
            .map(|place| {
                let mut way = Vec::new();
                let mut above = place.parent;
                while let Some(at) = above {
                    way.push(name(&found.places[at]));
                    above = found.places[at].parent;
                }
                let origin = [12, 13, 14].map(|at| place.to_world[at]);
                (name(place), way.join(" "), origin)
            })
            .collect()
    }

    #[test]
    fn a_node_stands_once_for_each_way_to_the_world() {
        // The drawing of ECMA-363 8.7: C hangs from A and from B, and B from A.
        let scene = scene(&[
            ("A", group(&[("", moved(1.0, 0.0, 0.0))])),
            ("B", group(&[("A", moved(0.0, 10.0, 0.0))])),
            (
                "C",
                group(&[("A", moved(0.0, 0.0, 100.0)), ("B", moved(0.0, 0.0, 200.0))]),
            ),
            // Nothing hangs this one in the world.
            ("D", group(&[])),
        ]);
        let place = |name: &str, way: &str, origin| (name.to_string(), way.to_string(), origin);
        assert_eq!(
            places(&scene),
            [
                place("A", "", [1.0, 0.0, 0.0]),
                place("B", "A", [1.0, 10.0, 0.0]),
                place("C", "B A", [1.0, 10.0, 200.0]),
                place("C", "A", [1.0, 0.0, 100.0]),
            ]
        );
    }

    #[test]
    fn a_node_is_laid_by_its_own_matrix_and_then_by_its_parents() {
        // The parent turns a quarter about the third axis, x to y, and moves by
        // 5 along x; the child is twice the size and moved by 1 along x.
        let mut turned = moved(5.0, 0.0, 0.0);
        turned[..8].copy_from_slice(&[0.0, 1.0, 0.0, 0.0, -1.0, 0.0, 0.0, 0.0]);
        let mut doubled = moved(1.0, 0.0, 0.0);
        for diagonal in [0, 5, 10] {
            doubled[diagonal] = 2.0;
        }
        let scene = scene(&[
            ("P", group(&[("", turned)])),
            ("C", group(&[("P", doubled)])),
        ]);
        let found = scene.instances();
        let matrix = found.places[1].to_world;
        // The child's (1, 0, 0) is its parent's (3, 0, 0), and that the world's
        // (5, 3, 0).
        let world = [0, 1, 2].map(|row| matrix[row] + matrix[12 + row]);
        assert_eq!(world, [5.0, 3.0, 0.0]);
    }

    #[test]
    fn a_node_that_hangs_from_itself_is_not_followed_into_itself() {
        let scene = scene(&[
            (
                "A",
                group(&[("", moved(1.0, 0.0, 0.0)), ("B", IDENTITY), ("A", IDENTITY)]),
            ),
            ("B", group(&[("A", moved(1.0, 0.0, 0.0))])),
        ]);
        let place = |name: &str, way: &str, origin| (name.to_string(), way.to_string(), origin);
        assert_eq!(
            places(&scene),
            [
                place("A", "", [1.0, 0.0, 0.0]),
                place("B", "A", [2.0, 0.0, 0.0]),
            ]
        );
    }

    #[test]
    fn a_scene_with_more_ways_than_a_list_takes_is_cut() {
        // Each node hangs from the one before twice over, so the nth stands at
        // two to the nth places.
        let mut nodes = vec![("0".to_string(), group(&[("", IDENTITY)]))];
        for at in 1..40 {
            let before = format!("{}", at - 1);
            let twice = group(&[(&before, IDENTITY), (&before, IDENTITY)]);
            nodes.push((at.to_string(), twice));
        }
        let mut scene = Scene::new(Cow::Borrowed(&[]));
        for (name, node) in nodes {
            scene.nodes.declare(Name::from(name.as_str()), node);
        }
        let found = scene.instances();
        assert!(found.cut);
        assert_eq!(found.places.len(), MAX_INSTANCES);
        // What is there is as good as in a whole list.
        for (at, place) in found.places.iter().enumerate() {
            assert!(place.parent.is_none_or(|above| above < at));
        }
        // And a list that is exactly as long as it may be is whole.
        let small = scene.instances_within(3, |_| None);
        assert_eq!((small.places.len(), small.cut), (3, true));
        let one = self::scene(&[("A", group(&[("", IDENTITY)]))]);
        let whole = one.instances_within(1, |_| None);
        assert_eq!((whole.places.len(), whole.cut), (1, false));
    }

    #[test]
    fn a_name_nobody_declared_is_the_default() {
        let mut scene = scene(&[("A", group(&[("nobody", moved(4.0, 0.0, 0.0))]))]);
        // The world, for a node (ECMA-363 8.3).
        assert_eq!(scene.nodes.get("nobody"), &Node::default());
        assert_eq!(scene.nodes.find("nobody"), None);
        assert_eq!(places(&scene)[0].2, [4.0, 0.0, 0.0]);

        // 8.3.1: an empty mesh.
        let model = scene.models.get("nobody");
        assert_eq!(model.geometry.shape, Shape::Mesh);
        assert_eq!(model.geometry.positions + model.geometry.elements, 0);
        // 8.3.2.
        let light = scene.lights.get("nobody");
        assert!(light.enabled && !light.specular);
        assert_eq!(light.source, LightSource::Ambient);
        assert_eq!(light.colour, [0.75, 0.75, 0.75]);
        // 8.3.3.
        let view = scene.views.get("nobody");
        assert_eq!(view.passes, [Name::from("")]);
        assert_eq!(view.fog, None);
        // 8.4.1: white in the upper left, orange in the upper right.
        let texture = scene.textures.get("nobody");
        assert_eq!((texture.width, texture.height), (8, 8));
        let ImageSource::Held(held) = &texture.images[0].source else {
            panic!("the default texture is held");
        };
        let rows = scene.image(held);
        assert_eq!(rows.len(), 8 * 8 * 3);
        let pixel = |x: usize, y: usize| &rows[(y * 8 + x) * 3..][..3];
        let (white, orange) = ([255, 255, 255], [255, 102, 51]);
        assert_eq!(
            [pixel(0, 0), pixel(3, 3), pixel(4, 4), pixel(7, 7)],
            [white; 4]
        );
        assert_eq!(
            [pixel(4, 0), pixel(7, 3), pixel(0, 4), pixel(3, 7)],
            [orange; 4]
        );
        // 8.4.2.
        let material = scene.materials.get("nobody");
        assert_eq!(material.ambient, Some([0.75, 0.75, 0.75]));
        assert_eq!(
            (material.opacity, material.reflectivity),
            (Some(1.0), Some(0.0))
        );
        assert_eq!(material.diffuse, Some([0.0; 3]));
        // 8.4.3.
        let shader = scene.shaders.get("nobody");
        assert!(shader.lit && !shader.alpha_tested && !shader.vertex_colours);
        assert_eq!(shader.alpha_reference, 0.0);
        assert_eq!(shader.alpha_test, AlphaTest::Always);
        assert_eq!(shader.blend, Blend::Alpha);
        assert_eq!(shader.passes, 1);
        assert!(shader.material.is_empty() && shader.textures.is_empty());
        // 8.5.
        assert_eq!(scene.motions.get("nobody").tracks, 0);

        // The default is nobody's to declare anew.
        assert!(!scene.nodes.declare(Name::from(""), group(&[])));
        assert_eq!(scene.nodes.len(), 1);
    }

    #[test]
    fn a_later_declaration_takes_the_place_of_the_earlier() {
        let first = group(&[("", moved(1.0, 0.0, 0.0))]);
        let last = group(&[("", moved(3.0, 0.0, 0.0))]);
        let scene = scene(&[
            ("A", first),
            ("B", group(&[("", IDENTITY)])),
            ("A", last.clone()),
        ]);
        assert_eq!(scene.nodes.len(), 2);
        assert_eq!(scene.nodes.place("A"), Some(0));
        assert_eq!(scene.nodes.get("A"), &last);
        let names: Vec<_> = scene
            .nodes
            .iter()
            .map(|(name, _)| name.to_string())
            .collect();
        assert_eq!(names, ["A", "B"]);
    }

    #[test]
    fn a_name_is_its_bytes() {
        let name = Name::from(&b"Caf\xE9"[..]);
        assert_eq!(name.as_bytes(), b"Caf\xE9");
        assert_eq!(name.text(), "Caf\u{FFFD}");
        assert_ne!(name, Name::from("Café"));
        assert_eq!(Name::from("Café").text(), "Café");
    }
}
