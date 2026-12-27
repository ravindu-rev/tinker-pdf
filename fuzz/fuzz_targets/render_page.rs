//! The whole pipeline: open arbitrary bytes, extract text, and render.
//!
//! The slowest target and the broadest. It is the one that finds panics in
//! the parts no leaf target covers — colour spaces, shadings, resource
//! lookups — because those are only reachable through a document.
//!
//! # What this target checks, and what it does not
//!
//! **Only that the code did not panic, hang, or exhaust memory.** Every answer
//! is discarded. A page that rendered blank, upside down, in the wrong
//! colours, or with the wrong glyphs passes. So a run that returned the
//! *wrong* answer passes this target exactly as a correct one does, and a
//! green `cargo fuzz` here is evidence about ruling 1 and about nothing else.
//!
//! That is worth writing down rather than leaving implied. Correctness lives
//! in the rendered comparisons under `crates/tinker-pdf/tests/` and in the
//! corpus ratchet. This is the broadest target in the tree and the one whose
//! green run is most easily mistaken for more than it is.
//!
//! Recorded because the same shape has already cost this repository once: the
//! `brotli` target asserts only self-consistency and could not have found the
//! ring-buffer defect that a decoded-bytes comparison found immediately.
#![no_main]
use libfuzzer_sys::fuzz_target;

use tinker_pdf::media::MediaContent;
use tinker_pdf::{Document, RenderOptions};

fuzz_target!(|data: &[u8]| {
    let Ok(doc) = Document::open(data.to_vec()) else {
        return;
    };
    let Some(page) = doc.page(0) else {
        return;
    };

    let text = page.text();
    let _ = text.plain_text();
    // UAX #29 over whatever the page's fonts decoded to, which a mutated
    // `/ToUnicode` makes arbitrary.
    for line in text.lines() {
        let _ = line.words();
    }
    let _ = text.search_with(
        "e",
        &tinker_pdf::SearchOptions {
            case_sensitive: false,
            whole_word: true,
            diacritic_insensitive: true,
        },
    );
    let _ = text.serialize(tinker_pdf::TextFormat::Json, &page.text_frame());
    let _ = doc.form_fields();
    let _ = doc.outline();
    let _ = doc.article_threads();
    // 14.7's `/K` graph and `/RoleMap` rewriting system, both attacker-shaped
    // rather than merely attacker-corrupted, and the join over the same
    // `TextPage` the line above already built.
    if let Some(tree) = doc.structure() {
        let _ = tree.element_count();
        let _ = tree.text_for_page(0, &page.text()).plain_text();
    }
    // The same graph held to what 14.7 asks of a tree, and the cells of its tables
    // laid out by the rows and columns that the input says they span.
    let _ = tinker_pdf::structure::check(&doc);
    // The page's formulas, the ones its structure tree states and then all of
    // them by where its glyphs and bars stand, each written in both forms:
    // boxes the input places, compared with one another, and elements nested
    // as deep as the input nests them.
    for hide_structure in [false, true] {
        for zone in page.math(&tinker_pdf::MathOptions { hide_structure }) {
            let _ = (zone.mathml(), zone.latex());
        }
    }
    // The places it leaves to be filled in, by the lines and the grounds the input draws,
    // which stand and meet as it has them.
    let _ = page.detected_fields();
    // The page exported, by the structure tree and then by what it draws: blocks
    // nested as the input nests them, their text written as Markdown that is to
    // say no more than it does, and cut into chunks.
    for hide_structure in [false, true] {
        let export = doc.export(&tinker_pdf::ExportOptions {
            pages: Some(0..1),
            inference: tinker_pdf::InferenceOptions { hide_structure },
        });
        let _ = export.markdown();
        let options = tinker_pdf::export::ChunkOptions { budget: 200 };
        let _ = export.chunks(&options).to_json();
    }
    // And the whole of it as semantic HTML, where it is tagged: elements nested as the input
    // nests them, what they say written into markup, and the pictures of its figures.
    let mut accessible = tinker_pdf::AccessibleHtmlOptions::default();
    accessible.max_picture_bytes = 1 << 20;
    let _ = doc.accessible_html(&accessible);
    // ISO 32000-2's listings on the catalog and the page: arrays the input
    // sizes, each entry copying strings within its listing's budget.
    let _ = doc.associated_files();
    let _ = doc.output_intents();
    let _ = page.associated_files();
    let _ = page.output_intents();
    // 12.9's viewports and their measures, listed the same way, what an
    // annotation measures by on its own account, and what the first of them
    // measure: the input's points, factors and precisions worked out and
    // written as text.
    let _ = page.viewports();
    for (index, annotation) in page.annotations().iter().enumerate() {
        let _ = annotation.reference.and_then(|r| doc.measured(r));
        if index < 16 {
            if let Ok(scale) = page.scale_of(index) {
                let _ = scale.length_of(annotation);
                let _ = scale.area_of(annotation);
            }
        }
    }
    // 13.2's media: what the page's annotations have for a host to play, and the
    // renditions the document names, copied within a budget of the listing's, as
    // deep in one another as the input has them; and 13.3's sounds, decoded.
    for annotation in page.media() {
        if let MediaContent::Sound(Some(sound)) = annotation.content {
            let _ = sound.samples(&doc).map(|samples| samples.take(1 << 20).last());
            let _ = sound.wave(&doc);
        }
    }
    for named in doc.renditions() {
        let _ = named.rendition.choose(&mut |_| true);
    }
    // 13.6's 3D annotations: the views of their artwork, copied within a budget
    // of the listing's, and the artwork itself, which the `u3d` target has for
    // its own.
    let artworks = page.artworks();
    for artwork in &artworks {
        if let Ok(scene) = artwork.scene(&doc) {
            let _ = scene.placed(&mut tinker_pdf::three_d::scene::Budget::of(
                1 << 20,
                1 << 20,
            ));
        }
    }

    // Image extraction: every image dictionary the page reaches, described
    // rather than drawn, through the same sample decoders the render below
    // uses — so a colour space, a mask or a palette the renderer never reads
    // this way is parsed here.
    let _ = page.images();
    // And each listed image as a file: its codec's input read again, a fax's
    // `/DecodeParms` stated in a TIFF's directory, a JBIG2 stream framed with
    // its globals.
    let _ = page.image_files();
    // Each annotation's appearance read as text, prepared as its render
    // prepares it: the flags, the `/AS` state and 12.5.5's fit.
    for index in 0..page.annotations().len() {
        let _ = page.annotation_text(index);
    }
    // The spot-colorant inventory: every scope a render enters and every
    // space in it, names read and nothing evaluated, over resources the input
    // shapes — cycles, depth and `/DeviceN` attributes included.
    let _ = page.spot_colorants();

    // A low resolution on purpose: a fuzzer's inputs claim enormous page
    // boxes, and the interesting failures are in the operators rather than in
    // how many pixels they cover.
    let _ = page.render(&RenderOptions::at_dpi(12.0));
    // Where the page has 3D annotations, their artwork in the place of each,
    // whether or not it is to be active: the camera, the projection, the overlay,
    // the sections and the nodes of the view it is shown from.
    if !artworks.is_empty() {
        let _ = page.render(&RenderOptions {
            artwork: tinker_pdf::three_d::ArtworkRendering::Always,
            ..RenderOptions::at_dpi(12.0)
        });
    }
    // The page's separations: a plate for every spot the inventory names,
    // every colour asked what it paints by colorant, every group, cell and
    // mask on plates, under the byte bound the input's page box sizes.
    let _ = page.separations(&tinker_pdf::SeparationOptions {
        render: RenderOptions::at_dpi(12.0),
        ..tinker_pdf::SeparationOptions::default()
    });
    // Overprint simulated: the same plates, each spot's colour alone read
    // from the space the input defines it in — a `/Separation`, a
    // `/Colorants` entry or a `/DeviceN` — and the composite into ink.
    let _ = page.render(&RenderOptions {
        format: tinker_pdf::PixelFormat::CmykA8,
        allow_cmyk: true,
        simulate_overprint: true,
        ..RenderOptions::at_dpi(12.0)
    });
    // One bit a pixel screened by the page's own halftones (RC-08.9): every
    // `/HT` the input's graphics states set read into a threshold cell —
    // its dimensions, its threshold stream decoded and laid, a type 5's
    // entries — or refused with the reason.
    let _ = page.render_bilevel(
        &RenderOptions::at_dpi(12.0),
        tinker_pdf::Screening::Halftones,
    );
    // Proofed through the page's own output intent (RC-05.4): whatever
    // profile the input's intents carry, compiled, or the page drawn
    // unproofed with the reason.
    let _ = page.render(&RenderOptions {
        proof_intent: Some(tinker_pdf::IntentProof::default()),
        ..RenderOptions::at_dpi(12.0)
    });
    // Every optional-content configuration the input lists (8.11.4.3), and
    // the first index past them, which renders as `/D`: each entry's
    // `/BaseState`, `/ON`, `/OFF`, `/AS` and `/Intent` the input shapes.
    let configurations = doc.layer_configurations();
    for index in 0..=configurations.len() {
        let _ = page.render(&RenderOptions {
            layers: tinker_pdf::LayerOptions {
                configuration: Some(index),
                ..tinker_pdf::LayerOptions::default()
            },
            ..RenderOptions::at_dpi(12.0)
        });
    }
    // Every group the input lists turned the other way, in `/OCGs` order,
    // under `/D` and the first configuration: the `/RBGroups` collections
    // and `/Locked` lists the input shapes, read for each override.
    let overrides: Vec<_> = doc
        .layers()
        .into_iter()
        .map(|group| (group.reference, !group.visible))
        .collect();
    for configuration in [None, Some(0)] {
        let _ = page.render(&RenderOptions {
            layers: tinker_pdf::LayerOptions {
                configuration,
                overrides: overrides.clone(),
                ..tinker_pdf::LayerOptions::default()
            },
            ..RenderOptions::at_dpi(12.0)
        });
    }
    // A view at a magnification, for a language and a user: the `/Zoom`,
    // `/Language` and `/User` categories of the `/AS` entries the input
    // shapes, over the `/Usage` dictionaries and `/Lang` tags it writes.
    let _ = page.render(&RenderOptions {
        usage: Some(tinker_pdf::Usage::View),
        magnification: 2.0,
        layers: tinker_pdf::LayerOptions {
            language: Some("en-US".to_string()),
            user: tinker_pdf::LayerUser {
                name: Some("Ada".to_string()),
                title: Some("Editor".to_string()),
                organisation: Some("Tinker".to_string()),
            },
            ..tinker_pdf::LayerOptions::default()
        },
        ..RenderOptions::at_dpi(12.0)
    });
    // The tree a layer panel shows for `/D` and for every configuration, and
    // one past them: the `/Order` arrays the input nests, labels, cycles and
    // widens, each node walked.
    for configuration in std::iter::once(None).chain((0..=configurations.len()).map(Some)) {
        let tree = doc.layer_tree(configuration);
        let _ = walk(&tree.nodes) + usize::from(tree.cut);
    }
    // The SVG writer over the same page: a second device fed from a display
    // list, whose numbers and data URIs a hostile page shapes. Rasterised
    // paints at the lowest scale it takes, for the reason above.
    let mut svg = tinker_pdf::SvgOptions::default();
    svg.raster_scale = 0.25;
    let _ = page.to_svg(&svg);
});

/// Every node of a layer tree, counted: a walk the tree's own bounds keep
/// short, sixteen deep and 4 096 nodes.
fn walk(nodes: &[tinker_pdf::LayerNode]) -> usize {
    nodes
        .iter()
        .map(|node| match node {
            tinker_pdf::LayerNode::Group { children, .. }
            | tinker_pdf::LayerNode::Label { children, .. }
            | tinker_pdf::LayerNode::Nested { children } => 1 + walk(children),
        })
        .sum()
}
