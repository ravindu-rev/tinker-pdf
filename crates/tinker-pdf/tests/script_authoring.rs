//! Actions and scripts put into a document (12.6.3, 12.6.4.16, 7.7.4):
//! `DocumentEditor::{set_actions, set_document_script, remove_document_script}`.
//!
//! What is set is saved, and read off the file again by the readers a document has, which were
//! there before anything wrote what they read. A script is run as well, by the engine's own
//! interpreter: one of a field by the calls that run a field's, and any other over a host that
//! keeps what it writes, since what sets it off is a viewer's.

#![cfg_attr(
    not(feature = "full"),
    allow(
        dead_code,
        unused_imports,
        unused_variables,
        reason = "a build that leaves some of the parts out runs the tests of the others"
    )
)]

mod look_support;
mod render_support;
mod written_support;

use std::collections::BTreeMap;

use look_support::pdf_file;
use tinker_pdf::form_actions::{
    ActionError, ActionPlace, ActionTarget, ArtworkView, AttachedBy, AttachedTo, BeadTarget,
    CommandArgument, DocumentEvent, EmbeddedStep, FieldSelection, FilePath, LayerChange,
    LayerState, MovieAction, MovieMode, MovieOperation, MoviePlaying, MovieTarget, MovieTime,
    NamedFile, PageEvent, RenditionAction, RenditionOperation, SentAnnotations, SentFile,
    SubmitForm, SubmitFormat, SubmitMethod, ThreadTarget,
};
use tinker_pdf::{
    Action, DestKind, Destination, Dict, Document, DocumentEditor, EventVerdict, FieldEvent,
    Keystroke, ObjRef, Object, PageTransition, Script, ScriptPolicy, StreamData,
    TransitionDirection, TransitionStyle, WriteMode, WriteOptions,
};
#[cfg(feature = "scripts")]
use tinker_pdf_cos::script::{run_event, Budget, Event, Host, ScriptScope};
use written_support::rewritten;

const LINK: ObjRef = ObjRef { num: 8, gen: 0 };
const SQUARE: ObjRef = ObjRef { num: 9, gen: 0 };
const SCREEN: ObjRef = ObjRef { num: 10, gen: 0 };
const LAYER: ObjRef = ObjRef { num: 11, gen: 0 };
const SOUND: ObjRef = ObjRef { num: 12, gen: 0 };
/// The two widgets of `twice`.
const TWICE: [ObjRef; 2] = [ObjRef { num: 14, gen: 0 }, ObjRef { num: 15, gen: 0 }];

/// Two pages. On the first are three text fields, `net`, `total` and `note`, a link to the second
/// page, a square and a screen, and `twice`, a field of two widgets; `total` and `note` share a
/// dictionary of additional actions, and so do the pages.
fn document() -> Vec<u8> {
    let field = |name: &str, at: u32, rest: &str| {
        format!(
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T ({name}) /V (1) /P 3 0 R \
             /Rect [20 {at} 120 {}] /F 4 {rest} >>",
            at + 20
        )
    };
    let sound = "<< /Type /Sound /R 8000 /Length 2 >>\nstream\n\u{1}\u{2}\nendstream";
    let bodies = [
        "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [5 0 R 6 0 R 7 0 R 13 0 R] \
         /DA (/Helv 9 Tf 0 g) /DR << /Font << /Helv << /Type /Font /Subtype /Type1 \
         /BaseFont /Helvetica /Encoding /WinAnsiEncoding >> >> >> >> \
         /OCProperties << /OCGs [11 0 R] /D << /Order [11 0 R] >> >> >>"
            .to_owned(),
        "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Resources << >> /AA 17 0 R \
         /Annots [5 0 R 6 0 R 7 0 R 8 0 R 9 0 R 10 0 R 14 0 R 15 0 R] >>"
            .to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Resources << >> /AA 17 0 R >>"
            .to_owned(),
        field("net", 200, ""),
        field("total", 170, "/AA 16 0 R"),
        field("note", 140, "/AA 16 0 R"),
        "<< /Type /Annot /Subtype /Link /Rect [200 200 280 220] /Border [0 0 0] \
         /Dest [4 0 R /Fit] >>"
            .to_owned(),
        "<< /Type /Annot /Subtype /Square /Rect [200 100 280 160] /C [1 0 0] /F 4 >>".to_owned(),
        "<< /Type /Annot /Subtype /Screen /Rect [200 20 280 80] /P 3 0 R /F 4 >>".to_owned(),
        "<< /Type /OCG /Name (Notes) >>".to_owned(),
        sound.to_owned(),
        "<< /FT /Tx /T (twice) /V (1) /Kids [14 0 R 15 0 R] >>".to_owned(),
        "<< /Type /Annot /Subtype /Widget /Parent 13 0 R /P 3 0 R /Rect [20 90 60 110] /F 4 >>"
            .to_owned(),
        "<< /Type /Annot /Subtype /Widget /Parent 13 0 R /P 3 0 R /Rect [70 90 110 110] /F 4 >>"
            .to_owned(),
        "<< /E << /S /Named /N /NextPage >> >>".to_owned(),
        "<< /O << /S /Named /N /LastPage >> >>".to_owned(),
    ];
    pdf_file(&bodies.map(String::into_bytes))
}

fn incremental() -> WriteOptions {
    WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    }
}

/// The document with what `edit` does to it, saved behind it, and saved over again: what is
/// read of the one is read of the other.
#[track_caller]
fn saved(what: &str, edit: impl Fn(&mut DocumentEditor)) -> [Document; 2] {
    let input = document();
    let whole = WriteOptions {
        original_numbers: true,
        ..WriteOptions::default()
    };
    [incremental(), whole].map(|options| {
        let document = Document::open(input.clone()).expect("it opens");
        let mut editor = document.editor();
        edit(&mut editor);
        rewritten(what, &input, editor.save(&options))
    })
}

fn script(source: &str) -> Action {
    Action::JavaScript(Script::Source(source.to_owned()))
}

/// The source of the one script that `place` of `document` has done.
#[track_caller]
fn source_at(document: &Document, place: &ActionPlace) -> String {
    match &document.actions_at(place)[..] {
        [Action::JavaScript(Script::Source(source))] => source.clone(),
        other => panic!("{place:?}: {other:?}"),
    }
}

fn of_field(name: &str, event: FieldEvent) -> ActionPlace {
    ActionPlace::Field {
        name: name.to_owned(),
        event,
    }
}

// ---- the exit criterion --------------------------------------------------------

/// The fields of a document by their names, and what a script writes to them.
struct Fields(BTreeMap<String, String>);

#[cfg(feature = "scripts")]
impl Host for Fields {
    fn field(&self, name: &str) -> Option<String> {
        self.0.get(name).cloned()
    }

    fn set_field(&mut self, name: &str, value: &str) -> bool {
        let is_there = self.0.contains_key(name);
        if is_there {
            self.0.insert(name.to_owned(), value.to_owned());
        }
        is_there
    }
}

/// Runs `source` over the fields of `document`, with the functions of the document's own
/// scripts, and returns what `note` then is.
#[cfg(feature = "scripts")]
#[track_caller]
fn note_after(document: &Document, source: &str) -> String {
    let fields = document.form_fields().into_iter();
    let fields = fields.map(|field| (field.name, "1".to_owned())).collect();
    let mut host = Fields(fields);
    let mut scope = ScriptScope::empty();
    for own in document.document_scripts() {
        if let Script::Source(own) = &own.script {
            scope.define(own).expect("it is read");
        }
    }
    let event = Event::default();
    let mut budget = Budget::new(10_000);
    run_event(source, "note", &event, &mut host, &mut budget, &scope).expect("it runs");
    host.0.remove("note").expect("a field")
}

/// A script in each place that one can be in, re-read there after both saves and run: those of
/// the document, one of which the others call, the catalog's, a page's, a field's and an
/// annotation's.
#[cfg(feature = "scripts")]
#[test]
fn authored_scripts_re_read_and_run() {
    let page = |page: u32, event: PageEvent| ActionPlace::Page { page, event };
    let on =
        |annotation: ObjRef, event: FieldEvent| ActionPlace::AnnotationEvent { annotation, event };
    let mut places = vec![
        ActionPlace::Open,
        page(0, PageEvent::Opened),
        page(0, PageEvent::Closed),
        page(1, PageEvent::Opened),
        ActionPlace::Annotation(LINK),
        ActionPlace::Annotation(SCREEN),
        ActionPlace::Annotation(TWICE[1]),
        on(TWICE[0], FieldEvent::Down),
        on(SCREEN, FieldEvent::PageShown),
    ];
    places.extend(
        [
            DocumentEvent::WillClose,
            DocumentEvent::WillSave,
            DocumentEvent::DidSave,
            DocumentEvent::WillPrint,
            DocumentEvent::DidPrint,
        ]
        .map(ActionPlace::Document),
    );
    let of_widgets = FieldEvent::ALL
        .into_iter()
        .filter(|event| !event.is_of_the_field());
    places.extend(of_widgets.map(|event| of_field("net", event)));
    // Each says which it is, by the helper that the document's own script defines.
    let said = |at: usize| format!("this.getField(\"note\").value = named({at});");

    let documents = saved("scripts in every place", |editor| {
        editor
            .set_document_script("helpers", "function named(at) { return \"place \" + at; }")
            .expect("a script");
        editor
            .set_document_script("sums", "function sum(a, b) { return a + b; }")
            .expect("a script");
        for (at, place) in places.iter().enumerate() {
            editor
                .set_actions(place, &[script(&said(at))])
                .expect("a script");
        }
        for (event, source) in [
            (
                FieldEvent::Calculate,
                "event.value = sum(this.getField(\"net\").value * 1, 41);",
            ),
            (
                FieldEvent::Format,
                "event.value = \"(\" + event.value + \")\";",
            ),
            (
                FieldEvent::Keystroke,
                "if (event.change == \"x\") { event.rc = false; }",
            ),
            (FieldEvent::Validate, "event.rc = event.value < 100;"),
        ] {
            let place = of_field("total", event);
            editor
                .set_actions(&place, &[script(source)])
                .expect("a script");
        }
    });
    for document in documents {
        let names = document.document_scripts();
        let names: Vec<&str> = names.iter().map(|script| script.name.as_str()).collect();
        assert_eq!(names, ["helpers", "sums"]);
        for (at, place) in places.iter().enumerate() {
            let source = source_at(&document, place);
            assert_eq!(source, said(at), "{place:?}");
            assert_eq!(
                note_after(&document, &source),
                format!("place {at}"),
                "{place:?}"
            );
        }

        // What a form does is done by the form.
        let policy = ScriptPolicy::everything();
        let mut editor = document.editor();
        let done = editor.recalculate_under(policy).expect("it is calculated");
        let left = (done.skipped.is_empty(), done.cascades_cut.is_empty());
        assert_eq!(left, (true, true), "{done:?}");
        let fields = editor.fields();
        let total = fields
            .iter()
            .find(|field| field.name == "total")
            .expect("a field");
        assert_eq!(total.value.as_text(), "42");
        let shown = editor
            .formatted_value("total", policy)
            .expect("it is formatted");
        assert_eq!(shown.expect("it has a format").text(), "(42)");
        let typed = |change: &str| Keystroke {
            change: change.to_owned(),
            ..Keystroke::default()
        };
        let accepted = |change: &str| {
            let verdict = editor.keystroke("total", &typed(change), policy);
            verdict.expect("it runs").is_accepted()
        };
        assert!(accepted("4") && !accepted("x"));
        let valid = |value: &str| editor.validate("total", value, policy).expect("it runs");
        assert_eq!(valid("99"), EventVerdict::Accepted("99".to_owned()));
        assert_eq!(valid("101"), EventVerdict::Refused);
    }
}

// ---- the scripts of the document -----------------------------------------------

/// One is added, takes the place of the one under its name, and is taken out, and the others
/// stay as they are; the editor lists them as it has them.
#[test]
fn the_documents_scripts_are_added_replaced_and_taken_out() {
    let listed = |scripts: Vec<tinker_pdf::DocumentScript>| {
        let source = |script: Script| match script {
            Script::Source(source) => source,
            other => panic!("{other:?}"),
        };
        let all = scripts
            .into_iter()
            .map(|own| (own.name, source(own.script)));
        all.collect::<Vec<(String, String)>>()
    };
    let is = |all: &[(&str, &str)]| {
        let all = all
            .iter()
            .map(|(name, source)| ((*name).to_owned(), (*source).to_owned()));
        all.collect::<Vec<(String, String)>>()
    };
    // A name that no ASCII has is a text string's (7.9.2.2), and is found by what it says.
    let beta = "\u{3b2}";
    let documents = saved("scripts of the document", |editor| {
        assert_eq!(editor.remove_document_script("a"), Ok(false));
        for (name, source) in [("b", "var b;"), (beta, "var beta;"), ("a", "var a;")] {
            editor.set_document_script(name, source).expect("a script");
        }
        assert_eq!(listed(editor.document_scripts()).len(), 3);
        editor
            .set_document_script("a", "var another;")
            .expect("a script");
        assert_eq!(editor.remove_document_script("b"), Ok(true));
        assert_eq!(editor.remove_document_script("b"), Ok(false));
        let left = is(&[("a", "var another;"), (beta, "var beta;")]);
        assert_eq!(listed(editor.document_scripts()), left);
    });
    for document in documents {
        let left = is(&[("a", "var another;"), (beta, "var beta;")]);
        assert_eq!(listed(document.document_scripts()), left);

        // The last of them takes the tree with it.
        let mut editor = document.editor();
        assert_eq!(editor.remove_document_script(beta), Ok(true));
        assert_eq!(editor.remove_document_script("a"), Ok(true));
        assert!(editor.document_scripts().is_empty());
        let bytes = document.cos().bytes();
        let none = rewritten("no scripts", bytes, editor.save(&incremental()));
        let catalog = none.cos().catalog().expect("a catalog");
        let names = none
            .cos()
            .resolve_key(&catalog, none.cos().intern(b"Names"));
        let names = names.as_dict().map_or(0, tinker_pdf::Dict::len);
        assert_eq!(names, 0);
    }
}

// ---- actions of every type -----------------------------------------------------

/// Every type of action, as a caller has it: what is read back is what was written, by itself
/// and in one sequence of all of them (12.6.2).
#[test]
fn every_action_is_read_as_it_was_written() {
    let text = |text: &str| text.to_owned();
    let second = Destination::Explicit {
        page_index: Some(1),
        page_ref: Some(ObjRef::new(4, 0)),
        kind: DestKind::FitH { top: Some(250.0) },
    };
    let elsewhere = Destination::Explicit {
        page_index: Some(6),
        page_ref: None,
        kind: DestKind::Fit,
    };
    let path = |parts: &[&str]| {
        let names = parts.iter().map(|part| (*part).to_owned()).collect();
        NamedFile::Path(FilePath {
            absolute: false,
            names,
        })
    };
    let submit = |format: SubmitFormat, fields: FieldSelection| {
        Action::SubmitForm(SubmitForm {
            url: Some(text("https://example.org/form?a=b")),
            fields,
            empty_fields: true,
            canonical_dates: format == SubmitFormat::Xfdf,
            char_set: None,
            format,
        })
    };
    let rendition = |operation, script| {
        Action::Rendition(RenditionAction {
            operation,
            rendition: Some(Object::Ref(ObjRef::new(16, 0))),
            annotation: Some(SCREEN),
            script,
        })
    };
    let actions = [
        Action::GoTo(second),
        Action::GoTo(Destination::Named(b"Chapter 1".to_vec())),
        Action::GoToR {
            file: Some(b"other.pdf".to_vec()),
            dest: Some(elsewhere.clone()),
        },
        Action::GoToE {
            file: Some(path(&["parts", "whole.pdf"])),
            dest: Some(elsewhere.clone()),
            new_window: Some(true),
            path: vec![
                EmbeddedStep::Parent,
                EmbeddedStep::Child(b"inner.pdf".to_vec()),
                EmbeddedStep::Attached {
                    page: AttachedTo::Page(2),
                    annotation: AttachedBy::Name(text("pin")),
                },
                EmbeddedStep::Attached {
                    page: AttachedTo::Destination(b"there".to_vec()),
                    annotation: AttachedBy::Index(3),
                },
            ],
        },
        Action::GoToDp {
            part: Some(ObjRef::new(16, 0)),
        },
        Action::Uri(b"https://example.org/".to_vec()),
        Action::Named(b"NextPage".to_vec()),
        Action::Launch {
            file: Some(b"notes.txt".to_vec()),
        },
        Action::Thread {
            file: None,
            thread: Some(ThreadTarget::Title(text("News"))),
            bead: Some(BeadTarget::Index(2)),
        },
        Action::Thread {
            file: Some(path(&["news.pdf"])),
            thread: Some(ThreadTarget::Index(1)),
            bead: None,
        },
        Action::Sound {
            sound: Some(SOUND),
            volume: 0.5,
            synchronous: false,
            repeat: true,
            mix: true,
        },
        Action::Movie(MovieAction {
            movie: Some(MovieTarget::Annotation(SCREEN)),
            operation: MovieOperation::Resume,
            playing: MoviePlaying {
                start: Some(MovieTime {
                    units: 5_000_000_000,
                    scale: None,
                }),
                duration: Some(MovieTime {
                    units: 90,
                    scale: Some(30),
                }),
                rate: Some(-1.5),
                volume: Some(0.25),
                controls: Some(true),
                mode: Some(MovieMode::Palindrome),
                synchronous: Some(false),
                window_scale: Some(1.5),
                window_place: Some([0.25, 1.0]),
            },
        }),
        Action::Hide {
            targets: vec![
                ActionTarget::Object(SQUARE),
                ActionTarget::Field(text("net")),
            ],
            hide: false,
        },
        Action::Hide {
            targets: vec![ActionTarget::Field(text("n\u{e4}me"))],
            hide: true,
        },
        Action::SetOcgState {
            changes: [
                LayerState::Off,
                LayerState::Off,
                LayerState::Toggle,
                LayerState::On,
            ]
            .map(|to| LayerChange { layer: LAYER, to })
            .to_vec(),
            preserve_radio: false,
        },
        rendition(Some(RenditionOperation::PlayOrResume), None),
        rendition(None, Some(Script::Source(text("app.media;")))),
        Action::Trans(PageTransition {
            style: TransitionStyle::Glitter {
                direction: TransitionDirection::TopToBottom,
            },
            duration: 2.5,
        }),
        Action::GoTo3dView {
            annotation: Some(SCREEN),
            view: Some(ArtworkView::Previous),
        },
        Action::GoTo3dView {
            annotation: Some(SCREEN),
            view: Some(ArtworkView::Name(text("front"))),
        },
        script("var \u{3c0} = 3.14;"),
        submit(SubmitFormat::default(), FieldSelection::All),
        submit(
            SubmitFormat::Fdf {
                updates: true,
                annotations: SentAnnotations::Own,
                file: SentFile::Embedded,
            },
            FieldSelection::Only(vec![ActionTarget::Field(text("net"))]),
        ),
        submit(
            SubmitFormat::Html {
                method: SubmitMethod::Get,
                coordinates: true,
            },
            FieldSelection::AllBut(vec![ActionTarget::Object(ObjRef::new(5, 0))]),
        ),
        submit(SubmitFormat::Xfdf, FieldSelection::All),
        submit(
            SubmitFormat::Pdf {
                method: SubmitMethod::Post,
            },
            FieldSelection::All,
        ),
        Action::ResetForm(FieldSelection::AllBut(vec![ActionTarget::Field(text(
            "note",
        ))])),
        Action::ResetForm(FieldSelection::All),
        Action::ImportData {
            file: Some(path(&["..", "a/b", "data.fdf"])),
        },
        Action::RichMediaExecute {
            annotation: Some(SCREEN),
            instance: None,
            command: text("play"),
            arguments: vec![
                CommandArgument::Text(text("all")),
                CommandArgument::Integer(3),
                CommandArgument::Number(0.5),
                CommandArgument::Boolean(true),
            ],
        },
    ];
    let mut types: Vec<&[u8]> = actions.iter().map(Action::subtype).collect();
    types.sort_unstable();
    types.dedup();
    assert_eq!(types.len(), 20, "every type but one that nobody knows");

    let place = ActionPlace::Page {
        page: 1,
        event: PageEvent::Closed,
    };
    for action in &actions {
        let one = std::slice::from_ref(action);
        for document in saved("an action", |editor| {
            editor.set_actions(&place, one).expect("it is written");
        }) {
            assert_eq!(document.actions_at(&place), one);
        }
    }
    for document in saved("a sequence of actions", |editor| {
        editor
            .set_actions(&place, &actions)
            .expect("they are written");
    }) {
        assert_eq!(document.actions_at(&place), actions);
        // What the pages shared the other page has still.
        let opened = |page| ActionPlace::Page {
            page,
            event: PageEvent::Opened,
        };
        let last = [Action::Named(b"LastPage".to_vec())];
        assert_eq!(document.actions_at(&opened(0)), last);
        assert_eq!(document.actions_at(&opened(1)), last);
        let closed = ActionPlace::Page {
            page: 0,
            event: PageEvent::Closed,
        };
        assert!(document.actions_at(&closed).is_empty());
    }
}

// ---- where actions stand -------------------------------------------------------

/// Nothing set is what is there taken away: a link that went to a page goes nowhere, and a field
/// that is calculated no more is out of the form's order, in which it was the last.
#[test]
fn what_is_set_to_nothing_does_nothing() {
    let order = |document: &Document| document.calculation_order();
    let number = |name: &str, document: &Document| {
        let fields = document.form_fields();
        let field = fields.iter().find(|field| field.name == name);
        field.expect("a field").reference
    };
    let calculated = |name: &str| of_field(name, FieldEvent::Calculate);
    let screen = ActionPlace::Annotation(SCREEN);

    for document in saved("a field that is calculated", |editor| {
        for name in ["total", "net", "note"] {
            let sum = script("event.value = 2;");
            editor
                .set_actions(&calculated(name), &[sum])
                .expect("a script");
        }
        editor.set_actions(&calculated("total"), &[]).expect("none");
        let next = [Action::Named(b"NextPage".to_vec())];
        editor.set_actions(&screen, &next).expect("an action");
        editor.set_actions(&screen, &[]).expect("none");
        editor
            .set_actions(&of_field("note", FieldEvent::Enter), &[])
            .expect("none");
    }) {
        assert_eq!(
            order(&document),
            [number("net", &document), number("note", &document)]
        );
        assert!(document.actions_at(&screen).is_empty());
        assert!(document.actions_at(&calculated("total")).is_empty());
        assert_eq!(
            source_at(&document, &calculated("note")),
            "event.value = 2;"
        );
        // The one that shared its other action has it still, and the one it was taken from has
        // none.
        let enters = |name: &str| document.actions_at(&of_field(name, FieldEvent::Enter));
        assert_eq!(enters("total"), [Action::Named(b"NextPage".to_vec())]);
        assert!(enters("note").is_empty());
    }

    // What is done to an annotation of a field is done to each that it has.
    for document in saved("a field of two widgets", |editor| {
        let first = Action::Named(b"FirstPage".to_vec());
        let place = of_field("twice", FieldEvent::Up);
        editor.set_actions(&place, &[first]).expect("an action");
    }) {
        for annotation in TWICE {
            let place = ActionPlace::AnnotationEvent {
                annotation,
                event: FieldEvent::Up,
            };
            assert_eq!(document.actions_at(&place).len(), 1, "{annotation}");
        }
    }
}

/// Whether an object of `document` says `text`, in a string or in a stream.
fn says(document: &Document, text: &str) -> bool {
    let cos = document.cos();
    let numbers: Vec<u32> = cos.xref().iter().map(|(number, _)| number).collect();
    numbers.into_iter().any(|number| {
        let at = ObjRef::new(number, 0);
        let object = cos.get(at).expect("an object");
        let stream = cos.stream_decoded(at).unwrap_or_default();
        let said = tinker_pdf::inspect::spelled(document, &object);
        said.contains(text) || String::from_utf8_lossy(&stream).contains(text)
    })
}

/// An action that two annotations have in an object of its own, and the script in a stream that
/// it names, are in the document until neither has it: a rewrite then has none of them, nor of a
/// script of the document that another has taken the place of.
#[test]
fn what_is_replaced_is_out_of_the_document() {
    let input = document();
    let document = Document::open(input.clone()).expect("it opens");
    let mut editor = document.editor();
    let [action, source] = [(); 2].map(|()| editor.allocate());
    let data = b"var kept;".to_vec();
    editor.put_stream(
        source,
        StreamData {
            dict: Dict::new(),
            data,
        },
    );
    let mut script_of = Dict::new();
    script_of.insert(
        editor.intern(b"S"),
        Object::Name(editor.intern(b"JavaScript")),
    );
    script_of.insert(editor.intern(b"JS"), Object::Ref(source));
    editor.put(action, Object::Dict(script_of));
    for annotation in [LINK, SCREEN] {
        let mut dict = editor
            .get(annotation)
            .expect("it")
            .as_dict()
            .expect("it")
            .clone();
        dict.insert(editor.intern(b"A"), Object::Ref(action));
        editor.put(annotation, Object::Dict(dict));
    }
    editor
        .set_document_script("own", "var first;")
        .expect("a script");
    let whole = WriteOptions {
        original_numbers: true,
        ..WriteOptions::default()
    };
    let bytes = editor.save(&whole);
    let furnished = rewritten("an action of two", &input, &bytes);
    assert!(says(&furnished, "var kept;") && says(&furnished, "var first;"));

    let next = [Action::Named(b"NextPage".to_vec())];
    let mut editor = furnished.editor();
    editor
        .set_actions(&ActionPlace::Annotation(LINK), &next)
        .expect("an action");
    editor
        .set_document_script("own", "var second;")
        .expect("a script");
    let one = rewritten("an action of one", &bytes, editor.save(&whole));
    assert!(says(&one, "var kept;"), "the other has it");
    assert!(!says(&one, "var first;") && says(&one, "var second;"));

    editor
        .set_actions(&ActionPlace::Annotation(SCREEN), &[])
        .expect("none");
    assert_eq!(editor.remove_document_script("own"), Ok(true));
    let none = rewritten("an action of none", &bytes, editor.save(&whole));
    assert!(!says(&none, "var kept;") && !says(&none, "var second;"));
}

/// What cannot be set is refused by name, and the document is as it was.
#[test]
fn what_cannot_be_set_changes_nothing() {
    let input = document();
    let document = Document::open(input).expect("it opens");
    let mut editor = document.editor();
    editor.keep_journal();
    let untouched = editor.save(&incremental());
    let next = || Action::Named(b"NextPage".to_vec());
    let nowhere = |page| ActionPlace::Page {
        page,
        event: PageEvent::Opened,
    };
    let on = |annotation, event| ActionPlace::AnnotationEvent { annotation, event };
    let shown = FieldEvent::PageShown;
    let unwritable = |subtype: &str, entry: &'static str| -> (String, &'static str) {
        (subtype.to_owned(), entry)
    };
    for (place, action, refused) in [
        (nowhere(2), next(), ActionError::NoSuchPage(2)),
        (
            of_field("nobody", FieldEvent::Enter),
            next(),
            ActionError::NoSuchField("nobody".to_owned()),
        ),
        (
            ActionPlace::Annotation(SQUARE),
            next(),
            ActionError::NotThere(SQUARE),
        ),
        (on(LINK, shown), next(), ActionError::NotThere(LINK)),
        (on(LAYER, shown), next(), ActionError::NotThere(LAYER)),
        (
            on(SCREEN, FieldEvent::Format),
            script("1;"),
            ActionError::OfAField(FieldEvent::Format),
        ),
        (
            ActionPlace::Document(DocumentEvent::WillSave),
            next(),
            ActionError::NotAScript("Named".to_owned()),
        ),
        (
            of_field("net", FieldEvent::Validate),
            Action::ResetForm(FieldSelection::All),
            ActionError::NotAScript("ResetForm".to_owned()),
        ),
    ] {
        assert_eq!(
            editor.set_actions(&place, &[action]),
            Err(refused),
            "{place:?}"
        );
    }
    let nothing = editor.set_actions(&ActionPlace::Annotation(LINK), &[]);
    assert_eq!(nothing, Err(ActionError::LinkToNothing(LINK)));
    let too_long = "x".repeat(tinker_pdf_cos::limits::MAX_SCRIPT_LEN + 1);
    let no_page = Destination::Explicit {
        page_index: Some(9),
        page_ref: None,
        kind: DestKind::Fit,
    };
    for (action, (subtype, entry)) in [
        (Action::GoTo(no_page), unwritable("GoTo", "D")),
        (
            Action::GoTo(Destination::Uri(b"a:b".to_vec())),
            unwritable("GoTo", "D"),
        ),
        (Action::Uri(Vec::new()), unwritable("URI", "URI")),
        (Action::Uri("h\u{e4}".into()), unwritable("URI", "URI")),
        (Action::Named(Vec::new()), unwritable("Named", "N")),
        (Action::Launch { file: None }, unwritable("Launch", "F")),
        (Action::GoToDp { part: None }, unwritable("GoToDp", "Dp")),
        (
            Action::Hide {
                targets: Vec::new(),
                hide: true,
            },
            unwritable("Hide", "T"),
        ),
        (
            Action::Rendition(RenditionAction::default()),
            unwritable("Rendition", "OP"),
        ),
        (
            Action::SubmitForm(SubmitForm::default()),
            unwritable("SubmitForm", "F"),
        ),
        (script(&too_long), unwritable("JavaScript", "JS")),
        (
            Action::JavaScript(Script::Oversize(9)),
            unwritable("JavaScript", "JS"),
        ),
        (
            Action::Other {
                subtype: b"Fold".to_vec(),
            },
            unwritable("Fold", "S"),
        ),
    ] {
        // One that comes after others keeps those from being set too.
        match editor.set_actions(&ActionPlace::Open, &[next(), action]) {
            Err(ActionError::Unwritable(why)) => {
                assert_eq!((why.subtype, why.entry), (subtype, entry));
            }
            other => panic!("{subtype}: {other:?}"),
        }
    }
    let refused = editor.set_document_script("long", &too_long);
    assert!(matches!(refused, Err(ActionError::Unwritable(_))));
    assert!(editor.save(&incremental()) == untouched);
    assert_eq!(editor.undo(), None, "none of them is an entry");
}
