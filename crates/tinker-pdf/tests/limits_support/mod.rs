//! What a caller may set of the engine's caps, and how far: every public `MAX_…` constant
//! of the engine, with the field of [`DocumentLimits`] that it is the default of and the
//! most that field may be, or why it has none.
//!
//! `bounds_ledger.rs` holds the table to the constants, to the fields and to the ceilings
//! that the engine refuses past, and `limit_cases` has a document for each field that is
//! stopped at a lower value. `docs/design/resource-exhaustion.md`, "Limits a caller
//! sets", says what a ceiling is.

#![allow(dead_code)]

use std::path::Path;

use tinker_pdf::DocumentLimits;

/// A limit: a field of [`DocumentLimits`], by its place in it.
#[derive(Clone, Copy)]
pub struct Field {
    /// `objects.max_decoded_stream`.
    pub name: &'static str,
    /// What it is.
    pub read: fn(&DocumentLimits) -> u128,
    /// Sets it.
    pub set: fn(&mut DocumentLimits, u128),
}

impl Field {
    /// The default limits, with this one at `value`.
    pub fn at(&self, value: u128) -> DocumentLimits {
        let mut limits = DocumentLimits::default();
        (self.set)(&mut limits, value);
        limits
    }
}

/// Why a cap is no limit of one document's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fixed {
    /// A caller states it already, where what it bounds is asked for.
    CallersOwn,
    /// An array is as long as it says.
    Compiled,
    /// It bounds what the engine writes, or holds of an edit, and none of a document's bytes.
    Written,
    /// It is of a call that takes no document.
    NoDocument,
    /// It is how a file is read, and at another value it would be another document.
    Reading,
    /// It refuses nothing: past it the same is done another way.
    AnotherWay,
}

/// What was decided of a cap.
#[derive(Clone, Copy)]
pub enum Decided {
    /// It is the default of a limit, which may be this at most, for this reason.
    To(Field, u128, &'static str),
    /// It is none, and why.
    No(Fixed, &'static str),
}

/// A public cap of the engine.
#[derive(Clone, Copy)]
pub struct Cap {
    /// The constant.
    pub name: &'static str,
    /// The file that declares it, below `crates/`.
    pub file: &'static str,
    /// What it is.
    pub value: u128,
    pub decided: Decided,
}

/// A limit by its place: `field!(objects.max_decoded_stream)`.
macro_rules! field {
    ($group:ident.$field:ident) => {
        Field {
            name: concat!(stringify!($group), ".", stringify!($field)),
            read: |limits| limits.$group.$field as u128,
            set: |limits, value| {
                limits.$group.$field = value.try_into().expect("the limit's type has room")
            },
        }
    };
}

/// The caps that one file declares, a line each: `NAME => group.field up to N, "why"`, or
/// `NAME => Why, "why"`. One that no test can name has its number beside it, `NAME = N => …`.
macro_rules! caps {
    ($into:ident, $file:literal; $(
        $name:ident = $value:expr => $a:ident $(. $field:ident up to $most:expr)?, $because:literal;
    )+) => {
        $($into.push(Cap {
            name: stringify!($name),
            file: $file,
            value: $value,
            decided: caps!(@ $a $(. $field, $most)?, $because),
        });)+
    };
    ($into:ident, $file:literal, $from:ident; $(
        $name:ident => $a:ident $(. $field:ident up to $most:expr)?, $because:literal;
    )+) => {
        $($into.push(Cap {
            name: stringify!($name),
            file: $file,
            value: $from::$name as u128,
            decided: caps!(@ $a $(. $field, $most)?, $because),
        });)+
    };
    (@ $group:ident . $field:ident, $most:expr, $because:literal) => {
        Decided::To(field!($group.$field), $most, $because)
    };
    (@ $why:ident, $because:literal) => {
        Decided::No(Fixed::$why, $because)
    };
}

/// Every public cap of the engine, with what was decided of it.
pub fn caps() -> Vec<Cap> {
    let mut caps = Vec::new();
    object_layer(&mut caps);
    pictures(&mut caps);
    colours(&mut caps);
    content(&mut caps);
    drawing(&mut caps);
    picture_files(&mut caps);
    archives(&mut caps);
    markup(&mut caps);
    formats(&mut caps);
    drawings(&mut caps);
    reading(&mut caps);
    artworks(&mut caps);
    others(&mut caps);
    caps
}

/// The limits among them, each with the most that it may be.
pub fn limits() -> Vec<(Cap, Field, u128)> {
    caps()
        .into_iter()
        .filter_map(|cap| match cap.decided {
            Decided::To(field, most, _) => Some((cap, field, most)),
            Decided::No(..) => None,
        })
        .collect()
}

/// The limit that has this place.
pub fn limit(name: &str) -> (Cap, Field, u128) {
    limits()
        .into_iter()
        .find(|(_, field, _)| field.name == name)
        .unwrap_or_else(|| panic!("no cap is the default of {name}"))
}

/// Every field of [`DocumentLimits`], in its order: read off what it prints, since a field
/// that nobody lists is what this is for.
pub fn fields() -> Vec<String> {
    let printed = format!("{:?}", DocumentLimits::default());
    let mut group = String::new();
    let mut fields = Vec::new();
    for part in printed.split([',', '{']) {
        let Some((name, value)) = part.split_once(':') else {
            continue;
        };
        let name = name.trim();
        // A group's value is the name of its type, which the split has cut off its fields.
        match value.trim().starts_with(|c: char| c.is_ascii_digit()) {
            true => fields.push(format!("{group}.{name}")),
            false => group = name.to_owned(),
        }
    }
    fields
}

/// Every `pub const MAX_…` that a crate of the engine declares, by its file below `crates/`.
pub fn declared() -> Vec<(String, String)> {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut found = Vec::new();
    let mut open = vec![crates.clone()];
    while let Some(folder) = open.pop() {
        for entry in std::fs::read_dir(&folder).expect("the folder of a crate reads") {
            let path = entry.expect("its entry reads").path();
            let below = path.strip_prefix(&crates).expect("it is below the crates");
            // A crate's own code, and no test, bench or example of it.
            let is_shipped = below
                .components()
                .nth(1)
                .is_none_or(|part| part.as_os_str() == "src");
            if path.is_dir() && is_shipped && !path.ends_with("tests") {
                open.push(path);
            } else if path.extension().is_some_and(|extension| extension == "rs") && is_shipped {
                let source = std::fs::read_to_string(&path).expect("a source is text");
                let file = below.to_string_lossy().replace('\\', "/");
                found.extend(source.lines().filter_map(|line| {
                    let name = line.trim_start().strip_prefix("pub const MAX_")?;
                    let name = name.split(':').next()?;
                    Some((file.clone(), format!("MAX_{name}")))
                }));
            }
        }
    }
    found.sort();
    found
}

/// `tinker-pdf-cos`: the syntax of a file, its streams and trees, and its scripts.
fn object_layer(caps: &mut Vec<Cap>) {
    use tinker_pdf_cos::limits;
    caps!(caps, "tinker-pdf-cos/src/limits.rs", limits;
        MAX_NEST_DEPTH => objects.max_nest_depth up to 256,
            "the parser and what goes through a tree recurse, on a stack of 512 KiB";
        MAX_NAME_LEN => objects.max_name_len up to 1 << 16,
            "a name is held once, so all of them come to no more than their file";
        MAX_ARRAY_LEN => objects.max_array_len up to 1 << 20,
            "32 MiB of elements, and whoever reads an array of a document's reads as many";
        MAX_DASH_ELEMENTS => model.max_dash_elements up to 1 << 16,
            "half a megabyte for each graphics state that is held";
        MAX_DICT_ENTRIES => objects.max_dict_entries up to 1 << 15,
            "each key is held against those before it: half a billion looks, some tenths of a second";
        MAX_WARNINGS => objects.max_warnings up to 1 << 20,
            "40 bytes each, 40 MiB";
        MAX_STREAM_EOL_SKIP => Reading, "how many blanks may stand before a stream's data";
        MAX_XREF_SLOTS => AnotherWay, "an entry past it is held in a map";
        MAX_XREF_CHAIN => objects.max_xref_chain up to 1 << 16,
            "sections that lie apart cost no more than the file is long";
        MAX_XREF_DECODED => objects.max_xref_decoded up to 8 << 30,
            "half a minute of inflating";
        MAX_OBJECT_DIFFERENCES => model.max_object_differences up to 1 << 16,
            "some hundred bytes each, some megabytes for an object that changed";
        MAX_MOVED_COMPARED => model.max_moved_compared up to 4 << 30,
            "some seconds of comparing";
        MAX_MERGED_COMPARED => Written, "what a merge compares to write one document";
        MAX_MERGED_REWRITTEN => Written, "what a merge writes otherwise than it was";
        MAX_RESOLVE_DEPTH => objects.max_resolve_depth up to 32,
            "each is an object loaded for every reference that leads there";
        MAX_LOAD_DEPTH => objects.max_load_depth up to 64,
            "one load runs inside another, on a stack of 512 KiB";
        MAX_DECODED_STREAM => objects.max_decoded_stream up to 1 << 30,
            "a buffer grows by doubling, and a 32-bit target hands out 2 GiB at most";
        MAX_FILTERS => objects.max_filters up to 64,
            "each may write as many bytes as a stream decodes to";
        MAX_PAGE_CONTENT => model.max_page_content up to 1 << 30,
            "a page's content is one buffer, as a decoded stream is";
        MAX_JOURNAL_BYTES => Written, "what an editor holds of its own to undo";
        MAX_JOURNAL_STRUCTURE => Written, "what an editor's own file holds";
        MAX_OPERATION_NAME => Written, "a name that a caller gives an operation";
        MAX_UNDONE_BYTES => Written, "what a save may write past what it read";
        MAX_REOPEN_DEPTH => AnotherWay, "a document past it is opened whole";
        MAX_HEADER_SCAN => Reading, "how far into a file its header may stand";
        MAX_OBJSTM_ENTRIES => objects.max_objstm_entries up to 1 << 24,
            "16 bytes each, 256 MiB";
        MAX_PAGES => model.max_pages up to 1 << 22,
            "some two hundred bytes a page once it is listed, close to a gigabyte";
        MAX_KIDS_FOLLOWED_AGAIN => model.max_kids_followed_again up to 1 << 22,
            "each is a node read again, some seconds of them";
        MAX_HINTED_PAGE_OBJECTS => objects.max_hinted_page_objects up to 1 << 20,
            "an entry of a map each, some tens of megabytes";
        MAX_TREE_ENTRIES => model.max_tree_entries up to 1 << 21,
            "half a kilobyte of key each, a gigabyte";
        MAX_LABEL_BYTES => model.max_label_bytes up to 1 << 30, "the bytes themselves";
        MAX_OUTLINE_BYTES => model.max_outline_bytes up to 1 << 30, "the bytes themselves";
        MAX_ATTACHMENT_TEXT => model.max_attachment_text up to 1 << 30, "the bytes themselves";
        MAX_LINK_AREAS => model.max_link_areas up to 1 << 23, "64 bytes each, 512 MiB";
        MAX_FIELD_BYTES => model.max_field_bytes up to 1 << 30, "the bytes themselves";
        MAX_ACTION_BYTES => model.max_action_bytes up to 1 << 30, "the bytes themselves";
        MAX_SCRIPT_LEN => scripts.max_script_len up to 1 << 20,
            "a script is read before it runs, four bytes a character";
        MAX_SCRIPT_TOTAL => scripts.max_script_total up to 64 << 20, "the bytes themselves";
        MAX_SCRIPT_DEPTH => scripts.max_script_depth up to 32,
            "the parser and the evaluator recurse, on a stack of 512 KiB";
        MAX_SCRIPT_TOKENS => scripts.max_script_tokens up to 1 << 18,
            "some hundred bytes each once it is parsed, some tens of megabytes";
        MAX_SCRIPT_STEPS => scripts.max_script_steps up to 1 << 24,
            "some seconds of steps";
        MAX_CALC_STEPS => scripts.max_calc_steps up to 1 << 26,
            "some tens of seconds of steps, for all the scripts of a form together";
        MAX_SCRIPT_STRING => scripts.max_script_string up to 1 << 20,
            "a step may copy one, and a script holds one a variable";
        MAX_SCRIPT_ARRAY => scripts.max_script_array up to 1 << 16,
            "some tens of bytes each, and a step may copy one";
        MAX_SCRIPT_VARS => scripts.max_script_vars up to 1 << 12,
            "a name is held against each there is at every step that reads one";
        MAX_CALC_FIELDS => scripts.max_calc_fields up to 1 << 16,
            "each has a script of its own, of the steps that all have together";
        MAX_SCRIPT_FUNCTIONS => scripts.max_script_functions up to 1 << 12,
            "a name is held against each there is at every call of one";
    );
}

/// `tinker-pdf-filters`: the pictures that a document holds.
fn pictures(caps: &mut Vec<Cap>) {
    use tinker_pdf_filters as filters;
    caps!(caps, "tinker-pdf-filters/src/jbig2.rs", filters;
        MAX_JBIG2_SYMBOLS => images.max_jbig2_symbols up to 1 << 20,
            "a bitmap each, some tens of bytes beside its pixels";
        MAX_JBIG2_SYMBOL_PIXELS => images.max_jbig2_symbol_pixels up to 1 << 30,
            "a bit each, 128 MiB, and some seconds of decoding";
        MAX_JBIG2_SYMBOL_PAGE_MULTIPLE => images.max_jbig2_symbol_page_multiple up to 64,
            "the pixels of the symbols are bounded beside it";
        MAX_JBIG2_TEXT_INSTANCES => images.max_jbig2_text_instances up to 1 << 26,
            "each spends of the work that a decode has";
        MAX_JBIG2_TABLE_LINES => images.max_jbig2_table_lines up to 1 << 16,
            "every number that is read by a table is looked for among its lines";
        MAX_JBIG2_WORK_MULTIPLE => images.max_jbig2_work_multiple up to 256,
            "a page of eight million pixels has some seconds of work";
    );
}

/// `tinker-pdf-color`: profiles, and the functions that colours go through.
fn colours(caps: &mut Vec<Cap>) {
    use tinker_pdf_color::{function, icc};
    caps!(caps, "tinker-pdf-color/src/icc.rs", icc;
        MAX_ICC_TAGS => colours.max_icc_tags up to 1 << 16,
            "24 bytes each, and some thirty of them are looked for among all";
        MAX_ICC_BYTES => colours.max_icc_bytes up to 128 << 20,
            "a table of it is copied, for each of the ways through it";
        MAX_CLUT_ENTRIES => colours.max_clut_entries up to 1 << 25,
            "eight bytes each while they are read, 256 MiB";
    );
    caps!(caps, "tinker-pdf-color/src/icc/output.rs", icc;
        MAX_DEVICE_CHANNELS => Compiled, "a colour's components are an array of so many";
    );
    caps!(caps, "tinker-pdf-color/src/icc/named.rs", icc;
        MAX_NAMED_COLOURS => colours.max_named_colours up to 1 << 20,
            "some hundred bytes each, 128 MiB";
    );
    caps!(caps, "tinker-pdf-color/src/icc/spectral.rs", icc;
        MAX_SPECTRAL_STEPS => colours.max_spectral_steps up to 65_535,
            "as many as the profile has a number for, three weights each";
    );
    caps!(caps, "tinker-pdf-color/src/icc/mpe.rs", icc;
        MAX_MPE_ELEMENTS => colours.max_mpe_elements up to 256,
            "every colour that is not kept goes through each";
    );
    caps!(caps, "tinker-pdf-color/src/icc/calc.rs", icc;
        MAX_CALC_OPERATIONS => colours.max_calc_operations up to 1 << 20,
            "some tens of bytes each, and their runs are bounded beside it";
        MAX_CALC_STACK => colours.max_calc_stack up to 65_535,
            "as many as the format has a reader keep, half a megabyte";
        MAX_CALC_DEPTH => colours.max_calc_depth up to 16,
            "a calculator is read inside another, on a stack of 512 KiB";
        MAX_CALC_TEMPORARIES => colours.max_calc_temporaries up to 131_071,
            "as many as an operation can name, a megabyte";
        MAX_CALC_WORK => colours.max_calc_work up to 1 << 29,
            "some seconds of steps";
    );
    caps!(caps, "tinker-pdf-color/src/function.rs", function;
        MAX_PS_TOKENS => colours.max_ps_tokens up to 1 << 20,
            "all of them run for each colour that is not kept";
        MAX_PS_DEPTH => colours.max_ps_depth up to 32,
            "a procedure runs inside another, on a stack of 512 KiB";
        MAX_REFUSED_TOKEN => AnotherWay, "how much of a refused token is said";
    );
}

/// `tinker-pdf-content`: a page's content, run and read as objects.
fn content(caps: &mut Vec<Cap>) {
    use tinker_pdf_content::{self as content, commands, filter, objects, regex, splice};
    caps!(caps, "tinker-pdf-content/src/interpret.rs", content;
        MAX_FORM_DEPTH => content.max_form_depth up to 16,
            "a form runs inside another, on a stack of 512 KiB";
        MAX_GROUP_RUNS => content.max_group_runs up to 2_000,
            "the renderer has room for no more of a page's groups";
        MAX_SAVED_STATES => Reading, "past it a `Q` restores the state of another `q`";
        MAX_PATH_SEGMENTS => content.max_path_segments up to 1 << 20,
            "whoever writes content keeps each path inside it";
        MAX_OPERANDS => content.max_operands up to 1 << 16,
            "whoever writes content keeps each operation inside it";
    );
    caps!(caps, "tinker-pdf-content/src/objects.rs", objects;
        MAX_OBJECT_BYTES => content.max_object_bytes up to 1 << 30, "the bytes themselves";
    );
    caps!(caps, "tinker-pdf-content/src/commands.rs", commands;
        MAX_RUN => AnotherWay, "a longer run of glyphs is written as several";
    );
    caps!(caps, "tinker-pdf-content/src/splice.rs", splice;
        MAX_REPLACED_BYTES => Written, "what an edit writes into one stream";
    );
    caps!(caps, "tinker-pdf-content/src/filter.rs", filter;
        MAX_PLACES => Written, "what an edit holds of one stream";
    );
    caps!(caps, "tinker-pdf-content/src/layout_text.rs", content;
        MAX_LAYOUT_COLUMNS => Written, "how wide a page's text is laid out in letters";
        MAX_LAYOUT_ROWS => Written, "how high it is";
    );
    caps!(caps, "tinker-pdf-content/src/regex/mod.rs", regex;
        MAX_PATTERN_BYTES => NoDocument, "a pattern is the caller's";
        MAX_PATTERN_NESTING => NoDocument, "a pattern is the caller's";
        MAX_PATTERN_REPETITION => NoDocument, "a pattern is the caller's";
        MAX_PATTERN_STATES => NoDocument, "a pattern is the caller's";
    );
}

/// `tinker-pdf-render` and `tinker-pdf-raster`: a page, drawn.
fn drawing(caps: &mut Vec<Cap>) {
    use tinker_pdf_raster::{self as raster, halftone, image, mesh as painted};
    use tinker_pdf_render::{self as render, mesh};
    caps!(caps, "tinker-pdf-render/src/lib.rs", render;
        MAX_PATTERN_DEPTH => drawing.max_pattern_depth up to 4,
            "each level is drawn once for each cell of the level round it";
        MAX_PAGE_PIXELS => drawing.max_page_pixels up to 1 << 28,
            "four bytes each, a gigabyte";
        MAX_PLATE_BYTES => drawing.max_plate_bytes up to 1 << 30, "the bytes themselves";
    );
    caps!(caps, "tinker-pdf-render/src/mesh.rs", mesh;
        MAX_MESH_VERTICES => drawing.max_mesh_vertices up to 1 << 22,
            "some fifty bytes each, 256 MiB";
        MAX_MESH_PATCHES => drawing.max_mesh_patches up to 1 << 18,
            "some four hundred bytes each, 100 MiB";
        MAX_MESH_TRIANGLES => drawing.max_mesh_triangles up to 1 << 22,
            "some sixty bytes each, 256 MiB";
    );
    caps!(caps, "tinker-pdf-render/src/display.rs", render;
        MAX_DISPLAY_LIST_BYTES => drawing.max_display_list_bytes up to 1 << 30,
            "the bytes themselves";
    );
    caps!(caps, "tinker-pdf-raster/src/mesh.rs", painted;
        MAX_MESH_WORK => drawing.max_mesh_work up to 1 << 30,
            "some seconds of pixels at 72 to the inch";
    );
    caps!(caps, "tinker-pdf-raster/src/canvas.rs", raster;
        MAX_SPOT_PLATES => Compiled, "a pixel's plates are an array of so many";
    );
    caps!(caps, "tinker-pdf-raster/src/image.rs", image;
        MAX_PLATE_CHANNELS => Compiled, "a sample's plates are an array of so many";
    );
    caps!(caps, "tinker-pdf-raster/src/halftone.rs", halftone;
        MAX_SPOT_PIXELS => AnotherWay, "a larger cell is drawn by the engine's own screen";
    );
}

/// `tinker-pdf-filters`: the pictures that a document of another format holds, or is.
fn picture_files(caps: &mut Vec<Cap>) {
    use tinker_pdf_filters as filters;
    caps!(caps, "tinker-pdf-filters/src/png.rs", filters;
        MAX_PNG_SAMPLES => images.max_png_samples up to 1 << 28,
            "two bytes each at sixteen bits, half a gigabyte";
    );
    caps!(caps, "tinker-pdf-filters/src/tiff.rs", filters;
        MAX_TIFF_SAMPLES => images.max_tiff_samples up to 1 << 28,
            "two bytes each at sixteen bits, half a gigabyte";
    );
    caps!(caps, "tinker-pdf-filters/src/bmp.rs", filters;
        MAX_BMP_SAMPLES => images.max_bmp_samples up to 1 << 28, "a byte each";
    );
    caps!(caps, "tinker-pdf-filters/src/gif.rs", filters;
        MAX_GIF_SAMPLES => images.max_gif_samples up to 1 << 28, "a byte each";
    );
    caps!(caps, "tinker-pdf-filters/src/webp.rs", filters;
        MAX_WEBP_SAMPLES => images.max_webp_samples up to 1 << 28, "a byte each";
    );
    caps!(caps, "tinker-pdf-filters/src/animation.rs", filters;
        MAX_ANIMATION_SAMPLES => images.max_animation_samples up to 1 << 33,
            "work, a frame at a time: some seconds of it";
    );
    caps!(caps, "tinker-pdf-filters/src/netpbm.rs", filters;
        MAX_NETPBM_SAMPLES => NoDocument, "a caller decodes one, and no document holds any";
    );
}

/// `tinker-pdf-zip` and `tinker-pdf-archive`: the archives that comics, books and fixed
/// documents are.
fn archives(caps: &mut Vec<Cap>) {
    use tinker_pdf_archive::{
        cfb::limits as cfb, rar::limits as rar, sevenz::limits as sevenz, tar::limits as tar,
    };
    use tinker_pdf_zip::limits as zip;
    caps!(caps, "tinker-pdf-zip/src/limits.rs", zip;
        MAX_ZIP_ENTRIES => zip.max_entries up to 1 << 17,
            "a hundred bytes and its name each";
        MAX_ZIP_ENTRY_BYTES => zip.max_entry_bytes up to 1 << 30, "the bytes themselves";
        MAX_ZIP_INFLATED => zip.max_inflated_total up to 2 << 30,
            "ten seconds of inflating, and no more than an entry of it held at once";
        MAX_ZIP_NAME_LEN => zip.max_name_len up to 65_535,
            "as long as the format has room for";
    );
    caps!(caps, "tinker-pdf-archive/src/rar/limits.rs", rar;
        MAX_RAR_ENTRIES => archives.max_rar_entries up to 1 << 17,
            "a hundred bytes and its name each";
        MAX_RAR_HEADER_BYTES => archives.max_rar_header_bytes up to 2 << 20,
            "as long as the format has room for";
        MAX_RAR_NAME_LEN => archives.max_rar_name_len up to 65_535, "as long as a ZIP archive's";
    );
    caps!(caps, "tinker-pdf-archive/src/sevenz/limits.rs", sevenz;
        MAX_7Z_ENTRIES => archives.max_7z_entries up to 1 << 17,
            "a hundred bytes and its name each";
        MAX_7Z_FOLDERS => archives.max_7z_folders up to 1 << 17, "no more than the entries";
        MAX_7Z_CODERS => archives.max_7z_coders up to 32, "as many as the format lets a folder have";
        MAX_7Z_UNPACKED => archives.max_7z_unpacked up to 1 << 30, "the bytes themselves";
        MAX_7Z_NAME_LEN => archives.max_7z_name_len up to 65_535, "as long as a ZIP archive's";
        MAX_LZMA_UNPACKED => AnotherWay,
            "a caller's own number stands before it: `MAX_7Z_UNPACKED`";
    );
    caps!(caps, "tinker-pdf-archive/src/tar/limits.rs", tar;
        MAX_TAR_ENTRIES => archives.max_tar_entries up to 1 << 17,
            "a hundred bytes and its name each";
        MAX_TAR_NAME_LEN => archives.max_tar_name_len up to 65_535, "as long as a ZIP archive's";
    );
    caps!(caps, "tinker-pdf-archive/src/cfb/limits.rs", cfb;
        MAX_CFB_ENTRIES => NoDocument, "no format that is opened is a compound file";
    );
}

/// `tinker-pdf-xml`, `tinker-pdf-css` and `tinker-pdf-layout`: markup, its style and its lines.
fn markup(caps: &mut Vec<Cap>) {
    use tinker_pdf_css::limits as css;
    use tinker_pdf_layout::limits as layout;
    use tinker_pdf_xml::limits as xml;
    caps!(caps, "tinker-pdf-xml/src/limits.rs", xml;
        MAX_XML_DEPTH => xml.max_depth up to 256,
            "what walks the elements calls itself, on a stack of 512 KiB";
        MAX_XML_ATTRIBUTES => xml.max_attributes up to 1 << 12,
            "a name is held against each that is there";
        MAX_XML_NAME_LEN => xml.max_name_len up to 1 << 16, "the bytes themselves";
        MAX_XML_TOKENS => xml.max_tokens up to 1 << 23,
            "a hundred bytes for each element that is kept, half a gigabyte";
        MAX_HTML_ACTIVE_FORMATTING => xml.max_html_active_formatting up to 1 << 13,
            "a start tag of the kind is held against each";
        MAX_HTML_CLONE_BYTES => xml.max_html_clone_bytes up to 1 << 30, "the bytes themselves";
    );
    caps!(caps, "tinker-pdf-css/src/limits.rs", css;
        MAX_CSS_BYTES => css.max_bytes up to 128 << 20, "as long as an entry that it is in";
        MAX_CSS_TOKENS => css.max_tokens up to 16_000_000,
            "some tens of bytes each, half a gigabyte";
        MAX_CSS_RULES => css.max_rules up to 1 << 18,
            "some hundred bytes each, and their matches are counted beside them";
        MAX_CSS_DECLARATIONS => css.max_declarations up to 1 << 20,
            "some hundred bytes each, 128 MiB";
        MAX_CSS_SELECTOR_PARTS => css.max_selector_parts up to 64,
            "what matches a selector calls itself for each part, on a stack of 512 KiB";
        MAX_CSS_IMPORT_DEPTH => css.max_import_depth up to 8,
            "a sheet is read inside the one that imports it, on a stack of 512 KiB";
        MAX_DOM_NODES => css.max_elements up to 1 << 20,
            "a style of some hundred bytes each";
        MAX_SELECTOR_MATCHES => css.max_matches up to 1 << 28, "some seconds of matching";
        MAX_CSS_SHADOWS => css.max_shadows up to 256, "each is painted, and is copied with a style";
        MAX_CSS_FEATURE_SETTINGS => css.max_feature_settings up to 256,
            "each is looked for in a font, and is copied with a style";
        MAX_CSS_GRADIENT_STOPS => css.max_gradient_stops up to 256, "each is copied with a style";
    );
    caps!(caps, "tinker-pdf-layout/src/limits.rs", layout;
        MAX_BOX_DEPTH => layout.max_depth up to 256,
            "a box is laid out inside another, on a stack of 512 KiB";
        MAX_BOX_TREE_NODES => layout.max_boxes up to 1 << 22,
            "some hundred bytes each, a gigabyte with their lines";
        MAX_LINE_BREAK_WORK => layout.max_break_work up to 1 << 28, "some seconds of characters";
        MAX_LAYOUT_PAGES => layout.max_pages up to 1 << 20,
            "each is written and drawn by itself";
        MAX_LAYOUT_WORK => layout.max_layout_work up to 1 << 30, "some seconds of steps";
        MAX_EMBEDDING_DEPTH => layout.max_embedding_depth up to 125,
            "the bidirectional algorithm's own, past which it ignores a level";
        MAX_HYPHENATED_WORD => Compiled, "a word's letters are looked up in an array of so many";
        MAX_MATH_ASSEMBLY_GLYPHS => layout.max_math_assembly_glyphs up to 1 << 14,
            "a glyph each, and all of them are boxes";
    );
    // In a module that nobody but the crate can name.
    caps!(caps, "tinker-pdf-layout/src/hyphenate/compile.rs";
        MAX_LETTERS = 254 => NoDocument, "a dictionary is the engine's or the caller's";
    );
}

/// `tinker-pdf`: the documents that are no PDF, as they are made one.
fn formats(caps: &mut Vec<Cap>) {
    use tinker_pdf::epub::{self, nav};
    use tinker_pdf::{self as facade, cbz, markdown, standalone, xps};
    use tinker_pdf_font::container;
    caps!(caps, "tinker-pdf/src/cbz.rs", cbz;
        MAX_CBZ_PAGES => formats.max_cbz_pages up to 1 << 16,
            "the pages that a book of them has are held at once";
        MAX_SYNTHESISED_PDF => formats.max_synthesised_pdf up to 1 << 30, "the bytes themselves";
    );
    caps!(caps, "tinker-pdf/src/cbz/comic_info.rs", cbz;
        MAX_COMIC_INFO_BYTES => formats.max_comic_info_bytes up to 16 << 20,
            "the bytes themselves, and their elements";
    );
    caps!(caps, "tinker-pdf/src/xps.rs", xps;
        MAX_XPS_PARTS => formats.max_xps_parts up to 1 << 17, "no more than the entries";
        MAX_XPS_PAGES => formats.max_xps_pages up to 1 << 16,
            "the pages that a document has are held at once";
        MAX_XPS_ELEMENTS => formats.max_xps_elements up to 1 << 24,
            "some tens of bytes of content each, half a gigabyte";
        MAX_XPS_SEGMENTS => formats.max_xps_segments up to 1 << 26,
            "some ten bytes of content each, a gigabyte";
        MAX_XPS_GLYPHS => formats.max_xps_glyphs up to 1 << 25,
            "some twenty bytes of content each, a gigabyte";
        MAX_XPS_RESOURCE_DEPTH => formats.max_xps_resource_depth up to 16,
            "a dictionary is read inside the one that names it, on a stack of 512 KiB";
        MAX_XPS_COLOUR_CHANNELS => Compiled, "a colour's components are an array of so many";
        MAX_XPS_VISUAL_DEPTH => formats.max_xps_visual_depth up to 8,
            "a brush is drawn inside another, on a stack of 512 KiB";
    );
    caps!(caps, "tinker-pdf/src/paths.rs", epub;
        MAX_OCF_PATH_LEN => formats.max_ocf_path_len up to 65_535,
            "OCF has no path longer than that";
    );
    caps!(caps, "tinker-pdf/src/book.rs", epub;
        MAX_PAGE_SIDE => Reading, "a page of PDF is no longer or wider";
    );
    caps!(caps, "tinker-pdf/src/epub.rs", epub;
        MAX_EPUB_MANIFEST_ITEMS => formats.max_epub_manifest_items up to 1 << 16,
            "some hundred bytes each";
        MAX_EPUB_SPINE_ITEMS => formats.max_epub_spine_items up to 1 << 16,
            "each is a document that is laid out";
        MAX_EPUB_FALLBACK_DEPTH => formats.max_epub_fallback_depth up to 64,
            "an item is looked for among all of them at each";
    );
    caps!(caps, "tinker-pdf/src/epub/nav.rs", nav;
        MAX_NAV_DEPTH => formats.max_nav_depth up to 8,
            "what reads and writes the levels calls itself, on a stack of 512 KiB";
        MAX_NAV_SIBLINGS => formats.max_nav_siblings up to 1 << 16, "some hundred bytes each";
    );
    caps!(caps, "tinker-pdf/src/gunzip.rs", facade;
        MAX_GZIP_NESTING => formats.max_gzip_nesting up to 16,
            "a walk of all that is in each, whose bytes are counted together";
        MAX_GUNZIPPED_BYTES => formats.max_gunzipped_bytes up to 1 << 30, "the bytes themselves";
    );
    caps!(caps, "tinker-pdf/src/standalone.rs", standalone;
        MAX_PROLOG_BYTES => formats.max_prolog_bytes up to 64 << 20,
            "a tenth of a second of reading, for a file that is nothing";
    );
    caps!(caps, "tinker-pdf/src/plain_text.rs", facade;
        MAX_TEXT_CHARACTERS => formats.max_text_characters up to 64_000_000,
            "each is laid out and written, a gigabyte while that is done";
    );
    caps!(caps, "tinker-pdf/src/markdown.rs", markdown;
        MAX_MARKDOWN_NESTING => formats.max_markdown_nesting up to 100,
            "what writes the blocks calls itself, on a stack of 512 KiB";
        MAX_MARKDOWN_REFERENCE_BYTES => formats.max_markdown_reference_bytes up to 16 << 20,
            "the bytes themselves, which are markup to be read";
    );
    caps!(caps, "tinker-pdf/src/mail/message.rs", facade;
        MAX_MAIL_NESTING => formats.max_mail_nesting up to 32,
            "a part is read inside another, on a stack of 512 KiB";
        MAX_MAIL_PARTS => formats.max_mail_parts up to 1 << 14,
            "a block of a page, or an attached file, each";
    );
    caps!(caps, "tinker-pdf-font/src/container.rs", container;
        MAX_UNPACKED_FACE => formats.max_unpacked_face up to 256 << 20, "the bytes themselves";
    );
}

/// Those of a drawing that is SVG, whose caps are the fields of its own type and have no
/// constant beside it.
fn drawings(caps: &mut Vec<Cap>) {
    use tinker_pdf_svg::Limits;
    let own = Limits::DEFAULT;
    let mut cap = |name, value: usize, field, most, why| {
        caps.push(Cap {
            name,
            file: "tinker-pdf-svg/src/lib.rs",
            value: value as u128,
            decided: Decided::To(field, most, why),
        });
    };
    cap(
        "Limits::max_depth",
        own.max_depth,
        field!(svg.max_depth),
        64,
        "an element is drawn inside another, on a stack of 512 KiB",
    );
    cap(
        "Limits::max_nodes",
        own.max_nodes,
        field!(svg.max_nodes),
        1 << 20,
        "some hundred bytes each, 256 MiB",
    );
    cap(
        "Limits::max_segments",
        own.max_segments,
        field!(svg.max_segments),
        1 << 24,
        "some fifty bytes each, half a gigabyte",
    );
    cap(
        "Limits::max_uses",
        own.max_uses,
        field!(svg.max_uses),
        1 << 16,
        "what each makes is counted among the nodes",
    );
    cap(
        "Limits::max_warnings",
        own.max_warnings,
        field!(svg.max_warnings),
        1 << 16,
        "a warning is held against each that there is",
    );
}

/// `tinker-pdf`: what is read of a document for what it says, and how it is searched.
fn reading(caps: &mut Vec<Cap>) {
    use tinker_pdf::{self as facade, tables, verdict};
    caps!(caps, "tinker-pdf/src/annotations/payload.rs", facade;
        MAX_ANNOTATION_BYTES => reading.max_annotation_bytes up to 1 << 30,
            "the bytes themselves";
    );
    caps!(caps, "tinker-pdf/src/structure.rs";
        MAX_STRUCTURE_VALUES = 1 << 20 => reading.max_structure_values up to 1 << 23,
            "some tens of bytes each, half a gigabyte";
        MAX_STRUCTURE_BYTES = 64 << 20 => reading.max_structure_bytes up to 1 << 30,
            "the bytes themselves";
    );
    caps!(caps, "tinker-pdf/src/associated_files.rs", facade;
        MAX_ASSOCIATED_FILE_BYTES => reading.max_associated_file_bytes up to 1 << 30,
            "the bytes themselves";
    );
    caps!(caps, "tinker-pdf/src/output_intents.rs", facade;
        MAX_OUTPUT_INTENT_BYTES => reading.max_output_intent_bytes up to 1 << 30,
            "the bytes themselves";
    );
    caps!(caps, "tinker-pdf/src/measure.rs";
        MAX_MEASURE_BYTES = 64 << 20 => reading.max_measure_bytes up to 1 << 30,
            "the bytes themselves";
    );
    caps!(caps, "tinker-pdf/src/tables.rs", tables;
        MAX_TABLE_RULES => reading.max_table_rules up to 1 << 16,
            "each is held against each across it, a billion looks";
        MAX_TABLE_SLOTS => AnotherWay, "a grid past it is written in the size of its cells";
        MAX_TABLE_DEPTH => reading.max_table_depth up to 8,
            "a table is read inside the one round it, and the text of each is kept again";
    );
    caps!(caps, "tinker-pdf/src/text_model.rs", facade;
        MAX_VECTOR_BLOCKS => reading.max_vector_blocks up to 1 << 16,
            "each is held against each beside it, two billion looks";
    );
    caps!(caps, "tinker-pdf/src/math.rs", facade;
        MAX_MATH_GLYPHS => reading.max_math_glyphs up to 1 << 14,
            "the parts of a formula are held against one another, a quarter of a billion looks";
        MAX_MATH_DEPTH => reading.max_math_depth up to 128,
            "whoever reads the elements goes down them, on a stack of 512 KiB";
    );
    caps!(caps, "tinker-pdf/src/judged.rs", facade;
        MAX_JUDGED_MULTIPLE => reading.max_judged_multiple up to 1 << 10,
            "a short file has four gigabytes of content gone through, some tens of seconds";
    );
    caps!(caps, "tinker-pdf/src/verdict.rs", verdict;
        MAX_SIGNATURE_WORK_MULTIPLE => reading.max_signature_work_multiple up to 1 << 10,
            "a file of a megabyte is digested in some seconds so many times";
    );
    caps!(caps, "tinker-pdf/src/document_search.rs", facade;
        MAX_ATTACHMENT_DEPTH => search.max_attachment_depth up to 16,
            "a document is held at each level while those in it are searched";
        MAX_ATTACHMENT_BYTES => search.max_attachment_bytes up to 1 << 30, "the bytes themselves";
        MAX_SEARCHED_ATTACHMENTS => search.max_searched_attachments up to 1 << 16,
            "each is a document that is opened and searched by itself";
    );
    caps!(caps, "tinker-pdf/src/text_index/mod.rs", facade;
        MAX_DOCUMENT_WORDS => search.max_document_words up to 1 << 23,
            "a hundred bytes each, close to a gigabyte";
    );
    caps!(caps, "tinker-pdf/src/text_index/query.rs", facade;
        MAX_PROXIMITY => NoDocument, "a query is the caller's";
    );
    caps!(caps, "tinker-pdf/src/text_index/fuzzy.rs", facade;
        MAX_EDIT_DISTANCE => NoDocument, "a query is the caller's";
    );
    caps!(caps, "tinker-pdf/src/compare.rs", facade;
        MAX_COMPARED_WORDS => search.max_compared_words up to 1 << 22,
            "some two hundred bytes each, close to a gigabyte";
        MAX_EDITS_SEARCHED => AnotherWay, "past it changes are found that may not be the fewest";
    );
}

/// `tinker-pdf-3d` and the artworks that a document has.
fn artworks(caps: &mut Vec<Cap>) {
    use tinker_pdf::three_d;
    caps!(caps, "tinker-pdf/src/three_d.rs", three_d;
        MAX_ARTWORK_BYTES => artwork.max_artwork_bytes up to 1 << 30, "the bytes themselves";
    );
    caps!(caps, "tinker-pdf-3d/src/scene.rs", tinker_pdf_3d;
        MAX_INSTANCES => artwork.max_instances up to 1 << 22,
            "a hundred and fifty bytes each, some six hundred megabytes";
    );
    caps!(caps, "tinker-pdf-3d/src/budget.rs", tinker_pdf_3d;
        MAX_DECODED_BYTES => artwork.max_decoded_bytes up to 1 << 30, "the bytes themselves";
        MAX_DECODE_STEPS => artwork.max_decode_steps up to 1 << 30, "some seconds of steps";
        MAX_DRAWN_SAMPLES => artwork.max_drawn_samples up to 1 << 34,
            "some tens of seconds of samples";
    );
}

/// The programs of fonts and the numbers of keys, what is written, and what takes no document.
fn others(caps: &mut Vec<Cap>) {
    use tinker_pdf::ocr;
    use tinker_pdf::xps::{markup, profiles};
    use tinker_pdf::{self as facade, colour_glyphs, content_filter, form_data, json_form, redact};
    use tinker_pdf_crypto::{bignum, dsa, rsa};
    use tinker_pdf_font::variation::{self, gvar};
    use tinker_pdf_font::{autohint, cbdt, cmap, colr, hint, stem_hints, svg_table, type1, type42};
    use tinker_pdf_shape::bidi::Level;
    caps!(caps, "tinker-pdf-crypto/src/bignum.rs", bignum;
        MAX_LIMBS => Compiled, "what a private key is worked out in is as long";
    );
    caps!(caps, "tinker-pdf-crypto/src/dsa.rs", dsa;
        MAX_DSA_PRIME_BITS => Compiled, "the numbers of a key are as long";
    );
    caps!(caps, "tinker-pdf-crypto/src/rsa.rs", rsa;
        MAX_RSA_MODULUS_BITS => Compiled, "the numbers of a key are as long";
        MAX_RSA_BYTES => Compiled, "as many bytes as they have";
    );
    caps!(caps, "tinker-pdf-font/src/autohint.rs", autohint;
        MAX_SEGMENTS => Reading, "how a glyph with no hints is fitted to the pixels";
    );
    caps!(caps, "tinker-pdf-font/src/cbdt.rs", cbdt;
        MAX_COMPONENT_DEPTH => NoDocument, "a colour glyph is of a font that a host has";
        MAX_COMPONENTS => NoDocument, "a colour glyph is of a font that a host has";
    );
    caps!(caps, "tinker-pdf-font/src/cmap.rs", cmap;
        MAX_USECMAP_DEPTH => Reading, "how many CMaps are followed for what a code stands for";
    );
    caps!(caps, "tinker-pdf-font/src/colr.rs", colr;
        MAX_PAINT_DEPTH => NoDocument, "a colour glyph is of a font that a host has";
        MAX_PAINT_NODES => NoDocument, "a colour glyph is of a font that a host has";
    );
    caps!(caps, "tinker-pdf-font/src/hint/glyph.rs", hint;
        MAX_POINTS => Reading, "as many as a font can say that its glyphs have";
    );
    caps!(caps, "tinker-pdf-font/src/stem_hints.rs", stem_hints;
        MAX_STEMS => Reading, "as many as the format lets a glyph have";
        MAX_COUNTER_GROUPS => Reading, "how many of a glyph's hints it is fitted by";
    );
    caps!(caps, "tinker-pdf-font/src/svg_table.rs", svg_table;
        MAX_SVG_DOCUMENT => NoDocument, "a colour glyph is of a font that a host has";
    );
    caps!(caps, "tinker-pdf-font/src/type1.rs", type1;
        MAX_MASTERS => Reading, "as many as the format has";
        MAX_AXES => Reading, "as many as the format has";
        MAX_MAP_POINTS => Reading, "as many as the format has";
    );
    caps!(caps, "tinker-pdf-font/src/type42.rs", type42;
        MAX_CHARSTRINGS => Reading, "as many glyphs as a font has numbers for";
        MAX_NESTING => Reading, "how far into what it does not need a reader goes to pass it";
    );
    caps!(caps, "tinker-pdf-font/src/variation.rs", variation;
        MAX_AXES => Reading, "a font with more is read as none that varies";
    );
    caps!(caps, "tinker-pdf-font/src/variation/gvar.rs", gvar;
        MAX_GLYPH_DELTA_WORK => Reading, "a glyph that asks for more is read as none that varies";
    );
    caps!(caps, "tinker-pdf-pool/src/lib.rs", tinker_pdf_pool;
        MAX_THREADS => CallersOwn, "`Parallelism::Threads`";
    );
    caps!(caps, "tinker-pdf-shape/src/bidi.rs", Level;
        MAX_DEPTH => Reading, "the bidirectional algorithm's own, past which it ignores a level";
    );
    // In a crate that this one is part of, which no test here can name.
    caps!(caps, "tinker-pdf-values/src/lib.rs";
        MAX_VALUE_DEPTH = 256 => NoDocument, "a value is what a host hands to a binding";
    );
    caps!(caps, "tinker-pdf/src/accessible_html.rs", facade;
        MAX_ACCESSIBLE_PICTURE_BYTES => CallersOwn, "`AccessibleHtmlOptions::max_picture_bytes`";
    );
    caps!(caps, "tinker-pdf/src/colour_glyphs.rs", colour_glyphs;
        MAX_BITMAP_BYTES => NoDocument, "a colour glyph is of a font that a host has";
        MAX_DRAWN_PAINTS => NoDocument, "a colour glyph is of a font that a host has";
    );
    caps!(caps, "tinker-pdf/src/content_filter/drawn.rs", content_filter;
        MAX_DRAWN_BYTES => Written, "what a filter writes in place of a document's content";
    );
    caps!(caps, "tinker-pdf/src/display/banded.rs", facade;
        MAX_BANDED_SIDE => AnotherWay, "a page past it is drawn smaller";
    );
    caps!(caps, "tinker-pdf/src/fonts.rs", facade;
        MAX_DESCRIBED_FACES => NoDocument, "a file of fonts is described by itself";
    );
    caps!(caps, "tinker-pdf/src/form_data.rs", form_data;
        MAX_FORM_DATA_BYTES => NoDocument, "a file of form data is read by itself";
    );
    caps!(caps, "tinker-pdf/src/json_form.rs", json_form;
        MAX_JSON_MULTIPLE => Written, "how long the JSON of a document is";
    );
    caps!(caps, "tinker-pdf/src/ocr/import.rs", ocr;
        MAX_IMPORTED_WORDS => NoDocument, "what a recogniser wrote is read by itself";
    );
    caps!(caps, "tinker-pdf/src/ocr/layer.rs", ocr;
        MAX_LAYER_CHARACTERS => Written, "as many as the font of a layer has codes for";
    );
    caps!(caps, "tinker-pdf/src/redact.rs", redact;
        MAX_PLACEMENTS => Written, "how many ways one drawing is cut";
        MAX_FORM_COPY_BYTES => Written, "what is held of what is cut until it is written";
    );
    caps!(caps, "tinker-pdf/src/svg_out.rs", facade;
        MAX_SVG_BYTES => CallersOwn, "`SvgOptions::max_bytes`";
    );
    caps!(caps, "tinker-pdf/src/vector.rs", facade;
        MAX_VECTOR_BYTES => CallersOwn, "`VectorOptions::max_bytes`";
    );
    caps!(caps, "tinker-pdf/src/xps/markup.rs", markup;
        MAX_COORDINATE => Reading, "a number past it is no place on a page";
    );
    caps!(caps, "tinker-pdf/src/xps/profiles.rs", profiles;
        MAX_XPS_DEVICE_N_CHANNELS => Reading, "as many as the format has";
    );
}
