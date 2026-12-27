//! [`super::arriving`] in a build that opens no container: what a document's calls are answered
//! from is a PDF, and nothing else.
//!
//! The names are those of the module that reads containers by ranges, and there is no value of
//! [`Container`], so that what a document does with one is written once and is nothing here.

use core::ops::Deref;
use std::sync::Arc;

use tinker_pdf_cos::{pages as cos_pages, ByteSource, CosDocument, SourceMiss};

use crate::cbz::{ArchiveReport, Refused};
use crate::{cache, OpenOptions};

/// What a document's calls are answered from.
#[derive(Clone)]
pub(crate) enum Inner {
    /// A PDF that is there, opened from its bytes or from a source of them.
    Here(Arc<CosDocument>),
    /// A container, of which there is none.
    Arriving(Arc<Container>),
}

impl Deref for Inner {
    type Target = Arc<CosDocument>;

    fn deref(&self) -> &Arc<CosDocument> {
        match self {
            Inner::Here(document) => document,
            Inner::Arriving(container) => match **container {},
        }
    }
}

impl From<Arc<CosDocument>> for Inner {
    fn from(document: Arc<CosDocument>) -> Inner {
        Inner::Here(document)
    }
}

impl Inner {
    pub(crate) fn arriving(&self) -> Option<&Arc<Container>> {
        match self {
            Inner::Here(_) => None,
            Inner::Arriving(container) => Some(container),
        }
    }

    /// What says of the document what has nothing to do with its pages.
    pub(crate) fn cover(&self) -> &Arc<CosDocument> {
        self
    }
}

/// What a page that was made by itself is one of.
#[derive(Clone)]
pub(crate) struct Among {
    pub(crate) container: Arc<Container>,
    pub(crate) first: u32,
}

/// A page of a part.
pub(crate) struct Located {
    pub(crate) document: Arc<CosDocument>,
    pub(crate) page: cos_pages::Page,
    pub(crate) first: u32,
}

/// Where a page of a container is.
#[allow(dead_code, reason = "there is no container to find a page in")]
pub(crate) enum Found {
    Here(Box<Located>),
    InWhole,
    Nowhere,
}

/// A container that is read by ranges, of which this build has none.
pub(crate) enum Container {}

/// What a container turned out to be when its directory had been read.
#[allow(
    dead_code,
    reason = "only all of a container says what this build has not"
)]
pub(crate) enum Opened {
    Arriving(Box<Container>),
    Made(Box<(Vec<u8>, ArchiveReport)>),
    Whole,
}

/// Why a container was not opened by ranges.
#[allow(dead_code, reason = "nothing is read of one here")]
pub(crate) enum Unopened {
    Missed(SourceMiss),
    Refused(Refused),
}

impl Container {
    /// Says of a ZIP that all of it is to be read, which says what would open it.
    pub(crate) fn open(
        _: Arc<dyn ByteSource>,
        _: &[u8],
        _: &OpenOptions,
        _: Option<Arc<cache::DocumentCache>>,
    ) -> Result<Opened, Unopened> {
        Ok(Opened::Whole)
    }

    pub(crate) fn is_refused(&self) -> bool {
        match *self {}
    }

    pub(crate) fn whole(&self) -> &Arc<CosDocument> {
        match *self {}
    }

    pub(crate) fn report(&self) -> &ArchiveReport {
        match *self {}
    }

    pub(crate) fn report_with_late_fonts(&self) -> &ArchiveReport {
        match *self {}
    }

    pub(crate) fn page_count(&self) -> u32 {
        match *self {}
    }

    pub(crate) fn page(&self, _: u32) -> Found {
        match *self {}
    }
}
