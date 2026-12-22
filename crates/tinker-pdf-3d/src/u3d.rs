//! A U3D file's blocks, each into what it declares (ECMA-363 clause 9).
//!
//! A file is a run of blocks (9.2), each with its kind and its sizes, so one
//! that is not understood is passed over by them. What goes wrong goes wrong
//! for a block: it is dropped with a warning, and the rest of the file stands.
//!
//! A number the standard reserves is read as the default entry of its kind has
//! it (8.3 to 8.5): a blend nobody describes is the default shader's.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use crate::bits::{Bits, Context, Fields, Numbers};
use crate::budget::Budget;
use crate::scene::{
    AlphaTest, Animation, Blend, Bone, BoneWeights, Bounds, Camera, Collision, Content, Extension,
    FileReference, Filter, Fog, FogCurve, Geometry, GlyphCommand, Glyphs, HeldBytes, HeldImage,
    ImageFormat, ImageSource, KeyFrame, Kind, LevelOfDetail, Light, LightSource, Limit, Material,
    Metadata, Model, Modifier, Motion, MotionUse, Name, Node, Panel, Parent, Part, Projection,
    Refused, Scene, SceneError, Shader, Shading, Shape, Sides, Steps, Subdivision, Texture,
    TextureBlend, TextureChannels, TextureImage, TextureMapping, TextureUse, Track, View, Warning,
    Weight, Weights,
};

/// The kinds of block, by the numbers clause 9 gives them.
pub(crate) mod kind {
    pub(crate) const HEADER: u32 = 0x0044_3355;
    pub(crate) const FILE_REFERENCE: u32 = 0xFFFF_FF12;
    pub(crate) const CHAIN: u32 = 0xFFFF_FF14;
    pub(crate) const PRIORITY: u32 = 0xFFFF_FF15;
    pub(crate) const NEW_OBJECT: u32 = 0xFFFF_FF16;
    pub(crate) const GROUP_NODE: u32 = 0xFFFF_FF21;
    pub(crate) const MODEL_NODE: u32 = 0xFFFF_FF22;
    pub(crate) const LIGHT_NODE: u32 = 0xFFFF_FF23;
    pub(crate) const VIEW_NODE: u32 = 0xFFFF_FF24;
    pub(crate) const MESH: u32 = 0xFFFF_FF31;
    pub(crate) const POINTS: u32 = 0xFFFF_FF36;
    pub(crate) const LINES: u32 = 0xFFFF_FF37;
    pub(crate) const MESH_BASE: u32 = 0xFFFF_FF3B;
    pub(crate) const MESH_UPDATES: u32 = 0xFFFF_FF3C;
    pub(crate) const POINTS_MORE: u32 = 0xFFFF_FF3E;
    pub(crate) const LINES_MORE: u32 = 0xFFFF_FF3F;
    pub(crate) const GLYPHS: u32 = 0xFFFF_FF41;
    pub(crate) const SUBDIVISION: u32 = 0xFFFF_FF42;
    pub(crate) const ANIMATION: u32 = 0xFFFF_FF43;
    pub(crate) const BONE_WEIGHTS: u32 = 0xFFFF_FF44;
    pub(crate) const SHADING: u32 = 0xFFFF_FF45;
    pub(crate) const LEVEL_OF_DETAIL: u32 = 0xFFFF_FF46;
    pub(crate) const LIGHT: u32 = 0xFFFF_FF51;
    pub(crate) const VIEW: u32 = 0xFFFF_FF52;
    pub(crate) const SHADER: u32 = 0xFFFF_FF53;
    pub(crate) const MATERIAL: u32 = 0xFFFF_FF54;
    pub(crate) const TEXTURE: u32 = 0xFFFF_FF55;
    pub(crate) const MOTION: u32 = 0xFFFF_FF56;
    pub(crate) const TEXTURE_MORE: u32 = 0xFFFF_FF5C;
}

/// A block, by where its parts are in the file (9.2).
#[derive(Clone, Debug)]
struct Block {
    kind: u32,
    data: Range<usize>,
    metadata: Range<usize>,
    /// Where the block after it begins.
    next: usize,
}

impl Block {
    /// The block that begins at `at`, where all of it is before `end`.
    fn at(file: &[u8], at: usize, end: usize) -> Option<Block> {
        let mut fields = Fields::new(file, at..end);
        let kind = fields.u32().ok()?;
        let sizes = [fields.u32().ok()?, fields.u32().ok()?];
        let [data, metadata] = sizes.map(|size| usize::try_from(size).ok());
        // Each part is padded to four bytes, and nothing is lost where the
        // padding of the last is not there.
        let part = |start: usize, size: usize| {
            let stop = start.checked_add(size).filter(|stop| *stop <= end)?;
            Some((start..stop, stop.next_multiple_of(4).min(end)))
        };
        let (data, after) = part(at.checked_add(12)?, data?)?;
        let (metadata, next) = part(after, metadata?)?;
        Some(Block {
            kind,
            data,
            metadata,
            next,
        })
    }

    /// The name of what the block is for, which is what nearly every kind
    /// begins with.
    fn name(&self, file: &[u8]) -> Name {
        Fields::new(file, self.data.clone())
            .name()
            .unwrap_or_default()
    }
}

impl<'a> Scene<'a> {
    /// Reads what a U3D file declares.
    ///
    /// Bytes that do not begin with a file header are no scene. Whatever is
    /// wrong after it is passed over, with a [`Warning`].
    ///
    /// ```
    /// use tinker_pdf_3d::{Scene, SceneError};
    ///
    /// // A header and nothing after it: the world, with nothing in it.
    /// let header = [
    ///     [0x55, 0x33, 0x44, 0x00], [24, 0, 0, 0], [0, 0, 0, 0],
    ///     [0, 0, 0, 0], [0, 0, 0, 0], [36, 0, 0, 0],
    ///     [36, 0, 0, 0], [0, 0, 0, 0], [106, 0, 0, 0],
    /// ].concat();
    /// let scene = Scene::parse(&header[..])?;
    /// assert!(scene.nodes.is_empty() && scene.warnings.is_empty());
    /// assert!(scene.instances().places.is_empty());
    ///
    /// assert_eq!(Scene::parse(&b"%PDF-1.7"[..]).err(), Some(SceneError::NoHeader));
    /// # Ok::<(), SceneError>(())
    /// ```
    pub fn parse(bytes: impl Into<Cow<'a, [u8]>>) -> Result<Scene<'a>, SceneError> {
        let bytes = bytes.into();
        let mut reader = Reader {
            file: &bytes,
            scene: Scene::new(Cow::Borrowed(&[])),
            extensions: BTreeMap::new(),
            unread: BTreeSet::new(),
        };
        let first = Block::at(&bytes, 0, bytes.len())
            .filter(|block| block.kind == kind::HEADER)
            .ok_or(SceneError::NoHeader)?;
        let size = reader.header(&first).map_err(|_| SceneError::NoHeader)?;
        let mut at = first.next;
        // What follows the end the file states is not the file's.
        while at < bytes.len() && at as u64 != size {
            let Some(block) = Block::at(&bytes, at, bytes.len()) else {
                if (at as u64) < size {
                    reader.scene.warnings.push(Warning::CutOff { at });
                }
                break;
            };
            reader.block(&block);
            at = block.next;
        }
        let mut scene = reader.scene;
        scene.check_names();
        scene.bytes = bytes;
        Ok(scene)
    }

    /// Warns of the names nothing answers to and of the nodes that hang from
    /// themselves.
    fn check_names(&mut self) {
        let mut named: BTreeSet<(Kind, &Name)> = BTreeSet::new();
        for (_, node) in self.nodes.iter() {
            named.extend(node.parents.iter().map(|parent| (Kind::Node, &parent.name)));
            match &node.content {
                Content::Group => {}
                Content::Model { resource, .. } => {
                    named.insert((Kind::Model, resource));
                }
                Content::Light { resource } => {
                    named.insert((Kind::Light, resource));
                }
                Content::View { resource, camera } => {
                    named.insert((Kind::View, resource));
                    let panels = camera.backdrops.iter().chain(&camera.overlays);
                    named.extend(panels.map(|panel| (Kind::Texture, &panel.texture)));
                }
            }
        }
        let chains = self.nodes.iter().flat_map(|(_, node)| &node.modifiers);
        let models = self.models.iter().flat_map(|(_, model)| &model.modifiers);
        for modifier in chains.chain(models) {
            match modifier {
                Modifier::Shading(shading) => {
                    named.extend(
                        shading
                            .parts
                            .iter()
                            .flatten()
                            .map(|name| (Kind::Shader, name)),
                    );
                }
                Modifier::Animation(animation) => {
                    named.extend(
                        animation
                            .motions
                            .iter()
                            .map(|one| (Kind::Motion, &one.motion)),
                    );
                }
                _ => {}
            }
        }
        for (_, view) in self.views.iter() {
            named.extend(view.passes.iter().map(|name| (Kind::Node, name)));
        }
        for (_, shader) in self.shaders.iter() {
            named.insert((Kind::Material, &shader.material));
            named.extend(
                shader
                    .textures
                    .iter()
                    .map(|one| (Kind::Texture, &one.texture)),
            );
        }
        let missing = named.into_iter().filter(|(kind, name)| {
            // The empty name is the default's own.
            !name.is_empty()
                && match kind {
                    Kind::Node => self.nodes.place(name).is_none(),
                    Kind::Model => self.models.place(name).is_none(),
                    Kind::Light => self.lights.place(name).is_none(),
                    Kind::View => self.views.place(name).is_none(),
                    Kind::Shader => self.shaders.place(name).is_none(),
                    Kind::Material => self.materials.place(name).is_none(),
                    Kind::Texture => self.textures.place(name).is_none(),
                    Kind::Motion => self.motions.place(name).is_none(),
                }
        });
        let mut warnings: Vec<Warning> = missing
            .map(|(kind, name)| Warning::Missing {
                kind,
                name: name.clone(),
            })
            .collect();
        warnings.extend(self.circles().into_iter().filter_map(|node| {
            let (name, _) = self.nodes.at(node)?;
            Some(Warning::Circle { node: name.clone() })
        }));
        self.warnings.append(&mut warnings);
    }

    /// The nodes a circle comes back to, each once.
    fn circles(&self) -> BTreeSet<usize> {
        #[derive(Clone, Copy, PartialEq)]
        enum Seen {
            No,
            OnTheWay,
            Done,
        }
        let links = self.links();
        let below = |node: usize| links.from_node.get(node).map(Vec::as_slice).unwrap_or(&[]);
        let mut seen = vec![Seen::No; self.nodes.len()];
        let mut found = BTreeSet::new();
        for start in 0..self.nodes.len() {
            if seen.get(start) != Some(&Seen::No) {
                continue;
            }
            seen[start] = Seen::OnTheWay;
            let mut open = vec![(start, below(start).iter())];
            while let Some((node, next)) = open.last_mut() {
                match next.next() {
                    Some(link) => match seen.get(link.node) {
                        Some(Seen::No) => {
                            seen[link.node] = Seen::OnTheWay;
                            open.push((link.node, below(link.node).iter()));
                        }
                        Some(Seen::OnTheWay) => {
                            found.insert(link.node);
                        }
                        Some(Seen::Done) | None => {}
                    },
                    None => {
                        seen[*node] = Seen::Done;
                        open.pop();
                    }
                }
            }
        }
        found
    }

    /// The tracks of a motion, in the order of the file.
    pub fn tracks(&self, motion: &Motion, budget: &mut Budget) -> Result<Vec<Track>, Refused> {
        budget.one(|budget| self.all_tracks(motion, budget))
    }

    fn all_tracks(&self, motion: &Motion, budget: &mut Budget) -> Result<Vec<Track>, Refused> {
        let data = self.bytes.get(motion.data.clone()).unwrap_or(&[]);
        let mut bits = Bits::new(data, self.plain, budget);
        let mut tracks = Vec::new();
        for _ in 0..motion.tracks {
            bits.budget.keep::<Track>()?;
            let name = bits.name()?;
            let count = bits.u32()?;
            let [displacement, scale] = bits.floats()?;
            let steps = FrameSteps {
                time: motion.time_step,
                rotation: motion.rotation_step,
                displacement,
                scale,
            };
            let mut frames: Vec<KeyFrame> = Vec::new();
            for at in 0..count {
                bits.budget.keep::<KeyFrame>()?;
                // The first frame and the last are written whole, the others by
                // how they differ from the one before (9.8.6.5.5).
                let frame = match frames.last() {
                    Some(before) if at + 1 < count => steps.next(&mut bits, before)?,
                    _ => KeyFrame {
                        time: bits.f32()?,
                        displacement: bits.floats()?,
                        rotation: bits.floats()?,
                        scale: bits.floats()?,
                    },
                };
                frames.push(frame);
            }
            tracks.push(Track { name, frames });
        }
        Ok(tracks)
    }

    /// The weights of the bones that move each position of a shape.
    pub fn weights(&self, weights: &BoneWeights, budget: &mut Budget) -> Result<Weights, Refused> {
        budget.one(|budget| self.all_weights(weights, budget))
    }

    fn all_weights(&self, weights: &BoneWeights, budget: &mut Budget) -> Result<Weights, Refused> {
        // The contexts of 9.7.4.6.
        const COUNT: Context = Context(0);
        const BONE: Context = Context(1);
        const WEIGHT: Context = Context(2);
        let data = self.bytes.get(weights.data.clone()).unwrap_or(&[]);
        let mut bits = Bits::new(data, self.plain, budget);
        let mut found = Weights::default();
        for _ in 0..weights.positions {
            let first = found.all.len();
            for _ in 0..bits.adaptive_u32(COUNT)? {
                bits.budget.keep::<Weight>()?;
                found.all.push(Weight {
                    bone: bits.adaptive_u32(BONE)?,
                    weight: 0.0,
                });
            }
            // The last bone has what the others leave of one.
            let mut left = 1.0;
            if let Some((last, others)) = found.all.get_mut(first..).and_then(<[_]>::split_last_mut)
            {
                for one in others {
                    let weight = f64::from(bits.adaptive_u32(WEIGHT)?) * f64::from(weights.step);
                    one.weight = weight as f32;
                    left -= weight;
                }
                last.weight = left as f32;
            }
            bits.budget.keep::<u32>()?;
            found.ends.push(found.all.len() as u32);
        }
        Ok(found)
    }
}

/// A number the file writes as so many steps from where it was expected
/// (clause 5's inverse quantisation).
pub(crate) fn stepped(expected: f32, negative: bool, steps: u32, step: f32) -> f32 {
    let by = f64::from(steps) * f64::from(step);
    let by = if negative { -by } else { by };
    (f64::from(expected) + by) as f32
}

/// What a step of each number of a track's frames is worth.
struct FrameSteps {
    time: f32,
    rotation: f32,
    displacement: f32,
    scale: f32,
}

impl FrameSteps {
    /// The frame after `before`, by how it differs from it (9.8.6.5.5.5 to
    /// 9.8.6.5.5.8).
    fn next(&self, bits: &mut Bits<'_>, before: &KeyFrame) -> Result<KeyFrame, Refused> {
        const TIME: [Context; 2] = [Context(0), Context(1)];
        const DISPLACEMENT: [Context; 2] = [Context(2), Context(3)];
        const ROTATION: [Context; 2] = [Context(4), Context(5)];
        const SCALE: [Context; 2] = [Context(6), Context(7)];
        fn moved(
            bits: &mut Bits<'_>,
            [sign, size]: [Context; 2],
            from: [f32; 3],
            step: f32,
        ) -> Result<[f32; 3], Refused> {
            let signs = bits.adaptive_u8(sign)?;
            let mut to = from;
            for (axis, one) in to.iter_mut().enumerate() {
                let steps = bits.adaptive_u32(size)?;
                *one = stepped(*one, signs >> axis & 1 != 0, steps, step);
            }
            Ok(to)
        }

        let sign = bits.adaptive_u8(TIME[0])?;
        let steps = bits.adaptive_u32(TIME[1])?;
        let time = stepped(before.time, sign & 1 != 0, steps, self.time);
        let displacement = moved(bits, DISPLACEMENT, before.displacement, self.displacement)?;

        // The turn from the frame before, whose real part is what the other
        // three leave of one.
        let signs = bits.adaptive_u8(ROTATION[0])?;
        let mut turn = [0.0; 4];
        let mut left = 1.0;
        for (at, one) in turn.iter_mut().enumerate().skip(1) {
            let steps = bits.adaptive_u32(ROTATION[1])?;
            *one = f64::from(stepped(0.0, signs >> at & 1 != 0, steps, self.rotation));
            left -= *one * *one;
        }
        let real = left.max(0.0).sqrt();
        turn[0] = if signs & 1 != 0 { -real } else { real };
        let rotation = turned(before.rotation.map(f64::from), turn).map(|part| part as f32);

        let scale = moved(bits, SCALE, before.scale, self.scale)?;
        Ok(KeyFrame {
            time,
            displacement,
            rotation,
            scale,
        })
    }
}

/// The product of two quaternions, the real part of each first.
fn turned(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    [
        a[0] * b[0] - a[1] * b[1] - a[2] * b[2] - a[3] * b[3],
        a[0] * b[1] + a[1] * b[0] + a[2] * b[3] - a[3] * b[2],
        a[0] * b[2] - a[1] * b[3] + a[2] * b[0] + a[3] * b[1],
        a[0] * b[3] + a[1] * b[2] - a[2] * b[1] + a[3] * b[0],
    ]
}

/// A file on its way into a scene.
struct Reader<'b, 'a> {
    file: &'b [u8],
    scene: Scene<'a>,
    /// The extension that declares each kind of block an extension does.
    extensions: BTreeMap<u32, Name>,
    /// The kinds passed over so far.
    unread: BTreeSet<u32>,
}

/// What a chain is the chain of: whatever its first block declares.
enum Subject {
    Node(Node),
    Model(Model),
    Texture(Texture),
}

impl Reader<'_, '_> {
    fn fields(&self, block: &Block) -> Fields<'_> {
        Fields::new(self.file, block.data.clone())
    }

    /// The file header (9.4.1), and the size it says the file has.
    fn header(&mut self, block: &Block) -> Result<u64, Refused> {
        let mut fields = self.fields(block);
        let version = [fields.i16()?, fields.i16()?];
        let profile = fields.u32()?;
        let _declarations = fields.u32()?;
        let size = fields.u64()?;
        let _encoding = fields.u32()?;
        let units = if profile & 8 != 0 {
            Some(fields.f64()?)
        } else {
            None
        };
        let metadata = self.metadata(block);
        self.scene.version = version;
        self.scene.plain = profile & 4 != 0;
        self.scene.units = units;
        self.scene.metadata = metadata;
        Ok(size)
    }

    /// The keys and values kept with a block (9.2.6).
    fn metadata(&mut self, block: &Block) -> Vec<Metadata> {
        let mut found = Vec::new();
        if block.metadata.is_empty() {
            return found;
        }
        let mut fields = Fields::new(self.file, block.metadata.clone());
        let mut read = || -> Result<(), Refused> {
            for _ in 0..fields.u32()? {
                let attributes = fields.u32()?;
                let key = fields.name()?;
                let value = if attributes & 1 == 0 {
                    fields.name()?.as_bytes().to_vec()
                } else {
                    let mut value = Vec::new();
                    for _ in 0..fields.u32()? {
                        value.push(fields.u8()?);
                    }
                    value
                };
                found.push(Metadata {
                    attributes,
                    key,
                    value,
                });
            }
            Ok(())
        };
        if read().is_err() {
            let warning = Warning::Metadata {
                kind: block.kind,
                name: block.name(self.file),
            };
            self.scene.warnings.push(warning);
        }
        found
    }

    /// One block of the file, wherever it stands but in a chain.
    fn block(&mut self, block: &Block) {
        let read = match block.kind {
            kind::CHAIN => self.chain(block),
            // Priorities order what comes over a slow line, and nothing here
            // does (9.4.4).
            kind::PRIORITY => Ok(()),
            kind::MESH_BASE | kind::MESH_UPDATES | kind::POINTS_MORE | kind::LINES_MORE => {
                self.model_more(block)
            }
            kind::TEXTURE_MORE => self.texture_more(block),
            _ => match self.subject(block) {
                Some(Ok((name, subject))) => {
                    self.declare(name, subject, Vec::new(), Bounds::default(), Vec::new());
                    Ok(())
                }
                Some(Err(reason)) => Err(reason),
                None => self.resource(block),
            },
        };
        self.report(block, read);
    }

    /// Warns of a block that was dropped.
    fn report(&mut self, block: &Block, read: Result<(), Refused>) {
        if let Err(reason) = read {
            let warning = Warning::Block {
                kind: block.kind,
                name: block.name(self.file),
                reason,
            };
            self.scene.warnings.push(warning);
        }
    }

    /// Warns once of each kind of block that is passed over, and gives the
    /// extension it is of.
    fn pass_over(&mut self, kind: u32) -> Name {
        let extension = self.extensions.get(&kind).cloned().unwrap_or_default();
        if self.unread.insert(kind) {
            self.scene.warnings.push(Warning::Unread {
                kind,
                extension: extension.clone(),
            });
        }
        extension
    }

    /// Puts what a chain is of, and what the chain does to it, in its palette.
    fn declare(
        &mut self,
        name: Name,
        subject: Subject,
        modifiers: Vec<Modifier>,
        bounds: Bounds,
        mut metadata: Vec<Metadata>,
    ) {
        let (kind, declared) = match subject {
            Subject::Node(mut node) => {
                node.modifiers = modifiers;
                node.bounds = bounds;
                node.metadata.append(&mut metadata);
                (Kind::Node, self.scene.nodes.declare(name, node))
            }
            Subject::Model(mut model) => {
                model.modifiers = modifiers;
                model.bounds = bounds;
                model.metadata.append(&mut metadata);
                (Kind::Model, self.scene.models.declare(name, model))
            }
            Subject::Texture(mut texture) => {
                texture.modifiers = modifiers;
                texture.metadata.append(&mut metadata);
                (Kind::Texture, self.scene.textures.declare(name, texture))
            }
        };
        self.declared(kind, declared);
    }

    fn declared(&mut self, kind: Kind, declared: bool) {
        if !declared {
            self.scene.warnings.push(Warning::Default { kind });
        }
    }

    /// A modifier chain (9.4.3): a thing and what is done to it, in order.
    fn chain(&mut self, block: &Block) -> Result<(), Refused> {
        let mut fields = self.fields(block);
        let name = fields.name()?;
        let of = fields.u32()?;
        let bounds = fields.bounds()?;
        fields.pad(block.data.start);
        let count = fields.u32()?;
        let end = block.data.end;
        let mut at = fields.rest().start;

        let mut subject = None;
        let mut modifiers = Vec::new();
        for _ in 0..count {
            // A block that runs out of its chain ends the chain there.
            let Some(inner) = Block::at(self.file, at, end) else {
                self.report(block, Err(Refused::CutOff));
                break;
            };
            at = inner.next;
            let read = match self.subject(&inner) {
                Some(Ok((_, first))) => {
                    if subject.is_none() {
                        subject = Some(first);
                        Ok(())
                    } else {
                        // One chain is of one thing.
                        Err(Refused::Broken)
                    }
                }
                Some(Err(reason)) => Err(reason),
                None => self
                    .modifier(&inner)
                    .map(|modifier| modifiers.extend(modifier)),
            };
            self.report(&inner, read);
        }
        // A model may be nothing but what its chain makes, letters or something
        // of an extension's.
        let subject = match (subject, of) {
            (Some(subject), _) => subject,
            (None, 1) if !modifiers.is_empty() => Subject::Model(Model::default()),
            (None, _) => return Err(Refused::Broken),
        };
        let metadata = self.metadata(block);
        self.declare(name, subject, modifiers, bounds, metadata);
        Ok(())
    }

    /// A block that declares what a chain may be of: a node, a shape or a
    /// texture. Nothing where the block is of another kind.
    fn subject(&mut self, block: &Block) -> Option<Result<(Name, Subject), Refused>> {
        let mut fields = self.fields(block);
        let read = match block.kind {
            kind::GROUP_NODE | kind::MODEL_NODE | kind::LIGHT_NODE | kind::VIEW_NODE => {
                node(block.kind, &mut fields).map(|(name, node)| (name, Subject::Node(node)))
            }
            kind::MESH | kind::POINTS | kind::LINES => {
                geometry(block.kind, &mut fields).map(|(name, geometry)| {
                    let model = Model {
                        geometry,
                        ..Model::default()
                    };
                    (name, Subject::Model(model))
                })
            }
            kind::TEXTURE => {
                texture(&mut fields).map(|(name, texture)| (name, Subject::Texture(texture)))
            }
            _ => return None,
        };
        Some(read.map(|(name, mut subject)| {
            let metadata = self.metadata(block);
            match &mut subject {
                Subject::Node(node) => node.metadata = metadata,
                Subject::Model(model) => model.metadata = metadata,
                Subject::Texture(texture) => texture.metadata = metadata,
            }
            (name, subject)
        }))
    }

    /// A block of a chain that does something to what the chain is of. A
    /// resource that stands in a chain for want of anything done to it (9.4.3)
    /// goes to its palette.
    fn modifier(&mut self, block: &Block) -> Result<Option<Modifier>, Refused> {
        let mut fields = self.fields(block);
        Ok(Some(match block.kind {
            kind::GLYPHS => Modifier::Glyphs(glyphs(&mut fields)?),
            kind::SUBDIVISION => Modifier::Subdivision(subdivision(&mut fields)?),
            kind::ANIMATION => Modifier::Animation(animation(&mut fields)?),
            kind::BONE_WEIGHTS => Modifier::BoneWeights(bone_weights(&mut fields)?),
            kind::SHADING => Modifier::Shading(shading(&mut fields)?),
            kind::LEVEL_OF_DETAIL => Modifier::LevelOfDetail(level_of_detail(&mut fields)?),
            kind::LIGHT | kind::VIEW | kind::SHADER | kind::MATERIAL | kind::MOTION => {
                self.resource(block)?;
                return Ok(None);
            }
            kind => Modifier::Unread {
                kind,
                extension: self.pass_over(kind),
            },
        }))
    }

    /// Any other block of a file.
    fn resource(&mut self, block: &Block) -> Result<(), Refused> {
        let mut fields = self.fields(block);
        let (kind, declared) = match block.kind {
            kind::LIGHT => {
                let (name, light) = light(&mut fields)?;
                (Kind::Light, self.scene.lights.declare(name, light))
            }
            kind::VIEW => {
                let (name, view) = view(&mut fields)?;
                (Kind::View, self.scene.views.declare(name, view))
            }
            kind::SHADER => {
                let (name, shader) = shader(&mut fields)?;
                (Kind::Shader, self.scene.shaders.declare(name, shader))
            }
            kind::MATERIAL => {
                let (name, material) = material(&mut fields)?;
                (Kind::Material, self.scene.materials.declare(name, material))
            }
            kind::MOTION => {
                let (name, motion) = motion(&mut fields)?;
                (Kind::Motion, self.scene.motions.declare(name, motion))
            }
            kind::FILE_REFERENCE => {
                let reference = file_reference(&mut fields)?;
                self.scene.references.push(reference);
                return Ok(());
            }
            kind::NEW_OBJECT => {
                let extension = extension(&mut fields)?;
                let kinds = extension.continues.iter().chain([&extension.declares]);
                for kind in kinds {
                    self.extensions.insert(*kind, extension.name.clone());
                }
                self.scene.extensions.push(extension);
                return Ok(());
            }
            other => {
                self.pass_over(other);
                return Ok(());
            }
        };
        self.declared(kind, declared);
        Ok(())
    }

    /// A block that carries a shape on. What it holds is decoded when the shape
    /// is asked for.
    fn model_more(&mut self, block: &Block) -> Result<(), Refused> {
        let mut fields = self.fields(block);
        let name = fields.name()?;
        let _place_in_chain = fields.u32()?;
        let rest = fields.rest();
        let Some(model) = self.scene.models.find_mut(&name) else {
            return self.unheralded(block, name);
        };
        let shape = match block.kind {
            kind::POINTS_MORE => Shape::Points,
            kind::LINES_MORE => Shape::Lines,
            _ => Shape::Mesh,
        };
        if model.geometry.shape != shape {
            return Err(Refused::Broken);
        }
        model.blocks.push((block.kind, rest));
        Ok(())
    }

    /// A block that carries an image of a texture on (9.8.5.2).
    fn texture_more(&mut self, block: &Block) -> Result<(), Refused> {
        let mut fields = self.fields(block);
        let name = fields.name()?;
        let index = fields.u32()? as usize;
        let rest = fields.rest();
        let Some(texture) = self.scene.textures.find_mut(&name) else {
            return self.unheralded(block, name);
        };
        let image = texture.images.get_mut(index).ok_or(Refused::Broken)?;
        match &mut image.source {
            ImageSource::Held(HeldImage {
                bytes: HeldBytes::Parts(parts),
                ..
            }) => {
                parts.push(rest);
                Ok(())
            }
            _ => Err(Refused::Broken),
        }
    }

    fn unheralded(&mut self, block: &Block, name: Name) -> Result<(), Refused> {
        self.scene.warnings.push(Warning::Unheralded {
            kind: block.kind,
            name,
        });
        Ok(())
    }
}

/// What a list the file gives the length of holds.
fn list<'b, T>(
    fields: &mut Fields<'b>,
    one: impl Fn(&mut Fields<'b>) -> Result<T, Refused>,
) -> Result<Vec<T>, Refused> {
    let mut all = Vec::new();
    for _ in 0..fields.u32()? {
        all.push(one(fields)?);
    }
    Ok(all)
}

/// A reference to another file (9.4.2).
fn file_reference(fields: &mut Fields<'_>) -> Result<FileReference, Refused> {
    Ok(FileReference {
        scope: fields.name()?,
        bounds: fields.bounds()?,
        addresses: list(fields, Fields::name)?,
        filters: list(fields, |fields| match fields.u8()? {
            0 => Ok(Filter::Name(fields.name()?)),
            1 => Ok(Filter::Kind(fields.u32()?)),
            // How long another kind is, nobody says.
            _ => Err(Refused::Broken),
        })?,
        collision: match fields.u8()? {
            0 => Collision::Replace,
            1 => Collision::Discard,
            2 => Collision::ScopeAll,
            3 => Collision::ScopeCollided,
            4 => Collision::Number,
            _ => return Err(Refused::Broken),
        },
        world: fields.name()?,
    })
}

/// A new kind of object (9.4.5).
fn extension(fields: &mut Fields<'_>) -> Result<Extension, Refused> {
    let name = fields.name()?;
    let _of = fields.u32()?;
    let mut id = [0; 16];
    for byte in &mut id {
        *byte = fields.u8()?;
    }
    Ok(Extension {
        name,
        id,
        declares: fields.u32()?,
        continues: list(fields, Fields::u32)?,
        vendor: fields.name()?,
        addresses: list(fields, Fields::name)?,
        information: fields.name()?,
    })
}

/// A node of any kind (9.5).
fn node(kind: u32, fields: &mut Fields<'_>) -> Result<(Name, Node), Refused> {
    let name = fields.name()?;
    let parents = list(fields, |fields| {
        Ok(Parent {
            name: fields.name()?,
            matrix: fields.floats()?,
        })
    })?;
    let content = match kind {
        kind::MODEL_NODE => Content::Model {
            resource: fields.name()?,
            sides: match fields.u32()? {
                0 => Sides::Neither,
                1 => Sides::Front,
                2 => Sides::Back,
                _ => Sides::Both,
            },
        },
        kind::LIGHT_NODE => Content::Light {
            resource: fields.name()?,
        },
        kind::VIEW_NODE => Content::View {
            resource: fields.name()?,
            camera: Box::new(camera(fields)?),
        },
        _ => Content::Group,
    };
    let node = Node {
        parents,
        content,
        ..Node::default()
    };
    Ok((name, node))
}

/// The rest of a view node, after its resource's name (9.5.4.4 to 9.5.4.11).
fn camera(fields: &mut Fields<'_>) -> Result<Camera, Refused> {
    let attributes = fields.u32()?;
    let [near, far] = fields.floats()?;
    let panel = |fields: &mut Fields<'_>| {
        Ok(Panel {
            texture: fields.name()?,
            blend: fields.f32()?,
            rotation: fields.f32()?,
            location: fields.floats()?,
            registration: [fields.i32()?, fields.i32()?],
            scale: fields.floats()?,
        })
    };
    Ok(Camera {
        shares: attributes & 1 != 0,
        projection: match attributes >> 1 & 3 {
            0 => Projection::Perspective {
                angle: fields.f32()?,
            },
            1 => Projection::Orthographic {
                height: fields.f32()?,
            },
            2 => Projection::TwoPoint {
                up: fields.floats()?,
            },
            _ => Projection::OnePoint {
                normal: fields.floats()?,
            },
        },
        near,
        far,
        size: fields.floats()?,
        corner: fields.floats()?,
        backdrops: list(fields, panel)?,
        overlays: list(fields, panel)?,
    })
}

/// The declaration of a mesh, a point set or a line set (9.6.1.1, 9.6.2.1,
/// 9.6.3.1).
fn geometry(kind: u32, fields: &mut Fields<'_>) -> Result<(Name, Geometry), Refused> {
    let name = fields.name()?;
    let _place_in_chain = fields.u32()?;
    let shape = match kind {
        kind::POINTS => Shape::Points,
        kind::LINES => Shape::Lines,
        _ => Shape::Mesh,
    };
    let mut geometry = Geometry {
        shape,
        // Of a point set and a line set the word is reserved.
        without_normals: fields.u32()? & 1 != 0 && shape == Shape::Mesh,
        elements: fields.u32()?,
        positions: fields.u32()?,
        normals: fields.u32()?,
        diffuse: fields.u32()?,
        specular: fields.u32()?,
        texture: fields.u32()?,
        parts: list(fields, |fields| {
            let attributes = fields.u32()?;
            Ok(Part {
                diffuse: attributes & 1 != 0,
                specular: attributes & 2 != 0,
                layers: list(fields, Fields::u32)?,
                original: fields.u32()?,
            })
        })?,
        ..Geometry::default()
    };
    geometry.resolutions = match shape {
        Shape::Mesh => [fields.u32()?, fields.u32()?],
        _ => [0, geometry.positions],
    };
    geometry.quality = [fields.u32()?, fields.u32()?, fields.u32()?];
    geometry.steps = Steps {
        position: fields.f32()?,
        normal: fields.f32()?,
        texture: fields.f32()?,
        diffuse: fields.f32()?,
        specular: fields.f32()?,
    };
    // Reserved words, of a point set and a line set.
    let normals: [f32; 3] = fields.floats()?;
    if shape == Shape::Mesh {
        [geometry.crease, geometry.update, geometry.tolerance] = normals;
    }
    geometry.skeleton = list(fields, bone)?;
    Ok((name, geometry))
}

/// A bone (9.6.1.1.6).
fn bone(fields: &mut Fields<'_>) -> Result<Bone, Refused> {
    let name = fields.name()?;
    let parent = fields.name()?;
    let attributes = fields.u32()?;
    let length = fields.f32()?;
    let displacement = fields.floats()?;
    let orientation = fields.floats()?;
    let links = if attributes & 1 != 0 {
        Some((fields.u32()?, fields.f32()?))
    } else {
        None
    };
    let joints = if attributes & 2 != 0 {
        Some([fields.floats()?, fields.floats()?])
    } else {
        None
    };
    let mut limits = [Limit {
        active: false,
        limited: false,
        greatest: 0.0,
        least: 0.0,
    }; 3];
    for (axis, limit) in limits.iter_mut().enumerate() {
        let flags = attributes >> (2 + 2 * axis);
        *limit = Limit {
            active: flags & 1 != 0,
            limited: flags & 2 != 0,
            greatest: fields.f32()?,
            least: fields.f32()?,
        };
    }
    Ok(Bone {
        name,
        parent,
        length,
        displacement,
        orientation,
        links,
        joints,
        limits,
    })
}

/// What every modifier begins with: the name of its chain, its place there and
/// its attributes.
fn attributes(fields: &mut Fields<'_>) -> Result<u32, Refused> {
    fields.name()?;
    fields.u32()?;
    fields.u32()
}

/// A glyph modifier (9.7.1).
fn glyphs(fields: &mut Fields<'_>) -> Result<Glyphs, Refused> {
    let attributes = attributes(fields)?;
    Ok(Glyphs {
        billboard: attributes & 1 != 0,
        one_shading: attributes & 2 != 0,
        commands: list(fields, |fields| {
            Ok(match fields.u32()? {
                0 => GlyphCommand::StartString,
                1 => GlyphCommand::StartGlyph,
                2 => GlyphCommand::StartPath,
                3 => GlyphCommand::MoveTo(fields.floats()?),
                4 => GlyphCommand::LineTo(fields.floats()?),
                5 => {
                    let [first, second, end] =
                        [fields.floats()?, fields.floats()?, fields.floats()?];
                    GlyphCommand::CurveTo([first, second, end])
                }
                6 => GlyphCommand::EndPath,
                7 => GlyphCommand::EndGlyph(fields.floats()?),
                8 => GlyphCommand::EndString,
                // How many numbers another has, nobody says.
                _ => return Err(Refused::Broken),
            })
        })?,
        matrix: fields.floats()?,
    })
}

/// A subdivision modifier (9.7.2).
fn subdivision(fields: &mut Fields<'_>) -> Result<Subdivision, Refused> {
    let attributes = attributes(fields)?;
    Ok(Subdivision {
        enabled: attributes & 1 != 0,
        adaptive: attributes & 2 != 0,
        depth: fields.u32()?,
        tension: fields.f32()?,
        error: fields.f32()?,
    })
}

/// An animation modifier (9.7.3).
fn animation(fields: &mut Fields<'_>) -> Result<Animation, Refused> {
    let attributes = attributes(fields)?;
    Ok(Animation {
        playing: attributes & 1 != 0,
        root_locked: attributes & 2 != 0,
        single_track: attributes & 4 != 0,
        blended: attributes & 8 != 0,
        time_scale: fields.f32()?,
        motions: list(fields, |fields| {
            let motion = fields.name()?;
            let attributes = fields.u32()?;
            Ok(MotionUse {
                motion,
                repeated: attributes & 1 != 0,
                synchronised: attributes & 2 != 0,
                offset: fields.f32()?,
                time_scale: fields.f32()?,
            })
        })?,
        blend_time: fields.f32()?,
    })
}

/// A bone weight modifier (9.7.4), whose weights are decoded when they are
/// asked for.
fn bone_weights(fields: &mut Fields<'_>) -> Result<BoneWeights, Refused> {
    let attributes = attributes(fields)?;
    Ok(BoneWeights {
        mesh: attributes & 1 != 0,
        lines: attributes & 2 != 0,
        points: attributes & 4 != 0,
        step: fields.f32()?,
        positions: fields.u32()?,
        data: fields.rest(),
    })
}

/// A shading modifier (9.7.5).
fn shading(fields: &mut Fields<'_>) -> Result<Shading, Refused> {
    let attributes = attributes(fields)?;
    Ok(Shading {
        mesh: attributes & 1 != 0,
        lines: attributes & 2 != 0,
        points: attributes & 4 != 0,
        glyphs: attributes & 8 != 0,
        parts: list(fields, |fields| list(fields, Fields::name))?,
    })
}

/// A level-of-detail modifier (9.7.6).
fn level_of_detail(fields: &mut Fields<'_>) -> Result<LevelOfDetail, Refused> {
    let attributes = attributes(fields)?;
    Ok(LevelOfDetail {
        automatic: attributes & 1 != 0,
        bias: fields.f32()?,
        level: fields.f32()?,
    })
}

/// A light (9.8.1).
fn light(fields: &mut Fields<'_>) -> Result<(Name, Light), Refused> {
    let name = fields.name()?;
    let attributes = fields.u32()?;
    let source = fields.u8()?;
    let colour = fields.floats()?;
    let _reserved = fields.f32()?;
    let attenuation = fields.floats()?;
    let angle = fields.f32()?;
    let light = Light {
        enabled: attributes & 1 != 0,
        specular: attributes & 2 != 0,
        source: match source {
            1 => LightSource::Directional,
            2 => LightSource::Point,
            3 => LightSource::Spot {
                angle,
                smooth: attributes & 4 != 0,
            },
            _ => LightSource::Ambient,
        },
        colour,
        attenuation,
        intensity: fields.f32()?,
    };
    Ok((name, light))
}

/// A view resource (9.8.2).
fn view(fields: &mut Fields<'_>) -> Result<(Name, View), Refused> {
    let name = fields.name()?;
    let passes = list(fields, Fields::name)?;
    let attributes = fields.u32()?;
    let curve = match fields.u32()? {
        0 => Some(FogCurve::Linear),
        1 => Some(FogCurve::Exponential),
        2 => Some(FogCurve::Square),
        _ => None,
    };
    let colour = fields.floats()?;
    let [near, far] = fields.floats()?;
    let fog = curve.filter(|_| attributes & 1 != 0).map(|curve| Fog {
        curve,
        colour,
        near,
        far,
    });
    Ok((name, View { passes, fog }))
}

/// A lit texture shader (9.8.3).
fn shader(fields: &mut Fields<'_>) -> Result<(Name, Shader), Refused> {
    let name = fields.name()?;
    let attributes = fields.u32()?;
    let alpha_reference = fields.f32()?;
    let alpha_test = match fields.u32()? {
        0x610 => AlphaTest::Never,
        0x611 => AlphaTest::Less,
        0x612 => AlphaTest::Greater,
        0x613 => AlphaTest::Equal,
        0x614 => AlphaTest::NotEqual,
        0x615 => AlphaTest::LessOrEqual,
        0x616 => AlphaTest::GreaterOrEqual,
        _ => AlphaTest::Always,
    };
    let blend = match fields.u32()? {
        0x604 => Blend::Add,
        0x605 => Blend::Multiply,
        0x607 => Blend::InverseAlpha,
        _ => Blend::Alpha,
    };
    let passes = fields.u32()?;
    let channels = fields.u32()?;
    let alphas = fields.u32()?;
    let material = fields.name()?;
    let mut textures = Vec::new();
    for layer in (0..8).filter(|layer| channels >> layer & 1 != 0) {
        textures.push(TextureUse {
            layer,
            texture: fields.name()?,
            alpha: alphas >> layer & 1 != 0,
            intensity: fields.f32()?,
            blend: match fields.u8()? {
                1 => TextureBlend::Add,
                2 => TextureBlend::Replace,
                3 => TextureBlend::Blend,
                _ => TextureBlend::Multiply,
            },
            by_constant: fields.u8()? == 1,
            constant: fields.f32()?,
            mapping: match fields.u8()? {
                1 => TextureMapping::Planar,
                2 => TextureMapping::Cylindrical,
                3 => TextureMapping::Spherical,
                4 => TextureMapping::Reflection,
                _ => TextureMapping::Own,
            },
            matrix: fields.floats()?,
            wrap: fields.floats()?,
            repeated: {
                let repeated = fields.u8()?;
                [repeated & 1 != 0, repeated & 2 != 0]
            },
        });
    }
    let shader = Shader {
        lit: attributes & 1 != 0,
        vertex_colours: attributes & 4 != 0,
        alpha_tested: attributes & 2 != 0,
        alpha_test,
        alpha_reference,
        blend,
        passes,
        material,
        textures,
    };
    Ok((name, shader))
}

/// A material (9.8.4).
fn material(fields: &mut Fields<'_>) -> Result<(Name, Material), Refused> {
    let name = fields.name()?;
    let given = fields.u32()?;
    let [ambient, diffuse, specular, emissive] = [
        fields.floats()?,
        fields.floats()?,
        fields.floats()?,
        fields.floats()?,
    ];
    let [reflectivity, opacity] = fields.floats()?;
    let material = Material {
        ambient: (given & 1 != 0).then_some(ambient),
        diffuse: (given & 2 != 0).then_some(diffuse),
        specular: (given & 4 != 0).then_some(specular),
        emissive: (given & 8 != 0).then_some(emissive),
        reflectivity: (given & 0x10 != 0).then_some(reflectivity),
        opacity: (given & 0x20 != 0).then_some(opacity),
    };
    Ok((name, material))
}

/// A texture's declaration (9.8.5.1).
fn texture(fields: &mut Fields<'_>) -> Result<(Name, Texture), Refused> {
    let name = fields.name()?;
    let height = fields.u32()?;
    let width = fields.u32()?;
    let channels = match fields.u8()? {
        0x01 => TextureChannels::Alpha,
        0x0F => TextureChannels::Rgba,
        0x10 => TextureChannels::Grey,
        0x11 => TextureChannels::GreyAlpha,
        _ => TextureChannels::Rgb,
    };
    let images = list(fields, |fields| {
        let format = match fields.u8()? {
            1 => ImageFormat::Jpeg,
            2 => ImageFormat::Png,
            3 => ImageFormat::GreyJpeg,
            4 => ImageFormat::Tiff,
            other => ImageFormat::Other(other),
        };
        let channels = fields.u8()?;
        let source = if fields.u16()? & 1 == 0 {
            ImageSource::Held(HeldImage {
                stated: fields.u32()?,
                bytes: HeldBytes::Parts(Vec::new()),
            })
        } else {
            ImageSource::Addresses(list(fields, Fields::name)?)
        };
        Ok(TextureImage {
            format,
            channels,
            source,
        })
    })?;
    let texture = Texture {
        width,
        height,
        channels,
        images,
        modifiers: Vec::new(),
        metadata: Vec::new(),
    };
    Ok((name, texture))
}

/// A motion (9.8.6), whose tracks are decoded when they are asked for.
fn motion(fields: &mut Fields<'_>) -> Result<(Name, Motion), Refused> {
    let name = fields.name()?;
    let motion = Motion {
        tracks: fields.u32()?,
        time_step: fields.f32()?,
        rotation_step: fields.f32()?,
        data: fields.rest(),
    };
    Ok((name, motion))
}

#[cfg(test)]
mod tests;
