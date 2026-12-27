//! Reads what media a document has, and pays for what it copies.

use std::mem::size_of;
use std::sync::Arc;

use tinker_pdf_cos::embedded::{embedded_stream, FILE_KEYS};
use tinker_pdf_cos::filespec::named_file;
use tinker_pdf_cos::{limits, Action, CosDocument, Dict, Name, ObjRef, Object, Resolve, Resolver};

use super::rendition::{
    ClipData, ClipSection, Criteria, Fit, FloatingWindow, MediaClip, MediaOffset, MediaRendition,
    MediaSource, MinimumDepth, MinimumSize, Monitor, NonViable, Offscreen, PlayDuration,
    PlayParameters, PlayWindow, Players, Rendition, RenditionKind, Resizing, ScreenParameters,
    SoftwareIdentifier, TemporaryFiles, WindowAnchor, WindowPosition,
};
use super::{
    AnnotationEvent, Asked, EventActions, LanguageTexts, MediaAnnotation, MediaContent, MediaFile,
    NamedRendition, Screen,
};
use crate::annotations::{rect_of, MAX_ANNOTATION_BYTES};
use crate::copies::{followed, value, Copies};
use crate::form_actions::NamedFile;
use crate::measure::name_of;

/// What a followed value is held by while it is read.
pub(super) type Held = Option<Arc<Object>>;

/// What happens at an annotation, but for that it is activated, and the key its actions are
/// under in the `/AA` of the annotation (12.6.3 Table 194).
pub(crate) const EVENTS: [(AnnotationEvent, &[u8]); 10] = [
    (AnnotationEvent::CursorEntered, b"E"),
    (AnnotationEvent::CursorLeft, b"X"),
    (AnnotationEvent::ButtonPressed, b"D"),
    (AnnotationEvent::ButtonReleased, b"U"),
    (AnnotationEvent::FocusGained, b"Fo"),
    (AnnotationEvent::FocusLost, b"Bl"),
    (AnnotationEvent::PageOpened, b"PO"),
    (AnnotationEvent::PageClosed, b"PC"),
    (AnnotationEvent::PageSeen, b"PV"),
    (AnnotationEvent::PageHidden, b"PI"),
];

// What the tables number from nought, each in its order.

const MONITORS: [Monitor; 7] = [
    Monitor::Document,
    Monitor::LeastOfDocument,
    Monitor::Primary,
    Monitor::Deepest,
    Monitor::Largest,
    Monitor::Highest,
    Monitor::Widest,
];

const FITS: [Fit; 6] = [
    Fit::Meet,
    Fit::Slice,
    Fit::Fill,
    Fit::Scroll,
    Fit::Hidden,
    Fit::Player,
];

const PLAY_WINDOWS: [PlayWindow; 4] = [
    PlayWindow::Floating,
    PlayWindow::FullScreen,
    PlayWindow::Hidden,
    PlayWindow::Annotation,
];

const ANCHORS: [WindowAnchor; 4] = [
    WindowAnchor::Document,
    WindowAnchor::Application,
    WindowAnchor::Desktop,
    WindowAnchor::Monitor,
];

const POSITIONS: [WindowPosition; 9] = [
    WindowPosition::UpperLeft,
    WindowPosition::UpperCentre,
    WindowPosition::UpperRight,
    WindowPosition::CentreLeft,
    WindowPosition::Centre,
    WindowPosition::CentreRight,
    WindowPosition::LowerLeft,
    WindowPosition::LowerCentre,
    WindowPosition::LowerRight,
];

const OFFSCREENS: [Offscreen; 3] = [Offscreen::Left, Offscreen::Moved, Offscreen::NotViable];

const RESIZINGS: [Resizing; 3] = [Resizing::None, Resizing::KeepingShape, Resizing::Free];

/// Reads what media there are, and pays for what it copies out of the document.
pub(super) struct Reader<'r> {
    pub(super) doc: &'r CosDocument,
    pub(super) copies: Copies,
    /// How many dictionaries lay deeper than is followed.
    cut: usize,
    /// The renditions and clips that what is being read is in, `None` for one that is not
    /// an object of its own.
    path: Vec<Option<ObjRef>>,
    /// Why the rendition that is being read cannot be played, the first reason there was.
    fault: Option<NonViable>,
    /// Made once there is an annotation that sets something off.
    pub(super) actions: Option<Resolver<'r>>,
    /// Whether the last that was read of a listing could not be paid for, which ends it.
    pub(super) is_spent: bool,
}

impl<'r> Reader<'r> {
    pub(super) fn new(doc: &'r CosDocument) -> Reader<'r> {
        Reader {
            doc,
            copies: Copies::new(MAX_ANNOTATION_BYTES),
            cut: 0,
            path: Vec::new(),
            fault: None,
            actions: None,
            is_spent: false,
        }
    }

    /// How many things were left unread so far.
    fn lost(&self) -> usize {
        self.copies.refused().saturating_add(self.cut)
    }

    /// Pays for reading `dict` into `size` bytes: for those, and for its entries, all of
    /// which are looked through for each that is read.
    pub(super) fn pays(&mut self, dict: &Dict, size: usize) -> bool {
        let entries = dict.len().saturating_mul(size_of::<(Name, Object)>());
        self.copies.charge(size.saturating_add(entries))
    }

    /// `bytes` as a text string, where they can be paid for.
    pub(super) fn decoded(&mut self, bytes: &[u8]) -> Option<String> {
        let paid = self.copies.charge(bytes.len());
        paid.then(|| tinker_pdf_cos::decode_text_string(bytes))
    }

    pub(super) fn text(&mut self, dict: &Dict, key: &[u8]) -> Option<String> {
        self.copies.text(self.doc, dict, key)
    }

    /// The annotation `dict` is, where media play on it or it has any played: with nothing
    /// read of what it has, where that cannot be paid for.
    pub(super) fn annotation(
        &mut self,
        annotation: Option<ObjRef>,
        dict: &Dict,
    ) -> Option<MediaAnnotation> {
        let lost = self.lost();
        let content = match &*name_of(self.doc, dict, b"Subtype")? {
            b"Screen" => self.paid(dict, |reader, dict| {
                MediaContent::Screen(Screen {
                    title: reader.text(dict, b"T"),
                    actions: reader.events(dict, false),
                })
            }),
            b"Sound" => self.paid(dict, |reader, dict| {
                let sound = dict.get(reader.doc.intern(b"Sound"));
                MediaContent::Sound(sound.and_then(|sound| reader.sound(sound)))
            }),
            b"Movie" => self.paid(dict, |reader, dict| {
                MediaContent::Movie(Box::new(reader.movie_annotation(dict)))
            }),
            b"RichMedia" => self.paid(dict, |reader, dict| {
                MediaContent::RichMedia(Box::new(reader.rich_media(dict)))
            }),
            kind => {
                let events = self.events(dict, kind == b"Widget");
                let mut actions = events.iter().flat_map(|event| &event.actions);
                if !actions.any(is_of_media) {
                    return None;
                }
                self.paid(dict, |_, _| MediaContent::Trigger(events))
            }
        };
        Some(MediaAnnotation {
            place: None,
            annotation,
            rect: rect_of(self.doc, dict),
            content,
            incomplete: self.lost() > lost,
        })
    }

    /// What `read` makes of the annotation `dict`, or of nothing where that cannot be paid for.
    fn paid(
        &mut self,
        dict: &Dict,
        read: impl FnOnce(&mut Self, &Dict) -> MediaContent,
    ) -> MediaContent {
        self.is_spent = !self.pays(dict, size_of::<MediaAnnotation>());
        let nothing = Dict::default();
        read(self, if self.is_spent { &nothing } else { dict })
    }

    /// What the events of an annotation set off, those that a widget alone has among them where
    /// it `is_widget`.
    fn events(&mut self, dict: &Dict, is_widget: bool) -> Vec<EventActions> {
        let doc = self.doc;
        let mut actions = Vec::new();
        let (activation, additional) = (dict.get(doc.intern(b"A")), dict.get(doc.intern(b"AA")));
        if activation.is_none() && additional.is_none() {
            return actions;
        }
        let resolver = self.actions.get_or_insert_with(|| Resolver::new(doc));
        let mut take = |event, entry: Option<&Object>| {
            let mut held = None;
            // An array there is a destination to a chain, which `/OpenAction` alone may have.
            let entry = entry.filter(|entry| followed(doc, entry, &mut held).as_dict().is_some());
            let set_off = entry.map(|entry| resolver.chain(entry));
            let set_off = set_off.filter(|set_off| !set_off.is_empty());
            let is_any = set_off.is_some();
            actions.extend(set_off.map(|actions| EventActions { event, actions }));
            is_any
        };
        let is_activated = take(AnnotationEvent::Activated, activation);
        let mut held = None;
        let additional = additional.and_then(|events| followed(doc, events, &mut held).as_dict());
        for (event, key) in EVENTS {
            let is_there = match event {
                // `/A` stands before `/U` (Table 194).
                AnnotationEvent::ButtonReleased => !is_activated,
                AnnotationEvent::FocusGained | AnnotationEvent::FocusLost => is_widget,
                _ => true,
            };
            if is_there {
                take(
                    event,
                    additional.and_then(|events| events.get(doc.intern(key))),
                );
            }
        }
        actions
    }

    /// The file that `entry` specifies, where that says which one it is.
    pub(super) fn file(&mut self, entry: &Object) -> Option<MediaFile> {
        let file = self.specified(entry)?;
        (file.stream.is_some() || file.outside.is_some()).then_some(file)
    }

    /// What `entry` says of a file, which may be nothing. `None` where it cannot be paid for.
    pub(super) fn specified(&mut self, entry: &Object) -> Option<MediaFile> {
        let doc = self.doc;
        let mut held = None;
        let object = followed(doc, entry, &mut held);
        let none = Dict::default();
        let dict = object.as_dict().unwrap_or(&none);
        if !self.pays(dict, size_of::<MediaFile>()) {
            return None;
        }
        let filename = match object {
            Object::String(text) => self.decoded(&text.bytes),
            _ => FILE_KEYS.iter().find_map(|key| self.text(dict, key)),
        };
        let outside = named_file(doc, object).filter(|file| {
            let cost = match file {
                NamedFile::Url(url) => url.len(),
                NamedFile::Path(path) => {
                    let names = path.names.iter();
                    names.map(|name| size_of::<String>() + name.len()).sum()
                }
                _ => 0,
            };
            self.copies.charge(cost)
        });
        Some(MediaFile {
            specification: entry.as_objref().filter(|_| object.as_dict().is_some()),
            filename,
            description: self.text(dict, b"Desc"),
            stream: embedded_stream(doc, dict),
            outside,
        })
    }

    /// The text that the array at `key` has in several languages.
    fn languages(&mut self, dict: &Dict, key: &[u8]) -> LanguageTexts {
        let mut held = None;
        let array = value(self.doc, dict, key, &mut held).and_then(Object::as_array);
        array.map_or_else(LanguageTexts::default, |array| self.texts(array))
    }

    fn texts(&mut self, array: &[Object]) -> LanguageTexts {
        let mut texts = Vec::new();
        for pair in array.chunks_exact(2) {
            let [language, text] = pair else { break };
            if !self.copies.charge(size_of::<(String, String)>()) {
                break;
            }
            let mut string = |entry: &Object| {
                let mut held = None;
                let string = followed(self.doc, entry, &mut held).as_string()?;
                self.decoded(&string.bytes)
            };
            if let (Some(language), Some(text)) = (string(language), string(text)) {
                texts.push((language.trim().to_owned(), text));
            }
        }
        LanguageTexts { texts }
    }
}

/// Whether `action` has something played, or tells something that is played what to do.
fn is_of_media(action: &Action) -> bool {
    matches!(
        action,
        Action::Sound { .. }
            | Action::Movie(_)
            | Action::Rendition(_)
            | Action::RichMediaExecute { .. }
    )
}

/// The two dictionaries of what an object asks for: its `/MH` and its `/BE`.
#[derive(Clone, Copy, Default)]
struct Asking<'d> {
    must: Option<&'d Dict>,
    best: Option<&'d Dict>,
    /// Whether what `/BE` has is to be honoured as if `/MH` had it.
    all: bool,
}

/// Which of the values that a table numbers from nought `object` is.
fn numbered<T: Copy>(object: &Object, values: &[T]) -> Option<T> {
    let at = usize::try_from(object.as_int()?).ok()?;
    values.get(at).copied()
}

/// A whole number that is not below nought.
fn whole(object: &Object) -> Option<i64> {
    object.as_int().filter(|number| *number >= 0)
}

/// A number that is not below nought.
fn amount(object: &Object) -> Option<f64> {
    let number = object.as_number()?;
    (number.is_finite() && number >= 0.0).then_some(number)
}

/// A number from nought to one.
fn share(object: &Object) -> Option<f64> {
    amount(object).filter(|share| *share <= 1.0)
}

/// A version of PDF, as the name `/1.7` has it.
fn version(name: &[u8]) -> Option<(u8, u8)> {
    let (major, minor) = core::str::from_utf8(name).ok()?.split_once('.')?;
    Some((major.parse().ok()?, minor.parse().ok()?))
}

impl Reader<'_> {
    /// Says why the rendition that is being read cannot be played, where nothing has yet.
    fn fail(&mut self, reason: NonViable) {
        self.fault.get_or_insert(reason);
    }

    /// The `/S` of `dict` is none that there is.
    fn unknown_kind(&mut self, dict: &Dict) {
        let kind = self.copies.name(self.doc, dict, b"S");
        self.fail(NonViable::Kind(kind.unwrap_or_default()));
    }

    /// What is asked for at `key` has to be honoured, and nothing says how.
    fn requirement(&mut self, key: &[u8]) {
        let key = String::from_utf8_lossy(key).into_owned();
        self.fail(NonViable::Requirement(key));
    }

    /// Whether all that `dict` has is in `keys`, which it has to be where it `must` be honoured.
    fn known(&mut self, must: bool, dict: &Dict, keys: &[&[u8]]) {
        let doc = self.doc;
        let mut names = dict.iter().filter_map(|(name, _)| doc.name_bytes(*name));
        // The first that is none of them ends it.
        let unknown = must.then(|| names.find(|name| !keys.contains(&&**name)));
        if let Some(name) = unknown.flatten() {
            self.requirement(&name);
        }
    }

    /// The dictionary at `key` of `dict`, where there is one that can be paid for.
    pub(super) fn dict_at<'v>(
        &mut self,
        dict: &'v Dict,
        key: &[u8],
        held: &'v mut Held,
    ) -> Option<&'v Dict> {
        let dict = value(self.doc, dict, key, held).and_then(Object::as_dict)?;
        self.pays(dict, 0).then_some(dict)
    }

    /// Reads the dictionary that `entry` is, which costs `size` bytes, unless it is what is being
    /// read already or lies too deep.
    fn within<T>(
        &mut self,
        entry: &Object,
        size: usize,
        read: impl FnOnce(&mut Self, Option<ObjRef>, &Dict) -> T,
    ) -> Option<T> {
        let reference = entry.as_objref();
        if reference.is_some() && self.path.contains(&reference) {
            return None;
        }
        let mut held = None;
        let dict = followed(self.doc, entry, &mut held).as_dict()?;
        if self.path.len() >= limits::MAX_RESOLVE_DEPTH as usize {
            self.cut += 1;
            return None;
        }
        if !self.pays(dict, size) {
            return None;
        }
        self.path.push(reference);
        let read = read(self, reference, dict);
        self.path.pop();
        Some(read)
    }

    pub(super) fn rendition(&mut self, entry: &Object) -> Option<Rendition> {
        let lost = self.lost();
        let size = size_of::<Rendition>() + size_of::<MediaRendition>();
        let mut rendition = self.within(entry, size, |reader, reference, dict| {
            let outer = reader.fault.take();
            let kind = match name_of(reader.doc, dict, b"S").as_deref() {
                Some(b"MR") => RenditionKind::Media(Box::new(reader.medium(dict))),
                Some(b"SR") => RenditionKind::Selector(reader.selector(dict)),
                _ => {
                    reader.unknown_kind(dict);
                    RenditionKind::Unknown
                }
            };
            Rendition {
                reference,
                name: reader.text(dict, b"N"),
                criteria: reader.criteria(dict),
                kind,
                non_viable: core::mem::replace(&mut reader.fault, outer),
                incomplete: false,
            }
        })?;
        rendition.incomplete = self.lost() > lost;
        Some(rendition)
    }

    /// The rendition that a document has by `name`: with nothing read of it, where that
    /// cannot be paid for.
    pub(super) fn named(&mut self, name: &[u8], entry: &Object) -> Option<NamedRendition> {
        let refused = self.copies.refused();
        let name = self.decoded(name);
        let read = name.as_ref().and_then(|_| self.rendition(entry));
        self.is_spent = read.is_none() && self.copies.refused() > refused;
        let unread = Rendition {
            reference: entry.as_objref(),
            name: None,
            criteria: Criteria::default(),
            kind: RenditionKind::Unknown,
            non_viable: None,
            incomplete: true,
        };
        Some(NamedRendition {
            name: name.unwrap_or_default(),
            rendition: read.or_else(|| self.is_spent.then_some(unread))?,
        })
    }

    /// `/R` of a choice. What is no rendition is not among them, and nor is one that is in itself.
    fn selector(&mut self, dict: &Dict) -> Vec<Rendition> {
        let mut held = None;
        let listed = value(self.doc, dict, b"R", &mut held).and_then(Object::as_array);
        let mut renditions = Vec::new();
        for entry in listed.into_iter().flatten() {
            // Each is paid for whatever it is, since the array may be that of any number.
            if !self.copies.charge(size_of::<Object>()) {
                break;
            }
            renditions.extend(self.rendition(entry));
        }
        renditions
    }

    fn medium(&mut self, dict: &Dict) -> MediaRendition {
        let clip = dict.get(self.doc.intern(b"C"));
        let clip = clip.and_then(|entry| self.clip(entry));
        let mut held = None;
        let play = self.dict_at(dict, b"P", &mut held);
        let play = play.map(|play| self.play(play)).unwrap_or_default();
        let mut held = None;
        let screen = self.dict_at(dict, b"SP", &mut held);
        let screen = screen.map(|screen| self.screen_parameters(screen));
        if clip.is_none() && play.players.required.is_empty() && play.players.allowed.is_empty() {
            self.fail(NonViable::NoClip);
        }
        MediaRendition {
            clip,
            play,
            screen: screen.unwrap_or_default(),
        }
    }

    /// The two dictionaries of what `dict` asks for, whose entries are `keys`.
    fn asking<'v>(
        &mut self,
        dict: &'v Dict,
        held: &'v mut [Held; 2],
        keys: &[&[u8]],
    ) -> Asking<'v> {
        let [must, best] = held;
        let must = self.dict_at(dict, b"MH", must);
        if let Some(must) = must {
            self.known(true, must, keys);
        }
        Asking {
            must,
            best: self.dict_at(dict, b"BE", best),
            all: false,
        }
    }

    /// The dictionaries that the two of `asking` have at `key`, whose entries are `keys` and count
    /// one by one.
    fn asking_at<'v>(
        &mut self,
        asking: Asking<'v>,
        key: &[u8],
        held: &'v mut [Held; 2],
        keys: &[&[u8]],
    ) -> Asking<'v> {
        let [must, best] = held;
        let must = asking.must.and_then(|dict| self.dict_at(dict, key, must));
        if let Some(must) = must {
            self.known(true, must, keys);
        } else if asking.must.is_some_and(|dict| self.is_stated(dict, key)) {
            self.requirement(key);
        }
        Asking {
            must,
            best: asking.best.and_then(|dict| self.dict_at(dict, key, best)),
            all: false,
        }
    }

    fn is_stated(&self, dict: &Dict, key: &[u8]) -> bool {
        let mut held = None;
        value(self.doc, dict, key, &mut held).is_some_and(|object| !object.is_null())
    }

    /// What `asking` has at `key`: `/MH`'s, or `/BE`'s where that has none. `read` is told whether
    /// it has to be honoured, and a value it makes nothing of is none; where it has to be, that
    /// keeps the rendition from being played.
    fn wanted<T>(
        &mut self,
        asking: Asking<'_>,
        key: &[u8],
        read: impl FnOnce(&mut Self, &Object, bool) -> Option<T>,
    ) -> Option<Asked<T>> {
        let in_must = asking.must.filter(|dict| self.is_stated(dict, key));
        let must = in_must.is_some() || asking.all;
        let mut held = None;
        let object = value(self.doc, in_must.or(asking.best)?, key, &mut held);
        let value = read(self, object.filter(|object| !object.is_null())?, must);
        if value.is_none() && must {
            self.requirement(key);
        }
        value.map(|value| Asked { value, must })
    }

    /// [`Reader::wanted`], or the default of its table.
    fn asked<T>(
        &mut self,
        asking: Asking<'_>,
        key: &[u8],
        default: Asked<T>,
        read: impl FnOnce(&mut Self, &Object, bool) -> Option<T>,
    ) -> Asked<T> {
        self.wanted(asking, key, read).unwrap_or(default)
    }

    /// The criteria of the rendition `dict`. All of them have to hold, whichever of its two
    /// dictionaries states one.
    fn criteria(&mut self, dict: &Dict) -> Criteria {
        let (mut outer, mut held) = Default::default();
        let asking = self.asking(dict, &mut outer, &[b"C"]);
        let keys: [&[u8]; 11] = [
            b"Type", b"A", b"C", b"O", b"S", b"R", b"D", b"Z", b"V", b"P", b"L",
        ];
        let asking = self.asking_at(asking, b"C", &mut held, &keys);
        let versions = self.criterion(asking, b"P", |reader, object, _| {
            let versions = reader.each(object.as_array()?, |reader, name| {
                version(&reader.doc.name_bytes(name.as_name()?)?)
            })?;
            (versions.len() <= 2).then_some(versions)
        });
        let mut versions = versions.into_iter().flatten();
        Criteria {
            audio_descriptions: self.criterion(asking, b"A", |_, object, _| object.as_bool()),
            captions: self.criterion(asking, b"C", |_, object, _| object.as_bool()),
            overdubs: self.criterion(asking, b"O", |_, object, _| object.as_bool()),
            subtitles: self.criterion(asking, b"S", |_, object, _| object.as_bool()),
            bandwidth: self.criterion(asking, b"R", |_, object, _| whole(object)),
            depth: self.criterion(asking, b"D", |reader, object, must| {
                let (bits, monitor) = reader.of_monitor(object, must, whole)?;
                Some(MinimumDepth { bits, monitor })
            }),
            size: self.criterion(asking, b"Z", |reader, object, must| {
                let doc = reader.doc;
                let pixels = |object: &Object| several(doc, object, whole);
                let (pixels, monitor) = reader.of_monitor(object, must, pixels)?;
                Some(MinimumSize { pixels, monitor })
            }),
            software: self
                .criterion(asking, b"V", |reader, object, must| {
                    reader.each(object.as_array()?, |reader, object| {
                        let (software, is_known) = reader.software(object.as_dict()?)?;
                        (is_known || !must).then_some(software)
                    })
                })
                .unwrap_or_default(),
            version: versions.next(),
            last_version: versions.next(),
            languages: self
                .criterion(asking, b"L", |reader, object, _| {
                    reader.each(object.as_array()?, |reader, object| {
                        reader.decoded(&object.as_string()?.bytes)
                    })
                })
                .unwrap_or_default(),
        }
    }

    fn criterion<T>(
        &mut self,
        asking: Asking<'_>,
        key: &[u8],
        read: impl FnOnce(&mut Self, &Object, bool) -> Option<T>,
    ) -> Option<T> {
        self.wanted(asking, key, read).map(|asked| asked.value)
    }

    /// `/V` of what is asked of a monitor, which `read` reads, and the monitor. One that there is
    /// no number for is never met, whichever dictionary states it (Tables 269 and 270).
    fn of_monitor<T>(
        &mut self,
        object: &Object,
        must: bool,
        read: impl Fn(&Object) -> Option<T>,
    ) -> Option<(T, Monitor)> {
        let doc = self.doc;
        let dict = object.as_dict()?;
        self.known(must, dict, &[b"Type", b"V", b"M"]);
        let mut held = None;
        let stated = value(doc, dict, b"M", &mut held).filter(|object| !object.is_null());
        let monitor = stated.map_or(Some(Monitor::Document), |stated| {
            numbered(stated, &MONITORS)
        });
        if monitor.is_none() {
            self.fail(NonViable::Monitor);
        }
        let mut held = None;
        Some((read(value(doc, dict, b"V", &mut held)?)?, monitor?))
    }

    /// What `read` makes of each entry of an array, or nothing where it makes nothing of one.
    fn each<T>(
        &mut self,
        array: &[Object],
        mut read: impl FnMut(&mut Self, &Object) -> Option<T>,
    ) -> Option<Vec<T>> {
        let mut list = Vec::new();
        for entry in array {
            if !self.copies.charge(size_of::<T>()) {
                return None;
            }
            let mut held = None;
            list.push(read(self, followed(self.doc, entry, &mut held))?);
        }
        Some(list)
    }

    fn clip(&mut self, entry: &Object) -> Option<MediaClip> {
        let mut held = None;
        followed(self.doc, entry, &mut held).as_dict()?;
        let mut sections = Vec::new();
        let data = self.clip_data(entry, &mut sections, [false; 2]);
        if data.as_ref().is_none_or(|data| data.source.is_none()) {
            self.fail(NonViable::NoData);
        }
        Some(MediaClip { sections, data })
    }

    /// The data that the clip `entry` comes to, and the sections on the way there. `must` is
    /// whether a section it is a part of has to honour where it begins, and where it ends.
    fn clip_data(
        &mut self,
        entry: &Object,
        sections: &mut Vec<ClipSection>,
        must: [bool; 2],
    ) -> Option<ClipData> {
        let size = size_of::<ClipData>().max(size_of::<ClipSection>());
        self.within(entry, size, |reader, reference, dict| {
            match name_of(reader.doc, dict, b"S").as_deref() {
                Some(b"MCD") => Some(reader.data(reference, dict)),
                Some(b"MCS") => {
                    let section = reader.section(reference, dict, must);
                    let [begin, end] = must;
                    let is_must =
                        |offset: &Option<Asked<_>>| offset.as_ref().is_some_and(|at| at.must);
                    let must = [
                        begin || is_must(&section.begin),
                        end || is_must(&section.end),
                    ];
                    sections.push(section);
                    reader.clip_data(dict.get(reader.doc.intern(b"D"))?, sections, must)
                }
                _ => {
                    reader.unknown_kind(dict);
                    None
                }
            }
        })?
    }

    /// A part of a clip (13.2.4.3). Where a section it is a part of has to honour where it begins,
    /// or where it ends, so has this.
    fn section(
        &mut self,
        reference: Option<ObjRef>,
        dict: &Dict,
        [begin, end]: [bool; 2],
    ) -> ClipSection {
        let mut held = Default::default();
        let asking = self.asking(dict, &mut held, &[b"B", b"E"]);
        let at = |all| Asking { all, ..asking };
        ClipSection {
            reference,
            name: self.text(dict, b"N"),
            alternate: self.languages(dict, b"Alt"),
            begin: self.wanted(at(begin), b"B", Self::offset),
            end: self.wanted(at(end), b"E", Self::offset),
        }
    }

    /// A place in a medium (13.2.6.2). What is stated of one stands at the key that its kind is
    /// called.
    fn offset(&mut self, object: &Object, must: bool) -> Option<MediaOffset> {
        let doc = self.doc;
        let dict = object.as_dict()?;
        let kind = name_of(doc, dict, b"S");
        let kind = kind.as_deref().unwrap_or_default();
        let mut held = None;
        let offset = match kind {
            b"T" => self.timespan(dict, must).map(MediaOffset::Seconds),
            b"F" => {
                let frame = value(doc, dict, kind, &mut held);
                frame.and_then(whole).map(MediaOffset::Frame)
            }
            b"M" => self.text(dict, kind).map(MediaOffset::Marker),
            _ => {
                self.unknown_kind(dict);
                return None;
            }
        };
        self.known(must, dict, &[b"Type", b"S", kind]);
        offset
    }

    /// How many seconds the timespan at `/T` of `dict` is (13.2.6.3).
    fn timespan(&mut self, dict: &Dict, must: bool) -> Option<f64> {
        let doc = self.doc;
        let mut held = None;
        let span = value(doc, dict, b"T", &mut held)?.as_dict()?;
        self.known(must, span, &[b"Type", b"S", b"V"]);
        if name_of(doc, span, b"S").as_deref() != Some(b"S") {
            self.unknown_kind(span);
            return None;
        }
        let mut held = None;
        amount(value(doc, span, b"V", &mut held)?)
    }

    /// A clip that is data (13.2.4.2).
    fn data(&mut self, reference: Option<ObjRef>, dict: &Dict) -> ClipData {
        let mut held = Default::default();
        let asking = self.asking(dict, &mut held, &[b"BU"]);
        ClipData {
            reference,
            name: self.text(dict, b"N"),
            source: self.source(dict),
            content_type: self.text(dict, b"CT"),
            temporary_files: self.temporary_files(dict),
            alternate: self.languages(dict, b"Alt"),
            players: self.players(dict),
            base_url: self.wanted(asking, b"BU", |reader, object, _| {
                reader.decoded(&object.as_string()?.bytes)
            }),
        }
    }

    /// `/D` of a clip's data: a file, or a form XObject. It has to state which it is.
    fn source(&mut self, dict: &Dict) -> Option<MediaSource> {
        let doc = self.doc;
        let entry = dict.get(doc.intern(b"D"))?;
        let mut held = None;
        let object = followed(doc, entry, &mut held);
        let none = Dict::default();
        let stated = object.as_dict().unwrap_or(&none);
        let is_named = |key: &[u8], name: &[u8]| name_of(doc, stated, key).as_deref() == Some(name);
        let (source, kind) = if object.as_stream().is_some() {
            let form = doc.stream_named(entry);
            let form = form.filter(|_| is_named(b"Subtype", b"Form"));
            (form.map(MediaSource::Form), &b"XObject"[..])
        } else {
            (self.file(entry).map(MediaSource::File), &b"Filespec"[..])
        };
        if source.is_some() && !is_named(b"Type", kind) {
            self.fail(NonViable::Untyped);
        }
        source
    }

    /// `/P` of a clip's data: when it may be written into a file (Table 275).
    fn temporary_files(&mut self, dict: &Dict) -> TemporaryFiles {
        let doc = self.doc;
        let mut held = None;
        let Some(permissions) = self.dict_at(dict, b"P", &mut held) else {
            return TemporaryFiles::Never;
        };
        let mut names = permissions.iter().map(|(name, _)| doc.name_bytes(*name));
        let is_known = names.all(|name| matches!(name.as_deref(), Some(b"Type" | b"TF")));
        let mut held = None;
        let stated = value(doc, permissions, b"TF", &mut held).filter(|object| !object.is_null());
        let stated = stated.map(|object| object.as_string().map(|text| &*text.bytes));
        let files = match stated {
            None | Some(Some(b"TEMPNEVER")) => Some(TemporaryFiles::Never),
            Some(Some(b"TEMPEXTRACT")) => Some(TemporaryFiles::Extraction),
            Some(Some(b"TEMPACCESS")) => Some(TemporaryFiles::Accessibility),
            Some(Some(b"TEMPALWAYS")) => Some(TemporaryFiles::Always),
            _ => None,
        };
        if !is_known || files.is_none() {
            self.fail(NonViable::Permissions);
        }
        files.unwrap_or_default()
    }

    /// `/PL` of a clip's data, or of how a medium is to be played (13.2.7.2).
    fn players(&mut self, dict: &Dict) -> Players {
        let mut held = None;
        let Some(dict) = self.dict_at(dict, b"PL", &mut held) else {
            return Players::default();
        };
        // Those of which more is said than is known, in whichever of the lists.
        let mut unsure = Vec::new();
        let mut list = |key: &[u8]| {
            let mut held = None;
            let listed = value(self.doc, dict, key, &mut held).and_then(Object::as_array);
            let listed = self.each(listed.unwrap_or_default(), |reader, object| {
                Some(object.as_dict().and_then(|info| reader.player(info)))
            });
            let mut players = Vec::new();
            for (player, is_known) in listed.into_iter().flatten().flatten() {
                let list = if is_known { &mut players } else { &mut unsure };
                list.push(player);
            }
            players
        };
        let [required, allowed, mut barred] = [list(b"MU"), list(b"A"), list(b"NU")];
        barred.append(&mut unsure);
        Players {
            required,
            allowed,
            barred,
        }
    }

    /// The software that a player is (13.2.7.3), and whether all that is said of it is known: no
    /// table has an entry for its `/MH`, so that anything there is not.
    fn player(&mut self, info: &Dict) -> Option<(SoftwareIdentifier, bool)> {
        let doc = self.doc;
        if !self.pays(info, 0) {
            return None;
        }
        let mut held = None;
        let software = value(doc, info, b"PID", &mut held)?.as_dict()?;
        let (software, is_known) = self.software(software)?;
        let mut held = None;
        let must = value(doc, info, b"MH", &mut held).and_then(Object::as_dict);
        Some((software, is_known && must.is_none_or(Dict::is_empty)))
    }

    /// Some software (13.2.7.4), and whether all that `dict` says of it is known.
    fn software(&mut self, dict: &Dict) -> Option<(SoftwareIdentifier, bool)> {
        if !self.pays(dict, 0) {
            return None;
        }
        let doc = self.doc;
        let keys: [&[u8]; 7] = [b"Type", b"U", b"L", b"LI", b"H", b"HI", b"OS"];
        let mut names = dict.iter().map(|(name, _)| doc.name_bytes(*name));
        let mut is_known = names.all(|name| name.is_some_and(|name| keys.contains(&&*name)));
        let sure = &mut is_known;
        let version = |reader: &mut Self, object: &Object| {
            reader.each(object.as_array()?, |_, part| part.as_int())
        };
        let flag = |_: &mut Self, object: &Object| object.as_bool();
        let software = SoftwareIdentifier {
            uri: self.stated(dict, b"U", sure, |reader, object| {
                reader.decoded(&object.as_string()?.bytes)
            }),
            first: self
                .stated(dict, b"L", sure, version)
                .unwrap_or_else(|| vec![0]),
            with_first: self.stated(dict, b"LI", sure, flag).unwrap_or(true),
            last: self.stated(dict, b"H", sure, version).unwrap_or_default(),
            with_last: self.stated(dict, b"HI", sure, flag).unwrap_or(true),
            systems: self
                .stated(dict, b"OS", sure, |reader, object| {
                    reader.each(object.as_array()?, |reader, name| {
                        reader.decoded(&name.as_string()?.bytes)
                    })
                })
                .unwrap_or_default(),
        };
        Some((software, is_known))
    }

    /// What `read` makes of the entry at `key`, where there is one. Of one that it makes nothing of
    /// not all is known.
    fn stated<T>(
        &mut self,
        dict: &Dict,
        key: &[u8],
        is_known: &mut bool,
        read: impl FnOnce(&mut Self, &Object) -> Option<T>,
    ) -> Option<T> {
        let mut held = None;
        let object = value(self.doc, dict, key, &mut held).filter(|object| !object.is_null())?;
        let stated = read(self, object);
        *is_known &= stated.is_some();
        stated
    }

    /// How a medium is to be played (13.2.5).
    fn play(&mut self, dict: &Dict) -> PlayParameters {
        let mut held = Default::default();
        let keys: [&[u8]; 6] = [b"V", b"C", b"F", b"D", b"A", b"RC"];
        let asking = self.asking(dict, &mut held, &keys);
        let default = PlayParameters::default();
        PlayParameters {
            players: self.players(dict),
            volume: self.asked(asking, b"V", default.volume, |_, object, _| whole(object)),
            controls: self.asked(asking, b"C", default.controls, |_, object, _| {
                object.as_bool()
            }),
            fit: self.asked(asking, b"F", default.fit, |_, object, _| {
                numbered(object, &FITS)
            }),
            duration: self.asked(asking, b"D", default.duration, Self::duration),
            autoplay: self.asked(asking, b"A", default.autoplay, |_, object, _| {
                object.as_bool()
            }),
            repeat: self.asked(asking, b"RC", default.repeat, |_, object, _| {
                amount(object).map(|times| (times > 0.0).then_some(times))
            }),
        }
    }

    /// How long a medium is to be played (Table 281).
    fn duration(&mut self, object: &Object, must: bool) -> Option<PlayDuration> {
        let dict = object.as_dict()?;
        self.known(must, dict, &[b"Type", b"S", b"T"]);
        match name_of(self.doc, dict, b"S").as_deref() {
            Some(b"I") => Some(PlayDuration::Intrinsic),
            Some(b"F") => Some(PlayDuration::Endless),
            Some(b"T") => self.timespan(dict, must).map(PlayDuration::Seconds),
            _ => None,
        }
    }

    /// Where a medium is to be played (13.2.6.1).
    fn screen_parameters(&mut self, dict: &Dict) -> ScreenParameters {
        let doc = self.doc;
        let mut held = Default::default();
        let asking = self.asking(dict, &mut held, &[b"W", b"B", b"O", b"M", b"F"]);
        let default = ScreenParameters::default();
        let window = self.asked(asking, b"W", default.window, |_, object, _| {
            numbered(object, &PLAY_WINDOWS)
        });
        ScreenParameters {
            window,
            background: self.wanted(asking, b"B", |_, object, _| several(doc, object, share)),
            opacity: self.asked(asking, b"O", default.opacity, |_, object, _| share(object)),
            monitor: self.asked(asking, b"M", default.monitor, |_, object, _| {
                numbered(object, &MONITORS)
            }),
            floating: (window.value == PlayWindow::Floating).then(|| self.floating(asking)),
        }
    }

    /// A window of its own (Table 284), whose entries count one by one.
    fn floating(&mut self, asking: Asking<'_>) -> FloatingWindow {
        let doc = self.doc;
        let mut held = Default::default();
        let keys: [&[u8]; 9] = [b"Type", b"D", b"RT", b"P", b"O", b"T", b"UC", b"R", b"TT"];
        let asking = self.asking_at(asking, b"F", &mut held, &keys);
        let default = FloatingWindow::default();
        FloatingWindow {
            size: self.wanted(asking, b"D", |_, object, _| several(doc, object, whole)),
            against: self.asked(asking, b"RT", default.against, |_, object, _| {
                numbered(object, &ANCHORS)
            }),
            position: self.asked(asking, b"P", default.position, |_, object, _| {
                numbered(object, &POSITIONS)
            }),
            offscreen: self.asked(asking, b"O", default.offscreen, |_, object, _| {
                numbered(object, &OFFSCREENS)
            }),
            title_bar: self.asked(asking, b"T", default.title_bar, |_, object, _| {
                object.as_bool()
            }),
            closable: self.asked(asking, b"UC", default.closable, |_, object, _| {
                object.as_bool()
            }),
            resizing: self.asked(asking, b"R", default.resizing, |_, object, _| {
                numbered(object, &RESIZINGS)
            }),
            title: self.wanted(asking, b"TT", |reader, object, _| {
                Some(reader.texts(object.as_array()?))
            }),
        }
    }
}

/// The `N` values that an array has, each as `read` reads it.
fn several<T, const N: usize>(
    doc: &CosDocument,
    object: &Object,
    read: impl Fn(&Object) -> Option<T>,
) -> Option<[T; N]> {
    let array = object.as_array().filter(|array| array.len() == N)?;
    let values = array.iter().map(|entry| {
        let mut held = None;
        read(followed(doc, entry, &mut held))
    });
    values.collect::<Option<Vec<T>>>()?.try_into().ok()
}
