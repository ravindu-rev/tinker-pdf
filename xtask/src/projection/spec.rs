//! `bindings/projection.spec`: what a person says of the projections, which
//! the facade's sources do not (`docs/design/bindings-write.md`, *The
//! projection is generated*).
//!
//! A line is a word and what it says; `#` begins a comment. An area begins at
//! `area`, and what follows is its own until the next:
//!
//! ```text
//! area documents
//! step SU-12.27
//! cross Rect::* Quad::* build_info
//! name epub::ocf::Encryption OcfEncryption
//! number Permissions raw from_raw
//! object Bitmap
//! interns Document DocumentEditor
//! table CosDocument::difference theirs=other
//! wraps Dict entries from_entries
//! shared CosDocument
//! trait ByteSource SliceSource CountingSource
//! generic Rect::of R=CosDocument
//! generic LayerEntry L=ObjRef EditorLayerEntry
//! made RevisionLabel at number title
//! arms AnnotationPayload of AnnotationKind Shape=Square
//! carried DocumentEditor all=Editor
//! carried Rect java=TinkerPdf.Rect
//! leave Rect::from_array SU-12.29
//! script first-values
//! ```

use std::collections::{BTreeMap, BTreeSet};

use crate::coverage::matches;

/// Where the spec is.
pub const SPEC: &str = "bindings/projection.spec";

/// One area: the items one step projects.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Area {
    /// Its name, which its files have.
    pub name: String,
    /// The step of SU-12 that projects it.
    pub step: String,
    /// The items it projects: a path, or `T::*` for `T` and all under it.
    pub cross: Vec<String>,
    /// The items a pattern of `cross` matches that another step projects.
    pub leave: Vec<String>,
    /// The scripts that call them (`super::script`).
    pub scripts: Vec<String>,
}

/// A generic item, with a type for each of its parameters, and the name of
/// one that is not the only one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Generic {
    pub item: String,
    pub args: Vec<(String, String)>,
    pub name: Option<String>,
}

/// What a `trait` line has among its types where any function of the host's is
/// one of the trait.
pub const FUNCTION: &str = "fn";

/// What a `from` line has among its types where a text is made into the type.
pub const TEXT: &str = "text";

/// The spec, read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Spec {
    pub areas: Vec<Area>,
    /// The name a type has on every surface, where it is not its own.
    pub names: BTreeMap<String, String>,
    /// The types that are one number behind calls: the call that reads it and
    /// the one that makes one.
    pub numbers: BTreeMap<String, (String, String)>,
    /// The types that cross as live objects though all their fields are
    /// public: those a copy of which costs what a page's pixels do.
    pub objects: BTreeSet<String>,
    /// The live objects a handle has a share of, which another part of the
    /// facade holds as well.
    pub shared: BTreeSet<String>,
    /// The traits an object of which crosses as a live object, with the types
    /// one is made of, [`FUNCTION`] among them where the facade has any
    /// function for one.
    pub traits: BTreeMap<String, Vec<String>>,
    /// The traits of one method an object of which is a function of the
    /// host's, for the call it is handed to.
    pub functions: BTreeSet<String>,
    /// The calls that such a trait has an answer of its own to, and that a host
    /// is asked for all the same: the trait is a function for each then.
    pub asks: BTreeSet<String>,
    /// The types a call takes anything of that is made into one, each with what
    /// that is: types, and [`TEXT`].
    pub froms: BTreeMap<String, Vec<String>>,
    /// The traits whose calls are those of a type that has them, and that
    /// type.
    pub methods: BTreeMap<String, String>,
    /// The generic items, and what each is of.
    pub generics: Vec<Generic>,
    /// The types made by a call of their own whose arguments are fields under
    /// other names: the call, and the field each argument is.
    pub made: BTreeMap<String, (String, Vec<String>)>,
    /// The enums whose arms may each grow, so that no other crate writes one
    /// out: the call that makes one of an arm of another enum, that enum, and
    /// which arm of it stands for one where the two are not called the same.
    pub arms: BTreeMap<String, (String, String, BTreeMap<String, String>)>,
    /// The live objects with a table of names of their own (7.3.5).
    pub interns: BTreeSet<String>,
    /// The calls an argument of which names what another live object's table
    /// does than the one its answer is written with: each argument, and that
    /// object's.
    pub tables: BTreeMap<String, Vec<(String, String)>>,
    /// The types a surface has by hand, with what each calls them: by the
    /// surface's word, or by `all`, whose name every surface spells its own
    /// way. An empty name is the type's own.
    pub carried: BTreeMap<String, BTreeMap<String, String>>,
}

/// Reads the spec.
///
/// # Errors
///
/// Each line that says nothing the generator knows, with its number.
pub fn read(text: &str) -> Result<Spec, Vec<String>> {
    let mut spec = Spec::default();
    let mut wrong = Vec::new();
    for (at, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or_default();
        let mut words = line.split_whitespace();
        let Some(word) = words.next() else { continue };
        let said: Vec<&str> = words.collect();
        let area = spec.areas.last_mut();
        let known = match (word, &said[..], area) {
            ("area", [name], _) => {
                spec.areas.push(Area {
                    name: (*name).to_string(),
                    ..Area::default()
                });
                true
            }
            ("step", [step], Some(area)) => {
                area.step = (*step).to_string();
                true
            }
            ("cross", [_, ..], Some(area)) => {
                area.cross.extend(said.iter().map(ToString::to_string));
                true
            }
            ("script", [_, ..], Some(area)) => {
                area.scripts.extend(said.iter().map(ToString::to_string));
                true
            }
            ("leave", [item, _step], Some(area)) => {
                area.leave.push((*item).to_string());
                true
            }
            ("name", [item, name], _) => {
                let known = spec.names.insert((*item).to_string(), (*name).to_string());
                known.is_none()
            }
            ("shared", [_, ..], _) => {
                spec.shared.extend(said.iter().map(ToString::to_string));
                true
            }
            ("trait", [item, own @ ..], _) => {
                let own = own.iter().map(ToString::to_string).collect();
                spec.traits.insert((*item).to_string(), own).is_none()
            }
            ("function", [item], _) => spec.functions.insert((*item).to_string()),
            ("asks", [_, ..], _) => {
                spec.asks.extend(said.iter().map(ToString::to_string));
                true
            }
            ("from", [item, own @ ..], _) if !own.is_empty() => {
                let own = own.iter().map(ToString::to_string).collect();
                spec.froms.insert((*item).to_string(), own).is_none()
            }
            ("methods", [item, of], _) => {
                let known = spec.methods.insert((*item).to_string(), (*of).to_string());
                known.is_none()
            }
            ("generic", [item, words @ ..], _) if !words.is_empty() => {
                let args = words.iter().filter_map(|word| word.split_once('='));
                let args = args.map(|(name, of)| (name.to_string(), of.to_string()));
                let name = words.iter().find(|word| !word.contains('='));
                spec.generics.push(Generic {
                    item: (*item).to_string(),
                    args: args.collect(),
                    name: name.map(ToString::to_string),
                });
                true
            }
            ("table", [item, words @ ..], _) if !words.is_empty() => {
                let own = words.iter().filter_map(|word| word.split_once('='));
                let own = own.map(|(arg, of)| (arg.to_string(), of.to_string()));
                spec.tables
                    .insert((*item).to_string(), own.collect())
                    .is_none()
            }
            ("made", [item, call, fields @ ..], _) => {
                let fields = fields.iter().map(ToString::to_string).collect();
                let own = ((*call).to_string(), fields);
                spec.made.insert((*item).to_string(), own).is_none()
            }
            ("arms", [item, call, of, words @ ..], _) => {
                let own = words.iter().filter_map(|word| word.split_once('='));
                let own = own.map(|(arm, of)| (arm.to_string(), of.to_string()));
                let own = ((*call).to_string(), (*of).to_string(), own.collect());
                spec.arms.insert((*item).to_string(), own).is_none()
            }
            ("number" | "wraps", [item, read, make], _) => {
                let calls = ((*read).to_string(), (*make).to_string());
                spec.numbers.insert((*item).to_string(), calls).is_none()
            }
            ("object", [item], _) => spec.objects.insert((*item).to_string()),
            ("interns", [_, ..], _) => {
                spec.interns.extend(said.iter().map(ToString::to_string));
                true
            }
            ("carried", [item, words @ ..], _) if !words.is_empty() => {
                let each = words.iter().map(|word| {
                    let (surface, name) = word.split_once('=').unwrap_or((word, ""));
                    (surface.to_string(), name.to_string())
                });
                let own = each.collect();
                spec.carried.insert((*item).to_string(), own).is_none()
            }
            _ => false,
        };
        if !known {
            wrong.push(format!("{SPEC}:{}: `{}` says nothing", at + 1, line.trim()));
        }
    }
    if wrong.is_empty() {
        Ok(spec)
    } else {
        Err(wrong)
    }
}

impl Spec {
    /// Every script an area names.
    pub fn scripts(&self) -> impl Iterator<Item = &String> {
        self.areas.iter().flat_map(|area| &area.scripts)
    }
}

impl Area {
    /// Whether the area projects the item at `path`: `T::*` is `T` and
    /// everything under it, as in the tables of `docs/features/bindings.md`.
    pub fn crosses(&self, path: &str) -> bool {
        let any = |patterns: &[String]| patterns.iter().any(|pattern| matches(pattern, path));
        any(&self.cross) && !any(&self.leave)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_area_has_what_its_lines_say() {
        let text = "# all of it\narea documents\nstep SU-12.27\ncross Rect::* build_info\n\
                    leave Rect::of SU-12.29 # an object\nnumber Permissions raw from_raw\n";
        let spec = read(text).expect("it reads");
        let area = &spec.areas[0];
        assert_eq!(
            (area.name.as_str(), area.step.as_str()),
            ("documents", "SU-12.27")
        );
        for (path, crosses) in [
            ("Rect", true),
            ("Rect::width", true),
            ("Rect::of", false),
            ("Rectangle", false),
            ("Rect::a::b", true),
            ("build_info", true),
        ] {
            assert_eq!(area.crosses(path), crosses, "{path}");
        }
        assert_eq!(spec.numbers["Permissions"].1, "from_raw");
    }

    #[test]
    fn a_line_that_says_nothing_is_named() {
        let wrong = read("cross Rect\narea a b\nnmae X Y").expect_err("three lines");
        assert_eq!(wrong.len(), 3);
        assert!(
            wrong[2].ends_with(":3: `nmae X Y` says nothing"),
            "{wrong:?}"
        );
    }
}
