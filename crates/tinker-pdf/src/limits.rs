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

use tinker_pdf_color::function::{MAX_PS_DEPTH, MAX_PS_TOKENS};
use tinker_pdf_color::icc::IccLimits;
use tinker_pdf_content::{
    objects::MAX_OBJECT_BYTES, ContentLimits as Interpreted, MAX_FORM_DEPTH, MAX_GROUP_RUNS,
    MAX_OPERANDS, MAX_PATH_SEGMENTS,
};
use tinker_pdf_cos::limits::Held;
pub use tinker_pdf_cos::limits::{ModelLimits, ObjectLimits, ScriptLimits};
use tinker_pdf_cos::CosDocument;
use tinker_pdf_filters::Jbig2Limits;
use tinker_pdf_render::{RenderLimits, MAX_DISPLAY_LIST_BYTES};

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
/// assert_eq!(DocumentLimits::default(), DocumentLimits::DEFAULT);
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
    /// Its pictures, as they are decoded.
    pub images: ImageLimits,
    /// Its colour profiles, and the functions that its colours go through.
    pub colours: ColourLimits,
    /// The content of its pages, as it is run.
    pub content: ContentLimits,
    /// Its pages, as they are drawn.
    pub drawing: DrawingLimits,
}

/// What the pictures of a document are held to while they are decoded
/// ([`DocumentLimits::images`]). One past a limit is drawn as far as it was decoded, or as a
/// picture that does not decode is.
///
/// ```
/// use tinker_pdf::{DocumentLimits, ImageLimits};
///
/// let limits = DocumentLimits {
///     images: ImageLimits { max_jbig2_symbols: 1_000, ..ImageLimits::default() },
///     ..DocumentLimits::default()
/// };
/// assert!(limits.images.max_jbig2_symbols < ImageLimits::DEFAULT.max_jbig2_symbols);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImageLimits {
    /// Symbols that one dictionary of a JBIG2 image takes in, and makes.
    pub max_jbig2_symbols: u32,
    /// Pixels that the symbols of one such dictionary decode to.
    pub max_jbig2_symbol_pixels: u64,
    /// How many times as wide, or as high, as its page one symbol is.
    pub max_jbig2_symbol_page_multiple: u32,
    /// Symbols that one text region of a JBIG2 image places.
    pub max_jbig2_text_instances: u32,
    /// Lines of one code table that a JBIG2 image has of its own.
    pub max_jbig2_table_lines: usize,
    /// Work of decoding one JBIG2 image, for each of its pixels.
    pub max_jbig2_work_multiple: u64,
}

impl ImageLimits {
    /// The engine's own caps.
    pub const DEFAULT: ImageLimits = ImageLimits {
        max_jbig2_symbols: Jbig2Limits::DEFAULT.max_symbols,
        max_jbig2_symbol_pixels: Jbig2Limits::DEFAULT.max_symbol_pixels,
        max_jbig2_symbol_page_multiple: Jbig2Limits::DEFAULT.max_symbol_page_multiple,
        max_jbig2_text_instances: Jbig2Limits::DEFAULT.max_text_instances,
        max_jbig2_table_lines: Jbig2Limits::DEFAULT.max_table_lines,
        max_jbig2_work_multiple: Jbig2Limits::DEFAULT.max_work_multiple,
    };

    /// Those of a JBIG2 image, as its decoder takes them.
    pub(crate) fn jbig2(&self) -> Jbig2Limits {
        Jbig2Limits {
            max_symbols: self.max_jbig2_symbols,
            max_symbol_pixels: self.max_jbig2_symbol_pixels,
            max_symbol_page_multiple: self.max_jbig2_symbol_page_multiple,
            max_text_instances: self.max_jbig2_text_instances,
            max_table_lines: self.max_jbig2_table_lines,
            max_work_multiple: self.max_jbig2_work_multiple,
        }
    }
}

impl Default for ImageLimits {
    fn default() -> ImageLimits {
        ImageLimits::DEFAULT
    }
}

/// What the colour profiles of a document and the functions that its colours go through are
/// held to ([`DocumentLimits::colours`]). A profile past a limit is not read, and its colours
/// are those of the space it stands in for; a function past one is not read either.
///
/// ```
/// use tinker_pdf::{ColourLimits, DocumentLimits};
///
/// let limits = DocumentLimits {
///     colours: ColourLimits { max_icc_bytes: 1 << 20, ..ColourLimits::default() },
///     ..DocumentLimits::default()
/// };
/// assert!(limits.colours.max_icc_bytes < ColourLimits::DEFAULT.max_icc_bytes);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ColourLimits {
    /// Tags of one ICC profile.
    pub max_icc_tags: u32,
    /// Bytes of one ICC profile.
    pub max_icc_bytes: usize,
    /// Colours that one named colour profile lists.
    pub max_named_colours: usize,
    /// Entries of the tables that one tag of a profile has.
    pub max_clut_entries: usize,
    /// Elements that one multi-process tag of a profile chains.
    pub max_mpe_elements: usize,
    /// Operations of one calculator of a profile, and steps of one run of it.
    pub max_calc_operations: usize,
    /// Values on such a calculator's stack.
    pub max_calc_stack: usize,
    /// Such calculators, and their conditional streams, within one another.
    pub max_calc_depth: usize,
    /// Temporary channels of such a calculator.
    pub max_calc_temporaries: usize,
    /// Steps that the calculators of one tag take while it is read.
    pub max_calc_work: usize,
    /// Wavelengths of one spectrum of a profile.
    pub max_spectral_steps: usize,
    /// Tokens of one PostScript calculator function.
    pub max_ps_tokens: usize,
    /// Procedures of such a function within one another.
    pub max_ps_depth: u32,
}

impl ColourLimits {
    /// The engine's own caps.
    pub const DEFAULT: ColourLimits = ColourLimits {
        max_icc_tags: IccLimits::DEFAULT.max_icc_tags,
        max_icc_bytes: IccLimits::DEFAULT.max_icc_bytes,
        max_named_colours: IccLimits::DEFAULT.max_named_colours,
        max_clut_entries: IccLimits::DEFAULT.max_clut_entries,
        max_mpe_elements: IccLimits::DEFAULT.max_mpe_elements,
        max_calc_operations: IccLimits::DEFAULT.max_calc_operations,
        max_calc_stack: IccLimits::DEFAULT.max_calc_stack,
        max_calc_depth: IccLimits::DEFAULT.max_calc_depth,
        max_calc_temporaries: IccLimits::DEFAULT.max_calc_temporaries,
        max_calc_work: IccLimits::DEFAULT.max_calc_work,
        max_spectral_steps: IccLimits::DEFAULT.max_spectral_steps,
        max_ps_tokens: MAX_PS_TOKENS,
        max_ps_depth: MAX_PS_DEPTH,
    };

    /// Those of a profile, as its parser takes them.
    pub(crate) fn icc(&self) -> IccLimits {
        IccLimits {
            max_icc_tags: self.max_icc_tags,
            max_icc_bytes: self.max_icc_bytes,
            max_named_colours: self.max_named_colours,
            max_clut_entries: self.max_clut_entries,
            max_mpe_elements: self.max_mpe_elements,
            max_calc_operations: self.max_calc_operations,
            max_calc_stack: self.max_calc_stack,
            max_calc_depth: self.max_calc_depth,
            max_calc_temporaries: self.max_calc_temporaries,
            max_calc_work: self.max_calc_work,
            max_spectral_steps: self.max_spectral_steps,
        }
    }
}

impl Default for ColourLimits {
    fn default() -> ColourLimits {
        ColourLimits::DEFAULT
    }
}

/// What the content of a document's pages is held to while it is run
/// ([`DocumentLimits::content`]).
///
/// ```
/// use tinker_pdf::{ContentLimits, DocumentLimits};
///
/// let limits = DocumentLimits {
///     content: ContentLimits { max_group_runs: 200, ..ContentLimits::default() },
///     ..DocumentLimits::default()
/// };
/// assert!(limits.content.max_group_runs < ContentLimits::DEFAULT.max_group_runs);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContentLimits {
    /// Forms, masks and glyphs that are content, within one another.
    pub max_form_depth: u32,
    /// Transparency groups that one page runs the content of.
    pub max_group_runs: u32,
    /// Segments of one path.
    pub max_path_segments: usize,
    /// Operands of one operator, its last ones.
    pub max_operands: usize,
    /// Bytes of the objects of one page, where they are read as objects.
    pub max_object_bytes: usize,
}

impl ContentLimits {
    /// The engine's own caps.
    pub const DEFAULT: ContentLimits = ContentLimits {
        max_form_depth: MAX_FORM_DEPTH,
        max_group_runs: MAX_GROUP_RUNS,
        max_path_segments: MAX_PATH_SEGMENTS,
        max_operands: MAX_OPERANDS,
        max_object_bytes: MAX_OBJECT_BYTES,
    };

    /// Those of a run of content, as the interpreter takes them.
    pub(crate) fn interpreted(&self) -> Interpreted {
        Interpreted {
            max_form_depth: self.max_form_depth,
            max_group_runs: self.max_group_runs,
            max_path_segments: self.max_path_segments,
            max_operands: self.max_operands,
        }
    }
}

impl Default for ContentLimits {
    fn default() -> ContentLimits {
        ContentLimits::DEFAULT
    }
}

/// What the pages of a document are held to while they are drawn
/// ([`DocumentLimits::drawing`]).
///
/// ```
/// use tinker_pdf::{
///     Document, DocumentBuilder, DocumentLimits, DrawingLimits, OpenOptions, RenderOptions,
/// };
///
/// let mut builder = DocumentBuilder::new();
/// builder.add_page(1_000.0, 1_000.0, |_| {});
/// let limits = DocumentLimits {
///     drawing: DrawingLimits { max_page_pixels: 10_000, ..DrawingLimits::default() },
///     ..DocumentLimits::default()
/// };
/// let options = OpenOptions::default().with_limits(limits);
/// let doc = Document::open_with(builder.finish(), &options)?;
/// let drawn = doc.page(0).map(|page| page.render(&RenderOptions::default()));
/// assert_eq!(drawn.map(|drawn| (drawn.width, drawn.height)), Some((100, 100)));
/// assert_eq!(DrawingLimits::DEFAULT, DrawingLimits::default());
/// # Ok::<(), tinker_pdf::OpenError>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DrawingLimits {
    /// Pixels of one page: one that is asked for larger is drawn smaller.
    pub max_page_pixels: u64,
    /// Bytes of colour separations that one render holds.
    pub max_plate_bytes: u64,
    /// Bytes of what is kept of a page that is drawn more than once: one past it is run again
    /// for each time.
    pub max_display_list_bytes: usize,
    /// Tiling patterns painted within one another.
    pub max_pattern_depth: u32,
    /// Vertices of one mesh of a shading.
    pub max_mesh_vertices: usize,
    /// Patches of one mesh.
    pub max_mesh_patches: usize,
    /// Triangles that one mesh is drawn as.
    pub max_mesh_triangles: usize,
    /// Work of drawing one mesh: the pixels that its triangles cover, at 72 to the inch.
    pub max_mesh_work: u64,
}

impl DrawingLimits {
    /// The engine's own caps.
    pub const DEFAULT: DrawingLimits = DrawingLimits {
        max_page_pixels: RenderLimits::DEFAULT.max_page_pixels,
        max_plate_bytes: RenderLimits::DEFAULT.max_plate_bytes,
        max_display_list_bytes: MAX_DISPLAY_LIST_BYTES,
        max_pattern_depth: RenderLimits::DEFAULT.max_pattern_depth,
        max_mesh_vertices: RenderLimits::DEFAULT.max_mesh_vertices,
        max_mesh_patches: RenderLimits::DEFAULT.max_mesh_patches,
        max_mesh_triangles: RenderLimits::DEFAULT.max_mesh_triangles,
        max_mesh_work: RenderLimits::DEFAULT.max_mesh_work,
    };

    /// Those of one render, as the renderer takes them.
    pub(crate) fn render(&self) -> RenderLimits {
        RenderLimits {
            max_page_pixels: self.max_page_pixels,
            max_plate_bytes: self.max_plate_bytes,
            max_pattern_depth: self.max_pattern_depth,
            max_mesh_vertices: self.max_mesh_vertices,
            max_mesh_patches: self.max_mesh_patches,
            max_mesh_triangles: self.max_mesh_triangles,
            max_mesh_work: self.max_mesh_work,
        }
    }
}

impl Default for DrawingLimits {
    fn default() -> DrawingLimits {
        DrawingLimits::DEFAULT
    }
}

/// Hands the macro `$use` every limit there is, by its group and its name.
macro_rules! every_limit {
    ($use:ident) => {
        $use! {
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
            images {
                max_jbig2_symbols, max_jbig2_symbol_pixels, max_jbig2_symbol_page_multiple,
                max_jbig2_text_instances, max_jbig2_table_lines, max_jbig2_work_multiple,
            }
            colours {
                max_icc_tags, max_icc_bytes, max_named_colours, max_clut_entries,
                max_mpe_elements, max_calc_operations, max_calc_stack, max_calc_depth,
                max_calc_temporaries, max_calc_work, max_spectral_steps, max_ps_tokens,
                max_ps_depth,
            }
            content {
                max_form_depth, max_group_runs, max_path_segments, max_operands,
                max_object_bytes,
            }
            drawing {
                max_page_pixels, max_plate_bytes, max_display_list_bytes, max_pattern_depth,
                max_mesh_vertices, max_mesh_patches, max_mesh_triangles, max_mesh_work,
            }
        }
    };
}

impl DocumentLimits {
    /// The engine's own caps, which is what [`Default`] hands back.
    pub const DEFAULT: DocumentLimits = DocumentLimits {
        objects: ObjectLimits::DEFAULT,
        model: ModelLimits::DEFAULT,
        scripts: ScriptLimits::DEFAULT,
        images: ImageLimits::DEFAULT,
        colours: ColourLimits::DEFAULT,
        content: ContentLimits::DEFAULT,
        drawing: DrawingLimits::DEFAULT,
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
            images: ImageLimits {
                max_jbig2_symbols: 1 << 20,
                max_jbig2_symbol_pixels: 1 << 30,
                max_jbig2_symbol_page_multiple: 64,
                max_jbig2_text_instances: 1 << 26,
                max_jbig2_table_lines: 1 << 16,
                max_jbig2_work_multiple: 256,
            },
            colours: ColourLimits {
                max_icc_tags: 1 << 16,
                max_icc_bytes: 128 << 20,
                max_named_colours: 1 << 20,
                max_clut_entries: 1 << 25,
                max_mpe_elements: 256,
                max_calc_operations: 1 << 20,
                max_calc_stack: 65_535,
                max_calc_depth: 16,
                max_calc_temporaries: 131_071,
                max_calc_work: 1 << 29,
                max_spectral_steps: 65_535,
                max_ps_tokens: 1 << 20,
                max_ps_depth: 32,
            },
            content: ContentLimits {
                max_form_depth: 16,
                max_group_runs: 2_000,
                max_path_segments: 1 << 20,
                max_operands: 1 << 16,
                max_object_bytes: 1 << 30,
            },
            drawing: DrawingLimits {
                max_page_pixels: 1 << 28,
                max_plate_bytes: 1 << 30,
                max_display_list_bytes: 1 << 30,
                max_pattern_depth: 4,
                max_mesh_vertices: 1 << 22,
                max_mesh_patches: 1 << 18,
                max_mesh_triangles: 1 << 22,
                max_mesh_work: 1 << 30,
            },
        }
    }

    /// These, where none is past the most that it may be.
    pub(crate) fn checked(&self) -> Result<(), LimitRefusal> {
        let most = DocumentLimits::ceilings();
        /// Each limit by its name, with what is asked and the most that may be.
        macro_rules! asked {
            ($($group:ident { $($field:ident),+ $(,)? })+) => {
                [$($((
                    concat!(stringify!($group), ".", stringify!($field)),
                    self.$group.$field as u64,
                    most.$group.$field as u64,
                )),+),+]
            };
        }
        let each: &[(&'static str, u64, u64)] = &every_limit!(asked);
        match each.iter().find(|(_, asked, ceiling)| asked > ceiling) {
            Some((limit, asked, ceiling)) => Err(LimitRefusal {
                limit,
                asked: *asked,
                ceiling: *ceiling,
            }),
            None => Ok(()),
        }
    }

    /// These as an editor of the document reads it by: no less than the engine's own caps,
    /// since it leaves as it is whatever it is not shown, and that may be a text under a
    /// redaction.
    fn of_an_editor(&self) -> DocumentLimits {
        let (own, mut limits) = (DocumentLimits::DEFAULT, *self);
        macro_rules! raised {
            ($($group:ident { $($field:ident),+ $(,)? })+) => {
                $($(limits.$group.$field = limits.$group.$field.max(own.$group.$field);)+)+
            };
        }
        every_limit!(raised);
        // But for what is run or drawn for whoever has the editor, and for what an editor
        // only tells of: what is past one of these is told, and nothing is written for it.
        limits.scripts = self.scripts;
        limits.drawing = self.drawing;
        limits.model.max_link_areas = self.model.max_link_areas;
        limits.content.max_object_bytes = self.content.max_object_bytes;
        limits
    }

    /// The same as a document carries it, and as an editor of the document reads it by.
    pub(crate) fn held(&self) -> Held {
        let carried = |limits: &DocumentLimits| {
            let held = Held::new(limits.objects, limits.model, limits.scripts);
            held.with_above(Arc::new(*limits))
        };
        let (held, edited) = (carried(self), self.of_an_editor());
        match edited == *self {
            true => held,
            false => held.with_edited(carried(&edited)),
        }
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
///
/// Remedy: ask for the ceiling, or for less, by [`DocumentLimits::ceilings`].
///
/// ```
/// use tinker_pdf::{Document, DocumentLimits, LimitRefusal, OpenError, OpenOptions};
///
/// let most = DocumentLimits::ceilings().content.max_form_depth;
/// let mut limits = DocumentLimits::default();
/// limits.content.max_form_depth = most + 1;
/// let options = OpenOptions::default().with_limits(limits);
/// // Before a byte is read: these are no document.
/// let refused = Document::open_with(&b"no document"[..], &options).err();
/// let refusal = LimitRefusal {
///     limit: "content.max_form_depth",
///     asked: u64::from(most) + 1,
///     ceiling: u64::from(most),
/// };
/// assert_eq!(refused, Some(OpenError::Limit(refusal)));
/// ```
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
