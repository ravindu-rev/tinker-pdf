//! Documents that go to their sink page by page as they are built
//! (`docs/features/creation.md`, *A document written as it is built*): each is the one that
//! is written whole, however much of it was there when the sink came.

#![cfg_attr(
    not(feature = "full"),
    allow(
        dead_code,
        unused_imports,
        unused_variables,
        reason = "a build that leaves some of the parts out runs the tests of the others"
    )
)]

mod epub_support;
mod pdfa_support;
mod render_support;
mod written_support;

use std::cell::Cell;
use std::collections::HashMap;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;

use epub_support::typeface::Face;
use pdfa_support::srgb_like;
use render_support::{raw_pdf, raw_stream, same_picture};
use tinker_pdf::typeset::{TextFont, TextStyle};
use tinker_pdf::{
    ArchivalLevel, ArchivalPart, ArchivalProfile, Artwork, BlendMode, ColourGlyph, Document,
    DocumentBuilder, Encryption, ExtGState, FileRelationship, FormXObject, Function, Glyph,
    ImageColorSpace, ImageData, ImageFilter, Jbig2Image, NewAssociatedFile, NewOutputIntent,
    ObjRef, Object, OutlineEntry, PageBuilder, Parallelism, PlacedGlyph, RenderOptions, Shading,
    ShadingPattern, SinkRefusal, SoftMask, StreamedBuilder, StructElement, StructKid,
    TableAttributes, TableScope, Tag, Target, TilingPattern, TilingType, WriteOptions,
};
use tinker_pdf::{CompressedImage, DeviceSpace};
use tinker_pdf_cos::dest::{Action, DestKind, Destination};
use tinker_pdf_cos::{DefectKind, OutlineStyle};
use tinker_pdf_filters::{jbig2_page, Jbig2PageCoding, Jbig2Raster};
use tinker_pdf_font::Sfnt;
use written_support::{expecting, Expected, Handed, Key, Locked};

const PASSWORD: &str = "page by page";

/// How large every page here is.
const SIZE: (f64, f64) = (220.0, 160.0);

type Calls = Box<dyn Fn(&mut DocumentBuilder)>;

/// A document, as the calls that make it: the second of them are made, in one of the ways it
/// is built, once the pages of the first have gone to its sink.
struct Made {
    what: &'static str,
    start: fn() -> DocumentBuilder,
    calls: [Calls; 2],
    /// What the strict validator has to say of it.
    says: &'static [Expected],
    /// Whether it is the one that is written whole object for object, whatever numbers
    /// they have: not where its page tree has more than a root, nor where links have keys in
    /// its structure, which are given in the order that things are written, nor where all the
    /// links of a page lead nowhere, which has a list of them that is empty.
    is_alike: bool,
}

impl Made {
    fn new(
        what: &'static str,
        first: impl Fn(&mut DocumentBuilder) + 'static,
        then: impl Fn(&mut DocumentBuilder) + 'static,
    ) -> Made {
        Made {
            what,
            start: DocumentBuilder::new,
            calls: [Box::new(first), Box::new(then)],
            says: &[],
            is_alike: true,
        }
    }
}

/// The font crate's committed Latin, Greek and Cyrillic faces.
fn liberation(name: &str) -> Vec<u8> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tinker-pdf-font/data/liberation");
    std::fs::read(dir.join(name)).unwrap_or_else(|error| panic!("{name}: {error}"))
}

fn at(x: f64, y: f64) -> [f64; 6] {
    [1.0, 0.0, 0.0, 1.0, x, y]
}

/// Text in a font of every kind, other characters on every page, so that what each font is
/// cut down to is known once the last of them is drawn.
fn fonts() -> Made {
    const WORDS: [&str; 5] = ["Quick foxes", "jumped", "over 18", "lazy dogs", "& slept."];
    let mono = liberation("LiberationMono-Regular.ttf");
    let sfnt = Sfnt::parse(&mono).expect("a face");
    let glyph = |c: char| (sfnt.glyph_for_char(c).expect("a glyph"), c.to_string());
    let words = WORDS.map(|word| word.chars().map(glyph).collect::<Vec<_>>());
    let set = |name: &str| {
        let font = TextFont::new(liberation(name)).expect("a face");
        TextStyle::new(&font, 12.0)
    };
    #[allow(unused_mut)]
    let mut styles = vec![
        (
            set("LiberationSans-Regular.ttf"),
            "\u{3a9}\u{3bc}\u{3ad}\u{3b3}\u{3b1}",
        ),
        (set("LiberationSans-Bold.ttf"), "Bold"),
    ];
    #[cfg(feature = "cmap-predefined")]
    {
        let japanese = tinker_pdf::CharacterCollection {
            registry: "Adobe".to_owned(),
            ordering: "Japan1".to_owned(),
            supplement: Some(2),
        };
        let font = tinker_pdf::CjkFont::new("Mincho", &japanese).expect("a collection");
        styles.push((
            TextStyle::new(&TextFont::cjk(font), 12.0),
            "\u{4eba}\u{6a29}",
        ));
    }
    let page = Rc::new(move |builder: &mut DocumentBuilder, number: usize| {
        let mut page = builder.begin_page(SIZE.0, SIZE.1);
        page.text(b"Named", 12.0, 10.0, 140.0, WORDS[number]);
        page.text(b"Serif", 12.0, 110.0, 140.0, WORDS[number]);
        let glyphs: Vec<Glyph<'_>> = words[number]
            .iter()
            .map(|(id, text)| Glyph { id: *id, text })
            .collect();
        assert!(page.glyphs(b"Mono", 12.0, 10.0, 120.0, &glyphs));
        let square = PlacedGlyph {
            glyph: Glyph {
                id: 1 + (number % 2) as u16,
                text: "\u{25a0}",
            },
            x: 0.0,
            rise: 0.0,
        };
        let mut content = Vec::new();
        assert!(builder.colour_glyph_run(
            &mut content,
            b"Colour",
            12.0,
            at(10.0, 100.0),
            &[square]
        ));
        page.raw(&content);
        for (line, (style, text)) in (0..).zip(&styles) {
            let text = format!("{text} {}", &WORDS[number][..number + 1]);
            let from = at(10.0, 80.0 - 20.0 * f64::from(line));
            assert!(style.line(&text).draw(builder, &mut page, from));
        }
        builder.push_page(page);
    });
    let then = Rc::clone(&page);
    Made::new(
        "text in fonts of every kind",
        move |builder| {
            assert!(builder.add_base_font(b"Named", b"Helvetica"));
            let serif = liberation("LiberationSerif-Regular.ttf");
            assert!(builder.add_embedded_font(b"Serif", b"LiberationSerif", &serif));
            assert!(builder.add_cid_font(b"Mono", b"LiberationMono", &mono));
            assert!(builder.add_colour_font(b"Colour", b"Squares", 1000));
            for (id, colour) in [(1, "1 0 0"), (2, "0 0 1")] {
                let content = format!("{colour} rg 0 0 800 800 re f");
                let glyph = ColourGlyph {
                    id,
                    advance: 1000.0,
                    bbox: [0.0, 0.0, 800.0, 800.0],
                    content: content.as_bytes(),
                };
                assert!(builder.add_colour_glyph(b"Colour", &glyph));
            }
            (0..2).for_each(|number| page(builder, number));
        },
        move |builder| {
            let slant = liberation("LiberationSerif-Italic.ttf");
            assert!(builder.add_embedded_font(b"Slant", b"LiberationSerif-Italic", &slant));
            (2..5).for_each(|number| then(builder, number));
            builder.add_page(SIZE.0, SIZE.1, |page| {
                page.text(b"Slant", 12.0, 10.0, 80.0, "Slanted");
            });
        },
    )
}

/// A page of print, a bit for a pixel: sixteen letters in no order, so that which of them
/// one is costs less to say than what it looks like.
fn print() -> (u32, u32, Vec<u8>) {
    let mut state = 0x2545_F491_u32;
    let mut next = |bound: u32| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        (state >> 8) % bound
    };
    let letters: Vec<Vec<u8>> = (0..16)
        .map(|_| (0..10).map(|_| 0xFF << next(8)).collect())
        .collect();
    let (stride, height) = (40, 172);
    let mut rows = vec![0; stride * height];
    for top in (3..height - 10).step_by(14) {
        for column in (1..stride).step_by(2) {
            let letter = &letters[next(16) as usize];
            for (row, bits) in letter.iter().enumerate() {
                rows[(top + row) * stride + column] = *bits;
            }
        }
    }
    (320, 172, rows)
}

/// Images: of each page its own, one drawn through a mask, and print whose letters are in
/// segments that every page's image shares.
fn images() -> Made {
    fn pages(builder: &mut DocumentBuilder, numbers: Range<u8>) {
        let (width, height, rows) = print();
        let raster = Jbig2Raster {
            width,
            height,
            stride: 40,
            data: &rows,
        };
        let coding = Jbig2PageCoding::Symbols { overhead: 0 };
        let written = jbig2_page(&raster, coding).expect("it is coded");
        assert!(!written.globals.is_empty(), "its letters are shared");
        for number in numbers {
            builder.clear_image_resources();
            let shades = [number * 40; 16];
            let indices = tinker_pdf_filters::zlib_compress(&[0, 1, 2, number % 4]);
            let cover = [255, 128, 128, number];
            let grey = ImageData::Gray8 {
                width: 4,
                height: 4,
                data: &shades,
            };
            let masked = ImageData::Compressed(CompressedImage {
                width: 2,
                height: 2,
                bits_per_component: 8,
                color_space: ImageColorSpace::Indexed {
                    base: DeviceSpace::Rgb,
                    lookup: &[0, 0, 0, 255, 0, 0, 0, 255, 0, 255, 255, 255],
                },
                filter: Some(ImageFilter::Flate),
                data: &indices,
                color_key_mask: None,
                soft_mask: Some(SoftMask {
                    width: 2,
                    height: 2,
                    bits_per_component: 8,
                    filter: None,
                    data: &cover,
                }),
            });
            let print = ImageData::Jbig2(Jbig2Image {
                width,
                height,
                data: &written.stream,
                globals: &written.globals,
            });
            let images: [(&[u8], ImageData<'_>); 3] =
                [(b"Grey", grey), (b"Masked", masked), (b"Print", print)];
            for (name, image) in &images {
                assert!(builder.add_image(name, image));
            }
            builder.add_page(SIZE.0, SIZE.1, |page| {
                for ((name, _), y) in images.iter().zip([10.0, 60.0, 110.0]) {
                    page.image(name, 20.0, y, 96.0, 40.0);
                }
            });
        }
    }
    Made::new(
        "images",
        |builder| pages(builder, 0..3),
        |builder| pages(builder, 3..6),
    )
}

/// An outline entry that leads to `target`.
fn entry(title: &str, target: Target, children: Vec<OutlineEntry>) -> OutlineEntry {
    OutlineEntry {
        title: title.to_owned(),
        target: Some(target),
        style: OutlineStyle::default(),
        open: true,
        children,
    }
}

/// Links to pages behind and ahead, by index and by name, to a name that comes later and one
/// that never does, and to a page that never comes; with an outline and named destinations.
fn links() -> Made {
    fn page(index: u32) -> Target {
        let view = DestKind::Xyz {
            left: Some(10.0),
            top: Some(100.0),
            zoom: None,
        };
        Target::Page { index, view }
    }
    fn named(name: &str) -> Target {
        Target::Named(name.as_bytes().to_vec())
    }
    fn add(builder: &mut DocumentBuilder, targets: Vec<Target>) {
        builder.add_page(SIZE.0, SIZE.1, |page| {
            for (target, y) in targets.iter().zip((0..).step_by(20)) {
                let y = f64::from(y);
                page.fill_rect(10.0, y, 100.0, 10.0, 0.5);
                assert!(page.link(10.0, y, 110.0, y + 10.0, target));
            }
        });
    }
    Made {
        says: &[Expected::Defect(DefectKind::LinkWithoutTarget)],
        ..Made::new(
            "links",
            |builder| {
                assert!(builder.add_named_destination(b"start", 0, DestKind::Fit));
                let kids = vec![entry("Its end", named("end"), Vec::new())];
                let outline = vec![
                    entry("All of it", page(0), kids),
                    entry("The last page", page(3), Vec::new()),
                ];
                assert!(builder.set_outline(outline));
                let elsewhere = Target::Uri("https://example.org/".into());
                add(
                    builder,
                    vec![page(0), page(3), named("end"), named("never"), elsewhere],
                );
                add(builder, vec![named("never"), page(0), named("never")]);
                add(builder, vec![named("start"), page(9), page(1)]);
            },
            |builder| {
                assert!(builder.add_named_destination(b"end", 3, DestKind::Fit));
                add(
                    builder,
                    vec![page(3), named("end"), named("never"), page(0)],
                );
            },
        )
    }
}

/// Files that belong to the document, its pages, what is drawn on them and a link; layers,
/// one of them hidden and one there once pages are written; and output intents of pages,
/// which share the profile they name.
fn belongings() -> Made {
    fn file(name: &str) -> NewAssociatedFile {
        let data = name.repeat(3).into_bytes();
        NewAssociatedFile::new(name, "text/plain", FileRelationship::Data, data)
    }
    fn intent() -> NewOutputIntent {
        NewOutputIntent::new(b"GTS_PDFX", "Custom").profile(srgb_like(), DeviceSpace::Rgb)
    }
    let shown = Rc::new(Cell::new(None));
    let layer = Rc::clone(&shown);
    Made {
        start: || DocumentBuilder::with_version(2, 0),
        ..Made::new(
            "files, layers and output intents",
            move |builder| {
                assert!(builder.add_base_font(b"F", b"Helvetica"));
                assert!(builder.set_info(b"Title", "What belongs to it"));
                assert!(builder.associate_file(file("document.txt")));
                let notes = builder.add_layer("Notes", true).expect("a layer");
                let hidden = builder.add_layer("Hidden", false).expect("a layer");
                layer.set(Some(notes));
                builder.add_page(SIZE.0, SIZE.1, |page| {
                    assert!(page.output_intent(intent()));
                    assert!(page.associate_file(file("page.txt")));
                    assert!(page.optional(notes, |page| {
                        page.text(b"F", 12.0, 10.0, 120.0, "A note");
                    }));
                    assert!(page.optional(hidden, |page| {
                        page.fill_rect(10.0, 60.0, 40.0, 40.0, 0.0);
                    }));
                    assert!(page.with_associated_files(vec![file("drawn.txt")], |page| {
                        page.fill_rect(60.0, 60.0, 40.0, 40.0, 0.5);
                    }));
                    let target = Target::Uri("https://example.org/".into());
                    assert!(page.link(10.0, 10.0, 60.0, 30.0, &target));
                    assert!(page.associate_file_with_link(0, file("link.txt")));
                });
            },
            move |builder| {
                let notes = shown.get().expect("the layer there is");
                let late = builder.add_layer("Late", true).expect("a layer");
                assert!(builder.associate_file(file("late.txt")));
                builder.add_page(SIZE.0, SIZE.1, |page| {
                    assert!(page.output_intent(intent()));
                    for (layer, y) in [(notes, 120.0), (late, 80.0)] {
                        assert!(page.optional(layer, |page| {
                            page.text(b"F", 12.0, 10.0, y, "Another note");
                        }));
                    }
                });
            },
        )
    }
}

/// What is registered once and drawn with on every page: a form, a shading, patterns, a
/// colour space and a graphics state, and some of them once pages are written.
fn shared() -> Made {
    fn red_to_blue() -> Shading {
        Shading::Axial {
            color_space: DeviceSpace::Rgb,
            coords: [0.0, 0.0, 200.0, 0.0],
            function: Function::Exponential {
                domain: [0.0, 1.0],
                c0: vec![1.0, 0.0, 0.0],
                c1: vec![0.0, 0.0, 1.0],
                n: 1.0,
            },
            extend: (true, true),
        }
    }
    fn draw(page: &mut PageBuilder) {
        page.raw(b"q 10 10 50 50 re W n\n");
        assert!(page.shading(b"Fade"));
        page.raw(b"Q\n");
        assert!(page.set_ext_gstate(b"Half"));
        assert!(page.set_fill_pattern(b"Dots"));
        page.raw(b"70 10 50 50 re f\n");
        assert!(page.set_fill_pattern(b"Faded"));
        page.raw(b"130 10 50 50 re f\n");
        assert!(page.set_fill_icc(b"Colours", &[0.2, 0.6, 0.4]));
        page.raw(b"10 90 50 50 re f\n");
        assert!(page.form(b"Square"));
    }
    Made::new(
        "what pages share",
        |builder| {
            let half = ExtGState {
                fill_alpha: Some(0.5),
                blend_mode: Some(BlendMode::Multiply),
                ..ExtGState::default()
            };
            assert!(builder.add_ext_gstate(b"Half", &half));
            assert!(builder.add_shading(b"Fade", &red_to_blue()));
            let faded = ShadingPattern {
                shading: red_to_blue(),
                matrix: None,
            };
            assert!(builder.add_shading_pattern(b"Faded", &faded));
            let dots = TilingPattern {
                bbox: [0.0, 0.0, 10.0, 10.0],
                x_step: 10.0,
                y_step: 10.0,
                matrix: None,
                tiling_type: TilingType::ConstantSpacing,
                content: b"0 0.5 0 rg 2 2 6 6 re f",
            };
            assert!(builder.add_tiling_pattern(b"Dots", &dots));
            assert!(builder.add_icc_color_space(b"Colours", &srgb_like(), 3));
            let square = FormXObject {
                bbox: [0.0, 0.0, 220.0, 160.0],
                matrix: None,
                group: None,
                content: b"0 0 1 rg 70 90 50 50 re f",
            };
            assert!(builder.add_form(b"Square", &square));
            (0..2).for_each(|_| builder.add_page(SIZE.0, SIZE.1, draw));
        },
        |builder| {
            let faint = ExtGState {
                fill_alpha: Some(0.2),
                ..ExtGState::default()
            };
            assert!(builder.add_ext_gstate(b"Faint", &faint));
            (0..2).for_each(|_| {
                builder.add_page(SIZE.0, SIZE.1, |page| {
                    draw(page);
                    assert!(page.set_ext_gstate(b"Faint"));
                    page.fill_rect(130.0, 90.0, 50.0, 50.0, 0.0);
                });
            });
        },
    )
}

/// A tagged document: elements over several pages, links that belong to elements before
/// them and after them, a table whose cells name their headers, elements in a namespace of
/// the caller's and with files of their own, and a page with nothing tagged on it.
fn tagged() -> Made {
    fn line(page: &mut PageBuilder, y: f64, text: &str) {
        page.text(b"F", 12.0, 10.0, y, text);
    }
    let site = || Target::Uri("https://example.org/".into());
    Made {
        start: || DocumentBuilder::with_version(2, 0),
        is_alike: false,
        ..Made::new(
            "a tagged document",
            move |builder| {
                builder.set_language("en");
                assert!(builder.add_base_font(b"F", b"Helvetica"));
                assert!(builder.map_role(b"Verse", b"P"));
                let book = builder.add_namespace("urn:example:book").expect("2.0");
                let theirs = builder.add_namespace(tinker_pdf::PDF_2_0_NAMESPACE);
                assert!(builder.map_role_in(book, b"box", b"Aside", theirs.expect("2.0")));
                builder.add_page(SIZE.0, SIZE.1, |page| {
                    page.tagged_with(&Tag::new(b"H1").title("The first"), |page| {
                        line(page, 140.0, "A heading");
                    });
                    page.tagged_keyed(b"P", 1, 1, |page| line(page, 120.0, "From one page"));
                    // Before the element it belongs to, which is on the next page.
                    assert!(page.link_for(7, 10.0, 10.0, 60.0, 30.0, &site()));
                    page.tagged(b"P", |page| {
                        line(page, 100.0, "Of the");
                        page.tagged(b"Link", |page| {
                            line(page, 80.0, "coast");
                            let next = Target::Page {
                                index: 3,
                                view: DestKind::Fit,
                            };
                            assert!(page.link(10.0, 78.0, 60.0, 92.0, &next));
                        });
                    });
                    page.tagged_with(&Tag::new(b"box").namespace(book), |page| {
                        line(page, 60.0, "In a box");
                    });
                });
                builder.add_page(SIZE.0, SIZE.1, |page| {
                    page.tagged_keyed(b"P", 1, 1, |page| line(page, 140.0, "to the next."));
                    page.tagged_keyed(b"Link", 7, 2, |page| line(page, 120.0, "A link"));
                    assert!(page.link(150.0, 0.0, 160.0, 10.0, &site()), "in no element");
                });
            },
            move |builder| {
                builder.add_page(SIZE.0, SIZE.1, |page| line(page, 80.0, "Not tagged"));
                builder.add_page(SIZE.0, SIZE.1, |page| {
                    assert!(page.link_for(7, 10.0, 118.0, 60.0, 132.0, &site()));
                    assert!(page.link_for(99, 0.0, 0.0, 5.0, 5.0, &site()), "no element");
                    page.tagged(b"Verse", |page| line(page, 140.0, "In verse"));
                    page.tagged(b"Table", |page| {
                        page.tagged(b"TR", |page| {
                            let mut header = TableAttributes::default();
                            header.scope = Some(TableScope::Column);
                            let header = Tag::new(b"TH").id(b"head").table(header);
                            page.tagged_with(&header, |page| line(page, 100.0, "Head"));
                        });
                        page.tagged(b"TR", |page| {
                            let mut cell = TableAttributes::default();
                            cell.headers = vec![b"head".to_vec()];
                            let cell = Tag::new(b"TD").table(cell);
                            page.tagged_with(&cell, |page| line(page, 80.0, "Cell"));
                        });
                    });
                    let source = NewAssociatedFile::new(
                        "figure.csv",
                        "text/csv",
                        FileRelationship::Data,
                        b"1,2\n".to_vec(),
                    );
                    let figure = Tag::new(b"Figure").alt("Two bars").associated_file(source);
                    page.tagged_with(&figure, |page| page.fill_rect(10.0, 40.0, 50.0, 20.0, 0.5));
                });
            },
        )
    }
}

/// A tagged document whose elements are ended as soon as they are drawn: the rows of a table,
/// one of which is on two pages, with cells that name a header in a row that is gone, links
/// to rows that come and to one that never does, and a link that comes after its row was
/// ended; and paragraphs under a key that was ended, which are others.
fn ended() -> Made {
    fn line(page: &mut PageBuilder, x: f64, y: f64, text: &str) {
        page.text(b"F", 12.0, x, y, text);
    }
    /// A row under this key, on a page of the table's, with a link to the row after it.
    fn row(page: &mut PageBuilder, number: u64, y: f64) {
        page.tagged_keyed(b"TR", 100 * number, number, |page| {
            let mut head = TableAttributes::default();
            head.scope = Some(TableScope::Row);
            let id = format!("row-{number}").into_bytes();
            let head = Tag::new(b"TH")
                .id(&id)
                .table(head)
                .keyed(100 * number + 1, 0);
            page.tagged_with(&head, |page| line(page, 10.0, y, &number.to_string()));
            let mut cell = TableAttributes::default();
            cell.headers = vec![format!("row-{}", number.saturating_sub(1).max(1)).into_bytes()];
            let cell = Tag::new(b"TD").table(cell).keyed(100 * number + 2, 1);
            page.tagged_with(&cell, |page| {
                let key = 100 * number + 3;
                let link = Tag::new(b"Link").unlinked(b"Span").keyed(key, 0);
                page.tagged_with(&link, |page| line(page, 60.0, y, "next"));
                let next = Target::Named(format!("row {}", number + 1).into_bytes());
                assert!(page.link_for(key, 60.0, y - 2.0, 90.0, y + 10.0, &next));
            });
        });
    }
    fn pages(builder: &mut DocumentBuilder, numbers: Range<u64>) {
        for number in numbers {
            let on = u32::try_from(number).expect("a page");
            let name = format!("row {number}").into_bytes();
            assert!(builder.add_named_destination(&name, on, DestKind::Fit));
            builder.add_page(SIZE.0, SIZE.1, |page| {
                page.tagged_keyed(b"P", 7, number, |page| {
                    line(page, 10.0, 140.0, &format!("Page {number}"));
                });
                page.tagged_keyed(b"Table", 1, 1_000, |page| {
                    page.tagged_keyed(b"TBody", 2, 0, |page| {
                        // The end of the row that the last page began.
                        if number > 0 {
                            page.tagged_keyed(b"TR", 100 * number, number, |page| {
                                let cell = Tag::new(b"TD").keyed(100 * number + 4, 2);
                                page.tagged_with(&cell, |page| line(page, 120.0, 100.0, "its end"));
                            });
                        }
                        row(page, number + 1, 80.0);
                    });
                });
                if number > 1 {
                    let site = Target::Uri("https://example.org/".into());
                    let gone = 100 * (number - 1) + 3;
                    assert!(page.link_for(gone, 150.0, 0.0, 160.0, 10.0, &site));
                }
            });
            builder.end_elements(7..=7);
            if number > 0 {
                builder.end_elements(100 * number..=100 * number + 99);
            }
        }
    }
    Made {
        is_alike: false,
        ..Made::new(
            "a tagged document whose elements end",
            |builder| {
                builder.set_language("en");
                assert!(builder.add_base_font(b"F", b"Helvetica"));
                pages(builder, 0..4);
            },
            |builder| pages(builder, 4..9),
        )
    }
}

/// A document that claims to be PDF/A, with what that asks for.
fn archival() -> Made {
    fn page(builder: &mut DocumentBuilder, text: &str) {
        builder.add_page(SIZE.0, SIZE.1, |page| {
            assert!(page.set_fill_rgb(0.0, 0.2, 0.4));
            page.text(b"F", 12.0, 10.0, 80.0, text);
        });
    }
    Made {
        start: || {
            DocumentBuilder::archival(ArchivalProfile {
                part: ArchivalPart::Two,
                level: Some(ArchivalLevel::U),
                destination_profile: srgb_like(),
                destination_space: DeviceSpace::Rgb,
                output_condition: "Custom".to_owned(),
                language: Some("en".to_owned()),
            })
        },
        ..Made::new(
            "a document to be kept",
            |builder| {
                let covers: String = (' '..='~').collect();
                let face = Face::new("Kept", &covers).build();
                assert!(builder.add_embedded_font(b"F", b"Kept", &face));
                assert!(builder.set_info(b"Title", "To be kept"));
                page(builder, "Kept");
            },
            |builder| page(builder, "for good"),
        )
    }
}

/// Pages of another document, placed: each with an annotation, and the first two drawing an
/// image they share, whose filters are objects of their own, and one of their own that names
/// a filter of encryption, in an object that both of those have. The table that names a
/// page's images is an object too, to which the annotation's form is added, and the third
/// page has the first's.
fn placed() -> Made {
    let samples: Vec<u8> = (0..64).map(|sample| sample * 4).collect();
    let coded = tinker_pdf_filters::zlib_compress(&samples);
    let image = |filter: &str, data: &[u8]| {
        let entries = format!(
            "/Type /XObject /Subtype /Image /Width 8 /Height 8 /ColorSpace /DeviceGray \
             /BitsPerComponent 8 {filter}"
        );
        raw_stream(&entries, data)
    };
    let page = |contents: u32, images: u32| {
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents {contents} 0 R \
             /Resources << /XObject {images} 0 R >> /Annots [13 0 R] >>"
        )
        .into_bytes()
    };
    let clear = |samples: &[u8]| image("/Filter 14 0 R /DecodeParms 15 0 R", samples);
    let reversed: Vec<u8> = samples.iter().rev().copied().collect();
    let digits = tinker_pdf_filters::ascii_hex_encode(&coded);
    let plain = |text: &str| text.as_bytes().to_vec();
    let source = raw_pdf(&[
        plain("<< /Type /Catalog /Pages 2 0 R >>"),
        plain("<< /Type /Pages /Kids [3 0 R 4 0 R 19 0 R] /Count 3 >>"),
        page(5, 17),
        page(6, 18),
        raw_stream(
            "",
            b"q 40 0 0 40 10 10 cm /Coded Do Q q 40 0 0 40 60 10 cm /Clear Do Q",
        ),
        raw_stream(
            "",
            b"q 40 0 0 40 60 10 cm /Coded Do Q q 40 0 0 40 110 10 cm /Clear Do Q",
        ),
        image("/Filter 8 0 R /DecodeParms 9 0 R", &digits),
        plain("[/ASCIIHexDecode /FlateDecode]"),
        plain("[null 10 0 R]"),
        plain("<< /Predictor 1 >>"),
        clear(&samples),
        clear(&reversed),
        plain("<< /Type /Annot /Subtype /Square /Rect [150 60 190 90] /F 4 /AP << /N 16 0 R >> >>"),
        plain("[/Crypt]"),
        plain("[<< /Type /CryptFilterDecodeParms /Name /Identity >>]"),
        raw_stream(
            "/Type /XObject /Subtype /Form /BBox [0 0 40 30]",
            b"1 0 0 rg 0 0 40 30 re f",
        ),
        plain("<< /Coded 7 0 R /Clear 11 0 R >>"),
        plain("<< /Coded 7 0 R /Clear 12 0 R >>"),
        page(20, 17),
        raw_stream("", b"q 40 0 0 40 110 10 cm /Coded Do Q"),
    ]);
    let source = Document::open(source).expect("it opens");
    let place = Rc::new(move |builder: &mut DocumentBuilder, index: u32| {
        let artwork = Artwork::page(&source, index).expect("a page of it");
        assert!(artwork.add_to(builder, b"Placed"));
        builder.add_page(SIZE.0, SIZE.1, |page| {
            page.image(b"Placed", 10.0, 30.0, 200.0, 100.0)
        });
    });
    let then = Rc::clone(&place);
    Made::new(
        "pages of another document",
        move |builder| place(builder, 0),
        move |builder| {
            [1, 2, 0].into_iter().for_each(|index| then(builder, index));
        },
    )
}

/// More pages than a node of the page tree has kids, each with a link back and one forth,
/// and one whose links lead nowhere.
fn many() -> Made {
    const PAGES: u32 = 100;
    fn pages(builder: &mut DocumentBuilder, numbers: Range<u32>) {
        for number in numbers {
            builder.add_page(60.0, 40.0, |page| {
                page.text(b"F", 12.0, 10.0, 20.0, &number.to_string());
                for (index, x) in [(number.saturating_sub(1), 0.0), (number + 1, 30.0)] {
                    let index = index.min(PAGES - 1);
                    let view = DestKind::Fit;
                    assert!(page.link(x, 0.0, x + 30.0, 10.0, &Target::Page { index, view }));
                }
            });
        }
    }
    Made {
        is_alike: false,
        ..Made::new(
            "more pages than a node takes",
            |builder| {
                assert!(builder.add_base_font(b"F", b"Helvetica"));
                pages(builder, 0..40);
            },
            |builder| {
                pages(builder, 40..PAGES);
                builder.add_page(60.0, 40.0, |page| {
                    let never = Target::Named(b"never".to_vec());
                    assert!(page.link(0.0, 0.0, 30.0, 10.0, &never));
                    assert!(page.link(30.0, 0.0, 60.0, 10.0, &never));
                });
            },
        )
    }
}

/// Every element of `document`'s structure: how deep it is, what it says of itself, and its
/// kids, where an annotation is the place it has on its page.
fn structure(document: &Document) -> Vec<String> {
    let mut places = HashMap::new();
    for page in 0..document.page_count() {
        let links = document.page(page).expect("a page").links();
        for (at, link) in links.iter().enumerate() {
            places.insert(link.reference, (page, at));
        }
    }
    fn walk(
        element: &StructElement,
        depth: usize,
        place: &dyn Fn(ObjRef) -> String,
        out: &mut Vec<String>,
    ) {
        let files = element.associated_files.iter();
        let files: Vec<_> = files.map(|file| (&file.filename, file.size)).collect();
        let kids = element.kids.iter().map(|kid| match kid {
            StructKid::Element(_) => "element".to_owned(),
            StructKid::Content { page, mcid, .. } => format!("{mcid} of {page:?}"),
            StructKid::Object(object) => place(*object),
        });
        let kids: Vec<String> = kids.collect();
        out.push(format!(
            "{depth} {} {} {:?} {:?} {:?} {:?} {files:?} {kids:?}",
            element.raw_type,
            element.standard_type,
            element.namespace,
            element.title,
            element.alt,
            element.id,
        ));
        for kid in &element.kids {
            if let StructKid::Element(kid) = kid {
                walk(kid, depth + 1, place, out);
            }
        }
    }
    let place = |object: ObjRef| format!("{:?}", places.get(&Some(object)));
    let mut out = Vec::new();
    let Some(tree) = document.structure() else {
        return out;
    };
    assert!(tree.warnings.is_empty(), "{:?}", tree.warnings);
    for kid in &tree.kids {
        if let StructKid::Element(element) = kid {
            walk(element, 0, &place, &mut out);
        }
    }
    out.push(format!("{:?}", tree.namespaces));
    out
}

/// What page `index` says: its text, in the order it is read and in that of its structure,
/// and where its links lead.
fn said(document: &Document, index: u32) -> Vec<String> {
    let page = document.page(index).expect("a page");
    let mut out = vec![page.text().plain_text()];
    out.extend(page.structured_text().map(|text| text.plain_text()));
    for link in page.links() {
        let to = match link.target {
            Some(Action::GoTo(Destination::Explicit {
                page_index, kind, ..
            })) => format!("{page_index:?} {kind:?}"),
            target => format!("{target:?}"),
        };
        out.push(format!("{:?} {to}", link.rect));
    }
    out
}

/// Holds `streamed` to be what `whole` is.
#[track_caller]
fn is_the_same(what: &str, streamed: &Document, whole: &Document, is_alike: bool) {
    assert_eq!(streamed.page_count(), whole.page_count(), "{what}");
    for index in 0..whole.page_count() {
        let drawn = |document: &Document| {
            let page = document.page(index).expect("a page");
            page.render(&RenderOptions::default())
        };
        same_picture(
            drawn(streamed),
            drawn(whole),
            &format!("{what}, page {index}"),
        );
        assert_eq!(said(streamed, index), said(whole, index), "{what}, {index}");
    }
    assert_eq!(structure(streamed), structure(whole), "{what}");
    let metadata = |document: &Document| format!("{:?}", document.metadata());
    assert_eq!(metadata(streamed), metadata(whole), "{what}");
    let layers = |document: &Document| {
        let layers = document.layers().into_iter();
        layers
            .map(|layer| format!("{:?} {}", layer.name, layer.visible))
            .collect::<Vec<_>>()
    };
    assert_eq!(layers(streamed), layers(whole), "{what}");
    if is_alike {
        let catalog = |document: &Document| {
            let catalog = document.cos().trailer().get_ref(tinker_pdf::Name::ROOT);
            Object::Ref(catalog.expect("a catalog"))
        };
        let (ours, theirs) = (catalog(streamed), catalog(whole));
        let difference = streamed.cos().difference(&ours, whole.cos(), &theirs);
        assert_eq!(difference, None, "{what}");
    }
}

fn plain() -> WriteOptions {
    WriteOptions::default()
}

/// **Streamed documents match**: every document here, built into a sink from its start and
/// from its middle, validates strictly and renders, reads and is put together as the one that
/// is built whole.
#[test]
fn streamed_documents_match() {
    let documents = [
        fonts(),
        images(),
        links(),
        belongings(),
        shared(),
        tagged(),
        ended(),
        archival(),
        placed(),
        many(),
    ];
    for made in &documents {
        let [first, then] = &made.calls;
        let mut builder = (made.start)();
        first(&mut builder);
        then(&mut builder);
        let is_archival = builder.profile().is_some();
        assert_eq!(builder.archival_refusal(), None, "{}", made.what);
        let what = format!("{}, whole", made.what);
        let whole = expecting(&what, builder.finish(), made.says);

        let what = format!("{}, from its start", made.what);
        let builder = (made.start)().stream_to(Vec::new(), &plain());
        let mut builder = builder.expect("nothing is refused");
        first(&mut builder);
        then(&mut builder);
        assert_eq!(builder.archival_refusal(), None, "{what}");
        let streamed = builder.finish().expect("a vector takes it");

        // The same file, taken as it is written.
        let mut builder = (made.start)();
        assert_eq!(builder.stream_by_parts(&plain()), Ok(()));
        first(&mut builder);
        let mut taken = builder.take_written();
        assert!(
            builder.take_written().is_empty(),
            "{what}: it is taken once"
        );
        then(&mut builder);
        taken.extend(builder.take_written());
        taken.extend(builder.finish());
        assert!(taken == streamed, "{what}, by parts: another file");

        let streamed = expecting(&what, streamed, made.says);
        is_the_same(&what, &streamed, &whole, made.is_alike);

        // PDF/A is not encrypted (ISO 19005-2, 6.1.3).
        let encryption = (!is_archival).then(|| Encryption {
            user_password: PASSWORD.into(),
            owner_password: "whose it is".into(),
            permissions: -4,
            entropy: std::array::from_fn(|at| at as u8),
        });
        let what = format!("{}, from its middle", made.what);
        let options = WriteOptions {
            compress: true,
            parallelism: Parallelism::Threads(2),
            encryption,
            ..plain()
        };
        let mut builder = (made.start)();
        first(&mut builder);
        let builder = builder.stream_to(Vec::new(), &options);
        let mut builder = builder.expect("nothing is refused");
        then(&mut builder);
        let bytes = builder.finish().expect("a vector takes it");
        let handed = match is_archival {
            true => Handed::from(bytes),
            false => Handed::from(Locked {
                bytes,
                key: Key::Password(PASSWORD),
            }),
        };
        let streamed = expecting(&what, handed, made.says);
        is_the_same(&what, &streamed, &whole, made.is_alike);
    }
}

/// What takes a document that is all there is refused with the reason, before anything of it
/// is written.
#[test]
fn a_document_is_not_streamed_by_what_takes_all_of_it() {
    let options = WriteOptions {
        linearize: true,
        ..plain()
    };
    assert_eq!(SinkRefusal::of(&options), Some(SinkRefusal::Linearized));
    let refused = DocumentBuilder::new().stream_to(Vec::new(), &options);
    assert_eq!(refused.err(), Some(SinkRefusal::Linearized));

    // One whose caller takes the parts is as it was, and is streamed once.
    let mut builder = DocumentBuilder::new();
    builder.add_page(60.0, 60.0, |_| {});
    assert_eq!(
        builder.stream_by_parts(&options),
        Err(SinkRefusal::Linearized)
    );
    assert!(builder.take_written().is_empty());
    assert_eq!(builder.stream_by_parts(&plain()), Ok(()));
    let again = builder.stream_by_parts(&plain());
    assert_eq!(again, Err(SinkRefusal::Streamed));
    assert!(
        !builder.take_written().is_empty(),
        "the page that was there"
    );
    assert_eq!(SinkRefusal::of(&plain()), None);
}

/// A streamed builder is given to whatever takes a builder, and to another thread.
#[cfg(feature = "svg")]
#[test]
fn a_streamed_builder_is_a_builder() {
    fn is_sent<T: Send + Sync>(_: &T) {}
    let builder = DocumentBuilder::new().stream_to(Vec::new(), &plain());
    let mut builder: StreamedBuilder<Vec<u8>> = builder.expect("nothing is refused");
    is_sent(&builder);
    let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="40">
        <rect width="40" height="40" fill="#22c"/></svg>"##;
    let artwork = Artwork::svg(svg).expect("a picture");
    assert!(artwork.add_to(&mut builder, b"Art"));
    let written = std::thread::spawn(move || {
        builder.add_page(60.0, 60.0, |page| {
            page.image(b"Art", 10.0, 10.0, 40.0, 40.0)
        });
        assert_eq!(builder.error(), None);
        builder.finish_reporting()
    });
    let (file, whole) = written
        .join()
        .expect("it is built")
        .expect("a vector takes it");
    assert!(whole.is_empty(), "no font was embedded whole");
    let document = expecting("a picture, streamed", file, &[]);
    assert_eq!(document.page_count(), 1);
}
