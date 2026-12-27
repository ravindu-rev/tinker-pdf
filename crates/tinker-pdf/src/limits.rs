//! What one document is held to, for the host that opens it: each cap that the engine holds a
//! document's bytes to, as a field with the cap for its default, and the most that each may be.
//!
//! The value is the host's ([`crate::OpenOptions::limits`]); what reads a document finds it on
//! the document ([`of`]), so that a view of it, an earlier revision of it and a document that
//! is attached to it are held to the same.
//!
//! Feature documentation: `docs/features/opening.md`, "What a document is held to", and
//! `docs/design/resource-exhaustion.md`, "Limits a caller sets".

use std::sync::Arc;

use tinker_pdf_cos::limits::Held;
pub use tinker_pdf_cos::limits::{ModelLimits, ObjectLimits, ScriptLimits};
use tinker_pdf_cos::CosDocument;

/// What a document is held to while it is opened, read, drawn and searched
/// ([`crate::OpenOptions::limits`]): the most of each thing that its bytes may ask the engine
/// for, in groups, each limit by the name of the constant that it is where nobody set it.
///
/// Past a limit is what is past the engine's own caps, which these are: the document is
/// refused, or what is past the limit is left out, by the error or the warning that the cap
/// has. A server that opens what strangers send it sets them lower; a host that knows its
/// documents sets them higher, up to what [`DocumentLimits::ceilings`] has for each, past which
/// nothing is opened ([`crate::OpenError::Limit`]).
///
/// `0` is a value as any other: nothing of what the limit counts is let through.
///
/// ```
/// use tinker_pdf::{
///     Document, DocumentBuilder, DocumentLimits, LimitRefusal, ModelLimits, ObjectLimits,
///     OpenError, OpenOptions, ScriptLimits,
/// };
///
/// let mut builder = DocumentBuilder::new();
/// for _ in 0..3 {
///     builder.add_page(200.0, 200.0, |_| {});
/// }
/// let bytes = builder.finish();
///
/// let limits = DocumentLimits {
///     objects: ObjectLimits { max_decoded_stream: 16 << 20, ..ObjectLimits::default() },
///     model: ModelLimits { max_pages: 2, ..ModelLimits::default() },
///     scripts: ScriptLimits { max_script_steps: 10_000, ..ScriptLimits::default() },
///     ..DocumentLimits::default()
/// };
/// let options = OpenOptions::default().with_limits(limits);
/// let doc = Document::open_with(bytes.clone(), &options)?;
/// assert_eq!(doc.limits(), limits);
/// assert_eq!(doc.page_count(), 2);
///
/// // As far as its ceiling, and no further.
/// let mut limits = DocumentLimits::default();
/// limits.model.max_pages = DocumentLimits::ceilings().model.max_pages + 1;
/// let refused = Document::open_with(bytes, &OpenOptions::default().with_limits(limits));
/// let Err(OpenError::Limit(LimitRefusal { limit, asked, ceiling })) = refused else {
///     panic!("a limit past its ceiling is refused");
/// };
/// assert_eq!((limit, asked), ("model.max_pages", ceiling + 1));
/// # Ok::<(), OpenError>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DocumentLimits {
    /// How the objects of its file are read, and its streams.
    pub objects: ObjectLimits,
    /// Its pages, its trees and what it says of itself.
    pub model: ModelLimits,
    /// The scripts of its form.
    pub scripts: ScriptLimits,
}

impl DocumentLimits {
    /// The engine's own caps, which is what [`Default`] hands back.
    pub const DEFAULT: DocumentLimits = DocumentLimits {
        objects: ObjectLimits::DEFAULT,
        model: ModelLimits::DEFAULT,
        scripts: ScriptLimits::DEFAULT,
    };

    /// The most that each may be.
    ///
    /// One that bounds how far something nests is no higher than its default, which is what the
    /// smallest stack of a thread has room for. One that bounds what is held in memory at once
    /// comes to no more than a gigabyte, which a 32-bit target can hand out, and one that
    /// bounds work to no more than some seconds of it for each time that it is done.
    #[must_use]
    pub const fn ceilings() -> DocumentLimits {
        DocumentLimits {
            objects: ObjectLimits {
                max_nest_depth: 256,
                max_name_len: 1 << 16,
                max_array_len: 1 << 20,
                max_dict_entries: 1 << 15,
                max_warnings: 1 << 20,
                max_xref_chain: 1 << 16,
                max_xref_decoded: 8 << 30,
                max_resolve_depth: 32,
                max_load_depth: 64,
                max_decoded_stream: 1 << 30,
                max_filters: 64,
                max_objstm_entries: 1 << 24,
                max_hinted_page_objects: 1 << 20,
            },
            model: ModelLimits {
                max_pages: 1 << 22,
                max_kids_followed_again: 1 << 22,
                max_page_content: 1 << 30,
                max_tree_entries: 1 << 21,
                max_label_bytes: 1 << 30,
                max_outline_bytes: 1 << 30,
                max_attachment_text: 1 << 30,
                max_link_areas: 1 << 23,
                max_field_bytes: 1 << 30,
                max_action_bytes: 1 << 30,
                max_dash_elements: 1 << 16,
                max_object_differences: 1 << 16,
                max_moved_compared: 4 << 30,
            },
            scripts: ScriptLimits {
                max_script_len: 1 << 20,
                max_script_total: 64 << 20,
                max_script_depth: 32,
                max_script_tokens: 1 << 18,
                max_script_steps: 1 << 24,
                max_calc_steps: 1 << 26,
                max_script_string: 1 << 20,
                max_script_array: 1 << 16,
                max_script_vars: 1 << 12,
                max_calc_fields: 1 << 16,
                max_script_functions: 1 << 12,
            },
        }
    }

    /// These, where none is past the most that it may be.
    pub(crate) fn checked(&self) -> Result<(), LimitRefusal> {
        let most = DocumentLimits::ceilings();
        /// Each limit by its name, with what is asked and the most that may be.
        macro_rules! each {
            ($($group:ident { $($field:ident),+ $(,)? })+) => {
                [$($((
                    concat!(stringify!($group), ".", stringify!($field)),
                    self.$group.$field as u64,
                    most.$group.$field as u64,
                )),+),+]
            };
        }
        let each: &[(&'static str, u64, u64)] = &each! {
            objects {
                max_nest_depth, max_name_len, max_array_len, max_dict_entries, max_warnings,
                max_xref_chain, max_xref_decoded, max_resolve_depth, max_load_depth,
                max_decoded_stream, max_filters, max_objstm_entries, max_hinted_page_objects,
            }
            model {
                max_pages, max_kids_followed_again, max_page_content, max_tree_entries,
                max_label_bytes, max_outline_bytes, max_attachment_text, max_link_areas,
                max_field_bytes, max_action_bytes, max_dash_elements, max_object_differences,
                max_moved_compared,
            }
            scripts {
                max_script_len, max_script_total, max_script_depth, max_script_tokens,
                max_script_steps, max_calc_steps, max_script_string, max_script_array,
                max_script_vars, max_calc_fields, max_script_functions,
            }
        };
        match each.iter().find(|(_, asked, ceiling)| asked > ceiling) {
            Some((limit, asked, ceiling)) => Err(LimitRefusal {
                limit,
                asked: *asked,
                ceiling: *ceiling,
            }),
            None => Ok(()),
        }
    }

    /// The same as a document carries it.
    pub(crate) fn held(&self) -> Held {
        Held::new(self.objects, self.model, self.scripts).with_above(Arc::new(*self))
    }
}

impl Default for DocumentLimits {
    fn default() -> DocumentLimits {
        DocumentLimits::DEFAULT
    }
}

/// What `document` is held to: what it was opened under, and the engine's own caps where who
/// opened it said nothing of them.
pub(crate) fn of(document: &CosDocument) -> &DocumentLimits {
    let said = document.limits().above();
    said.unwrap_or(&DocumentLimits::DEFAULT)
}

/// A limit that was asked past the most that it may be ([`crate::OpenError::Limit`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LimitRefusal {
    /// Which one, by its place in [`DocumentLimits`]: `objects.max_decoded_stream`.
    pub limit: &'static str,
    /// What was asked.
    pub asked: u64,
    /// The most that it may be ([`DocumentLimits::ceilings`]).
    pub ceiling: u64,
}

impl core::fmt::Display for LimitRefusal {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let LimitRefusal {
            limit,
            asked,
            ceiling,
        } = self;
        write!(
            f,
            "{limit} was set to {asked}, and may be {ceiling} at most"
        )
    }
}

impl std::error::Error for LimitRefusal {}
