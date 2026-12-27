//! What a merge says of what it did.

use std::fmt;

use super::names::{NameKind, Renamed};

/// What a merge made of the documents put into one, as [`Merge::finish`] says
/// it.
///
/// [`Merge::finish`]: super::Merge::finish
///
/// ```
/// # use tinker_pdf::{DestKind, Document, DocumentBuilder, Merge, Merged};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # builder.add_named_destination(b"intro", 0, DestKind::Fit);
/// # let document = Document::open(builder.finish())?;
/// # let mut editor = document.editor();
/// # let mut merge = Merge::new(&mut editor, Default::default());
/// # merge.append(&document, "annex")?;
/// let merged: Merged = merge.finish();
/// // Told to whoever put the documents together.
/// let renamed = merged.renamed.iter().map(ToString::to_string);
/// let lost = merged.warnings.iter().map(|warning| warning.kind.to_string());
/// let told: Vec<String> = renamed.chain(lost).collect();
/// assert_eq!(told, ["destination \"intro\" is \"intro_2\""]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Merged {
    /// Every name that is another here, because something else had it, in the
    /// order the documents were put in.
    pub renamed: Vec<Renamed>,
    /// What a document had that the joined one has not, or not as it was.
    pub warnings: Vec<MergeWarning>,
}

/// Something of one document that the joined one has not, or not as it was.
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, Merge, MergeWarning, MergeWarningKind};
/// # let document = |is_tagged: bool| {
/// #     let mut builder = DocumentBuilder::new();
/// #     builder.add_page(200.0, 100.0, |page| {
/// #         if is_tagged {
/// #             page.tagged(b"P", |page| page.fill_rect(20.0, 20.0, 60.0, 60.0, 0.5));
/// #         }
/// #     });
/// #     Document::open(builder.finish())
/// # };
/// # let (tagged, plain) = (document(true)?, document(false)?);
/// // A document that says of all its pages what is on them gets one that says it of none.
/// let mut editor = tagged.editor();
/// let mut merge = Merge::new(&mut editor, Default::default());
/// merge.append(&plain, "")?;
/// let warnings: Vec<MergeWarning> = merge.finish().warnings;
/// let kind = MergeWarningKind::Tagging { marked: false };
/// assert_eq!(warnings, [MergeWarning { document: 1, kind }]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergeWarning {
    /// Which document: 1 for the first put in, 2 for the second, and 0 for the
    /// one they were put into.
    pub document: usize,
    /// What of it.
    pub kind: MergeWarningKind,
}

/// What a joined document has not, or not as it was.
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, Merge, MergeWarningKind, Object};
/// # let document = |vendor: i64| -> Result<Document, Box<dyn std::error::Error>> {
/// #     let mut builder = DocumentBuilder::new();
/// #     builder.add_page(200.0, 100.0, |_| {});
/// #     let mut editor = Document::open(builder.finish())?.editor();
/// #     editor.set_entry("/Root/Vendor_Secret", Object::Int(vendor))?;
/// #     Ok(Document::open(editor.save(&Default::default()))?)
/// # };
/// # let (one, two) = (document(1)?, document(2)?);
/// # let mut editor = one.editor();
/// # let mut merge = Merge::new(&mut editor, Default::default());
/// # merge.append(&two, "")?;
/// # let merged = merge.finish();
/// // What only one of the documents can say for both of them, and the first one does.
/// let lost = merged.warnings.iter().filter_map(|warning| match &warning.kind {
///     MergeWarningKind::NotCarried { entry } => Some(entry.as_str()),
///     _ => None,
/// });
/// assert_eq!(lost.collect::<Vec<_>>(), ["Vendor_Secret"]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum MergeWarningKind {
    /// Entries that were left out, because their tree has as many as a reader
    /// reads (`limits::MAX_TREE_ENTRIES`), or their dictionary
    /// (`limits::MAX_DICT_ENTRIES`), or their list. What says one of them by its
    /// name leads nowhere.
    ///
    /// Remedy: join fewer documents into one.
    EntriesDropped {
        /// What they are names of, or a list of.
        names: NameKind,
        /// How many.
        count: usize,
    },
    /// An entry of the catalog that only one document can say for all: what the
    /// document has there stands, nothing included, and what this one has, which
    /// is not the same, was left out.
    ///
    /// Remedy: set the entry by hand with `DocumentEditor::set_catalog`, where
    /// the other's is the one that is meant.
    NotCarried {
        /// Its key, and the key of the dictionary it is in where that is not the
        /// catalog itself: `Names/Vendor`.
        entry: String,
    },
    /// The value of a signature field was left out: a signature signs the bytes
    /// of its own file (12.8.1), and says nothing of another. What the field
    /// draws stays.
    ///
    /// Remedy: sign the joined document. Keep each signed one beside it, since
    /// only its own file proves its signature.
    SignatureDropped {
        /// The field, by the name it had in its own document (12.7.3.2).
        field: String,
    },
    /// The document has an XFA form (12.7.8), which knows only the pages and the
    /// fields of its own document. That of a document put in was left out; that
    /// of the one they were put into stays, and knows none of the fields added.
    ///
    /// Remedy: none is needed: the form's fields are filled and drawn without
    /// XFA.
    XfaNotJoined,
    /// The joined document says that it is tagged (14.7.1) and this one does not
    /// say so of its pages, or the reverse: what it says stays.
    ///
    /// Remedy: tag the pages that are not, or say of the whole that it is not
    /// tagged with `DocumentEditor::set_mark_info`.
    Tagging {
        /// Whether this one says that it is.
        marked: bool,
    },
    /// Headings that said no level, `H`, are of one, `H1` to `H6`: another of the
    /// documents has those, and one document has headings of one sort only
    /// (14.8.4.3.5). Each is of the level it had in what it is the heading of.
    ///
    /// Remedy: none is needed: each heading has the level that it had.
    HeadingsNumbered {
        /// How many.
        count: usize,
    },
    /// Scripts of the document say a name that is another here, and go on saying
    /// the old one, which may be another document's: a script is not edited.
    ///
    /// Remedy: have the scripts say the new names, or join the documents with
    /// names that differ.
    ScriptNames {
        /// What it is a name of.
        kind: NameKind,
        /// The name in its own document.
        name: String,
        /// How many of the document's scripts say it: as a string that is the
        /// name, or, a field's, with commas around it or a full stop after.
        scripts: usize,
    },
    /// Scripts that were not read for the names they say, being past the bytes of
    /// them that are (`limits::MAX_SCRIPT_TOTAL`).
    ///
    /// Remedy: look through the longest scripts for the names of fields that
    /// were renamed.
    ScriptsUnread {
        /// How many.
        count: usize,
    },
    /// An output intent (14.11.5) that is not the one the document has for the same
    /// use: that one stands for the whole, since of two neither would say what the
    /// colours are meant for.
    ///
    /// Remedy: convert the colours of the one document to those of the other
    /// before they are joined.
    OutputIntentDiffers {
        /// What it is an intent for, `GTS_PDFX` or another (Table 365).
        subtype: String,
        /// The condition it names.
        condition: Option<String>,
        /// Whether this one's pages say it, each for itself, as they can from PDF
        /// 2.0 on (ISO 32000-2 7.7.3.3), and mean what they meant. Otherwise it
        /// was left out.
        on_pages: bool,
    },
    /// The document says of itself that it conforms to something, and this one
    /// does not say so of itself. What it says stays, and was not looked into.
    ///
    /// Remedy: validate the joined document (`Document::validate_pdfa`), or
    /// take the claim out of its metadata.
    ClaimNotShared {
        /// What the document says: `PDF/A-2B`, `PDF/UA-1`, `PDF/X-1a:2003`.
        claim: String,
    },
    /// What the document's objects say of a page by its number, or of something
    /// by a name, came to more than is written out for each of those that share
    /// one saying of it (`limits::MAX_MERGED_REWRITTEN`). What was past that says
    /// what it said, which may be something else here.
    ///
    /// Remedy: look at the links and the actions of what was put in, or join
    /// fewer documents into one.
    NotAllRewritten,
}

impl fmt::Display for MergeWarningKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MergeWarningKind::EntriesDropped { names, count } => {
                write!(
                    f,
                    "{count} {names} names past the most that are read, left out"
                )
            }
            MergeWarningKind::NotCarried { entry } => {
                write!(f, "/{entry} is not the same in both, and was left out")
            }
            MergeWarningKind::OutputIntentDiffers {
                subtype,
                condition,
                on_pages,
            } => {
                write!(f, "its /{subtype} output intent")?;
                if let Some(condition) = condition {
                    write!(f, " for {condition:?}")?;
                }
                f.write_str(match on_pages {
                    true => " is not the document's, and is that of its pages alone",
                    false => " is not the document's, and was left out",
                })
            }
            MergeWarningKind::ClaimNotShared { claim } => {
                write!(
                    f,
                    "it does not say that it is {claim}, and the document does"
                )
            }
            MergeWarningKind::SignatureDropped { field } => {
                write!(
                    f,
                    "the signature in {field:?} is of its own file, and was left out"
                )
            }
            MergeWarningKind::XfaNotJoined => {
                f.write_str("its XFA form is of its own fields alone, and is not joined")
            }
            MergeWarningKind::Tagging { marked } => f.write_str(match marked {
                true => "it says that it is tagged, and the document it is in does not",
                false => "the document it is in says that it is tagged, and it does not",
            }),
            MergeWarningKind::HeadingsNumbered { count } => {
                write!(f, "{count} of its headings had no level, and are given one")
            }
            MergeWarningKind::ScriptNames {
                kind,
                name,
                scripts,
            } => write!(
                f,
                "{scripts} of its scripts say {kind} {name:?}, which is another here"
            ),
            MergeWarningKind::ScriptsUnread { count } => {
                write!(
                    f,
                    "{count} of its scripts were not read for the names they say"
                )
            }
            MergeWarningKind::NotAllRewritten => f.write_str(
                "more says a page or a name than is written out here, and says what it said",
            ),
        }
    }
}

/// Where what is done with one document put in is written down.
pub(super) struct Report<'m> {
    pub(super) merged: &'m mut Merged,
    /// Which document it is.
    pub(super) document: usize,
}

impl Report<'_> {
    /// Notes that `old`, a name of `kind`, is called `new`, where it is.
    pub(super) fn called(&mut self, kind: &NameKind, old: &[u8], new: &[u8]) {
        if old != new {
            self.merged.renamed.push(Renamed {
                document: self.document,
                kind: kind.clone(),
                old: old.to_vec(),
                new: new.to_vec(),
            });
        }
    }

    pub(super) fn warn(&mut self, kind: MergeWarningKind) {
        let document = self.document;
        self.merged.warnings.push(MergeWarning { document, kind });
    }
}
