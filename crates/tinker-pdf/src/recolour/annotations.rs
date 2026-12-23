//! The colours a document states of appearances that are still to be made: those of an
//! annotation (12.5.2, 12.5.6), of the characteristics of a widget (12.5.6.19), and what
//! the text of a field is set by (12.7.3.3).

use std::collections::HashSet;

use tinker_pdf_content::filter::{read, Edits, Filter, Operations};
use tinker_pdf_content::{GraphicsState, Operation, Token};
use tinker_pdf_cos::{Name, Object, PdfString, Resolve};

use super::colour::{DeviceSpace, Light};
use super::{RecolourReport, Side};
use crate::DocumentEditor;

/// How far the fields of a form are followed down their tree.
const MAX_DEPTH: u32 = tinker_pdf_cos::limits::MAX_NEST_DEPTH;

/// What an object is to the walk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Role {
    /// The catalog, a page, the interactive form, an annotation or a field, and how a
    /// widget looks.
    Catalog,
    Page,
    Form,
    Annotation,
    Looks,
    /// An array of annotations or fields.
    Annotations,
    /// The components of a colour, which their number says the space of; and those of
    /// one that is in DeviceRGB whatever it is (Table 192).
    Colour,
    Light,
    /// The operators that set the text of a field.
    Text,
}

impl Role {
    /// What the entries of a dictionary of this role are, of those that are anything.
    fn entries(self) -> &'static [(&'static [u8], Role)] {
        match self {
            Role::Catalog => &[(b"AcroForm", Role::Form)],
            Role::Page => &[(b"Annots", Role::Annotations)],
            Role::Form => &[(b"DA", Role::Text), (b"Fields", Role::Annotations)],
            Role::Annotation => &[
                (b"C", Role::Colour),
                (b"IC", Role::Colour),
                (b"MK", Role::Looks),
                (b"DA", Role::Text),
                (b"Kids", Role::Annotations),
            ],
            Role::Looks => &[(b"BC", Role::Colour), (b"BG", Role::Colour)],
            _ => &[],
        }
    }
}

/// Has the annotations of every page and the fields of the form state their colours in
/// `to`.
pub(super) fn recolour(editor: &mut DocumentEditor, to: DeviceSpace, report: &mut RecolourReport) {
    let catalog = Resolve::trailer(editor).get_ref(Name::ROOT);
    let pages = editor
        .page_refs()
        .into_iter()
        .map(|page| (Role::Page, page));
    let mut walk = Walk {
        editor,
        to,
        report,
        met: HashSet::new(),
    };
    for (role, object) in pages.chain(catalog.map(|catalog| (Role::Catalog, catalog))) {
        walk.stated(role, &Object::Ref(object), 0);
    }
}

struct Walk<'a> {
    editor: &'a mut DocumentEditor,
    to: DeviceSpace,
    report: &'a mut RecolourReport,
    /// The objects that were read.
    met: HashSet<u32>,
}

impl Walk<'_> {
    /// What is to stand in the place of `object`, which is read as `role`; `None` where
    /// it stands as it is. One that is an object of its own is written where it is.
    fn stated(&mut self, role: Role, object: &Object, depth: u32) -> Option<Object> {
        if depth > MAX_DEPTH {
            return None;
        }
        match object {
            Object::Ref(at) => {
                let object = self.met.insert(at.num).then(|| self.editor.get(*at))??;
                let stands = self.stated(role, &object, depth + 1)?;
                // A stream is none of these, though its dictionary may read as one.
                if self.editor.stream_bytes(*at).is_none() {
                    self.editor.put_stated(*at, stands);
                    self.report.written.push(*at);
                }
                None
            }
            Object::Dict(dict) => {
                let mut stands = None;
                for (key, role) in role.entries() {
                    let key = self.editor.intern(key);
                    let role = match (*role, key == self.editor.intern(b"IC")) {
                        (Role::Colour, true) if self.is_redaction(dict) => Role::Light,
                        (role, _) => role,
                    };
                    let entry = dict.get(key);
                    let entry = entry.and_then(|entry| self.stated(role, entry, depth + 1));
                    if let Some(entry) = entry {
                        stands
                            .get_or_insert_with(|| dict.clone())
                            .insert(key, entry);
                    }
                }
                stands.map(Object::Dict)
            }
            Object::Array(items) if role == Role::Annotations => {
                let mut stands = None;
                for (at, item) in items.iter().enumerate() {
                    let item = self.stated(Role::Annotation, item, depth + 1);
                    let place = item.and_then(|item| {
                        let stands = stands.get_or_insert_with(|| items.clone());
                        stands.get_mut(at).zip(Some(item))
                    });
                    if let Some((place, item)) = place {
                        *place = item;
                    }
                }
                stands.map(Object::Array)
            }
            Object::Array(items) if matches!(role, Role::Colour | Role::Light) => {
                let components = items
                    .iter()
                    .map(|item| self.editor.resolve(item).as_number());
                self.colour(&components.collect::<Option<Vec<f64>>>()?, role)
            }
            Object::String(text) if role == Role::Text => self.text(text),
            _ => None,
        }
    }

    /// Whether `annotation` marks what is to be redacted.
    fn is_redaction(&self, annotation: &tinker_pdf_cos::Dict) -> bool {
        let subtype = self.editor.resolve_key(annotation, Name::SUBTYPE);
        subtype.as_name() == Some(self.editor.intern(b"Redact"))
    }

    /// The array of the colour that `components` are; `None` where that stays.
    fn colour(&mut self, components: &[f64], role: Role) -> Option<Object> {
        let space = DeviceSpace::of_count(components.len()).filter(|space| *space != self.to)?;
        let colour = self.to.colour(&Light::of(space, components));
        let colour = match (role, colour.as_slice()) {
            (Role::Light, [grey]) => vec![*grey; 3],
            (Role::Light, _) => return None,
            _ => colour,
        };
        if colour == components {
            return None;
        }
        self.report.colours += 1;
        let number = |value: f64| match value.fract() == 0.0 {
            true => Object::Int(value as i64),
            false => Object::Real(value),
        };
        Some(Object::Array(colour.into_iter().map(number).collect()))
    }

    /// `text` with the colours it sets stated in the space asked for; `None` where it
    /// sets none.
    fn text(&mut self, text: &PdfString) -> Option<Object> {
        let mut colours = Colours {
            to: self.to,
            converted: 0,
        };
        let mut edits = Edits::new();
        read(Operations::new(&text.bytes), &mut edits, &mut colours);
        let bytes = edits.stream(&text.bytes).ok()?.into_owned();
        (colours.converted > 0).then(|| {
            self.report.colours += colours.converted;
            Object::String(PdfString {
                bytes,
                hex: text.hex,
            })
        })
    }
}

/// Converts what states a device colour, whatever is in force there.
struct Colours {
    to: DeviceSpace,
    converted: usize,
}

impl Filter for Colours {
    fn operation(
        &mut self,
        operation: &Operation<'_>,
        _state: Option<&GraphicsState>,
        edits: &mut Edits,
    ) {
        let stated = super::device_colour(operation).filter(|(space, _)| *space != self.to);
        if let Some((side, (space, components))) = Side::of(operation.operator).zip(stated) {
            let colour = self.to.colour(&Light::of(space, &components));
            let colour: Vec<Token> = colour.into_iter().map(Token::Number).collect();
            edits.write(&colour, side.operators(self.to)[0]);
            self.converted += 1;
        }
    }
}
