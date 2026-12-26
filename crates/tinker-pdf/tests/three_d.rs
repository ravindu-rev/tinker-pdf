//! 3D annotations (ISO 32000-1 13.6): the dictionaries round their artwork, and
//! the models in it.

use tinker_pdf::three_d::scene::{Budget, Mesh, Picture, Placed, Shot, Viewpoint};
use tinker_pdf::three_d::{
    ActivatedBy, AnimationStyle, Artwork, ArtworkError, ArtworkFormat, ArtworkState, BoxSide,
    Camera, Clipping, ConeWidth, DeactivatedBy, InitialView, Lens, LightingScheme, RenderStyle,
    View, WindowPlace, MAX_ARTWORK_BYTES,
};
use tinker_pdf::{three_d, Document, ObjRef, PixelFormat};

#[path = "../../tinker-pdf-3d/tests/support/mod.rs"]
mod artwork_support;
use artwork_support::{cube, group, model, moved, paint, sheet, texture, view, HERE};
use artwork_support::{Layer, Paint};
mod codec_support;

/// An object of a file.
fn object(text: &str) -> Vec<u8> {
    text.as_bytes().to_vec()
}

/// A stream whose dictionary has `entries` beside its length.
fn stream(entries: &str, data: &[u8]) -> Vec<u8> {
    let mut out = format!("<< {entries} /Length {} >>\nstream\n", data.len()).into_bytes();
    out.extend(data);
    out.extend(b"\nendstream");
    out
}

/// A file of one page that declares `version` and has `annots` for its
/// `/Annots`, its other objects from the fifth on.
fn file(version: &str, annots: &str, objects: &[Vec<u8>]) -> Vec<u8> {
    let mut out = format!(
        "%PDF-{version}\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 300] /Annots {annots} >>\nendobj\n"
    )
    .into_bytes();
    for (index, object) in objects.iter().enumerate() {
        out.extend(format!("{} 0 obj\n", index + 5).bytes());
        out.extend(object);
        out.extend(b"\nendobj\n");
    }
    let size = objects.len() + 5;
    out.extend(format!("trailer\n<< /Size {size} /Root 1 0 R >>\n%%EOF\n").bytes());
    out
}

fn opened(version: &str, annots: &str, objects: &[Vec<u8>]) -> Document {
    Document::open(file(version, annots, objects)).expect("opens")
}

/// The artwork of an annotation with these entries, and of a stream whose
/// dictionary has those, which is object 6. The other objects come after it.
#[track_caller]
fn artwork(annotation: &str, of_stream: &str, objects: &[Vec<u8>]) -> Artwork {
    let annotation = format!("<< /Subtype /3D /Rect [0 0 100 50] /3DD 6 0 R {annotation} >>");
    let mut all = vec![object(&annotation), stream(of_stream, b"")];
    all.extend(objects.iter().cloned());
    let doc = opened("1.7", "[5 0 R]", &all);
    let mut artworks = doc.page(0).expect("a page").artworks();
    assert_eq!(artworks.len(), 1);
    artworks.remove(0)
}

/// The one view of a stream, whose dictionary has these entries.
#[track_caller]
fn only_view(entries: &str) -> View {
    let mut artwork = artwork("", &format!("/VA [<< {entries} >>]"), &[]);
    assert_eq!(artwork.views.len(), 1);
    artwork.views.remove(0)
}

/// The space inside a mesh whose faces go round against the clock from outside
/// it, by the pyramids from the origin to each.
fn volume(mesh: &Mesh) -> f64 {
    let place = |face, corner| {
        let position = mesh.corner(face, corner).expect("a corner").position;
        mesh.positions[position as usize].map(f64::from)
    };
    (0..mesh.len())
        .map(|face| {
            let [[a, b, c], [d, e, f], [g, h, i]] = [0, 1, 2].map(|corner| place(face, corner));
            (a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g)) / 6.0
        })
        .sum()
}

#[test]
fn views_read_and_meshes_export() {
    // Two boxes on a board, and a lid of two parts on the right one.
    let body = cube("Body", 2.0, &[&["Steel"]]);
    let mut lid = cube("Lid", 1.0, &[&["Glass", "Dust"], &["Steel"]]);
    for face in &mut lid.faces[8..] {
        face.2 = 1;
    }
    let mut blocks = vec![
        group("Pair", &[("", moved([10.0, 0.0, 0.0]))]),
        model("Left", &[("Pair", moved([-1.5, 0.0, 0.0]))], "Body"),
        model("Right", &[("Pair", moved([1.5, 0.0, 0.0]))], "Body"),
        model("Cover", &[("Right", moved([0.0, 0.0, 1.5]))], "Lid"),
        view("Eye", &[("Pair", moved([0.0, 0.0, 50.0]))]),
    ];
    let steel = [0.5, 0.5, 0.625];
    blocks.extend(paint("Steel", steel));
    blocks.extend(paint("Glass", [0.75, 1.0, 1.0]));
    blocks.extend(paint("Dust", [0.25; 3]));
    // Declarations go before what continues them.
    let [body, lid] = [body, lid].map(|mesh| mesh.blocks());
    blocks.extend([
        body[0].clone(),
        lid[0].clone(),
        body[1].clone(),
        lid[1].clone(),
    ]);

    let annotation = "<< /Type /Annot /Subtype /3D /Rect [310 220 10 20]
        /3DD 6 0 R /3DV (cut) /3DB [-140 90 140 -90] /3DI false
        /3DA << /A /PO /AIS /I /D /PC /DIS /L /TB false /NP true /Transparent true
            /Style /Windowed /Window << /Width << /Default 300 /Max 600 /Min 100 >>
                /Height 10 0 R /Position << /HAlign /Near /VAlign /Center /HOffset 4.5
                /VOffset -6 >> >> >>
        /3DU << /TSm 2 /TSn 3 /TU (m) /USn 1000 /UU (mm) >> >>";
    let of_stream = "/Type /3D /Subtype /U3D /VA 7 0 R /DV 0 /OnInstantiate 8 0 R
        /AN << /Subtype /Oscillating /PC 3 /TM 0.5 >>";
    let first = "<< /Type /3DView /XN (From above) /IN (above) /MS /M
        /C2W [1 0 0 0 -1 0 0 0 -1 10 0 40] /CO 38.5
        /P << /Subtype /O /OS 0.125 /OB /Min /CS /XNF /N 1 /F 80 >>
        /O 11 0 R /BG << /Subtype /SC /CS /DeviceRGB /C [0.25 0.5 0.75] /EA true >>
        /RM << /Subtype /TransparentWireframe /AC [/DeviceRGB 1 0 0] /FC [/DeviceRGB 0 1 0]
            /O 0.25 /CV 30 >>
        /LS << /Subtype /CAD >> /NR true
        /NA [ << /N (Left) /O 0.5 /V false >>
            << /N (Cover) /M [1 0 0 0 1 0 0 0 1 0 0 3] /RM << /Subtype /Solid >> >> ] >>";
    let second = "<< /XN (Cut open) /IN (cut) /MS /U3D /U3DPath [(Pair) (Eye)]
        /P << /Subtype /P /FOV 45 /PS /H /CS /ANF >>
        /SA [ << /C [10 0 0] /O [null 90 -30] /PO 0.75 /PC [/DeviceRGB 0 0 1] /IV true
            /IC [/DeviceRGB 1 1 0] /PV false /ST true /SC true >> ] >>";
    let doc = opened(
        "1.7",
        "[5 0 R]",
        &[
            object(annotation),
            stream(of_stream, &artwork_support::file(&blocks)),
            object("[9 0 R 12 0 R]"),
            stream("", b"// Nothing is run."),
            object(first),
            object("<< /Default 200 /Max 400 /Min 80 >>"),
            stream("/Type /XObject /Subtype /Form /BBox [0 0 1 1]", b""),
            object(second),
        ],
    );

    let [r5, r6, r8, r9, r11, r12] = [5, 6, 8, 9, 11, 12].map(|num| ObjRef { num, gen: 0 });
    let artwork = doc.artwork(r5).expect("a 3D annotation");
    let [listed] = &doc.page(0).expect("a page").artworks()[..] else {
        panic!("one annotation");
    };
    assert_eq!(*listed, artwork);
    assert_eq!(doc.artwork(r6), None);

    assert_eq!(artwork.annotation, Some(r5));
    assert_eq!((artwork.stream, artwork.shared), (Some(r6), None));
    assert_eq!(artwork.format, Some(ArtworkFormat::U3d));
    assert_eq!(artwork.view_box, [-140.0, -90.0, 140.0, 90.0]);
    assert!(!artwork.interactive && !artwork.incomplete);
    assert_eq!(artwork.script, Some(r8));
    let AnimationStyle::Oscillating(playing) = artwork.animation else {
        panic!("{:?}", artwork.animation);
    };
    assert_eq!((playing.times, playing.speed), (Some(3), 0.5));
    let units = artwork.units.as_ref().expect("units");
    let stated = [&units.t, &units.u, &units.d].map(|unit| (unit.name.as_deref(), unit.scale));
    assert_eq!(
        stated,
        [
            (Some("m"), [2.0, 3.0]),
            (Some("mm"), [1.0, 1000.0]),
            (None, [1.0, 1.0])
        ]
    );

    let activation = &artwork.activation;
    assert_eq!(activation.activated, ActivatedBy::PageOpened);
    assert_eq!(activation.active, ArtworkState::Instantiated);
    assert_eq!(activation.deactivated, DeactivatedBy::PageClosed);
    assert_eq!(activation.inactive, ArtworkState::Live);
    assert!(!activation.toolbar && activation.navigation && activation.transparent);
    let window = activation.window.expect("a window");
    let sizes = [window.width, window.height].map(|size| [size.first, size.most, size.least]);
    assert_eq!(sizes, [[300, 600, 100], [200, 400, 80]]);
    assert_eq!(window.place, [WindowPlace::Near, WindowPlace::Centre]);
    assert_eq!(window.offset, [4.5, -6.0]);

    let [above, cut] = &artwork.views[..] else {
        panic!("{} views", artwork.views.len());
    };
    assert_eq!(artwork.initial, InitialView::Listed(1));
    assert_eq!(artwork.initial_view(), Some(cut));

    assert_eq!(above.reference, Some(r9));
    assert_eq!(above.name.as_deref(), Some("From above"));
    assert_eq!(above.internal_name.as_deref(), Some("above"));
    let down = [
        1.0, 0.0, 0.0, 0.0, -1.0, 0.0, 0.0, 0.0, -1.0, 10.0, 0.0, 40.0,
    ];
    assert_eq!(above.camera, Camera::Matrix(down));
    assert_eq!(above.orbit, Some(38.5));
    assert_eq!(
        above.projection.lens,
        Lens::Orthographic {
            scale: 0.125,
            fitted: Some(BoxSide::Shorter)
        }
    );
    assert_eq!(
        above.projection.clipping,
        Clipping::Stated {
            near: Some(1.0),
            far: Some(80.0)
        }
    );
    assert_eq!(above.overlay, Some(r11));
    assert_eq!(above.background.colour, [0.25, 0.5, 0.75]);
    assert!(above.background.whole);
    let mode = above.render_mode.expect("a render mode");
    assert_eq!(mode.style, RenderStyle::TransparentWireframe);
    assert_eq!(mode.edge_colour, [1.0, 0.0, 0.0]);
    assert_eq!(mode.face_colour, Some([0.0, 1.0, 0.0]));
    assert_eq!((mode.opacity, mode.crease), (0.25, 30.0));
    assert_eq!(above.lighting, Some(LightingScheme::Cad));
    assert_eq!(above.cross_sections, None);
    assert!(above.restores_nodes);
    let [left, cover] = &above.nodes[..] else {
        panic!("{:?}", above.nodes);
    };
    assert_eq!(left.node.text(), "Left");
    assert_eq!((left.opacity, left.visible), (Some(0.5), Some(false)));
    assert_eq!((left.matrix, left.render_mode), (None, None));
    assert_eq!((cover.opacity, cover.visible), (None, None));
    let raised = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 3.0];
    assert_eq!(cover.matrix, Some(raised));
    let style = cover.render_mode.map(|mode| mode.style);
    assert_eq!(style, Some(RenderStyle::Solid));

    assert_eq!(cut.reference, Some(r12));
    let Camera::Node(path) = &cut.camera else {
        panic!("{:?}", cut.camera);
    };
    let path: Vec<_> = path.iter().map(|name| name.text()).collect();
    assert_eq!(path, ["Pair", "Eye"]);
    assert_eq!(
        cut.projection.lens,
        Lens::Perspective {
            field_of_view: 45.0,
            width: ConeWidth::Side(BoxSide::Height)
        }
    );
    assert_eq!(cut.projection.clipping, Clipping::Automatic);
    let [plane] = cut.cross_sections.as_deref().expect("cross-sections") else {
        panic!("{:?}", cut.cross_sections);
    };
    assert_eq!(plane.centre, [10.0, 0.0, 0.0]);
    assert_eq!(plane.orientation, [None, Some(90.0), Some(-30.0)]);
    assert_eq!((plane.colour, plane.opacity), ([0.0, 0.0, 1.0], 0.75));
    assert_eq!(plane.outline_colour, [1.0, 1.0, 0.0]);
    assert!(!plane.shown && plane.outlined);
    assert!(plane.section_transparency && plane.section_capping);

    // The models: the counts are those the blocks state, wherever they stand.
    let scene = artwork.scene(&doc).expect("a scene");
    assert_eq!(scene.warnings, []);
    let placed = scene.placed(&mut Budget::new());
    assert!(!placed.cut);
    let found = |name: &str| -> &Placed<'_> {
        let mut named = placed.models.iter().filter(|at| at.node.text() == name);
        let found = named.next().unwrap_or_else(|| panic!("no {name}"));
        assert!(named.next().is_none(), "{name} stands twice");
        found
    };
    assert_eq!(placed.models.len(), 3);
    for (name, resource, place, side) in [
        ("Left", "Body", [8.5, 0.0, 0.0], 2.0),
        ("Right", "Body", [11.5, 0.0, 0.0], 2.0),
        ("Cover", "Lid", [11.5, 0.0, 1.5], 1.0f64),
    ] {
        let model = found(name);
        assert_eq!(model.shown.name.text(), resource);
        assert_eq!(model.to_world[12..15], place, "{name}");
        let mesh = model.mesh.as_ref().expect("a mesh");
        assert_eq!(mesh.stopped, None);
        assert_eq!(mesh.positions.len(), 8, "{name}");
        assert_eq!(mesh.normals.len(), 6, "{name}");
        assert_eq!(mesh.len(), 12, "{name}");
        assert_eq!(volume(mesh), side * side * side, "{name}");
        // Each face has its normal at all its corners, square to it.
        for face in 0..mesh.len() {
            let corners = [0, 1, 2].map(|corner| mesh.corner(face, corner).expect("a corner"));
            let normal = corners[0].normal.expect("a normal");
            assert!(corners.iter().all(|corner| corner.normal == Some(normal)));
            let out = mesh.normals[normal as usize];
            let far = corners.map(|corner| {
                let place = mesh.positions[corner.position as usize];
                place.iter().zip(out).map(|(at, out)| at * out).sum::<f32>()
            });
            assert_eq!(far.map(f64::from), [side / 2.0; 3], "{name}");
        }
    }
    let cover = found("Cover");
    let mesh = cover.mesh.as_ref().expect("a mesh");
    let parts: Vec<_> = (0..mesh.len()).filter_map(|face| mesh.part(face)).collect();
    assert_eq!(parts, [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1]);
    let shaders = |part| {
        let names = cover.shown.shaders(part).iter();
        names.map(|name| name.to_string()).collect::<Vec<_>>()
    };
    assert_eq!(
        [shaders(0), shaders(1)],
        [vec!["Glass", "Dust"], vec!["Steel"]]
    );

    // A shader's name leads to what it is made of.
    let shader = scene.shaders.get(&cover.shown.shaders(1)[0]);
    let material = scene.materials.get(&shader.material);
    assert_eq!(material.diffuse, Some(steel));
    assert!(shader.lit && shader.textures.is_empty());

    // What the views name is there to be found.
    let places = above.nodes.iter().map(|node| node.node.find(&scene.nodes));
    let places: Vec<_> = places
        .map(|at| {
            scene
                .nodes
                .at(at.expect("a node"))
                .expect("a node")
                .0
                .to_string()
        })
        .collect();
    assert_eq!(places, ["Left", "Cover"]);
}

/// Tables 298, 299 and 304 to 313: what an annotation and a view that state
/// nothing are.
#[test]
fn an_artworks_textures_are_on_its_picture() {
    // One is four pixels and one is a colour over it, by half; the second is a
    // PNG that the file calls a JPEG.
    let png = |width: u32, height: u32, data: &[u8]| {
        let source = tinker_pdf_filters::PngSource {
            width,
            height,
            colour: tinker_pdf_filters::PngColour::Rgb,
            stride: 3 * width as usize,
            data,
        };
        tinker_pdf_filters::png_encode(&source).expect("encodes")
    };
    let four = png(2, 2, &[255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255]);
    let grey = png(1, 1, &[51, 51, 51]);
    let mut mesh = sheet("Sheet", 2.0, &[&["Paint"]]);
    let corners = [
        [0.0, 1.0, 0.0, 1.0],
        [2.0, 1.0, 0.0, 1.0],
        [0.0, -1.0, 0.0, 1.0],
    ];
    mesh.layers = vec![(2, corners.to_vec()); 2];
    let mut half = Layer::new("Grey");
    (half.channel, half.blend, half.constant) = (1, 3, Some(0.5));
    let mut paint = Paint::new("Paint", [1.0; 3]);
    (paint.lit, paint.layers) = (false, vec![Layer::new("Four"), half]);
    let mut blocks = vec![model("Sheet", &[("", HERE)], "Sheet")];
    blocks.extend(mesh.blocks());
    blocks.extend(paint.blocks());
    blocks.extend(texture("Four", [2, 2], 0x0E, &[(2, 0x0E, &four)]));
    blocks.extend(texture("Grey", [1, 1], 0x0E, &[(1, 0x0E, &grey)]));

    let picture = drawn_from_above(&blocks, [2, 2]);
    assert_eq!((&picture.bare[..], &picture.lost[..]), (&[][..], &[][..]));
    // Half of each colour and half of a fifth.
    let [full, none] = [39_321u16, 6554];
    let wanted = [
        [full, none, none],
        [none, full, none],
        [none, none, full],
        [full; 3],
    ];
    for (pixel, wanted) in picture.pixels.iter().zip(wanted) {
        let near = pixel
            .iter()
            .zip(wanted)
            .all(|(is, wanted)| is.abs_diff(wanted) < 3);
        assert!(near, "{pixel:?} is not {wanted:?}");
    }
}

/// A file of U3D that stands by itself draws what the same file in a document
/// does, its textures with it, and its picture is a bitmap whole and in windows.
/// One larger than the picture is none.
#[test]
fn a_scene_by_itself_is_drawn_as_a_bitmap() {
    let four = [255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255];
    let four = tinker_pdf_filters::png_encode(&tinker_pdf_filters::PngSource {
        width: 2,
        height: 2,
        colour: tinker_pdf_filters::PngColour::Rgb,
        stride: 6,
        data: &four,
    });
    let mut mesh = sheet("Sheet", 2.0, &[&["Paint"]]);
    let corners = [
        [0.0, 1.0, 0.0, 1.0],
        [2.0, 1.0, 0.0, 1.0],
        [0.0, -1.0, 0.0, 1.0],
    ];
    mesh.layers = vec![(1, corners.to_vec())];
    let mut paint = Paint::new("Paint", [1.0; 3]);
    (paint.lit, paint.layers) = (false, vec![Layer::new("Four")]);
    let mut blocks = vec![model("Sheet", &[("", HERE)], "Sheet")];
    blocks.extend(mesh.blocks());
    blocks.extend(paint.blocks());
    let image = four.expect("encodes");
    blocks.extend(texture("Four", [2, 2], 0x0E, &[(2, 0x0E, &image)]));

    let size = [6, 4];
    let picture = drawn_from_above(&blocks, size);
    let scene = three_d::read_scene(artwork_support::file(&blocks)).expect("a scene");
    let shot = from_above(size);
    assert_eq!(scene.draw(&shot, &mut Budget::new()), Ok(picture.clone()));
    assert_eq!(picture.bare, []);

    let bitmap = three_d::bitmap(&picture);
    assert_eq!([bitmap.width, bitmap.height], size);
    assert_eq!((bitmap.format, bitmap.stride), (PixelFormat::Rgb16, 36));
    let samples = |data: &[u8]| -> Vec<u16> {
        let pairs = data.chunks_exact(2);
        pairs
            .map(|two| u16::from_be_bytes([two[0], two[1]]))
            .collect()
    };
    assert_eq!(samples(&bitmap.data), picture.pixels.concat());
    assert!(bitmap.to_png().is_some(), "it is a whole bitmap");

    let staged = scene.stage(&shot, &mut Budget::new()).expect("it is ready");
    let (whole, crowded) = three_d::window(&staged, [0, 0], size).expect("all of it");
    assert_eq!((&whole.data, crowded), (&bitmap.data, picture.crowded));
    let (part, _) = three_d::window(&staged, [1, 2], [3, 2]).expect("a part of it");
    let rows = [2, 3].map(|row| &picture.pixels[row * 6 + 1..row * 6 + 4]);
    assert_eq!(samples(&part.data), rows.concat().concat());
    for size in [[7, 4], [6, 5], [u32::MAX, u32::MAX]] {
        assert!(three_d::window(&staged, [0, 0], size).is_none(), "{size:?}");
    }
    assert!(three_d::read_scene(b"no scene".to_vec()).is_err());
}

#[test]
fn a_textures_image_is_read_as_what_it_is() {
    // Each is said to be a TIFF. The inks of a JPEG stand for themselves, or for
    // what is left of each where the file says it is Adobe's. A component is a
    // hundred and twenty-eight and twice what it is written with, to a level.
    let png = tinker_pdf_filters::png_encode(&tinker_pdf_filters::PngSource {
        width: 1,
        height: 1,
        colour: tinker_pdf_filters::PngColour::GreyAlpha,
        stride: 2,
        data: &[153, 0],
    });
    let light = |ink: u8, black: u8| f64::from(255 - ink) * f64::from(255 - black) / 65_025.0;
    let rows = [
        (png.expect("encodes"), [0.6; 3]),
        (
            codec_support::flat_jpeg(&[63, -64, -64, -14], 8, None),
            [light(254, 100), light(0, 100), light(0, 100)],
        ),
        (
            codec_support::flat_jpeg(&[-64, 63, 63, 13], 8, Some(0)),
            [light(255, 101), light(1, 101), light(1, 101)],
        ),
        (codec_support::flat_jpeg(&[-39], 8, None), [50.0 / 255.0; 3]),
    ];
    for (image, wanted) in rows {
        let mut mesh = sheet("Sheet", 2.0, &[&["Paint"]]);
        mesh.layers = vec![(2, vec![[0.5, 0.5, 0.0, 1.0]; 3])];
        let mut paint = Paint::new("Paint", [1.0; 3]);
        (paint.lit, paint.layers) = (false, vec![Layer::new("Own")]);
        let mut blocks = vec![model("Sheet", &[("", HERE)], "Sheet")];
        blocks.extend(mesh.blocks());
        blocks.extend(paint.blocks());
        blocks.extend(texture("Own", [1, 1], 0x0E, &[(4, 0x0E, &image)]));
        let picture = drawn_from_above(&blocks, [1, 1]);
        assert_eq!(picture.bare, []);
        for (is, wanted) in picture.pixels[0].iter().zip(wanted) {
            let off = f64::from(*is) / 65_535.0 - wanted;
            assert!(
                off.abs() < 0.01,
                "{:?} is not {wanted:?}",
                picture.pixels[0]
            );
        }
    }
}

/// The scene of an annotation whose artwork has these blocks, from straight above
/// its middle and two units across.
fn drawn_from_above(blocks: &[Vec<u8>], size: [u32; 2]) -> Picture {
    let annotation = "<< /Subtype /3D /Rect [0 0 100 50] /3DD 6 0 R >>";
    let held = stream("/Subtype /U3D", &artwork_support::file(blocks));
    let doc = opened("1.7", "[5 0 R]", &[object(annotation), held]);
    let artworks = doc.page(0).expect("a page").artworks();
    let scene = artworks[0].scene(&doc).expect("a scene");
    assert_eq!(scene.warnings, []);
    scene
        .draw(&from_above(size), &mut Budget::new())
        .expect("draws")
}

/// A picture so large of what is two units across, seen from straight above.
fn from_above(size: [u32; 2]) -> Shot {
    let [right, up, forward] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, -1.0]];
    let mut shot = Shot::new(size, Viewpoint::new(right, up, forward, [0.0, 0.0, 5.0]));
    (shot.perspective, shot.scale) = (false, f64::from(size[0]) / 2.0);
    shot
}

#[test]
fn what_is_not_stated_is_its_tables_default() {
    let bare = artwork("", "", &[]);
    // The box is the annotation's rectangle, from its middle.
    assert_eq!(bare.view_box, [-50.0, -25.0, 50.0, 25.0]);
    assert!(bare.interactive && !bare.incomplete);
    assert_eq!(bare.format, None);
    assert_eq!(bare.views, []);
    assert_eq!(bare.initial, InitialView::Artwork);
    assert_eq!(bare.initial_view(), None);
    assert_eq!(bare.animation, AnimationStyle::None);
    assert_eq!((bare.script, bare.units), (None, None));
    let activation = &bare.activation;
    assert_eq!(activation.activated, ActivatedBy::Request);
    assert_eq!(activation.active, ArtworkState::Live);
    assert_eq!(activation.deactivated, DeactivatedBy::PageHidden);
    assert_eq!(activation.inactive, ArtworkState::Uninstantiated);
    assert!(activation.toolbar && !activation.navigation && !activation.transparent);
    assert_eq!(activation.window, None);

    let windowed = artwork("/3DA << /Style /Windowed >>", "", &[]);
    let window = windowed.activation.window.expect("a window");
    let sizes = [window.width, window.height].map(|size| [size.first, size.most, size.least]);
    assert_eq!(sizes, [[288, 576, 72], [216, 432, 72]]);
    assert_eq!(window.place, [WindowPlace::Far, WindowPlace::Near]);
    assert_eq!(window.offset, [18.0; 2]);

    let playing = artwork("", "/AN << /Subtype /Linear >>", &[]);
    let AnimationStyle::Linear(playing) = playing.animation else {
        panic!("{:?}", playing.animation);
    };
    assert_eq!((playing.times, playing.speed), (Some(0), 1.0));
    let without_end = artwork("", "/AN << /Subtype /Linear /PC -1 /TM -2 >>", &[]);
    let AnimationStyle::Linear(playing) = without_end.animation else {
        panic!("{:?}", without_end.animation);
    };
    assert_eq!((playing.times, playing.speed), (None, 1.0));

    let view = only_view("");
    assert_eq!((view.reference, &view.name), (None, &None));
    assert_eq!(view.camera, Camera::Artwork);
    assert_eq!((view.orbit, view.overlay), (None, None));
    let perspective = Lens::Perspective {
        field_of_view: 90.0,
        width: ConeWidth::Side(BoxSide::Width),
    };
    assert_eq!(view.projection.lens, perspective);
    assert_eq!(view.projection.clipping, Clipping::Automatic);
    assert_eq!(view.background.colour, [1.0; 3]);
    assert!(!view.background.whole);
    assert_eq!((view.render_mode, view.lighting), (None, None));
    assert_eq!((&view.cross_sections, &view.nodes[..]), (&None, &[][..]));
    assert!(!view.restores_nodes);

    // An empty array says that there is no cross-section, which is not to say
    // nothing.
    assert_eq!(only_view("/SA []").cross_sections, Some(Vec::new()));

    let view = only_view("/P << /Subtype /P /CS /XNF /PS 72 >>");
    let units = Lens::Perspective {
        field_of_view: 90.0,
        width: ConeWidth::Units(72.0),
    };
    assert_eq!(view.projection.lens, units);
    let open = Clipping::Stated {
        near: None,
        far: None,
    };
    assert_eq!(view.projection.clipping, open);
    let view = only_view("/P << /Subtype /O /CS /XNF >>");
    let absolute = Lens::Orthographic {
        scale: 1.0,
        fitted: None,
    };
    assert_eq!(view.projection.lens, absolute);
    let from_the_camera = Clipping::Stated {
        near: Some(0.0),
        far: None,
    };
    assert_eq!(view.projection.clipping, from_the_camera);

    let mode = only_view("/RM << /Subtype /Illustration >>").render_mode;
    let mode = mode.expect("a render mode");
    assert_eq!((mode.edge_colour, mode.face_colour), ([0.0; 3], None));
    assert_eq!((mode.opacity, mode.crease), (0.5, 45.0));

    // The lines a plane cuts are drawn where 2.0 has the default and not where
    // 1.7 has it.
    for (version, outlined) in [("1.7", false), ("2.0", true)] {
        let doc = opened(version, "[<< /Subtype /3D /3DV << /SA [<< >>] >> >>]", &[]);
        let artworks = doc.page(0).expect("a page").artworks();
        let InitialView::Own(view) = &artworks[0].initial else {
            panic!("{:?}", artworks[0].initial);
        };
        let [plane] = view.cross_sections.as_deref().expect("a list") else {
            panic!("{:?}", view.cross_sections);
        };
        assert_eq!(plane.centre, [0.0; 3]);
        assert_eq!(plane.orientation, [None, Some(0.0), Some(0.0)]);
        assert_eq!((plane.colour, plane.opacity), ([1.0; 3], 0.5));
        assert_eq!(plane.outline_colour, [0.0, 1.0, 0.0]);
        assert!(plane.shown);
        assert_eq!(plane.outlined, outlined, "{version}");
        assert!(!plane.section_transparency && !plane.section_capping);
    }
}

#[test]
fn what_a_table_does_not_list_is_passed_over() {
    // A camera that is not there, by either way of stating one, and none.
    for camera in [
        "/MS /M",
        "/MS /M /C2W [1 0 0 0 1 0 0 0 1 0 0]",
        "/MS /M /C2W [1 0 0 0 1 0 0 0 1 0 0 (0)]",
        "/MS /U3D",
        "/MS /U3D /U3DPath []",
        "/MS /U3D /U3DPath [(Eye) 7]",
        "/MS /Elsewhere /C2W [1 0 0 0 1 0 0 0 1 0 0 0]",
        "/C2W [1 0 0 0 1 0 0 0 1 0 0 0]",
    ] {
        assert_eq!(only_view(camera).camera, Camera::Artwork, "{camera}");
    }
    let Camera::Node(path) = only_view("/MS /U3D /U3DPath (Eye)").camera else {
        panic!("no camera");
    };
    assert_eq!(path.len(), 1);

    // An overlay has a place only where the camera and the projection are both
    // stated (Table 304).
    let overlay = |entries: &str| {
        let views = format!("/VA [<< /O 7 0 R {entries} >>]");
        let form = stream("/Subtype /Form /BBox [0 0 1 1]", b"");
        artwork("", &views, &[form]).views.remove(0).overlay
    };
    let camera = "/MS /M /C2W [1 0 0 0 1 0 0 0 1 0 0 0]";
    assert_eq!(overlay(camera), None);
    assert_eq!(overlay("/P << /Subtype /P >>"), None);
    let form = Some(ObjRef { num: 7, gen: 0 });
    assert_eq!(overlay(&format!("{camera} /P << /Subtype /P >>")), form);

    let view = only_view(
        "/RM << /Subtype /Cartoon >> /LS << /Subtype /Moonlight >>
         /BG << /CS /DeviceCMYK /C [0 0 0 1] >> /CO -1",
    );
    assert_eq!((view.render_mode, view.lighting), (None, None));
    assert_eq!((view.background.colour, view.orbit), ([1.0; 3], None));

    // A colour in another space is the default, one past its range is brought
    // into it, and a name that is no colour is the background's.
    let mode = only_view("/RM << /Subtype /Solid /AC [/DeviceGray 1] /FC /Elsewhere /O 7 >>");
    let mode = mode.render_mode.expect("a render mode");
    assert_eq!((mode.edge_colour, mode.face_colour), ([0.0; 3], None));
    assert_eq!(mode.opacity, 1.0);
    let view = only_view("/BG << /C [2 -1 0.5] >>");
    assert_eq!(view.background.colour, [1.0, 0.0, 0.5]);

    let view = only_view("/P << /Subtype /P /FOV 200 /PS -4 /CS /XNF /N 0 /F 9 >>");
    let perspective = Lens::Perspective {
        field_of_view: 90.0,
        width: ConeWidth::Side(BoxSide::Width),
    };
    assert_eq!(view.projection.lens, perspective);
    let beyond = Clipping::Stated {
        near: None,
        far: Some(9.0),
    };
    assert_eq!(view.projection.clipping, beyond);

    // A cross-section with a turn that is no number is as one that has none; an
    // entry that is no dictionary, or a node without a name, is nothing.
    let view = only_view("/SA [7 << /O [0 (x) 0] >>] /NA [7 << /V false >> << /N (A) /O 3 >>]");
    let planes = view.cross_sections.expect("a list");
    let turns: Vec<_> = planes.iter().map(|plane| plane.orientation).collect();
    assert_eq!(turns, [[None, Some(0.0), Some(0.0)]]);
    let nodes: Vec<_> = view
        .nodes
        .iter()
        .map(|node| (node.node.text(), node.opacity))
        .collect();
    assert_eq!(nodes, [("A", Some(1.0))]);

    // Every render mode and lighting scheme there is, by its name.
    for (name, style) in [
        ("Solid", RenderStyle::Solid),
        ("SolidWireframe", RenderStyle::SolidWireframe),
        ("Transparent", RenderStyle::Transparent),
        ("TransparentWireframe", RenderStyle::TransparentWireframe),
        ("BoundingBox", RenderStyle::BoundingBox),
        (
            "TransparentBoundingBox",
            RenderStyle::TransparentBoundingBox,
        ),
        (
            "TransparentBoundingBoxOutline",
            RenderStyle::TransparentBoundingBoxOutline,
        ),
        ("Wireframe", RenderStyle::Wireframe),
        ("ShadedWireframe", RenderStyle::ShadedWireframe),
        ("HiddenWireframe", RenderStyle::HiddenWireframe),
        ("Vertices", RenderStyle::Vertices),
        ("ShadedVertices", RenderStyle::ShadedVertices),
        ("Illustration", RenderStyle::Illustration),
        ("SolidOutline", RenderStyle::SolidOutline),
        ("ShadedIllustration", RenderStyle::ShadedIllustration),
    ] {
        let mode = only_view(&format!("/RM << /Subtype /{name} >>")).render_mode;
        assert_eq!(mode.map(|mode| mode.style), Some(style), "{name}");
    }
    for (name, scheme) in [
        ("Artwork", LightingScheme::Artwork),
        ("None", LightingScheme::Unlit),
        ("White", LightingScheme::White),
        ("Day", LightingScheme::Day),
        ("Night", LightingScheme::Night),
        ("Hard", LightingScheme::Hard),
        ("Primary", LightingScheme::Primary),
        ("Blue", LightingScheme::Blue),
        ("Red", LightingScheme::Red),
        ("Cube", LightingScheme::Cube),
        ("CAD", LightingScheme::Cad),
        ("Headlamp", LightingScheme::Headlamp),
    ] {
        let view = only_view(&format!("/LS << /Subtype /{name} >>"));
        assert_eq!(view.lighting, Some(scheme), "{name}");
    }
}

/// 13.6.3.1: the annotation's own choice, else the stream's, else the first
/// view the stream has, else the artwork's. A choice of a view that is not there
/// is none.
#[test]
fn the_first_view_shown_is_the_annotations_choice() {
    let views = [object("<< /IN (a) >>"), object("<< /IN (b) >>")];
    // The second entry is no view, and the others keep their places.
    let four = "/VA [7 0 R /NoView 8 0 R << /IN (c) >>]";
    for (chosen, of_stream, expected) in [
        ("", "", 0),
        ("/3DV 0", "/DV 2", 0),
        ("/3DV 2", "", 1),
        ("/3DV 3", "", 2),
        ("/3DV (b)", "", 1),
        ("/3DV /F", "/DV 2", 0),
        ("/3DV /L", "", 2),
        ("/3DV 8 0 R", "", 1),
        // What the stream chooses, asked for or fallen back on.
        ("/3DV /D", "/DV (c)", 2),
        ("/3DV 1", "/DV /L", 2),
        ("/3DV 4", "/DV 8 0 R", 1),
        ("/3DV -1", "/DV 2", 1),
        ("/3DV (nobody)", "/DV 3", 2),
        ("/3DV [0]", "/DV 2", 1),
        ("/3DV /D", "/DV (nobody)", 0),
    ] {
        let artwork = artwork(chosen, &format!("{four} {of_stream}"), &views);
        let expected = InitialView::Listed(expected);
        assert_eq!(artwork.initial, expected, "{chosen} {of_stream}");
    }

    for (chosen, of_stream) in [
        ("/3DV << /IN (own) >>", four),
        ("/3DV /D", "/VA [7 0 R] /DV << /IN (own) >>"),
        ("", "/DV << /IN (own) >>"),
    ] {
        let artwork = artwork(chosen, of_stream, &views);
        let InitialView::Own(view) = &artwork.initial else {
            panic!("{chosen} {of_stream}: {:?}", artwork.initial);
        };
        assert_eq!(view.internal_name.as_deref(), Some("own"));
        assert_eq!(artwork.initial_view(), Some(&**view));
    }
    for (chosen, of_stream) in [("/3DV 0", ""), ("/3DV /F", "/DV /L"), ("", "/VA []")] {
        let artwork = artwork(chosen, of_stream, &views);
        assert_eq!(
            artwork.initial,
            InitialView::Artwork,
            "{chosen} {of_stream}"
        );
    }
}

/// 13.6.3.3: annotations that name one reference dictionary show one instance,
/// and each has a view of its own.
#[test]
fn annotations_of_one_reference_say_so() {
    let doc = opened(
        "1.7",
        "[5 0 R << /Subtype /Text /Rect [0 0 1 1] >> 6 0 R
          << /Subtype /3D /3DD << /Type /3DRef /3DD 8 0 R >> >>
          << /Subtype /3D /3DD << /3DD << >> >> >> << /Subtype /3D >> ]",
        &[
            object("<< /Subtype /3D /3DD 7 0 R /3DV 1 >>"),
            object("<< /Subtype /3D /3DD 7 0 R >>"),
            object("<< /Type /3DRef /3DD 8 0 R >>"),
            stream("/Subtype /U3D /VA [<< >> << >>]", b""),
        ],
    );
    let [r5, r6, r7, r8] = [5, 6, 7, 8].map(|num| ObjRef { num, gen: 0 });
    let artworks = doc.page(0).expect("a page").artworks();
    let said: Vec<_> = artworks
        .iter()
        .map(|artwork| (artwork.annotation, artwork.stream, artwork.shared))
        .collect();
    assert_eq!(
        said,
        [
            (Some(r5), Some(r8), Some(r7)),
            (Some(r6), Some(r8), Some(r7)),
            // One of its own names nothing two annotations can have in common.
            (None, Some(r8), None),
            (None, None, None),
            (None, None, None),
        ]
    );
    let initial: Vec<_> = artworks.iter().map(|artwork| &artwork.initial).collect();
    let listed = |at| InitialView::Listed(at);
    assert_eq!(initial[..3], [&listed(1), &listed(0), &listed(0)]);
}

#[test]
fn an_artwork_that_is_not_read_says_why() {
    let whole = artwork_support::file(&[group("Pair", &[("", HERE)])]);
    let read = |entries: &str, data: &[u8]| {
        let annotation = object("<< /Subtype /3D /3DD 6 0 R >>");
        let doc = opened("1.7", "[5 0 R]", &[annotation, stream(entries, data)]);
        let artwork = doc.page(0).expect("a page").artworks().remove(0);
        artwork.scene(&doc).map(|scene| scene.nodes.len())
    };
    assert_eq!(read("/Subtype /U3D", &whole), Ok(1));
    // Without the name it has to have, it is what it is.
    assert_eq!(read("", &whole), Ok(1));
    let other = |format| Err(ArtworkError::Format(format));
    assert_eq!(read("/Subtype /PRC", &whole), other(ArtworkFormat::Prc));
    let step = ArtworkFormat::Other("STEP".to_owned());
    assert_eq!(read("/Subtype /STEP", &whole), other(step));
    assert!(matches!(
        read("/Subtype /U3D", b"no artwork"),
        Err(ArtworkError::Scene(_))
    ));
    assert_eq!(
        read(
            "/Filter /FlateDecode /DecodeParms << /Colors 0 /Predictor 12 >>",
            &whole
        ),
        Err(ArtworkError::Unreadable)
    );

    let doc = opened("1.7", "[<< /Subtype /3D >>]", &[]);
    let artwork = doc.page(0).expect("a page").artworks().remove(0);
    assert_eq!(artwork.scene(&doc).err(), Some(ArtworkError::NoStream));

    for (error, said) in [
        (ArtworkError::NoStream, "names no stream"),
        (ArtworkError::Unreadable, "cannot be read"),
        (ArtworkError::Format(ArtworkFormat::Prc), "/PRC"),
        (
            ArtworkError::Format(ArtworkFormat::Other("X".to_owned())),
            "/X",
        ),
    ] {
        assert!(error.to_string().contains(said), "{error}");
    }
}

/// 13.6.4.7: a document has a node's name in an encoding of PDF's, and the file
/// in its own.
#[test]
fn a_view_finds_a_node_by_its_name_in_either_encoding() {
    // The last has a byte that is no UTF-8, as a file may that was written
    // without heed to its encoding.
    let nodes: [&[u8]; 4] = [b"Arm", "Größe".as_bytes(), "腕".as_bytes(), b"R\xFCck"];
    let blocks = nodes.map(|name| group(name, &[("", HERE)]));
    let doc = opened(
        "1.7",
        "[<< /Subtype /3D /3DD 5 0 R /3DV 6 0 R >>]",
        &[
            stream("/Subtype /U3D", &artwork_support::file(&blocks)),
            object(
                "<< /NA [ << /N (Arm) >> << /N (Gr\\366\\337e) >> << /N <FEFF8155> >>
                     << /N <FEFF00470072F600DF0065> >> << /N (R\\374ck) >> << /N (arm) >> ] >>",
            ),
        ],
    );
    let artwork = doc.page(0).expect("a page").artworks().remove(0);
    let scene = artwork.scene(&doc).expect("a scene");
    let view = artwork.initial_view().expect("a view");
    let found: Vec<_> = view
        .nodes
        .iter()
        .map(|node| node.node.find(&scene.nodes))
        .collect();
    let place = |name: &[u8]| scene.nodes.place(name);
    let expected = nodes.map(place);
    assert!(expected.iter().all(Option::is_some));
    let [arm, size, hand, back] = expected;
    assert_eq!(found, [arm, size, hand, None, back, None]);
}

/// **One view, copied once for each entry that names it and each annotation that
/// shows it, is an amplification**, and `MAX_ARTWORK_BYTES` is what bounds it:
/// 4 096 annotations of one stream, whose sixteen views are one view with a name
/// of 64 KiB, ask for 4 GiB from a file of 90 KB. The listing copies within the
/// budget, lists every annotation, and marks each one it cut.
#[test]
fn a_listing_of_artworks_spends_one_budget_and_says_what_it_cut() {
    let (annotations, views, name) = (4_096, 16, 64 << 10);
    let bytes = file(
        "1.7",
        &format!("[ {}]", "5 0 R ".repeat(annotations)),
        &[
            object("<< /Subtype /3D /Rect [0 0 9 9] /3DD 6 0 R >>"),
            stream(&format!("/VA [ {}]", "7 0 R ".repeat(views)), b""),
            object(&format!("<< /XN ({}) >>", "a".repeat(name))),
        ],
    );
    assert!(bytes.len() < 100_000, "a file of {} bytes", bytes.len());
    let doc = Document::open(bytes).expect("opens");
    let artworks = doc.page(0).expect("a page").artworks();
    assert_eq!(artworks.len(), annotations, "every annotation is listed");
    let held: usize = artworks
        .iter()
        .flat_map(|artwork| &artwork.views)
        .map(|view| size_of::<View>() + view.name.as_ref().map_or(0, String::len))
        .sum();
    assert!(held <= MAX_ARTWORK_BYTES, "{held} bytes held");
    let whole = views * (size_of::<View>() + name);
    let complete = artworks.iter().take_while(|a| !a.incomplete).count();
    assert_eq!(complete, MAX_ARTWORK_BYTES / whole);
    let cut = &artworks[complete..];
    assert!(cut.iter().all(|artwork| artwork.incomplete));
    assert!(cut
        .iter()
        .all(|artwork| artwork.view_box == [-4.5, -4.5, 4.5, 4.5]));
}
