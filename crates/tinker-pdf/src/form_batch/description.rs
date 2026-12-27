//! The text that a form is described by, a field after another.

use std::collections::HashMap;

use tinker_pdf_cos::FieldKind;

use super::table::text_of;
use super::{not_json, wrong, ImportDefect, ImportError};
use crate::json::{self, Json, Value};
use crate::{
    field_flags, ButtonFace, ChoiceOption, FieldBorder, FieldBorderStyle, FieldLook, NewField,
    NewFieldKind, RadioButton, Rect,
};

/// The version of the JSON object a form is described by. It changes when a key changes meaning
/// or goes away; a new key does not change it.
///
/// ```
/// # use tinker_pdf::form_batch::{fields_from_json, ImportDefect, FORM_FORMAT_VERSION};
/// // The object that a program of one's own describes a form by.
/// let form = |version: u32| {
///     let field = r#"{"name": "town", "type": "text", "page": 0, "rect": [20, 60, 180, 80]}"#;
///     format!(r#"{{"format": "tinker-pdf/form", "version": {version}, "fields": [{field}]}}"#)
/// };
/// assert_eq!(fields_from_json(&form(FORM_FORMAT_VERSION))?.len(), 1);
/// let newer = fields_from_json(&form(FORM_FORMAT_VERSION + 1)).err();
/// assert_eq!(newer.map(|error| error.defect), Some(ImportDefect::Version));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub const FORM_FORMAT_VERSION: u32 = 1;

/// What the JSON object says it is.
pub(super) const FORMAT: &str = "tinker-pdf/form";

/// The types of fields, by what the text calls them.
pub(super) const TYPES: [(&str, FieldKind); 7] = [
    ("text", FieldKind::Text),
    ("checkbox", FieldKind::Checkbox),
    ("radio", FieldKind::Radio),
    ("pushbutton", FieldKind::PushButton),
    ("combobox", FieldKind::ComboBox),
    ("listbox", FieldKind::ListBox),
    ("signature", FieldKind::Signature),
];

/// The state that the box of a check box is in when it is ticked, where it is not said.
const TICKED: &str = "Yes";

/// The fields that a form is described to have, as [`DocumentEditor::add_fields`] creates them.
///
/// The text is JSON (RFC 8259): one object of `format`, which is `tinker-pdf/form`, `version`,
/// which is [`FORM_FORMAT_VERSION`], and `fields`, a list of an object for each. What an object
/// may have, `null` being as good as nothing:
///
/// - `name`, the fully qualified name, and `type`: `text`, `checkbox`, `radio`, `pushbutton`,
///   `combobox`, `listbox` or `signature`. Every field has these;
/// - `page`, counted from 0, and `rect`, two opposite corners of the widget in default user
///   space, `[x0, y0, x1, y1]`. A radio group has `buttons` and not these: an object each of
///   `export`, the state it turns on, `page` and `rect`;
/// - `value`, which the field has, and goes back to when it is reset: a text; `true` or `false`,
///   or the name of the state, for a check box; the `export` of a button; for a choice field what
///   an option is exported as, or its text where none is exported as that, and for a list box
///   also a list of them;
/// - `flags`, a list of the names that ISO 32000 has for them, [`field_flags::named`]: `Edit`
///   is a combo box's whose text may be typed. One that has no name is the number of its place,
///   the lowest bit being 1;
/// - `maxLength`, how many characters a text field takes; `options` of a choice field, each a
///   text, or an object of `text` and `export`; `topIndex`, the place of the option that a list
///   box shows first, counted from 0; `export`, the state of a check box that is ticked, `Yes`
///   where it is not said; `caption` of a push button. An icon is an object of the document's,
///   which a text has no name for: it is given to what is read ([`ButtonFace`]);
/// - `fontSize`, 0 or nothing where the text is to be as large as it has room for; `color`, of
///   the text or the mark; `background`; and `border`, an object of `color`, `width`, which is 1
///   where it is not said, and `style`: `solid`, `dashed`, `beveled`, `inset` or `underline`. A
///   dashed one may have `dash`, the lengths of the dashes and the gaps in turn. A colour is a
///   list of numbers from 0 to 1: one of a grey, three of an RGB colour or four of a CMYK one;
/// - `rotation`, how far what is in the box is turned, counter-clockwise, in degrees: 90, 180
///   or 270, or 0 where it is not said.
///
/// Where a number or a switch is given for a text, it is the text it is written as.
///
/// [`DocumentEditor::add_fields`]: crate::DocumentEditor::add_fields
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, FieldValue, WriteOptions};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let blank = Document::open(builder.finish())?;
/// let fields = tinker_pdf::form_batch::fields_from_json(
///     r#"{"format": "tinker-pdf/form", "version": 1, "fields": [
///         {"name": "town", "type": "combobox", "page": 0, "rect": [20, 60, 180, 80],
///          "options": ["London", "Paris"], "value": "Paris", "flags": ["Required"]},
///         {"name": "size", "type": "radio", "value": "M", "buttons": [
///             {"export": "S", "page": 0, "rect": [20, 20, 40, 40]},
///             {"export": "M", "page": 0, "rect": [60, 20, 80, 40]}]}
///     ]}"#,
/// )?;
/// let mut editor = blank.editor();
/// editor.add_fields(&fields)?;
/// let form = Document::open(editor.save(&WriteOptions::default()))?;
/// let values: Vec<_> = form.form_fields().into_iter().map(|field| field.value).collect();
/// assert_eq!(values[0], FieldValue::Text("Paris".to_owned()));
/// assert_eq!(values[1], FieldValue::State("M".to_owned()));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Errors
///
/// [`ImportError`] on the first thing met that is none of this, with its line: nothing of the
/// text is passed over. What a document would refuse of a field, `add_fields` does.
pub fn fields_from_json(text: &str) -> Result<Vec<NewField>, ImportError> {
    fields_in(text)?.into_iter().map(field_of).collect()
}

/// The fields of the form that `text` is the object of, each still to be read.
pub(super) fn fields_in(text: &str) -> Result<Vec<Member>, ImportError> {
    // The form, the list of its fields, one of them, a list of what that has, one of those, and
    // the corners of it.
    const DEPTH: u32 = 6;
    let read = json::read(text, DEPTH).map_err(not_json)?;
    let line = read.line;
    let mut form = match read.value {
        Value::Object(members) => Members::of(line, members),
        _ => return Err(wrong(line, ImportDefect::NotAForm)),
    };
    let says = |format: Member| matches!(format.value, Value::Text(format) if format == FORMAT);
    if !form.take("format").is_some_and(says) {
        return Err(wrong(line, ImportDefect::NotAForm));
    }
    let version = form.need("version")?;
    let on = version.line;
    if version.number()? != f64::from(FORM_FORMAT_VERSION) {
        return Err(wrong(on, ImportDefect::Version));
    }
    let fields = form.need("fields")?.list()?;
    form.end()?;
    Ok(fields)
}

fn field_of(item: Member) -> Result<NewField, ImportError> {
    let mut field = item.members()?;
    let name = field.need("name")?.text()?;
    let kind = field.need("type")?.one_of(&TYPES)?;
    let flags = match field.take("flags") {
        Some(flags) => flags_of(kind, flags)?,
        None => 0,
    };
    let mut new = NewField::new(name, kind_of(kind, flags, &mut field)?);
    new.flags = match kind {
        // What the kind of the field to create says itself.
        FieldKind::ComboBox => flags & !field_flags::EDIT,
        _ => flags,
    };
    let has_none = [FieldKind::Checkbox, FieldKind::Radio, FieldKind::Signature];
    let has_text = !has_none.contains(&kind);
    let size = has_text.then(|| field.take("fontSize")).flatten();
    if let Some(size) = size {
        new.font_size = size.number()?;
    }
    new.look = look_of(kind, &mut field)?;
    field.end()?;
    Ok(new)
}

/// What a field of `kind` has of its own.
fn kind_of(kind: FieldKind, flags: i64, field: &mut Members) -> Result<NewFieldKind, ImportError> {
    if kind == FieldKind::Radio {
        let buttons = field.need("buttons")?.list()?.into_iter().map(|button| {
            let mut button = button.members()?;
            let export = button.need("export")?.text()?;
            let (page, rect) = place_of(&mut button)?;
            button.end()?;
            Ok(RadioButton { export, page, rect })
        });
        let buttons = buttons.collect::<Result<_, _>>()?;
        let selected = field.take("value").map(Member::text).transpose()?;
        return Ok(NewFieldKind::Radio {
            buttons,
            selected: selected.filter(|state| state != "Off"),
        });
    }
    let (page, rect) = place_of(field)?;
    Ok(match kind {
        FieldKind::Checkbox => {
            let export = field.take("export").map(Member::text).transpose()?;
            let export = export.unwrap_or_else(|| TICKED.to_owned());
            let checked = match field.take("value") {
                Some(value) => value.ticks(&export)?,
                None => false,
            };
            NewFieldKind::Checkbox {
                page,
                rect,
                export,
                checked,
            }
        }
        FieldKind::PushButton => {
            let caption = field.take("caption").map(Member::text).transpose()?;
            NewFieldKind::PushButton {
                page,
                rect,
                face: ButtonFace::Caption(caption.unwrap_or_default()),
            }
        }
        FieldKind::ComboBox => {
            let options = options_of(field)?;
            let value = field.take("value").map(Member::text).transpose()?;
            let value = value.map(|said| {
                let place = by_export(&options).get(said.as_str()).copied();
                let option = place.and_then(|place| options.get(place));
                option.map_or(said, |option| option.text.clone())
            });
            NewFieldKind::ComboBox {
                page,
                rect,
                options,
                editable: flags & field_flags::EDIT != 0,
                value,
            }
        }
        FieldKind::ListBox => {
            let options = options_of(field)?;
            let selected = match field.take("value") {
                Some(value) => places_of(&options, value)?,
                None => Vec::new(),
            };
            let top = field.take("topIndex").map(Member::whole).transpose()?;
            NewFieldKind::ListBox {
                page,
                rect,
                options,
                selected,
                top: top.unwrap_or(0) as usize,
            }
        }
        FieldKind::Signature => NewFieldKind::Signature { page, rect },
        _ => NewFieldKind::Text {
            page,
            rect,
            value: field.take("value").map(Member::text).transpose()?,
            max_len: field.take("maxLength").map(Member::whole).transpose()?,
        },
    })
}

/// Where a widget is.
fn place_of(widget: &mut Members) -> Result<(u32, Rect), ImportError> {
    let page = widget.need("page")?.whole()?;
    let rect = widget.need("rect")?;
    let refused = rect.refused();
    let [x0, y0, x1, y1] = rect.numbers()?[..] else {
        return Err(refused);
    };
    Ok((page, Rect { x0, y0, x1, y1 }))
}

/// The bits that a list of names, or of places, is of.
fn flags_of(kind: FieldKind, flags: Member) -> Result<i64, ImportError> {
    let mut bits = 0;
    for flag in flags.list()? {
        bits |= match &flag.value {
            Value::Text(name) => {
                let mut named = field_flags::named(kind);
                let flag = named.find(|(there, _)| there == name);
                flag.map(|(_, bit)| bit)
            }
            // `/Ff` is an integer of 32 bits.
            Value::Number(place) => {
                let mut places = 1..=32;
                let place = places.find(|there| f64::from(*there) == place.value);
                place.map(|place| 1 << (place - 1))
            }
            _ => None,
        }
        .ok_or_else(|| flag.refused())?;
    }
    Ok(bits)
}

fn options_of(field: &mut Members) -> Result<Vec<ChoiceOption>, ImportError> {
    let Some(options) = field.take("options") else {
        return Ok(Vec::new());
    };
    let option = |option: Member| {
        if !matches!(option.value, Value::Object(_)) {
            return Ok(ChoiceOption::new(option.text()?));
        }
        let mut option = option.members()?;
        let text = option.need("text")?.text()?;
        let export = option.take("export").map(Member::text).transpose()?;
        option.end()?;
        Ok(ChoiceOption { text, export })
    };
    options.list()?.into_iter().map(option).collect()
}

/// The places of `options` by what data exported of a form has for each: what it is exported as,
/// or, where none is exported as that, its text.
fn by_export(options: &[ChoiceOption]) -> HashMap<&str, usize> {
    let exports = options.iter().map(|option| option.export.as_deref());
    let texts = options.iter().map(|option| Some(option.text.as_str()));
    let mut places = HashMap::new();
    for (place, said) in exports.enumerate().chain(texts.enumerate()) {
        if let Some(said) = said {
            places.entry(said).or_insert(place);
        }
    }
    places
}

/// The places among `options` of those that `value` says.
fn places_of(options: &[ChoiceOption], value: Member) -> Result<Vec<usize>, ImportError> {
    let places = by_export(options);
    let one = |said: Member| {
        let refused = said.refused();
        let place = places.get(said.text()?.as_str());
        place.copied().ok_or(refused)
    };
    match value.value {
        Value::List(_) => value.list()?.into_iter().map(one).collect(),
        _ => Ok(vec![one(value)?]),
    }
}

fn look_of(kind: FieldKind, field: &mut Members) -> Result<FieldLook, ImportError> {
    let mut look = FieldLook::default();
    // Nothing of a signature field is in a colour of its own.
    if kind != FieldKind::Signature {
        if let Some(colour) = field.take("color") {
            look.text = colour.numbers()?;
        }
    }
    look.background = field.take("background").map(Member::numbers).transpose()?;
    if let Some(rotation) = field.take("rotation") {
        let refused = rotation.refused();
        look.rotation = match rotation.whole()? {
            0 => 0,
            90 => 90,
            180 => 180,
            270 => 270,
            _ => return Err(refused),
        };
    }
    let Some(border) = field.take("border") else {
        return Ok(look);
    };
    let mut border = border.members()?;
    let mut drawn = FieldBorder::new(border.need("color")?.numbers()?);
    if let Some(width) = border.take("width") {
        drawn.width = width.number()?;
    }
    if let Some(style) = border.take("style") {
        // Table 166 has dashes and gaps of three units where it is not said how long they are.
        let dashed = FieldBorderStyle::Dashed(vec![3.0]);
        drawn.style = style.one_of(&[
            ("solid", FieldBorderStyle::Solid),
            ("dashed", dashed),
            ("beveled", FieldBorderStyle::Beveled),
            ("inset", FieldBorderStyle::Inset),
            ("underline", FieldBorderStyle::Underline),
        ])?;
    }
    if let FieldBorderStyle::Dashed(lengths) = &mut drawn.style {
        if let Some(dash) = border.take("dash") {
            *lengths = dash.numbers()?;
        }
    }
    border.end()?;
    look.border = Some(drawn);
    Ok(look)
}

/// The members of an object, each to be taken by its key.
pub(super) struct Members {
    line: u32,
    left: Vec<(String, Json)>,
    taken: Vec<&'static str>,
}

impl Members {
    fn of(line: u32, members: Vec<(String, Json)>) -> Members {
        Members {
            line,
            left: members,
            taken: Vec::new(),
        }
    }

    /// What is under `key`, where there is something and it is not `null`.
    pub(super) fn take(&mut self, key: &'static str) -> Option<Member> {
        let at = self.left.iter().position(|(there, _)| there == key)?;
        self.taken.push(key);
        let (_, Json { line, value }) = self.left.remove(at);
        (value != Value::Null).then_some(Member { key, line, value })
    }

    pub(super) fn need(&mut self, key: &'static str) -> Result<Member, ImportError> {
        let missing = wrong(self.line, ImportDefect::Missing(key.to_owned()));
        self.take(key).ok_or(missing)
    }

    /// Refuses the first that is there again after it was taken.
    pub(super) fn once(&self) -> Result<(), ImportError> {
        let mut left = self.left.iter();
        match left.find(|(key, _)| self.taken.contains(&key.as_str())) {
            Some((key, again)) => Err(wrong(again.line, ImportDefect::Twice(key.clone()))),
            None => Ok(()),
        }
    }

    /// Refuses the first that was not taken: there is none of its key, or two are.
    fn end(self) -> Result<(), ImportError> {
        let Some((key, Json { line, .. })) = self.left.into_iter().next() else {
            return Ok(());
        };
        let is_known = self.taken.contains(&key.as_str());
        Err(wrong(
            line,
            match is_known {
                true => ImportDefect::Twice(key),
                false => ImportDefect::Unknown(key),
            },
        ))
    }
}

/// What is under a key, or an item of the list that is.
pub(super) struct Member {
    key: &'static str,
    line: u32,
    pub(super) value: Value,
}

impl Member {
    /// That it is not what is to be there.
    pub(super) fn refused(&self) -> ImportError {
        wrong(self.line, ImportDefect::Value(self.key.to_owned()))
    }

    /// What `read` makes of it, where that is something.
    fn read_by<T>(self, read: impl FnOnce(Value) -> Option<T>) -> Result<T, ImportError> {
        let Member { key, line, value } = self;
        read(value).ok_or_else(|| wrong(line, ImportDefect::Value(key.to_owned())))
    }

    pub(super) fn text(self) -> Result<String, ImportError> {
        self.read_by(text_of)
    }

    fn number(self) -> Result<f64, ImportError> {
        self.read_by(|value| match value {
            Value::Number(number) => Some(number.value).filter(|value| value.is_finite()),
            _ => None,
        })
    }

    /// A number that counts something.
    fn whole(self) -> Result<u32, ImportError> {
        let refused = self.refused();
        let number = self.number()?;
        let is_whole = (0.0..=f64::from(u32::MAX)).contains(&number) && number.fract() == 0.0;
        is_whole.then_some(number as u32).ok_or(refused)
    }

    pub(super) fn list(self) -> Result<Vec<Member>, ImportError> {
        let key = self.key;
        let items = self.read_by(|value| match value {
            Value::List(items) => Some(items),
            _ => None,
        })?;
        let items = items.into_iter();
        Ok(items
            .map(|Json { line, value }| Member { key, line, value })
            .collect())
    }

    fn numbers(self) -> Result<Vec<f64>, ImportError> {
        self.list()?.into_iter().map(Member::number).collect()
    }

    pub(super) fn members(self) -> Result<Members, ImportError> {
        let line = self.line;
        self.read_by(|value| match value {
            Value::Object(members) => Some(Members::of(line, members)),
            _ => None,
        })
    }

    /// What stands in `these` for its text.
    fn one_of<T: Clone>(self, these: &[(&str, T)]) -> Result<T, ImportError> {
        self.read_by(|value| {
            let Value::Text(name) = value else {
                return None;
            };
            let this = these.iter().find(|(there, _)| *there == name);
            this.map(|(_, this)| this.clone())
        })
    }

    /// Whether it is that a check box is ticked whose state is then `ticked`.
    fn ticks(self, ticked: &str) -> Result<bool, ImportError> {
        self.read_by(|value| match value {
            Value::Bool(is_ticked) => Some(is_ticked),
            Value::Text(state) if state == ticked => Some(true),
            Value::Text(state) if state == "Off" => Some(false),
            _ => None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A form of one field, `text` with `more` of its keys on a line of their own.
    fn with(more: &str) -> Result<Vec<NewField>, (u32, ImportDefect)> {
        fields_from_json(&format!(
            "{{\"format\": \"tinker-pdf/form\", \"version\": 1, \"fields\": [\n\
             {{\"name\": \"a\", \"page\": 0, \"rect\": [0, 0, 9, 9],\n{more}}}]}}"
        ))
        .map_err(|error| (error.line, error.defect))
    }

    #[test]
    fn what_is_no_description_is_told_with_its_line() {
        let of = |text: &str| {
            let error = fields_from_json(text).expect_err("no form");
            (error.line, error.defect)
        };
        for text in [
            "[]",
            "{}",
            "{\"format\": 1}",
            "{\"format\": \"tinker-pdf/outline\"}",
        ] {
            assert_eq!(of(text), (1, ImportDefect::NotAForm), "{text}");
        }
        let missing = |key: &str| ImportDefect::Missing(key.to_owned());
        let value = |key: &str| ImportDefect::Value(key.to_owned());
        let unknown = |key: &str| ImportDefect::Unknown(key.to_owned());
        let of_it = |rest: &str| of(&format!("{{\"format\": \"tinker-pdf/form\"{rest}}}"));
        assert_eq!(of_it(""), (1, missing("version")));
        assert_eq!(of_it(",\n\"version\": 2"), (2, ImportDefect::Version));
        assert_eq!(of_it(", \"version\": 1"), (1, missing("fields")));
        assert_eq!(
            of_it(", \"version\": 1,\n\"fields\": {}"),
            (2, value("fields"))
        );
        assert_eq!(
            of_it(", \"version\": 1, \"fields\": [\n7]"),
            (2, value("fields"))
        );
        let more = ", \"version\": 1, \"fields\": [],\n\"pages\": 2";
        assert_eq!(of_it(more), (2, unknown("pages")));

        let bad = |more: &str| with(more).expect_err(more);
        for (more, defect) in [
            ("\"type\": \"button\"", value("type")),
            (
                "\"type\": \"text\", \"type\": \"text\"",
                ImportDefect::Twice("type".to_owned()),
            ),
            (
                "\"type\": \"text\", \"page\": 1",
                ImportDefect::Twice("page".to_owned()),
            ),
            ("\"type\": \"text\", \"options\": []", unknown("options")),
            ("\"type\": \"text\", \"value\": [\"a\"]", value("value")),
            ("\"type\": \"text\", \"maxLength\": 1.5", value("maxLength")),
            ("\"type\": \"text\", \"maxLength\": -1", value("maxLength")),
            ("\"type\": \"text\", \"flags\": \"Comb\"", value("flags")),
            ("\"type\": \"text\", \"flags\": [\"Sort\"]", value("flags")),
            ("\"type\": \"text\", \"flags\": [0]", value("flags")),
            ("\"type\": \"text\", \"flags\": [33]", value("flags")),
            ("\"type\": \"text\", \"color\": 0", value("color")),
            ("\"type\": \"text\", \"border\": {}", missing("color")),
            (
                "\"type\": \"text\", \"border\": {\"color\": [0], \"style\": \"dotted\"}",
                value("style"),
            ),
            (
                "\"type\": \"text\", \"border\": {\"color\": [0], \"dash\": [1]}",
                unknown("dash"),
            ),
            ("\"type\": \"text\", \"rotation\": 45", value("rotation")),
            ("\"type\": \"text\", \"rotation\": -90", value("rotation")),
            ("\"type\": \"checkbox\", \"value\": \"On\"", value("value")),
            (
                "\"type\": \"checkbox\", \"fontSize\": 9",
                unknown("fontSize"),
            ),
            ("\"type\": \"signature\", \"color\": [1]", unknown("color")),
            ("\"type\": \"signature\", \"value\": \"\"", unknown("value")),
            (
                "\"type\": \"listbox\", \"options\": [\"a\"], \"value\": [\"a\", \"b\"]",
                value("value"),
            ),
            (
                "\"type\": \"combobox\", \"options\": [{\"export\": \"a\"}]",
                missing("text"),
            ),
            ("\"type\": \"radio\", \"buttons\": []", unknown("page")),
            (
                "\"type\": \"radio\", \"buttons\": [{\"export\": \"a\"}]",
                missing("page"),
            ),
        ] {
            // What is missing is told by the line of what misses it, and a radio group has no
            // page and no box, which are on the line before.
            let line = if defect == unknown("page") { 2 } else { 3 };
            assert_eq!(bad(more), (line, defect), "{more}");
        }
        assert_eq!(bad("\"flags\": []"), (2, missing("type")));
    }

    /// A key that has nothing is as one that is not there, and one that may be a text or a
    /// switch is as well said by either.
    #[test]
    fn what_is_not_said_is_as_it_is_by_default() {
        let read = |more: &str| with(more).expect(more).remove(0);
        let rect = Rect {
            x0: 0.0,
            y0: 0.0,
            x1: 9.0,
            y1: 9.0,
        };
        let text = NewFieldKind::Text {
            page: 0,
            rect,
            value: None,
            max_len: None,
        };
        let plain = NewField::new("a", text);
        assert_eq!(read("\"type\": \"text\""), plain);
        let nothing = "\"type\": \"text\", \"value\": null, \"flags\": null, \"border\": null";
        assert_eq!(read(nothing), plain);
        let ticked = |export: &str, checked| {
            let export = export.to_owned();
            let kind = NewFieldKind::Checkbox {
                page: 0,
                rect,
                export,
                checked,
            };
            NewField::new("a", kind)
        };
        for (more, expected) in [
            ("", ticked("Yes", false)),
            (", \"value\": true", ticked("Yes", true)),
            (", \"value\": \"Yes\"", ticked("Yes", true)),
            (", \"value\": \"Off\"", ticked("Yes", false)),
            (
                ", \"value\": \"on\", \"export\": \"on\"",
                ticked("on", true),
            ),
        ] {
            assert_eq!(
                read(&format!("\"type\": \"checkbox\"{more}")),
                expected,
                "{more}"
            );
        }
        // What an option is exported as goes before the text of another.
        let options = "\"options\": [{\"text\": \"a\", \"export\": \"b\"}, \"b\", 3]";
        for (value, text) in [("\"b\"", "a"), ("\"a\"", "a"), ("3", "3"), ("\"c\"", "c")] {
            let read = read(&format!(
                "\"type\": \"combobox\", {options}, \"value\": {value}"
            ));
            let NewFieldKind::ComboBox { value: chosen, .. } = read.kind else {
                panic!("a combo box");
            };
            assert_eq!(chosen.as_deref(), Some(text), "{value}");
        }
        for (value, places) in [
            ("\"b\"", vec![0]),
            ("[3, \"a\"]", vec![2, 0]),
            ("[]", vec![]),
        ] {
            let read = read(&format!(
                "\"type\": \"listbox\", {options}, \"value\": {value}"
            ));
            let NewFieldKind::ListBox { selected, .. } = read.kind else {
                panic!("a list box");
            };
            assert_eq!(selected, places, "{value}");
        }
    }
}
