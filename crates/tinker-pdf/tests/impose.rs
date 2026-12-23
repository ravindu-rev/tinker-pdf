//! Pages laid out on sheets (`tinker_pdf::impose`): where each layout puts
//! them, against what the sizes of the paper and of the pages come to, and what
//! the sheets then look like, against pages that draw the same.

mod render_support;
#[allow(clippy::duplicate_mod)]
mod written_support;

use render_support::same_picture;
use tinker_pdf::geometry::{Insets, PaperSize};
use tinker_pdf::impose::{
    impose, Booklet, Grid, ImposeError, Mark, Order, PlacedPage, Poster, PosterSize, Scale, Sheet,
    Tiles,
};
use tinker_pdf::{
    Bitmap, Document, DocumentBuilder, DocumentEditor, Object, Page, PdfString, Rect,
    RenderOptions, SaveRefusal, WriteOptions,
};
use written_support::authored;

/// A page higher than it is wide, and one that is wider.
const STANDING: [f64; 2] = [160.0, 200.0];
const LYING: [f64; 2] = [200.0, 160.0];

/// What page `index` of a document of pages of this size draws: a frame inside
/// its edges, a bar as far up as it is far on, and its number.
fn content(index: u32, [width, height]: [f64; 2]) -> String {
    let color = ["1 0 0", "0 0.5 0", "0 0 1", "0.5 0 0.5"][index as usize % 4];
    let (w, h) = (width - 10.0, height - 10.0);
    format!(
        "{color} RG 2 w 5 5 {w} {h} re S {color} rg 10 {} 30 5 re f \
         0 g BT /F 20 Tf 50 {} Td (Page {}) Tj ET\n",
        10 + 6 * index,
        height / 2.0,
        index + 1
    )
}

/// A document whose pages are of these sizes.
fn document(sizes: &[[f64; 2]]) -> Vec<u8> {
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_base_font(b"F", b"Helvetica"));
    for (index, size) in (0..).zip(sizes) {
        builder.add_page(size[0], size[1], |page| {
            page.raw(content(index, *size).as_bytes());
        });
    }
    let bytes = builder.finish();
    authored("pages to be laid out", bytes.clone());
    bytes
}

fn open(bytes: &[u8]) -> Document {
    Document::open(bytes.to_vec()).expect("it opens")
}

fn every_page(document: &Document) -> Vec<u32> {
    (0..document.page_count()).collect()
}

fn paper(width: f64, height: f64) -> PaperSize {
    PaperSize { width, height }
}

fn rect([x0, y0, x1, y1]: [f64; 4]) -> Rect {
    Rect { x0, y0, x1, y1 }
}

/// The pages of `sheet` and the matrices they stand by.
fn placed(sheet: &Sheet) -> Vec<(u32, [f64; 6])> {
    let pages = sheet.pages.iter();
    pages.map(|placed| (placed.page, placed.matrix)).collect()
}

/// Holds the matrices to what the test worked out, to a billionth of a point.
#[track_caller]
fn same_places(label: &str, sheet: &Sheet, wanted: &[(u32, [f64; 6])]) {
    let placed = placed(sheet);
    let pages = |of: &[(u32, [f64; 6])]| of.iter().map(|(page, _)| *page).collect::<Vec<u32>>();
    assert_eq!(pages(&placed), pages(wanted), "{label}");
    for ((page, is), (_, wanted)) in placed.iter().zip(wanted) {
        let near = is
            .iter()
            .zip(wanted)
            .all(|(is, wanted)| (is - wanted).abs() < 1e-9);
        assert!(near, "{label}, page {page}: {is:?}, not {wanted:?}");
    }
}

/// Where each layout puts pages, worked out from the size of the paper and the
/// sizes of the pages.
#[test]
fn placement_matrices_are_recomputed() {
    n_up_and_booklets();
    grids_of_pages_as_large_as_they_are();
    tiles_and_posters();
}

/// How many are side by side and one above the other for each number of pages
/// on a side, and whether the paper lies: for pages that stand, and the other
/// way about for ones that lie.
const N_UP: [(u32, [u32; 2], bool); 7] = [
    (1, [1, 1], false),
    (2, [2, 1], true),
    (4, [2, 2], false),
    (6, [3, 2], true),
    (8, [4, 2], true),
    (9, [3, 3], false),
    (16, [4, 4], false),
];

fn n_up_and_booklets() {
    let (a4, margins) = (
        PaperSize::A4,
        Insets {
            left: 20.0,
            bottom: 30.0,
            right: 25.0,
            top: 40.0,
        },
    );
    let gaps = [6.0, 9.0];
    for size in [STANDING, LYING] {
        let source = open(&document(&[size; 20]));
        let pages = every_page(&source);
        for (count, many, lies) in N_UP {
            // What stands for what lies: columns for rows, on paper turned.
            let (many, lies) = match size == STANDING {
                true => (many, lies),
                false => ([many[1], many[0]], !lies),
            };
            let on = if lies { a4.turned() } else { a4 };
            for (order, right_to_left) in [
                (Order::Rows, false),
                (Order::Rows, true),
                (Order::Columns, false),
                (Order::Columns, true),
            ] {
                let label = format!("{count} of {size:?}, {order:?}, {right_to_left}");
                let grid = Grid {
                    order,
                    right_to_left,
                    margins,
                    gaps,
                    ..Grid::n_up(count, a4)
                };
                let sheets = grid.sheets(&source, &pages).expect("sheets");
                assert_eq!(sheets.len(), 20_usize.div_ceil(count as usize), "{label}");
                let cell = [
                    (on.width - 45.0 - 6.0 * f64::from(many[0] - 1)) / f64::from(many[0]),
                    (on.height - 70.0 - 9.0 * f64::from(many[1] - 1)) / f64::from(many[1]),
                ];
                let times = (cell[0] / size[0]).min(cell[1] / size[1]);
                for (sheet, pages) in sheets.iter().zip(pages.chunks(count as usize)) {
                    assert_eq!((sheet.paper, sheet.trim), (on, None), "{label}");
                    let wanted = pages.iter().map(|page| {
                        let place = page % count;
                        let (column, row) = match order {
                            Order::Rows => (place % many[0], place / many[0]),
                            Order::Columns => (place / many[1], place % many[1]),
                        };
                        let column = if right_to_left {
                            many[0] - 1 - column
                        } else {
                            column
                        };
                        let x = 20.0 + f64::from(column) * (cell[0] + 6.0);
                        let top = on.height - 40.0 - f64::from(row) * (cell[1] + 9.0);
                        let left = (cell[0] - times * size[0]) / 2.0;
                        let under = (cell[1] - times * size[1]) / 2.0;
                        let y = top - cell[1] + under;
                        (*page, [times, 0.0, 0.0, times, x + left, y])
                    });
                    same_places(&label, sheet, &wanted.collect::<Vec<_>>());
                    assert!(sheet.pages.iter().all(|page| page.within.is_none()));
                }
            }
        }

        // A booklet has two of them side by side whichever way they are.
        let booklet = Booklet {
            margins,
            gap: 6.0,
            ..Booklet::on(a4)
        };
        let sheets = booklet.sheets(&source, &pages).expect("sheets");
        assert_eq!(sheets.len(), 10);
        let on = a4.turned();
        let cell = [(on.width - 51.0) / 2.0, on.height - 70.0];
        let times = (cell[0] / size[0]).min(cell[1] / size[1]);
        let at = |column: f64| {
            let x = 20.0 + column * (cell[0] + 6.0) + (cell[0] - times * size[0]) / 2.0;
            let y = 30.0 + (cell[1] - times * size[1]) / 2.0;
            [times, 0.0, 0.0, times, x, y]
        };
        for (sheet, sides) in sheets.iter().zip([[19, 0], [1, 18], [17, 2], [3, 16]]) {
            assert_eq!(sheet.paper, on);
            same_places(
                "a booklet",
                sheet,
                &[(sides[0], at(0.0)), (sides[1], at(1.0))],
            );
        }
    }
}

fn grids_of_pages_as_large_as_they_are() {
    // Of the two kinds: the widest is 200 wide and the highest 200 high.
    let source = open(&document(&[STANDING, LYING, STANDING, LYING, LYING]));
    let margins = Insets {
        left: 5.0,
        bottom: 6.0,
        right: 7.0,
        top: 8.0,
    };
    let gaps = [10.0, 20.0];
    let grid = Grid {
        margins,
        gaps,
        border: Some(0.5),
        ..Grid::of(2, 2)
    };
    let sheets = grid.sheets(&source, &every_page(&source)).expect("sheets");
    assert_eq!(sheets.len(), 2);
    let own = |x: f64, y: f64| [1.0, 0.0, 0.0, 1.0, x, y];
    // 5 + 200 + 10 + 200 + 7 wide, and 6 + 200 + 20 + 200 + 8 high.
    assert!(sheets
        .iter()
        .all(|sheet| sheet.paper == paper(422.0, 434.0)));
    assert_eq!(
        placed(&sheets[0]),
        [
            (0, own(25.0, 226.0)),
            (1, own(215.0, 246.0)),
            (2, own(25.0, 6.0)),
            (3, own(215.0, 26.0))
        ]
    );
    assert_eq!(placed(&sheets[1]), [(4, own(5.0, 246.0))]);
    let border = |around: [f64; 4]| Mark::Border {
        around: rect(around),
        width: 0.5,
    };
    assert_eq!(
        sheets[0].marks,
        [
            border([25.0, 226.0, 185.0, 426.0]),
            border([215.0, 246.0, 415.0, 406.0]),
            border([25.0, 6.0, 185.0, 206.0]),
            border([215.0, 26.0, 415.0, 186.0]),
        ]
    );

    // Larger than its place a page is cut off there, and so is its border.
    let grid = Grid {
        paper: Some(paper(220.0, 100.0)),
        gaps: [20.0, 0.0],
        at: [0.0, 1.0],
        border: Some(1.0),
        ..Grid::of(2, 1)
    };
    let sheets = grid.sheets(&source, &[1, 0]).expect("sheets");
    let place = |x: f64| rect([x, 0.0, x + 100.0, 100.0]);
    let page = |page: u32, matrix: [f64; 6], within: Rect| PlacedPage {
        page,
        matrix,
        within: Some(within),
    };
    assert_eq!(
        sheets[0].pages,
        [
            page(1, own(0.0, -60.0), place(0.0)),
            page(0, own(120.0, -100.0), place(120.0)),
        ]
    );
    let around = |x: f64| Mark::Border {
        around: place(x),
        width: 1.0,
    };
    assert_eq!(sheets[0].marks, [around(0.0), around(120.0)]);
}

fn tiles_and_posters() {
    let source = open(&document(&[LYING, STANDING]));
    // Pieces of 50 by 80 points of the first, and of 40 by 100 of the second.
    let tiles = Tiles::of(4, 2).sheets(&source, &[0, 1]).expect("pieces");
    assert_eq!(tiles.len(), 16);
    for (at, tile) in (0u32..).zip(&tiles) {
        let ([width, height], page) = match at < 8 {
            true => ([50.0, 80.0], 0),
            false => ([40.0, 100.0], 1),
        };
        let (column, row) = (f64::from(at % 4), f64::from(at % 8 / 4));
        assert_eq!(tile.paper, paper(width, height));
        let matrix = [1.0, 0.0, 0.0, 1.0, -column * width, (row - 1.0) * height];
        assert_eq!(placed(tile), [(page, matrix)]);
    }
    // Down the columns, from the one at the right.
    let tiles = Tiles {
        order: Order::Columns,
        right_to_left: true,
        ..Tiles::of(2, 2)
    };
    let tiles = tiles.sheets(&source, &[0]).expect("pieces");
    let corners = tiles
        .iter()
        .map(|tile| (tile.pages[0].matrix[4], tile.pages[0].matrix[5]));
    let corners: Vec<(f64, f64)> = corners.collect();
    assert_eq!(
        corners,
        [(-100.0, -80.0), (-100.0, 0.0), (0.0, -80.0), (0.0, 0.0)]
    );

    // Sheets that show 100 by 90 points, of which 10 are the next one's too:
    // a page of 200 by 160 is 400 by 320 when it is twice as large, for which
    // it takes 1 + 300/90 across and 1 + 230/80 up, five and four of them.
    // They show 460 by 330 together, and the page is in the middle of that.
    let poster = Poster {
        margins: Insets {
            left: 6.0,
            bottom: 12.0,
            right: 14.0,
            top: 18.0,
        },
        overlap: 10.0,
        turns: false,
        ..Poster::of(PosterSize::Times(2.0), paper(120.0, 120.0))
    };
    let sheets = poster.sheets(&source, &[0]).expect("sheets");
    assert_eq!(sheets.len(), 20);
    for (at, sheet) in (0u32..).zip(&sheets) {
        let (column, up) = (f64::from(at % 5), f64::from(3 - at / 5));
        let (x, y) = (6.0 + 30.0 - 90.0 * column, 12.0 + 5.0 - 80.0 * up);
        assert_eq!(sheet.paper, paper(120.0, 120.0));
        assert_eq!(placed(sheet), [(0, [2.0, 0.0, 0.0, 2.0, x, y])]);
    }

    // As large as fits on three by two of them, 280 by 170, at the left: 170 is
    // 1.0625 times as high as it is.
    let all = PosterSize::Sheets {
        columns: 3,
        rows: 2,
    };
    let sheets = Poster {
        size: all,
        at: [0.0, 0.5],
        ..poster
    }
    .sheets(&source, &[0]);
    let sheets = sheets.expect("sheets");
    assert_eq!(sheets.len(), 6);
    let first = [1.0625, 0.0, 0.0, 1.0625, 6.0, 12.0 - 80.0];
    assert_eq!(placed(&sheets[0]), [(0, first)]);

    // And as on paper of 160 by 200, which lies as the page does: as large as
    // it is, on 1 + 100/90 by 1 + 70/80 sheets.
    let sheets = Poster {
        size: PosterSize::Within(paper(160.0, 200.0)),
        ..poster
    };
    let sheets = sheets.sheets(&source, &[0]).expect("sheets");
    assert_eq!(sheets.len(), 6);
    let first = [1.0, 0.0, 0.0, 1.0, 6.0 + 40.0, 12.0 + 5.0 - 80.0];
    assert_eq!(placed(&sheets[0]), [(0, first)]);

    // Paper is turned where that takes fewer sheets: 200 by 160 is on two that
    // stand, 100 by 160 each, and on four that lie.
    let poster = Poster {
        margins: Insets::default(),
        overlap: 0.0,
        ..Poster::of(PosterSize::Times(1.0), paper(160.0, 100.0))
    };
    let sheets = poster.sheets(&source, &[0]).expect("sheets");
    let turned = sheets
        .iter()
        .map(|sheet| (sheet.paper, placed(sheet)[0].1[4]));
    let turned: Vec<(PaperSize, f64)> = turned.collect();
    assert_eq!(
        turned,
        [(paper(100.0, 160.0), 0.0), (paper(100.0, 160.0), -100.0)]
    );
}

/// What an imposition is saved as, read again.
#[track_caller]
fn made(label: &str, editor: &DocumentEditor) -> Document {
    open(&authored_bytes(label, editor))
}

fn authored_bytes(label: &str, editor: &DocumentEditor) -> Vec<u8> {
    let bytes = editor.save(&WriteOptions::default());
    authored(label, bytes.clone());
    bytes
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

/// A page that draws what `sheet` has by itself: each page's own content, cut
/// at its edges, by the matrix this was told, and the lines this was told.
fn drawn(sheet: PaperSize, pages: &[(u32, [f64; 2], [f64; 6])], lines: &str) -> Document {
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_base_font(b"F", b"Helvetica"));
    builder.add_page(sheet.width, sheet.height, |page| {
        for (index, size, [a, b, c, d, e, f]) in pages {
            let content = content(*index, *size);
            let [width, height] = size;
            let drawn =
                format!("q {a} {b} {c} {d} {e} {f} cm 0 0 {width} {height} re W n {content} Q");
            page.raw(drawn.as_bytes());
        }
        page.raw(lines.as_bytes());
    });
    open(&builder.finish())
}

#[track_caller]
fn same_page(label: &str, sheet: &Page, wanted: &Page) {
    for (drawn, wanted) in pictures(sheet).into_iter().zip(pictures(wanted)) {
        same_picture(drawn, wanted, label);
    }
    let texts = [sheet, wanted].map(|page| page.text().plain_text());
    assert_eq!(texts[0], texts[1], "{label}");
}

/// Each sheet looks like a page that draws its pages' own content by the
/// matrices the test works out, and a line around each where one is asked for;
/// it has the pages as its forms, each of them written once.
#[test]
fn n_up_sheets_render_as_placed() {
    // 440 by 340 points less ten at each side and twenty between: places of 200
    // by 150, in which a page that lies is 0.9375 times as large and one that
    // stands 0.75 times.
    let sizes = [LYING, STANDING, LYING, LYING, STANDING, LYING];
    let bytes = document(&sizes);
    let source = open(&bytes);
    let grid = Grid {
        margins: Insets::all(10.0),
        gaps: [20.0; 2],
        border: Some(1.0),
        ..Grid::n_up(4, paper(440.0, 340.0))
    };
    let mut pages = every_page(&source);
    // One of them stands on both sheets, and on the second one twice.
    pages.extend([0, 5]);
    let sheets = grid.sheets(&source, &pages).expect("sheets");
    let editor = impose(&source, &sheets).expect("a document");
    let made = made("sheets of four", &editor);
    assert_eq!((sheets.len(), made.page_count()), (2, 2));
    for (index, pages) in (0u32..).zip(pages.chunks(4)) {
        let corners = [[10.0, 180.0], [230.0, 180.0], [10.0, 10.0], [230.0, 10.0]];
        let placed = pages.iter().zip(corners).map(|(page, [x, y])| {
            let size = sizes[*page as usize];
            let (times, right, up) = match size == LYING {
                true => (0.9375, 6.25, 0.0),
                false => (0.75, 40.0, 0.0),
            };
            (*page, size, [times, 0.0, 0.0, times, x + right, y + up])
        });
        let placed: Vec<_> = placed.collect();
        same_places(
            "sheets of four",
            &sheets[index as usize],
            &placed
                .iter()
                .map(|(page, _, matrix)| (*page, *matrix))
                .collect::<Vec<_>>(),
        );
        let lines = placed
            .iter()
            .map(|(_, [width, height], [times, .., x, y])| {
                format!("1 w {x} {y} {} {} re S\n", times * width, times * height)
            });
        let wanted = drawn(paper(440.0, 340.0), &placed, &lines.collect::<String>());
        let label = format!("sheet {index}");
        let [sheet, wanted] =
            [&made.page(index), &wanted.page(0)].map(|page| page.as_ref().expect("a page").clone());
        assert_eq!(sheet.size(), (440.0, 340.0));
        same_page(&label, &sheet, &wanted);
    }
    // Its own pages are all a sheet names, and each is there once: the first of
    // the first sheet is the third of the second.
    let forms = |page: u32| editor.page_forms(page);
    assert_eq!([forms(0).len(), forms(1).len()], [4, 3]);
    assert_eq!(forms(0)[0].1, forms(1)[2].1);
}

/// A page that is shown 120 points wide and 200 high: turned, cropped and of a
/// unit of its own, with an annotation.
fn shown_otherwise() -> Document {
    open(&render_support::raw_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /CropBox [20 30 120 90] \
          /Rotate 90 /UserUnit 2 /Contents 4 0 R /Resources << >> /Annots [5 0 R] >>"
            .to_vec(),
        render_support::raw_stream("", b"1 0 0 rg 0 0 300 300 re f 0 1 0 rg 25 35 40 20 re f"),
        b"<< /Type /Annot /Subtype /Stamp /F 4 /Rect [80 40 100 60] /AP << /N 6 0 R >> >>".to_vec(),
        render_support::raw_stream(
            "/Type /XObject /Subtype /Form /BBox [0 0 10 10]",
            b"0 0 1 rg 0 0 10 5 re f",
        ),
    ]))
}

/// A page is on a sheet what it is by itself, however it is stated.
#[test]
fn a_page_stands_on_a_sheet_as_it_is_shown() {
    let source = shown_otherwise();
    let sheets = Grid::of(1, 1).sheets(&source, &[0]).expect("a sheet");
    let editor = impose(&source, &sheets).expect("a document");
    let made = made("a page on a sheet of its own", &editor);
    let [sheet, page] = [&made, &source].map(|document| document.page(0).expect("a page"));
    assert_eq!(sheet.size(), (120.0, 200.0));
    same_page("a page on a sheet of its own", &sheet, &page);
}

/// A booklet's sheets, laid one on the other, folded and read, have the pages
/// in their order and blank ones after them, whichever way it is read; each
/// side has its two pages where they belong.
#[test]
fn booklets_order_and_place() {
    for count in 1..=17u32 {
        let sheets = count.div_ceil(4);
        let read = (0..4 * sheets).map(|page| (page < count).then_some(page));
        let read: Vec<Option<u32>> = read.collect();
        for right_to_left in [false, true] {
            let booklet = Booklet {
                right_to_left,
                ..Booklet::on(PaperSize::A4)
            };
            let sides = booklet.sides(count);
            assert_eq!(sides.len(), 2 * sheets as usize, "{count} pages");
            // Turning a leaf shows its other side: from the front of the
            // outermost sheet in to its middle, and out again at the back.
            let (near, far) = if right_to_left { (0, 1) } else { (1, 0) };
            let sheets = sides.chunks(2);
            let to_the_middle = sheets
                .clone()
                .flat_map(|side| [side[0][near], side[1][far]]);
            let and_out = sheets.rev().flat_map(|side| [side[1][near], side[0][far]]);
            let turned: Vec<Option<u32>> = to_the_middle.chain(and_out).collect();
            assert_eq!(turned, read, "{count} pages, {right_to_left}");
        }
    }

    // Two of 200 by 160 side by side on 400 by 240: as large as they are, 40
    // above the bottom.
    for right_to_left in [false, true] {
        for count in [1, 6, 8] {
            let source = open(&document(&vec![LYING; count as usize]));
            let booklet = Booklet {
                right_to_left,
                ..Booklet::on(paper(240.0, 400.0))
            };
            let sheets = booklet
                .sheets(&source, &every_page(&source))
                .expect("sheets");
            let made = made("a booklet", &impose(&source, &sheets).expect("a document"));
            let sides = booklet.sides(count);
            assert_eq!(made.page_count() as usize, sides.len());
            for (index, side) in (0u32..).zip(sides) {
                let placed = side
                    .into_iter()
                    .zip([0.0, 200.0])
                    .filter_map(|(page, x)| Some((page?, LYING, [1.0, 0.0, 0.0, 1.0, x, 40.0])));
                let wanted = drawn(paper(400.0, 240.0), &placed.collect::<Vec<_>>(), "");
                let label = format!("side {index} of a booklet of {count}, {right_to_left}");
                let [side, wanted] = [made.page(index), wanted.page(0)];
                same_page(&label, &side.expect("a side"), &wanted.expect("a page"));
            }
        }
    }
}

/// Holds `part` to the pixels of `whole` from the column and the row given.
#[track_caller]
fn same_region(label: &str, part: &Bitmap, whole: &Bitmap, [left, top]: [u32; 2]) {
    let pixel = whole.components();
    let wide = part.width as usize * pixel;
    for row in 0..part.height {
        let from = (top + row) as usize * whole.stride + left as usize * pixel;
        let of = row as usize * part.stride;
        let rows = (
            part.data.get(of..of + wide),
            whole.data.get(from..from + wide),
        );
        assert!(rows.0.is_some() && rows.0 == rows.1, "{label}: row {row}");
    }
}

/// Each piece of a page is byte for byte what the page shows there, however it
/// is stated, at any scale that has the pieces' edges at whole pixels.
#[test]
fn tiles_render_as_their_regions() {
    let plain = open(&document(&[LYING, STANDING]));
    for (source, pieces) in [
        (plain, vec![[50, 80], [40, 100]]),
        (shown_otherwise(), vec![[30, 100]]),
    ] {
        let sheets = Tiles::of(4, 2).sheets(&source, &every_page(&source));
        let editor = impose(&source, &sheets.expect("pieces")).expect("a document");
        let made = made("pieces of pages", &editor);
        assert_eq!(made.page_count() as usize, 8 * pieces.len());
        for (page, [width, height]) in (0u32..).zip(pieces) {
            let whole = pictures(&source.page(page).expect("a page"));
            for at in 0..8 {
                let piece = made.page(8 * page + at).expect("a piece");
                assert_eq!(piece.size(), (f64::from(width), f64::from(height)));
                for ((piece, whole), halves) in pictures(&piece).iter().zip(&whole).zip([2, 5]) {
                    let size = [width, height].map(|side| side * halves / 2);
                    assert_eq!([piece.width, piece.height], size);
                    let corner = [at % 4 * piece.width, at / 4 * piece.height];
                    same_region(&format!("piece {at} of {page}"), piece, whole, corner);
                }
            }
        }
    }
}

/// Neighbouring sheets of a poster show the same in the strip they have in
/// common, as wide as it was asked to be, and everything together is the page
/// at the size of the poster; the crop marks are at the corners of what a sheet
/// shows, and the registration marks of two neighbours at one place of the
/// poster.
#[test]
fn posters_overlap_and_mark() {
    // Sheets that show 100 by 90 points, of which 20 are the next one's: a page
    // of 400 by 320 takes 1 + 300/80 across and 1 + 230/70 up, which show 420
    // by 370 together, and is in the middle of that.
    let source = open(&document(&[LYING]));
    let poster = Poster {
        margins: Insets {
            left: 12.0,
            bottom: 24.0,
            right: 48.0,
            top: 12.0,
        },
        overlap: 20.0,
        turns: false,
        ..Poster::of(PosterSize::Times(2.0), paper(160.0, 126.0))
    };
    let sheets = poster.sheets(&source, &[0]).expect("sheets");
    let (columns, rows) = (5, 5);
    assert_eq!(sheets.len(), columns * rows);
    let made = made("a poster", &impose(&source, &sheets).expect("a document"));
    let shown = rect([12.0, 24.0, 112.0, 114.0]);
    let pages = [(0, LYING, [2.0, 0.0, 0.0, 2.0, 10.0, 25.0])];
    let whole = drawn(paper(420.0, 370.0), &pages, "");
    let whole = pictures(&whole.page(0).expect("a page"));
    for (at, sheet) in sheets.iter().enumerate() {
        let (column, row) = (at % columns, at / columns);
        let label = format!("the sheet in column {column} of row {row}");
        assert_eq!(
            (sheet.trim, sheet.pages[0].within),
            (Some(shown), Some(shown))
        );

        // The marks: 12 points and 24 are all of a margin, and of 48 it is ten
        // millimetres. Lines from a quarter to three quarters of that.
        let ten = 72.0 / 2.54;
        let crop = |from: [f64; 2], to: [f64; 2]| Mark::Crop { from, to };
        let mut marks = vec![
            crop([12.0, 18.0], [12.0, 6.0]),
            crop([112.0, 18.0], [112.0, 6.0]),
            crop([12.0, 117.0], [12.0, 123.0]),
            crop([112.0, 117.0], [112.0, 123.0]),
            crop([9.0, 24.0], [3.0, 24.0]),
            crop([9.0, 114.0], [3.0, 114.0]),
            crop([112.0 + 0.25 * ten, 24.0], [112.0 + 0.75 * ten, 24.0]),
            crop([112.0 + 0.25 * ten, 114.0], [112.0 + 0.75 * ten, 114.0]),
        ];
        // In the middle of a strip, 10 points in, and of the margin.
        let mut register = |center: [f64; 2], radius: f64| {
            marks.push(Mark::Registration { center, radius });
        };
        let xs = [
            (column > 0).then_some(22.0),
            (column + 1 < columns).then_some(102.0),
        ];
        for x in xs.into_iter().flatten() {
            register([x, 12.0], 4.0);
            register([x, 120.0], 2.0);
        }
        let ys = [(row + 1 < rows).then_some(34.0), (row > 0).then_some(104.0)];
        for y in ys.into_iter().flatten() {
            register([6.0, y], 2.0);
            register([112.0 + ten / 2.0, y], ten / 6.0);
        }
        let near = |one: &[f64], other: &[f64]| {
            one.iter()
                .zip(other)
                .all(|(one, other)| (one - other).abs() < 1e-9)
        };
        assert_eq!(sheet.marks.len(), marks.len(), "{label}");
        for (is, wanted) in sheet.marks.iter().zip(&marks) {
            let same = match (is, wanted) {
                (
                    Mark::Crop { from, to },
                    Mark::Crop {
                        from: start,
                        to: end,
                    },
                ) => near(from, start) && near(to, end),
                (
                    Mark::Registration { center, radius },
                    Mark::Registration {
                        center: middle,
                        radius: large,
                    },
                ) => near(center, middle) && near(&[*radius], &[*large]),
                _ => false,
            };
            assert!(same, "{label}: {is:?}, not {wanted:?}");
        }

        // What it shows is what the poster has there, and the strips with it.
        let page = made.page(at as u32).expect("a sheet");
        assert_eq!(page.trim_box(), (12.0, 24.0, 112.0, 114.0));
        for (picture, whole, times) in pictures(&page)
            .into_iter()
            .zip(&whole)
            .zip([1.0, 2.5])
            .map(|((picture, whole), times)| (picture, whole, times))
        {
            let pixels = |points: f64| (points * times) as usize;
            let bytes = picture.components();
            let up = rows - 1 - row;
            let top = 370.0 - 90.0 - 70.0 * up as f64;
            let left = 80.0 * column as f64;
            for down in 0..pixels(90.0) {
                let line = |bitmap: &Bitmap, x: f64, y: f64| {
                    let from = (pixels(y) + down) * bitmap.stride + pixels(x) * bytes;
                    bitmap.data[from..from + pixels(100.0) * bytes].to_vec()
                };
                let is = line(&picture, 12.0, 12.0);
                assert!(is == line(whole, left, top), "{label}: row {down}");
            }
        }
    }

    // Nothing else is in the margins of a sheet that has a neighbour at every
    // side, and each mark is there.
    let (at, times) = (6, 4.0);
    let marks = sheets[at].marks.iter().map(|mark| match *mark {
        Mark::Crop { from, to } => [from[0], from[1], to[0], to[1]],
        Mark::Registration {
            center: [x, y],
            radius,
        } => {
            let reach = 1.5 * radius;
            [x - reach, y - reach, x + reach, y + reach]
        }
        _ => panic!("{mark:?}"),
    });
    let marks: Vec<[f64; 4]> = marks.collect();
    assert_eq!(marks.len(), 8 + 8);
    let mut found = vec![false; marks.len()];
    let options = RenderOptions {
        scale: times,
        ..RenderOptions::default()
    };
    let picture = made.page(at as u32).expect("a sheet").render(&options);
    for (row, line) in (0u32..).zip(picture.data.chunks(picture.stride)) {
        for (column, pixel) in (0u32..).zip(line.chunks(picture.components())) {
            let x = (f64::from(column) + 0.5) / times;
            let y = 126.0 - (f64::from(row) + 0.5) / times;
            let shows = (12.0..112.0).contains(&x) && (24.0..114.0).contains(&y);
            if shows || pixel.iter().all(|part| *part == 255) {
                continue;
            }
            // A line is a quarter of a point wide, and a pixel is as large.
            let near = |at: f64, one: f64, other: f64| {
                (one.min(other) - 0.3..=one.max(other) + 0.3).contains(&at)
            };
            let mark = marks
                .iter()
                .position(|[a, b, c, d]| near(x, *a, *c) && near(y, *b, *d));
            let mark = mark.unwrap_or_else(|| panic!("something at {x}, {y}"));
            found[mark] = true;
        }
    }
    assert!(found.iter().all(|found| *found), "{found:?}");
}

/// The new document says what it is about as the old one does and nothing of
/// where something was, each of its sheets names its own pages alone, and what
/// it has of an encrypted document it is not saved in the clear with as if that
/// had been nobody's.
#[test]
fn an_imposition_is_a_document_of_its_own() {
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_base_font(b"F", b"Helvetica"));
    for index in 0..10 {
        let [width, height] = LYING;
        builder.add_page(width, height, |page| {
            page.raw(content(index, LYING).as_bytes())
        });
    }
    for (key, said) in [
        (&b"Title"[..], "Ten pages"),
        (b"Author", "Somebody"),
        (b"Subject", "Sheets"),
        (b"Keywords", "paper, printing"),
        (b"Creator", "Something else"),
    ] {
        assert!(builder.set_info(key, said));
    }
    builder.set_language("de-AT");
    let source = open(&builder.finish());
    // What its colours are meant for, which a builder says of an archival one.
    let mut editor = source.editor();
    let condition = PdfString::literal(b"FOGRA39".to_vec());
    let intent = [
        (&b"Type"[..], Object::Name(editor.intern(b"OutputIntent"))),
        (b"S", Object::Name(editor.intern(b"GTS_PDFX"))),
        (b"OutputConditionIdentifier", Object::String(condition)),
    ];
    let intent = intent.map(|(key, value)| (editor.intern(key), value));
    let intents = Object::Array(vec![Object::Dict(intent.into_iter().collect())]);
    let key = editor.intern(b"OutputIntents");
    assert!(editor.update_catalog(|catalog| {
        catalog.insert(key, intents);
    }));
    let source = open(&editor.save(&WriteOptions::default()));

    let up = Grid::n_up(4, PaperSize::A4);
    let sheets = up.sheets(&source, &every_page(&source)).expect("sheets");
    let editor = impose(&source, &sheets).expect("a document");
    let made = made("ten pages on sheets", &editor);
    let (had, has) = (source.metadata(), made.metadata());
    assert_eq!(
        (&has.title, &has.author, &has.subject, &has.keywords),
        (&had.title, &had.author, &had.subject, &had.keywords)
    );
    assert_eq!(
        (has.title.as_deref(), has.creator),
        (Some("Ten pages"), None)
    );
    let language = |document: &Document| {
        let cos = document.cos();
        let catalog = cos.catalog().expect("a catalog");
        cos.resolve_key(&catalog, cos.intern(b"Lang"))
            .as_string()
            .map(|said| said.bytes.clone())
    };
    assert_eq!(language(&made).as_deref(), Some(&b"de-AT"[..]));
    assert_eq!(source.output_intents().len(), 1);
    assert_eq!(made.output_intents(), source.output_intents());
    let named = |page: u32| editor.page_forms(page).len();
    assert_eq!([named(0), named(1), named(2)], [4, 4, 2]);
    let marked = |sheets: &[Sheet]| {
        let editor = impose(&source, sheets).expect("a document");
        let bytes = authored_bytes("sheets with marks or none", &editor);
        String::from_utf8_lossy(&bytes).contains("/Separation")
    };
    let poster = Poster::of(PosterSize::Times(1.0), PaperSize::A4);
    let poster = poster.sheets(&source, &[0]).expect("a poster");
    assert_eq!((marked(&sheets), marked(&poster)), (false, true));

    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let path = path.join("../../testdata/encrypted-aes256.pdf");
    let sealed = open(&std::fs::read(path).expect("the fixture"));
    sealed.authenticate("open-sesame").expect("its password");
    for (source, refused) in [(&source, None), (&sealed, Some(SaveRefusal::WouldDecrypt))] {
        let sheets = Grid::of(1, 1).sheets(source, &[0]).expect("a sheet");
        let editor = impose(source, &sheets).expect("a document");
        assert_eq!(editor.check_save(&WriteOptions::default()).err(), refused);
    }
}

/// Pages are not laid out with a setting that cannot be used, on a sheet there
/// is no room on, or on more of them than there may be: what is wrong is said.
#[test]
fn what_cannot_be_laid_out_is_said() {
    let source = open(&document(&[LYING; 3]));
    let (a4, all) = (PaperSize::A4, every_page(&source));
    let refused = |sheets: Result<Vec<Sheet>, ImposeError>| sheets.expect_err("none").to_string();
    let setting = |which: &str| format!("no sheet can be made with this {which}");
    let up = Grid::n_up(2, a4);
    for (grid, which) in [
        (Grid::n_up(0, a4), "number of columns"),
        (Grid { rows: 0, ..up }, "number of rows"),
        (
            Grid {
                paper: Some(paper(0.0, 10.0)),
                ..up
            },
            "paper",
        ),
        (
            Grid {
                margins: Insets::all(-1.0),
                ..up
            },
            "margin",
        ),
        (
            Grid {
                gaps: [f64::NAN, 0.0],
                ..up
            },
            "gap",
        ),
        (
            Grid {
                scale: Scale::Times(0.0),
                ..up
            },
            "scale",
        ),
        (
            Grid {
                at: [0.0, 2.0],
                ..up
            },
            "place",
        ),
        (
            Grid {
                border: Some(-1.0),
                ..up
            },
            "border",
        ),
    ] {
        assert_eq!(refused(grid.sheets(&source, &all)), setting(which));
    }
    let tiles = Tiles::of(2, 0).sheets(&source, &all);
    assert_eq!(refused(tiles), setting("number of rows"));
    let poster = Poster::of(PosterSize::Times(2.0), a4);
    for (poster, which) in [
        (
            Poster {
                size: PosterSize::Times(f64::INFINITY),
                ..poster
            },
            "size",
        ),
        (
            Poster {
                overlap: -1.0,
                ..poster
            },
            "overlap",
        ),
        (
            Poster {
                at: [-0.5, 0.0],
                ..poster
            },
            "place",
        ),
    ] {
        assert_eq!(refused(poster.sheets(&source, &all)), setting(which));
    }

    // No room, no page and more of them than there may be.
    let full = [
        Grid {
            margins: Insets::all(300.0),
            ..up
        }
        .sheets(&source, &all),
        Poster {
            overlap: 700.0,
            ..poster
        }
        .sheets(&source, &all),
    ];
    assert!(full
        .into_iter()
        .all(|sheets| matches!(sheets, Err(ImposeError::NoRoom))));
    let missing = up.sheets(&source, &[0, 3]);
    assert!(matches!(
        missing,
        Err(ImposeError::NoPage { page: 3, count: 3 })
    ));
    let many = [
        Tiles::of(u32::MAX, u32::MAX).sheets(&source, &all),
        Tiles::of(2000, 2000).sheets(&source, &all),
        Poster {
            size: PosterSize::Times(1e9),
            ..poster
        }
        .sheets(&source, &all),
    ];
    assert!(many
        .into_iter()
        .all(|sheets| matches!(sheets, Err(ImposeError::TooMany))));
}

/// What is no sheet is not drawn, and nor is nothing; blank paper is one.
#[test]
fn what_is_no_sheet_is_not_drawn() {
    let source = open(&document(&[LYING; 3]));
    let sheet = Sheet {
        paper: PaperSize::A4,
        pages: Vec::new(),
        marks: Vec::new(),
        trim: None,
    };
    let page = PlacedPage {
        page: 0,
        matrix: [f64::NAN; 6],
        within: None,
    };
    let refused = |sheets: &[Sheet]| impose(&source, sheets).err().map(|error| error.to_string());
    let setting = |which: &str| Some(format!("no sheet can be made with this {which}"));
    assert_eq!(refused(&[]).as_deref(), Some("there is no sheet to draw"));
    let wrong = Sheet {
        pages: vec![page],
        ..sheet.clone()
    };
    assert_eq!(refused(&[wrong]), setting("place"));
    let page = PlacedPage {
        page: 7,
        matrix: [1.0; 6],
        ..page
    };
    let wrong = Sheet {
        pages: vec![page],
        ..sheet.clone()
    };
    assert_eq!(
        refused(&[wrong]).as_deref(),
        Some("there is no page 8 in a document of 3")
    );
    let wrong = Sheet {
        paper: paper(-1.0, 1.0),
        ..sheet.clone()
    };
    assert_eq!(refused(&[wrong]), setting("paper"));
    assert!(impose(&source, &[sheet]).is_ok());
}
