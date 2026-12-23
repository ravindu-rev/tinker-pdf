//! Pages laid out on sheets (`tinker_pdf::impose`): where each layout puts
//! them, against what the sizes of the paper and of the pages come to.

#[allow(clippy::duplicate_mod)]
mod written_support;

use tinker_pdf::geometry::{Insets, PaperSize};
use tinker_pdf::impose::{
    Booklet, Grid, ImposeError, Mark, Order, PlacedPage, Poster, PosterSize, Scale, Sheet, Tiles,
};
use tinker_pdf::{Document, DocumentBuilder, Rect};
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
                    assert_eq!(sheet.paper, on, "{label}");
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
