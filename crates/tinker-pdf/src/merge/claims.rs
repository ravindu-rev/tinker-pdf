//! What a document says that it conforms to as a whole: PDF/A, PDF/UA, PDF/X.
//!
//! The joined document says it still, since its metadata is the document's, and
//! was never held to it for what a source brings. Nothing is judged here: a claim
//! that a source does not make is told of.

use tinker_pdf_cos::{CosDocument, Resolve};

use super::report::{MergeWarningKind, Report};
use crate::pdfa::{self, Flavour, Level, Part};
use crate::pdfua::{self, UaPart};
use crate::pdfx::{self, XClaim};

/// What a document says that it is.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Claims {
    pdfa: Option<Flavour>,
    pdfua: Option<UaPart>,
    pdfx: Option<XClaim>,
}

/// Whether what conforms to `theirs` conforms to `ours`.
fn is_as_strict(theirs: Flavour, ours: Flavour) -> bool {
    // Part 3 is part 2 with files of any kind embedded.
    let is_of_it = theirs.part == ours.part || (theirs.part, ours.part) == (Part::Two, Part::Three);
    let strength = |flavour: Flavour| match flavour.level {
        Some(Level::A) => 3,
        Some(Level::U) => 2,
        Some(Level::B) => 1,
        _ => 0,
    };
    is_of_it
        && match ours.part {
            // Either of its levels allows more than the part alone does.
            Part::Four => theirs.level.is_none() || theirs.level == ours.level,
            _ => strength(theirs) >= strength(ours),
        }
}

impl Claims {
    /// Those of the document `view` reads.
    pub(super) fn of<V: Resolve + ?Sized>(view: &V) -> Claims {
        let catalog = view.catalog().unwrap_or_default();
        let packet = catalog.get_ref(view.intern(b"Metadata"));
        let packet = packet.and_then(|packet| view.stream_decoded(packet).ok());
        let packet = packet.as_deref();
        let limits = &crate::limits::of(view.document()).xml;
        Claims {
            pdfa: packet.and_then(|packet| pdfa::claimed(packet, limits)),
            pdfua: packet.and_then(|packet| pdfua::claimed(packet, limits)),
            pdfx: pdfx::claim_of(view),
        }
    }

    /// Whether the document says that it is PDF/A.
    pub(super) fn is_archival(&self) -> bool {
        self.pdfa.is_some()
    }

    /// Whether an order of the document's layers is one of them all (ISO 19005-2
    /// 6.9). Part 1 has no layers.
    pub(super) fn orders_every_layer(&self) -> bool {
        self.pdfa.is_some_and(|pdfa| pdfa.part != Part::One)
    }

    /// Tells which of these `source` does not say of itself.
    pub(super) fn settle(&self, source: &CosDocument, report: &mut Report<'_>) {
        if *self == Claims::default() {
            return;
        }
        let theirs = Claims::of(source);
        let mut told = |claim| report.warn(MergeWarningKind::ClaimNotShared { claim });
        if let Some(ours) = self.pdfa {
            if !theirs.pdfa.is_some_and(|theirs| is_as_strict(theirs, ours)) {
                told(ours.to_string());
            }
        }
        if let Some(ours) = self.pdfua.filter(|ours| Some(*ours) != theirs.pdfua) {
            told(ours.to_string());
        }
        let ours = self.pdfx.as_ref();
        if let Some(ours) = ours.filter(|ours| Some(*ours) != theirs.pdfx.as_ref()) {
            // The levels of 2001 have one version, and say which they are beside it.
            told(ours.conformance.as_ref().unwrap_or(&ours.version).clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A document held to one flavour keeps to each that asks no more of it.
    #[test]
    fn a_flavour_is_shared_by_the_stricter() {
        let flavours = [
            (Part::One, Some(Level::B)),
            (Part::One, Some(Level::A)),
            (Part::Two, Some(Level::B)),
            (Part::Two, Some(Level::U)),
            (Part::Two, Some(Level::A)),
            (Part::Three, Some(Level::B)),
            (Part::Three, Some(Level::A)),
            (Part::Four, None),
            (Part::Four, Some(Level::E)),
            (Part::Four, Some(Level::F)),
        ];
        let kept_by = |(part, level): (Part, Option<Level>)| -> Vec<String> {
            let ours = Flavour { part, level };
            let theirs = flavours.iter().map(|(part, level)| Flavour {
                part: *part,
                level: *level,
            });
            let theirs = theirs.filter(|theirs| is_as_strict(*theirs, ours));
            theirs.map(|theirs| theirs.to_string()).collect()
        };
        let all = flavours.map(kept_by);
        assert_eq!(all[0], ["PDF/A-1B", "PDF/A-1A"]);
        assert_eq!(all[1], ["PDF/A-1A"]);
        assert_eq!(all[2], ["PDF/A-2B", "PDF/A-2U", "PDF/A-2A"]);
        assert_eq!(all[3], ["PDF/A-2U", "PDF/A-2A"]);
        assert_eq!(all[4], ["PDF/A-2A"]);
        let part_3 = ["PDF/A-2B", "PDF/A-2U", "PDF/A-2A", "PDF/A-3B", "PDF/A-3A"];
        assert_eq!(all[5], part_3);
        assert_eq!(all[6], ["PDF/A-2A", "PDF/A-3A"]);
        assert_eq!(all[7], ["PDF/A-4"]);
        assert_eq!(all[8], ["PDF/A-4", "PDF/A-4E"]);
        assert_eq!(all[9], ["PDF/A-4", "PDF/A-4F"]);
    }
}
