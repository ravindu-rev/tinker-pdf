//! What a stream of artwork holds, and what of it can be decoded and drawn.
//!
//! [`Artwork::scene`](super::Artwork::scene) reads one out of a document, and
//! [`Scene::parse`] out of the bytes of a file. What a file declares it keeps by
//! name, and a mesh, a motion or an image is decoded when it is asked for, under a
//! [`Budget`].
//!
//! # Where things stand
//!
//! ```
//! # let file = b"U3D\0\x18\0\0\0\0\0\0\0\0\0\x03\0\x04\0\0\0\xD8\0\0\0\xD8\0\0\0\0\0\0\0j\0\0\0\
//! #     !\xFF\xFF\xFFK\0\0\0\0\0\0\0\x03\0box\x01\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\
//! #     \0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0 A\0\0\0\0\0\0\0\0\
//! #     \0\0\x80?\0!\xFF\xFF\xFFN\0\0\0\0\0\0\0\x03\0lid\x01\0\0\0\x03\0box\0\0\x80?\0\0\0\0\0\
//! #     \0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0\0\
//! #     \0\0\0\0\0\0\0\xA0@\0\0\x80?\0\0";
//! use tinker_pdf::three_d::scene::{Content, Instance, Name, Node, Parent, Scene};
//! use tinker_pdf::three_d::scene::{IDENTITY, MAX_INSTANCES};
//!
//! // A box that is moved by ten along the first axis, and its lid, five above it.
//! let scene = Scene::parse(&file[..])?;
//! let names: Vec<&Name> = scene.nodes.iter().map(|(name, _)| name).collect();
//! assert_eq!((names[0].text(), names[1].as_bytes()), ("box".into(), &b"lid"[..]));
//! let lid: &Node = scene.nodes.get("lid");
//! let Parent { name, matrix } = &lid.parents[0];
//! assert!(name == names[0] && *matrix != IDENTITY && lid.content == Content::Group);
//! // Where the lid is in the world: the fourth column of a matrix is how far it moves things.
//! let found = scene.instances();
//! let place: &Instance = &found.places[1];
//! assert_eq!(place.to_world[12..15], [10.0, 0.0, 5.0]);
//! assert!(place.parent == Some(0) && !found.cut && found.places.len() <= MAX_INSTANCES);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # What is held by name
//!
//! ```
//! # let file = b"U3D\0\x18\0\0\0\0\0\0\0\0\0\x03\0\x04\0\0\0\xD8\0\0\0\xD8\0\0\0\0\0\0\0j\0\0\0\
//! #     !\xFF\xFF\xFFK\0\0\0\0\0\0\0\x03\0box\x01\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\
//! #     \0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0 A\0\0\0\0\0\0\0\0\
//! #     \0\0\x80?\0!\xFF\xFF\xFFN\0\0\0\0\0\0\0\x03\0lid\x01\0\0\0\x03\0box\0\0\x80?\0\0\0\0\0\
//! #     \0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0\0\
//! #     \0\0\0\0\0\0\0\xA0@\0\0\x80?\0\0";
//! use tinker_pdf::three_d::scene::{Name, Node, Palette, Scene};
//!
//! let mut scene: Scene<'static> = Scene::parse(&file[..])?.into_owned();
//! let nodes: &mut Palette<Node> = &mut scene.nodes;
//! assert_eq!((nodes.len(), nodes.is_empty(), nodes.place("lid")), (2, false, Some(1)));
//! let lid = Name::from_bytes(b"lid".to_vec());
//! assert!(!lid.is_empty() && nodes.at(1).is_some_and(|(name, _)| *name == lid));
//! // Two higher than the file has it.
//! nodes.find_mut(&lid).ok_or("there is a lid")?.parents[0].matrix[14] += 2.0;
//! // What a name stands for that nothing has: for a node that is the world.
//! assert!(nodes.find("hinge").is_none() && nodes.get("hinge") == nodes.default_entry());
//! assert_eq!(scene.instances().places[1].to_world[14], 7.0);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # Models and their meshes
//!
//! ```
//! # let file = b"U3D\0\x18\0\0\0\0\0\0\0\0\0\x03\0\x04\0\0\0X\x02\0\0X\x02\0\0\0\0\0\0j\0\0\0\
//! #     \x14\xFF\xFF\xFF\xA8\0\0\0\0\0\0\0\x05\0sheet\0\0\0\0\0\0\0\0\0\x02\0\0\0\"\xFF\xFF\xFF\
//! #     Y\0\0\0\0\0\0\0\x05\0sheet\x01\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\
//! #     \x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\
//! #     \x06\0square\x03\0\0\0\0\0\0E\xFF\xFF\xFF\x1E\0\0\0\0\0\0\0\x05\0sheet\x01\0\0\0\x01\0\
//! #     \0\0\x01\0\0\0\x01\0\0\0\x05\0paint\0\01\xFF\xFF\xFFp\0\0\0\0\0\0\0\x06\0square\0\0\0\0\
//! #     \x01\0\0\0\x02\0\0\0\x04\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x01\0\0\0\0\0\0\0\0\0\0\
//! #     \0\0\0\0\0\x04\0\0\0\x04\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\0\x80?\0\0\x80?\0\0\
//! #     \x80?\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0;\xFF\xFF\xFFt\0\0\0\0\0\0\0\x06\0square\
//! #     \0\0\0\0\x02\0\0\0\x04\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80\xBF\0\0\0\0\0\0\
//! #     \x80\xBF\0\0\x80?\0\0\0\0\0\0\x80\xBF\0\0\x80?\0\0\0\0\0\0\x80?\0\0\x80\xBF\0\0\0\0\0\0\
//! #     \x80?\0\0\0\0\0\0\0\0\x01\0\0\0\x02\0\0\0\0\0\0\0\0\0\0\0\x02\0\0\0\x03\0\0\0S\xFF\xFF\
//! #     \xFF(\0\0\0\0\0\0\0\x05\0paint\0\0\0\0\0\0\0\0\x17\x06\0\0\x06\x06\0\0\x01\0\0\0\0\0\0\
//! #     \0\0\0\0\0\x03\0redT\xFF\xFF\xFFA\0\0\0\0\0\0\0\x03\0red\"\0\0\0\0\0\0\0\0\0\0\0\0\0\0\
//! #     \0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\
//! #     \x80?\0\0\0";
//! use tinker_pdf::three_d::scene::{Budget, Corner, Geometry, Mesh, Model, Part, Scene};
//! use tinker_pdf::three_d::scene::{Shape, Steps};
//!
//! // A square of two triangles, none of whose corners has a colour or a texture.
//! let scene = Scene::parse(&file[..])?;
//! let square: &Model = scene.models.get("square");
//! let Geometry { shape, elements, parts, resolutions, steps, .. } = &square.geometry;
//! let (Part { layers, .. }, Steps { position, .. }) = (&parts[0], steps);
//! assert_eq!((*shape, *elements, layers.len(), *position), (Shape::Mesh, 2, 0, 1.0));
//! let mesh: Mesh = scene.mesh(square, resolutions[1], &mut Budget::new())?;
//! assert_eq!((mesh.len(), mesh.corners(), mesh.part(1)), (2, 3, Some(0)));
//! let last: Corner<'_> = mesh.corner(1, 2).ok_or("it has two of three corners")?;
//! assert_eq!(mesh.positions[last.position as usize], [-1.0, 0.0, 1.0]);
//! assert!(!mesh.is_empty() && mesh.stopped.is_none());
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # What a node shows
//!
//! ```
//! # let file = b"U3D\0\x18\0\0\0\0\0\0\0\0\0\x03\0\x04\0\0\0X\x02\0\0X\x02\0\0\0\0\0\0j\0\0\0\
//! #     \x14\xFF\xFF\xFF\xA8\0\0\0\0\0\0\0\x05\0sheet\0\0\0\0\0\0\0\0\0\x02\0\0\0\"\xFF\xFF\xFF\
//! #     Y\0\0\0\0\0\0\0\x05\0sheet\x01\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\
//! #     \x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\
//! #     \x06\0square\x03\0\0\0\0\0\0E\xFF\xFF\xFF\x1E\0\0\0\0\0\0\0\x05\0sheet\x01\0\0\0\x01\0\
//! #     \0\0\x01\0\0\0\x01\0\0\0\x05\0paint\0\01\xFF\xFF\xFFp\0\0\0\0\0\0\0\x06\0square\0\0\0\0\
//! #     \x01\0\0\0\x02\0\0\0\x04\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x01\0\0\0\0\0\0\0\0\0\0\
//! #     \0\0\0\0\0\x04\0\0\0\x04\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\0\x80?\0\0\x80?\0\0\
//! #     \x80?\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0;\xFF\xFF\xFFt\0\0\0\0\0\0\0\x06\0square\
//! #     \0\0\0\0\x02\0\0\0\x04\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80\xBF\0\0\0\0\0\0\
//! #     \x80\xBF\0\0\x80?\0\0\0\0\0\0\x80\xBF\0\0\x80?\0\0\0\0\0\0\x80?\0\0\x80\xBF\0\0\0\0\0\0\
//! #     \x80?\0\0\0\0\0\0\0\0\x01\0\0\0\x02\0\0\0\0\0\0\0\0\0\0\0\x02\0\0\0\x03\0\0\0S\xFF\xFF\
//! #     \xFF(\0\0\0\0\0\0\0\x05\0paint\0\0\0\0\0\0\0\0\x17\x06\0\0\x06\x06\0\0\x01\0\0\0\0\0\0\
//! #     \0\0\0\0\0\x03\0redT\xFF\xFF\xFFA\0\0\0\0\0\0\0\x03\0red\"\0\0\0\0\0\0\0\0\0\0\0\0\0\0\
//! #     \0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\
//! #     \x80?\0\0\0";
//! use tinker_pdf::three_d::scene::{Budget, Content, Modifier, Placed, Placement, Scene};
//! use tinker_pdf::three_d::scene::{Shading, Shown, Sides};
//!
//! let scene = Scene::parse(&file[..])?;
//! let placement: Placement<'_> = scene.placed(&mut Budget::new());
//! let [Placed { node, shown, mesh, .. }] = &placement.models[..] else { panic!("one model") };
//! assert_eq!((node.text(), shown.name.text()), ("sheet".into(), "square".into()));
//! assert_eq!(mesh.as_ref().map(|mesh| mesh.len()), Ok(2));
//! // The shader that draws its one part, and what of its node says so.
//! assert_eq!(shown.shaders(0)[0].text(), "paint");
//! let sheet = scene.nodes.get(node);
//! let Modifier::Shading(Shading { parts, .. }) = &sheet.modifiers[0] else { panic!("shaders") };
//! assert_eq!(parts[0], shown.shaders(0));
//! assert!(matches!(sheet.content, Content::Model { sides: Sides::Both, .. }));
//! // The same without its mesh, which it says the resolution of.
//! let alone: Shown<'_> = scene.shown(sheet).ok_or("it shows a model")?;
//! let mesh = scene.mesh(alone.model, alone.resolution, &mut Budget::new())?;
//! assert_eq!(mesh.positions.len(), 4);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # Surfaces
//!
//! ```
//! # let file = b"U3D\0\x18\0\0\0\0\0\0\0\0\0\x03\0\x04\0\0\0\x94\x01\0\0\x94\x01\0\0\0\0\0\0j\0\
//! #     \0\0S\xFF\xFF\xFF\xBA\0\0\0\0\0\0\0\x04\0wall\0\0\0\0\0\0\0\0\x17\x06\0\0\x06\x06\0\0\
//! #     \x01\0\0\0\x01\0\0\0\0\0\0\0\x03\0red\x05\0paper\0\0\x80?\x02\0\0\0\0\0\x01\0\0\x80?\0\
//! #     \0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\0\0\
//! #     \0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\
//! #     \0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\x03\0\
//! #     \0T\xFF\xFF\xFFA\0\0\0\0\0\0\0\x03\0red\"\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\0\0\
//! #     \0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\0\0U\xFF\
//! #     \xFF\xFF/\0\0\0\0\0\0\0\x05\0paper\x02\0\0\0\x02\0\0\0\x0E\x02\0\0\0\x02\x0E\0\0\x04\0\
//! #     \0\0\x01\x0E\x01\0\x01\0\0\0\t\0paper.jpg\0\\\xFF\xFF\xFF\x0F\0\0\0\0\0\0\0\x05\0paper\
//! #     \0\0\0\0\x89PNG\0";
//! use tinker_pdf::three_d::scene::{AlphaTest, Blend, Material, Scene, Shader};
//! use tinker_pdf::three_d::scene::{TextureBlend, TextureMapping, TextureUse};
//!
//! let scene = Scene::parse(&file[..])?;
//! let wall: &Shader = scene.shaders.get("wall");
//! assert_eq!((wall.lit, wall.blend, wall.alpha_test), (false, Blend::Alpha, AlphaTest::Always));
//! let red: &Material = scene.materials.get(&wall.material);
//! assert_eq!((red.diffuse, red.opacity, red.specular), (Some([1.0, 0.0, 0.0]), Some(1.0), None));
//! // Paper over all of it, laid on flat, again and again both ways.
//! let TextureUse { texture, blend, mapping, repeated, .. } = &wall.textures[0];
//! assert_eq!((texture.text(), *blend), ("paper".into(), TextureBlend::Replace));
//! assert_eq!((*mapping, *repeated), (TextureMapping::Planar, [true, true]));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # Images
//!
//! ```
//! # let file = b"U3D\0\x18\0\0\0\0\0\0\0\0\0\x03\0\x04\0\0\0\x94\x01\0\0\x94\x01\0\0\0\0\0\0j\0\
//! #     \0\0S\xFF\xFF\xFF\xBA\0\0\0\0\0\0\0\x04\0wall\0\0\0\0\0\0\0\0\x17\x06\0\0\x06\x06\0\0\
//! #     \x01\0\0\0\x01\0\0\0\0\0\0\0\x03\0red\x05\0paper\0\0\x80?\x02\0\0\0\0\0\x01\0\0\x80?\0\
//! #     \0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\0\0\
//! #     \0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\
//! #     \0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\x03\0\
//! #     \0T\xFF\xFF\xFFA\0\0\0\0\0\0\0\x03\0red\"\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\0\0\
//! #     \0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\0\0U\xFF\
//! #     \xFF\xFF/\0\0\0\0\0\0\0\x05\0paper\x02\0\0\0\x02\0\0\0\x0E\x02\0\0\0\x02\x0E\0\0\x04\0\
//! #     \0\0\x01\x0E\x01\0\x01\0\0\0\t\0paper.jpg\0\\\xFF\xFF\xFF\x0F\0\0\0\0\0\0\0\x05\0paper\
//! #     \0\0\0\0\x89PNG\0";
//! use tinker_pdf::three_d::scene::{HeldImage, ImageFormat, ImageSource, Scene, Texture};
//! use tinker_pdf::three_d::scene::{TextureChannels, TextureImage};
//!
//! let scene = Scene::parse(&file[..])?;
//! let paper: &Texture = scene.textures.get("paper");
//! assert_eq!((paper.width, paper.height, paper.channels), (2, 2, TextureChannels::Rgb));
//! let [here, elsewhere]: &[TextureImage] = &paper.images[..] else { panic!("two images") };
//! // The file has the bytes of the first, a PNG that is cut short after its name.
//! let held: &HeldImage = here.source.held().ok_or("it is in the file")?;
//! assert_eq!((here.format, held.stated), (ImageFormat::Png, 4));
//! assert_eq!(&*scene.image(held), b"\x89PNG");
//! // Of the second it has an address, which is not opened.
//! assert_eq!(elsewhere.source, ImageSource::Addresses(vec!["paper.jpg".into()]));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! Images are decoded by whoever has a decoder of their formats. A document gives
//! its scenes its own, and a caller that has a file by itself gives one:
//!
//! ```
//! # let file = b"U3D\0\x18\0\0\0\0\0\0\0\0\0\x03\0\x04\0\0\00\x03\0\00\x03\0\0\0\0\0\0j\0\0\0\
//! #     \x14\xFF\xFF\xFF\xA8\0\0\0\0\0\0\0\x05\0sheet\0\0\0\0\0\0\0\0\0\x02\0\0\0\"\xFF\xFF\xFF\
//! #     Y\0\0\0\0\0\0\0\x05\0sheet\x01\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\
//! #     \x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\
//! #     \x06\0square\x03\0\0\0\0\0\0E\xFF\xFF\xFF\x1E\0\0\0\0\0\0\0\x05\0sheet\x01\0\0\0\x01\0\
//! #     \0\0\x01\0\0\0\x01\0\0\0\x05\0paint\0\01\xFF\xFF\xFFp\0\0\0\0\0\0\0\x06\0square\0\0\0\0\
//! #     \x01\0\0\0\x02\0\0\0\x04\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x01\0\0\0\0\0\0\0\0\0\0\
//! #     \0\0\0\0\0\x04\0\0\0\x04\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\0\x80?\0\0\x80?\0\0\
//! #     \x80?\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0;\xFF\xFF\xFFt\0\0\0\0\0\0\0\x06\0square\
//! #     \0\0\0\0\x02\0\0\0\x04\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80\xBF\0\0\0\0\0\0\
//! #     \x80\xBF\0\0\x80?\0\0\0\0\0\0\x80\xBF\0\0\x80?\0\0\0\0\0\0\x80?\0\0\x80\xBF\0\0\0\0\0\0\
//! #     \x80?\0\0\0\0\0\0\0\0\x01\0\0\0\x02\0\0\0\0\0\0\0\0\0\0\0\x02\0\0\0\x03\0\0\0S\xFF\xFF\
//! #     \xFF\xBB\0\0\0\0\0\0\0\x05\0paint\0\0\0\0\0\0\0\0\x17\x06\0\0\x06\x06\0\0\x01\0\0\0\x01\
//! #     \0\0\0\0\0\0\0\x03\0red\x05\0paper\0\0\x80?\x02\0\0\0\0\0\x01\0\0\x80?\0\0\0\0\0\0\0\0\
//! #     \0\0\0\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\
//! #     \0\0\0\0\0\0\0\0\x80?\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\
//! #     \0\0\0\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\x03\0T\xFF\xFF\xFFA\
//! #     \0\0\0\0\0\0\0\x03\0red\"\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\
//! #     \0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\0\0U\xFF\xFF\xFF\x1C\0\0\
//! #     \0\0\0\0\0\x05\0paper\x01\0\0\0\x01\0\0\0\x0E\x01\0\0\0\x02\x0E\0\0\x04\0\0\0\\\xFF\xFF\
//! #     \xFF\x0F\0\0\0\0\0\0\0\x05\0paper\0\0\0\0\x89PNG\0";
//! use tinker_pdf::three_d::scene::{Budget, Image, ImageFormat, Refused, Scene, Shot};
//! use tinker_pdf::three_d::scene::{TextureChannels, Viewpoint};
//!
//! // One that takes every PNG for a single green dot.
//! fn green(format: ImageFormat, _: &[u8], budget: &mut Budget) -> Result<Image, Refused> {
//!     let ImageFormat::Png = format else { return Err(Refused::Undecoded) };
//!     budget.sample(1)?;
//!     let (width, height, channels) = (1, 1, TextureChannels::Rgb);
//!     Ok(Image { width, height, channels, samples: vec![0, 255, 0] })
//! }
//! let shot = Shot::new([20, 20], Viewpoint::fitting(10.0));
//! let scene = Scene::parse(&file[..])?;
//! assert_eq!(scene.draw(&shot, &mut Budget::new())?.bare.len(), 1);
//! let picture = scene.with_decoder(green).draw(&shot, &mut Budget::new())?;
//! assert_eq!(picture.pixels[10 * 20 + 10], [0, 65_535, 0]);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # Motions
//!
//! ```
//! # let file = b"U3D\0\x18\0\0\0\0\0\0\0\0\0\x03\0\x04\0\0\0\\\x01\0\0\\\x01\0\0\0\0\0\0j\0\0\0\
//! #     \x14\xFF\xFF\xFF\xA4\0\0\0\0\0\0\0\x03\0lid\0\0\0\0\0\0\0\0\0\0\0\x02\0\0\0!\xFF\xFF\
//! #     \xFFK\0\0\0\0\0\0\0\x03\0lid\x01\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\
//! #     \x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\
//! #     \0C\xFF\xFF\xFF+\0\0\0\0\0\0\0\x03\0lid\x01\0\0\0\x01\0\0\0\0\0\x80?\x01\0\0\0\x04\0ope\
//! #     n\x01\0\0\0\0\0\0\0\0\0\x80?\0\0\xFAC\0V\xFF\xFF\xFF{\0\0\0\0\0\0\0\x04\0open\x01\0\0\0\
//! #     \0\0\x80?\0\0\x80?\x03\0lid\x02\0\0\0\0\0\x80?\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\
//! #     \0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\0\x80?\0\0\x80?\0\0\0@\0\0\0\0\0\0\0\0\0\0\
//! #     \xA0@\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\0\x80?\0\0\x80?\0";
//! use tinker_pdf::three_d::scene::{Animation, Budget, KeyFrame, Modifier, Motion, MotionUse};
//! use tinker_pdf::three_d::scene::{Scene, Track};
//!
//! let scene = Scene::parse(&file[..])?;
//! let moves = &scene.nodes.get("lid").modifiers[0];
//! let Modifier::Animation(Animation { playing, motions, .. }) = moves else { panic!("it does") };
//! let MotionUse { motion, repeated, .. } = &motions[0];
//! assert!(*playing && *repeated && motion.text() == "open");
//! // Its one track takes the lid five up in two milliseconds.
//! let open: &Motion = scene.motions.get(motion);
//! let tracks: Vec<Track> = scene.tracks(open, &mut Budget::new())?;
//! let [first, last]: &[KeyFrame] = &tracks[0].frames[..] else { panic!("two of them") };
//! assert_eq!((last.time - first.time, last.displacement), (2.0, [0.0, 0.0, 5.0]));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # Bones
//!
//! ```
//! # let file = b"U3D\0\x18\0\0\0\0\0\0\0\0\0\x03\0\x04\0\0\0\x88\x01\0\0\x88\x01\0\0\0\0\0\0j\0\
//! #     \0\0\x14\xFF\xFF\xFFX\x01\0\0\0\0\0\0\x03\0arm\x01\0\0\0\0\0\0\0\0\0\0\x02\0\0\01\xFF\
//! #     \xFF\xFF\xFC\0\0\0\0\0\0\0\x03\0arm\0\0\0\0\x01\0\0\0\0\0\0\0\x02\0\0\0\0\0\0\0\0\0\0\0\
//! #     \0\0\0\0\0\0\0\0\x01\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x02\0\0\0\x02\0\0\0\0\0\0\0\0\0\0\0\
//! #     \0\0\0\0\0\0\x80?\0\0\x80?\0\0\x80?\0\0\x80?\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\x02\0\0\0\
//! #     \x05\0upper\0\0\x0C\0\0\0\0\0\x80@\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\
//! #     \0\0\0\0\xB4B\0\0\xB4\xC2\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x05\0lower\x05\0upper\x0C\0\0\
//! #     \0\0\0@@\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\xB4B\0\0\xB4\xC2\
//! #     \0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0D\xFF\xFF\xFF-\0\0\0\0\0\0\0\x03\0arm\x01\0\0\0\x01\0\0\
//! #     \0\0\0\x80>\x02\0\0\0\x01\0\0\0\0\0\0\0\x02\0\0\0\0\0\0\0\x01\0\0\0\x03\0\0\0\0\0\0";
//! use tinker_pdf::three_d::scene::{Bone, BoneWeights, Budget, Limit, Scene, Weight, Weights};
//!
//! let scene = Scene::parse(&file[..])?;
//! let arm = scene.models.get("arm");
//! let [upper, lower]: &[Bone] = &arm.geometry.skeleton[..] else { panic!("two bones") };
//! assert!(lower.parent == upper.name && lower.length == 3.0);
//! // The upper one turns about the first axis alone, by a quarter either way.
//! let Limit { active, least, greatest, .. } = upper.limits[0];
//! assert!(active && !upper.limits[1].active && (least, greatest) == (-90.0, 90.0));
//! let given: &BoneWeights = arm.modifiers[0].bone_weights().ok_or("they move the shape")?;
//! let weights: Weights = scene.weights(given, &mut Budget::new())?;
//! // The first of two positions goes with the upper, and the second with both.
//! assert_eq!((weights.positions(), weights.of(0)[0].weight), (2, 1.0));
//! let both = [Weight { bone: 0, weight: 0.75 }, Weight { bone: 1, weight: 0.25 }];
//! assert_eq!(weights.of(1), both);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # What else a node's chain does
//!
//! ```
//! # let file = b"U3D\0\x18\0\0\0\0\0\0\0\0\0\x03\0\x04\0\0\0\x8C\x01\0\0\x8C\x01\0\0\0\0\0\0j\0\
//! #     \0\0\x14\xFF\xFF\xFF\\\x01\0\0\0\0\0\0\x04\0sign\0\0\0\0\0\0\0\0\0\0\x04\0\0\0!\xFF\xFF\
//! #     \xFFL\0\0\0\0\0\0\0\x04\0sign\x01\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\
//! #     \0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\
//! #     \x80?A\xFF\xFF\xFF\x96\0\0\0\0\0\0\0\x04\0sign\x01\0\0\0\x02\0\0\0\t\0\0\0\0\0\0\0\x01\
//! #     \0\0\0\x02\0\0\0\x03\0\0\0\0\0\0\0\0\0\0\0\x04\0\0\0\0\0\0\0\0\0\xE0@\x04\0\0\0\0\0\x80\
//! #     ?\0\0\xE0@\x06\0\0\0\x07\0\0\0\0\0\0@\0\0\0\0\x08\0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\
//! #     \0\0\0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\
//! #     \0\0\0\0\0\x80?\0\0B\xFF\xFF\xFF\x1A\0\0\0\0\0\0\0\x04\0sign\x01\0\0\0\x01\0\0\0\x02\0\
//! #     \0\0\0\0\0?\0\0\0\0\0\0F\xFF\xFF\xFF\x16\0\0\0\0\0\0\0\x04\0sign\x01\0\0\0\0\0\0\0\0\0\
//! #     \0?\0\0\x80>\0\0";
//! use tinker_pdf::three_d::scene::{GlyphCommand, Glyphs, LevelOfDetail, Modifier, Scene};
//! use tinker_pdf::three_d::scene::Subdivision;
//!
//! let scene = Scene::parse(&file[..])?;
//! // It draws a letter, divides the faces in it twice over, and shows a quarter of the detail.
//! let mut found = (0, 0, 0.0);
//! for modifier in &scene.nodes.get("sign").modifiers {
//!     match modifier {
//!         Modifier::Glyphs(Glyphs { commands, .. }) => {
//!             found.0 = commands.iter().filter(|c| matches!(c, GlyphCommand::LineTo(_))).count();
//!         }
//!         Modifier::Subdivision(Subdivision { depth, .. }) => found.1 = *depth,
//!         Modifier::LevelOfDetail(LevelOfDetail { level, .. }) => found.2 = *level,
//!         _ => {}
//!     }
//! }
//! assert_eq!(found, (2, 2, 0.25));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # Cameras and lights
//!
//! ```
//! # let file = b"U3D\0\x18\0\0\0\0\0\0\0\0\0\x03\0\x04\0\0\0\x14\x01\0\0\x14\x01\0\0\0\0\0\0j\0\
//! #     \0\0$\xFF\xFF\xFF\xA3\0\0\0\0\0\0\0\x05\0front\x01\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\0\
//! #     \0\0\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\
//! #     \0\0\0\x10A\0\0\x80?\x05\0front\x01\0\0\0\0\0\x80?\0\0\xC8B\0\04B\0\0\x80?\0\0\x80?\0\0\
//! #     \0\0\0\0\0\0\x01\0\0\0\x05\0paper\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\
//! #     \x80?\0\0\x80?\0\0\0\0\0R\xFF\xFF\xFF2\0\0\0\0\0\0\0\x05\0front\x01\0\0\0\x05\0sheet\
//! #     \x01\0\0\0\0\0\0\0\0\0\x80?\0\0\x80?\0\0\x80?\0\0\x80?\0\0\xA0@\0\0HB\0\0";
//! use tinker_pdf::three_d::scene::{Camera, Content, Fog, FogCurve, Panel, Projection};
//! use tinker_pdf::three_d::scene::{Scene, View, Viewpoint};
//!
//! let scene = Scene::parse(&file[..])?;
//! let front = &scene.nodes.get("front").content;
//! let Content::View { resource, camera } = front else { panic!("a camera") };
//! let Camera { projection, backdrops, .. } = &**camera;
//! assert_eq!(*projection, Projection::Perspective { angle: 45.0 });
//! let Panel { texture, .. } = &backdrops[0];
//! assert_eq!(texture.text(), "paper");
//! // What it is shown: the sheet, in a fog that thickens evenly.
//! let view: &View = scene.views.get(resource);
//! let Some(Fog { curve: FogCurve::Linear, near, far, .. }) = view.fog else { panic!("fog") };
//! assert_eq!((view.passes[0].text(), near, far), ("sheet".into(), 5.0, 50.0));
//! // It stands nine along the third axis, and looks back along that.
//! let (right, up, forward) = ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, -1.0]);
//! let there = Viewpoint::of_node(&scene.instances().places[0].to_world);
//! assert_eq!(there, Viewpoint::new(right, up, forward, [0.0, 0.0, 9.0]));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! ```
//! # let file = b"U3D\0\x18\0\0\0\0\0\0\0\0\0\x03\0\x04\0\0\0\xC0\0\0\0\xC0\0\0\0\0\0\0\0j\0\0\0\
//! #     #\xFF\xFF\xFFR\0\0\0\0\0\0\0\x04\0lamp\x01\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\
//! #     \0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\
//! #     \x10A\0\0\x80?\x04\0bulb\0\0Q\xFF\xFF\xFF/\0\0\0\0\0\0\0\x04\0bulb\x05\0\0\0\x03\0\0\
//! #     \x80?\0\0\x80?\0\0\0?\0\0\x80?\0\0\x80?\0\0\0\0\0\0\0\0\0\0\xF0A\0\0\0@\0";
//! use tinker_pdf::three_d::scene::{Content, Light, LightSource, Scene};
//!
//! let scene = Scene::parse(&file[..])?;
//! let Content::Light { resource } = &scene.nodes.get("lamp").content else { panic!("a light") };
//! let bulb: &Light = scene.lights.get(resource);
//! assert_eq!(bulb.source, LightSource::Spot { angle: 30.0, smooth: true });
//! // One that the file does not declare comes from everywhere.
//! assert_eq!(scene.lights.get("sun").source, LightSource::Ambient);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # Drawing
//!
//! ```
//! # let file = b"U3D\0\x18\0\0\0\0\0\0\0\0\0\x03\0\x04\0\0\0X\x02\0\0X\x02\0\0\0\0\0\0j\0\0\0\
//! #     \x14\xFF\xFF\xFF\xA8\0\0\0\0\0\0\0\x05\0sheet\0\0\0\0\0\0\0\0\0\x02\0\0\0\"\xFF\xFF\xFF\
//! #     Y\0\0\0\0\0\0\0\x05\0sheet\x01\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\
//! #     \x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\
//! #     \x06\0square\x03\0\0\0\0\0\0E\xFF\xFF\xFF\x1E\0\0\0\0\0\0\0\x05\0sheet\x01\0\0\0\x01\0\
//! #     \0\0\x01\0\0\0\x01\0\0\0\x05\0paint\0\01\xFF\xFF\xFFp\0\0\0\0\0\0\0\x06\0square\0\0\0\0\
//! #     \x01\0\0\0\x02\0\0\0\x04\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x01\0\0\0\0\0\0\0\0\0\0\
//! #     \0\0\0\0\0\x04\0\0\0\x04\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\0\x80?\0\0\x80?\0\0\
//! #     \x80?\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0;\xFF\xFF\xFFt\0\0\0\0\0\0\0\x06\0square\
//! #     \0\0\0\0\x02\0\0\0\x04\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80\xBF\0\0\0\0\0\0\
//! #     \x80\xBF\0\0\x80?\0\0\0\0\0\0\x80\xBF\0\0\x80?\0\0\0\0\0\0\x80?\0\0\x80\xBF\0\0\0\0\0\0\
//! #     \x80?\0\0\0\0\0\0\0\0\x01\0\0\0\x02\0\0\0\0\0\0\0\0\0\0\0\x02\0\0\0\x03\0\0\0S\xFF\xFF\
//! #     \xFF(\0\0\0\0\0\0\0\x05\0paint\0\0\0\0\0\0\0\0\x17\x06\0\0\x06\x06\0\0\x01\0\0\0\0\0\0\
//! #     \0\0\0\0\0\x03\0redT\xFF\xFF\xFFA\0\0\0\0\0\0\0\x03\0red\"\0\0\0\0\0\0\0\0\0\0\0\0\0\0\
//! #     \0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\
//! #     \x80?\0\0\0";
//! use tinker_pdf::three_d::scene::{Budget, LightingScheme, Picture, RenderMode, RenderStyle};
//! use tinker_pdf::three_d::scene::{Scene, Shot, Viewpoint};
//!
//! // A red sheet over white, as large as goes on a picture that is ten pixels from middle to edge.
//! let scene = Scene::parse(&file[..])?;
//! let mut shot = Shot::new([20, 20], Viewpoint::fitting(10.0));
//! shot.lighting = LightingScheme::Unlit;
//! let picture: Picture = scene.draw(&shot, &mut Budget::new())?;
//! let pixel = |picture: &Picture, x: usize, y: usize| picture.pixels[y * 20 + x];
//! assert_eq!((pixel(&picture, 7, 10), pixel(&picture, 0, 0)), ([65_535, 0, 0], [65_535; 3]));
//! assert!(picture.lost.is_empty() && picture.bare.is_empty());
//! // Its edges alone, with nothing between them.
//! shot.mode = RenderMode::new(RenderStyle::Wireframe);
//! assert_eq!(pixel(&scene.draw(&shot, &mut Budget::new())?, 7, 10), [65_535; 3]);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! ```
//! # let file = b"U3D\0\x18\0\0\0\0\0\0\0\0\0\x03\0\x04\0\0\0X\x02\0\0X\x02\0\0\0\0\0\0j\0\0\0\
//! #     \x14\xFF\xFF\xFF\xA8\0\0\0\0\0\0\0\x05\0sheet\0\0\0\0\0\0\0\0\0\x02\0\0\0\"\xFF\xFF\xFF\
//! #     Y\0\0\0\0\0\0\0\x05\0sheet\x01\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\
//! #     \x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\
//! #     \x06\0square\x03\0\0\0\0\0\0E\xFF\xFF\xFF\x1E\0\0\0\0\0\0\0\x05\0sheet\x01\0\0\0\x01\0\
//! #     \0\0\x01\0\0\0\x01\0\0\0\x05\0paint\0\01\xFF\xFF\xFFp\0\0\0\0\0\0\0\x06\0square\0\0\0\0\
//! #     \x01\0\0\0\x02\0\0\0\x04\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x01\0\0\0\0\0\0\0\0\0\0\
//! #     \0\0\0\0\0\x04\0\0\0\x04\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\0\x80?\0\0\x80?\0\0\
//! #     \x80?\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0;\xFF\xFF\xFFt\0\0\0\0\0\0\0\x06\0square\
//! #     \0\0\0\0\x02\0\0\0\x04\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80\xBF\0\0\0\0\0\0\
//! #     \x80\xBF\0\0\x80?\0\0\0\0\0\0\x80\xBF\0\0\x80?\0\0\0\0\0\0\x80?\0\0\x80\xBF\0\0\0\0\0\0\
//! #     \x80?\0\0\0\0\0\0\0\0\x01\0\0\0\x02\0\0\0\0\0\0\0\0\0\0\0\x02\0\0\0\x03\0\0\0S\xFF\xFF\
//! #     \xFF(\0\0\0\0\0\0\0\x05\0paint\0\0\0\0\0\0\0\0\x17\x06\0\0\x06\x06\0\0\x01\0\0\0\0\0\0\
//! #     \0\0\0\0\0\x03\0redT\xFF\xFF\xFFA\0\0\0\0\0\0\0\x03\0red\"\0\0\0\0\0\0\0\0\0\0\0\0\0\0\
//! #     \0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\
//! #     \x80?\0\0\0";
//! use tinker_pdf::three_d::scene::{Budget, NodeOverride, Scene, Section, Shot, Staged};
//! use tinker_pdf::three_d::scene::Viewpoint;
//!
//! let scene = Scene::parse(&file[..])?;
//! let mut shot = Shot::new([20, 20], Viewpoint::fitting(10.0));
//! // Cut through its middle, with what is on the right taken away.
//! let section = Section::new([0.0; 3], [None, Some(0.0), Some(0.0)]).ok_or("it is a plane")?;
//! assert_eq!(section, Section::of(section.centre, section.axes));
//! shot.sections.push(section);
//! // Made ready once, and then drawn a window at a time: here the right half.
//! let ready: Staged = scene.stage(&shot, &mut Budget::new())?;
//! let mut right = vec![[0; 3]; 10 * 20];
//! ready.draw([10, 0], [10, 20], &mut right);
//! assert!(right.iter().all(|pixel| *pixel == [65_535; 3]));
//! assert!(ready.size() == [20, 20] && ready.bytes() > 0);
//! // The same scene with its first node laid three further along.
//! let mut moved = NodeOverride::new(0);
//! moved.matrix = Some([1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 3., 0., 0., 1.]);
//! assert_eq!(scene.posed(&[moved]).places[0].to_world[12], 3.0);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # What a file says of others and of itself
//!
//! ```
//! # let file = b"U3D\0\x18\0\0\0\x15\0\0\0\0\0\x03\0\x04\0\0\0\xDC\0\0\0\xDC\0\0\0\0\0\0\0j\0\0\
//! #     \0\x01\0\0\0\0\0\0\0\x06\0author\x03\0Ada\0\0\0\x12\xFF\xFF\xFFT\0\0\0\0\0\0\0\x05\0par\
//! #     ts\x03\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x10A\0\0\x80\xBF\0\0\x80\xBF\0\0\x80\xBF\0\0\
//! #     \x80?\0\0\x80?\0\0\x80?\x01\0\0\0\t\0parts.u3d\x01\0\0\0\0\x05\0bolt*\x04\x03\0box\x16\
//! #     \xFF\xFF\xFF3\0\0\0\0\0\0\0\x05\0welds\0\0\0\0\0\x01\x02\x03\x04\x05\x06\x07\x08\t\n\
//! #     \x0B\x0C\r\x0E\x0F\x01\0\xFF\xFF\0\0\0\0\x03\0Ada\0\0\0\0\x05\0seams\0";
//! use tinker_pdf::three_d::scene::{Bounds, Collision, Extension, FileReference, Filter};
//! use tinker_pdf::three_d::scene::{Metadata, Scene, Sphere};
//!
//! let scene = Scene::parse(&file[..])?;
//! // The bolts of another file, in a ball of nine units, and numbered where a name is taken.
//! let parts: &FileReference = &scene.references[0];
//! assert!(parts.addresses[0].text() == "parts.u3d" && parts.collision == Collision::Number);
//! assert_eq!(parts.filters, [Filter::Name("bolt*".into())]);
//! let Bounds { sphere: Some(Sphere { radius, .. }), .. } = parts.bounds else { panic!("a ball") };
//! assert_eq!(radius, 9.0);
//! let welds: &Extension = &scene.extensions[0];
//! assert_eq!((welds.name.text(), welds.vendor.text()), ("welds".into(), "Ada".into()));
//! let Metadata { key, value, .. } = &scene.metadata[0];
//! assert_eq!((key.text(), &value[..]), ("author".into(), &b"Ada"[..]));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # What is refused, and what it may cost
//!
//! ```
//! # let file = b"U3D\0\x18\0\0\0\0\0\0\0\0\0\x03\0\x04\0\0\0\x8C\0\0\0\x8C\0\0\0\0\0\0\0j\0\0\0\
//! #     \"\xFF\xFF\xFFY\0\0\0\0\0\0\0\x05\0sheet\x01\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\
//! #     \0\0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\
//! #     \0\0\0\0\x80?\x06\0square\x03\0\0\0\0\0\0";
//! use tinker_pdf::three_d::scene::{Budget, Kind, Refused, Scene, SceneError, Warning};
//! use tinker_pdf::three_d::scene::{MAX_DECODED_BYTES, MAX_DECODE_STEPS, MAX_DRAWN_SAMPLES};
//!
//! // A node shows a model that the file does not have.
//! let scene = Scene::parse(&file[..])?;
//! assert_eq!(scene.warnings, [Warning::Missing { kind: Kind::Model, name: "square".into() }]);
//! assert_eq!(Scene::parse(&b"%PDF-1.7"[..]).err(), Some(SceneError::NoHeader));
//! // As much as there may be, and no more of it for whoever asks for more.
//! assert_eq!(Budget::of(u64::MAX, MAX_DECODE_STEPS).bytes(), MAX_DECODED_BYTES);
//! assert!(Budget::new().sample(MAX_DRAWN_SAMPLES).is_ok());
//! // A hundred samples for a picture, and none that its pixels have free.
//! let mut budget = Budget::new().drawing(100).free(0);
//! assert!(budget.sample(60).is_ok());
//! assert_eq!(budget.sample(60), Err(Refused::TooLong));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

pub use tinker_pdf_3d::*;
