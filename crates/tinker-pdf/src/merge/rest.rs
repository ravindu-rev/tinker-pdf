//! The entries of a dictionary both documents have one of that are not joined
//! each in a way of its own: where both have an entry the document's stands, and
//! what another says there is told of where it is not the same.

use std::collections::BTreeMap;

use tinker_pdf_cos::{CosDocument, Dict, Object, Resolve};

use super::alike::Alike;
use super::copying::Copying;
use super::names::Entries;
use super::report::{MergeWarningKind, Report};
use super::trees::keyed;

/// The entries of `dict` that are not `joined` in a way of their own.
fn others<R: Resolve + ?Sized>(view: &R, dict: &Dict, joined: &[&[u8]]) -> Entries {
    let others = keyed(view, Some(dict));
    others
        .filter(|(key, value)| !joined.contains(&&key[..]) && !view.resolve(value).is_null())
        .collect()
}

/// Those of the joined document's.
#[derive(Default)]
pub(super) struct Rest {
    /// Each with whether it is a source's.
    held: BTreeMap<Vec<u8>, (Object, bool)>,
}

impl Rest {
    /// The document's own `dict`, as `view` has it.
    pub(super) fn of<R: Resolve + ?Sized>(view: &R, dict: &Dict, joined: &[&[u8]]) -> Rest {
        let own = others(view, dict, joined).into_iter();
        Rest {
            held: own.map(|(key, value)| (key, (value, false))).collect(),
        }
    }

    /// Those of `dict`, which is `doc`'s, that the joined document has none of.
    /// What it has and says something else in is told of, by its key after
    /// `within`.
    pub(super) fn settle(
        &self,
        (doc, dict): (&CosDocument, &Dict),
        (joined, within): (&[&[u8]], &str),
        alike: &Alike<'_>,
        report: &mut Report<'_>,
    ) -> Entries {
        let mut new = others(doc, dict, joined);
        new.retain(|(key, value)| {
            let Some((ours, _)) = self.held.get(key) else {
                return true;
            };
            if !alike.are(ours, value) {
                let entry = format!("{within}{}", String::from_utf8_lossy(key));
                report.warn(MergeWarningKind::NotCarried { entry });
            }
            false
        });
        new
    }

    /// Adds `new`, each value copied.
    pub(super) fn add(&mut self, copying: &mut Copying<'_>, new: Entries) {
        for (key, value) in new {
            self.held.insert(key, (copying.value(&value), true));
        }
    }

    /// Those that came with a source.
    pub(super) fn brought(self) -> impl Iterator<Item = (Vec<u8>, Object)> {
        let held = self.held.into_iter();
        held.filter_map(|(key, (value, is_new))| is_new.then_some((key, value)))
    }
}
