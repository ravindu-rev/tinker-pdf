//! Destinations and actions (12.3.2, 12.6).
//!
//! The type here is the design answer to an information-loss hazard:
//! collapsing `Explicit`, `Named` and `Uri` into one field loses what a
//! round-trip cannot recover — a `#page=2` stored as a *named* destination,
//! percent-encoded to `#nameddest=%23page%3D2`, resolves to no page when the
//! file is read back. The three kinds are different things and this engine
//! never conflates them, in either direction (ruling 6).

use crate::doc::CosDocument;
use crate::embedded::FILE_KEYS;
use crate::filespec::NamedFile;
use crate::form::{Script, ScriptBudget, ScriptStreams};
use crate::name::{Name, NameTable};
use crate::object::{Dict, ObjRef, Object, PdfString};
use crate::pages::{Page, PageIndex, Rect};
use crate::resolve::{behind, integer, Resolve};
use crate::store::MutexExt;
use crate::transition::PageTransition;
use crate::warn::WarningKind;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

mod actions;
mod written;

pub use written::UnwritableAction;
pub(crate) use written::Writer;

pub use actions::{
    ActionTarget, ArtworkView, AttachedBy, AttachedTo, BeadTarget, CommandArgument, EmbeddedStep,
    FieldSelection, LayerChange, LayerState, MovieAction, MovieMode, MovieOperation, MoviePlaying,
    MovieTarget, MovieTime, RenditionAction, RenditionOperation, SentAnnotations, SentFile,
    SubmitForm, SubmitFormat, SubmitMethod, ThreadTarget,
};

/// How a destination positions the page it names (12.3.2.2, Table 151).
///
/// A place for a link to go to, at the page's top and half again as large as it is, and two
/// that no viewer could show:
///
/// ```
/// use tinker_pdf_cos::{DestKind, DocumentBuilder};
///
/// let view = DestKind::Xyz { left: None, top: Some(100.0), zoom: Some(1.5) };
/// let smaller_than_nothing = DestKind::Xyz { left: None, top: None, zoom: Some(-1.0) };
/// let empty = DestKind::FitR { left: 10.0, bottom: 10.0, right: 10.0, top: 90.0 };
/// assert!(view.is_writable());
/// assert!(!smaller_than_nothing.is_writable() && !empty.is_writable());
///
/// let mut builder = DocumentBuilder::new();
/// builder.add_page(200.0, 100.0, |_| {});
/// assert!(builder.add_named_destination(b"terms", 0, view));
/// assert!(!builder.add_named_destination(b"annex", 0, empty));
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DestKind {
    /// `/XYZ left top zoom`; any component may be null, meaning "unchanged".
    Xyz {
        /// Left edge, or `None` for the current value.
        left: Option<f64>,
        /// Top edge, or `None` for the current value.
        top: Option<f64>,
        /// Magnification, or `None` for the current value. Zero also means it.
        zoom: Option<f64>,
    },
    /// `/Fit`: fit the whole page.
    Fit,
    /// `/FitH top`: fit the width.
    FitH {
        /// Vertical position of the top edge.
        top: Option<f64>,
    },
    /// `/FitV left`: fit the height.
    FitV {
        /// Horizontal position of the left edge.
        left: Option<f64>,
    },
    /// `/FitR left bottom right top`: fit a rectangle.
    FitR {
        /// Left edge.
        left: f64,
        /// Bottom edge.
        bottom: f64,
        /// Right edge.
        right: f64,
        /// Top edge.
        top: f64,
    },
    /// `/FitB`: fit the bounding box of the page's contents.
    FitB,
    /// `/FitBH top`: fit the bounding box's width.
    FitBH {
        /// Vertical position of the top edge.
        top: Option<f64>,
    },
    /// `/FitBV left`: fit the bounding box's height.
    FitBV {
        /// Horizontal position of the left edge.
        left: Option<f64>,
    },
}

/// Where a link or outline entry goes.
///
/// Three genuinely different things, kept apart: an explicit page and view, a
/// name to be looked up in the document's own tables, and a URI that leaves
/// the document altogether.
///
/// A link that goes to a name is read as that name, and the document says where it is:
///
/// ```
/// # use tinker_pdf_cos::{links, pages, CosDocument, DocumentBuilder, Target};
/// use tinker_pdf_cos::{Action, DestKind, Destination, Resolver};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| {
/// #     page.link(20.0, 20.0, 80.0, 40.0, &Target::Named(b"terms".to_vec()));
/// # });
/// # builder.add_page(200.0, 100.0, |_| {});
/// # builder.add_named_destination(b"terms", 1, DestKind::Fit);
/// # let doc = CosDocument::open(builder.finish())?;
/// # let page = pages::references(&doc)[0];
/// let Some(Action::GoTo(place)) = links(&doc, page)[0].target.clone() else {
///     return Err("it goes nowhere".into());
/// };
/// assert_eq!(place, Destination::Named(b"terms".to_vec()));
///
/// let there = Resolver::new(&doc).resolve_named(b"terms");
/// let Some(Destination::Explicit { page_index, kind, .. }) = there else {
///     return Err("no place of that name".into());
/// };
/// assert_eq!((page_index, kind), (Some(1), DestKind::Fit));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
pub enum Destination {
    /// A page in this document, with a view.
    Explicit {
        /// Zero-based page index, when the page reference could be resolved.
        page_index: Option<u32>,
        /// The page's own reference, kept whether or not it resolved.
        page_ref: Option<ObjRef>,
        /// How to position it.
        kind: DestKind,
    },
    /// A name to look up in `/Names /Dests` or the legacy `/Dests` dictionary.
    Named(Vec<u8>),
    /// A URI. Never a named destination, however much it may look like one.
    Uri(Vec<u8>),
}

/// What an annotation or outline entry does (12.6.4, 12.7.5).
///
/// **Read, and performed by nobody here.** An entry that its action does not have, or that
/// is not what the table of its type has it be, is the default of that table, or `None`
/// where it has none.
///
/// What the links of a page do: those that leave the document, those that turn to a page of
/// it, and of any other the type of its action.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{links, pages, CosDocument, DocumentBuilder, DocumentEditor, Target};
/// use tinker_pdf_cos::{Action, ActionPlace, DestKind, Destination};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| {
/// #     page.link(20.0, 60.0, 80.0, 80.0, &Target::Uri("https://example.org/".into()));
/// #     page.link(20.0, 40.0, 80.0, 60.0, &Target::Page { index: 0, view: DestKind::Fit });
/// #     page.link(20.0, 20.0, 80.0, 40.0, &Target::Page { index: 0, view: DestKind::Fit });
/// # });
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # let third = editor.annotation_object(0, 2).ok_or("no link")?;
/// # editor.set_actions(&ActionPlace::Annotation(third), &[Action::Named(b"Print".to_vec())])?;
/// # let doc = editor.view()?;
/// # let page = pages::references(&doc)[0];
/// let mut said = Vec::new();
/// for link in links(&doc, page) {
///     said.push(match link.target {
///         Some(Action::Uri(uri)) => String::from_utf8(uri)?,
///         Some(Action::GoTo(Destination::Explicit { page_index: Some(page), .. })) => {
///             format!("page {}", page + 1)
///         }
///         Some(other) => String::from_utf8_lossy(other.subtype()).into_owned(),
///         None => "nothing".to_string(),
///     });
/// }
/// assert_eq!(said, ["https://example.org/", "page 1", "Named"]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Action {
    /// `/GoTo`: a destination in this document.
    GoTo(Destination),
    /// `/GoToR`: a destination in another file.
    GoToR {
        /// The target file, as the file specification gave it: the bytes of its
        /// `/F`, or of the first other key it has a name under.
        file: Option<Vec<u8>>,
        /// The destination within that file.
        dest: Option<Destination>,
    },
    /// `/URI`.
    Uri(Vec<u8>),
    /// `/Named`: a viewer command such as `NextPage`.
    Named(Vec<u8>),
    /// `/Launch`: **reported, never executed.** Running a program because a
    /// document asked is not a service this engine provides.
    Launch {
        /// The file the document wanted opened.
        file: Option<Vec<u8>>,
    },
    /// `/GoToE`: a destination in a file that is embedded in this one, or in one that this
    /// is embedded in, or in another file altogether (12.6.4.4).
    GoToE {
        /// The file that the way there begins in, or `None` for this one.
        file: Option<NamedFile>,
        /// The destination within the file it leads to.
        dest: Option<Destination>,
        /// Whether that opens in a window of its own; `None` leaves it to the host.
        new_window: Option<bool>,
        /// The way, from file to file; the first is the last where there is no step.
        path: Vec<EmbeddedStep>,
    },
    /// `/GoToDp`: a part of this document (ISO 32000-2, 12.6.4.5).
    GoToDp {
        /// Its document part dictionary.
        part: Option<ObjRef>,
    },
    /// `/Thread`: a bead of an article (12.6.4.6).
    Thread {
        /// The file that has the article, or `None` for this one.
        file: Option<NamedFile>,
        /// The article.
        thread: Option<ThreadTarget>,
        /// The bead of it, or `None` for its first.
        bead: Option<BeadTarget>,
    },
    /// `/Sound`: a sound is played (12.6.4.8).
    Sound {
        /// The sound object (13.3).
        sound: Option<ObjRef>,
        /// How loud, from -1 to 1.
        volume: f64,
        /// Whether nothing else is done until it is over, which counts only for one that is
        /// not said to repeat or not to.
        synchronous: bool,
        /// Whether it goes on until it is stopped.
        repeat: bool,
        /// Whether what is playing goes on beside it, and is not stopped for it.
        mix: bool,
    },
    /// `/Movie`: a movie is played, or one that is playing is stopped (12.6.4.9).
    Movie(MovieAction),
    /// `/Hide`: annotations are hidden, or shown again (12.6.4.10).
    Hide {
        /// The annotations, or the fields whose widgets they are.
        targets: Vec<ActionTarget>,
        /// Whether they are hidden.
        hide: bool,
    },
    /// `/SetOCGState`: layers are shown and hidden (12.6.4.12).
    SetOcgState {
        /// What becomes of which, one after the other: a group may be there more than once.
        changes: Vec<LayerChange>,
        /// Whether one that is shown hides the others of a group of which one is shown at a
        /// time.
        preserve_radio: bool,
    },
    /// `/Rendition`: media are played (12.6.4.13).
    Rendition(RenditionAction),
    /// `/Trans`: what the actions before it changed comes to the screen by a transition
    /// (12.6.4.14).
    Trans(PageTransition),
    /// `/GoTo3DView`: an artwork is seen in another view (12.6.4.15).
    GoTo3dView {
        /// The 3D annotation.
        annotation: Option<ObjRef>,
        /// The view.
        view: Option<ArtworkView>,
    },
    /// `/JavaScript`: a script (12.6.4.16), empty where none can be read.
    JavaScript(Script),
    /// `/SubmitForm`: the data of the form are sent (12.7.5.2).
    SubmitForm(SubmitForm),
    /// `/ResetForm`: fields take their defaults (12.7.5.3).
    ResetForm(FieldSelection),
    /// `/ImportData`: fields take the values that a file of forms data has (12.7.5.4).
    ImportData {
        /// The file.
        file: Option<NamedFile>,
    },
    /// `/RichMediaExecute`: a command to a rich media annotation (ISO 32000-2, 12.6.4.18).
    RichMediaExecute {
        /// The annotation.
        annotation: Option<ObjRef>,
        /// Which instance of its media is told, or `None` for the active one.
        instance: Option<ObjRef>,
        /// The command.
        command: String,
        /// What it is given.
        arguments: Vec<CommandArgument>,
    },
    /// Any other action type, preserved rather than discarded so a caller can
    /// decide what to do with it; and one of those above that cannot be performed as it
    /// says, or that there was no room to read ([`WarningKind::ActionsTruncated`]).
    Other {
        /// The action's `/S` subtype.
        subtype: Vec<u8>,
    },
}

/// Reads destinations and actions in the context of one document.
pub struct Resolver<'d> {
    doc: &'d CosDocument,
    pages: Arc<PageIndex>,
    xyz: Name,
    fit: Name,
    fit_h: Name,
    fit_v: Name,
    fit_r: Name,
    fit_b: Name,
    fit_bh: Name,
    fit_bv: Name,
    d: Name,
    s: Name,
    a: Name,
    dest: Name,
    uri: Name,
    n: Name,
    f: Name,
    go_to: Name,
    go_to_r: Name,
    uri_action: Name,
    named_action: Name,
    launch: Name,
    names: Name,
    dests: Name,
    entries: OnceLock<BTreeMap<Vec<u8>, Object>>,
    /// What is left of the bytes that the answers may come to, and nothing once one was more.
    room: Mutex<Option<usize>>,
    /// Whether something was left out, for that or for how often it is followed.
    is_cut: AtomicBool,
    scripts: Mutex<(ScriptBudget, ScriptStreams)>,
}

impl<'d> Resolver<'d> {
    /// Builds a resolver, interning the names it needs once.
    #[must_use]
    pub fn new(doc: &'d CosDocument) -> Resolver<'d> {
        Resolver::within(doc, doc.limits().model.max_action_bytes)
    }

    /// One whose answers copy `room` bytes of the document at most.
    fn within(doc: &'d CosDocument, room: usize) -> Resolver<'d> {
        let i = |b: &[u8]| doc.intern(b);
        Resolver {
            pages: crate::pages::index_or_walked(doc),
            xyz: i(b"XYZ"),
            fit: i(b"Fit"),
            fit_h: i(b"FitH"),
            fit_v: i(b"FitV"),
            fit_r: i(b"FitR"),
            fit_b: i(b"FitB"),
            fit_bh: i(b"FitBH"),
            fit_bv: i(b"FitBV"),
            d: i(b"D"),
            s: i(b"S"),
            a: i(b"A"),
            dest: i(b"Dest"),
            uri: i(b"URI"),
            n: i(b"N"),
            f: i(b"F"),
            go_to: i(b"GoTo"),
            go_to_r: i(b"GoToR"),
            uri_action: i(b"URI"),
            named_action: i(b"Named"),
            launch: i(b"Launch"),
            names: i(b"Names"),
            dests: i(b"Dests"),
            entries: OnceLock::new(),
            room: Mutex::new(Some(room)),
            is_cut: AtomicBool::new(false),
            scripts: Mutex::new((ScriptBudget::of(doc), ScriptStreams::default())),
            doc,
        }
    }

    /// Takes `bytes` of what the answers may come to: `false` where they are not left, and
    /// from then on, which is told once.
    fn takes(&self, bytes: usize) -> bool {
        let mut room = self.room.lock_safe();
        *room = room.and_then(|left| left.checked_sub(bytes));
        let is_let = room.is_some();
        drop(room);
        if !is_let {
            self.cut();
        }
        is_let
    }

    /// Leaves something out, and says so.
    fn cut(&self) {
        self.is_cut.store(true, Ordering::Relaxed);
        self.doc.warn_once(None, WarningKind::ActionsTruncated);
    }

    /// Whether what it has read so far is not all that there is of it
    /// ([`WarningKind::ActionsTruncated`]).
    ///
    /// Plumbing, for a report that has to say so of itself.
    #[doc(hidden)]
    #[must_use]
    pub fn is_cut(&self) -> bool {
        self.is_cut.load(Ordering::Relaxed)
    }

    /// Whether there was no room for something.
    fn is_full(&self) -> bool {
        self.room.lock_safe().is_none()
    }

    /// A copy of the bytes of a string or a name, where there is room for them.
    fn copy(&self, bytes: &[u8]) -> Option<Vec<u8>> {
        self.takes(bytes.len()).then(|| bytes.to_vec())
    }

    /// The pages this resolver indexed, for callers that want them anyway.
    #[must_use]
    pub fn pages(&self) -> &[Page] {
        self.pages.pages()
    }

    fn kind_of(&self, name: Name, values: &[Object]) -> Option<DestKind> {
        // One that is null, or not there, is none; a number may be an object of its
        // own (7.3.10).
        let at = |i: usize| self.doc.resolve(values.get(i)?).as_number();

        if name == self.xyz {
            // 12.3.2.2: a zoom of 0 means "unchanged", exactly as null does.
            let zoom = at(4).filter(|z| *z != 0.0);
            Some(DestKind::Xyz {
                left: at(2),
                top: at(3),
                zoom,
            })
        } else if name == self.fit {
            Some(DestKind::Fit)
        } else if name == self.fit_h {
            Some(DestKind::FitH { top: at(2) })
        } else if name == self.fit_v {
            Some(DestKind::FitV { left: at(2) })
        } else if name == self.fit_r {
            Some(DestKind::FitR {
                left: at(2)?,
                bottom: at(3)?,
                right: at(4)?,
                top: at(5)?,
            })
        } else if name == self.fit_b {
            Some(DestKind::FitB)
        } else if name == self.fit_bh {
            Some(DestKind::FitBH { top: at(2) })
        } else if name == self.fit_bv {
            Some(DestKind::FitBV { left: at(2) })
        } else {
            // An unknown kind still names a page, and fitting it is a better
            // answer than refusing to navigate.
            Some(DestKind::Fit)
        }
    }

    /// Reads a `/Dest` value: an array, a name, or a string naming one.
    #[must_use]
    pub fn destination(&self, value: &Object) -> Option<Destination> {
        let resolved = self.doc.resolve(value);
        match resolved.as_ref() {
            Object::Array(values) => {
                let target = values.first()?;
                let page_ref = target.as_objref();
                let position = page_ref.and_then(|r| self.pages.position(r));
                // A page of another document is told by its number (12.3.2.2), which
                // may be an object of its own as any value may.
                let number = match position {
                    Some(_) => None,
                    None => integer(self.doc, target),
                };
                let (page_ref, page_index) = match number {
                    Some(number) => (None, u32::try_from(number).ok()),
                    None => (page_ref, position),
                };
                let kind_name = values
                    .get(1)
                    .and_then(|kind| self.doc.resolve(kind).as_name())
                    .unwrap_or(self.fit);
                Some(Destination::Explicit {
                    page_index,
                    page_ref,
                    kind: self.kind_of(kind_name, values)?,
                })
            }
            // 12.3.2.3: a name or a byte string names an entry in the
            // document's destination tables. It is NOT a URI.
            Object::Name(n) => {
                let name = self.doc.name_bytes(*n)?;
                self.copy(&name).map(Destination::Named)
            }
            Object::String(s) => self.copy(&s.bytes).map(Destination::Named),
            _ => None,
        }
    }

    /// Follows a named destination to the explicit one it stands for.
    ///
    /// Both spellings are consulted: the `/Names /Dests` name tree of 12.3.2.3
    /// and the older `/Dests` dictionary in the catalog. The tree is searched by its
    /// nodes' `/Limits`, and where those lead to nothing it is read whole, once for
    /// all the names a resolver is asked: a producer that wrote limits its own entries
    /// are not within still wrote the entry.
    #[must_use]
    pub fn resolve_named(&self, name: &[u8]) -> Option<Destination> {
        let catalog = self.doc.catalog()?;

        // The name tree first: it is where PDF 1.2 and later put them. Neither
        // `/Names` nor the tree's root needs to be an object of its own.
        let names = self.doc.resolve_key(&catalog, self.names);
        if let Some(tree) = names.as_dict().and_then(|d| d.get(self.dests)) {
            let found = crate::trees::name_tree_lookup_of(self.doc, tree, name);
            let found = found.as_ref().or_else(|| self.entries(tree).get(name));
            if let Some(found) = found {
                return self.entry(found);
            }
        }

        // Then the legacy dictionary, whose keys are names rather than strings.
        let legacy = self.doc.resolve_key(&catalog, self.dests);
        let key = self.doc.intern(name);
        let entry = legacy.as_dict()?.get(key)?.clone();
        self.entry(&entry)
    }

    /// The entries of `tree`, the name tree of the destinations, by their names: of two
    /// under one name the first, which is the one a search finds.
    fn entries(&self, tree: &Object) -> &BTreeMap<Vec<u8>, Object> {
        self.entries.get_or_init(|| {
            let mut out = BTreeMap::new();
            for (name, entry) in crate::trees::name_tree_of(self.doc, tree) {
                out.entry(name).or_insert(entry);
            }
            out
        })
    }

    /// The entry of every named destination, by its name: the one
    /// [`Resolver::resolve_named`] follows for it. [`Resolver::entry`] says where an
    /// entry goes.
    #[must_use]
    pub fn named(&self) -> BTreeMap<Vec<u8>, Object> {
        let Some(catalog) = self.doc.catalog() else {
            return BTreeMap::new();
        };
        let names = self.doc.resolve_key(&catalog, self.names);
        let tree = names.as_dict().and_then(|dict| dict.get(self.dests));
        let mut out = tree
            .map(|tree| self.entries(tree).clone())
            .unwrap_or_default();
        let legacy = self.doc.resolve_key(&catalog, self.dests);
        for (key, entry) in legacy.as_dict().into_iter().flat_map(Dict::iter) {
            if let Some(name) = self.doc.name_bytes(*key) {
                out.entry(name.to_vec()).or_insert_with(|| entry.clone());
            }
        }
        out
    }

    /// Where the entry `entry` of a named destination goes, which is either the
    /// array itself or a dictionary with the array under `/D` (12.3.2.3).
    #[must_use]
    pub fn entry(&self, entry: &Object) -> Option<Destination> {
        let resolved = self.doc.resolve(entry);
        if let Some(dict) = resolved.as_dict() {
            let inner = dict.get(self.d)?.clone();
            return self.destination(&inner);
        }
        self.destination(&resolved)
    }

    /// Reads an action dictionary (12.6.2), without what follows the action
    /// ([`Resolver::chain`]).
    ///
    /// What the actions and the names that one resolver reads copy out of the document is
    /// bounded by [`crate::limits::MAX_ACTION_BYTES`]: any number of annotations may name one
    /// action. Past it an action is [`Action::Other`], and
    /// [`WarningKind::ActionsTruncated`] says so.
    #[must_use]
    pub fn action(&self, dict: &Dict) -> Option<Action> {
        let subtype = self.doc.resolve_key(dict, self.s).as_name()?;
        let action = match self.is_full() {
            true => None,
            false => self.action_of(subtype, dict),
        };
        match self.is_full() {
            true => Some(self.other(subtype)),
            false => action,
        }
    }

    /// An action of which nothing is said but its type.
    fn other(&self, subtype: Name) -> Action {
        let subtype = self.doc.name_bytes(subtype);
        Action::Other {
            subtype: subtype.map_or(Vec::new(), |bytes| bytes.to_vec()),
        }
    }

    fn action_of(&self, subtype: Name, dict: &Dict) -> Option<Action> {
        if subtype == self.go_to {
            let value = dict.get(self.d)?.clone();
            Some(Action::GoTo(self.destination(&value)?))
        } else if subtype == self.go_to_r {
            Some(Action::GoToR {
                file: self.file_spec(dict),
                dest: dict.get(self.d).and_then(|v| self.destination(v)),
            })
        } else if subtype == self.uri_action {
            // 12.6.4.7: the URI is a byte string, and it stays one.
            let value = self.doc.resolve_key(dict, self.uri);
            let uri = value.as_string().and_then(|uri| self.copy(&uri.bytes));
            Some(Action::Uri(uri.unwrap_or_default()))
        } else if subtype == self.named_action {
            let named = self.doc.resolve_key(dict, self.n).as_name();
            let named = named.and_then(|named| self.doc.name_bytes(named));
            let named = named.and_then(|named| self.copy(&named));
            Some(Action::Named(named.unwrap_or_default()))
        } else if subtype == self.launch {
            Some(Action::Launch {
                file: self.file_spec(dict),
            })
        } else {
            let name = self.doc.name_bytes(subtype);
            let typed = name.and_then(|name| self.typed(&name, dict));
            Some(typed.unwrap_or_else(|| self.other(subtype)))
        }
    }

    /// 7.11.3: a file specification is a string, or a dictionary with the string under
    /// `/F` or, where it has none there, under the first of the other keys a name is
    /// under ([`FILE_KEYS`]).
    fn file_spec(&self, dict: &Dict) -> Option<Vec<u8>> {
        let of = |dict: &Dict, key: Name| {
            behind(self.doc, dict.get(key)?, |value| {
                self.copy(&value.as_string()?.bytes)
            })
        };
        of(dict, self.f).or_else(|| {
            behind(self.doc, dict.get(self.f)?, |value| {
                let inner = value.as_dict()?;
                let others = FILE_KEYS.iter().map(|key| self.doc.intern(key));
                std::iter::once(self.f)
                    .chain(others)
                    .find_map(|key| of(inner, key))
            })
        })
    }

    /// The name in Unicode (`/UF`, 7.11.3) of the file that the action of `annotation`
    /// is about, for whoever shows it as text: its `/F` may only stand in for that.
    /// `None` where the specification has none, or is read by a file system of its own
    /// (`/FS`).
    #[doc(hidden)]
    #[must_use]
    pub fn file_in_unicode(&self, annotation: &Dict) -> Option<Vec<u8>> {
        behind(self.doc, annotation.get(self.a)?, |action| {
            behind(self.doc, action.as_dict()?.get(self.f)?, |value| {
                let dict = value.as_dict()?;
                if dict.contains_key(self.doc.intern(b"FS")) {
                    return None;
                }
                behind(self.doc, dict.get(self.doc.intern(b"UF"))?, |name| {
                    self.copy(&name.as_string()?.bytes)
                })
            })
        })
    }

    /// What a link annotation does (12.5.6.5): goes where its `/Dest` says, or
    /// what its `/A` is.
    ///
    /// The two are alternatives, and a file that carries both is malformed.
    /// `/Dest` wins, because a destination cannot launch anything and an action
    /// can.
    #[must_use]
    pub fn link_target(&self, annotation: &Dict) -> Option<Action> {
        annotation
            .get(self.dest)
            .and_then(|value| self.destination(value))
            .map(Action::GoTo)
            .or_else(|| {
                // 12.5.3: /A holds the action dictionary itself, not the
                // annotation that carries it.
                let action = self.doc.resolve_key(annotation, self.a);
                self.action(action.as_dict()?)
            })
    }

    /// The destination of an entry that may carry either `/Dest` or `/A`
    /// (12.3.3 for outlines, 12.5.6.5 for links).
    ///
    /// `/Dest` wins where both exist, which is what viewers do.
    #[must_use]
    pub fn entry_target(&self, dict: &Dict) -> Option<Destination> {
        if let Some(value) = dict.get(self.dest) {
            return self.destination(value);
        }

        let action = self.doc.resolve_key(dict, self.a);
        let action_dict = action.as_dict()?;
        match self.action(action_dict)? {
            Action::GoTo(d) => Some(d),
            // A URI action is a URI destination — never rewritten into a name.
            Action::Uri(u) => Some(Destination::Uri(u)),
            _ => None,
        }
    }
}

/// One link annotation on a page (12.5.6.5).
///
/// The link that is under a point of the page, the last that has it:
///
/// ```
/// # use tinker_pdf_cos::{links, pages, Action, CosDocument, DocumentBuilder, Link, Target};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| {
/// #     page.link(20.0, 20.0, 80.0, 40.0, &Target::Uri("https://example.org/".into()));
/// # });
/// # let doc = CosDocument::open(builder.finish())?;
/// # let page = pages::references(&doc)[0];
/// let all: Vec<Link> = links(&doc, page);
/// let under = |x: f64, y: f64| {
///     all.iter().rfind(|link| {
///         let rect = link.rect;
///         (rect.x0..=rect.x1).contains(&x) && (rect.y0..=rect.y1).contains(&y)
///     })
/// };
/// let link: &Link = under(50.0, 30.0).ok_or("no link there")?;
/// assert_eq!(link.target, Some(Action::Uri(b"https://example.org/".to_vec())));
/// assert!(under(50.0, 60.0).is_none());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    /// The annotation object, when `/Annots` named it indirectly.
    pub reference: Option<ObjRef>,
    /// `/Rect`, with its corners ordered.
    pub rect: Rect,
    /// Where the link goes.
    ///
    /// `None` for a `/Link` that carries neither `/Dest` nor a usable `/A`,
    /// which is legal, useless, and worth reporting rather than hiding, and for
    /// one that goes by a name there is no room left for ([`Resolver::action`]).
    pub target: Option<Action>,
}

/// The link annotations of a page, in `/Annots` order, each with where it goes
/// ([`Resolver::link_target`]).
///
/// Only `/Subtype /Link` is returned. Every other annotation subtype belongs
/// to the annotation model in [`crate::edit`], and reaching for them from here
/// is how one gets written twice.
#[must_use]
pub fn links(doc: &CosDocument, page: ObjRef) -> Vec<Link> {
    links_within(doc, page, doc.limits().model.max_action_bytes)
}

/// [`links`], what is copied of where they go coming to `room` bytes at most.
fn links_within(doc: &CosDocument, page: ObjRef, room: usize) -> Vec<Link> {
    let mut resolver = None;
    let mut out = Vec::new();
    each_link(doc, page, &mut |reference, annotation, rect| {
        let resolver = resolver.get_or_insert_with(|| Resolver::within(doc, room));
        out.push(Link {
            reference,
            rect,
            target: resolver.link_target(annotation),
        });
    });
    out
}

/// Calls `each` with every link annotation that [`links`] lists of a page, in its
/// order: the annotation's reference, where `/Annots` names it by one, its
/// dictionary, and its `/Rect` with the corners ordered.
pub fn each_link(
    doc: &CosDocument,
    page: ObjRef,
    each: &mut dyn FnMut(Option<ObjRef>, &Dict, Rect),
) {
    let Ok(object) = doc.get(page) else {
        return;
    };
    let Some(dict) = object.as_dict() else {
        return;
    };
    let annots = doc.resolve_key(dict, doc.intern(b"Annots"));
    let Some(items) = annots.as_array() else {
        return;
    };

    let subtype_key = doc.intern(b"Subtype");
    let link_name = doc.intern(b"Link");
    let rect_key = doc.intern(b"Rect");
    for item in items.iter().take(crate::limits::MAX_ARRAY_LEN) {
        let resolved = doc.resolve(item);
        let Some(annot) = resolved.as_dict() else {
            continue;
        };
        if doc.resolve_key(annot, subtype_key).as_name() != Some(link_name) {
            continue;
        }
        // 12.5.2 requires /Rect; without one there is nothing to click.
        if let Some(rect) = Rect::read(doc, annot, rect_key) {
            each(doc.object_named(item), annot, rect);
        }
    }
}

/// What the link annotation `annotation`, whose `/Rect` is `rect`, is live over
/// (12.5.6.5), each a quadrilateral's four corners in default user space: its
/// `/QuadPoints`, where it has a whole number of quadrilaterals, `most` at most,
/// of finite numbers inside `rect`, and `rect` otherwise, which is what a reader
/// uses when `/QuadPoints` is absent or has a corner outside it.
#[must_use]
pub fn link_areas<R: Resolve + ?Sized>(
    view: &R,
    annotation: &Dict,
    rect: Rect,
    most: usize,
) -> Vec<[(f64, f64); 4]> {
    let inside = |(x, y): (f64, f64)| {
        let across = rect.x0 <= x && x <= rect.x1;
        x.is_finite() && y.is_finite() && across && rect.y0 <= y && y <= rect.y1
    };
    let number = |value: &Object| behind(view, value, Object::as_number);
    let read = |quads: &Object| -> Option<Vec<(f64, f64)>> {
        let points = quads.as_array().filter(|values| {
            !values.is_empty() && values.len() % 8 == 0 && values.len() / 8 <= most
        })?;
        let corners = points.chunks_exact(2).map(|corner| match corner {
            [x, y] => Some((number(x)?, number(y)?)).filter(|corner| inside(*corner)),
            _ => None,
        });
        corners.collect()
    };
    let quads = annotation.get(view.intern(b"QuadPoints"));
    let corners = quads.and_then(|quads| behind(view, quads, read));
    match corners {
        Some(corners) => corners
            .chunks_exact(4)
            .filter_map(|quad| <[(f64, f64); 4]>::try_from(quad).ok())
            .collect(),
        None => vec![[
            (rect.x0, rect.y0),
            (rect.x1, rect.y0),
            (rect.x1, rect.y1),
            (rect.x0, rect.y1),
        ]],
    }
}

/// How many quadrilaterals the `/QuadPoints` of `annotation` states, whether or not a
/// reader can use them ([`link_areas`]).
#[must_use]
pub fn areas_stated<R: Resolve + ?Sized>(view: &R, annotation: &Dict) -> usize {
    let quads = annotation.get(view.intern(b"QuadPoints"));
    let stated = |quads: &Object| {
        quads
            .as_array()
            .map_or(0, |points| points.len().div_ceil(8))
    };
    quads.map_or(0, |quads| behind(view, quads, stated))
}

// ---------------------------------------------------------------------------
// The writing side (gap 31, milestone 5).
//
// Everything below turns a value into the bytes 12.3.2.2 and 12.6.4.7 spell,
// and it lives here rather than in `build.rs` because the *reading* side of
// each of these entries is the code above it. A destination array written in
// one file and parsed in another is how the two halves drift apart; keeping
// them in one file is what makes `kind_of` and [`destination_array`] readable
// against each other.
// ---------------------------------------------------------------------------

impl DestKind {
    /// Whether this view can be written to a file.
    ///
    /// Refused rather than repaired, which is [`crate::build::DocumentBuilder`]'s
    /// posture everywhere else: a `NaN` coordinate would reach the file as the
    /// token `NaN`, which is not a PDF number at all, and a `/FitR` whose
    /// rectangle encloses nothing asks a viewer for infinite magnification.
    ///
    /// A **negative** zoom is refused for the same reason and a zoom of zero
    /// is not: 12.3.2.2 gives zero a meaning — "leave the magnification
    /// unchanged", exactly what `null` means — and gives a negative number
    /// none.
    #[must_use]
    pub fn is_writable(&self) -> bool {
        let finite = |v: Option<f64>| v.is_none_or(|v| v.is_finite());
        match self {
            DestKind::Fit | DestKind::FitB => true,
            DestKind::Xyz { left, top, zoom } => {
                finite(*left) && finite(*top) && zoom.is_none_or(|z| z.is_finite() && z >= 0.0)
            }
            DestKind::FitH { top } | DestKind::FitBH { top } => finite(*top),
            DestKind::FitV { left } | DestKind::FitBV { left } => finite(*left),
            DestKind::FitR {
                left,
                bottom,
                right,
                top,
            } => {
                [*left, *bottom, *right, *top].iter().all(|v| v.is_finite())
                    && right > left
                    && top > bottom
            }
        }
    }
}

/// One optional coordinate of a destination, as Table 151 spells it.
///
/// `null` and not an omission: 12.3.2.2 positions each parameter by its index
/// in the array, so a `/XYZ` that left out its `left` would make the file's
/// `top` this reader's `left`.
fn coordinate(value: Option<f64>) -> Object {
    value.map_or(Object::Null, Object::Real)
}

/// The `/Dest` array for a page and a view (12.3.2.2, Table 151).
///
/// The page is an **indirect reference**, never the page number 12.3.2.2 also
/// permits: a number is only correct while nothing renumbers the pages, and
/// this crate's own editor does.
pub(crate) fn destination_array(names: &NameTable, page: ObjRef, view: &DestKind) -> Object {
    let mut out = vec![Object::Ref(page)];
    match view {
        DestKind::Xyz { left, top, zoom } => {
            out.push(Object::Name(names.intern(b"XYZ")));
            out.push(coordinate(*left));
            out.push(coordinate(*top));
            // 12.3.2.2: "a zoom value of 0 has the same meaning as a null
            // value". Two spellings of one value is a distinction with no
            // consequence, so the caller's zero is written as the null, and
            // the round trip through `kind_of` — which filters zero back out
            // — is an equality rather than an equivalence.
            out.push(coordinate(zoom.filter(|z| *z != 0.0)));
        }
        DestKind::Fit => out.push(Object::Name(names.intern(b"Fit"))),
        DestKind::FitH { top } => {
            out.push(Object::Name(names.intern(b"FitH")));
            out.push(coordinate(*top));
        }
        DestKind::FitV { left } => {
            out.push(Object::Name(names.intern(b"FitV")));
            out.push(coordinate(*left));
        }
        DestKind::FitR {
            left,
            bottom,
            right,
            top,
        } => {
            out.push(Object::Name(names.intern(b"FitR")));
            out.push(Object::Real(*left));
            out.push(Object::Real(*bottom));
            out.push(Object::Real(*right));
            out.push(Object::Real(*top));
        }
        DestKind::FitB => out.push(Object::Name(names.intern(b"FitB"))),
        DestKind::FitBH { top } => {
            out.push(Object::Name(names.intern(b"FitBH")));
            out.push(coordinate(*top));
        }
        DestKind::FitBV { left } => {
            out.push(Object::Name(names.intern(b"FitBV")));
            out.push(coordinate(*left));
        }
    }
    Object::Array(out)
}

/// The URI that `iri` stands for: the string of a `/URI` action, which
/// 12.6.4.7 makes 7-bit ASCII.
///
/// RFC 3987 3.1 is the mapping. A character outside ASCII is the octets of its
/// UTF-8, each written as `%` and two hexadecimal digits, in a host as in a
/// path or a query and without normalising the text first. A printable ASCII
/// character that no URI has (RFC 3986 2) — a space, `"`, `<`, `>`, `\`, `^`,
/// `` ` ``, `{`, `|` or `}` — is written the same way, as 3.1 allows. The rest
/// stays as it is, `%` among it, so a URI is its own, and mapping one twice is
/// mapping it once. Spaces around it are no part of it (RFC 3986 appendix C).
///
/// `None` where nothing is left, since `/URI ()` is an action that goes
/// nowhere, and for a character no IRI has (RFC 3987 2.2): a control
/// character, a noncharacter, or one of the few others its `ucschar` and
/// `iprivate` leave out, U+FFFD among them.
///
/// Public because a caller that builds a [`crate::build::Target::Uri`] has to
/// be able to ask **before** it builds one: `PageBuilder::link` refuses an
/// unwritable target by returning false, and a caller that could not tell that
/// apart from "the rectangle was degenerate" would report the wrong thing.
#[must_use]
pub fn uri_of(iri: &str) -> Option<String> {
    let iri = iri.trim_matches(' ');
    if iri.is_empty() {
        return None;
    }
    let mut uri = String::with_capacity(iri.len());
    for ch in iri.chars() {
        let stays = match ch {
            ' ' | '"' | '<' | '>' | '\\' | '^' | '`' | '{' | '|' | '}' => false,
            '!'..='~' => true,
            _ if is_iri_character(ch) => false,
            _ => return None,
        };
        if stays {
            uri.push(ch);
        } else {
            for octet in ch.encode_utf8(&mut [0; 4]).bytes() {
                uri.push_str(&format!("%{octet:02X}"));
            }
        }
    }
    Some(uri)
}

/// Whether an IRI can have `ch`, which is not ASCII, somewhere in it: RFC 3987
/// 2.2's `ucschar` and `iprivate`.
fn is_iri_character(ch: char) -> bool {
    match u32::from(ch) {
        0xA0..=0xFDCF | 0xFDF0..=0xFFEF => true,
        0xE_0000..=0xE_0FFF => false,
        // Every other plane but its last two code points.
        at => at >= 0x1_0000 && at & 0xFFFF < 0xFFFE,
    }
}

/// The `/A` dictionary for a URI action (12.6.4.7) that opens `iri`, or `None`
/// where [`uri_of`] gives it no URI.
pub(crate) fn uri_action(names: &NameTable, iri: &str) -> Option<Dict> {
    let uri = uri_of(iri)?;
    let mut dict = Dict::new();
    dict.insert(Name::TYPE, Object::Name(names.intern(b"Action")));
    dict.insert(names.intern(b"S"), Object::Name(names.intern(b"URI")));
    dict.insert(
        names.intern(b"URI"),
        Object::String(PdfString::literal(uri.into_bytes())),
    );
    Some(dict)
}

/// `/Border [0 0 0]` — a link a viewer does not draw a box around.
///
/// 12.5.2 Table 164 defaults `/Border` to `[0 0 1]`, a one-unit border on
/// every link that omits it. That default is a viewer artefact rather than
/// content: a cross-reference inside a paragraph is styled by the document,
/// and a rectangle drawn around it by the reader is not something any producer
/// asked for. Written explicitly, because the absence is the box.
pub(crate) fn no_border() -> Object {
    Object::Array(vec![Object::Int(0), Object::Int(0), Object::Int(0)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_three_kinds_are_distinct_types() {
        // The regression this file exists for: a URI must never be
        // representable as a named destination by accident.
        let uri = Destination::Uri(b"https://example.invalid/x".to_vec());
        let named = Destination::Named(b"https://example.invalid/x".to_vec());
        assert_ne!(uri, named);
    }
}

#[cfg(test)]
mod link_tests {
    use super::*;
    use crate::appearance::tests::{form_doc, parsed};

    /// 7.3.10: what a destination says of the view may be objects of their own.
    #[test]
    fn a_destination_is_read_wherever_its_view_is_said() {
        let doc = form_doc("", &["/FitR", "140"]);
        let resolver = Resolver::new(&doc);
        for (view, expected) in [
            (
                "4 0 R 0 5 0 R 90 200",
                DestKind::FitR {
                    left: 0.0,
                    bottom: 140.0,
                    right: 90.0,
                    top: 200.0,
                },
            ),
            (
                "/XYZ 5 0 R null 9 0 R",
                DestKind::Xyz {
                    left: Some(140.0),
                    top: None,
                    zoom: None,
                },
            ),
            ("/FitBV 5 0 R", DestKind::FitBV { left: Some(140.0) }),
            ("9 0 R", DestKind::Fit),
        ] {
            let dict = parsed(&doc, &format!("<< /D [3 0 R {view}] >>"));
            let value = dict.get(doc.intern(b"D")).expect("a destination");
            let page = ObjRef::new(3, 0);
            let read = Destination::Explicit {
                page_index: Some(0),
                page_ref: Some(page),
                kind: expected,
            };
            assert_eq!(resolver.destination(value), Some(read), "{view}");
        }
    }

    /// 7.11.3: the file an action is about is named by a string or by any key of a
    /// dictionary that a name may be under, and what shows it as text has the name in
    /// Unicode, where the entries are not for another file system to read.
    #[test]
    fn the_file_of_an_action_is_named_by_any_key_there_is() {
        let doc = form_doc("", &["(own.pdf)", "<< /UF 4 0 R >>"]);
        let resolver = Resolver::new(&doc);
        for (specification, name, unicode) in [
            ("(a.pdf)", Some("a.pdf"), None),
            ("4 0 R", Some("own.pdf"), None),
            ("<< /F (a.pdf) >>", Some("a.pdf"), None),
            ("<< /F (a.pdf) /UF (b.pdf) >>", Some("a.pdf"), Some("b.pdf")),
            ("5 0 R", Some("own.pdf"), Some("own.pdf")),
            ("<< /Unix (c.pdf) /F 9 >>", Some("c.pdf"), None),
            ("<< /FS /URL /F (d) /UF (e) >>", Some("d"), None),
            ("<< /Desc (none) >>", None, None),
            ("9", None, None),
        ] {
            let link = parsed(
                &doc,
                &format!("<< /A << /S /GoToR /F {specification} >> >>"),
            );
            let bytes = |name: Option<&str>| name.map(|name| name.as_bytes().to_vec());
            let read = Action::GoToR {
                file: bytes(name),
                dest: None,
            };
            assert_eq!(resolver.link_target(&link), Some(read), "{specification}");
            let shown = resolver.file_in_unicode(&link);
            assert_eq!(shown, bytes(unicode), "{specification}");
        }
    }

    fn document() -> CosDocument {
        let bytes: &[u8] = b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R /Names << /Dests 8 0 R >> >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200]\n\
   /Annots [5 0 R 6 0 R 7 0 R 9 0 R 10 0 R] >>\nendobj\n\
4 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] >>\nendobj\n\
5 0 obj\n<< /Type /Annot /Subtype /Link /Rect [10 20 90 40]\n\
   /Dest [4 0 R /Fit] >>\nendobj\n\
6 0 obj\n<< /Type /Annot /Subtype /Link /Rect [10 60 90 80]\n\
   /A << /S /URI /URI (https://example.invalid/) >> >>\nendobj\n\
7 0 obj\n<< /Type /Annot /Subtype /Square /Rect [0 0 10 10] >>\nendobj\n\
8 0 obj\n<< /Names [(chapter) [4 0 R /Fit]] >>\nendobj\n\
9 0 obj\n<< /Type /Annot /Subtype /Link /Rect [10 100 90 120] >>\nendobj\n\
10 0 obj\n<< /Type /Annot /Subtype 11 0 R /Rect [10 12 0 R 90 160]\n\
   /Dest [4 0 R /Fit] >>\nendobj\n\
11 0 obj\n/Link\nendobj\n\
12 0 obj\n140\nendobj\n\
trailer\n<< /Size 13 /Root 1 0 R >>\n%%EOF\n";
        CosDocument::open(bytes).expect("it opens")
    }

    #[test]
    fn only_link_annotations_are_returned() {
        let doc = document();
        let found = links(&doc, ObjRef::new(3, 0));
        assert_eq!(found.len(), 4, "the /Square is not a link");
        assert_eq!(found[0].rect.x0, 10.0);
        assert_eq!(found[0].rect.y1, 40.0);
    }

    /// 7.3.10: a link's `/Subtype` and the corners of its `/Rect` may be objects of their
    /// own.
    #[test]
    fn a_link_says_what_it_is_by_objects_of_their_own() {
        let doc = document();
        let link = &links(&doc, ObjRef::new(3, 0))[3];
        assert_eq!(link.reference, Some(ObjRef::new(10, 0)));
        let Rect { x0, y0, x1, y1 } = link.rect;
        assert_eq!([x0, y0, x1, y1], [10.0, 140.0, 90.0, 160.0]);
        assert!(matches!(
            link.target,
            Some(Action::GoTo(Destination::Explicit { .. }))
        ));
    }

    /// Ruling 6: an explicit destination stays explicit, and a URI is never
    /// mistaken for one.
    #[test]
    fn a_destination_and_a_uri_stay_distinct() {
        let doc = document();
        let found = links(&doc, ObjRef::new(3, 0));

        match &found[0].target {
            Some(Action::GoTo(Destination::Explicit { page_index, .. })) => {
                assert_eq!(*page_index, Some(1), "it points at the second page");
            }
            other => panic!("expected an explicit destination, got {other:?}"),
        }

        match &found[1].target {
            Some(Action::Uri(uri)) => {
                assert_eq!(uri.as_slice(), b"https://example.invalid/");
            }
            other => panic!("expected a URI action, got {other:?}"),
        }
    }

    /// A link with neither `/Dest` nor `/A` is legal and useless. It is
    /// reported with no target rather than dropped, because a reader that
    /// draws link borders still has to draw this one.
    #[test]
    fn a_link_with_no_target_is_kept() {
        let doc = document();
        let found = links(&doc, ObjRef::new(3, 0));
        assert!(found[2].target.is_none());
        assert_eq!(found[2].reference, Some(ObjRef::new(9, 0)));
    }

    /// A place is stated once for every link that goes there, and each link has a copy: as
    /// many as there is room for. The links after that are listed all the same, by the type
    /// of their action or without a name to go by, and it is said once that they are.
    #[test]
    fn links_say_where_they_go_within_a_budget() {
        let doc = form_doc(
            "",
            &[
                "<< /Subtype /Link /Rect [1 1 2 2] /A << /S /URI /URI (urn:a) >> >>",
                "<< /Subtype /Link /Rect [3 3 4 4] /Dest (here) >>",
                "<< /Type /Page /Annots [4 0 R 4 0 R 4 0 R 5 0 R] >>",
            ],
        );
        let page = ObjRef::new(6, 0);
        let uri = Action::Uri(b"urn:a".to_vec());
        let subtype = b"URI".to_vec();
        let named = Action::GoTo(Destination::Named(b"here".to_vec()));
        let all = [uri.clone(), uri.clone(), uri.clone(), named].map(Some);
        let some = [
            Some(uri.clone()),
            Some(uri),
            Some(Action::Other { subtype }),
            None,
        ];
        for (room, told, times) in [(19, all, 0), (14, some, 1)] {
            let found = links_within(&doc, page, room).into_iter();
            assert_eq!(found.map(|link| link.target).collect::<Vec<_>>(), told);
            let warnings = doc.warnings();
            let warnings = warnings.iter();
            let said = warnings.filter(|warning| warning.kind == WarningKind::ActionsTruncated);
            assert_eq!(said.count(), times);
        }
    }

    #[test]
    fn a_page_with_no_annotations_has_no_links() {
        let doc = document();
        assert!(links(&doc, ObjRef::new(4, 0)).is_empty());
    }

    /// 7.7.2 lets the catalog's `/Names` be a direct dictionary, and this
    /// fixture's is. The lookup used to follow only a reference, so every
    /// name under a direct `/Names` resolved to nothing.
    #[test]
    fn a_name_under_a_direct_names_dictionary_resolves() {
        let doc = document();
        match Resolver::new(&doc).resolve_named(b"chapter") {
            Some(Destination::Explicit {
                page_index, kind, ..
            }) => {
                assert_eq!(page_index, Some(1), "the second page");
                assert_eq!(kind, DestKind::Fit);
            }
            other => panic!("expected the tree's entry, got {other:?}"),
        }
        assert!(Resolver::new(&doc).resolve_named(b"absent").is_none());
    }

    /// The entry of every named destination is the one its name alone is looked up
    /// to: the name tree's before the catalog's own `/Dests`, the first of two of one
    /// name, one outside the limits of its node, and an entry in either of its forms
    /// (12.3.2.3).
    #[test]
    fn the_entries_of_all_names_are_those_each_name_has() {
        let bytes: &[u8] = b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R /Names << /Dests 5 0 R >>\n\
   /Dests << /one [4 0 R /Fit] /old << /D [4 0 R /Fit] >> /none 8 0 R >> >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] >>\nendobj\n\
4 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] >>\nendobj\n\
5 0 obj\n<< /Kids [6 0 R 7 0 R] >>\nendobj\n\
6 0 obj\n<< /Limits [(one) (two)]\n\
   /Names [(one) [3 0 R /Fit] (one) [4 0 R /Fit] (two) << /D [4 0 R /XYZ 1 2 3] >>] >>\nendobj\n\
7 0 obj\n<< /Limits [(x) (y)] /Names [(apart) [3 0 R /Fit] (beside) [4 0 R /Fit]] >>\nendobj\n\
trailer\n<< /Size 8 /Root 1 0 R >>\n%%EOF\n";
        let doc = CosDocument::open(bytes).expect("it opens");
        let resolver = Resolver::new(&doc);
        let named = resolver.named();
        let page = |name: &str| {
            let one = resolver.resolve_named(name.as_bytes());
            let all = named.get(name.as_bytes());
            let all = all.and_then(|entry| resolver.entry(entry));
            assert_eq!(one, all, "{name}");
            match one {
                Some(Destination::Explicit { page_index, .. }) => page_index,
                _ => None,
            }
        };
        let pages = ["one", "two", "old", "apart", "beside"].map(page);
        assert_eq!(pages, [Some(0), Some(1), Some(1), Some(0), Some(1)]);
        assert_eq!(["none", "missing"].map(page), [None, None]);
    }

    /// A link is live over its quadrilaterals where a reader can use all of them, and
    /// over its rectangle where it cannot: where one is cut short, is no number, or
    /// leaves the rectangle, and where there are more of them than are asked for
    /// (12.5.6.5).
    #[test]
    fn a_link_is_live_over_its_quadrilaterals_or_its_rectangle() {
        let areas = |quads: &str, most: usize| {
            let bytes = format!(
                "%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
                 2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
                 3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200]\n\
                 /Annots [<< /Type /Annot /Subtype /Link /Rect [90 40 10 20] {quads} >>] >>\n\
                 endobj\ntrailer\n<< /Size 4 /Root 1 0 R >>\n%%EOF\n"
            );
            let doc = CosDocument::open(bytes.as_bytes()).expect("it opens");
            let mut out = Vec::new();
            each_link(&doc, ObjRef::new(3, 0), &mut |own, annotation, rect| {
                assert_eq!(own, None, "it is no object of its own");
                out.push(link_areas(&doc, annotation, rect, most));
            });
            assert_eq!(out.len(), 1);
            out.remove(0)
        };
        let quad = "10 40 50 40 10 30 50 30";
        let two = format!("/QuadPoints [{quad} 50 30 90 30 50 20 90 20]");
        let read = [
            [(10.0, 40.0), (50.0, 40.0), (10.0, 30.0), (50.0, 30.0)],
            [(50.0, 30.0), (90.0, 30.0), (50.0, 20.0), (90.0, 20.0)],
        ];
        assert_eq!(areas(&two, 2), read);
        let whole = [[(10.0, 20.0), (90.0, 20.0), (90.0, 40.0), (10.0, 40.0)]];
        assert_eq!(areas(&two, 1), whole);
        for quads in [
            String::new(),
            "/QuadPoints []".into(),
            format!("/QuadPoints [{quad} 50 30]"),
            "/QuadPoints [10 40 50 40 10 30 50 /x]".into(),
            "/QuadPoints [10 40 50 40 10 30 91 30]".into(),
        ] {
            assert_eq!(areas(&quads, 9), whole, "{quads}");
        }
    }
}
