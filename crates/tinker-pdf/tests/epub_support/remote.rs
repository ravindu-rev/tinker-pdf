//! What came of the resources books keep outside their containers (EPUB 3.3
//! §3.6), counted over a shelf of books by what each one's report says.
//!
//! A book may name fonts, pictures and sheets by URL, which its host answers
//! for or does not, and audio, video and what a script fetches, which this
//! build does not read. A book of all three is counted under each that is true
//! of it, so the figures are of books and do not add up to the shelf.

use tinker_pdf::epub::package::Property;
use tinker_pdf::{ArchiveReport, ArchiveWarning};

/// How many books each is true of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RemoteCensus {
    /// The host was asked for something, and what it answered was taken every
    /// time.
    pub answered: usize,
    /// It was asked for something it had no answer to, or gave one that was not
    /// taken.
    pub short: usize,
    /// Something in it declares remote resources that nothing was asked for:
    /// they are of a kind nothing here reads, or the book has no host.
    pub unread: usize,
}

impl RemoteCensus {
    /// Counts the book `report` is of.
    pub fn count(&mut self, report: &ArchiveReport) {
        let tally = report.host_tally().unwrap_or_default();
        let missed = tally.unanswered + tally.refused;
        self.answered += usize::from(tally.answered > 0 && missed == 0);
        self.short += usize::from(missed > 0);
        self.unread += usize::from(items_unread(report) > 0);
    }
}

/// How many of a book's manifest items declare remote resources that nothing
/// was asked for.
#[must_use]
pub fn items_unread(report: &ArchiveReport) -> u32 {
    let items = |warning: &ArchiveWarning| match warning {
        ArchiveWarning::UnimplementedFeature {
            property: Property::RemoteResources,
            items,
        } => Some(*items),
        _ => None,
    };
    report.warnings().iter().filter_map(items).sum()
}
