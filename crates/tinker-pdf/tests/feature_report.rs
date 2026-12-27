//! What a document has, by category (`Document::feature_report`), held to what stands in the
//! file: for each committed document by a walk of its objects that is made here, and for one
//! that has a little of everything by what it was written with.

mod committed_support;
mod written_support;

use std::collections::BTreeMap;
use std::sync::Arc;

use committed_support::{committed, Source};
use tinker_pdf::feature_report::{
    ActionFeature, ActionTrigger, EmbeddedFileFeature, FeatureCategory, FeatureReport, FilePlace,
    MetadataFeatures, OutlineFeature, PageFeature,
};
use tinker_pdf::media::AnnotationEvent;
use tinker_pdf::xmp::XmpPacket;
use tinker_pdf::{
    Action, CosDocument, Dict, Document, FieldEvent, FieldKind, FileRelationship, ObjRef, Object,
    Trapped,
};
use tinker_pdf_cos::{decode_text_string, parse_date};

/// The objects of a document, as they stand in it.
struct Walk<'d> {
    doc: &'d CosDocument,
}

/// What a walk of the pages takes along: `/MediaBox`, `/CropBox` and `/Rotate`.
type Inherited = [Option<Arc<Object>>; 3];

impl Walk<'_> {
    fn get(&self, reference: ObjRef) -> Dict {
        let object = self.doc.get(reference).expect("an object");
        object.as_dict().cloned().expect("a dictionary")
    }

    fn at(&self, dict: &Dict, key: &str) -> Option<Arc<Object>> {
        let value = self.doc.resolve_key(dict, self.doc.intern(key.as_bytes()));
        (!value.is_null()).then_some(value)
    }

    fn dict(&self, dict: &Dict, key: &str) -> Option<Dict> {
        self.at(dict, key)?.as_dict().cloned()
    }

    fn array(&self, dict: &Dict, key: &str) -> Vec<Object> {
        let array = self.at(dict, key);
        let array = array.as_deref().and_then(Object::as_array);
        array.map(<[Object]>::to_vec).unwrap_or_default()
    }

    fn reference(&self, dict: &Dict, key: &str) -> Option<ObjRef> {
        dict.get(self.doc.intern(key.as_bytes()))?.as_objref()
    }

    fn text(&self, dict: &Dict, key: &str) -> Option<String> {
        let value = self.at(dict, key)?;
        Some(decode_text_string(&value.as_string()?.bytes))
    }

    fn name(&self, dict: &Dict, key: &str) -> Option<String> {
        let name = self.doc.name_bytes(self.at(dict, key)?.as_name()?)?;
        Some(String::from_utf8_lossy(&name).into_owned())
    }

    fn number(&self, dict: &Dict, key: &str) -> Option<f64> {
        self.at(dict, key)?.as_number()
    }

    fn catalog(&self) -> Dict {
        self.dict(self.doc.trailer(), "Root").expect("a catalog")
    }

    fn root(&self) -> Option<ObjRef> {
        self.reference(self.doc.trailer(), "Root")
    }

    /// Four numbers, the lower left corner before the upper right.
    fn corners(&self, value: &Object) -> Option<[f64; 4]> {
        let of = |object: &Object| self.doc.resolve(object).as_number();
        let numbers: Option<Vec<f64>> = value.as_array()?.iter().map(of).collect();
        let [a, b, c, d] = <[f64; 4]>::try_from(numbers?).ok()?;
        Some([a.min(c), b.min(d), a.max(c), b.max(d)])
    }

    /// Every page with what it inherits, from the first to the last.
    fn pages(&self) -> Vec<(ObjRef, Inherited)> {
        let mut out = Vec::new();
        let root = self.reference(&self.catalog(), "Pages");
        self.pages_under(root.expect("a page tree"), &Inherited::default(), &mut out);
        out
    }

    fn pages_under(&self, node: ObjRef, above: &Inherited, out: &mut Vec<(ObjRef, Inherited)>) {
        let dict = self.get(node);
        let mut own = above.clone();
        for (own, key) in own.iter_mut().zip(["MediaBox", "CropBox", "Rotate"]) {
            *own = self.at(&dict, key).or_else(|| own.take());
        }
        if self.at(&dict, "Kids").is_none() {
            out.push((node, own));
            return;
        }
        for kid in self.array(&dict, "Kids") {
            self.pages_under(kid.as_objref().expect("a page"), &own, out);
        }
    }

    /// Every annotation with its page, each that is an object of its own once: that of the first
    /// page to list it.
    fn annotations(&self) -> Vec<(u32, Option<ObjRef>, Dict)> {
        let mut out: Vec<(u32, Option<ObjRef>, Dict)> = Vec::new();
        for (index, (page, _)) in (0..).zip(self.pages()) {
            for entry in self.array(&self.get(page), "Annots") {
                let own = entry.as_objref();
                if own.is_some() && out.iter().any(|(_, known, _)| *known == own) {
                    continue;
                }
                let annotation = self.doc.resolve(&entry);
                let annotation = annotation.as_dict().expect("an annotation");
                out.push((index, own, annotation.clone()));
            }
        }
        out
    }

    /// The entries of a name or a number tree, whose leaves have them under `leaf`.
    fn tree(&self, node: &Object, leaf: &str) -> Vec<(Object, Object)> {
        let node = self.doc.resolve(node);
        let Some(dict) = node.as_dict() else {
            return Vec::new();
        };
        let own = self.array(dict, leaf);
        let mut out: Vec<_> = own
            .chunks_exact(2)
            .map(|pair| (Object::clone(&self.doc.resolve(&pair[0])), pair[1].clone()))
            .collect();
        for kid in self.array(dict, "Kids") {
            out.extend(self.tree(&kid, leaf));
        }
        out
    }

    /// The tree that the catalog's `/Names` has under `key`, each entry under its name.
    fn named(&self, key: &str) -> Vec<(String, Object)> {
        let names = self.dict(&self.catalog(), "Names");
        let tree = names.and_then(|names| names.get(self.doc.intern(key.as_bytes())).cloned());
        let entries = tree.map_or(Vec::new(), |tree| self.tree(&tree, "Names"));
        let entries = entries.into_iter();
        entries
            .map(|(name, value)| {
                let name = name.as_string().expect("a name of a name tree");
                (decode_text_string(&name.bytes), value)
            })
            .collect()
    }
}

/// `reference` as it is written in a file, or a dash.
fn number(reference: Option<ObjRef>) -> String {
    reference.map_or("-".to_owned(), |own| format!("{} {}", own.num, own.gen))
}

// ---- Pages ---------------------------------------------------------------------------------

/// A label as 12.4.2 makes one.
fn labelled(style: Option<&str>, number: usize) -> String {
    let letter = |first: u8| {
        let at = u8::try_from((number - 1) % 26).expect("a letter");
        String::from(char::from(first + at)).repeat((number - 1) / 26 + 1)
    };
    let roman = || {
        let mut left = number;
        let mut out = String::new();
        for (value, digits) in [(10, "x"), (9, "ix"), (5, "v"), (4, "iv"), (1, "i")] {
            while left >= value {
                left -= value;
                out.push_str(digits);
            }
        }
        out
    };
    match style {
        Some("D") => number.to_string(),
        Some("r") => roman(),
        Some("R") => roman().to_uppercase(),
        Some("a") => letter(b'a'),
        Some("A") => letter(b'A'),
        _ => String::new(),
    }
}

/// The label of each page, or nothing where the document labels none.
fn labels(walk: &Walk<'_>, count: usize) -> Vec<String> {
    let tree = walk.catalog().get(walk.doc.intern(b"PageLabels")).cloned();
    let Some(tree) = tree else {
        return Vec::new();
    };
    let ranges = walk.tree(&tree, "Nums");
    let mut out = vec![String::new(); count];
    for (first, label) in ranges {
        let first = usize::try_from(first.as_int().expect("a page")).expect("a page");
        let label = walk.doc.resolve(&label);
        let label = label.as_dict().expect("a label");
        let start = walk.number(label, "St").unwrap_or(1.0) as usize;
        for (at, out) in out.iter_mut().enumerate().skip(first) {
            let prefix = walk.text(label, "P").unwrap_or_default();
            let style = walk.name(label, "S");
            *out = prefix + &labelled(style.as_deref(), at - first + start);
        }
    }
    out
}

fn pages_of(walk: &Walk<'_>) -> Vec<String> {
    let pages = walk.pages();
    let labels = labels(walk, pages.len());
    let pages = pages.iter().enumerate();
    pages
        .map(|(index, (own, inherited))| {
            let dict = walk.get(*own);
            let [media, crop, rotate] = inherited;
            let within = |[x0, y0, x1, y1]: [f64; 4], of: [f64; 4]| {
                let cut = [x0.max(of[0]), y0.max(of[1]), x1.min(of[2]), y1.min(of[3])];
                (cut[0] < cut[2] && cut[1] < cut[3]).then_some(cut)
            };
            let media = media.as_deref().and_then(|value| walk.corners(value));
            let media = media.expect("a media box");
            let crop = crop.as_deref().and_then(|value| walk.corners(value));
            let crop = crop.and_then(|crop| within(crop, media)).unwrap_or(media);
            let stated = ["BleedBox", "TrimBox", "ArtBox"].map(|key| {
                let stated = walk.at(&dict, key);
                let stated = stated.as_deref().and_then(|value| walk.corners(value));
                stated.map(|stated| within(stated, media).unwrap_or(crop))
            });
            let turned = rotate.as_deref().and_then(Object::as_int).unwrap_or(0);
            let unit = walk.number(&dict, "UserUnit").unwrap_or(1.0);
            let shown = walk.dict(&dict, "Trans").is_some();
            let duration = walk.number(&dict, "Dur");
            format!(
                "{index}: {} {:?} {media:?} {crop:?} {stated:?} {} {unit} {shown} {duration:?} {}",
                number(Some(*own)),
                labels.get(index),
                turned.rem_euclid(360),
                number(walk.reference(&dict, "Thumb")),
            )
        })
        .collect()
}

fn pages_told(report: &FeatureReport) -> Vec<String> {
    let corners = |(x0, y0, x1, y1): (f64, f64, f64, f64)| [x0, y0, x1, y1];
    let told = |page: &PageFeature| {
        let stated = [page.bleed_box, page.trim_box, page.art_box];
        format!(
            "{}: {} {:?} {:?} {:?} {:?} {} {} {} {:?} {}",
            page.index,
            number(Some(page.reference)),
            page.label.as_ref(),
            corners(page.media_box),
            corners(page.crop_box),
            stated.map(|stated| stated.map(corners)),
            page.rotation,
            page.user_unit,
            page.transition.is_some(),
            page.display_duration,
            number(page.thumbnail),
        )
    };
    report.pages.iter().map(told).collect()
}

// ---- The outline ---------------------------------------------------------------------------

fn outline_of(walk: &Walk<'_>) -> Vec<String> {
    let entries = walk.outline().into_iter();
    entries
        .map(|(depth, own)| {
            let entry = walk.get(own);
            let kind = walk.dict(&entry, "A");
            let kind = kind.and_then(|action| walk.name(&action, "S"));
            let goes = matches!(kind.as_deref(), Some("GoTo" | "URI"));
            let style = walk.number(&entry, "F").unwrap_or(0.0) as i64;
            format!(
                "{depth} {}: {:?} goes {} open {} colour {} italic {} bold {}",
                number(Some(own)),
                walk.text(&entry, "Title").unwrap_or_default(),
                walk.at(&entry, "Dest").is_some() || goes,
                walk.number(&entry, "Count")
                    .is_some_and(|count| count > 0.0),
                walk.at(&entry, "C").is_some(),
                style & 1 != 0,
                style & 2 != 0,
            )
        })
        .collect()
}

fn outline_told(report: &FeatureReport) -> Vec<String> {
    let told = |entry: &OutlineFeature| {
        format!(
            "{} {}: {:?} goes {} open {} colour {} italic {} bold {}",
            entry.depth,
            number(Some(entry.reference)),
            entry.title,
            entry.destination.is_some(),
            entry.open,
            entry.style.color.is_some(),
            entry.style.italic,
            entry.style.bold,
        )
    };
    report.outline.iter().map(told).collect()
}

// ---- Actions -------------------------------------------------------------------------------

/// The keys that an `/AA` has an action under (12.6.3), of the catalog, a page, an annotation
/// and a field.
const OF_THE_DOCUMENT: [&str; 5] = ["WC", "WS", "DS", "WP", "DP"];
const OF_A_PAGE: [&str; 2] = ["O", "C"];
const OF_AN_ANNOTATION: [&str; 10] = ["E", "X", "D", "U", "Fo", "Bl", "PO", "PC", "PV", "PI"];
const OF_A_FIELD: [&str; 4] = ["K", "F", "V", "C"];

/// The actions of a document as a walk finds them: what sets each off, what has it, its page,
/// and the types of it and of what follows it.
struct Actions<'w> {
    walk: &'w Walk<'w>,
    out: Vec<String>,
}

impl Actions<'_> {
    /// The types of `action` and of all that follow it, in the order in which they are done.
    fn types(&self, action: &Object, out: &mut Vec<String>) {
        let action = self.walk.doc.resolve(action);
        let Some(dict) = action.as_dict() else {
            return;
        };
        out.extend(self.walk.name(dict, "S"));
        match self.walk.at(dict, "Next").as_deref() {
            Some(Object::Array(next)) => next.iter().for_each(|next| self.types(next, out)),
            Some(next) => self.types(next, out),
            None => {}
        }
    }

    fn add(&mut self, trigger: &str, holder: Option<ObjRef>, page: Option<u32>, action: &Object) {
        let mut types = Vec::new();
        self.types(action, &mut types);
        if !types.is_empty() {
            let holder = number(holder);
            self.out
                .push(format!("{trigger} of {holder} on {page:?}: {types:?}"));
        }
    }

    fn additional(
        &mut self,
        events: &[&str],
        dict: &Dict,
        holder: Option<ObjRef>,
        page: Option<u32>,
    ) {
        let Some(actions) = self.walk.dict(dict, "AA") else {
            return;
        };
        for event in events {
            if let Some(action) = actions.get(self.walk.doc.intern(event.as_bytes())) {
                self.add(event, holder, page, action);
            }
        }
    }
}

fn actions_of(walk: &Walk<'_>) -> Vec<String> {
    let mut found = Actions {
        walk,
        out: Vec::new(),
    };
    let (root, catalog) = (walk.root(), walk.catalog());
    match walk.at(&catalog, "OpenAction").as_deref() {
        Some(Object::Array(_)) => found.out.push(format!(
            "OpenAction of {} on None: [\"GoTo\"]",
            number(root)
        )),
        Some(action) => found.add("OpenAction", root, None, action),
        None => {}
    }
    for (name, action) in walk.named("JavaScript") {
        found.add(&format!("script {name:?}"), root, None, &action);
    }
    found.additional(&OF_THE_DOCUMENT, &catalog, root, None);
    for own in walk.outline() {
        if let Some(action) = walk.at(&walk.get(own.1), "A") {
            found.add("A", Some(own.1), None, &action);
        }
    }
    let annotations = walk.annotations();
    for (index, (own, _)) in (0..).zip(walk.pages()) {
        found.additional(&OF_A_PAGE, &walk.get(own), Some(own), Some(index));
        for (page, own, annotation) in annotations.iter().filter(|(page, ..)| *page == index) {
            if let Some(action) = walk.at(annotation, "A") {
                found.add("A", *own, Some(*page), &action);
            }
            found.additional(&OF_AN_ANNOTATION, annotation, *own, Some(*page));
        }
    }
    for field in walk.fields() {
        let dict = walk.get(field.own);
        found.additional(&OF_A_FIELD, &dict, Some(field.own), None);
    }
    found.out
}

/// What a trigger is spelled with in a file.
fn spelled(trigger: &ActionTrigger) -> String {
    let key = match trigger {
        ActionTrigger::DocumentOpened => "OpenAction",
        ActionTrigger::DocumentScript(name) => return format!("script {name:?}"),
        ActionTrigger::DocumentCloses => "WC",
        ActionTrigger::DocumentSaves => "WS",
        ActionTrigger::DocumentSaved => "DS",
        ActionTrigger::DocumentPrints => "WP",
        ActionTrigger::DocumentPrinted => "DP",
        ActionTrigger::OutlineEntry => "A",
        ActionTrigger::PageOpened => "O",
        ActionTrigger::PageClosed => "C",
        ActionTrigger::Annotation(event) => match event {
            AnnotationEvent::Activated => "A",
            AnnotationEvent::CursorEntered => "E",
            AnnotationEvent::CursorLeft => "X",
            AnnotationEvent::ButtonPressed => "D",
            AnnotationEvent::ButtonReleased => "U",
            AnnotationEvent::FocusGained => "Fo",
            AnnotationEvent::FocusLost => "Bl",
            AnnotationEvent::PageOpened => "PO",
            AnnotationEvent::PageClosed => "PC",
            AnnotationEvent::PageSeen => "PV",
            AnnotationEvent::PageHidden => "PI",
            other => panic!("a new event: {other:?}"),
        },
        ActionTrigger::Field(event) => match event {
            FieldEvent::Keystroke => "K",
            FieldEvent::Format => "F",
            FieldEvent::Validate => "V",
            FieldEvent::Calculate => "C",
            other => panic!("no event of a field: {other:?}"),
        },
        other => panic!("a new trigger: {other:?}"),
    };
    key.to_owned()
}

fn actions_told(report: &FeatureReport) -> Vec<String> {
    let told = |of: &ActionFeature| {
        let types = of.actions.iter().map(Action::subtype);
        let types: Vec<_> = types.map(String::from_utf8_lossy).collect();
        let (trigger, holder) = (spelled(&of.trigger), number(of.reference));
        format!("{trigger} of {holder} on {:?}: {types:?}", of.page)
    };
    report.actions.iter().map(told).collect()
}

// ---- Files ---------------------------------------------------------------------------------

fn files_of(walk: &Walk<'_>) -> Vec<String> {
    let catalog = walk.catalog();
    let mut named: Vec<(String, Object)> = walk
        .named("EmbeddedFiles")
        .into_iter()
        .map(|(name, file)| (format!("attached as {name:?}"), file))
        .collect();
    let mut associated = |dict: &Dict, place: &str| {
        let files = walk.array(dict, "AF").into_iter();
        named.extend(files.map(|file| (place.to_owned(), file)));
    };
    associated(&catalog, "the document");
    let structure = walk.dict(&catalog, "StructTreeRoot");
    if let Some(structure) = &structure {
        associated(structure, "the structure");
    }
    let mut annotated = Vec::new();
    let annotations = walk.annotations();
    for (index, (own, _)) in (0_u32..).zip(walk.pages()) {
        for file in walk.array(&walk.get(own), "AF") {
            annotated.push((format!("page {index}"), file));
        }
        for (_, own, annotation) in annotations.iter().filter(|(page, ..)| *page == index) {
            let own = number(*own);
            for file in walk.array(annotation, "AF") {
                annotated.push((format!("annotation {own} of page {index}"), file));
            }
            if walk.name(annotation, "Subtype").as_deref() == Some("FileAttachment") {
                let file = annotation.get(walk.doc.intern(b"FS")).cloned();
                let place = format!("the file of {own} of page {index}");
                annotated.extend(file.map(|file| (place, file)));
            }
        }
    }
    named.extend(annotated);
    let mut elements = Vec::new();
    for kid in structure.iter().flat_map(|root| walk.kids(root)) {
        walk.element_files(&kid, &mut elements);
    }
    named.extend(elements);

    // Each file specification once, with every place that has it.
    let mut files: Vec<(Object, Vec<String>)> = Vec::new();
    for (place, file) in named {
        let known = files.iter_mut().find(|(known, _)| *known == file);
        match known.filter(|_| file.as_objref().is_some()) {
            Some((_, places)) => places.push(place),
            None => files.push((file, vec![place])),
        }
    }
    let files = files.into_iter();
    files
        .map(|(file, places)| {
            let own = number(file.as_objref());
            let file = walk.doc.resolve(&file);
            let file = file.as_dict().expect("a file specification");
            let name = walk.text(file, "UF").or_else(|| walk.text(file, "F"));
            let stream = walk.dict(file, "EF").and_then(|streams| {
                let unicode = walk.reference(&streams, "UF");
                unicode.or_else(|| walk.reference(&streams, "F"))
            });
            let dict = stream.map(|stream| walk.get(stream));
            let kind = dict.as_ref().and_then(|dict| walk.name(dict, "Subtype"));
            let stated = dict.and_then(|dict| walk.dict(&dict, "Params"));
            let stated = stated.unwrap_or_default();
            format!(
                "{own} {places:?}: {name:?} {:?} {:?} {} {kind:?} {:?} {} {} {:?}",
                walk.text(file, "Desc"),
                walk.name(file, "AFRelationship"),
                number(stream),
                walk.number(&stated, "Size"),
                walk.text(&stated, "CreationDate").is_some(),
                walk.text(&stated, "ModDate").is_some(),
                walk.at(&stated, "CheckSum")
                    .and_then(|sum| Some(sum.as_string()?.bytes.clone())),
            )
        })
        .collect()
}

fn place_told(place: &FilePlace) -> String {
    match place {
        FilePlace::Attached(name) => format!("attached as {name:?}"),
        FilePlace::Document => "the document".to_owned(),
        FilePlace::Structure => "the structure".to_owned(),
        FilePlace::StructureElement(own) => format!("element {}", number(*own)),
        FilePlace::Page { index } => format!("page {index}"),
        FilePlace::Annotation { page, reference } => {
            format!("annotation {} of page {page}", number(*reference))
        }
        FilePlace::FileAttachment { page, reference } => {
            format!("the file of {} of page {page}", number(*reference))
        }
        other => panic!("a new place: {other:?}"),
    }
}

fn files_told(report: &FeatureReport) -> Vec<String> {
    let told = |of: &EmbeddedFileFeature| {
        let places: Vec<String> = of.places.iter().map(place_told).collect();
        let file = &of.file;
        assert!(!file.incomplete);
        format!(
            "{} {places:?}: {:?} {:?} {:?} {} {:?} {:?} {} {} {:?}",
            number(file.specification),
            file.filename,
            file.description,
            file.relationship_name,
            number(file.stream),
            file.mime_type,
            file.size.map(|size| size as f64),
            of.created.is_some(),
            of.modified.is_some(),
            of.checksum,
        )
    };
    report.embedded_files.iter().map(told).collect()
}

// ---- The form ------------------------------------------------------------------------------

/// A field that a walk found: its object, its name, and its type, which it may have from one
/// above it.
struct Found {
    own: ObjRef,
    name: String,
    kind: Option<String>,
    flags: i64,
}

impl Walk<'_> {
    fn fields(&self) -> Vec<Found> {
        let mut out = Vec::new();
        if let Some(form) = self.dict(&self.catalog(), "AcroForm") {
            for field in self.array(&form, "Fields") {
                let own = field.as_objref().expect("a field");
                self.fields_under(own, "", (None, 0), &mut out);
            }
        }
        out
    }

    fn fields_under(
        &self,
        own: ObjRef,
        above: &str,
        (kind, flags): (Option<String>, i64),
        out: &mut Vec<Found>,
    ) {
        let dict = self.get(own);
        let name = match (above, self.text(&dict, "T")) {
            (above, None) => above.to_owned(),
            ("", Some(own)) => own,
            (above, Some(own)) => format!("{above}.{own}"),
        };
        let kind = self.name(&dict, "FT").or(kind);
        let own_flags = self.at(&dict, "Ff").and_then(|flags| flags.as_int());
        let flags = own_flags.unwrap_or(flags);
        let kids = self.array(&dict, "Kids").into_iter();
        let kids: Vec<ObjRef> = kids
            .filter_map(|kid| kid.as_objref())
            .filter(|kid| {
                let kid = self.get(*kid);
                self.at(&kid, "T").is_some() || self.at(&kid, "FT").is_some()
            })
            .collect();
        for kid in &kids {
            self.fields_under(*kid, &name, (kind.clone(), flags), out);
        }
        if kids.is_empty() {
            out.push(Found {
                own,
                name,
                kind,
                flags,
            });
        }
    }

    /// The elements under `holder`, the structure tree's root or an element of it.
    fn kids(&self, holder: &Dict) -> Vec<Object> {
        match self.at(holder, "K").as_deref() {
            Some(Object::Array(kids)) => kids.clone(),
            Some(_) => holder
                .get(self.doc.intern(b"K"))
                .cloned()
                .into_iter()
                .collect(),
            None => Vec::new(),
        }
    }

    /// The files associated with the element that `kid` is, and with those under it.
    fn element_files(&self, kid: &Object, out: &mut Vec<(String, Object)>) {
        let element = self.doc.resolve(kid);
        let Some(element) = element.as_dict() else {
            return;
        };
        if self.at(element, "S").is_none() {
            return;
        }
        let place = format!("element {}", number(kid.as_objref()));
        let files = self.array(element, "AF").into_iter();
        out.extend(files.map(|file| (place.clone(), file)));
        for kid in self.kids(element) {
            self.element_files(&kid, out);
        }
    }

    /// Each entry of the outline with how many it is under.
    fn outline(&self) -> Vec<(usize, ObjRef)> {
        let mut out = Vec::new();
        let root = self.dict(&self.catalog(), "Outlines");
        let mut next = root.and_then(|root| self.reference(&root, "First"));
        // What is gone on with once a chain is at its end.
        let mut above = Vec::new();
        loop {
            let Some(own) = next else {
                let Some(back) = above.pop() else {
                    return out;
                };
                next = back;
                continue;
            };
            out.push((above.len(), own));
            let entry = self.get(own);
            next = self.reference(&entry, "Next");
            if let Some(first) = self.reference(&entry, "First") {
                above.push(next);
                next = Some(first);
            }
        }
    }
}

fn form_of(walk: &Walk<'_>) -> Vec<String> {
    let Some(form) = walk.dict(&walk.catalog(), "AcroForm") else {
        return Vec::new();
    };
    let is = |key: &str| walk.at(&form, key).and_then(|value| value.as_bool()) == Some(true);
    let calculated = walk.array(&form, "CO");
    let calculated: Vec<_> = calculated.iter().filter_map(Object::as_objref).collect();
    let flags = walk.number(&form, "SigFlags").unwrap_or(0.0) as i64;
    let mut out = vec![format!(
        "calculates {calculated:?} looks {} xfa {} signed {} appends {}",
        is("NeedAppearances"),
        walk.at(&form, "XFA").is_some(),
        flags & 1 != 0,
        flags & 2 != 0,
    )];
    out.extend(walk.fields().into_iter().map(|field| {
        let kind = match (field.kind.as_deref(), field.flags) {
            (Some("Tx"), _) => FieldKind::Text,
            (Some("Btn"), flags) if flags & 1 << 16 != 0 => FieldKind::PushButton,
            (Some("Btn"), flags) if flags & 1 << 15 != 0 => FieldKind::Radio,
            (Some("Btn"), _) => FieldKind::Checkbox,
            (Some("Ch"), flags) if flags & 1 << 17 != 0 => FieldKind::ComboBox,
            (Some("Ch"), _) => FieldKind::ListBox,
            (Some("Sig"), _) => FieldKind::Signature,
            _ => FieldKind::Unknown,
        };
        let own = number(Some(field.own));
        format!("{own} {:?} {kind:?} {}", field.name, field.flags)
    }));
    out
}

fn form_told(report: &FeatureReport) -> Vec<String> {
    let Some(form) = &report.form else {
        return Vec::new();
    };
    let mut out = vec![format!(
        "calculates {:?} looks {} xfa {} signed {} appends {}",
        form.calculation_order,
        form.needs_appearances,
        form.has_xfa,
        form.states_signatures,
        form.is_append_only,
    )];
    out.extend(form.fields.iter().map(|field| {
        let own = number(Some(field.reference));
        format!("{own} {:?} {:?} {}", field.name, field.kind, field.flags)
    }));
    out
}

// ---- The rest ------------------------------------------------------------------------------

/// The entries of the information dictionary, which some have in the catalog and not in the
/// trailer: those that Table 317 has, and the others.
fn information_of(walk: &Walk<'_>) -> Vec<String> {
    let info = walk.dict(walk.doc.trailer(), "Info");
    let Some(info) = info.or_else(|| walk.dict(&walk.catalog(), "Info")) else {
        return Vec::new();
    };
    let entries = info.iter().filter_map(|(key, _)| {
        let key = String::from_utf8_lossy(&walk.doc.name_bytes(*key)?).into_owned();
        let value = walk.text(&info, &key)?;
        Some(format!("{key}: {value}"))
    });
    let mut entries: Vec<String> = entries.collect();
    entries.sort();
    entries
}

fn information_told(report: &FeatureReport) -> Vec<String> {
    let info = &report.metadata.info;
    let own = [
        ("Title", &info.title),
        ("Author", &info.author),
        ("Subject", &info.subject),
        ("Keywords", &info.keywords),
        ("Creator", &info.creator),
        ("Producer", &info.producer),
        ("CreationDate", &info.creation_date),
        ("ModDate", &info.modification_date),
    ];
    let own = own.into_iter();
    let own = own.filter_map(|(key, value)| Some(format!("{key}: {}", value.as_ref()?)));
    let others = report.metadata.other_info.iter();
    let others = others.map(|entry| format!("{}: {}", entry.key, entry.value));
    let mut entries: Vec<String> = own.chain(others).collect();
    entries.sort();
    entries
}

fn intents_of(walk: &Walk<'_>) -> Vec<String> {
    let catalog = [(None, walk.catalog())].into_iter();
    let pages = (0_u32..).zip(walk.pages());
    let pages = pages.map(|(index, (own, _))| (Some(index), walk.get(own)));
    let mut out = Vec::new();
    for (page, holder) in catalog.chain(pages) {
        for intent in walk.array(&holder, "OutputIntents") {
            let intent = walk.doc.resolve(&intent);
            let intent = intent.as_dict().expect("an output intent");
            let profile = walk.reference(intent, "DestOutputProfile");
            let components = profile.and_then(|profile| walk.number(&walk.get(profile), "N"));
            out.push(format!(
                "{page:?}: {:?} {:?} {:?} {:?} {:?} {} {components:?}",
                walk.name(intent, "S"),
                walk.text(intent, "OutputConditionIdentifier"),
                walk.text(intent, "OutputCondition"),
                walk.text(intent, "RegistryName"),
                walk.text(intent, "Info"),
                number(profile),
            ));
        }
    }
    out
}

fn intents_told(report: &FeatureReport) -> Vec<String> {
    let told = report.output_intents.iter().map(|of| {
        let intent = &of.intent;
        assert!(!intent.incomplete);
        format!(
            "{:?}: {:?} {:?} {:?} {:?} {:?} {} {:?}",
            of.page,
            intent.subtype,
            intent.output_condition_identifier,
            intent.output_condition,
            intent.registry_name,
            intent.info,
            number(intent.destination_profile),
            intent.components.map(f64::from),
        )
    });
    told.collect()
}

/// The signatures that the form's fields have, and those that `/Perms` names alone.
fn signatures_of(walk: &Walk<'_>) -> Vec<String> {
    let mut met = Vec::new();
    let mut out = Vec::new();
    let mut add = |field: Option<String>, holder: &Dict, key: &str| {
        let own = walk.reference(holder, key);
        let Some(signature) = walk.dict(holder, key) else {
            return;
        };
        if own.is_some() && met.contains(&own) {
            return;
        }
        met.push(own);
        let range = walk.array(&signature, "ByteRange");
        let range: Vec<_> = range.iter().filter_map(Object::as_int).collect();
        let spans: Vec<_> = range
            .chunks_exact(2)
            .map(|at| (at[0], at[0] + at[1]))
            .collect();
        out.push(format!(
            "{} {field:?} {:?} {:?} {spans:?} {:?} {:?}",
            number(own),
            walk.name(&signature, "Filter"),
            walk.name(&signature, "SubFilter"),
            walk.text(&signature, "Reason"),
            walk.text(&signature, "Name"),
        ));
    };
    for field in walk.fields() {
        if field.kind.as_deref() == Some("Sig") {
            add(Some(field.name), &walk.get(field.own), "V");
        }
    }
    if let Some(permissions) = walk.dict(&walk.catalog(), "Perms") {
        for key in ["DocMDP", "UR3", "UR"] {
            add(None, &permissions, key);
        }
    }
    out
}

fn signatures_told(report: &FeatureReport) -> Vec<String> {
    let told = report.signatures.iter().map(|signature| {
        let spans = signature.spans.iter();
        let spans: Vec<_> = spans.map(|span| (span.start, span.end)).collect();
        format!(
            "{} {:?} {:?} {:?} {spans:?} {:?} {:?}",
            number(signature.value_ref),
            signature.field,
            signature.filter,
            signature.sub_filter_name,
            signature.reason,
            signature.name,
        )
    });
    told.collect()
}

fn security_of(walk: &Walk<'_>) -> Vec<String> {
    let Some(encrypt) = walk.dict(walk.doc.trailer(), "Encrypt") else {
        return Vec::new();
    };
    vec![format!(
        "{:?} {:?} {:?} {:?}",
        walk.name(&encrypt, "Filter"),
        walk.number(&encrypt, "V"),
        walk.number(&encrypt, "R"),
        walk.at(&encrypt, "P").and_then(|value| value.as_int()),
    )]
}

fn security_told(report: &FeatureReport) -> Vec<String> {
    let encryption = report.security.encryption.iter();
    let told = encryption.map(|how| {
        format!(
            "{:?} {:?} {:?} {:?}",
            Some(&how.handler),
            Some(how.version as f64),
            how.revision.map(|revision| revision as f64),
            Some(i64::from(how.permissions.raw())),
        )
    });
    told.collect()
}

/// Holds the report of `document`, category by category, to what a walk of its objects finds,
/// and says how much there was in each.
fn held(name: &str, document: &Document) -> BTreeMap<&'static str, usize> {
    let walk = Walk {
        doc: document.cos(),
    };
    let report = document.feature_report();
    assert_eq!(report.incomplete, [], "{name}");
    assert_eq!(report.version, document.pdf_version(), "{name}");
    assert_eq!(
        report.metadata.language.as_ref(),
        walk.text(&walk.catalog(), "Lang").as_ref(),
        "{name}"
    );
    let mut had = BTreeMap::new();
    for (category, told, found) in [
        ("actions", actions_told(&report), actions_of(&walk)),
        ("security", security_told(&report), security_of(&walk)),
        ("files", files_told(&report), files_of(&walk)),
        ("form", form_told(&report), form_of(&walk)),
        ("info", information_told(&report), information_of(&walk)),
        ("outline", outline_told(&report), outline_of(&walk)),
        ("intents", intents_told(&report), intents_of(&walk)),
        ("pages", pages_told(&report), pages_of(&walk)),
        ("signatures", signatures_told(&report), signatures_of(&walk)),
    ] {
        assert_eq!(told, found, "{name}: {category}");
        had.insert(category, found.len());
    }
    let packet = walk.reference(&walk.catalog(), "Metadata");
    let packet = packet.map(|packet| walk.doc.stream_decoded(packet).expect("a packet"));
    let packet = packet.map(|packet| XmpPacket::read(&packet));
    let told = report.metadata.xmp.as_ref();
    assert_eq!(told.is_some(), packet.is_some(), "{name}");
    had.insert("xmp", 0);
    if let (Some(told), Some(packet)) = (told, packet) {
        assert_eq!(told.about, packet.about(), "{name}");
        assert_eq!(told.properties, packet.properties(), "{name}");
        assert_eq!(told.defects, packet.defects(), "{name}");
        had.insert("xmp", told.properties.len());
    }
    had
}

/// **The report of each committed document is what stands in the file**, category by category,
/// as a walk of its objects finds it that is made here.
#[test]
fn a_committed_documents_report_is_its_contents() {
    let mut had: BTreeMap<&str, usize> = BTreeMap::new();
    for name in committed() {
        for (category, count) in held(&name, &Source::open(&name).doc) {
            *had.entry(category).or_default() += count;
        }
    }
    // What none of them has the document made here does.
    for category in [
        "actions", "security", "files", "form", "info", "outline", "pages",
    ] {
        assert!(had[category] > 0, "{category}: {had:?}");
    }
}

// ---- A document that has some of everything --------------------------------------------------

/// The file of these objects, each under its number, whose trailer has `trailer` besides.
fn file(objects: &[(u32, &str)], trailer: &str) -> Vec<u8> {
    let mut out = "%PDF-1.7\n".to_owned();
    let mut table = String::new();
    for (number, object) in objects {
        table += &format!("{number} 1\n{:010} 00000 n \n", out.len());
        out += &format!("{number} 0 obj\n{object}\nendobj\n");
    }
    let last = objects.iter().map(|(number, _)| number).max();
    let size = last.expect("an object") + 1;
    let at = out.len();
    out += &format!(
        "xref\n0 1\n0000000000 65535 f \n{table}trailer\n<< /Size {size} /Root 1 0 R {trailer} >>\n\
         startxref\n{at}\n%%EOF\n"
    );
    out.into_bytes()
}

/// `data` as a stream whose dictionary has `entries`.
fn stream(entries: &str, data: &str) -> String {
    let length = data.len();
    format!("<< {entries} /Length {length} >>\nstream\n{data}\nendstream")
}

const PACKET: &str = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/">
<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
<rdf:Description rdf:about="" xmlns:xmp="http://ns.adobe.com/xap/1.0/" xmp:CreatorTool="a pen"/>
</rdf:RDF></x:xmpmeta>"#;

fn everything() -> Vec<u8> {
    let script = "<< /S /JavaScript /JS (tick\\(\\)) >>";
    let packet = stream("/Type /Metadata /Subtype /XML", PACKET);
    let csv = stream(
        "/Type /EmbeddedFile /Subtype /text#2Fcsv /Params << /Size 4 \
         /CreationDate (D:20240102030405Z) /ModDate (D:20240203040506Z) \
         /CheckSum <0102030405060708090a0b0c0d0e0f10> >>",
        "a,b\n",
    );
    let plain = stream("/Type /EmbeddedFile", "1");
    let picture = stream(
        "/Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceGray \
         /BitsPerComponent 8",
        "x",
    );
    let profile = stream("/N 3", "not a profile");
    let template = stream("", "<template/>");
    let objects = [
        (
            1,
            "<< /Type /Catalog /Pages 2 0 R /OpenAction 20 0 R /Lang (en-GB) \
             /AA << /WC 21 0 R /WS 21 0 R /DS 21 0 R /WP 21 0 R /DP 21 0 R >> \
             /Names << /JavaScript << /Names [(first) 21 0 R (second) \
             << /S /JavaScript /JS (tock\\(\\)) >>] >> /EmbeddedFiles << /Kids [22 0 R] >> >> \
             /AF [30 0 R] /StructTreeRoot 40 0 R /Outlines 50 0 R /OutputIntents [60 0 R] \
             /AcroForm 70 0 R /Metadata 80 0 R /MarkInfo << /Marked true >> /PageLabels << \
             /Nums [0 << /S /r /P (x-) >> 1 << /S /D /St 5 >>] >> >>",
        ),
        (
            2,
            "<< /Type /Pages /Kids [3 0 R 6 0 R] /Count 3 /MediaBox [0 0 200 100] /Rotate 90 >>",
        ),
        (
            3,
            "<< /Type /Page /Parent 2 0 R /AA << /O 21 0 R /C << /S /Launch /F (a.exe) >> >> \
             /Annots [10 0 R 11 0 R << /Type /Annot /Subtype /Link /Rect [0 0 9 9] \
             /A << /S /Named /N /LastPage >> >> 12 0 R 13 0 R] /AF [31 0 R] \
             /Trans << /S /Wipe /D 2 >> /Dur 5 /UserUnit 2 /TrimBox [10 10 190 90] \
             /OutputIntents [61 0 R] >>",
        ),
        (
            4,
            "<< /Type /Page /Parent 6 0 R /Annots 14 0 R /Rotate 0 /BleedBox [-9 -9 500 500] \
             /Thumb 34 0 R >>",
        ),
        (5, "<< /Type /Page /Parent 6 0 R /Annots 14 0 R >>"),
        (
            6,
            "<< /Type /Pages /Parent 2 0 R /Kids [4 0 R 5 0 R] /Count 2 /CropBox [20 20 120 90] >>",
        ),
        (
            10,
            "<< /Type /Annot /Subtype /Link /Rect [0 0 9 9] /Dest [4 0 R /Fit] \
             /A << /S /URI /URI (https://example.org/) >> >>",
        ),
        (
            11,
            "<< /Type /Annot /Subtype /Widget /Rect [0 0 9 9] /FT /Tx /T (total) /Ff 2 \
             /V (12) /A 21 0 R /AA << /E 21 0 R /X 21 0 R /D 21 0 R /U 21 0 R /Fo 21 0 R \
             /Bl 21 0 R /PO 21 0 R /PC 21 0 R /PV 21 0 R /PI 21 0 R /K 21 0 R /F 21 0 R \
             /V 21 0 R /C 21 0 R >> >>",
        ),
        (
            12,
            "<< /Type /Annot /Subtype /FileAttachment /Rect [0 0 9 9] /FS 30 0 R /AF [31 0 R] >>",
        ),
        (
            13,
            "<< /Type /Annot /Subtype /Screen /Rect [0 0 9 9] /A << /S /Rendition \
             /JS (play\\(\\)) >> >>",
        ),
        (14, "[15 0 R 10 0 R]"),
        (
            15,
            "<< /Type /Annot /Subtype /Link /Rect [0 0 9 9] /A << /S /GoTo /D [5 0 R /Fit] >> >>",
        ),
        (
            20,
            "<< /S /GoTo /D [3 0 R /Fit] /Next [21 0 R << /S /Named /N /NextPage \
             /Next << /S /URI /URI (https://example.org/) >> >> << /S /Named /N /PrevPage >>] >>",
        ),
        (21, script),
        (
            22,
            "<< /Limits [(ledger) (notes)] /Names [(ledger) 30 0 R (notes) \
             << /Type /Filespec /F (notes.txt) >>] >>",
        ),
        (
            30,
            "<< /Type /Filespec /F (ledger.csv) /UF (ledger 1.csv) /Desc (All of it) \
             /AFRelationship /Source /EF << /F 32 0 R /UF 32 0 R >> >>",
        ),
        (
            31,
            "<< /Type /Filespec /F (figures) /AFRelationship /Data /EF << /F 33 0 R >> >>",
        ),
        (32, &csv),
        (33, &plain),
        (34, &picture),
        (40, "<< /Type /StructTreeRoot /K 41 0 R /AF [31 0 R] >>"),
        (
            41,
            "<< /Type /StructElem /S /Document /P 40 0 R /K [42 0 R << /S /P /P 41 0 R \
             /AF [30 0 R] >>] >>",
        ),
        (
            42,
            "<< /Type /StructElem /S /Figure /P 41 0 R /AF [31 0 R 30 0 R] >>",
        ),
        (
            50,
            "<< /Type /Outlines /First 51 0 R /Last 52 0 R /Count 2 >>",
        ),
        (
            51,
            "<< /Title (One) /Parent 50 0 R /Next 52 0 R /First 53 0 R /Last 53 0 R /Count 1 \
             /Dest [3 0 R /XYZ 0 50 null] /C [1 0 0] /F 3 >>",
        ),
        (
            52,
            "<< /Title (Two) /Parent 50 0 R /Prev 51 0 R /A 21 0 R >>",
        ),
        (
            53,
            "<< /Title (One, first) /Parent 51 0 R /A << /S /GoTo /D [4 0 R /Fit] >> >>",
        ),
        (
            60,
            "<< /Type /OutputIntent /S /GTS_PDFA1 /OutputConditionIdentifier (sRGB) \
             /OutputCondition (A screen) /RegistryName (http://www.color.org) /Info (sRGB) \
             /DestOutputProfile 62 0 R >>",
        ),
        (
            61,
            "<< /Type /OutputIntent /S /GTS_PDFX /OutputConditionIdentifier (CGATS TR 001) \
             /DestOutputProfileRef << /ProfileName (A press) >> \
             /MixingHints << /Solidities << /Cyan 0.25 >> /PrintingOrder [/Cyan] >> >>",
        ),
        (62, &profile),
        (
            70,
            "<< /Fields [11 0 R 71 0 R 72 0 R] /CO [11 0 R] /NeedAppearances true /SigFlags 3 \
             /XFA [(template) 73 0 R] >>",
        ),
        (71, "<< /T (go) /FT /Btn /Ff 65536 /Kids [74 0 R] >>"),
        (
            72,
            "<< /T (approval) /FT /Sig /V 75 0 R /Type /Annot /Subtype /Widget /Rect [0 0 0 0] >>",
        ),
        (73, &template),
        (74, "<< /T (there) /Parent 71 0 R /AA << /K 21 0 R >> >>"),
        (
            75,
            "<< /Type /Sig /Filter /Adobe.PPKLite /SubFilter /adbe.pkcs7.detached \
             /ByteRange [0 10 20 30] /Contents <00> /Reason (I agree) /Name (A. Signer) >>",
        ),
        (80, &packet),
        (
            81,
            "<< /Title (Everything) /Author (A. Writer) /Keywords (all, of it) /Trapped /False \
             /CreationDate (D:20240102030405Z) /Company (Example) /Pages 3 >>",
        ),
    ];
    file(&objects, "/Info 81 0 R")
}

fn at(number: u32) -> Option<ObjRef> {
    Some(ObjRef {
        num: number,
        gen: 0,
    })
}

/// What sets something off, what has it, its page, and the types of the actions.
type SetOff<T> = (ActionTrigger, Option<ObjRef>, Option<u32>, T);

/// **Everything of a document that has some of everything is told**, each once, with what has
/// it and where: as the walk finds it, and as it was written.
#[test]
fn everything_a_document_has_is_told_with_where_it_is() {
    let document = Document::open(everything()).expect("it opens");
    let had = held("everything", &document);
    assert!(
        had.iter()
            .all(|(category, count)| *count > 0 || *category == "security"),
        "{had:?}"
    );
    let report = document.feature_report();

    let script: &[&str] = &["JavaScript"];
    let activated = AnnotationEvent::Activated;
    use ActionTrigger as Of;
    let expected: Vec<SetOff<&[&str]>> = vec![
        (
            Of::DocumentOpened,
            at(1),
            None,
            &["GoTo", "JavaScript", "Named", "URI", "Named"],
        ),
        (Of::DocumentScript("first".to_owned()), at(1), None, script),
        (Of::DocumentScript("second".to_owned()), at(1), None, script),
        (Of::DocumentCloses, at(1), None, script),
        (Of::DocumentSaves, at(1), None, script),
        (Of::DocumentSaved, at(1), None, script),
        (Of::DocumentPrints, at(1), None, script),
        (Of::DocumentPrinted, at(1), None, script),
        (Of::OutlineEntry, at(53), None, &["GoTo"]),
        (Of::OutlineEntry, at(52), None, script),
        (Of::PageOpened, at(3), Some(0), script),
        (Of::PageClosed, at(3), Some(0), &["Launch"]),
        // Told though the link goes where its `/Dest` says.
        (Of::Annotation(activated), at(10), Some(0), &["URI"]),
        (Of::Annotation(activated), at(11), Some(0), script),
        (
            Of::Annotation(AnnotationEvent::CursorEntered),
            at(11),
            Some(0),
            script,
        ),
        (
            Of::Annotation(AnnotationEvent::CursorLeft),
            at(11),
            Some(0),
            script,
        ),
        (
            Of::Annotation(AnnotationEvent::ButtonPressed),
            at(11),
            Some(0),
            script,
        ),
        (
            Of::Annotation(AnnotationEvent::ButtonReleased),
            at(11),
            Some(0),
            script,
        ),
        (
            Of::Annotation(AnnotationEvent::FocusGained),
            at(11),
            Some(0),
            script,
        ),
        (
            Of::Annotation(AnnotationEvent::FocusLost),
            at(11),
            Some(0),
            script,
        ),
        (
            Of::Annotation(AnnotationEvent::PageOpened),
            at(11),
            Some(0),
            script,
        ),
        (
            Of::Annotation(AnnotationEvent::PageClosed),
            at(11),
            Some(0),
            script,
        ),
        (
            Of::Annotation(AnnotationEvent::PageSeen),
            at(11),
            Some(0),
            script,
        ),
        (
            Of::Annotation(AnnotationEvent::PageHidden),
            at(11),
            Some(0),
            script,
        ),
        (Of::Annotation(activated), None, Some(0), &["Named"]),
        (Of::Annotation(activated), at(13), Some(0), &["Rendition"]),
        // The list is the third page's too, and the link before it the first's.
        (Of::Annotation(activated), at(15), Some(1), &["GoTo"]),
        (Of::Field(FieldEvent::Keystroke), at(11), None, script),
        (Of::Field(FieldEvent::Format), at(11), None, script),
        (Of::Field(FieldEvent::Validate), at(11), None, script),
        (Of::Field(FieldEvent::Calculate), at(11), None, script),
        (Of::Field(FieldEvent::Keystroke), at(74), None, script),
    ];
    let told: Vec<SetOff<Vec<&[u8]>>> = report
        .actions
        .iter()
        .map(|of| {
            let types = of.actions.iter().map(Action::subtype).collect();
            (of.trigger.clone(), of.reference, of.page, types)
        })
        .collect();
    let expected: Vec<_> = expected
        .into_iter()
        .map(|(trigger, own, page, types)| {
            let types: Vec<&[u8]> = types.iter().map(|kind| kind.as_bytes()).collect();
            (trigger, own, page, types)
        })
        .collect();
    assert_eq!(told, expected);

    let [ledger, notes, figures] = &report.embedded_files[..] else {
        panic!("{:?}", report.embedded_files);
    };
    let places = [
        FilePlace::Attached("ledger".to_owned()),
        FilePlace::Document,
        FilePlace::FileAttachment {
            page: 0,
            reference: at(12),
        },
        FilePlace::StructureElement(at(42)),
        FilePlace::StructureElement(None),
    ];
    assert_eq!(ledger.places, places);
    assert_eq!(ledger.file.relationship, Some(FileRelationship::Source));
    assert_eq!(ledger.file.filename.as_deref(), Some("ledger 1.csv"));
    assert_eq!(ledger.created, parse_date("D:20240102030405Z"));
    assert_eq!(ledger.modified, parse_date("D:20240203040506Z"));
    assert_eq!(notes.places, [FilePlace::Attached("notes".to_owned())]);
    assert_eq!((notes.file.specification, notes.file.stream), (None, None));
    let places = [
        FilePlace::Structure,
        FilePlace::Page { index: 0 },
        FilePlace::Annotation {
            page: 0,
            reference: at(12),
        },
        FilePlace::StructureElement(at(42)),
    ];
    assert_eq!(figures.places, places);

    let form = report.form.as_ref().expect("a form");
    assert_eq!(form.calculation_order, [ObjRef { num: 11, gen: 0 }]);
    assert!(form.needs_appearances && form.has_xfa);
    assert!(form.states_signatures && form.is_append_only);
    let names: Vec<&str> = form
        .fields
        .iter()
        .map(|field| field.name.as_str())
        .collect();
    assert_eq!(names, ["total", "go.there", "approval"]);

    let metadata = &report.metadata;
    assert_eq!(metadata.info.title.as_deref(), Some("Everything"));
    assert_eq!(metadata.info.trapped, Some(Trapped::False));
    let [company] = &metadata.other_info[..] else {
        panic!("{:?}", metadata.other_info);
    };
    assert_eq!(
        (company.key.as_str(), company.value.as_str()),
        ("Company", "Example")
    );
    let [tool] = &metadata.xmp.as_ref().expect("a packet").properties[..] else {
        panic!("{:?}", metadata.xmp);
    };
    assert_eq!(tool.value.as_text(), Some("a pen"));
    assert_eq!(metadata.language.as_deref(), Some("en-GB"));
    assert_eq!(metadata.mark_info.marked, Some(true));

    let outline: Vec<(u32, &str)> = report
        .outline
        .iter()
        .map(|entry| (entry.depth, entry.title.as_str()))
        .collect();
    assert_eq!(outline, [(0, "One"), (1, "One, first"), (0, "Two")]);
    let intents: Vec<(Option<u32>, Option<&str>)> = report
        .output_intents
        .iter()
        .map(|of| (of.page, of.intent.subtype.as_deref()))
        .collect();
    assert_eq!(
        intents,
        [(None, Some("GTS_PDFA1")), (Some(0), Some("GTS_PDFX"))]
    );
    // An intent says here what it says where it is, its inks among it.
    let page = document.page(0).expect("a page");
    let mut intents = document.output_intents();
    intents.extend(page.output_intents());
    let told: Vec<_> = report.output_intents.iter().map(|of| &of.intent).collect();
    assert_eq!(told, intents.iter().collect::<Vec<_>>());
    let hints = intents[1].mixing_hints.as_ref();
    assert_eq!(hints.map(|hints| hints.solidities.len()), Some(1));

    let [first, second, third] = &report.pages[..] else {
        panic!("{:?}", report.pages);
    };
    let labels = [first, second, third].map(|page| page.label.as_deref());
    assert_eq!(labels, [Some("x-i"), Some("5"), Some("6")]);
    assert_eq!(
        (first.rotation, second.rotation, third.rotation),
        (90, 0, 90)
    );
    assert_eq!(first.trim_box, Some((10.0, 10.0, 190.0, 90.0)));
    assert_eq!((first.bleed_box, first.art_box), (None, None));
    assert_eq!(second.crop_box, (20.0, 20.0, 120.0, 90.0));
    assert_eq!(second.bleed_box, Some((0.0, 0.0, 200.0, 100.0)));
    assert_eq!(second.thumbnail, at(34));
    let transition = first.transition.as_ref().map(|how| how.duration);
    assert_eq!(transition, Some(2.0));
    assert_eq!((first.display_duration, first.user_unit), (Some(5.0), 2.0));

    let [approval] = &report.signatures[..] else {
        panic!("{:?}", report.signatures);
    };
    assert_eq!(approval.field.as_deref(), Some("approval"));
    assert_eq!(report.security.encryption, None);
    assert_eq!(report.security.permissions.raw(), -1);
}

/// **A document that nothing has opened says how it is locked, and that the rest is not told**:
/// what its texts and its streams are is not known, and nothing that could be taken for one is in
/// the report. Once it has been opened it is told as any other.
#[test]
fn a_locked_document_says_how_it_is_locked_and_no_more() {
    let bytes = include_bytes!("../../../testdata/encrypted-aes256.pdf");
    let document = Document::open(bytes.to_vec()).expect("it opens");
    let locked = document.feature_report();
    let how = locked.security.encryption.as_ref();
    let how = how.expect("it is encrypted");
    assert_eq!((how.version, how.revision), (5, Some(6)));
    assert_eq!(how.opened_by, None);
    let untold = [
        FeatureCategory::Actions,
        FeatureCategory::EmbeddedFiles,
        FeatureCategory::Form,
        FeatureCategory::Metadata,
        FeatureCategory::Outline,
        FeatureCategory::OutputIntents,
        FeatureCategory::Pages,
        FeatureCategory::Signatures,
    ];
    assert_eq!(locked.incomplete, untold);
    assert_eq!(locked.metadata, MetadataFeatures::default());
    assert!(locked.pages.is_empty() && locked.form.is_none());

    document.authenticate("open-sesame").expect("its password");
    held("open", &document);
    let open = document.feature_report();
    let how = open.security.encryption.expect("it is encrypted still");
    assert!(how.opened_by.is_some());
    assert_eq!(open.metadata.info.producer.as_deref(), Some("MuPDF 1.27.2"));
}
