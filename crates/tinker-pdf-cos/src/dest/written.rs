//! An action written (12.6.4, 12.7.5): the dictionary that each arm of [`Action`] is read from.
//!
//! What is written of an action is what is read of it, so an action that a document has can be
//! given to another, and one made by a caller is what a reader finds. An entry that is the
//! default its table states is left out. An action that says less than its table asks for, or
//! what no dictionary says, is not written: a viewer would do something else than was meant, or
//! nothing.

use core::fmt;

use super::actions::{
    ActionTarget, ArtworkView, AttachedBy, AttachedTo, BeadTarget, CommandArgument, EmbeddedStep,
    FieldSelection, LayerState, MovieAction, MovieMode, MovieOperation, MoviePlaying, MovieTarget,
    MovieTime, RenditionAction, RenditionOperation, SentAnnotations, SentFile, SubmitForm,
    SubmitFormat, SubmitMethod, ThreadTarget,
};
use super::{destination_array, uri_of, Action, Destination};
use crate::filespec::{FilePath, NamedFile};
use crate::form::Script;
use crate::limits;
use crate::name::{Name, NameTable};
use crate::object::{Dict, ObjRef, Object, PdfString};
use crate::text_string::encode_text_string;

/// An action that no dictionary can be written for
/// ([`crate::DocumentEditor::set_actions`]).
///
/// A button that is to send the form, and does not say where:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor};
/// use tinker_pdf_cos::dest::SubmitForm;
/// use tinker_pdf_cos::{Action, ActionError, ActionPlace, UnwritableAction};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// let send = Action::SubmitForm(SubmitForm::default());
/// let Err(ActionError::Unwritable(refused)) = editor.set_actions(&ActionPlace::Open, &[send])
/// else {
///     return Err("nothing was refused".into());
/// };
/// let UnwritableAction { subtype, entry, .. } = &refused;
/// assert_eq!((subtype.as_str(), *entry), ("SubmitForm", "F"));
/// assert!(!editor.is_dirty(), "nothing is changed");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct UnwritableAction {
    /// The type of the action: its `/S`.
    pub subtype: String,
    /// The entry that the action states nothing for though its table asks for it, or what no
    /// reader would find there. It is `S` for a type that is not one of those the engine knows.
    pub entry: &'static str,
}

impl fmt::Display for UnwritableAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "an action of type /{} cannot be written: its /{} is missing, or is none",
            self.subtype, self.entry
        )
    }
}

impl std::error::Error for UnwritableAction {}

/// Writes actions for one document.
pub(crate) struct Writer<'a> {
    pub(crate) names: &'a NameTable,
    /// The version text strings are spelled for (7.9.2.2).
    pub(crate) version: (u8, u8),
    /// The object of the page at a place, from zero.
    pub(crate) page: &'a dyn Fn(u32) -> Option<ObjRef>,
}

/// An entry, or that it cannot be written.
type Stated<T> = Result<T, &'static str>;

impl Writer<'_> {
    /// The action that sets off all of `actions`, one after the other: the first, with the rest
    /// for its `/Next` (12.6.2). `None` for none.
    pub(crate) fn sequence(&self, actions: &[Action]) -> Result<Option<Dict>, UnwritableAction> {
        let mut written = Vec::with_capacity(actions.len());
        for action in actions {
            let dict = self.action(action).map_err(|entry| UnwritableAction {
                subtype: String::from_utf8_lossy(action.subtype()).into_owned(),
                entry,
            });
            written.push(dict?);
        }
        let mut written = written.into_iter();
        let Some(mut first) = written.next() else {
            return Ok(None);
        };
        let mut rest: Vec<Object> = written.map(Object::Dict).collect();
        match rest.len() {
            0 => {}
            1 => self.say(&mut first, b"Next", rest.remove(0)),
            _ => self.say(&mut first, b"Next", Object::Array(rest)),
        }
        Ok(Some(first))
    }

    fn say(&self, dict: &mut Dict, key: &[u8], value: Object) {
        dict.insert(self.names.intern(key), value);
    }

    fn name(&self, name: &[u8]) -> Object {
        Object::Name(self.names.intern(name))
    }

    fn text(&self, text: &str) -> Object {
        Object::String(encode_text_string(text, self.version))
    }

    fn action(&self, action: &Action) -> Stated<Dict> {
        let mut dict = Dict::new();
        dict.insert(Name::TYPE, self.name(b"Action"));
        self.say(&mut dict, b"S", self.name(action.subtype()));
        let mut say = |key: &[u8], value: Object| self.say(&mut dict, key, value);
        match action {
            Action::GoTo(dest) => say(b"D", self.destination(dest, true)?),
            Action::GoToR { file, dest } => {
                say(b"F", bytes(file.as_deref()).ok_or("F")?);
                say(b"D", self.destination(dest.as_ref().ok_or("D")?, false)?);
            }
            Action::Uri(uri) => {
                // 12.6.4.7: a URI, which is 7-bit ASCII.
                let uri = Some(uri.as_slice()).filter(|uri| uri.is_ascii());
                say(b"URI", bytes(uri).ok_or("URI")?);
            }
            Action::Named(name) if name.is_empty() => return Err("N"),
            Action::Named(name) => say(b"N", self.name(name)),
            Action::Launch { file } => say(b"F", bytes(file.as_deref()).ok_or("F")?),
            Action::GoToE {
                file,
                dest,
                new_window,
                path,
            } => {
                if file.is_none() && path.is_empty() {
                    return Err("T");
                }
                if let Some(file) = file {
                    say(b"F", self.file(file)?);
                }
                say(b"D", self.destination(dest.as_ref().ok_or("D")?, false)?);
                if let Some(is_new) = new_window {
                    say(b"NewWindow", Object::Bool(*is_new));
                }
                if let Some(path) = self.path(path) {
                    say(b"T", Object::Dict(path));
                }
            }
            Action::GoToDp { part } => say(b"Dp", Object::Ref(part.ok_or("Dp")?)),
            Action::Thread { file, thread, bead } => {
                if let Some(file) = file {
                    say(b"F", self.file(file)?);
                }
                let is_here = file.is_none();
                say(
                    b"D",
                    match thread.as_ref().ok_or("D")? {
                        // An object of this document is no thread of another file's.
                        ThreadTarget::Thread(_) if !is_here => return Err("D"),
                        ThreadTarget::Thread(thread) => Object::Ref(*thread),
                        ThreadTarget::Index(at) => Object::Int(i64::from(*at)),
                        ThreadTarget::Title(title) => self.text(title),
                    },
                );
                match bead {
                    Some(BeadTarget::Bead(_)) if !is_here => return Err("B"),
                    Some(BeadTarget::Bead(bead)) => say(b"B", Object::Ref(*bead)),
                    Some(BeadTarget::Index(at)) => say(b"B", Object::Int(i64::from(*at))),
                    None => {}
                }
            }
            Action::Sound {
                sound,
                volume,
                synchronous,
                repeat,
                mix,
            } => {
                say(b"Sound", Object::Ref(sound.ok_or("Sound")?));
                let volume = level(*volume).ok_or("Volume")?;
                if volume != 1.0 {
                    say(b"Volume", Object::Real(volume));
                }
                // One that is said to repeat is not one that is waited for (Table 208).
                if *repeat && *synchronous {
                    return Err("Synchronous");
                }
                let flags = [
                    (&b"Synchronous"[..], synchronous),
                    (b"Repeat", repeat),
                    (b"Mix", mix),
                ];
                for (key, _) in flags.into_iter().filter(|(_, is_set)| **is_set) {
                    say(key, Object::Bool(true));
                }
            }
            Action::Movie(movie) => self.movie(movie, &mut say)?,
            Action::Hide { targets, hide } => {
                let mut targets = self.targets(targets);
                say(
                    b"T",
                    match targets.len() {
                        0 => return Err("T"),
                        1 => targets.remove(0),
                        _ => Object::Array(targets),
                    },
                );
                if !hide {
                    say(b"H", Object::Bool(false));
                }
            }
            Action::SetOcgState {
                changes,
                preserve_radio,
            } => {
                let mut state = Vec::new();
                let mut to = None;
                for change in changes {
                    if to != Some(change.to) {
                        state.push(self.name(match change.to {
                            LayerState::On => b"ON",
                            LayerState::Off => b"OFF",
                            LayerState::Toggle => b"Toggle",
                        }));
                        to = Some(change.to);
                    }
                    state.push(Object::Ref(change.layer));
                }
                say(b"State", Object::Array(state));
                if !preserve_radio {
                    say(b"PreserveRB", Object::Bool(false));
                }
            }
            Action::Rendition(rendition) => self.rendition(rendition, &mut say)?,
            Action::Trans(transition) => {
                if !transition.is_writable() {
                    return Err("Trans");
                }
                say(b"Trans", Object::Dict(transition.dictionary(self.names)));
            }
            Action::GoTo3dView { annotation, view } => {
                say(b"TA", Object::Ref(annotation.ok_or("TA")?));
                say(
                    b"V",
                    match view.as_ref().ok_or("V")? {
                        ArtworkView::Own(view) => view.clone(),
                        ArtworkView::Index(at) => Object::Int(i64::from(*at)),
                        ArtworkView::Name(name) => self.text(name),
                        ArtworkView::First => self.name(b"F"),
                        ArtworkView::Last => self.name(b"L"),
                        ArtworkView::Next => self.name(b"N"),
                        ArtworkView::Previous => self.name(b"P"),
                        ArtworkView::Default => self.name(b"D"),
                    },
                );
            }
            Action::JavaScript(script) => say(b"JS", self.script(script)?),
            Action::SubmitForm(form) => self.submit(form, &mut say)?,
            Action::ResetForm(fields) => {
                let (fields, is_without) = self.fields(fields);
                if let Some(fields) = fields {
                    say(b"Fields", fields);
                }
                if is_without {
                    say(b"Flags", Object::Int(1));
                }
            }
            Action::ImportData { file } => say(b"F", self.file(file.as_ref().ok_or("F")?)?),
            Action::RichMediaExecute {
                annotation,
                instance,
                command,
                arguments,
            } => {
                say(b"TA", Object::Ref(annotation.ok_or("TA")?));
                if let Some(instance) = instance {
                    say(b"TI", Object::Ref(*instance));
                }
                if command.is_empty() {
                    return Err("CMD");
                }
                say(b"CMD", Object::Dict(self.command(command, arguments)?));
            }
            Action::Other { .. } => return Err("S"),
        }
        Ok(dict)
    }

    /// A destination of this document, or, where it is not `here`, of another, whose pages are
    /// told by their numbers (12.3.2.2).
    fn destination(&self, dest: &Destination, here: bool) -> Stated<Object> {
        let (index, page, view) = match dest {
            Destination::Explicit {
                page_index,
                page_ref,
                kind,
            } => (page_index, page_ref, kind),
            Destination::Named(name) => return bytes(Some(name.as_slice())).ok_or("D"),
            Destination::Uri(_) => return Err("D"),
        };
        if !view.is_writable() {
            return Err("D");
        }
        let page = match here {
            true => page.or_else(|| (self.page)((*index)?)).map(Object::Ref),
            false => index.map(|index| Object::Int(i64::from(index))),
        };
        let page = page.ok_or("D")?;
        let mut array = destination_array(self.names, ObjRef::new(0, 0), view);
        if let Object::Array(items) = &mut array {
            items[0] = page;
        }
        Ok(array)
    }

    /// The specification of a file (7.11.2, 7.11.3, 7.11.5).
    fn file(&self, file: &NamedFile) -> Stated<Object> {
        let mut dict = Dict::new();
        dict.insert(Name::TYPE, self.name(b"Filespec"));
        match file {
            NamedFile::Url(url) => {
                let url = uri_of(url).ok_or("F")?;
                self.say(&mut dict, b"FS", self.name(b"URL"));
                let url = Object::String(PdfString::literal(url.into_bytes()));
                self.say(&mut dict, b"F", url);
            }
            NamedFile::Path(path) => {
                let path = spelled(path);
                if path.is_empty() {
                    return Err("F");
                }
                let path = self.text(&path);
                self.say(&mut dict, b"F", path.clone());
                self.say(&mut dict, b"UF", path);
            }
        }
        Ok(Object::Dict(dict))
    }

    /// The target dictionary of the first of `path`, with the next in it (12.6.4.4 Table 202).
    fn path(&self, path: &[EmbeddedStep]) -> Option<Dict> {
        let mut next: Option<Dict> = None;
        for step in path.iter().rev() {
            let mut dict = Dict::new();
            let mut say = |key: &[u8], value: Object| self.say(&mut dict, key, value);
            match step {
                EmbeddedStep::Parent => say(b"R", self.name(b"P")),
                EmbeddedStep::Child(name) => {
                    say(b"R", self.name(b"C"));
                    say(b"N", Object::String(PdfString::literal(name.clone())));
                }
                EmbeddedStep::Attached { page, annotation } => {
                    say(b"R", self.name(b"C"));
                    say(
                        b"P",
                        match page {
                            AttachedTo::Page(at) => Object::Int(i64::from(*at)),
                            AttachedTo::Destination(name) => {
                                Object::String(PdfString::literal(name.clone()))
                            }
                        },
                    );
                    say(
                        b"A",
                        match annotation {
                            AttachedBy::Index(at) => Object::Int(i64::from(*at)),
                            AttachedBy::Name(name) => self.text(name),
                        },
                    );
                }
            }
            if let Some(next) = next {
                say(b"T", Object::Dict(next));
            }
            next = Some(dict);
        }
        next
    }

    fn movie(&self, movie: &MovieAction, say: &mut dyn FnMut(&[u8], Object)) -> Stated<()> {
        match movie.movie.as_ref().ok_or("Annotation")? {
            MovieTarget::Annotation(annotation) => say(b"Annotation", Object::Ref(*annotation)),
            MovieTarget::Title(title) => say(b"T", self.text(title)),
        }
        let operation: &[u8] = match movie.operation {
            MovieOperation::Play => b"Play",
            MovieOperation::Stop => b"Stop",
            MovieOperation::Pause => b"Pause",
            MovieOperation::Resume => b"Resume",
        };
        if movie.operation != MovieOperation::Play {
            say(b"Operation", self.name(operation));
        }
        self.playing(&movie.playing, say)
    }

    /// The entries of a movie activation dictionary (13.4 Table 296).
    fn playing(&self, playing: &MoviePlaying, say: &mut dyn FnMut(&[u8], Object)) -> Stated<()> {
        for (key, at) in [
            (&b"Start"[..], playing.start),
            (b"Duration", playing.duration),
        ] {
            if let Some(at) = at {
                say(key, time(at));
            }
        }
        if let Some(rate) = playing.rate {
            say(b"Rate", Object::Real(finite(rate).ok_or("Rate")?));
        }
        if let Some(volume) = playing.volume {
            say(b"Volume", Object::Real(level(volume).ok_or("Volume")?));
        }
        let modes = |mode: MovieMode| match mode {
            MovieMode::Once => &b"Once"[..],
            MovieMode::Open => b"Open",
            MovieMode::Repeat => b"Repeat",
            MovieMode::Palindrome => b"Palindrome",
        };
        if let Some(mode) = playing.mode {
            say(b"Mode", self.name(modes(mode)));
        }
        for (key, is_set) in [
            (&b"ShowControls"[..], playing.controls),
            (b"Synchronous", playing.synchronous),
        ] {
            if let Some(is_set) = is_set {
                say(key, Object::Bool(is_set));
            }
        }
        if let Some(scale) = playing.window_scale {
            let ratio = ratio(scale).ok_or("FWScale")?;
            say(b"FWScale", Object::Array(ratio.map(Object::Int).to_vec()));
        }
        if let Some(place) = playing.window_place {
            if !place.iter().all(|at| (0.0..=1.0).contains(at)) {
                return Err("FWPosition");
            }
            say(
                b"FWPosition",
                Object::Array(place.map(Object::Real).to_vec()),
            );
        }
        Ok(())
    }

    fn rendition(
        &self,
        action: &RenditionAction,
        say: &mut dyn FnMut(&[u8], Object),
    ) -> Stated<()> {
        // Table 214: one of the two has to be there, and what the operation is done with.
        if action.operation.is_none() && action.script.is_none() {
            return Err("OP");
        }
        if let Some(operation) = action.operation {
            let is_played = matches!(
                operation,
                RenditionOperation::Play | RenditionOperation::PlayOrResume
            );
            if is_played && action.rendition.is_none() {
                return Err("R");
            }
            if action.annotation.is_none() {
                return Err("AN");
            }
            let operation = match operation {
                RenditionOperation::Play => 0,
                RenditionOperation::Stop => 1,
                RenditionOperation::Pause => 2,
                RenditionOperation::Resume => 3,
                RenditionOperation::PlayOrResume => 4,
            };
            say(b"OP", Object::Int(operation));
        }
        if let Some(rendition) = &action.rendition {
            say(b"R", rendition.clone());
        }
        if let Some(annotation) = action.annotation {
            say(b"AN", Object::Ref(annotation));
        }
        if let Some(script) = &action.script {
            say(b"JS", self.script(script)?);
        }
        Ok(())
    }

    /// The text of a script, which is no longer than one that is read.
    fn script(&self, script: &Script) -> Stated<Object> {
        let Script::Source(source) = script else {
            return Err("JS");
        };
        let text = encode_text_string(source, self.version);
        let is_read = text.bytes.len() <= limits::MAX_SCRIPT_LEN;
        is_read.then_some(Object::String(text)).ok_or("JS")
    }

    fn targets(&self, targets: &[ActionTarget]) -> Vec<Object> {
        let target = |target: &ActionTarget| match target {
            ActionTarget::Object(object) => Object::Ref(*object),
            ActionTarget::Field(name) => self.text(name),
        };
        targets.iter().map(target).collect()
    }

    /// `/Fields`, and whether the first of `/Flags` says that those are left out.
    fn fields(&self, fields: &FieldSelection) -> (Option<Object>, bool) {
        match fields {
            FieldSelection::All => (None, false),
            FieldSelection::Only(fields) => (Some(Object::Array(self.targets(fields))), false),
            FieldSelection::AllBut(fields) => (Some(Object::Array(self.targets(fields))), true),
        }
    }

    fn submit(&self, form: &SubmitForm, say: &mut dyn FnMut(&[u8], Object)) -> Stated<()> {
        let url = form.url.clone().map(NamedFile::Url);
        say(b"F", self.file(&url.ok_or("F")?)?);
        let (fields, is_without) = self.fields(&form.fields);
        if let Some(fields) = fields {
            say(b"Fields", fields);
        }
        // Bits are numbered from one (12.7.5.2 Table 237).
        let mut flags = 0;
        let mut set = |bit: u32, is_set: bool| flags |= i64::from(is_set) << (bit - 1);
        set(1, is_without);
        set(2, form.empty_fields);
        set(10, form.canonical_dates);
        match form.format {
            SubmitFormat::Fdf {
                updates,
                annotations,
                file,
            } => {
                set(7, updates);
                set(8, annotations != SentAnnotations::None);
                set(11, annotations == SentAnnotations::Own);
                set(12, file == SentFile::Unsaid);
                set(14, file == SentFile::Embedded);
            }
            SubmitFormat::Xfdf => set(6, true),
            SubmitFormat::Html {
                method,
                coordinates,
            } => {
                set(3, true);
                set(4, method == SubmitMethod::Get);
                set(5, coordinates);
            }
            SubmitFormat::Pdf { method } => {
                set(9, true);
                set(4, method == SubmitMethod::Get);
            }
        }
        if flags != 0 {
            say(b"Flags", Object::Int(flags));
        }
        if let Some(char_set) = &form.char_set {
            say(b"CharSet", self.text(char_set));
        }
        Ok(())
    }

    fn command(&self, command: &str, arguments: &[CommandArgument]) -> Stated<Dict> {
        let mut dict = Dict::new();
        dict.insert(Name::TYPE, self.name(b"RichMediaCommand"));
        self.say(&mut dict, b"C", self.text(command));
        let mut written = Vec::with_capacity(arguments.len());
        for argument in arguments {
            written.push(match argument {
                CommandArgument::Text(text) => self.text(text),
                CommandArgument::Integer(n) => Object::Int(*n),
                CommandArgument::Number(n) => Object::Real(finite(*n).ok_or("CMD")?),
                CommandArgument::Boolean(is) => Object::Bool(*is),
            });
        }
        if !written.is_empty() {
            self.say(&mut dict, b"A", Object::Array(written));
        }
        Ok(dict)
    }
}

/// A byte string that says something.
fn bytes(text: Option<&[u8]>) -> Option<Object> {
    let text = text.filter(|text| !text.is_empty())?;
    Some(Object::String(PdfString::literal(text.to_vec())))
}

fn finite(number: f64) -> Option<f64> {
    number.is_finite().then_some(number)
}

/// How loud something is, from -1 to 1.
fn level(volume: f64) -> Option<f64> {
    (-1.0..=1.0).contains(&volume).then_some(volume)
}

/// A path as 7.11.2.1 writes one: a SOLIDUS that is part of a name after a REVERSE SOLIDUS.
fn spelled(path: &FilePath) -> String {
    let names = path.names.iter().map(|name| name.replace('/', "\\/"));
    let names = names.collect::<Vec<String>>().join("/");
    match path.absolute {
        true => format!("/{names}"),
        false => names,
    }
}

/// A time of a movie's: an integer, by itself or before the scale it is in, or a string of the
/// eight bytes that are one, for one past what every reader's integer holds (Table C.1).
fn time(at: MovieTime) -> Object {
    let units = match i32::try_from(at.units) {
        Ok(units) => Object::Int(i64::from(units)),
        Err(_) => Object::String(PdfString::hex(at.units.to_be_bytes().to_vec())),
    };
    match at.scale {
        Some(scale) => Object::Array(vec![units, Object::Int(scale)]),
        None => units,
    }
}

/// `scale` as one integer over another, which is all that is read of it.
fn ratio(scale: f64) -> Option<[i64; 2]> {
    let scale = finite(scale).filter(|scale| *scale > 0.0 && *scale < 1e6)?;
    (1..=1000).find_map(|over: i64| {
        let whole = (scale * over as f64).round();
        let is_it = whole >= 1.0 && whole / over as f64 == scale;
        is_it.then_some([whole as i64, over])
    })
}
