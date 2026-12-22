//! `tpdf text --tables --format csv|json|md|html`, run as a person runs it:
//! what it prints for a document of two tables, one of them cut by a page
//! break, read back to both grids, and how it ends when it is asked for a
//! format no table is written in.

#[path = "../../../crates/tinker-pdf/tests/table_support/mod.rs"]
mod table_support;
#[path = "../../../crates/tinker-pdf/tests/text_support/mod.rs"]
mod text_support;
#[path = "../../../crates/tinker-pdf/tests/written_support/mod.rs"]
mod written_support;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use table_support::{
    csv_tables, grid_of, json_tables, markdown_tables, read, two_tables, Headed, Read, BOTH, GOODS,
    QUOTES,
};
use tinker_pdf::{Document, TableGrid, TableOptions};

/// The fixture as a file of this test's own.
struct File(PathBuf);

impl File {
    fn new(name: &str) -> File {
        let name = format!("{name}-{}.pdf", std::process::id());
        let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        std::fs::write(&path, two_tables()).expect("the fixture is written");
        File(path)
    }

    /// `tpdf text` over it with `flags`.
    fn text(&self, flags: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_tpdf"))
            .arg("text")
            .args(flags)
            .arg(&self.0)
            .output()
            .expect("tpdf runs")
    }

    /// What `tpdf text --tables --format <format>` prints of the pages `flags`
    /// lists, saying nothing on standard error.
    fn tables(&self, format: &str, flags: &[&str]) -> String {
        let asked = [&["--tables", "--format", format], flags].concat();
        let out = self.text(&asked);
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{asked:?}: {said}");
        assert_eq!(said, "", "{asked:?}");
        String::from_utf8(out.stdout).expect("UTF-8")
    }
}

impl Drop for File {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Both tables whole, as a reader has them.
fn both() -> [Read; 2] {
    [read(3, &QUOTES), read(7, &GOODS)]
}

fn headed(tables: &[(&str, Read)]) -> Vec<Headed> {
    let tables = tables.iter();
    tables
        .map(|(heading, table)| (heading.to_string(), grid_of(table)))
        .collect()
}

/// **Each format reads back to both grids**, the table a page break cuts as one:
/// CSV, Markdown and JSON by readers of their own, and HTML by the engine, which
/// opens the page it is as a document whose stated tables are the two. Each
/// table is under the pages it is on and its place on the first of them.
#[test]
fn each_format_reads_back_to_both_grids() {
    let file = File::new("each-format");
    let tables: Vec<(&str, Read)> = BOTH.into_iter().zip(both()).collect();
    let rows = headed(&tables);
    assert_eq!(csv_tables(&file.tables("csv", &[])), rows);
    assert_eq!(markdown_tables(&file.tables("md", &[])), rows);
    let named: Vec<(String, Read)> = tables
        .iter()
        .map(|(heading, table)| (heading.to_string(), table.clone()))
        .collect();
    assert_eq!(json_tables(&file.tables("json", &[])), named);

    let html = file.tables("html", &[]);
    for heading in ["<h2>Page 1, table 1</h2>", "<h2>Pages 1-2, table 2</h2>"] {
        assert_eq!(html.matches(heading).count(), 1, "{heading} in {html}");
    }
    let page = Document::open(html.into_bytes()).expect("an HTML document opens");
    let page = written_support::synthesised("the tables' HTML, laid out", page);
    let stated: Vec<Read> = page
        .tables(0..page.page_count(), &TableOptions::default())
        .flat_map(|page| page.tables)
        .map(|table| match table.grid {
            TableGrid::Stated(grid) => {
                let cells = grid.cells.iter();
                let slots =
                    cells.map(|c| (c.row, c.column, c.row_span, c.col_span, c.plain_text()));
                (grid.rows, grid.columns, slots.collect())
            }
            TableGrid::Inferred(_) => panic!("the page states its tables"),
        })
        .collect();
    assert_eq!(stated, both());
}

/// **A table is joined over the pages listed one after another**, and over no
/// others: each page by itself, and the two of them out of order, have the parts
/// that are on them, each under its own page.
#[test]
fn a_table_is_joined_over_the_pages_listed() {
    let file = File::new("pages-listed");
    let [quotes, goods] = both();
    let whole = grid_of(&goods);
    let part = |rows: &[usize]| rows.iter().map(|row| whole[*row].clone()).collect();
    let first: [Headed; 2] = [
        ("page 1, table 1".to_string(), grid_of(&quotes)),
        ("page 1, table 2".to_string(), part(&[0, 1, 2, 3, 4])),
    ];
    let second: Headed = ("page 2, table 1".to_string(), part(&[0, 5, 6]));
    assert_eq!(csv_tables(&file.tables("csv", &["--page", "1"])), first);
    let listed = csv_tables(&file.tables("csv", &["--pages", "2,1"]));
    assert_eq!(listed, [second, first[0].clone(), first[1].clone()]);
}

/// **A format no table is written in is a usage error**, exit status 2 and
/// nothing on standard output: one this tool does not know, and one of a page's,
/// with `--tables`; and one of a table's without it.
#[test]
fn a_format_no_table_is_written_in_is_a_usage_error() {
    let file = File::new("usage");
    for (flags, says) in [
        (
            &["--tables", "--format", "xlsx"][..],
            "`--format xlsx`: the formats are",
        ),
        (
            &["--tables", "--format", "png"],
            "--tables is written out with --format csv, json, md or html",
        ),
        (
            &["--format", "csv"],
            "--format csv, json, md or html writes a page's tables",
        ),
    ] {
        let out = file.text(flags);
        assert_eq!(out.status.code(), Some(2), "{flags:?}");
        assert_eq!(out.stdout, b"", "{flags:?}");
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(said.contains(says), "{flags:?}: {said}");
    }
    // The last format given is the one asked for.
    let last = file.tables("csv", &["--format", "md"]);
    assert_eq!(markdown_tables(&last).len(), 2);
}
