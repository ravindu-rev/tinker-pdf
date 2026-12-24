//! Portfolios (12.3.5): what one says of its files read, written and taken out with them
//! (`docs/features/document-model.md` and `docs/features/editing.md`, *Portfolios*).

mod render_support;
mod written_support;

use render_support::{raw_pdf, raw_stream};
use tinker_pdf::portfolio::{
    self, Portfolio, PortfolioDetail, PortfolioError, PortfolioField, PortfolioFieldKind,
    PortfolioFolder, PortfolioSort, PortfolioValue, PortfolioView,
};
use tinker_pdf::{
    AttachError, Date, Detached, Dict, Document, DocumentBuilder, DocumentEditor, EmbeddedFile,
    Name, ObjRef, Object, PathStep, Removal, Sanitise, WarningKind, WriteMode, WriteOptions,
};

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

/// A file to attach as `name`, called what it is called in its folder.
fn file(name: &str, data: &[u8]) -> EmbeddedFile {
    let filename = name.rsplit('>').next().unwrap_or(name);
    EmbeddedFile {
        name: name.to_string(),
        filename: filename.to_string(),
        data: data.to_vec(),
        ..EmbeddedFile::default()
    }
}

/// A document of one page that has nothing else.
fn plain() -> Vec<u8> {
    let mut builder = DocumentBuilder::new();
    builder.add_page(200.0, 100.0, |page| page.raw(b"0 0 9 9 re f"));
    let bytes = builder.finish();
    written_support::authored("the document the portfolio is made of", bytes.clone());
    bytes
}

fn folder(id: u32, name: &str, folders: Vec<PortfolioFolder>) -> PortfolioFolder {
    PortfolioFolder {
        id: Some(id),
        folders,
        ..PortfolioFolder::new(name)
    }
}

/// The folder of the number `id` in `portfolio`, to be changed.
fn folder_of(portfolio: &mut Portfolio, id: u32) -> &mut PortfolioFolder {
    fn under(folder: &mut PortfolioFolder, id: u32) -> Option<&mut PortfolioFolder> {
        if folder.id == Some(id) {
            return Some(folder);
        }
        folder.folders.iter_mut().find_map(|one| under(one, id))
    }
    let root = portfolio.folders.as_mut().expect("it has folders");
    under(root, id).expect("it has that one")
}

/// A portfolio with a field of every kind and three folders beside the first, and the files
/// in it: what each is filed under, what it is and what is listed of it.
fn built() -> (Portfolio, Vec<(EmbeddedFile, Vec<PortfolioDetail>)>) {
    let field = PortfolioField::new;
    let portfolio = Portfolio {
        fields: vec![
            field("File", "Name", PortfolioFieldKind::FileName),
            PortfolioField {
                editable: true,
                ..field("Topic", "Thema, für später", PortfolioFieldKind::Text)
            },
            field("Due", "Due", PortfolioFieldKind::Date),
            PortfolioField {
                visible: false,
                ..field("Rank", "Rank", PortfolioFieldKind::Number)
            },
            field("Says", "Description", PortfolioFieldKind::Description),
            field("Changed", "Changed", PortfolioFieldKind::Modified),
            field("Made", "Made", PortfolioFieldKind::Created),
            field("How large", "Size", PortfolioFieldKind::Size),
            field("Packed", "Packed", PortfolioFieldKind::CompressedSize),
        ],
        view: PortfolioView::Tiles,
        initial: Some("<1>tide.csv".to_string()),
        sort: vec![
            PortfolioSort {
                field: "Topic".to_string(),
                ascending: false,
            },
            PortfolioSort {
                field: "File".to_string(),
                ascending: true,
            },
        ],
        folders: Some(folder(
            0,
            "Everything",
            vec![
                PortfolioFolder {
                    description: Some("What the sea does".to_string()),
                    created: Some(NOON),
                    modified: Some(NOON),
                    details: vec![text("Topic", "Sea")],
                    ..folder(1, "Море", vec![folder(12, "Old", Vec::new())])
                },
                folder(2, "Letters", Vec::new()),
            ],
        )),
    };
    let every: Vec<u8> = (0..=255).cycle().take(3000).collect();
    let number = |number| PortfolioDetail::new("Rank", PortfolioValue::Number(number));
    let files = vec![
        (
            file("<1>tide.csv", &every),
            vec![
                text("Topic", "Tide"),
                PortfolioDetail::new("Due", PortfolioValue::Date(NOON)),
                number(1.25),
            ],
        ),
        (file("<12>tide.csv", b""), Vec::new()),
        (
            file("<2>an answer.txt", b"%PDF-1.4 endobj endstream"),
            vec![
                PortfolioDetail {
                    prefix: Some("No ".to_string()),
                    ..number(-3.0)
                },
                PortfolioDetail {
                    field: "Topic".to_string(),
                    value: None,
                    prefix: Some("(".to_string()),
                },
            ],
        ),
        (
            EmbeddedFile {
                description: Some("Beside the folders".to_string()),
                mime_type: Some("text/plain".to_string()),
                created: Some(NOON),
                modified: Some(NOON),
                ..file("notes.txt", b"notes")
            },
            vec![text("Topic", "日本")],
        ),
    ];
    (portfolio, files)
}

/// `document` with the portfolio of [`built`] in it.
fn build(document: &Document) -> DocumentEditor {
    let (portfolio, files) = built();
    let mut editor = document.editor();
    for (file, _) in &files {
        editor.attach_file(file).expect("it is attached");
    }
    editor.set_portfolio(Some(&portfolio)).expect("it is one");
    for (file, details) in &files {
        editor
            .set_portfolio_details(&file.name, details)
            .expect("each is under a field");
    }
    editor
}

const MODES: [WriteMode; 2] = [WriteMode::Incremental, WriteMode::Rewrite];

fn save(editor: &DocumentEditor, mode: WriteMode) -> Vec<u8> {
    editor.save(&WriteOptions {
        mode,
        ..WriteOptions::default()
    })
}

/// A portfolio that is built reads back as it was handed over, its schema, its order, its
/// folders and what is listed of each file, every file byte for byte and in its folder; and
/// one that is handed back as it reads is the same.
#[test]
fn a_built_portfolio_re_reads_byte_for_byte() {
    let input = plain();
    let (portfolio, files) = built();
    for mode in MODES {
        let document = Document::open(input.clone()).expect("it opens");
        let bytes = save(&build(&document), mode);
        let saved = written_support::authored("a portfolio that is built", bytes.clone());
        assert_eq!(saved.portfolio(), Some(portfolio.clone()), "{mode:?}");
        let placed = saved.portfolio_files();
        let names: Vec<_> = placed
            .iter()
            .map(|file| (file.path.join("/"), file.name.as_str(), file.folder))
            .collect();
        let at = |path: &str, name, folder| (path.to_string(), name, folder);
        assert_eq!(
            names,
            [
                at("Море/Old", "tide.csv", Some(12)),
                at("Море", "tide.csv", Some(1)),
                at("Letters", "an answer.txt", Some(2)),
                at("", "notes.txt", None),
            ],
            "{mode:?}"
        );
        for file in &placed {
            let of_it = files.iter().find(|(given, _)| given.name == file.file.name);
            let (given, details) = of_it.expect("it was attached");
            assert_eq!(file.details, *details, "{mode:?}");
            let stream = file.file.stream.expect("it has one");
            let read = saved.embedded_file_data(stream).expect("it reads");
            assert!(read.data == given.data, "{mode:?} {}", given.name);
            assert_eq!(
                saved.editor().attached_file(&given.name).as_ref(),
                Ok(given)
            );
        }
        assert!(saved.warnings().is_empty(), "{:?}", saved.warnings());

        // It is changed by handing it back changed, so unchanged it is what it is.
        let mut editor = saved.editor();
        editor
            .set_portfolio(saved.portfolio().as_ref())
            .expect("it is one");
        let again = written_support::rewritten("one handed back", &bytes, save(&editor, mode));
        assert_eq!(again.portfolio(), Some(portfolio.clone()), "{mode:?}");
        assert_eq!(again.portfolio_files().len(), files.len());
    }
}

/// The colours a portfolio is shown in, and the numbers that no folder of it has.
const COLOURS: &str = "/Root/Collection/Colors";
const FREE: &str = "/Root/Collection/Folders/Free";

/// Files and folders are put in, moved and taken out, and a field with what is listed under
/// it; what a portfolio says beyond what is read of it stays, and one that is none any
/// longer has its files.
#[test]
fn a_portfolio_is_changed_where_it_is() {
    let input = plain();
    for mode in MODES {
        let document = Document::open(input.clone()).expect("it opens");
        let mut editor = build(&document);
        // The colours it is shown in, and the picture of a folder.
        let red = Object::Array(vec![Object::Int(1), Object::Int(0), Object::Int(0)]);
        let mut colours = Dict::new();
        colours.insert(editor.document().intern(b"Background"), red);
        let colours = Object::Dict(colours);
        let said = written(&editor, &colours);
        let free = Object::Array(vec![Object::Int(3), Object::Int(9)]);
        for (path, value) in [(COLOURS, colours), (FREE, free)] {
            let stated = editor.set_entry(path, value);
            assert_eq!(stated, Ok(None), "{path}");
        }
        let bytes = save(&editor, mode);

        let document = Document::open(bytes.clone()).expect("it opens");
        let mut editor = document.editor();
        // The one that is opened first is moved, and stays that.
        let moved = editor.move_portfolio_file("<1>tide.csv", Some(2));
        assert_eq!(moved, Ok("<2>tide.csv".to_string()));
        let moved = editor.move_portfolio_file("<12>tide.csv", None);
        assert_eq!(moved, Ok("tide.csv".to_string()));
        let moved = editor.move_portfolio_file("notes.txt", Some(12));
        assert_eq!(moved, Ok("<12>notes.txt".to_string()));
        assert_eq!(
            editor.detach_file("<2>an answer.txt"),
            Ok(Detached::Deleted)
        );

        let read = |editor: &DocumentEditor| {
            let now = Document::open(save(editor, WriteMode::Incremental)).expect("it opens");
            now.portfolio().expect("it is one")
        };
        let mut portfolio = read(&editor);
        assert_eq!(portfolio.initial.as_deref(), Some("<2>tide.csv"));
        // The folder that was in the first is in the second, called another name; the first
        // is gone, and there is a new one.
        portfolio.fields.retain(|field| field.key != "Topic");
        portfolio.sort.remove(0);
        portfolio.view = PortfolioView::Hidden;
        let old = folder_of(&mut portfolio, 1).folders.remove(0);
        let root = folder_of(&mut portfolio, 0);
        root.folders.remove(0);
        root.folders.push(PortfolioFolder::new("New"));
        folder_of(&mut portfolio, 2).folders.push(PortfolioFolder {
            name: "Older".to_string(),
            ..old
        });
        editor.set_portfolio(Some(&portfolio)).expect("it is one");
        let put_in = file(&PortfolioFolder::file_name(1, "a.txt"), b"a");
        editor
            .attach_file(&put_in)
            .expect("the new one has the number that is free");

        let changed = save(&editor, mode);
        let saved = written_support::rewritten("a changed one", &bytes, changed.clone());
        folder_of(&mut portfolio, 0).folders[1].id = Some(1);
        assert_eq!(saved.portfolio(), Some(portfolio), "{mode:?}");
        let files = saved.portfolio_files();
        let names: Vec<_> = files
            .iter()
            .map(|file| (file.path.join("/"), file.name.as_str(), file.details.len()))
            .collect();
        let at = |path: &str, name, details| (path.to_string(), name, details);
        assert_eq!(
            names,
            [
                // Its text went with the field that it was under.
                at("Letters/Older", "notes.txt", 0),
                at("New", "a.txt", 0),
                at("Letters", "tide.csv", 2),
                at("", "tide.csv", 0),
            ],
            "{mode:?}"
        );
        let mut editor = saved.editor();
        let colours = editor.entry_at(COLOURS).expect("they stay");
        assert_eq!(written(&editor, &colours), said, "{mode:?}");
        assert!(editor.entry_at(FREE).is_err(), "{mode:?}");

        editor.set_portfolio(None).expect("it is none now");
        let kept = save(&editor, mode);
        let kept = written_support::rewritten("one that is none", &changed, kept);
        assert_eq!(kept.portfolio(), None);
        assert_eq!(kept.attachments(), saved.attachments());
        assert_eq!(count_of(&kept, b"Folder"), 0, "{mode:?}");
        assert_eq!(count_of(&saved, b"Folder"), 4, "{mode:?}");
    }
}

/// A document whose files are taken out for good says nothing of how they were listed.
#[test]
fn a_document_without_its_files_is_no_portfolio() {
    let document = Document::open(plain()).expect("it opens");
    let bytes = save(&build(&document), WriteMode::Rewrite);
    let document = Document::open(bytes.clone()).expect("it opens");
    let mut editor = document.editor();
    let report = editor.sanitise(&Sanitise {
        embedded_files: true,
        ..Sanitise::default()
    });
    let collection = [PathStep::Key(b"Collection".to_vec())];
    let mut removed = report.removed.iter();
    assert!(removed.any(|one| one.path == collection && one.what == Removal::EmbeddedFileTree));
    let saved = save(&editor, WriteMode::Rewrite);
    let saved = written_support::rewritten("one without its files", &bytes, saved);
    assert_eq!(saved.portfolio(), None);
    assert!(saved.attachments().is_empty());
    assert_eq!(count_of(&saved, b"Folder"), 0);
}

/// How many dictionaries of the document are of the type `kind`.
fn count_of(document: &Document, kind: &[u8]) -> usize {
    let cos = document.cos();
    let kind = cos.intern(kind);
    let entries = cos.xref().iter();
    entries
        .filter(|(num, _)| {
            let object = cos.get(ObjRef { num: *num, gen: 0 });
            let object = object.as_deref().ok().and_then(Object::as_dict);
            let is = object.and_then(|dict| dict.get(Name::TYPE)?.as_name());
            is == Some(kind)
        })
        .count()
}

/// `object` as text, which two documents can be told apart by.
fn written(editor: &DocumentEditor, object: &Object) -> String {
    match object {
        Object::Dict(dict) => {
            let entries = dict.iter().map(|(key, value)| {
                let key = editor.document().name_bytes(*key).expect("it has one");
                let key = String::from_utf8_lossy(&key).into_owned();
                format!("{key} {}", written(editor, value))
            });
            entries.collect::<Vec<_>>().join(" ")
        }
        other => format!("{other:?}"),
    }
}

/// A portfolio that a reader could not follow, or that says what its files have otherwise,
/// is refused by name, and nothing is written.
#[test]
fn a_portfolio_that_cannot_be_is_refused() {
    let input = plain();
    let document = Document::open(input).expect("it opens");
    let bytes = save(&build(&document), WriteMode::Rewrite);
    let document = Document::open(bytes).expect("it opens");
    let portfolio = document.portfolio().expect("it is one");
    let changed = |change: &dyn Fn(&mut Portfolio)| {
        let mut portfolio = portfolio.clone();
        change(&mut portfolio);
        portfolio
    };
    let field = |key: &str| PortfolioField::new(key, "", PortfolioFieldKind::Text);
    let named = |name: &str| name.to_string();
    let far = {
        let mut deepest = PortfolioFolder::new("deep");
        for _ in 0..300 {
            deepest = PortfolioFolder {
                folders: vec![deepest],
                ..PortfolioFolder::new("deep")
            };
        }
        deepest
    };
    let no_date = Date { month: 13, ..NOON };
    let cases: Vec<(Portfolio, PortfolioError)> = vec![
        (
            changed(&|one| one.fields.push(field("Topic"))),
            PortfolioError::FieldKey(named("Topic")),
        ),
        (
            changed(&|one| one.fields.push(field("Type"))),
            PortfolioError::FieldKey(named("Type")),
        ),
        (
            changed(&|one| one.fields.push(field(""))),
            PortfolioError::FieldKey(named("")),
        ),
        (
            changed(&|one| one.sort[0].field = named("Nothing")),
            PortfolioError::NoSuchField(named("Nothing")),
        ),
        (
            // The files have texts under it.
            changed(&|one| one.fields[1].kind = PortfolioFieldKind::Number),
            PortfolioError::WrongKind(named("Topic")),
        ),
        (
            changed(&|one| one.initial = Some(named("tide.csv"))),
            PortfolioError::File(AttachError::NotAttached(named("tide.csv"))),
        ),
        (
            changed(&|one| one.view = PortfolioView::Navigator),
            PortfolioError::NoNavigator,
        ),
        (
            changed(&|one| folder_of(one, 0).folders.push(folder(2, "Two", Vec::new()))),
            PortfolioError::FolderNumber(2),
        ),
        (
            changed(&|one| {
                folder_of(one, 0)
                    .folders
                    .push(PortfolioFolder::new("LETTERS"))
            }),
            PortfolioError::FolderTwice(named("LETTERS")),
        ),
        (
            changed(&|one| folder_of(one, 2).name = named("../Letters")),
            PortfolioError::FolderName(named("../Letters")),
        ),
        (
            changed(&|one| folder_of(one, 2).name = named("Letters.")),
            PortfolioError::FolderName(named("Letters.")),
        ),
        (
            changed(&|one| {
                folder_of(one, 0).folders.pop();
            }),
            PortfolioError::FolderInUse {
                folder: 2,
                file: named("<2>an answer.txt"),
            },
        ),
        (
            changed(&|one| folder_of(one, 2).folders.push(far.clone())),
            PortfolioError::TooManyFolders,
        ),
        (
            changed(&|one| folder_of(one, 2).created = Some(no_date)),
            PortfolioError::Date(no_date),
        ),
        (
            changed(&|one| folder_of(one, 2).details = vec![text("Due", "soon")]),
            PortfolioError::WrongKind(named("Due")),
        ),
    ];
    for (portfolio, refusal) in cases {
        let mut editor = document.editor();
        assert_eq!(editor.set_portfolio(Some(&portfolio)), Err(refusal.clone()));
        assert!(!editor.is_dirty(), "{refusal}");
    }

    let mut editor = document.editor();
    let number = |field: &str, number| PortfolioDetail::new(field, PortfolioValue::Number(number));
    let cases = [
        (
            "x.txt",
            text("Topic", "x"),
            PortfolioError::File(AttachError::NotAttached(named("x.txt"))),
        ),
        (
            "notes.txt",
            text("Other", "x"),
            PortfolioError::NoSuchField(named("Other")),
        ),
        (
            "notes.txt",
            number("Topic", 1.0),
            PortfolioError::WrongKind(named("Topic")),
        ),
        (
            "notes.txt",
            number("Rank", f64::NAN),
            PortfolioError::WrongKind(named("Rank")),
        ),
        (
            // It lists the file's own size.
            "notes.txt",
            number("How large", 5.0),
            PortfolioError::WrongKind(named("How large")),
        ),
        (
            "notes.txt",
            PortfolioDetail::new("Due", PortfolioValue::Date(no_date)),
            PortfolioError::Date(no_date),
        ),
    ];
    for (file, detail, refusal) in cases {
        assert_eq!(editor.set_portfolio_details(file, &[detail]), Err(refusal));
    }
    let cases = [
        ("notes.txt", Some(7), PortfolioError::NoSuchFolder(7)),
        (
            "x.txt",
            None,
            PortfolioError::File(AttachError::NotAttached(named("x.txt"))),
        ),
        (
            // One is called so there.
            "<12>tide.csv",
            Some(1),
            PortfolioError::File(AttachError::NameTaken(named("<1>tide.csv"))),
        ),
    ];
    for (file, folder, refusal) in cases {
        assert_eq!(editor.move_portfolio_file(file, folder), Err(refusal));
    }
    assert!(!editor.is_dirty());
}

/// Every file of a portfolio is written out byte for byte under the path that its folders
/// make, and whatever a document calls them, that is one in the directory.
#[test]
fn files_extract_under_their_folders() {
    let extracted = |document: &Document| -> Vec<(String, Vec<u8>)> {
        let files = document.portfolio_files();
        let data = files.iter().map(|file| {
            let stream = file.file.stream.expect("it has one");
            document.embedded_file_data(stream).expect("it reads").data
        });
        portfolio::paths(&files).into_iter().zip(data).collect()
    };

    let document = Document::open(plain()).expect("it opens");
    let (_, files) = built();
    let data = |name: &str| {
        let mut files = files.iter().filter(|(file, _)| file.name == name);
        files.next().expect("it is attached").0.data.clone()
    };
    for mode in MODES {
        let saved = Document::open(save(&build(&document), mode)).expect("it opens");
        assert_eq!(
            extracted(&saved),
            [
                ("Море/Old/tide.csv".to_string(), data("<12>tide.csv")),
                ("Море/tide.csv".to_string(), data("<1>tide.csv")),
                (
                    "Letters/an answer.txt".to_string(),
                    data("<2>an answer.txt")
                ),
                ("notes.txt".to_string(), data("notes.txt")),
            ],
            "{mode:?}"
        );
    }

    // Folders in folders by names that no writer of these gives one, and files whose own
    // names are paths.
    let folders = [
        "<< /ID 0 /Name (All) /Child 6 0 R >>",
        "<< /ID 1 /Name (..) /Child 7 0 R /Next 8 0 R >>",
        "<< /ID 2 /Name (/etc) >>",
        "<< /ID 3 /Name (C:) /Next 9 0 R >>",
        "<< /ID 4 /Name (c?) >>",
    ];
    let files = [
        ("(<1>a)", "/UF (../../a.txt)"),
        ("(<2>b)", "/UF (/etc/b.txt)"),
        ("(<3>c)", "/UF (C:\\\\c.txt)"),
        ("(<4>c)", "/UF (nul.txt)"),
        ("(<5>d)", "/UF (..)"),
    ];
    let bytes = raw_portfolio("<< /Folders 5 0 R >>", &folders, &files);
    let hostile = Document::open(bytes).expect("it opens");
    let named: Vec<(String, Vec<u8>)> = [
        "folder/a.txt",
        "folder/_etc/b.txt",
        "C_/c.txt",
        "c_ (2)/_nul.txt",
        "attachment",
    ]
    .iter()
    .enumerate()
    .map(|(at, path)| (path.to_string(), format!("file {at}").into_bytes()))
    .collect();
    assert_eq!(extracted(&hostile), named);
}
