//! Portfolios (12.3.5): what one says of its files read, written and taken out with them
//! (`docs/features/document-model.md` and `docs/features/editing.md`, *Portfolios*).

mod render_support;
mod written_support;

use render_support::{raw_pdf, raw_stream};
use tinker_pdf::portfolio::{
    Portfolio, PortfolioDetail, PortfolioField, PortfolioFieldKind, PortfolioFolder, PortfolioSort,
    PortfolioValue, PortfolioView,
};
use tinker_pdf::{Date, Document, WarningKind};

/// The first of March of 2026, at noon in a place two hours ahead.
const NOON: Date = Date {
    year: 2026,
    month: 3,
    day: 1,
    hour: 12,
    minute: 0,
    second: 0,
    utc_offset_minutes: Some(120),
};

/// A document of one page whose catalog says `collection`, with `objects` after the four
/// that are its own.
fn raw_portfolio(collection: &str, objects: &[&str], files: &[(&str, &str)]) -> Vec<u8> {
    // The files' specifications are after everything else, each with its stream after it.
    let first = 5 + objects.len();
    let names: Vec<String> = (0..files.len())
        .map(|at| format!("{} {} 0 R", files[at].0, first + 2 * at))
        .collect();
    let mut all: Vec<Vec<u8>> = vec![
        format!(
            "<< /Type /Catalog /Pages 2 0 R /Collection {collection} \
             /Names << /EmbeddedFiles 4 0 R >> >>"
        )
        .into_bytes(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] >>".to_vec(),
        format!("<< /Names [{}] >>", names.join(" ")).into_bytes(),
    ];
    all.extend(objects.iter().map(|object| object.as_bytes().to_vec()));
    for (at, (_, says)) in files.iter().enumerate() {
        let stream = first + 2 * at + 1;
        all.push(
            format!("<< /Type /Filespec /F (f{at}) /EF << /F {stream} 0 R >> {says} >>")
                .into_bytes(),
        );
        all.push(raw_stream(
            "/Type /EmbeddedFile",
            format!("file {at}").as_bytes(),
        ));
    }
    raw_pdf(&all)
}

fn text(field: &str, text: &str) -> PortfolioDetail {
    PortfolioDetail::new(field, PortfolioValue::Text(text.to_string()))
}

/// A portfolio reads its fields in their order, each of its kind, what it sorts by, how it is
/// shown, what is opened first, its folders and what is listed of each file, and in which
/// folder each is by its name.
#[test]
fn a_portfolio_reads_its_schema_and_folders() {
    let schema = "<< /Type /CollectionSchema \
         /Size << /Subtype /Size /N (How large) /O 7 >> \
         /Topic << /Type /CollectionField /Subtype /S /N (Topic) /O 1 /E true >> \
         /Due << /Subtype /D /N <FEFF00460069006E> /O 2 >> \
         /Rank << /Subtype /N /N (Rank) /O 3 /V false >> \
         /Name << /Subtype /F /N (File) /O 0 >> \
         /Says << /Subtype /Desc /N (Says) /O 4 >> \
         /Made << /Subtype /CreationDate /N (Made) /O 6 >> \
         /Changed << /Subtype /ModDate /N (Changed) /O 5 >> \
         /Packed << /Subtype /CompressedSize /N (Packed) >> >>";
    let bytes = raw_portfolio(
        &format!(
            "<< /Type /Collection /Schema {schema} /View /T /D (<1>b.txt) \
             /Sort << /S [/Topic /Rank /Name] /A [false true] >> /Folders 9 0 R >>"
        ),
        &[
            "<< /Type /Folder /ID 0 /Name (Everything) /Child 10 0 R >>",
            "<< /Type /Folder /ID 1 /Name (Plans) /Parent 5 0 R /Child 7 0 R /Next 11 0 R \
             /Desc (What is to come) /CreationDate (D:20260301120000+02'00') \
             /CI << /Type /CollectionItem /Topic (All) >> >>",
            "<< /Type /Folder /ID 12 /Name (Old) /Parent 6 0 R \
             /ModDate (D:20260301120000+02'00') >>",
            "<< /Type /Folder /ID 2 /Name (Letters) /Parent 5 0 R >>",
            // 7.3.10: a reference to a reference.
            "5 0 R",
            "6 0 R",
            "8 0 R",
        ],
        &[
            (
                "(<12>c.txt)",
                "/CI << /Topic << /Type /CollectionSubitem /D (Tide) /P (The ) >> \
                 /Rank << /P (No ) /D 1.5 >> /Due (soon) >>",
            ),
            (
                "(<1>b.txt)",
                "/CI << /Type /CollectionItem /Topic (Harbour) /Rank 4 \
                 /Due (D:20260301120000+02'00') >>",
            ),
            ("(<2>)", ""),
            ("(<9>d.txt)", ""),
            ("(a.txt)", "/CI << /Rank [1] /Other (x) >>"),
        ],
    );
    let document = Document::open(bytes).expect("it opens");
    let field = PortfolioField::new;
    let folder = |id, name: &str, folders| PortfolioFolder {
        id: Some(id),
        folders,
        ..PortfolioFolder::new(name)
    };
    let sort = |field: &str, ascending| PortfolioSort {
        field: field.to_string(),
        ascending,
    };
    let portfolio = document.portfolio().expect("it is one");
    let expected = Portfolio {
        fields: vec![
            field("Name", "File", PortfolioFieldKind::FileName),
            PortfolioField {
                editable: true,
                ..field("Topic", "Topic", PortfolioFieldKind::Text)
            },
            field("Due", "Fin", PortfolioFieldKind::Date),
            PortfolioField {
                visible: false,
                ..field("Rank", "Rank", PortfolioFieldKind::Number)
            },
            field("Says", "Says", PortfolioFieldKind::Description),
            field("Changed", "Changed", PortfolioFieldKind::Modified),
            field("Made", "Made", PortfolioFieldKind::Created),
            field("Size", "How large", PortfolioFieldKind::Size),
            field("Packed", "Packed", PortfolioFieldKind::CompressedSize),
        ],
        view: PortfolioView::Tiles,
        initial: Some("<1>b.txt".to_string()),
        sort: vec![sort("Topic", false), sort("Rank", true), sort("Name", true)],
        folders: Some(folder(
            0,
            "Everything",
            vec![
                PortfolioFolder {
                    description: Some("What is to come".to_string()),
                    created: Some(NOON),
                    details: vec![text("Topic", "All")],
                    ..folder(
                        1,
                        "Plans",
                        vec![PortfolioFolder {
                            modified: Some(NOON),
                            ..folder(12, "Old", Vec::new())
                        }],
                    )
                },
                folder(2, "Letters", Vec::new()),
            ],
        )),
    };
    assert_eq!(portfolio, expected);

    let files = document.portfolio_files();
    let placed: Vec<_> = files
        .iter()
        .map(|file| (file.name.as_str(), file.folder, file.path.join("/")))
        .collect();
    let at = |name, folder, path: &str| (name, folder, path.to_string());
    // In the order of the names they are filed under.
    let expected = [
        at("c.txt", Some(12), "Plans/Old"),
        at("b.txt", Some(1), "Plans"),
        at("", Some(2), "Letters"),
        // No folder has that number.
        at("<9>d.txt", None, ""),
        at("a.txt", None, ""),
    ];
    assert_eq!(placed, expected);
    let details = |at: usize| &files[at].details;
    let number = |field: &str, number| PortfolioDetail::new(field, PortfolioValue::Number(number));
    assert_eq!(
        *details(1),
        [
            text("Topic", "Harbour"),
            number("Rank", 4.0),
            PortfolioDetail::new("Due", PortfolioValue::Date(NOON)),
        ]
    );
    let before = |prefix: &str, detail| PortfolioDetail {
        prefix: Some(prefix.to_string()),
        ..detail
    };
    assert_eq!(
        *details(0),
        [
            before("The ", text("Topic", "Tide")),
            before("No ", number("Rank", 1.5)),
            // What is no date is said all the same.
            text("Due", "soon"),
        ]
    );
    let nothing = PortfolioDetail {
        field: "Rank".to_string(),
        ..PortfolioDetail::default()
    };
    assert_eq!(*details(4), [nothing, text("Other", "x")]);
    assert!(details(2).is_empty() && details(3).is_empty());
    let streams = files
        .iter()
        .map(|file| file.file.stream.expect("each has one"));
    let data = streams.map(|stream| document.embedded_file_data(stream).expect("it reads").data);
    let data: Vec<Vec<u8>> = data.collect();
    let expected = [0, 1, 2, 3, 4].map(|at| format!("file {at}").into_bytes());
    assert_eq!(data, expected);
    assert!(document.warnings().is_empty(), "{:?}", document.warnings());
}

/// A portfolio that is damaged reads as far as it goes, and says that some of it did not;
/// and a document that is none has no fields and no folders, and its files all the same.
#[test]
fn a_portfolio_that_is_damaged_reads_as_far_as_it_goes() {
    let bytes = raw_portfolio(
        "<< /Schema << /A << /Subtype /Q /N (A) >> /B << /Subtype /S >> /C 3 >> \
         /View /Z /D 4 /Sort << /S 1 >> /Folders 5 0 R >>",
        &[
            // Its second child is itself, whose number is taken; the fourth's next is the
            // second again.
            "<< /ID 0 /Child 6 0 R /Next 8 0 R >>",
            "<< /ID 0 /Name (One) /Next 7 0 R >>",
            "<< /ID -4 /Name (Two) /Child 5 0 R /Next 6 0 R >>",
            "<< /ID 5 /Name (Beside the first) >>",
        ],
        &[
            ("(<00>c)", ""),
            ("(<0>a)", ""),
            ("(<5>b)", ""),
            ("(<>d)", ""),
        ],
    );
    let document = Document::open(bytes).expect("it opens");
    let portfolio = document.portfolio().expect("it is one");
    assert_eq!(
        portfolio,
        Portfolio {
            fields: vec![PortfolioField::new("B", "", PortfolioFieldKind::Text)],
            folders: Some(PortfolioFolder {
                id: Some(0),
                folders: vec![PortfolioFolder::new("One"), PortfolioFolder::new("Two")],
                ..PortfolioFolder::default()
            }),
            ..Portfolio::default()
        }
    );
    let files = document.portfolio_files();
    let folders: Vec<_> = files
        .iter()
        .map(|file| (&*file.name, file.folder))
        .collect();
    let expected = [
        ("c", Some(0)),
        ("a", Some(0)),
        ("<5>b", None),
        ("<>d", None),
    ];
    assert_eq!(folders, expected);
    let kinds: Vec<WarningKind> = document.warnings().iter().map(|one| one.kind).collect();
    assert_eq!(kinds, [WarningKind::PortfolioBroken]);

    let document = Document::open(self::raw_portfolio(
        "null",
        &[],
        &[("(<0>a)", "/CI << /A (b) >>")],
    ));
    let document = document.expect("it opens");
    assert_eq!(document.portfolio(), None);
    let files = document.portfolio_files();
    assert_eq!((files[0].folder, &*files[0].name), (None, "<0>a"));
    assert_eq!(files[0].details, [text("A", "b")]);
}
