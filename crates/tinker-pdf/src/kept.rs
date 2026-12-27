//! The streams that a save was to rid of their filters and wrote with them
//! ([`crate::WriteOptions::undo_filters`]), each named with its reason.
//!
//! The writer undoes every filter but an image codec, whose samples the image
//! pass writes ([`crate::recode::undo`]), and says of each stream it writes with
//! a filter still on it why that is; what it says of a codec is what the image
//! pass says of the image, where it is one.

use std::collections::BTreeMap;

use tinker_pdf_cos::{DocumentEditor, KeptFilters, Name, ObjRef, XrefEntry};

use crate::recode::UntouchedImageReason;

/// Why a stream has the filters it came with in a file whose streams were to be rid
/// of them ([`crate::WriteOptions::undo_filters`]).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum KeptStreamReason {
    /// Its data is in another file (7.3.8.2), and
    /// [`crate::write::SaveOptions::external`] did not take it in.
    ///
    /// Remedy: have the save take the data in with `SaveOptions::external`.
    External,
    /// It has more filters, or one of them is given more, than any stream has a use
    /// for, and a save reads no such list.
    ///
    /// Remedy: have the program that made the document write the stream again.
    TooManyFilters,
    /// One of its filters is none this build knows.
    ///
    /// Remedy: read the stream with the program that wrote it.
    UnknownFilter {
        /// The filter's name, as the file writes it, or the first 127 bytes of a
        /// longer one.
        name: String,
    },
    /// One of its filters follows an image codec, which nothing gives a meaning to.
    ///
    /// Remedy: have the program that made the document write the stream again.
    AfterImageCodec {
        /// That filter's name.
        name: String,
    },
    /// Its data is sealed, and the document was not opened with the key to it.
    ///
    /// Remedy: authenticate the document first (`Document::authenticate`).
    Sealed,
    /// One of its filters is given parameters that describe no data.
    ///
    /// Remedy: have the program that made the document write the stream again.
    Parameters {
        /// What of them, in the decoder's own words.
        why: String,
    },
    /// Its data is damaged, and what a reader makes of it is less than all of it, or
    /// that reader's own guess at it.
    ///
    /// Remedy: get a whole copy of the file.
    Damaged {
        /// What a filter would have to pass over to give anything, by the names
        /// [`crate::PageImage::warnings`] gives them.
        warnings: Vec<String>,
    },
    /// It decodes to more than is made of any one stream.
    ///
    /// Remedy: none in the engine, which makes no larger stream.
    TooLarge,
    /// Undoing the filters of the streams before it has added as much to the file as a
    /// save adds.
    ///
    /// Remedy: undo the filters of a part of the document at a time.
    NoRoom,
    /// An image codec has it, and it is no image XObject, so nothing says what its
    /// samples are of.
    ///
    /// Remedy: none is needed: the stream stays as it was.
    NoImage {
        /// The codec's name.
        codec: String,
    },
    /// It is an image, and stays in its codec for the reason that a pass over images
    /// gives.
    Image(UntouchedImageReason),
}

impl core::fmt::Display for KeptStreamReason {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            KeptStreamReason::External => f.write_str("its data is in another file"),
            KeptStreamReason::TooManyFilters => {
                f.write_str("it has more filters, or more given to one, than are read")
            }
            KeptStreamReason::UnknownFilter { name } => {
                write!(f, "/{name} is no filter known here")
            }
            KeptStreamReason::AfterImageCodec { name } => {
                write!(f, "/{name} follows an image codec")
            }
            KeptStreamReason::Sealed => {
                f.write_str("it is encrypted, and the document was not opened with its key")
            }
            KeptStreamReason::Parameters { why } => write!(f, "{why}"),
            KeptStreamReason::Damaged { warnings } if warnings.is_empty() => {
                f.write_str("its data is damaged")
            }
            KeptStreamReason::Damaged { warnings } => {
                write!(f, "its data is damaged: {}", warnings.join(", "))
            }
            KeptStreamReason::TooLarge => f.write_str("it decodes to more than one stream may"),
            KeptStreamReason::NoRoom => {
                f.write_str("the streams before it have taken what room a save has for data")
            }
            KeptStreamReason::NoImage { codec } => {
                write!(f, "/{codec} has it, and it is no image")
            }
            KeptStreamReason::Image(reason) => write!(f, "{reason}"),
        }
    }
}

/// One stream that a save was to rid of its filters, and wrote with them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeptStream {
    /// The stream, by its number in the document that was saved.
    pub stream: ObjRef,
    /// Why.
    pub reason: KeptStreamReason,
}

impl core::fmt::Display for KeptStream {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let (ObjRef { num, gen }, reason) = (self.stream, &self.reason);
        write!(f, "stream {num} {gen} R keeps its filters: {reason}")
    }
}

/// What came of undoing the filters of a document's streams.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FilterReport {
    /// Every stream that was written with a filter which was to go, by number, and
    /// why (ruling 10). None of them fails the save: each has its data, its filters
    /// and what they are given as it came with them.
    pub kept: Vec<KeptStream>,
}

/// How much of a filter's name is told: more than any name of one is long, and as much
/// as a name may be in a file of PDF 1.7 (Annex C). A file writes a longer name once for
/// as many streams as it has, and a report would have it for each.
const TOLD_OF_A_NAME: usize = 127;

/// What a report tells of the filter `name`: at most [`TOLD_OF_A_NAME`] bytes of it.
pub(crate) fn told(name: &[u8]) -> String {
    let told = name.get(..TOLD_OF_A_NAME).unwrap_or(name);
    String::from_utf8_lossy(told).into_owned()
}

impl FilterReport {
    /// The streams of `kept`, which are those the writer wrote with filters, with what
    /// the image pass said of those that an image codec has.
    pub(crate) fn of(
        editor: &DocumentEditor,
        kept: BTreeMap<u32, KeptFilters>,
        mut images: BTreeMap<u32, KeptStreamReason>,
    ) -> FilterReport {
        let doc = editor.document();
        let told = |name: Name| told(&doc.name_bytes(name).unwrap_or_default());
        let reason = |num: u32, kept: KeptFilters| match kept {
            KeptFilters::External => KeptStreamReason::External,
            KeptFilters::TooMany => KeptStreamReason::TooManyFilters,
            KeptFilters::Unknown(name) => KeptStreamReason::UnknownFilter { name: told(name) },
            KeptFilters::AfterCodec(name) => KeptStreamReason::AfterImageCodec { name: told(name) },
            KeptFilters::Sealed => KeptStreamReason::Sealed,
            KeptFilters::Refused(why) => KeptStreamReason::Parameters {
                why: why.to_string(),
            },
            KeptFilters::Damaged(warnings) => KeptStreamReason::Damaged {
                warnings: warnings.iter().map(|w| w.as_str().to_string()).collect(),
            },
            KeptFilters::TooLarge => KeptStreamReason::TooLarge,
            KeptFilters::NoRoom => KeptStreamReason::NoRoom,
            KeptFilters::Codec(name) => match images.remove(&num) {
                Some(reason) => reason,
                None => KeptStreamReason::NoImage { codec: told(name) },
            },
        };
        let mut reason = reason;
        let gen = |num: u32| match doc.xref().get(num) {
            Some(XrefEntry::Offset { gen, .. }) => gen,
            _ => 0,
        };
        let kept = kept.into_iter().map(|(num, why)| KeptStream {
            stream: ObjRef::new(num, gen(num)),
            reason: reason(num, why),
        });
        FilterReport {
            kept: kept.collect(),
        }
    }
}
