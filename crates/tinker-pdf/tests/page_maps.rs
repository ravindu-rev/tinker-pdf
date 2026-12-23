//! Pages of one document laid on the pages of another (`tinker_pdf::overlay`):
//! which goes on which, where it stands there and under what, against pages that
//! draw both themselves.

mod pdfa_support;
mod render_support;
#[allow(clippy::duplicate_mod)]
mod written_support;

use render_support::{raw_pdf, raw_stream, same_picture};
use tinker_pdf::overlay::{Overlay, OverlayError, PageMap, Scale};
use tinker_pdf::page_ranges::{PageNumber, PageRanges};
use tinker_pdf::{
    ArchivalLevel, ArchivalPart, ArchivalProfile, ArchivalRefusal, Bitmap, DeviceSpace, Document,
    DocumentBuilder, DocumentEditor, Page, RenderOptions, StampPlacement, WriteOptions,
};
use written_support::{authored, rewritten};

/// How large the generated pages are, in points.
const SIZE: (f64, f64) = (200.0, 160.0);

/// What page `index` of the document that is laid on draws: a bar of its own,
/// which everything that is laid crosses, and its number.
fn ground(index: u32) -> String {
    let x = 10 + 25 * index;
    format!(
        "0.5 g {x} 20 15 120 re f 0 g BT /F 12 Tf 20 145 Td (Sheet {}) Tj ET\n",
        index + 1
    )
}

/// What page `index` of the one that is laid draws: a bar across, in a colour
/// and at a height of its own, and its number.
fn paper(index: u32) -> String {
    let y = 30 + 40 * index;
    let color = ["1 0 0", "0 0.5 0", "0 0 1"][index as usize % 3];
    format!(
        "{color} rg 5 {y} 190 12 re f BT /F 10 Tf 100 {} Td (Paper {}) Tj ET\n",
        y + 15,
        index + 1
    )
}

/// A document whose pages, of [`SIZE`], draw what `content` says of each.
fn document(pages: u32, content: impl Fn(u32) -> String) -> Vec<u8> {
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_base_font(b"F", b"Helvetica"));
    for index in 0..pages {
        builder.add_page(SIZE.0, SIZE.1, |page| page.raw(content(index).as_bytes()));
    }
    builder.finish()
}

fn open(bytes: &[u8]) -> Document {
    Document::open(bytes.to_vec()).expect("it opens")
}

fn list(text: &str) -> PageRanges {
    PageRanges::parse(text).expect("a list of pages")
}

/// A map by the text of its lists, an empty one of which is no list.
fn map(from: &str, to: &str, repeat: &str) -> PageMap {
    PageMap {
        from: list(from),
        to: list(to),
        repeat: (!repeat.is_empty()).then(|| list(repeat)),
    }
}

/// What `editor` saves of the document written as `input`, held to what a
/// rewrite may be.
#[track_caller]
fn saved(label: &str, input: &[u8], editor: &DocumentEditor) -> Document {
    let bytes = editor.save(&WriteOptions::default());
    let handed = written_support::Handed::from(bytes).with_copies(editor.copies());
    rewritten(label, input, handed)
}

/// The pictures of `page` at 72 and at 180 dots an inch.
fn pictures(page: &Page) -> [Bitmap; 2] {
    [1.0, 2.5].map(|scale| {
        page.render(&RenderOptions {
            scale,
            ..RenderOptions::default()
        })
    })
}

#[track_caller]
fn same_page(label: &str, page: &Page, wanted: &Page) {
    for (drawn, wanted) in pictures(page).into_iter().zip(pictures(wanted)) {
        same_picture(drawn, wanted, label);
    }
}

/// What the form the page at `index` names as `at` in its list draws: the
/// content of the page that form puts in its place.
fn laid(editor: &DocumentEditor, index: u32, at: usize) -> String {
    let forms = editor.page_forms(index);
    let (_, form) = forms.get(at).expect("a form");
    let view = editor.view().expect("it reads");
    let form = view.get(*form).expect("a form");
    let key = |key: &[u8]| view.intern(key);
    let resources = view.resolve_key(form.as_dict().expect("a form"), key(b"Resources"));
    let named = view.resolve_key(resources.as_dict().expect("a dictionary"), key(b"XObject"));
    let shown = named
        .as_dict()
        .expect("a dictionary")
        .get_ref(key(b"Shown"));
    let shown = view
        .stream_decoded(shown.expect("a page"))
        .expect("a stream");
    String::from_utf8_lossy(&shown).into_owned()
}

/// Each map puts the pages it says on the pages it says: every page, odd ones,
/// even ones, the last, some of them again and again, two on one, over what a
/// page draws and under it. The forms are there, in the order they are laid in,
/// and the page looks like one that draws both itself.
#[test]
fn maps_place_the_expected_pages() {
    let (sheets, papers) = (document(7, ground), document(3, paper));
    let source = open(&papers);
    let first = PageNumber::FromStart(1);
    let maps = [
        // As far as the pages go, one on each.
        (PageMap::default(), vec![(0, 0), (1, 1), (2, 2)]),
        // One on every page, and three of them in turn.
        (PageMap::every(first), (0..7).map(|to| (0, to)).collect()),
        (
            PageMap::cycling(PageRanges::default()),
            (0..7).map(|to| (to % 3, to)).collect(),
        ),
        // A first page, and another for all the others.
        (
            map("1", "1-last", "2"),
            vec![(0, 0), (1, 1), (1, 2), (1, 3), (1, 4), (1, 5), (1, 6)],
        ),
        // The odd pages, the even ones and the last.
        (
            map("last", "odd", "last"),
            vec![(2, 0), (2, 2), (2, 4), (2, 6)],
        ),
        (map("1-2", "even", "3"), vec![(0, 1), (1, 3), (2, 5)]),
        (map("1-3", "last", ""), vec![(0, 6)]),
        // In the order the lists have them, and two on one page.
        (map("3,1", "2,1", ""), vec![(2, 1), (0, 0)]),
        (map("1,2", "4,4", ""), vec![(0, 3), (1, 3)]),
        (
            map("even", "not 1-3", "3,1"),
            vec![(1, 3), (2, 4), (0, 5), (2, 6)],
        ),
    ];
    for (map, pairs) in maps {
        assert_eq!(map.pairs(3, 7), pairs, "{map:?}");
        for placement in [StampPlacement::Over, StampPlacement::Under] {
            let label = format!("{} on {} {placement:?}", map.from, map.to);
            let overlay = match placement {
                StampPlacement::Over => Overlay::over(map.clone()),
                StampPlacement::Under => Overlay::under(map.clone()),
            };
            let mut editor = open(&sheets).editor();
            let changed = overlay.lay(&mut editor, &source);
            let on = |place: u32| {
                let on = pairs.iter().filter(move |(_, to)| *to == place);
                on.map(|(from, _)| *from).collect::<Vec<u32>>()
            };
            let places: Vec<u32> = (0..7).filter(|place| !on(*place).is_empty()).collect();
            assert_eq!(changed.expect("pages"), places, "{label}");
            for place in 0..7 {
                let forms = editor.page_forms(place).len();
                assert_eq!(forms, on(place).len(), "{label}: page {place}");
                for (at, from) in on(place).into_iter().enumerate() {
                    let content = laid(&editor, place, at);
                    assert!(
                        content.contains(paper(from).trim_end()),
                        "{label}: {content}"
                    );
                }
            }

            // The first of two is the nearer to what the page draws.
            let twin = document(7, |place| {
                let papers = on(place).into_iter();
                let papers = papers.map(|from| format!("q {} Q\n", paper(from)));
                let sheet = format!("q {} Q\n", ground(place));
                match placement {
                    StampPlacement::Over => sheet + &papers.collect::<String>(),
                    StampPlacement::Under => papers.rev().collect::<String>() + &sheet,
                }
            });
            let twin = authored("a twin of an overlay", twin);
            let after = saved(&label, &sheets, &editor);
            for place in 0..7 {
                let pages = [&after, &twin].map(|document| document.page(place));
                let [page, wanted] = pages.map(|page| page.expect("a page"));
                same_page(&format!("{label}: page {place}"), &page, &wanted);
                let texts = [page.text(), wanted.text()].map(|text| text.plain_text());
                assert_eq!(texts[0], texts[1], "{label}: page {place}");
            }
        }
    }
}

/// A page that is turned, cropped, of a unit of its own and annotated is laid
/// as it is shown, and stands where it is to stand on a page as that is shown:
/// both turned another way, and the one that is laid on of another unit.
#[test]
fn a_page_is_laid_as_it_is_shown() {
    // 40 by 30 units of two points, shown a quarter turned: 60 by 80 points.
    let page = |rotate: u16, unit: f64, crop: &str, content: &str, annotations: &str| {
        raw_pdf(&[
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /CropBox [{crop}] \
                 /Rotate {rotate} /UserUnit {unit} /Contents 4 0 R {annotations} \
                 /Resources << >> >>"
            )
            .into_bytes(),
            raw_stream("", content.as_bytes()),
            b"<< /Type /Annot /Subtype /Stamp /F 4 /Rect [30 20 40 30] \
              /AP << /N 6 0 R >> >>"
                .to_vec(),
            raw_stream(
                "/Type /XObject /Subtype /Form /BBox [0 0 10 10]",
                b"0 0 1 rg 0 0 10 5 re f",
            ),
        ])
    };
    // What it draws beyond its crop box, red, is not seen.
    let laid = page(
        90,
        2.0,
        "10 10 50 40",
        "1 0 0 rg 0 0 300 300 re f 1 g 10 10 40 30 re f 0 0.5 0 rg 10 10 10 5 re f",
        "/Annots [5 0 R]",
    );
    let on = page(270, 0.5, "20 40 260 200", "0.8 g 20 40 20 160 re f", "");
    let source = open(&laid);
    let shown = source.page(0).expect("a page");
    assert_eq!(shown.size(), (60.0, 80.0));
    let target = open(&on);
    assert_eq!(target.page(0).expect("a page").size(), (80.0, 120.0));

    // Half as large, its lower right corner 10 points in and 20 up from the
    // page's: from 40 to 70 across and from 20 to 60 up.
    let overlay = Overlay {
        scale: Scale::Times(0.5),
        at: [1.0, 0.0],
        offset: [-10.0, 20.0],
        ..Overlay::over(PageMap::default())
    };
    let mut editor = target.editor();
    assert_eq!(overlay.lay(&mut editor, &source).expect("a page"), [0]);
    let after = saved("a page as it is shown", &on, &editor);

    // The same by hand, on an upright page as large. The laid page's own space
    // turned clockwise and half of twice as large: its x goes down and its y to
    // the right, from the corner at 40 across and 60 up.
    let mut builder = DocumentBuilder::new();
    builder.add_page(80.0, 120.0, |page| {
        // The left 20 units of its crop box, of half a point each: turned by 270
        // degrees they are at the foot of it.
        page.raw(b"0.8 g 0 0 80 10 re f\n");
        page.raw(
            b"q 0 -1 1 0 40 60 cm 0 0 40 30 re W n 1 g 0 0 40 30 re f \
              0 0.5 0 rg 0 0 10 5 re f 0 0 1 rg 20 10 10 5 re f Q\n",
        );
    });
    let twin = authored("a page laid by hand", builder.finish());
    let pages = [&after, &twin].map(|document| document.page(0).expect("a page"));
    same_page("a page as it is shown", &pages[0], &pages[1]);
}

/// How large a page is laid, and where: as large as fits, so many times as
/// large, or as large as covers the page, at the part of it that is asked for.
#[test]
fn a_page_stands_where_it_is_put() {
    // 100 by 40 points, of one colour.
    let mut builder = DocumentBuilder::new();
    builder.add_page(100.0, 40.0, |page| page.raw(b"0 0 1 rg 0 0 100 40 re f\n"));
    let source = open(&builder.finish());
    let sheet = document(1, |_| String::new());
    let over = Overlay::over(PageMap::default());
    for (overlay, [x, y, width, height]) in [
        // 200 by 160: twice as large fits, in the middle.
        (over.clone(), [0.0, 40.0, 200.0, 80.0]),
        (
            Overlay {
                scale: Scale::Within(0.5),
                at: [0.0, 1.0],
                ..over.clone()
            },
            [0.0, 120.0, 100.0, 40.0],
        ),
        (
            Overlay {
                scale: Scale::Times(1.0),
                at: [1.0, 0.0],
                offset: [-20.0, 10.0],
                ..over.clone()
            },
            [80.0, 10.0, 100.0, 40.0],
        ),
        // Four times as large, 400 by 160, its left part on the page.
        (
            Overlay {
                scale: Scale::Cover,
                at: [0.0, 0.0],
                offset: [100.0, 0.0],
                ..over
            },
            [100.0, 0.0, 400.0, 160.0],
        ),
    ] {
        let mut editor = open(&sheet).editor();
        assert_eq!(overlay.lay(&mut editor, &source).expect("a page"), [0]);
        let label = format!("{:?} at {:?}", overlay.scale, overlay.at);
        let after = saved(&label, &sheet, &editor);
        let twin = document(1, |_| format!("0 0 1 rg {x} {y} {width} {height} re f\n"));
        let twin = authored("a page laid somewhere", twin);
        let pages = [&after, &twin].map(|document| document.page(0).expect("a page"));
        same_page(&label, &pages[0], &pages[1]);
    }
}

/// What a page draws is written once, on however many pages it is laid, and
/// the form that puts it in its place once for all the pages that are alike.
#[test]
fn what_is_laid_is_written_once() {
    let (sheets, papers) = (document(7, ground), document(3, paper));
    let mut editor = open(&sheets).editor();
    let overlay = Overlay::under(PageMap::every(PageNumber::FromEnd(1)));
    assert_eq!(
        overlay
            .lay(&mut editor, &open(&papers))
            .expect("pages")
            .len(),
        7
    );
    let forms: Vec<_> = (0..7).flat_map(|page| editor.page_forms(page)).collect();
    assert_eq!(forms.len(), 7);
    assert!(forms.iter().all(|(_, form)| *form == forms[0].1));
    let bytes = saved("one page on seven", &sheets, &editor);
    let editor = bytes.editor();
    let written = String::from_utf8_lossy(&editor.save(&WriteOptions::default())).into_owned();
    assert_eq!(written.matches(paper(2).trim_end()).count(), 1);
}

/// In a document that marks its content what is laid on a page is an artifact,
/// and what its text is read from is what the document says.
#[test]
fn what_is_laid_on_a_tagged_page_is_an_artifact() {
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_base_font(b"F", b"Helvetica"));
    builder.add_page(SIZE.0, SIZE.1, |page| {
        page.tagged(b"P", |page| page.text(b"F", 12.0, 20.0, 145.0, "Said"));
    });
    let sheet = builder.finish();
    let mut editor = open(&sheet).editor();
    let overlay = Overlay::over(PageMap::every(PageNumber::FromStart(1)));
    assert!(overlay.lay(&mut editor, &open(&document(1, paper))).is_ok());
    let after = saved("an overlay on a tagged page", &sheet, &editor);
    let page = after.page(0).expect("a page");
    assert_eq!(page.text().plain_text().trim(), "Said");
}

/// What cannot be laid is refused with what is wrong, and nothing is changed: a
/// list of pages one of the documents does not have, a setting no page can be
/// drawn with, and what an archival document may not have.
#[test]
fn what_cannot_be_laid_changes_nothing() {
    let (sheets, papers) = (document(2, ground), document(1, paper));
    let source = open(&papers);
    let over = Overlay::over(PageMap::default());
    let refused = |overlay: &Overlay, on: &Document| {
        let mut editor = on.editor();
        let error = overlay.lay(&mut editor, &source).expect_err("nothing");
        assert!(!editor.is_dirty(), "{error}");
        error.to_string()
    };
    let on = open(&sheets);
    for (map, says) in [
        (map("2", "1-last", ""), "`from`"),
        (map("1", "3", ""), "`to`"),
        (map("1", "1-last", "2-3"), "`repeat`"),
    ] {
        let error = refused(&Overlay::over(map), &on);
        assert!(error.contains(says), "{error}");
    }
    for (overlay, says) in [
        (
            Overlay {
                scale: Scale::Times(0.0),
                ..over.clone()
            },
            "scale",
        ),
        (
            Overlay {
                at: [0.0, 1.5],
                ..over.clone()
            },
            "place",
        ),
        (
            Overlay {
                offset: [f64::NAN, 0.0],
                ..over.clone()
            },
            "offset",
        ),
    ] {
        let error = refused(&overlay, &on);
        assert_eq!(error, format!("a page cannot be laid with this {says}"));
    }

    // A document that claims to be PDF/A has every face in it that it is set in,
    // and what the page draws is set in one its reader is to have.
    let mut builder = DocumentBuilder::archival(ArchivalProfile {
        part: ArchivalPart::Two,
        level: Some(ArchivalLevel::B),
        destination_profile: pdfa_support::srgb_like(),
        destination_space: DeviceSpace::Rgb,
        output_condition: "Custom".to_owned(),
        language: None,
    });
    builder.add_page(SIZE.0, SIZE.1, |page| {
        page.fill_rect(9.0, 9.0, 9.0, 9.0, 0.5)
    });
    let archival = builder.finish_archival().expect("nothing is refused");
    let on = authored("an archival page", archival.clone());
    let mut editor = on.editor();
    match over.lay(&mut editor, &source) {
        Err(OverlayError::Refused(refusals)) => {
            let font = |refusal: &ArchivalRefusal| {
                matches!(refusal, ArchivalRefusal::UnembeddedFont { .. })
            };
            assert!(refusals.iter().any(font), "{refusals:?}");
        }
        other => panic!("{other:?}"),
    }
    assert!(!editor.is_dirty());
    // One that draws nothing of the kind is laid, and the claim holds.
    let mut builder = DocumentBuilder::new();
    builder.add_page(50.0, 40.0, |page| page.raw(b"0 0 1 rg 5 5 40 30 re f\n"));
    let source = open(&builder.finish());
    assert_eq!(over.lay(&mut editor, &source).expect("a page"), [0]);
    let after = saved("an archival page laid on", &archival, &editor);
    let verdict = after.validate_pdfa();
    assert!(verdict.findings.is_empty(), "{:?}", verdict.findings);
}

/// **With its layer hidden a page is what it was before anything was laid on it,
/// and with it shown what it is with the same laid in no layer**, over what it
/// draws and under it, by the state the document has the layer in and by the one
/// a render asks for. It is one layer for all the pages, which says what of them
/// it is.
#[test]
fn overlays_in_a_layer_toggle() {
    let (sheets, papers) = (document(3, ground), document(2, paper));
    let (before, source) = (open(&sheets), open(&papers));
    for (placement, element) in [(StampPlacement::Over, "FG"), (StampPlacement::Under, "BG")] {
        let label = format!("{placement:?}");
        let lay = |layer: Option<&str>| {
            let overlay = Overlay {
                placement,
                scale: Scale::Times(0.75),
                at: [0.0, 1.0],
                offset: [12.0, -8.0],
                layer: layer.map(str::to_owned),
                ..Overlay::over(PageMap::cycling(PageRanges::default()))
            };
            let mut editor = before.editor();
            assert_eq!(overlay.lay(&mut editor, &source).expect("pages"), [0, 1, 2]);
            saved(&label, &sheets, &editor)
        };
        let (plain, layered) = (lay(None), lay(Some("Paper")));
        assert!(plain.layers().is_empty(), "{label}");
        let layers = layered.layers();
        let [layer] = layers.as_slice() else {
            panic!("{label}: {layers:?}");
        };
        assert_eq!((layer.name.as_str(), layer.visible), ("Paper", true));
        let cos = layered.cos();
        let mut entry = cos.get(layer.reference).expect("a layer").as_ref().clone();
        for key in ["Usage", "PageElement", "Subtype"] {
            let within = entry.as_dict().expect("a dictionary");
            entry = cos
                .resolve_key(within, cos.intern(key.as_bytes()))
                .as_ref()
                .clone();
        }
        let said = entry.as_name().and_then(|name| cos.name_bytes(name));
        assert_eq!(said.as_deref(), Some(element.as_bytes()), "{label}");

        let mut editor = layered.editor();
        assert!(editor.set_layer_visible(layer.reference, false));
        let bytes = layered.cos().bytes();
        let hidden = saved(&format!("{label}, hidden"), bytes, &editor);
        for index in 0..3 {
            let page = |of: &Document| of.page(index).expect("a page");
            let label = format!("{label}, page {index}");
            same_page(&label, &page(&layered), &page(&plain));
            same_page(&format!("{label}, hidden"), &page(&hidden), &page(&before));
            for (document, visible, wanted) in [(&layered, false, &before), (&hidden, true, &plain)]
            {
                let mut options = RenderOptions::default();
                options.layers.overrides.push((layer.reference, visible));
                same_picture(
                    page(document).render(&options),
                    page(wanted).render(&RenderOptions::default()),
                    &format!("{label}, asked for: {visible}"),
                );
            }
        }
    }
}
