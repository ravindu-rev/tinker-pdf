//! The determinism roster (K-07): every test that holds a fingerprint across
//! targets.
//!
//! Ruling 4 is proved by tests that hash what the engine made and compare it
//! with a value committed in the tree, on every target they run on: Linux and
//! Windows in CI's tests on every pull request, and `wasm32-wasip1` locally.
//! Such a test proves nothing where it does not run, and an `#[ignore]` added
//! one afternoon leaves a green tick behind it. So each test is named here,
//! and `cargo xtask determinism` holds each to being a `#[test]` in its file
//! with no `#[ignore]`. A row that lands a fingerprint adds its entry in the
//! same commit.

use std::path::Path;

/// One cross-target fingerprint test.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fingerprint {
    /// Its file, from the repository root.
    pub file: &'static str,
    /// Its name.
    pub test: &'static str,
}

/// Every cross-target fingerprint test, and the counted guards held beside
/// them.
pub const ROSTER: &[Fingerprint] = &[
    // The render and document hashes, and the display list's replay of every
    // fingerprinted page.
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "rendering_is_stable_across_targets",
    },
    // Stem darkening (FT-04a): each stem's width at 8 to 16 pixels an em
    // against the design's table, and the page drawn with it off held to the
    // fingerprints recorded before it existed.
    Fingerprint {
        file: "crates/tinker-pdf/tests/stem_darkening.rs",
        test: "stem_width_at_8_to_16_px_is_the_designed_amount",
    },
    Fingerprint {
        file: "crates/tinker-pdf/tests/stem_darkening.rs",
        test: "darkening_off_changes_no_pixel",
    },
    // The same pages rendered at sixteen bits a component, each sample high
    // byte first (RC-07.15).
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "sixteen_bit_rendering_is_stable_across_targets",
    },
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "the_synthesised_document_is_the_same_bytes_on_every_target",
    },
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "the_synthesised_fixed_document_is_the_same_bytes_on_every_target",
    },
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "the_synthesised_book_is_the_same_bytes_on_every_target",
    },
    // The default save of a page drawing a Type 1 font, its program cut down
    // (FT-11.4).
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "the_saved_type1_subset_is_the_same_bytes_on_every_target",
    },
    // The same page saved with its Type 1 program converted to CFF and cut
    // (FT-11.8).
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "the_converted_type1_font_is_the_same_bytes_on_every_target",
    },
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "a_display_list_replays_every_fingerprinted_page_byte_for_byte",
    },
    // Every fingerprinted page drawn twice through a warm document cache and
    // twice through a starved one, held to its fingerprint (P-16).
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "warm_and_starved_caches_render_the_fingerprints",
    },
    // The same with each budget stated at open, which charges the parsed
    // objects beside the cache: a budget of zero keeps no object (P-16.8).
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "budgets_stated_at_open_render_the_fingerprints",
    },
    // Every fingerprinted page's command stream replayed byte for byte, and
    // its bytes' hash (RC-18.4).
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "a_command_stream_replays_every_fingerprinted_page_byte_for_byte",
    },
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "the_command_stream_is_the_same_bytes_on_every_target",
    },
    // Every fingerprinted page's mark box, from the page analysis.
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "the_mark_boxes_are_the_same_on_every_target",
    },
    // Every fingerprinted page drawn in four bands, held to its fingerprint.
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "banded_rendering_reproduces_every_fingerprint",
    },
    // Every fingerprinted page walked and drawn in bands on 2, 3, 4 and 7
    // threads of the engine's pool, held to its fingerprint: on the caller on
    // `wasm32-wasip1`.
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "parallel_and_banded_renders_are_the_fingerprints",
    },
    // An annotation edit appended and its page patched by the rectangle it
    // changed, and the same page rendered whole, at one fingerprint.
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "a_patched_render_reproduces_the_edited_pages_fingerprint",
    },
    // The SVG writer's output for every fingerprinted page.
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "svg_output_is_stable_across_targets",
    },
    // A page under each device-dependent key applied — the transfer
    // functions, black generation and undercolour removal on ink, flatness,
    // smoothness, stroke adjustment, the alpha source and text knockout — and
    // each halftone type screening the 1-bit output (RC-08.11).
    Fingerprint {
        file: "crates/tinker-pdf/tests/device_state.rs",
        test: "device_dependent_rendering_is_stable_across_targets",
    },
    // FO-22.2: a page of lines and one of filled rules, each too thin for a
    // press, drawn for print at the least width a line has there.
    Fingerprint {
        file: "crates/tinker-pdf/tests/print_marks.rs",
        test: "a_print_render_s_hairlines_are_stable_across_targets",
    },
    // The engine's own sRGB profile, computed on the build host by
    // `tinker-pdf-color/build.rs`: its bytes on every target (RC-19).
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "the_first_party_srgb_profile_is_one_byte_string_on_every_target",
    },
    // Every transform RC-20 reads, by what it answers over a fixed grid of
    // inputs, and a page drawn through version 5 profiles (RC-20.14).
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "icc_transforms_are_stable_across_targets",
    },
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "a_v5_profiled_page_renders_the_same_on_every_target",
    },
    // The bytes a save that embeds missing fonts writes (FT-12).
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "the_rewritten_document_with_embedded_faces_is_the_same_bytes_on_every_target",
    },
    // Every answer of the font measurement API over a committed Liberation
    // face, text lengths at fractional sizes among them (FT-16.5).
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "font_measurements_are_stable_across_targets",
    },
    // A page read under every extraction option, its boxes its glyphs'
    // outlines, written as JSON in logical and in content order (FT-17.13).
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "extraction_options_are_stable_across_targets",
    },
    // The text model of a page showing every character flag and every kind of
    // vector block, as it stands and turned, written as JSON (FT-18.12).
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "the_text_model_is_stable_across_targets",
    },
    // A document's layout text, as two grids and in the stream's order, in
    // UTF-8, UTF-16 and every single-byte encoding (FT-19.8).
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "layout_text_is_stable_across_targets",
    },
    // A document search's hits, their quads and texts, under every option
    // (FT-21.2).
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "document_search_is_stable_across_targets",
    },
    // The five word-box formats of built pages and a model filled with no
    // page (FT-24.5).
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "word_box_formats_are_stable_across_targets",
    },
    // A page's detected links written as link annotations and saved
    // (FT-36.2).
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "created_links_are_the_same_bytes_on_every_target",
    },
    // A page with one edit of each kind made to its objects, saved
    // (ED-01.18).
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "an_edited_document_is_the_same_bytes_on_every_target",
    },
    // A template's placeholders replaced by values in faces handed over and by
    // name, along lines and down a column, saved (ED-03.3).
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "a_replaced_page_is_the_same_bytes_on_every_target",
    },
    // A page whose paragraphs were given other texts: a justified one on turned lines, one
    // from the right, one down columns and one in a face that lacks a character, saved
    // (ED-02.16a).
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "an_edited_paragraph_is_the_same_bytes_on_every_target",
    },
    // The text of every annotation of the subtype fixture page, written as
    // JSON (FT-27.3).
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "annotation_text_is_stable_across_targets",
    },
    // A page of annotations added and then edited every way they can be: the
    // file, and the page it draws (AN-06.5).
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "edited_annotations_are_stable_across_targets",
    },
    // The inferred reading order and its regions over the two-column,
    // footnoted, furnished and table fixtures (FT-30.5).
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "the_inferred_order_is_stable_across_targets",
    },
    // The files the JPEG 2000 encoder writes for a tiled, layered picture in
    // a position progression, by the 5/3 and by the 9/7 (ED-26.15).
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "jpx_encoding_is_stable_across_targets",
    },
    // A document's tables, joined, nested, aligned and stated, written out in
    // the four formats (FT-32.7a).
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "table_exports_are_stable_across_targets",
    },
    // A book exported as Markdown and in chunks, by its tags and by what its
    // pages draw (FT-25.10).
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "markdown_export_is_stable_across_targets",
    },
    // A document saved with what its glyphs' outlines were read as written
    // into its fonts (FT-35.5).
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "a_corrected_to_unicode_is_stable_across_targets",
    },
    // The streams the Brotli encoder writes at each of its levels (FO-18.1).
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "brotli_encoding_is_stable_across_targets",
    },
    // The datastreams the JPEG encoder writes at its defaults, and by the
    // progressive process on Huffman tables of each scan's own (ED-28.4).
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "jpeg_encoding_is_stable_across_targets",
    },
    // The segments the JBIG2 encoder writes a page of print as, one region and
    // symbols (ED-27.7).
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "jbig2_encoding_is_stable_across_targets",
    },
    // The files the lossless WebP encoder writes three pictures as at each of its
    // efforts (FO-07a.1).
    Fingerprint {
        file: "crates/tinker-pdf-filters/tests/fingerprints.rs",
        test: "webp_encoding_is_stable_across_targets",
    },
    // The files the JPEG XR encoder writes two pictures as, without loss and
    // with some (FO-20.1).
    Fingerprint {
        file: "crates/tinker-pdf-filters/tests/fingerprints.rs",
        test: "jxr_encoding_is_stable_across_targets",
    },
    // The samples a save resamples a picture to by each of its filters
    // (ED-25.4).
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "image_resampling_is_stable_across_targets",
    },
    // The archival packet's hash.
    Fingerprint {
        file: "crates/tinker-pdf/tests/pdfa_writer.rs",
        test: "the_archival_fixture_hashes_the_same_on_every_target",
    },
    // The shaped page's pixels.
    Fingerprint {
        file: "crates/tinker-pdf/tests/epub_shaped.rs",
        test: "the_shaped_page_renders_to_the_bytes_it_always_did",
    },
    // Every glyph of the twelve Liberation faces hinted at the sizes small
    // text is read at and the larger ones the hinting design names
    // (FT-04b.14).
    Fingerprint {
        file: "crates/tinker-pdf-font/tests/hinting_fingerprints.rs",
        test: "hinted_outlines_of_the_committed_faces_are_stable_across_targets",
    },
    // A page of CFF and Type 1 glyphs drawn hinted by the stems and zones
    // they declare, at 9 to 16 pixels an em (FT-04c.8).
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "postscript_hinting_is_stable_across_targets",
    },
    // A page of a face that carries no hints, in TrueType, CFF and Type 1
    // programs, drawn by the autohinter at 8 to 16 pixels an em (FT-04d.7).
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "autohinted_text_is_stable_across_targets",
    },
    // The render options' pinned hashes.
    Fingerprint {
        file: "crates/tinker-pdf/tests/render_options.rs",
        test: "ink_output_is_pinned",
    },
    Fingerprint {
        file: "crates/tinker-pdf/tests/render_options.rs",
        test: "transparent_and_premultiplied_output_is_pinned",
    },
    Fingerprint {
        file: "crates/tinker-pdf/tests/render_options.rs",
        test: "hard_edged_output_is_pinned",
    },
    Fingerprint {
        file: "crates/tinker-pdf/tests/render_options.rs",
        test: "levels_rules_and_widths_are_pinned",
    },
    // The forced-colour page with and without fill-to-stroke (RC-09.6).
    Fingerprint {
        file: "crates/tinker-pdf/tests/render_options.rs",
        test: "forced_colour_output_is_pinned",
    },
    // A /NoZoom and /NoRotate annotation on a turned page at a magnification
    // other than 1 (RC-13.4).
    Fingerprint {
        file: "crates/tinker-pdf/tests/render_options.rs",
        test: "placed_annotation_output_is_pinned",
    },
    // A render whose override turns a group of a radio-button collection on
    // past a locked member (RC-14.3).
    Fingerprint {
        file: "crates/tinker-pdf/tests/render_options.rs",
        test: "overridden_layer_output_is_pinned",
    },
    // The bitmap toolbox's every operation over one golden: the maps, the
    // reductions, scale, subsample and conversion (RC-09.6).
    Fingerprint {
        file: "crates/tinker-pdf/tests/bitmap_toolbox.rs",
        test: "the_toolbox_is_stable_across_targets",
    },
    // Every plate of the separations fixture, beside its dimensions: spots
    // in fills, text, groups, an image, a shading and a mesh (RC-04.16).
    Fingerprint {
        file: "crates/tinker-pdf/tests/separations.rs",
        test: "separations_are_stable_across_targets",
    },
    // A page proofed through a LUT CMYK profile handed over, through its own
    // output intent, showing its paper, and through a matrix/TRC RGB profile
    // (RC-05.5).
    Fingerprint {
        file: "crates/tinker-pdf/tests/soft_proof.rs",
        test: "proofed_pages_are_stable_across_targets",
    },
    // The halftone page screened to one bit by ordered dither and by error
    // diffusion, at two scales (RC-06.6).
    Fingerprint {
        file: "crates/tinker-pdf/tests/render_options.rs",
        test: "halftones_are_stable_across_targets",
    },
    // Text drawn in a panel's RGB and BGR stripes, at the default contrast
    // and at level 4 (RC-10.6).
    Fingerprint {
        file: "crates/tinker-pdf/tests/lcd_text.rs",
        test: "lcd_text_is_stable_across_targets",
    },
    // The render controls' page under each class culled, each preset and
    // each class forced black (RC-12.3).
    Fingerprint {
        file: "crates/tinker-pdf/tests/render_options.rs",
        test: "render_controls_are_stable_across_targets",
    },
    // The layout-only page drawn with every image its placeholder (RC-12.4).
    Fingerprint {
        file: "crates/tinker-pdf/tests/render_options.rs",
        test: "layout_only_output_is_pinned",
    },
    // Every fingerprint fixture drawn progressively, paused every k events,
    // finishing as the direct render (RC-15.4).
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "a_render_paused_every_k_events_is_the_direct_render",
    },
    // MS-01's guard suite: its roster of guards, and the work counts it pins
    // for every target.
    Fingerprint {
        file: "crates/tinker-pdf/tests/guards.rs",
        test: "every_guard_is_landed_or_owed",
    },
    Fingerprint {
        file: "crates/tinker-pdf/tests/guards.rs",
        test: "the_tally_counts_the_same_on_every_target",
    },
    // MS-01's A4 glyph-mask guard: the masks a 5 600-glyph page rasterises,
    // held on every target to its distinct keys, and its hits to 98 %.
    Fingerprint {
        file: "crates/tinker-pdf/tests/guards.rs",
        test: "a4_glyph_masks_rasterised_are_at_most_their_distinct_keys",
    },
    // MS-01's A1 lookup guard: the nodes one page lookup reads, held on every
    // target to its root and depth x fan-out under it.
    Fingerprint {
        file: "crates/tinker-pdf/tests/guards.rs",
        test: "a1_page_lookup_reads_at_most_depth_times_fan_out_nodes",
    },
    // MS-01's A1 total, A2 and A10 guards: a page loop over the 10 000-page
    // tree within 3 x 10 000 visits, every A2 leg's work linear in its pages,
    // and the allocations a page of three page loops costs flat in the pages.
    Fingerprint {
        file: "crates/tinker-pdf/tests/guards.rs",
        test: "a1_every_page_of_ten_thousand_costs_at_most_thirty_thousand_visits",
    },
    Fingerprint {
        file: "crates/tinker-pdf/tests/guards.rs",
        test: "a2_text_is_linear_in_pages",
    },
    Fingerprint {
        file: "crates/tinker-pdf/tests/guards.rs",
        test: "a2_render_all_at_36_dpi_is_linear_in_pages",
    },
    Fingerprint {
        file: "crates/tinker-pdf/tests/guards.rs",
        test: "a2_rewrite_is_linear_in_pages",
    },
    Fingerprint {
        file: "crates/tinker-pdf/tests/guards.rs",
        test: "a2_subset_is_linear_in_pages",
    },
    Fingerprint {
        file: "crates/tinker-pdf/tests/guards.rs",
        test: "a2_validation_is_linear_in_pages",
    },
    Fingerprint {
        file: "crates/tinker-pdf/tests/guard_allocations.rs",
        test: "a10_page_lookup_allocates_a_flat_amount_per_page",
    },
    Fingerprint {
        file: "crates/tinker-pdf/tests/guard_allocations.rs",
        test: "a10_text_allocates_a_flat_amount_per_page",
    },
    Fingerprint {
        file: "crates/tinker-pdf/tests/guard_allocations.rs",
        test: "a10_render_all_at_36_dpi_allocates_a_flat_amount_per_page",
    },
    // MS-01's A2 editor legs: every page turned, a second document's every
    // page imported, two halves kept and saved, and every page redacted.
    Fingerprint {
        file: "crates/tinker-pdf/tests/guards.rs",
        test: "a2_rotate_is_linear_in_pages",
    },
    Fingerprint {
        file: "crates/tinker-pdf/tests/guards.rs",
        test: "a2_merge_is_linear_in_pages",
    },
    Fingerprint {
        file: "crates/tinker-pdf/tests/guards.rs",
        test: "a2_split_is_linear_in_pages",
    },
    Fingerprint {
        file: "crates/tinker-pdf/tests/guards.rs",
        test: "a2_redaction_is_linear_in_pages",
    },
    // P-18's guards: a generated book's work at 1 000 chapters within 11 times
    // its work at 100, A2's, and every other producer's at ten times its
    // input within 11 times its work at the input.
    Fingerprint {
        file: "crates/tinker-pdf/tests/guards.rs",
        test: "a2_a_thousand_chapter_book_costs_at_most_eleven_times_a_hundred",
    },
    Fingerprint {
        file: "crates/tinker-pdf/tests/producer_work.rs",
        test: "every_producer_is_linear_in_its_input",
    },
    // FT-22.2's guard, in MS-01's suite: indexing 4n documents of words of
    // their own costs at most A2's 4.4 times indexing n.
    Fingerprint {
        file: "crates/tinker-pdf/tests/text_index.rs",
        test: "building_the_index_is_counted_linear",
    },
    // ED-01.16's guard, in MS-01's suite: every page read into objects, two of
    // each edited and the document saved, at A2's sizes and within its 4.4.
    Fingerprint {
        file: "crates/tinker-pdf/tests/page_objects.rs",
        test: "editing_every_page_is_linear",
    },
    // FT-22.4's guard, in MS-01's suite: an error-tolerant term's walk enters
    // no more dictionary prefixes than lie within its distance of a prefix of
    // the term.
    Fingerprint {
        file: "crates/tinker-pdf/tests/text_index.rs",
        test: "the_fuzzy_walk_enters_only_prefixes_it_can_accept",
    },
    // MS-01's A3 guard: the fonts a page's render and text read, at most the
    // distinct `/Font` entries its content selects a font by.
    Fingerprint {
        file: "crates/tinker-pdf/tests/guards.rs",
        test: "a3_fonts_resolved_per_page_are_at_most_the_fonts_it_uses",
    },
    // MS-01's A5 legs: no stream decoded twice in a save, a render, a text
    // extraction, an image extraction or a merge's save.
    Fingerprint {
        file: "crates/tinker-pdf/tests/guards.rs",
        test: "a5_a_save_decodes_each_stream_at_most_once",
    },
    Fingerprint {
        file: "crates/tinker-pdf/tests/guards.rs",
        test: "a5_a_render_decodes_each_stream_at_most_once",
    },
    Fingerprint {
        file: "crates/tinker-pdf/tests/guards.rs",
        test: "a5_text_decodes_each_stream_at_most_once",
    },
    Fingerprint {
        file: "crates/tinker-pdf/tests/guards.rs",
        test: "a5_image_extraction_decodes_each_stream_at_most_once",
    },
    Fingerprint {
        file: "crates/tinker-pdf/tests/guards.rs",
        test: "a5_a_merge_decodes_each_stream_at_most_once",
    },
    // MS-01's A6 guard: what a merge's deduplication decodes, no byte-identical
    // copy and each differing encoding under one dictionary once.
    Fingerprint {
        file: "crates/tinker-pdf/tests/guards.rs",
        test: "a6_merge_deduplication_decodes_no_copy_and_each_differing_encoding_once",
    },
    // MS-01's A7 guard, its JPEG half: a JPEG drawn at a quarter of its size
    // each way transforms at most four samples a drawn pixel, on every target.
    Fingerprint {
        file: "crates/tinker-pdf/tests/images.rs",
        test: "a_jpeg_drawn_at_a_quarter_transforms_four_samples_a_pixel",
    },
    // MS-01's A7 guard, its JPX half: a JPEG 2000 image drawn at a quarter of
    // its size each way synthesises two levels fewer a tile-component, on
    // every target.
    Fingerprint {
        file: "crates/tinker-pdf/tests/jpx_images.rs",
        test: "a_jpx_image_drawn_at_a_quarter_decodes_two_levels_fewer",
    },
    // P-22's converter guard: the colours an image asks of its space's
    // conversion do not grow with its pixels, and what it allocates does not
    // grow with its colours (A10), on every target.
    Fingerprint {
        file: "crates/tinker-pdf/tests/image_conversion.rs",
        test: "a_converter_is_chosen_once_per_image",
    },
    Fingerprint {
        file: "crates/tinker-pdf/tests/image_conversion.rs",
        test: "an_image_converts_in_allocations_flat_in_its_colours",
    },
    // P-22's transform guard: the transforms built over a document are at
    // most its distinct profile keys, and the icc page rendered twice through
    // one document is its fingerprint both times, on every target.
    Fingerprint {
        file: "crates/tinker-pdf/tests/icc_cache.rs",
        test: "transforms_built_are_at_most_the_distinct_keys",
    },
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "the_icc_page_rendered_twice_through_one_document_is_its_fingerprint",
    },
    // P-23's cell guard: the cells a document's fills rasterise are at most
    // their distinct keys, and the tiling page rendered twice through one
    // document is its fingerprint both times, on every target.
    Fingerprint {
        file: "crates/tinker-pdf/tests/pattern_cache.rs",
        test: "cell_rasterisations_are_at_most_the_distinct_keys",
    },
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "the_tiling_page_rendered_twice_through_one_document_is_its_fingerprint",
    },
    // MS-01's A8 guard: the PNG path's whole-image scratch, none, and its
    // peak with the file at most 1.2 x the image.
    Fingerprint {
        file: "crates/tinker-pdf/tests/guards.rs",
        test: "a8_the_png_path_holds_at_most_one_image_of_scratch",
    },
    // MS-01's A9 guard, its page half: every page walk on 2, 3, 4 and 7
    // threads is the serial walk, pixels, warnings and text, on every target,
    // `wasm32-wasip1` walking on the caller.
    Fingerprint {
        file: "crates/tinker-pdf/tests/guards.rs",
        test: "a9_page_walks_are_the_serial_walk_at_2_3_4_and_7_threads",
    },
    // MS-01's A9 guard, its band half: every page drawn in bands on 2, 3, 4
    // and 7 threads is the page drawn whole, pixels and warnings, on every
    // target, `wasm32-wasip1` cutting and stitching on the caller.
    Fingerprint {
        file: "crates/tinker-pdf/tests/guards.rs",
        test: "a9_band_renders_are_the_serial_page_at_2_3_4_and_7_threads",
    },
    // RC-16.3: the text page's PNG drawn in bands, its bytes pinned.
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "a_page_rendered_in_bands_to_png_is_the_same_bytes_on_every_target",
    },
    // MS-08's counted guard: the requests page one of the linearized fixture
    // and of its unlinearized twin makes, measured once and held on every
    // target beside the row's ceilings.
    Fingerprint {
        file: "crates/tinker-pdf/tests/streaming_open.rs",
        test: "a_linearized_first_page_costs_at_most_six_requests_and_never_its_main_table",
    },
    Fingerprint {
        file: "crates/tinker-pdf/tests/streaming_open.rs",
        test: "the_same_pages_unlinearized_cost_their_tail_table_and_page_one_in_at_most_twelve_requests",
    },
    // FT-20.3's counted guard: a hostile search pattern enters at most its
    // program's states times one more than the line's length, on every
    // target the guard suite runs on.
    Fingerprint {
        file: "crates/tinker-pdf-content/tests/regex_match.rs",
        test: "a_hostile_pattern_costs_work_linear_in_the_text",
    },
    // ED-13.8: three documents merged under each renaming and each outline mode,
    // with one of each kind of thing a merge joins, by their files and by the
    // pictures of their pages.
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "merged_documents_are_the_same_bytes_on_every_target",
    },
    // ED-42.2: a document of every other format the engine opens put among a
    // PDF's pages, by the file saved.
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "pages_of_every_format_put_into_a_pdf_are_the_same_bytes_on_every_target",
    },
    // ED-35.4: the glyphs of a Type 3 font redacted whose procedures say words, by the
    // file it is saved in.
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "redacted_glyphs_are_the_same_bytes_on_every_target",
    },
    // ED-36e.5: a document that says elsewhere what was redacted, by the file it is saved
    // in.
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "a_scrubbed_document_is_the_same_bytes_on_every_target",
    },
    // ED-36c.2: a redacted page that is left as one image, by the file it is saved in.
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "a_flattened_page_is_the_same_bytes_on_every_target",
    },
    // ED-22.4: two versions of one document compared, by the report as JSON and as
    // text.
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "a_comparison_is_the_same_bytes_on_every_target",
    },
    // ED-23.5: two versions of one document compared by their pictures, by the report
    // in both its forms and the picture of the pages that differ.
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "an_overlay_of_two_pages_is_the_same_on_every_target",
    },
    // The shaper's own fingerprints.
    Fingerprint {
        file: "crates/tinker-pdf-shape/tests/fingerprints.rs",
        test: "shaping_is_stable_across_targets",
    },
    Fingerprint {
        file: "crates/tinker-pdf-shape/tests/fingerprints.rs",
        test: "bidi_is_stable_across_targets",
    },
    // FT-07b.8: columns of mixed orientation through faces built in the test.
    Fingerprint {
        file: "crates/tinker-pdf-shape/tests/fingerprints.rs",
        test: "vertical_shaping_is_stable_across_targets",
    },
    // FT-07b.7: columns of the variable faces built in the test, as they
    // stand and at instances across their design space.
    Fingerprint {
        file: "crates/tinker-pdf-shape/tests/fingerprints.rs",
        test: "varied_columns_are_stable_across_targets",
    },
    // FT-07c.18: the `MORX` sections and a face built in the test, shaped
    // through their AAT tables at a size.
    Fingerprint {
        file: "crates/tinker-pdf-shape/tests/fingerprints.rs",
        test: "aat_shaping_is_stable_across_targets",
    },
    // FT-07d.15: the vendored Graphite faces and the synthetic ones
    // `graphite.rs` assembles, shaped through their passes.
    Fingerprint {
        file: "crates/tinker-pdf-shape/tests/fingerprints.rs",
        test: "graphite_shaping_is_stable_across_targets",
    },
    // FT-07a.6: a variable face built in the test, shaped as it stands and
    // at instances across its design space.
    Fingerprint {
        file: "crates/tinker-pdf-shape/tests/fingerprints.rs",
        test: "varied_shaping_is_stable_across_targets",
    },
    // FT-07e.4: runs justified by a `JSTF` built in the test and elongated
    // by kashida through an Arabic face built there.
    Fingerprint {
        file: "crates/tinker-pdf-shape/tests/fingerprints.rs",
        test: "justified_shaping_is_stable_across_targets",
    },
    // FT-07d.13: runs justified by the levels a compiled Graphite face and
    // one built in the test state, and by the white space of one that states
    // none.
    Fingerprint {
        file: "crates/tinker-pdf-shape/tests/fingerprints.rs",
        test: "graphite_justification_is_stable_across_targets",
    },
    // FT-20.4: a pattern of each construct family searched under every
    // combination of the search options' switches, its hits' quads pinned.
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "regex_search_is_stable_across_targets",
    },
    // FT-23.3: hits, selections under each snap, their copies, rectangles
    // copied and points carried to and from a picture, on turned and
    // right-to-left pages.
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "selection_is_stable_across_targets",
    },
    // FT-26.3: a built page's vector items, their scopes and the drawings they
    // cluster into, every number by its bits.
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "vector_data_is_stable_across_targets",
    },
    // A template's values read from one page: fields placed against labels,
    // a missing label, column guides and a region in place (FT-33.3).
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "template_values_are_stable_across_targets",
    },
    // FT-34.7: the formulas of a page laid out from their MathML, read off
    // what it draws and from the structure that states them: each one's box by
    // its bits, its characters' places, its MathML and its LaTeX.
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "page_mathematics_is_stable_across_targets",
    },
    // FT-28.6: a page's image listing — one image placed on every path, by
    // the page's content, a tiling cell, a soft mask's group and an
    // annotation's appearance, and a JPEG 2000 image's opacity channel.
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "the_image_listing_is_stable_across_targets",
    },
    // FT-29.9: the file a page's image of each kind is handed back as —
    // JPEG, JP2, a fax's TIFF, JBIG2 and five PNGs — with each placement's
    // resolution.
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "image_files_are_stable_across_targets",
    },
    // FT-22.5: a full-text index's dictionary and its answers to a query
    // table over the committed PDFs and a built document, every hit's words
    // with their pages and quads.
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "text_index_answers_are_stable_across_targets",
    },
    // AN-10b.7: the places twenty points of one map of each projection show,
    // and the points that show them.
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "places_on_maps_are_stable_across_targets",
    },
    // ED-45.4: a justified text box, Latin, Hebrew and Japanese in an
    // embedded face and a named one, written as a document.
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "a_filled_text_box_is_the_same_bytes_on_every_target",
    },
    // ED-18.2: a document's outline set on pages of its own, the saved file
    // and the pixels of those pages.
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "a_table_of_contents_is_the_same_on_every_target",
    },
    // ED-15.4: a header and a footer of tokens on a turned page, the saved
    // file and the page's pixels.
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "a_paginated_page_is_the_same_on_every_target",
    },
    // ED-14.2: the Bates numbers of two documents, the saved files and the
    // pixels of the last page of each.
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "a_numbered_page_is_the_same_on_every_target",
    },
    // ED-16.2: a picture under a turned page, a text over it for paper and an
    // SVG as an annotation for a screen, the saved file and the page's pixels
    // for each of the two.
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "a_watermarked_page_is_the_same_on_every_target",
    },
    // FO-22.1: a turned page of two inks and a spot with a printer's marks round it,
    // as annotations and in its content, the saved files and the pixels.
    Fingerprint {
        file: "crates/tinker-pdf/tests/print_marks.rs",
        test: "a_page_with_a_printer_s_marks_is_the_same_on_every_target",
    },
    // FO-09c.1: a stream of PWG Raster of a page as grey, black, sRGB, ink, bits,
    // Adobe RGB at eight bits and sixteen, and its plates.
    Fingerprint {
        file: "crates/tinker-pdf/tests/print_streams.rs",
        test: "a_page_of_pwg_raster_is_the_same_on_every_target",
    },
    // ED-10.3: pages laid on the pages of a document by a map that repeats, in a
    // layer, the saved file and the pixels of every page.
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "an_overlaid_document_is_the_same_on_every_target",
    },
    // ED-08.6: a sheet with four pages on it, a line around each and marks to cut
    // and register it by, the saved file and its pixels.
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "an_imposed_sheet_is_the_same_on_every_target",
    },
    // ED-19.3: the frames of every style of a transition between two pages.
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "the_frames_of_a_transition_are_the_same_on_every_target",
    },
    // The pixels of a page whose 3D annotations show their artwork, by views
    // that state everything a view can (AN-11b.6).
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "a_page_of_artworks_is_the_same_on_every_target",
    },
    // ED-04.6: the file of one cleaned page and the form it draws.
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "a_cleaned_page_is_the_same_bytes_on_every_target",
    },
    // ED-05.3: the file of one page whose text is drawn as outlines, of a face and of a
    // Type 3 font's procedures.
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "an_outlined_page_is_the_same_bytes_on_every_target",
    },
    // ED-06a.4: the files of one page recoloured to each of the device spaces.
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "a_recoloured_page_is_the_same_bytes_on_every_target",
    },
    // ED-07.4: the file of one page trimmed to a box with margins and then cropped to what
    // it draws.
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "a_trimmed_page_is_the_same_bytes_on_every_target",
    },
    // ED-41.4: a fax, a photograph on its side, a drawing with an alpha channel and a
    // JPEG 2000 codestream made a document of PDF/A-2B, its file and the pixels of its
    // pages.
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "archived_pictures_are_the_same_on_every_target",
    },
    // The bytes of a page with a table and a paragraph of HTML in a box on it,
    // made smaller to fit, turned and seen through, and the pixels it draws.
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "html_in_a_box_is_the_same_on_every_target",
    },
    // ED-24.6: the file of one page written by the preset that leaves the least.
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "an_optimised_document_is_the_same_bytes_on_every_target",
    },
    // SU-08.1: a document whose objects lie in object streams, by the files that each
    // policy for those writes of it.
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "each_object_stream_policy_is_the_same_bytes_on_every_target",
    },
    // SU-08.2: two documents under the identifier of their own and under the one for tests,
    // their streams ending on a line of their own and not.
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "each_write_switch_is_the_same_bytes_on_every_target",
    },
    // SU-03.1: the normalised form of a file of odd values and of one in object streams.
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "the_normalised_form_is_the_same_bytes_on_every_target",
    },
    // AN-14.4: a page with a form field of every type, laid out by the editor and drawn:
    // the file it writes, and its pixels.
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "every_type_of_field_is_the_same_on_every_target",
    },
    // AN-16.2b: a page with a text box that is drawn from its rich text, in the font of its
    // form, at the size that all of it fits at, and with a line whose caption is (AN-16.2c):
    // the file it writes, and its pixels.
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "a_rich_text_is_drawn_the_same_on_every_target",
    },
    // AN-16.3: a page with two fields that are drawn from their rich text, one of several lines
    // and one that is a line in the middle of its box: the file it writes, and its pixels.
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "rich_fields_are_drawn_the_same_on_every_target",
    },
    // AN-26.1: the words of a form's values in many scripts, each as a dictionary is asked
    // for it, and where those are that it does not know.
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "spell_checking_is_the_same_on_every_target",
    },
    // AN-25.5: the places found on a flat form of each sort, drawn, turned and written three
    // ways, and the files whose fields they are made.
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "a_detected_form_is_stable_across_targets",
    },
    // The bytes of a report of twenty pages made in code, and the pixels of its first
    // chapter: a floated picture, justified text, lists, columns, and a table whose header
    // and footer are on each of its pages.
    Fingerprint {
        file: "crates/tinker-pdf/tests/determinism.rs",
        test: "a_layout_made_in_code_is_the_same_on_every_target",
    },
];

/// `cargo xtask determinism`: the roster against its files.
pub fn check(root: &Path) -> Result<(), Vec<String>> {
    let mut problems = Vec::new();
    for entry in ROSTER {
        match std::fs::read_to_string(root.join(entry.file)) {
            Ok(source) => problems.extend(unignored(&source, entry)),
            Err(e) => problems.push(format!("{}: {e}", entry.file)),
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems)
    }
}

/// Whether `entry` is a `#[test]` in `source` with no `#[ignore]` among the
/// attributes above it, as a problem naming what is wrong.
fn unignored(source: &str, entry: &Fingerprint) -> Option<String> {
    let lines: Vec<&str> = source.lines().collect();
    let signature = format!("fn {}(", entry.test);
    let Some(at) = lines
        .iter()
        .position(|line| line.trim_start().starts_with(&signature))
    else {
        return Some(format!(
            "{}: the roster names `{}` and the file has no such test",
            entry.file, entry.test
        ));
    };
    // The attributes and doc comment directly above the function.
    let above: Vec<&str> = lines[..at]
        .iter()
        .rev()
        .map(|line| line.trim())
        .take_while(|line| line.starts_with("#[") || line.starts_with("///"))
        .collect();
    if !above.contains(&"#[test]") {
        return Some(format!("{}: `{}` is not a #[test]", entry.file, entry.test));
    }
    if above.iter().any(|line| line.starts_with("#[ignore")) {
        return Some(format!(
            "{}: `{}` is #[ignore]d, so nothing runs it",
            entry.file, entry.test
        ));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A roster test must be a `#[test]` its file holds, and not `#[ignore]`d.
    #[test]
    fn a_roster_test_is_present_and_not_ignored() {
        let entry = Fingerprint {
            file: "x.rs",
            test: "a_hash_is_pinned",
        };
        let present = "/// Pinned.\n#[test]\nfn a_hash_is_pinned() {}\n";
        assert_eq!(unignored(present, &entry), None);
        let ignored = "#[test]\n#[ignore = \"slow\"]\nfn a_hash_is_pinned() {}\n";
        assert!(unignored(ignored, &entry).is_some_and(|p| p.contains("#[ignore]d")));
        let plain = "fn a_hash_is_pinned() {}\n";
        assert!(unignored(plain, &entry).is_some_and(|p| p.contains("is not a #[test]")));
        assert!(unignored("", &entry).is_some_and(|p| p.contains("no such test")));
    }

    /// The committed roster and its files agree.
    #[test]
    fn the_committed_roster_holds() {
        check(&crate::repo_root()).unwrap_or_else(|problems| panic!("{problems:#?}"));
    }
}
