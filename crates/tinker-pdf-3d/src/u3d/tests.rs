use std::path::Path;

use super::*;
use crate::scene::{Matrix, Sphere, IDENTITY};
use crate::write::{block, block_with, chain, data, file, Writer};

fn read(profile: u32, blocks: &[Vec<u8>]) -> Scene<'static> {
    Scene::parse(file(profile, blocks)).expect("a file with a header")
}

/// The names something of the file uses and nothing of it has. The blocks of
/// these tests stand alone, so most of what they name is missing.
fn but_missing(scene: &Scene<'_>) -> Vec<Warning> {
    let mut warnings = scene.warnings.clone();
    warnings.retain(|warning| !matches!(warning, Warning::Missing { .. }));
    warnings
}

fn name(text: &str) -> Name {
    Name::from(text)
}

/// Sixteen numbers that tell one place of a matrix from another.
fn numbered(from: f32) -> Matrix {
    let mut matrix = IDENTITY;
    for (at, one) in matrix.iter_mut().enumerate() {
        *one = from + at as f32;
    }
    matrix
}

/// 9.5.1.2: one parent, by its name, and a matrix.
fn hung(out: &mut Writer, parent: &str, matrix: &Matrix) {
    out.u32(1).string(parent).floats(matrix);
}

fn group_node(called: &str, parent: &str) -> Vec<u8> {
    block(0xFFFF_FF21, |out| {
        out.string(called);
        hung(out, parent, &IDENTITY);
    })
}

#[test]
fn each_declaration_reads_to_what_it_states() {
    nodes_read_to_what_they_state();
    shapes_read_to_what_they_state();
    resources_read_to_what_they_state();
    the_file_itself_reads_to_what_it_states();
}

/// A node of each kind, and a view of each projection.
fn every_node() -> Vec<Vec<u8>> {
    let view = |called: &str, attributes: u32, projection: &[f32]| {
        block(0xFFFF_FF24, |out| {
            out.string(called);
            hung(out, "", &IDENTITY);
            out.string("Room").u32(attributes);
            // The clipping, the projection and the view port.
            out.f32(0.5).f32(900.0).floats(projection);
            out.f32(640.0).f32(480.0).f32(10.0).f32(20.0);
            // One backdrop and no overlay.
            out.u32(1)
                .string("Sky")
                .f32(0.25)
                .f32(1.5)
                .f32(3.0)
                .f32(4.0);
            out.u32(5).u32(-6i32 as u32).f32(2.0).f32(0.5);
            out.u32(0);
        })
    };
    vec![
        block(0xFFFF_FF21, |out| {
            out.string("Group").u32(2);
            out.string("").floats(&numbered(1.0));
            out.string("Other").floats(&numbered(101.0));
        }),
        block(0xFFFF_FF22, |out| {
            out.string("Wheel");
            hung(out, "Group", &numbered(201.0));
            out.string("Wheel mesh").u32(3);
        }),
        block(0xFFFF_FF23, |out| {
            out.string("Lamp");
            hung(out, "", &IDENTITY);
            out.string("Bulb");
        }),
        view("Perspective", 0, &[45.0]),
        view("Parallel", 3, &[12.0]),
        view("Two-point", 4, &[0.0, 1.0, 0.0]),
        view("One-point", 7, &[0.0, 0.0, 1.0]),
    ]
}

fn nodes_read_to_what_they_state() {
    let scene = read(0, &every_node());
    assert_eq!(but_missing(&scene), []);
    let parents = |node: &str| scene.nodes.find(node).unwrap().parents.clone();
    let parent = |above: &str, matrix: Matrix| Parent {
        name: name(above),
        matrix,
    };
    assert_eq!(
        parents("Group"),
        [parent("", numbered(1.0)), parent("Other", numbered(101.0))]
    );
    assert_eq!(parents("Wheel"), [parent("Group", numbered(201.0))]);
    let content = |node: &str| scene.nodes.find(node).unwrap().content.clone();
    assert_eq!(content("Group"), Content::Group);
    assert_eq!(
        content("Wheel"),
        Content::Model {
            resource: name("Wheel mesh"),
            sides: Sides::Both
        }
    );
    assert_eq!(
        content("Lamp"),
        Content::Light {
            resource: name("Bulb")
        }
    );
    for (node, shares, projection) in [
        (
            "Perspective",
            false,
            Projection::Perspective { angle: 45.0 },
        ),
        ("Parallel", true, Projection::Orthographic { height: 12.0 }),
        (
            "Two-point",
            false,
            Projection::TwoPoint {
                up: [0.0, 1.0, 0.0],
            },
        ),
        (
            "One-point",
            true,
            Projection::OnePoint {
                normal: [0.0, 0.0, 1.0],
            },
        ),
    ] {
        let camera = Camera {
            shares,
            projection,
            near: 0.5,
            far: 900.0,
            size: [640.0, 480.0],
            corner: [10.0, 20.0],
            backdrops: vec![Panel {
                texture: name("Sky"),
                blend: 0.25,
                rotation: 1.5,
                location: [3.0, 4.0],
                registration: [5, -6],
                scale: [2.0, 0.5],
            }],
            overlays: Vec::new(),
        };
        let view = Content::View {
            resource: name("Room"),
            camera: Box::new(camera),
        };
        assert_eq!(content(node), view, "{node}");
    }
}

/// The rest of a shape's declaration, from its counts on: `tail` is what
/// stands between its shadings and its quality factors.
fn shape_from_counts(out: &mut Writer, tail: &[u32]) {
    out.u32(12).u32(8).u32(24).u32(5).u32(6).u32(7);
    // Two shadings: colours of both kinds and no texture, then two layers of
    // two and of three dimensions.
    out.u32(2);
    out.u32(3).u32(0).u32(9);
    out.u32(0).u32(2).u32(2).u32(3).u32(4);
    for word in tail {
        out.u32(*word);
    }
    // The quality factors and what one step of each number is worth.
    out.u32(1000).u32(900).u32(800);
    out.floats(&[0.001, 0.002, 0.003, 0.004, 0.005]);
    out.floats(&[0.9, 0.98, 0.99]);
}

/// A mesh with bones, a point set and a line set, by their declarations.
fn every_shape() -> Vec<Vec<u8>> {
    let bones = |out: &mut Writer| {
        out.u32(2);
        // A root, with neither links nor joints, that turns freely about its
        // first axis.
        out.string("Hip").string("").u32(0x04).f32(2.0);
        out.floats(&[0.0, 0.0, 1.0]).floats(&[1.0, 0.0, 0.0, 0.0]);
        out.floats(&[0.0; 6]);
        // A bone with both, whose third axis is held to a range.
        out.string("Knee").string("Hip").u32(0xC3).f32(1.5);
        out.floats(&[0.1, 0.2, 0.3]).floats(&[0.6, 0.0, 0.8, 0.0]);
        out.u32(4).f32(0.25);
        out.floats(&[1.0, 2.0, 3.0, 4.0])
            .floats(&[5.0, 6.0, 7.0, 8.0]);
        out.floats(&[0.0, 0.0, 0.0, 0.0, 1.25, -0.75]);
    };
    vec![
        block(0xFFFF_FF31, |out| {
            out.string("Mesh").u32(0).u32(1);
            shape_from_counts(out, &[3, 8]);
            bones(out);
        }),
        block(0xFFFF_FF36, |out| {
            out.string("Points").u32(0).u32(0);
            shape_from_counts(out, &[]);
            out.u32(0);
        }),
        block(0xFFFF_FF37, |out| {
            out.string("Lines").u32(0).u32(0);
            shape_from_counts(out, &[]);
            out.u32(0);
        }),
    ]
}

fn shapes_read_to_what_they_state() {
    let scene = read(0, &every_shape());
    assert_eq!(scene.warnings, []);
    let mesh = Geometry {
        shape: Shape::Mesh,
        elements: 12,
        positions: 8,
        normals: 24,
        diffuse: 5,
        specular: 6,
        texture: 7,
        without_normals: true,
        parts: [
            Part {
                diffuse: true,
                specular: true,
                layers: vec![],
                original: 9,
            },
            Part {
                diffuse: false,
                specular: false,
                layers: vec![2, 3],
                original: 4,
            },
        ]
        .into(),
        resolutions: [3, 8],
        quality: [1000, 900, 800],
        steps: Steps {
            position: 0.001,
            normal: 0.002,
            texture: 0.003,
            diffuse: 0.004,
            specular: 0.005,
        },
        crease: 0.9,
        update: 0.98,
        tolerance: 0.99,
        skeleton: vec![
            Bone {
                name: name("Hip"),
                parent: name(""),
                length: 2.0,
                displacement: [0.0, 0.0, 1.0],
                orientation: [1.0, 0.0, 0.0, 0.0],
                links: None,
                joints: None,
                limits: [
                    Limit {
                        active: true,
                        limited: false,
                        greatest: 0.0,
                        least: 0.0,
                    },
                    FREE,
                    FREE,
                ],
            },
            Bone {
                name: name("Knee"),
                parent: name("Hip"),
                length: 1.5,
                displacement: [0.1, 0.2, 0.3],
                orientation: [0.6, 0.0, 0.8, 0.0],
                links: Some((4, 0.25)),
                joints: Some([[1.0, 2.0, 3.0, 4.0], [5.0, 6.0, 7.0, 8.0]]),
                limits: [
                    FREE,
                    FREE,
                    Limit {
                        active: true,
                        limited: true,
                        greatest: 1.25,
                        least: -0.75,
                    },
                ],
            },
        ],
    };
    const FREE: Limit = Limit {
        active: false,
        limited: false,
        greatest: 0.0,
        least: 0.0,
    };
    assert_eq!(scene.models.get("Mesh").geometry, mesh);
    for (called, shape) in [("Points", Shape::Points), ("Lines", Shape::Lines)] {
        let set = Geometry {
            shape,
            without_normals: false,
            resolutions: [0, 8],
            crease: 0.0,
            update: 0.0,
            tolerance: 0.0,
            skeleton: Vec::new(),
            ..mesh.clone()
        };
        assert_eq!(scene.models.get(called).geometry, set, "{called}");
    }
}

/// A light of each kind, and one or more of every other resource.
fn every_resource() -> Vec<Vec<u8>> {
    let light = |called: &str, attributes: u32, kind: u8| {
        block(0xFFFF_FF51, |out| {
            out.string(called).u32(attributes).u8(kind);
            out.floats(&[0.1, 0.2, 0.3, 1.0]);
            out.floats(&[1.0, 0.5, 0.25]).f32(30.0).f32(0.8);
        })
    };
    vec![
        light("Ambient", 1, 0),
        light("Sun", 3, 1),
        light("Bulb", 2, 2),
        light("Spot", 5, 3),
        block(0xFFFF_FF52, |out| {
            out.string("Fogged").u32(2).string("").string("Room").u32(1);
            out.u32(2).floats(&[0.1, 0.2, 0.3, 0.4, 5.0, 50.0]);
        }),
        block(0xFFFF_FF52, |out| {
            out.string("Clear").u32(1).string("Room").u32(0);
            out.u32(2).floats(&[0.1, 0.2, 0.3, 0.4, 5.0, 50.0]);
        }),
        block(0xFFFF_FF53, |out| {
            out.string("Tiles")
                .u32(7)
                .f32(0.5)
                .u32(0x612)
                .u32(0x607)
                .u32(3);
            // The first and the fourth layer, the fourth's alpha.
            out.u32(0b1001).u32(0b1000).string("Clay");
            out.string("Bricks").f32(0.75).u8(2).u8(0).f32(0.0).u8(0);
            out.floats(&numbered(1.0)).floats(&numbered(21.0)).u8(3);
            out.string("Dirt").f32(0.5).u8(3).u8(1).f32(0.4).u8(2);
            out.floats(&numbered(41.0)).floats(&numbered(61.0)).u8(2);
        }),
        block(0xFFFF_FF54, |out| {
            out.string("Clay").u32(0x27);
            out.floats(&[0.1, 0.2, 0.3]).floats(&[0.4, 0.5, 0.6]);
            out.floats(&[0.7, 0.8, 0.9]).floats(&[0.11, 0.12, 0.13]);
            out.f32(0.3).f32(0.9);
        }),
        block(0xFFFF_FF55, |out| {
            out.string("Bricks").u32(16).u32(32).u8(0x0F).u32(3);
            // Colours as JPEG, their alpha as PNG, and one elsewhere.
            out.u8(1).u8(0x0E).u16(0).u32(6);
            out.u8(2).u8(0x01).u16(0).u32(3);
            out.u8(4)
                .u8(0x10)
                .u16(1)
                .u32(2)
                .string("a.tif")
                .string("b.tif");
        }),
        block(0xFFFF_FF5C, |out| {
            out.string("Bricks").u32(0);
            out.u8(b'a').u8(b'b').u8(b'c').u8(b'd');
        }),
        block(0xFFFF_FF5C, |out| {
            out.string("Bricks").u32(1).u8(b'x').u8(b'y').u8(b'z');
        }),
        block(0xFFFF_FF5C, |out| {
            out.string("Bricks").u32(0).u8(b'e').u8(b'f');
        }),
        block(0xFFFF_FF56, |out| {
            out.string("Spin").u32(0).f32(0.01).f32(0.02);
        }),
    ]
}

fn resources_read_to_what_they_state() {
    let scene = read(0, &every_resource());
    assert_eq!(but_missing(&scene), []);

    for (called, enabled, specular, source) in [
        ("Ambient", true, false, LightSource::Ambient),
        ("Sun", true, true, LightSource::Directional),
        ("Bulb", false, true, LightSource::Point),
        (
            "Spot",
            true,
            false,
            LightSource::Spot {
                angle: 30.0,
                smooth: true,
            },
        ),
    ] {
        let light = Light {
            enabled,
            specular,
            source,
            colour: [0.1, 0.2, 0.3],
            attenuation: [1.0, 0.5, 0.25],
            intensity: 0.8,
        };
        assert_eq!(scene.lights.find(called), Some(&light));
    }
    let fogged = View {
        passes: vec![name(""), name("Room")],
        fog: Some(Fog {
            curve: FogCurve::Square,
            colour: [0.1, 0.2, 0.3, 0.4],
            near: 5.0,
            far: 50.0,
        }),
    };
    assert_eq!(scene.views.find("Fogged"), Some(&fogged));
    assert_eq!(scene.views.get("Clear").fog, None);

    let tiles = Shader {
        lit: true,
        vertex_colours: true,
        alpha_tested: true,
        alpha_test: AlphaTest::Greater,
        alpha_reference: 0.5,
        blend: Blend::InverseAlpha,
        passes: 3,
        material: name("Clay"),
        textures: vec![
            TextureUse {
                layer: 0,
                texture: name("Bricks"),
                alpha: false,
                intensity: 0.75,
                blend: TextureBlend::Replace,
                by_constant: false,
                constant: 0.0,
                mapping: TextureMapping::Own,
                matrix: numbered(1.0),
                wrap: numbered(21.0),
                repeated: [true, true],
            },
            TextureUse {
                layer: 3,
                texture: name("Dirt"),
                alpha: true,
                intensity: 0.5,
                blend: TextureBlend::Blend,
                by_constant: true,
                constant: 0.4,
                mapping: TextureMapping::Cylindrical,
                matrix: numbered(41.0),
                wrap: numbered(61.0),
                repeated: [false, true],
            },
        ],
    };
    assert_eq!(scene.shaders.find("Tiles"), Some(&tiles));
    let clay = Material {
        ambient: Some([0.1, 0.2, 0.3]),
        diffuse: Some([0.4, 0.5, 0.6]),
        specular: Some([0.7, 0.8, 0.9]),
        emissive: None,
        reflectivity: None,
        opacity: Some(0.9),
    };
    assert_eq!(scene.materials.find("Clay"), Some(&clay));

    let bricks = scene.textures.find("Bricks").unwrap();
    assert_eq!((bricks.width, bricks.height), (32, 16));
    assert_eq!(bricks.channels, TextureChannels::Rgba);
    let formats = bricks
        .images
        .iter()
        .map(|image| (image.format, image.channels));
    assert_eq!(
        formats.collect::<Vec<_>>(),
        [
            (ImageFormat::Jpeg, 0x0E),
            (ImageFormat::Png, 0x01),
            (ImageFormat::Tiff, 0x10)
        ]
    );
    let bytes = |at: usize| match &bricks.images[at].source {
        ImageSource::Held(held) => (held.stated, scene.image(held).into_owned()),
        ImageSource::Addresses(_) => panic!("image {at} is held"),
    };
    assert_eq!(bytes(0), (6, b"abcdef".to_vec()));
    assert_eq!(bytes(1), (3, b"xyz".to_vec()));
    assert_eq!(
        bricks.images[2].source,
        ImageSource::Addresses(vec![name("a.tif"), name("b.tif")])
    );
    assert_eq!(scene.motions.find("Spin").unwrap().tracks, 0);
}

/// A file whose header has units and metadata, with a reference, a priority, an
/// extension and what it adds.
fn the_rest_of_a_file() -> Vec<u8> {
    let metadata = data(|out| {
        out.u32(2).u32(0x40).string("Author").string("nobody");
        out.u32(0x01).string("Data").u32(3).u8(1).u8(0).u8(2);
    });
    // Units of a millimetre, a major version under nought, and what the file
    // keeps with its header.
    let mut bytes = block_with(
        0x0044_3355,
        &data(|out| {
            out.u16(-1i16 as u16).u16(7).u32(8 | 2);
            out.u32(0).u32(0).u32(0).u32(106);
            let units = 0.001f64.to_bits();
            out.u32(units as u32).u32((units >> 32) as u32);
        }),
        &metadata,
    );
    let more = [
        block(0xFFFF_FF12, |out| {
            out.string("Engine").u32(3).floats(&[1.0, 2.0, 3.0, 4.0]);
            out.floats(&[-1.0, -2.0, -3.0]).floats(&[5.0, 6.0, 7.0]);
            out.u32(2)
                .string("engine.u3d")
                .string("http://host/engine.u3d");
            out.u32(2).u8(0).string("Piston*").u8(1).u32(0xFFFF_FF22);
            out.u8(3).string("Bay");
        }),
        block(0xFFFF_FF15, |out| {
            out.u32(5);
        }),
        block(0xFFFF_FF16, |out| {
            out.string("Surfaces").u32(1);
            out.u32(0x0403_0201).u16(0x0605).u16(0x0807);
            for byte in 9..=16 {
                out.u8(byte);
            }
            out.u32(0x100).u32(2).u32(0x101).u32(0x102).string("Vendor");
            out.u32(1).string("http://host/").string("Told there");
        }),
        // Two blocks of the extension and one nobody declares, wherever they
        // stand.
        block(0x100, |out| {
            out.string("Hull").u32(0).u32(77);
        }),
        block(0x100, |out| {
            out.string("Deck").u32(0);
        }),
        block(0xFFFF_FF99, |_| {}),
    ];
    bytes.extend(more.iter().flatten());
    bytes
}

fn the_file_itself_reads_to_what_it_states() {
    let scene = Scene::parse(the_rest_of_a_file()).unwrap();
    assert_eq!(scene.version, [-1, 7]);
    assert_eq!(scene.units, Some(0.001));
    let kept = |attributes, key: &str, value: &[u8]| Metadata {
        attributes,
        key: name(key),
        value: value.to_vec(),
    };
    assert_eq!(
        scene.metadata,
        [kept(0x40, "Author", b"nobody"), kept(1, "Data", &[1, 0, 2])]
    );
    let engine = FileReference {
        scope: name("Engine"),
        bounds: Bounds {
            sphere: Some(Sphere {
                centre: [1.0, 2.0, 3.0],
                radius: 4.0,
            }),
            corners: Some([[-1.0, -2.0, -3.0], [5.0, 6.0, 7.0]]),
        },
        addresses: vec![name("engine.u3d"), name("http://host/engine.u3d")],
        filters: vec![Filter::Name(name("Piston*")), Filter::Kind(0xFFFF_FF22)],
        collision: Collision::ScopeCollided,
        world: name("Bay"),
    };
    assert_eq!(scene.references, [engine]);
    let surfaces = Extension {
        name: name("Surfaces"),
        id: [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16],
        declares: 0x100,
        continues: vec![0x101, 0x102],
        vendor: name("Vendor"),
        addresses: vec![name("http://host/")],
        information: name("Told there"),
    };
    assert_eq!(scene.extensions, [surfaces]);
    // Each kind that is passed over is told of once.
    let unread = |kind, extension: &str| Warning::Unread {
        kind,
        extension: name(extension),
    };
    assert_eq!(
        scene.warnings,
        [unread(0x100, "Surfaces"), unread(0xFFFF_FF99, "")]
    );
}

fn unbounded(out: &mut Writer) {
    out.u32(0);
}

fn mesh_of_nothing(called: &str) -> Vec<u8> {
    block(0xFFFF_FF31, |out| {
        // The counts, the resolutions, the quality factors, the steps and
        // the normals' numbers, and no bone.
        out.string(called).u32(0).u32(0);
        out.floats(&[0.0; 7]).floats(&[0.0; 2]).floats(&[0.0; 3]);
        out.floats(&[0.0; 5]).floats(&[0.0; 3]).u32(0);
    })
}

/// A chain of each kind, with every modifier the standard has in one of them.
fn every_chain() -> Vec<Vec<u8>> {
    let shading = |called: &str, at: u32, attributes: u32| {
        block(0xFFFF_FF45, |out| {
            out.string(called).u32(at).u32(attributes).u32(2);
            out.u32(1).string("Paint").u32(2).string("Dust").string("");
        })
    };
    let level = |called: &str, at: u32| {
        block(0xFFFF_FF46, |out| {
            out.string(called).u32(at).u32(1).f32(0.5).f32(0.75);
        })
    };
    let subdivision = block(0xFFFF_FF42, |out| {
        out.string("Hull").u32(1).u32(3).u32(4).f32(0.1).f32(0.2);
    });
    let weights = block(0xFFFF_FF44, |out| {
        out.string("Hull").u32(2).u32(1).f32(0.01).u32(0);
    });
    let animation = block(0xFFFF_FF43, |out| {
        out.string("Ship").u32(2).u32(0b1001).f32(2.0).u32(1);
        out.string("Roll").u32(3).f32(40.0).f32(0.5).f32(100.0);
    });
    let glyphs = block(0xFFFF_FF41, |out| {
        out.string("Sign").u32(0).u32(1).u32(9);
        out.u32(0).u32(1).u32(2).u32(3).floats(&[1.0, 2.0]);
        out.u32(4).floats(&[3.0, 4.0]);
        out.u32(5).floats(&[5.0, 6.0, 7.0, 8.0, 9.0, 10.0]);
        out.u32(6).u32(7).floats(&[11.0, 0.0]).u32(8);
        out.floats(&numbered(1.0));
    });
    let model_node = block(0xFFFF_FF22, |out| {
        out.string("Ship");
        hung(out, "", &IDENTITY);
        out.string("Hull").u32(1);
    });
    let texture = block(0xFFFF_FF55, |out| {
        out.string("Wood").u32(4).u32(4).u8(0x0E).u32(0);
    });
    let of_an_extension = block(0x200, |out| {
        out.string("Wood").u32(1);
    });
    vec![
        // A chain of a name five bytes long, so what pads its count is
        // there, with both bounds.
        chain(
            "Hull!",
            1,
            |out| {
                out.u32(3).floats(&[1.0, 2.0, 3.0, 4.0]);
                out.floats(&[-1.0, -2.0, -3.0]).floats(&[5.0, 6.0, 7.0]);
            },
            &[
                mesh_of_nothing("Hull!"),
                subdivision,
                weights,
                shading("Hull!", 3, 1),
                level("Hull!", 4),
            ],
        ),
        chain(
            "Ship",
            0,
            unbounded,
            &[model_node, shading("Ship", 1, 6), animation],
        ),
        chain("Sign", 1, unbounded, &[glyphs]),
        chain("Wood", 2, unbounded, &[texture, of_an_extension]),
    ]
}

#[test]
fn a_chain_holds_its_modifiers_in_order() {
    let scene = read(2, &every_chain());
    let shaders = |mesh, lines, points| {
        Modifier::Shading(Shading {
            mesh,
            lines,
            points,
            glyphs: false,
            parts: vec![vec![name("Paint")], vec![name("Dust"), name("")]],
        })
    };
    let hull = scene.models.find("Hull!").unwrap();
    assert_eq!(hull.bounds.sphere.unwrap().radius, 4.0);
    assert_eq!(hull.bounds.corners.unwrap()[1], [5.0, 6.0, 7.0]);
    let [divided, moved, painted, detail] = hull.modifiers.as_slice() else {
        panic!("four modifiers, and not {:?}", hull.modifiers);
    };
    assert_eq!(
        *divided,
        Modifier::Subdivision(Subdivision {
            enabled: true,
            adaptive: true,
            depth: 4,
            tension: 0.1,
            error: 0.2,
        })
    );
    let Modifier::BoneWeights(weights) = moved else {
        panic!("bone weights second, and not {moved:?}");
    };
    assert!(weights.mesh && !weights.lines && !weights.points);
    assert_eq!(*painted, shaders(true, false, false));
    assert_eq!(
        *detail,
        Modifier::LevelOfDetail(LevelOfDetail {
            automatic: true,
            bias: 0.5,
            level: 0.75,
        })
    );

    let ship = scene.nodes.find("Ship").unwrap();
    assert_eq!(ship.bounds, Bounds::default());
    let rolling = Modifier::Animation(Animation {
        playing: true,
        root_locked: false,
        single_track: false,
        blended: true,
        time_scale: 2.0,
        motions: vec![MotionUse {
            motion: name("Roll"),
            repeated: true,
            synchronised: true,
            offset: 40.0,
            time_scale: 0.5,
        }],
        blend_time: 100.0,
    });
    assert_eq!(ship.modifiers, [shaders(false, true, true), rolling]);

    // A chain of letters alone is a model of them.
    let sign = scene.models.find("Sign").unwrap();
    assert_eq!(sign.geometry, Geometry::default());
    assert_eq!(
        sign.modifiers,
        [Modifier::Glyphs(Glyphs {
            billboard: true,
            one_shading: false,
            commands: vec![
                GlyphCommand::StartString,
                GlyphCommand::StartGlyph,
                GlyphCommand::StartPath,
                GlyphCommand::MoveTo([1.0, 2.0]),
                GlyphCommand::LineTo([3.0, 4.0]),
                GlyphCommand::CurveTo([[5.0, 6.0], [7.0, 8.0], [9.0, 10.0]]),
                GlyphCommand::EndPath,
                GlyphCommand::EndGlyph([11.0, 0.0]),
                GlyphCommand::EndString,
            ],
            matrix: numbered(1.0),
        })]
    );
    assert_eq!(
        scene.textures.find("Wood").unwrap().modifiers,
        [Modifier::Unread {
            kind: 0x200,
            extension: name(""),
        }]
    );

    // What was named and is not there, by kind and by name, and what was
    // passed over before it.
    let missing = |kind, called: &str| Warning::Missing {
        kind,
        name: name(called),
    };
    assert_eq!(
        scene.warnings,
        [
            Warning::Unread {
                kind: 0x200,
                extension: name("")
            },
            missing(Kind::Model, "Hull"),
            missing(Kind::Shader, "Dust"),
            missing(Kind::Shader, "Paint"),
            missing(Kind::Motion, "Roll"),
        ]
    );
}

#[test]
fn a_broken_block_costs_only_itself() {
    let sound = [group_node("Before", ""), group_node("After", "")];
    // A kind of block, the name it is for, and its data.
    let light = data(|out| {
        out.string("Lamp").u32(1).u8(1).floats(&[0.5; 4]);
        out.floats(&[1.0, 0.0, 0.0, 0.0, 1.0]);
    });
    // Cut anywhere, it is dropped and its neighbours stand.
    for cut in 0..light.len() {
        let broken = block_with(0xFFFF_FF51, &light[..cut], &[]);
        let scene = read(0, &[sound[0].clone(), broken, sound[1].clone()]);
        assert_eq!(scene.nodes.len(), 2, "cut at {cut}");
        assert!(scene.lights.is_empty(), "cut at {cut}");
        let known = if cut < 6 { "" } else { "Lamp" };
        let dropped = Warning::Block {
            kind: 0xFFFF_FF51,
            name: name(known),
            reason: Refused::CutOff,
        };
        assert_eq!(scene.warnings, [dropped], "cut at {cut}");
    }

    // In a chain the same: what is sound of the chain stands.
    let paint = block(0xFFFF_FF45, |out| {
        out.string("Hull").u32(1).u32(1).u32(0);
    });
    let torn = block(0xFFFF_FF46, |out| {
        out.string("Hull").u32(2).u32(1).f32(0.5);
    });
    let hull = chain(
        "Hull",
        1,
        unbounded,
        &[
            mesh_of_nothing("Hull"),
            torn,
            mesh_of_nothing("Hull"),
            paint,
        ],
    );
    let scene = read(0, &[hull, sound[1].clone()]);
    assert_eq!(scene.models.get("Hull").modifiers.len(), 1);
    assert_eq!(scene.nodes.len(), 1);
    let dropped = |kind, reason| Warning::Block {
        kind,
        name: name("Hull"),
        reason,
    };
    assert_eq!(
        scene.warnings,
        [
            dropped(0xFFFF_FF46, Refused::CutOff),
            // A chain is of one thing, and here is a second.
            dropped(0xFFFF_FF31, Refused::Broken),
        ]
    );
    // A chain of nothing declares nothing.
    for of in 0..3 {
        let scene = read(0, &[chain("Hull", of, unbounded, &[]), sound[1].clone()]);
        assert_eq!(scene.warnings, [dropped(0xFFFF_FF14, Refused::Broken)]);
        assert_eq!((scene.models.len(), scene.nodes.len()), (0, 1));
    }

    // What carries on a thing that is not there, or not of its kind.
    let base = |called: &str| {
        block(0xFFFF_FF3B, |out| {
            out.string(called).u32(0);
        })
    };
    let points = block(0xFFFF_FF36, |out| {
        out.string("Hull").u32(0).u32(0).floats(&[0.0; 7]);
        out.floats(&[0.0; 11]).u32(0);
    });
    let image = block(0xFFFF_FF5C, |out| {
        out.string("Wood").u32(0);
    });
    let scene = read(0, &[points, base("Hull"), base("Keel"), image]);
    let unheralded = |kind, called: &str| Warning::Unheralded {
        kind,
        name: name(called),
    };
    assert_eq!(
        scene.warnings,
        [
            dropped(0xFFFF_FF3B, Refused::Broken),
            unheralded(0xFFFF_FF3B, "Keel"),
            unheralded(0xFFFF_FF5C, "Wood"),
        ]
    );

    // The world is nobody's to declare anew.
    let scene = read(0, &[group_node("", "Before"), sound[0].clone()]);
    assert_eq!(scene.warnings, [Warning::Default { kind: Kind::Node }]);
    assert_eq!(scene.nodes.len(), 1);
}

#[test]
fn a_file_that_breaks_off_is_read_as_far_as_it_goes() {
    let whole = file(0, &[group_node("A", ""), group_node("B", "")]);
    let second = whole.len() - group_node("B", "").len();
    // From the first byte of the second block to the last of its data, which
    // three bytes pad.
    let padded = whole.len() - 3;
    for cut in second + 1..padded {
        let scene = Scene::parse(&whole[..cut]).unwrap();
        assert_eq!(scene.nodes.len(), 1, "cut at {cut}");
        assert_eq!(scene.warnings, [Warning::CutOff { at: second }]);
    }
    for cut in padded..=whole.len() {
        let scene = Scene::parse(&whole[..cut]).unwrap();
        assert_eq!((scene.nodes.len(), scene.warnings.len()), (2, 0));
    }
    // Nothing before the end of the header is a file, and what follows the
    // end the file states is not it.
    for cut in 0..36 {
        let read = Scene::parse(&whole[..cut]);
        assert_eq!(read.err(), Some(SceneError::NoHeader), "cut at {cut}");
    }
    let mut followed = whole.clone();
    followed.extend(b"\r\nendstream, and more of what is not a block");
    let scene = Scene::parse(followed).unwrap();
    assert_eq!((scene.nodes.len(), scene.warnings.len()), (2, 0));
}

#[test]
fn metadata_is_kept_as_far_as_it_goes() {
    let kept = data(|out| {
        out.u32(2).u32(0).string("Key").string("Value");
        out.u32(0).string("Next").u16(9).u8(b'?');
    });
    let node = data(|out| {
        out.string("A");
        hung(out, "", &IDENTITY);
    });
    let scene = read(0, &[block_with(0xFFFF_FF21, &node, &kept)]);
    let metadata = &scene.nodes.find("A").unwrap().metadata;
    assert_eq!(metadata.len(), 1);
    assert_eq!(metadata[0].value, b"Value");
    let warning = Warning::Metadata {
        kind: 0xFFFF_FF21,
        name: name("A"),
    };
    assert_eq!(scene.warnings, [warning]);
}

#[test]
fn a_circle_of_nodes_is_told_of() {
    let scene = read(
        0,
        &[
            group_node("A", "C"),
            group_node("B", "A"),
            group_node("C", "B"),
            group_node("D", ""),
            group_node("E", "E"),
        ],
    );
    // One of the first three closes their circle, and E its own.
    let [Warning::Circle { node: first }, Warning::Circle { node: second }] =
        scene.warnings.as_slice()
    else {
        panic!("two circles, and not {:?}", scene.warnings);
    };
    assert_eq!((first, second), (&name("A"), &name("E")));
    assert_eq!(scene.instances().places.len(), 1);
}

/// A motion of one track with three frames, its numbers in the contexts the
/// standard names (9.8.6.5.5). A step turns by a tenth, and time goes by
/// quarters.
fn moving(profile: u32) -> Vec<u8> {
    const TIME: [Context; 2] = [Context(0), Context(1)];
    const DISPLACEMENT: [Context; 2] = [Context(2), Context(3)];
    const ROTATION: [Context; 2] = [Context(4), Context(5)];
    const SCALE: [Context; 2] = [Context(6), Context(7)];
    let mut out = Writer::new(profile == 4);
    out.string("Spin").u32(1).f32(0.25).f32(0.1);
    out.string("Track").u32(3).f32(0.5).f32(0.125);
    out.f32(1.0).floats(&[10.0, 20.0, 30.0]);
    out.floats(&[1.0, 0.0, 0.0, 0.0]).floats(&[1.0; 3]);
    // Later by 4 steps, moved by +2, −3 and 0 steps of a half.
    out.adaptive_u8(TIME[0], 0).adaptive_u32(TIME[1], 4);
    out.adaptive_u8(DISPLACEMENT[0], 0b010);
    for steps in [2, 3, 0] {
        out.adaptive_u32(DISPLACEMENT[1], steps);
    }
    // Turned by 0.6 about the third axis, backwards.
    out.adaptive_u8(ROTATION[0], 0b1000);
    for steps in [0, 0, 6] {
        out.adaptive_u32(ROTATION[1], steps);
    }
    out.adaptive_u8(SCALE[0], 0b001);
    for steps in [4, 0, 8] {
        out.adaptive_u32(SCALE[1], steps);
    }
    // And the last frame whole.
    out.f32(9.0).floats(&[1.0, 2.0, 3.0]);
    out.floats(&[0.0, 1.0, 0.0, 0.0]).floats(&[2.0; 3]);
    block_with(0xFFFF_FF56, &out.finish(), &[])
}

#[test]
fn a_motion_moves_as_its_frames_state() {
    for profile in [0, 4] {
        let scene = read(profile, &[moving(profile)]);
        assert_eq!(scene.warnings, []);
        let motion = scene.motions.find("Spin").unwrap();
        let tracks = scene.tracks(motion, &mut Budget::new()).unwrap();
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].name, name("Track"));
        let [first, middle, last] = tracks[0].frames.as_slice() else {
            panic!("three frames");
        };
        assert_eq!((first.time, last.time), (1.0, 9.0));
        assert_eq!(last.rotation, [0.0, 1.0, 0.0, 0.0]);
        assert_eq!(middle.time, 2.0);
        assert_eq!(middle.displacement, [11.0, 18.5, 30.0]);
        assert_eq!(middle.scale, [0.5, 1.0, 2.0]);
        let turned = [0.8, 0.0, 0.0, -0.6];
        for (read, stated) in middle.rotation.iter().zip(turned) {
            assert!((read - stated).abs() < 1e-6, "{:?}", middle.rotation);
        }
    }
}

#[test]
fn two_turns_are_one_after_the_other() {
    // A quarter about the first axis, and then, as the first left them, a
    // quarter about the second: together a third about the diagonal.
    let half = std::f64::consts::FRAC_1_SQRT_2;
    let both = turned([half, half, 0.0, 0.0], [half, 0.0, half, 0.0]);
    for part in both {
        assert!((part - 0.5).abs() < 1e-12, "{both:?}");
    }
}

/// A mesh whose four positions two bones move, then none, one and three.
fn weighted(profile: u32) -> Vec<u8> {
    // The contexts of 9.7.4.6.
    const COUNT: Context = Context(0);
    const BONE: Context = Context(1);
    const WEIGHT: Context = Context(2);
    let mut out = Writer::new(profile == 4);
    out.string("Leg").u32(1).u32(1).f32(0.125).u32(4);
    out.adaptive_u32(COUNT, 2);
    out.adaptive_u32(BONE, 0).adaptive_u32(BONE, 5);
    out.adaptive_u32(WEIGHT, 3);
    out.adaptive_u32(COUNT, 0);
    out.adaptive_u32(COUNT, 1).adaptive_u32(BONE, 7);
    out.adaptive_u32(COUNT, 3);
    for bone in [1, 2, 3] {
        out.adaptive_u32(BONE, bone);
    }
    out.adaptive_u32(WEIGHT, 2).adaptive_u32(WEIGHT, 4);
    let weights = block_with(0xFFFF_FF44, &out.finish(), &[]);
    chain("Leg", 1, unbounded, &[mesh_of_nothing("Leg"), weights])
}

#[test]
fn the_weights_of_a_position_come_to_one() {
    for profile in [0, 4] {
        let scene = read(profile, &[weighted(profile)]);
        let [Modifier::BoneWeights(weights)] = scene.models.get("Leg").modifiers.as_slice() else {
            panic!("one modifier");
        };
        assert_eq!(weights.positions, 4);
        let weights = scene.weights(weights, &mut Budget::new()).unwrap();
        let of = |position| -> Vec<(u32, f32)> {
            let all = weights.of(position).iter();
            all.map(|one| (one.bone, one.weight)).collect()
        };
        assert_eq!(weights.positions(), 4);
        assert_eq!(of(0), [(0, 0.375), (5, 0.625)]);
        assert_eq!(of(1), []);
        assert_eq!(of(2), [(7, 1.0)]);
        assert_eq!(of(3), [(1, 0.25), (2, 0.5), (3, 0.25)]);
        assert_eq!(of(4), []);
    }
}

/// A motion of a track that says it has the most frames there can be, whose
/// differences are nought. After the first few they take next to no room, so
/// what the block holds of them is far past its size.
fn still(frames: u32) -> Vec<u8> {
    let mut out = Writer::default();
    out.string("Still").u32(1).f32(1.0).f32(1.0);
    out.string("Track").u32(u32::MAX).f32(1.0).f32(1.0);
    out.floats(&[0.0; 11]);
    for _ in 0..frames {
        for context in [0, 1, 2, 3, 3, 3, 4, 5, 5, 5, 6, 7, 7, 7] {
            if context % 2 == 0 {
                out.adaptive_u8(Context(context), 0);
            } else {
                out.adaptive_u32(Context(context), 0);
            }
        }
    }
    block_with(0xFFFF_FF56, &out.finish(), &[])
}

#[test]
fn a_motion_stops_at_its_ceilings() {
    let scene = read(0, &[still(3000)]);
    let motion = scene.motions.find("Still").unwrap();
    let frame = size_of::<KeyFrame>() as u64;
    let within = |bytes, steps| scene.tracks(motion, &mut Budget::of(bytes, steps)).err();
    assert_eq!(within(100 * frame, 1 << 20), Some(Refused::TooLarge));
    assert_eq!(within(1 << 30, 1000), Some(Refused::TooLong));
    assert_eq!(within(1 << 30, 1 << 30), Some(Refused::CutOff));

    // What is refused gives its bytes back, and not its steps.
    let mut budget = Budget::of(100 * frame, 1 << 20);
    for _ in 0..3 {
        let refused = scene.tracks(motion, &mut budget).err();
        assert_eq!(refused, Some(Refused::TooLarge));
    }
    let mut budget = Budget::of(1 << 30, 1000);
    for _ in 0..3 {
        let refused = scene.tracks(motion, &mut budget).err();
        assert_eq!(refused, Some(Refused::TooLong));
    }
    // And what is decoded keeps both: a second takes what the first left.
    let scene = read(0, &[moving(0)]);
    let motion = scene.motions.find("Spin").unwrap();
    let whole = 3 * frame + size_of::<Track>() as u64;
    let mut budget = Budget::of(whole, 1 << 20);
    assert!(scene.tracks(motion, &mut budget).is_ok());
    let refused = scene.tracks(motion, &mut budget).err();
    assert_eq!(refused, Some(Refused::TooLarge));
}

/// The seeds of the `u3d` fuzz target by their names, which say what each is
/// for: `tests/u3d_seeds.rs` holds each to it.
fn seeds() -> Vec<(&'static str, Vec<u8>)> {
    // A scene that names nothing it does not hold: a mesh that bones move, on a
    // node under another, and a motion.
    let whole = |profile| {
        file(
            profile,
            &[
                group_node("Room", ""),
                block(0xFFFF_FF22, |out| {
                    out.string("Leg node");
                    hung(out, "Room", &IDENTITY);
                    out.string("Leg").u32(1);
                }),
                weighted(profile),
                moving(profile),
            ],
        )
    };
    let nodes = [group_node("A", ""), group_node("B", "A")];
    let two = file(0, &nodes);
    // Each node hangs from the one before twice over.
    let doubled: Vec<_> = (0..40)
        .map(|at: u32| {
            block(0xFFFF_FF21, |out| {
                out.string(&at.to_string());
                let above = at.checked_sub(1).map(|at| at.to_string());
                out.u32(2);
                for _ in 0..2 {
                    out.string(&above.clone().unwrap_or_default());
                    out.floats(&IDENTITY);
                }
            })
        })
        .collect();
    let torn = data(|out| {
        out.string("Lamp").u32(1).u8(1).f32(0.5);
    });
    let unheralded = block(0xFFFF_FF3B, |out| {
        out.string("Keel").u32(0);
    });
    let mut stray = two.clone();
    stray.extend(b"\r\nendstream");
    let mut seeds = vec![
        ("scene", whole(0)),
        ("scene-not-compressed", whole(4)),
        ("nodes-nested", two.clone()),
        ("nodes-then-stray-bytes", stray),
        ("crowded-nodes-doubled", file(0, &doubled)),
        ("spoilt-motion-without-end", file(0, &[still(200)])),
        ("warned-nodes-of-every-kind", file(0, &every_node())),
        // Declared, and nothing of them follows.
        ("short-shapes-of-every-kind", file(0, &every_shape())),
        ("warned-resources-of-every-kind", file(0, &every_resource())),
        ("warned-chains-of-every-kind", file(2, &every_chain())),
        ("warned-extension-and-the-rest", the_rest_of_a_file()),
        (
            "warned-block-torn",
            file(0, &[block_with(0xFFFF_FF51, &torn, &[])]),
        ),
        ("warned-block-unheralded", file(0, &[unheralded])),
        (
            "warned-circle",
            file(0, &[group_node("A", "B"), group_node("B", "A")]),
        ),
        ("warned-cut-off", two[..two.len() - 40].to_vec()),
        (
            "refused-another-format",
            b"PRC\0 is not this reader's".to_vec(),
        ),
        ("refused-header-cut", two[..30].to_vec()),
    ];
    seeds.extend(crate::clod::tests::seeds());
    seeds.extend(crate::raster::tests::seeds());
    seeds
}

/// Writes `fuzz/corpus/u3d` from [`seeds`]. Run with `--ignored` when a seed
/// changes; the corpus is committed, and a run that rewrites it is a diff to
/// read.
#[test]
#[ignore = "writes fuzz/corpus/u3d, which is committed"]
fn write_the_fuzz_seeds() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/corpus/u3d");
    std::fs::create_dir_all(&dir).expect("the corpus directory");
    for (name, bytes) in seeds() {
        std::fs::write(dir.join(name), bytes).expect("a seed is written");
    }
}

#[test]
fn the_committed_seeds_are_the_ones_this_file_writes() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/corpus/u3d");
    for (name, bytes) in seeds() {
        let committed =
            std::fs::read(dir.join(name)).unwrap_or_else(|error| panic!("{name}: {error}"));
        assert!(
            committed == bytes,
            "fuzz/corpus/u3d/{name} is not what this file writes: \
             `cargo test -p tinker-pdf-3d -- --ignored write_the_fuzz_seeds` writes it"
        );
    }
}
