//! What leads a reader through a document: its article threads, and what its
//! pages do in a presentation (12.4.3, 12.4.4; `docs/features/editing.md`,
//! *Articles* and *Presentations*).

mod render_support;
mod written_support;

use render_support::raw_pdf;
use tinker_pdf::{
    ArticleError, ArticleThread, Bead, Dict, Document, DocumentBuilder, DocumentEditor, Metadata,
    ObjRef, Object, Rect, Trapped, WarningKind, WriteMode, WriteOptions,
};
use written_support::authored;

/// A document of `count` pages, 200 by 300.
fn pages(count: u32) -> Document {
    let mut builder = DocumentBuilder::new();
    for _ in 0..count {
        builder.add_page(200.0, 300.0, |page| page.raw(b"0.8 g 20 20 160 260 re f"));
    }
    Document::open(builder.finish()).expect("it opens")
}

fn incremental() -> WriteOptions {
    WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    }
}

fn bead(page: u32, [x0, y0, x1, y1]: [f64; 4]) -> Bead {
    Bead {
        page,
        rect: Rect { x0, y0, x1, y1 },
    }
}

/// Two articles over four pages, both of them on the second page.
fn articles() -> Vec<ArticleThread> {
    let text = |text: &str| Some(text.to_string());
    vec![
        ArticleThread {
            info: Metadata {
                title: text("The Harbour \u{2014} \u{6E2F}"),
                author: text("A. Writer"),
                subject: text(""),
                keywords: text("ships, tides"),
                creator: text("a layout program"),
                producer: None,
                creation_date: text("D:20250304050607+05'30"),
                modification_date: text("D:20250405"),
                trapped: Some(Trapped::False),
            },
            beads: vec![
                bead(0, [20.0, 20.0, 95.5, 280.0]),
                bead(0, [104.5, 20.0, 180.0, 280.0]),
                bead(1, [20.0, 150.125, 180.0, 280.0]),
                bead(3, [20.0, 20.0, 180.0, 60.0]),
            ],
        },
        ArticleThread {
            info: Metadata::default(),
            beads: vec![bead(1, [20.0, 20.0, 180.0, 140.0])],
        },
        ArticleThread {
            info: Metadata {
                title: text("Tides"),
                ..Metadata::default()
            },
            beads: vec![
                bead(2, [20.0, 20.0, 180.0, 280.0]),
                bead(1, [60.0, 60.0, 90.0, 90.0]),
            ],
        },
    ]
}

/// What a dictionary has under a key, and what an object is that it names.
struct Said<'e>(&'e DocumentEditor, Dict);

impl<'e> Said<'e> {
    fn of(editor: &'e DocumentEditor, at: ObjRef) -> Said<'e> {
        match editor.get(at) {
            Some(Object::Dict(dict)) => Said(editor, dict),
            other => panic!("{at:?} is no dictionary: {other:?}"),
        }
    }

    fn at(&self, key: &str) -> ObjRef {
        let at = self.1.get_ref(self.0.intern(key.as_bytes()));
        at.unwrap_or_else(|| panic!("/{key} is no reference"))
    }

    fn list(&self, key: &str) -> Option<Vec<ObjRef>> {
        let listed = self.1.get(self.0.intern(key.as_bytes()))?.as_array()?;
        Some(listed.iter().filter_map(Object::as_objref).collect())
    }
}

/// Holds the objects of `document` to `articles` as 12.4.3 has them: each thread
/// names its first bead, each bead the next and the one before, round and round,
/// its thread and its page, and each page has the beads on it.
fn is_as_the_clause_has_it(document: &Document, articles: &[ArticleThread]) {
    let editor = document.editor();
    let pages = editor.page_refs();
    let catalog = Said(&editor, editor.catalog().expect("a catalog"));
    let Some(Object::Array(threads)) = editor.get(catalog.at("Threads")) else {
        panic!("/Threads is no list of its own");
    };
    assert_eq!(threads.len(), articles.len());
    let mut on = vec![Vec::new(); pages.len()];
    for (thread, article) in threads.iter().zip(articles) {
        let thread = thread
            .as_objref()
            .expect("a thread is an object of its own");
        let first = Said::of(&editor, thread).at("F");
        let mut at = first;
        for bead in &article.beads {
            let said = Said::of(&editor, at);
            assert_eq!(said.at("T"), thread);
            assert_eq!(said.at("P"), pages[bead.page as usize]);
            assert_eq!(Said::of(&editor, said.at("N")).at("V"), at);
            on[bead.page as usize].push(at);
            at = said.at("N");
        }
        assert_eq!(at, first, "the last leads to the first");
    }
    for (page, beads) in pages.iter().zip(on) {
        let has = Said::of(&editor, *page).list("B");
        assert_eq!(has, (!beads.is_empty()).then_some(beads));
    }
}

#[test]
fn threads_read_back_as_written() {
    let document = pages(5);
    assert!(document.article_threads().is_empty());
    let articles = articles();
    let mut editor = document.editor();
    editor
        .set_article_threads(&articles)
        .expect("they are written");
    for write in [WriteOptions::default(), incremental()] {
        let saved = authored("articles", editor.save(&write));
        assert_eq!(saved.article_threads(), articles);
        assert!(saved.warnings().is_empty());
        is_as_the_clause_has_it(&saved, &articles);
    }

    // They are of their pages, wherever those are.
    let saved = Document::open(editor.save(&WriteOptions::default())).expect("it opens");
    let mut moved = saved.editor();
    assert!(moved.move_page(3, 0));
    let read = authored("articles moved", moved.save(&WriteOptions::default())).article_threads();
    let places = |article: &ArticleThread| {
        let places = article.beads.iter().map(|bead| bead.page);
        places.collect::<Vec<u32>>()
    };
    let places: Vec<Vec<u32>> = read.iter().map(places).collect();
    assert_eq!(places, [vec![1, 1, 2, 0], vec![2], vec![3, 2]]);

    // Others in their place, and none. What there was is gone from the file.
    let mut editor = saved.editor();
    let had = editor.catalog().expect("a catalog");
    let had = Said(&editor, had).at("Threads");
    editor
        .set_article_threads(&articles[1..])
        .expect("they are written");
    assert!(editor.get(had).is_none_or(|had| had.is_null()));
    let fewer = authored("fewer articles", editor.save(&WriteOptions::default()));
    assert_eq!(fewer.article_threads(), &articles[1..]);
    is_as_the_clause_has_it(&fewer, &articles[1..]);
    let texts = |document: &Document| {
        let editor = document.editor();
        let objects = (1..200).filter_map(|num| editor.get(ObjRef { num, gen: 0 }));
        objects
            .map(|object| format!("{object:?}"))
            .collect::<String>()
    };
    let kinds = |document: &Document| {
        let bead = document.editor().intern(b"Bead");
        texts(document).matches(&format!("{bead:?}")).count()
    };
    assert_eq!((kinds(&saved), kinds(&fewer)), (7, 3));
    editor.set_article_threads(&[]).expect("they are taken out");
    let none = authored("no articles", editor.save(&WriteOptions::default()));
    assert!(none.article_threads().is_empty());
    assert_eq!(kinds(&none), 0);
    let editor = none.editor();
    let catalog = editor.catalog().expect("a catalog");
    assert!(!catalog.contains_key(editor.intern(b"Threads")));
    for page in editor.page_refs() {
        assert_eq!(Said::of(&editor, page).list("B"), None);
    }
}

#[test]
fn an_article_that_leads_nowhere_is_refused() {
    let document = pages(2);
    let mut editor = document.editor();
    editor
        .set_article_threads(&articles()[1..2])
        .expect("it is written");
    let revision = editor.revision();
    let whole = [0.0, 0.0, 10.0, 10.0];
    let with = |beads: Vec<Bead>| ArticleThread {
        info: Metadata::default(),
        beads,
    };
    let sound = with(vec![bead(0, whole)]);
    for (beads, refusal) in [
        (vec![], ArticleError::NoBeads { thread: 1 }),
        (
            vec![bead(1, whole), bead(2, whole)],
            ArticleError::NoSuchPage {
                thread: 1,
                bead: 1,
                page: 2,
            },
        ),
        (
            vec![bead(1, [5.0, 5.0, 5.0, 9.0])],
            ArticleError::NoArea { thread: 1, bead: 0 },
        ),
        (
            vec![bead(1, [0.0, 0.0, f64::INFINITY, 9.0])],
            ArticleError::NoArea { thread: 1, bead: 0 },
        ),
    ] {
        let refused = editor.set_article_threads(&[sound.clone(), with(beads)]);
        assert_eq!(refused, Err(refusal));
        assert_eq!(editor.revision(), revision, "nothing is changed");
    }
}

#[test]
fn beads_that_do_not_go_round_are_read_as_far_as_they_go() {
    // The first article's second bead leads back to itself, the second's is on no
    // page, one of the third's is the first's, the fourth names no bead, and the first is
    // listed again.
    let bead = |thread: u32, next: u32, page: u32| {
        format!("<< /T {thread} 0 R /N {next} 0 R /V {next} 0 R /P {page} 0 R /R [90 10 10 90] >>")
            .into_bytes()
    };
    let pdf = raw_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R /Threads [4 0 R 5 0 R 6 0 R 7 0 R 4 0 R] >>".to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Resources << >> >>".to_vec(),
        b"<< /F 8 0 R /I << /Title (Loops) >> >>".to_vec(),
        b"<< /F 10 0 R /I << /Title (Is nowhere) >> >>".to_vec(),
        b"<< /F 12 0 R >>".to_vec(),
        b"<< /Type /Thread >>".to_vec(),
        bead(4, 9, 3),
        bead(4, 9, 3),
        bead(5, 11, 1),
        bead(5, 10, 3),
        bead(6, 8, 3),
    ]);
    let document = Document::open(pdf).expect("it opens");
    let read = document.article_threads();
    let titles = read.iter().map(|article| article.info.title.as_deref());
    let beads = read.iter().map(|article| article.beads.len());
    assert_eq!(
        titles.zip(beads).collect::<Vec<_>>(),
        [
            (Some("Loops"), 2),
            (Some("Is nowhere"), 1),
            (None, 1),
            (None, 0),
        ]
    );
    let place = Rect {
        x0: 10.0,
        y0: 10.0,
        x1: 90.0,
        y1: 90.0,
    };
    let every = read.iter().flat_map(|article| &article.beads);
    assert!(every.copied().all(|bead| bead
        == Bead {
            page: 0,
            rect: place
        }));
    let warnings = document.warnings();
    let said = |kind: WarningKind| {
        warnings
            .iter()
            .filter(|warning| warning.kind == kind)
            .count()
    };
    assert_eq!(said(WarningKind::BeadUnplaced), 1);
    assert_eq!(said(WarningKind::ArticleBroken), 4);
}

/// 7.3.10: each value may be an object of its own, and what is named by a reference one that
/// leads on to another. All of them go with the articles.
#[test]
fn articles_whose_values_stand_apart_are_read_and_taken_out() {
    let pdf = raw_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R /Threads 4 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Resources << >> \
           /B 15 0 R >>"
            .to_vec(),
        // The one thread, by two names.
        b"[5 0 R 6 0 R]".to_vec(),
        b"6 0 R".to_vec(),
        b"<< /F 7 0 R /I 9 0 R >>".to_vec(),
        b"8 0 R".to_vec(),
        b"<< /T 5 0 R /N 10 0 R /V 10 0 R /P 12 0 R /R 13 0 R >>".to_vec(),
        b"<< /Title 14 0 R >>".to_vec(),
        b"11 0 R".to_vec(),
        b"<< /T 6 0 R /N 7 0 R /V 8 0 R /P 3 0 R /R [10 10 90 90] >>".to_vec(),
        b"3 0 R".to_vec(),
        b"[16 0 R 10 90 90]".to_vec(),
        b"(Apart)".to_vec(),
        b"[7 0 R 10 0 R]".to_vec(),
        b"10".to_vec(),
    ]);
    let document = Document::open(pdf).expect("it opens");
    let read = document.article_threads();
    let place = bead(0, [10.0, 10.0, 90.0, 90.0]);
    let expected = ArticleThread {
        info: Metadata {
            title: Some("Apart".to_string()),
            ..Metadata::default()
        },
        beads: vec![place, place],
    };
    assert_eq!(read, [expected]);
    let said = document.warnings();
    let said: Vec<WarningKind> = said.iter().map(|warning| warning.kind).collect();
    assert_eq!(said, [WarningKind::ArticleBroken]);

    let mut editor = document.editor();
    editor.set_article_threads(&[]).expect("they are taken out");
    for num in 4..=16 {
        let left = editor.get(ObjRef { num, gen: 0 });
        assert!(left.as_ref().is_none_or(Object::is_null), "{num}: {left:?}");
    }
}
