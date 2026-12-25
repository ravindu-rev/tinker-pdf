//! What an FDF file says, put into a document (12.7.7.3).
//!
//! The flags of the fields come first and then what each has to choose from, so that a value is
//! one for the field as the file has it; then the values, the looks and the actions, and the
//! scripts of the document. What a file has once may be for any number of fields: an action or a
//! look is one object that all of them name, and a text is counted for each that is given it.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::mem::size_of;
use std::sync::Arc;

use tinker_pdf_cos::appearance::IconFit;
use tinker_pdf_cos::{
    limits, CosDocument, DocumentEditor, Dressing, Field, FieldEvent, FieldKind, FieldValue,
    FillError, FillRejection, FlagChange, Given, GraftMap, ObjRef, Object, Resolve, SkippedWidget,
    TreeWriteError,
};

use super::file::{ButtonLooks, FdfField, FdfFile, FdfNamedFile, FdfObject, FdfOption};
use super::{given, value_cost, FieldData};
use crate::field_flags as flags;
use crate::rich_text;

/// As what a field takes a value.
pub(crate) type ReadAs = for<'v> fn(&DocumentEditor, &Field, &'v FieldValue) -> Cow<'v, FieldValue>;

/// What an FDF file has changed in a document ([`FdfFile::apply`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct AppliedFdf {
    /// The fields that have the value that the file has for them.
    pub filled: Vec<ObjRef>,
    /// The fields, and those that others are beneath, that the file has changed otherwise.
    pub changed: Vec<ObjRef>,
    /// The names that the file says something of beside a value, and that no field has.
    pub missing: Vec<String>,
    /// What the file says of a field that has no place for it.
    pub unfit: Vec<UnfitEntry>,
    /// The widgets whose look could not be drawn.
    pub skipped: Vec<SkippedWidget>,
}

/// Why an FDF file is not applied ([`FdfFile::apply`]). Nothing is written then.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum FdfRejection {
    /// A field does not take its value, or there is no such field.
    Field(FillRejection),
    /// The scripts of the file cannot be added to those of the document.
    Scripts(TreeWriteError),
}

impl fmt::Display for FdfRejection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FdfRejection::Field(no) => write!(f, "{no}"),
            FdfRejection::Scripts(no) => write!(f, "its scripts cannot be added: {no}"),
        }
    }
}

impl std::error::Error for FdfRejection {}

/// Something that an FDF file says of a field that has no place for it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct UnfitEntry {
    /// The name of the field.
    pub field: String,
    /// What there is no place for.
    pub entry: FdfEntry,
}

impl fmt::Display for UnfitEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: it has no place for {}", self.field, self.entry)
    }
}

/// What an FDF file says of a field beside its value (12.7.7.3.2 Table 246).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum FdfEntry {
    /// The flags of its widgets ([`FdfField::widget_flags`]): it has none, or others are beneath
    /// it.
    WidgetFlags,
    /// What there is to choose from ([`FdfField::options`]): it is no choice field.
    Options,
    /// How one of its options is drawn ([`FdfOption::appearance`]), which no field says.
    OptionAppearance,
    /// Its value with styles ([`FdfField::rich_text`]): it is none of rich text.
    RichText,
    /// The looks of a push button ([`FdfField::looks`]): it is none, or has no widget.
    Looks,
    /// How the icon of a push button is fitted ([`FdfField::icon_fit`]): it is none, or has no
    /// widget.
    IconFit,
    /// What is done when its widget is activated ([`FdfField::action`]): it has none.
    Action,
    /// What is done on an event of its widget ([`FdfField::events`]): it has none.
    Events,
}

impl fmt::Display for FdfEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            FdfEntry::WidgetFlags => "the flags of a widget",
            FdfEntry::Options => "options",
            FdfEntry::OptionAppearance => "the appearance of an option",
            FdfEntry::RichText => "rich text",
            FdfEntry::Looks => "the looks of a button",
            FdfEntry::IconFit => "the fit of an icon",
            FdfEntry::Action => "an action",
            FdfEntry::Events => "the actions on the events of a widget",
        })
    }
}

impl FdfFile {
    /// Puts what this file says into the document that `editor` has: all of the values or, where
    /// a field refuses the one there is for it, nothing at all.
    ///
    /// Every field that has the name of an entry takes what the entry says, each part of it in the
    /// place of what the field has or takes from one above it (12.7.7.3.2). Its flags come before
    /// all, and what it has to choose from before its value: a field that the file makes writable
    /// takes the value beside that, and so does one that it makes read-only; one that is read-only
    /// before and after refuses it. Of check boxes and radio buttons with one name, those that have
    /// no look for the state that another of them takes are off. Otherwise a value is taken as
    /// [`apply`](super::apply) takes it.
    ///
    /// The scripts that the file has for the document are added to its own, each once however often
    /// the file is applied. What the file says of a field that has no place for it, and of a name
    /// that no field has, is told and hinders nothing, unless it is a value for such a name.
    /// Nothing is calculated ([`DocumentEditor::recalculate`]), and nothing is made of what is not
    /// for the document: [`FdfFile::status`], [`FdfFile::target`], [`FdfFile::differences`],
    /// [`FdfFile::embedded`], [`FdfNamedFile::data`] and the scripts for the time of the import.
    ///
    /// # Errors
    ///
    /// [`FdfRejection`], with nothing written.
    pub fn apply(&self, editor: &mut DocumentEditor) -> Result<AppliedFdf, FdfRejection> {
        let _entry = editor.enter("form_data::FdfFile::apply");
        let put = put(editor, self, |_, _, value| Cow::Borrowed(value), true)?;
        Ok(put.applied)
    }
}

/// What an FDF file says of the fields of one name: of what it says several times the last, and
/// of flags each change after the other.
#[derive(Default)]
pub(super) struct Said<'f> {
    value: Option<&'f FieldValue>,
    pub(super) flags: Option<FlagChange>,
    pub(super) widget_flags: Option<FlagChange>,
    pub(super) options: Option<&'f [FdfOption]>,
    pub(super) rich_text: Option<&'f str>,
    pub(super) file: Option<&'f FdfNamedFile>,
    pub(super) looks: Option<&'f ButtonLooks<FdfObject>>,
    pub(super) icon_fit: Option<IconFit>,
    pub(super) action: Option<&'f FdfObject>,
    pub(super) events: Option<&'f [(FieldEvent, FdfObject)]>,
}

impl<'f> Said<'f> {
    fn say(&mut self, field: &'f FdfField) {
        let then = |was: Option<FlagChange>, next: Option<FlagChange>| match (was, next) {
            (Some(was), Some(next)) => Some(was.then(next)),
            (was, next) => next.or(was),
        };
        self.flags = then(self.flags, field.flags);
        self.widget_flags = then(self.widget_flags, field.widget_flags);
        self.options = field.options.as_deref().or(self.options);
        self.rich_text = field.rich_text.as_deref().or(self.rich_text);
        self.file = field.file.as_ref().or(self.file);
        self.looks = field.looks.as_ref().or(self.looks);
        self.icon_fit = field.icon_fit.or(self.icon_fit);
        self.action = field.action.as_ref().or(self.action);
        self.events = field.events.as_deref().or(self.events);
    }

    /// What is said that only a widget has a place for.
    fn of_a_widget(&self) -> impl Iterator<Item = FdfEntry> {
        let entries = [
            (self.widget_flags.is_some(), FdfEntry::WidgetFlags),
            (self.looks.is_some(), FdfEntry::Looks),
            (self.icon_fit.is_some(), FdfEntry::IconFit),
            (self.action.is_some(), FdfEntry::Action),
        ];
        let entries = entries.into_iter().filter(|(is_said, _)| *is_said);
        entries.map(|(_, entry)| entry)
    }
}

/// What an FDF file says, by the names that it says it of, in the order it first has them.
#[derive(Default)]
pub(super) struct Names<'f> {
    pub(super) said: Vec<(&'f str, Said<'f>)>,
    places: HashMap<&'f str, usize>,
}

impl<'f> Names<'f> {
    pub(super) fn of(values: &'f [FieldData], fields: &'f [FdfField]) -> Names<'f> {
        let mut names = Names::default();
        for FieldData { name, value } in values {
            if !matches!(value, FieldValue::None) {
                names.of_name(name).value = Some(value);
            }
        }
        for field in fields {
            names.of_name(&field.name).say(field);
        }
        names
    }

    fn of_name(&mut self, name: &'f str) -> &mut Said<'f> {
        let next = self.said.len();
        let at = *self.places.entry(name).or_insert(next);
        if at == next {
            self.said.push((name, Said::default()));
        }
        &mut self.said[at].1
    }

    /// What is to become of the flags of a field, or a group of them, that has this name.
    fn flags_of(&self, name: &str) -> Option<FlagChange> {
        // What has no name is not what a file without one for it is of.
        let at = self.places.get(name).filter(|_| !name.is_empty())?;
        self.said.get(*at)?.1.flags
    }
}

/// What has become of a file that was put into a document.
#[derive(Default)]
pub(crate) struct Put {
    pub(crate) applied: AppliedFdf,
    /// The fields that do not take their value.
    pub(crate) refused: Vec<FillRejection>,
    /// Why the document has not got the scripts of the file.
    pub(crate) scripts: Option<TreeWriteError>,
}

/// Puts what `file` says into the document that `editor` has, each value as `read` has it for
/// the field: as [`FdfFile::apply`] where that `is_strict`, and otherwise as much of it as the
/// document takes, whether or not a field is read-only.
pub(crate) fn put(
    editor: &mut DocumentEditor,
    file: &FdfFile,
    read: ReadAs,
    is_strict: bool,
) -> Result<Put, FdfRejection> {
    let names = Names::of(&file.data.fields, &file.fields);
    editor.transaction(|editor| {
        let mut import = Import {
            editor,
            read,
            is_strict,
            left: limits::MAX_FIELD_BYTES,
            copies: Copies::default(),
            changed: HashSet::new(),
            put: Put::default(),
        };
        import.fields(&names)?;
        let added = import.editor.add_document_scripts(&file.scripts.document);
        if let Err(no) = added {
            if is_strict {
                return Err(FdfRejection::Scripts(no));
            }
            import.put.scripts = Some(no);
        }
        Ok(import.put)
    })
}

/// The flags that the look of a field is of.
const DRAWN: i64 = flags::MULTILINE
    | flags::PASSWORD
    | flags::COMB
    | flags::RICH_TEXT
    | flags::EDIT
    | flags::COMBO
    | flags::PUSH_BUTTON
    | flags::RADIO;

struct Import<'e> {
    editor: &'e mut DocumentEditor,
    read: ReadAs,
    is_strict: bool,
    /// How many bytes the fields may be given yet: a form of more is not read whole.
    left: usize,
    copies: Copies,
    changed: HashSet<ObjRef>,
    put: Put,
}

impl Import<'_> {
    fn fields(&mut self, names: &Names<'_>) -> Result<(), FdfRejection> {
        let (mut fields, groups) = self.editor.fields_and_groups();
        let mut changes = Vec::new();
        // Those that others are beneath first: what is beneath takes its flags from them.
        for group in &groups {
            let change = names.flags_of(&group.name);
            changes.extend(change.map(|change| (group.reference, group.flags, change)));
        }
        for field in &fields {
            let change = names.flags_of(&field.name);
            changes.extend(change.map(|change| (field.reference, field.flags, change)));
        }
        let mut was: HashMap<ObjRef, (i64, FieldKind)> = HashMap::new();
        if !changes.is_empty() {
            let all = fields.iter();
            was.extend(all.map(|field| (field.reference, (field.flags, field.kind))));
            self.editor.restate_flags(&changes);
            fields = self.editor.fields();
            for (field, _, _) in &changes {
                self.has_changed(*field);
            }
        }

        let mut named: HashMap<&str, Vec<usize>> = HashMap::new();
        for (at, field) in fields.iter().enumerate() {
            if !field.name.is_empty() && names.places.contains_key(field.name.as_str()) {
                named.entry(&field.name).or_default().push(at);
            }
        }
        let groups = groups.iter().map(|group| group.name.as_str());
        let groups: HashSet<&str> = groups.filter(|name| !name.is_empty()).collect();
        let mut places: Vec<Place<'_>> = fields
            .iter()
            .map(|field| {
                let (flags, kind) = was
                    .get(&field.reference)
                    .copied()
                    .unwrap_or((field.flags, field.kind));
                let is_kept = field.flags & flags & flags::READ_ONLY != 0;
                Place {
                    is_stale: (field.flags ^ flags) & DRAWN != 0 || field.kind != kind,
                    is_locked: self.is_strict && is_kept,
                    field: Cow::Borrowed(field),
                    dressing: None,
                }
            })
            .collect();
        for (name, said) in &names.said {
            match named.get(name) {
                Some(at) => self.say(name, said, at, &mut places)?,
                None => self.not_of_a_field(name, said, groups.contains(name))?,
            }
        }

        let mut dressed = Vec::new();
        for Place {
            field,
            is_stale,
            dressing,
            ..
        } in &mut places
        {
            if *is_stale {
                let skipped = self.editor.redraw_field(field);
                self.skip(skipped);
            }
            dressed.extend(dressing.take().map(|dressing| (&**field, dressing)));
        }
        let skipped = self.editor.dress_fields(&dressed);
        self.skip(skipped);
        Ok(())
    }

    /// What is `said` of a name that no field has: one that others are beneath where that
    /// `is_group`, which has been given its flags.
    fn not_of_a_field(
        &mut self,
        name: &str,
        said: &Said<'_>,
        is_group: bool,
    ) -> Result<(), FdfRejection> {
        if said.value.is_some() && self.is_strict {
            return Err(FdfRejection::Field(FillRejection {
                field: name.to_owned(),
                reason: FillError::NoSuchField,
            }));
        }
        if said.value.is_some() || !is_group {
            self.put.applied.missing.push(name.to_owned());
        }
        if is_group {
            let mut unfit: Vec<FdfEntry> = said.of_a_widget().collect();
            unfit.extend(said.options.map(|_| FdfEntry::Options));
            unfit.extend(said.rich_text.map(|_| FdfEntry::RichText));
            unfit.extend(said.events.map(|_| FdfEntry::Events));
            self.tell(name, unfit);
        }
        Ok(())
    }

    /// Has those of `places` that are `at` these, all the fields called `name`, take what is
    /// `said` of it.
    fn say(
        &mut self,
        name: &str,
        said: &Said<'_>,
        at: &[usize],
        places: &mut [Place<'_>],
    ) -> Result<(), FdfRejection> {
        let mut unfit = Vec::new();
        if let Some(options) = said.options {
            let texts: Vec<String> = options.iter().map(|option| option.text.clone()).collect();
            let sizes = texts.iter().map(|text| size_of::<String>() + text.len());
            let size = sizes.fold(0, usize::saturating_add);
            for at in at {
                let Some(place) = places.get_mut(*at) else {
                    continue;
                };
                let kind = place.field.kind;
                let is_choice = matches!(kind, FieldKind::ComboBox | FieldKind::ListBox);
                if !is_choice || !self.pays(size) {
                    unfit.push(FdfEntry::Options);
                    continue;
                }
                let field = self.editor.restate_options(&place.field, &texts);
                self.has_changed(field.reference);
                (place.field, place.is_stale) = (Cow::Owned(field), true);
                if options.iter().any(|option| option.appearance.is_some()) {
                    unfit.push(FdfEntry::OptionAppearance);
                }
            }
        }
        self.give(name, said, at, places, &mut unfit)?;
        for at in at {
            if let Some(place) = places.get_mut(*at) {
                place.dressing = self.dressing(&place.field, said, &mut unfit);
            }
        }
        self.tell(name, unfit);
        Ok(())
    }

    /// [`Import::say`] of the value.
    fn give(
        &mut self,
        name: &str,
        said: &Said<'_>,
        at: &[usize],
        places: &mut [Place<'_>],
        unfit: &mut Vec<FdfEntry>,
    ) -> Result<(), FdfRejection> {
        // What a rich text says is the value where there is none beside it.
        let mut words = None;
        if let (None, Some(rich)) = (said.value, said.rich_text) {
            let said = rich_text::words(rich);
            let said = said.strip_suffix('\n').unwrap_or(&said);
            words = Some(FieldValue::Text(said.to_owned()));
        }
        let mut is_given = false;
        let mut refused = Vec::new();
        for at in at {
            let Some(place) = places.get_mut(*at) else {
                continue;
            };
            let is_rich =
                place.field.kind == FieldKind::Text && place.field.flags & flags::RICH_TEXT != 0;
            if said.rich_text.is_some() && !is_rich {
                unfit.push(FdfEntry::RichText);
            }
            let rich = said.rich_text.filter(|_| is_rich);
            let value = said.value.or(words.as_ref().filter(|_| is_rich));
            let Some(value) = value else {
                continue;
            };
            match self.give_one(place, value, rich) {
                Ok(()) => {
                    is_given = true;
                    self.put.applied.filled.push(place.field.reference);
                }
                Err(reason) => refused.push((at, reason)),
            }
        }
        let off = FieldValue::State("Off".to_owned());
        for (at, reason) in refused {
            let place = places.get_mut(*at);
            let place = place.filter(|place| {
                let is_ticked = matches!(place.field.kind, FieldKind::Checkbox | FieldKind::Radio);
                is_given && is_ticked
            });
            if place.is_some_and(|place| self.give_one(place, &off, None).is_ok()) {
                continue;
            }
            let field = name.to_owned();
            let no = FillRejection { field, reason };
            if self.is_strict {
                return Err(FdfRejection::Field(no));
            }
            self.put.refused.push(no);
        }
        Ok(())
    }

    fn give_one(
        &mut self,
        place: &mut Place<'_>,
        value: &FieldValue,
        rich: Option<&str>,
    ) -> Result<(), FillError> {
        let mut field = Cow::Borrowed(&*place.field);
        // A flag that the file sets, or takes away, does not keep its own value out.
        if !place.is_locked && field.is_read_only() {
            field.to_mut().flags &= !flags::READ_ONLY;
        }
        let size = value_cost(value).saturating_add(rich.map_or(0, str::len));
        if !self.pays(size) {
            return Err(FillError::ValueRefused);
        }
        let read = (self.read)(self.editor, &field, value);
        let given = match (given(&field, read)?, rich) {
            (Given::Value(value), Some(rich)) => Given::Rich {
                value,
                rich: Cow::Borrowed(rich),
            },
            (given, _) => given,
        };
        let skipped = self.editor.give(&field, &given)?;
        self.skip(skipped);
        place.is_stale = false;
        Ok(())
    }

    /// What is `said` of the widgets of `field` and of what is done with it; and what of that
    /// it has no place for, in `unfit`.
    fn dressing(
        &mut self,
        field: &Field,
        said: &Said<'_>,
        unfit: &mut Vec<FdfEntry>,
    ) -> Option<Dressing> {
        let is_button = field.kind == FieldKind::PushButton;
        let has_widgets = !field.widgets.is_empty();
        let mut dressing = Dressing::default();
        for entry in said.of_a_widget() {
            let is_of_a_button = matches!(entry, FdfEntry::Looks | FdfEntry::IconFit);
            let is_there = match entry {
                _ if !has_widgets || is_of_a_button && !is_button => false,
                FdfEntry::WidgetFlags => {
                    dressing.flags = said.widget_flags;
                    true
                }
                FdfEntry::IconFit => {
                    dressing.icon_fit = said.icon_fit;
                    true
                }
                FdfEntry::Looks => {
                    let mut copy = |look: &FdfObject| self.copies.stream(self.editor, look);
                    dressing.looks = said.looks.and_then(|looks| {
                        let normal = copy(&looks.normal)?;
                        let others = [&looks.rollover, &looks.down];
                        let [rollover, down] = others.map(|look| look.as_ref().and_then(&mut copy));
                        Some([Some(normal), rollover, down])
                    });
                    dressing.looks.is_some()
                }
                _ => {
                    let action = said.action;
                    dressing.action = action.and_then(|it| self.copies.object(self.editor, it));
                    dressing.action.is_some()
                }
            };
            if !is_there {
                unfit.push(entry);
            }
        }
        if let Some(events) = said.events {
            let mut there = Vec::with_capacity(events.len());
            for (event, action) in events {
                let has_place = has_widgets || event.is_of_the_field();
                let action = has_place.then(|| self.copies.object(self.editor, action));
                match action.flatten() {
                    Some(action) => there.push((*event, action)),
                    None => unfit.push(FdfEntry::Events),
                }
            }
            dressing.events = Some(there);
        }
        if dressing == Dressing::default() {
            return None;
        }
        self.has_changed(field.reference);
        Some(dressing)
    }

    /// Whether the fields may be given `size` bytes more, which are taken then.
    fn pays(&mut self, size: usize) -> bool {
        let left = self.left.checked_sub(size);
        self.left = left.unwrap_or(self.left);
        left.is_some()
    }

    fn has_changed(&mut self, field: ObjRef) {
        if self.changed.insert(field) {
            self.put.applied.changed.push(field);
        }
    }

    /// Tells that the field `name` has no place for each of `entries`, once for each.
    fn tell(&mut self, name: &str, entries: Vec<FdfEntry>) {
        let mut told = Vec::new();
        for entry in entries {
            if !told.contains(&entry) {
                told.push(entry);
                self.put.applied.unfit.push(UnfitEntry {
                    field: name.to_owned(),
                    entry,
                });
            }
        }
    }

    fn skip(&mut self, skipped: Vec<SkippedWidget>) {
        self.put.applied.skipped.extend(skipped);
    }
}

/// A field that a file is put into.
struct Place<'f> {
    /// The field as it is now.
    field: Cow<'f, Field>,
    /// Whether it is read-only, whatever the file has made of that.
    is_locked: bool,
    /// Whether it has to be drawn again.
    is_stale: bool,
    dressing: Option<Dressing>,
}

/// What the objects of other documents are in the one that is edited.
#[derive(Default)]
struct Copies {
    maps: HashMap<*const CosDocument, GraftMap>,
    /// The values that stand in place in a file, by where they are held: each is one object
    /// here, whoever names it.
    made: HashMap<*const Object, ObjRef>,
}

impl Copies {
    /// `object` as an object of the document that `editor` has.
    fn object(&mut self, editor: &mut DocumentEditor, object: &FdfObject) -> Option<ObjRef> {
        let place = Arc::as_ptr(&object.value);
        if let Some(made) = self.made.get(&place) {
            return Some(*made);
        }
        let map = self.maps.entry(Arc::as_ptr(&object.document));
        let map = map.or_insert_with(|| GraftMap::new(Arc::clone(&object.document)));
        match editor.graft(map, &object.value) {
            Object::Ref(copy) => Some(copy),
            Object::Null => None,
            value => {
                let made = editor.allocate();
                editor.put_stated(made, value);
                self.made.insert(place, made);
                Some(made)
            }
        }
    }

    /// The same of what is to be a stream.
    fn stream(&mut self, editor: &mut DocumentEditor, object: &FdfObject) -> Option<ObjRef> {
        let stream = Resolve::stream_named(&*object.document, &object.value);
        stream.and_then(|_| self.object(editor, object))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_and_what_does_not_fit_are_said() {
        let no = FdfRejection::Field(FillRejection {
            field: "name".to_owned(),
            reason: FillError::NoSuchField,
        });
        assert_eq!(no.to_string(), "name: no such field");
        let no = FdfRejection::Scripts(TreeWriteError::ReadShort);
        assert!(no.to_string().starts_with("its scripts cannot be added: "));
        let unfit = |entry| {
            let field = "go".to_owned();
            UnfitEntry { field, entry }.to_string()
        };
        assert_eq!(unfit(FdfEntry::Options), "go: it has no place for options");
        assert_eq!(
            unfit(FdfEntry::Events),
            "go: it has no place for the actions on the events of a widget"
        );
    }

    /// Of what a file says several times of a name the last of each entry counts, in the place
    /// of the first, and flags are changed by one after the other.
    #[test]
    fn what_is_said_of_a_name_is_said_once() {
        let value = |name: &str, value: &str| FieldData {
            name: name.to_owned(),
            value: match value {
                "" => FieldValue::None,
                value => FieldValue::Text(value.to_owned()),
            },
        };
        let values = [
            value("a", "1"),
            value("b", ""),
            value("a", "2"),
            value("a", ""),
        ];
        let mut fields = [FdfField::new("c"), FdfField::new("a"), FdfField::new("c")];
        fields[0].flags = Some(FlagChange::To(6));
        fields[0].rich_text = Some("first".to_owned());
        fields[2].flags = Some(FlagChange::By { set: 1, clear: 2 });
        let names = Names::of(&values, &fields);
        let said: Vec<&str> = names.said.iter().map(|(name, _)| *name).collect();
        assert_eq!(said, ["a", "c"]);
        assert_eq!(
            names.said[0].1.value,
            Some(&FieldValue::Text("2".to_owned()))
        );
        assert_eq!(names.flags_of("c"), Some(FlagChange::To(5)));
        assert_eq!(names.said[1].1.rich_text, Some("first"));
        assert_eq!((names.flags_of("a"), names.flags_of("b")), (None, None));
    }
}
