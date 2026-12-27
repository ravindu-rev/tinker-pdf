//! Which fields of a form an action is for (12.7.5.2 Table 236, 12.7.5.3 Table 238).

use std::collections::HashMap;

use super::Field;
use crate::dest::{ActionTarget, FieldSelection};
use crate::name::Name;
use crate::object::{ObjRef, Object};
use crate::resolve::Resolve;

/// What a [`FieldSelection`] is of in one form.
///
/// ```
/// # use tinker_pdf_cos::dest::{ActionTarget, FieldSelection};
/// # use tinker_pdf_cos::{fields, CosDocument};
/// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/form-fields.pdf");
/// # let document = CosDocument::open(std::fs::read(file)?)?;
/// // What a button that resets part of a form is for, one name of which is misspelled.
/// let targets = ["notes", "color"].map(|name| ActionTarget::Field(name.to_string()));
/// let fields = fields(&document);
/// let selected = FieldSelection::Only(targets.to_vec()).among(&document, &fields);
/// let names = fields.iter().zip(&selected.fields).filter(|(_, is_one)| **is_one);
/// assert!(names.map(|(field, _)| &*field.name).eq(["notes"]));
/// assert_eq!(selected.missing, [ActionTarget::Field("color".to_string())]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selected {
    /// Of each of the fields asked about, whether it is one of them.
    pub fields: Vec<bool>,
    /// What the selection lists that no field is, or is beneath, in its order.
    pub missing: Vec<ActionTarget>,
}

impl FieldSelection {
    /// Which of `fields`, the fields of the form that `doc` has, this is of.
    ///
    /// A field is listed by its own object, by that of a widget of it, or by its name, and
    /// so is one beneath a field that is listed: "all descendants of the specified fields
    /// in the field hierarchy" are among those to be sent or to be reset (Tables 237 and
    /// 239). That is said of a list of the fields to include, and holds for one of those to
    /// leave out as well, where a field that only groups others would otherwise be listed
    /// to no effect.
    ///
    /// ```
    /// # use tinker_pdf_cos::dest::{ActionTarget, FieldSelection};
    /// # use tinker_pdf_cos::{fields, CosDocument};
    /// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/form-fields.pdf");
    /// # let document = CosDocument::open(std::fs::read(file)?)?;
    /// // All the fields of a form but its notes are to be sent.
    /// let notes = ActionTarget::Field("notes".to_string());
    /// let fields = fields(&document);
    /// let sent = FieldSelection::AllBut(vec![notes]).among(&document, &fields);
    /// let names = fields.iter().zip(sent.fields).filter(|(_, is_sent)| *is_sent);
    /// assert!(names.map(|(field, _)| &*field.name).eq(["name", "agree", "colour"]));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn among<R: Resolve + ?Sized>(&self, doc: &R, fields: &[Field]) -> Selected {
        let (targets, is_listed) = match self {
            FieldSelection::All => {
                return Selected {
                    fields: vec![true; fields.len()],
                    missing: Vec::new(),
                }
            }
            FieldSelection::Only(targets) => (targets, true),
            FieldSelection::AllBut(targets) => (targets, false),
        };
        let mut listed = Listed::of(doc, targets);
        let fields = fields.iter().map(|field| listed.has(field) == is_listed);
        Selected {
            fields: fields.collect(),
            missing: listed.unmet(targets),
        }
    }
}

/// The fields that a list names, each looked for by itself and by all that is above it.
///
/// One that is met in the form is remembered as met, which tells the others apart.
struct Listed<'a, R: ?Sized> {
    doc: &'a R,
    /// The names listed, as the tree that their parts are of: the node that a part leads to
    /// from another, the first of which is the whole form.
    parts: HashMap<(usize, &'a str), usize>,
    /// Of each node, whether a name that ends there is met; `None` where none ends there.
    names: Vec<Option<bool>>,
    /// The objects listed, and whether each is met.
    objects: HashMap<ObjRef, bool>,
    /// Of the objects of the form that have been looked at, whether one listed is above
    /// them, or they are it.
    beneath: HashMap<ObjRef, bool>,
}

impl<'a, R: Resolve + ?Sized> Listed<'a, R> {
    fn of(doc: &'a R, targets: &'a [ActionTarget]) -> Listed<'a, R> {
        let mut listed = Listed {
            doc,
            parts: HashMap::new(),
            names: vec![None],
            objects: HashMap::new(),
            beneath: HashMap::new(),
        };
        for target in targets {
            match target {
                ActionTarget::Object(object) => {
                    listed.objects.insert(*object, false);
                }
                ActionTarget::Field(name) => {
                    let mut node = 0;
                    for part in name.split('.') {
                        let next = listed.names.len();
                        node = *listed.parts.entry((node, part)).or_insert(next);
                        if node == next {
                            listed.names.push(None);
                        }
                    }
                    listed.names[node] = Some(false);
                }
            }
        }
        listed
    }

    /// Whether `field` is listed or beneath one that is.
    fn has(&mut self, field: &Field) -> bool {
        let mut is_listed = false;
        let mut node = 0;
        for part in field.name.split('.') {
            // A name of the form is not kept, only looked for.
            let Some(next) = self.parts.get(&(node, part)) else {
                break;
            };
            node = *next;
            if let Some(is_met) = &mut self.names[node] {
                *is_met = true;
                is_listed = true;
            }
        }
        if self.objects.is_empty() {
            return is_listed;
        }
        for widget in &field.widgets {
            if let Some(is_met) = self.objects.get_mut(widget) {
                *is_met = true;
                is_listed = true;
            }
        }
        self.is_beneath(field.reference) || is_listed
    }

    /// Whether `field` or what is above it by its `/Parent` is an object listed.
    fn is_beneath(&mut self, field: ObjRef) -> bool {
        let mut way = Vec::new();
        let mut at = Some(field);
        let mut is_listed = false;
        while let Some(node) = at {
            if let Some(known) = self.beneath.get(&node) {
                is_listed = *known;
                break;
            }
            // Until what is above it is known, which ends a way that comes round.
            self.beneath.insert(node, false);
            way.push(node);
            let object = self.doc.get(node).ok();
            let dict = object.as_deref().and_then(Object::as_dict);
            at = dict.and_then(|dict| dict.get_ref(Name::PARENT));
        }
        for node in way.into_iter().rev() {
            if let Some(is_met) = self.objects.get_mut(&node) {
                *is_met = true;
                is_listed = true;
            }
            self.beneath.insert(node, is_listed);
        }
        is_listed
    }

    /// Those of `targets` that none of the fields asked about was.
    fn unmet(&self, targets: &[ActionTarget]) -> Vec<ActionTarget> {
        let is_unmet = |target: &&ActionTarget| match target {
            ActionTarget::Object(object) => self.objects.get(object) != Some(&true),
            ActionTarget::Field(name) => {
                let mut parts = name.split('.');
                let node = parts.try_fold(0, |node, part| self.parts.get(&(node, part)).copied());
                node.and_then(|node| self.names[node]) != Some(true)
            }
        };
        targets.iter().filter(is_unmet).cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::CosDocument;
    use crate::form::fields;

    /// A form of `person.name`, `person.home.town` with two widgets, `personal`, and one that
    /// is of no name in a group of none, whose `/Parent` comes round.
    fn form() -> CosDocument {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R 9 0 R 10 0 R] >> >>",
            "<< /Type /Pages /Count 1 /Kids [3 0 R] >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 10 10] >>",
            "<< /T (person) /Kids [5 0 R 6 0 R] >>",
            "<< /T (name) /FT /Tx /Parent 4 0 R >>",
            "<< /T (home.town) /FT /Tx /Parent 4 0 R /Kids [7 0 R 8 0 R] >>",
            "<< /Subtype /Widget /Parent 6 0 R >>",
            "<< /Subtype /Widget /Parent 6 0 R >>",
            "<< /T (personal) /FT /Tx >>",
            "<< /Parent 10 0 R /Kids [11 0 R] >>",
            "<< /FT /Tx /Parent 10 0 R >>",
        ];
        let mut out = String::from("%PDF-1.7\n");
        for (at, object) in objects.iter().enumerate() {
            out += &format!("{} 0 obj\n{object}\nendobj\n", at + 1);
        }
        out += "trailer\n<< /Size 12 /Root 1 0 R >>\n%%EOF\n";
        CosDocument::open(out.into_bytes()).expect("it opens")
    }

    #[test]
    fn a_field_is_listed_by_itself_a_widget_its_name_or_what_is_above_it() {
        let doc = form();
        let fields = fields(&doc);
        let names: Vec<_> = fields.iter().map(|field| field.name.as_str()).collect();
        assert_eq!(names, ["person.name", "person.home.town", "personal", ""]);

        let object = |number| ActionTarget::Object(ObjRef::new(number, 0));
        let named = |name: &str| ActionTarget::Field(name.to_owned());
        let of = |targets: &[ActionTarget]| {
            let only = FieldSelection::Only(targets.to_vec()).among(&doc, &fields);
            let but = FieldSelection::AllBut(targets.to_vec()).among(&doc, &fields);
            assert_eq!(but.missing, only.missing);
            let others: Vec<_> = but.fields.iter().map(|is_in| !is_in).collect();
            assert_eq!(others, only.fields);
            let places = only.fields.iter().enumerate();
            let places = places.filter(|(_, is_in)| **is_in).map(|(at, _)| at);
            (places.collect::<Vec<_>>(), only.missing)
        };
        let all = FieldSelection::All.among(&doc, &fields);
        assert_eq!((all.fields, all.missing), (vec![true; 4], vec![]));

        for (target, places) in [
            (object(5), vec![0]),
            (object(8), vec![1]),
            (object(4), vec![0, 1]),
            (object(10), vec![3]),
            (named("person"), vec![0, 1]),
            (named("person.home"), vec![1]),
            (named("person.home.town"), vec![1]),
            (named("personal"), vec![2]),
            (named(""), vec![3]),
        ] {
            assert_eq!(
                of(std::slice::from_ref(&target)),
                (places, vec![]),
                "{target:?}"
            );
        }
        for target in [
            named("pers"),
            named("name"),
            named("person."),
            named("person.name.first"),
            object(3),
            object(99),
        ] {
            assert_eq!(of(std::slice::from_ref(&target)), (vec![], vec![target]));
        }
        assert_eq!(of(&[]), (vec![], vec![]));
        let several = [
            object(99),
            named("person.name"),
            named("nobody"),
            object(7),
            object(9),
        ];
        let missing = vec![object(99), named("nobody")];
        assert_eq!(of(&several), (vec![0, 1, 2], missing));
    }
}
