//! `bindings/projection.ledger`: every number a surface was compiled against
//! — a type's, an arm's, a field's place in its record, an error's status —
//! which grows at its end and never moves
//! (`docs/design/bindings-write.md`, *The projection is generated*).
//!
//! ```text
//! type 1 Rect
//!   field x0
//! type 2 DefectKind
//!   arm OpenedLenient
//!     field value
//! status 18 AttachError::NoCatalog
//! ```
//!
//! An arm's number and a field's place are how many stand before it. One that
//! has left the facade stays, with a `-` before its name.

use std::collections::BTreeMap;
use std::fmt::Write;

/// Where the ledger is.
pub const LEDGER: &str = "bindings/projection.ledger";

/// The first status an error's arm is given: those before it are written by
/// hand in `crates/tinker-pdf-ffi/src/lib.rs`, and there is no gap between,
/// since Java counts its constants.
pub const FIRST_STATUS: u16 = 18;

/// Names in the order of their numbers; an empty one is unused.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Order {
    names: Vec<(String, bool)>,
}

impl Order {
    /// The number of `name`, given one at the end if it has none.
    pub fn number(&mut self, name: &str) -> u16 {
        let known = self.names.iter().position(|(known, _)| known == name);
        let at = known.unwrap_or_else(|| {
            self.names.push((name.to_string(), true));
            self.names.len() - 1
        });
        self.names[at].1 = true;
        u16::try_from(at).unwrap_or(u16::MAX)
    }

    /// Marks as unused every name but those of `kept`.
    fn keep(&mut self, kept: &[&str]) {
        for (name, used) in &mut self.names {
            *used = kept.contains(&name.as_str());
        }
    }
}

/// A type's numbers: its own, its arms' and its fields', an arm's fields by
/// the arm's name and a struct's under the empty one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Type {
    pub number: u16,
    pub arms: Order,
    pub fields: BTreeMap<String, Order>,
}

/// The ledger, read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ledger {
    pub types: BTreeMap<String, Type>,
    pub statuses: BTreeMap<String, u16>,
}

impl Ledger {
    /// Reads the ledger.
    ///
    /// # Errors
    ///
    /// The first line that is none of a ledger's, with its number.
    pub fn read(text: &str) -> Result<Ledger, String> {
        let mut out = Ledger::default();
        let mut own: Option<(String, String)> = None;
        for (at, line) in text.lines().enumerate() {
            let wrong = || format!("{LEDGER}:{}: `{}` is no line of it", at + 1, line.trim());
            let words: Vec<&str> = line.split_whitespace().collect();
            match (&words[..], &mut own) {
                ([], _) => {}
                ([first, ..], _) if first.starts_with('#') => {}
                (["type", number, path], own) => {
                    let number = number.parse().map_err(|_| wrong())?;
                    out.types.insert(
                        (*path).to_string(),
                        Type {
                            number,
                            ..Type::default()
                        },
                    );
                    *own = Some(((*path).to_string(), String::new()));
                }
                (["status", number, path], _) => {
                    let number = number.parse().map_err(|_| wrong())?;
                    out.statuses.insert((*path).to_string(), number);
                }
                ([kind @ ("arm" | "field"), name], Some((path, arm))) => {
                    let ty = out.types.get_mut(path).ok_or_else(wrong)?;
                    let used = !name.starts_with('-');
                    let name = name.trim_start_matches('-').to_string();
                    let order = if *kind == "arm" {
                        *arm = name.clone();
                        &mut ty.arms
                    } else {
                        ty.fields.entry(arm.clone()).or_default()
                    };
                    order.names.push((name, used));
                }
                _ => return Err(wrong()),
            }
        }
        Ok(out)
    }

    /// The numbers of the type at `path`, given one at the end if it has
    /// none.
    pub fn of(&mut self, path: &str) -> &mut Type {
        let next = self.types.values().map(|ty| ty.number).max().unwrap_or(0) + 1;
        self.types.entry(path.to_string()).or_insert(Type {
            number: next,
            ..Type::default()
        })
    }

    /// The status of an error's arm, given one at the end if it has none.
    pub fn status(&mut self, path: &str) -> u16 {
        let last = self.statuses.values().max().copied();
        let next = last.map_or(FIRST_STATUS, |last| last + 1);
        *self.statuses.entry(path.to_string()).or_insert(next)
    }

    /// The ledger as its file has it.
    pub fn write(&self) -> String {
        let mut out = String::from(
            "# The numbers of the projections. `cargo xtask bindings-project` appends to\n\
             # this and never renumbers: a caller was compiled against them.\n",
        );
        let line = |out: &mut String, depth: usize, kind: &str, (name, used): &(String, bool)| {
            let gone = if *used { "" } else { "-" };
            let _ = writeln!(out, "{:depth$}{kind} {gone}{name}", "", depth = depth * 2);
        };
        let mut types: Vec<_> = self.types.iter().collect();
        types.sort_by_key(|(_, ty)| ty.number);
        for (path, ty) in types {
            let _ = writeln!(out, "type {} {path}", ty.number);
            for field in ty.fields.get("").into_iter().flat_map(|order| &order.names) {
                line(&mut out, 1, "field", field);
            }
            for arm in &ty.arms.names {
                line(&mut out, 1, "arm", arm);
                let fields = ty.fields.get(&arm.0).into_iter();
                for field in fields.flat_map(|order| &order.names) {
                    line(&mut out, 2, "field", field);
                }
            }
        }
        let mut statuses: Vec<_> = self.statuses.iter().collect();
        statuses.sort_by_key(|(_, number)| **number);
        for (path, number) in statuses {
            let _ = writeln!(out, "status {number} {path}");
        }
        out
    }
}

impl Type {
    /// Marks as unused the arms and the fields the facade has no more:
    /// `now` is each arm it has, the empty one a struct's, with its fields.
    pub fn keep(&mut self, now: &[(&str, Vec<&str>)]) {
        let arms: Vec<&str> = now.iter().map(|(arm, _)| *arm).collect();
        self.arms.keep(&arms);
        for (arm, order) in &mut self.fields {
            let fields = now.iter().find(|(name, _)| name == arm);
            order.keep(fields.map_or(&[], |(_, fields)| fields));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_arm_in_the_middle_moves_no_number() {
        let text = "type 1 Rect\n  field x0\n  field y0\ntype 2 Kind\n  arm A\n    field value\n  arm C\nstatus 100 Error::A\n";
        let mut ledger = Ledger::read(text).expect("it reads");
        let kind = ledger.of("Kind");
        assert_eq!(kind.number, 2);
        let numbers = ["A", "B", "C"].map(|arm| kind.arms.number(arm));
        assert_eq!(numbers, [0, 2, 1]);
        kind.keep(&[("B", vec![]), ("C", vec![])]);
        assert_eq!(ledger.of("Quad").number, 3);
        assert_eq!(ledger.status("Error::B"), 101);
        assert_eq!(ledger.status("Error::A"), 100);
        let written = ledger.write();
        assert!(
            written.contains("  arm -A\n    field -value\n  arm C\n  arm B\n"),
            "{written}"
        );
        assert_eq!(Ledger::read(&written).expect("it reads again"), ledger);
    }

    #[test]
    fn a_line_that_is_none_is_named() {
        for text in ["field x0", "type one Rect", "arms A"] {
            let wrong = Ledger::read(text).expect_err(text);
            assert!(wrong.contains(":1:"), "{wrong}");
        }
    }
}
