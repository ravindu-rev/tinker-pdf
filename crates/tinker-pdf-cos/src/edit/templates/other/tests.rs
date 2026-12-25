//! Pages of templates that are in another document.

use super::super::tests::{at, document, editor, holds, kept, names, renamed, shows, written};
use super::super::{LaidTemplate, MadePage, MadePages, MadeTemplate, SkippedWidget, Unlaid};
use super::*;
use crate::edit::WidgetDefect;

/// `laid`, which is in the other document at this place.
fn of(other: usize, laid: LaidTemplate) -> LaidTemplate {
    LaidTemplate {
        other: Some(other),
        ..laid
    }
}

/// The page at `number` that is made of one template.
fn page(number: u32, prefix: &str, scripts: usize) -> MadePage {
    MadePage {
        page: Some(at(number)),
        templates: vec![Ok(MadeTemplate {
            prefix: prefix.to_owned(),
            scripts,
            moved: Vec::new(),
        })],
    }
}

#[track_caller]
fn is_written(editor: &DocumentEditor, expected: &[(u32, &str)]) {
    for (number, expected) in expected {
        assert_eq!(written(editor, *number), *expected, "{number}");
    }
}

/// A document with a form of one field to fill in, whose text is in a face that is called `Helv`,
/// and a page that shows it.
fn a_form() -> DocumentEditor {
    editor(&[
        (
            1,
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [6 0 R] /CO [6 0 R] \
             /DA (/Helv 0 Tf 0 g) /DR << /Font 7 0 R >> >> >>",
        ),
        (
            2,
            "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 90 90] >>",
        ),
        (3, "<< /Type /Page /Parent 2 0 R /Annots [6 0 R] >>"),
        (
            6,
            "<< /Subtype /Widget /P 3 0 R /Rect [0 0 40 10] /T (total) /FT /Tx /V (7) >>",
        ),
        (7, "<< /Helv 8 0 R >>"),
        (8, "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>"),
    ])
}

/// A document of two templates, `K` (4) and `L` (6), of a page (3) that is none, and of the
/// further `objects`, whose form says `rest` too.
fn another(rest: &str, objects: &[(u32, &str)]) -> TemplateSource {
    let form = format!("<< {rest} >>");
    let mut all = vec![
        (
            1,
            "<< /Type /Catalog /Pages 2 0 R /AcroForm 5 0 R \
             /Names << /Templates << /Names [(K) 4 0 R (L) 6 0 R] >> >> >>",
        ),
        (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
        (5, form.as_str()),
        (8, "<< /Type /Font /Subtype /Type1 /BaseFont /Courier >>"),
        (
            9,
            "<< /Subtype /Form /BBox [0 0 9 9] /Length 1 >>\nstream\nn\nendstream",
        ),
    ];
    all.extend_from_slice(objects);
    TemplateSource::new(&document(&all))
}

/// One whose page has a field (20) and a note (21) that are on neither template. On `K` are a
/// field to fill in (10), a button that does something to it and to those (11), a link to `L`
/// (12), a field that is calculated from the first (13) and one that is signed (14); and on `L`
/// a link back to `K`, and then to the page (16). Its form says `defaults` for all its fields.
fn of_what_is_named(defaults: &str, objects: &[(u32, &str)]) -> TemplateSource {
    let form = format!(
        "/Fields [10 0 R 11 0 R 13 0 R 14 0 R 20 0 R] /CO [13 0 R 10 0 R] /SigFlags 3 {defaults}"
    );
    let mut all = vec![
        (
            3,
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 90 90] /Annots [20 0 R 21 0 R] >>",
        ),
        (
            4,
            "<< /Type /Template /MediaBox [0 0 90 90] /Contents 18 0 R /Resources 15 0 R \
             /Annots [10 0 R 11 0 R 12 0 R 13 0 R 14 0 R] /AA << /O 17 0 R >> >>",
        ),
        (
            6,
            "<< /Type /Template /MediaBox [0 0 90 90] /Annots [16 0 R] >>",
        ),
        (
            7,
            "<< /Type /Font /Subtype /Type1 /BaseFont /ZapfDingbats >>",
        ),
        (
            10,
            "<< /Subtype /Widget /P 4 0 R /Rect [0 0 40 10] /T (name) /FT /Tx /V (Ada) >>",
        ),
        (
            11,
            "<< /Subtype /Widget /P 4 0 R /Rect [0 20 9 29] /T (go) /FT /Btn /Ff 65536 /Q 1 \
             /DA (/Zapf 8 Tf) /A << /S /Hide /T [10 0 R 20 0 R (name) (else) 12 0 R 21 0 R] \
             /Next << /S /ResetForm /Fields [10 0 R 20 0 R 22 0 R 24 0 R] >> >> >>",
        ),
        (
            12,
            "<< /Subtype /Link /P 4 0 R /Rect [0 30 9 39] /Dest [6 0 R /Fit] >>",
        ),
        (
            13,
            "<< /Subtype /Widget /P 4 0 R /Rect [0 40 40 50] /T (sum) /FT /Tx \
             /AA << /C << /S /JavaScript /JS (this.getField\\(\"name\"\\)) >> >> >>",
        ),
        (
            14,
            "<< /Subtype /Widget /P 4 0 R /Rect [0 60 40 70] /T (sign) /FT /Sig /V 23 0 R >>",
        ),
        (15, "<< /Font << /F 8 0 R >> >>"),
        (
            16,
            "<< /Subtype /Link /P 6 0 R /Rect [0 0 9 9] /A << /S /GoTo /D [4 0 R /Fit] \
             /Next << /S /GoTo /D [3 0 R /Fit] >> >> >>",
        ),
        (17, "<< /S /Named /N /NextPage >>"),
        (18, "<< /Length 4 >>\nstream\nq Q \nendstream"),
        (
            20,
            "<< /Subtype /Widget /P 3 0 R /Rect [0 0 40 10] /T (note) /FT /Tx >>",
        ),
        (21, "<< /Subtype /Text /P 3 0 R /Rect [0 0 9 9] /T (Eve) >>"),
        // A field by another number, and none by this.
        (22, "10 0 R"),
        (23, "<< /Type /Sig /Contents <00> >>"),
        (24, "null"),
    ];
    all.extend_from_slice(objects);
    another(&form, &all)
}

const DEFAULTS: &str = "/DA (/Helv 9 Tf 1 g) /Q 2 /DR << /Font << /Helv 8 0 R /Zapf 7 0 R >> >>";

/// What a page has of a template that is in another document is copied, and once for all the
/// pages what it only names. What the form says there for all its fields each says here itself,
/// by the names that the default resources have here. A field that is not on the page is asked for
/// by its name, a link goes to the page that is made of the one it goes to, and what else is not
/// here is none.
#[test]
fn a_template_of_another_document_is_copied() {
    let mut editor = a_form();
    let mut others = [of_what_is_named(DEFAULTS, &[])];
    let pages = [
        vec![of(0, renamed(4, "K"))],
        vec![of(0, renamed(6, "L"))],
        vec![of(0, renamed(4, "K"))],
    ];
    let made = editor.make_pages(&pages, &mut others, &mut { usize::MAX });
    let expected = MadePages {
        pages: vec![
            page(100, "P2.K_0.", 1),
            page(101, "", 0),
            page(119, "P4.K_0.", 1),
        ],
        skipped: Vec::new(),
    };
    assert_eq!(made, expected);
    is_written(
        &editor,
        &[
            (
                1,
                "<</Type /Catalog/Pages 2 0 R/AcroForm <</Fields [6 0 R 102 0 R 117 0 R]\
                 /CO [6 0 R 107 0 R 104 0 R 123 0 R 120 0 R]/DA (/Helv 0 Tf 0 g)\
                 /DR <</Font <</Helv 8 0 R/Helv_1 112 0 R/Zapf 114 0 R>>>>/SigFlags 1>>>>",
            ),
            (102, "<</T (P2)/Kids [103 0 R]>>"),
            (
                103,
                "<</T (K_0)/Kids [104 0 R 105 0 R 107 0 R 108 0 R]/Parent 102 0 R>>",
            ),
            (
                100,
                "<</Type /Page/MediaBox [0 0 90 90]/Contents 110 0 R/Resources 111 0 R\
                 /AA <</O 109 0 R>>/TemplateInstantiated /K\
                 /Annots [104 0 R 105 0 R 106 0 R 107 0 R 108 0 R]>>",
            ),
            (
                104,
                "<</Subtype /Widget/P 100 0 R/Rect [0 0 40 10]/T (name)/FT /Tx/V (Ada)\
                 /DA (/Helv_1 9 Tf 1 g)/Q 2/Parent 103 0 R>>",
            ),
            (
                105,
                "<</Subtype /Widget/P 100 0 R/Rect [0 20 9 29]/T (go)/FT /Btn/Ff 65536/Q 1\
                 /DA (/Zapf 8 Tf)\
                 /A <</S /Hide/T [104 0 R (note) (P2.K_0.name) (else) 106 0 R null]\
                 /Next <</S /ResetForm/Fields [(P2.K_0.name) (note) (P2.K_0.name) 113 0 R]>>>>\
                 /Parent 103 0 R>>",
            ),
            (
                106,
                "<</Subtype /Link/P 100 0 R/Rect [0 30 9 39]/Dest [101 0 R /Fit]>>",
            ),
            (
                107,
                "<</Subtype /Widget/P 100 0 R/Rect [0 40 40 50]/T (sum)/FT /Tx\
                 /AA <</C <</S /JavaScript/JS (this.getField\\(\"name\"\\))>>>>\
                 /DA (/Helv_1 9 Tf 1 g)/Q 2/Parent 103 0 R>>",
            ),
            // One that is signed there is one to sign here.
            (
                108,
                "<</Subtype /Widget/P 100 0 R/Rect [0 60 40 70]/T (sign)/FT /Sig\
                 /DA (/Helv_1 9 Tf 1 g)/Q 2/Parent 103 0 R>>",
            ),
            (109, "<</S /Named/N /NextPage>>"),
            (110, "<</Length 4>>"),
            (111, "<</Font <</F 112 0 R>>>>"),
            (112, "<</Type /Font/Subtype /Type1/BaseFont /Courier>>"),
            (113, "null"),
            (114, "<</Type /Font/Subtype /Type1/BaseFont /ZapfDingbats>>"),
            (
                101,
                "<</Type /Page/MediaBox [0 0 90 90]/TemplateInstantiated /L/Annots [115 0 R]>>",
            ),
            (
                115,
                "<</Subtype /Link/P 101 0 R/Rect [0 0 9 9]/A <</S /GoTo/D [100 0 R /Fit]\
                 /Next <</S /GoTo/D [116 0 R /Fit]>>>>>>",
            ),
            (116, "null"),
            (
                119,
                "<</Type /Page/MediaBox [0 0 90 90]/Contents 110 0 R/Resources 111 0 R\
                 /AA <</O 125 0 R>>/TemplateInstantiated /K\
                 /Annots [120 0 R 121 0 R 122 0 R 123 0 R 124 0 R]>>",
            ),
            (
                122,
                "<</Subtype /Link/P 119 0 R/Rect [0 30 9 39]/Dest [101 0 R /Fit]>>",
            ),
            (125, "<</S /Named/N /NextPage>>"),
        ],
    );
    let expected_names = [
        "total",
        "P2.K_0.name",
        "P2.K_0.go",
        "P2.K_0.sum",
        "P2.K_0.sign",
        "P4.K_0.name",
        "P4.K_0.go",
        "P4.K_0.sum",
        "P4.K_0.sign",
    ];
    assert_eq!(names(&editor), expected_names);
    holds(&editor);

    // What the form there says is the same where it stands in objects of its own.
    let mut again = a_form();
    let apart = [
        (30, "(/Helv 9 Tf 1 g)"),
        (31, "2"),
        (32, "<< /Font 33 0 R >>"),
        (33, "<< /Helv 8 0 R /Zapf 7 0 R >>"),
    ];
    let mut others = [of_what_is_named("/DA 30 0 R /Q 31 0 R /DR 32 0 R", &apart)];
    let made = again.make_pages(&pages, &mut others, &mut { usize::MAX });
    assert_eq!(made, expected);
    for number in (1..9).chain(102..130) {
        let [here, there] = [&editor, &again].map(|editor| editor.get(at(number)));
        assert_eq!(here.is_some(), there.is_some(), "{number}");
        if here.is_some() {
            assert_eq!(
                written(&again, number),
                written(&editor, number),
                "{number}"
            );
        }
    }
}

/// What there is among the objects of these `numbers` that does something: an action, or a script.
fn does(editor: &DocumentEditor, numbers: impl Iterator<Item = u32>) -> Vec<String> {
    let there = numbers.filter(|number| editor.get(at(*number)).is_some());
    let there = there.map(|number| {
        let data = editor.stream_bytes(at(number)).unwrap_or_default();
        written(editor, number) + &String::from_utf8_lossy(&data)
    });
    let there = there.filter(|text| {
        let does = ["/S /", "/JS", "/OnInstantiate", "/Scripts", "script"];
        does.iter().any(|does| text.contains(does))
    });
    there.collect()
}

/// Of an idle document no page does anything here: whatever kind of action it has, where that is
/// one of its own objects or in what it shares with others, and by whatever number it is named.
/// The page has all the rest, and what is there to be calculated is not.
#[test]
fn what_an_idle_document_does_is_not_copied() {
    // Beside what is there: a chain of actions in objects of their own, on what has nothing else
    // for it; an artwork and rich media, which have scripts that no action is; and a field that
    // has its actions from the one above it.
    let objects = [
        (
            4,
            "<< /Type /Template /MediaBox [0 0 90 90] /Contents 18 0 R /Resources 15 0 R \
             /Annots [10 0 R 11 0 R 12 0 R 13 0 R 14 0 R 30 0 R 32 0 R 33 0 R 35 0 R 36 0 R] \
             /AA << /O 17 0 R /C 31 0 R >> >>",
        ),
        (
            30,
            "<< /Subtype /Link /P 4 0 R /Rect [0 0 9 9] /A 31 0 R /PA 37 0 R >>",
        ),
        (
            31,
            "<< /S /URI /URI (file:///x) /Next [<< /S /Made-Up /X 38 0 R >> 17 0 R 38 0 R] >>",
        ),
        (
            32,
            "<< /Subtype /3D /P 4 0 R /Rect [0 0 9 9] /3DD 34 0 R /3DA << /A /PO >> >>",
        ),
        (
            33,
            "<< /Subtype /RichMedia /P 4 0 R /Rect [0 0 9 9] /RichMediaSettings \
             << /Activation << /Condition /PO /Scripts [39 0 R] >> >> >>",
        ),
        (
            34,
            "<< /Type /3D /Subtype /U3D /OnInstantiate 40 0 R /Length 3 >>\nstream\nU3D\nendstream",
        ),
        (
            35,
            "<< /Subtype /Widget /P 4 0 R /Rect [0 0 9 9] /Parent 41 0 R /MK << /CA (n) >> >>",
        ),
        (
            36,
            "<< /Subtype /Line /P 4 0 R /Rect [0 0 9 9] /Measure << /A [<< /U (m2) >>] >> \
             /A << /Next 38 0 R /X (none) >> >>",
        ),
        (37, "<< /S /URI /URI (https://example.org/) >>"),
        (38, "<< /S /JavaScript /JS 40 0 R >>"),
        (39, "<< /Type /Filespec /F (script.js) >>"),
        (40, "<< /Length 6 >>\nstream\nscript\nendstream"),
        (
            41,
            "<< /T (above) /FT /Btn /Kids [35 0 R] /AA << /K 38 0 R >> /A 42 0 R >>",
        ),
        // Another number for one.
        (42, "31 0 R"),
    ];
    let numbered = |mut source: TemplateSource| {
        let mut editor = a_form();
        let pages = [
            vec![of(0, renamed(4, "K"))],
            vec![of(0, renamed(6, "L"))],
            vec![of(0, kept(4, "K"))],
        ];
        let made = editor.make_pages(&pages, std::slice::from_mut(&mut source), &mut {
            usize::MAX
        });
        assert!(
            made.pages.iter().all(|page| page.page.is_some()),
            "{made:?}"
        );
        let scripts = made.pages.iter().flat_map(|page| &page.templates);
        let scripts = scripts.map(|template| template.as_ref().map_or(0, |made| made.scripts));
        (scripts.sum::<usize>(), editor)
    };
    let document = |source: &TemplateSource| source.view.shared_document();
    let theirs = of_what_is_named(DEFAULTS, &objects);
    let idle = TemplateSource::idle(&document(&theirs));
    assert_eq!(idle.page_templates(), theirs.page_templates());

    let (scripts, there) = numbered(theirs);
    let done = does(&there, 100..400);
    assert_eq!((scripts, done.len()), (1, 18), "{done:#?}");
    let (scripts, editor) = numbered(idle);
    assert_eq!((scripts, does(&editor, 100..400)), (0, Vec::new()));

    // What is there beside is as it is: each page with all of its annotations but the links that
    // were for what they did.
    assert_eq!(names(&editor), names(&there));
    let listed = |editor: &DocumentEditor, page: usize| {
        let page = written(editor, editor.page_refs()[page].num);
        let list = page.split_once("/Annots [");
        list.map_or(0, |(_, list)| list.matches(" 0 R").count())
    };
    let counts = [&there, &editor].map(|editor| [1, 2, 3].map(|page| listed(editor, page)));
    assert_eq!(counts, [[10, 1, 10], [9, 0, 9]]);
    let all = (100..400).filter(|number| editor.get(at(*number)).is_some());
    let all = all
        .map(|number| written(&editor, number))
        .collect::<String>();
    for there in [
        "/3DA <</A /PO>>",
        "/Subtype /U3D",
        "/Measure <</A [<</U (m2)>>]>>",
        "/Activation <</Condition /PO>>",
        "/MK <</CA (n)>>",
        "/Dest [",
    ] {
        assert!(all.contains(there), "{there}: {all}");
    }
    // The first is calculated by nothing here, and the form's own is.
    assert!(written(&editor, 1).contains("/CO [6 0 R]"));
    holds(&editor);
}

/// A link to a named page leads to one that is made with it and has that, be it over another: to
/// the last that there is by then, or the first that comes.
#[test]
fn a_link_leads_to_a_page_that_has_what_it_names() {
    let mut editor = a_form();
    let mut others = [of_what_is_named(DEFAULTS, &[])];
    let [k, l] = [(4, "K"), (6, "L")].map(|(number, name)| of(0, renamed(number, name)));
    let pages = [
        vec![l.clone()],
        vec![l.clone(), k.clone()],
        vec![l],
        vec![k],
    ];
    let made = editor.make_pages(&pages, &mut others, &mut { usize::MAX });
    let pages: Vec<u32> = made
        .pages
        .iter()
        .filter_map(|page| Some(page.page?.num))
        .collect();
    // The number after `before` in what object `number` is.
    let after = |number: u32, before: &str| {
        let object = written(&editor, number);
        let rest = object.split_once(before)?.1;
        let named: u32 = rest.split(' ').next()?.parse().ok()?;
        pages.iter().position(|page| *page == named)
    };
    let links = (100..200).filter(|number| written(&editor, *number).contains("/Subtype /Link"));
    let links = links.map(|link| {
        let dest = after(link, "/Dest [");
        (after(link, "/P "), dest.or_else(|| after(link, "/D [")))
    });
    let mut links: Vec<_> = links.collect();
    links.sort_unstable();
    let expected = [(0, 1), (1, 1), (1, 1), (2, 1), (3, 2)];
    assert_eq!(links, expected.map(|(page, to)| (Some(page), Some(to))));
    holds(&editor);
}

/// The fields of a template that keep their names are those of this document, whichever it is in:
/// what a page has is one more widget of each, which shows the value here as its own widgets have
/// it there; and what is made of the template's where there is none.
#[test]
fn fields_of_another_document_keep_their_names() {
    let mut editor = a_form();
    let fields = "/Fields [10 0 R 12 0 R 13 0 R 14 0 R 21 0 R] /CO [11 0 R 10 0 R] \
        /DA (/Helv 9 Tf 1 g) /DR << /Font << /Helv 8 0 R >> >>";
    let mut others = [another(
        fields,
        &[
            (3, "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 90 90] >>"),
            (
                4,
                "<< /Type /Template /MediaBox [0 0 90 90] \
                 /Annots [10 0 R 11 0 R 13 0 R 20 0 R] >>",
            ),
            (
                6,
                "<< /Type /Template /MediaBox [0 0 90 90] /Annots [22 0 R] >>",
            ),
            (
                10,
                "<< /Subtype /Widget /P 4 0 R /Rect [0 0 40 10] /T (total) /FT /Tx /V (9) \
                 /AP << /N 9 0 R >> >>",
            ),
            (
                11,
                "<< /Subtype /Widget /P 4 0 R /Rect [0 20 40 30] /T (more) /Parent 12 0 R >>",
            ),
            (12, "<< /T (new) /FT /Tx /V (own) /Q 1 /Kids [11 0 R] >>"),
            (
                13,
                "<< /Subtype /Widget /P 4 0 R /Rect [50 0 90 10] /T (go) /FT /Btn /Ff 65536 \
                 /A << /S /Hide /T [10 0 R 11 0 R 14 0 R] /Next << /S /SubmitForm /F (to) \
                 /Fields [10 0 R 11 0 R 14 0 R] >> >> >>",
            ),
            (14, "<< /T (note) /FT /Tx >>"),
            (
                20,
                "<< /Subtype /Widget /P 4 0 R /Rect [0 40 9 49] /Parent 21 0 R /AS /a \
                 /AP << /N << /a 9 0 R >> >> >>",
            ),
            (
                21,
                "<< /T (pay) /FT /Btn /Ff 32768 /V /a /Opt [23 0 R (card)] \
                 /Kids [20 0 R 22 0 R] >>",
            ),
            (
                22,
                "<< /Subtype /Widget /P 6 0 R /Rect [0 40 9 49] /Parent 21 0 R /AS /Off \
                 /AP << /N << /b 9 0 R >> >> >>",
            ),
            (23, "(cash)"),
        ],
    )];
    let of_both = vec![of(0, kept(4, "K")), of(0, kept(6, "L"))];
    let made = editor.make_pages(&[of_both], &mut others, &mut { usize::MAX });
    let expected = MadePage {
        page: Some(at(101)),
        templates: vec![Ok(MadeTemplate::default()); 2],
    };
    assert_eq!((made.pages, made.skipped), (vec![expected], Vec::new()));
    is_written(
        &editor,
        &[
            (
                1,
                "<</Type /Catalog/Pages 2 0 R/AcroForm <</Fields [6 0 R 107 0 R 109 0 R 110 0 R]\
                 /CO [6 0 R 106 0 R]/DA (/Helv 0 Tf 0 g)\
                 /DR <</Font <</Helv 8 0 R/Helv_1 108 0 R>>>>>>>>",
            ),
            (6, "<</T (total)/FT /Tx/V (7)/Kids [100 0 R 102 0 R]>>"),
            (
                100,
                "<</Subtype /Widget/P 3 0 R/Rect [0 0 40 10]/Parent 6 0 R>>",
            ),
            (
                101,
                "<</Type /Page/MediaBox [0 0 90 90]/TemplateInstantiated /K\
                 /Annots [102 0 R 103 0 R 104 0 R 105 0 R 112 0 R]>>",
            ),
            (
                102,
                "<</Subtype /Widget/P 101 0 R/Rect [0 0 40 10]/AP <</N 113 0 R>>\
                 /DA (/Helv_1 9 Tf 1 g)/Parent 6 0 R>>",
            ),
            (
                103,
                "<</Subtype /Widget/P 101 0 R/Rect [0 20 40 30]/Parent 106 0 R>>",
            ),
            // A page hides what is on it, and else a field is asked for by its name.
            (
                104,
                "<</Subtype /Widget/P 101 0 R/Rect [50 0 90 10]\
                 /A <</S /Hide/T [102 0 R 103 0 R (note)]/Next <</S /SubmitForm/F (to)\
                 /Fields [(total) (new.more) (note)]>>>>/Parent 109 0 R>>",
            ),
            (
                106,
                "<</T (more)/FT /Tx/V (own)/DA (/Helv_1 9 Tf 1 g)/Q 1/Parent 107 0 R\
                 /Kids [103 0 R]>>",
            ),
            (107, "<</T (new)/Kids [106 0 R]>>"),
            (
                110,
                "<</T (pay)/FT /Btn/Ff 32768/V /a/DA (/Helv_1 9 Tf 1 g)/Opt [(cash) (card)]\
                 /Kids [105 0 R 112 0 R]>>",
            ),
        ],
    );
    assert_eq!(names(&editor), ["total", "new.more", "go", "pay"]);
    let look = shows(&editor, 102).expect("a look");
    let is_so = look.contains("/Helv_1 9.00 Tf\n1 g\n") && look.contains("(7) Tj");
    assert!(is_so, "{look}");
    holds(&editor);
}

/// Where the form there has its fields drawn by whoever shows them (`/NeedAppearances`), those of
/// a page are drawn as it is made, whether they are called otherwise or not. A box to tick has
/// its looks, and what has no place to be drawn in is told.
#[test]
fn what_the_form_there_leaves_to_draw_is_drawn() {
    let fields = "/Fields [10 0 R 11 0 R 12 0 R 13 0 R 14 0 R] /NeedAppearances true \
        /DA (/Cour 9 Tf 1 g) /DR << /Font << /Cour 8 0 R >> >>";
    let mut others = [another(
        fields,
        &[
            (3, "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 90 90] >>"),
            (
                4,
                "<< /Type /Template /MediaBox [0 0 90 90] \
                 /Annots [10 0 R 11 0 R 12 0 R 13 0 R 14 0 R] >>",
            ),
            (
                10,
                "<< /Subtype /Widget /P 4 0 R /Rect [0 0 40 12] /T (name) /FT /Tx /V (Ada) >>",
            ),
            (
                11,
                "<< /Subtype /Widget /P 4 0 R /Rect [0 20 9 29] /T (check) /FT /Btn /V /on \
                 /AS /on /AP << /N << /on 9 0 R >> >> >>",
            ),
            (
                12,
                "<< /Subtype /Widget /P 4 0 R /Rect [0 30 40 45] /T (go) /FT /Btn /Ff 65536 \
                 /MK << /CA (Go) >> >>",
            ),
            (
                13,
                "<< /Subtype /Widget /P 4 0 R /Rect [0 50 40 65] /T (one) /FT /Ch /Ff 131072 \
                 /V (b) /Opt [(a) (b)] >>",
            ),
            (
                14,
                "<< /Subtype /Widget /P 4 0 R /Rect [0 70 0 70] /T (none) /FT /Tx /V (x) >>",
            ),
        ],
    )];
    let mut editor = a_form();
    let pages = [vec![of(0, renamed(4, "K"))], vec![of(0, kept(4, "K"))]];
    let made = editor.make_pages(&pages, &mut others, &mut { usize::MAX });
    assert_eq!(made.pages, [page(100, "P2.K_0.", 0), page(110, "", 0)]);
    let skipped = [107, 115].map(|widget| SkippedWidget {
        widget: at(widget),
        reason: WidgetDefect::RectMissing,
    });
    assert_eq!(made.skipped, skipped);
    for of_the_page in [103..108, 111..116] {
        let shown = [
            Some("(Ada) Tj"),
            None,
            Some("(Go) Tj"),
            Some("(b) Tj"),
            None,
        ];
        for (widget, shown) in of_the_page.zip(shown) {
            let look = shows(&editor, widget);
            let is_so = match (&look, shown) {
                (Some(look), Some(shown)) => {
                    look.contains("/Cour 9.00 Tf\n1 g\n") && look.contains(shown)
                }
                (look, shown) => look.is_none() && shown.is_none(),
            };
            assert!(is_so, "{widget}: {look:?}");
        }
    }
    // It is not left to whoever shows this form too.
    assert!(!written(&editor, 1).contains("NeedAppearances"));
    holds(&editor);
}

/// A page can have templates of several documents. A default resource is there once for all that
/// have the same, and one that is another has another name.
#[test]
fn a_page_has_templates_of_several_documents() {
    let one = |face: &str, gray: u32| {
        let fields = "/Fields [10 0 R] /DA (/Helv 9 Tf 1 g) /DR << /Font << /Helv 11 0 R >> >>";
        let content = format!("<< /Length 23 >>\nstream\n/C cs {gray} sc 0 0 9 9 re f\nendstream");
        let face = format!("<< /Type /Font /Subtype /Type1 /BaseFont /{face} >>");
        let objects = [
            (3, "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 90 90] >>"),
            (
                4,
                "<< /Type /Template /MediaBox [0 0 90 90] /Annots [10 0 R] /Contents 12 0 R \
                 /Resources << /ColorSpace << /C 7 0 R >> >> >>",
            ),
            (7, "[/Indexed /DeviceGray 1 <0010>]"),
            (
                10,
                "<< /Subtype /Widget /P 4 0 R /Rect [0 0 40 10] /T (name) /FT /Tx >>",
            ),
            (11, face.as_str()),
            (12, content.as_str()),
        ];
        another(fields, &objects)
    };
    let mut others = [one("Courier", 0), one("Times-Roman", 1), one("Courier", 0)];
    let mut editor = a_form();
    let pages = [
        vec![
            of(0, renamed(4, "A")),
            of(1, renamed(4, "B")),
            of(2, renamed(4, "C")),
        ],
        vec![of(2, kept(4, "C")), of(1, kept(4, "B"))],
        // There is no fourth.
        vec![of(3, renamed(4, "D"))],
    ];
    let made = editor.make_pages(&pages, &mut others, &mut { usize::MAX });
    let laid = |prefix: &str| {
        Ok(MadeTemplate {
            prefix: prefix.to_owned(),
            ..MadeTemplate::default()
        })
    };
    let expected = [
        MadePage {
            page: Some(at(100)),
            templates: vec![laid("P2.A_0."), laid("P2.B_1."), laid("P2.C_2.")],
        },
        MadePage {
            page: Some(at(118)),
            templates: vec![laid(""), laid("")],
        },
        MadePage {
            page: None,
            templates: vec![Err(Unlaid::NoPage)],
        },
    ];
    assert_eq!(made.pages, expected);
    is_written(
        &editor,
        &[
            (
                1,
                "<</Type /Catalog/Pages 2 0 R/AcroForm <</Fields [6 0 R 101 0 R 120 0 R]\
                 /CO [6 0 R]/DA (/Helv 0 Tf 0 g)\
                 /DR <</Font <</Helv 8 0 R/Helv_1 106 0 R/Helv_2 111 0 R>>>>>>>>",
            ),
            (
                100,
                "<</Type /Page/MediaBox [0 0 90 90]/Contents [117 0 R 104 0 R 116 0 R]\
                 /Resources <</ColorSpace <</C 105 0 R>>\
                 /XObject <</Template0 108 0 R/Template1 113 0 R>>>>\
                 /TemplateInstantiated /A/Annots [103 0 R 110 0 R 115 0 R]>>",
            ),
            (105, "[/Indexed /DeviceGray 1 <0010>]"),
            (
                108,
                "<</Type /XObject/Subtype /Form/BBox [0 0 90 90]\
                 /Resources <</ColorSpace <</C 107 0 R>>>>>>",
            ),
            (107, "[/Indexed /DeviceGray 1 <0010>]"),
            // What a template draws over one is what it draws over another.
            (
                118,
                "<</Type /Page/MediaBox [0 0 90 90]/Contents [124 0 R 121 0 R 123 0 R]\
                 /Resources <</ColorSpace <</C 112 0 R>>/XObject <</Template0 108 0 R>>>>\
                 /TemplateInstantiated /C/Annots [119 0 R 122 0 R]>>",
            ),
            (
                120,
                "<</T (name)/FT /Tx/DA (/Helv_1 9 Tf 1 g)/Kids [119 0 R 122 0 R]>>",
            ),
        ],
    );
    let styles = [(103, 1), (110, 2), (115, 1), (122, 2)];
    for (widget, face) in styles {
        let style = format!("/DA (/Helv_{face} 9 Tf 1 g)");
        assert!(written(&editor, widget).contains(&style), "{widget}");
    }
    let content = editor.stream_bytes(at(108)).expect("content");
    assert_eq!(content, b"/C cs 1 sc 0 0 9 9 re f\n");
    holds(&editor);
}

/// A page of another document is a look too, whose resources are copied once, and for which there
/// has to be room.
#[test]
fn a_page_of_another_document_is_a_look() {
    let mut editor = a_form();
    let mut other = of_what_is_named(DEFAULTS, &[]);
    let mut room = 1 << 20;
    let mut look = |page: u32, room: &mut usize| {
        let look = editor.page_as_a_look(at(page), Some(&mut other), room);
        look.map(|look| {
            (
                look.num,
                written(&editor, look.num),
                editor.stream_bytes(look),
            )
        })
    };
    let expected = "<</Type /XObject/Subtype /Form/BBox [0 0 90 90]/Matrix [1 0 0 1 0 0]\
        /Resources <</Font <</F 100 0 R>>>>>>";
    let content = Some(b"q Q \n".to_vec());
    let first = look(4, &mut room);
    assert_eq!(first, Some((101, expected.to_owned(), content.clone())));
    let used = (1 << 20) - room;
    assert!((1..4096).contains(&used), "{used}");
    assert_eq!(look(4, &mut { used - 1 }), None);
    let mut room = used;
    let second = look(4, &mut room);
    assert_eq!(second, Some((102, expected.to_owned(), content)));
    assert_eq!(room, 0);
    assert_eq!(look(99, &mut { usize::MAX }), None);
    assert_eq!(
        written(&editor, 100),
        "<</Type /Font/Subtype /Type1/BaseFont /Courier>>"
    );
    holds(&editor);

    // What is copied with it is undone with it, and copied again for the next.
    let mut editor = a_form();
    editor.keep_journal();
    let mut other = of_what_is_named(DEFAULTS, &[]);
    for _ in 0..2 {
        let look = editor.page_as_a_look(at(4), Some(&mut other), &mut { usize::MAX });
        assert_eq!(look, Some(at(101)));
        assert!(editor.get(at(100)).is_some());
        assert!(editor.undo().is_some());
        assert!(!editor.is_dirty());
    }
}

/// Pages that are taken back leave nothing behind, neither here nor in what copies of the other
/// document; and what is copied for the pages that there are is what those made after them name.
#[test]
fn what_is_copied_for_pages_is_there_as_long_as_they_are() {
    let pages = [vec![of(0, renamed(6, "L"))], vec![of(0, renamed(4, "K"))]];
    let make = |editor: &mut DocumentEditor, others: &mut [TemplateSource], room: usize| {
        editor.make_pages(&pages, others, &mut { room })
    };
    let mut others = [of_what_is_named(DEFAULTS, &[])];
    let mut editor = a_form();
    let undone: Result<(), usize> = editor.transaction(|editor| {
        let made = make(editor, &mut others, usize::MAX);
        Err(made.pages.len())
    });
    assert_eq!(undone, Err(2));
    let none = make(&mut editor, &mut others, 100);
    let is_none = |page: &MadePage| page.page.is_none();
    assert!(none.pages.iter().all(is_none), "{none:?}");
    assert!(!editor.is_dirty());

    let first = make(&mut editor, &mut others, usize::MAX);
    assert_eq!(first.pages, [page(100, "", 0), page(101, "P3.K_0.", 1)]);
    let mut afresh = a_form();
    let mut anew = [of_what_is_named(DEFAULTS, &[])];
    assert_eq!(make(&mut afresh, &mut anew, usize::MAX), first);
    for number in (100..=116).chain([1]) {
        assert_eq!(
            written(&editor, number),
            written(&afresh, number),
            "{number}"
        );
    }

    let second = make(&mut editor, &mut others, usize::MAX);
    assert_eq!(second.pages, [page(117, "", 0), page(118, "P5.K_0.", 1)]);
    for page in [101, 118] {
        let page = written(&editor, page);
        let names_them = page.contains("/Contents 112 0 R/Resources 113 0 R/");
        assert!(names_them, "{page}");
    }
    // A link leads to a page that is made with it.
    for (link, page) in [(102, 101), (108, 100), (119, 118), (124, 117)] {
        let link = written(&editor, link);
        assert!(link.contains(&format!("[{page} 0 R /Fit]")), "{link}");
    }
    assert_eq!(
        written(&editor, 1),
        "<</Type /Catalog/Pages 2 0 R/AcroForm <</Fields [6 0 R 104 0 R 120 0 R]\
         /CO [6 0 R 109 0 R 106 0 R 125 0 R 122 0 R]/DA (/Helv 0 Tf 0 g)\
         /DR <</Font <</Helv 8 0 R/Helv_1 114 0 R/Zapf 116 0 R>>>>/SigFlags 1>>>>"
    );
    holds(&editor);
}
