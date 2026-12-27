//! A document that a limit stops, and one of its values that lets the document through.

use tinker_pdf::{Document, OpenOptions, WarningKind};

use crate::limits_support::limit;
use crate::written_support::synthesised;

mod archives;
#[path = "../../../tinker-pdf-3d/tests/support/mod.rs"]
mod artworks;
mod books;
#[path = "../epub_support/mod.rs"]
mod books_support;
mod drawing;
pub mod files;
mod loose;
#[path = "../mathml_support/mod.rs"]
mod mathematics;
mod objects;
#[path = "../xps_support/mod.rs"]
mod packages;
#[allow(dead_code, reason = "the profiles of other suites are among them")]
#[path = "../icc_support/transforms.rs"]
mod profiles;
mod reading;
mod set;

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

    /// Opens the file at both values, and says of each that does not what it is to do.
    pub fn failures(&self) -> Vec<String> {
        let (_, field, _) = limit(self.limit);
        let file = (self.file)();
        let mut failures = Vec::new();
        for (value, stops) in [(self.stops, true), (self.passes, false)] {
            let options = OpenOptions::default().with_limits(field.at(value));
            if (self.read)(&file, &options) != stops {
                let does = if stops { "lets it through" } else { "stops it" };
                failures.push(format!("{} at {value} {does}", self.limit));
            }
        }
        failures
    }
}

/// `file`, opened.
pub fn opened(file: &[u8], options: &OpenOptions) -> Document {
    Document::open_with(file, options).expect("it opens")
}

/// `file`, opened as the document that it is made, which is whole whatever a limit has left
/// out of it.
pub fn made(file: &[u8], options: &OpenOptions) -> Document {
    synthesised("a document under a limit", opened(file, options))
}

/// Whether the document says `kind`.
pub fn warned(doc: &Document, kind: WarningKind) -> bool {
    doc.warnings().iter().any(|warning| warning.kind == kind)
}

/// Every case there is.
pub fn all() -> Vec<Case> {
    let mut cases = objects::cases();
    cases.extend(drawing::cases());
    cases.extend(loose::cases());
    cases.extend(archives::cases());
    cases.extend(books::cases());
    cases.extend(set::cases());
    cases.extend(reading::cases());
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
    ("images.max_bmp_samples", "a picture of 67 million samples"),
    ("images.max_gif_samples", "a picture of 67 million samples"),
    ("images.max_webp_samples", "a picture of 67 million samples"),
    ("images.max_animation_samples", "a billion samples, decoded"),
    (
        "formats.max_synthesised_pdf",
        "half a gigabyte of a document",
    ),
    ("formats.max_gunzipped_bytes", "half a gigabyte, inflated"),
    ("formats.max_xps_elements", "a million elements"),
    ("formats.max_xps_segments", "eight million segments"),
    ("formats.max_xps_glyphs", "two million glyphs"),
    ("formats.max_unpacked_face", "16 MiB of a font"),
    ("formats.max_text_characters", "sixteen million characters"),
    ("zip.max_entry_bytes", "128 MiB of an entry"),
    ("zip.max_inflated_total", "a gigabyte, inflated"),
    ("xml.max_html_clone_bytes", "64 MiB of copies"),
    ("css.max_tokens", "four million tokens"),
    ("layout.max_boxes", "two million boxes"),
    ("layout.max_break_work", "four million characters"),
    ("layout.max_layout_work", "sixteen million steps"),
    ("layout.max_pages", "65 thousand pages"),
    ("svg.max_segments", "a million segments"),
    ("reading.max_annotation_bytes", "64 MiB of notes"),
    ("reading.max_structure_bytes", "64 MiB of what elements say"),
    (
        "reading.max_associated_file_bytes",
        "64 MiB of descriptions",
    ),
    ("reading.max_output_intent_bytes", "64 MiB of conditions"),
    ("reading.max_measure_bytes", "64 MiB of names"),
    (
        "reading.max_judged_multiple",
        "a gigabyte of content, gone through",
    ),
    (
        "search.max_attachment_bytes",
        "32 MiB of a document in another",
    ),
    ("search.max_document_words", "four million words"),
    ("artwork.max_artwork_bytes", "64 MiB of names of views"),
    ("artwork.max_decoded_bytes", "256 MiB of a scene"),
    (
        "artwork.max_decode_steps",
        "a quarter of a billion steps of decoding",
    ),
    (
        "artwork.max_drawn_samples",
        "four billion samples of a drawing",
    ),
];
