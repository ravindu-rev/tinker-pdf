//! 3D annotations drawn on their pages (ISO 32000-1 13.6.2 to 13.6.5,
//! `docs/design/3d.md`, "On a page").

use tinker_pdf::three_d::scene::{Budget, NodeOverride, Picture, Scene, Section, Shot, Viewpoint};
use tinker_pdf::three_d::{ArtworkRendering, LightingScheme, RenderMode, RenderStyle};
use tinker_pdf::write::{append, AppendOptions};
use tinker_pdf::{
    Band, BandSink, BandedPage, Bitmap, CacheLimits, Cull, Dict, Document, DocumentEditor,
    FlattenPolicy, NotDrawn, ObjRef, Object, Parallelism, PixelFormat, PixelRegion, RenderOptions,
    RenderPartError, RenderWarning, SvgOptions, VectorOptions, WhyKept,
};
use tinker_pdf_cos::{Name, StreamData};

#[path = "../../tinker-pdf-3d/tests/support/mod.rs"]
mod artwork_support;
mod written_support;
use artwork_support::{cube, group, model, moved, sheet, view, Layer, Light, Matrix, Paint, HERE};

/// A stream whose dictionary has `entries` beside its length.
fn stream(entries: &str, data: &[u8]) -> Vec<u8> {
    let mut out = format!("<< {entries} /Length {} >>\nstream\n", data.len()).into_bytes();
    out.extend(data);
    out.extend(b"\nendstream");
    out
}

/// A file of one page of 200 by 100 points, or as many as its entries say, with
/// this content, and with these objects from the fifth on.
fn file(page: &str, content: &str, objects: &[Vec<u8>]) -> Vec<u8> {
    file_with("", page, content, objects)
}

/// [`file`], whose catalog has these entries besides.
fn file_with(catalog: &str, page: &str, content: &str, objects: &[Vec<u8>]) -> Vec<u8> {
    let stated = page.contains("/MediaBox");
    let sides = if stated {
        ""
    } else {
        "/MediaBox [0 0 200 100]"
    };
    let page = format!("<< /Type /Page /Parent 2 0 R {sides} /Contents 4 0 R {page} >>");
    let mut all = vec![
        format!("<< /Type /Catalog /Pages 2 0 R {catalog} >>").into_bytes(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        page.into_bytes(),
        stream("", content.as_bytes()),
    ];
    all.extend(objects.iter().cloned());
    let mut out = b"%PDF-1.7\n".to_vec();
    let size = all.len() + 1;
    let mut table = format!("xref\n0 {size}\n0000000000 65535 f \n");
    for (index, object) in all.iter().enumerate() {
        table += &format!("{:010} 00000 n \n", out.len());
        out.extend(format!("{} 0 obj\n", index + 1).bytes());
        out.extend(object);
        out.extend(b"\nendobj\n");
    }
    let start = out.len();
    out.extend(table.bytes());
    let trailer = format!("trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n");
    out.extend(trailer.bytes());
    out
}

fn opened(page: &str, content: &str, objects: &[Vec<u8>]) -> Document {
    Document::open(file(page, content, objects)).expect("opens")
}

/// A 3D annotation 80 points wide and 40 high with these entries, whose artwork
/// is object 6. The middle of it is 140 points from the page's left edge and 40
/// from its lower one.
fn annotation(entries: &str) -> Vec<u8> {
    format!("<< /Subtype /3D /Rect [100 20 180 60] /3DD 6 0 R {entries} >>").into_bytes()
}

/// A stream of an artwork of these blocks, whose dictionary has these entries.
fn artwork(entries: &str, blocks: &[Vec<u8>]) -> Vec<u8> {
    let entries = format!("/Subtype /U3D {entries}");
    stream(&entries, &artwork_support::file(blocks))
}

/// Active as soon as the page is open.
const AT_ONCE: &str = "/3DA << /A /PO >>";

/// A page with one annotation, which is active at once, and one artwork.
fn shown(annotated: &str, entries: &str, blocks: &[Vec<u8>]) -> Document {
    let annotation = annotation(&format!("{AT_ONCE} {annotated}"));
    opened(
        "/Annots [5 0 R]",
        "",
        &[annotation, artwork(entries, blocks)],
    )
}

/// A render of one pixel to a point, with four bytes each.
fn plain() -> RenderOptions {
    RenderOptions {
        format: PixelFormat::Rgba8,
        ..RenderOptions::default()
    }
}

/// The first page of a document, drawn.
#[track_caller]
fn page(doc: &Document, options: &RenderOptions) -> Bitmap {
    doc.page(0).expect("a page").render(options)
}

const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const WHITE: [u8; 4] = [255; 4];
const BLACK: [u8; 4] = [0, 0, 0, 255];

/// A box of pixels by its left and upper edges and its right and lower ones, and
/// what is in it.
type Boxed = ([u32; 4], [u8; 4]);

/// Holds a page of so many pixels to these boxes of one colour each on white, the
/// last on top.
#[track_caller]
fn assert_boxes(page: &Bitmap, [width, height]: [u32; 2], boxes: &[Boxed], what: &str) {
    assert_eq!(page.format, PixelFormat::Rgba8);
    assert_eq!((page.width, page.height), (width, height), "{what}");
    for y in 0..height {
        for x in 0..width {
            let on = |[left, upper, right, lower]: [u32; 4]| {
                (left..right).contains(&x) && (upper..lower).contains(&y)
            };
            let top = boxes.iter().rev().find(|(place, _)| on(*place));
            let wanted = top.map_or(WHITE, |(_, colour)| *colour);
            assert_eq!(pixel(page, x, y), wanted, "{what}: at {x} {y}");
        }
    }
}

/// The pixel of a page so many to the right and down.
#[track_caller]
fn pixel(page: &Bitmap, x: u32, y: u32) -> [u8; 4] {
    let at = y as usize * page.stride + x as usize * 4;
    page.data[at..at + 4].try_into().expect("four parts")
}

/// A paint of one colour, which it has where nothing lights it.
fn flat(name: &str, colour: [f32; 3]) -> [Vec<u8>; 2] {
    let mut paint = Paint::new(name, [0.0; 3]);
    paint.emissive = colour;
    paint.blocks()
}

/// A red cube of two units round the origin, and a green one that is four to the
/// right, one farther up and three nearer to those who look from above.
fn cubes() -> Vec<Vec<u8>> {
    let mut blocks = vec![
        model("Low", &[("", HERE)], "Low"),
        model("High", &[("", moved([4.0, 1.0, 3.0]))], "High"),
    ];
    blocks.extend(cube("Low", 2.0, &[&["Red"]]).blocks());
    blocks.extend(cube("High", 2.0, &[&["Green"]]).blocks());
    blocks.extend(flat("Red", [1.0, 0.0, 0.0]));
    blocks.extend(flat("Green", [0.0, 1.0, 0.0]));
    blocks
}

/// A view from ten units above the origin straight down, with the second axis up
/// the picture and the first to its right, five points to a unit, and with these
/// entries. Nothing lights it.
fn above(entries: &str) -> String {
    format!(
        "/VA [<< /MS /M /C2W [-1 0 0 0 1 0 0 0 -1 0 0 10] /P << /Subtype /O /OS 5 >>
            /LS << /Subtype /None >> {entries} >>]"
    )
}

/// What the two cubes are from there, by their distances to the middle of the
/// picture.
fn placed(x: u32, y: u32) -> [Boxed; 2] {
    [
        ([x - 5, y - 5, x + 5, y + 5], RED),
        ([x + 15, y - 10, x + 25, y], GREEN),
    ]
}

#[test]
fn a_view_is_where_its_annotation_is() {
    let annotation = annotation(AT_ONCE);
    let artwork = artwork(&above("/BG << /C [0 0 1] >>"), &cubes());
    let content = "0 0 0 rg 0 0 100 10 re f";
    let doc = opened(
        "/Annots [5 0 R]",
        content,
        &[annotation.clone(), artwork.clone()],
    );
    let drawn = page(&doc, &plain());
    assert_eq!(drawn.warnings, []);
    let bar = ([0, 90, 100, 100], BLACK);
    let [low, high] = placed(140, 60);
    let boxes = [bar, ([100, 40, 180, 80], BLUE), low, high];
    assert_boxes(&drawn, [200, 100], &boxes, "upright");

    // A quarter turn round, what was to the right is down, and what was up is to
    // the right: the green cube is 20 points down and 5 to the right.
    let turned = "/Annots [5 0 R] /Rotate 90";
    let doc = opened(turned, content, &[annotation, artwork]);
    let boxes = [
        ([0, 0, 10, 100], BLACK),
        ([20, 100, 60, 180], BLUE),
        ([35, 135, 45, 145], RED),
        ([40, 155, 50, 165], GREEN),
    ];
    assert_boxes(&page(&doc, &plain()), [100, 200], &boxes, "turned");
}

/// A scene with a lamp, a body, a lid that is seen through, and two views of its
/// own: from above, and from before it with the third axis up.
fn room() -> Vec<Vec<u8>> {
    #[rustfmt::skip]
    let before: Matrix = [
        1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, -1.0, 0.0, 0.0, 0.375, -7.5, 0.625, 1.0,
    ];
    let mut glass = Paint::new("Glass", [0.5, 0.75, 1.0]);
    glass.opacity = 0.5;
    let mut blocks = vec![
        group("Stand", &[("", moved([0.0, 0.0, 0.25]))]),
        model("Body", &[("Stand", HERE)], "Body"),
        model("Lid", &[("Stand", moved([0.5, -0.25, 1.5]))], "Lid"),
        view("Above", &[("", moved([0.25, 0.5, 9.0]))]),
        view("Before", &[("Stand", before)]),
    ];
    blocks.extend(Light::new("Lamp", 2, moved([4.0, -6.0, 9.0])).blocks());
    blocks.extend(cube("Body", 2.0, &[&["Steel"]]).blocks());
    blocks.extend(cube("Lid", 1.0, &[&["Glass"]]).blocks());
    blocks.extend(Paint::new("Steel", [0.75, 0.5, 0.25]).blocks());
    blocks.extend(glass.blocks());
    blocks
}

/// The first look of a shot from where a view node stands, with what that is shown.
fn seen_from(scene: &Scene<'_>, node: &str) -> Shot {
    let place = scene.nodes.place(node);
    let instances = scene.instances().places;
    let stands = instances.iter().find(|stands| Some(stands.node) == place);
    let to_world = &stands.expect("a place").to_world;
    let mut shot = Shot::new([1, 1], Viewpoint::of_node(to_world));
    shot.view = Some(scene.views.get(node).clone());
    shot.scale = 40.0;
    shot
}

/// The one from the third view's camera: from before the scene and above it, by a
/// slope of four in three.
fn seen_down() -> Shot {
    let axes = [[-1.0, 0.0, 0.0], [0.0, 0.8, 0.6], [0.0, 0.6, -0.8]];
    let viewpoint = Viewpoint::new(axes[0], axes[1], axes[2], [0.4, -6.1, 8.3]);
    let mut shot = Shot::new([1, 1], viewpoint);
    shot.scale = 40.0;
    shot
}

const DOWN: &str = "/MS /M /C2W [-1 0 0 0 0.8 0.6 0 0.6 -0.8 0.4 -6.1 8.3]";

/// Half the angle that a picture is seen at, and how far off it is then.
fn far_off(wide: f64, degrees: f64) -> f64 {
    wide / 2.0 / (degrees / 2.0).to_radians().tan()
}

/// What the stream says of its views, and what is to be drawn for that.
type View = (String, Box<dyn Fn(&Scene<'_>) -> Shot>);

fn views() -> Vec<View> {
    let one = |entries: &str| format!("/VA [<< {entries} >>]");
    vec![
        // The artwork's own first view, by its own projection, which has its angle
        // up the box.
        (
            String::new(),
            Box::new(|scene| {
                let mut shot = seen_from(scene, "Above");
                shot.scale = far_off(40.0, 60.0);
                (shot.near, shot.far) = (Some(f64::from(0.1f32)), Some(1000.0));
                shot
            }),
        ),
        // The same place, by the projection of a view that states none; and so it is
        // where the view names a node that is not there.
        (one("/XN (a)"), Box::new(|scene| seen_from(scene, "Above"))),
        (
            one("/MS /U3D /U3DPath (Behind)"),
            Box::new(|scene| seen_from(scene, "Above")),
        ),
        (
            one("/MS /U3D /U3DPath [(Stand) (Before)]
                /P << /Subtype /P /FOV 30 /PS /H /CS /XNF /N 1.5 /F 7 >>"),
            Box::new(|scene| {
                let mut shot = seen_from(scene, "Before");
                shot.scale = far_off(40.0, 30.0);
                (shot.near, shot.far) = (Some(1.5), Some(7.0));
                shot
            }),
        ),
        (one(DOWN), Box::new(|_| seen_down())),
        (
            one(&format!(
                "{DOWN} /P << /Subtype /O /OS 6.5 >> /BG << /C [0.2 0.4 0.6] >>
                /RM << /Subtype /SolidWireframe /AC [/DeviceRGB 1 0 0] >>
                /LS << /Subtype /Red >>"
            )),
            Box::new(|_| {
                let mut shot = seen_down();
                (shot.perspective, shot.scale) = (false, 6.5);
                shot.background = [0.2, 0.4, 0.6];
                shot.mode = RenderMode::new(RenderStyle::SolidWireframe);
                shot.mode.edge_colour = [1.0, 0.0, 0.0];
                shot.lighting = LightingScheme::Red;
                shot
            }),
        ),
        (
            one(&format!(
                "{DOWN} /SA [<< /C [0.1 0 0.3] /O [null 30 0] /PO 0.25 /PC [/DeviceRGB 0 0 1]
                    /IV true /IC [/DeviceRGB 1 1 0] >>]
                /NA [<< /N (Lid) /O 0.75 /M [1 0 0 0 1 0 0 0 1 -0.5 0.25 1.75] >>
                    << /N (Body) /RM << /Subtype /Transparent >> >>]"
            )),
            Box::new(|scene| {
                let mut shot = seen_down();
                let turns = [None, Some(30.0), Some(0.0)];
                let mut section = Section::new([0.1, 0.0, 0.3], turns).expect("a plane");
                section.square = Some(([0.0, 0.0, 1.0], 0.25));
                section.lines = Some([1.0, 1.0, 0.0]);
                shot.sections = vec![section];
                let of = |name| NodeOverride::new(scene.nodes.place(name).expect("a node"));
                let (mut lid, mut body) = (of("Lid"), of("Body"));
                lid.opacity = Some(0.75);
                lid.matrix = Some(moved([-0.5, 0.25, 1.75]).map(f64::from));
                body.mode = Some(RenderMode::new(RenderStyle::Transparent));
                shot.nodes = vec![lid, body];
                shot
            }),
        ),
    ]
}

/// The pixels of a picture as a page of four bytes a pixel has them.
fn rounded(picture: &Picture) -> impl Iterator<Item = [u8; 4]> + '_ {
    let byte = |part: u16| ((u32::from(part) + 128) / 257) as u8;
    let pixels = picture.pixels.iter();
    pixels.map(move |[red, green, blue]| [byte(*red), byte(*green), byte(*blue), 255])
}

#[test]
fn views_draw_into_the_page() {
    for (index, (entries, shot)) in views().iter().enumerate() {
        let objects = [annotation(AT_ONCE), artwork(entries, &room())];
        for (turned, scale) in [(false, 1.0), (false, 1.5), (true, 2.0)] {
            let what = format!("view {index}, {scale} pixels to a point, turned: {turned}");
            let turn = if turned { "/Rotate 90" } else { "" };
            let doc = opened(&format!("/Annots [5 0 R] {turn}"), "", &objects);
            let drawn = page(&doc, &RenderOptions { scale, ..plain() });
            assert_eq!(drawn.warnings, [], "{what}");

            let artworks = doc.page(0).expect("a page").artworks();
            let scene = artworks[0].scene(&doc).expect("a scene");
            assert_eq!(scene.warnings, []);
            let mut shot = shot(&scene);
            // Where the rectangle is, and how the middle of it goes there.
            let ([left, upper], sides, to_pixels) = if turned {
                (
                    [20.0, 100.0],
                    [40.0, 80.0],
                    [0.0, 1.0, 1.0, 0.0, 20.0, 40.0],
                )
            } else {
                (
                    [100.0, 40.0],
                    [80.0, 40.0],
                    [1.0, 0.0, 0.0, -1.0, 40.0, 20.0],
                )
            };
            shot.size = sides.map(|side: f64| (side * scale) as u32);
            shot.to_pixels = to_pixels.map(|part| part * scale);
            let picture = scene.draw(&shot, &mut Budget::new()).expect("draws");
            assert_eq!((&picture.lost[..], &picture.bare[..]), (&[][..], &[][..]));
            let colours: std::collections::BTreeSet<_> = rounded(&picture).collect();
            assert!(colours.len() > 3, "{what}: there is something to see");

            let [left, upper] = [left, upper].map(|edge: f64| (edge * scale) as u32);
            let [wide, high] = shot.size;
            let mut wanted = rounded(&picture);
            for y in 0..drawn.height {
                for x in 0..drawn.width {
                    let inside =
                        (left..left + wide).contains(&x) && (upper..upper + high).contains(&y);
                    let wanted = if inside { wanted.next() } else { Some(WHITE) };
                    assert_eq!(Some(pixel(&drawn, x, y)), wanted, "{what}: at {x} {y}");
                }
            }
        }
    }
}

/// Every band of a page put together.
#[derive(Default)]
struct Together(Vec<u8>);

impl BandSink for Together {
    fn begin(&mut self, _: &BandedPage) -> std::io::Result<()> {
        Ok(())
    }

    fn band(&mut self, band: &Band<'_>) -> std::io::Result<()> {
        self.0.extend(band.data);
        Ok(())
    }

    fn end(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Holds each way there is to draw a page to the page drawn whole.
#[track_caller]
fn assert_same_every_way(doc: &Document, options: &RenderOptions, what: &str) {
    let first = doc.page(0).expect("a page");
    let whole = first.render(options);
    let same = |drawn: &Bitmap, how: &str| {
        assert!(drawn.data == whole.data, "{what}: {how}");
        assert_eq!(drawn.warnings, whole.warnings, "{what}: {how}");
    };
    let threads = RenderOptions {
        parallelism: Parallelism::Threads(3),
        ..options.clone()
    };
    same(&first.render(&threads), "on threads");
    let list = first.display_list();
    same(&list.render(options), "from its list");
    same(&list.render(&threads), "from its list again, on threads");
    let mut steps = list.render_progressively(options);
    while !steps.is_finished() {
        steps.step(1);
    }
    same(&steps.finish(), "step by step");
    for rows in [7, 64] {
        let mut bands = Together::default();
        let banded = first.render_into(options, rows, &mut bands).expect("bands");
        assert!(bands.0 == whole.data, "{what}: in bands of {rows}");
        assert_eq!(
            banded.warnings, whole.warnings,
            "{what}: in bands of {rows}"
        );
    }
    let each = whole.stride / whole.width as usize;
    let [wide, high] = [53, 31];
    for y in (0..whole.height).step_by(high as usize) {
        for x in (0..whole.width).step_by(wide as usize) {
            let (width, height) = (wide.min(whole.width - x), high.min(whole.height - y));
            let tile = RenderOptions {
                region: Some(PixelRegion::new(x, y, width, height)),
                ..options.clone()
            };
            let tile = list.render(&tile);
            assert_eq!((tile.width, tile.height), (width, height));
            for (row, drawn) in tile.data.chunks(tile.stride).enumerate() {
                let from = (y as usize + row) * whole.stride + x as usize * each;
                let drawn = &drawn[..width as usize * each];
                let wanted = &whole.data[from..][..drawn.len()];
                assert!(drawn == wanted, "{what}: the tile at {x} {y}, row {row}");
            }
        }
    }
}

/// A page with an image, two artworks one over the other and off the grid of the
/// pixels, one of them in a part of its rectangle and under a form, and a third in
/// a format that is not read.
fn crowded(turned: &str) -> Document {
    let colours = "/ColorSpace /DeviceRGB /BitsPerComponent 8";
    let entries = format!("/Subtype /Image /Width 2 /Height 2 {colours}");
    let view = above("/O 9 0 R /BG << /C [0.9 0.8 0.3] /EA true >>");
    let objects = [
        format!(
            "<< /Subtype /3D /Rect [20.3 15.2 120.1 70.7] /3DD 6 0 R {AT_ONCE}
                /3DB [-40 -20 35 25] >>"
        )
        .into_bytes(),
        artwork(&view, &room()),
        format!(
            "<< /Subtype /3D /Rect [90.5 40.4 180.2 90.9] /3DD 6 0 R {AT_ONCE}
                /3DV << {DOWN} /BG << /C [0.3 0.8 0.9] >> >> >>"
        )
        .into_bytes(),
        format!(
            "<< /Subtype /3D /Rect [150 5 190 45] /3DD 10 0 R {AT_ONCE} /AP << /N 11 0 R >> >>"
        )
        .into_bytes(),
        stream(
            "/Subtype /Form /BBox [-20 -20 20 20]",
            b"0 0.5 0 rg -2.3 -0.7 6 0.4 re f",
        ),
        stream("/Subtype /PRC", b"PRC"),
        stream(
            "/Subtype /Form /BBox [0 0 40 40]",
            b"1 0 1 rg 3.5 3.5 30 30 re f",
        ),
        stream(&entries, &[250, 0, 0, 0, 250, 0, 0, 0, 250, 9, 9, 9]),
    ];
    let page =
        format!("/Annots [5 0 R 7 0 R 8 0 R] /Resources << /XObject << /I 12 0 R >> >> {turned}");
    opened(&page, "q 130 0 0 60 40.5 20.5 cm /I Do Q", &objects)
}

/// Ruling 5, for an artwork.
#[test]
fn a_page_with_artworks_is_the_same_however_it_is_drawn() {
    let undrawn = [RenderWarning::UndrawnArtwork {
        annotation: 2,
        reason: "Prc".to_owned(),
    }];
    for (turned, scale, format, transparent) in [
        ("", 1.0, PixelFormat::Rgba8, false),
        ("/Rotate 90", 1.3, PixelFormat::Rgb8, false),
        ("/Rotate 180", 0.7, PixelFormat::Gray8, false),
        ("/Rotate 270", 1.7, PixelFormat::Rgba16, true),
        ("", 2.0, PixelFormat::Bgr16, false),
        ("", 1.1, PixelFormat::CmykA8, false),
    ] {
        let doc = crowded(turned);
        let options = RenderOptions {
            scale,
            format,
            transparent,
            allow_cmyk: true,
            ..RenderOptions::default()
        };
        let what = format!("{format:?} at {scale}");
        let drawn = page(&doc, &options);
        assert_eq!(drawn.warnings, undrawn, "{what}");
        let without = RenderOptions {
            artwork: ArtworkRendering::Never,
            ..options.clone()
        };
        assert!(page(&doc, &without).data != drawn.data, "{what}");
        assert_same_every_way(&doc, &options, &what);
    }
}

/// A rectangle that is not on the grid of the pixels has the picture in all of
/// those it is on, as if they were the whole of it, and cuts it where it ends.
#[test]
fn a_rectangle_off_the_pixels_cuts_its_view() {
    let blue = "/BG << /C [0.2 0.4 0.6] >>";
    let annotation =
        format!("<< /Subtype /3D /Rect [100.3 20.2 180.1 60.7] /3DD 6 0 R {AT_ONCE} >>");
    let view = format!("/VA [<< {DOWN} {blue} >>]");
    let objects = [annotation.into_bytes(), artwork(&view, &room())];
    let doc = opened("/Annots [5 0 R]", "", &objects);
    let drawn = page(&doc, &plain());

    let scene = doc.page(0).expect("a page").artworks()[0].scene(&doc);
    let mut shot = seen_down();
    // Its middle is 140.2 from the left and 40.45 from below.
    shot.size = [81, 41];
    shot.to_pixels = [1.0, 0.0, 0.0, -1.0, 140.2 - 100.0, 59.55 - 39.0];
    shot.scale = (180.1 - 100.3) / 2.0;
    shot.background = [0.2, 0.4, 0.6];
    let picture = scene.expect("a scene").draw(&shot, &mut Budget::new());
    let picture = picture.expect("draws");
    let mut wanted = rounded(&picture);
    for y in 39..80 {
        for x in 100..181 {
            let (is, wanted) = (pixel(&drawn, x, y), wanted.next().expect("a pixel"));
            if (101..180).contains(&x) && (40..79).contains(&y) {
                assert_eq!(is, wanted, "at {x} {y}");
                continue;
            }
            // How much of the pixel is in the rectangle.
            let across = if x == 100 {
                0.7
            } else if x == 180 {
                0.1
            } else {
                1.0
            };
            let down = if y == 39 {
                0.7
            } else if y == 79 {
                0.8
            } else {
                1.0
            };
            for (is, wanted) in is.iter().zip(wanted) {
                let mixed = 255.0 + (f64::from(wanted) - 255.0) * across * down;
                assert!(
                    (f64::from(*is) - mixed).abs() < 6.0,
                    "{is} for {mixed} at {x} {y}"
                );
            }
        }
    }
    let inside = |x: u32, y: u32| (100..181).contains(&x) && (39..80).contains(&y);
    let outside = (0..200 * 100).map(|at| (at % 200, at / 200));
    let mut outside = outside.filter(|(x, y)| !inside(*x, *y));
    assert!(outside.all(|(x, y)| pixel(&drawn, x, y) == WHITE));
}

/// An artwork with nothing in it: its background is all there is to see.
fn nothing() -> Vec<Vec<u8>> {
    vec![group("Nothing", &[("", HERE)])]
}

/// Table 299 and 13.6.2: which of its two looks an annotation has.
#[test]
fn an_annotation_has_its_artwork_or_its_appearance() {
    let blue = "/VA [<< /BG << /C [0 0 1] >> >>]";
    let read = artwork(blue, &nothing());
    let unread = stream("/Subtype /PRC", b"");
    let poster = stream(
        "/Subtype /Form /BBox [0 0 80 40]",
        b"0 1 0 rg 0 0 80 40 re f",
    );
    let mut seen = 0;
    for (activation, at_once) in [
        ("", false),
        ("/3DA << >>", false),
        ("/3DA << /A /XA >>", false),
        ("/3DA << /A /PO >>", true),
        ("/3DA << /A /PV /Style /Embedded >>", true),
        ("/3DA << /A /PO /Style /Windowed >>", false),
    ] {
        for (has_poster, is_read) in [(true, true), (true, false), (false, true), (false, false)] {
            let looks = if has_poster { "/AP << /N 7 0 R >>" } else { "" };
            let annotation = annotation(&format!("/F 4 {activation} {looks}"));
            let artwork = if is_read { &read } else { &unread };
            let objects = [annotation, artwork.clone(), poster.clone()];
            let doc = opened("/Annots [5 0 R]", "", &objects);
            for asked in [
                ArtworkRendering::Activated,
                ArtworkRendering::Always,
                ArtworkRendering::Never,
            ] {
                let is_wanted = match asked {
                    ArtworkRendering::Activated => at_once || !has_poster,
                    ArtworkRendering::Always => true,
                    _ => false,
                };
                let colour = match (is_wanted && is_read, has_poster) {
                    (true, _) => BLUE,
                    (false, true) => GREEN,
                    (false, false) => WHITE,
                };
                let warned = (is_wanted && !is_read).then(|| RenderWarning::UndrawnArtwork {
                    annotation: 0,
                    reason: "Prc".to_owned(),
                });
                for usage in [None, Some(tinker_pdf::Usage::Print)] {
                    let options = RenderOptions {
                        artwork: asked,
                        usage,
                        ..plain()
                    };
                    let what = format!("{activation} {has_poster} {is_read} {asked:?} {usage:?}");
                    let drawn = page(&doc, &options);
                    assert_boxes(&drawn, [200, 100], &[([100, 40, 180, 80], colour)], &what);
                    assert_eq!(drawn.warnings, Vec::from_iter(warned.clone()), "{what}");
                    seen += 1;
                }
            }
        }
    }
    assert_eq!(seen, 6 * 4 * 3 * 2);
}

/// Table 95: the layer that the form of a normal appearance is in hides that alone, and
/// the artwork, which is no form of it, is seen. A page that has the appearance to show
/// says which layer it was in.
#[test]
fn a_layer_the_appearance_is_in_does_not_hide_the_artwork() {
    let poster = stream(
        "/Subtype /Form /BBox [0 0 80 40] /OC 8 0 R",
        b"0 1 0 rg 0 0 80 40 re f",
    );
    let layer = b"<< /Type /OCG /Name (Posters) >>".to_vec();
    let off = "/OCProperties << /OCGs [8 0 R] /D << /OFF [8 0 R] >> >>";
    let read = artwork("/VA [<< /BG << /C [0 0 1] >> >>]", &nothing());
    let unread = stream("/Subtype /PRC", b"");
    let hidden = RenderWarning::HiddenOptionalContent {
        layer: "Posters".to_owned(),
    };
    use ArtworkRendering::{Activated, Never};
    for (artwork, asked, one, colour, warned) in [
        (&read, Activated, None, BLUE, vec![]),
        (
            &read,
            Never,
            Some(NotDrawn::OptionalContentOff),
            WHITE,
            vec![hidden.clone()],
        ),
        (
            &unread,
            Activated,
            Some(NotDrawn::UndrawnArtwork),
            WHITE,
            vec![undrawn("Prc"), hidden.clone()],
        ),
    ] {
        let annotation = annotation(&format!("{AT_ONCE} /AP << /N 7 0 R >>"));
        let objects = [annotation, artwork.clone(), poster.clone(), layer.clone()];
        let file = file_with(off, "/Annots [5 0 R]", "", &objects);
        let doc = Document::open(file).expect("opens");
        let options = RenderOptions {
            artwork: asked,
            ..plain()
        };
        let what = format!("{asked:?} {warned:?}");
        let drawn = page(&doc, &options);
        assert_boxes(&drawn, [200, 100], &[([100, 40, 180, 80], colour)], &what);
        assert_eq!(drawn.warnings, warned, "{what}");
        assert_same_every_way(&doc, &options, &what);
        let alone = doc.page(0).expect("a page").render_annotation(0, &options);
        let why = match alone {
            Ok(_) => None,
            Err(RenderPartError::AnnotationNotDrawn { why, .. }) => Some(why),
            Err(other) => panic!("{what}: {other:?}"),
        };
        assert_eq!(why, one, "{what}");
    }
}

/// Table 298: the view is in the 3D view box, round its middle, and only what is
/// within the annotation's rectangle is seen of it.
#[test]
fn a_view_is_in_its_3d_view_box() {
    let ground = |entries: &str| above(&format!("/BG << /C [0 0 1] {entries} >>"));
    let all = [100, 40, 180, 80];
    let [low, high] = placed(140, 60);
    let whole = vec![(all, BLUE), low, high];
    let part = vec![
        ([110, 50, 150, 70], BLUE),
        ([125, 55, 135, 65], RED),
        ([145, 50, 150, 60], GREEN),
    ];
    let mut under = part.clone();
    under[0].0 = all;
    let rows = [
        ("", "", whole.clone()),
        ("/3DB [-30 -10 10 10]", "", part.clone()),
        ("/3DB [10 10 -30 -10]", "", part),
        ("/3DB [-30 -10 10 10]", "/EA true", under),
        // Its middle is 30 points to the right and 20 down.
        (
            "/3DB [-30 -60 90 20]",
            "",
            vec![([110, 40, 180, 80], BLUE), ([165, 75, 175, 80], RED)],
        ),
        // Nothing of this one is in the rectangle.
        ("/3DB [100 100 120 120]", "", whole),
    ];
    for (view_box, entries, boxes) in rows {
        let doc = shown(view_box, &ground(entries), &cubes());
        let what = format!("{view_box} {entries}");
        assert_boxes(&page(&doc, &plain()), [200, 100], &boxes, &what);
    }
}

/// 13.6.4.2 and Table 305: how large a thing is, by how far to the left of the
/// middle the red cube goes, whose near side is one unit from there and eight from
/// the eye.
#[test]
fn a_projection_has_its_dictionarys_size() {
    // Of the 3D view box, which is 60 by 40 points, or of the rectangle, which is
    // 80 by 40. A point is four pixels.
    for (projection, wanted) in [
        ("", 15),
        ("/P << /Subtype /P /FOV 90 >>", 15),
        ("/P << /Subtype /P /FOV 90 /PS /H >>", 10),
        ("/P << /Subtype /P /FOV 90 /PS /Min >>", 10),
        ("/P << /Subtype /P /FOV 90 /PS /Max >>", 15),
        ("/P << /Subtype /P /FOV 90 /PS 100 >>", 25),
        // Half as far to each side as it is far.
        ("/P << /Subtype /P /FOV 53.13010235415598 >>", 30),
        ("/P << /Subtype /O >>", 4),
        ("/P << /Subtype /O /OS 2 >>", 8),
        ("/P << /Subtype /O /OS 2 /OB /Absolute >>", 8),
        ("/P << /Subtype /O /OS 0.05 /OB /W >>", 16),
        ("/P << /Subtype /O /OS 0.05 /OB /H >>", 8),
        ("/P << /Subtype /O /OS 0.05 /OB /Min >>", 8),
        ("/P << /Subtype /O /OS 0.05 /OB /Max >>", 16),
    ] {
        let from = "/MS /M /C2W [-1 0 0 0 1 0 0 0 -1 0 0 9] /LS << /Subtype /None >>";
        let view = format!("/VA [<< {from} {projection} >>]");
        let doc = shown("/3DB [-30 -20 30 20]", &view, &cubes());
        let drawn = page(
            &doc,
            &RenderOptions {
                scale: 4.0,
                ..plain()
            },
        );
        let red = (0..560).rev().take_while(|x| pixel(&drawn, *x, 240) == RED);
        assert_eq!(red.count(), wanted, "{projection}");
        assert_eq!(
            pixel(&drawn, 559 - wanted as u32, 240),
            WHITE,
            "{projection}"
        );
    }
}

/// An artwork that says neither from where it is seen nor what lights it is seen
/// from before it, whole, by a light of ours.
#[test]
fn an_artwork_without_a_view_or_a_light_is_seen() {
    let fitted = |scene: &Scene<'_>, lighting: LightingScheme| {
        let mut shot = Shot::new([80, 40], Viewpoint::fitting(20.0));
        (shot.scale, shot.lighting) = (40.0, lighting);
        scene.draw(&shot, &mut Budget::new()).expect("draws")
    };
    let mut lit = cubes();
    lit.extend(Light::new("Lamp", 0, HERE).blocks());
    for (blocks, entries, lighting) in [
        (cubes(), "", LightingScheme::Headlamp),
        (cubes(), "/VA [<< >>]", LightingScheme::Headlamp),
        (
            cubes(),
            "/VA [<< /LS << /Subtype /Artwork >> >>]",
            LightingScheme::Headlamp,
        ),
        (
            cubes(),
            "/VA [<< /LS << /Subtype /None >> >>]",
            LightingScheme::Unlit,
        ),
        (
            cubes(),
            "/VA [<< /LS << /Subtype /Day >> >>]",
            LightingScheme::Day,
        ),
        (lit, "", LightingScheme::Artwork),
    ] {
        let doc = shown("", entries, &blocks);
        let drawn = page(&doc, &plain());
        let scene = doc.page(0).expect("a page").artworks()[0].scene(&doc);
        let picture = fitted(&scene.expect("a scene"), lighting);
        let wanted: Vec<_> = rounded(&picture).collect();
        let places = (0..80 * 40).map(|at| (100 + at % 80, 40 + at / 80));
        let is: Vec<_> = places.map(|(x, y)| pixel(&drawn, x, y)).collect();
        assert!(is == wanted, "{entries} under {lighting:?}");
        // The two of them are in it whole: nothing of either is at its edges.
        let ends = |y: usize| y == 0 || y == 39;
        let mut edge = (0..80 * 40).filter(|at| ends(at / 80));
        assert!(edge.all(|at| wanted[at] == WHITE));
        assert!(wanted.iter().any(|pixel| *pixel != WHITE));
    }
}

/// 13.6.4.1 and 13.6.5: the form over a view is in the units of its camera, with
/// the middle of the 3D view box for its origin.
#[test]
fn a_view_has_its_form_over_it() {
    let [low, high] = placed(140, 60);
    let bar = |entries: &str, content: &str| {
        let entries = format!("/Subtype /Form /BBox [-60 -60 60 60] {entries}");
        stream(&entries, format!("0 0 0 rg {content} re f").as_bytes())
    };
    let short = "-0.6 -0.4 3 0.8";
    let sized = "/P << /Subtype /O /OS 0.125 /OB /H >>";
    for (entries, form, black) in [
        ("", bar("", short), [137, 58, 152, 62]),
        (sized, bar("", short), [137, 58, 152, 62]),
        ("", bar("/Matrix [1 0 0 1 2 -1]", short), [147, 63, 162, 67]),
        // It ends where the view does.
        ("", bar("", "-60 -0.2 120 0.4"), [100, 59, 180, 61]),
    ] {
        let doc = opened(
            "/Annots [5 0 R]",
            "",
            &[
                annotation(AT_ONCE),
                artwork(&above(&format!("/O 7 0 R {entries}")), &cubes()),
                form,
            ],
        );
        let drawn = page(&doc, &plain());
        assert_eq!(drawn.warnings, []);
        assert_boxes(&drawn, [200, 100], &[low, high, (black, BLACK)], entries);
    }

    // The plane it is in goes through the eye, and a perspective has none of it.
    let view = |form: &str| {
        let entries = "/P << /Subtype /P /FOV 60 >> /LS << /Subtype /None >>";
        let view = format!("/VA [<< {DOWN} {entries} {form} >>]");
        let objects = [
            annotation(AT_ONCE),
            artwork(&view, &cubes()),
            bar("", short),
        ];
        page(&opened("/Annots [5 0 R]", "", &objects), &plain())
    };
    let (with, without) = (view("/O 7 0 R"), view(""));
    assert_eq!(with.data, without.data);
    assert_eq!(without.warnings, []);
    assert_eq!(with.warnings, [incomplete("PerspectiveOverlay")]);
}

/// ISO 32000-2 12.5.5: the artwork and the form over it are painted in the blend mode
/// the annotation's `/BM` names, as one object: what shows of the two is mixed with the
/// page, and neither with the other.
#[test]
fn an_artwork_is_painted_in_its_annotations_blend_mode() {
    let objects = |entries: &str| {
        [
            annotation(&format!("{AT_ONCE} {entries}")),
            artwork(&above("/O 7 0 R /BG << /C [1 1 0] >>"), &cubes()),
            stream(
                "/Subtype /Form /BBox [-60 -60 60 60]",
                b"1 0 1 rg -8 -0.4 16 0.8 re f",
            ),
        ]
    };
    let ground = "0 0.8 0.4 rg 0 0 200 100 re f";
    let drawn = |content: &str, entries: &str| {
        let doc = opened("/Annots [5 0 R]", content, &objects(entries));
        assert_same_every_way(&doc, &plain(), entries);
        page(&doc, &plain())
    };
    let alone = drawn("", "");
    type Mode = fn(f64, f64) -> f64;
    let modes: [(&str, Mode); 4] = [
        ("Normal", |_, over| over),
        ("Multiply", |under, over| under * over),
        ("Screen", |under, over| under + over - under * over),
        ("Difference", |under, over| (under - over).abs()),
    ];
    for (name, mode) in modes {
        let blended = drawn(ground, &format!("/BM /{name}"));
        assert_eq!(blended.warnings, []);
        for y in 0..100 {
            for x in 0..200 {
                let on = (100..180).contains(&x) && (40..80).contains(&y);
                let over = pixel(&alone, x, y);
                let is = pixel(&blended, x, y);
                for (part, under) in [0.0, 0.8, 0.4].into_iter().enumerate() {
                    let mixed = mode(under, f64::from(over[part]) / 255.0);
                    let wanted = if on { mixed } else { under } * 255.0;
                    let off = (f64::from(is[part]) - wanted).abs();
                    assert!(off <= 1.0, "{name}: {is:?} at {x} {y}, over {over:?}");
                }
            }
        }
    }
}

/// What a page says that shows its first annotation without something.
fn incomplete(reason: &str) -> RenderWarning {
    RenderWarning::IncompleteArtwork {
        annotation: 0,
        reason: reason.to_owned(),
    }
}

/// Table 165: an annotation that keeps its size on the screen, and one that stays
/// upright on a turned page, both by its upper left corner.
#[test]
fn an_artwork_goes_with_its_annotations_flags() {
    let view = |scale: u32| {
        let own = "/LS << /Subtype /None >> /BG << /C [0 0 1] >>";
        let from = "/MS /M /C2W [-1 0 0 0 1 0 0 0 -1 0 0 10]";
        format!("/VA [<< {from} {own} /P << /Subtype /O /OS {scale} >> >>]")
    };
    let near = RenderOptions {
        magnification: 2.0,
        ..plain()
    };
    // Half as wide and high in the page's own units.
    let doc = shown("/F 8", &view(10), &cubes());
    let boxes = [
        ([100, 40, 140, 60], BLUE),
        ([115, 45, 125, 55], RED),
        ([135, 40, 140, 50], GREEN),
    ];
    assert_boxes(&page(&doc, &near), [200, 100], &boxes, "NoZoom");

    // Three quarters round, the corner at 100 and 60 is 40 from the left and 100
    // from the top, and the page ends 100 from the left.
    let annotation = annotation(&format!("{AT_ONCE} /F 16"));
    let objects = [annotation, artwork(&view(5), &cubes())];
    let doc = opened("/Annots [5 0 R] /Rotate 270", "", &objects);
    let boxes = [
        ([40, 100, 100, 140], BLUE),
        ([75, 115, 85, 125], RED),
        ([95, 110, 100, 120], GREEN),
    ];
    assert_boxes(&page(&doc, &plain()), [100, 200], &boxes, "NoRotate");
}

/// 8.6.5.6: what a page has in the place of DeviceRGB is what its artworks are in,
/// as its images are.
#[test]
fn an_artworks_colours_are_its_pages_own() {
    let calibrated = "[/CalRGB << /WhitePoint [0.9505 1 1.089] /Gamma [1 1 1]
        /Matrix [0.4 0.2 0.02 0.36 0.7 0.12 0.18 0.1 0.95] >>]";
    let colours = "/ColorSpace /DeviceRGB /BitsPerComponent 8";
    let image = stream(
        &format!("/Subtype /Image /Width 1 /Height 1 {colours}"),
        &[51, 102, 153],
    );
    let ground = "/VA [<< /BG << /C [0.2 0.4 0.6] >> >>]";
    let objects = [annotation(AT_ONCE), artwork(ground, &nothing()), image];
    let mut seen = Vec::new();
    for spaces in ["".to_owned(), format!("/DefaultRGB {calibrated}")] {
        let page_entries = format!(
            "/Annots [5 0 R] /Resources << /XObject << /I 7 0 R >> /ColorSpace << {spaces} >> >>"
        );
        let doc = opened(&page_entries, "q 50 0 0 50 0 50 cm /I Do Q", &objects);
        let drawn = page(&doc, &plain());
        let own = pixel(&drawn, 140, 60);
        assert_eq!(own, pixel(&drawn, 20, 20), "{spaces}");
        seen.push(own);
    }
    assert_eq!(seen[0], [51, 102, 153, 255]);
    assert_ne!(seen[1], seen[0]);
}

/// A document with a cache makes an artwork ready once for all the renders that
/// have it on the same pixels, and one without makes it ready again for each.
#[test]
fn a_document_keeps_an_artwork_that_is_ready() {
    let doc = || shown("", &above(""), &cubes());
    let unkept = page(&doc(), &plain());
    let counted = |doc: &Document, options: RenderOptions| {
        let options = RenderOptions {
            stats: true,
            ..options
        };
        let drawn = page(doc, &options);
        let stats = drawn.stats.expect("counted");
        (drawn, (stats.cache_misses, stats.cache_hits))
    };
    let doc = doc().with_cache_limits(CacheLimits::new(1 << 20));
    let (first, counts) = counted(&doc, plain());
    assert_eq!((counts, &first.data), ((1, 0), &unkept.data));
    let (second, counts) = counted(&doc, plain());
    assert_eq!((counts, &second.data), ((0, 1), &unkept.data));
    let tile = RenderOptions {
        region: Some(PixelRegion::new(120, 50, 30, 20)),
        ..plain()
    };
    assert_eq!(counted(&doc, tile).1, (0, 1), "a tile of the same page");
    let larger = RenderOptions {
        scale: 2.0,
        ..plain()
    };
    assert_eq!(counted(&doc, larger).1, (1, 0), "other pixels");
    let unkept_again = RenderOptions {
        no_cache: true,
        ..plain()
    };
    let (third, counts) = counted(&doc, unkept_again);
    assert_eq!((counts, &third.data), ((0, 0), &unkept.data));

    // Why one cannot be drawn is kept too, and said each time.
    let objects = [annotation(""), stream("/Subtype /PRC", b"")];
    let doc = opened("/Annots [5 0 R]", "", &objects);
    let doc = doc.with_cache_limits(CacheLimits::new(1 << 20));
    for wanted in [(1, 0), (0, 1)] {
        let (drawn, counts) = counted(&doc, plain());
        assert_eq!((counts, drawn.warnings), (wanted, vec![undrawn("Prc")]));
    }
}

/// What a page says that was to show its first annotation's artwork and cannot.
fn undrawn(reason: &str) -> RenderWarning {
    RenderWarning::UndrawnArtwork {
        annotation: 0,
        reason: reason.to_owned(),
    }
}

/// The options that leave out images, or do not decode them, are said of artworks
/// too, and so are those for the parts of a page.
#[test]
fn an_artwork_is_an_image_to_the_options() {
    let looks = "/AP << /N 7 0 R >> /3DB [-30 -10 10 10]";
    let poster = stream(
        "/Subtype /Form /BBox [0 0 80 40]",
        b"0 1 0 rg 0 0 80 40 re f",
    );
    let page_of = |format: &str, options: RenderOptions| {
        let artwork = stream(
            &format!("/Subtype /{format} {}", above("/BG << /C [0 0 1] >>")),
            &artwork_support::file(&nothing()),
        );
        let annotation = annotation(&format!("{AT_ONCE} {looks}"));
        let objects = [annotation, artwork, poster.clone()];
        page(&opened("/Annots [5 0 R]", "", &objects), &options)
    };
    let (part, all) = ([110, 50, 150, 70], [100, 40, 180, 80]);
    const GREY: [u8; 4] = [0xBF, 0xBF, 0xBF, 255];
    let images = Cull {
        images: true,
        ..Cull::NONE
    };
    let paths = Cull {
        paths: true,
        ..Cull::NONE
    };
    let layout_only = RenderOptions {
        layout_only: true,
        ..plain()
    };
    let rows = [
        ("U3D", plain(), vec![(part, BLUE)]),
        (
            "U3D",
            RenderOptions {
                cull: images,
                ..plain()
            },
            vec![],
        ),
        (
            "U3D",
            RenderOptions {
                cull: paths,
                ..plain()
            },
            vec![(part, BLUE)],
        ),
        ("U3D", layout_only.clone(), vec![(part, GREY)]),
        // Which of the two there is stays as it was.
        ("PRC", layout_only, vec![(all, GREEN)]),
        (
            "PRC",
            RenderOptions {
                cull: images,
                ..plain()
            },
            vec![(all, GREEN)],
        ),
        (
            "U3D",
            RenderOptions {
                annotations: false,
                ..plain()
            },
            vec![],
        ),
        (
            "U3D",
            RenderOptions {
                other_annotations: false,
                ..plain()
            },
            vec![],
        ),
        (
            "U3D",
            RenderOptions {
                widgets: false,
                ..plain()
            },
            vec![(part, BLUE)],
        ),
    ];
    for (index, (format, options, boxes)) in rows.into_iter().enumerate() {
        let drawn = page_of(format, options);
        assert_boxes(&drawn, [200, 100], &boxes, &format!("row {index}"));
        let warned = (format == "PRC").then(|| undrawn("Prc"));
        assert_eq!(drawn.warnings, Vec::from_iter(warned), "row {index}");
    }
}

/// `Page::render_annotation`: the page's pixels, of the one annotation.
#[test]
fn one_annotation_is_drawn_as_its_page_has_it() {
    let poster = stream(
        "/Subtype /Form /BBox [0 0 80 40]",
        b"0 1 0 rg 0 0 80 40 re f",
    );
    let look = "/AP << /N 7 0 R >>";
    let prc = stream("/Subtype /PRC", b"");
    let read = artwork(&above("/BG << /C [0 0 1] >>"), &cubes());
    let drawn = |looks: &str, artwork: &[u8], asked: ArtworkRendering| {
        let annotation = annotation(&format!("{AT_ONCE} {looks}"));
        let objects = [annotation, artwork.to_vec(), poster.clone()];
        let doc = opened("/Annots [5 0 R]", "", &objects);
        let page = doc.page(0).expect("a page");
        let options = RenderOptions {
            artwork: asked,
            scale: 2.0,
            ..plain()
        };
        (page.render_annotation(0, &options), page.render(&options))
    };
    let not = |why| Err(RenderPartError::AnnotationNotDrawn { index: 0, why });
    use ArtworkRendering::{Activated, Never};
    for (looks, artwork, asked, wanted) in [
        ("", &read, Activated, Ok(BLUE)),
        (look, &read, Activated, Ok(BLUE)),
        (look, &read, Never, Ok(GREEN)),
        (look, &prc, Activated, Ok(GREEN)),
        ("", &prc, Activated, not(NotDrawn::UndrawnArtwork)),
        ("", &read, Never, not(NotDrawn::NoAppearance)),
        ("/F 2", &read, Activated, not(NotDrawn::Hidden)),
    ] {
        let (one, page) = drawn(looks, artwork, asked);
        let one = match (one, wanted) {
            (Ok(one), Ok(corner)) => {
                assert_eq!(pixel(&one, 3, 3), corner);
                one
            }
            (one, wanted) => {
                assert_eq!(one.map(|_| WHITE), wanted);
                continue;
            }
        };
        assert_eq!((one.width, one.height), (160, 80));
        assert_eq!(one.warnings, page.warnings);
        for (row, is) in one.data.chunks(one.stride).enumerate() {
            let from = (80 + row) * page.stride + 200 * 4;
            assert_eq!(is[..160 * 4], page.data[from..][..160 * 4], "row {row}");
        }
    }
}

/// `Page::analysis`: what a page marks is where it shows an artwork.
#[test]
fn a_pages_marks_are_its_artworks_too() {
    let looks = "/AP << /N 7 0 R >> /3DB [-30 -10 10 10]";
    let poster = stream(
        "/Subtype /Form /BBox [0 0 80 40]",
        b"0 1 0 rg 5 5 20 30 re f",
    );
    let marks = |entries: &str, format: &str, asked: ArtworkRendering| {
        let artwork = stream(
            &format!("/Subtype /{format} {}", above(entries)),
            &artwork_support::file(&nothing()),
        );
        let annotation = annotation(&format!("{AT_ONCE} {looks}"));
        let objects = [annotation, artwork, poster.clone()];
        let doc = opened("/Annots [5 0 R]", "", &objects);
        let options = RenderOptions {
            artwork: asked,
            ..plain()
        };
        let analysis = doc.page(0).expect("a page").analysis(&options);
        assert!(!analysis.transparency && !analysis.overprint.used());
        analysis.marks.expect("marks").points
    };
    use ArtworkRendering::{Activated, Never};
    let of_poster = (105.0, 25.0, 125.0, 55.0);
    assert_eq!(marks("", "U3D", Activated), (110.0, 30.0, 150.0, 50.0));
    let whole = marks("/BG << /EA true >>", "U3D", Activated);
    assert_eq!(whole, (100.0, 20.0, 180.0, 60.0));
    assert_eq!(marks("", "PRC", Activated), of_poster);
    assert_eq!(marks("", "U3D", Never), of_poster);
}

/// What a page is given out as besides its pixels has the normal appearance of a
/// 3D annotation, as of any other.
#[test]
fn what_is_no_render_has_the_normal_appearance() {
    let poster = stream(
        "/Subtype /Form /BBox [0 0 80 40] /Resources << /XObject << /I 8 0 R >> >>",
        b"0 1 0 rg 5 5 20 30 re f q 40 0 0 20 30 10 cm /I Do Q",
    );
    let colours = "/ColorSpace /DeviceRGB /BitsPerComponent 8";
    let image = stream(
        &format!("/Subtype /Image /Width 1 /Height 1 {colours}"),
        &[51, 102, 153],
    );
    let of = |subtype: &str| {
        let annotation = format!(
            "<< /Subtype /{subtype} /Rect [100 20 180 60] /3DD 6 0 R {AT_ONCE}
                /AP << /N 7 0 R >> >>"
        );
        let objects = [
            annotation.into_bytes(),
            artwork(&above(""), &cubes()),
            poster.clone(),
            image.clone(),
        ];
        opened("/Annots [5 0 R]", "", &objects)
    };
    let (shown, other) = (of("3D"), of("Stamp"));
    let [shown, other] = [&shown, &other].map(|doc| doc.page(0).expect("a page"));
    assert_ne!(shown.render(&plain()).data, other.render(&plain()).data);

    let svg = shown.to_svg(&SvgOptions::default());
    assert_eq!(svg.markup, other.to_svg(&SvgOptions::default()).markup);
    assert!(svg.markup.contains("<image"));
    let stream = shown.command_stream();
    assert_eq!(stream, other.command_stream());
    let replayed = tinker_pdf::CommandStream::parse(&stream).expect("a stream");
    let poster = RenderOptions {
        artwork: ArtworkRendering::Never,
        ..plain()
    };
    assert_eq!(replayed.render(&plain()).data, shown.render(&poster).data);
    let vectors = VectorOptions {
        annotations: true,
        ..VectorOptions::default()
    };
    let [items, others] = [&shown, &other].map(|page| page.vector_data(&vectors).items);
    assert!(!items.is_empty());
    assert_eq!(items, others);
    let [images, others] = [&shown, &other].map(|page| page.images().len());
    assert_eq!((images, others), (1, 1));
}

/// Rulings 2 and 10: an artwork that cannot be drawn says why, by a word of its
/// own, and one that is drawn without something says what.
#[test]
fn an_artwork_says_what_became_of_it() {
    let of_page = |page_entries: &str, objects: &[Vec<u8>]| {
        let drawn = page(&opened(page_entries, "", objects), &plain());
        drawn.warnings
    };
    let of = |entries: &str, data: &[u8]| {
        let objects = [annotation(""), stream(entries, data)];
        of_page("/Annots [5 0 R]", &objects)
    };
    let whole = artwork_support::file(&nothing());
    let broken = "/Filter /FlateDecode /DecodeParms << /Colors 0 /Predictor 12 >>";
    assert_eq!(of("/Subtype /U3D", &whole), []);
    assert_eq!(of("/Subtype /PRC", &whole), [undrawn("Prc")]);
    assert_eq!(of("/Subtype /STEP", &whole), [undrawn("UnknownFormat")]);
    assert_eq!(of("/Subtype /U3D", b"no artwork"), [undrawn("NotAScene")]);
    assert_eq!(of(broken, &whole), [undrawn("UnreadableStream")]);
    let alone = b"<< /Subtype /3D /Rect [0 0 9 9] >>".to_vec();
    assert_eq!(of_page("/Annots [5 0 R]", &[alone]), [undrawn("NoStream")]);

    // More pixels a side than a picture may have.
    let long = "/Annots [5 0 R] /MediaBox [0 0 600000 1]";
    let annotation_of = |rect: &str| format!("<< /Subtype /3D /Rect {rect} /3DD 6 0 R >>");
    let objects = [
        annotation_of("[0 0 600000 1]").into_bytes(),
        stream("/Subtype /U3D", &whole),
    ];
    assert_eq!(of_page(long, &objects), [undrawn("TooLarge")]);

    // Two sheets that are seen through, and what one of four thousand artworks of
    // a page may take. The others are hidden.
    let doubled = |times: u32, last: Vec<Vec<u8>>| {
        let name = |level: u32| format!("Group {level}");
        let mut blocks = vec![group(name(0), &[("", HERE)])];
        for level in 1..=times {
            let shift = 2.0f32.powi(-(level as i32));
            let above = name(level - 1);
            let parents = [(&*above, HERE), (&*above, moved([0.0, 0.0, shift]))];
            blocks.push(group(name(level), &parents));
        }
        blocks.extend(last);
        (blocks, name(times))
    };
    let glass = |side: f32, times: u32| {
        let mut glass = Paint::new("Glass", [0.5, 0.75, 1.0]);
        glass.opacity = 0.5;
        let mut sheets = sheet("Sheet", side, &[&["Glass"]]).blocks();
        sheets.extend(glass.blocks());
        let (mut blocks, last) = doubled(times, sheets);
        blocks.push(model("Sheet", &[(&last, HERE)], "Sheet"));
        artwork(&above(""), &blocks)
    };
    let many = format!("/Annots [5 0 R {}]", "7 0 R ".repeat(4095));
    let hidden = annotation("/F 2");
    let objects = [annotation(""), glass(16.0, 11), hidden.clone()];
    assert_eq!(of_page(&many, &objects), [undrawn("TooLong")]);
    // It is not too much for a page's only one, which is told by any pixel of it.
    let part = RenderOptions {
        region: Some(PixelRegion::new(120, 50, 1, 1)),
        ..plain()
    };
    let alone = page(&opened("/Annots [5 0 R]", "", &objects), &part);
    assert_eq!(alone.warnings, []);
    assert_eq!(page(&opened(&many, "", &objects), &part).warnings.len(), 1);
    // Four thousand of them on one pixel are more than there is room for.
    let objects = [annotation(""), glass(0.2, 12), hidden];
    let crowded = [incomplete("CrowdedPixel")];
    assert_eq!(of_page("/Annots [5 0 R]", &objects), crowded);

    let drawn = |blocks: &[Vec<u8>]| {
        let objects = [annotation(""), artwork("", blocks)];
        of_page("/Annots [5 0 R]", &objects)
    };
    // The faces of a mesh, cut off after its first few words.
    let mut torn = cubes();
    let faces = &mut torn[3];
    faces.truncate(12 + 40);
    faces[4..8].copy_from_slice(&40u32.to_le_bytes());
    assert_eq!(drawn(&torn), [incomplete("LostModel")]);
    let mut paint = Paint::new("Red", [1.0; 3]);
    paint.layers = vec![Layer::new("Picture")];
    let mut bare = vec![model("Low", &[("", HERE)], "Low")];
    let mut low = cube("Low", 2.0, &[&["Red"]]);
    low.layers = vec![(2, vec![[0.0, 0.0, 0.0, 1.0]; 8])];
    bare.extend(low.blocks());
    bare.extend(paint.blocks());
    let image: (u8, u8, &[u8]) = (2, 0x0E, b"no image");
    bare.extend(artwork_support::texture("Picture", [1, 1], 0x0E, &[image]));
    assert_eq!(drawn(&bare), [incomplete("BareTexture")]);
    let places = incomplete("TooManyPlaces");
    assert_eq!(drawn(&doubled(18, Vec::new()).0), [places]);

    // Eleven hundred views, with names of 64 KiB each: more than a listing holds.
    let objects = [
        annotation(""),
        artwork(&format!("/VA [{}]", "7 0 R ".repeat(1100)), &nothing()),
        format!("<< /XN ({}) >>", "a".repeat(64 << 10)).into_bytes(),
    ];
    let unread = [incomplete("UnreadView")];
    assert_eq!(of_page("/Annots [5 0 R]", &objects), unread);
}

/// `Appended::patch`: whatever an artwork is drawn from, an edit of it is drawn
/// again in the rectangle of its annotation, and gives the page that a render of
/// all of it gives.
#[test]
fn an_edited_artwork_is_patched_into_its_page() {
    let poster = stream(
        "/Subtype /Form /BBox [0 0 80 40]",
        b"0 1 0 rg 0 0 80 40 re f",
    );
    let own = above("/BG << /C [0 0 1] >>");
    let own = own
        .strip_prefix("/VA [")
        .and_then(|own| own.strip_suffix(']'));
    let objects = [
        annotation("/AP << /N 7 0 R >> /3DV 8 0 R /3DB 9 0 R /3DA 10 0 R"),
        artwork("", &cubes()),
        poster,
        own.expect("one view").into(),
        b"[-40 -20 40 20]".to_vec(),
        b"<< /A /PO >>".to_vec(),
        b"<< /Subtype /3D /Rect [10 10 50 30] /3DD 6 0 R >>".to_vec(),
    ];
    let original = file("/Annots [5 0 R]", "0.5 g 0 0 200 100 re f", &objects);

    fn set(editor: &mut DocumentEditor, number: u32, key: &[u8], value: Object) {
        let at = ObjRef::new(number, 0);
        let Some(Object::Dict(mut dict)) = editor.get(at) else {
            panic!("{number} is a dictionary");
        };
        dict.insert(editor.intern(key), value);
        editor.put(at, Object::Dict(dict));
    }
    fn numbers(all: &[i64]) -> Object {
        Object::Array(all.iter().map(|number| Object::Int(*number)).collect())
    }
    type Edit = fn(&mut DocumentEditor);
    let edits: [(&str, Edit, Option<[u32; 4]>); 6] = [
        (
            "its view",
            |editor| {
                let ground = [(editor.intern(b"C"), numbers(&[1, 1, 0]))];
                let ground = Object::Dict(ground.into_iter().collect());
                set(editor, 8, b"BG", ground);
            },
            Some([99, 39, 181, 81]),
        ),
        (
            "when it is active",
            |editor| {
                let when = Object::Name(editor.intern(b"XA"));
                set(editor, 10, b"A", when);
            },
            Some([99, 39, 181, 81]),
        ),
        (
            "its view box",
            |editor| editor.put(ObjRef::new(9, 0), numbers(&[-30, -10, 10, 10])),
            Some([99, 39, 181, 81]),
        ),
        (
            "the artwork",
            |editor| {
                let entries = [(Name::SUBTYPE, Object::Name(editor.intern(b"U3D")))];
                let stream = StreamData {
                    dict: entries.into_iter().collect::<Dict>(),
                    data: artwork_support::file(&nothing()),
                };
                editor.put_stream(ObjRef::new(6, 0), stream);
            },
            Some([99, 39, 181, 81]),
        ),
        // How many there are says how much work each may be.
        (
            "another beside it",
            |editor| {
                let both = [5, 11].map(|number| Object::Ref(ObjRef::new(number, 0)));
                set(editor, 3, b"Annots", Object::Array(both.into()));
            },
            Some([9, 39, 181, 91]),
        ),
        (
            "a title",
            |editor| editor.set_info(b"Title", "A cube"),
            None,
        ),
    ];
    let doc = Document::open(original.clone()).expect("opens");
    for (what, edit, changed) in edits {
        let mut editor = doc.editor();
        edit(&mut editor);
        let appended = append(&doc, &editor, &AppendOptions::default()).expect("appended");
        let whole = [&original, &appended.update[..]].concat();
        written_support::rewritten(what, original.clone(), whole);
        for (asked, scale) in [
            (ArtworkRendering::Activated, 1.0),
            (ArtworkRendering::Activated, 1.5),
            (ArtworkRendering::Never, 1.0),
        ] {
            let options = RenderOptions {
                artwork: asked,
                scale,
                ..plain()
            };
            let mut drawn = page(&doc, &options);
            let before = drawn.data.clone();
            let patch = appended.patch(0, &mut drawn, &options).expect("a page");
            let after = page(&appended.document, &options);
            assert_eq!(patch.fallback, None, "{what}");
            assert!(drawn.data == after.data, "{what} at {scale}");
            assert_eq!(drawn.warnings, after.warnings, "{what}");
            let changed = changed.filter(|_| asked != ArtworkRendering::Never);
            assert_eq!(before != after.data, changed.is_some(), "{what} at {scale}");
            assert_eq!(patch.region.is_some(), changed.is_some(), "{what}");
            if let (Some(region), Some([left, upper, right, lower]), 1.0) =
                (patch.region, changed, scale)
            {
                let wanted = PixelRegion::new(left, upper, right - left, lower - upper);
                assert_eq!(region, wanted, "{what}");
            }
        }
    }
}

/// A page of 3D annotations, whose views have between them everything a view can
/// say: one from a camera of its own and one from straight above with a form over
/// it, both active, one from a node of the artwork's that is not, one in a format
/// that is not read, and one that keeps its size and stays upright.
fn everything() -> Vec<u8> {
    let picture = tinker_pdf_filters::png_encode(&tinker_pdf_filters::PngSource {
        width: 2,
        height: 2,
        colour: tinker_pdf_filters::PngColour::Rgb,
        stride: 6,
        data: &[250, 240, 200, 120, 60, 30, 120, 60, 30, 250, 240, 200],
    });
    let picture = picture.expect("encodes");
    let mut tiled = Paint::new("Tiled", [1.0; 3]);
    tiled.layers = vec![Layer {
        blend: 0,
        repeated: [true; 2],
        ..Layer::new("Tiles")
    }];
    tiled.specular = [0.5; 3];
    tiled.reflectivity = 0.25;
    let mut floor = sheet("Floor", 6.0, &[&["Tiled"]]);
    let corners = [[0.0, 0.0], [3.0, 0.0], [0.0, 3.0]];
    floor.layers = vec![(2, corners.map(|[u, v]| [u, v, 0.0, 1.0]).to_vec())];
    let mut blocks = room();
    blocks.push(model("Floor", &[("", moved([-2.0, -2.0, -1.0]))], "Floor"));
    blocks.extend(floor.blocks());
    blocks.extend(tiled.blocks());
    let image: (u8, u8, &[u8]) = (2, 0x0E, &picture);
    blocks.extend(artwork_support::texture("Tiles", [2, 2], 0x0E, &[image]));

    let from_before = format!(
        "<< /Type /3DView /XN (Cut open) /IN (cut) {DOWN} /CO 10
            /P << /Subtype /P /FOV 40 /PS /Min /CS /XNF /N 1 /F 40 >>
            /BG << /Subtype /SC /C [0.9 0.95 1] /EA true >>
            /RM << /Subtype /ShadedIllustration /AC [/DeviceRGB 0.2 0.1 0] /CV 30 >>
            /LS << /Subtype /CAD >>
            /SA [<< /C [0 0 0.75] /O [null 20 30] /IV true /IC [/DeviceRGB 1 0 0] >>]
            /NR true /NA [<< /N (Lid) /O 0.75 /V true /M [1 0 0 0 1 0 0 0 1 0.5 0.5 1.5]
                /RM << /Subtype /Vertices /AC [/DeviceRGB 0 0 1] >> >>] >>"
    );
    let from_above = "<< /Type /3DView /XN (Plan) /IN (plan) /O 9 0 R
        /MS /M /C2W [-1 0 0 0 1 0 0 0 -1 0 0 10]
        /P << /Subtype /O /OS 0.125 /OB /Min >> /BG << /C [1 1 0.8] >>
        /RM << /Subtype /Illustration /FC [/DeviceRGB 0.7 0.9 1] >> >>";
    let from_a_node = "<< /Type /3DView /XN (As made) /IN (made)
        /MS /U3D /U3DPath [(Stand) (Before)] /P << /Subtype /P /FOV 60 >>
        /LS << /Subtype /Artwork >> >>";
    let looks = "/3DD 6 0 R /AP << /N 7 0 R >>";
    let objects = [
        format!(
            "<< /Subtype /3D /Rect [5 5 75 75] {looks} /3DA << /A /PO /AIS /L >>
                /3DV 0 /3DB [-30 -30 30 35] >>"
        )
        .into_bytes(),
        artwork(
            &format!("/VA [{from_before} {from_above} {from_a_node}] /DV 1"),
            &blocks,
        ),
        stream(
            "/Subtype /Form /BBox [0 0 40 40]",
            b"0.8 0.9 0.8 rg 0 0 40 40 re f 0 0.4 0 RG 4 w 5 5 30 30 re S",
        ),
        stream("/Subtype /PRC", b"PRC"),
        stream(
            "/Subtype /Form /BBox [-4 -4 4 4]",
            b"0.8 0 0 RG 0.125 w -3 -3 6 6 re S 0 0 0 rg -2.75 -2.75 2 0.25 re f",
        ),
        format!("<< /Subtype /3D /Rect [85 5 155 65] {looks} /3DA << /A /PV >> >>").into(),
        format!("<< /Subtype /3D /Rect [165 5 235 75] {looks} /3DV (made) >>").into(),
        b"<< /Subtype /3D /Rect [5 80 75 115] /3DD 8 0 R /AP << /N 7 0 R >>
            /3DA << /A /PO >> >>"
            .to_vec(),
        format!(
            "<< /Subtype /3D /Rect [85 80 155 115] /F 24 {looks} /3DA << /A /PO >>
                /3DV << /XN (As it is) /LS << /Subtype /Headlamp >>
                    /RM << /Subtype /SolidWireframe >> >> >>"
        )
        .into(),
    ];
    file(
        "/MediaBox [0 0 240 120] /Annots [5 0 R 10 0 R 11 0 R 12 0 R 13 0 R]",
        "0.5 0.6 0.7 rg 0 40 240 40 re f",
        &objects,
    )
}

/// The seed `fuzz/corpus/render_page/` carries for 13.6, which
/// `determinism.rs` holds the pixels of and `hostile_input.rs` mutates.
///
/// Run with `--ignored` when [`everything`] or [`remarks`] changes; the corpus is
/// committed, and a run that rewrites it is a diff to look at rather than apply
/// blindly.
#[test]
#[ignore = "writes into fuzz/corpus/render_page, which is committed"]
fn write_the_fuzz_seeds() {
    let base =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/corpus/render_page");
    for (name, seed) in [
        ("artworks.pdf", everything()),
        ("artwork-markups.pdf", remarks()),
    ] {
        std::fs::write(base.join(name), seed).expect("the corpus directory is there");
    }
}

/// A page with a markup for each way to name a view and its 3D annotation, one of
/// them with the checksum of another artwork.
fn remarks() -> Vec<u8> {
    let sum = "/Type /ExData /MD5 <000102030405060708090A0B0C0D0E0F>";
    let markups = [
        made_for("5 0 R", "8 0 R").replace("/Type /ExData", sum),
        made_for("(the part)", "8 0 R"),
        made_for("5 0 R", "9 0 R"),
        made_for("5 0 R", "<< >>"),
        "/Subtype /Square".to_owned(),
    ];
    marked(
        &format!("/NM (the part) /3DV 8 0 R {AT_ONCE}"),
        true,
        &markups,
    )
}

/// Everything a view says is something a picture of it differs by, so what holds
/// the pixels of [`everything`] holds all of it.
#[test]
fn everything_a_view_says_is_seen() {
    let bytes = everything();
    let drawn = |bytes: &[u8], magnification: f64| {
        let options = RenderOptions {
            artwork: ArtworkRendering::Always,
            magnification,
            ..plain()
        };
        let drawn = page(&Document::open(bytes.to_vec()).expect("opens"), &options);
        (drawn.data, drawn.warnings)
    };
    let [own, near] = [1.0, 2.0].map(|magnification| drawn(&bytes, magnification));
    let prc = RenderWarning::UndrawnArtwork {
        annotation: 3,
        reason: "Prc".to_owned(),
    };
    assert_eq!(own.1, [prc]);
    for (stated, instead) in [
        ("/3DV 0", "/3DV 1"),
        ("/3DB [-30 -30 30 35]", "/3DB [-30 -30 30 30]"),
        ("0.4 -6.1 8.3]", "0.4 -6.1 9.3]"),
        ("/FOV 40", "/FOV 50"),
        ("/PS /Min", "/PS /Max"),
        ("/N 1 /F 40", "/N 9 /F 40"),
        ("/N 1 /F 40", "/N 1 /F 09"),
        ("[0.9 0.95 1]", "[0.9 0.95 0]"),
        ("/ShadedIllustration", "/Illustration"),
        ("/SolidWireframe", "/Wireframe"),
        ("0.2 0.1 0]", "0.9 0.1 0]"),
        ("/Subtype /CAD", "/Subtype /Day"),
        ("/C [0 0 0.75]", "/C [0 0 0.25]"),
        ("/O [null 20 30]", "/O [null 60 30]"),
        ("/IV true", "/IV null"),
        ("/DeviceRGB 1 0 0]", "/DeviceRGB 0 1 0]"),
        ("/O 0.75", "/O 0.25"),
        ("0.75 /V true", ".75 /V false"),
        ("0.5 0.5 1.5]", "0.5 0.5 1.0]"),
        ("/Subtype /Vertices", "/Subtype /Points"),
        ("/DeviceRGB 0 0 1]", "/DeviceRGB 0 1 1]"),
        ("/O 9 0 R", "/O 0 0 R"),
        ("/OS 0.125", "/OS 0.250"),
        ("/OB /Min", "/OB /W"),
        ("[1 1 0.8]", "[1 1 0.2]"),
        ("/EA true", "/EA null"),
        ("/Subtype /Illustration", "/Subtype /Solid"),
        ("0.7 0.9 1]", "0.7 0.9 0]"),
        ("/CV 30", "/CV 99"),
        ("(Stand) (Before)", "(Stand) (Behind)"),
        ("/FOV 60", "/FOV 80"),
        ("/Subtype /Artwork", "/Subtype /White"),
        ("/3DV (made)", "/3DV (plan)"),
        ("/F 24", "/F 16"),
        ("/Headlamp", "/Night"),
        ("/Subtype /PRC", "/Subtype /U3D"),
    ] {
        let instead = format!("{instead:<0$}", stated.len());
        assert_eq!(stated.len(), instead.len(), "{stated}");
        let mut at = bytes.windows(stated.len());
        let at = at.position(|own| own == stated.as_bytes());
        let mut other = bytes.clone();
        other[at.expect(stated)..][..instead.len()].copy_from_slice(instead.as_bytes());
        if stated == "/F 24" {
            assert!(drawn(&other, 2.0) != near, "{instead} for {stated}");
        } else {
            assert!(drawn(&other, 1.0) != own, "{instead} for {stated}");
        }
    }
}

/// A page with a 3D annotation of two views, of which it opens with the first, that
/// have the same look: a blue ground. The poster of it is green. On its page are
/// also markups of ten by ten points, the first of them 5 from the left, each to the
/// right of the one before, with these entries: every one is black, and stands
/// before the 3D annotation in the page's list where `first` says so.
///
/// The 3D annotation is object 5, the views are 8 and 9, the markups' look is 10,
/// and the markups are from 11 on.
fn marked(annotated: &str, first: bool, markups: &[String]) -> Vec<u8> {
    let artwork = artwork(TWO_VIEWS, &nothing());
    marked_over(artwork, annotated, first, markups)
}

/// The two views of the 3D annotation of [`marked`], as entries of its artwork.
const TWO_VIEWS: &str = "/VA [8 0 R 9 0 R]";

/// [`marked`], with this as the stream of the artwork.
fn marked_over(artwork: Vec<u8>, annotated: &str, first: bool, markups: &[String]) -> Vec<u8> {
    let view = |name: &str| {
        let look = "/BG << /C [0 0 1] >> /LS << /Subtype /None >>";
        format!("<< /XN ({name}) {look} >>").into_bytes()
    };
    let poster = "/Subtype /Form /BBox [0 0 80 40]";
    let mut objects = vec![
        annotation(&format!("{annotated} /AP << /N 7 0 R >>")),
        artwork,
        stream(poster, b"0 1 0 rg 0 0 80 40 re f"),
        view("a view"),
        view("a view"),
        stream(
            "/Subtype /Form /BBox [0 0 10 10]",
            b"0 0 0 rg -5 -5 90 90 re f",
        ),
    ];
    let mut listed = Vec::new();
    for (at, entries) in markups.iter().enumerate() {
        let left = 5 + 10 * at;
        let place = format!("/Rect [{left} 5 {} 15] /AP << /N 10 0 R >>", left + 10);
        listed.push(format!("{} 0 R", objects.len() + 5));
        objects.push(format!("<< {place} {entries} >>").into_bytes());
    }
    listed.insert(if first { listed.len() } else { 0 }, "5 0 R".to_owned());
    file(&format!("/Annots [{}]", listed.join(" ")), "", &objects)
}

/// A square made for a view of the 3D annotation, by what names the two.
fn made_for(annotation: &str, view: &str) -> String {
    format!("/Subtype /Square /ExData << /Type /ExData /Subtype /Markup3D /3DA {annotation} /3DV {view} >>")
}

/// 13.6.6 and Table 313: a markup that is made for a view of a 3D annotation is
/// drawn while its page shows the artwork from that very view, and by no other look
/// of the page.
#[test]
fn a_markup_is_seen_with_its_view() {
    let whole = "/Subtype /Markup3D /3DA 5 0 R /3DV 8 0 R";
    let rows = [
        // Its own view, by the annotation and by its name.
        (made_for("5 0 R", "8 0 R"), true),
        (made_for("(the part)", "8 0 R"), true),
        (
            made_for("<FEFF00740068006500200070006100720074>", "8 0 R"),
            true,
        ),
        // The other view, and the same one again that is another object.
        (made_for("5 0 R", "9 0 R"), false),
        (made_for("5 0 R", "<< /XN (a view) >>"), false),
        // An annotation nobody has: by that name, on this page.
        (made_for("(a part)", "8 0 R"), false),
        (made_for("<< /Subtype /3D >>", "8 0 R"), false),
        // Any other kind of annotation: by what it is, and by what it lacks.
        (format!("/Subtype /Link /ExData << {whole} >>"), true),
        (
            "/Subtype /Square /ExData << /Subtype /Markup3D /3DA 5 0 R >>".to_owned(),
            true,
        ),
        ("/Subtype /Square".to_owned(), true),
    ];
    // Those that are made for no view are drawn whatever the page shows.
    let others = 7..rows.len();
    let entries = rows.each_ref().map(|(entries, _)| entries.clone());
    let black = |at: usize| {
        let left = 5 + 10 * at as u32;
        ([left, 85, left + 10, 95], BLACK)
    };
    for first in [false, true] {
        for (activated, asked, shows) in [
            ("/3DA << /A /PO >>", ArtworkRendering::Activated, true),
            ("", ArtworkRendering::Activated, false),
            ("", ArtworkRendering::Always, true),
            ("/3DA << /A /PO >>", ArtworkRendering::Never, false),
        ] {
            let annotated = format!("/NM (the part) /3DV 8 0 R {activated}");
            let doc = Document::open(marked(&annotated, first, &entries)).expect("opens");
            let options = RenderOptions {
                artwork: asked,
                ..plain()
            };
            let what = format!("{activated} {asked:?} {first}");
            let ground = if shows { BLUE } else { GREEN };
            let mut boxes = vec![([100, 40, 180, 80], ground)];
            let seen = |at: &usize| rows[*at].1 && (shows || others.contains(at));
            boxes.extend((0..rows.len()).filter(seen).map(black));
            let drawn = page(&doc, &options);
            assert_eq!(drawn.warnings, [], "{what}");
            assert_boxes(&drawn, [200, 100], &boxes, &what);
            assert_same_every_way(&doc, &options, &what);

            // One of them alone, or why there is none.
            let page = doc.page(0).expect("a page");
            for at in 0..rows.len() {
                let index = at + usize::from(!first);
                let alone = page.render_annotation(index, &options);
                let hidden = RenderPartError::AnnotationNotDrawn {
                    index,
                    why: NotDrawn::ViewNotShown,
                };
                assert_eq!(alone.map(|_| ()), seen(&at).then_some(()).ok_or(hidden));
            }
            // What marks the page is what is drawn of it.
            let bounds = page.analysis(&options).marks.expect("marks").points;
            assert_eq!(bounds, (f64::from(boxes[1].0[0]), 5.0, 180.0, 60.0));
        }
    }
}

/// A markup goes by the artwork that is there: none, one that cannot be drawn, one
/// on another page, and one that is hidden show no view.
#[test]
fn a_markup_without_its_artwork_is_not_seen() {
    let markup = [made_for("5 0 R", "8 0 R")];
    let options = plain();
    let black = ([5, 85, 15, 95], BLACK);
    let of = |annotated: &str| {
        let annotated = format!("/3DV 8 0 R {AT_ONCE} {annotated}");
        marked(&annotated, false, &markup)
    };
    let drawn = |file: Vec<u8>| {
        let drawn = page(&Document::open(file).expect("opens"), &options);
        (pixel(&drawn, 10, 90) == BLACK, drawn.warnings)
    };
    let shown = Document::open(of("")).expect("opens");
    let blue = ([100, 40, 180, 80], BLUE);
    assert_boxes(&page(&shown, &options), [200, 100], &[blue, black], "seen");
    assert_eq!(drawn(of("/F 2")), (false, vec![]));

    let replaced = |file: Vec<u8>, from: &str, to: &str| {
        assert_eq!(from.len(), to.len());
        let at = file
            .windows(from.len())
            .position(|part| part == from.as_bytes());
        let at = at.expect("it is there");
        [&file[..at], to.as_bytes(), &file[at + from.len()..]].concat()
    };
    let unread = replaced(of(""), "/Subtype /U3D", "/Subtype /PRC");
    assert_eq!(drawn(unread), (false, vec![undrawn("Prc")]));
    let gone = replaced(of(""), "/Annots [5 0 R", "/Annots [6 0 R");
    assert_eq!(drawn(gone), (false, vec![]));
    let other = replaced(of(""), "/3DD 6 0 R /3DV 8 0 R", "/3DD 6 0 R /3DV 9 0 R");
    assert_eq!(drawn(other), (false, vec![]));
}

/// Table 313, `/MD5`: a markup that was made for other data than its artwork has is
/// drawn and says so, once.
#[test]
fn a_markup_knows_the_artwork_it_was_made_for() {
    let data = artwork_support::file(&nothing());
    let digest = |data: &[u8]| {
        let sum = tinker_pdf_crypto::md5::md5(data);
        let digits: String = sum.iter().map(|byte| format!("{byte:02x}")).collect();
        format!("/MD5 <{digits}>")
    };
    let packed = tinker_pdf_filters::zlib_compress(&data);
    assert_ne!(packed, data);
    let changed = |annotation: usize| RenderWarning::ChangedArtwork { annotation };
    let square = |digest: &str| {
        made_for("5 0 R", "8 0 R").replace("/Type /ExData", &format!("/Type /ExData {digest}"))
    };
    let markups = [
        square(""),
        square(&digest(&data)),
        square(&digest(b"other data")),
        // No checksum at all: it has fifteen bytes.
        square("/MD5 <000000000000000000000000000000>"),
        square(&digest(&packed)),
    ];
    let entries = format!("/Subtype /U3D {TWO_VIEWS} /Filter /FlateDecode");
    for (artwork, wanted) in [
        (artwork(TWO_VIEWS, &nothing()), vec![changed(3), changed(5)]),
        // Packed, it is the checksum of the one or of the other.
        (stream(&entries, &packed), vec![changed(3)]),
    ] {
        let annotated = format!("/3DV 8 0 R {AT_ONCE}");
        let file = marked_over(artwork, &annotated, false, &markups);
        let doc = Document::open(file).expect("opens");
        let options = plain();
        let drawn = page(&doc, &options);
        assert_eq!(drawn.warnings, wanted);
        for at in 0..markups.len() as u32 {
            assert_eq!(pixel(&drawn, 10 + 10 * at, 90), BLACK, "{at}");
        }
        assert_same_every_way(&doc, &options, "with a checksum");
        // A part of the page that none of them is on says nothing of them.
        let part = RenderOptions {
            region: Some(PixelRegion::new(90, 30, 60, 40)),
            ..plain()
        };
        assert_eq!(page(&doc, &part).warnings, []);
        assert_eq!(
            doc.page(0)
                .expect("a page")
                .display_list()
                .render(&part)
                .warnings,
            []
        );
        let first = doc.page(0).expect("a page");
        let one = first.render_annotation(3, &options).expect("drawn");
        assert_eq!(one.warnings, [changed(3)]);
        let one = first.render_annotation(2, &options).expect("drawn");
        assert_eq!(one.warnings, []);
    }
}

/// What a page is given out as besides its pixels has the poster of its artwork, and
/// so nothing that is made for a view of that; and the text of the one that is asked
/// for is read all the same.
#[test]
fn a_markup_of_a_view_is_no_part_of_a_poster() {
    // One made for the view, one that is hidden in the place of it, and another.
    let made = made_for("5 0 R", "8 0 R");
    let files = [made.as_str(), "/Subtype /Square /F 2"].map(|first| {
        let markups = [first.to_owned(), "/Subtype /Square".to_owned()];
        marked(&format!("/3DV 8 0 R {AT_ONCE}"), false, &markups)
    });
    let docs = files.each_ref().map(|file| Document::open(file.clone()));
    let docs = docs.map(|doc| doc.expect("opens"));
    let [page, other] = docs.each_ref().map(|doc| doc.page(0).expect("a page"));

    let svg = page.to_svg(&SvgOptions::default()).markup;
    assert_eq!(svg, other.to_svg(&SvgOptions::default()).markup);
    assert_eq!(page.command_stream(), other.command_stream());
    let vectors = VectorOptions {
        annotations: true,
        ..VectorOptions::default()
    };
    let items = page.vector_data(&vectors).items;
    assert_eq!(items, other.vector_data(&vectors).items);
    assert_eq!(items.len(), 4, "two boxes, each in a clip of its own");
    assert!(page.annotation_text(1).is_ok());
    assert!(other.annotation_text(1).is_err());

    // Drawn into the page, both are what a page shows that has no artwork.
    for (file, doc) in files.iter().zip(&docs) {
        let mut editor = doc.editor();
        assert_eq!(editor.flatten_annotations(0), Some(2));
        let saved = append(doc, &editor, &AppendOptions::default()).expect("saved");
        let whole = [file, &saved.update[..]].concat();
        written_support::rewritten("flattened", file.clone(), whole);
        let boxes = [([100, 40, 180, 80], GREEN), ([15, 85, 25, 95], BLACK)];
        let drawn = self::page(&saved.document, &plain());
        assert_boxes(&drawn, [200, 100], &boxes, "flattened");
    }
}

/// What is made for a view of a 3D annotation is there only for that: it goes when that
/// is drawn into its page, by its normal appearance, and stays where that does, seen by
/// nobody.
#[test]
fn what_is_made_for_a_view_goes_with_the_picture() {
    let markups = [
        made_for("5 0 R", "8 0 R"),
        made_for("(the part)", "9 0 R"),
        "/Subtype /Square".to_owned(),
    ];
    let square = ([25, 85, 35, 95], BLACK);
    let poster = ([100, 40, 180, 80], GREEN);
    let unseen = [0, 1, 2].map(|at| (at, WhyKept::Unseen));
    for (flags, boxes, counts, kept) in [
        ("", &[poster, square][..], (2, 2), &[][..]),
        ("/F 2", &[square], (1, 0), &unseen),
    ] {
        let annotated = format!("/NM (the part) /3DV 8 0 R {AT_ONCE} {flags}");
        let file = marked(&annotated, false, &markups);
        let doc = Document::open(file.clone()).expect("opens");
        let mut editor = doc.editor();
        let done = editor.flatten(&[0], FlattenPolicy::default());
        let done = done.expect("there is a page");
        assert_eq!((done.painted, done.taken), counts, "{flags}");
        let stay = done.kept.iter().map(|kept| (kept.index, kept.why));
        assert!(stay.eq(kept.iter().copied()), "{flags}: {:?}", done.kept);
        let saved = append(&doc, &editor, &AppendOptions::default()).expect("saved");
        let whole = [&file, &saved.update[..]].concat();
        written_support::rewritten("flattened", file, whole);
        let left = saved.document.page(0).expect("a page").annotations();
        assert_eq!(left.len(), kept.len(), "{flags}");
        let drawn = page(&saved.document, &plain());
        assert_boxes(&drawn, [200, 100], boxes, flags);
    }
}

/// `Appended::patch`: a markup is drawn again, or no longer, where an edit changes
/// what its 3D annotation shows.
#[test]
fn an_edited_view_is_patched_with_its_markups() {
    let markups = [
        made_for("5 0 R", "8 0 R"),
        made_for("(the part)", "9 0 R"),
        "/Subtype /Square".to_owned(),
    ];
    let original = marked(
        &format!("/NM (the part) /3DV 8 0 R {AT_ONCE}"),
        false,
        &markups,
    );
    type Edit = fn(&mut DocumentEditor);
    fn set(editor: &mut DocumentEditor, number: u32, key: &[u8], value: Object) {
        let at = ObjRef::new(number, 0);
        let Some(Object::Dict(mut dict)) = editor.get(at) else {
            panic!("{number} is a dictionary");
        };
        dict.insert(editor.intern(key), value);
        editor.put(at, Object::Dict(dict));
    }
    let edits: [(&str, Edit, [bool; 2]); 5] = [
        (
            "the other view",
            |editor| set(editor, 5, b"3DV", Object::Ref(ObjRef::new(9, 0))),
            [false, true],
        ),
        (
            "not active",
            |editor| {
                let name = (editor.intern(b"A"), Object::Name(editor.intern(b"XA")));
                let activation = Object::Dict([name].into_iter().collect());
                set(editor, 5, b"3DA", activation);
            },
            [false, false],
        ),
        (
            "no artwork",
            |editor| {
                let entries = [(Name::SUBTYPE, Object::Name(editor.intern(b"PRC")))];
                let stream = StreamData {
                    dict: entries.into_iter().collect::<Dict>(),
                    data: Vec::new(),
                };
                editor.put_stream(ObjRef::new(6, 0), stream);
            },
            [false, false],
        ),
        (
            "for no view",
            |editor| {
                set(editor, 11, b"ExData", Object::Null);
                set(editor, 12, b"ExData", Object::Null);
            },
            [true, true],
        ),
        (
            "without the artwork",
            |editor| {
                let rest = [11, 12, 13].map(|number| Object::Ref(ObjRef::new(number, 0)));
                set(editor, 3, b"Annots", Object::Array(rest.into()));
            },
            [false, false],
        ),
    ];
    let doc = Document::open(original.clone()).expect("opens");
    let drawn_of = |drawn: &Bitmap| [10, 20, 30].map(|x| pixel(drawn, x, 90) == BLACK);
    for (what, edit, seen) in edits {
        let mut editor = doc.editor();
        edit(&mut editor);
        let appended = append(&doc, &editor, &AppendOptions::default()).expect("appended");
        let whole = [&original, &appended.update[..]].concat();
        written_support::rewritten(what, original.clone(), whole);
        let options = plain();
        let mut drawn = page(&doc, &options);
        assert_eq!(drawn_of(&drawn), [true, false, true], "{what}");
        let patch = appended.patch(0, &mut drawn, &options).expect("a page");
        let after = page(&appended.document, &options);
        assert_eq!(patch.fallback, None, "{what}");
        assert_eq!(drawn_of(&after), [seen[0], seen[1], true], "{what}");
        assert!(drawn.data == after.data, "{what}");
    }
}
