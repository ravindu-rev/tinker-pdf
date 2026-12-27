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
/// `NAME => Why, "why"`.
macro_rules! caps {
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
