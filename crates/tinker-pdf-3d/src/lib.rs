//! 3D artwork: a stream's bytes in, a scene out.
//!
//! Design documentation: `docs/design/3d.md`.
//!
//! **A leaf** (ruling 8): it reads what a 3D annotation's stream carries, the
//! Universal 3D format of ECMA-363, and knows nothing of the annotation, the
//! views a document gives of the artwork or the page it is put on. It holds no
//! `unsafe` and no third-party crate.
//!
//! [`Scene::parse`] reads what a file declares: its nodes, and by name the
//! models, lights, views, shaders, materials, textures and motions they use.
//! [`Scene::instances`] gives every place a node stands, and [`Scene::placed`]
//! every model where it stands, its mesh decoded. What a file keeps compressed
//! is decoded when it is asked for, under a [`Budget`] of the caller's, since the
//! size of a file bounds neither what it decodes to nor how long that takes.

#![forbid(unsafe_code)]

mod bits;
mod budget;
mod clod;
mod facet;
mod lighting;
mod mode;
mod pose;
mod raster;
mod scene;
mod shown;
mod surface;
mod texture;
mod u3d;
#[cfg(test)]
mod write;

pub use budget::{Budget, MAX_DECODED_BYTES, MAX_DECODE_STEPS, MAX_DRAWN_SAMPLES};
pub use clod::{Corner, Mesh};
pub use lighting::LightingScheme;
pub use mode::{RenderMode, RenderStyle};
pub use pose::NodeOverride;
pub use raster::{Picture, Section, Shot, Staged, Viewpoint};
pub use scene::{
    AlphaTest, Animation, Blend, Bone, BoneWeights, Bounds, Camera, Collision, Content, Extension,
    FileReference, Filter, Fog, FogCurve, Geometry, GlyphCommand, Glyphs, HeldImage, ImageFormat,
    ImageSource, Instance, Instances, KeyFrame, Kind, LevelOfDetail, Light, LightSource, Limit,
    Material, Matrix, Metadata, Model, Modifier, Motion, MotionUse, Name, Node, Palette, Panel,
    Parent, Part, Projection, Refused, Scene, SceneError, Shader, Shading, Shape, Sides, Sphere,
    Steps, Subdivision, Texture, TextureBlend, TextureChannels, TextureImage, TextureMapping,
    TextureUse, Track, View, Warning, Weight, Weights, IDENTITY, MAX_INSTANCES,
};
pub use shown::{Placed, Placement, Shown};
pub use texture::Image;
#[doc(hidden)]
pub use texture::ImageDecoder;
