//! The structure tree of a document changed (14.7): an element added, taken out, moved or
//! given another type, each edit leaving the tree as whole as it was.
//!
//! What is said of an element stands in more places than one, and an edit writes all of them:
//! the `/K` of the element that has it and its own `/P` (14.7.2); the parent tree, by which
//! what is drawn on a page finds its element (14.7.4.4); the tree of identifiers, and the
//! header cells that a cell names by them (14.7.2, 14.8.5.7). What an element has from those
//! above it, the page that its content is on and its language (14.9.2), it says for itself
//! once another is above it that does not say the same.
//!
//! An edit is refused, and changes nothing, where the tree would be none any more, an element
//! being in itself, or where an element would be in one that has none of its type: the
//! content models of 14.8.4, and an annotation in an element that is for its kind, by the
//! rules that a document is held to for them ([`crate::Document::validate_pdfua`]; ISO 14289-1
//! 7.2, 7.4.4 and 7.18). A type is one that the standard has, or one that the document maps to
//! one. What was not right before may stay so: it is what an edit adds that is judged.
//!
//! Feature documentation: `docs/features/editing.md`, *A structure tree edited*.
//!
//! # A tree, put right
//!
//! A line that is a heading and was called a paragraph, and both under a
//! section of their own:
//!
//! ```
//! # use tinker_pdf::Tag;
//! # let mut builder = tinker_pdf::DocumentBuilder::new();
//! # builder.add_base_font(b"F1", b"Helvetica");
//! # builder.add_page(300.0, 200.0, |page| {
//! #     page.tagged_with(&Tag::new(b"P"), |page| {
//! #         page.text(b"F1", 12.0, 20.0, 170.0, "Rates")
//! #     });
//! #     page.tagged_with(&Tag::new(b"P"), |page| {
//! #         page.text(b"F1", 12.0, 20.0, 140.0, "Water is 31.20.")
//! #     });
//! # });
//! # let document = tinker_pdf::Document::open(builder.finish())?;
//! use tinker_pdf::structure_edit::{self, ElementPlace, ElementRole};
//! use tinker_pdf::{Document, WriteOptions};
//!
//! let tree = document.structure().ok_or("it is tagged")?;
//! let there: Vec<_> = tree.elements().iter().filter_map(|one| one.reference).collect();
//! let [whole, title, paragraph] = there[..] else { return Err("it has three elements")? };
//! let mut editor = document.editor();
//! structure_edit::set_role(&mut editor, title, &ElementRole::new("H1"))?;
//! let last = ElementPlace::last_in(Some(whole));
//! let section = structure_edit::add(&mut editor, &last, &ElementRole::new("Sect"))?;
//! for element in [title, paragraph] {
//!     structure_edit::move_to(&mut editor, element, &ElementPlace::last_in(Some(section)))?;
//! }
//!
//! let changed = Document::open(editor.save(&WriteOptions::default()))?;
//! let tree = changed.structure().ok_or("it is tagged")?;
//! let types: Vec<&str> = tree.elements().iter().map(|one| one.standard_type.as_str()).collect();
//! assert_eq!(types, ["Document", "Sect", "H1", "P"]);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! An element is taken out, and what is in it takes its place or goes with it.
//! What is seen on a page does not go so, for it would be in no element then:
//!
//! ```
//! # use tinker_pdf::Tag;
//! # let mut builder = tinker_pdf::DocumentBuilder::new();
//! # builder.add_base_font(b"F1", b"Helvetica");
//! # builder.add_page(300.0, 200.0, |page| {
//! #     page.tagged_with(&Tag::new(b"Sect"), |page| {
//! #         page.tagged_with(&Tag::new(b"H1"), |page| {
//! #             page.text(b"F1", 12.0, 20.0, 170.0, "Rates")
//! #         });
//! #         page.tagged_with(&Tag::new(b"P"), |page| {
//! #             page.text(b"F1", 12.0, 20.0, 140.0, "Water")
//! #         });
//! #     });
//! # });
//! # let document = tinker_pdf::Document::open(builder.finish())?;
//! use tinker_pdf::structure_edit::{self, RemovedKids, StructureEditError};
//!
//! let tree = document.structure().ok_or("it is tagged")?;
//! let of = |kind: &str| tree.elements().into_iter().find(|one| one.standard_type == kind);
//! let section = of("Sect").and_then(|one| one.reference).ok_or("a section")?;
//! let paragraph = of("P").and_then(|one| one.reference).ok_or("a paragraph")?;
//! let mut editor = document.editor();
//! structure_edit::remove(&mut editor, section, RemovedKids::Kept)?;
//! let mut refused = |element, kids| structure_edit::remove(&mut editor, element, kids).err();
//! let why = StructureEditError::HasContent(paragraph);
//! assert_eq!(refused(paragraph, RemovedKids::Removed), Some(why));
//! let why = StructureEditError::NotInTree(section);
//! assert_eq!(refused(section, RemovedKids::Kept), Some(why));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt;

use tinker_pdf_cos::{
    decode_text_string, Dict, DocumentEditor, Name, ObjRef, Object, PdfString, Resolve,
    MATHML_NAMESPACE, PDF_2_0_NAMESPACE, STANDARD_STRUCTURE_TYPES,
};

use crate::content_filter::without;
use crate::pdfa::FindingKind;
use crate::pdfua::annotations::enclosing_type;
use crate::pdfua::structure::{against_kids, against_parent, has_elements_alone, ROOT};
use crate::structure::repair::{forget_elements, kind_of};
use crate::structure::{read_role_map, MAX_KIDS, MAX_STRUCTURE_DEPTH, MAX_STRUCTURE_ELEMENTS};

/// Where in the tree an element goes ([`add`], [`move_to`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ElementPlace {
    /// The element that it is in; `None` for the tree itself, its root.
    pub parent: Option<ObjRef>,
    /// Which of the kids there it is before, elements and content counted together as
    /// [`StructElement::kids`](crate::StructElement::kids) lists them. It comes after all of
    /// them where there are no more than this. One that is moved is not counted itself.
    pub at: usize,
}

impl ElementPlace {
    /// After all that `parent` has.
    #[must_use]
    pub fn last_in(parent: Option<ObjRef>) -> ElementPlace {
        let at = usize::MAX;
        ElementPlace { parent, at }
    }
}

/// What an element is: its type (14.8.4), and the namespace that has the type.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ElementRole {
    /// The type: `P`, or one that the document's role map makes a standard one.
    pub kind: String,
    /// The namespace of the type, by its URI (ISO 32000-2, Table 356): one that the document
    /// has. `None` for a type of none, which is one of PDF 1.7's.
    pub namespace: Option<String>,
}

impl ElementRole {
    /// The type `kind`, of no namespace.
    #[must_use]
    pub fn new(kind: &str) -> ElementRole {
        ElementRole {
            kind: kind.to_owned(),
            namespace: None,
        }
    }
}

/// What becomes of what is in an element that is taken out ([`remove`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RemovedKids {
    /// It takes the place of the element, in the one that had that: elements, and content,
    /// which the parent tree then says is of that one.
    #[default]
    Kept,
    /// It goes with the element. That is refused where some of it is content, which would be
    /// of no element then, and is on its page all the same.
    Removed,
}

/// Why an edit of the structure tree was not made. Nothing is changed then.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum StructureEditError {
    /// The document has no structure tree, or one whose root is no object of its own, which no
    /// element could name (14.7.2).
    ///
    /// Remedy: have the program that made the document tag it: there is no tree
    /// to edit.
    NoStructure,
    /// This is no element of the tree: it is nothing of the kind, or what it says that it is
    /// in does not have it, which [`crate::structure::repair`] mends.
    ///
    /// Remedy: name an element that the tree has. Where its `/P` is wrong, mend
    /// the tree first with `structure::repair`.
    NotInTree(ObjRef),
    /// The element would be in itself.
    ///
    /// Remedy: put the element somewhere that is not in it.
    Cycle(ObjRef),
    /// Elements would be deeper in one another than are read.
    ///
    /// Remedy: put the element higher up in the tree.
    TooDeep,
    /// An element would have more kids than are read of one, or has more in it than is read.
    ///
    /// Remedy: put a section between the element and what it is to hold.
    TooMany,
    /// The document has no namespace of this URI.
    ///
    /// Remedy: add the namespace first, or name one that the document has.
    NoNamespace(String),
    /// Nothing says what an element of this type is: it is none that the standard has, and the
    /// document maps it to none.
    ///
    /// Remedy: map the type to a standard one first, or use a standard one.
    NoRole(ElementRole),
    /// The tree would have an element where its type does not belong, or without one that it
    /// belongs with: what [`crate::Document::validate_pdfua`] would find.
    ///
    /// Remedy: put the element where its type belongs, as a row in a table
    /// (14.8.4).
    NotAdmitted(FindingKind),
    /// Content would be in the root of the tree, or in an element of this standard type, which
    /// has elements in it and nothing else.
    ///
    /// Remedy: put the content into an element that holds text, as a `P`, and
    /// that into this one.
    ContentNotAdmitted(String),
    /// Something in the element is content.
    ///
    /// Remedy: move the content into another element first, or make it an
    /// artifact.
    HasContent(ObjRef),
}

impl fmt::Display for StructureEditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StructureEditError::NoStructure => f.write_str("the document has no structure tree"),
            StructureEditError::NotInTree(object) => {
                write!(f, "{object} is no element of the structure tree")
            }
            StructureEditError::Cycle(element) => write!(f, "{element} would be in itself"),
            StructureEditError::TooDeep => {
                write!(f, "elements would be more than {MAX_STRUCTURE_DEPTH} deep")
            }
            StructureEditError::TooMany => {
                f.write_str("an element would have more in it than is read")
            }
            StructureEditError::NoNamespace(uri) => {
                write!(f, "the document has no namespace {uri:?}")
            }
            StructureEditError::NoRole(role) => {
                write!(f, "nothing says what a {:?} is", role.kind)
            }
            StructureEditError::NotAdmitted(finding) => match finding {
                FindingKind::StructureParentNotAdmitted { element, parent } => {
                    write!(f, "a {element} does not belong in a {parent}")
                }
                FindingKind::StructureKidNotAdmitted { element, kid } => {
                    write!(f, "a {element} has no {kid} in it")
                }
                FindingKind::StructureKidRepeated { element, kid, .. } => {
                    write!(f, "a {element} has one {kid} and no more")
                }
                FindingKind::TableBodyMissing { beside } => {
                    write!(f, "a table that has a {beside} has a TBody")
                }
                FindingKind::CaptionMisplaced { element } => {
                    write!(f, "a caption is at an end of its {element}")
                }
                FindingKind::AnnotationNotEnclosed {
                    subtype, expected, ..
                } => write!(f, "a {subtype} annotation belongs in a {expected}"),
                other => write!(f, "{other:?}"),
            },
            StructureEditError::ContentNotAdmitted(kind) => {
                write!(f, "a {kind} has no content of its own")
            }
            StructureEditError::HasContent(element) => {
                write!(f, "there is content of a page in {element}")
            }
        }
    }
}

impl std::error::Error for StructureEditError {}

/// Adds an element with nothing in it, of the type `role`, at `place`. Returns it.
///
/// # Errors
///
/// [`StructureEditError`], with nothing changed.
pub fn add(
    editor: &mut DocumentEditor,
    place: &ElementPlace,
    role: &ElementRole,
) -> Result<ObjRef, StructureEditError> {
    let _entry = editor.enter("structure_edit::add");
    let tree = Tree::of(editor)?;
    let role = tree.role(editor, role)?;
    let parent = place.parent.unwrap_or(tree.root);
    let above = tree.above(editor, parent)?;
    if above.len() >= MAX_STRUCTURE_DEPTH as usize {
        return Err(StructureEditError::TooDeep);
    }
    let held = tree.held(editor, parent)?;
    let mut kids = held.kids.clone();
    let at = placed(&kids, place.at);
    let element = ObjRef::new(0, 0);
    let kid = Kid {
        entry: Object::Ref(element),
        is: Is::Element(role.is.clone()),
    };
    kids.insert(at, kid);
    held.admits(&kids)?;

    let element = editor.allocate();
    if let Some(kid) = kids.get_mut(at) {
        kid.entry = Object::Ref(element);
    }
    let mut dict = Dict::new();
    dict.insert(Name::TYPE, Object::Name(editor.intern(b"StructElem")));
    role.put_in(editor, &mut dict);
    dict.insert(editor.intern(b"P"), Object::Ref(parent));
    editor.put(element, Object::Dict(dict));
    held.put(editor, kids);
    Ok(element)
}

/// Gives `element` the type `role`. What is in it stays, and so do its attributes, of which
/// those of a type that it no longer is say nothing.
///
/// # Errors
///
/// [`StructureEditError`], with nothing changed.
pub fn set_role(
    editor: &mut DocumentEditor,
    element: ObjRef,
    role: &ElementRole,
) -> Result<(), StructureEditError> {
    let _entry = editor.enter("structure_edit::set_role");
    let tree = Tree::of(editor)?;
    let role = tree.role(editor, role)?;
    let (above, _) = tree.of_element(editor, element)?;
    let own = tree.held(editor, element)?;
    let changed = Held {
        kind: role.is.clone(),
        ..own.clone()
    };
    changed.admits_after(&own, &own.kids)?;
    let parent = tree.held(editor, above)?;
    let mut kids = parent.kids.clone();
    if let Some(kid) = kids.iter_mut().find(|kid| kid.is_of(editor, element)) {
        kid.is = Is::Element(role.is.clone());
    }
    parent.admits(&kids)?;

    let mut dict = without(&own.dict, editor.intern(b"NS"));
    role.put_in(editor, &mut dict);
    editor.put_stated(element, Object::Dict(dict));
    Ok(())
}

/// Moves `element`, with all that is in it, to `place`. Its content is its own there as it was:
/// the page it is on and its language are said of the element where they were said only of what
/// it was in, and something else is said of where it goes.
///
/// # Errors
///
/// [`StructureEditError`], with nothing changed.
pub fn move_to(
    editor: &mut DocumentEditor,
    element: ObjRef,
    place: &ElementPlace,
) -> Result<(), StructureEditError> {
    let _entry = editor.enter("structure_edit::move_to");
    let tree = Tree::of(editor)?;
    let (from, _) = tree.of_element(editor, element)?;
    let to = place.parent.unwrap_or(tree.root);
    let above = tree.above(editor, to)?;
    if to == element || above.contains(&element) {
        return Err(StructureEditError::Cycle(element));
    }
    let within = tree.within(editor, element);
    if above.len() + 1 + within.height > MAX_STRUCTURE_DEPTH as usize {
        return Err(StructureEditError::TooDeep);
    }
    if !within.is_whole {
        return Err(StructureEditError::TooMany);
    }
    let source = tree.held(editor, from)?;
    let mut left = source.kids.clone();
    let was = left.iter().position(|kid| kid.is_of(editor, element));
    let kid = left.remove(was.ok_or(StructureEditError::NotInTree(element))?);
    let target = tree.held(editor, to)?;
    let mut kids = match to == from {
        true => left.clone(),
        false => {
            source.admits(&left)?;
            target.kids.clone()
        }
    };
    kids.insert(placed(&kids, place.at), kid);
    target.admits(&kids)?;

    let mut dict = dictionary(editor, element).unwrap_or_default();
    for said in [Said::Page, Said::Language] {
        let had = tree.said(editor, element, said);
        let has = tree.said(editor, to, said);
        if dict.get(said.key(editor)).is_none() && had != has {
            // A language that nothing says is unknown, which an empty one says (14.9.2.2).
            let unknown = || Object::String(PdfString::literal(Vec::new()));
            let had = had.or_else(|| (said == Said::Language).then(unknown));
            if let Some(had) = had {
                dict.insert(said.key(editor), had);
            }
        }
    }
    dict.insert(editor.intern(b"P"), Object::Ref(to));
    editor.put_stated(element, Object::Dict(dict));
    if to != from {
        source.put(editor, left);
    }
    target.put(editor, kids);
    Ok(())
}

/// Takes `element` out of the tree, and does with what is in it as `kids` says.
///
/// What the document says of the element by its identifier goes with it: a cell whose header it
/// was names it no longer.
///
/// # Errors
///
/// [`StructureEditError`], with nothing changed.
pub fn remove(
    editor: &mut DocumentEditor,
    element: ObjRef,
    kids: RemovedKids,
) -> Result<(), StructureEditError> {
    let _entry = editor.enter("structure_edit::remove");
    let tree = Tree::of(editor)?;
    let (parent, at) = tree.of_element(editor, element)?;
    let own = tree.held(editor, element)?;
    let held = tree.held(editor, parent)?;
    let mut left = held.kids.clone();
    left.remove(at);
    let mut gone = vec![element];
    let mut claimed = BTreeSet::new();
    let mut kept = Vec::new();
    match kids {
        RemovedKids::Removed => {
            let within = tree.within(editor, element);
            if within.has_content {
                return Err(StructureEditError::HasContent(element));
            }
            if !within.is_whole {
                return Err(StructureEditError::TooMany);
            }
            gone = within.elements;
        }
        RemovedKids::Kept => {
            let page = |of| tree.said(editor, of, Said::Page);
            let (had, has) = (page(element), page(parent));
            for kid in &own.kids {
                let mut kid = kid.clone();
                if kid.is_content() {
                    claimed.extend(claim_of(editor, &kid.entry, had.as_ref()));
                    if had != has {
                        kid.entry = on_page(editor, &kid.entry, had.as_ref());
                    }
                }
                kept.push(kid);
            }
            left.splice(at..at, kept.iter().cloned());
        }
    }
    held.admits(&left)?;

    // What the element says for those in it they say themselves.
    let language = Said::Language.key(editor);
    let (had, has) = (
        tree.said(editor, element, Said::Language),
        tree.said(editor, parent, Said::Language),
    );
    let page = tree.said(editor, element, Said::Page);
    let above = tree.said(editor, parent, Said::Page);
    for kid in &kept {
        let elements = matches!(kid.is, Is::Element(_));
        let kid = editor.object_named(&kid.entry).filter(|_| elements);
        let Some((kid, mut dict)) = kid.and_then(|kid| Some((kid, dictionary(editor, kid)?)))
        else {
            continue;
        };
        dict.insert(editor.intern(b"P"), Object::Ref(parent));
        if let Some(had) = had.clone().filter(|_| had != has) {
            if dict.get(language).is_none() {
                dict.insert(language, had);
            }
        }
        let key = Said::Page.key(editor);
        if let Some(page) = page.clone().filter(|_| page != above) {
            if dict.get(key).is_none() {
                dict.insert(key, page);
            }
        }
        editor.put_stated(kid, Object::Dict(dict));
    }
    held.put(editor, left);
    editor.claim_content(&claimed, parent);
    let ids = gone.iter().filter_map(|element| {
        let dict = dictionary(editor, *element)?;
        let id = editor.resolve_key(&dict, editor.intern(b"ID"));
        id.as_string().map(|id| id.bytes.to_vec())
    });
    let ids: HashSet<Vec<u8>> = ids.collect();
    editor.forget_identifiers(&gone, &ids);
    forget_elements(editor, &gone, &ids);
    for element in gone {
        editor.delete(element);
    }
    Ok(())
}

/// What an entry of a `/K` is.
#[derive(Clone, Debug, PartialEq)]
enum Is {
    /// An element, of this standard type.
    Element(String),
    /// Marked content of a page, or an object on it that may be in any element.
    Content,
    /// An annotation of this subtype, which belongs in an element of the type beside it.
    Annotation(String, &'static str),
    /// Nothing that is listed.
    Nothing,
}

#[derive(Clone, Debug)]
struct Kid {
    entry: Object,
    is: Is,
}

impl Kid {
    fn is_content(&self) -> bool {
        matches!(self.is, Is::Content | Is::Annotation(..))
    }

    fn is_of(&self, editor: &DocumentEditor, element: ObjRef) -> bool {
        editor.object_named(&self.entry) == Some(element)
    }
}

/// The place among `kids` that is before the `at`th of those that are listed.
fn placed(kids: &[Kid], at: usize) -> usize {
    let listed = kids.iter().enumerate();
    let mut listed = listed.filter(|(_, kid)| kid.is != Is::Nothing);
    listed.nth(at).map_or(kids.len(), |(place, _)| place)
}

/// The dictionary that is the object `at`.
fn dictionary(editor: &DocumentEditor, at: ObjRef) -> Option<Dict> {
    editor.get(at)?.as_dict().cloned()
}

/// An element, or the root, with what is in it.
#[derive(Clone)]
struct Held {
    at: ObjRef,
    dict: Dict,
    /// Its standard type.
    kind: String,
    kids: Vec<Kid>,
}

impl Held {
    /// Whether it may have `kids` in the place of its own.
    fn admits(&self, kids: &[Kid]) -> Result<(), StructureEditError> {
        self.admits_after(self, kids)
    }

    /// [`Held::admits`] of one that was `before`.
    fn admits_after(&self, before: &Held, kids: &[Kid]) -> Result<(), StructureEditError> {
        if kids.len() > MAX_KIDS {
            return Err(StructureEditError::TooMany);
        }
        let own = before.against(&before.kids);
        let is_new = |one: &(FindingKind, usize)| !own.iter().any(|known| is_no_less(known, one));
        if let Some((finding, _)) = self.against(kids).into_iter().find(is_new) {
            return Err(StructureEditError::NotAdmitted(finding));
        }
        let content = |kids: &[Kid]| kids.iter().filter(|kid| kid.is_content()).count();
        let had = match has_elements_alone(&before.kind) {
            true => content(&before.kids),
            false => 0,
        };
        if has_elements_alone(&self.kind) && content(kids) > had {
            return Err(StructureEditError::ContentNotAdmitted(self.kind.clone()));
        }
        Ok(())
    }

    /// What there is against `kids` being in it, for them and for it, and for how many of them
    /// each is so.
    fn against(&self, kids: &[Kid]) -> Vec<(FindingKind, usize)> {
        let kinds = kids.iter().filter_map(|kid| match &kid.is {
            Is::Element(kind) => Some(kind.as_str()),
            _ => None,
        });
        let kinds: Vec<&str> = kinds.collect();
        let mut elements: BTreeMap<&str, usize> = BTreeMap::new();
        for kind in &kinds {
            *elements.entry(kind).or_default() += 1;
        }
        let of_them = elements.iter();
        let of_them = of_them.filter_map(|(kind, n)| Some((against_parent(kind, &self.kind)?, *n)));
        let mut against: Vec<(FindingKind, usize)> = of_them.collect();
        for finding in against_kids(&self.kind, &kinds) {
            let n = match &finding {
                FindingKind::StructureKidNotAdmitted { kid, .. }
                | FindingKind::StructureKidRepeated { kid, .. } => elements.get(kid.as_str()),
                _ => None,
            };
            against.push((finding, n.copied().unwrap_or(1)));
        }

        let mut annotations: BTreeMap<(&str, &str), usize> = BTreeMap::new();
        for kid in kids {
            if let Is::Annotation(subtype, expected) = &kid.is {
                if *expected != self.kind {
                    *annotations.entry((subtype, expected)).or_default() += 1;
                }
            }
        }
        for ((subtype, expected), n) in annotations {
            let finding = FindingKind::AnnotationNotEnclosed {
                subtype: subtype.to_owned(),
                expected: expected.to_owned(),
                enclosing: Some(self.kind.clone()),
            };
            against.push((finding, n));
        }
        against
    }

    /// Writes `kids` as its own.
    fn put(&self, editor: &mut DocumentEditor, kids: Vec<Kid>) {
        let key = editor.intern(b"K");
        // What stands in the dictionary now, which an edit may have written since.
        let dict = dictionary(editor, self.at).unwrap_or_else(|| self.dict.clone());
        let mut dict = without(&dict, key);
        let kids: Vec<Object> = kids.into_iter().map(|kid| kid.entry).collect();
        if !kids.is_empty() {
            dict.insert(key, Object::Array(kids));
        }
        editor.put_stated(self.at, Object::Dict(dict));
    }
}

/// Whether `known` is what `finding` is, and of no fewer.
fn is_no_less(known: &(FindingKind, usize), finding: &(FindingKind, usize)) -> bool {
    let is_one = match (&known.0, &finding.0) {
        // Which of them says how many there are.
        (
            FindingKind::StructureKidRepeated { element, kid, .. },
            FindingKind::StructureKidRepeated {
                element: of,
                kid: again,
                ..
            },
        ) => element == of && kid == again,
        // It is where it is by what it is in, which may be another type than it was.
        (
            FindingKind::AnnotationNotEnclosed { subtype, .. },
            FindingKind::AnnotationNotEnclosed { subtype: again, .. },
        ) => subtype == again,
        (known, finding) => known == finding,
    };
    is_one && finding.1 <= known.1
}

/// A type that an element is given.
struct Role {
    name: Name,
    namespace: Option<ObjRef>,
    /// The standard type that it is.
    is: String,
}

impl Role {
    fn put_in(&self, editor: &DocumentEditor, dict: &mut Dict) {
        dict.insert(editor.intern(b"S"), Object::Name(self.name));
        if let Some(namespace) = self.namespace {
            dict.insert(editor.intern(b"NS"), Object::Ref(namespace));
        }
    }
}

/// Something that an element says for all that is in it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Said {
    Page,
    Language,
}

impl Said {
    fn key(self, editor: &DocumentEditor) -> Name {
        match self {
            Said::Page => editor.intern(b"Pg"),
            Said::Language => editor.intern(b"Lang"),
        }
    }
}

/// What is in an element, itself with it.
struct Within {
    elements: Vec<ObjRef>,
    /// How many are in one another, itself not counted.
    height: usize,
    has_content: bool,
    /// Whether all of it was gone through.
    is_whole: bool,
}

/// The tree that is edited.
struct Tree {
    root: ObjRef,
    /// Its `/RoleMap`.
    roles: BTreeMap<Vec<u8>, Vec<u8>>,
}

impl Tree {
    fn of(editor: &DocumentEditor) -> Result<Tree, StructureEditError> {
        let root = editor.catalog().and_then(|catalog| {
            let root = catalog.get(editor.intern(b"StructTreeRoot"))?;
            let root = editor.object_named(root)?;
            Some((root, dictionary(editor, root)?))
        });
        let (root, dict) = root.ok_or(StructureEditError::NoStructure)?;
        let roles = read_role_map(editor, &dict);
        Ok(Tree { root, roles })
    }

    /// What `element` is in, from the one that has it to the root: nothing for the root.
    fn above(
        &self,
        editor: &DocumentEditor,
        element: ObjRef,
    ) -> Result<Vec<ObjRef>, StructureEditError> {
        let mut above = Vec::new();
        let mut at = element;
        while at != self.root {
            let parent = self.parent_of(editor, at).map(|(parent, _)| parent);
            let parent = parent.filter(|_| above.len() <= MAX_STRUCTURE_DEPTH as usize);
            at = parent.ok_or(StructureEditError::NotInTree(element))?;
            above.push(at);
        }
        Ok(above)
    }

    /// The one that has `element`, and at which place among its entries.
    fn parent_of(&self, editor: &DocumentEditor, element: ObjRef) -> Option<(ObjRef, usize)> {
        let dict = dictionary(editor, element)?;
        let parent = editor.object_named(dict.get(editor.intern(b"P"))?)?;
        let entries = entries_of(editor, &dictionary(editor, parent)?);
        let mut entries = entries.iter();
        let at = entries.position(|entry| editor.object_named(entry) == Some(element))?;
        Some((parent, at))
    }

    /// [`Tree::parent_of`] of an element that is in the tree, which its root is not.
    fn of_element(
        &self,
        editor: &DocumentEditor,
        element: ObjRef,
    ) -> Result<(ObjRef, usize), StructureEditError> {
        self.above(editor, element)?;
        let parent = self.parent_of(editor, element);
        let parent = parent.filter(|_| element != self.root);
        parent.ok_or(StructureEditError::NotInTree(element))
    }

    fn held(&self, editor: &DocumentEditor, at: ObjRef) -> Result<Held, StructureEditError> {
        let dict = dictionary(editor, at).ok_or(StructureEditError::NotInTree(at))?;
        let entries = entries_of(editor, &dict).into_iter();
        let kids = entries.map(|entry| Kid {
            is: self.what(editor, &entry),
            entry,
        });
        let kids = kids.collect();
        let kind = match at == self.root {
            true => ROOT.to_owned(),
            false => self.kind(editor, &dict),
        };
        Ok(Held {
            at,
            dict,
            kind,
            kids,
        })
    }

    /// The standard type of the element `dict`.
    fn kind(&self, editor: &DocumentEditor, dict: &Dict) -> String {
        let kind = kind_of(editor, dict, &self.roles);
        String::from_utf8_lossy(&kind).into_owned()
    }

    fn what(&self, editor: &DocumentEditor, entry: &Object) -> Is {
        let object = editor.resolve(entry);
        if object
            .as_int()
            .is_some_and(|mcid| u32::try_from(mcid).is_ok())
        {
            return Is::Content;
        }
        let Some(dict) = object.as_dict() else {
            return Is::Nothing;
        };
        let kind = editor.resolve_key(dict, Name::TYPE).as_name();
        let is = |name: &[u8]| kind == Some(editor.intern(name));
        let is_content = if is(b"MCR") {
            let mcid = editor.resolve_key(dict, editor.intern(b"MCID"));
            mcid.as_int()
                .is_some_and(|mcid| u32::try_from(mcid).is_ok())
        } else if is(b"OBJR") {
            let object = dict.get(editor.intern(b"Obj"));
            let object = object.and_then(|object| editor.object_named(object));
            if let Some((subtype, expected)) = object.and_then(|at| annotation(editor, at)) {
                return Is::Annotation(subtype, expected);
            }
            object.is_some()
        } else {
            return Is::Element(self.kind(editor, dict));
        };
        match is_content {
            true => Is::Content,
            false => Is::Nothing,
        }
    }

    /// What is in `element`.
    fn within(&self, editor: &DocumentEditor, element: ObjRef) -> Within {
        let mut within = Within {
            elements: Vec::new(),
            height: 0,
            has_content: false,
            is_whole: true,
        };
        let mut known = HashSet::from([element]);
        let mut open = vec![(Object::Ref(element), 0)];
        let mut gone_through = 0;
        while let Some((entry, depth)) = open.pop() {
            gone_through += 1;
            if gone_through > MAX_STRUCTURE_ELEMENTS || depth > MAX_STRUCTURE_DEPTH as usize {
                within.is_whole = false;
                within.height = within.height.max(depth);
                break;
            }
            let at = editor.object_named(&entry);
            within.elements.extend(at);
            within.height = within.height.max(depth);
            let object = editor.resolve(&entry);
            let Some(dict) = object.as_dict() else {
                continue;
            };
            for entry in entries_of(editor, dict) {
                match self.what(editor, &entry) {
                    Is::Content | Is::Annotation(..) => within.has_content = true,
                    Is::Nothing => {}
                    Is::Element(_) => {
                        let at = editor.object_named(&entry);
                        if at.is_none_or(|at| known.insert(at)) {
                            open.push((entry, depth + 1));
                        }
                    }
                }
            }
        }
        within
    }

    /// What `element` says of `said`, or the nearest above it that says something.
    fn said(&self, editor: &DocumentEditor, element: ObjRef, said: Said) -> Option<Object> {
        let key = said.key(editor);
        let mut at = element;
        for _ in 0..=MAX_STRUCTURE_DEPTH {
            let dict = dictionary(editor, at)?;
            let own = dict.get(key).filter(|own| !editor.resolve(own).is_null());
            if let Some(own) = own {
                return Some(match said {
                    Said::Page => Object::Ref(editor.object_named(own)?),
                    Said::Language => (*editor.resolve(own)).clone(),
                });
            }
            if at == self.root {
                break;
            }
            at = editor.object_named(dict.get(editor.intern(b"P"))?)?;
        }
        let catalog = editor.catalog().filter(|_| said == Said::Language)?;
        let whole = editor.resolve_key(&catalog, key);
        (!whole.is_null()).then(|| (*whole).clone())
    }

    /// What `role` is in this document.
    fn role(
        &self,
        editor: &DocumentEditor,
        role: &ElementRole,
    ) -> Result<Role, StructureEditError> {
        let none = || StructureEditError::NoRole(role.clone());
        if role.kind.is_empty() || role.kind.contains('\0') {
            return Err(none());
        }
        let namespace = match &role.namespace {
            Some(uri) => Some(
                self.namespace(editor, uri)
                    .ok_or_else(|| StructureEditError::NoNamespace(uri.clone()))?,
            ),
            None => None,
        };
        let name = editor.intern(role.kind.as_bytes());
        let mut dict = Dict::new();
        let mut asked = Role {
            name,
            namespace,
            is: String::new(),
        };
        asked.put_in(editor, &mut dict);
        asked.is = self.kind(editor, &dict);
        // The types of PDF 2.0's own namespace, and MathML's, are in no list at hand.
        let own = role.namespace.as_deref();
        let is_of_another =
            own.is_some_and(|own| [PDF_2_0_NAMESPACE, MATHML_NAMESPACE].contains(&own));
        let is_standard = STANDARD_STRUCTURE_TYPES.contains(&asked.is.as_str());
        (is_standard || is_of_another)
            .then_some(asked)
            .ok_or_else(none)
    }

    /// The dictionary of the namespace `uri` among the tree's own (ISO 32000-2, Table 356).
    fn namespace(&self, editor: &DocumentEditor, uri: &str) -> Option<ObjRef> {
        let root = dictionary(editor, self.root)?;
        let listed = editor.resolve_key(&root, editor.intern(b"Namespaces"));
        let mut listed = listed.as_array()?.iter().take(MAX_KIDS);
        listed.find_map(|entry| {
            let at = editor.object_named(entry)?;
            let dict = dictionary(editor, at)?;
            let own = editor.resolve_key(&dict, editor.intern(b"NS"));
            (decode_text_string(&own.as_string()?.bytes) == uri).then_some(at)
        })
    }
}

/// The subtype of the annotation that is the object `at`, and the type of the element that it
/// belongs in: nothing for one that belongs in none, for one that is hidden, which no rule is
/// about, and for what is no annotation.
fn annotation(editor: &DocumentEditor, at: ObjRef) -> Option<(String, &'static str)> {
    let dict = dictionary(editor, at)?;
    let subtype = editor.resolve_key(&dict, Name::SUBTYPE).as_name()?;
    let subtype = editor.name_bytes(subtype)?;
    let flags = editor.resolve_key(&dict, editor.intern(b"F")).as_int();
    let is_hidden = flags.is_some_and(|flags| flags & 2 != 0);
    let expected = enclosing_type(&subtype).filter(|_| !is_hidden)?;
    Some((String::from_utf8_lossy(&subtype).into_owned(), expected))
}

/// The entries of the `/K` of `dict`, which may be one that is no array.
fn entries_of(editor: &DocumentEditor, dict: &Dict) -> Vec<Object> {
    let Some(kids) = dict.get(editor.intern(b"K")) else {
        return Vec::new();
    };
    match &*editor.resolve(kids) {
        Object::Null => Vec::new(),
        Object::Array(entries) => entries.clone(),
        _ => vec![kids.clone()],
    }
}

/// By what the parent tree has the content `entry`, of an element on `page`: the key that its
/// page or its form has there and its identifier, or the key of the object that it is.
fn claim_of(
    editor: &DocumentEditor,
    entry: &Object,
    page: Option<&Object>,
) -> Option<(i64, Option<u32>)> {
    let key_of = |of: &Object, key: &[u8]| {
        let of = editor.resolve(of);
        editor
            .resolve_key(of.as_dict()?, editor.intern(key))
            .as_int()
    };
    let content = editor.resolve(entry);
    if let Some(mcid) = content.as_int() {
        let mcid = u32::try_from(mcid).ok()?;
        return Some((key_of(page?, b"StructParents")?, Some(mcid)));
    }
    let content = content.as_dict()?;
    if let Some(object) = content.get(editor.intern(b"Obj")) {
        return Some((key_of(object, b"StructParent")?, None));
    }
    let mcid = editor
        .resolve_key(content, editor.intern(b"MCID"))
        .as_int()?;
    let mut own = [&b"Stm"[..], b"Pg"].into_iter();
    let own = own.find_map(|key| content.get(editor.intern(key)));
    let key = key_of(own.or(page)?, b"StructParents")?;
    Some((key, Some(u32::try_from(mcid).ok()?)))
}

/// The content `entry` of an element on `page`, as one on another page has it.
fn on_page(editor: &DocumentEditor, entry: &Object, page: Option<&Object>) -> Object {
    let Some(page) = page else {
        return entry.clone();
    };
    let content = editor.resolve(entry);
    let mut dict = match content.as_dict() {
        Some(dict) => dict.clone(),
        None => {
            let mut dict = Dict::new();
            dict.insert(Name::TYPE, Object::Name(editor.intern(b"MCR")));
            dict.insert(editor.intern(b"MCID"), (*content).clone());
            dict
        }
    };
    let key = editor.intern(b"Pg");
    if dict.get(key).is_none() {
        dict.insert(key, page.clone());
    }
    Object::Dict(dict)
}
