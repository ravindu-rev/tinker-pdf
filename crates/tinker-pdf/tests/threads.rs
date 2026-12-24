//! What leads a reader through a document: its article threads, and what its
//! pages do in a presentation (12.4.3, 12.4.4; `docs/features/editing.md`,
//! *Articles* and *Presentations*).

mod render_support;
mod written_support;

use render_support::raw_pdf;
use tinker_pdf::{
    transitions, ArticleError, ArticleThread, Bead, Bitmap, Dict, Document, DocumentBuilder,
    DocumentEditor, Metadata, ObjRef, Object, PageTransition, PixelFormat, Rect, RenderOptions,
    RenderWarning, TransitionDirection, TransitionLines, TransitionMotion, TransitionStyle,
    Trapped, WarningKind, WriteMode, WriteOptions,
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

/// Every transition that Table 162 has: each style with each thing it goes by.
fn transitions() -> Vec<TransitionStyle> {
    use TransitionDirection::{
        BottomToTop, LeftToRight, RightToLeft, TopLeftToBottomRight, TopToBottom,
    };
    use TransitionLines::{Horizontal, Vertical};
    use TransitionMotion::{Inward, Outward};
    let mut all = vec![
        TransitionStyle::Dissolve,
        TransitionStyle::Replace,
        TransitionStyle::Fade,
    ];
    for lines in [Horizontal, Vertical] {
        all.push(TransitionStyle::Blinds { lines });
        for motion in [Inward, Outward] {
            all.push(TransitionStyle::Split { lines, motion });
        }
    }
    for direction in [LeftToRight, BottomToTop, RightToLeft, TopToBottom] {
        all.push(TransitionStyle::Wipe { direction });
    }
    for direction in [LeftToRight, TopToBottom, TopLeftToBottomRight] {
        all.push(TransitionStyle::Glitter { direction });
    }
    for direction in [LeftToRight, TopToBottom] {
        all.push(TransitionStyle::Push { direction });
        all.push(TransitionStyle::Cover { direction });
        all.push(TransitionStyle::Uncover { direction });
    }
    for motion in [Inward, Outward] {
        all.push(TransitionStyle::Box { motion });
        for direction in [None, Some(LeftToRight), Some(TopToBottom)] {
            for (scale, opaque) in [(1.0, false), (0.25, true), (2.5, false), (0.333, true)] {
                all.push(TransitionStyle::Fly {
                    motion,
                    direction,
                    scale,
                    opaque,
                });
            }
        }
    }
    all
}

/// Each style of a transition, with each thing it goes by, is read from the page it is
/// written to as it was written, with how long it takes and how long the page stays, and
/// is gone from it once it is taken out (12.4.4).
#[test]
fn transitions_read_back_as_written() {
    let styles = transitions();
    let mut builder = DocumentBuilder::new();
    for _ in &styles {
        builder.add_page(40.0, 20.0, |_| {});
    }
    let input = builder.finish();
    let document = Document::open(input.clone()).expect("it opens");
    let mut editor = document.editor();
    let durations = [0.0, 0.5, 1.0, 0.0625, 12.0];
    let mut expected = Vec::new();
    for ((index, style), duration) in (0..).zip(&styles).zip(durations.iter().cycle()) {
        let transition = PageTransition {
            style: *style,
            duration: *duration,
        };
        let stays = (index % 3 > 0).then_some(f64::from(index) / 8.0);
        assert!(
            editor.set_page_transition(index, Some(&transition)),
            "{style:?}"
        );
        assert!(editor.set_page_duration(index, stays));
        expected.push((Some(transition), stays));
    }
    let of = |document: &Document| -> Vec<(Option<PageTransition>, Option<f64>)> {
        let pages = (0..document.page_count()).filter_map(|page| document.page(page));
        pages
            .map(|page| (page.transition(), page.display_duration()))
            .collect()
    };
    assert_eq!(of(&document), vec![(None, None); styles.len()]);
    for mode in [WriteMode::Rewrite, WriteMode::Incremental] {
        let options = WriteOptions {
            mode,
            ..WriteOptions::default()
        };
        let bytes = editor.save(&options);
        let saved = written_support::rewritten("transitions", &input, bytes.clone());
        assert_eq!(of(&saved), expected, "{mode:?}");

        let mut editor = saved.editor();
        for index in 0..saved.page_count() {
            assert!(editor.set_page_transition(index, None));
            assert!(editor.set_page_duration(index, None));
        }
        let gone = written_support::rewritten("no transitions", bytes, editor.save(&options));
        assert_eq!(of(&gone), vec![(None, None); styles.len()], "{mode:?}");
        assert!(gone.editor().object_at("/Root/Pages/Kids/0/Trans").is_err());
    }
}

/// A transition is what Table 162 says of its dictionary: each entry where the table has it
/// for the style, its default where the dictionary has none or what is none, and an effect
/// that no style is as the page put in the place of the other.
#[test]
fn a_transition_is_read_as_the_table_has_it() {
    use TransitionDirection::{LeftToRight, RightToLeft, TopLeftToBottomRight, TopToBottom};
    use TransitionLines::{Horizontal, Vertical};
    use TransitionMotion::{Inward, Outward};
    let all = [
        ("<< >>", TransitionStyle::Replace, 1.0),
        ("<< /S /R /D 3 /Di 90 >>", TransitionStyle::Replace, 3.0),
        ("<< /S /Swirl /D 0.25 >>", TransitionStyle::Replace, 0.25),
        (
            "<< /S /Split /Dm /V /M /O /D -1 >>",
            TransitionStyle::Split {
                lines: Vertical,
                motion: Outward,
            },
            1.0,
        ),
        (
            "<< /S /Split /Dm /Both /M /None /D (2) >>",
            TransitionStyle::Split {
                lines: Horizontal,
                motion: Inward,
            },
            1.0,
        ),
        (
            "<< /S /Blinds >>",
            TransitionStyle::Blinds { lines: Horizontal },
            1.0,
        ),
        (
            "<< /S /Box /M /O >>",
            TransitionStyle::Box { motion: Outward },
            1.0,
        ),
        (
            "<< /S /Wipe /Di 180.0 >>",
            TransitionStyle::Wipe {
                direction: RightToLeft,
            },
            1.0,
        ),
        (
            "<< /S /Wipe /Di 45 >>",
            TransitionStyle::Wipe {
                direction: LeftToRight,
            },
            1.0,
        ),
        ("<< /S /Dissolve /D 0 >>", TransitionStyle::Dissolve, 0.0),
        (
            "<< /S /Glitter /Di 315 >>",
            TransitionStyle::Glitter {
                direction: TopLeftToBottomRight,
            },
            1.0,
        ),
        (
            "<< /S /Fly >>",
            TransitionStyle::Fly {
                motion: Inward,
                direction: Some(LeftToRight),
                scale: 1.0,
                opaque: false,
            },
            1.0,
        ),
        (
            "<< /S /Fly /M /O /Di /None /SS 0.5 /B true >>",
            TransitionStyle::Fly {
                motion: Outward,
                direction: None,
                scale: 0.5,
                opaque: true,
            },
            1.0,
        ),
        (
            "<< /S /Fly /Di /Up /SS 0 /B 1 >>",
            TransitionStyle::Fly {
                motion: Inward,
                direction: Some(LeftToRight),
                scale: 1.0,
                opaque: false,
            },
            1.0,
        ),
        (
            "<< /S /Push /Di 270 >>",
            TransitionStyle::Push {
                direction: TopToBottom,
            },
            1.0,
        ),
        (
            "<< /S /Cover >>",
            TransitionStyle::Cover {
                direction: LeftToRight,
            },
            1.0,
        ),
        (
            "<< /S /Uncover /Di 270 >>",
            TransitionStyle::Uncover {
                direction: TopToBottom,
            },
            1.0,
        ),
        ("<< /S /Fade >>", TransitionStyle::Fade, 1.0),
    ];
    let kids: Vec<String> = (0..all.len())
        .map(|page| format!("{} 0 R", page + 3))
        .collect();
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        format!(
            "<< /Type /Pages /Count {} /Kids [{}] /MediaBox [0 0 40 20] >>",
            all.len(),
            kids.join(" ")
        )
        .into_bytes(),
    ];
    for (stated, ..) in &all {
        objects
            .push(format!("<< /Type /Page /Parent 2 0 R /Dur -1 /Trans {stated} >>").into_bytes());
    }
    let document = Document::open(raw_pdf(&objects)).expect("it opens");
    for (index, (stated, style, duration)) in (0..).zip(&all) {
        let page = document.page(index).expect("it is there");
        let transition = page.transition().expect("it has one");
        assert_eq!(
            (transition.style, transition.duration),
            (*style, *duration),
            "{stated}"
        );
        assert_eq!(page.display_duration(), None);
    }
}

/// A transition that Table 162 does not have, a time that is none and a page there is not
/// are refused, and nothing is written.
#[test]
fn a_transition_that_is_none_is_refused() {
    use TransitionDirection::{BottomToTop, RightToLeft, TopLeftToBottomRight};
    let mut builder = DocumentBuilder::new();
    builder.add_page(40.0, 20.0, |_| {});
    let mut editor = Document::open(builder.finish()).expect("it opens").editor();
    let of = |style| PageTransition {
        style,
        ..PageTransition::default()
    };
    let fly = |direction, scale| TransitionStyle::Fly {
        motion: TransitionMotion::Inward,
        direction,
        scale,
        opaque: false,
    };
    for style in [
        TransitionStyle::Wipe {
            direction: TopLeftToBottomRight,
        },
        TransitionStyle::Glitter {
            direction: BottomToTop,
        },
        TransitionStyle::Push {
            direction: RightToLeft,
        },
        TransitionStyle::Cover {
            direction: BottomToTop,
        },
        TransitionStyle::Uncover {
            direction: TopLeftToBottomRight,
        },
        fly(Some(RightToLeft), 1.0),
        fly(None, 0.0),
        fly(None, f64::NAN),
        fly(None, f64::INFINITY),
    ] {
        assert!(
            !editor.set_page_transition(0, Some(&of(style))),
            "{style:?}"
        );
    }
    for duration in [-1.0, f64::NAN, f64::INFINITY] {
        let transition = PageTransition {
            duration,
            ..PageTransition::default()
        };
        assert!(!editor.set_page_transition(0, Some(&transition)));
        assert!(!editor.set_page_duration(0, Some(duration)));
    }
    assert!(!editor.set_page_transition(1, Some(&PageTransition::default())));
    assert!(!editor.set_page_duration(1, None));
    assert!(editor.set_page_transition(0, None) && editor.set_page_duration(0, None));
    assert!(!editor.is_dirty());
}

/// Two pages of `width` by `height` pixels, each of a colour of its own: both the same
/// but in one part, which is wide of the middle, with holes that are not in one place and
/// pixels that are drawn half.
fn two_pages(width: u32, height: u32) -> Document {
    let mut builder = DocumentBuilder::new();
    for page in 0..2 {
        let mut content = String::new();
        for (x, y) in (0..height).flat_map(|y| (0..width).map(move |x| (x, y))) {
            let is_in = (width / 4..width - 2).contains(&x) && (1..height / 2 + 1).contains(&y);
            let is_other = is_in && (x + 2 * y) % 5 != 0;
            let (own, number) = if is_other { (page, page + 1) } else { (0, 0) };
            if is_other && (3 * x + y + own) % 11 == 0 {
                continue;
            }
            let place = y * width + x + 1000 * number;
            let bytes = [place % 256, place / 256 * 19, place * 83 % 256];
            let [red, green, blue] = bytes.map(|byte| f64::from(byte) / 255.0);
            let row = height - 1 - y;
            let wide = if (x + 5 * y + own) % 7 == 0 { 0.5 } else { 1.0 };
            content += &format!("{red:.4} {green:.4} {blue:.4} rg {x} {row} {wide} 1 re f\n");
        }
        builder.add_page(f64::from(width), f64::from(height), |page| {
            page.raw(content.as_bytes());
        });
    }
    Document::open(builder.finish()).expect("it opens")
}

/// What a pixel of a frame has: a pixel of one of the pages, or of both as much as there
/// is of each.
#[derive(Clone, Copy, Debug)]
enum Has {
    Old(i64, i64),
    New(i64, i64),
    Both,
}

/// One frame of a transition as `docs/features/rendering.md`, *Transitions*, has it: `at`
/// of the `of` steps are over, on a screen of `width` by `height`.
#[derive(Clone, Copy)]
struct Told {
    width: i64,
    height: i64,
    at: i64,
    of: i64,
}

impl Told {
    /// How many of `whole` things that are over one after another are over: each is once
    /// the steps have come to its end.
    fn over(&self, whole: i64) -> i64 {
        (0..whole)
            .filter(|thing| (thing + 1) * self.of <= whole * self.at)
            .count() as i64
    }

    /// Where something is that goes from `from` to `to`.
    fn between(&self, from: i64, to: i64) -> i64 {
        from + (to - from).signum() * self.over((to - from).abs())
    }

    /// The way that something goes to `direction` over the screen, and how far along a
    /// pixel is.
    fn way(&self, direction: TransitionDirection, x: i64, y: i64) -> (i64, i64) {
        let (width, height) = (self.width, self.height);
        match direction {
            TransitionDirection::LeftToRight => (width, x),
            TransitionDirection::RightToLeft => (width, width - 1 - x),
            TransitionDirection::TopToBottom => (height, y),
            TransitionDirection::BottomToTop => (height, height - 1 - y),
            TransitionDirection::TopLeftToBottomRight => {
                (2 * width * height, x * height + y * width)
            }
        }
    }

    /// Whether the lines of a split have gone over what is `along` of `side`. From the
    /// edges in they take the rows from either end by turns, the first of them first; from
    /// the middle out the last that they take are the last row and then the first.
    fn is_split(&self, along: i64, side: i64, motion: TransitionMotion) -> bool {
        let (before, after) = (along, side - 1 - along);
        let gone = self.over(side);
        match motion {
            TransitionMotion::Inward => (2 * before).min(2 * after + 1) < gone,
            TransitionMotion::Outward => (2 * before + 1).min(2 * after) >= side - gone,
        }
    }

    /// The number of a pixel in the order in which its square of 64 by 64 goes. That in a
    /// square is four times the one in the quarter it is in, and the quarter's own: 0 and 2
    /// over 3 and 1.
    fn place(x: i64, y: i64) -> i64 {
        fn ordered(x: i64, y: i64, side: i64) -> i64 {
            if side == 1 {
                return 0;
            }
            let half = side / 2;
            let quarter = [[0, 2], [3, 1]][(y / half) as usize][(x / half) as usize];
            4 * ordered(x % half, y % half, half) + quarter
        }
        ordered(x % 64, y % 64, 64)
    }

    /// What each pixel has, by its column and its row; `other` says of each whether it is
    /// not the same on the two pages.
    fn effect<'t>(
        &'t self,
        style: &TransitionStyle,
        other: &'t [bool],
    ) -> Box<dyn Fn(i64, i64) -> Has + 't> {
        let (width, height) = (self.width, self.height);
        if self.at == 0 {
            return Box::new(Has::Old);
        }
        if self.at >= self.of {
            return Box::new(Has::New);
        }
        let which = |is_new: bool, x: i64, y: i64| match is_new {
            true => Has::New(x, y),
            false => Has::Old(x, y),
        };
        let steps = |direction: TransitionDirection| match direction {
            TransitionDirection::LeftToRight => (1, 0),
            TransitionDirection::RightToLeft => (-1, 0),
            TransitionDirection::TopToBottom => (0, 1),
            TransitionDirection::BottomToTop => (0, -1),
            TransitionDirection::TopLeftToBottomRight => (1, 1),
        };
        let is_on = move |x: i64, y: i64| (0..width).contains(&x) && (0..height).contains(&y);
        // The corner of a page that slides, in from one side of the screen or out to the
        // other.
        let slides = |direction: TransitionDirection, comes: bool| {
            let (x, y) = steps(direction);
            let far = [x * width, y * height];
            far.map(|far| {
                if comes {
                    self.between(-far, 0)
                } else {
                    self.between(0, far)
                }
            })
        };
        match *style {
            TransitionStyle::Replace => Box::new(Has::New),
            TransitionStyle::Fade => Box::new(|_, _| Has::Both),
            TransitionStyle::Split { lines, motion } => Box::new(move |x, y| {
                let is_new = match lines {
                    TransitionLines::Horizontal => self.is_split(y, height, motion),
                    TransitionLines::Vertical => self.is_split(x, width, motion),
                };
                which(is_new, x, y)
            }),
            TransitionStyle::Box { motion } => Box::new(move |x, y| {
                let both = [
                    self.is_split(y, height, motion),
                    self.is_split(x, width, motion),
                ];
                let is_new = match motion {
                    TransitionMotion::Inward => both.contains(&true),
                    TransitionMotion::Outward => !both.contains(&false),
                };
                which(is_new, x, y)
            }),
            TransitionStyle::Blinds { lines } => Box::new(move |x, y| {
                let (along, side) = match lines {
                    TransitionLines::Horizontal => (y, height),
                    TransitionLines::Vertical => (x, width),
                };
                let edge = |blind: i64| blind * side / 8;
                let blind = (0..8).find(|blind| (edge(*blind)..edge(blind + 1)).contains(&along));
                let blind = blind.expect("a row is in one of them");
                let wide = edge(blind + 1) - edge(blind);
                which(along - edge(blind) < self.over(wide), x, y)
            }),
            TransitionStyle::Wipe { direction } => {
                let gone = self.over(self.way(direction, 0, 0).0);
                Box::new(move |x, y| which(self.way(direction, x, y).1 < gone, x, y))
            }
            TransitionStyle::Dissolve => {
                let gone = self.over(4096);
                Box::new(move |x, y| which(Told::place(x, y) < gone, x, y))
            }
            TransitionStyle::Glitter { direction } => {
                let way = self.way(direction, 0, 0).0;
                let band = (way + 3) / 4;
                let front = self.over(way + band);
                Box::new(move |x, y| {
                    let behind = front - self.way(direction, x, y).1;
                    which(Told::place(x, y) * band < 4096 * behind, x, y)
                })
            }
            TransitionStyle::Push { direction } => {
                let ([new_x, new_y], [old_x, old_y]) =
                    (slides(direction, true), slides(direction, false));
                Box::new(move |x, y| {
                    if is_on(x - new_x, y - new_y) {
                        Has::New(x - new_x, y - new_y)
                    } else if is_on(x - old_x, y - old_y) {
                        Has::Old(x - old_x, y - old_y)
                    } else {
                        Has::New(x, y)
                    }
                })
            }
            TransitionStyle::Cover { direction } => {
                let [new_x, new_y] = slides(direction, true);
                Box::new(move |x, y| match is_on(x - new_x, y - new_y) {
                    true => Has::New(x - new_x, y - new_y),
                    false => Has::Old(x, y),
                })
            }
            TransitionStyle::Uncover { direction } => {
                let [old_x, old_y] = slides(direction, false);
                Box::new(move |x, y| match is_on(x - old_x, y - old_y) {
                    true => Has::Old(x - old_x, y - old_y),
                    false => Has::New(x, y),
                })
            }
            TransitionStyle::Fly {
                motion,
                direction,
                scale,
                opaque,
            } => {
                let is_other = move |x: i64, y: i64| other[(y * width + x) as usize];
                let columns = (0..width).filter(|x| (0..height).any(|y| is_other(*x, y)));
                let rows = (0..height).filter(|y| (0..width).any(|x| is_other(x, *y)));
                let ends = |of: Vec<i64>| (of[0], of[of.len() - 1] + 1);
                let (across, down) = (ends(columns.collect()), ends(rows.collect()));
                let is_in = motion == TransitionMotion::Inward;
                let far = (scale * 4096.0).round() as i64;
                let size = match is_in {
                    true => self.between(far, 4096),
                    false => self.between(4096, far),
                };
                // Where the edge is of what flies that is at `at` in its place, twice 4096
                // times, drawn `size` large about its middle and `moved` from there.
                let edge = |(from, to): (i64, i64), at: i64, size: i64, moved: i64| {
                    (from + to) * 4096 + (2 * at - from - to) * size + 2 * 4096 * moved
                };
                let moved = |ends: (i64, i64), side: i64, step: i64| {
                    if step == 0 {
                        return 0;
                    }
                    // The fewest pixels that have it off the screen, as large as it is there.
                    let is_before = (step > 0) == is_in;
                    let is_off = |away: &i64| match is_before {
                        true => edge(ends, ends.1, far, *away) <= 0,
                        false => edge(ends, ends.0, far, *away) >= 2 * 4096 * side,
                    };
                    let sign = if is_before { -1 } else { 1 };
                    let off = (0..)
                        .map(|away: i64| sign * away)
                        .find(is_off)
                        .expect("there is one");
                    match is_in {
                        true => self.between(off, 0),
                        false => self.between(0, off),
                    }
                };
                let (step_x, step_y) = direction.map_or((0, 0), steps);
                let moved_x = moved(across, width, step_x);
                let moved_y = moved(down, height, step_y);
                // The one that has the middle of a pixel in it.
                let one = move |ends: (i64, i64), at: i64, moved: i64| {
                    let middle = 4096 * (2 * at + 1);
                    (ends.0..ends.1).find(|one| {
                        let from = edge(ends, *one, size, moved);
                        (from..edge(ends, one + 1, size, moved)).contains(&middle)
                    })
                };
                Box::new(move |x, y| {
                    let flies = one(across, x, moved_x).zip(one(down, y, moved_y));
                    match (flies.filter(|(x, y)| opaque || is_other(*x, *y)), is_in) {
                        (Some((x, y)), true) => Has::New(x, y),
                        (Some((x, y)), false) => Has::Old(x, y),
                        (None, true) => Has::Old(x, y),
                        (None, false) => Has::New(x, y),
                    }
                })
            }
        }
    }

    /// The whole frame, from the bytes of the pages.
    fn drawn(&self, style: &TransitionStyle, old: &Bitmap, new: &Bitmap) -> Vec<u8> {
        let bytes = old.components();
        let pixel = |page: &Bitmap, x: i64, y: i64| -> Vec<u8> {
            let from = y as usize * page.stride + x as usize * bytes;
            page.data[from..from + bytes].to_vec()
        };
        let places: Vec<(i64, i64)> = (0..self.height)
            .flat_map(|y| (0..self.width).map(move |x| (x, y)))
            .collect();
        let is_other = |(x, y): &(i64, i64)| pixel(old, *x, *y) != pixel(new, *x, *y);
        let other: Vec<bool> = places.iter().map(is_other).collect();
        let effect = self.effect(style, &other);
        let mut drawn = Vec::new();
        for (x, y) in places {
            drawn.extend(match effect(x, y) {
                Has::Old(x, y) => pixel(old, x, y),
                Has::New(x, y) => pixel(new, x, y),
                Has::Both => self.faded(old, &pixel(old, x, y), &pixel(new, x, y)),
            });
        }
        drawn
    }

    /// Each component the mean of what the two pages have, the old one counting for the
    /// steps to come and the new one for those over, and a colour for how opaque it is
    /// too: the nearest number there is, and the greater of two that are as near.
    fn faded(&self, like: &Bitmap, old: &[u8], new: &[u8]) -> Vec<u8> {
        let wide = like.format.is_wide();
        let values = |pixel: &[u8]| -> Vec<i128> {
            let one = |bytes: &[u8]| {
                let add = |value: i128, byte: &u8| value * 256 + i128::from(*byte);
                bytes.iter().fold(0, add)
            };
            pixel.chunks(if wide { 2 } else { 1 }).map(one).collect()
        };
        let (old, new) = (values(old), values(new));
        let (left, over) = (i128::from(self.of - self.at), i128::from(self.at));
        let is_straight = like.format.has_alpha() && !like.premultiplied;
        let alpha = old.len() - 1;
        let mean = |index: usize| {
            let (old_part, new_part) = match is_straight && index != alpha {
                true => (left * old[alpha], over * new[alpha]),
                false => (left, over),
            };
            let whole = old_part + new_part;
            let sum = old[index] * old_part + new[index] * new_part;
            if whole == 0 {
                return 0;
            }
            (2 * sum + whole) / (2 * whole)
        };
        let means = (0..old.len()).map(mean);
        match wide {
            true => means.flat_map(|mean| (mean as u16).to_be_bytes()).collect(),
            false => means.map(|mean| mean as u8).collect(),
        }
    }
}

/// Every frame of every transition is what `docs/features/rendering.md` says of its style,
/// worked out here pixel by pixel from the two pages as they are rendered: on a screen that
/// is no number of blinds high or wide and on one lower than there are blinds, whichever
/// way it goes, in light and in grey, straight and multiplied by the alpha, and at a byte
/// and at two a component (12.4.4).
#[test]
fn frames_equal_the_effect() {
    let of = |format, transparent, premultiplied| RenderOptions {
        format,
        transparent,
        premultiplied,
        ..RenderOptions::default()
    };
    let looks = [
        of(PixelFormat::Rgba8, true, false),
        of(PixelFormat::Rgba8, true, true),
        of(PixelFormat::Gray8, false, false),
        of(PixelFormat::Rgba16, true, false),
        of(PixelFormat::Bgr8, false, false),
    ];
    // Those the table has, and each that goes somewhere to where the table does not have
    // it go, which is read as a document says it.
    let mut styles = transitions();
    for direction in TransitionDirection::ALL {
        let motion = TransitionMotion::Outward;
        styles.extend([
            TransitionStyle::Wipe { direction },
            TransitionStyle::Glitter { direction },
            TransitionStyle::Push { direction },
            TransitionStyle::Cover { direction },
            TransitionStyle::Uncover { direction },
        ]);
        for motion in [TransitionMotion::Inward, motion] {
            styles.push(TransitionStyle::Fly {
                motion,
                direction: Some(direction),
                scale: 0.75,
                opaque: false,
            });
        }
    }
    for ((width, height), steps) in [((37, 23), 6), ((67, 5), 13)] {
        let document = two_pages(width, height);
        for (look, options) in looks.iter().enumerate() {
            let [old, new] = [0, 1].map(|page| {
                let page = document.page(page).expect("a page");
                page.render(options)
            });
            assert_eq!((old.width, old.height), (width, height));
            for style in &styles {
                // A pixel of one page is that whatever it is made of.
                if look > 0 && *style != TransitionStyle::Fade {
                    continue;
                }
                for at in 0..=steps {
                    let told = Told {
                        width: i64::from(width),
                        height: i64::from(height),
                        at: i64::from(at),
                        of: i64::from(steps),
                    };
                    let frame = transitions::frame(style, &old, &new, at, steps);
                    let frame = frame.expect("two pictures of one size");
                    assert_eq!((frame.width, frame.height), (width, height));
                    assert_eq!((frame.format, &frame.space), (old.format, &old.space));
                    assert_eq!(frame.premultiplied, old.premultiplied);
                    assert_eq!(frame.stride, old.components() * width as usize);
                    assert!(
                        frame.data == told.drawn(style, &old, &new),
                        "{style:?}, {at} of {steps} on {width} by {height}, {:?}",
                        options.format
                    );
                }
            }
        }
    }
}

/// A frame is of two pages rendered alike, and has the warnings of those it shows.
#[test]
fn a_frame_is_of_two_pages_that_are_alike() {
    let document = two_pages(12, 8);
    let render =
        |page: u32, options: &RenderOptions| document.page(page).expect("a page").render(options);
    let plain = RenderOptions::default();
    let (mut old, mut new) = (render(0, &plain), render(1, &plain));
    let warning = |name: &str| RenderWarning::HiddenOptionalContent {
        layer: name.to_string(),
    };
    (old.warnings, new.warnings) = (vec![warning("old")], vec![warning("new")]);
    let wipe = TransitionStyle::Wipe {
        direction: TransitionDirection::LeftToRight,
    };
    let frame = |at: u32, of: u32| transitions::frame(&wipe, &old, &new, at, of).expect("a frame");
    assert_eq!(frame(0, 2).warnings, [warning("old")]);
    assert_eq!(frame(1, 2).warnings, [warning("old"), warning("new")]);
    assert_eq!(frame(2, 2).warnings, [warning("new")]);
    assert_eq!(frame(0, 0).data, new.data, "no steps are over at once");
    assert_eq!(frame(9, 3).data, new.data);

    // Rows that are farther from each other than they are long.
    let mut apart = old.clone();
    let rows = old.data.chunks(old.stride);
    apart.data = rows
        .flat_map(|row| [row, [7; 5].as_slice()].concat())
        .collect();
    apart.stride += 5;
    let of_these = transitions::frame(&wipe, &apart, &new, 1, 2).expect("a frame");
    assert_eq!(
        (of_these.stride, of_these.data),
        (old.stride, frame(1, 2).data)
    );

    let larger = RenderOptions {
        scale: 2.0,
        ..RenderOptions::default()
    };
    let grey = RenderOptions {
        format: PixelFormat::Gray8,
        ..RenderOptions::default()
    };
    let mut short = new.clone();
    short.data.pop();
    for unlike in [render(1, &larger), render(1, &grey), short] {
        assert!(transitions::frame(&wipe, &old, &unlike, 1, 2).is_none());
        assert!(transitions::frame(&wipe, &unlike, &new, 1, 2).is_none());
    }
}
