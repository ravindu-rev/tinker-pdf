//! What the attribute objects of the elements state (14.7.6, 14.8.5), read as the
//! structure tree is.
//!
//! An attribute object is parsed once and may be stated by every element, by a
//! reference or as a class of the class map, so each is read once, and the elements
//! share what it says. An element's own attributes come before those of its classes,
//! and of two objects that state one attribute the first is read (14.8.5.3).

use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

use tinker_pdf_cos::{limits, CosDocument, Dict, ObjRef, Object};

use crate::copies::{followed, value, Copies};
use crate::structure::MAX_STRUCTURE_VALUES;

/// An attribute that is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Key {
    Placement,
    WritingMode,
    BackgroundColor,
    BorderColor,
    BorderStyle,
    BorderThickness,
    Padding,
    Color,
    SpaceBefore,
    SpaceAfter,
    StartIndent,
    EndIndent,
    TextIndent,
    TextAlign,
    BBox,
    Width,
    Height,
    BlockAlign,
    InlineAlign,
    TBorderStyle,
    TPadding,
    BaselineShift,
    LineHeight,
    TextPosition,
    TextDecorationColor,
    TextDecorationThickness,
    TextDecorationType,
    RubyAlign,
    RubyPosition,
    GlyphOrientationVertical,
    ColumnCount,
    ColumnGap,
    ColumnWidths,
    /// Of a printed field: what kind it is, whether it is marked and its name.
    Role,
    Checked,
    Desc,
    /// A header cell's contents in short (ISO 32000-2 Table 384).
    Short,
    /// A property of CSS, as an attribute object owned by that states it.
    Css(&'static str),
}

impl Key {
    /// The attribute that `name` is of the owner `owner`.
    fn of(owner: Owner, name: &[u8]) -> Option<Key> {
        let name = std::str::from_utf8(name).ok()?;
        Some(match (owner, name) {
            (Owner::Layout, "Placement") => Key::Placement,
            (Owner::Layout, "WritingMode") => Key::WritingMode,
            (Owner::Layout, "BackgroundColor") => Key::BackgroundColor,
            (Owner::Layout, "BorderColor") => Key::BorderColor,
            (Owner::Layout, "BorderStyle") => Key::BorderStyle,
            (Owner::Layout, "BorderThickness") => Key::BorderThickness,
            (Owner::Layout, "Padding") => Key::Padding,
            (Owner::Layout, "Color") => Key::Color,
            (Owner::Layout, "SpaceBefore") => Key::SpaceBefore,
            (Owner::Layout, "SpaceAfter") => Key::SpaceAfter,
            (Owner::Layout, "StartIndent") => Key::StartIndent,
            (Owner::Layout, "EndIndent") => Key::EndIndent,
            (Owner::Layout, "TextIndent") => Key::TextIndent,
            (Owner::Layout, "TextAlign") => Key::TextAlign,
            (Owner::Layout, "BBox") => Key::BBox,
            (Owner::Layout, "Width") => Key::Width,
            (Owner::Layout, "Height") => Key::Height,
            (Owner::Layout, "BlockAlign") => Key::BlockAlign,
            (Owner::Layout, "InlineAlign") => Key::InlineAlign,
            (Owner::Layout, "TBorderStyle") => Key::TBorderStyle,
            (Owner::Layout, "TPadding") => Key::TPadding,
            (Owner::Layout, "BaselineShift") => Key::BaselineShift,
            (Owner::Layout, "LineHeight") => Key::LineHeight,
            (Owner::Layout, "TextPosition") => Key::TextPosition,
            (Owner::Layout, "TextDecorationColor") => Key::TextDecorationColor,
            (Owner::Layout, "TextDecorationThickness") => Key::TextDecorationThickness,
            (Owner::Layout, "TextDecorationType") => Key::TextDecorationType,
            (Owner::Layout, "RubyAlign") => Key::RubyAlign,
            (Owner::Layout, "RubyPosition") => Key::RubyPosition,
            (Owner::Layout, "GlyphOrientationVertical") => Key::GlyphOrientationVertical,
            (Owner::Layout, "ColumnCount") => Key::ColumnCount,
            (Owner::Layout, "ColumnGap") => Key::ColumnGap,
            (Owner::Layout, "ColumnWidths") => Key::ColumnWidths,
            (Owner::PrintField, "Role") => Key::Role,
            // ISO 32000-1 has it in small letters, 32000-2 as its other names are.
            (Owner::PrintField, "checked" | "Checked") => Key::Checked,
            (Owner::PrintField, "Desc") => Key::Desc,
            (Owner::Table, "Short") => Key::Short,
            (Owner::Css, name) => {
                let known = PROPERTIES.split(' ').find(|known| *known == name);
                Key::Css(known?)
            }
            _ => return None,
        })
    }

    /// The word that the name `name` is as the attribute's value: CSS's for what it
    /// says, or this module's own; `None` for one the attribute does not have, and one
    /// that CSS has no word for.
    fn word(self, name: &[u8]) -> Option<&'static str> {
        Some(match (self, name) {
            (Key::Placement, b"Block") => "block",
            (Key::Placement, b"Inline") => "inline",
            (Key::Placement, b"Before") => "before",
            (Key::Placement, b"Start") => "inline-start",
            (Key::Placement, b"End") => "inline-end",
            (Key::WritingMode, b"LrTb" | b"LrBt") => "ltr",
            (Key::WritingMode, b"RlTb" | b"RlBt") => "rtl",
            (Key::WritingMode, b"TbRl") => "vertical-rl",
            (Key::WritingMode, b"TbLr") => "vertical-lr",
            (Key::BorderStyle | Key::TBorderStyle, b"None") => "none",
            (Key::BorderStyle | Key::TBorderStyle, b"Hidden") => "hidden",
            (Key::BorderStyle | Key::TBorderStyle, b"Dotted") => "dotted",
            (Key::BorderStyle | Key::TBorderStyle, b"Dashed") => "dashed",
            (Key::BorderStyle | Key::TBorderStyle, b"Solid") => "solid",
            (Key::BorderStyle | Key::TBorderStyle, b"Double") => "double",
            (Key::BorderStyle | Key::TBorderStyle, b"Groove") => "groove",
            (Key::BorderStyle | Key::TBorderStyle, b"Ridge") => "ridge",
            (Key::BorderStyle | Key::TBorderStyle, b"Inset") => "inset",
            (Key::BorderStyle | Key::TBorderStyle, b"Outset") => "outset",
            (Key::TextAlign | Key::InlineAlign | Key::RubyAlign, b"Start") => "start",
            (Key::TextAlign | Key::InlineAlign | Key::RubyAlign, b"Center") => "center",
            (Key::TextAlign | Key::InlineAlign, b"End") => "end",
            (Key::TextAlign, b"Justify") => "justify",
            (Key::RubyAlign, b"Justify") => "space-between",
            (Key::RubyAlign, b"Distribute") => "space-around",
            (Key::RubyPosition, b"Before") => "over",
            (Key::RubyPosition, b"After") => "under",
            // With one thing in a cell the last two are the same.
            (Key::BlockAlign, b"Before" | b"Justify") => "top",
            (Key::BlockAlign, b"Middle") => "middle",
            (Key::BlockAlign, b"After") => "bottom",
            (Key::Width | Key::Height, b"Auto") => "auto",
            (Key::LineHeight, b"Normal" | b"Auto") => "normal",
            (Key::TextPosition, b"Sup") => "super",
            (Key::TextPosition, b"Sub") => "sub",
            (Key::TextPosition, b"Normal") => "baseline",
            (Key::TextDecorationType, b"None") => "none",
            (Key::TextDecorationType, b"Underline") => "underline",
            (Key::TextDecorationType, b"Overline") => "overline",
            (Key::TextDecorationType, b"LineThrough") => "line-through",
            (Key::GlyphOrientationVertical, b"Auto") => "mixed",
            (Key::Role, b"rb" | b"RB") => "radio",
            (Key::Role, b"cb" | b"CB") => "checkbox",
            (Key::Role, b"pb" | b"PB") => "button",
            (Key::Role, b"tv" | b"TV") => "textbox",
            (Key::Role, b"lb" | b"LB") => "listbox",
            (Key::Checked, b"on") => "true",
            (Key::Checked, b"off") => "false",
            (Key::Checked, b"neutral") => "mixed",
            _ => return None,
        })
    }

    /// Whether the attribute may say one thing for each edge of a box.
    fn is_of_edges(self) -> bool {
        matches!(
            self,
            Key::BorderColor
                | Key::BorderStyle
                | Key::BorderThickness
                | Key::Padding
                | Key::TBorderStyle
                | Key::TPadding
        )
    }

    fn is_colour(self) -> bool {
        matches!(
            self,
            Key::BackgroundColor | Key::BorderColor | Key::Color | Key::TextDecorationColor
        )
    }
}

/// The properties of CSS that an attribute object owned by it may state here: those
/// that say how a text or a box looks, and none that moves one out of its place, hides
/// it, or names something to be fetched.
const PROPERTIES: &str = "background-color border border-bottom border-bottom-color \
    border-bottom-style border-bottom-width border-collapse border-color border-left \
    border-left-color border-left-style border-left-width border-right border-right-color \
    border-right-style border-right-width border-spacing border-style border-top \
    border-top-color border-top-style border-top-width border-width caption-side clear color \
    direction float font-family font-size font-stretch font-style font-variant font-weight \
    height letter-spacing line-height list-style-position list-style-type margin \
    margin-bottom margin-left margin-right margin-top orphans padding padding-bottom \
    padding-left padding-right padding-top page-break-after page-break-before \
    page-break-inside text-align text-decoration text-indent text-transform vertical-align \
    white-space widows width word-spacing";

/// The longest value of a property of CSS that is read, in bytes.
const MAX_PROPERTY: usize = 256;

/// Who states an attribute (14.8.5.2), of those that are read here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Owner {
    Layout,
    PrintField,
    Table,
    Css,
}

/// What an attribute is said to be.
#[derive(Clone, Debug, PartialEq)]
enum Value {
    Number(f64),
    /// One of [`Key::word`]'s.
    Word(&'static str),
    /// In sRGB.
    Colour([u8; 3]),
    /// The edges before, after, at the start and at the end.
    Edges(Box<Edges>),
    Rectangle(Box<[f64; 4]>),
    Text(Rc<str>),
}

/// What an attribute says of one edge of a box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Edge {
    /// That it is not drawn.
    Null,
    Number(f64),
    Word(&'static str),
    Colour([u8; 3]),
}

/// What an attribute says of the edges of a box: the one before it, the one after it,
/// the one at its start and the one at its end.
pub(super) type Edges = [Edge; 4];

/// What the attribute objects of one element state, the first first.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Stated {
    entries: Box<[(Key, Value)]>,
}

impl Stated {
    fn get(&self, key: Key) -> Option<&Value> {
        let found = self.entries.iter().find(|(own, _)| *own == key);
        found.map(|(_, value)| value)
    }

    pub(super) fn number(&self, key: Key) -> Option<f64> {
        match self.get(key)? {
            Value::Number(number) => Some(*number),
            _ => None,
        }
    }

    pub(super) fn word(&self, key: Key) -> Option<&'static str> {
        match self.get(key)? {
            Value::Word(word) => Some(word),
            _ => None,
        }
    }

    pub(super) fn colour(&self, key: Key) -> Option<[u8; 3]> {
        match self.get(key)? {
            Value::Colour(colour) => Some(*colour),
            _ => None,
        }
    }

    pub(super) fn edges(&self, key: Key) -> Option<Edges> {
        match self.get(key)? {
            Value::Edges(edges) => Some(**edges),
            _ => None,
        }
    }

    pub(super) fn rectangle(&self, key: Key) -> Option<[f64; 4]> {
        match self.get(key)? {
            Value::Rectangle(rectangle) => Some(**rectangle),
            _ => None,
        }
    }

    pub(super) fn text(&self, key: Key) -> Option<&Rc<str>> {
        match self.get(key)? {
            Value::Text(text) => Some(text),
            _ => None,
        }
    }

    /// The properties of CSS that are stated by their own names, each with its value.
    pub(super) fn properties(&self) -> impl Iterator<Item = (&'static str, &str)> {
        self.entries
            .iter()
            .filter_map(|(key, value)| match (key, value) {
                (Key::Css(name), Value::Text(text)) => Some((*name, &**text)),
                _ => None,
            })
    }
}

/// The attributes of a document's elements.
pub(super) struct Attributes<'d> {
    doc: &'d CosDocument,
    /// The root's `/ClassMap` (14.7.6.2).
    classes: Arc<Object>,
    /// What each element states, by its place in the tree's order.
    elements: Vec<Option<Rc<Stated>>>,
    /// What the attribute objects read so far state, those that are objects by
    /// themselves by their numbers, and the classes by their names.
    apart: BTreeMap<ObjRef, Option<Rc<Stated>>>,
    named: BTreeMap<Arc<[u8]>, Option<Rc<Stated>>>,
    /// How many entries of arrays may still be read, and what may still be copied.
    values: usize,
    pub(super) copies: Copies,
}

impl<'d> Attributes<'d> {
    /// Nothing read yet, of `doc`, with room for `words` bytes of what is copied.
    pub(super) fn of(doc: &'d CosDocument, words: usize) -> Attributes<'d> {
        let catalog = doc.catalog().unwrap_or_default();
        let root = doc.resolve_key(&catalog, doc.intern(b"StructTreeRoot"));
        let classes = root.as_dict().map(|root| {
            let stated = root.get(doc.intern(b"ClassMap"));
            stated.map_or_else(|| Arc::new(Object::Null), |stated| doc.resolve(stated))
        });
        Attributes {
            doc,
            classes: classes.unwrap_or_else(|| Arc::new(Object::Null)),
            elements: Vec::new(),
            apart: BTreeMap::new(),
            named: BTreeMap::new(),
            values: MAX_STRUCTURE_VALUES,
            copies: Copies::new(words),
        }
    }

    /// What the element at `at` states, where it states any of what is read.
    pub(super) fn at(&self, at: usize) -> Option<&Stated> {
        self.elements.get(at)?.as_deref()
    }

    /// [`Attributes::at`], with what there is room for of what it says in words.
    pub(super) fn with_copies(&mut self, at: usize) -> (Option<&Stated>, &mut Copies) {
        let stated = self.elements.get(at).and_then(|own| own.as_deref());
        (stated, &mut self.copies)
    }

    /// Reads what `element`, the one at `at` in the tree's order, states.
    pub(super) fn read(&mut self, at: usize, element: &Dict) {
        let doc = self.doc;
        let mut all: Vec<Rc<Stated>> = Vec::new();
        if let Some(own) = element.get(doc.intern(b"A")) {
            all.extend(self.stated(own, 0));
        }
        if let Some(classes) = element.get(doc.intern(b"C")) {
            let mut held = None;
            let classes = followed(doc, classes, &mut held);
            let names = match classes.as_array() {
                Some(names) => names.get(..self.spend(names.len())).unwrap_or_default(),
                None => std::slice::from_ref(classes),
            };
            for name in names {
                all.extend(self.class(name));
            }
        }
        let own = match <[Rc<Stated>; 1]>::try_from(all) {
            Ok([only]) => Some(only),
            Err(all) => joined(&all),
        };
        if own.is_some() {
            if self.elements.len() <= at {
                self.elements.resize(at + 1, None);
            }
            if let Some(slot) = self.elements.get_mut(at) {
                *slot = own;
            }
        }
    }

    /// How many of `wanted` entries of an array may still be read.
    fn spend(&mut self, wanted: usize) -> usize {
        let allowed = wanted.min(limits::MAX_ARRAY_LEN).min(self.values);
        self.values -= allowed;
        allowed
    }

    /// What the class that `name` names states, a revision number among the names being
    /// none (14.7.6.3).
    fn class(&mut self, name: &Object) -> Option<Rc<Stated>> {
        let doc = self.doc;
        let mut held = None;
        let name = followed(doc, name, &mut held).as_name()?;
        let bytes = doc.name_bytes(name)?;
        if let Some(known) = self.named.get(&bytes) {
            return known.clone();
        }
        let classes = Arc::clone(&self.classes);
        let object = classes.as_dict().and_then(|classes| classes.get(name));
        let stated = object.and_then(|object| self.stated(object, 0));
        self.named.insert(bytes, stated.clone());
        stated
    }

    /// What `object` states: an attribute object, a dictionary or a stream, or an array
    /// of them, each of which may be followed by a revision number (14.7.6.3).
    fn stated(&mut self, object: &Object, depth: u8) -> Option<Rc<Stated>> {
        if let Some(reference) = object.as_objref() {
            if let Some(known) = self.apart.get(&reference) {
                return known.clone();
            }
            let held = self.doc.resolve(object);
            let stated = self.stated(&held, depth);
            self.apart.insert(reference, stated.clone());
            return stated;
        }
        if let Some(items) = object.as_array() {
            // An array in another is no attribute object.
            if depth > 0 {
                return None;
            }
            let items = items.get(..self.spend(items.len())).unwrap_or_default();
            let all: Vec<Rc<Stated>> = items
                .iter()
                .filter_map(|item| self.stated(item, depth + 1))
                .collect();
            return joined(&all);
        }
        let dict = object.as_dict()?;
        let mut held = None;
        let owner = value(self.doc, dict, b"O", &mut held)?.as_name()?;
        let owner = match &*self.doc.name_bytes(owner)? {
            b"Layout" => Owner::Layout,
            b"PrintField" => Owner::PrintField,
            b"Table" => Owner::Table,
            name if name.starts_with(b"CSS-") => Owner::Css,
            _ => return None,
        };
        let mut entries = Vec::new();
        for (name, value) in dict.iter() {
            let key = self.doc.name_bytes(*name);
            let Some(key) = key.and_then(|name| Key::of(owner, &name)) else {
                continue;
            };
            entries.extend(self.value(key, value).map(|value| (key, value)));
        }
        let entries = entries.into_boxed_slice();
        (!entries.is_empty()).then(|| Rc::new(Stated { entries }))
    }

    /// What `object` is as the value of `key`; `None` where it is none of that.
    fn value(&mut self, key: Key, object: &Object) -> Option<Value> {
        let doc = self.doc;
        let mut held = None;
        let object = followed(doc, object, &mut held);
        match key {
            Key::Desc | Key::Short => {
                let text = object.as_string()?;
                let within = self.copies.charge(text.bytes.len());
                let text = within.then(|| tinker_pdf_cos::decode_text_string(&text.bytes));
                return text.map(|text| Value::Text(text.into()));
            }
            Key::Css(_) => return self.property(object),
            Key::BBox => {
                let [a, b, c, d] = numbers(doc, object)?;
                let sides = [a.min(c), b.min(d), a.max(c), b.max(d)];
                return Some(Value::Rectangle(Box::new(sides)));
            }
            _ => {}
        }
        if key.is_of_edges() {
            return edges(doc, key, object).map(|edges| Value::Edges(Box::new(edges)));
        }
        if key.is_colour() {
            return colour(doc, object).map(Value::Colour);
        }
        // A list of the columns' own widths, or of the spaces between them: CSS sets
        // them all alike.
        let object = match (key, object.as_array()) {
            (Key::ColumnGap | Key::ColumnWidths, Some(items)) => items.first()?,
            _ => object,
        };
        let mut held = None;
        let object = followed(doc, object, &mut held);
        if let Some(number) = object.as_number().filter(|number| number.is_finite()) {
            return Some(Value::Number(number));
        }
        let name = object.as_name().and_then(|name| doc.name_bytes(name))?;
        key.word(&name).map(Value::Word)
    }

    /// The value of a property of CSS, which is written as it is: one of characters that
    /// neither end it nor name anything.
    fn property(&mut self, object: &Object) -> Option<Value> {
        let text = match (object.as_number(), object.as_string(), object.as_name()) {
            (Some(number), ..) if number.is_finite() => number.to_string(),
            (_, Some(text), _) => {
                let bytes = text.bytes.get(..text.bytes.len().min(MAX_PROPERTY + 2))?;
                self.copies.charge(bytes.len()).then_some(())?;
                tinker_pdf_cos::decode_text_string(bytes)
            }
            (.., Some(name)) => {
                let bytes = self.doc.name_bytes(name)?;
                String::from_utf8(bytes.to_vec()).ok()?
            }
            _ => return None,
        };
        let is_plain = |c: char| c.is_ascii_alphanumeric() || " .,#%+-()".contains(c);
        let text = text.trim();
        let is_one = !text.is_empty() && text.len() <= MAX_PROPERTY && text.chars().all(is_plain);
        // Brackets are of a colour that is stated by its parts, and of nothing else.
        let parts = text.strip_prefix("rgba").or(text.strip_prefix("rgb"));
        let is_one = is_one
            && match parts.and_then(|rest| rest.strip_prefix('(')?.strip_suffix(')')) {
                Some(parts) => !parts.contains(['(', ')']),
                None => !text.contains(['(', ')']),
            };
        is_one.then(|| Value::Text(text.into()))
    }
}

/// What `all` state, the first first.
fn joined(all: &[Rc<Stated>]) -> Option<Rc<Stated>> {
    match all {
        [] => None,
        [only] => Some(Rc::clone(only)),
        all => {
            let mut entries: Vec<(Key, Value)> = Vec::new();
            for own in all {
                for (key, value) in &own.entries {
                    if !entries.iter().any(|(known, _)| known == key) {
                        entries.push((*key, value.clone()));
                    }
                }
            }
            let entries = entries.into_boxed_slice();
            Some(Rc::new(Stated { entries }))
        }
    }
}

/// The first `N` numbers of the array `object`.
fn numbers<const N: usize>(doc: &CosDocument, object: &Object) -> Option<[f64; N]> {
    let items = object.as_array()?;
    let mut out = [0.0; N];
    for (at, slot) in out.iter_mut().enumerate() {
        let mut held = None;
        let number = followed(doc, items.get(at)?, &mut held).as_number()?;
        *slot = Some(number).filter(|number| number.is_finite())?;
    }
    Some(out)
}

/// The colour that `object` is: three numbers of 0 to 1, red, green and blue.
fn colour(doc: &CosDocument, object: &Object) -> Option<[u8; 3]> {
    let parts: [f64; 3] = numbers(doc, object)?;
    // `as` from a finite float in `0..=255` is exact once it is rounded.
    Some(parts.map(|part| (part.clamp(0.0, 1.0) * 255.0).round() as u8))
}

/// What `object` says of the four edges of a box: one thing for all of them, or an
/// array of one for each.
fn edges(doc: &CosDocument, key: Key, object: &Object) -> Option<Edges> {
    if let Some(all) = edge(doc, key, object) {
        return Some([all; 4]);
    }
    let items = object.as_array()?;
    let mut out = [Edge::Null; 4];
    for (at, slot) in out.iter_mut().enumerate() {
        let mut held = None;
        let own = followed(doc, items.get(at)?, &mut held);
        *slot = if own.is_null() {
            Edge::Null
        } else {
            edge(doc, key, own)?
        };
    }
    Some(out)
}

fn edge(doc: &CosDocument, key: Key, object: &Object) -> Option<Edge> {
    if key.is_colour() {
        return colour(doc, object).map(Edge::Colour);
    }
    if let Some(number) = object.as_number().filter(|number| number.is_finite()) {
        let is_one = !matches!(key, Key::BorderStyle | Key::TBorderStyle);
        return is_one.then_some(Edge::Number(number));
    }
    let name = object.as_name().and_then(|name| doc.name_bytes(name))?;
    key.word(&name).map(Edge::Word)
}
