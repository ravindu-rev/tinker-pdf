//! The actions of a document (12.6, 12.7.5): that each type of them is read with all that
//! its table has, and those that follow one another in their order.

mod render_support;

use render_support::{raw_pdf, raw_stream};
use tinker_pdf::form_actions::{
    ActionTarget, ArtworkView, AttachedBy, AttachedTo, BeadTarget, CommandArgument, EmbeddedStep,
    FieldSelection, FilePath, LayerChange, LayerState, MovieAction, MovieMode, MovieOperation,
    MoviePlaying, MovieTarget, MovieTime, NamedFile, RenditionAction, RenditionOperation,
    SentAnnotations, SentFile, SubmitForm, SubmitFormat, SubmitMethod, ThreadTarget,
};
use tinker_pdf::{
    Action, DestKind, Destination, Document, ObjRef, Object, PageTransition, Script,
    TransitionLines, TransitionStyle, WarningKind,
};

fn object(number: u32) -> ObjRef {
    ObjRef::new(number, 0)
}

/// A document whose page has a link for each of `actions`, whose dictionaries they are the
/// entries of, and what they speak of from object 4 on.
fn document(actions: &[&str]) -> Document {
    let links = actions.iter().map(|action| {
        format!("<< /Type /Annot /Subtype /Link /Rect [0 0 9 9] /A << {action} >> >>\n")
    });
    let page = format!(
        "<< /Type /Page /Parent 2 0 R /Annots [{}] >>",
        links.collect::<String>()
    );
    let said = |text: &str| text.as_bytes().to_vec();
    let objects = [
        said(
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [5 0 R] >> \
             /OCProperties << /OCGs [6 0 R 7 0 R] /D << >> >> \
             /DPartRoot << /Type /DPartRoot /DPartRootNode 8 0 R >> /Threads [9 0 R] >>",
        ),
        said("<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 100 100] >>"),
        page.into_bytes(),
        // An annotation for a rendition, an artwork or rich media.
        said("<< /Type /Annot /Subtype /Screen /Rect [0 0 50 50] >>"),
        said("<< /Type /Annot /Subtype /Widget /FT /Tx /T (name) /Rect [0 50 50 60] >>"),
        said("<< /Type /OCG /Name (Shown) >>"),
        said("<< /Type /OCG /Name (Hidden) >>"),
        said("<< /Type /DPart /Start 3 0 R >>"),
        said("<< /Type /Thread /F 10 0 R >>"),
        said("<< /Type /Bead /T 9 0 R /N 10 0 R /V 10 0 R /P 3 0 R /R [0 0 50 50] >>"),
        raw_stream("/Type /Sound /R 8000", &[128; 16]),
        said("<< /Type /Rendition /S /MR >>"),
        said("<< /Type /3DView /XN (Stern) >>"),
        raw_stream("", b"app.beep(1);"),
        said("<< /Type /RichMediaInstance /Subtype /3D >>"),
    ];
    Document::open(raw_pdf(&objects)).expect("the document opens")
}

/// The actions of the links of `document`'s page.
fn read(document: &Document) -> Vec<Action> {
    let page = document.page(0).expect("a page");
    let actions = page.links().into_iter().map(|link| link.target);
    actions.map(|action| action.expect("an action")).collect()
}

fn path(name: &str) -> Option<NamedFile> {
    Some(NamedFile::Path(FilePath::parse(name)))
}

/// Table 198, and those that ISO 32000-2 adds: for each type of action a dictionary with all
/// that its table lists, and one with as little as there may be, whose other entries are the
/// defaults of that table.
fn every_type() -> Vec<(&'static str, &'static str, Action)> {
    let explicit = |page_index, page_ref| Destination::Explicit {
        page_index: Some(page_index),
        page_ref,
        kind: DestKind::Fit,
    };
    let time = |units, scale| Some(MovieTime { units, scale });
    let field = |name: &str| ActionTarget::Field(name.to_owned());
    let quiet = |sound| Action::Sound {
        sound: Some(sound),
        volume: 1.0,
        synchronous: false,
        repeat: false,
        mix: false,
    };
    vec![
        (
            "GoTo",
            "/D [3 0 R /Fit]",
            Action::GoTo(explicit(0, Some(object(3)))),
        ),
        (
            "GoToR",
            "/F (other.pdf) /D [1 /Fit]",
            Action::GoToR {
                file: Some(b"other.pdf".to_vec()),
                dest: Some(explicit(1, None)),
            },
        ),
        (
            "GoToE",
            "/F (books/other.pdf) /D [1 /Fit] /NewWindow true /T << /R /P /T << /R /C /N (notes) \
             /T << /R /C /P (there) /A (clip) /T << /R /C /P 2 /A 0 >> >> >> >>",
            Action::GoToE {
                file: path("books/other.pdf"),
                dest: Some(explicit(1, None)),
                new_window: Some(true),
                path: vec![
                    EmbeddedStep::Parent,
                    EmbeddedStep::Child(b"notes".to_vec()),
                    EmbeddedStep::Attached {
                        page: AttachedTo::Destination(b"there".to_vec()),
                        annotation: AttachedBy::Name("clip".to_owned()),
                    },
                    EmbeddedStep::Attached {
                        page: AttachedTo::Page(2),
                        annotation: AttachedBy::Index(0),
                    },
                ],
            },
        ),
        (
            "GoToE",
            "/D (there) /T << /R /C /N (notes) >>",
            Action::GoToE {
                file: None,
                dest: Some(Destination::Named(b"there".to_vec())),
                new_window: None,
                path: vec![EmbeddedStep::Child(b"notes".to_vec())],
            },
        ),
        (
            "GoToDp",
            "/Dp 8 0 R",
            Action::GoToDp {
                part: Some(object(8)),
            },
        ),
        (
            "Launch",
            "/F (sums.xls)",
            Action::Launch {
                file: Some(b"sums.xls".to_vec()),
            },
        ),
        (
            "Thread",
            "/F (other.pdf) /D (Harbours) /B 2",
            Action::Thread {
                file: path("other.pdf"),
                thread: Some(ThreadTarget::Title("Harbours".to_owned())),
                bead: Some(BeadTarget::Index(2)),
            },
        ),
        (
            "Thread",
            "/D 9 0 R /B 10 0 R",
            Action::Thread {
                file: None,
                thread: Some(ThreadTarget::Thread(object(9))),
                bead: Some(BeadTarget::Bead(object(10))),
            },
        ),
        (
            "Thread",
            "/D 0",
            Action::Thread {
                file: None,
                thread: Some(ThreadTarget::Index(0)),
                bead: None,
            },
        ),
        (
            "URI",
            "/URI (https://example.org/) /IsMap true",
            Action::Uri(b"https://example.org/".to_vec()),
        ),
        (
            "Sound",
            "/Sound 11 0 R /Volume -0.5 /Synchronous true /Mix true",
            Action::Sound {
                sound: Some(object(11)),
                volume: -0.5,
                synchronous: true,
                repeat: false,
                mix: true,
            },
        ),
        // Where there is a `/Repeat`, `/Synchronous` says nothing.
        (
            "Sound",
            "/Sound 11 0 R /Synchronous true /Repeat false",
            quiet(object(11)),
        ),
        ("Sound", "/Sound 11 0 R", quiet(object(11))),
        (
            "Movie",
            "/Annotation 4 0 R /Operation /Resume /Start 90 \
             /Duration [<0000000000000100> 600] /Rate -1 /Volume 0.5 /ShowControls true \
             /Mode /Palindrome /Synchronous true /FWScale [3 2] /FWPosition [0 1]",
            Action::Movie(MovieAction {
                movie: Some(MovieTarget::Annotation(object(4))),
                operation: MovieOperation::Resume,
                playing: MoviePlaying {
                    start: time(90, None),
                    duration: time(256, Some(600)),
                    rate: Some(-1.0),
                    volume: Some(0.5),
                    controls: Some(true),
                    mode: Some(MovieMode::Palindrome),
                    synchronous: Some(true),
                    window_scale: Some(1.5),
                    window_place: Some([0.0, 1.0]),
                },
            }),
        ),
        (
            "Movie",
            "/T (The harbour)",
            Action::Movie(MovieAction {
                movie: Some(MovieTarget::Title("The harbour".to_owned())),
                ..MovieAction::default()
            }),
        ),
        (
            "Hide",
            "/T [4 0 R (name)] /H false",
            Action::Hide {
                targets: vec![ActionTarget::Object(object(4)), field("name")],
                hide: false,
            },
        ),
        (
            "Hide",
            "/T (name)",
            Action::Hide {
                targets: vec![field("name")],
                hide: true,
            },
        ),
        ("Named", "/N /NextPage", Action::Named(b"NextPage".to_vec())),
        (
            "SubmitForm",
            "/F << /FS /URL /F (https://example.org/form) >> /Fields [5 0 R (other)] /Flags 1078",
            Action::SubmitForm(SubmitForm {
                url: Some("https://example.org/form".to_owned()),
                fields: FieldSelection::Only(vec![ActionTarget::Object(object(5)), field("other")]),
                empty_fields: true,
                canonical_dates: false,
                format: SubmitFormat::Xfdf,
            }),
        ),
        (
            "SubmitForm",
            "/F << /FS /URL /F (https://example.org/form) >> /Fields [(name)] /Flags 541",
            Action::SubmitForm(SubmitForm {
                url: Some("https://example.org/form".to_owned()),
                fields: FieldSelection::AllBut(vec![field("name")]),
                empty_fields: false,
                canonical_dates: true,
                format: SubmitFormat::Html {
                    method: SubmitMethod::Get,
                    coordinates: true,
                },
            }),
        ),
        (
            "SubmitForm",
            "/F << /FS /URL /F (https://example.org/form) >>",
            Action::SubmitForm(SubmitForm {
                url: Some("https://example.org/form".to_owned()),
                fields: FieldSelection::All,
                empty_fields: false,
                canonical_dates: false,
                format: SubmitFormat::Fdf {
                    updates: false,
                    annotations: SentAnnotations::None,
                    file: SentFile::Named,
                },
            }),
        ),
        ("ResetForm", "", Action::ResetForm(FieldSelection::All)),
        (
            "ResetForm",
            "/Fields [(name)] /Flags 1",
            Action::ResetForm(FieldSelection::AllBut(vec![field("name")])),
        ),
        (
            "ImportData",
            "/F (answers.fdf)",
            Action::ImportData {
                file: path("answers.fdf"),
            },
        ),
        (
            "SetOCGState",
            "/State [/OFF 6 0 R 7 0 R /ON 6 0 R /Toggle 7 0 R] /PreserveRB false",
            Action::SetOcgState {
                changes: [
                    (6, LayerState::Off),
                    (7, LayerState::Off),
                    (6, LayerState::On),
                    (7, LayerState::Toggle),
                ]
                .map(|(layer, to)| LayerChange {
                    layer: object(layer),
                    to,
                })
                .to_vec(),
                preserve_radio: false,
            },
        ),
        (
            "SetOCGState",
            "/State []",
            Action::SetOcgState {
                changes: Vec::new(),
                preserve_radio: true,
            },
        ),
        (
            "Rendition",
            "/R 12 0 R /AN 4 0 R /OP 4 /JS (app.beep\\(0\\);)",
            Action::Rendition(RenditionAction {
                operation: Some(RenditionOperation::PlayOrResume),
                rendition: Some(Object::Ref(object(12))),
                annotation: Some(object(4)),
                script: Some(Script::Source("app.beep(0);".to_owned())),
            }),
        ),
        (
            "Rendition",
            "/AN 4 0 R /OP 1",
            Action::Rendition(RenditionAction {
                operation: Some(RenditionOperation::Stop),
                annotation: Some(object(4)),
                ..RenditionAction::default()
            }),
        ),
        (
            "Trans",
            "/Trans << /S /Blinds /D 2 /Dm /V >>",
            Action::Trans(PageTransition {
                style: TransitionStyle::Blinds {
                    lines: TransitionLines::Vertical,
                },
                duration: 2.0,
            }),
        ),
        (
            "Trans",
            "/Trans << >>",
            Action::Trans(PageTransition::default()),
        ),
        (
            "GoTo3DView",
            "/TA 4 0 R /V 13 0 R",
            Action::GoTo3dView {
                annotation: Some(object(4)),
                view: Some(ArtworkView::Own(Object::Ref(object(13)))),
            },
        ),
        (
            "GoTo3DView",
            "/TA 4 0 R /V 1",
            Action::GoTo3dView {
                annotation: Some(object(4)),
                view: Some(ArtworkView::Index(1)),
            },
        ),
        (
            "GoTo3DView",
            "/TA 4 0 R /V (Stern)",
            Action::GoTo3dView {
                annotation: Some(object(4)),
                view: Some(ArtworkView::Name("Stern".to_owned())),
            },
        ),
        (
            "GoTo3DView",
            "/TA 4 0 R /V /N",
            Action::GoTo3dView {
                annotation: Some(object(4)),
                view: Some(ArtworkView::Next),
            },
        ),
        (
            "JavaScript",
            "/JS (app.beep\\(0\\);)",
            Action::JavaScript(Script::Source("app.beep(0);".to_owned())),
        ),
        (
            "JavaScript",
            "/JS 14 0 R",
            Action::JavaScript(Script::Source("app.beep(1);".to_owned())),
        ),
        (
            "RichMediaExecute",
            "/TA 4 0 R /TI 15 0 R /CMD << /Type /RichMediaCommand /C (turn) \
             /A [(left) 90 0.5 true] >>",
            Action::RichMediaExecute {
                annotation: Some(object(4)),
                instance: Some(object(15)),
                command: "turn".to_owned(),
                arguments: vec![
                    CommandArgument::Text("left".to_owned()),
                    CommandArgument::Integer(90),
                    CommandArgument::Number(0.5),
                    CommandArgument::Boolean(true),
                ],
            },
        ),
        (
            "RichMediaExecute",
            "/TA 4 0 R /CMD << /C (play) /A 1 >>",
            Action::RichMediaExecute {
                annotation: Some(object(4)),
                instance: None,
                command: "play".to_owned(),
                arguments: vec![CommandArgument::Integer(1)],
            },
        ),
        (
            "Whistle",
            "/Tune (high)",
            Action::Other {
                subtype: b"Whistle".to_vec(),
            },
        ),
    ]
}

/// Every type of action there is reads into an arm of its own, with each entry that its table
/// has; one of no type that there is stays with the name of its own.
#[test]
fn every_action_type_reads_into_its_arm() {
    let cases = every_type();
    let written: Vec<String> = cases
        .iter()
        .map(|(kind, entries, _)| format!("/Type /Action /S /{kind} {entries}"))
        .collect();
    let written: Vec<&str> = written.iter().map(String::as_str).collect();
    let actions = read(&document(&written));
    assert_eq!(actions.len(), cases.len());
    for ((kind, entries, expected), action) in cases.iter().zip(&actions) {
        assert_eq!(action, expected, "/{kind} {entries}");
        assert_eq!(action.subtype(), kind.as_bytes());
    }
    let types: std::collections::BTreeSet<&str> = cases.iter().map(|case| case.0).collect();
    assert_eq!(
        types.len(),
        21,
        "the twenty there are, and one there is not"
    );
}

/// The objects that `document` warns of actions which come round to themselves.
fn cycles(document: &Document) -> Vec<Option<ObjRef>> {
    let warnings = document.warnings();
    let cycles = warnings
        .iter()
        .filter(|warning| warning.kind == WarningKind::ActionCycle);
    cycles.map(|warning| warning.object).collect()
}

/// 12.6.2: an action is followed by those of its `/Next`, one or several, each with what
/// follows it before the one beside it, and one that comes round to itself is not performed
/// again, which a typed warning says of it.
#[test]
fn chains_walk_and_cycles_stop() {
    // Each action is named for its place among those that are performed.
    let named = |name: &str, next: &str| format!("<< /S /Named /N /{name} {next} >>");
    let link =
        |entries: &str| format!("<< /Type /Annot /Subtype /Link /Rect [0 0 9 9] {entries} >>");
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R /OpenAction 10 0 R /Outlines 20 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 100 100] >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /Annots [4 0 R 5 0 R 6 0 R 7 0 R 8 0 R 9 0 R] >>".to_owned(),
        // One after the other, of their own and in an array, down to a last that is shared.
        link("/A 10 0 R"),
        link("/Dest [3 0 R /Fit] /A 10 0 R"),
        link(&format!("/A {}", named("one", "/Next 17 0 R"))),
        link("/A 18 0 R"),
        link("/A << /Next [<< /S /Named /N /one >> (two) [3 0 R /Fit] null 19 0 R] >>"),
        link(""),
        named(
            "1",
            &format!(
                "/Next [{} 11 0 R 13 0 R]",
                named("2", &format!("/Next {}", named("3", "/Next 16 0 R")))
            ),
        ),
        named("5", "/Next 12 0 R"),
        "[13 0 R 14 0 R]".to_owned(),
        named("6", "/Next [15 0 R]"),
        named("8", ""),
        named("7", ""),
        named("4", ""),
        // Two that lead to one another, and one that leads to itself, each past others.
        named("two", "/Next [21 0 R 17 0 R 22 0 R]"),
        named("self", "/Next 18 0 R"),
        named("last", ""),
        "<< /Type /Outlines /First 23 0 R /Last 23 0 R /Count 1 >>".to_owned(),
        named("three", "/Next << /S /Named /N /four /Next 17 0 R >>"),
        named("five", ""),
        "<< /Title (One) /Parent 20 0 R /A 13 0 R >>".to_owned(),
    ];
    let objects = objects.map(String::into_bytes);
    let document = Document::open(raw_pdf(&objects)).expect("the document opens");
    let names = |actions: Vec<Action>| {
        let names = actions.into_iter().map(|action| match action {
            Action::Named(name) => String::from_utf8(name).expect("a name"),
            Action::GoTo(_) => "goes".to_owned(),
            other => panic!("{other:?}"),
        });
        names.collect::<Vec<_>>().join(" ")
    };
    let of = |holder| names(document.actions_of(object(holder)));

    let whole = "1 2 3 4 5 6 7 8 6 7";
    assert_eq!(of(4), whole);
    assert_eq!(of(5), "goes", "a destination is instead of an action");
    assert_eq!(of(8), "one last", "what is no action is passed over");
    assert_eq!([of(9), of(1), of(99)], ["", "", ""]);
    assert_eq!(of(23), "6 7", "an entry of an outline");
    let catalog = document.cos().catalog().expect("a catalog");
    let open = catalog.get(document.cos().intern(b"OpenAction"));
    let open = open.expect("an action as the document is opened");
    assert_eq!(names(document.action_chain(open)), whole);
    let fit = Object::Name(document.cos().intern(b"Fit"));
    let page = Object::Array(vec![Object::Ref(object(3)), fit]);
    assert_eq!(names(document.action_chain(&page)), "goes");
    assert_eq!(
        cycles(&document),
        [],
        "one that is shared does not come round"
    );

    assert_eq!(of(6), "one two three four five");
    assert_eq!(cycles(&document), [Some(object(17))]);
    assert_eq!(of(7), "self");
    assert_eq!(of(6), "one two three four five");
    assert_eq!(cycles(&document), [Some(object(17)), Some(object(18))]);
}
