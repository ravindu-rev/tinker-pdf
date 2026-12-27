//! What a data file says of a form beside the values of its fields: of a field its flags, its
//! options, the looks of its widgets and what is done on them (12.7.7.3.2 Table 246), and of
//! the document the scripts that are its own (12.7.7.3.1 Table 245). Each takes the place of
//! what the form has.
//!
//! What is here writes what it is given. What of a file is for which field, and what of it a
//! field has no place for, is for whoever reads the file.

use std::collections::{HashMap, HashSet};

use super::forms::SkippedWidget;
use super::{without, DocumentEditor};
use crate::appearance::IconFit;
use crate::form::{self, Field, FieldGroup, FieldKind, Script, ScriptBudget};
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};
use crate::resolve::{integer_at, Resolve};
use crate::text_string::{decode_text_string, encode_text_string};
use crate::trees::{self, TreeWriteError};

/// What becomes of a set of flags (12.7.7.3.2 Table 246): those of a field, or those of its
/// widgets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FlagChange {
    /// They are these: a file's `/Ff`, or `/F` for the widgets.
    To(i64),
    /// Some are turned on and some off: `/SetFf` and `/ClrFf`, or `/SetF` and `/ClrF`.
    By {
        /// Those that are turned on.
        set: i64,
        /// Those that are turned off, after that.
        clear: i64,
    },
}

impl FlagChange {
    /// What becomes of `flags`.
    ///
    /// ```
    /// use tinker_pdf_cos::FlagChange;
    ///
    /// assert_eq!(FlagChange::To(4).of(3), 4);
    /// assert_eq!(FlagChange::By { set: 6, clear: 3 }.of(1), 4);
    /// ```
    #[must_use]
    pub fn of(self, flags: i64) -> i64 {
        match self {
            FlagChange::To(flags) => flags,
            FlagChange::By { set, clear } => (flags | set) & !clear,
        }
    }

    /// This change and `next` after it, as one.
    ///
    /// ```
    /// use tinker_pdf_cos::form::flags;
    /// use tinker_pdf_cos::FlagChange;
    ///
    /// // A field is required, and by what comes after that it is read only and not required.
    /// let required = FlagChange::By { set: flags::REQUIRED, clear: 0 };
    /// let shown = FlagChange::By { set: flags::READ_ONLY, clear: flags::REQUIRED };
    /// let both = required.then(shown);
    /// assert_eq!(both.of(flags::MULTILINE), flags::MULTILINE | flags::READ_ONLY);
    /// ```
    #[must_use]
    pub fn then(self, next: FlagChange) -> FlagChange {
        match (self, next) {
            (_, FlagChange::To(_)) => next,
            (FlagChange::To(flags), next) => FlagChange::To(next.of(flags)),
            (
                FlagChange::By { set, clear },
                FlagChange::By {
                    set: on,
                    clear: off,
                },
            ) => FlagChange::By {
                set: set | on,
                clear: clear & !on | off,
            },
        }
    }
}

/// What an action of a field, or of one of its widgets, is done on (12.6.3 Tables 194 and
/// 196).
///
/// What is done on a field, of all that can be:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     actions_at, Action, ActionPlace, CosDocument, DocumentEditor, FieldEvent, Script,
/// # };
/// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/form-fields.pdf");
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(std::fs::read(file)?)?));
/// # for event in [FieldEvent::Enter, FieldEvent::Format] {
/// #     let place = ActionPlace::Field { name: "notes".to_string(), event };
/// #     let script = Script::Source("event.value;".to_string());
/// #     editor.set_actions(&place, &[Action::JavaScript(script)])?;
/// # }
/// let document = editor.view()?;
/// let has_one = |event: &FieldEvent| {
///     let place = ActionPlace::Field { name: "notes".to_string(), event: *event };
///     !actions_at(&document, &place).is_empty()
/// };
/// let events: Vec<FieldEvent> = FieldEvent::ALL.into_iter().filter(has_one).collect();
/// assert_eq!(events, [FieldEvent::Enter, FieldEvent::Format]);
/// // The first is said by a widget, and the second by the field.
/// assert_eq!(events[0].key(), b"E");
/// assert!(!events[0].is_of_the_field() && events[1].is_of_the_field());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum FieldEvent {
    /// The cursor comes into a widget: `/E`.
    Enter,
    /// It leaves one: `/X`.
    Exit,
    /// The button of the mouse is pressed in one: `/D`.
    Down,
    /// It is released in one: `/U`.
    Up,
    /// A widget receives the input focus: `/Fo`.
    Focus,
    /// It loses it: `/Bl`.
    Blur,
    /// The page of a widget is opened: `/PO`.
    PageOpened,
    /// It is closed: `/PC`.
    PageClosed,
    /// It comes to be seen: `/PV`.
    PageShown,
    /// It is no longer seen: `/PI`.
    PageHidden,
    /// A character of the field is changed, or what is selected of a list: `/K`.
    Keystroke,
    /// The field is formatted to show its value: `/F`.
    Format,
    /// The field's value is changed: `/V`.
    Validate,
    /// The value of another field is changed: `/C`.
    Calculate,
}

impl FieldEvent {
    /// Every one there is.
    pub const ALL: [FieldEvent; 14] = [
        FieldEvent::Enter,
        FieldEvent::Exit,
        FieldEvent::Down,
        FieldEvent::Up,
        FieldEvent::Focus,
        FieldEvent::Blur,
        FieldEvent::PageOpened,
        FieldEvent::PageClosed,
        FieldEvent::PageShown,
        FieldEvent::PageHidden,
        FieldEvent::Keystroke,
        FieldEvent::Format,
        FieldEvent::Validate,
        FieldEvent::Calculate,
    ];

    /// The key that its action is under in an additional-actions dictionary.
    #[must_use]
    pub fn key(self) -> &'static [u8] {
        match self {
            FieldEvent::Enter => b"E",
            FieldEvent::Exit => b"X",
            FieldEvent::Down => b"D",
            FieldEvent::Up => b"U",
            FieldEvent::Focus => b"Fo",
            FieldEvent::Blur => b"Bl",
            FieldEvent::PageOpened => b"PO",
            FieldEvent::PageClosed => b"PC",
            FieldEvent::PageShown => b"PV",
            FieldEvent::PageHidden => b"PI",
            FieldEvent::Keystroke => b"K",
            FieldEvent::Format => b"F",
            FieldEvent::Validate => b"V",
            FieldEvent::Calculate => b"C",
        }
    }

    /// Whether it is the field's own (Table 196), whichever widget it is in, and not one of
    /// an annotation (Table 194).
    #[must_use]
    pub fn is_of_the_field(self) -> bool {
        matches!(
            self,
            FieldEvent::Keystroke
                | FieldEvent::Format
                | FieldEvent::Validate
                | FieldEvent::Calculate
        )
    }
}

/// What the widgets of a field are told ([`DocumentEditor::dress_fields`]), each entry that is
/// there in the place of the one they have.
#[doc(hidden)]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Dressing {
    /// What becomes of their `/F` (12.5.3).
    pub flags: Option<FlagChange>,
    /// Their `/AP`: the streams of its `/N`, `/R` and `/D`.
    pub looks: Option<[Option<ObjRef>; 3]>,
    /// The `/IF` of their `/MK`.
    pub icon_fit: Option<IconFit>,
    /// Their `/A`.
    pub action: Option<ObjRef>,
    /// Their `/AA`, and the field's.
    pub events: Option<Vec<(FieldEvent, ObjRef)>>,
}

impl DocumentEditor {
    /// [`DocumentEditor::fields`], and the fields that others are beneath, each before those.
    #[doc(hidden)]
    #[must_use]
    pub fn fields_and_groups(&self) -> (Vec<Field>, Vec<FieldGroup>) {
        form::fields_and_groups_in(self)
    }

    /// Has each field of `changes`, or one that others are beneath, have its flags (12.7.3.1
    /// `/Ff`) changed: those that it has or, where it says none, takes from the nearest above
    /// it that says some. The number beside it is what they are where none is above it.
    ///
    /// One that is beneath another of them comes after that.
    #[doc(hidden)]
    pub fn restate_flags(&mut self, changes: &[(ObjRef, i64, FlagChange)]) {
        let _entry = self.enter("restate_flags");
        let key = self.intern(b"Ff");
        for (field, stated, change) in changes {
            let Some((at, mut dict)) = self.dictionary_at(*field) else {
                continue;
            };
            let flags = form::inherited_in(self, at, key, |flags| flags.as_int().is_some());
            let flags = flags.and_then(|flags| Resolve::resolve(self, &flags).as_int());
            dict.insert(key, Object::Int(change.of(flags.unwrap_or(*stated))));
            self.put_stated(at, Object::Dict(dict));
        }
    }

    /// Has `field`, a choice field, offer `options` and no others, each exported as the text it
    /// is (12.7.4.4 Table 231), and returns it as it then is: selected are those of them that
    /// its value names, and the value stays. Nothing is drawn.
    #[doc(hidden)]
    pub fn restate_options(&mut self, field: &Field, options: &[String]) -> Field {
        let _entry = self.enter("restate_options");
        let mut now = field.clone();
        now.options = options.to_vec();
        now.exports.clear();
        now.selected = form::places_of(&now, &now.value, Vec::new());
        let is_past = now.top_index >= options.len();
        if is_past {
            now.top_index = 0;
        }
        if let Some((at, mut dict)) = self.dictionary_at(field.reference) {
            let version = self.text_version();
            let texts = options.iter();
            let texts = texts.map(|text| Object::String(encode_text_string(text, version)));
            dict.insert(self.intern(b"Opt"), Object::Array(texts.collect()));
            self.say_places(&mut dict, &now.selected, now.flags);
            if is_past {
                dict = without(&dict, self.intern(b"TI"));
            }
            self.put_stated(at, Object::Dict(dict));
        }
        now
    }

    /// Draws `field`, one of [`DocumentEditor::fields`], as it now is: one of text or of
    /// choice for its value, a push button for its face. The looks of any other are one for
    /// each of its states, and stay. [`DocumentEditor::settle_looks`] is the caller's to say
    /// after the last of those that it has drawn.
    #[doc(hidden)]
    pub fn redraw_field(&mut self, field: &Field) -> Vec<SkippedWidget> {
        let _entry = self.enter("redraw_field");
        match field.kind {
            FieldKind::Checkbox | FieldKind::Radio => Vec::new(),
            _ => self.show_value(field),
        }
    }

    /// Has the widgets of each of `fields`, those of [`DocumentEditor::fields`], say what is
    /// beside it, and returns those that could not be drawn. A push button whose icon is fitted
    /// otherwise is drawn again, unless it is given its looks.
    ///
    /// What is done on a change of the field is said by the field, and what is done on one of
    /// an annotation by each widget ([`FieldEvent::is_of_the_field`]). The form's order of
    /// calculation (12.7.2 Table 218) then has the field after all others where it is calculated
    /// now and was not, and has it no more where it is not.
    #[doc(hidden)]
    pub fn dress_fields(&mut self, fields: &[(&Field, Dressing)]) -> Vec<SkippedWidget> {
        let _entry = self.enter("dress_fields");
        let mut skipped = Vec::new();
        let mut calculated = Vec::new();
        for (field, dressing) in fields {
            for widget in &field.widgets {
                if let Some((at, dict)) = self.dictionary_at(*widget) {
                    let is_the_field = *widget == field.reference;
                    let dict = self.dressed(dict, dressing, is_the_field);
                    self.put_stated(at, Object::Dict(dict));
                }
            }
            if let Some(events) = &dressing.events {
                let is_apart = !field.widgets.contains(&field.reference);
                let own = self.dictionary_at(field.reference).filter(|_| is_apart);
                if let Some((at, dict)) = own {
                    let events = events.iter().filter(|(event, _)| event.is_of_the_field());
                    let dict = self.with_events(dict, events);
                    self.put_stated(at, Object::Dict(dict));
                }
                let mut events = events.iter();
                let is_calculated = events.any(|(event, _)| *event == FieldEvent::Calculate);
                calculated.push((field.reference, is_calculated));
            }
            let is_fitted = dressing.icon_fit.is_some() && dressing.looks.is_none();
            let shows_an_icon = |widget: &ObjRef| {
                let face = self.button_face(*widget);
                face.is_some_and(|face| face.icon().is_some())
            };
            if is_fitted && field.widgets.iter().any(shows_an_icon) {
                skipped.extend(self.regenerate_face(field));
            }
        }
        self.calculate_these(&calculated);
        skipped
    }

    /// `widget`, which is its field too where that is said, as `dressing` has it.
    fn dressed(&self, mut widget: Dict, dressing: &Dressing, is_the_field: bool) -> Dict {
        if let Some(change) = dressing.flags {
            let key = self.intern(b"F");
            let flags = integer_at(self, &widget, key).unwrap_or(0);
            widget.insert(key, Object::Int(change.of(flags)));
        }
        if let Some(looks) = dressing.looks {
            let keys = [&b"N"[..], b"R", b"D"].map(|key| self.intern(key));
            let looks = keys.into_iter().zip(looks);
            let looks = looks.filter_map(|(key, look)| Some((key, Object::Ref(look?))));
            widget.insert(self.intern(b"AP"), Object::Dict(looks.collect()));
            // A look that is one for whatever state has none to be chosen by.
            widget = without(&widget, self.intern(b"AS"));
        }
        if let Some(fit) = &dressing.icon_fit {
            let key = self.intern(b"MK");
            let looks = Resolve::resolve_key(self, &widget, key);
            let mut looks = looks.as_dict().cloned().unwrap_or_default();
            let fit = fit.entries(self.document().names_table());
            looks.insert(self.intern(b"IF"), Object::Dict(fit));
            widget.insert(key, Object::Dict(looks));
        }
        if let Some(action) = dressing.action {
            widget.insert(self.intern(b"A"), Object::Ref(action));
        }
        if let Some(events) = &dressing.events {
            let own = events.iter();
            let own = own.filter(|(event, _)| is_the_field || !event.is_of_the_field());
            widget = self.with_events(widget, own);
        }
        widget
    }

    /// `dict` with the actions of `events` for its `/AA`, and with none where there are none.
    fn with_events<'e>(
        &self,
        mut dict: Dict,
        events: impl Iterator<Item = &'e (FieldEvent, ObjRef)>,
    ) -> Dict {
        let key = self.intern(b"AA");
        let actions = events.map(|(on, action)| (self.intern(on.key()), Object::Ref(*action)));
        let actions: Dict = actions.collect();
        if actions.is_empty() {
            return without(&dict, key);
        }
        dict.insert(key, Object::Dict(actions));
        dict
    }

    /// Has the form's order of calculation, `/CO`, list each of `fields` that is calculated,
    /// after those it lists, and none that is not.
    pub(super) fn calculate_these(&mut self, fields: &[(ObjRef, bool)]) {
        if fields.is_empty() {
            return;
        }
        let Some((home, mut form)) = self.acroform() else {
            return;
        };
        let key = self.intern(b"CO");
        let now: HashMap<u32, bool> = fields.iter().map(|(r, is)| (r.num, *is)).collect();
        let listed = Resolve::resolve_key(self, &form, key);
        let listed = listed.as_array().unwrap_or_default();
        let mut there = HashSet::new();
        let mut order = Vec::with_capacity(listed.len());
        for entry in listed {
            let field = self.object_named(entry).map(|r| r.num);
            if field.and_then(|field| now.get(&field)) != Some(&false) {
                order.push(entry.clone());
            }
            there.extend(field);
        }
        let new = fields.iter().filter(|(r, is)| *is && there.insert(r.num));
        order.extend(new.map(|(r, _)| Object::Ref(*r)));
        if order == listed {
            return;
        }
        match form.get(key).and_then(|list| self.object_named(list)) {
            Some(list) => self.put_stated(list, Object::Array(order)),
            None => {
                form.insert(key, Object::Array(order));
                self.put_acroform(home, form);
            }
        }
    }

    /// Adds `scripts`, each a name and what it is, to those of the document, which are run as
    /// it is opened (7.7.4, 12.6.4.16). One that the document has under its name is not added
    /// again, and one whose name is another's is added under that with the least number after
    /// it that makes it nobody's. A document without a catalog has no place for any.
    ///
    /// # Errors
    ///
    /// [`TreeWriteError`] where there would be more than are read, or where not all that there
    /// are can be. Nothing is then written.
    #[doc(hidden)]
    pub fn add_document_scripts(
        &mut self,
        scripts: &[(String, String)],
    ) -> Result<(), TreeWriteError> {
        let _entry = self.enter("add_document_scripts");
        let key = self.intern(b"JavaScript");
        let old = self.names_dictionary().0.get(key).cloned();
        let entries = old.as_ref().map_or(Some(Vec::new()), |tree| {
            trees::whole_name_tree_of(self, tree)
        });
        let mut entries = entries.ok_or(TreeWriteError::ReadShort)?;
        let new = self.scripts_to_add(&entries, scripts);
        if new.is_empty() || self.catalog().is_none() {
            return Ok(());
        }
        let count = entries.len().saturating_add(new.len());
        if count > crate::limits::MAX_TREE_ENTRIES {
            return Err(TreeWriteError::TooManyEntries(count));
        }
        let version = self.text_version();
        for (name, script) in new {
            let action = [
                (self.intern(b"S"), self.name_object(b"JavaScript")),
                (
                    self.intern(b"JS"),
                    Object::String(encode_text_string(script, version)),
                ),
            ];
            let at = self.allocate();
            self.put_stated(at, Object::Dict(action.into_iter().collect()));
            let name = encode_text_string(&name, version).bytes;
            entries.push((name, Object::Ref(at)));
        }
        let root = self.rewrite_name_tree(entries)?;
        self.set_names_entry(key, Some(Object::Ref(root)));
        if let Some(old) = &old {
            self.retire(old, &[Name::KIDS]);
        }
        Ok(())
    }

    /// Those of `scripts` that are not among `entries`, the document's own, each under the name
    /// that it is to have there.
    fn scripts_to_add<'s>(
        &self,
        entries: &[(Vec<u8>, Object)],
        scripts: &'s [(String, String)],
    ) -> Vec<(String, &'s str)> {
        let taken = entries.iter().map(|(name, _)| decode_text_string(name));
        let mut taken: HashSet<String> = taken.collect();
        let there = form::document_scripts_in(self, &mut ScriptBudget::new());
        let mut held: HashSet<(&str, &str)> = HashSet::new();
        for own in &there {
            let Script::Source(script) = &own.script else {
                continue;
            };
            held.insert((&own.name, script));
            // One that was added under a name with a number after it.
            if let Some((name, number)) = own.name.rsplit_once(' ') {
                if number.bytes().all(|digit| digit.is_ascii_digit()) {
                    held.insert((name, script));
                }
            }
        }
        let mut last: HashMap<&str, u64> = HashMap::new();
        let mut new = Vec::new();
        for (name, script) in scripts {
            if !held.insert((name, script)) {
                continue;
            }
            let mut called = name.clone();
            let number = last.entry(name).or_insert(1);
            while !taken.insert(called.clone()) {
                *number += 1;
                called = format!("{name} {number}");
            }
            new.push((called, script.as_str()));
        }
        new
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::doc::CosDocument;
    use crate::form::flags;

    /// Another change after one is the two, one after the other, whatever they are.
    #[test]
    fn two_changes_of_flags_are_one() {
        let changes = [
            FlagChange::To(0b0101),
            FlagChange::By {
                set: 0b0011,
                clear: 0b0110,
            },
            FlagChange::By {
                set: 0b0110,
                clear: 0b1000,
            },
        ];
        for first in changes {
            for next in changes {
                for flags in 0..16 {
                    let both = first.then(next).of(flags);
                    assert_eq!(both, next.of(first.of(flags)), "{first:?}, {next:?}");
                }
            }
        }
    }

    /// A form of a group (4) with a field beneath it that says no flags (5)
    /// and one that does (6), a list (7), a button that is a field with a widget of its own
    /// (8, 9), one that is both (10), its icon (11), and an action (12).
    fn editor() -> DocumentEditor {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /DA (/Helv 0 Tf 0 g) /CO 13 0 R\n\
             /Fields [4 0 R 7 0 R 8 0 R 10 0 R] >> /Names << /JavaScript 14 0 R >> >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] >>",
            "<< /T (g) /FT /Tx /Ff 2 /Kids [5 0 R 6 0 R] >>",
            "<< /T (own) /Parent 4 0 R /Rect [0 0 90 10] >>",
            "<< /T (said) /Parent 4 0 R /Ff 4096 /Rect [0 20 90 30] >>",
            "<< /T (list) /FT /Ch /V (b) /TI 2 /Rect [0 40 90 70]\n\
             /Opt [(a) [(x) (b)] (c)] >>",
            "<< /T (apart) /FT /Btn /Ff 65536 /Kids [9 0 R] /AA << /K 12 0 R >> >>",
            "<< /Subtype /Widget /Parent 8 0 R /Rect [0 80 40 120] /F 2 /AS /Off\n\
             /MK << /TP 1 /I 11 0 R >> /AA << /E 12 0 R >> /AP << /N 11 0 R /D 11 0 R >> >>",
            "<< /T (both) /FT /Btn /Ff 65536 /Rect [0 130 40 170] /MK << /CA (B) >> >>",
            "<< /Subtype /Form /BBox [0 0 10 10] /Length 0 >>\nstream\n\nendstream",
            "<< /S /JavaScript /JS (own) >>",
            "[6 0 R 8 0 R]",
            "<< /Names [(first) 12 0 R] >>",
        ];
        let objects = objects.iter().enumerate();
        let objects = objects.map(|(at, it)| format!("{} 0 obj\n{it}\nendobj\n", at + 1));
        let objects: String = objects.collect();
        let file = format!("%PDF-1.7\n{objects}trailer\n<< /Size 15 /Root 1 0 R >>\n%%EOF\n");
        DocumentEditor::new(Arc::new(
            CosDocument::open(file.into_bytes()).expect("it opens"),
        ))
    }

    fn named(editor: &DocumentEditor, name: &str) -> Field {
        let fields = editor.fields();
        let mut fields = fields.into_iter().filter(|field| field.name == name);
        fields.next().expect("a field")
    }

    fn at(num: u32) -> ObjRef {
        ObjRef::new(num, 0)
    }

    fn text_of(editor: &DocumentEditor, name: Name) -> String {
        let name = editor.document().name_bytes(name).expect("a name");
        String::from_utf8_lossy(&name).into_owned()
    }

    /// What object `num` has under `key`.
    fn entry(editor: &DocumentEditor, num: u32, key: &[u8]) -> Option<Object> {
        let (_, dict) = editor.dictionary_at(at(num)).expect("a dictionary");
        dict.get(editor.intern(key)).cloned()
    }

    /// The flags of a field are changed from those that it has, wherever it has them from, and
    /// those of one that others are beneath are theirs where they say none.
    #[test]
    fn flags_are_changed_from_what_they_are() {
        let mut editor = editor();
        let (fields, groups) = editor.fields_and_groups();
        assert_eq!((fields.len(), groups.len()), (5, 1));
        let group = &groups[0];
        assert_eq!((group.name.as_str(), group.flags), ("g", 2));
        let set = |set| FlagChange::By { set, clear: 0 };
        editor.restate_flags(&[
            (group.reference, group.flags, set(1)),
            (at(5), 2, set(4096)),
            (at(6), 4096, FlagChange::To(8)),
            (at(99), 0, FlagChange::To(8)),
        ]);
        let flags = |name: &str| named(&editor, name).flags;
        assert_eq!((flags("g.own"), flags("g.said")), (4099, 8));
        assert_eq!(editor.fields_and_groups().1[0].flags, 3);
    }

    /// The options of a list are others, with the value it has and what of it is selected.
    #[test]
    fn options_are_others_and_the_value_stays() {
        let mut editor = editor();
        let list = named(&editor, "list");
        assert_eq!((list.selected.as_slice(), list.top_index), (&[1][..], 2));
        let texts = ["c", "\u{17f}", "b"].map(str::to_owned);
        let now = editor.restate_options(&list, &texts);
        let read = named(&editor, "list");
        for field in [&now, &read] {
            assert_eq!(field.options, texts);
            assert_eq!((field.selected.as_slice(), field.top_index), (&[2][..], 2));
            assert_eq!(field.export_of(2), Some("b"));
        }
        let now = editor.restate_options(&now, &texts[..1]);
        assert_eq!((now.selected.len(), now.top_index), (0, 0));
        assert_eq!(named(&editor, "list").top_index, 0);
        assert_eq!(entry(&editor, 7, b"TI"), None);
        assert!(editor.redraw_field(&now).is_empty());
        assert!(entry(&editor, 7, b"AP").is_some());
    }

    /// What is done on a change of the field is at the field, and what on one of an annotation
    /// at its widget, whether they are one dictionary or two; and the form has the one that is
    /// calculated in its order, and no more the one that is not.
    #[test]
    fn what_is_done_is_said_where_it_is_looked_for() {
        let mut editor = editor();
        let (apart, both) = (named(&editor, "apart"), named(&editor, "both"));
        let done = |events: &[FieldEvent]| Dressing {
            events: Some(events.iter().map(|event| (*event, at(12))).collect()),
            ..Dressing::default()
        };
        let every = done(&FieldEvent::ALL);
        editor.dress_fields(&[(&apart, every.clone()), (&both, every)]);
        let keys = |editor: &DocumentEditor, num| {
            let events = entry(editor, num, b"AA");
            let events = events.as_ref().and_then(Object::as_dict);
            let events = events.into_iter().flatten();
            let keys = events.map(|(key, _)| text_of(editor, *key));
            keys.collect::<Vec<String>>().join(" ")
        };
        assert_eq!(keys(&editor, 8), "K F V C");
        assert_eq!(keys(&editor, 9), "E X D U Fo Bl PO PC PV PI");
        assert_eq!(keys(&editor, 10), "E X D U Fo Bl PO PC PV PI K F V C");
        let order = |editor: &DocumentEditor| form::calculation_order_in(editor);
        assert_eq!(order(&editor), [at(6), at(8), at(10)]);

        editor.dress_fields(&[(&apart, done(&[])), (&both, done(&[FieldEvent::Up]))]);
        assert_eq!(entry(&editor, 8, b"AA"), None);
        assert_eq!(entry(&editor, 9, b"AA"), None);
        assert_eq!(keys(&editor, 10), "U");
        assert_eq!(order(&editor), [at(6)]);
        // The list is an object of its own, and stays it.
        assert_eq!(
            editor.get(at(13)),
            Some(Object::Array(vec![Object::Ref(at(6))]))
        );
    }

    /// Looks take the place of all of those that a widget has, and an icon that is fitted
    /// otherwise has the looks it is in drawn again, and no others.
    #[test]
    fn a_widget_is_dressed() {
        let mut editor = editor();
        let (apart, both) = (named(&editor, "apart"), named(&editor, "both"));
        let fit = IconFit {
            grows: false,
            ..IconFit::default()
        };
        let fitted = Dressing {
            icon_fit: Some(fit),
            flags: Some(FlagChange::By { set: 4, clear: 2 }),
            action: Some(at(12)),
            ..Dressing::default()
        };
        let skipped = editor.dress_fields(&[(&apart, fitted.clone()), (&both, fitted)]);
        assert!(skipped.is_empty());
        assert_eq!(entry(&editor, 9, b"F"), Some(Object::Int(4)));
        assert_eq!(entry(&editor, 10, b"A"), Some(Object::Ref(at(12))));
        let looks = |editor: &DocumentEditor, num| {
            let looks = entry(editor, num, b"AP");
            let looks = looks.as_ref().and_then(Object::as_dict);
            let looks = looks.into_iter().flatten();
            let looks = looks.map(|(key, look)| (text_of(editor, *key), look.as_objref()));
            looks.collect::<Vec<_>>()
        };
        let drawn = looks(&editor, 9);
        assert_eq!((drawn[0].0.as_str(), drawn[1].0.as_str()), ("N", "D"));
        for (_, look) in &drawn {
            let content = editor.stream_bytes(look.expect("a stream"));
            let content = String::from_utf8(content.expect("content")).expect("operators");
            assert!(content.contains("1 0 0 1 15 15 cm"), "{content}");
        }
        assert!(looks(&editor, 10).is_empty());
        let said = entry(&editor, 10, b"MK").expect("looks");
        assert_eq!(
            IconFit::stated(&editor, said.as_dict().expect("a dictionary")),
            Some(fit)
        );
        // Fitted once more, it is drawn over the looks that it has just been given.
        let anew = Dressing {
            icon_fit: Some(IconFit::default()),
            ..Dressing::default()
        };
        assert!(editor.dress_fields(&[(&apart, anew)]).is_empty());
        assert_eq!(looks(&editor, 9), drawn);

        let dressed = Dressing {
            looks: Some([Some(at(11)), Some(at(11)), None]),
            icon_fit: Some(IconFit::default()),
            ..Dressing::default()
        };
        editor.dress_fields(&[(&apart, dressed)]);
        let given = [("N", 11), ("R", 11)];
        let given = given.map(|(key, num)| (key.to_owned(), Some(at(num))));
        assert_eq!(looks(&editor, 9), given);
        assert_eq!(entry(&editor, 9, b"AS"), None);
    }

    /// Scripts are added to those there are, under names that are nobody's, and the same ones
    /// again add nothing.
    #[test]
    fn scripts_are_added_to_those_there_are() {
        let mut editor = editor();
        let of = |scripts: &[(&str, &str)]| -> Vec<(String, String)> {
            let scripts = scripts.iter();
            let scripts = scripts.map(|(name, it)| ((*name).to_owned(), (*it).to_owned()));
            scripts.collect()
        };
        let there = |editor: &DocumentEditor| {
            let scripts = form::document_scripts_in(editor, &mut ScriptBudget::new());
            let scripts = scripts.into_iter().map(|script| match script.script {
                Script::Source(source) => (script.name, source),
                Script::Oversize(_) => (script.name, String::new()),
            });
            scripts.collect::<Vec<_>>()
        };
        let new = of(&[
            ("first", "own"),
            ("first", "another"),
            ("first", "a third"),
            ("\u{17f}", "of another name"),
            ("first", "another"),
        ]);
        let expected = of(&[
            ("first", "own"),
            ("first 2", "another"),
            ("first 3", "a third"),
            ("\u{17f}", "of another name"),
        ]);
        for _ in 0..2 {
            assert_eq!(editor.add_document_scripts(&new), Ok(()));
            assert_eq!(there(&editor), expected);
        }
        // Of a document that has none.
        let file: &[u8] = b"%PDF-1.7\n1 0 obj\n<< /Type /Catalog >>\nendobj\n\
            trailer\n<< /Size 2 /Root 1 0 R >>\n%%EOF\n";
        let doc = CosDocument::open(file).expect("it opens");
        let mut bare = DocumentEditor::new(Arc::new(doc));
        assert_eq!(bare.add_document_scripts(&[]), Ok(()));
        assert!(!bare.is_dirty());
        assert_eq!(bare.add_document_scripts(&new[..1]), Ok(()));
        assert_eq!(there(&bare), expected[..1]);
    }

    /// A field of text is drawn for the flags it has now.
    #[test]
    fn a_field_is_drawn_as_it_is_now() {
        let mut editor = editor();
        editor
            .fill_field("g.own", "ab")
            .expect("the field takes it");
        let look = |editor: &DocumentEditor| {
            let looks = entry(editor, 5, b"AP").expect("looks");
            let normal = looks
                .as_dict()
                .and_then(|looks| looks.get_ref(editor.intern(b"N")));
            let content = editor.stream_bytes(normal.expect("a stream"));
            String::from_utf8(content.expect("content")).expect("operators")
        };
        assert!(look(&editor).contains("(ab) Tj"));
        let secret = FlagChange::To(flags::PASSWORD);
        editor.restate_flags(&[(at(5), 0, secret)]);
        assert!(editor.redraw_field(&named(&editor, "g.own")).is_empty());
        assert!(look(&editor).contains("(**) Tj"), "{}", look(&editor));
    }
}
