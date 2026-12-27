//! Any value may be an object of its own, named by a reference (7.3.10): a document reads,
//! draws and is edited the same whichever way its values are written.
//!
//! Each test makes the twin of a document, which has every value of every dictionary and
//! array in an object of its own and names it through one that is the reference to it
//! ([`apart`]), and holds what the engine makes of the twin to what it makes of the document
//! ([`readings`]). A reader that sees a value only where the value stands in its dictionary,
//! or only in the object that is named there, fails here, under the name of the reading that
//! misses it; and an edit that puts something in the place of such a value, and not into it,
//! under the edit's.
//!
//! The same readings hold what is read of a document that arrives in parts to what is read
//! of the whole of it.

#![cfg_attr(
    not(feature = "full"),
    allow(
        dead_code,
        unused_imports,
        unused_variables,
        reason = "a build that leaves some of the parts out runs the tests of the others"
    )
)]

mod annotation_support;
mod arriving_support;
mod region_support;
mod render_support;
mod written_support;

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Debug;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use arriving_support::without_each_part;
use render_support::{curvy_font, raw_pdf, raw_stream, SpotSpaces};
use tinker_pdf::bookmarks::{self, GenerateOptions};
use tinker_pdf::form_actions::{
    import_data, import_file, import_file_with, submission, ActionPlace, DocumentEvent, PageEvent,
    Sender, SentAnnotations, SentFile, SubmitForm, SubmitFormat, SubmitMethod,
};
use tinker_pdf::form_batch::{export, ExportFormat};
use tinker_pdf::form_data::{
    self, export_annotations, import_annotations, AnnotationExport, AnnotationImport, FdfFile,
    FormData, KnownAnnotations,
};
use tinker_pdf::form_detect::create_fields;
use tinker_pdf::geometry::{self, Insets, PaperSize, Resize};
use tinker_pdf::media::MediaContent;
use tinker_pdf::page_objects::{self, ObjectKind};
use tinker_pdf::pagination::Tokens;
use tinker_pdf::portfolio::{PortfolioDetail, PortfolioValue, PortfolioView};
use tinker_pdf::print_marks::{MarkCarrier, PrintMarks};
use tinker_pdf::recolour::{self, DeviceSpace, RecolourOptions};
use tinker_pdf::review::{self, State, Summary};
use tinker_pdf::signature;
use tinker_pdf::space_audit::{self, SpaceUse};
use tinker_pdf::spelling;
use tinker_pdf::structure_edit::{ElementPlace, ElementRole, RemovedKids};
use tinker_pdf::thumbnails::{self, ThumbnailOptions};
use tinker_pdf::typeset::{TextFont, TextStyle};
use tinker_pdf::write::{ContentPolicy, Standard14Programs};
#[cfg(feature = "html")]
use tinker_pdf::HtmlBox;
use tinker_pdf::{
    annotate, clean, field_flags, impose, inspect, outline_text, redact, structure, structure_edit,
    trim, write, AccessibleHtmlOptions, Action, AnnotationKind, ArchivalLevel, ArchivalPart,
    ArchivalProfile, BilevelCodec, Bitmap, CacheLimits, ContinuousCodec, Date, DefectKind, Dict,
    Document, DocumentEditor, DocumentError, Encryption, ExportOptions, Field, FieldEvent,
    FieldKind, FileChecksum, FileHolder, FileRelationship, FindingKind, FlattenPolicy,
    HostResources, ImagePolicy, ImageRecoding, InferenceOptions, LayerBase, LayerEntry,
    LayerMembership, LayerPolicy, MarkInfo, MathOptions, Merge, MergeOptions, Name,
    NewAssociatedFile, NewField, NewFieldKind, NewLayerConfiguration, ObjRef, Object, OpenOptions,
    PageArrangement, PageMode, PageTransition, Rect, RenderOptions, ResourceName, ResourceProvider,
    Sanitise, SaveOptions, Script, StampPlacement, SvgOptions, TableOptions, TableSource,
    TransitionStyle, VisualOptions, WriteMode, WriteOptions,
};
use tinker_pdf_cos::form::needs_appearances;
use tinker_pdf_cos::WarningKind;
use written_support::{Handed, Key, Locked};

/// The twin of the document `bytes` is: each value of its dictionaries and arrays is an
/// object of its own, down to the numbers of a rectangle.
///
/// What the standard has written where it is used stays there: a reference; the objects a
/// file is stored in (7.5.7, 7.5.8.2); the extensions a catalog declares (7.12.1); and
/// what a signature over a span of the file says (12.8.1). The length of a stream is the
/// writer's.
fn apart(label: &str, bytes: &[u8]) -> Vec<u8> {
    let document = opened(bytes);
    let mut editor = document.editor();
    let last = editor.allocate().num;
    let mut twin = Twin {
        stored: [&b"XRef"[..], b"ObjStm"].map(|kind| editor.intern(kind)),
        span: editor.intern(b"ByteRange"),
        extensions: editor.intern(b"Extensions"),
        at: ObjRef::new(0, 0),
        copies: Vec::new(),
    };
    for number in 1..last {
        twin.at = ObjRef::new(number, 0);
        let Some(object) = editor.get(twin.at) else {
            continue;
        };
        if let Some(dict) = object.as_dict() {
            let kind = dict.get_name(Name::TYPE);
            if kind.is_some_and(|kind| twin.stored.contains(&kind)) {
                continue;
            }
            let dict = twin.spread(&mut editor, dict);
            assert!(editor.put_dict_stated(twin.at, dict), "{label}: {number}");
        } else if object.as_array().is_some() {
            let array = twin.within(&mut editor, &object);
            editor.put_stated(twin.at, array);
        }
    }
    let out = rewrite(&editor);
    written_support::rewritten(label, bytes, Handed::from(&out).with_copies(twin.copies));
    out
}

/// The twin of a document while its values are taken apart.
struct Twin {
    /// The types of the objects a file is stored in.
    stored: [Name; 2],
    /// `/ByteRange`, which the dictionary of a signature has, and `/Extensions`.
    span: Name,
    extensions: Name,
    /// The object whose values are taken apart.
    at: ObjRef,
    /// Each object that was made, with the one its value is of: what is wrong with a value
    /// is counted once.
    copies: Vec<(ObjRef, ObjRef)>,
}

impl Twin {
    /// `dict` with a reference for each value.
    fn spread(&mut self, editor: &mut DocumentEditor, dict: &Dict) -> Dict {
        let is_signature = dict.contains_key(self.span);
        let mut out = Dict::new();
        for (key, value) in dict.iter() {
            let stays = is_signature || *key == Name::LENGTH || *key == self.extensions;
            let value = match stays {
                true => value.clone(),
                false => self.own(editor, value),
            };
            out.insert(*key, value);
        }
        out
    }

    /// `value` with a reference for each value it holds.
    fn within(&mut self, editor: &mut DocumentEditor, value: &Object) -> Object {
        match value {
            Object::Array(items) => {
                Object::Array(items.iter().map(|item| self.own(editor, item)).collect())
            }
            Object::Dict(dict) => Object::Dict(self.spread(editor, dict)),
            value => value.clone(),
        }
    }

    /// A reference to `value`, in an object of its own, by way of another.
    fn own(&mut self, editor: &mut DocumentEditor, value: &Object) -> Object {
        if matches!(value, Object::Ref(_) | Object::Null) {
            return value.clone();
        }
        let mut value = self.within(editor, value);
        for _ in 0..2 {
            let own = editor.allocate();
            editor.put_stated(own, value);
            self.copies.push((own, self.at));
            value = Object::Ref(own);
        }
        value
    }
}

fn opened(bytes: &[u8]) -> Document {
    Document::open(bytes.to_vec()).expect("the document opens")
}

/// What `editor` holds, written whole. What it writes is held by whoever asks for it.
fn rewrite(editor: &DocumentEditor) -> Vec<u8> {
    editor.save(&WriteOptions {
        mode: WriteMode::Rewrite,
        ..WriteOptions::default()
    })
}

/// What the engine makes of a document: each reading by its name.
type Readings = Vec<(String, String)>;

/// `value` as text, without the numbers of the objects it names, which the twin of a
/// document has others of, and without whether what may be an object of its own is one,
/// which everything in the twin is.
fn told(value: &impl Debug) -> String {
    let text = format!("{value:#?}");
    let mut out = String::with_capacity(text.len());
    let mut rest = text.as_str();
    while let Some(at) = rest.find("ObjRef {") {
        let (before, from) = rest.split_at(at);
        rest = from.split_once('}').map_or("", |(_, after)| after);
        let wrapped = [("Some(", "None"), ("Object(", "Direct")];
        let wrapped = wrapped.into_iter().find_map(|(wrap, bare)| {
            let before = before.trim_end().strip_suffix(wrap)?;
            Some((before, bare))
        });
        match wrapped {
            Some((before, bare)) => {
                out.push_str(before);
                out.push_str(bare);
                rest = rest.split_once(')').map_or("", |(_, after)| after);
            }
            None => {
                out.push_str(before);
                out.push_str("ObjRef");
            }
        }
    }
    out + rest
}

/// What `findings` say, sorted. A validator goes from object to object, so which of them
/// comes first is told by which object holds what is found, and that is no difference
/// between a document and its twin.
fn found(findings: &[impl Debug]) -> String {
    let mut said: Vec<String> = findings.iter().map(told).collect();
    said.sort();
    said.join("\n")
}

/// What each stream is for that the document leads to, with how long its data is: no value is
/// one, so the twin has the document's and no other. What a file is stored in is its own.
fn uses(document: &Document) -> Vec<(SpaceUse, usize)> {
    let is_led_to = |of: SpaceUse| {
        !matches!(
            of,
            SpaceUse::CrossReference | SpaceUse::OldRevisions | SpaceUse::Unreferenced
        )
    };
    let audit = space_audit::audit(document, usize::MAX);
    let led_to = audit.largest.iter().filter(|space| is_led_to(space.of));
    let mut streams: Vec<(SpaceUse, usize)> = led_to
        .filter_map(|space| {
            let data = document.cos().stream_raw(space.object).ok()?;
            Some((space.of, data.len()))
        })
        .collect();
    streams.sort_unstable();
    streams
}

/// Everything a document says and draws.
fn readings(document: &Document) -> Readings {
    let mut out = Readings::new();
    let mut say = |name: &str, text: String| out.push((name.to_owned(), text));
    let kinds: Vec<_> = document
        .validate()
        .iter()
        .map(|defect| defect.kind)
        .collect();
    say("defects", told(&kinds));
    say("version", document.pdf_version());
    say("metadata", told(&document.metadata()));
    say("xmp", told(&document.xmp_metadata()));
    say("language", told(&document.language()));
    say("page mode", told(&document.page_mode()));
    say("page layout", told(&document.page_layout()));
    say("marks", told(&document.mark_info()));
    say("viewer", told(&document.viewer_preferences()));
    say("extensions", told(&document.extensions()));
    say("outline", told(&document.outline()));
    say("bookmarks", told(&bookmarks::of(document)));
    let headings = bookmarks::generate(document, &GenerateOptions::default());
    say("headings", told(&headings));
    say("articles", told(&document.article_threads()));
    say("labels", told(&document.page_labels()));
    say("label ranges", told(&document.page_label_ranges()));
    say("attachments", told(&document.attachments()));
    say("portfolio", told(&document.portfolio()));
    say("its files", told(&document.portfolio_files()));
    say("templates", told(&document.page_templates()));
    say("review", told(&review::of(document)));
    say("renditions", told(&document.renditions()));
    // Of what has nothing in it, which would be a reference to it in the twin.
    for path in [
        "Root/Pages/Count",
        "pages/*/MediaBox/2",
        "pages/*/Resources/Font/*/BaseFont",
        "pages/*/Annots/*/Subtype",
    ] {
        let found = inspect::find(document, path).map(|findings| {
            let found = findings.found.into_iter();
            let found = found.map(|at| (at.label, inspect::spelled(document, &at.value)));
            (found.collect::<Vec<_>>(), findings.is_cut)
        });
        say("at a path", told(&found));
    }
    say("what the streams are for", told(&uses(document)));
    let editor = document.editor();
    let elsewhere = editor.external_streams(true).into_iter();
    let elsewhere = elsewhere.map(|stream| editor.check_internalise(stream));
    say(
        "streams of other files",
        told(&elsewhere.collect::<Vec<_>>()),
    );
    say("associated files", told(&document.associated_files()));
    say("intents", told(&document.output_intents()));
    say("features", told(&document.feature_report()));
    let configurations = 0..document.layer_configurations().len();
    for configuration in std::iter::once(None).chain(configurations.map(Some)) {
        say("layers", told(&document.layers_in(configuration)));
    }
    say("configurations", told(&document.layer_configurations()));
    say("layer tree", told(&document.layer_tree(None)));
    let html = document.accessible_html(&AccessibleHtmlOptions::default());
    say("semantic HTML", told(&html));
    say("fields", told(&document.form_fields()));
    for widget in document
        .form_fields()
        .iter()
        .flat_map(|field| &field.widgets)
    {
        say("field look", told(&document.field_look(*widget)));
        say("button face", told(&document.button_face(*widget)));
    }
    let asked = RefCell::new(Vec::new());
    let nothing = |word: &str, language: Option<&str>| {
        asked
            .borrow_mut()
            .push((word.to_owned(), language.map(str::to_owned)));
        false
    };
    say("spelling", told(&spelling::of(document, &nothing)));
    say("words", told(&asked.into_inner()));
    say("needs looks", told(&needs_appearances(document.cos())));
    for format in [ExportFormat::Csv, ExportFormat::Json, ExportFormat::Xml] {
        say("form as a text", told(&export(document, format)));
    }
    let method = SubmitMethod::Post;
    let coordinates = false;
    for format in [
        SubmitFormat::default(),
        SubmitFormat::Fdf {
            updates: false,
            annotations: SentAnnotations::Own,
            file: SentFile::Named,
        },
        SubmitFormat::Xfdf,
        SubmitFormat::Html {
            method,
            coordinates,
        },
    ] {
        let action = SubmitForm {
            url: Some("https://example.org/".to_owned()),
            empty_fields: true,
            format,
            ..SubmitForm::default()
        };
        let sender = Sender {
            user: Some("Ada"),
            ..Sender::default()
        };
        let sent = submission(&document.editor(), &action, &sender);
        // An FDF file has the identifier of the document it is of, which its twin has not.
        let sent = sent.map(|sent| match form_data::read_fdf(&sent.body) {
            Ok(data) => {
                let annotations = form_data::read_fdf_annotations(&sent.body);
                let annotations = annotations.expect("the same file");
                told(&(data, annotations.annotations().collect::<Vec<_>>()))
            }
            Err(_) => String::from_utf8_lossy(&sent.body).into_owned(),
        });
        say("submission", told(&sent));
    }
    let exported = export_annotations(&document.editor(), &AnnotationExport::default());
    let exported = exported.map(|exported| {
        let annotations: Vec<_> = exported.data.annotations().collect();
        (annotations, exported.left, exported.cut)
    });
    say("annotations of a file", told(&exported));
    say("calculation order", told(&document.calculation_order()));
    say("scripts", told(&document.document_scripts()));
    say("catalog scripts", told(&document.catalog_scripts()));
    say(
        "opening actions",
        told(&document.actions_at(&ActionPlace::Open)),
    );
    let closing = ActionPlace::Document(DocumentEvent::WillClose);
    say("closing actions", told(&document.actions_at(&closing)));
    for field in document.form_fields() {
        let at = |event| {
            let name = field.name.clone();
            document.actions_at(&ActionPlace::Field { name, event })
        };
        let events = FieldEvent::ALL.into_iter().map(|event| (event, at(event)));
        let done = events.filter(|(_, actions)| !actions.is_empty());
        say("actions of a field", told(&done.collect::<Vec<_>>()));
    }
    say("script summary", told(&document.script_summary()));
    say("certification", told(&document.certification()));
    for mut signature in document.signatures() {
        signature.spans.clear();
        signature.contents_at = None;
        say("signature", told(&signature));
    }
    say("archive", found(&document.validate_pdfa().findings));
    say("accessibility", found(&document.validate_pdfua().findings));
    say("printing", found(&document.validate_pdfx().findings));
    say("structure", told(&document.structure()));
    say("structure check", told(&structure::check(document)));
    let export = document.export(&ExportOptions::default());
    say("export", told(&export));
    say("markdown", export.markdown());
    for font in document.fonts() {
        say("font", told(&(&font.name, font.kind, font.is_embedded())));
    }
    for page in document.pages() {
        let index = page.index();
        let mut say = |name: &str, text: String| out.push((format!("page {index}: {name}"), text));
        let boxes = [
            page.media_box(),
            page.crop_box(),
            page.bleed_box(),
            page.trim_box(),
            page.art_box(),
        ];
        say("boxes", told(&(boxes, page.rotation(), page.user_unit())));
        let shown = (page.transition(), page.display_duration());
        say("presentation", told(&shown));
        let events = [PageEvent::Opened, PageEvent::Closed];
        let done = events.map(|event| {
            let place = ActionPlace::Page { page: index, event };
            document.actions_at(&place)
        });
        say("actions", told(&done));
        say("links", told(&page.links()));
        let annotations = page.annotations();
        say("annotations", told(&annotations));
        // An annotation in the page's own array has no object to ask for, and its twin has.
        let own = annotations.iter().filter_map(|of| of.reference);
        let actions = own.map(|of| document.actions_of(of));
        let actions = actions.filter(|actions| !actions.is_empty());
        say("actions", told(&actions.collect::<Vec<_>>()));
        let listed = page.annotation_list();
        say("annotation list", told(&listed));
        say("artworks", told(&page.artworks()));
        let media = page.media();
        say("media", told(&media));
        let sounds = media
            .iter()
            .filter_map(|annotation| match &annotation.content {
                MediaContent::Sound(sound) => sound.as_ref(),
                _ => None,
            });
        let sounds = sounds.map(|sound| {
            let samples = sound.samples(document);
            (samples.map(Vec::from_iter), sound.wave(document))
        });
        say("sounds", told(&sounds.collect::<Vec<_>>()));
        say("viewports", told(&page.viewports()));
        say("scale", told(&page.scale_at(20.0, 20.0)));
        let measured = (0..listed.annotations.len()).map(|index| page.scale_of(index));
        say("scales", told(&measured.collect::<Vec<_>>()));
        say("files", told(&page.associated_files()));
        say("text", told(&page.text()));
        say("structured text", told(&page.structured_text()));
        say(
            "inferred",
            told(&page.inferred_order(&InferenceOptions::default())),
        );
        say("stated tables", told(&page.stated_tables()));
        say("tables", told(&page.tables(TableSource::default())));
        say(
            "inferred tables",
            told(&page.inferred_tables(&TableOptions::default())),
        );
        say("detected fields", told(&page.detected_fields()));
        say("formulas", told(&page.math(&MathOptions::default())));
        say("images", told(&page.images()));
        say("spots", told(&page.spot_colorants()));
        let thumbnail = page.thumbnail().map(|read| {
            let shape = |read: Bitmap| (read.width, read.height, read.format, digest(&read.data));
            read.map(shape)
        });
        say("thumbnail", told(&thumbnail));
        let options = RenderOptions::default();
        say("analysis", told(&page.analysis(&options)));
        let drawn = page.render(&options);
        say("warnings of a render", told(&drawn.warnings));
        let size = (drawn.width, drawn.height);
        say("render", format!("{size:?} {:016x}", digest(&drawn.data)));
        say("vectors", told(&page.to_svg(&SvgOptions::default())));
    }
    out
}

/// A digest of `data`, to tell two renders apart by (FNV-1a).
fn digest(data: &[u8]) -> u64 {
    data.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Every reading of the twin that is not the document's own, with the first line they
/// differ in.
fn differences(document: &Readings, twin: &Readings) -> Vec<String> {
    let mut out = Vec::new();
    if document.len() != twin.len() {
        out.push(format!("{} readings and {}", document.len(), twin.len()));
    }
    for ((name, one), (_, other)) in document.iter().zip(twin) {
        if one == other {
            continue;
        }
        let mut lines = one.lines().zip(other.lines()).enumerate();
        let first = match lines.find(|(_, (one, other))| one != other) {
            Some((at, (one, other))) => {
                let same = one.chars().zip(other.chars());
                let same = same.take_while(|(one, other)| one == other).count();
                let cut = |line: &str| {
                    let from = line.chars().skip(same.saturating_sub(60));
                    from.take(160).collect::<String>()
                };
                format!("line {}: {:?} and {:?}", at + 1, cut(one), cut(other))
            }
            None => format!(
                "{} lines and {}",
                one.lines().count(),
                other.lines().count()
            ),
        };
        out.push(format!("{name}: {first}"));
    }
    out
}

/// The committed documents, without those that are locked: a value in an object of its own
/// is encrypted by that object's number.
fn committed() -> Vec<(String, Vec<u8>)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut paths: Vec<PathBuf> = Vec::new();
    for directory in ["testdata", "testdata/versions", "fuzz/corpus/render_page"] {
        let entries = std::fs::read_dir(root.join(directory)).expect("the committed documents");
        let files = entries.filter_map(|entry| Some(entry.ok()?.path()));
        paths.extend(files.filter(|path| path.extension().is_some_and(|kind| kind == "pdf")));
    }
    paths.sort();
    let mut out = Vec::new();
    for path in paths {
        let bytes = std::fs::read(&path).expect("a committed document");
        if !opened(&bytes).is_encrypted() {
            let name = path.file_name().expect("a file").to_string_lossy();
            out.push((name.into_owned(), bytes));
        }
    }
    out
}

/// The committed books and drawings, as the documents they are converted to.
#[cfg(feature = "full")]
fn converted() -> Vec<(String, Vec<u8>)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/formats");
    ["book.epub", "drawing.svg", "notes.md", "page.html"]
        .into_iter()
        .map(|name| {
            let bytes = std::fs::read(root.join(name)).expect("a committed book");
            let document = match name.ends_with(".md") {
                true => Document::open_markdown(bytes, &OpenOptions::default()).expect("it opens"),
                false => opened(&bytes),
            };
            let document = written_support::synthesised(name, document);
            (name.to_owned(), document.cos().bytes().to_vec())
        })
        .collect()
}

/// Pages whose fonts, colours, shadings and pictures the engine's own tests draw.
fn drawn() -> Vec<(String, Vec<u8>)> {
    let mut out = vec![
        ("axial", render_support::axial_page()),
        ("radial", render_support::radial_page()),
        ("intents", render_support::intents_page()),
        ("substituted", render_support::substituted_cjk_page()),
        ("symbols", render_support::symbols_page()),
        (
            "spots",
            render_support::spot_page(2, SpotSpaces::DeviceN).bytes,
        ),
        ("halftone", render_support::halftone_page()),
        ("every kind", annotation_support::page_of_every_kind()),
        (
            "placed",
            render_support::placed_page(90, 0x18, render_support::PLACED_RECT, None),
        ),
    ];
    let fixtures = region_support::fixtures().into_iter();
    let fixtures = fixtures.filter(|page| !page.name.contains("minified"));
    out.extend(fixtures.map(|page| (page.name, page.bytes)));
    out.into_iter()
        .map(|(name, bytes)| (name.to_owned(), bytes))
        .collect()
}

/// What one of `document`'s pages draws that `twin`'s does not or draws in another way, thing by
/// thing.
fn drawn_otherwise(document: &Document, twin: &Document) -> Vec<String> {
    let options = VisualOptions {
        render: RenderOptions {
            scale: 0.5,
            ..RenderOptions::default()
        },
        objects: true,
        ..VisualOptions::default()
    };
    let mut out = Vec::new();
    for (page, other) in document.pages().iter().zip(&twin.pages()) {
        let compared = page.compare_visually(other, &options);
        if !compared.is_same() {
            let differ = told(&(&compared.regions, &compared.objects));
            out.push(format!("page {}: {differ}", page.index()));
        }
    }
    out
}

/// Holds the readings of each of `documents` to those of its twin.
fn read_the_same(documents: Vec<(String, Vec<u8>)>) {
    let mut out = Vec::new();
    for (name, bytes) in documents {
        let twin = opened(&apart(&name, &bytes));
        // Both are written by one writer, so that neither says more of its file.
        let plain = rewrite(&opened(&bytes).editor());
        written_support::rewritten(&name, &bytes, &plain);
        let plain = opened(&plain);
        let mut differ = differences(&readings(&plain), &readings(&twin));
        differ.extend(drawn_otherwise(&plain, &twin));
        out.extend(differ.into_iter().map(|line| format!("{name}: {line}")));
    }
    assert!(out.is_empty(), "{} differ:\n{}", out.len(), out.join("\n"));
}

/// A document that states something of everything a reader asks a catalog, a page, a form
/// field, an annotation, an outline item, a layer and a structure element for.
fn of_everything() -> Vec<u8> {
    let objects: &[(usize, &str)] = &[
        (
            1,
            "<< /Type /Catalog /Pages 2 0 R /Lang (en-GB) /PageMode /UseOutlines \
             /PageLayout /TwoColumnLeft \
             /MarkInfo << /Marked true /Suspects false /UserProperties true >> \
             /ViewerPreferences << /DisplayDocTitle true /Direction /R2L /PrintScaling /None \
             /NumCopies 2 /PrintPageRange [1 1] /Duplex /Simplex /HideToolbar true \
             /Enforce [/PrintScaling] /NonFullScreenPageMode /UseThumbs >> \
             /Version /1.7 /Threads [44 0 R 46 0 R] \
             /Extensions << /ADBE << /BaseVersion /1.7 /ExtensionLevel 3 >> >> \
             /PageLabels << /Nums [0 << /S /r /St 3 /P (intro ) >> 1 << /S /D /St 10 >>] >> \
             /Names << /Dests << /Names [(here) [4 0 R /XYZ 10 200 1.5]] >> \
             /EmbeddedFiles << /Names [(<1>plan.txt) 6 0 R (notes.txt) 40 0 R] >> \
             /Pages << /Names [(FIRST) 3 0 R] >> /Templates << /Names [(SLIP) 9 0 R] >> \
             /Renditions << /Names [(Harbour) 67 0 R] >> \
             /JavaScript << /Names [(open) << /S /JavaScript /JS (app.beep\\(0\\)) >>] >> >> \
             /Collection << /Type /Collection /View /T /D (<1>plan.txt) /Folders 5 0 R \
             /Sort << /S [/Topic /Size] /A [false true] >> /Schema << /Type /CollectionSchema \
             /Topic << /Type /CollectionField /Subtype /S /N (Topic) /O 2 /E true >> \
             /Size << /Type /CollectionField /Subtype /Size /N (Size) /O 1 /V false >> >> >> \
             /OpenAction [3 0 R /FitH 250] /Outlines 10 0 R /StructTreeRoot 20 0 R \
             /AcroForm 30 0 R /Perms << /DocMDP 39 0 R /UR3 89 0 R >> /Metadata 43 0 R \
             /OutputIntents [<< /Type /OutputIntent /S /GTS_PDFX /OutputCondition (Coated) \
             /OutputConditionIdentifier (Custom) /RegistryName (none) /Info (A press) \
             /DestOutputProfile 105 0 R /DestOutputProfileRef << /CheckSum <0102> \
             /ColorantTable [/Cyan /Gold] /ICCVersion (4.4) /ProfileCS (2CLR) \
             /ProfileName (A press) /URLs [<< /Type /Filespec /FS /URL \
             /F (https://example.org/press.icc) >>] >> /MixingHints << \
             /Solidities << /Gold 0.5 /Default 0 >> /PrintingOrder [/Cyan /Gold] \
             /DotGain << /Gold 107 0 R /Cyan << /FunctionType 2 /Domain [0 1] /C0 [0] \
             /C1 [0.9] /N 2 >> >> >> /SpectralData << /Gold 106 0 R >> >>] \
             /OCProperties << /OCGs [50 0 R 51 0 R] \
             /D << /Name (Default) /BaseState /OFF /ON [50 0 R] \
             /Order [(Layers) [50 0 R 51 0 R] [(Alone) 50 0 R]] /RBGroups [[50 0 R 51 0 R]] \
             /Locked [51 0 R] /Intent [/View /Design] /ListMode /VisiblePages \
             /AS [<< /Event /Print /Category [/Print] /OCGs [51 0 R] >>] >> \
             /Configs [<< /Name (Other) /BaseState /ON /OFF [50 0 R] >>] >> >>",
        ),
        (
            2,
            "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 /MediaBox [0 0 300 300] \
             /Resources << /Font << /F1 60 0 R /F2 62 0 R >> >> >>",
        ),
        (
            3,
            "<< /Type /Page /Parent 2 0 R /Contents 70 0 R /StructParents 0 /Tabs /S \
             /Annots [31 0 R 32 0 R 34 0 R 35 0 R 36 0 R 37 0 R 38 0 R 49 0 R 52 0 R 53 0 R] \
             /UserUnit 1.5 /B [45 0 R] /Thumb 97 0 R /Dur 4 \
             /Trans << /Type /Trans /S /Fly /D 2.5 /M /O /Di /None /SS 0.5 /B true >> \
             /VP [<< /Type /Viewport /BBox [0 0 150 150] /Name (Plan) \
             /Measure << /Type /Measure /Subtype /RL /R (1 in = 1 ft) \
             /X [<< /Type /NumberFormat /U (ft) /C 0.013889 /D 100 /F /D /O /P /PS ( ) \
             /SS ( ) >>] /D [<< /U (ft) /C 1 /D 1000 >>] /A [<< /U (sq ft) /C 1 >>] \
             /O [0 0] >> >>] >>",
        ),
        (
            4,
            "<< /Type /Page /Parent 2 0 R /Contents [71 0 R] /Rotate 90 \
             /CropBox [10 10 290 290] /BleedBox [12 12 288 288] /TrimBox [15 15 285 285] \
             /ArtBox [20 20 280 280] \
             /Group << /Type /Group /S /Transparency /CS /DeviceRGB /I true /K false >> \
             /Annots [80 0 R 81 0 R 82 0 R 83 0 R 84 0 R 85 0 R 86 0 R 87 0 R 88 0 R 92 0 R \
             93 0 R 94 0 R 95 0 R 96 0 R 54 0 R 63 0 R 18 0 R 29 0 R 42 0 R 102 0 R 103 0 R \
             104 0 R] /B [47 0 R] \
             /Resources << /Font << /F1 60 0 R /F2 62 0 R /T3 64 0 R >> \
             /ExtGState << /G1 72 0 R >> /Properties << /L0 50 0 R /L1 51 0 R >> \
             /ColorSpace << /Lab [/Lab << /WhitePoint [0.9505 1 1.089] /Range [-100 100 -100 \
             100] >>] /Cal [/CalRGB << /WhitePoint [0.9505 1 1.089] /Gamma [2.2 2.2 2.2] >>] \
             /Two [/Indexed /DeviceRGB 1 <FF00000000FF>] \
             /Spot [/Separation /Gold /DeviceCMYK << /FunctionType 2 /Domain [0 1] \
             /C0 [0 0 0 0] /C1 [0 0.2 0.8 0.1] /N 1 >>] >> \
             /Pattern << /P1 73 0 R /P2 << /PatternType 2 /Matrix [1 0 0 1 200 0] /Shading \
             << /ShadingType 2 /ColorSpace /DeviceRGB /Coords [0 0 60 0] /Extend [true true] \
             /Function << /FunctionType 3 /Domain [0 1] /Bounds [0.5] /Encode [0 1 0 1] \
             /Functions [<< /FunctionType 2 /Domain [0 1] /C0 [1 0 0] /C1 [0 1 0] /N 1 >> \
             << /FunctionType 2 /Domain [0 1] /C0 [0 1 0] /C1 [0 0 1] /N 2 >>] >> >> >> >> \
             /XObject << /X1 74 0 R /I1 75 0 R /I2 77 0 R /I3 17 0 R >> >> >>",
        ),
        // The folders of its portfolio, and a file that is in one of them.
        (5, "<< /Type /Folder /ID 0 /Name (All) /Child 8 0 R >>"),
        (
            6,
            "<< /Type /Filespec /F (plan.txt) /UF (plan.txt) /EF << /F 7 0 R >> \
             /CI << /Type /CollectionItem \
             /Topic << /Type /CollectionSubitem /D (Harbour) /P (The ) >> >> >>",
        ),
        (
            8,
            "<< /Type /Folder /ID 1 /Name (Plans) /Parent 5 0 R /Desc (To come) \
             /CreationDate (D:20260301120000+02'00') /CI << /Topic (All) >> >>",
        ),
        // A page that is a template alone, with a field on it.
        (
            9,
            "<< /Type /Template /MediaBox [0 0 200 100] /Contents 15 0 R /Annots [16 0 R] \
             /Resources << /Font << /F1 60 0 R >> >> >>",
        ),
        (
            16,
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T (slip) /V (CAB) /F 4 /P 9 0 R \
             /Rect [20 60 120 80] >>",
        ),
        (10, "<< /Type /Outlines /First 11 0 R /Last 12 0 R /Count 3 >>"),
        (
            11,
            "<< /Title (One) /Parent 10 0 R /Next 12 0 R /First 13 0 R /Last 13 0 R /Count 1 \
             /Dest [3 0 R /XYZ 0 200 0] /C [1 0 0] /F 3 /SE 22 0 R >>",
        ),
        (
            12,
            "<< /Title (Two) /Parent 10 0 R /Prev 11 0 R /First 14 0 R /Last 14 0 R /Count -1 \
             /A << /S /URI /URI (https://example.org/) >> >>",
        ),
        (13, "<< /Title (Three) /Parent 11 0 R /A << /S /GoTo /D (here) >> >>"),
        (14, "<< /Title (Four) /Parent 12 0 R /Dest (here) >>"),
        (
            20,
            "<< /Type /StructTreeRoot /K 21 0 R /ParentTreeNextKey 2 \
             /ParentTree << /Nums [0 [22 0 R 23 0 R] 1 24 0 R] >> \
             /RoleMap << /Heading /H1 >> /IDTree << /Names [(x1) 27 0 R] >> \
             /ClassMap << /Blue << /O /Layout /Color [0 0 1] /BBox [10 265 60 285] >> >> >>",
        ),
        (
            21,
            "<< /S /Document /P 20 0 R /K [22 0 R 23 0 R 24 0 R 25 0 R] /Lang (en) >>",
        ),
        (
            22,
            "<< /S /Heading /P 21 0 R /Pg 3 0 R /K 0 /T (head) /C [/Blue 0] /R 0 >>",
        ),
        (
            23,
            "<< /S /P /P 21 0 R /K [<< /Type /MCR /Pg 3 0 R /MCID 1 >>] /ActualText (second) \
             /A << /O /Layout /TextAlign /Center /SpaceBefore 4 >> >>",
        ),
        (
            24,
            "<< /S /Form /P 21 0 R /K << /Type /OBJR /Obj 31 0 R /Pg 3 0 R >> /Alt (a name) >>",
        ),
        (25, "<< /S /Table /P 21 0 R /K [26 0 R] /A << /O /Table /Summary (sum) >> >>"),
        (26, "<< /S /TR /P 25 0 R /K [27 0 R 28 0 R] >>"),
        (
            27,
            "<< /S /TH /P 26 0 R /ID (x1) /A [<< /O /Table /Scope /Column /ColSpan 1 \
             /Short (one) >> << /O /Layout /BorderStyle [/Solid null /None /Dashed] \
             /BorderThickness [1 2 3 4] /BorderColor [[1 0 0] null [0 1 0] [0 0 1]] \
             /Padding 2 /Width 40 >> 0 << /O /CSS-2.00 /font-size (small) >>] >>",
        ),
        (
            28,
            "<< /S /TD /P 26 0 R /A [<< /O /Table /ColSpan 2 /RowSpan 1 /Headers [(x1)] >> 0] >>",
        ),
        (
            30,
            "<< /Fields [16 0 R 31 0 R 32 0 R 33 0 R 34 0 R 35 0 R 38 0 R 48 0 R 52 0 R 53 0 R] \
             /NeedAppearances true /DA (/F1 10 Tf 0 g) /Q 1 /SigFlags 3 /CO [35 0 R] \
             /DR << /Font << /F1 60 0 R /ZaDb 61 0 R /Cv 55 0 R >> /ProcSet [/PDF /Text] >> >>",
        ),
        (
            31,
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T (name) /TU (Your name) \
             /V (Ada) /Lang (de) \
             /DV (Nobody) /MaxLen 12 /Ff 2 /F 4 /Rect [10 200 110 220] /P 3 0 R \
             /MK << /BC [0 0 1] /BG [0.9 0.9 1] >> /BS << /W 2 /S /D /D [3 2] >> \
             /StructParent 1 >>",
        ),
        (
            32,
            "<< /Type /Annot /Subtype /Widget /FT /Btn /T (agree) /V /Off /DV /Yes /AS /Off \
             /F 4 /Rect [10 170 26 186] /P 3 0 R /MK << /CA (4) >> \
             /AP << /N << /Yes 90 0 R /Off 91 0 R >> /D << /Yes 91 0 R /Off 90 0 R >> >> >>",
        ),
        (
            33,
            "<< /FT /Btn /Ff 49152 /T (size) /V /small /DV /large /Kids [36 0 R 37 0 R] \
             /Opt [(Small) (Large)] >>",
        ),
        (
            34,
            "<< /Type /Annot /Subtype /Widget /FT /Ch /Ff 131072 /T (city) \
             /Opt [[(osl) (Oslo)] [(par) (Paris)]] /V (osl) /DV (par) /I [0] /TI 0 /F 4 \
             /Rect [10 140 110 156] /P 3 0 R /DA (/F1 9 Tf 1 0 0 rg) /Q 2 >>",
        ),
        (
            35,
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T (total) /V (4) /F 4 \
             /Rect [10 110 110 126] /P 3 0 R /AA << /C << /S /JavaScript \
             /JS (AFSimple_Calculate\\(\"SUM\", new Array\\(\"name\"\\)\\);) >> \
             /F << /S /JavaScript /JS (AFNumber_Format\\(2, 0, 0, 0, \"\", true\\);) >> >> >>",
        ),
        (
            36,
            "<< /Type /Annot /Subtype /Widget /Parent 33 0 R /AS /small /F 4 /P 3 0 R \
             /Rect [40 170 56 186] /AP << /N << /small 90 0 R /Off 91 0 R >> >> >>",
        ),
        (
            37,
            "<< /Type /Annot /Subtype /Widget /Parent 33 0 R /AS /Off /F 4 /P 3 0 R \
             /Rect [70 170 86 186] /AP << /N << /large 90 0 R /Off 91 0 R >> >> >>",
        ),
        (
            38,
            "<< /Type /Annot /Subtype /Widget /FT /Sig /T (sign) /V 39 0 R /F 132 \
             /Rect [150 110 250 140] /P 3 0 R /AP << /N 90 0 R >> \
             /Lock << /Type /SigFieldLock /Action /Include /Fields [(name)] >> >>",
        ),
        (
            39,
            "<< /Type /Sig /Filter /Adobe.PPKLite /SubFilter /adbe.pkcs7.detached /Name (Ada) \
             /M (D:20240102030405Z) /Reason (I agree) /Location (London) \
             /ByteRange [0 10 20 10] /Contents <00> \
             /Reference [<< /Type /SigRef /TransformMethod /DocMDP \
             /TransformParams << /Type /TransformParams /P 2 /V /1.2 >> >> \
             << /Type /SigRef /TransformMethod /FieldMDP /TransformParams \
             << /Type /TransformParams /Action /Include /Fields [(name)] /V /1.2 >> >>] >>",
        ),
        (
            89,
            "<< /Type /Sig /Filter /Adobe.PPKLite /SubFilter /adbe.pkcs7.detached \
             /ByteRange [0 10 20 10] /Contents <00> \
             /Reference [<< /Type /SigRef /TransformMethod /UR3 /TransformParams \
             << /Type /TransformParams /V /2.2 /Msg (For readers) /P true \
             /Document [/FullSave] /Annots [/Create /Online] /Form [/FillIn /Fold] \
             /Signature [/Modify] /EF [/Import] >> >>] >>",
        ),
        (
            40,
            "<< /Type /Filespec /F (notes.txt) /UF (notes.txt) /Desc (Notes) \
             /AFRelationship /Data /EF << /F 41 0 R >> >>",
        ),
        // Two articles, one on each page.
        (44, "<< /Type /Thread /F 45 0 R /I << /Title (First) >> >>"),
        (
            45,
            "<< /Type /Bead /T 44 0 R /N 45 0 R /V 45 0 R /P 3 0 R /R [10 240 100 290] >>",
        ),
        (46, "<< /Type /Thread /F 47 0 R /I << /Title (Second) >> >>"),
        (
            47,
            "<< /Type /Bead /T 46 0 R /N 47 0 R /V 47 0 R /P 4 0 R /R [20 20 100 90] >>",
        ),
        (48, "<< /T (group) /Kids [49 0 R] >>"),
        (
            49,
            "<< /Type /Annot /Subtype /Widget /Parent 48 0 R /FT /Tx /T (inner) /V (in) /F 4 \
             /Rect [150 200 250 220] /P 3 0 R /Ff 33554432 /DV (out) /DS (font-size:9pt) \
             /RV (<body xmlns=\"http://www.w3.org/1999/xhtml\"><p>in</p></body>) >>",
        ),
        (50, "<< /Type /OCG /Name (Shown) /Intent /View /Usage << /Print << /PrintState /ON >> >> >>"),
        (51, "<< /Type /OCG /Name (Hidden) /Intent [/View /Design] >>"),
        (
            52,
            "<< /Type /Annot /Subtype /Widget /FT /Btn /Ff 65536 /T (send) /F 4 /P 3 0 R \
             /Rect [150 60 250 90] /DA (/F1 8 Tf 0 0 1 rg) /BS << /W 1 /S /B >> \
             /MK << /R 180 /BC [0 0.5 0] /BG [0.9] /CA (Send) /I 90 0 R /TP 5 \
             /IF << /SW /B /S /A /A [0 1] /FB true >> >> \
             /AA << /Fo << /S /Sound /Sound 41 0 R /Repeat true >> \
             /Bl << /S /Named /N /NextPage >> >> >>",
        ),
        (
            53,
            "<< /Type /Annot /Subtype /Widget /FT /Ch /Ff 2097152 /T (tongues) /F 4 /P 3 0 R \
             /Rect [150 10 250 50] /DA (/F1 8 Tf 0 g) /MK << /BG [0.9] >> \
             /Opt [[(en) (English)] (French) [(de) (German)] [(d) (German)]] \
             /V [(German) (French)] /I [1 3] /DV [(English) (French)] /TI 1 >>",
        ),
        // An action of each type that says more than a place, after one that every kind of
        // archive may have, so that what is said of the others is said in their order.
        (
            54,
            "<< /Type /Annot /Subtype /Link /Rect [170 275 190 285] /A << /S /Named \
             /N /NextPage /Next [<< /S /Hide /T [(name) 32 0 R] /H false >> \
             << /S /SetOCGState /PreserveRB false \
             /State [/OFF 50 0 R /Toggle 51 0 R] >> << /S /ResetForm /Fields [(name) 32 0 R] \
             /Flags 1 >> << /S /SubmitForm /F << /FS /URL /F (https://example.org/form) >> \
             /Fields [(name)] /Flags 534 >> << /S /ImportData /F (answers.fdf) >> \
             << /S /Trans /Trans << /S /Wipe /D 2 /Di 90 >> >> << /S /JavaScript \
             /JS (app.beep\\(0\\);) >> << /S /Sound /Sound 41 0 R /Volume 0.5 /Mix true >> \
             << /S /Movie /T (Harbour) /Operation /Pause /Start [90 600] /FWScale [3 2] \
             /FWPosition [0 1] /Mode /Repeat /ShowControls true >> << /S /Rendition /OP 0 \
             /AN 80 0 R /R 40 0 R /JS (play\\(\\);) >> << /S /GoTo3DView /TA 80 0 R \
             /V (Stern) >> << /S /RichMediaExecute /TA 80 0 R /CMD << /C (turn) \
             /A [(left) 90 true] >> >> << /S /Thread /F (other.pdf) /D (Harbours) /B 1 >> \
             << /S /GoToE /F (other.pdf) /D [1 /Fit] /T << /R /C /P 0 /A (clip) \
             /T << /R /P >> >> >>] >> >>",
        ),
        (
            18,
            "<< /Type /Annot /Subtype /Sound /Rect [230 275 250 285] /F 4 /Name /Mic \
             /Sound 19 0 R >>",
        ),
        (
            29,
            "<< /Type /Annot /Subtype /Movie /Rect [260 275 280 285] /F 4 /T (Harbour) \
             /Movie << /F 40 0 R /Aspect [160 120] /Rotate 90 /Poster 97 0 R >> \
             /A << /Start [90 600] /Duration <0000000100000000> /Rate 2 /Volume 0.5 \
             /ShowControls true /Mode /Repeat /Synchronous true /FWScale [3 2] \
             /FWPosition [0 1] >> >>",
        ),
        (
            42,
            "<< /Type /Annot /Subtype /RichMedia /Rect [260 260 280 270] /F 4 \
             /RichMediaContent 98 0 R /RichMediaSettings << /Type /RichMediaSettings \
             /Activation << /Condition /PV /Configuration 99 0 R /View 100 0 R \
             /Scripts [40 0 R] /Animation << /Subtype /Linear /PlayCount 3 /Speed 2 >> \
             /Presentation << /Style /Windowed /Window << /Width << /Default 300 /Max 600 \
             /Min 100 >> /Height << /Default 200 /Max 400 /Min 90 >> /Position \
             << /HAlign /Center /VAlign /Far /HOffset 4 /VOffset 6 >> >> /Transparent true \
             /NavigationPane true /Toolbar true /PassContextClick true >> >> \
             /Deactivation << /Condition /PI >> >> /3DU << /TSm 1 /TSn 1000 /TU (mm) >> >>",
        ),
        (
            98,
            "<< /Type /RichMediaContent /Assets << /Names [(notes.txt) 40 0 R] >> \
             /Configurations [99 0 R] /Views [100 0 R] >>",
        ),
        (
            99,
            "<< /Type /RichMediaConfiguration /Subtype /Video /Name (Harbour) \
             /Instances [101 0 R] >>",
        ),
        (
            100,
            "<< /Type /3DView /XN (Bow) /IN (bow) /MS /M \
             /C2W [1 0 0 0 1 0 0 0 1 0 0 -9] /CO 9 /Snapshot 97 0 R \
             /Params [<< /Instance 101 0 R /Data (lamp) >>] >>",
        ),
        (
            101,
            "<< /Type /RichMediaInstance /Subtype /Flash /Asset 40 0 R /Params \
             << /Type /RichMediaParams /FlashVars (a=b) /Settings 41 0 R \
             /Binding /Material /BindingMaterial (Sail) /CuePoints [<< /Type /CuePoint \
             /Subtype /Event /Name (Bell) /Time 1.5 \
             /A << /S /Named /N /NextPage >> >>] >> >>",
        ),
        // A font of the form's that has its program, which rich text is set in.
        (
            55,
            "<< /Type /Font /Subtype /TrueType /BaseFont /Curvy /FirstChar 65 /LastChar 67 \
             /Widths [640 640 640] /Encoding /WinAnsiEncoding /FontDescriptor \
             << /Type /FontDescriptor /FontName /Curvy /FontFamily (Curvy) /FontStretch /Normal \
             /FontWeight 400 /Flags 32 /FontBBox [-500 -300 1500 1000] /ItalicAngle 0 \
             /Ascent 750 /Descent -250 /CapHeight 700 /StemV 80 /FontFile2 56 0 R >> >>",
        ),
        // A choice of media: a part of a file, with all that is asked of its host.
        (
            63,
            "<< /Type /Annot /Subtype /Screen /Rect [200 275 220 285] /F 4 /T (Harbour) \
             /A << /S /Rendition /OP 0 /AN 63 0 R /R 67 0 R >> \
             /AA << /E << /S /Rendition /OP 2 /AN 63 0 R >> \
             /PC << /S /Rendition /OP 1 /AN 63 0 R >> >> >>",
        ),
        (
            67,
            "<< /Type /Rendition /S /SR /N (Harbour) /R [68 0 R] /MH << /C << /C true \
             /R 500000 /D << /V 8 /M 1 >> /Z << /V [320 200] /M 2 >> /P [/1.5 /1.7] \
             /L [(en) (nb)] /V [<< /U (vnd.adobe.swname:ADBE_Acrobat) /L [6 0] /H [9] \
             /LI false /HI false /OS [(win32)] >>] >> >> >>",
        ),
        (
            68,
            "<< /Type /Rendition /S /MR /N (Film) /C 69 0 R /P << /PL << /MU [<< /PID \
             << /U (vnd.adobe.swname:One) >> >>] >> /MH << /V 40 /C true /F 1 \
             /D << /S /T /T << /S /S /V 8 >> >> /A false /RC 2 >> >> /SP << /BE << /W 0 \
             /B [1 0 0] /O 0.5 /M 3 /F << /D [320 200] /RT 1 /P 2 /O 0 /T false \
             /UC false /R 1 /TT [(en) (Harbour)] >> >> >> >>",
        ),
        (
            69,
            "<< /Type /MediaClip /S /MCS /N (Part) /D 79 0 R /Alt [(en) (A part) () (Else)] \
             /MH << /B << /S /T /T << /S /S /V 3 >> >> >> \
             /BE << /E << /S /M /M (End) >> >> >>",
        ),
        (
            79,
            "<< /Type /MediaClip /S /MCD /N (Whole) /D 40 0 R /CT (text/plain) \
             /P << /TF (TEMPALWAYS) >> /Alt [(en) (All of it)] /PL << /A [<< /PID \
             << /U (vnd.adobe.swname:Two) >> >>] /NU [<< /PID << /L [2] >> >>] >> \
             /BE << /BU (http://example.org/) >> >>",
        ),
        (
            60,
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /FirstChar 65 /LastChar 67 \
             /Widths [667 700 722] /Encoding << /Type /Encoding /BaseEncoding /WinAnsiEncoding \
             /Differences [66 /germandbls] >> /FontDescriptor << /Type /FontDescriptor \
             /FontName /Helvetica /Flags 32 /FontBBox [-166 -225 1000 931] /ItalicAngle 0 \
             /Ascent 718 /Descent -207 /CapHeight 718 /StemV 88 /FontWeight 400 \
             /MissingWidth 250 >> >>",
        ),
        (61, "<< /Type /Font /Subtype /Type1 /BaseFont /ZapfDingbats >>"),
        (
            62,
            "<< /Type /Font /Subtype /Type0 /BaseFont /KozMin /Encoding /Identity-H \
             /DescendantFonts [<< /Type /Font /Subtype /CIDFontType0 /BaseFont /KozMin \
             /CIDSystemInfo << /Registry (Adobe) /Ordering (Japan1) /Supplement 2 >> /DW 800 \
             /W [1 [500 600] 5 7 400] /DW2 [880 -1000] /W2 [1 [-900 250 800]] \
             /FontDescriptor << /Type /FontDescriptor /FontName /KozMin /Flags 4 \
             /FontBBox [0 -200 1000 900] /ItalicAngle -12 /Ascent 880 /Descent -120 \
             /CapHeight 700 /StemV 80 >> >>] >>",
        ),
        (
            64,
            "<< /Type /Font /Subtype /Type3 /Name /Boxes /FontBBox [0 0 10 10] \
             /FontMatrix [0.1 0 0 0.1 0 0] /FirstChar 97 /LastChar 98 /Widths [12 8] \
             /Encoding << /Type /Encoding /Differences [97 /box /bar] >> \
             /CharProcs << /box 65 0 R /bar 66 0 R >> /Resources << >> >>",
        ),
        (
            72,
            "<< /Type /ExtGState /LW 3 /LC 1 /LJ 1 /ML 4 /D [[6 3] 0] /RI /Perceptual /FL 1 \
             /CA 0.5 /ca 0.75 /BM [/Multiply /Screen] /AIS false /TK true /OP true /op false \
             /OPM 1 /SA true /SMask << /Type /Mask /S /Luminosity /G 76 0 R /BC [0] >> >>",
        ),
        (
            80,
            "<< /Type /Annot /Subtype /Link /Rect [20 250 120 270] /Border [0 0 2 [3 1]] \
             /C [1 0 0] /H /I /QuadPoints [20 270 120 270 20 250 120 250] /F 4 \
             /A << /S /URI /URI (https://example.org/a) >> >>",
        ),
        (
            81,
            "<< /Type /Annot /Subtype /Link /Rect [130 250 180 270] /Dest [3 0 R /Fit] >>",
        ),
        (
            82,
            "<< /Type /Annot /Subtype /Highlight /Rect [20 220 120 240] /C [1 1 0] /CA 0.5 \
             /QuadPoints [20 240 120 240 20 220 120 220] /F 4 /T (Ada) /Contents (mark) \
             /M (D:20240102) /NM (h1) >>",
        ),
        (
            83,
            "<< /Type /Annot /Subtype /Line /Rect [20 190 130 215] /L [25 200 125 200] \
             /LE [/OpenArrow /Diamond] /IC [0 1 0] /C [0 0 1] /LL 6 /LLE 2 /Cap true /CP /Top \
             /CO [1 2] /IT /LineDimension /Contents (5 ft) /BS << /W 1.5 /S /S >> /F 4 \
             /DA (/F1 9 Tf 0 0 1 rg) /DS (font-weight:bold) \
             /RC (<body xmlns=\"http://www.w3.org/1999/xhtml\"><p>5 <i>ft</i></p></body>) >>",
        ),
        (
            84,
            "<< /Type /Annot /Subtype /Polygon /Rect [150 180 220 240] /F 4 /C [0 0 0] \
             /Vertices [155 185 215 185 185 235] /BE << /S /C /I 1 >> /IC [0.8 0.9 1] >>",
        ),
        (
            85,
            "<< /Type /Annot /Subtype /Ink /Rect [20 150 120 180] /F 4 /C [0.5 0 0.5] \
             /InkList [[25 155 60 175 115 155] [30 160 40 170]] /BS << /W 2 >> >>",
        ),
        (
            86,
            "<< /Type /Annot /Subtype /FreeText /Rect [150 140 270 170] /F 4 /Q 1 \
             /DA (/F1 9 Tf 0 0 1 rg) /Contents (AC CA) /RD [1 1 1 1] /BS << /W 1 >> \
             /DS (font-weight:bold) /RC (<body xmlns=\"http://www.w3.org/1999/xhtml\"><p>AC \
             <span style=\"font-family:Curvy\">CA</span></p></body>) >>",
        ),
        (
            87,
            "<< /Type /Annot /Subtype /Text /Rect [240 240 260 260] /F 28 /Name /Comment \
             /Open true /C [1 0.8 0] /Contents (why) /T (Ada) /Popup 88 0 R /State (Accepted) \
             /StateModel (Review) /IRT 82 0 R /RT /R /DS (color:red) \
             /RC (<body xmlns=\"http://www.w3.org/1999/xhtml\"><p>why <b>AC</b></p></body>) >>",
        ),
        (
            88,
            "<< /Type /Annot /Subtype /Popup /Rect [200 20 280 80] /Parent 87 0 R /Open true >>",
        ),
        // Each kind of action that goes somewhere, and a page told by its number.
        (
            92,
            "<< /Type /Annot /Subtype /Link /Rect [20 275 40 285] /A << /S /Named /N /NextPage >> >>",
        ),
        (
            93,
            "<< /Type /Annot /Subtype /Link /Rect [50 275 70 285] \
             /A << /S /GoToR /F (other.pdf) /D [2 /FitH 100] /NewWindow true >> >>",
        ),
        (
            94,
            "<< /Type /Annot /Subtype /Link /Rect [80 275 100 285] \
             /A << /S /GoToE /D [1 /Fit] /T << /R /C /N (notes.txt) /T << /R /P >> >> >> >>",
        ),
        (
            95,
            "<< /Type /Annot /Subtype /Link /Rect [110 275 130 285] /A << /S /Thread /D 1 >> >>",
        ),
        (
            96,
            "<< /Type /Annot /Subtype /Link /Rect [140 275 160 285] /Dest [1 /FitH 100] >>",
        ),
        // What a file of form data may have, and says of its document in another way: a page, an
        // article, a field, and an annotation without a name that is answered.
        (
            102,
            "<< /Type /Annot /Subtype /Stamp /Rect [240 190 280 210] /F 4 /Name /Approved \
             /OC 50 0 R /AP << /N 90 0 R >> /A << /S /GoTo /D [3 0 R /XYZ 0 90 0] \
             /Next [<< /S /Thread /D 44 0 R /B 45 0 R >> << /S /SubmitForm \
             /F << /FS /URL /F (https://example.org/form) >> /Fields [35 0 R (name)] >>] >> >>",
        ),
        (
            103,
            "<< /Type /Annot /Subtype /FileAttachment /Rect [240 215 250 230] /F 4 /Name /Tag \
             /FS 40 0 R >>",
        ),
        (
            104,
            "<< /Type /Annot /Subtype /Square /Rect [225 180 235 190] /F 4 /C [0 0 1] \
             /IRT 84 0 R /RT /Group >>",
        ),
    ];
    let form = "/Type /XObject /Subtype /Form";
    let streams: &[(usize, &str, &str)] = &[
        (7, "/Type /EmbeddedFile /Params << /Size 4 >>", "plan"),
        (15, "", "BT /F1 12 Tf 20 40 Td (CAB) Tj ET"),
        (
            17,
            "/Type /XObject /Subtype /Image /Width 1 /Height 1 /BitsPerComponent 8 \
             /ColorSpace /DeviceRGB /F << /Type /Filespec /F (sky.bin) /UF (sky.bin) >> \
             /FFilter [/ASCIIHexDecode] /FDecodeParms [null]",
            "",
        ),
        (
            41,
            "/Type /EmbeddedFile /Subtype /text#2Fplain /Params << /Size 5 >> \
             /Filter [/Crypt] /DecodeParms [<< /Name /Identity >>]",
            "notes",
        ),
        (
            43,
            "/Type /Metadata /Subtype /XML",
            "<?xpacket begin='' id='W5M0MpCehiHzreSzNTczkc9d'?><x:xmpmeta \
             xmlns:x='adobe:ns:meta/'><rdf:RDF \
             xmlns:rdf='http://www.w3.org/1999/02/22-rdf-syntax-ns#'/></x:xmpmeta>\
             <?xpacket end='w'?>",
        ),
        (
            19,
            "/Type /Sound /R 11025 /C 2 /B 12 /E /Signed /Filter /ASCIIHexDecode",
            "123FED 800 7FF>",
        ),
        (65, "", "12 0 0 0 10 10 d1 0 0 10 10 re f"),
        (66, "", "8 0 d0 1 0 0 rg 0 0 4 10 re f"),
        (
            70,
            "",
            "/H1 << /MCID 0 >> BDC BT /F1 18 Tf 10 270 Td (ABC) Tj ET EMC\n\
             /P << /MCID 1 >> BDC BT /F1 10 Tf 10 250 Td (CAB) Tj ET EMC\n\
             BT /F2 12 Tf 10 230 Td <000100020005> Tj ET 10 70 100 20 re S",
        ),
        (
            71,
            "",
            "q /G1 gs 20 20 60 40 re S Q /OC /L0 BDC 1 0 0 rg 20 20 20 20 re f EMC\n\
             /OC /L1 BDC 0 1 0 rg 30 30 20 20 re f EMC\n\
             /Lab cs 60 40 20 sc 90 20 20 20 re f /Cal cs 0.2 0.5 0.8 sc 115 20 20 20 re f\n\
             /Two cs 1 sc 140 20 20 20 re f /Spot cs 0.7 sc 165 20 20 20 re f\n\
             /Pattern cs /P1 scn 20 70 60 40 re f /P2 scn 200 20 60 40 re f\n\
             q 1 0 0 1 100 60 cm /X1 Do Q q 40 0 0 40 160 60 cm /I1 Do Q\n\
             q 40 0 0 40 210 70 cm /I2 Do Q q 20 0 0 20 265 90 cm /I3 Do Q\n\
             BT /T3 10 Tf 20 120 Td (abab) Tj /F1 12 Tf 60 0 Td (CACA) Tj ET",
        ),
        (
            73,
            "/Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 10 10] \
             /XStep 12 /YStep 12 /Matrix [1 0 0 1 2 3] /Resources << >>",
            "0 0.5 0 rg 0 0 6 6 re f",
        ),
        (74, form, "0 0 0.5 rg 0 0 30 20 re f"),
        (
            75,
            "/Type /XObject /Subtype /Image /Width 2 /Height 2 /BitsPerComponent 8 \
             /ColorSpace /DeviceRGB /Decode [1 0 0 1 0 1] /Interpolate false \
             /Mask [0 10 0 10 0 10] /Filter /ASCIIHexDecode",
            "FF0000 00FF00 0000FF FFFFFF>",
        ),
        (76, form, "1 g 0 0 300 300 re f"),
        (
            77,
            "/Type /XObject /Subtype /Image /Width 2 /Height 2 /BitsPerComponent 8 \
             /ColorSpace /DeviceGray /SMask 78 0 R /Filter [/ASCIIHexDecode] /DecodeParms [null]",
            "00408000>",
        ),
        (
            78,
            "/Type /XObject /Subtype /Image /Width 2 /Height 2 /BitsPerComponent 8 \
             /ColorSpace /DeviceGray /Matte [0] /Filter /ASCIIHexDecode",
            "FF8040FF>",
        ),
        (105, "/N 3", "no profile"),
        (106, "", "a spectrum"),
        (
            107,
            "/FunctionType 0 /Domain [0 1] /Range [0 1] /Size [3] /BitsPerSample 8 \
             /Encode [0 2] /Decode [0 1] /Filter /ASCIIHexDecode",
            "0099FF>",
        ),
        (90, form, "0 g 2 2 12 12 re f"),
        (91, form, "0 g 2 2 12 12 re S"),
        (
            97,
            "/Width 3 /Height 2 /BitsPerComponent 2 /Decode [3 0] /Filter /ASCIIHexDecode \
             /ColorSpace [/Indexed /DeviceRGB 3 <004080FF8000102030FFFFFF>]",
            "1BC7>",
        ),
    ];
    let boxes = [
        (
            74,
            "/BBox [0 0 30 20] /Matrix [1 0 0.2 1 0 0] /Group << /S /Transparency >>",
        ),
        (
            76,
            "/BBox [0 0 300 300] /Group << /S /Transparency /CS /DeviceGray >>",
        ),
        (90, "/BBox [0 0 16 16]"),
        (91, "/BBox [0 0 16 16]"),
    ];
    let mut bodies = vec![b"null".to_vec(); 107];
    for (number, body) in objects {
        bodies[number - 1] = body.as_bytes().to_vec();
    }
    for (number, entries, data) in streams {
        let more = boxes.iter().find(|(form, _)| form == number);
        let entries = format!("{entries} {}", more.map_or("", |(_, entries)| entries));
        bodies[number - 1] = raw_stream(&entries, data.as_bytes());
    }
    let program = curvy_font();
    bodies[55] = raw_stream(&format!("/Length1 {}", program.len()), &program);
    raw_pdf(&bodies)
}

/// A document whose values are wrong in the ways the strict validator tells apart.
fn of_many_faults() -> Vec<u8> {
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R /Outlines 5 0 R >>",
        "<< /Type /Pages /Count 3 /Kids [3 0 R] >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 0 90] /Contents 4 0 R \
         /Annots [9 0 R 10 0 R 11 0 R] /Group << /S /Opaque >> \
         /Resources << /Font << /F1 7 0 R /F2 8 0 R >> \
         /ExtGState << /G1 << /CA 3 /BM /Unheard /SMask << /S /Colour /G 12 0 R >> >> >> \
         /Shading << /S1 << /ShadingType 2 /ColorSpace /DeviceRGB /Coords [0 0 1] \
         /Function << /FunctionType 2 /Domain [0 1 2] >> >> \
         /S2 << /ShadingType 9 /ColorSpace /DeviceRGB >> >> \
         /Pattern << /P1 << /PatternType 3 >> /P2 13 0 R >> /XObject << /X1 14 0 R >> >> >>",
        "",
        "<< /Type /Outlines /First 6 0 R /Last 6 0 R /Count 9 >>",
        "<< /Title (One) /Parent 5 0 R >>",
        "<< /Type /Font /Subtype /Type1 >>",
        "<< /Type /Font /Subtype /Type0 /BaseFont /A /Encoding /Identity-H \
         /DescendantFonts [<< /Type /Font /Subtype /CIDFontType0 /BaseFont /A \
         /CIDSystemInfo << /Registry (Adobe) /Supplement (0) >> /W [1 (two)] \
         /FontDescriptor << /Type /FontDescriptor /Flags (none) >> >>] >>",
        "<< /Type /Annot /Subtype /Link /Rect [9 9 1 1] >>",
        "<< /Type /Annot /Rect [0 0 9 9] >>",
        "<< /Type /Annot /Subtype /Text /Rect [0 0 (a) 9] >>",
    ];
    let mut bodies: Vec<Vec<u8>> = objects.map(|body| body.as_bytes().to_vec()).to_vec();
    bodies[3] = raw_stream("", b"0 g");
    bodies.push(raw_stream("/Type /XObject /Subtype /Form", b"0 g"));
    bodies.push(raw_stream(
        "/Type /Pattern /PatternType 1 /PaintType 5 /TilingType 0 /BBox [0 0 9 9] /XStep 9",
        b"0 g",
    ));
    bodies.push(raw_stream(
        "/Type /XObject /Subtype /Image /Width (1) /Height 1 /ColorSpace /DeviceGray",
        b"0",
    ));
    raw_pdf(&bodies)
}

/// A document whose structure tree has something wrong with it of every kind that is mended.
fn of_a_broken_tree() -> Vec<u8> {
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R /MarkInfo << /Marked true >> /StructTreeRoot 5 0 R >>",
        "<< /Type /Pages /Count 1 /Kids [3 0 R] >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R /StructParents 0 \
         /Resources << /Font << /F1 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >> >> >>",
        "",
        "<< /Type /StructTreeRoot /K [6 0 R 7 0 R 9999 0 R] /ParentTree << /Nums [0 [7 0 R]] >> \
         /ClassMap << /Wide << /O /Table /ColSpan 2 >> /Odd << /O /Table /Scope /column >> >> >>",
        "<< /S /Sect /P 5 0 R /K [7 0 R 8 0 R 6 0 R] >>",
        "<< /S /P /P 6 0 R /Pg 3 0 R /K 0 >>",
        "<< /S /Table /P 7 0 R /K [9 0 R 10 0 R 14 0 R 16 0 R] >>",
        "<< /S /TR /P 8 0 R /K [11 0 R 12 0 R] >>",
        "<< /S /TR /P 8 0 R /K [13 0 R] >>",
        "<< /S /TH /P 9 0 R /ID (h1) /A << /O /Table /Scope /row /RowSpan 5 >> >>",
        "<< /S /TD /P 9 0 R /C /Wide /A [<< /O /Table /Headers [(h1) (h9)] >> 0] >>",
        "<< /S /TD /P 10 0 R /A << /O /Table /ColSpan 4 >> >>",
        "<< /S /TR /P 8 0 R /K 15 0 R >>",
        "<< /S /TD /P 14 0 R >>",
        "<< /S /TR /P 8 0 R /K [17 0 R] >>",
        "<< /S /TD /P 16 0 R /C [/Wide 0] /A << /O /Table /Headers (h1) >> >>",
    ];
    let mut bodies: Vec<Vec<u8>> = objects.map(|body| body.as_bytes().to_vec()).to_vec();
    bodies[3] = raw_stream(
        "",
        b"/P << /MCID 0 >> BDC BT /F1 12 Tf 20 100 Td (a) Tj ET EMC",
    );
    raw_pdf(&bodies)
}

/// Every committed document reads, draws and is judged as its twin is.
#[test]
fn a_committed_document_reads_the_same_with_its_values_apart() {
    let documents = committed();
    assert!(documents.len() >= 20, "{} documents", documents.len());
    read_the_same(documents);
}

/// So does one that a book, a drawing or a page of another format was converted to.
#[cfg(feature = "full")]
#[test]
fn a_converted_document_reads_the_same_with_its_values_apart() {
    read_the_same(converted());
}

/// And one page for each way a page paints.
#[test]
fn a_page_draws_the_same_with_its_values_apart() {
    read_the_same(drawn());
}

/// And one document that states something of everything.
#[test]
fn a_document_of_everything_reads_the_same_with_its_values_apart() {
    read_the_same(vec![("everything".to_owned(), of_everything())]);
}

/// `bytes`, encrypted under a key that is made of `entropy`, as nobody has opened it. The
/// password is "open".
fn locked(bytes: &[u8], entropy: u8) -> Document {
    let encryption = Encryption {
        user_password: "open".into(),
        owner_password: "own".into(),
        permissions: -1,
        entropy: [entropy; 48],
    };
    let sealed = opened(bytes).editor().save(&WriteOptions {
        encryption: Some(encryption),
        ..WriteOptions::default()
    });
    let document = opened(&sealed);
    let key = Key::Password("open");
    written_support::rewritten("locked", bytes, Locked { bytes: sealed, key });
    assert_eq!(document.readable(), Err(DocumentError::PasswordRequired));
    document
}

/// A document whose texts stand in streams (7.9.3): its scripts, what a field says plain and
/// rich, and what a comment does.
fn of_texts_in_streams() -> Vec<u8> {
    let script = "<< /S /JavaScript /JS 5 0 R >>";
    let catalog = format!(
        "<< /Type /Catalog /Pages 2 0 R /OpenAction {script} \
         /AcroForm << /Fields [4 0 R] /DA (/Helv 12 Tf 0 g) >> \
         /Names << /JavaScript << /Names [(one) {script}] >> >> >>"
    );
    let rich = "<body xmlns=\"http://www.w3.org/1999/xhtml\"><p>sevral words</p></body>";
    let field = "<< /Type /Annot /Subtype /Widget /FT /Tx /T (field) /V 6 0 R /RV 7 0 R \
                 /Rect [10 10 90 30] /AA << /K << /S /JavaScript /JS 5 0 R >> >> >>";
    let note = "<< /Type /Annot /Subtype /Text /Rect [10 50 30 70] /Contents (note) /RC 7 0 R >>";
    raw_pdf(&[
        catalog.into_bytes(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Annots [4 0 R 8 0 R] >>".to_vec(),
        field.as_bytes().to_vec(),
        raw_stream("", b"app.alert(\"words\");"),
        raw_stream("", b"what it says"),
        raw_stream("", rich.as_bytes()),
        note.as_bytes().to_vec(),
    ])
}

/// **A document that nobody has opened says nothing that its cipher made of it** (7.6): it
/// is read alike whatever key it is locked under, so that no word and no name of what is
/// read comes of its ciphertext, which is another under every key.
#[test]
fn a_locked_document_reads_the_same_whatever_its_key_is() {
    // What hands out the data of a stream, which is not a text, has it as it is encrypted.
    let is_of_texts = |name: &str| {
        let of_data = ["xmp", "intents", "thumbnail"];
        !of_data.iter().any(|of| name.ends_with(of))
    };
    let documents = committed().into_iter();
    let documents = documents.chain([
        ("everything".to_owned(), of_everything()),
        ("in streams".to_owned(), of_texts_in_streams()),
    ]);
    let mut out = Vec::new();
    for (name, bytes) in documents {
        let [one, other] = [7, 9].map(|entropy| {
            let read = readings(&locked(&bytes, entropy)).into_iter();
            read.filter(|(name, _)| is_of_texts(name))
                .collect::<Readings>()
        });
        let differ = differences(&one, &other).into_iter();
        out.extend(differ.map(|line| format!("{name}: {line}")));
    }
    assert!(out.is_empty(), "{} differ:\n{}", out.len(), out.join("\n"));
}

/// How much `document` has of what is said in words, and what is found wrong with its texts.
fn has(document: &Document) -> String {
    let scripts = (document.document_scripts().len(), document.script_summary());
    let named = [
        document.outline().len(),
        document.layers().len(),
        document.attachments().len(),
        document.form_fields().len(),
        document.signatures().len(),
    ];
    // What the filters of a stream make of its ciphertext is of no text.
    let defects = document.validate().into_iter().map(|defect| defect.kind);
    let defects = defects.filter(|kind| !matches!(kind, DefectKind::RepairedWhileReading(_)));
    let findings = document.validate_pdfua().findings.into_iter();
    let findings = findings.map(|finding| finding.kind).filter(|kind| {
        matches!(
            kind,
            FindingKind::AlternativeDescriptionMissing { .. }
                | FindingKind::AnnotationDescriptionMissing { .. }
                | FindingKind::CatalogLanguageMissing
                | FindingKind::EmbeddedFileKeyMissing { .. }
                | FindingKind::LanguageMalformed { .. }
                | FindingKind::OptionalContentConfigUnnamed
        )
    });
    let wrong = (defects.collect::<Vec<_>>(), findings.collect::<Vec<_>>());
    told(&(document.metadata().title.is_some(), scripts, named, wrong))
}

/// **What it has is told, for all that it does not say it.** A document has as many scripts,
/// names, signatures and files as when it is opened, and is not found to lack a text that is
/// there, nor one of them to be malformed; and what a file in it is encrypted to is not taken
/// for the file.
#[test]
fn a_locked_document_tells_what_it_has() {
    let checksums = |document: &Document| -> Vec<FileChecksum> {
        let streams = document.attachments().into_iter();
        let streams = streams.filter_map(|file| file.stream);
        let read = streams.map(|stream| document.embedded_file_data(stream));
        read.map(|read| read.expect("a stream").checksum).collect()
    };
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata");
    let annotated = std::fs::read(root.join("annotations.pdf")).expect("a committed document");
    for bytes in [of_everything(), of_texts_in_streams(), annotated.clone()] {
        let (shut, opened) = (locked(&bytes, 7), locked(&bytes, 7));
        opened.authenticate("open").expect("its password");
        assert_eq!(has(&shut), has(&opened));
    }
    let document = locked(&annotated, 7);
    assert_eq!(checksums(&document), [FileChecksum::Differs; 2]);
    document.authenticate("open").expect("its password");
    assert_eq!(checksums(&document), [FileChecksum::Matches; 2]);
}

/// **What had not arrived is remembered by nothing.** The document of everything is read
/// by every reader while a part of it has not come, whichever part that is, and by every
/// reader again once it has: what they read then is what they read of the whole file, for
/// all that the document has kept in between, its cache with it; and it has warned of what
/// the whole file warns of.
#[test]
fn a_document_reads_the_same_once_all_of_it_has_come() {
    reads_the_same_in_parts(&of_everything());
}

/// So does one that is written to be read in parts, its objects in object streams.
#[test]
fn a_linearized_document_reads_the_same_once_all_of_it_has_come() {
    let linearized = opened(&of_everything()).editor().save(&WriteOptions {
        mode: WriteMode::Rewrite,
        linearize: true,
        object_streams: true,
        ..WriteOptions::default()
    });
    written_support::authored("everything, linearized", linearized.as_slice());
    reads_the_same_in_parts(&linearized);
}

/// Holds what is read of the document `bytes` is, once a part of it that was asked for
/// before has come, to what is read of all of it, for each of its parts.
fn reads_the_same_in_parts(bytes: &[u8]) {
    let mut options = OpenOptions::default();
    options.cache_limits = Some(CacheLimits::new(64 << 20));
    let warned = |document: &Document| {
        let said = document.cos().warnings().into_iter();
        let said = said.filter(|said| said.kind != WarningKind::WholeFileFetched);
        let said = said.map(|said| format!("{:?} of {:?}", said.kind, said.object));
        said.collect::<BTreeSet<String>>()
    };
    let whole = Document::open_with(bytes.to_vec(), &options).expect("it opens");
    // What a document has warned of by the time it is validated is told as such.
    let [first, again] = [readings(&whole), readings(&whole)];
    let mut short = 0;
    let opened = without_each_part(bytes, &options, |document, source| {
        short += usize::from(!differences(&first, &readings(document)).is_empty());
        let early = warned(document);
        let untrue: Vec<_> = early.difference(&warned(&whole)).cloned().collect();
        assert_eq!(untrue, [""; 0], "without {:?}", source.lacks);
        source.come();
        let differ = differences(&again, &readings(document));
        assert_eq!(differ, [""; 0], "once {:?} had come", source.lacks);
        assert_eq!(warned(document), warned(&whole), "{:?}", source.lacks);
    });
    assert!(opened >= 3 && short >= 3, "{opened} opened, {short} short");
}

/// A wrong value is found wherever it stands, and told as the same fault.
#[test]
fn a_fault_is_found_with_the_values_apart() {
    let document = of_many_faults();
    let plain = opened(&rewrite(&opened(&document).editor())).validate();
    let twin = opened(&apart("faults", &document)).validate();
    let [plain, twin] = [plain, twin].map(|defects| {
        let mut kinds: Vec<String> = defects.iter().map(|defect| told(&defect.kind)).collect();
        kinds.sort();
        kinds
    });
    assert!(plain.len() >= 20, "{} faults: {plain:#?}", plain.len());
    assert_eq!(plain, twin);
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Rect {
    Rect { x0, y0, x1, y1 }
}

/// An FDF file that has pages for a document, and looks for a button, which are the named pages of
/// [`of_everything`]: those that the document has, or that `file` says that a file has.
fn with_pages(file: &str) -> FdfFile {
    let [first, slip] = ["FIRST", "SLIP"].map(|name| format!("<< /Name ({name}) {file} >>"));
    let file = format!(
        "%FDF-1.3\n1 0 obj\n<< /FDF << /Fields [<< /T (send) /APRef << /N {first} /D {slip} >> >>] \
         /Pages [<< /Templates [<< /TRef {slip} /Fields [<< /T (slip) /V (Ada 12) >>] >> \
         << /TRef {first} >>] >> << /Templates [<< /TRef {first} /Rename false >> \
         << /TRef {slip} /Rename false >>] >>] >> >>\nendobj\n\
         trailer\n<< /Root 1 0 R >>\n%%EOF"
    );
    FdfFile::read(file.as_bytes()).expect("it is one")
}

/// A host that has these bytes by every name.
struct Shelf(Vec<u8>);

impl ResourceProvider for Shelf {
    fn resource(&self, _: &ResourceName) -> Option<Vec<u8>> {
        Some(self.0.clone())
    }
}

/// An edit by its name, and what it says it did.
type Edit = (&'static str, fn(&Document, &mut DocumentEditor) -> String);

/// What an editor is asked for: each is done on a document and on its twin.
const EDITS: &[Edit] = &[
    ("fill every field", |document, editor| {
        let mut done = Vec::new();
        for field in document.form_fields() {
            let name = field.name.as_str();
            done.push(match field.kind {
                FieldKind::Text => told(&editor.fill_field(name, "Ada 12")),
                FieldKind::Checkbox => told(&editor.set_checkbox(name, true)),
                FieldKind::Radio => told(&editor.select_radio(name, "large")),
                FieldKind::ComboBox | FieldKind::ListBox => told(&editor.fill_field(name, "par")),
                kind => told(&kind),
            });
        }
        done.push(told(&editor.recalculate().map(|done| done.changed)));
        done.join("\n")
    }),
    ("fill a field of rich text", |document, editor| {
        let is_rich = |field: &&Field| field.flags & field_flags::RICH_TEXT != 0;
        let fields = document.form_fields();
        let rich = "<body><p>o<b>u</b>t</p></body>";
        let fill = |field: &Field| told(&editor.fill_rich_text(&field.name, "out", rich));
        let done: Vec<String> = fields.iter().filter(is_rich).map(fill).collect();
        done.join("\n")
    }),
    ("reset the form", |_, editor| told(&editor.reset_form())),
    ("edit the structure tree", |document, editor| {
        let tree = document.structure();
        let elements = tree.iter().flat_map(|tree| tree.elements());
        let elements: Vec<ObjRef> = elements.filter_map(|element| element.reference).collect();
        let mut done = Vec::new();
        for element in &elements {
            let place = ElementPlace {
                parent: Some(*element),
                at: 0,
            };
            let role = ElementRole::new("Span");
            done.push(structure_edit::add(editor, &place, &role).map(|_| ()));
            done.push(structure_edit::set_role(editor, *element, &role));
        }
        if let [first, .., last] = elements.as_slice() {
            let last_in = ElementPlace::last_in(Some(*first));
            done.push(structure_edit::move_to(editor, *last, &last_in));
        }
        for (at, element) in elements.iter().enumerate().skip(1).step_by(2) {
            let kids = [RemovedKids::Kept, RemovedKids::Removed][at / 2 % 2];
            done.push(structure_edit::remove(editor, *element, kids));
        }
        told(&done)
    }),
    ("associate files", |document, editor| {
        let (key, two) = (editor.intern(b"Version"), editor.intern(b"2.0"));
        editor.update_catalog(|catalog| {
            catalog.insert(key, Object::Name(two));
        });
        let new = b"new".to_vec();
        let file = NewAssociatedFile::new("new.txt", "text/plain", FileRelationship::Data, new);
        let mut holders = vec![FileHolder::Document, FileHolder::Structure];
        for page in document.pages() {
            holders.push(FileHolder::Page(page.index()));
            // One that is written in its page has an object in the twin alone.
            let annotations = page.annotation_list().annotations.into_iter();
            let annotations = annotations.filter_map(|annotation| annotation.reference);
            holders.extend(annotations.take(4).map(FileHolder::Object));
        }
        let elements = document.structure();
        let elements = elements.iter().flat_map(|tree| tree.elements());
        let elements = elements.filter_map(|element| element.reference);
        holders.extend(elements.map(FileHolder::Object));
        let done = holders.iter().map(|holder| {
            let added = [(); 2].map(|()| editor.associate_file(holder, &file).is_ok());
            (added, editor.remove_associated_file(holder, 0))
        });
        told(&done.collect::<Vec<_>>())
    }),
    ("have things done", |document, editor| {
        let next = [Action::Named(b"NextPage".to_vec())];
        let script = [Action::JavaScript(Script::Source("var a;".to_owned()))];
        let mut done = vec![
            editor.set_actions(&ActionPlace::Open, &next),
            editor.set_actions(&ActionPlace::Document(DocumentEvent::DidSave), &script),
        ];
        for event in [PageEvent::Opened, PageEvent::Closed] {
            let place = ActionPlace::Page { page: 0, event };
            done.push(editor.set_actions(&place, &next));
        }
        for field in document.form_fields() {
            for event in [FieldEvent::Calculate, FieldEvent::Enter] {
                let name = field.name.clone();
                done.push(editor.set_actions(&ActionPlace::Field { name, event }, &script));
            }
        }
        let annotations = document
            .pages()
            .into_iter()
            .flat_map(|page| page.annotations());
        for annotation in annotations {
            let kinds = [
                AnnotationKind::Link,
                AnnotationKind::Widget,
                AnnotationKind::Screen,
            ];
            let has_one = kinds.contains(&annotation.kind);
            if let Some(annotation) = annotation.reference.filter(|_| has_one) {
                done.push(editor.set_actions(&ActionPlace::Annotation(annotation), &next));
            }
        }
        done.push(editor.set_document_script("own", "var b;"));
        told(&done)
    }),
    ("have nothing done", |document, editor| {
        let mut done = vec![editor.set_actions(&ActionPlace::Open, &[])];
        for field in document.form_fields() {
            for event in FieldEvent::ALL {
                let name = field.name.clone();
                done.push(editor.set_actions(&ActionPlace::Field { name, event }, &[]));
            }
        }
        let scripts = editor.document_scripts().into_iter();
        let scripts: Vec<_> = scripts
            .map(|script| editor.remove_document_script(&script.name))
            .collect();
        told(&(done, scripts))
    }),
    ("clear the certification", |_, editor| {
        let refused = signature::clear(editor, "sign");
        let cleared = signature::clear_certification(editor, "sign");
        told(&(refused, cleared))
    }),
    ("do what the actions say", |document, editor| {
        let pages = (0..document.page_count()).filter_map(|page| document.page(page));
        let annotations: Vec<_> = pages.flat_map(|page| page.annotations()).collect();
        let mut done = Vec::new();
        for annotation in annotations.iter().filter_map(|of| of.reference) {
            for action in document.actions_of(annotation) {
                done.push(told(&editor.perform(action)));
            }
        }
        done.join("\n")
    }),
    ("choose from a list", |document, editor| {
        let chosen = editor.select_options("tongues", &[0, 2]);
        let data = FormData::from_fields(&document.form_fields());
        told(&(chosen, form_data::apply(editor, &data)))
    }),
    ("import the data of a form", |_, editor| {
        let file = b"%FDF-1.2\n1 0 obj\n<< /FDF << /Fields [<< /T (name) /V (Ada 12) >> \
            << /T (tongues) /V [(en) (de)] >> << /T (group) /Kids [<< /T (nobody) /V (x) >>] >>] \
            >> >>\nendobj\ntrailer\n<< /Root 1 0 R >>\n%%EOF";
        told(&import_data(editor, file))
    }),
    ("put in all that a file says of a form", |_, editor| {
        let file = b"%FDF-1.2\n1 0 obj\n<< /FDF << /Fields [\
            << /T (name) /V (Ada 12) /SetFf 2 /SetF 2 /AA << /F 2 0 R >> >> \
            << /T (tongues) /Opt [(en) (de) (fr)] /V [(fr)] >> << /T (city) /Opt [(Rome)] >> \
            << /T (send) /IF << /SW /N >> /A 2 0 R >> << /T (total) /AA << /K 2 0 R >> >> \
            << /T (group) /SetFf 1 >>] /JavaScript << /Doc [(open) (var a;)] >> >> >>\nendobj\n\
            2 0 obj\n<< /S /Named /N /NextPage >>\nendobj\ntrailer\n<< /Root 1 0 R >>\n%%EOF";
        let file = FdfFile::read(file).expect("it is one");
        // An action that another takes the place of stays in the file, and is an object there
        // of the twin alone.
        editor.shed_loose();
        told(&import_file(editor, file))
    }),
    ("put a printer's marks round the pages", |_, editor| {
        let marks = PrintMarks::new(Tokens::new(Date::default()));
        let content = PrintMarks {
            carrier: MarkCarrier::Content,
            ..marks.clone()
        };
        told(&[marks, content].map(|marks| marks.add(editor)))
    }),
    ("put in the pages of a file", |_, editor| {
        told(&import_file(editor, with_pages("")))
    }),
    (
        "put in the pages of another document",
        |document, editor| {
            let shelf = Shelf(document.cos().bytes().to_vec());
            let mut host = HostResources::new(Arc::new(shelf));
            let file = with_pages("/F (other.pdf)");
            told(&import_file_with(editor, file, &mut host))
        },
    ),
    ("add fields to a group", |_, editor| {
        let text = NewFieldKind::Text {
            page: 0,
            rect: rect(150.0, 230.0, 250.0, 250.0),
            value: Some("more".to_owned()),
            max_len: None,
        };
        let sign = NewFieldKind::Signature {
            page: 0,
            rect: rect(150.0, 260.0, 250.0, 280.0),
        };
        let fields = [("group.more", text), ("group.sign", sign)];
        let made = fields.map(|(name, kind)| editor.add_field(&NewField::new(name, kind)).is_ok());
        told(&made)
    }),
    ("make fields of its boxes", |document, editor| {
        let pages = (0..document.page_count()).filter_map(|page| document.page(page));
        let places = pages.map(|page| page.detected_fields().fields);
        let made = (0..).zip(places).map(|(page, places)| {
            let made = create_fields(editor, page, &places);
            made.map(|made| made.into_iter().map(|made| made.name).collect::<Vec<_>>())
        });
        told(&made.collect::<Vec<_>>())
    }),
    ("flatten", |document, editor| {
        let pages: Vec<u32> = (0..document.page_count()).collect();
        told(&editor.flatten(&pages, FlattenPolicy::default()))
    }),
    ("refresh annotations", |document, editor| {
        let pages = 0..document.page_count();
        let redrawn = pages.map(|page| editor.refresh_annotations(page).map(|drawn| drawn.len()));
        told(&redrawn.collect::<Vec<_>>())
    }),
    ("put a note's window on its page", |document, editor| {
        let annotations = document.page(0).map(|page| page.annotations());
        let mut annotations = annotations.into_iter().flatten();
        let popup = annotations.find(|annotation| annotation.kind == AnnotationKind::Popup);
        let Some(popup) = popup.and_then(|popup| popup.reference) else {
            return "there is no note".to_owned();
        };
        let window = editor.add_popup_window(popup).expect("it has a window");
        told(&editor.stamp(0, window, StampPlacement::Over).is_some())
    }),
    ("review its comments", |document, editor| {
        let date = Date {
            year: 2027,
            ..Date::default()
        };
        let mut done = Vec::new();
        for comment in review::of(document).comments {
            let comment = annotate::reference_of(editor, comment.page, comment.index);
            let comment = comment.expect("the comment is there");
            done.push(review::set_state(editor, comment, "Ada", State::Completed, date).is_ok());
        }
        told(&done)
    }),
    ("put its comments on pages", |_, editor| {
        let face = "../tinker-pdf-font/data/liberation/LiberationSans-Regular.ttf";
        let face = Path::new(env!("CARGO_MANIFEST_DIR")).join(face);
        let face = TextFont::new(std::fs::read(face).expect("a committed face"));
        let style = TextStyle::new(&face.expect("a face"), 8.0);
        told(&Summary::new(&style).insert(editor, 1))
    }),
    ("bring its comments back", |document, editor| {
        let mut places: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
        for comment in review::over(editor).comments {
            places.entry(comment.page).or_default().push(comment.index);
        }
        let gone = annotate::remove_from(editor, &places).is_ok();
        let left = review::over(editor).comments.len();
        told(&(gone, left, review::migrate(document, editor)))
    }),
    ("put its annotations in again from a file", |_, editor| {
        let exported = export_annotations(editor, &AnnotationExport::default());
        let file = exported.expect("it is open").data.to_fdf();
        let data = form_data::read_fdf_annotations(&file).expect("it is read");
        // Every other comment is gone, and the rest are as they are in the file.
        let gone = without_each(editor, 2);
        let how = AnnotationImport {
            known: KnownAnnotations::Replace,
            ..AnnotationImport::default()
        };
        told(&(gone, import_annotations(editor, &data, &how)))
    }),
    (
        "put what became of its annotations on the next page",
        |document, editor| {
            let gone = without_each(editor, 3);
            // One without a name that its page holds is known by what it says alone.
            let mut done = Vec::new();
            for comment in review::over(editor).comments {
                let own = annotate::reference_of(editor, comment.page, comment.index);
                let own = own.expect("the comment is there");
                let mut says = annotate::read(editor, own).expect("the comment is there");
                says.contents = Some("Changed".to_owned());
                done.push(match says.unique_name {
                    Some(_) => annotate::update(editor, own, &says).map(|_| ()),
                    None => annotate::redraw(editor, own),
                });
            }
            let since = AnnotationExport {
                since: Some(document.revision_count()),
                ..AnnotationExport::default()
            };
            let delta = export_annotations(editor, &since).expect("it is open");
            let annotations: Vec<_> = delta.data.annotations().collect();
            let count = document.page_count();
            let next = (0..count).map(|page| (page, (page + 1) % count));
            let how = AnnotationImport {
                known: KnownAnnotations::Keep,
                pages: Some(next.collect()),
            };
            let put = import_annotations(editor, &delta.data, &how);
            told(&(gone, done, annotations, delta.removed, delta.left, put))
        },
    ),
    ("take the first page out", |_, editor| {
        told(&editor.delete_page(0))
    }),
    ("turn and move a page", |document, editor| {
        let last = document.page_count().saturating_sub(1);
        told(&(editor.rotate_page(0, 90), editor.move_page(0, last)))
    }),
    ("import its pages", |document, editor| {
        let last = document.page_count().saturating_sub(1);
        told(&editor.import_page(document.cos(), last, 0).is_some())
    }),
    ("merge it with itself", |document, editor| {
        let mut merge = Merge::new(editor, MergeOptions::default());
        let pages = merge
            .append(document, "again")
            .map_err(|error| error.to_string());
        told(&(pages, merge.finish().warnings.len()))
    }),
    ("resize the pages", |document, editor| {
        let pages: Vec<u32> = (0..document.page_count()).collect();
        let paper = PaperSize {
            width: 400.0,
            height: 500.0,
        };
        let resized = geometry::resize(editor, &pages, &Resize::to(paper));
        let widened = geometry::add_margins(editor, &pages, Insets::all(7.0));
        told(&(resized.is_ok(), widened.is_ok()))
    }),
    ("flatten what is inherited", |document, editor| {
        let pages: Vec<u32> = (0..document.page_count()).collect();
        let turned = geometry::flatten_rotation(editor, &pages).is_ok();
        let moved = geometry::normalise_origins(editor, &pages).is_ok();
        told(&(
            turned,
            moved,
            geometry::flatten_inherited(editor, &pages).is_ok(),
        ))
    }),
    ("sanitise", |_, editor| {
        told(&editor.sanitise(&Sanitise::ALL).removed.len())
    }),
    ("redact", |document, editor| {
        let area = rect(15.0, 15.0, 100.0, 130.0);
        let areas = [redact::Redaction { area, mark: true }];
        let pages = 0..document.page_count();
        told(
            &pages
                .map(|page| redact::apply(editor, page, &areas))
                .collect::<Vec<_>>(),
        )
    }),
    ("recolour", |_, editor| {
        told(&recolour::apply(editor, &RecolourOptions::to(DeviceSpace::Gray)).is_ok())
    }),
    ("draw text as outlines", |_, editor| {
        told(&outline_text::apply(editor, &outline_text::OutlineOptions::default()).is_ok())
    }),
    ("clean", |_, editor| {
        told(&clean::apply(editor, &clean::CleanOptions::default()))
    }),
    ("trim", |_, editor| {
        let kept = rect(20.0, 20.0, 200.0, 200.0);
        told(&trim::apply(editor, &trim::TrimOptions::to(kept)).is_ok())
    }),
    ("show the other layer", |document, editor| {
        let layers = document.layers();
        let shown = layers
            .iter()
            .map(|layer| editor.set_layer_visible(layer.reference, !layer.visible));
        told(&shown.collect::<Vec<_>>())
    }),
    (
        "open in another configuration of the layers",
        |document, editor| {
            let configurations = document.layer_configurations().len();
            let chosen = (0..configurations).map(|index| editor.choose_layer_configuration(index));
            told(&chosen.collect::<Vec<_>>())
        },
    ),
    ("say more of the layers", |document, editor| {
        let layers = document.layers();
        let layers: Vec<ObjRef> = layers.iter().map(|layer| layer.reference).collect();
        let order: Vec<_> = layers
            .iter()
            .map(|layer| LayerEntry::Layer(*layer, Vec::new()))
            .collect();
        let of_all = LayerMembership::new(LayerPolicy::AllOn, &layers[..]);
        let as_opened = NewLayerConfiguration {
            base: LayerBase::Unchanged,
            ..NewLayerConfiguration::new("As it opens")
        };
        let mut done = vec![
            editor.add_layer_membership(&of_all).is_some(),
            editor.add_layer_configuration(&as_opened).is_some(),
        ];
        for configuration in [None, Some(0)] {
            done.push(editor.set_layer_order(configuration, Some(&order)));
            done.push(editor.set_radio_layers(configuration, None));
            for layer in &layers {
                done.push(editor.set_layer_locked(configuration, *layer, true));
                done.push(editor.set_layer_visible_in(configuration, *layer, true));
            }
        }
        told(&done)
    }),
    (
        "take the other configurations of the layers out",
        |document, editor| {
            let configurations = document.layer_configurations().len();
            let gone = (0..configurations).map(|_| editor.remove_layer_configuration(0));
            told(&gone.collect::<Vec<_>>())
        },
    ),
    ("put a page's things in a layer", |document, editor| {
        let Some(layer) = document.layers().first().map(|layer| layer.reference) else {
            return String::new();
        };
        let annotation = editor.annotation_object(0, 0);
        let mut done = vec![annotation.map(|it| editor.set_layer_of(it, Some(layer)))];
        let page = page_objects::read(editor, 0).expect("a page");
        let mut puts = Vec::new();
        for (place, object) in page.objects().iter().enumerate() {
            puts.push(page_objects::Edit::Layer {
                object: place.into(),
                layer,
            });
            if let ObjectKind::Image { reference, .. } = &object.kind {
                done.push(reference.map(|image| editor.set_layer_of(image, Some(layer))));
            }
        }
        let applied = page_objects::apply(editor, &page, &puts);
        told(&(done, applied.map(|applied| !applied.written.is_empty())))
    }),
    ("take a layer out", |document, editor| {
        let layers = document.layers();
        told(
            &layers
                .first()
                .map(|layer| editor.remove_layer(layer.reference)),
        )
    }),
    ("draw the pages in small", |document, editor| {
        let pages: Vec<u32> = (0..document.page_count()).collect();
        let options = ThumbnailOptions {
            longest: 24,
            ..ThumbnailOptions::default()
        };
        let drawn = thumbnails::embed(document, editor, &pages, &options);
        told(&drawn.map(|drawn| drawn.len()))
    }),
    ("take the thumbnails out", |document, editor| {
        let pages: Vec<u32> = (0..document.page_count()).collect();
        told(&editor.remove_page_thumbnails(&pages))
    }),
    ("turn the articles round", |document, editor| {
        let mut articles = document.article_threads();
        for article in &mut articles {
            article.beads.reverse();
        }
        articles.reverse();
        told(&editor.set_article_threads(&articles))
    }),
    ("fade a page in", |_, editor| {
        let fade = PageTransition {
            style: TransitionStyle::Fade,
            duration: 0.75,
        };
        let is_set = editor.set_page_transition(0, Some(&fade));
        told(&(is_set, editor.set_page_duration(0, None)))
    }),
    ("mend the structure tree", |_, editor| {
        told(&structure::repair(editor))
    }),
    ("state its settings", |_, editor| {
        let marks = MarkInfo {
            suspects: Some(true),
            ..MarkInfo::default()
        };
        told(&[
            editor.set_language(Some("nb")),
            editor.set_page_mode(Some(PageMode::UseThumbs)),
            editor.set_page_layout(Some(PageArrangement::SinglePage)),
            editor.set_mark_info(&marks),
        ])
    }),
    ("write its outline again", |document, editor| {
        told(&editor.set_outline(&bookmarks::of(document).entries))
    }),
    ("list its files another way", |document, editor| {
        let mut portfolio = document.portfolio().unwrap_or_default();
        portfolio.view = PortfolioView::Details;
        portfolio.fields.reverse();
        portfolio.sort.reverse();
        let mut done = vec![told(&editor.set_portfolio(Some(&portfolio)))];
        let topic = PortfolioValue::Text("Tide".to_owned());
        let topic = [PortfolioDetail::new("Topic", topic)];
        for filed in document.portfolio_files() {
            let name = filed.file.name.as_str();
            done.push(told(&editor.set_portfolio_details(name, &topic)));
            done.push(told(&editor.move_portfolio_file(name, Some(1))));
        }
        done.join("\n")
    }),
    ("take its portfolio away", |_, editor| {
        told(&editor.set_portfolio(None))
    }),
    ("make pages of its templates", |document, editor| {
        let templates = document.page_templates();
        let made = templates
            .iter()
            .map(|template| editor.spawn_page(&template.name, 1));
        told(&made.collect::<Vec<_>>())
    }),
    ("take in what is in other files", |_, editor| {
        let elsewhere = editor.external_streams(true).into_iter();
        let taken = elsewhere.map(|stream| editor.internalise_stream(stream, b"3399FF>".to_vec()));
        told(&taken.collect::<Vec<_>>())
    }),
    #[cfg(feature = "html")]
    ("put HTML on a page", |_, editor| {
        let laid = HtmlBox::new([20.0, 20.0, 200.0, 120.0]).lay_out("<p>Two <b>words</b></p>", "");
        told(&laid.map(|laid| laid.place(editor, &[0])))
    }),
    ("save it for the archive", |_, editor| {
        let as_part = |(part, level)| {
            let profile = ArchivalProfile {
                part,
                level,
                destination_profile: tinker_pdf::SRGB_PROFILE.to_vec(),
                destination_space: tinker_pdf::DeviceSpace::Rgb,
                output_condition: "sRGB IEC 61966-2-1".to_owned(),
                language: None,
            };
            let saved = write::save_archival(editor, &SaveOptions::default(), &profile);
            let not = saved.err().unwrap_or_default();
            found(&not.refusals) + &found(&not.findings)
        };
        let flavours = [
            (ArchivalPart::One, Some(ArchivalLevel::B)),
            (ArchivalPart::Three, Some(ArchivalLevel::A)),
            (ArchivalPart::Four, None),
        ];
        flavours.map(as_part).join("\n")
    }),
    ("take the files out", |document, editor| {
        let files = document.attachments();
        let files = files
            .iter()
            .map(|file| editor.detach_file(&file.name).is_ok());
        told(&files.collect::<Vec<_>>())
    }),
];

/// Takes the first of each `count` comments off the pages that the document of `editor` has, and
/// says where each was that is gone.
fn without_each(editor: &mut DocumentEditor, count: usize) -> BTreeMap<u32, Vec<usize>> {
    let mut gone: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
    for comment in review::over(editor).comments.iter().step_by(count) {
        gone.entry(comment.page).or_default().push(comment.index);
    }
    annotate::remove_from(editor, &gone).expect("they are there")
}

/// What the edits are done on: documents that hold something each of them changes.
fn edited() -> Vec<(String, Vec<u8>)> {
    let names = [
        "form-fields.pdf",
        "annotations.pdf",
        "outline-3level.pdf",
        "optional-content.pdf",
        "transparency.pdf",
        "embedded-font.pdf",
        "composite-font.pdf",
        "mesh-shadings.pdf",
    ];
    let mut out = committed();
    out.retain(|(name, _)| names.contains(&name.as_str()));
    assert_eq!(out.len(), names.len());
    out.push(("everything".to_owned(), of_everything()));
    out
}

/// An edit says and leaves the same, done on a document and on its twin.
#[test]
fn an_edit_does_the_same_with_the_values_apart() {
    let mut out = Vec::new();
    for (name, bytes) in edited() {
        let twin = apart(&name, &bytes);
        let plain = rewrite(&opened(&bytes).editor());
        written_support::rewritten(&name, &bytes, &plain);
        for (edit, change) in EDITS {
            let label = format!("{name}: {edit}");
            let [one, other] = [&plain, &twin].map(|bytes| {
                let document = opened(bytes);
                let mut editor = document.editor();
                let said = change(&document, &mut editor);
                let saved = rewrite(&editor);
                let held = Handed::from(&saved).with_copies(editor.copies());
                let document = written_support::rewritten(&label, bytes, held);
                let mut out = vec![("what it says".to_owned(), said)];
                out.extend(readings(&document));
                out
            });
            let differ = differences(&one, &other).into_iter();
            out.extend(differ.map(|line| format!("{label}: {line}")));
        }
    }
    assert!(out.is_empty(), "{} differ:\n{}", out.len(), out.join("\n"));
}

/// What is wrong with a structure tree is found and mended the same.
#[test]
fn a_structure_tree_is_mended_the_same_with_the_values_apart() {
    let bytes = of_a_broken_tree();
    let twin = apart("a broken tree", &bytes);
    let [one, other] = [&bytes, &twin].map(|bytes| {
        let document = opened(bytes);
        let found = structure::check(&document);
        assert_eq!(found.faults.len(), 11, "{found:#?}");
        let mut editor = document.editor();
        assert_eq!(structure::repair(&mut editor), found);
        let saved = rewrite(&editor);
        let held = Handed::from(&saved).with_copies(editor.copies());
        let document = written_support::rewritten("a mended tree", bytes, held);
        let left = structure::check(&document);
        assert!(left.faults.is_empty() && left.is_whole, "{left:#?}");
        let mut out = vec![("what was wrong".to_owned(), told(&found))];
        out.extend(readings(&document));
        out
    });
    let out = differences(&one, &other);
    assert!(out.is_empty(), "{} differ:\n{}", out.len(), out.join("\n"));
}

/// A file that is read again from its objects alone says the same of both.
#[test]
fn a_document_is_repaired_the_same_with_the_values_apart() {
    let mut out = Vec::new();
    for (name, bytes) in edited() {
        let twin = apart(&name, &bytes);
        let plain = rewrite(&opened(&bytes).editor());
        written_support::rewritten(&name, &bytes, &plain);
        let [one, other] = [&plain, &twin].map(|bytes| {
            let repaired = opened(bytes).repaired().expect("it has objects");
            readings(&repaired)
        });
        let differ = differences(&one, &other).into_iter();
        out.extend(differ.map(|line| format!("{name}: {line}")));
    }
    assert!(out.is_empty(), "{} differ:\n{}", out.len(), out.join("\n"));
}

/// A save that cuts the fonts, codes the pictures again and writes the content in fewer
/// bytes does the same to both.
#[test]
fn a_save_recodes_the_same_with_the_values_apart() {
    let mut out = Vec::new();
    for (name, bytes) in edited().into_iter().chain(drawn()) {
        let twin = apart(&name, &bytes);
        let options = SaveOptions {
            write: WriteOptions {
                mode: WriteMode::Rewrite,
                ..WriteOptions::default()
            },
            images: ImagePolicy::Recode(ImageRecoding::new(
                ContinuousCodec::Flate,
                BilevelCodec::CcittG4,
            )),
            content: ContentPolicy::MinifyWithin(0.05),
            standard_14: Standard14Programs::Drop,
            unify_fonts: true,
            ..SaveOptions::default()
        };
        let [one, other] = [&bytes, &twin].map(|bytes| {
            let mut editor = opened(bytes).editor();
            let saved = write::save(&mut editor, &options);
            let held = Handed::from(&saved.bytes).with_copies(editor.copies());
            let document = written_support::rewritten(&name, bytes, held);
            let mut out = vec![
                ("fonts cut".to_owned(), told(&saved.fonts)),
                ("pictures".to_owned(), told(&saved.images)),
                ("standard fonts".to_owned(), told(&saved.standard_14)),
                ("content".to_owned(), told(&saved.content)),
            ];
            out.extend(readings(&document));
            out
        });
        let differ = differences(&one, &other).into_iter();
        out.extend(differ.map(|line| format!("{name}: {line}")));
    }
    assert!(out.is_empty(), "{} differ:\n{}", out.len(), out.join("\n"));
}

/// Pages put on sheets, whose content is copied, are the same from both.
#[test]
fn pages_are_imposed_the_same_with_the_values_apart() {
    let mut out = Vec::new();
    for (name, bytes) in edited() {
        let twin = apart(&name, &bytes);
        let [one, other] = [&bytes, &twin].map(|bytes| {
            let document = opened(bytes);
            let pages: Vec<u32> = (0..document.page_count()).collect();
            let grid = impose::Grid::n_up(2, PaperSize::A4);
            let sheets = grid.sheets(&document, &pages).expect("the sheets");
            let editor = impose::impose(&document, &sheets).expect("the pages are imposed");
            let saved = rewrite(&editor);
            let held = Handed::from(&saved).with_copies(editor.copies());
            readings(&written_support::rewritten(&name, bytes, held))
        });
        let differ = differences(&one, &other).into_iter();
        out.extend(differ.map(|line| format!("{name}: {line}")));
    }
    assert!(out.is_empty(), "{} differ:\n{}", out.len(), out.join("\n"));
}
