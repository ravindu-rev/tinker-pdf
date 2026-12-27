//! A document that a limit stops, and one of its values that lets the document through.

use tinker_pdf::{Document, OpenOptions, WarningKind};

use crate::limits_support::limit;

mod drawing;
pub mod files;
mod objects;
#[allow(dead_code, reason = "the profiles of other suites are among them")]
#[path = "../icc_support/transforms.rs"]
mod profiles;

/// What is read of a file that is opened by some options, and whether the limit stopped it,
/// which is told by the error or the warning that the limit has, or by what is missing where
/// it says nothing.
pub type Read = fn(&[u8], &OpenOptions) -> bool;

/// A file and the two values of one limit: it is stopped at the one, and not at the other.
pub struct Case {
    pub limit: &'static str,
    pub stops: u128,
    pub passes: u128,
    pub file: fn() -> Vec<u8>,
    pub read: Read,
}

impl Case {
    /// A file that is stopped at `stops`, which is less than the default, and not there.
    pub fn lower(name: &'static str, stops: u128, file: fn() -> Vec<u8>, read: Read) -> Case {
        let passes = limit(name).0.value;
        assert!(stops < passes, "{name}: {stops} is less than {passes}");
        Case {
            limit: name,
            stops,
            passes,
            file,
            read,
        }
    }

    /// A file that is stopped at the default, and not at `passes`, which is more.
    pub fn higher(name: &'static str, passes: u128, file: fn() -> Vec<u8>, read: Read) -> Case {
        let (cap, _, most) = limit(name);
        let stops = cap.value;
        assert!(
            stops < passes && passes <= most,
            "{name}: {stops} and {passes}"
        );
        Case {
            limit: name,
            stops,
            passes,
            file,
            read,
        }
    }

    /// Whether the case is of a value that is less than the default.
    pub fn is_lower(&self) -> bool {
        limit(self.limit).0.value == self.passes
    }

    /// Opens the file at both values, and holds what each says to what it is to say.
    pub fn check(&self) {
        let (_, field, _) = limit(self.limit);
        let file = (self.file)();
        for (value, stops) in [(self.stops, true), (self.passes, false)] {
            let options = OpenOptions::default().with_limits(field.at(value));
            let stopped = (self.read)(&file, &options);
            assert_eq!(stopped, stops, "{} at {value}", self.limit);
        }
    }
}

/// `file`, opened.
pub fn opened(file: &[u8], options: &OpenOptions) -> Document {
    Document::open_with(file, options).expect("it opens")
}

/// Whether the document says `kind`.
pub fn warned(doc: &Document, kind: WarningKind) -> bool {
    doc.warnings().iter().any(|warning| warning.kind == kind)
}

/// Every case there is.
pub fn all() -> Vec<Case> {
    let mut cases = objects::cases();
    cases.extend(drawing::cases());
    cases
}

/// The limits that may be more than they are by default and have no case of that, since the
/// file, or what is made of it, would be too large for a test.
pub const TOO_LARGE: &[(&str, &str)] = &[
    (
        "objects.max_decoded_stream",
        "128 MiB that a stream decodes to",
    ),
    (
        "objects.max_objstm_entries",
        "a million objects in one stream",
    ),
    (
        "objects.max_hinted_page_objects",
        "four thousand objects of one page, linearized",
    ),
    ("model.max_pages", "two million pages"),
    ("model.max_page_content", "512 MiB of content"),
    ("model.max_label_bytes", "64 MiB of labels"),
    ("model.max_outline_bytes", "256 MiB of titles"),
    ("model.max_attachment_text", "256 MiB of names"),
    ("model.max_link_areas", "a million quadrilaterals"),
    ("model.max_field_bytes", "256 MiB of values"),
    ("model.max_action_bytes", "256 MiB of addresses"),
    ("model.max_moved_compared", "256 MiB compared"),
    (
        "scripts.max_calc_fields",
        "four thousand fields, each looked for among all of them",
    ),
    (
        "images.max_jbig2_symbol_pixels",
        "a symbol of 67 million pixels",
    ),
    (
        "images.max_jbig2_text_instances",
        "four million symbols, placed",
    ),
    (
        "images.max_jbig2_work_multiple",
        "134 million steps of decoding",
    ),
    (
        "colours.max_named_colours",
        "a profile that lists more is past `colours.max_icc_bytes`",
    ),
    (
        "colours.max_clut_entries",
        "a profile whose tables have more is past `colours.max_icc_bytes`",
    ),
    ("colours.max_calc_work", "67 million steps"),
    ("content.max_object_bytes", "64 MiB of objects"),
    ("drawing.max_display_list_bytes", "64 MiB of calls"),
    ("drawing.max_mesh_work", "67 million pixels"),
];
