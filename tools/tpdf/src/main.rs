//! `tpdf` — the engine's command-line front end.
//!
//! It exists for three reasons. It is how a person looks at what the engine
//! thinks of a file without writing Rust, which is most of debugging a corpus
//! failure; it is the thing a corpus runner invokes, so every capability the
//! runner needs has to be reachable from here; and its write half (`writing`)
//! is how a person merges, converts, splits, rotates, encrypts, decrypts,
//! attaches to, stamps, sanitises, cleans, repairs, recolours, trims, optimises and puts
//! headers, footers, Bates numbers and watermarks on a document, draws its text as
//! outlines, and makes one out of the text of its pages, without writing Rust either —
//! each a
//! wrapper over the facade (ruling 11), with the two refusals of its own that
//! `writing`'s documentation names and the facade does not make yet — `annots`
//! is how they see what a document is marked up with and take it out,
//! `attachments` how they do so with the files it carries, `media` how they get
//! at what it has to be played, `flatten` how they
//! make what it is marked up or filled in with a part of its pages, `redact` how
//! they take what nobody is to read out of it, and `barcode` is how one makes a
//! symbol.
//!
//! Argument parsing is hand-rolled along with everything else. It is the name of
//! one of [`VERBS`], the table that this tool runs, prints its help from and is
//! tested by, and then files and flags, which needs no library.

mod annots;
mod attachments;
mod barcode;
mod compare;
#[cfg(test)]
mod doubled_peak;
mod flatten;
mod forms;
mod grep;
mod images;
mod layers;
mod media;
mod redact;
mod revisions;
#[cfg(test)]
mod scratch;
mod settings;
mod source;
mod trace;
mod writing;

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{StderrLock, StdoutLock};
use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;

/// `println!` into the probe's record: line-buffered stdout in a run, a
/// buffer a test reads back. A line that cannot be written is lost as a
/// `println!` that cannot be is, and the runner reads what arrived.
macro_rules! say {
    ($out:expr, $($arg:tt)*) => {{
        let _ = writeln!($out, $($arg)*);
    }};
}

use tinker_pdf::clean::CleanOptions;
use tinker_pdf::inspect;
use tinker_pdf::page_ranges::{PageNumber, PageRangeProblem, PageRanges};
use tinker_pdf::recolour::DeviceSpace;
use tinker_pdf::trim::{TrimArea, TrimMargins};
use tinker_pdf::write::Preset;
use tinker_pdf::{
    category_counts, BilevelCodec, Bitmap, ComparedDocument, CosDocument, DefectCategory, Dict,
    Document, FlattenUsage, FontPolicy, FontProvider, HeaderEvidence, InferenceOptions,
    InferredOrder, InferredTable, JpegPreset, LadderLevel, NetpbmKind, ObjRef, Object, OrderedText,
    Page, PageBoundary, PageTables, Parallelism, PixelFormat, ReadingOrder, Rect, Renaming,
    RenderOptions, Resampling, Sanitise, Screening, SearchSources, SimpleFontProvider, StreamObj,
    StructureTree, TableEvidence, TableFormat, TableOptions, TableSource, TableWriter, TextFormat,
    TextWriter, Tier, WriteMode, WriteOptions, XrefEntry,
};
use tinker_pdf::{LayoutMode, LayoutOptions, LayoutText, LineEnding, PageBreak, TextEncoding};
use tinker_pdf::{MathOptions, MathSource};
use tinker_pdf::{TextClip, TextOptions, TextRect};
use tinker_pdf_sysfonts::SystemFontProvider;

/// Where in the help a usage stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    /// With what reads a document, or says something of this tool.
    Reading,
    /// With what writes one.
    Writing,
    /// With what makes a page of something that is no document.
    Making,
}

impl Part {
    /// The three, in the help's order.
    const ALL: [Part; 3] = [Part::Reading, Part::Writing, Part::Making];

    /// The lines over the usages that stand here.
    fn heading(self) -> &'static str {
        match self {
            Part::Reading => "usage:\n",
            Part::Writing => {
                "\
writing (each writes a new file, and takes --font-policy; each but create
takes the image flags too):
"
            }
            Part::Making => "making (a page the size of one symbol, from the symbology's data):\n",
        }
    }
}

/// What runs a verb: the function that does, by what it takes and hands back.
#[derive(Clone, Copy)]
enum Run {
    /// Each file it is given by itself, opened on demand ([`run`]).
    Each(EachFile),
    /// The same, each file read whole ([`run_whole`]).
    EachWhole(EachFile),
    /// All that it is given at once; it prints what it has to say.
    All(fn(&Options) -> Result<(), String>),
    /// The same for one that fails in more ways than one, each with a status.
    Judges(fn(&Options) -> Result<(), (u8, String)>),
    /// The same for one that writes a file: what it has to say is handed back, and
    /// printed unless `--quiet` ([`writing::print`]).
    Writes(fn(&Options) -> Result<Vec<String>, String>),
    /// The same for one whose exit status says more than whether it failed.
    Status(fn(&Options, &mut StdoutLock<'static>, &mut StderrLock<'static>) -> u8),
    /// The words after it, which are not the files and flags of [`Options`]; what it
    /// has to say is handed back and printed.
    Words(fn(&[String]) -> Result<Vec<String>, String>),
}

/// What a verb does with one of the files it is given: the options, the file's path
/// and the document it opened as.
type EachFile = fn(&Options, &str, &Document) -> Result<(), String>;

/// What `tpdf` does by one name.
struct Verb {
    /// What is typed after `tpdf`: one word, or the word of a family and then the
    /// one that says what is done.
    name: &'static str,
    /// The row of the roadmap that owns it, whose capability it runs. A row leaves
    /// the roadmap with its last step, and is named here all the same.
    #[cfg_attr(not(test), allow(dead_code, reason = "the tests alone ask for it"))]
    row: &'static str,
    /// Its usage, under the part of the help it stands in: lines that begin with
    /// `tpdf` and the name, each with the ones that go on with it, as far in as they
    /// are under it.
    usage: &'static [(Part, &'static str)],
    /// What runs it.
    run: Run,
}

/// The verbs of `tpdf`, each once. What is not here is no command: [`main`] runs
/// what the entry it finds says and knows no verb itself, and the help is printed
/// from the same entries ([`help`], [`help_of`]). `tests/verbs.rs` holds the binary
/// to them.
///
/// **A verb is added** by its entry here, by what its flags mean in [`OPTIONS`] and
/// by what there is to say of it in [`NOTES`]. The order is that of the help, one part
/// after another, and that in which a family's words are told (`tpdf annots`). A part
/// of the help has the verbs of a family together, at the place of the first of them
/// that stands in it.
const VERBS: &[Verb] = &[
    Verb {
        name: "info",
        row: "SU-05",
        usage: &[(
            Part::Reading,
            "\
tpdf info    <file.pdf> [--password P]
",
        )],
        run: Run::Each(info),
    },
    Verb {
        name: "text",
        row: "FT-19",
        usage: &[(
            Part::Reading,
            "\
tpdf text    <file.pdf> [--page N | --pages LIST] [--password P]
                        [--json | --xml | --html | --order ORDER
                         | --tables [--format FORMAT] | --regions | --math FORM]
                        [--layout [--raw] [--pitch P] [--leading L] [--eol E]
                         [--no-page-break] [--encoding LABEL] [--no-diagonal]
                         [--region X0,Y0,X1,Y1]]
",
        )],
        run: Run::Each(text),
    },
    Verb {
        name: "render",
        row: "FO-01",
        usage: &[(
            Part::Reading,
            "\
tpdf render  <file.pdf> --out DIR [--page N | --pages LIST] [--dpi D]
                                  [--jobs N] [--no-annotations] [--overprint]
                                  [--format FORMAT [--screening S]]
",
        )],
        run: Run::Each(render),
    },
    Verb {
        name: "fields",
        row: "AN-22",
        usage: &[(
            Part::Reading,
            "\
tpdf fields  <file.pdf> [--password P]
",
        )],
        run: Run::Each(fields),
    },
    Verb {
        name: "fonts",
        row: "SU-05",
        usage: &[(
            Part::Reading,
            "\
tpdf fonts   <file.pdf> [--out DIR] [--password P]
",
        )],
        run: Run::Each(fonts),
    },
    Verb {
        name: "images",
        row: "FT-28",
        usage: &[(
            Part::Reading,
            "\
tpdf images  <file.pdf> [--out DIR [--files]] [--page N | --pages LIST]
                        [--password P]
",
        )],
        run: Run::Each(images::images),
    },
    Verb {
        name: "trace",
        row: "FO-16",
        usage: &[(
            Part::Reading,
            "\
tpdf trace   <file.pdf> [--page N | --pages LIST] [--boxes] [--glyphs]
                        [--no-annotations] [--password P]
",
        )],
        run: Run::All(trace::trace),
    },
    Verb {
        name: "outline",
        row: "ED-17",
        usage: &[(
            Part::Reading,
            "\
tpdf outline <file.pdf> [--password P]
",
        )],
        run: Run::Each(outline),
    },
    Verb {
        name: "bookmarks get",
        row: "ED-17",
        usage: &[(
            Part::Reading,
            "\
tpdf bookmarks get <file.pdf> [--json] [--headings [--levels N]]
                        [--password P]
",
        )],
        run: Run::All(settings::bookmarks),
    },
    Verb {
        name: "labels get",
        row: "ED-17",
        usage: &[(
            Part::Reading,
            "\
tpdf labels get <file.pdf>... [--password P]
",
        )],
        run: Run::Each(settings::labels),
    },
    Verb {
        name: "metadata get",
        row: "ED-17",
        usage: &[(
            Part::Reading,
            "\
tpdf metadata get <file.pdf>... [--password P]
tpdf metadata get <file.pdf> --xmp [--password P]
",
        )],
        run: Run::All(settings::metadata),
    },
    Verb {
        name: "annots list",
        row: "AN-06",
        usage: &[(
            Part::Reading,
            "\
tpdf annots list <file.pdf>... [--page N | --pages LIST]
                        [--number LIST] [--subtype LIST] [--password P]
",
        )],
        run: Run::Each(annots::list),
    },
    Verb {
        name: "annots export",
        row: "AN-08",
        usage: &[(
            Part::Reading,
            "\
tpdf annots export <file.pdf> --out FILE [--page N | --pages LIST]
                        [--number LIST] [--subtype LIST] [--since N]
                        [--password P]
",
        )],
        run: Run::Writes(annots::export),
    },
    Verb {
        name: "attachments list",
        row: "ED-39",
        usage: &[(
            Part::Reading,
            "\
tpdf attachments list <file.pdf>... [--name NAME | --page N | --pages LIST]
                        [--number LIST] [--password P]
",
        )],
        run: Run::Each(attachments::list),
    },
    Verb {
        name: "forms list",
        row: "AN-22",
        usage: &[(
            Part::Reading,
            "\
tpdf forms list <file.pdf>... [--password P]
tpdf forms list <file.pdf> --csv | --json | --xml [--password P]
",
        )],
        run: Run::All(forms::list),
    },
    Verb {
        name: "layers list",
        row: "ED-40",
        usage: &[(
            Part::Reading,
            "\
tpdf layers list <file.pdf>... [--configuration N] [--password P]
",
        )],
        run: Run::Each(layers::list),
    },
    Verb {
        name: "media list",
        row: "AN-12",
        usage: &[(
            Part::Reading,
            "\
tpdf media list <file.pdf>... [--page N | --pages LIST]
                        [--number LIST] [--password P]
",
        )],
        run: Run::Each(media::list),
    },
    Verb {
        name: "media extract",
        row: "AN-12",
        usage: &[(
            Part::Reading,
            "\
tpdf media extract <file.pdf> --out DIR [--page N | --pages LIST]
                        [--number LIST] [--password P]
",
        )],
        run: Run::Writes(media::extract),
    },
    Verb {
        name: "objects",
        row: "SU-05",
        usage: &[(
            Part::Reading,
            "\
tpdf objects <file.pdf> [--object N [--stream [--raw]]] [--password P]
",
        )],
        run: Run::EachWhole(objects),
    },
    Verb {
        name: "show",
        row: "SU-05",
        usage: &[(
            Part::Reading,
            "\
tpdf show    <path> <file.pdf>... [--password P]
",
        )],
        run: Run::All(show),
    },
    Verb {
        name: "revisions",
        row: "ED-31",
        usage: &[(
            Part::Reading,
            "\
tpdf revisions <file.pdf>... [--diff M,N] [--password P]
tpdf revisions <file.pdf> --extract N | --roll-back N --out FILE
                        [--password P]
",
        )],
        run: Run::All(revisions::revisions),
    },
    Verb {
        name: "compare",
        row: "ED-23",
        usage: &[(
            Part::Reading,
            "\
tpdf compare --text <old.pdf> <new.pdf> | <file.pdf> --revision N
                        [--json | --mark old|new --out FILE] [--password P]
tpdf compare --visual <old.pdf> <new.pdf> | <file.pdf> --revision N
                        [--json] [--out DIR] [--dpi D] [--threshold N]
                        [--gap G] [--align A]
                        [--ignore [PAGE:]X0,Y0,X1,Y1]... [--objects]
                        [--no-annotations] [--fonts PATH]
                        [--metric-matching on|off] [--password P]
",
        )],
        run: Run::Status(compare::run),
    },
    Verb {
        name: "check",
        row: "SU-04",
        usage: &[(
            Part::Reading,
            "\
tpdf check   <file.pdf>... [--strict] [--pdfa] [--pdfua] [--pdfx]
",
        )],
        run: Run::Judges(check),
    },
    Verb {
        name: "grep",
        row: "FT-21",
        usage: &[(
            Part::Reading,
            "\
tpdf grep    <needle> <file.pdf>... [--case-sensitive] [--whole-word]
                        [--ignore-diacritics] [--keep-lines] [--keep-paragraphs]
                        [--keep-hyphens] [--sources LIST] [--password P]
",
        )],
        run: Run::Status(grep::run),
    },
    Verb {
        name: "probe",
        row: "MS-13",
        usage: &[(
            Part::Reading,
            "\
tpdf probe   <file.pdf>... [--dpi D] [--fonts PATH] [--metric-matching on|off]
                        [--stages [--stage-limit S]]
",
        )],
        run: Run::All(probe),
    },
    Verb {
        name: "help",
        row: "SU-01",
        usage: &[(
            Part::Reading,
            "\
tpdf help    [<command>]
",
        )],
        run: Run::Words(help_lines),
    },
    Verb {
        name: "create",
        row: "ED-51",
        usage: &[(
            Part::Writing,
            "\
tpdf create   <page.txt>... --out FILE
",
        )],
        run: Run::Writes(writing::create),
    },
    Verb {
        name: "merge",
        row: "ED-13",
        usage: &[(
            Part::Writing,
            "\
tpdf merge    <a.pdf> <b.pdf>... --out FILE [--renaming numbered|named]
                         [--outline joined|per-document]
",
        )],
        run: Run::Writes(writing::merge),
    },
    Verb {
        name: "convert",
        row: "FO-17",
        usage: &[(
            Part::Writing,
            "\
tpdf convert  <file> --out FILE [--page-size W,H] [--font-size S]
                         [--insert FILE [--before N] [--renaming numbered|named]
                          [--outline joined|per-document]]
",
        )],
        run: Run::Writes(writing::convert),
    },
    Verb {
        name: "split",
        row: "ED-12",
        usage: &[(
            Part::Writing,
            "\
tpdf split    <file.pdf> --out DIR [--pages LIST | --by count --each N
                         | --by outline | --by size --limit SIZE | --by blank]
",
        )],
        run: Run::Writes(writing::split),
    },
    Verb {
        name: "collate",
        row: "ED-11",
        usage: &[(
            Part::Writing,
            "\
tpdf collate  <scan.pdf> --out FILE [--backs reversed|forward]
tpdf collate  <fronts.pdf> <backs.pdf> --out FILE [--backs reversed|forward]
",
        )],
        run: Run::Writes(writing::collate),
    },
    Verb {
        name: "rotate",
        row: "ED-09",
        usage: &[(
            Part::Writing,
            "\
tpdf rotate   <file.pdf> --by DEGREES --out FILE [--page N | --pages LIST]
",
        )],
        run: Run::Writes(writing::rotate),
    },
    Verb {
        name: "encrypt",
        row: "SE-01",
        usage: &[(
            Part::Writing,
            "\
tpdf encrypt  <file.pdf> --out FILE [--user-password U] [--owner-password O]
                         [--permissions P] [--entropy FILE] [--password P]
",
        )],
        run: Run::Writes(writing::encrypt),
    },
    Verb {
        name: "decrypt",
        row: "SE-06",
        usage: &[(
            Part::Writing,
            "\
tpdf decrypt  <file.pdf> --out FILE [--password P]
",
        )],
        run: Run::Writes(writing::decrypt),
    },
    Verb {
        name: "attach",
        row: "ED-39",
        usage: &[(
            Part::Writing,
            "\
tpdf attach   <file.pdf> --attach FILE --out FILE [--name NAME]
                         [--mime TYPE] [--description TEXT]
",
        )],
        run: Run::Writes(writing::attach),
    },
    Verb {
        name: "stamp",
        row: "ED-10",
        usage: &[(
            Part::Writing,
            "\
tpdf stamp    <file.pdf> --stamp FILE --out FILE [--stamp-page N] [--under]
                         [--page N | --pages LIST]
",
        )],
        run: Run::Writes(writing::stamp),
    },
    Verb {
        name: "overlay",
        row: "ED-10",
        usage: &[(
            Part::Writing,
            "\
tpdf overlay  <file.pdf> --stamp FILE --out FILE [--stamp-pages LIST]
                         [--repeat LIST] [--page N | --pages LIST]
                         [--over | --under] [--scale X | --fit X | --cover]
                         [--at X,Y] [--offset X,Y] [--layer NAME]
",
        )],
        run: Run::Writes(writing::overlay),
    },
    Verb {
        name: "impose",
        row: "ED-08",
        usage: &[(
            Part::Writing,
            "\
tpdf impose   <file.pdf> --out FILE [--page N | --pages LIST]
                         with one of these, and the flags that are its own:
  --n-up N               --paper SIZE [--turn auto|never] [--margins M]
                         [--gap X,Y] [--columns-first] [--right-to-left]
                         [--border W] [--scale X | --fit X | --cover]
                         [--at X,Y]
  --grid CxR             [--paper SIZE] [the other flags of --n-up]
  --booklet              [--paper SIZE] [--margins M] [--gap G]
                         [--right-to-left] [--border W]
                         [--scale X | --fit X | --cover]
  --tiles CxR            [--columns-first] [--right-to-left]
  --poster SIZE          --paper SIZE [--turn auto|never] [--margins M]
                         [--overlap W] [--at X,Y] [--no-marks]
",
        )],
        run: Run::Writes(writing::impose),
    },
    Verb {
        name: "sanitise",
        row: "SE-13",
        usage: &[(
            Part::Writing,
            "\
tpdf sanitise <file.pdf> --out FILE [--javascript] [--actions]
                         [--embedded-files] [--metadata] [--all]
",
        )],
        run: Run::Writes(writing::sanitise),
    },
    Verb {
        name: "header-footer",
        row: "ED-15",
        usage: &[(
            Part::Writing,
            "\
tpdf header-footer <file.pdf> --out FILE --font FILE --size N
                         [--header-left TEXT] [--header-center TEXT]
                         [--header-right TEXT] [--footer-left TEXT]
                         [--footer-center TEXT] [--footer-right TEXT]
                         [--margins M] [--color RRGGBB] [--date DATE]
                         [--start N] [--page N | --pages RANGE]
                         [--odd | --even] [--update | --remove]
",
        )],
        run: Run::Writes(writing::header_footer),
    },
    Verb {
        name: "bates",
        row: "ED-14",
        usage: &[(
            Part::Writing,
            "\
tpdf bates <a.pdf> <b.pdf>... --out DIR --font FILE --size N
                         [--prefix TEXT] [--suffix TEXT] [--digits N]
                         [--from N] [the other flags of header-footer]
tpdf bates <a.pdf> <b.pdf>... --out DIR --remove [--page N | --pages RANGE]
                         [--odd | --even]
",
        )],
        run: Run::Writes(writing::bates),
    },
    Verb {
        name: "watermark",
        row: "ED-16",
        usage: &[(
            Part::Writing,
            "\
tpdf watermark <file.pdf> --out FILE
                         [--text TEXT --font FILE --size N [--color RRGGBB]
                          | --stamp FILE [--stamp-page N]]
                         [--scale X | --fit X | --cover] [--rotate DEGREES]
                         [--at X,Y] [--offset X,Y] [--opacity X]
                         [--over | --under | --annotation] [--layer NAME]
                         [--when always|view|print] [--date DATE]
                         [--page N | --pages RANGE] [--odd | --even]
                         [--update | --remove]
",
        )],
        run: Run::Writes(writing::watermark),
    },
    Verb {
        name: "clean",
        row: "ED-37",
        usage: &[(
            Part::Writing,
            "\
tpdf clean    <file.pdf> --out FILE [--normalise] [--balance] [--colours]
                         [--isolate] [--object-streams] [--keep-object-streams]
                         [the other flags of linearize]
",
        )],
        run: Run::Writes(writing::clean),
    },
    Verb {
        name: "linearize",
        row: "ED-37",
        usage: &[(
            Part::Writing,
            "\
tpdf linearize <file.pdf> --out FILE [--decompress]
                         [--compress [--coding flate|brotli]
                          [--effort fast|ratio|dense]] [--streams LIST]
                         [--syntax plain|pretty|compact|line]
                         [--original-numbers] [--ascii]
                         [--no-newline-before-endstream] [--keep-metadata]
                         [--identifier revised|kept|regenerated|static]
",
        )],
        run: Run::Writes(writing::linearize),
    },
    Verb {
        name: "repair",
        row: "ED-32",
        usage: &[(
            Part::Writing,
            "\
tpdf repair   <file.pdf> --out FILE [--structure]
",
        )],
        run: Run::Writes(writing::repair),
    },
    Verb {
        name: "outline-text",
        row: "ED-05",
        usage: &[(
            Part::Writing,
            "\
tpdf outline-text <file.pdf> --out FILE [--fonts PATH]
                         [--metric-matching on|off]
",
        )],
        run: Run::Writes(writing::outline_text),
    },
    Verb {
        name: "recolour",
        row: "ED-06a",
        usage: &[(
            Part::Writing,
            "\
tpdf recolour <file.pdf> --to gray|rgb|cmyk --out FILE
                         [--remove-output-intents]
",
        )],
        run: Run::Writes(writing::recolour),
    },
    Verb {
        name: "trim",
        row: "ED-07",
        usage: &[(
            Part::Writing,
            "\
tpdf trim     <file.pdf> --area AREA --out FILE [--margin M] [--exclude]
                         [--page N | --pages LIST] [--fonts PATH]
                         [--metric-matching on|off]
tpdf trim     <file.pdf> --auto --out FILE [--margin M]
                         [--page N | --pages LIST] [--fonts PATH]
                         [--metric-matching on|off]
",
        )],
        run: Run::Writes(writing::trim),
    },
    Verb {
        name: "optimise",
        row: "ED-24",
        usage: &[(
            Part::Writing,
            "\
tpdf optimise <file.pdf> --preset screen|ebook|print|prepress --out FILE
                         [--within P] [--drop-standard-14]
",
        )],
        run: Run::Writes(writing::optimise),
    },
    Verb {
        name: "redact",
        row: "ED-36d",
        usage: &[(
            Part::Writing,
            "\
tpdf redact   <file.pdf> --out FILE [--area X0,Y0,X1,Y1]... [--areas FILE]
                         [--search TEXT]... [--page N | --pages LIST]
                         [--text remove|none]
                         [--images remove|blank|unless-invisible|none]
                         [--line-art covered|touched|none] [--no-marks]
                         [--leave LIST] [--flatten [--dpi D] [--fonts PATH]
                         [--metric-matching on|off]]
tpdf redact   <file.pdf> --out FILE --invisible-text [--page N | --pages LIST]
                         [--area X0,Y0,X1,Y1]... [--areas FILE]
                         [--search TEXT]... [--leave LIST]
tpdf redact   <file.pdf> --out FILE --mark [--area X0,Y0,X1,Y1]... [--areas FILE]
                         [--search TEXT]... [--page N | --pages LIST]
                         [--fill RRGGBB] [--overlay TEXT | --code CODE...]
                         [--repeat]
tpdf redact   <file.pdf> --out FILE --apply [--page N | --pages LIST]
                         [--text remove|none]
                         [--images remove|blank|unless-invisible|none]
                         [--line-art covered|touched|none] [--leave LIST]
                         [--flatten [--dpi D] [--fonts PATH]
                         [--metric-matching on|off]]
",
        )],
        run: Run::Writes(redact::redact),
    },
    Verb {
        name: "annots import",
        row: "AN-08",
        usage: &[(
            Part::Writing,
            "\
tpdf annots import <file.pdf> <data.fdf> --out FILE [--page-map LIST]
                         [--replace] [--data-password PASSWORD]
",
        )],
        run: Run::Writes(annots::import),
    },
    Verb {
        name: "annots remove",
        row: "AN-06",
        usage: &[(
            Part::Writing,
            "\
tpdf annots remove <file.pdf> --out FILE [--page N | --pages LIST]
                         [--number LIST] [--subtype LIST] [--all]
",
        )],
        run: Run::Writes(annots::remove),
    },
    Verb {
        name: "annots flatten",
        row: "AN-13",
        usage: &[(
            Part::Writing,
            "\
tpdf annots flatten <file.pdf> --out FILE [--page N | --pages LIST]
                         [--usage USAGE] [--covering]
",
        )],
        run: Run::Writes(flatten::annotations),
    },
    Verb {
        name: "forms detect",
        row: "AN-25",
        usage: &[
            (
                Part::Reading,
                "\
tpdf forms detect <flat.pdf>... [--page N | --pages LIST] [--password P]
",
            ),
            (
                Part::Writing,
                "\
tpdf forms detect <flat.pdf> --out FILE [--page N | --pages LIST]
",
            ),
        ],
        run: Run::All(forms::detect),
    },
    Verb {
        name: "forms export",
        row: "AN-22",
        usage: &[(
            Part::Reading,
            "\
tpdf forms export <copy.pdf>... [--json] [--password P]
",
        )],
        run: Run::All(forms::export),
    },
    Verb {
        name: "forms fill",
        row: "AN-21",
        usage: &[(
            Part::Writing,
            "\
tpdf forms fill <form.pdf> --out FILE --field NAME=VALUE... [--calculate]
tpdf forms fill <form.pdf> --out FILE|DIR --data FILE [--calculate]
                         [--data-password PASSWORD] [--pages-from DIR]
                         [--join [--renaming numbered|named]
                                 [--outline joined|per-document]]
",
        )],
        run: Run::Writes(forms::fill),
    },
    Verb {
        name: "forms reset",
        row: "AN-21",
        usage: &[(
            Part::Writing,
            "\
tpdf forms reset <file.pdf> --out FILE [--field NAME... [--exclude]]
                         [--calculate]
",
        )],
        run: Run::Writes(forms::reset),
    },
    Verb {
        name: "forms flatten",
        row: "AN-13",
        usage: &[(
            Part::Writing,
            "\
tpdf forms flatten <file.pdf> --out FILE [--page N | --pages LIST]
                         [--usage USAGE] [--covering]
",
        )],
        run: Run::Writes(flatten::forms),
    },
    Verb {
        name: "bake",
        row: "AN-13",
        usage: &[(
            Part::Writing,
            "\
tpdf bake     <file.pdf> --out FILE [--page N | --pages LIST]
                         [--usage USAGE] [--covering]
",
        )],
        run: Run::Writes(flatten::bake),
    },
    Verb {
        name: "attachments add",
        row: "ED-39",
        usage: &[(
            Part::Writing,
            "\
tpdf attachments add <file.pdf> --attach FILE --out FILE [--name NAME]
                         [--mime TYPE] [--description TEXT] [--replace]
",
        )],
        run: Run::Writes(attachments::add),
    },
    Verb {
        name: "attachments remove",
        row: "ED-39",
        usage: &[(
            Part::Writing,
            "\
tpdf attachments remove <file.pdf> --out FILE [--name NAME] [--all]
",
        )],
        run: Run::Writes(attachments::remove),
    },
    Verb {
        name: "attachments extract",
        row: "ED-39",
        usage: &[(
            Part::Reading,
            "\
tpdf attachments extract <file.pdf> --out DIR [--folders]
                        [--name NAME | --page N | --pages LIST]
                        [--number LIST] [--password P]
",
        )],
        run: Run::Writes(attachments::extract),
    },
    Verb {
        name: "layers add",
        row: "ED-40",
        usage: &[(
            Part::Writing,
            "\
tpdf layers add <file.pdf> --name NAME --out FILE
                         [--hidden | --when always|view|print]
                         [--page N | --pages LIST] [--number LIST]
                         [--subtype LIST]
",
        )],
        run: Run::Writes(layers::add),
    },
    Verb {
        name: "layers set",
        row: "ED-40",
        usage: &[(
            Part::Writing,
            "\
tpdf layers set <file.pdf> --out FILE [--show LAYERS]... [--hide LAYERS]...
                         [--configuration N]
",
        )],
        run: Run::Writes(layers::set),
    },
    Verb {
        name: "layers choose",
        row: "ED-40",
        usage: &[(
            Part::Writing,
            "\
tpdf layers choose <file.pdf> --configuration N --out FILE
",
        )],
        run: Run::Writes(layers::choose),
    },
    Verb {
        name: "bookmarks set",
        row: "ED-17",
        usage: &[(
            Part::Writing,
            "\
tpdf bookmarks set <file.pdf> --out FILE
                         --bookmarks FILE | --headings [--levels N] | --remove
",
        )],
        run: Run::Writes(settings::set_bookmarks),
    },
    Verb {
        name: "labels set",
        row: "ED-17",
        usage: &[(
            Part::Writing,
            "\
tpdf labels set <file.pdf> --out FILE --label PAGE=LABEL... | --remove
",
        )],
        run: Run::Writes(settings::set_labels),
    },
    Verb {
        name: "metadata set",
        row: "ED-17",
        usage: &[(
            Part::Writing,
            "\
tpdf metadata set <file.pdf> --out FILE [--title TEXT] [--author TEXT]
                         [--subject TEXT] [--keywords TEXT] [--creator TEXT]
                         [--producer TEXT] [--created DATE] [--modified DATE]
                         [--trapped true|false|unknown] [--language TAG]
                         [--page-mode MODE] [--page-layout LAYOUT]
                         [--marked true|false] [--user-properties true|false]
                         [--suspects true|false] [--xmp FILE] [--clear LIST]
",
        )],
        run: Run::Writes(settings::set_metadata),
    },
    Verb {
        name: "barcode",
        row: "ED-49",
        usage: &[(
            Part::Making,
            "\
tpdf barcode <symbology> <data>... --out FILE [--scale S] [--text SIZE]
  intelligent-mail TRACKING [ROUTING]
  australia-post   SORTING-CODE [--digits D | --characters C | --bars B]
                                [--format 11|59|62]
  japan-post       POSTCODE [ADDRESS-NUMBER]
",
        )],
        run: Run::Words(barcode::run),
    },
];

/// What the flags mean, by the verbs that take them.
const OPTIONS: &str = "\
options:
  --page N     one page, 1-based; the default is every page
  --pages LIST pages and ranges, 1-based: `1-3,5`, acted on in that order.
               `last` is the last page, and a number before it counts from the
               end: `2last` is the page before it, `3last-last` the last three.
               `odd` and `even` are every other page, or every other one of a
               range, `odd 3-9`. What stands after a `not` is left out of all
               that the list names, `1-9,not 4`, or of every page where it
               names none, `not last`
  --object N   one object, by number; the default is a summary of all
  --stream     with --object, write that object's stream data to stdout
  --diff M,N   with revisions, what changed from revision M to revision N; or
               N alone, from the one before it
  --extract N  with revisions, write the file as revision N left it to --out
  --roll-back N
               with revisions, write the file with every revision after N
               undone to --out
  --text       with compare, the words of the two in reading order: those
               inserted, deleted, replaced, moved, and set in another font,
               size or colour, each with the pages it is on
  --visual     with compare, how the pages of the two look: drawn and laid on
               each other, the regions that differ, each with its rectangle in
               points. The pages are paired in their order, those that look
               alike together, and one that only one of the two has is said to
               be inserted or deleted. --dpi is what they are drawn at (default
               144), and into --out DIR goes a PNG of each page that differs:
               the new page in grey, and on it what only the old one has in
               red, what only the new one has in green, and what is not the
               same on the two in orange. Text in a face that a file does not
               carry is seen where --fonts has one for it, as by render; what
               is not drawn is told at the end of the report
  --threshold N
               with compare --visual, how far a pixel's red, green or blue may
               be off, of 255, and be the same (default 8)
  --gap G      with compare --visual, how far apart in points two pixels that
               differ may be and be one region (default 4)
  --align A    with compare --visual, how much further on in points all of a
               page may be and be the same (default 0)
  --ignore [PAGE:]X0,Y0,X1,Y1
               with compare --visual, a rectangle that is not compared, on that
               page of the old file or on every page, corners in points of the
               page's default user space
  --objects    with compare --visual, what the pages draw compared too: the
               paths, images and runs of text that were added, removed, moved
               or altered, each with a frame round it in the PNG
  --revision N with compare and one file, revision N of it as the old one and
               the file as the new one
  --mark old|new
               with compare, write that one of the two to --out with the
               changes marked on its pages, rather than print the report
  --raw        with --stream, before the filters rather than after; with
               --layout, each line's text in the content stream's order
  --dpi D      resolution for render and for redact --flatten (default 150)
  --jobs N     render N pages at once (default 1)
  --overprint  with render, each page drawn with overprint simulated: on its
               plates, cyan, magenta, yellow, black and each spot colorant it
               names, and their composite written as the PNG
  --out DIR    where render writes its pages
  --files      with images --out, each image written as a file a reader
               opens, as the engine hands it back: a JPEG, a JPEG 2000 file,
               a fax in a TIFF, a JBIG2 file, or a PNG of its samples
  --format png|pbm|pgm|ppm|pam|pkm
               with render, the file each page is written as (default png):
               PNG; PBM, the page rendered to one bit; PGM, rendered in grey;
               PPM and PAM, rendered as for PNG; or PKM, the portable inkmap,
               rendered as ink with each of its four planes halftoned to one
               bit
  --format csv|json|md|html
               with text --tables, the tables written out in that form, each
               under a line that names its page and its place on it (JSON has
               both as keys), and a table a page break cuts joined into one
               over the pages listed one after another
  --screening dither|diffusion|halftones
               with --format pbm or pkm, how a pixel is halftoned: the 16 x 16
               dispersed-dot screen (the default), Floyd-Steinberg error
               diffusion, or the document's own halftones, which a PKM's ink
               planes screen as the default screen
  --fonts PATH a face, or a directory of faces, for documents that embed none
  --fonts bundled
               the faces this build carries; refused unless it carries any
  --fonts system
               the faces this machine has installed, searched at the first
               face a document asks for; a bundled build's faces after them
  --metric-matching on|off
               a face drawn for a font the document does not embed: on, the
               default, each glyph fitted to the width the document gives it
               and the face sheared, scaled and emboldened to the font's
               descriptor; off, the glyphs as the face draws them
  --boxes      with trace, the calls that paint or clip alone, each with the
               box it paints in or leaves to paint in, without what it was
               handed
  --glyphs     with trace, for each glyph its place in its font's program and
               the outline it is drawn by
  --password P the password to open an encrypted file with
  --stages     with probe, each page's render taken apart into announced,
               timed stages: lookup, fonts, images, record, draw, annotations
  --stage-limit S
               with --stages, cancel draw and annotations after S seconds
  --quiet      only report failures
  --strict     with check, also validate against ISO 32000 strictly
  --pdfa       with check, also validate against ISO 19005 (PDF/A)
  --pdfua      with check, also validate against ISO 14289 (PDF/UA), and
               print the clauses it abstains on
  --pdfx       with check, also validate against ISO 15930 (PDF/X): the 2003
               levels only, and the clauses it did not read
  --json       with text, the structured text as JSON: pages, blocks, lines,
               spans with their font and size, and characters with their boxes;
               with compare, the report as JSON, each change with its quads;
               with bookmarks get, the outline as JSON; with forms list and forms
               export, the fields or the table of the copies as JSON
  --headings   with bookmarks, not the outline the file has but the one its
               headings make: those its tags state, or on pages without any the
               ones inferred from how large and bold their text is, which is said
  --levels N   with --headings, how many levels of them there are (default 6)
  --xml        with text, the same model as XML; with forms list, the fields as
               XML
  --csv        with forms list, the fields as comma-separated values, a record
               for each
  --html       the same model as an HTML page that shows each line where the
               page puts it
  --order stream|stated|inferred
               with text, the order the text is read in: the content
               stream's (the default); the structure tree's, refused for a
               document that carries none; or one inferred from the page's
               geometry (columns, running heads and feet, page numbers,
               footnotes, ruled tables), which is the tree's wherever the
               document carries one. Standard error says which each page
               got, and what an inference had to tolerate
  --tables     with text, each page's tables instead of its text: the ones its
               structure tree states, or else ones inferred from what the page
               draws, labelled as such; a line for each table, then one for
               each cell, and beneath a cell's the tables inside it
  --regions    with text, each page's regions instead of its text, inferred
               from its geometry: a line for each band, column, spanning
               block, running head or foot, page number, footnote area, table,
               unplaced block and image, indented by its depth, with its role,
               its rectangle and its band and column, and under it each block
               it holds. Standard error says the regions are inferred, and
               which pages the inference declined
  --math mathml|latex
               with text, each page's formulas instead of its text: the ones
               its structure tree states, and the others inferred from what
               the page draws, labelled as such; a line for each formula, with
               its rectangle, then the formula as Presentation MathML or as
               LaTeX, on a line of its own
  --layout     with text, each page laid out as a grid of fixed-width cells,
               so its columns and tables line up again in a monospace face,
               each page followed by a form feed
  --pitch P    with --layout, a column's width in points (default: the
               page's median advance)
  --leading L  with --layout, a row's height in points (default: the page's
               median baseline step)
  --eol lf|crlf|cr
               with --layout, what ends each row (default lf)
  --no-page-break
               with --layout, nothing between one page and the next
  --encoding LABEL
               with --layout, the encoding the text is written in, by an
               Encoding Standard label: utf-8 (the default), utf-16le or
               utf-16be after a byte-order mark, a single-byte encoding such
               as windows-1252 or koi8-r, or a multi-byte one such as gb18030,
               big5, shift_jis or euc-kr, a character it lacks written as the
               replacement the UCD's decompositions and CLDR's Latin-ASCII
               transform give it where the encoding holds one, and otherwise
               as `?`, each counted on standard error
  --no-diagonal
               with --layout, lines leaning five degrees or more from both
               of the page's axes, a watermark set across it, left out
  --region X0,Y0,X1,Y1
               with --layout, only the characters whose boxes' centres stand
               in the rectangle, corners in points of the page's default user
               space, laid out from the rectangle's own first row and column
  --case-sensitive
               with grep, match case exactly
  --whole-word with grep, a hit begins and ends on a word boundary
  --ignore-diacritics
               with grep, accents and other diacritics are not significant
  --keep-lines with grep, no hit crosses a line's end
  --keep-paragraphs
               with grep, no hit crosses a block's end, and so a page's
  --keep-hyphens
               with grep, a word hyphenated at a line's end stays two words
  --sources LIST
               with grep, what is searched: pages, annotations, fields,
               outline, attachments (their names and descriptions) and
               attached (the PDFs attached), comma-separated, or all (the
               default)

writing options:
  --out FILE   the file a writing command writes; for split, a directory
  --font-policy subset|keep
               what happens to embedded font programs on the way out: cut to
               the glyphs the document still draws (the default), or kept
  --images keep|flate|jpeg
               how images of more than one bit are coded on the way out; with
               none of --images, --bilevel and --max-ppi every image is
               written as the file stored it (the default)
  --jpeg-preset annex-k-quartered|annex-k-halved|annex-k|annex-k-doubled
               with --images jpeg, the quantisation tables by name: ITU-T T.81
               Annex K's under the scaling the name says, finest first
  --jpeg-tables FILE
               with --images jpeg, the quantisation tables themselves: 128
               bytes, the luminance table then the chrominance one, natural
               order
  --jpeg-subsampled
               with --images jpeg, 4:2:0 chrominance rather than 4:4:4
  --jpeg-progressive
               with --images jpeg, the progressive process: the same samples,
               coarse to fine
  --jpeg-optimised
               with --images jpeg, Huffman tables made for each image: the same
               samples in fewer bytes
  --bilevel keep|flate|g4|jbig2|jbig2-symbols
               how one-bit images are coded on the way out; the last codes a
               shape an image repeats once and names where it stands, and an
               image that makes no smaller as `jbig2` does
  --max-ppi N  no placement of an image finer than N pixels an inch
  --resample box|average|bicubic
               with --max-ppi, what a new sample is made of: the mean of a
               block of whole samples (the default), the mean of the area it
               covers, or the samples about it by a bicubic kernel
  --threshold-ppi N
               with --max-ppi, only images finer than N pixels an inch
  --renaming numbered|named
               with merge, --insert and --join, what a name is called that an
               earlier file has for something else: itself with a number after
               it (the default), or with the name of its file before it
  --outline joined|per-document
               with merge, --insert and --join, the files' outlines as one, in
               the order of the pages (the default), or each under an item of
               its own, called what its file is
  --page-size W,H
               with convert, how large in points the pages are that a file
               which states no size, a book, an HTML page or Markdown, is laid
               out on (default 432,648)
  --font-size S
               with convert, the size in points of such a file's text where it
               says none (default 12)
  --insert FILE
               with convert, a file of any format whose pages are put in too
  --before N   with --insert, the page they go before, 1-based; the default is
               after the last
  --by DEGREES with rotate, a multiple of 90, clockwise, on top of the turn
               each page already has
  --by count|outline|size|blank
               with split, where one piece ends and the next begins: after every
               --each N pages; where the items at the top of the outline go, each
               file named by the title of its item; where one more page would make
               the file larger than --limit SIZE; or at the blank pages, which are
               in no piece
  --each N, --limit SIZE
               with split --by count, how many pages a piece has, and with --by
               size, how large its file may be: a number of bytes, or one with KB,
               MB or GB, or with KiB, MiB or GiB, behind it
  --backs reversed|forward
               with collate, the order the backs were scanned in: that of the
               last sheet first, as they come of a stack that is turned over
               and fed again (the default), or that of the first sheet first
  --owner-password O
               with encrypt, the password that lifts every restriction
               (default none: the user password is the owner's too, so it
               opens the file with every permission)
  --user-password U
               with encrypt, the password a reader needs to open the file
               (default empty: anyone opens it, and the permissions ask; with
               neither password, anyone opens it with every permission)
  --permissions P
               with encrypt, /P as ISO 32000 Table 22 stores it (default -1,
               everything permitted)
  --entropy FILE
               with encrypt, where the 48 random bytes come from (default the
               system's /dev/urandom, where there is one)
  --attach FILE, --name NAME, --mime TYPE, --description TEXT
               with attach and attachments add, the file, the name it is filed
               under (default its own), its MIME type and its description; the
               other attachments commands' --name is the file they are of, and
               that of layers add what the layer is called
  --replace    with attachments add, the file takes the place of the one of
               its name, whose type and description it has where no flag gives
               it others; with annots import, an annotation takes the place of
               the one that is the same on its page, which else stays
  --folders    with attachments extract, each file of a portfolio in a
               directory for every folder that it is in
  --stamp FILE, --stamp-page N, --under
               with stamp, watermark and overlay, the document whose pages are
               drawn, with the first two which page (default 1), and beneath
               what a page draws rather than over it
  --stamp-pages LIST
               with overlay, which pages of that document are laid, one on each
               of the pages of the file, as the two lists have them, until
               either ends (default every page)
  --repeat LIST
               with overlay, the ones that are laid on what is left of the file
               then, one after another and from the first of them again
  --javascript, --actions, --embedded-files, --metadata
               with sanitise, what to take out, at least one of them
  --all        with sanitise, all four; with annots remove, every annotation;
               with attachments remove, every file of the document's own
  --number LIST, --subtype LIST
               with annots, only the annotations of those numbers on their
               page, as `annots list` counts them, `1-3,5`; and only those of
               those subtypes, spelled as it prints them, `Highlight,Text`;
               with attachments and media, --number is whose files they
               are of; with layers add, the annotations that are put in the
               layer, which are none where no flag names any
  --since N    with annots export, only the annotations that are new since
               revision N of the file, as `revisions` counts them, or that are
               not what they were in it. Those that are gone are printed
  --page-map LIST
               with annots import, which pages of the file those of the data
               are, for a file that has them in another order or not all of
               them: `3:1`, page 3 of the data is page 1 of the file; `5-7:2`,
               pages 5 to 7 are 2 to 4; `9-last:5`, page 9 is 5, and so on to
               the last. What is on any other page of the data is left out
  --usage all|print|screen
               with annots flatten, forms flatten and bake, the annotations
               that are seen on a screen or in a print (the default), only
               those that a print has, or only those that a screen shows
  --covering   with the same, the ones that lie over an annotation that stays
               too, which then lies over them
  --field NAME=VALUE
               with forms fill, what a field is given, once for each: a text; what
               an option reads or is exported as; the state of a button, or `true`
               or `false` for a check box. A list box is given each of several
               with a --field of its own
  --field NAME with forms reset, a field, once for each, and by the name of a
               group all that are in it (default every one)
  --data FILE  with forms fill, what the fields are given: a .csv file, whose first
               line names them and each later one is a copy; a .json file, a list
               of objects, one for each copy, or the object of one; or an .fdf or
               .xfdf file, which has one copy's. An .fdf file may say what the
               fields are, look like and do too, and have annotations, pages and
               scripts for the document: fill in none that you do not know the
               source of
  --data-password PASSWORD
               with that and with annots import, what opens an .fdf file that is
               encrypted; --password is the document's
  --pages-from DIR
               with --data, the directory of the files that an .fdf file has pages
               of for the form: it names them, and what is on those pages gets into
               the form
  --join       with forms fill and a .csv or .json file, one document of all the
               copies rather than a file for each. A field of any but the first
               has another name there, as --renaming says
  --calculate  with forms fill and forms reset, what the form works out worked out
               then
  --header-left, --header-center, --header-right TEXT,
  --footer-left, --footer-center, --footer-right TEXT
               with header-footer and bates, what stands at the top and at the
               foot of the pages. What differs from page to page is a token:
               {page}, {last}, {pages}, {label}, {date}, {file}, {file:stem},
               with bates {bates}, the page's number, which is alone at the
               right of the foot where none of these is given, and {{
               and }} for a brace. A number may have a format after a colon,
               {page:i}, {page:I}, {page:a}, {page:A} or {page:000}, and a
               date too, {date:D.M.YYYY hh:mm}; {file} is the name of the file
               that is written
  --font FILE  the face the text is set in, a TrueType or OpenType file; given
               again, the face for what the ones before it have no glyph for
  --font bundled
               the sans serif face this build carries; refused unless it
               carries any
  --size N     how large the text is, in points
  --color RRGGBB
               its colour (default black)
  --margins M  how much of the page is left free around it, in points: one
               number, or four, LEFT,BOTTOM,RIGHT,TOP (default 36)
  --date DATE  what {date} stands for, and when a watermark was put there,
               YYYY-MM-DD, or with a time after a T, hh:mm:ss (default the
               time it is, in UTC)
  --start N    the number of the first page (default its place in the file)
  --prefix TEXT, --suffix TEXT
               with bates, what stands before the digits and after them
  --digits N   with bates, how many digits a number has at the least
               (default 6)
  --from N     with bates, the number of the first page (default 1). The
               numbers run on through the files in the order they are given,
               each of which is written to DIR under its own name
  --text TEXT  with watermark, what it says, set in --font and --size
  --scale X, --fit X, --cover
               with watermark and overlay, how large what is laid is: X times as
               large as by itself (a watermark's default, 1), as large as fits
               in that part of the page (an overlay's, 1), or as large as covers
               the page
  --rotate DEGREES
               with watermark, how far it is turned about its middle, against
               the clock
  --at X,Y     with watermark and overlay, where on the page it stands, in
               parts of the page's width and height: 0,0 is at its lower left
               corner, 1,1 at its upper right one, 0.5,0.5 in its middle (the
               default)
  --offset X,Y with watermark and overlay, how far it is moved from there, in
               points
  --opacity X  with watermark, how much of it is seen, from 0 to 1 (default 1)
  --over, --annotation
               with watermark and overlay, over the page's content (the default),
               or, with watermark, as an annotation of the page, which is over it
               too
  --layer NAME with watermark and overlay, the layer it is in, which a reader can
               hide; an empty name is no layer
  --when always|view|print
               with watermark and layers add, when it is seen: always (the
               default), on a screen alone, or on paper alone
  --hidden     with layers add, the layer is not shown until somebody who
               reads the file turns it on
  --show LAYERS, --hide LAYERS
               with layers set, the layers that are shown and those that are
               not, by their numbers, `1-3,5`, as `layers list` counts them, or
               by a name, which is every layer that is called so; each flag may
               be given again
  --configuration N
               with layers, one of the ways to show the layers that a file has
               beside the one it opens in, by its number, as `layers list`
               counts them: the one that is listed or changed in the place of
               the one it opens in, and with layers choose the one that it is
               to open in
  --odd, --even
               the pages at odd or at even places alone
  --update     with header-footer and watermark, change what that command has
               put on the file in what is given, and in nothing else; with
               pages given, what is on none but those
  --remove     with header-footer, bates and watermark, take off what that
               command has put on the file; with pages given, what is on none
               but those; with bookmarks set and labels set, the file's outline
               and the labels of its pages
  --bookmarks FILE
               with bookmarks set, the outline as bookmarks get prints one, as
               text or as JSON. In the text an entry is a line, as far in as it
               is under another; after its title and a tab each stand where it
               goes, `page N`, with a view such as `XYZ 72 640 null` after it, or
               `name NAME` or `uri URI`; `color R G B`, `italic` and `bold`; and
               `open`, where what is under it is shown
  --label PAGE=LABEL
               with labels set, what the pages from PAGE on are called, given once
               for each range of them: a text, and at its end the page's number
               as {1}, {i}, {I}, {a} or {A}, which counts from 1, or from N in
               {i:N}. `--label 1={i} --label 9={1} --label 80=A-{1}` is i, ii, iii,
               then 1, 2, 3, then A-1, A-2; {{ and }} are a brace
  --title, --author, --subject, --keywords, --creator, --producer TEXT,
  --created DATE, --modified DATE, --trapped true|false|unknown
               with metadata set, the entries of the file's information
               dictionary: a date is YYYY-MM-DD, or with a time after a T,
               hh:mm:ss, and that with its zone, Z or +hh:mm
  --language TAG
               with metadata set, the language the file is in, `en` or `pt-BR`; an
               empty one says that it is not known
  --page-mode MODE, --page-layout LAYOUT
               with metadata set, how the file opens: UseNone, UseOutlines,
               UseThumbs, FullScreen, UseOC or UseAttachments; and SinglePage,
               OneColumn, TwoColumnLeft, TwoColumnRight, TwoPageLeft or
               TwoPageRight
  --marked, --user-properties, --suspects true|false
               with metadata set, what the file says of its tags: that it is a
               tagged PDF, that they have properties of the user's own, and that
               some may be wrong. It gives the file no tags
  --xmp FILE   with metadata set, the packet of XMP the file has, as it is; with
               metadata get, --xmp alone prints the one there is
  --clear LIST with metadata set, what is taken out, by the names of the flags,
               `title,author,xmp`
  --structure  with repair, the structure tree mended too: elements that say
               they are in another than they are in, are in two or in themselves,
               kids that are not there, cells that go past the rows and columns
               of their table, rows that end before it does, and attributes of a
               table that are none
  --normalise, --balance, --colours, --isolate
               with clean, only what is named of the four it does by default:
               every operator on a line of its own in its shortest form; every
               `q` given its `Q`; the colours nothing is painted in taken out;
               and what a page's content leaves set or open closed at its end
  --decompress
               with linearize and clean, the filters each stream came with undone,
               so that its data can be read in the file; with --compress, each
               stream compressed anew, where that is shorter than what it came
               with. A stream that will not decode is written as it came, and named
               with the reason
  --compress   with the same, every stream compressed that has no filter
  --coding flate|brotli
               with --compress, what in: Flate (the default), which every reader
               decodes, or Brotli, which is smaller and which few do yet: a reader
               without it shows nothing of such a stream
  --effort fast|ratio|dense
               with --compress, how hard it looks for what makes a stream smaller
               (default ratio); dense takes many times as long
  --streams LIST
               with --compress and --decompress, only the streams that are fonts,
               images or others, `fonts,images`
  --syntax plain|pretty|compact|line
               with linearize and clean, how the objects are spelled: as every
               command spells them (the default), a line for each entry, with no
               more white space than it takes to read them, or a line for each
               object, whatever is in it, to search or compare a file by
  --original-numbers
               with the same, after each object the number and the generation that
               it had in the file it came from, as a comment
  --ascii      with the same, the file as text: what is not text in its streams and
               its strings in hexadecimal digits, two for a byte
  --no-newline-before-endstream
               with the same, no end of line between the data of a stream and the
               word that ends it, which there should be and a reader does not need
  --keep-metadata
               with the same, the document's XMP and its information dictionary as
               the file has them, byte for byte
  --identifier revised|kept|regenerated|static
               with the same, the two strings a file is known by: the first kept and
               the second made anew of what the file says (the default), both kept,
               both made anew, or both the one string that every file has so, which
               is for tests alone
  --object-streams
               with clean, every object that is no stream packed into streams of
               objects, which with --compress makes a file of many of them smaller
  --keep-object-streams
               with clean, the objects that came in a stream of objects in it again,
               and the others each by itself, or with --object-streams packed too;
               with neither flag a file has no such stream
  --to gray|rgb|cmyk
               with recolour, the device space every colour is stated in
  --remove-output-intents
               with recolour, what the document and its pages say of the device
               their colours were made for taken out
  --area X0,Y0,X1,Y1|media|crop|bleed|trim|art
               with trim, the part of each page that is kept: a rectangle, two
               of its corners in points of the page's default user space, or one
               of the page's boxes
  --exclude    with trim --area, that part taken out rather than kept; with
               forms reset, every field but those that --field names
  --auto       with trim, the crop box of each page set to what the page draws,
               and nothing taken out
  --margin M|LEFT,BOTTOM,RIGHT,TOP
               with trim and a box of the page or --auto, how many points around
               it each side is, or inside it where that is negative (default 0)
  --preset screen|ebook|print|prepress
               with optimise, what the file is made ready for: images left at 96,
               150 or 300 samples an inch and font programs cut, or both as they
               are for a press
  --within P   with optimise, the coordinates in content rounded too, each to
               within P points of where it was on the page (default: none is)
  --drop-standard-14
               with optimise, the programs of fonts that every reader has taken
               out, where the standard font has the glyphs and the widths drawn

redact options:
  --area X0,Y0,X1,Y1
               a rectangle, two of its corners in points of a page's default user
               space, on each page that --page or --pages names, or on every page;
               given once for each
  --areas FILE more of them, one on a line: the pages it is on, as --pages has them,
               and then the rectangle, `2,5-7 72,500,300,520`; one alone is on the
               pages those of --area are on. What follows a # is a comment
  --search TEXT
               each place that says TEXT, in the text of those pages or in what an
               annotation on them draws, as grep finds it by the same flags
               (--whole-word and the others); given once for each
  --text remove|none
               what becomes of the text under them: every glyph goes that one of
               them covers any of (default), or none does, and the words are still
               there to be searched for and copied, under the marks
  --images remove|blank|unless-invisible|none
               what becomes of the images: one that a rectangle touches goes whole
               (default); or its samples under them are blanked, and it is written
               without loss; or it goes whole where what is under them can be seen,
               and stays where a clip hides that; or none does
  --line-art covered|touched|none
               what becomes of the paths: those go that the rectangles cover as far
               as they are seen (default), those that one of them touches, or none
  --no-marks   no black rectangle is drawn over each
  --invisible-text
               the text that is drawn invisibly goes and nothing else, as the words
               behind the picture of a scanned page are: under the rectangles, or of
               the whole of each page where there is none. No mark is drawn
  --leave LIST what the document says elsewhere of what went goes with it, but in the
               places that this names, with commas between: `structure` (what the
               content is said to be for whoever does not see it), `private-data`
               (what other programs keep of a page, and its thumbnail), `annotations`
               (those under the rectangles, and links), `annotation-text` (what a
               note says), `field-values`, `outline` (its titles), `destinations`
               (their names), `attachments`, `metadata` and `other-text` (scripts,
               addresses, the names of pages and of layers), or `all`
  --mark       puts a mark over each place and takes nothing out, so that someone can
               look it over, change it or take it off again before --apply
  --fill RRGGBB
               with --mark, the colour that is there once the mark is applied, two
               hexadecimal digits each for red, green and blue. Without it the page
               is left bare there
  --overlay TEXT
               with --mark, the words that stand there then
  --code CODE  with --mark, the code of the reason for it, `(b)(6)` say, in the
               place of those words; given once for each
  --repeat     with --mark, the words over and over, for as long as there is room
  --apply      does what the marks of the pages ask for, whoever put them there, and
               takes the marks off
  --flatten    makes each page that is redacted one image of what it looks like, with
               no text, no path and no link of it left in the file: at --dpi D pixels
               an inch (default 150), in the faces of --fonts and --metric-matching

impose options:
  --n-up N     that many pages on each side of the paper, as large as fits: as
               many side by side as one above the other, or as nearly as many as
               N divides into
  --grid CxR   C columns of R pages each, as large as they are, on paper as large
               as they make it unless --paper says another
  --booklet    two pages on each side, in the order they are read in once the
               sheets are printed on both sides, laid one on the other and folded
               down the middle. Without --paper a sheet is as large as two pages
  --tiles CxR  each page cut into C columns of R pieces, a page for each
  --poster SIZE
               each page on several sheets, SIZE as large when they are put
               together: a number, so many times as large; a size of paper, as
               large as fits on that; or CxR, as large as fits on that many sheets
  --paper SIZE the paper: a name, `A4` or `letter`, or `WIDTHxHEIGHT` with its unit,
               `210x297mm`, `8.5x11in` or `595x842pt`
  --turn auto|never
               whether the paper is turned, and with --n-up and --grid the columns
               made the rows, where that leaves the pages more room or takes fewer
               sheets (default auto, with --grid never)
  --margins M  how much of a sheet stays blank at its sides, in points: one number,
               or four, LEFT,BOTTOM,RIGHT,TOP (default none, with --poster ten
               millimetres)
  --gap X,Y    how much stays blank between two columns and between two rows, in
               points; one number is both, and with --booklet that between the two
               pages of a side
  --columns-first
               the places come one after another down a column and then down the one
               beside it, and not along a row and then along the one under it
  --right-to-left
               the first column is the one at the right; with --booklet, one that
               opens the other way
  --border W   a line around each page, so wide, in points (default none)
  --scale X, --fit X, --cover
               how large a page is in its place, as with watermark: with --grid as
               large as it is (the default there), and else as large as fits. What
               is beyond its place is cut off
  --at X,Y     where in its place a page stands, or a poster on its sheets, as with
               watermark
  --overlap W  how wide a strip of a poster two neighbouring sheets both show, in
               points (default ten millimetres)
  --no-marks   no crop marks and no registration marks in a poster's margins

barcode options:
  --scale S    what the bars' own dimensions are multiplied by (default 1, the
               size their post prints); the clear space keeps its length
  --text SIZE  the human-readable text beside the symbol, in Helvetica at SIZE
               points, for a symbology that prints one (default none)
  --digits D, --characters C, --bars B
               with australia-post, the customer information: digits by the N
               encoding table, characters by the C encoding table, or bars of
               the customer's own, a letter each: F for a full bar, A for an
               ascender, D for a descender and T for a tracker
  --format 11|59|62
               with australia-post, the format control code (default the
               shortest format that holds the customer information)
  --           what follows is data, whatever it starts with
";

/// A part of what the help says after the flags.
struct Note {
    /// The verbs it is about, which `tpdf help <command>` prints it for; none where it
    /// is about every verb, or every one that writes.
    of: &'static [&'static str],
    /// Its lines.
    text: &'static str,
}

/// What there is to say of the verbs beyond their usage and their flags, in the
/// help's order.
const NOTES: &[Note] = &[
    Note {
        of: &["help"],
        text: "\
`help` prints all of this, and with the name of a command what is said here of that
one: `help check`, `help forms fill`, or `help forms` for every one of its commands.
",
    },
    Note {
        of: &[],
        text: "\
Passwords are taken on the command line, where another user of the machine
can read a running process's arguments and a shell may keep them in its
history. There is no file, environment or prompt alternative yet.
",
    },
    Note {
        of: &["render"],
        text: "\
`--jobs` is the one flag that is meant to change nothing but the clock. The
pages of one document are independent — each writes its own file — so
`render` walks them on the engine's own pool, `Document::walk_pages` with
`--jobs` threads: each page is rendered and written to its file on a worker,
which writes its page before it takes the next, so at most `--jobs` bitmaps
are in flight, and its lines are handed back in page order and printed after
the walk, so `--jobs 8` and `--jobs 1` write the same bytes to the same files
and to stdout. The default is 1.
",
    },
    Note {
        of: &["check"],
        text: "\
`check` opens each file and reports its warnings, exiting non-zero if any
file failed to open at all. It never renders, so it is the fast pass over a
corpus.
",
    },
    Note {
        of: &["grep"],
        text: "\
`grep` searches each file for the needle, its first argument: the page text
joined across lines, blocks and pages, then the annotations, the form fields'
values, the outline, the attachments' names and descriptions and the PDFs
attached, as `--sources` lets it. Each hit is one line on standard output,
`<file>:<place>: <before>[<hit>]<after>`, the place `page N`, `pages N-M`,
`annotation I on page N (contents)`, `field NAME`, `outline T1 > T2` or
`attachment NAME (description)`, after `attached NAME >` for each attachment
a hit is inside. A file that does not open, or that its password does not
open, is named on standard error, and so is each attachment it did not read.
It exits 0 when it found a hit and read everything, 1 when it found none and
read everything, and 2 when anything could not be read.
",
    },
    Note {
        of: &["annots list", "annots remove"],
        text: "\
`annots list` prints a line for each annotation of the pages asked for: its
number on its page, its subtype, its object, its rectangle, its flags, the
annotation it answers and the pop-up window it has, who made it, what it is
about, the file it attaches and what it says. `annots remove` writes the file
without the ones its flags name -- given none, it is refused rather than read
as every one -- and without what is there only for them: the replies to a
comment, the subordinates of a group's first and each one's pop-up window.
What only they referred to is not written either. A form's widget is its
field's and stays: asked for by its number or its subtype it is refused, and
otherwise left and counted.
",
    },
    Note {
        of: &["annots export", "annots import"],
        text: "\
`annots export` writes the annotations of a file, or those its flags name, as an
FDF file, each with all it has: its look, its window, the file it attaches. `annots
import` puts those of such a file into another copy of the document, each on its
page. One that is there already is not put there a second time: it stays as it is,
or with `--replace` is made the one of the data. An FDF file may have no link, no
widget and no movie: asked for by its number or its subtype such a one is refused,
and otherwise left and counted. With `--since` the data has what became of the
annotations since a revision. That one is gone it cannot say, so this is printed,
with the `annots remove` that takes it out of an older copy; after that `annots
import --replace` makes the rest what they are now. The data of an encrypted file
is not encrypted.
",
    },
    Note {
        of: &["annots flatten", "forms flatten", "bake"],
        text: "\
`annots flatten` writes the file with its annotations made a part of what its
pages draw, so that nobody can move one, hide one or open one any more; `forms
flatten` does so with the widgets of its form, whose fields are then gone, and
`bake` with both. The pages look as they did, on a screen and in a print. What
cannot be made a part of them so stays, and is named with why, by the number
it has in the file that is written: a link, the widget of a signature, an
annotation that nobody sees, one that has no appearance, and one that lies
over an annotation that stays.
",
    },
    Note {
        of: &["layers list", "layers add", "layers set", "layers choose"],
        text: "\
`layers list` prints a line for each layer of a file: its number, its name, its
object, whether it is hidden as the file is opened, whether the file keeps its
readers from turning it, and whether it is unlisted, in no list that a reader is
shown. Then it prints that list as it is nested, and the other configurations of
the file, each a way to show the same layers. `layers add` writes the file with
one more, after the others, and puts the annotations in it that `--page`,
`--pages`, `--number` and `--subtype` name, if one of them is given. `layers set`
writes it with the layers shown and hidden that `--show` and `--hide` name: from
the opening of the file on, or in the configuration that `--configuration` names.
Of a collection of layers of which one at most is shown at a time, showing one
hides the others, which are printed too. `layers choose` writes it to open in
another configuration, whose place the one it opened in takes. What a layer hides
is still in the file.
",
    },
    Note {
        of: &["show"],
        text: "\
`show` prints what stands at a path of a file, a line for each place: its path, the
object that it is where it is one of its own, and its value as a file spells it, a
stream being its dictionary. A path goes from the trailer by the keys of dictionaries
and the positions of arrays, counted from 0: `Root/Pages/Kids/0`. Or it goes from an
object, `12 0 R/Resources`, or from a page, counted from 1: `pages/1/MediaBox`. A `*`
is every key or position there is, so that `pages/*/Resources/Font/*/BaseFont` is the
name of each font of each page. What a step names is followed where it is a reference,
and a character of a key that means something else is written by its code, `#2F` for
a `/`.
",
    },
    Note {
        of: &["check"],
        text: "\
`--strict` adds the validator of ruling 13: the file is read again with the
leniency ladder off and held to the structures a tolerant read never consults
-- the cross-reference sections as the bytes spell them, stream extents
against `endstream`, the trailer against Table 15. Any defect exits non-zero,
because the question `--strict` asks is not whether it opened but whether it
is right.
",
    },
    Note {
        of: &["check"],
        text: "\
What `check` exits with is a contract. 0: every file opened, and nothing that was
asked for was found. 1: a file did not open, or one breaks a clause of what it
claims to be, or was not judged by it to its end (`--pdfa`, `--pdfua`, `--pdfx`).
2: the command line. With `--strict`
the defects of each file are counted by the part of it that they are in, and the
first of these that has one, in any file, is what `check` exits with, unless one did
not open:

   3  cross-reference  where the objects are: `startxref`, the tables, the streams
                       and the chain of them, and each entry against its object
   4  stream-lengths   `/Length`, and the `endstream` it leads to
   5  encryption       what the file says of how it is encrypted
   6  linearization    the parameter dictionary and the hint tables
   7  object-streams   their headers, and the objects in them
   8  page-tree        its nodes, their counts, and the box a page has to have
   9  file-frame       the header, the end of the file, and the trailer
  10  objects          how an object is written, and what it refers to
  11  stream-data      what a stream's filters make of its data
  12  document         the catalog, the outline, the annotations, and what a page
                       draws with
",
    },
    Note {
        of: &["check"],
        text: "\
`--pdfa` asks a different question again: not whether the file is a valid
PDF but whether it is a valid *archival* one. A file can be one and not the
other in both directions, which is why this is a separate flag rather than a
level of `--strict`. Each file prints the flavour it claims, every finding
with its clause, what of it no rule was held to, and which rule groups ran --
the last two because \"no findings\" of a part, or from a partial sweep, is not
\"it conforms\", and this build does not implement all of ISO 19005. A file
claiming no flavour is reported and is not a failure: most PDFs are not PDF/A
and are not pretending to be.
",
    },
    Note {
        of: &["check"],
        text: "\
`--pdfua` asks the accessibility question of ISO 14289 the same way, with
one line more: most of that standard is a judgement about meaning no reader
can make, so each file also prints how many clauses this build abstained on,
staged and undecidable, beside the groups that ran. A file claiming no part
is reported, numbered as part 1 numbers it, and is not a failure.
",
    },
    Note {
        of: &["check"],
        text: "\
`--pdfx` asks the print-exchange question of ISO 15930. Rules run under
PDF/X-1a:2003 and PDF/X-3:2003 only, transcribed from the CGATS application
notes because the standard's own text is not in hand; any other level a file
claims is named and not checked, and the line beside the findings counts the
clauses abstained on, staged and unread. A file claiming no level is reported
and is not a failure.
",
    },
    Note {
        of: &["probe"],
        text: "\
`probe` is the one the corpus runner spawns, one child process per file. It
opens the file, renders every page, rewrites it and validates the rewrite, and
writes a line-oriented record of what happened to stdout, ending in `done`. That last line is the whole point: a
child that panicked, aborted or was killed for hanging leaves a record with no
`done` in it, so the runner can tell a file that failed from a file that never
finished, which a summary line printed at the end could not.
",
    },
    Note {
        of: &["probe"],
        text: "\
Two of its lines are times, in microseconds by its own clock: `time open`,
opening the document and counting its pages, with the read left out; and
`time page N` after each page, that page's render alone. The rewrite, its
validation and the metamorphic renders are outside both; `ms` spans them all.
",
    },
    Note {
        of: &["probe"],
        text: "\
It exits 0 whenever it finished, including for a file that would not open — a
file that fails to open is a result to be counted, not an error in the tool,
and an exit code that conflated them would make every unopenable file look
like a crashed run.
",
    },
    Note {
        of: &["fonts"],
        text: "\
`fonts` lists every font the pages of a document can reach — once each,
whatever number of pages and resource names arrive at it — with its family,
its subset tag, whether the file carries its program, and the names it
answered to. `--out DIR` additionally writes each embedded program to that
directory, which is the only thing here that pays for a font program: the
listing itself reads names and never a stream.
",
    },
    Note {
        of: &["fonts"],
        text: "\
Do not confuse it with the `--fonts` flag above. `fonts` *reads* the faces a
document carries; `--fonts` *supplies* faces to `render`, `probe`,
`outline-text` and `trim` for a document that carries none, which is the
opposite direction.
",
    },
    Note {
        of: &["objects"],
        text: "\
`objects` is the view underneath every other command: what the engine
actually parsed, object by object. It is what a corpus failure gets looked
at with, which is why it prints the cross-reference kind alongside each
object — an object the table says lives in an object stream and an object
found by the repair scanner read the same afterwards, and the difference
is usually the bug.
",
    },
    Note {
        of: &["revisions"],
        text: "\
`revisions` lists the revisions a file holds, numbered from 1, each with the
length it left the file at. An incremental save appends what it changed, so
the file still begins with all it was before. `--diff M,N` lists the objects
added, removed and changed from one to the other, compared by what they say
and not by how they are written, and under a path like `4 0 R/MediaBox/2` what
stood there and what does now. `--extract N` writes the file's own bytes as
revision N left them, and `--roll-back N` the file with every later one
undone, which are the same bytes where they open as a document, and refused
where they do not. Neither makes a new document, as the writing commands do:
a signature over all of that revision is again one over all of the file, and
an encrypted file stays as encrypted as it was.
",
    },
    Note {
        of: &["compare"],
        text: "\
`compare --text` says what changed in the text from one file to the other, or
with `--revision N` from revision N of one file to the file as it is. A change
is a line that says where it is and what, `page 2, now page 3: replaced`, then
the words the old one has after `- ` and those the new one has after `+ `, or
once, indented, where both have the same. Words that only went to another line
or another page have not changed. `--mark` writes one of the two with the
changes on its pages: a highlight over the words that one has, green for
inserted, red for deleted, orange for replaced, blue for moved and violet for
set another way, or a caret where only the other has any, and in each one's
note what the change is. The file is the one it was with the marks appended to
it, so a signature over it covers what it covered and an encrypted one stays
encrypted. `--password` opens whichever of the two is encrypted. It exits 0
when nothing differs, 1 when something does, and 2 when the two were not
compared or the marked file was not written; `--quiet` leaves only that.
",
    },
    Note {
        of: &["images"],
        text: "\
`images` lists every image each page draws — once however often it is drawn,
with how many times — and its geometry, depth, component count, the codec
that produced its samples and the colour space they are in. Where any of its
placements is drawn other than by the page's content — in a tiling pattern's
cell, a soft mask's group or an annotation's appearance — the line names
every placement's path, in order. `--out DIR`
writes each image's samples to `<stem>-pNNNN-NNN.raw` exactly as the engine
decoded them: before any colour conversion, `/Decode` not applied, rows from
the top padded to a byte. A soft mask's samples go beside them as
`-smask.raw`, a stencil mask's as `-mask.raw`, and a JPEG 2000 image's own
opacity channel, named on the listing line with its `/SMaskInData`, as
`-opacity.raw`. The colour space goes with
them: a CIE space's parameters on the listing line, an indexed palette as
`-palette.raw`, and every ICC profile in the space as `.icc` — `-base.icc`
for the space a palette's entries are in, `-alternate.icc` for an alternate.
A separation's tint transform is not written; the engine does not hand it
over. Nothing is converted to a picture format, because that would mean
evaluating the colour space; the listing and those files are what reading
the bytes needs instead.
",
    },
    Note {
        of: &["images"],
        text: "\
`--out DIR --files` writes each image instead as the file the engine hands
back, `<stem>-pNNNN-NNN.<extension>`: a coded image's own bytes as a JPEG
(`.jpg`), a JPEG 2000 file (`.jp2`, `.jpf`, `.j2c`), a fax wrapped in a TIFF
(`.tif`) or a JBIG2 file (`.jb2`), and every other image as a PNG (`.png`) of
its samples at their own depth, its colour still converted nowhere: a space a
PNG cannot hold as it stands has no file. Under each image's line it gives each
placement's resolution, `placement N: X × Y samples per inch`, what the file
does not carry of the image's dictionary, `not carried: <what>`, and an image
the engine hands back no file for, `no file: <why>`.
",
    },
    Note {
        of: &[],
        text: "\
The writing commands each make the editor calls their name says and save
through the library's own save door, so each takes `--font-policy`, and each
subsets the embedded fonts by default as the library does: a program cut down
to the glyphs the document still draws no longer carries the outlines of the
ones it does not. What the pass did is printed with every file written, and a
program it left whole is named with the reason, because that program still
carries every outline it had. The image flags are the library's image policy
on the same door, off unless one is given: a coding per kind of image and a
resolution, each image recoded or named with why it was left as stored. JPEG
codes with the tables `--jpeg-preset` or `--jpeg-tables` names, because the
library takes the caller's and this tool chooses none.
",
    },
    Note {
        of: &[],
        text: "\
Every one of them writes the whole file afresh, never an update appended to
the old bytes: an update keeps the original as its prefix, so the pages a
split left out or the scripts a sanitise removed would still be in the file.
A signature over the original bytes does not cover the new ones.
",
    },
    Note {
        of: &[],
        text: "\
A writing command refuses a flag it would ignore rather than writing the file
without it — `--fonts` but with `outline-text`, `trim` and `redact --flatten`
(faces to draw with; the font policy is `--font-policy`), another command's
flags, or `--password` on an input that is not encrypted — and refuses a page
`--pages` names twice, which `rotate` would turn twice and `stamp` stamp twice.
`split` pieces may overlap; the same piece twice is refused.
",
    },
    Note {
        of: &["create"],
        text: "\
`create` makes a document of the text of its pages: the operators of their
content as they are typed, and in comments that begin with %@ what a page has
beside them. %@page begins one, %@media X0 Y0 X1 Y1 is its media box, %@rotate
DEGREES turns it, and %@font /F /Helvetica, %@font /F (face.ttf), %@cjk /F
/Name /Japan1 6 and %@image /I (photo.jpg) say what a name in it stands for;
docs/features/creation.md has all of it, under Pages from text. A file is
looked for beside the text that names it. The pages of one text follow those of
the one before, and a slip in any is reported by its line, with nothing written.
",
    },
    Note {
        of: &["merge", "convert", "split"],
        text: "\
`merge` appends the pages of each later file to the first one's and joins what
the files have beside their pages: outlines, forms, named destinations,
attachments, scripts, tags, page labels, layers, output intents. A link leads
to the page it led to, a field is filled and drawn as in its own file, and what
two files both hold, a face or a picture, is written once. A name that two
files have for two things is another in the later one, as `--renaming` says,
and is listed; what only one file can say of the whole is the first one's, and
what a later one had of it is named.
`convert` writes a file of any format the engine opens as a PDF: an EPUB, an
XPS document, a comic archive, an SVG, an HTML page, an FB2 book, a picture, a
PDF, and Markdown where the file is named .md or .markdown. Each thing of it
that was not converted is named under its line. `--insert` puts the pages of a
second file, of any of these too, among its own, each drawn as it was and its
links leading where they led, and joins the two as `merge` does.
`split` writes one file per item of `--pages`, or one per page, or with `--by`
one per part of the document. A piece keeps of the outline, the named
destinations, the links, the fields and the structure what is about its own
pages, so that it names no other and none stays in the file.
",
    },
    Note {
        of: &[
            "bookmarks get",
            "bookmarks set",
            "labels get",
            "labels set",
            "metadata get",
            "metadata set",
        ],
        text: "\
`bookmarks`, `labels` and `metadata` are what a file says of the whole of it: `get`
prints it, and `set` writes a file that says it as it is given. What `bookmarks get`
prints is a file for `--bookmarks`, to be changed by hand between the two, and what
the outline says beside it, such as a script that an entry runs, is named on standard
error. The title, the author and the rest are in a file twice where it has a packet of
XMP, and `metadata set` changes the one it is given and says that the other may differ.
",
    },
    Note {
        of: &["forms list", "forms export"],
        text: "\
`forms list` prints a line for each field of a form: its name, its type, its flags,
what it has and what a reset leaves it with, and under it what there is to choose.
With one of `--csv`, `--json` and `--xml` it prints them for a program, of one form,
and the JSON is a description of the form's fields. `forms export` prints what the
fields of copies of a form have as one table: a row for each file, in the order they
are given, and a column for each field, as comma-separated values or with `--json`.
`forms fill --data` takes the table back. A file that cannot be read, or has no
fields, is named, and no table is printed that is short of it.
",
    },
    Note {
        of: &["forms detect"],
        text: "\
`forms detect` looks for what the pages of a form without fields leave to be filled
in by hand: boxes, lines to write on, combs of a cell for each character and squares
to tick. It prints a line for each, with the name a field there would have, what it
is, where it is, and the text beside it that says what it is for. With `--out` it
writes the form with a field made of each. No file says that a rectangle is there to
be written in, so that is told from what is drawn: see what it prints first.
",
    },
    Note {
        of: &["media list", "media extract"],
        text: "\
`media list` prints a line for each file and each sound that a document has to be
played, by the annotation or the name it is played by, and `media extract` writes those
that the document carries into a directory: the files as they were put into it, and the
sounds as WAVE files. Nothing is played, and nothing is fetched that is elsewhere.
",
    },
    Note {
        of: &["forms fill", "forms reset"],
        text: "\
`forms fill` writes a form with its fields filled in and drawn so. Of a table each
row is a file, `<stem>-NNNN.pdf` by its number, in the directory that `--out` is, or
with `--join` a copy among the others in one document. Where a row has nothing for a
field, that is as the form has it. A row that names a field there is none of, or gives
one what it does not take, is listed and nothing is written of it, nor of any other
where they are to be joined. Of an .fdf file all that it says of the form is put into
it, with the pages that it has made of those of the form that have a name; and what the
form has no place for is listed, as is what the file says to whoever has sent the form.
`forms reset` gives the fields the values they began with in the form, and none to those
that began without.
",
    },
    Note {
        of: &["clean"],
        text: "\
`clean` changes nothing that is drawn or read: it writes the content of every
page, and of every stream the pages name, plainly, with every `q` given its
`Q`, without the colours nothing is painted in, and with what a page's content
leaves set or open closed at its end. It prints how much of each it did.
",
    },
    Note {
        of: &["repair"],
        text: "\
`repair` makes a file that is read as it is written of one that is not. Every
object is read, and where any of it, or of the tables that say where it is, had
to be repaired to be read, the tables are left aside, each object is taken from
where the file has it, and what was wrong is listed. Every other command reads a
damaged file too; what it does not find out is what is wrong with what it had no
need to read. Of a file with nothing wrong the tables are kept. `--structure`
holds its structure tree to what a structure tree is, too, and lists what was
wrong with that by the element it was wrong with.
",
    },
    Note {
        of: &["linearize"],
        text: "\
`linearize` lays a file out for its first page to arrive first, the web's fast
view: a reader that is sent the file piece by piece shows that page before it has
the rest. It changes nothing that is in the file, and takes the flags that say how
it is written, as `clean` does.
",
    },
    Note {
        of: &["outline-text"],
        text: "\
`outline-text` draws the text of every page, and of all that the pages draw, as
the outlines of its glyphs: the file shows the same, reads as no text and holds
no font but those its form fields are filled in with. Text whose font the file
does not carry is drawn in the faces `--fonts` names, as `render` draws it. Text
it cannot draw so stays text, and each page or stream that keeps some is printed
with the reason.
",
    },
    Note {
        of: &["recolour"],
        text: "\
`recolour` states the colours of every page, and of all that the pages draw, in
one device space: those that operators set, those of images and those of
shadings. Each is the colour it is drawn in, by the relations of the device
spaces and no profile, and in gray the one that is as light. A spot colour stays
on its plate, and what stands for it where there is none is converted. It prints
how much it converted, how far the furthest of a shading's colours or a spot's
is off, where any is, and each object that keeps its colours with the reason.
",
    },
    Note {
        of: &["trim"],
        text: "\
`trim` takes out of each page what is not in the part of it that `--area` keeps,
or what is in it with `--exclude`, and puts what crosses the edge of that under a
clip: the page draws there what it drew. What crosses it is still in the file
whole, so `trim` is not a redaction. With `--auto` the page's crop box is set to
what the page draws. It prints how much was taken out, or each page's box, and
what stays that it could not judge with the reason.
",
    },
    Note {
        of: &["optimise"],
        text: "\
`optimise` writes the file smaller by the library's preset of the name `--preset`
gives, which loses nothing but resolution: content in fewer bytes, images deflated
and brought down, the subsets of one face made one program, programs cut to the
glyphs drawn, identical streams written once and what nothing reaches left out.
`--font-policy` and the image flags stand in the place of what the preset says of
the same thing. It prints how large the file was and is, and what each pass did.
",
    },
    Note {
        of: &["redact"],
        text: "\
`redact` takes what stands under rectangles of the pages out of the file, and not
only out of sight: the text, the images and the paths, in the page's own content and
in what it draws, and it draws a black mark over each rectangle. An image that one
touches goes whole, or as `--images` says. It takes the areas from its flags, from a
file and from a search for words, and prints how much went, how many paths stay that
reach past them, and with the page and the reason what it could not judge. What the
document says elsewhere of what went goes as well, unless `--leave` names the place:
the notes and links under a rectangle, what a note or a field says, the title of a
section, a file that is attached and has the words, and it prints how much of each
did. It recodes no image as it saves, so the flags for that are not among its own.
With `--invisible-text` it takes out the words that a page has and nobody sees, and
the page looks as it did. Where it searched it says what still has the words, on
another page or in the title of a section, say, and where. With `--mark` it takes out
nothing and puts a mark over each place, which `annots list` lists and `annots remove`
takes off; `--apply` then does what the marks of a file ask for. With `--flatten`
each page that it redacts is one image in the end, drawn as `render` draws it: no text
can be found on it or copied from it any more. What could not be drawn is named.
",
    },
    Note {
        of: &["collate"],
        text: "\
`collate` puts the two sides of a stack of sheets together that a scanner read
one side at a time: every front, and after them every back, in one file, or the
fronts in one file and the backs in another. There may be one back fewer than
there are fronts, the last sheet's; any other difference is refused, since a
page was fed twice or not at all.
",
    },
    Note {
        of: &["impose"],
        text: "\
`impose` puts the pages of a file on sheets of paper, and what it writes is a new
file, with the title and the colours of the old one and without its outline, its
form and its links: a page on a sheet is a picture of itself. `--pages` has them in
its order, and one that it names twice is there twice. A booklet is printed on both
sides, turned at the short edge.
",
    },
    Note {
        of: &["overlay", "stamp"],
        text: "\
`overlay` lays pages on pages: the first page of the `--stamp` file on the first
of the file, the second on the second and so on until either ends, or as
`--stamp-pages`, `--repeat` and `--pages` have it. `--repeat 1` puts a letter on
the paper it is written on, and `--stamp-pages 1 --repeat 2` on a first sheet and
on others. Each is laid as it is shown, turned and cropped as it is, with its
annotations, and stands on the page as that is shown. What `stamp` puts on pages
is the content of one page alone, where its own coordinates have it.
",
    },
    Note {
        of: &["encrypt", "decrypt"],
        text: "\
An encrypted input is refused by every writing command but `encrypt` and
`decrypt`, because a rewrite that asks for no encryption writes the
plaintext; so is an encrypted later input to `merge`, or `--insert` or
`--stamp` file, whose pages would be written so too. `decrypt`, and `encrypt`
over a file that already is, need the owner password unless the owner withheld
nothing from the user: they would lift the restrictions, which the library
reports rather than enforcing. Both are the library's answers, which this tool
asks before it writes; the library's own save, and its bindings, do not ask yet.
",
    },
];

/// All of the help: every verb's usage, what the flags mean, and the notes.
fn help() -> String {
    let mut out = String::from("tpdf — inspect and convert PDFs with the tinker-pdf engine\n");
    for part in Part::ALL {
        out.push('\n');
        out.push_str(part.heading());
        out.extend(usages(part).into_iter().map(shown));
    }
    out.push('\n');
    out.push_str(OPTIONS);
    for note in NOTES {
        out.push('\n');
        out.push_str(note.text);
    }
    out
}

/// The usages that stand under `part`, in the order [`VERBS`] says.
fn usages(part: Part) -> Vec<&'static str> {
    let mut places: BTreeMap<&str, usize> = BTreeMap::new();
    let mut usages: Vec<(usize, &str)> = Vec::new();
    for verb in VERBS {
        for (_, usage) in verb.usage.iter().filter(|(at, _)| *at == part) {
            let next = places.len();
            let place = *places.entry(verb.words().0).or_insert(next);
            usages.push((place, usage));
        }
    }
    usages.sort_by_key(|(place, _)| *place);
    usages.into_iter().map(|(_, usage)| usage).collect()
}

/// `usage` as the help has it, under a heading: each of its lines two spaces in.
fn shown(usage: &str) -> String {
    usage.lines().map(|line| format!("  {line}\n")).collect()
}

/// What the help says of the verb that `words` name, or of every verb of the family
/// that they name: the usage, and the notes that are about it.
fn help_of(words: &[String]) -> Result<String, String> {
    let name = words.join(" ");
    let verbs: Vec<&Verb> = VERBS
        .iter()
        .filter(|verb| {
            verb.name == name || matches!(verb.words(), (family, Some(_)) if family == name)
        })
        .collect();
    if verbs.is_empty() {
        return Err(unknown(&name));
    }
    let mut out = String::from(Part::Reading.heading());
    let usages = verbs.iter().flat_map(|verb| verb.usage);
    out.extend(usages.map(|(_, usage)| shown(usage)));
    let about = |note: &&Note| verbs.iter().any(|verb| note.of.contains(&verb.name));
    for note in NOTES.iter().filter(about) {
        out.push('\n');
        out.push_str(note.text);
    }
    out.push_str("\n`tpdf help` says what each flag means.\n");
    Ok(out)
}

/// `tpdf help [<command>]`: all of the help, or what it says of one command or of one
/// family of them.
fn help_lines(words: &[String]) -> Result<Vec<String>, String> {
    let text = if words.is_empty() {
        help()
    } else {
        help_of(words)?
    };
    Ok(text.lines().map(str::to_string).collect())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" {
        print!("{}", help());
        return ExitCode::SUCCESS;
    }
    match command(&args).and_then(|(verb, rest)| verb.run(rest)) {
        Ok(status) => ExitCode::from(status),
        Err((status, message)) => {
            eprintln!("tpdf: {message}");
            ExitCode::from(status)
        }
    }
}

/// What is said of a name that no verb has.
fn unknown(name: &str) -> String {
    format!("unknown command `{name}`; try --help")
}

/// The verb that `args` begin with, by its first word or, of a family, by its first
/// two, and what follows it. Where they begin with none, the status to exit with and
/// what to say.
fn command(args: &[String]) -> Result<(&'static Verb, &[String]), (u8, String)> {
    let Some((first, rest)) = args.split_first() else {
        return Err((2, "no command".to_string()));
    };
    let mut of_family = Vec::new();
    for verb in VERBS {
        match verb.words() {
            (word, None) if word == first => return Ok((verb, rest)),
            (family, Some(word)) if family == first => match rest.split_first() {
                Some((given, rest)) if given == word => return Ok((verb, rest)),
                _ => of_family.push(word),
            },
            _ => {}
        }
    }
    if of_family.is_empty() {
        return Err((1, unknown(first)));
    }
    let words = of_family.join(" or ");
    Err((2, format!("{first} is followed by what it does: {words}")))
}

impl Verb {
    /// Its first word, and the second where it is one of a family.
    fn words(&self) -> (&'static str, Option<&'static str>) {
        match self.name.split_once(' ') {
            Some((family, word)) => (family, Some(word)),
            None => (self.name, None),
        }
    }

    /// Runs it over what the command line has after its name, and gives the status to
    /// exit with, or that and what to say: 2 where it is not given what it takes, 1
    /// where it failed, and one of its own where it has those.
    fn run(&self, args: &[String]) -> Result<u8, (u8, String)> {
        let options = || Options::of(self.name, args).map_err(|message| (2, message));
        let done = match self.run {
            Run::Each(each) => run(&options()?, each),
            Run::EachWhole(each) => run_whole(&options()?, each),
            Run::All(all) => all(&options()?),
            Run::Judges(judges) => return judges(&options()?).map(|()| 0),
            Run::Writes(writes) => {
                let options = options()?;
                writing::print(&options, writes(&options))
            }
            Run::Status(status) => {
                let options = options()?;
                let (mut out, mut err) = (std::io::stdout().lock(), std::io::stderr().lock());
                return Ok(status(&options, &mut out, &mut err));
            }
            Run::Words(words) => words(args).map(|lines| {
                for line in lines {
                    println!("{line}");
                }
            }),
        };
        done.map(|()| 0).map_err(|message| (1, message))
    }
}

struct Options {
    files: Vec<String>,
    page: Option<u32>,
    object: Option<u32>,
    dpi: f64,
    /// How many pages `render` draws at once.
    ///
    /// **One by default**, so nothing about an existing invocation changes
    /// unless it is asked for — not the wall time, not the number of threads
    /// in the process, and not one byte of the output either way.
    jobs: usize,
    out: Option<String>,
    fonts: Option<String>,
    /// Whether a substituted face is metric-matched to the document's
    /// widths and descriptors (`docs/design/metric-substitution.md`). On by
    /// default: what `tpdf` draws is what a reader of the document is meant
    /// to see, and ruling 23 leaves the library's default off for hosts.
    metric_matching: bool,
    password: Option<String>,
    annotations: bool,
    quiet: bool,
    raw: bool,
    stream: bool,
    strict: bool,
    /// Validate against ISO 19005 (PDF/A) as well, and exit by the verdict.
    ///
    /// Separate from `--strict` because they answer different questions and a
    /// caller wants one or the other: `--strict` asks whether the file is a
    /// valid PDF, `--pdfa` asks whether it is a valid *archival* PDF. A file
    /// can be one and not the other in both directions.
    pdfa: bool,
    /// Validate against ISO 14289 (PDF/UA) as well, and exit by the verdict.
    pdfua: bool,
    /// Validate against ISO 15930 (PDF/X) as well, and exit by the verdict.
    pdfx: bool,
    /// `text` in a structured format rather than as plain text: one of
    /// `--json`, `--xml` and `--html`, and at most one.
    format: Option<TextFormat>,
    /// `--order`, for `text`: which order plain text is read in. The
    /// content stream's unless asked, so no existing invocation changes.
    order: ReadingOrder,
    /// `--tables`, for `text`: the page's tables rather than its text.
    tables: bool,
    /// `--format`, with `--tables`: the form the tables are written out in.
    /// A line for each table and each cell unless asked.
    table_format: Option<TableFormat>,
    /// `--layout`, for `text`: `Document::layout_text`'s bytes rather than
    /// the plain text, `--raw` its raw mode.
    layout: bool,
    /// `--pitch P`, with `--layout`: a column's width in points.
    pitch: Option<f64>,
    /// `--leading L`, with `--layout`: a row's height in points.
    leading: Option<f64>,
    /// `--eol`, with `--layout`: what ends each row.
    eol: LineEnding,
    /// `--no-page-break`, with `--layout`: nothing after each page.
    page_break: PageBreak,
    /// `--encoding LABEL`, with `--layout`: the bytes the text is written in,
    /// the label read by the facade's lookup.
    encoding: TextEncoding,
    /// `--no-diagonal`, with `--layout`: lines leaning past the tolerance
    /// from both axes left out (`LayoutOptions::drop_diagonal`).
    drop_diagonal: bool,
    /// `--region X0,Y0,X1,Y1`, with `--layout`: only the characters inside
    /// the rectangle laid out, through the extraction options' clip.
    region: Option<TextRect>,
    /// `--boxes` and `--glyphs`, for `trace`: what is drawn and where alone, and
    /// each glyph's detail.
    boxes: bool,
    glyphs: bool,
    /// `--regions`, for `text`: the page's inferred regions rather than its
    /// text (`Page::regions`).
    regions: bool,
    /// `--math`, for `text`: the page's formulas rather than its text
    /// (`Page::math`), and what each is written as.
    math: Option<MathForm>,
    /// `--overprint`, for `render`: each page drawn with overprint simulated
    /// (`RenderOptions::simulate_overprint`). Off unless asked, so no
    /// existing invocation changes.
    overprint: bool,
    /// `--format`, for `render`: the file each page is written as. PNG unless
    /// asked, so no existing invocation changes.
    raster: Raster,
    /// `--screening`, with `--format pbm` or `pkm`: how a pixel is halftoned
    /// to one bit; the default screen unless asked.
    screening: Option<Screening>,
    /// `--case-sensitive`, for `grep`: match case exactly.
    case_sensitive: bool,
    /// `--whole-word`, for `grep`: a hit begins and ends on a word boundary.
    whole_word: bool,
    /// `--ignore-diacritics`, for `grep`: diacritics are not significant.
    ignore_diacritics: bool,
    /// `--keep-lines`, for `grep`: no hit crosses a line's end.
    keep_lines: bool,
    /// `--keep-paragraphs`, for `grep`: no hit crosses a block's end.
    keep_paragraphs: bool,
    /// `--keep-hyphens`, for `grep`: no line is rejoined at a hyphen.
    keep_hyphens: bool,
    /// `--sources LIST`, for `grep`: what is searched; every source when it
    /// is not given.
    sources: Option<SearchSources>,
    /// Print the record format version and stop, naming no file.
    ///
    /// The corpus runner asks before it spawns anything, because a child one
    /// version behind writes a complete record the runner then refuses, once
    /// per file — and four thousand refusals read as an engine that stopped
    /// rendering rather than as a binary that needs rebuilding. Asking costs
    /// one process at the start of a run that spawns thousands.
    record_version: bool,
    /// `--stages`, for `probe`: each page's render taken apart into announced
    /// stages in place of its one `page.render` (MS-20).
    stages: bool,
    /// `--stage-limit S`: the seconds `draw` and `annotations` run before
    /// the probe cancels them; `None` cancels nothing.
    stage_limit: Option<u64>,
    /// `--pages LIST`, or the one page of `--page N`: `None` where neither was
    /// given, and every page is meant.
    listed: Option<PageRanges>,
    /// `--font-policy`: what a command that rewrites a document does to its
    /// embedded font programs on the way out. The facade's default, subset.
    font_policy: FontPolicy,
    /// `--by DEGREES`, for `rotate`: a quarter-turn multiple, clockwise; and
    /// `--by count|outline|size|blank`, for `split`. It is a number or one of
    /// those words, and which it is to be is the command's to say.
    by: Option<String>,
    /// `--user-password`, for `encrypt`: what a reader needs to open the file.
    user_password: Option<String>,
    /// `--owner-password`, for `encrypt`: what lifts the restrictions.
    owner_password: Option<String>,
    /// `--permissions P`, for `encrypt`: `/P` as Table 22 stores it.
    permissions: Option<i32>,
    /// `--entropy FILE`, for `encrypt`: where the 48 random bytes come from.
    entropy: Option<String>,
    /// `--number LIST`, for `annots`, `attachments` and `media`: the places in
    /// a page's list, as inclusive 0-based ranges.
    annotations_asked: Option<Vec<(u32, u32)>>,
    /// `--subtype LIST`, for `annots`: the subtypes, as a file spells them.
    subtypes: Option<Vec<String>>,
    /// `--usage`, for `annots flatten`, `forms flatten` and `bake`: where the
    /// annotations are seen that they are for, a screen or a print unless asked.
    usage: FlattenUsage,
    /// `--covering`, for the same: those that lie over one that stays too.
    covering: bool,
    /// `--attach FILE`, for `attach`.
    attach: Option<String>,
    /// `--name NAME`, for `attach` and `attachments`: the key a file is filed
    /// under; and for `layers add` what the layer is called.
    name: Option<String>,
    /// `--replace`, for `attachments add`: in the place of the file that is
    /// filed under the name; and for `annots import`, of the annotation that is
    /// the same.
    replace: bool,
    /// `--mime TYPE`, for `attach`: the embedded file stream's `/Subtype`.
    mime: Option<String>,
    /// `--description TEXT`, for `attach`: the file specification's `/Desc`.
    description: Option<String>,
    /// `--stamp FILE`, for `stamp` and `watermark`: the document whose page is
    /// drawn.
    stamp: Option<String>,
    /// `--stamp-page N`, for the two: which of its pages, 0-based here.
    stamp_page: u32,
    /// `--under`, for the two: beneath the page's content rather than over it.
    under: bool,
    /// `--javascript`, `--actions`, `--embedded-files` and `--metadata`, for
    /// `sanitise`, each one field; `--all` is `Sanitise::ALL`.
    sanitise: Sanitise,
    /// `--structure`, for `repair`: the structure tree is mended too.
    structure: bool,
    /// `--normalise`, `--balance`, `--colours` and `--isolate`, for `clean`, each
    /// one field; none of them is all of them.
    clean: CleanOptions,
    /// `--to SPACE`, for `recolour`: the device space the colours are stated in.
    to: Option<DeviceSpace>,
    /// `--remove-output-intents`, for `recolour`.
    remove_output_intents: bool,
    /// `--area AREA`, for `trim`: the part of each page that is meant, a rectangle or
    /// one of the page's boxes as it is.
    area: Option<TrimArea>,
    /// `--margin M`, for `trim`: how far around that box, or around what a page draws.
    margins: Option<TrimMargins>,
    /// `--exclude`, for `trim`: that part taken out rather than kept; and for `forms
    /// reset`, every field but those named.
    exclude: bool,
    /// `--auto`, for `trim`: the crop box set to what the page draws.
    auto: bool,
    /// `--preset`, for `optimise`: what the file is made ready for.
    preset: Option<Preset>,
    /// `--within P`, for `optimise`: how far on the page, in points, a coordinate in
    /// content may go for fewer decimals.
    within: Option<f64>,
    /// `--drop-standard-14`, for `optimise`.
    drop_standard_14: bool,
    /// `--images`, for every writing command: how a continuous-tone image is
    /// coded on the way out. With `--bilevel` and `--max-ppi`, the image
    /// policy; none of the three is the facade's default, keep every image.
    images: Option<writing::Continuous>,
    /// `--bilevel`: how a one-bit image is coded on the way out.
    bilevel: Option<BilevelCodec>,
    /// `--max-ppi N`: the finest resolution any placement of an image is left
    /// at.
    max_ppi: Option<f64>,
    /// `--resample FILTER`, with `--max-ppi`: how an image is brought to it.
    resampling: Option<Resampling>,
    /// `--threshold-ppi N`, with `--max-ppi`: the resolution an image has to be
    /// finer than to be brought down at all.
    threshold_ppi: Option<f64>,
    /// `--jpeg-preset NAME`, with `--images jpeg`: the quantisation tables by
    /// name.
    jpeg_preset: Option<JpegPreset>,
    /// `--jpeg-tables FILE`, with `--images jpeg`: the caller's quantisation
    /// tables, 64 luminance bytes and then 64 chrominance, natural order.
    jpeg_tables: Option<String>,
    /// `--jpeg-subsampled`, with `--images jpeg`: 4:2:0 chrominance.
    jpeg_subsampled: bool,
    /// `--jpeg-progressive`, with `--images jpeg`: the progressive process.
    jpeg_progressive: bool,
    /// `--jpeg-optimised`, with `--images jpeg`: Huffman tables of each image's
    /// own symbols.
    jpeg_optimised: bool,
    /// The flags of `header-footer`, `bates` and `watermark`: what is laid on a
    /// document's pages.
    furniture: writing::Furniture,
    /// The flags of `collate`: how a document is put together of pages.
    assembly: writing::Assembly,
    /// The flags of `linearize`, which `clean` has too: how a file is written
    /// rather than what is in it.
    saving: writing::Saving,
    /// The flags of `bookmarks`, `labels` and `metadata`: what a document says of
    /// the whole of it.
    settings: settings::Settings,
    /// The flags of `redact`: what goes, and from where.
    redaction: redact::Redaction,
    /// The flags of the commands of `forms`: what the fields of a form are given.
    forms: forms::Forms,
    /// The flags of `layers`: which are shown, and in which configuration.
    layers: layers::Flags,
    /// The flags of `annots export` and `annots import` that no other command has.
    annots: annots::Flags,
    /// `--files`, with `images --out`: each image written as the file the
    /// facade hands back (`Page::image_files`) rather than its samples;
    /// `--out` alone writes the samples.
    as_files: bool,
    /// Every flag given, as spelt, in order: what a writing command checks
    /// against the flags it takes, so one it would ignore is refused instead
    /// (`writing::takes`).
    given: Vec<String>,
    /// `--extract N`, for `revisions`: the one written out, from 1.
    extract: Option<u32>,
    /// `--diff M,N`, for `revisions`: the two compared, from 1.
    diff: Option<(u32, u32)>,
    /// `--roll-back N`, for `revisions`: the one every later one is undone to,
    /// from 1.
    roll_back: Option<u32>,
    /// `--renaming`, for `merge`, `--insert` and `--join`: what a name is called that
    /// an earlier file has for something else. The facade's default, numbered.
    renaming: Renaming,
    /// `--outline per-document`, for `merge`, `--insert` and `--join`: each file's
    /// outline under an item of its own (`OutlineMode::PerDocument`) rather than joined,
    /// the default.
    per_document: bool,
    /// `--insert FILE`, for `convert`: the file whose pages are put in.
    insert: Option<String>,
    /// `--before N`, with `--insert`: the page they go before, 0-based here.
    before: Option<u32>,
    /// `--page-size W,H`, for `convert`: the page a file that states no size is
    /// laid out on, in points. The facade's unless given.
    page_size: Option<(f64, f64)>,
    /// `--font-size S`, for `convert`: the size its text has where it says none,
    /// in points. The facade's unless given.
    font_size: Option<f64>,
    /// `--text`, for `compare`: the words of the two documents.
    words: bool,
    /// `compare --visual` and what is its own.
    looks: compare::Looks,
    /// `--revision N`, for `compare`: the one of its one file that is the old
    /// document, from 1.
    revision: Option<u32>,
    /// `--mark`, for `compare`: which of the two is written with the changes on
    /// its pages.
    mark: Option<ComparedDocument>,
}

/// The `LIST` of `flag`, read as the facade reads a list of pages.
fn page_list(flag: &str, raw: &str) -> Result<PageRanges, String> {
    PageRanges::parse(raw).map_err(|error| match error.problem {
        PageRangeProblem::Zero => error.to_string(),
        _ => format!("`{flag} {raw}`: {error}"),
    })
}

/// `--number 1-3,5`, the numbers of a page's annotations, as inclusive 0-based
/// ranges in the order given.
///
/// A range that runs backwards is refused rather than reversed, as one of pages
/// is: `5-3` is more often a typo than a request for three of them.
fn annotation_numbers(raw: &str) -> Result<Vec<(u32, u32)>, String> {
    let mut ranges = Vec::new();
    for item in raw.split(',') {
        let (first, last) = item.split_once('-').unwrap_or((item, item));
        let number = |text: &str| -> Result<u32, String> {
            let n: u32 = text.trim().parse().map_err(|_| {
                format!("`--number {raw}`: `{item}` is not an annotation or a range")
            })?;
            n.checked_sub(1)
                .ok_or_else(|| "annotations are numbered from 1".to_string())
        };
        let (first, last) = (number(first)?, number(last)?);
        if first > last {
            return Err(format!("`--number {raw}`: `{item}` runs backwards"));
        }
        ranges.push((first, last));
    }
    Ok(ranges)
}

/// What a flag that names a resolution was given. The library draws nothing
/// at, and resamples nothing for, a value that is not a finite positive
/// number; a person who typed one asked for something, so it is refused here
/// rather than ignored there.
fn given_resolution(flag: &str, raw: &str) -> Result<f64, String> {
    let ppi: f64 = raw
        .parse()
        .map_err(|_| format!("`{flag} {raw}` is not a number"))?;
    if !ppi.is_finite() || ppi <= 0.0 {
        return Err(format!("`{flag} {raw}` is not a resolution"));
    }
    Ok(ppi)
}

/// A revision's number, for `flag`: from 1, the file as it was first written.
fn revision(flag: &str, raw: &str) -> Result<u32, String> {
    let number: u32 = raw
        .trim()
        .parse()
        .map_err(|_| format!("`{flag} {raw}` is not a revision's number"))?;
    match number {
        0 => Err("revisions are numbered from 1".to_string()),
        number => Ok(number),
    }
}

impl Options {
    /// What `render` draws each page with: the resolution `--dpi` asks, the
    /// annotations unless `--no-annotations`, overprint simulated where
    /// `--overprint` asks, and the work counted where a walk counts it; every
    /// other option the library's default.
    fn render_options(&self, counted: bool) -> RenderOptions {
        RenderOptions {
            annotations: self.annotations,
            stats: counted,
            simulate_overprint: self.overprint,
            ..RenderOptions::at_dpi(self.dpi)
        }
    }

    /// The options of a command that no name in `args` means another thing to.
    #[cfg(test)]
    fn parse(args: &[String]) -> Result<Options, String> {
        Options::of("", args)
    }

    /// The options `args` say, as `command` reads them: `--text` is what `compare`
    /// compares, the text a watermark shows, and what `redact` does with it.
    fn of(command: &str, args: &[String]) -> Result<Options, String> {
        let mut options = Options {
            files: Vec::new(),
            page: None,
            object: None,
            dpi: 150.0,
            jobs: 1,
            out: None,
            fonts: None,
            metric_matching: true,
            password: None,
            annotations: true,
            quiet: false,
            raw: false,
            stream: false,
            layout: false,
            pitch: None,
            leading: None,
            eol: LineEnding::Lf,
            page_break: PageBreak::FormFeed,
            encoding: TextEncoding::Utf8,
            drop_diagonal: false,
            region: None,
            strict: false,
            pdfa: false,
            pdfua: false,
            pdfx: false,
            format: None,
            order: ReadingOrder::Stream,
            tables: false,
            table_format: None,
            boxes: false,
            glyphs: false,
            regions: false,
            math: None,
            overprint: false,
            raster: Raster::Png,
            screening: None,
            case_sensitive: false,
            whole_word: false,
            ignore_diacritics: false,
            keep_lines: false,
            keep_paragraphs: false,
            keep_hyphens: false,
            sources: None,
            record_version: false,
            stages: false,
            stage_limit: None,
            listed: None,
            font_policy: FontPolicy::default(),
            by: None,
            user_password: None,
            owner_password: None,
            permissions: None,
            entropy: None,
            annotations_asked: None,
            subtypes: None,
            usage: FlattenUsage::default(),
            covering: false,
            attach: None,
            name: None,
            replace: false,
            mime: None,
            description: None,
            stamp: None,
            stamp_page: 0,
            under: false,
            sanitise: Sanitise::default(),
            structure: false,
            clean: CleanOptions::NONE,
            to: None,
            remove_output_intents: false,
            area: None,
            margins: None,
            exclude: false,
            auto: false,
            preset: None,
            within: None,
            drop_standard_14: false,
            images: None,
            bilevel: None,
            max_ppi: None,
            resampling: None,
            threshold_ppi: None,
            jpeg_preset: None,
            jpeg_tables: None,
            jpeg_subsampled: false,
            jpeg_progressive: false,
            jpeg_optimised: false,
            furniture: writing::Furniture::default(),
            assembly: writing::Assembly::default(),
            saving: writing::Saving::default(),
            settings: settings::Settings::default(),
            redaction: redact::Redaction::default(),
            forms: forms::Forms::default(),
            layers: layers::Flags::default(),
            annots: annots::Flags::default(),
            as_files: false,
            given: Vec::new(),
            extract: None,
            diff: None,
            roll_back: None,
            renaming: Renaming::default(),
            per_document: false,
            insert: None,
            before: None,
            page_size: None,
            font_size: None,
            words: false,
            looks: compare::Looks::default(),
            revision: None,
            mark: None,
        };

        let mut index = 0;
        while index < args.len() {
            let arg = args[index].as_str();
            if arg.starts_with("--") {
                options.given.push(arg.to_string());
            }
            // A flag that takes a value consumes the next argument, and
            // running off the end is an error rather than a default.
            let mut value = || -> Result<String, String> {
                index += 1;
                args.get(index)
                    .cloned()
                    .ok_or_else(|| format!("`{arg}` needs a value"))
            };

            // Asked first: what some of its flags are called is another flag of others.
            if command == "redact" && options.redaction.take(arg, &mut value)? {
                index += 1;
                continue;
            }

            match arg {
                "--page" => {
                    let raw = value()?;
                    let n: u32 = raw
                        .parse()
                        .map_err(|_| format!("`--page {raw}` is not a number"))?;
                    if n == 0 {
                        return Err("pages are numbered from 1".to_string());
                    }
                    options.page = Some(n - 1);
                }
                "--dpi" => options.dpi = given_resolution(arg, &value()?)?,
                // Zero is refused rather than clamped: `--jobs 0` is a person
                // asking for something, and a run that silently did the
                // opposite of what the number said would be the wrong kind of
                // forgiving. Same spelling as `cargo xtask corpus-run`'s.
                "--jobs" => {
                    let raw = value()?;
                    options.jobs = raw
                        .parse::<usize>()
                        .ok()
                        .filter(|n| *n > 0)
                        .ok_or_else(|| format!("`--jobs {raw}` is not a positive number"))?;
                }
                "--object" => {
                    let raw = value()?;
                    let n: u32 = raw
                        .parse()
                        .map_err(|_| format!("`--object {raw}` is not a number"))?;
                    options.object = Some(n);
                }
                "--out" => options.out = Some(value()?),
                "--files" => options.as_files = true,
                "--fonts" => options.fonts = Some(value()?),
                "--metric-matching" => {
                    let raw = value()?;
                    options.metric_matching = match raw.as_str() {
                        "on" => true,
                        "off" => false,
                        _ => return Err(format!("`--metric-matching {raw}` is not on or off")),
                    };
                }
                "--password" => options.password = Some(value()?),
                "--no-annotations" => options.annotations = false,
                "--quiet" => options.quiet = true,
                "--raw" => options.raw = true,
                "--stream" => options.stream = true,
                "--strict" => options.strict = true,
                "--pdfa" => options.pdfa = true,
                "--pdfua" => options.pdfua = true,
                "--pdfx" => options.pdfx = true,
                "--record-version" => options.record_version = true,
                "--stages" => options.stages = true,
                "--stage-limit" => {
                    let raw = value()?;
                    options.stage_limit = Some(raw.parse().map_err(|_| {
                        format!("`--stage-limit {raw}` is not a number of seconds")
                    })?);
                }
                "--json" | "--xml" | "--html" => {
                    let format = match arg {
                        "--json" => TextFormat::Json,
                        "--xml" => TextFormat::Xml,
                        _ => TextFormat::Html,
                    };
                    if options.format.is_some_and(|f| f != format) {
                        return Err("choose one of --json, --xml and --html".to_string());
                    }
                    options.format = Some(format);
                }
                "--pages" => options.listed = Some(page_list(arg, &value()?)?),
                "--number" => {
                    options.annotations_asked = Some(annotation_numbers(&value()?)?);
                }
                // Any name: a file may have one that no edition defines
                // (7.3.5), and `annots` says what it has none of.
                "--subtype" => {
                    let raw = value()?;
                    let names: Vec<String> =
                        raw.split(',').map(|name| name.trim().to_string()).collect();
                    if names.iter().any(String::is_empty) {
                        return Err(format!("`--subtype {raw}` names no subtype"));
                    }
                    options.subtypes = Some(names);
                }
                // The three that `FlattenUsage` has, and refused otherwise: one
                // that fell back to the default would flatten more than was asked.
                "--usage" => {
                    let raw = value()?;
                    options.usage = match raw.as_str() {
                        "all" => FlattenUsage::All,
                        "print" => FlattenUsage::Print,
                        "screen" => FlattenUsage::Screen,
                        _ => {
                            return Err(format!(
                                "`--usage {raw}`: the usages are `all`, `print` and `screen`"
                            ))
                        }
                    };
                }
                "--covering" => options.covering = true,
                // The members `Raster` and `TableFormat` name, and refused
                // otherwise: a typo that fell back to PNG would write files
                // under the wrong name. The last one given is the one asked
                // for, whichever of the two it names.
                "--format" => {
                    let raw = value()?;
                    (options.raster, options.table_format) = match raw.as_str() {
                        "png" => (Raster::Png, None),
                        "pbm" => (Raster::Pbm, None),
                        "pgm" => (Raster::Pgm, None),
                        "ppm" => (Raster::Ppm, None),
                        "pam" => (Raster::Pam, None),
                        "pkm" => (Raster::Pkm, None),
                        "csv" => (Raster::Png, Some(TableFormat::Csv)),
                        "json" => (Raster::Png, Some(TableFormat::Json)),
                        "md" => (Raster::Png, Some(TableFormat::Markdown)),
                        "html" => (Raster::Png, Some(TableFormat::Html)),
                        _ => {
                            return Err(format!(
                                "`--format {raw}`: the formats are `png`, `pbm`, `pgm`, \
                                 `ppm`, `pam` and `pkm` for a page, and `csv`, `json`, `md` \
                                 and `html` for its tables"
                            ))
                        }
                    };
                }
                "--screening" => {
                    let raw = value()?;
                    options.screening = Some(match raw.as_str() {
                        "dither" => Screening::OrderedDither,
                        "diffusion" => Screening::ErrorDiffusion,
                        "halftones" => Screening::Halftones,
                        _ => {
                            return Err(format!(
                                "`--screening {raw}`: the screenings are `dither`, \
                                 `diffusion` and `halftones`"
                            ))
                        }
                    });
                }
                // The three orders `ReadingOrder` names. Anything else is
                // refused: a typo that fell back to the stream would print a
                // page in the one order the caller asked to be spared.
                "--order" => {
                    let raw = value()?;
                    options.order = match raw.as_str() {
                        "stream" => ReadingOrder::Stream,
                        "stated" => ReadingOrder::Stated,
                        "inferred" => ReadingOrder::Inferred,
                        _ => {
                            return Err(format!(
                                "`--order {raw}`: the orders are `stream`, `stated` and `inferred`"
                            ))
                        }
                    };
                }
                "--tables" => options.tables = true,
                "--layout" => options.layout = true,
                // A pitch or a leading the facade would compute instead, or a
                // distance it would round nothing by — not a finite positive
                // number — is refused here: a person who typed one asked for
                // something.
                "--pitch" | "--leading" | "--within" => {
                    let raw = value()?;
                    let points: f64 = raw
                        .parse()
                        .ok()
                        .filter(|p: &f64| p.is_finite() && *p > 0.0)
                        .ok_or_else(|| format!("`{arg} {raw}` is not a length in points"))?;
                    let asked = match arg {
                        "--pitch" => &mut options.pitch,
                        "--leading" => &mut options.leading,
                        _ => &mut options.within,
                    };
                    *asked = Some(points);
                }
                // The three endings `LineEnding` names, refused otherwise.
                "--eol" => {
                    let raw = value()?;
                    options.eol = match raw.as_str() {
                        "lf" => LineEnding::Lf,
                        "crlf" => LineEnding::CrLf,
                        "cr" => LineEnding::Cr,
                        _ => {
                            return Err(format!(
                                "`--eol {raw}`: the line endings are `lf`, `crlf` and `cr`"
                            ))
                        }
                    };
                }
                "--no-page-break" => options.page_break = PageBreak::None,
                "--no-diagonal" => options.drop_diagonal = true,
                // Four finite numbers, the rectangle's corners in either
                // order; anything else is refused by name.
                "--region" => {
                    let raw = value()?;
                    options.region = Some(region(&raw).ok_or_else(|| {
                        format!("`--region {raw}` is not a rectangle `x0,y0,x1,y1` in points")
                    })?);
                }
                // The facade's lookup reads the label, the Encoding
                // Standard's §4.2; one it names nothing by is refused.
                "--encoding" => {
                    let raw = value()?;
                    options.encoding = TextEncoding::for_label(&raw).ok_or_else(|| {
                        format!("`--encoding {raw}` names no encoding layout text is written in")
                    })?;
                }
                "--regions" => options.regions = true,
                // The two forms a formula is written in, refused otherwise.
                "--math" => {
                    let raw = value()?;
                    options.math = Some(match raw.as_str() {
                        "mathml" => MathForm::MathMl,
                        "latex" => MathForm::Latex,
                        _ => {
                            return Err(format!(
                                "`--math {raw}`: the forms are `mathml` and `latex`"
                            ))
                        }
                    });
                }
                "--overprint" => options.overprint = true,
                "--boxes" => options.boxes = true,
                "--glyphs" => options.glyphs = true,
                "--case-sensitive" => options.case_sensitive = true,
                "--whole-word" => options.whole_word = true,
                "--ignore-diacritics" => options.ignore_diacritics = true,
                "--keep-lines" => options.keep_lines = true,
                "--keep-paragraphs" => options.keep_paragraphs = true,
                "--keep-hyphens" => options.keep_hyphens = true,
                "--sources" => options.sources = Some(grep::sources(&value()?)?),
                // The two values `FontPolicy` has, by the names it gives them.
                // Anything else is refused: a typo that fell back to the
                // default would subset a document somebody asked to keep
                // whole, or the other way round.
                "--font-policy" => {
                    let raw = value()?;
                    options.font_policy = match raw.as_str() {
                        "subset" => FontPolicy::Subset,
                        "keep" => FontPolicy::Keep,
                        _ => {
                            return Err(format!(
                                "`--font-policy {raw}`: the policies are `subset` and `keep`"
                            ))
                        }
                    };
                }
                "--by" => {
                    let raw = value()?;
                    let word = matches!(raw.as_str(), "count" | "outline" | "size" | "blank");
                    if !word && raw.parse::<i64>().is_err() {
                        return Err(format!(
                            "`--by {raw}` is not a number, nor `count`, `outline`, `size` or \
                             `blank`"
                        ));
                    }
                    options.by = Some(raw);
                }
                "--user-password" => options.user_password = Some(value()?),
                "--owner-password" => options.owner_password = Some(value()?),
                "--permissions" => {
                    let raw = value()?;
                    options.permissions = Some(
                        raw.parse()
                            .map_err(|_| format!("`--permissions {raw}` is not a /P value"))?,
                    );
                }
                "--entropy" => options.entropy = Some(value()?),
                "--attach" => options.attach = Some(value()?),
                "--name" => options.name = Some(value()?),
                "--replace" => options.replace = true,
                // Whether it was given is read from the flags there were.
                "--folders" => {}
                "--mime" => options.mime = Some(value()?),
                "--description" => options.description = Some(value()?),
                "--stamp" => options.stamp = Some(value()?),
                "--stamp-page" => {
                    let raw = value()?;
                    let n: u32 = raw
                        .parse()
                        .map_err(|_| format!("`--stamp-page {raw}` is not a number"))?;
                    options.stamp_page = n
                        .checked_sub(1)
                        .ok_or_else(|| "pages are numbered from 1".to_string())?;
                }
                "--under" => options.under = true,
                "--javascript" => options.sanitise.javascript = true,
                "--actions" => options.sanitise.actions = true,
                "--embedded-files" => options.sanitise.embedded_files = true,
                "--metadata" => options.sanitise.metadata = true,
                "--all" => options.sanitise = Sanitise::ALL,
                "--structure" => options.structure = true,
                "--normalise" => options.clean.normalise = true,
                "--balance" => options.clean.balance = true,
                "--colours" => options.clean.colours = true,
                "--isolate" => options.clean.isolate = true,
                "--to" => {
                    let raw = value()?;
                    options.to = Some(match raw.as_str() {
                        "gray" => DeviceSpace::Gray,
                        "rgb" => DeviceSpace::Rgb,
                        "cmyk" => DeviceSpace::Cmyk,
                        _ => {
                            return Err(format!(
                                "`--to {raw}`: the spaces are `gray`, `rgb` and `cmyk`"
                            ))
                        }
                    });
                }
                "--remove-output-intents" => options.remove_output_intents = true,
                "--area" => {
                    let raw = value()?;
                    options.area = Some(trim_area(&raw).ok_or_else(|| {
                        format!(
                            "`--area {raw}`: an area is a rectangle `x0,y0,x1,y1` in points, or \
                             one of `media`, `crop`, `bleed`, `trim` and `art`"
                        )
                    })?);
                }
                "--margin" => {
                    let raw = value()?;
                    options.margins = Some(margins(&raw).ok_or_else(|| {
                        format!(
                            "`--margin {raw}`: a margin is a number of points, or four of them, \
                             `left,bottom,right,top`"
                        )
                    })?);
                }
                "--exclude" => options.exclude = true,
                "--auto" => options.auto = true,
                "--preset" => {
                    let raw = value()?;
                    options.preset = Some(Preset::named(&raw).ok_or_else(|| {
                        let names = Preset::ALL.map(|preset| format!("`{}`", preset.name()));
                        format!("`--preset {raw}`: the presets are {}", names.join(", "))
                    })?);
                }
                "--drop-standard-14" => options.drop_standard_14 = true,
                // The codings `ContinuousCodec` and `BilevelCodec` have, by
                // their names, and refused otherwise for `--font-policy`'s
                // reason.
                "--images" => {
                    let raw = value()?;
                    options.images = Some(match raw.as_str() {
                        "keep" => writing::Continuous::Keep,
                        "flate" => writing::Continuous::Flate,
                        "jpeg" => writing::Continuous::Jpeg,
                        _ => {
                            return Err(format!(
                                "`--images {raw}`: the codings are `keep`, `flate` and `jpeg`"
                            ))
                        }
                    });
                }
                "--bilevel" => {
                    let raw = value()?;
                    options.bilevel = Some(match raw.as_str() {
                        "keep" => BilevelCodec::Keep,
                        "flate" => BilevelCodec::Flate,
                        "g4" => BilevelCodec::CcittG4,
                        "jbig2" => BilevelCodec::Jbig2Generic,
                        "jbig2-symbols" => BilevelCodec::Jbig2Symbols,
                        _ => {
                            return Err(format!(
                                "`--bilevel {raw}`: the codings are `keep`, `flate`, `g4`, \
                                 `jbig2` and `jbig2-symbols`"
                            ))
                        }
                    });
                }
                "--max-ppi" => options.max_ppi = Some(given_resolution(arg, &value()?)?),
                "--threshold-ppi" => {
                    options.threshold_ppi = Some(given_resolution(arg, &value()?)?)
                }
                "--resample" => {
                    let raw = value()?;
                    options.resampling = Some(match raw.as_str() {
                        "box" => Resampling::Box,
                        "average" => Resampling::Average,
                        "bicubic" => Resampling::Bicubic,
                        _ => {
                            return Err(format!(
                                "`--resample {raw}`: the filters are `box`, `average` and `bicubic`"
                            ))
                        }
                    });
                }
                "--jpeg-preset" => {
                    let raw = value()?;
                    options.jpeg_preset = Some(JpegPreset::named(&raw).ok_or_else(|| {
                        let names = JpegPreset::ALL.map(|preset| format!("`{}`", preset.name()));
                        format!(
                            "`--jpeg-preset {raw}`: the presets are {}",
                            names.join(", ")
                        )
                    })?);
                }
                "--text" if command == "compare" => options.words = true,
                "--revision" => options.revision = Some(revision(arg, &value()?)?),
                "--mark" => {
                    let raw = value()?;
                    options.mark = Some(match raw.as_str() {
                        "old" => ComparedDocument::Old,
                        "new" => ComparedDocument::New,
                        _ => return Err(format!("`--mark {raw}`: the two are `old` and `new`")),
                    });
                }
                "--extract" => options.extract = Some(revision(arg, &value()?)?),
                "--roll-back" => options.roll_back = Some(revision(arg, &value()?)?),
                // One alone is what that revision changed, from the one
                // before it.
                "--diff" => {
                    let raw = value()?;
                    options.diff = Some(match raw.split_once(',') {
                        Some((from, to)) => (revision(arg, from)?, revision(arg, to)?),
                        None => {
                            let to = revision(arg, &raw)?;
                            let from = to.checked_sub(1).filter(|from| *from > 0);
                            let from = from.ok_or_else(|| {
                                "`--diff 1`: no revision comes before the first".to_string()
                            })?;
                            (from, to)
                        }
                    });
                }
                "--jpeg-tables" => options.jpeg_tables = Some(value()?),
                "--jpeg-subsampled" => options.jpeg_subsampled = true,
                "--jpeg-progressive" => options.jpeg_progressive = true,
                "--jpeg-optimised" => options.jpeg_optimised = true,
                // The two `Renaming`s and the two `OutlineMode`s, by their
                // names, and refused otherwise for `--font-policy`'s reason.
                "--renaming" => {
                    let raw = value()?;
                    options.renaming = match raw.as_str() {
                        "numbered" => Renaming::Numbered,
                        "named" => Renaming::Named,
                        _ => {
                            return Err(format!(
                                "`--renaming {raw}`: the renamings are `numbered` and `named`"
                            ))
                        }
                    };
                }
                "--outline" => {
                    let raw = value()?;
                    options.per_document = match raw.as_str() {
                        "joined" => false,
                        "per-document" => true,
                        _ => {
                            return Err(format!(
                                "`--outline {raw}`: the outlines are `joined` and `per-document`"
                            ))
                        }
                    };
                }
                "--insert" => options.insert = Some(value()?),
                "--before" => {
                    let raw = value()?;
                    let n: u32 = raw
                        .parse()
                        .map_err(|_| format!("`--before {raw}` is not a number"))?;
                    options.before = Some(
                        n.checked_sub(1)
                            .ok_or_else(|| "pages are numbered from 1".to_string())?,
                    );
                }
                // Numbers here, and whether a page can be laid out on them is
                // the facade's to say (`writing::laid_out_on`).
                "--page-size" => {
                    let raw = value()?;
                    let side = |side: &str| side.trim().parse::<f64>().ok();
                    let size = raw
                        .split_once(',')
                        .and_then(|(width, height)| side(width).zip(side(height)));
                    options.page_size = Some(size.ok_or_else(|| {
                        format!("`--page-size {raw}` is not a size `width,height` in points")
                    })?);
                }
                "--font-size" => {
                    let raw = value()?;
                    let size = raw.parse();
                    options.font_size = Some(
                        size.map_err(|_| format!("`--font-size {raw}` is not a size in points"))?,
                    );
                }
                _ if arg.starts_with("--") => {
                    let known = options.looks.take(command, arg, &mut value)?
                        || options.furniture.take(arg, &mut value)?
                        || options.assembly.take(arg, &mut value)?
                        || options.saving.take(arg, &mut value)?
                        || options.layers.take(arg, &mut value)?
                        || options.annots.take(arg, &mut value)?
                        || options.settings.take(command, arg, &mut value)?
                        || options.forms.take(arg, &mut value)?;
                    if !known {
                        return Err(format!("unknown option `{arg}`"));
                    }
                }
                _ => options.files.push(arg.to_string()),
            }
            index += 1;
        }

        // `--record-version` names no file by design: it asks what this
        // binary writes, which is true before any document exists.
        if options.files.is_empty() && !options.record_version {
            return Err("no input file".to_string());
        }
        if let Some(page) = options.page {
            if options.listed.is_some() {
                return Err("choose one of --page and --pages".to_string());
            }
            let number = PageNumber::FromStart(page.saturating_add(1));
            options.listed = Some(PageRanges::from(number));
        }
        // What `text` prints in place of a page's text in its stream's order:
        // another order, or what the page's text is not — its tables, its
        // regions, its formulas. Each is a text of its own, so one at most.
        let others: Vec<&str> = [
            ("--order", options.order != ReadingOrder::Stream),
            ("--tables", options.tables),
            ("--regions", options.regions),
            ("--math", options.math.is_some()),
        ]
        .into_iter()
        .filter_map(|(flag, asked)| asked.then_some(flag))
        .collect();
        // The structured formats write the text device's model, which is the
        // stream's order.
        if options.format.is_some() && !others.is_empty() {
            return Err(
                "--json, --xml and --html write the page in its stream order: \
                 --order, --tables, --regions and --math are for plain text"
                    .to_string(),
            );
        }
        if let [one, another, ..] = others[..] {
            return Err(format!("choose one of {one} and {another}"));
        }
        // Layout text is a plain text of its own: no structured format and
        // none of the others beside it, as those refuse each other.
        if options.layout && (options.format.is_some() || !others.is_empty()) {
            return Err(
                "--layout writes the page laid out as a grid: --json, --xml, --html, --order, \
                 --tables, --regions and --math are other texts"
                    .to_string(),
            );
        }
        // The layout's own flags, asked of anything else, would be ignored.
        let layout_only = options.pitch.is_some()
            || options.leading.is_some()
            || options.eol != LineEnding::Lf
            || options.page_break != PageBreak::FormFeed
            || options.encoding != TextEncoding::Utf8
            || options.drop_diagonal
            || options.region.is_some();
        if layout_only && !options.layout {
            return Err(LAYOUT_ONLY.to_string());
        }
        // A page is written as a picture and a table is not: a format of the
        // one asked for the other would be ignored.
        if options.table_format.is_some() && !options.tables {
            return Err(
                "--format csv, json, md or html writes a page's tables: give it with text --tables"
                    .to_string(),
            );
        }
        let asked = options.given.iter().any(|flag| flag == "--format");
        if options.tables && asked && options.table_format.is_none() {
            return Err(
                "--tables is written out with --format csv, json, md or html; the others are \
                 a page's, for render"
                    .to_string(),
            );
        }
        // A screening halftones a page to one bit; asked of a format that
        // keeps every level, it would be ignored.
        if options.screening.is_some() && !matches!(options.raster, Raster::Pbm | Raster::Pkm) {
            return Err(
                "--screening halftones a page to one bit: give it with --format pbm or pkm"
                    .to_string(),
            );
        }
        // The files are written where `--out` says; with nowhere to write
        // them, the flag would be ignored.
        if options.as_files && options.out.is_none() {
            return Err(
                "--files writes each image into a directory: give it with --out".to_string(),
            );
        }
        Ok(options)
    }

    /// The pages a reading command acts on: the ones asked for, or all of
    /// them.
    ///
    /// A page past the end is skipped rather than refused, as `--page` always
    /// was here — a reading command over a directory of files is the normal
    /// case — and a range is cut at the last page before it is counted out, so
    /// `--pages 1-4000000000` costs what the document has.
    fn pages(&self, doc: &Document) -> Vec<u32> {
        let listed = self.listed.clone().unwrap_or_default();
        listed.pages(doc.page_count())
    }

    /// The faces `--fonts` names, loaded once rather than per file.
    ///
    /// The engine bundles no faces and reads no font directories, so a
    /// document that embeds nothing draws nothing and reports
    /// `UnreadableFont`. That is correct and it is also the single largest
    /// term in any corpus's warning count, which is why the corpus runner
    /// measures both with and without: a number that is mostly "this build
    /// ships no fonts" says very little about the engine.
    fn font_provider(&self) -> Result<Option<Arc<dyn FontProvider>>, String> {
        let Some(path) = self.fonts.as_deref() else {
            return Ok(None);
        };

        // `--fonts system` is not a path either: the host's provider over
        // this machine's font directories (`tinker-pdf-sysfonts`), which
        // reads nothing until a document asks for a face. The facade asks a
        // `bundled-fonts` build's own faces after it.
        if path == SYSTEM {
            return Ok(Some(Arc::new(SystemFontProvider::new(Vec::new()))));
        }

        // `--fonts bundled` is not a path: it means "whatever faces this build
        // carries", which the facade supplies without a provider at all. It
        // exists so a corpus run can *say* it measured them, since a child
        // built without the feature would otherwise produce the no-faces
        // numbers and have them recorded as the bundled bar.
        //
        // Refused outright rather than ignored when the feature is off, for
        // that reason: the whole value of the flag is that it cannot be
        // satisfied by a build that has no faces.
        if path == BUNDLED {
            #[cfg(feature = "bundled-fonts")]
            {
                return Ok(None);
            }
            #[cfg(not(feature = "bundled-fonts"))]
            {
                return Err(
                    "--fonts bundled: this build carries no faces. Rebuild with                      `--features bundled-fonts`, or name a path"
                        .to_string(),
                );
            }
        }

        let path = Path::new(path);

        if path.is_file() {
            let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
            return Ok(Some(Arc::new(SimpleFontProvider::new(bytes))));
        }
        if !path.is_dir() {
            return Err(format!(
                "--fonts {}: no such file or directory",
                path.display()
            ));
        }

        // A directory is matched by name — `...Bold`, `...Italic`,
        // `...BoldItalic` — which is how every font directory on every
        // platform is laid out. Anything else is ignored rather than guessed
        // at, and a directory yielding no regular face is an error, because a
        // silently empty provider is indistinguishable from `--fonts` never
        // having been passed and would make the two runs report the same
        // number for different reasons.
        let mut faces: BTreeMap<&'static str, Vec<u8>> = BTreeMap::new();
        let entries = std::fs::read_dir(path).map_err(|e| format!("{}: {e}", path.display()))?;
        for entry in entries.flatten() {
            let file = entry.path();
            if !file.is_file() {
                continue;
            }
            let stem = file
                .file_stem()
                .map(|s| s.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            let extension = file
                .extension()
                .map(|s| s.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            if !matches!(extension.as_str(), "ttf" | "otf" | "cff") {
                continue;
            }
            let bold = stem.contains("bold");
            let italic = stem.contains("italic") || stem.contains("oblique");
            let slot = match (bold, italic) {
                (true, true) => "bold-italic",
                (true, false) => "bold",
                (false, true) => "italic",
                (false, false) => "regular",
            };
            let bytes = std::fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
            // First wins, so a directory holding two regular faces picks the
            // alphabetically first one every time rather than whichever the
            // filesystem happened to hand back first.
            faces.entry(slot).or_insert(bytes);
        }

        let Some(regular) = faces.remove("regular") else {
            return Err(format!(
                "--fonts {}: no regular face found (looked for .ttf, .otf and \
                 .cff whose name says neither bold nor italic)",
                path.display()
            ));
        };
        let mut provider = SimpleFontProvider::new(regular);
        if let Some(bytes) = faces.remove("bold") {
            provider = provider.with_bold(bytes);
        }
        if let Some(bytes) = faces.remove("italic") {
            provider = provider.with_italic(bytes);
        }
        if let Some(bytes) = faces.remove("bold-italic") {
            provider = provider.with_bold_italic(bytes);
        }
        Ok(Some(Arc::new(provider)))
    }
}

/// How a command reads its file (`docs/design/streaming-open.md`, "Which
/// commands read on demand").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reads {
    /// Through a file source, by the rule: kept streamed when the document
    /// answers as a buffered open of it would, and read whole otherwise.
    OnDemand,
    /// Once, in place, into one buffer of the file's length.
    Whole,
}

/// `path` opened as `reads` says, with its faces and its password, and the
/// file source it reads through when the rule kept it streamed.
fn open(
    path: &str,
    reads: Reads,
    password: Option<&str>,
    fonts: Option<&Arc<dyn FontProvider>>,
    metric_matching: bool,
) -> Result<(Document, Option<Arc<source::FileSource>>), String> {
    let (doc, kept) = match reads {
        Reads::OnDemand => source::open_on_demand(path).map_err(|unopened| match unopened {
            source::Unopened::Read(message) => message,
            source::Unopened::Open(e) => format!("{path}: {e:?}"),
        })?,
        Reads::Whole => (
            Document::open(read_file(path)?).map_err(|e| format!("{path}: {e:?}"))?,
            None,
        ),
    };
    Ok((prepared(path, doc, password, fonts, metric_matching)?, kept))
}

/// The file's bytes, read once in place, or the line [`open`] reports when
/// there are none.
fn read_file(path: &str) -> Result<Arc<[u8]>, String> {
    source::read_whole(path)
}

/// [`open`] after the read: the document, its faces and its password.
///
/// Apart from the read so `probe` can time what the engine does with the
/// bytes and leave out what the disk does to fetch them.
fn open_bytes(
    path: &str,
    bytes: Arc<[u8]>,
    password: Option<&str>,
    fonts: Option<&Arc<dyn FontProvider>>,
    metric_matching: bool,
) -> Result<Document, String> {
    let doc = Document::open(bytes).map_err(|e| format!("{path}: {e:?}"))?;
    prepared(path, doc, password, fonts, metric_matching)
}

/// An opened document with its faces, its metric matching and its password.
///
/// The switch is set whether or not a provider is given: a `bundled-fonts`
/// build draws the standard 14 through faces of its own with none.
fn prepared(
    path: &str,
    doc: Document,
    password: Option<&str>,
    fonts: Option<&Arc<dyn FontProvider>>,
    metric_matching: bool,
) -> Result<Document, String> {
    let doc = match fonts {
        Some(provider) => doc.with_fonts(provider.clone()),
        None => doc,
    }
    .with_metric_matching(metric_matching);

    if doc.is_encrypted() {
        // An empty password is the usual case for a file encrypted only to
        // restrict permissions, so it is tried before giving up.
        let attempt = password.unwrap_or("");
        doc.authenticate(attempt)
            .map_err(|_| format!("{path}: the password was not accepted"))?;
    }
    Ok(doc)
}

thread_local! {
    /// The file the command on this thread reads, and the source it reads it
    /// through, while the rule kept it streamed: set by [`run_reading`] for one
    /// file at a time, and asked by [`sound`].
    static READING: RefCell<Option<(String, Arc<source::FileSource>)>> =
        const { RefCell::new(None) };
}

/// The file this thread reads through a source, when it does.
fn reading_now() -> Option<(String, Arc<source::FileSource>)> {
    READING.with(|reading| reading.borrow().clone())
}

/// Fails the file this thread reads when a read through its source failed.
///
/// Asked before anything read through the source is printed or written — a
/// file's `info` and `check` lines, each page of the commands that go page by
/// page — because a read that missed reads as absent, and a page count or a
/// page printed after one would be a part-null document's
/// (`docs/design/streaming-open.md`, "A miss, to a host that cannot fetch").
fn sound() -> Result<(), String> {
    sound_of(reading_now().as_ref())
}

/// [`sound`] for `reading`, as a worker thread holds it.
fn sound_of(reading: Option<&(String, Arc<source::FileSource>)>) -> Result<(), String> {
    match reading.and_then(|(path, source)| source.failure().map(|failure| (path, failure))) {
        Some((path, failure)) => Err(format!(
            "reading {path}: {} at bytes {}..{}",
            failure.error, failure.range.start, failure.range.end
        )),
        None => Ok(()),
    }
}

/// Runs `body` with `path`, read through `source`, as the file this thread
/// reads.
fn reading<T>(path: &str, source: Option<Arc<source::FileSource>>, body: impl FnOnce() -> T) -> T {
    READING.with(|reading| *reading.borrow_mut() = source.map(|s| (path.to_string(), s)));
    let out = body();
    READING.with(|reading| *reading.borrow_mut() = None);
    out
}

/// Runs a command over every file given, each read on demand.
fn run(
    options: &Options,
    each: fn(&Options, &str, &Document) -> Result<(), String>,
) -> Result<(), String> {
    run_reading(options, Reads::OnDemand, each)
}

/// Runs a command over every file given, each read whole.
fn run_whole(
    options: &Options,
    each: fn(&Options, &str, &Document) -> Result<(), String>,
) -> Result<(), String> {
    run_reading(options, Reads::Whole, each)
}

/// Runs a command over every file given, each read as `reads` says.
///
/// One unreadable file reports itself and the rest still run: a command given
/// a whole directory is the normal case, and stopping at the first
/// password-protected file would hide everything after it.
fn run_reading(
    options: &Options,
    reads: Reads,
    each: fn(&Options, &str, &Document) -> Result<(), String>,
) -> Result<(), String> {
    run_over(options, &options.files, reads, &each)
}

/// [`run_reading`] over `files`, for a command that is given something before them.
fn run_over(
    options: &Options,
    files: &[String],
    reads: Reads,
    each: &dyn Fn(&Options, &str, &Document) -> Result<(), String>,
) -> Result<(), String> {
    let fonts = options.font_provider()?;
    let mut failed = 0usize;
    for path in files {
        let outcome = open(
            path,
            reads,
            options.password.as_deref(),
            fonts.as_ref(),
            options.metric_matching,
        )
        .and_then(|(doc, kept)| reading(path, kept, || each(options, path, &doc)));
        if let Err(message) = outcome {
            eprintln!("tpdf: {message}");
            failed += 1;
        }
    }

    match failed {
        0 => Ok(()),
        1 => Err("1 file failed".to_string()),
        n => Err(format!("{n} files failed")),
    }
}

fn info(_options: &Options, path: &str, doc: &Document) -> Result<(), String> {
    for line in info_report(path, doc)? {
        println!("{line}");
    }
    Ok(())
}

/// What `info` prints for `doc`, once its source has been asked whether every
/// read behind it was made.
fn info_report(path: &str, doc: &Document) -> Result<Vec<String>, String> {
    let lines = info_lines(path, doc);
    sound()?;
    Ok(lines)
}

/// The lines `info` prints for `doc`.
fn info_lines(path: &str, doc: &Document) -> Vec<String> {
    let mut lines = Vec::new();
    let metadata = doc.metadata();
    lines.push(path.to_string());
    lines.push(format!("  pages       {}", doc.page_count()));
    lines.push(format!("  version     {}", doc.pdf_version()));
    lines.push(format!("  ladder      {:?}", doc.ladder_level()));
    lines.push(format!("  encrypted   {}", doc.is_encrypted()));
    if doc.is_encrypted() {
        lines.push(format!("  authorized  {:?}", doc.auth_level()));
        let permissions = doc.permissions();
        lines.push(format!(
            "  may         print={} copy={} modify={} annotate={}",
            permissions.print(),
            permissions.copy(),
            permissions.modify(),
            permissions.annotate()
        ));
    }

    for (label, value) in [
        ("title", &metadata.title),
        ("author", &metadata.author),
        ("subject", &metadata.subject),
        ("creator", &metadata.creator),
        ("producer", &metadata.producer),
    ] {
        if let Some(value) = value {
            lines.push(format!("  {label:11} {value}"));
        }
    }

    // Printed only when the document names it: /Trapped absent and /Trapped
    // /Unknown are different statements, and a line that appeared either way
    // would collapse them back together.
    if let Some(trapped) = metadata.trapped {
        lines.push(format!("  {:11} {trapped:?}", "trapped"));
    }

    if let Some(page) = doc.page(0) {
        let (w, h) = page.size();
        // A page's boxes, text and annotations are in units of its default
        // user space, which its size is not: a unit that is not a point is
        // said, so the numbers of the two can be put together.
        let unit = page.user_unit();
        let unit = if unit == 1.0 {
            String::new()
        } else {
            format!(", in units of {unit} pt")
        };
        lines.push(format!(
            "  first page  {w} x {h} pt, rotated {}{unit}",
            page.rotation()
        ));
    }

    let warnings = doc.warnings();
    if !warnings.is_empty() {
        lines.push(format!("  warnings    {}", warnings.len()));
        for warning in warnings.iter().take(10) {
            lines.push(format!("    {:?}", warning.kind));
        }
        if warnings.len() > 10 {
            lines.push(format!("    ... and {} more", warnings.len() - 10));
        }
    }
    lines
}

fn text(options: &Options, _path: &str, doc: &Document) -> Result<(), String> {
    if options.layout {
        let laid = layout_text(options, doc);
        sound()?;
        if !options.quiet {
            for warning in &laid.warnings {
                eprintln!("layout: {warning:?}");
            }
            if laid.transliterated > 0 {
                eprintln!(
                    "layout: {} characters {} lacks transliterated",
                    laid.transliterated,
                    options.encoding.name()
                );
            }
            if laid.unencodable > 0 {
                eprintln!(
                    "layout: {} characters {} lacks written as `?`",
                    laid.unencodable,
                    options.encoding.name()
                );
            }
        }
        use std::io::Write as _;
        return std::io::stdout()
            .write_all(&laid.bytes)
            .map_err(|e| format!("writing the layout text: {e}"));
    }
    // The model and every escape are the library's (`TextWriter`); this loop
    // only chooses the pages and prints what it is handed, a page at a time.
    if let Some(format) = options.format {
        let mut writer = TextWriter::new(format);
        for index in options.pages(doc) {
            if let Some(page) = doc.page(index) {
                writer.page(&page.text_frame(), &page.text());
                sound()?;
                print!("{}", writer.take());
            }
        }
        print!("{}", writer.finish());
        return Ok(());
    }
    let pages = options.pages(doc);
    if options.regions {
        for index in pages {
            let Some(page) = doc.page(index) else {
                continue;
            };
            let (regions, label) = page_regions(&page, index);
            sound()?;
            if !options.quiet {
                eprintln!("{label}");
            }
            print!("{regions}");
        }
        return Ok(());
    }
    // The library's joined tables and its writer: a run of consecutive pages
    // at a time, so a table a page break cuts is one over the pages listed one
    // after another.
    if let Some(format) = options.table_format {
        let mut writer = TableWriter::new(format);
        for run in runs(&pages) {
            for page in doc.tables(run, &TableOptions::default()) {
                writer.page(&page);
                sound()?;
                print!("{}", writer.take());
            }
        }
        print!("{}", writer.finish());
        return Ok(());
    }
    // An inferred order is read a run of consecutive pages at a time, each
    // page interpreted once for its own order and its neighbours' margins.
    // A document with a structure tree keeps `text_in`'s answer, the order
    // the tree states, page by page.
    if options.order == ReadingOrder::Inferred && !options.tables && doc.structure().is_none() {
        for (text, label) in inferred_texts(doc, &pages) {
            sound()?;
            print_page(options, &text, Some(label));
        }
        return Ok(());
    }
    for index in pages {
        let Some(page) = doc.page(index) else {
            continue;
        };
        if options.tables {
            let tables = page_tables(&page, index);
            sound()?;
            print!("{tables}");
            continue;
        }
        if let Some(form) = options.math {
            let formulas = page_formulas(&page, index, form);
            sound()?;
            print!("{formulas}");
            continue;
        }
        let (text, label) = page_text(&page, index, options.order)?;
        sound()?;
        print_page(options, &text, label);
    }
    Ok(())
}

/// What `text` says when a flag of `--layout`'s is asked without it.
const LAYOUT_ONLY: &str = "--pitch, --leading, --eol, --no-page-break, --encoding, --no-diagonal \
                           and --region are for --layout";

/// `--region`'s value, `x0,y0,x1,y1`: four finite numbers, a rectangle's
/// corners in either order, or `None`.
fn region(raw: &str) -> Option<TextRect> {
    match finite_numbers(raw)?.as_slice() {
        [x0, y0, x1, y1] => Some(TextRect::new(*x0, *y0, *x1, *y1)),
        _ => None,
    }
}

/// The numbers `raw` lists with commas between them, where they all are finite.
fn finite_numbers(raw: &str) -> Option<Vec<f64>> {
    let number = |n: &str| n.trim().parse::<f64>().ok().filter(|n| n.is_finite());
    raw.split(',').map(number).collect()
}

/// `--area`'s value: one of the page's boxes by its name, or a rectangle.
fn trim_area(raw: &str) -> Option<TrimArea> {
    let boundary = match raw {
        "media" => PageBoundary::MediaBox,
        "crop" => PageBoundary::CropBox,
        "bleed" => PageBoundary::BleedBox,
        "trim" => PageBoundary::TrimBox,
        "art" => PageBoundary::ArtBox,
        _ => match finite_numbers(raw)?.as_slice() {
            &[x0, y0, x1, y1] => return Some(Rect { x0, y0, x1, y1 }.into()),
            _ => return None,
        },
    };
    Some(boundary.into())
}

/// `--margin`'s value: one for every side, or one for each.
fn margins(raw: &str) -> Option<TrimMargins> {
    match *finite_numbers(raw)?.as_slice() {
        [all] => Some(TrimMargins::all(all)),
        [left, bottom, right, top] => Some(TrimMargins {
            left,
            bottom,
            right,
            top,
        }),
        _ => None,
    }
}

/// `text --layout`: `Document::layout_text_ranges`' bytes and warnings for
/// the pages listed, in the order listed, or for every page — a wrapper over
/// the call (ruling 11), which lays each page out, ends its rows, follows it
/// with its break and encodes the whole.
fn layout_text(options: &Options, doc: &Document) -> LayoutText {
    let layout = LayoutOptions {
        mode: if options.raw {
            LayoutMode::Raw
        } else {
            LayoutMode::Grid
        },
        text: TextOptions {
            clip: options.region.map_or(TextClip::None, TextClip::Rectangle),
            ..TextOptions::default()
        },
        pitch: options.pitch,
        leading: options.leading,
        drop_diagonal: options.drop_diagonal,
        line_ending: options.eol,
        page_break: options.page_break,
        encoding: options.encoding,
        ..LayoutOptions::default()
    };
    doc.layout_text_ranges(&runs(&options.pages(doc)), &layout)
}

/// One page's plain text, after its label on standard error unless
/// `--quiet`.
fn print_page(options: &Options, text: &str, label: Option<String>) {
    if let (Some(label), false) = (label, options.quiet) {
        eprintln!("{label}");
    }
    print!("{text}");
    // A form feed between pages, which is what every other text extractor
    // emits and what makes the output splittable again.
    if options.page.is_none() {
        print!("\u{c}");
    }
}

/// The pages `pages` lists as runs of consecutive ones, in the order listed.
fn runs(pages: &[u32]) -> Vec<std::ops::Range<u32>> {
    let mut runs: Vec<std::ops::Range<u32>> = Vec::new();
    for &index in pages {
        match runs.last_mut() {
            Some(run) if run.end == index && index < u32::MAX => run.end = index + 1,
            _ => runs.push(index..index.saturating_add(1)),
        }
    }
    runs
}

/// The plain text and the label of each page `pages` lists that exists, in
/// the order listed, in an inferred order — `page_text`'s answer for each,
/// for a document that carries no structure tree — inferred a run of
/// consecutive pages at a time through `Document::inferred_pages`, which
/// interprets each page of the run once where a page alone reads its
/// neighbours again.
fn inferred_texts<'a>(
    doc: &'a Document,
    pages: &'a [u32],
) -> impl Iterator<Item = (String, String)> + 'a {
    runs(pages).into_iter().flat_map(move |run| {
        doc.inferred_pages(run, &InferenceOptions::default())
            .map(|(index, order)| (order.plain_text(), inferred_label(index + 1, &order)))
    })
}

/// The line labelling page `number`'s inferred order: its columns, and what
/// the inference had to tolerate.
fn inferred_label(number: u32, inferred: &InferredOrder) -> String {
    let mut label = format!(
        "page {number}: an inferred order, {} column{}",
        inferred.columns,
        if inferred.columns == 1 { "" } else { "s" }
    );
    if !inferred.warnings.is_empty() {
        let warnings: Vec<String> = inferred.warnings.iter().map(|w| format!("{w:?}")).collect();
        label.push_str(&format!("; {}", warnings.join(", ")));
    }
    label
}

/// Page `index`'s regions as `Page::regions` infers them, as lines — a line
/// naming the page, then each region in the order a walk of them meets it,
/// indented by its depth: its role, its rectangle at three decimals and its
/// band and column, counted from 1, and under it each block it holds, by its
/// number in the inferred order, counted from 1, and its text — and the line
/// that labels them for standard error: that they are inferred, from how many
/// columns, and what the inference had to tolerate, a decline among it.
fn page_regions(page: &Page, index: u32) -> (String, String) {
    let regions = page.regions(&InferenceOptions::default());
    let number = index + 1;
    let mut out = format!("page {number}\n");
    // A walk of the top level, each region's content in turn, by depth.
    let mut stack: Vec<(tinker_pdf::RegionItem, usize)> =
        regions.root.iter().rev().map(|item| (*item, 1)).collect();
    while let Some((item, depth)) = stack.pop() {
        let indent = "  ".repeat(depth);
        match item {
            tinker_pdf::RegionItem::Region(at) => {
                let Some(region) = regions.regions.get(at) else {
                    continue;
                };
                let (x0, y0, x1, y1) = region.rect;
                out.push_str(&format!(
                    "{indent}{}: {x0:.3} {y0:.3} {x1:.3} {y1:.3}",
                    region_role(region.role)
                ));
                if let Some(band) = region.section {
                    out.push_str(&format!(", band {}", band + 1));
                }
                if let Some(column) = region.column {
                    out.push_str(&format!(", column {}", column + 1));
                }
                out.push('\n');
                stack.extend(region.content.iter().rev().map(|item| (*item, depth + 1)));
            }
            tinker_pdf::RegionItem::Block(at) => {
                let Some(block) = regions.order.blocks.get(at) else {
                    continue;
                };
                let text: Vec<&str> = block.lines.iter().map(|line| line.text.as_str()).collect();
                let text: String = text
                    .join(" ")
                    .chars()
                    .map(|c| if c.is_control() { ' ' } else { c })
                    .collect();
                out.push_str(&format!("{indent}block {}: {text}\n", at + 1));
            }
        }
    }
    let columns = regions.order.columns;
    let mut label = format!(
        "page {number}: inferred regions, {columns} column{}",
        if columns == 1 { "" } else { "s" }
    );
    if !regions.order.warnings.is_empty() {
        let warnings: Vec<String> = regions
            .order
            .warnings
            .iter()
            .map(|w| format!("{w:?}"))
            .collect();
        label.push_str(&format!("; {}", warnings.join(", ")));
    }
    (out, label)
}

/// What `--regions` calls a region of `role`.
fn region_role(role: tinker_pdf::RegionRole) -> String {
    use tinker_pdf::RegionRole;
    match role {
        RegionRole::Band => "band",
        RegionRole::Column => "column",
        RegionRole::Spanner => "spanner",
        RegionRole::RunningHead => "running head",
        RegionRole::RunningFoot => "running foot",
        RegionRole::PageNumber => "page number",
        RegionRole::Footnotes => "footnotes",
        RegionRole::Table => "table",
        RegionRole::Unplaced => "unplaced",
        RegionRole::Artifact => "artifact",
        RegionRole::Image => "image",
        other => return format!("{other:?}"),
    }
    .to_string()
}

/// Page `index`'s plain text in `order`, and, for any order but the stream's,
/// the line that labels it: which order the page got — the tree's, for an
/// inference asked of a tagged page — and what an inference had to tolerate.
/// An error for the stated order of a document that states none.
fn page_text(
    page: &Page,
    index: u32,
    order: ReadingOrder,
) -> Result<(String, Option<String>), String> {
    if order == ReadingOrder::Stream {
        return Ok((page.text().plain_text(), None));
    }
    let number = index + 1;
    let Some(text) = page.text_in(order) else {
        return Err(format!(
            "page {number}: no order is stated: the document carries no structure tree"
        ));
    };
    let label = match &text {
        OrderedText::Stream(_) => format!("page {number}: the content stream's order"),
        OrderedText::Stated(_) => format!("page {number}: the structure tree's order"),
        OrderedText::Inferred(inferred) => inferred_label(number, inferred),
    };
    Ok((text.plain_text(), Some(label)))
}

/// The rows or columns a cell takes, counted from one.
fn place(first: usize, span: usize) -> String {
    if span > 1 {
        format!("{}-{}", first + 1, first.saturating_add(span))
    } else {
        (first + 1).to_string()
    }
}

/// `text` on one line.
fn on_one_line(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

/// What an inferred table is: its evidence, its size, whether its first row is
/// set apart, and what reading it had to tolerate.
fn inferred_table(table: &InferredTable) -> String {
    let evidence = match table.evidence {
        TableEvidence::Ruled => "inferred from the page's rules",
        TableEvidence::Aligned => "inferred from aligned text, no rule drawn",
        _ => "inferred",
    };
    let header = match table.header {
        HeaderEvidence::FillBeneath => ", the first row shaded",
        HeaderEvidence::RuleBeneath => ", a heavier rule under the first row",
        _ => "",
    };
    let mut out = format!(
        "{evidence}, {} rows by {} columns{header}",
        table.rows, table.columns
    );
    if !table.warnings.is_empty() {
        let warnings: Vec<String> = table.warnings.iter().map(|w| format!("{w:?}")).collect();
        out.push_str(&format!("; {}", warnings.join(", ")));
    }
    out
}

/// A line for each cell of `table`, `depth` steps in, and beneath a cell's the
/// tables inside it.
fn inferred_cells(table: &InferredTable, depth: usize, out: &mut String) {
    let indent = "  ".repeat(depth);
    for cell in &table.cells {
        out.push_str(&format!(
            "{indent}row {}, column {}: {}\n",
            place(cell.row, cell.row_span),
            place(cell.column, cell.col_span),
            on_one_line(&cell.plain_text())
        ));
        for nested in &cell.tables {
            out.push_str(&format!(
                "{indent}  a table in it: {}\n",
                inferred_table(&nested.table)
            ));
            inferred_cells(&nested.table, depth + 2, out);
        }
    }
}

/// Page `index`'s tables as lines: one naming each table — where it came
/// from, its size, and for an inferred one its evidence and what it had to
/// tolerate — then one for each cell, `row R, column C: text`, a span written
/// as a range, and an inferred cell's own tables beneath it. A line a cell, so
/// a table of a million columns that states three cells is three lines.
fn page_tables(page: &Page, index: u32) -> String {
    let number = index + 1;
    let mut out = String::new();
    match page.tables(TableSource::Inferred) {
        PageTables::Stated(tables) => {
            for (at, table) in tables.iter().enumerate() {
                out.push_str(&format!(
                    "page {number}, table {}: stated by the structure tree, {} rows by {} columns\n",
                    at + 1,
                    table.rows,
                    table.columns
                ));
                for cell in &table.cells {
                    out.push_str(&format!(
                        "  row {}, column {}{}: {}\n",
                        place(cell.row, cell.row_span),
                        place(cell.column, cell.col_span),
                        if cell.header { " (header)" } else { "" },
                        on_one_line(&cell.plain_text())
                    ));
                }
            }
        }
        PageTables::Inferred(found) => {
            for (at, table) in found.tables.iter().enumerate() {
                out.push_str(&format!(
                    "page {number}, table {}: {}\n",
                    at + 1,
                    inferred_table(table)
                ));
                inferred_cells(table, 1, &mut out);
            }
        }
    }
    out
}

/// What `text --math` writes a formula as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MathForm {
    /// Presentation MathML, `MathZone::mathml`.
    MathMl,
    /// LaTeX in mathematics mode, `MathZone::latex`.
    Latex,
}

/// Page `index`'s formulas as `Page::math` reads them, as lines: one naming
/// each — where it came from, whether it is displayed or stands in a line, its
/// rectangle at three decimals, that it was found and not read, and what
/// reading it had to tolerate — then the formula itself in `form`, where it
/// was read.
fn page_formulas(page: &Page, index: u32, form: MathForm) -> String {
    let number = index + 1;
    let mut out = String::new();
    for (at, zone) in page.math(&MathOptions::default()).iter().enumerate() {
        let source = match zone.source {
            MathSource::Stated => "stated by the structure tree",
            MathSource::Inferred => "inferred from what the page draws",
            _ => "found on the page",
        };
        let stands = if zone.display {
            "displayed"
        } else {
            "in a line"
        };
        let (x0, y0, x1, y1) = zone.quad.bounds();
        out.push_str(&format!(
            "page {number}, formula {}: {source}, {stands}, {x0:.3} {y0:.3} {x1:.3} {y1:.3}",
            at + 1
        ));
        let written = match form {
            MathForm::MathMl => zone.mathml(),
            MathForm::Latex => zone.latex(),
        };
        if written.is_none() {
            out.push_str(", not read");
        }
        if !zone.warnings.is_empty() {
            let warnings: Vec<String> = zone.warnings.iter().map(|w| format!("{w:?}")).collect();
            out.push_str(&format!("; {}", warnings.join(", ")));
        }
        out.push('\n');
        if let Some(written) = written {
            out.push_str(&format!("  {}\n", on_one_line(&written)));
        }
    }
    out
}

fn render(options: &Options, path: &str, doc: &Document) -> Result<(), String> {
    let Some(dir) = options.out.as_ref() else {
        return Err("render needs --out DIR".to_string());
    };
    std::fs::create_dir_all(dir).map_err(|e| format!("creating {dir}: {e}"))?;

    let stem = Path::new(path)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "page".to_string());

    // One page that will not write reports itself and the rest still render,
    // which is `run`'s policy over files applied to pages. A `?` here used to
    // abandon every page after the first failed write, and the pages are
    // independent: a full disk on page 3 is no reason to have nothing for
    // pages 4 onwards.
    let mut failed = 0usize;
    for report in render_walk(options, dir, &stem, doc) {
        match report {
            Ok(lines) => {
                if !options.quiet {
                    print!("{lines}");
                }
            }
            Err(message) => {
                eprintln!("tpdf: {message}");
                failed += 1;
            }
        }
    }

    match failed {
        0 => Ok(()),
        1 => Err("1 page failed".to_string()),
        n => Err(format!("{n} pages failed")),
    }
}

/// Renders the pages `--jobs` at a time and returns what each one has to say,
/// in page order, whether or not it succeeded.
fn render_walk(
    options: &Options,
    dir: &str,
    stem: &str,
    doc: &Document,
) -> Vec<Result<String, String>> {
    walk_to_files(options, dir, stem, doc, false)
        .into_iter()
        .map(|(report, _)| report)
        .collect()
}

/// One page of a render walk: what it has to say, or why it failed, and its
/// render's stats where the walk counted them.
type Walked = (Result<String, String>, Option<tinker_pdf::Stats>);

/// Renders the pages on the facade's page walk (`Document::walk_pages`) with
/// `--jobs` threads of the engine's own pool, each page rendered and written
/// to its file on the worker that takes it — which writes its page before it
/// takes the next, so at most `--jobs` bitmaps are in flight — and its lines
/// handed back in page order, whichever worker finished first. With `counted`
/// each page's render counts its work, and its stats say where it ran.
///
/// **Ordered by the walk**, for the reason `xtask`'s corpus pool sorts its
/// own results: output that moves between runs is not diffable, and a
/// `--jobs` that reordered stdout would be a flag that changes the answer,
/// where this one is only allowed to change the clock.
fn walk_to_files(
    options: &Options,
    dir: &str,
    stem: &str,
    doc: &Document,
    counted: bool,
) -> Vec<Walked> {
    let pages = options.pages(doc);
    // The workers ask the file's source before they write, and the file is
    // this thread's.
    let reading = reading_now();
    let render = options.render_options(counted);
    let mut walked = Vec::with_capacity(pages.len());
    doc.walk_pages(
        pages,
        Parallelism::Threads(options.jobs.max(1)),
        |index, page| {
            // A page the document will not hand back is skipped silently, as
            // it was serially: `pages()` counts what the catalog claims, and
            // a page tree that stops short is already a warning on the
            // document.
            let drawn = drawn(options, &page?, &render);
            let out = format!(
                "{dir}/{stem}-{:04}.{}",
                index + 1,
                options.raster.extension()
            );
            let report = sound_of(reading.as_ref())
                .and_then(|()| write_page(&out, drawn.file))
                .map(|()| {
                    let mut lines = format!("{out} {}x{}\n", drawn.width, drawn.height);
                    for warning in &drawn.warnings {
                        lines.push_str(&format!("  {warning:?}\n"));
                    }
                    lines
                });
            Some((report, drawn.stats))
        },
        |_, page| walked.extend(page),
    );
    walked
}

/// What `render` writes each page as (`--format`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Raster {
    /// PNG, [`tinker_pdf::Bitmap::to_png`] of the page.
    Png,
    /// PBM, the page rendered to one bit ([`Page::render_bilevel`]).
    Pbm,
    /// PGM, the page rendered in `Gray8`.
    Pgm,
    /// PPM, the page rendered as for PNG.
    Ppm,
    /// PAM, the page rendered as for PNG.
    Pam,
    /// The portable inkmap: the page rendered as ink, `CmykA8` with
    /// `allow_cmyk`, each plane halftoned to one bit.
    Pkm,
}

impl Raster {
    /// The extension a page's file is named with.
    fn extension(self) -> &'static str {
        match self {
            Raster::Png => "png",
            Raster::Pbm => "pbm",
            Raster::Pgm => "pgm",
            Raster::Ppm => "ppm",
            Raster::Pam => "pam",
            Raster::Pkm => "pkm",
        }
    }
}

/// A page drawn for its file: its size, the file's bytes or `None` for a page
/// that is no picture, what the render met, and its stats where it counted.
struct Drawn {
    width: u32,
    height: u32,
    file: Option<Vec<u8>>,
    warnings: Vec<tinker_pdf::RenderWarning>,
    stats: Option<tinker_pdf::Stats>,
}

/// Renders `page` at `render` as `--format` asks and writes its file's
/// bytes: a PNG or a PPM or PAM of the render, a PGM of the render in grey,
/// a PBM of the page rendered to one bit, and an inkmap of the page rendered
/// as ink, each through the facade's own writer.
fn drawn(options: &Options, page: &Page, render: &RenderOptions) -> Drawn {
    let screening = options.screening.unwrap_or(Screening::OrderedDither);
    if options.raster == Raster::Pbm {
        let bilevel = page.render_bilevel(render, screening);
        return Drawn {
            width: bilevel.width,
            height: bilevel.height,
            file: bilevel.to_pbm(),
            warnings: bilevel.warnings,
            stats: bilevel.stats,
        };
    }
    let asked = match options.raster {
        Raster::Pgm => RenderOptions {
            format: PixelFormat::Gray8,
            ..render.clone()
        },
        Raster::Pkm => RenderOptions {
            format: PixelFormat::CmykA8,
            allow_cmyk: true,
            ..render.clone()
        },
        _ => render.clone(),
    };
    let bitmap = page.render(&asked);
    let file = match options.raster {
        Raster::Pgm => bitmap.to_netpbm(NetpbmKind::Pgm),
        Raster::Ppm => bitmap.to_netpbm(NetpbmKind::Ppm),
        Raster::Pam => bitmap.to_netpbm(NetpbmKind::Pam),
        Raster::Pkm => bitmap.to_netpbm(NetpbmKind::Pkm(screening)),
        Raster::Png | Raster::Pbm => bitmap.to_png(),
    };
    Drawn {
        width: bitmap.width,
        height: bitmap.height,
        file,
        warnings: bitmap.warnings,
        stats: bitmap.stats,
    }
}

/// Writes a page's file, made by the facade's own writers:
/// [`tinker_pdf::Bitmap::to_png`], `to_netpbm` and `Bilevel::to_pbm`.
///
/// This used to write a binary PNM under a comment that said "a PNG writer
/// would mean a deflate encoder in a test tool, and the engine already has one
/// it should not depend on from here." The premise was right and the
/// conclusion was the wrong way round: the encoder belongs **in** the engine,
/// beside the zlib compressor, the CRC-32 and the row predictors a PNG is made
/// of — all three of which already lived in `tinker-pdf-filters` and nowhere
/// else — and the tool calls it, which is the direction everything else here
/// already runs in. See `crates/tinker-pdf-filters/src/png/encode.rs`.
///
/// **PNG by default**, and the Netpbm family where `--format` asks for it,
/// each through the facade's writer rather than a writer of this tool's: a
/// second output path kept here would be one rarely taken and eventually
/// wrong, which is how the binary PNM this tool once wrote ended. `pdfcmp`
/// reads what this writes through `Bitmap::from_png`, as well as a `.pnm` from
/// any source and a `.pdf` directly.
///
/// Alpha is **kept** rather than dropped, which the PNM path could not do:
/// `Bitmap::to_png` maps `Rgba8` onto colour type 6 and `Gray8` onto type 0.
/// A page comes back `Rgb8` by default, so the ordinary invocation writes the
/// same pixels it always did and the one that asks for alpha stops throwing it
/// away.
fn write_page(path: &str, file: Option<Vec<u8>>) -> Result<(), String> {
    let bytes = file.ok_or_else(|| format!("writing {path}: the page is not a picture"))?;
    std::fs::write(path, bytes).map_err(|e| format!("writing {path}: {e}"))
}

fn fields(_options: &Options, path: &str, doc: &Document) -> Result<(), String> {
    let found = doc.form_fields();
    sound()?;
    if found.is_empty() {
        println!("{path}: no form fields");
        return Ok(());
    }

    println!("{path}: {} fields", found.len());
    for field in found {
        let flags = [
            field.is_read_only().then_some("read-only"),
            field.is_required().then_some("required"),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(", ");

        println!(
            "  {:<28} {:?}{}{}",
            field.name,
            field.kind,
            if flags.is_empty() {
                String::new()
            } else {
                format!(" [{flags}]")
            },
            match field.value {
                tinker_pdf::FieldValue::None => String::new(),
                ref value => format!(" = {:?}", value.as_text()),
            }
        );
    }
    Ok(())
}

/// Lists the fonts a document's pages can reach, and with `--out` writes the
/// embedded programs out.
///
/// The listing half costs names and nothing else — `Document::fonts` reads no
/// stream — which is what makes this cheap to run over a corpus. The
/// extraction half is where the bytes are paid for, once per font, and only
/// when a directory was named.
fn fonts(options: &Options, path: &str, doc: &Document) -> Result<(), String> {
    let found = doc.fonts();
    sound()?;
    if found.is_empty() {
        println!("{path}: no fonts");
        return Ok(());
    }

    println!("{path}: {} fonts", found.len());
    for font in &found {
        let name = match font.name.is_empty() {
            true => "(no /BaseFont)",
            false => font.name.as_str(),
        };
        println!(
            "  {:<32} {:<9} {:<13} {}",
            name,
            format!("{:?}", font.kind),
            match font.program {
                Some(program) => format!("{:?}", program.key),
                None => "not embedded".to_string(),
            },
            match &font.subset_tag {
                Some(tag) => format!("subset {tag} as {}", font.resource_names.join(", ")),
                None => format!("as {}", font.resource_names.join(", ")),
            }
        );
    }

    let Some(directory) = options.out.as_deref() else {
        return Ok(());
    };
    std::fs::create_dir_all(directory).map_err(|e| format!("creating {directory}: {e}"))?;
    let mut written = 0usize;
    for (index, font) in found.iter().enumerate() {
        let Some(bytes) = font.program_bytes() else {
            continue;
        };
        sound()?;
        // Numbered as well as named: two subsets of one face share a name
        // after the tag is stripped, and a run that silently overwrote the
        // first with the second would report a count it did not write.
        let stem = sanitised(&font.base_font);
        let file = format!("{directory}/{index:03}-{stem}.{}", extension(&bytes));
        std::fs::write(&file, &bytes).map_err(|e| format!("writing {file}: {e}"))?;
        println!("  wrote {file} ({} bytes)", bytes.len());
        written += 1;
    }
    println!("{path}: {written} embedded programs written to {directory}");
    Ok(())
}

/// A file name that is safe on every host, from a `/BaseFont` that need not be.
///
/// 7.3.5 lets a name hold any byte but the delimiters, so a `/BaseFont` can
/// carry a slash, a colon or a space. Anything outside the ASCII word
/// characters becomes `_`, which is lossy on purpose: the exact spelling is on
/// the line above, and this is only how the file is found afterwards.
fn sanitised(base_font: &str) -> String {
    let cleaned: String = base_font
        .chars()
        .map(
            |c| match c.is_ascii_alphanumeric() || c == '-' || c == '.' {
                true => c,
                false => '_',
            },
        )
        .collect();
    match cleaned.is_empty() {
        true => "font".to_string(),
        false => cleaned,
    }
}

/// What to call an extracted program, from the bytes rather than from the key.
///
/// `/FontFile3` holds a bare CFF *or* an OpenType wrapper (9.9 Table 126), and
/// the listing does not read the stream's `/Subtype` — so naming the file from
/// the descriptor key would write an OpenType face called `.cff`. The first
/// four bytes say which it is without opening the question.
fn extension(bytes: &[u8]) -> &'static str {
    match bytes {
        [0x00, 0x01, 0x00, 0x00, ..] | [b't', b'r', b'u', b'e', ..] => "ttf",
        [b'O', b'T', b'T', b'O', ..] => "otf",
        [b't', b't', b'c', b'f', ..] => "ttc",
        [0x80, ..] => "pfb",
        [b'%', b'!', ..] => "pfa",
        [0x01, 0x00, ..] => "cff",
        _ => "bin",
    }
}

fn outline(_options: &Options, path: &str, doc: &Document) -> Result<(), String> {
    let items = doc.outline();
    sound()?;
    if items.is_empty() {
        println!("{path}: no outline");
        return Ok(());
    }
    for item in &items {
        print_outline(item, 0);
    }
    Ok(())
}

fn print_outline(item: &tinker_pdf::OutlineItem, depth: usize) {
    let indent = "  ".repeat(depth);
    println!("{indent}{} -> {:?}", item.title, item.destination);
    for child in &item.children {
        print_outline(child, depth + 1);
    }
}

/// Dumps the object model: what the engine parsed, not what the bytes say.
///
/// The two differ exactly where the interesting bugs are — an object recovered
/// by the repair scanner, a `/Length` that disagreed with `endstream`, a
/// stream whose filter chain half-decoded — and a hex editor cannot show the
/// difference because it only has the bytes.
fn objects(options: &Options, path: &str, doc: &Document) -> Result<(), String> {
    let cos = doc.cos();

    if let Some(number) = options.object {
        return one_object(options, cos, number);
    }

    println!("{path}");
    for line in object_lines(cos) {
        println!("{line}");
    }
    Ok(())
}

/// What stands at each place that a path leads to in each file, a line for each.
fn show(options: &Options) -> Result<(), String> {
    let given = options.files.split_first();
    let Some((path, files)) = given.filter(|(_, files)| !files.is_empty()) else {
        return Err("show needs a path and at least one file".to_string());
    };
    let is_one = files.len() == 1;
    run_over(options, files, Reads::OnDemand, &|_, file, doc| {
        let findings = inspect::find(doc, path);
        // What could not be read looks as if it were not there.
        sound()?;
        let findings = findings.map_err(|why| format!("{file}: {why}"))?;
        if findings.found.is_empty() {
            return Err(format!("{file}: nothing at {path}"));
        }
        if !is_one {
            println!("{file}");
        }
        for found in &findings.found {
            let object = found.object.map(|object| object.to_string());
            // One that the path begins with has been told already.
            let object = object.filter(|object| *object != found.label);
            let object = object.map_or(String::new(), |object| format!("  {object}"));
            let value = inspect::spelled(doc, &found.value);
            println!("{}{object}  {value}", found.label);
        }
        if findings.is_cut {
            println!("and more, which are not shown");
        }
        Ok(())
    })
}

/// The summary listing, built rather than printed so it can be asserted on.
fn object_lines(cos: &CosDocument) -> Vec<String> {
    let mut lines = vec!["  trailer".to_string()];
    for (key, value) in cos.trailer().iter() {
        lines.push(format!(
            "    /{} {}",
            name_of(cos, *key),
            inline(cos, value)
        ));
    }

    let highest = cos.max_object_number();
    lines.push(format!("  objects (highest number {highest})"));
    // Over the entries the table has, not over the range it spans. A file
    // numbering one object `i32::MAX` — and the corpus has one — otherwise
    // costs two thousand million lookups to list four objects.
    for (number, entry) in cos.xref().iter() {
        if number == 0 {
            continue;
        }
        let (kind, generation) = match entry {
            XrefEntry::Free { gen, .. } => ("free".to_string(), gen),
            XrefEntry::Offset { offset, gen } => (format!("at {offset}"), gen),
            XrefEntry::InStream { stream_num, idx } => (format!("in {stream_num} #{idx}"), 0),
        };
        if matches!(entry, XrefEntry::Free { .. }) {
            lines.push(format!("    {number:>6} {generation:<5} free"));
            continue;
        }

        let summary = match cos.get(ObjRef::new(number, generation)) {
            Ok(object) => summarize(cos, &object),
            // A slot the table promises and the file does not deliver is the
            // single most common corruption, so it is reported per object
            // rather than rolled into a count.
            Err(error) => format!("unreadable: {error:?}"),
        };
        lines.push(format!(
            "    {number:>6} {generation:<5} {kind:<16} {summary}"
        ));
    }
    lines
}

/// One object in full, and optionally its stream.
fn one_object(options: &Options, cos: &CosDocument, number: u32) -> Result<(), String> {
    let generation = match cos.xref().get(number) {
        Some(XrefEntry::Offset { gen, .. }) => gen,
        Some(XrefEntry::InStream { .. }) | None => 0,
        Some(XrefEntry::Free { .. }) => return Err(format!("object {number} is free")),
    };
    let reference = ObjRef::new(number, generation);
    let object = cos
        .get(reference)
        .map_err(|e| format!("object {number}: {e:?}"))?;

    if options.stream {
        let data = if options.raw {
            cos.stream_raw(reference)
        } else {
            cos.stream_decoded(reference)
        }
        .map_err(|e| format!("object {number} stream: {e:?}"))?;

        // Straight to stdout with no framing, so it can be redirected into a
        // file and compared with what another tool produces.
        use std::io::Write;
        return std::io::stdout()
            .write_all(&data)
            .map_err(|e| format!("writing stream: {e}"));
    }

    println!("{number} {generation} obj");
    let mut text = String::new();
    write_object(cos, &object, 0, &mut text);
    println!("{text}");

    if let Object::Stream(_) = object.as_ref() {
        let raw = cos.stream_raw(reference).map(|d| d.len());
        let decoded = cos.stream_decoded(reference).map(|d| d.len());
        println!(
            "stream: {} raw, {} decoded",
            describe_length(raw),
            describe_length(decoded)
        );
    }
    Ok(())
}

fn describe_length(result: Result<usize, tinker_pdf::CosError>) -> String {
    match result {
        Ok(n) => format!("{n} bytes"),
        Err(error) => format!("unreadable ({error:?})"),
    }
}

fn name_of(cos: &CosDocument, name: tinker_pdf::Name) -> String {
    cos.name_bytes(name)
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .unwrap_or_else(|| "<unknown>".to_string())
}

/// One line saying what an object is, for the summary listing.
fn summarize(cos: &CosDocument, object: &Object) -> String {
    match object {
        Object::Dict(dict) | Object::Stream(StreamObj { dict, .. }) => {
            let kind = if matches!(object, Object::Stream(_)) {
                "stream"
            } else {
                "dict"
            };
            let mut label = String::from(kind);
            for key in ["Type", "Subtype"] {
                if let Some(Object::Name(name)) = dict.get(cos.intern(key.as_bytes())) {
                    label.push_str(&format!(" /{}", name_of(cos, *name)));
                }
            }
            format!("{label} ({} keys)", dict.len())
        }
        Object::Array(items) => format!("array ({} items)", items.len()),
        other => inline(cos, other),
    }
}

/// A short single-line rendering, for values inside a summary.
fn inline(cos: &CosDocument, object: &Object) -> String {
    let mut text = String::new();
    write_object(cos, object, 0, &mut text);
    if text.len() > 96 {
        let cut = (0..=93).rev().find(|&at| text.is_char_boundary(at));
        text.truncate(cut.unwrap_or(0));
        text.push_str("...");
    }
    text.replace('\n', " ")
}

/// Writes an object the way the file would spell it.
///
/// Hand-rolled here rather than borrowed from the writer: this is a debugging
/// view and wants indentation the writer would never emit, and a CLI that
/// shared the writer's formatting would start constraining it.
fn write_object(cos: &CosDocument, object: &Object, depth: usize, out: &mut String) {
    let pad = "  ".repeat(depth + 1);
    match object {
        Object::Null => out.push_str("null"),
        Object::Bool(value) => out.push_str(if *value { "true" } else { "false" }),
        Object::Int(value) => out.push_str(&value.to_string()),
        Object::Real(value) => out.push_str(&format!("{value}")),
        Object::Name(name) => {
            out.push('/');
            out.push_str(&name_of(cos, *name));
        }
        Object::Ref(reference) => {
            out.push_str(&format!("{} {} R", reference.num, reference.gen));
        }
        Object::String(string) => out.push_str(&show_string(string)),
        Object::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(' ');
                }
                write_object(cos, item, depth, out);
            }
            out.push(']');
        }
        Object::Dict(dict) | Object::Stream(StreamObj { dict, .. }) => {
            out.push_str("<<\n");
            for (key, value) in dict.iter() {
                out.push_str(&pad);
                out.push('/');
                out.push_str(&name_of(cos, *key));
                out.push(' ');
                write_object(cos, value, depth + 1, out);
                out.push('\n');
            }
            out.push_str(&"  ".repeat(depth));
            out.push_str(">>");
        }
    }
}

/// Strings as they were spelled where that is readable, and as hex where it
/// is not — a UTF-16 title printed as mojibake is worse than useless.
fn show_string(string: &tinker_pdf::PdfString) -> String {
    let printable = string
        .bytes
        .iter()
        .all(|&b| (0x20..0x7F).contains(&b) || b == b'\n' || b == b'\t');

    if printable && !string.hex {
        let escaped = string
            .bytes
            .iter()
            .map(|&b| match b {
                b'(' => "\\(".to_string(),
                b')' => "\\)".to_string(),
                b'\\' => "\\\\".to_string(),
                b'\n' => "\\n".to_string(),
                b'\t' => "\\t".to_string(),
                other => char::from(other).to_string(),
            })
            .collect::<String>();
        return format!("({escaped})");
    }

    let mut out = String::from("<");
    for byte in &string.bytes {
        out.push_str(&format!("{byte:02X}"));
    }
    out.push('>');
    out
}

/// How `check` reads its files: whole for a verdict flag, whose passes read
/// the file's bytes whole, and on demand otherwise.
fn check_reads(options: &Options) -> Reads {
    if options.strict || options.pdfa || options.pdfua || options.pdfx {
        Reads::Whole
    } else {
        Reads::OnDemand
    }
}

/// The line `check` prints for a file that opened, and the warnings it
/// counts, taken before the pages are.
fn checked(path: &str, doc: &Document) -> (String, Vec<tinker_pdf::Warning>) {
    let warnings = doc.warnings();
    let pages = doc.page_count();
    let line = format!(
        "ok    {path}  {pages} pages, {:?}, {} warnings",
        doc.ladder_level(),
        warnings.len()
    );
    (line, warnings)
}

/// Opens every file and reports what happened, without rendering.
///
/// This is the corpus pass: it exits non-zero only when a file could not be
/// opened at all, because a file that opens with warnings is the case the
/// leniency ladder exists to handle rather than a failure.
///
/// With `--strict` it judges as well, and exits by what it found ([`defect_status`]).
fn check(options: &Options) -> Result<(), (u8, String)> {
    let fonts = options.font_provider().map_err(|message| (1, message))?;
    let mut failed = 0usize;
    let mut warned = 0usize;
    let mut invalid = 0usize;
    let mut broken: BTreeSet<DefectCategory> = BTreeSet::new();
    let mut nonconforming = 0usize;
    let mut unclaimed = 0usize;
    let mut inaccessible = 0usize;
    let mut ua_unclaimed = 0usize;
    let mut unprintable = 0usize;
    // Those that a verdict found nothing against and did not go through to the end of.
    let mut unjudged: BTreeSet<&String> = BTreeSet::new();
    let mut x_unclaimed = 0usize;

    let reads = check_reads(options);
    for path in &options.files {
        match open(
            path,
            reads,
            options.password.as_deref(),
            fonts.as_ref(),
            options.metric_matching,
        ) {
            Ok((doc, kept)) => {
                let (line, warnings) = checked(path, &doc);
                if let Err(message) = sound_of(kept.map(|s| (path.clone(), s)).as_ref()) {
                    failed += 1;
                    println!("FAIL  {message}");
                    continue;
                }
                if !warnings.is_empty() {
                    warned += 1;
                }
                // Ruling 13's verdict, and the reason `--strict` exits by it:
                // "it opened" and "it is right" are different questions, and
                // the corpus pass answers the first one already.
                let defects = if options.strict {
                    doc.validate()
                } else {
                    Vec::new()
                };
                if !defects.is_empty() {
                    invalid += 1;
                }
                let mut parts = Vec::new();
                for (category, count) in category_counts(&defects) {
                    if count > 0 {
                        parts.push(format!("{} {count}", category.as_str()));
                        broken.insert(category);
                    }
                }
                if !options.quiet {
                    println!("{line}");
                }
                for defect in &defects {
                    println!("      {} {defect}", defect.kind.tier().as_str());
                }
                if !parts.is_empty() {
                    println!("      defects in {}", parts.join(", "));
                }

                if options.pdfa {
                    let verdict = doc.validate_pdfa();
                    match verdict.flavour {
                        Some(flavour) => {
                            if !verdict.findings.is_empty() {
                                nonconforming += 1;
                            } else if !verdict.found_nothing() {
                                unjudged.insert(path);
                            }
                            if !options.quiet {
                                println!("      pdfa claims {flavour}");
                            }
                        }
                        // Not a failure. Most PDFs are not PDF/A and are not
                        // pretending to be, so a tool that exited non-zero on
                        // them would be unusable over any real corpus.
                        None => {
                            unclaimed += 1;
                            if !options.quiet {
                                println!("      pdfa claims nothing");
                            }
                        }
                    }
                    for finding in &verdict.findings {
                        println!("      pdfa {finding}");
                    }
                    for unreached in &verdict.unreached {
                        println!("      pdfa did not get to {unreached}");
                    }
                    // Which groups ran, always, even when nothing was found.
                    // "No findings" from a partial sweep is not "it conforms",
                    // and the only way a caller can tell the two apart is if
                    // the coverage is printed beside the verdict rather than
                    // documented somewhere else.
                    if !options.quiet {
                        println!("      pdfa ran {}", verdict.coverage);
                    }
                }

                if options.pdfua {
                    let verdict = doc.validate_pdfua();
                    match verdict.part {
                        Some(part) => {
                            if !verdict.findings.is_empty() {
                                inaccessible += 1;
                            } else if !verdict.found_nothing() {
                                unjudged.insert(path);
                            }
                            if !options.quiet {
                                println!("      pdfua claims {part}");
                            }
                        }
                        // Not a failure, for the reason a missing PDF/A claim
                        // is not: most PDFs claim neither.
                        None => {
                            ua_unclaimed += 1;
                            if !options.quiet {
                                println!("      pdfua claims nothing");
                            }
                        }
                    }
                    for finding in &verdict.findings {
                        println!("      pdfua {finding}");
                    }
                    for unreached in &verdict.unreached {
                        println!("      pdfua did not get to {unreached}");
                    }
                    // The groups that ran and, beside them, how much was not
                    // decided — as counts with their words, never as a rate,
                    // because an abstention is not a pass.
                    if !options.quiet {
                        let staged = verdict
                            .abstained
                            .iter()
                            .filter(|a| a.class == tinker_pdf::PdfUaAbstentionClass::Staged)
                            .count();
                        let undecidable = verdict.abstained.len() - staged;
                        println!(
                            "      pdfua ran {}; abstained on {staged} staged and \
                             {undecidable} undecidable clauses",
                            verdict.coverage
                        );
                    }
                }

                if options.pdfx {
                    let verdict = doc.validate_pdfx();
                    match (&verdict.claim, verdict.flavour) {
                        (Some(_), Some(flavour)) => {
                            if !verdict.findings.is_empty() {
                                unprintable += 1;
                            } else if !verdict.found_nothing() {
                                unjudged.insert(path);
                            }
                            if !options.quiet {
                                let validated = if flavour.is_validated() {
                                    ""
                                } else {
                                    " (not validated by this build)"
                                };
                                println!("      pdfx claims {flavour}{validated}");
                            }
                        }
                        (Some(claim), None) => {
                            if !options.quiet {
                                println!(
                                    "      pdfx claims {:?}, a level this build does not identify",
                                    claim.version
                                );
                            }
                        }
                        // Not a failure, for the reason a missing PDF/A claim
                        // is not.
                        (None, _) => {
                            x_unclaimed += 1;
                            if !options.quiet {
                                println!("      pdfx claims nothing");
                            }
                        }
                    }
                    for finding in &verdict.findings {
                        println!("      pdfx {finding}");
                    }
                    for unreached in &verdict.unreached {
                        println!("      pdfx did not get to {unreached}");
                    }
                    if !options.quiet && verdict.claim.is_some() {
                        let staged = verdict
                            .abstained
                            .iter()
                            .filter(|a| a.class == tinker_pdf::PdfXAbstentionClass::Staged)
                            .count();
                        let unread = verdict.abstained.len() - staged;
                        println!(
                            "      pdfx ran {}; abstained on {staged} staged and \
                             {unread} unread clauses",
                            verdict.coverage
                        );
                    }
                }
            }
            Err(message) => {
                failed += 1;
                println!("FAIL  {message}");
            }
        }
    }

    println!(
        "{} files, {} failed, {} with warnings",
        options.files.len(),
        failed,
        warned
    );
    if options.strict {
        println!("{invalid} with defects");
    }
    if options.pdfa {
        println!("{nonconforming} with conformance findings, {unclaimed} claiming no flavour");
    }
    if options.pdfua {
        println!("{inaccessible} with PDF/UA findings, {ua_unclaimed} claiming no PDF/UA part");
    }
    if options.pdfx {
        println!("{unprintable} with PDF/X findings, {x_unclaimed} claiming no PDF/X level");
    }
    if !unjudged.is_empty() {
        println!("{} not judged to their end", unjudged.len());
    }
    let failed_as = |count: usize, what: &str| (1, format!("{count} files {what}"));
    if failed > 0 {
        return Err(failed_as(failed, "could not be opened"));
    }
    if let Some(first) = broken.first() {
        let parts: Vec<&str> = broken.iter().map(|category| category.as_str()).collect();
        let message = format!("{invalid} files did not validate: {}", parts.join(", "));
        return Err((defect_status(*first), message));
    }
    if nonconforming > 0 {
        let what = "did not conform to the flavour they claim";
        return Err(failed_as(nonconforming, what));
    }
    if inaccessible > 0 {
        let what = "broke a PDF/UA clause of the part they claim";
        return Err(failed_as(inaccessible, what));
    }
    if unprintable > 0 {
        let what = "broke a PDF/X requirement of the level they claim";
        return Err(failed_as(unprintable, what));
    }
    if !unjudged.is_empty() {
        let what = "were not judged to their end";
        return Err(failed_as(unjudged.len(), what));
    }
    Ok(())
}

/// The status `check --strict` exits with where `category` is the first of the parts of a file
/// that have a defect. They are a contract, which `tpdf help check` and
/// `docs/features/inspection.md` state: none is changed, and none is given to another. 0, 1 and
/// 2 are every command's ([`Verb::run`]).
fn defect_status(category: DefectCategory) -> u8 {
    match category {
        DefectCategory::CrossReference => 3,
        DefectCategory::StreamLengths => 4,
        DefectCategory::Encryption => 5,
        DefectCategory::Linearization => 6,
        DefectCategory::ObjectStreams => 7,
        DefectCategory::PageTree => 8,
        DefectCategory::FileFrame => 9,
        DefectCategory::Objects => 10,
        DefectCategory::StreamData => 11,
        DefectCategory::Document => 12,
    }
}

// ---- metamorphic probes (ruling 13, roadmap step 7) -----------------------

/// How far a render at two resolutions may disagree, as a share of the pixels.
///
/// **Measured, not chosen.** Over the first 119 files of the pdf.js corpus at
/// 72 dpi this relation was *exact* on 118 and over 12% on one. Two percent is
/// therefore not a threshold separating a population — there is no population
/// between zero and twelve — it is a line drawn where nothing sits, so a file
/// that crosses it has done something other than resample an edge.
///
/// What the ratchet records is the count either side of the line, so moving
/// this number is a diff somebody reviews rather than a quiet re-baselining.
const DPI_BUDGET: f64 = 0.02;

/// The same, for a quarter-turn.
///
/// **Rotation is not exact and measuring says why.** Turning the page puts
/// every glyph on a different sampling grid, so the outline that covered 40% of
/// a pixel now covers 60% of its neighbour — the picture is the same and the
/// bytes are not. Over the same 119 files: exact on 83, under a tenth of a
/// percent on 90 of them, and 0.29% at the ninetieth percentile, with one file
/// at 14%.
///
/// One percent sat above that noise and far below anything structural: a
/// rotation applied to the geometry and not to the clip, or to the text and not
/// to the images, moves whole regions rather than the rims of glyphs.
///
/// **Raised to two percent in August 2026, and the reason is that the noise it
/// was measured against has changed.** Every figure above was taken when an
/// image edge was quantised to whole device pixels: images alone did not
/// anti-alias, so they alone transposed exactly, and the 0.29% was glyph rims
/// and nothing else. Image edges are soft now
/// (`docs/design/image-edges.md`), and a soft edge at a fractional offset does
/// not transpose to the byte any more than a glyph's does — on long straight
/// edges there is simply more of it. Two qpdf files sit at 1.7%: hundreds of
/// separately placed, quarter-turned scans, measured at exactly 1.0% with hard
/// edges and 1.7% with soft ones, which is the whole of the difference.
///
/// Two percent keeps the structural distance the original figure was chosen
/// for — a misapplied rotation moves whole regions, tens of percent, and the
/// one file at 14% is still caught — and it is the same figure `DPI_BUDGET`
/// already carries for the same class of reason.
///
/// **Raised again to ten percent on 5 September 2026, and the reason is that
/// the class was finally measured on a page rather than on a thumbnail.**
///
/// `crates/tinker-pdf/tests/metamorphic_classes.rs` puts seven constructs,
/// each alone on a page, through this relation, and two of them move anything:
/// a tiling pattern, which is a rounding of the lattice and a defect this
/// budget must go on catching, and **anti-aliased edges that are not
/// axis-aligned**, which is arithmetic. A quarter turn puts every mark on a
/// transposed sampling grid; a rectangle on integers transposes exactly and a
/// diagonal cannot.
///
/// The first figures for the second class were 2.81% for diagonals and 2.64%
/// for text, and **both were fixture artefacts**: the pages are 64 points
/// square with the construct in a corner, and a budget is a *share of a page*.
/// Measured on pages the construct actually covers, and at sizes a document
/// has:
///
/// | Page | `rotate` |
/// | --- | ---: |
/// | two triangles in a corner of 64 pt | 2.81% |
/// | the same two triangles on 595 pt | 0.03% |
/// | 11-point text filling 200 pt | 7.74% |
/// | 11-point text filling 595 pt | **8.77%** |
/// | 11-point text filling 842 pt | **8.74%** |
/// | diagonal edges covering 595 pt | 23.52% |
/// | a tiling pattern off the grid, 64 pt | 22.05% |
///
/// **A page of text costs 8.8% and the figure is stable across page sizes** —
/// which the corner fixture could not show, because its cost fell with the
/// page while a real document's text does not. So two percent was not
/// slightly tight, it was out by a factor of four, and every text-heavy
/// document in the corpus was failing this relation for arithmetic. That is
/// the one thing a budget exists to prevent.
///
/// Ten percent is above the measured class and below the measured defects: the
/// tiling class is 22%, and a rotation applied to the geometry and not to the
/// clip moves whole regions. Fifteen corpus files still break it, from 10.9%
/// to 75.4%.
///
/// **What this raise does not have, and the last one did: a gap to sit in.**
/// One percent was sited where nothing sat — over 119 files the relation was
/// exact on 83 and the worst was 14%. A whole-corpus run on 5 September, with
/// every hold now carrying its own measurement, says that region is gone: of
/// 4 032 files that hold, 109 hold above 1% and 47 above 1.5%, and of the 181
/// that broke at two percent the smallest was 2.027% with no gap up to 4%. The
/// ablated constructs still leave one — 8.8% for text against 22% for the
/// pattern class — and that is the gap this figure sits in.
///
/// **And the cost is paid rather than waved away.** 166 files stop being
/// reported by this relation, 107 of them between three and ten percent. That
/// is why `ROTATE_WATCH` exists: the same measurement is judged a second time
/// at three percent and recorded as its own relation, so the population that
/// the wider budget stops failing is still counted and still ratcheted.
const ROTATE_BUDGET: f64 = 0.10;

/// The line the same measurement is *watched* against, which decides nothing.
///
/// **A budget wide enough to admit a page of text is too wide to see much,
/// and this is what stops that being a loss.** At ten percent the relation
/// breaks on 15 corpus files where two percent broke on 181, so 166 files
/// stop being reported — and 107 of those sit between three and ten percent,
/// which is a population worth knowing the size of even though no single one
/// of them is a defect.
///
/// So the same `moved of total` is judged twice and reported under two names.
/// `rotate` carries the budget and can fail a run; `rotate-tight` carries this
/// and cannot, because the runner compares every relation it is given by name
/// and the ratchet holds each one's count. A change that makes glyph edges
/// noisier moves `rotate-tight` long before it moves `rotate`, and a change
/// that turns the geometry without the clip moves both.
///
/// Three percent rather than the old two: two was below the constructs this
/// engine's own ablation measures — 2.81% for a page of diagonals on the
/// smallest page — so a watch line there would spend its life above the noise
/// it is watching.
const ROTATE_WATCH: f64 = 0.03;

/// What the watched judgement is called in the record.
const ROTATE_WATCH_NAME: &str = "rotate-tight";

/// A share of a page's pixels, for a relation's report.
#[allow(
    clippy::cast_precision_loss,
    reason = "a share of a page's pixels, reported to one figure"
)]
fn share(moved: u64, total: u64) -> f64 {
    moved as f64 / total.max(1) as f64
}

/// How far one channel may move before a pixel counts as different.
///
/// Eight levels of 255. Resampling moves an edge pixel by a lot and a flat area
/// by nothing, so a smaller threshold measures the anti-aliasing and a larger
/// one measures nothing.
const CHANNEL_TOLERANCE: i32 = 8;

/// One relation's *measurement*, before a budget is applied to it.
///
/// Separated from [`Relation`] because one measurement now answers two
/// questions. `rotate` is reported twice — once against the budget that
/// decides pass or fail, and once against a tighter line that decides nothing
/// and is watched — and rendering the page a second time to ask the second
/// question would be a waste and a lie: two renders can differ.
enum Measured {
    /// `moved` pixels of `total` were not the transposition.
    Moved(u64, u64),
    /// The comparison could not be made at all — a turn that did not
    /// transpose, a rewrite that would not reopen.
    Broke(String),
    /// It was not asked.
    Skipped(&'static str),
}

impl Measured {
    /// The verdict a budget draws from this measurement.
    fn judged(&self, budget: f64) -> Relation {
        match self {
            Measured::Moved(moved, total) => {
                if share(*moved, *total) <= budget {
                    Relation::Held(*moved, *total)
                } else {
                    Relation::Broke(format!(
                        "{moved} of {total} pixels ({:.1}%) are not the transposition, over a budget of {:.1}%",
                        share(*moved, *total) * 100.0,
                        budget * 100.0
                    ))
                }
            }
            Measured::Broke(detail) => Relation::Broke(detail.clone()),
            Measured::Skipped(why) => Relation::Skipped(why),
        }
    }
}

/// One relation's verdict, in the record's own words.
enum Relation {
    /// The relation held, and this is how far it was from not holding:
    /// the pixels that moved, of the pixels compared.
    ///
    /// **A hold carries its measurement because the budgets are sited from
    /// the population and not from a principle.** `ROTATE_BUDGET`'s own
    /// comment sites two percent against a distribution — exact on 83 files
    /// of 119, 0.29 % at the ninetieth percentile — and that distribution
    /// came from a run somebody instrumented by hand, because a record that
    /// says only `held` throws the ninety-eight percent away and keeps the
    /// tail. Re-siting a budget then has nothing to re-site against. Two
    /// files that both held, one at 0 % and one at 1.9 %, are not the same
    /// observation and the record now says so.
    Held(u64, u64),
    /// It did not, and this is what was measured.
    Broke(String),
    /// It could not be asked — an empty page, a page too large to render
    /// twice, a rewrite that would not reopen.
    Skipped(&'static str),
}

impl Relation {
    fn print(&self, out: &mut dyn std::io::Write, name: &str) {
        match self {
            Relation::Held(moved, total) => say!(out, "meta {name} held {moved} of {total}"),
            Relation::Broke(detail) => say!(out, "meta {name} broke {}", one_line(detail)),
            Relation::Skipped(why) => say!(out, "meta {name} skipped {why}"),
        }
    }
}

/// The three relations, checked in this process.
///
/// **In-process on purpose**: the design says no image leaves the child, and it
/// is not squeamishness. A relation checked by writing two bitmaps and diffing
/// them elsewhere would need somewhere to write four thousand pairs of them,
/// and would make the corpus run depend on a comparator outside the run.
///
/// Only the first page. Every relation costs at least one extra render and the
/// rotation and crop ones cost a save and a reopen as well, so asking every
/// page of a four-thousand-file corpus would turn the timeout into the thing
/// being measured. Asking the first page of every file costs 95 seconds over
/// 4 525 of them, which is what made deleting the budget gate affordable.
///
/// **There used to be a clock here, and deleting it is what this comment is
/// for.** `META_BUDGET_MS` declined the relations for any file that had
/// already spent 3 100 ms opening and rendering, on the reasoning that the
/// extra work risked the runner's twenty-second timeout and a timeout would
/// move the *pass* rate. The cost of that was stated in the same comment and
/// then paid every night: `compared` is the denominator of a ratcheted rate,
/// so a file near the line was asked on one run and declined on the next, and
/// the nightly corpus job failed for a week on ten regressions that were all
/// denominators moving under load rather than the engine changing.
///
/// Nothing deterministic could replace it, and that was measured rather than
/// assumed — `qpdf/numeric-and-string-2.pdf` is 16 KB with 22 objects and was
/// declined at 6.3 s, while its sibling `numeric-and-string-1.pdf`, 18 KB and
/// 15 objects, was admitted at 8.9 s. Cost does not predict time here.
///
/// So the gate is gone and the timeout is sixty seconds instead, which the old
/// comment considered and rejected because *"a longer timeout would change what
/// the pass rate means"*. It does, and the change was measured before it was
/// taken (4 525 files, 72 dpi, 4-5 September 2026): the whole corpus runs in
/// **95 seconds**, nothing times out, and every one of the twelve
/// corpus-and-relation counts goes **up or stays equal** — pdf.js `rotate` 838
/// compared to 840, `dpi` 944 to 948, veraPDF's ten-thousand-page
/// implementation-limit fixture finishing for the first time. The pass rate did
/// not fall; it rose by one.
///
/// What is left declining a relation is a property of the document — no pages,
/// encrypted, opened with a warning, a page too large to render twice — so
/// `compared` is a function of the corpus and not of the machine.
fn metamorphic(
    out: &mut dyn std::io::Write,
    marks: &mut Marks,
    doc: &Document,
    options: &Options,
    fonts: Option<&Arc<dyn FontProvider>>,
) {
    if doc.page_count() == 0 {
        for name in ["rotate", ROTATE_WATCH_NAME, "crop", "dpi"] {
            Relation::Skipped("the document has no pages").print(out, name);
        }
        return;
    }

    let render = RenderOptions {
        annotations: options.annotations,
        ..RenderOptions::at_dpi(options.dpi)
    };
    let Some(page) = doc.page(0) else {
        return;
    };
    let base = page.render(&render);
    // Each part of the phase marks its high-water mark, so a peak reached in
    // it says which part reached it: the render the relations compare with,
    // each relation's rewrite, reopen and render, and the doubled render. Each
    // starts from live memory alone ([`release_freed`]), so a part's peak is
    // its own memory and not what the parts before it left the allocator.
    marks.mark(out, "meta-base");
    // A page that came back empty is a page the relations cannot speak about:
    // every one of them holds trivially over nothing.
    if base.width == 0 || base.height == 0 {
        for name in ["rotate", ROTATE_WATCH_NAME, "crop", "dpi"] {
            Relation::Skipped("the page rendered to nothing").print(out, name);
        }
        return;
    }

    // **The two relations that rewrite are asked only of a document this
    // engine read cleanly**, which is the strict pass's own eligibility and is
    // borrowed rather than reinvented. The reason is the relation's, not the
    // clock's: rotating or cropping a document means saving it and reading it
    // back, so over a file the reader had to *repair* the comparison is
    // between two repairs and not between two renders.
    //
    // It is also what stops a pathological file from eating the corpus
    // runner's budget. `pdfjs/test/pdfs/bug1980958.pdf` is 219 bytes, opens
    // through the rescan ladder with a synthesised root, renders its 10x10
    // page in under two seconds — and its rewrite does not come back at all:
    // three minutes in, `rotate` had not returned. Asking a relation of a
    // document whose structure the reader invented was the mistake; the
    // timeout was the symptom.
    match cleanly_read(doc) {
        None => {
            // A phase line before each: both rewrite and reopen the document,
            // which is several seconds of silence on a large file — and is
            // where a rewrite that does not terminate stops.
            say!(out, "phase meta-rotate");
            let turned = rotation(out, marks, doc, &base, &render, fonts);
            turned.judged(ROTATE_BUDGET).print(out, "rotate");
            turned.judged(ROTATE_WATCH).print(out, ROTATE_WATCH_NAME);
            say!(out, "phase meta-crop");
            cropping(out, marks, doc, &page, &base, &render, fonts).print(out, "crop");
        }
        Some(why) => {
            Relation::Skipped(why).print(out, "rotate");
            Relation::Skipped(why).print(out, ROTATE_WATCH_NAME);
            Relation::Skipped(why).print(out, "crop");
        }
    }
    // `dpi` rewrites nothing, so it is asked of every document that rendered.
    say!(out, "phase meta-dpi");
    resolution(out, marks, &page, &base, &render).print(out, "dpi");
}

/// One pixel of a bitmap, as three channels.
fn channels(bitmap: &Bitmap, x: u32, y: u32) -> (i32, i32, i32) {
    let at = (y as usize) * bitmap.stride + (x as usize) * bitmap.components();
    let p = bitmap.data.get(at..at + 3).unwrap_or(&[0, 0, 0]);
    (i32::from(p[0]), i32::from(p[1]), i32::from(p[2]))
}

fn differs(a: (i32, i32, i32), b: (i32, i32, i32)) -> bool {
    (a.0 - b.0).abs() > CHANNEL_TOLERANCE
        || (a.1 - b.1).abs() > CHANNEL_TOLERANCE
        || (a.2 - b.2).abs() > CHANNEL_TOLERANCE
}

/// **A page rotated a quarter-turn is the same page transposed.**
///
/// `/Rotate 90` turns the page clockwise, so the pixel at `(x, y)` of the
/// rotated render is the pixel at `(x, height - 1 - y)` of the original with
/// its axes swapped. Nothing about the content changes, so this is an equality
/// and not a budget — and it catches every place a rotation is applied to the
/// geometry and not to the clip, or to the text and not to the images.
fn rotation(
    out: &mut dyn std::io::Write,
    marks: &mut Marks,
    doc: &Document,
    base: &Bitmap,
    render: &RenderOptions,
    fonts: Option<&Arc<dyn FontProvider>>,
) -> Measured {
    let mut editor = doc.editor();
    if !editor.rotate_page(0, 90) {
        return Measured::Skipped("the page would not rotate");
    }
    let rewritten = editor.save(&WriteOptions::default());
    drop(editor);
    marks.mark(out, "meta-rotate-rewrite");
    let Ok(turned) = Document::open(rewritten) else {
        return Measured::Skipped("the rotated document would not reopen");
    };
    marks.mark(out, "meta-rotate-reopen");
    // **With the same faces**, and this is not a detail. The relation compares
    // two renders of one document, so the two must be rendered under the same
    // conditions; reopening without the provider gave the rotated copy no way
    // to draw text that the original drew. Measured: 309 of pdf.js's 839 files
    // failed `rotate` under `--fonts` and 219 without it, and the difference
    // was entirely this line.
    let turned = match fonts {
        Some(provider) => turned.with_fonts(provider.clone()),
        None => turned,
    }
    .with_metric_matching(doc.metric_matching());
    let Some(page) = turned.page(0) else {
        return Measured::Skipped("the rotated document lost its page");
    };
    let rotated = page.render(render);
    marks.mark(out, "meta-rotate-render");

    if rotated.width != base.height || rotated.height != base.width {
        return Measured::Broke(format!(
            "{}x{} turned is {}x{} and not {}x{}",
            base.width, base.height, rotated.width, rotated.height, base.height, base.width
        ));
    }
    let mut moved = 0u64;
    for y in 0..rotated.height {
        for x in 0..rotated.width {
            let source = channels(base, y, base.height - 1 - x);
            if differs(channels(&rotated, x, y), source) {
                moved += 1;
            }
        }
    }
    Measured::Moved(moved, u64::from(rotated.width) * u64::from(rotated.height))
}

/// **A cropped render is the sub-rectangle of the full one** (ruling 5's tile
/// equality, generalised from a tile to the page box).
///
/// The crop box is the middle half of the page, in whole pixels at the scale
/// being rendered, so the comparison needs no resampling: every pixel of the
/// cropped render has a pixel of the full one it must equal exactly.
fn cropping(
    out: &mut dyn std::io::Write,
    marks: &mut Marks,
    doc: &Document,
    page: &Page,
    base: &Bitmap,
    render: &RenderOptions,
    fonts: Option<&Arc<dyn FontProvider>>,
) -> Relation {
    let (x0, y0, x1, y1) = page.crop_box();
    let (width, height) = (x1 - x0, y1 - y0);
    if !(width.is_finite() && height.is_finite()) || width < 4.0 || height < 4.0 {
        return Relation::Skipped("the page is too small to crop");
    }
    if page.rotation() != 0 {
        // A rotated page's crop box and its bitmap do not share an axis, and
        // the relation would be about this test's arithmetic rather than about
        // the engine. `rotate` already covers the turning.
        return Relation::Skipped("the page is already rotated");
    }

    // A quarter in from each edge, snapped to whole pixels at this scale so the
    // sub-rectangle lands on pixel boundaries. The box is in units of the
    // page's default user space, each `/UserUnit` points.
    let scale = render.scale * page.user_unit();
    let inset_x = ((width / 4.0) * scale).floor() / scale;
    let inset_y = ((height / 4.0) * scale).floor() / scale;
    if inset_x <= 0.0 || inset_y <= 0.0 {
        return Relation::Skipped("the page is too small to crop");
    }

    // From live memory alone: the rotated copy, its rewrite and its render
    // were freed as `rotation` returned, after its last mark, and what they
    // freed goes back before this rewrite starts, as before the doubled render
    // ([`doubled`]).
    release_freed();
    let mut editor = doc.editor();
    if !editor.set_crop_box(0, x0 + inset_x, y0 + inset_y, x1 - inset_x, y1 - inset_y) {
        return Relation::Skipped("the crop box would not be set");
    }
    let rewritten = editor.save(&WriteOptions::default());
    drop(editor);
    marks.mark(out, "meta-crop-rewrite");
    let Ok(cropped) = Document::open(rewritten) else {
        return Relation::Skipped("the cropped document would not reopen");
    };
    marks.mark(out, "meta-crop-reopen");
    // With the same faces, for `rotation`'s reason.
    let cropped = match fonts {
        Some(provider) => cropped.with_fonts(provider.clone()),
        None => cropped,
    }
    .with_metric_matching(doc.metric_matching());
    let Some(page) = cropped.page(0) else {
        return Relation::Skipped("the cropped document lost its page");
    };
    let small = page.render(render);
    marks.mark(out, "meta-crop-render");
    if small.width == 0 || small.height == 0 {
        return Relation::Skipped("the cropped page rendered to nothing");
    }

    // Where the cropped rectangle starts in the full render. `y` counts down a
    // bitmap and up a page, so the top of the crop is the *far* inset.
    let left = (inset_x * scale).round() as u32;
    let top = (inset_y * scale).round() as u32;
    if left + small.width > base.width || top + small.height > base.height {
        return Relation::Broke(format!(
            "a {}x{} crop at ({left}, {top}) does not fit a {}x{} page",
            small.width, small.height, base.width, base.height
        ));
    }

    let mut moved = 0u64;
    for y in 0..small.height {
        for x in 0..small.width {
            if differs(channels(&small, x, y), channels(base, left + x, top + y)) {
                moved += 1;
            }
        }
    }
    // **No budget, and that is a measurement rather than an oversight.** A crop
    // moves the page box and nothing else, so every pixel of the cropped render
    // has a pixel of the full one on the same sampling grid: over the first 119
    // files of the pdf.js corpus this relation was exact on all 119. Rotation
    // and resolution both change the grid and both need a budget; this does
    // not, and giving it one would hide the only kind of defect it can see.
    let total = u64::from(small.width) * u64::from(small.height);
    if moved == 0 {
        Relation::Held(0, total)
    } else {
        Relation::Broke(format!(
            "{moved} of {total} pixels of the crop are not the page under it"
        ))
    }
}

/// **A render at twice the resolution, halved, is the render at one.**
///
/// Within a budget, and this is the only one of the three that needs one:
/// resampling and anti-aliasing are not the same operation, so an edge pixel
/// legitimately lands somewhere between the two. What the relation catches is
/// a *grid* mistake — a half-pixel offset, an off-by-one in the page-to-device
/// transform, a rounding that only shows at one scale — and those move whole
/// regions rather than edges.
fn resolution(
    out: &mut dyn std::io::Write,
    marks: &mut Marks,
    page: &Page,
    base: &Bitmap,
    render: &RenderOptions,
) -> Relation {
    // A page big enough that rendering it twice over is the corpus runner's
    // whole budget is one this relation declines rather than times out on.
    if u64::from(base.width) * u64::from(base.height) > 4_000_000 {
        marks.mark(out, "meta-dpi");
        return Relation::Skipped("the page is too large to render twice");
    }
    let doubled = doubled(page, render);
    // Marked while the doubled render is held, so the reading holds its
    // canvas as resident rather than as the kernel's kept figure for memory
    // already unmapped, which is the one [`Marks`] says can fall short.
    marks.mark(out, "meta-dpi");
    // **The two renders round their own sizes outward, independently**, so the
    // doubled one can be a pixel short of twice the other: a page 1275.2 pixels
    // wide is 1276 at one scale and 2551 at two, and 2551 is not 2552. The
    // comparison runs over the region both grids cover rather than declining
    // the file — declining it was the first draft, and it declined every page
    // whose width was not a whole number of pixels.
    let across = base.width.min(doubled.width / 2);
    let down = base.height.min(doubled.height / 2);
    if across == 0 || down == 0 {
        return Relation::Skipped("the doubled render was scaled down");
    }

    let mut moved = 0u64;
    let total = u64::from(across) * u64::from(down);
    for y in 0..down {
        for x in 0..across {
            // The box filter: the four pixels of the doubled render that make
            // up this one.
            let mut sum = (0i32, 0i32, 0i32);
            for dy in 0..2 {
                for dx in 0..2 {
                    let p = channels(&doubled, x * 2 + dx, y * 2 + dy);
                    sum = (sum.0 + p.0, sum.1 + p.1, sum.2 + p.2);
                }
            }
            let filtered = (sum.0 / 4, sum.1 / 4, sum.2 / 4);
            if differs(filtered, channels(base, x, y)) {
                moved += 1;
            }
        }
    }
    if share(moved, total) <= DPI_BUDGET {
        Relation::Held(moved, total)
    } else {
        Relation::Broke(format!(
            "{moved} of {total} pixels ({:.1}%) differ, over a budget of {:.1}%",
            share(moved, total) * 100.0,
            DPI_BUDGET * 100.0
        ))
    }
}

/// The render at twice the scale that [`resolution`] compares, made from live
/// memory alone (MS-27).
///
/// What the relations before it freed goes back to the kernel first
/// ([`release_freed`]). Kept by the allocator, it decided the doubled render's
/// peak in their place: the render reused it where a freed block was large
/// enough for its canvas and added its canvas beside it where none was, so
/// the peak moved from run to run of one document with what the allocator
/// held. From live memory, the peak is the render's own canvas and work over
/// the document, the page and the render it is compared with.
fn doubled(page: &Page, render: &RenderOptions) -> Bitmap {
    release_freed();
    page.render(&RenderOptions {
        scale: render.scale * 2.0,
        ..render.clone()
    })
}

// ---- probe: the record one corpus child writes ---------------------------

/// The record's format version, bumped when a reader would misread the old
/// shape. The runner refuses a record whose version it does not know rather
/// than reading the fields it recognises and inventing the rest.
///
/// Version 6 adds `peak`: the child's own peak resident set. It is a bump
/// rather than a quiet new key because the runner *requires* the measurement —
/// a record without it makes the run incomplete — so a runner that read an
/// older child's record would call every corpus unmeasurable rather than
/// naming the stale binary.
///
/// Version 7 adds `time`: `time open` after `pages`, the span over opening the
/// document and counting its pages, and `time page <n> <micros>` after each
/// page's render, n counted from 1 as the progress line counts. Both are whole
/// microseconds, and both leave out the strict and metamorphic passes, which
/// `ms` still spans. A bump for `peak`'s reason: the spans are what a corpus's
/// time figures are made from, so a runner reading an older child's record as
/// this version would see files that timed nothing rather than a binary nobody
/// rebuilt.
const PROBE_VERSION: u32 = 7;

/// The `--fonts` value meaning "whatever faces this build carries".
const BUNDLED: &str = "bundled";

/// The `--fonts` value meaning "the faces this machine has installed".
const SYSTEM: &str = "system";

/// Whether this build carries the bundled faces: the twelve Liberation
/// faces and the four CJK ones.
///
/// Written into the record so a run cannot claim to have measured faces a
/// child did not have. It is a `cfg`, so it is the compiler's answer rather
/// than a flag anybody can pass.
const BUNDLED_FACES: bool = cfg!(feature = "bundled-fonts");

/// Whether this build carries the four CJK faces without the Liberation
/// set, which no corpus bar measures: the benchmark set's child is built so
/// (`tools/tpdf/Cargo.toml`), and its record says it, so the corpus runner
/// refuses it as it refuses any child that carries faces a run did not ask
/// for. A `bundled-fonts` build carries the CJK faces too and says that
/// instead.
const CJK_FACES: bool = cfg!(feature = "cjk-fonts");

/// This process's peak resident set in bytes, or `None` where the platform
/// will not say.
///
/// **Measured in the child rather than by a watcher over it**, which is the
/// whole reason this is here and not in `xtask`. A parent that samples a
/// child's memory sees whatever the scheduler let it see: a page allocated and
/// released between two samples is invisible, and the figure a run records
/// depends on how busy the machine was — which is the same defect as a timing
/// assertion, in a number that is supposed to outlive the machine. Both
/// branches below read a **high-water mark the kernel maintains**, so the
/// answer is the same however often anybody asks for it. On Linux the record
/// states it no lower than the largest of the probe's own readings, for the
/// reason [`Marks`] gives.
///
/// Where neither branch applies the caller omits the line rather than printing
/// a zero. The runner turns that omission into a `limits` entry, so a run that
/// could not measure says so and is refused as a bar; a silent zero would be a
/// ceiling nothing could ever exceed.
fn peak_bytes() -> Option<u64> {
    // Linux: a file read, and no FFI at all. `VmHWM` is the peak resident set
    // size the kernel has tracked since exec (`fs/proc/task_mmu.c`), written
    // in what the file calls `kB` and means KiB.
    #[cfg(target_os = "linux")]
    {
        status_bytes("VmHWM")
    }

    // Windows: `PeakWorkingSetSize` out of `PROCESS_MEMORY_COUNTERS`, which is
    // the same high-water mark under another name.
    //
    // **Hand-written rather than a `windows-sys` dependency**, and the reason
    // is this repository's own: `xtask`'s manifest says of its single
    // dependency "the one dependency, and it is a sibling rather than a third
    // party", and `tpdf` depends on nothing but `tinker-pdf`. Fifteen lines of
    // declaration against a crate graph is not a close call in a workspace
    // whose premise is that it implements its own primitives. `deny.toml` does
    // not forbid `windows-sys` — it is already in the graph under
    // `tempfile`/`proptest` — so this is a choice rather than a workaround.
    //
    // This and [`release_freed`]'s call are the CLI's only `unsafe`. Every
    // engine crate carries `#![forbid(unsafe_code)]`; the debug CLI does not,
    // and the engine stays as it was.
    #[cfg(windows)]
    {
        use std::ffi::c_void;

        /// `PROCESS_MEMORY_COUNTERS`, psapi.h. `#[repr(C)]` and the field
        /// order **are** the ABI; the names are ours. `cb` is the struct's own
        /// size, which is how this API versions itself: a caller that passes a
        /// smaller `cb` than the callee knows about gets the prefix it asked
        /// for, so an older Windows cannot overrun this allocation.
        #[repr(C)]
        #[derive(Default)]
        struct ProcessMemoryCounters {
            cb: u32,
            page_fault_count: u32,
            peak_working_set_size: usize,
            working_set_size: usize,
            quota_peak_paged_pool_usage: usize,
            quota_paged_pool_usage: usize,
            quota_peak_non_paged_pool_usage: usize,
            quota_non_paged_pool_usage: usize,
            pagefile_usage: usize,
            peak_pagefile_usage: usize,
        }

        // `K32GetProcessMemoryInfo` rather than psapi's `GetProcessMemoryInfo`:
        // the K32 name is exported from kernel32.dll itself on Windows 7 and
        // later, so no second import library is needed and there is no
        // psapi/psapi_version split to get wrong.
        #[link(name = "kernel32")]
        extern "system" {
            /// A pseudo-handle to the calling process. It needs no closing.
            fn GetCurrentProcess() -> *mut c_void;
            fn K32GetProcessMemoryInfo(
                process: *mut c_void,
                counters: *mut ProcessMemoryCounters,
                cb: u32,
            ) -> i32;
        }

        let mut counters = ProcessMemoryCounters {
            cb: u32::try_from(std::mem::size_of::<ProcessMemoryCounters>()).ok()?,
            ..Default::default()
        };
        // Safe because the pointer is to a live, fully initialised local of
        // exactly the type and size named in `cb`, the handle is the process
        // pseudo-handle, and the callee writes no further than `cb` bytes.
        let ok = unsafe {
            K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, counters.cb) != 0
        };
        // A zero return is a failure and is reported as "no measurement",
        // never as a peak of zero.
        ok.then_some(counters.peak_working_set_size as u64)
    }

    // Everywhere else — macOS and the two wasm targets among them — there is
    // no answer this build is willing to invent, and the runner is told by the
    // absence of the line rather than by a number that means nothing.
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        None
    }
}

/// A field of `/proc/self/status` in bytes, from the KiB the file states it
/// in, or `None` where the field is absent or does not parse.
///
/// The one parser [`peak_bytes`], the phase marks and the file-backed share
/// read the status file through: the file says `kB` and means KiB.
#[cfg_attr(
    not(target_os = "linux"),
    allow(
        dead_code,
        reason = "only Linux has the file; the test reads it on every platform"
    )
)]
fn status_field(status: &str, field: &str) -> Option<u64> {
    let kib: u64 = status
        .lines()
        .find_map(|line| line.strip_prefix(field)?.strip_prefix(':'))?
        .split_whitespace()
        .next()?
        .parse()
        .ok()?;
    kib.checked_mul(1024)
}

/// `field` of this process's `/proc/self/status`, in bytes; `None` off Linux,
/// where there is no such file.
fn status_bytes(field: &str) -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        status_field(&std::fs::read_to_string("/proc/self/status").ok()?, field)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = field;
        None
    }
}

/// The high-water marks a probe reads as its parts end, and the largest of
/// them (MS-19, MS-27).
///
/// **The record's peak is the largest mark the probe read, where the kernel's
/// own figure reads lower.** A read of the status file states the resident
/// set as it is at that moment, but the kernel raises its kept high-water mark
/// only when memory is unmapped or released, from per-CPU counters it folds in
/// batches, so what it keeps can fall short of a peak a read already saw:
/// `VmHWM` read after a part had released its memory came back hundreds of
/// kilobytes under the reading taken as that part ended. A high-water mark
/// that falls is not one, so `peak` never reads under a mark.
#[derive(Debug, Default)]
struct Marks {
    /// The largest `VmHWM` read so far, in bytes; `None` until one is.
    highest: Option<u64>,
}

impl Marks {
    /// `hwm <phase> <bytes>`: the kernel's high-water mark as a part of the
    /// probe ends, so a report can say which part reached a file's peak.
    /// Omitted off Linux, as the file-backed share is.
    ///
    /// Then what the allocator holds free goes back to the kernel
    /// ([`release_freed`]), so the next part starts from live memory alone and
    /// what its mark adds is its own.
    fn mark(&mut self, out: &mut dyn std::io::Write, phase: &str) {
        if let Some(bytes) = status_bytes("VmHWM") {
            say!(out, "hwm {phase} {bytes}");
            self.read(bytes);
        }
        release_freed();
    }

    /// Keeps `bytes` if it is the largest reading yet.
    fn read(&mut self, bytes: u64) {
        self.highest = Some(self.highest.map_or(bytes, |highest| highest.max(bytes)));
    }

    /// The peak a record states: the platform's own figure, `measured`, or
    /// the largest mark where that reads higher; either alone where only one
    /// was read.
    fn peak(&self, measured: Option<u64>) -> Option<u64> {
        match (measured, self.highest) {
            (Some(measured), Some(highest)) => Some(measured.max(highest)),
            (measured, highest) => measured.or(highest),
        }
    }
}

/// Hands what the allocator holds free back to the kernel, so the part of the
/// probe that follows starts from live memory alone (MS-27).
///
/// **The platform allocator keeps what a part frees, and what it keeps stays
/// resident.** glibc's gives the top of its heap back only past a threshold it
/// raises as it goes, and never a free page below a live allocation, so what
/// a part leaves behind turns on where each of its allocations landed — and
/// that moves from run to run with the seeds the engine's hash maps draw and
/// with where the address space is laid out. A part that followed another
/// read whatever the allocator happened to keep beside its own memory: the
/// doubled render of a ten-thousand-page document reused a rewrite's freed
/// pages on one run and added its whole canvas on the next, and a one-page
/// document's doubled render sat on a heap top one run trimmed and the next
/// kept. `malloc_trim(3)` gives back the main heap's top and every whole free
/// page inside the heaps, and the probe allocates from the main heap alone on
/// its one thread, so a part's peak is its own memory over what the probe
/// still holds, whatever the parts before it freed and in whatever order.
///
/// glibc's alone: no other target here has the call or the marks, and there
/// this does nothing.
fn release_freed() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        extern "C" {
            /// `malloc_trim(3)`, glibc 2.8 and later: gives back the main
            /// heap's top beyond `pad` bytes and every whole free page inside
            /// each arena's heaps, and returns 1 if it released any.
            fn malloc_trim(pad: usize) -> i32;
        }
        // Safe because it takes a byte count and works on the allocator's own
        // free lists under the allocator's own locks: it releases only memory
        // no allocation holds, so nothing Rust can reach is touched.
        unsafe {
            malloc_trim(0);
        }
    }
}

/// The record's memory lines: `rss-file`, the file-backed part of the
/// resident set (`RssFile`), which tells the binary's own pages from what the
/// document cost, then `peak`, never under a mark the probe read ([`Marks`]).
/// Each omitted where the platform will not say.
fn print_peak(out: &mut dyn std::io::Write, marks: &Marks) {
    if let Some(bytes) = status_bytes("RssFile") {
        say!(out, "rss-file {bytes}");
    }
    if let Some(peak) = marks.peak(peak_bytes()) {
        say!(out, "peak {peak}");
    }
}

/// What the structure join reached, summed over the pages the probe rendered.
///
/// Three counts and never a rate: `matched` alone says nothing without the
/// characters beside it that the tree did not claim. The two kinds of unclaimed
/// character stay apart for the reason [`StructuredText`] keeps them apart —
/// untagged text is a producer that never marked it, and a marked run nothing
/// claims is a structure tree that lost track of it.
///
/// [`StructuredText`]: tinker_pdf::StructuredText
#[derive(Default)]
struct Join {
    matched: usize,
    orphans: usize,
    unmarked: usize,
}

impl Join {
    fn add(&mut self, tree: &StructureTree, index: u32, page: &Page) {
        let structured = tree.text_for_page(index, &page.text());
        self.matched += structured.matched;
        self.orphans += structured.orphans;
        self.unmarked += structured.unmarked;
    }
}

/// Opens and renders one file at a time, writing a record per file.
///
/// Never returns `Err` for anything the file did: the runner reads outcomes
/// from the record, and reserves the exit code for "this process did not
/// finish", which is the one thing a record cannot say about itself.
fn probe(options: &Options) -> Result<(), String> {
    // Before the font provider, so the answer does not depend on a `--fonts`
    // path being resolvable: the question is what this binary writes, and it
    // writes the same version whatever faces it was pointed at.
    if options.record_version {
        println!("probe {PROBE_VERSION}");
        return Ok(());
    }
    let fonts = options.font_provider()?;
    for path in &options.files {
        probe_one(options, path, fonts.as_ref());
    }
    Ok(())
}

fn probe_one(options: &Options, path: &str, fonts: Option<&Arc<dyn FontProvider>>) {
    probe_to(&mut std::io::stdout().lock(), options, path, fonts);
}

/// [`probe_one`]'s record, written to `out`.
///
/// Stdout's lock in a run, which is line-buffered, so each line reaches the
/// capture file as it is written; a buffer in a test, which reads it back.
fn probe_to(
    out: &mut dyn std::io::Write,
    options: &Options,
    path: &str,
    fonts: Option<&Arc<dyn FontProvider>>,
) {
    let started = std::time::Instant::now();
    say!(out, "probe {PROBE_VERSION}");
    say!(out, "file {path}");

    // `phase` lines are the corpus runner's progress signal, and the reason
    // they work needs no protocol: Rust's stdout is a `LineWriter`, so each
    // one reaches the capture file when it is printed. A child killed at the
    // timeout having printed nothing for half of it was not making progress,
    // and the runner reports that as `stalled` rather than as a slow file.
    // `parse_record` ignores keys it does not know, so these cost an older
    // runner nothing.
    say!(out, "phase open");
    // **The open-and-count span**, printed as `time open` once the pages are
    // counted. It starts after the read, which measures the runner's disk
    // rather than the engine, and it holds `Document::open`, the faces, the
    // authentication and the first `page_count` -- the ladder, the producer
    // and every line printed between them stay outside. A file that does not
    // open has no span: its failure is a result, and its time stays in `ms`.
    let opened = read_file(path).and_then(|bytes| {
        let clock = std::time::Instant::now();
        let doc = open_bytes(
            path,
            bytes,
            options.password.as_deref(),
            fonts,
            options.metric_matching,
        )?;
        Ok((doc, clock.elapsed()))
    });
    let (doc, opening) = match opened {
        Ok(opened) => opened,
        Err(message) => {
            // On one line, and last but for the sentinel, so a reason
            // containing anything at all cannot be mistaken for another key.
            say!(out, "opened no {}", one_line(&message));
            // Said in its own words rather than left out: a record that simply
            // omits the strict pass reads as a child that skipped it, and "the
            // file did not open" is a different fact from "this build does not
            // run the pass".
            say!(out, "strict ineligible the file did not open");
            print_peak(out, &Marks::default());
            say!(out, "ms {}", started.elapsed().as_millis());
            say!(out, "done");
            return;
        }
    };

    say!(out, "opened yes");
    if BUNDLED_FACES {
        say!(out, "build bundled-fonts");
    } else if CJK_FACES {
        say!(out, "build cjk-fonts");
    }
    say!(out, "ladder {:?}", doc.ladder_level());

    // **Who wrote the file, when the file says.** The production corpus's
    // whole argument is that its documents were emitted by real producers for
    // real readers, and a failure there is worth nothing until it can be
    // attributed to one of them: "eleven files fail" is a number, and "eleven
    // files fail and nine of them came out of the same generator" is a lead.
    //
    // On one line, through `one_line`, and never omitted for being empty --
    // `(none stated)` is a producer string too, and the commonest one after
    // Adobe's in the SAFEDOCS sample. A file that states nothing is a
    // population, not a gap in the data.
    let producer = doc.metadata().producer.unwrap_or_default();
    let producer = producer.trim();
    say!(
        out,
        "producer {}",
        if producer.is_empty() {
            "(none stated)".to_string()
        } else {
            one_line(producer)
        }
    );

    let counting = std::time::Instant::now();
    let pages = doc.page_count();
    let counting = counting.elapsed();
    say!(out, "pages {pages}");
    say!(
        out,
        "time open {}",
        opening.saturating_add(counting).as_micros()
    );
    let mut marks = Marks::default();
    marks.mark(out, "open");

    // Counted by kind rather than listed: a damaged file can emit tens of
    // thousands of warnings, and the report wants to know which kinds a
    // corpus produces, not to carry every instance of them.
    let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
    for warning in doc.warnings() {
        *kinds
            .entry(format!("cos:{}", cos_warning_label(&warning)))
            .or_default() += 1;
    }

    for capability in capabilities(doc.cos()) {
        say!(out, "cap {capability}");
    }

    // Bound once, outside the page loop. `Document::structure()` re-walks
    // `/StructTreeRoot` on every call, so asking per page would make an
    // N-page document cost N walks of a tree that did not change.
    let tree = doc.structure();
    match &tree {
        Some(tree) => say!(
            out,
            "tagged tree yes elements {} content {} objects {}",
            tree.element_count(),
            tree.content_count(),
            tree.object_count()
        ),
        // Its own line rather than an omission: a record with no `tagged` key
        // at all is one from a child that did not look, and that is a
        // different fact from a document with no structure tree.
        None => say!(out, "tagged tree no"),
    }
    marks.mark(out, "scan");

    let render = RenderOptions {
        annotations: options.annotations,
        ..RenderOptions::at_dpi(options.dpi)
    };
    say!(out, "phase render");
    let mut rendered = 0u32;
    let mut join = Join::default();
    let mut fonts_listed = false;
    for index in options.pages(&doc) {
        // With `--stages` the lookup is a stage of its own, announced and
        // timed, since the walk to a page is work a render waits on.
        let page = if options.stages {
            say!(out, "phase lookup");
            let clock = std::time::Instant::now();
            let page = doc.page(index);
            say!(out, "time lookup {}", clock.elapsed().as_micros());
            page
        } else {
            doc.page(index)
        };
        let Some(page) = page else {
            continue;
        };
        // Only where there is a tree to join to. Text extraction is cheap
        // beside rendering, but it is not free, and on the 3 800-odd corpus
        // files carrying no structure tree it would measure nothing. Announced,
        // so a child killed inside a join is not read as one inside the page
        // before it.
        if let Some(tree) = &tree {
            say!(out, "phase join {}/{pages}", index + 1);
            join.add(tree, index, &page);
        }
        // Before the page rather than after it, so the line names the page
        // being worked on when a kill arrives rather than the last one that
        // finished. The runner never reads the number, only the fact that the
        // capture file grew; the number is for whoever reads the report.
        say!(out, "page {}/{pages}", index + 1);
        let warnings = if options.stages {
            stages(out, &doc, &page, &render, options, &mut fonts_listed)
        } else {
            // **A page's span**: the render and nothing else. The lookup
            // above is outside it, because today's walk to a page gathers
            // every leaf before it, so on a long document the lookups grow
            // with the square of its pages and would be most of what a span
            // measured; so are the structure join and the progress line.
            let clock = std::time::Instant::now();
            let bitmap = page.render(&render);
            let micros = clock.elapsed().as_micros();
            say!(out, "time page {} {micros}", index + 1);
            bitmap.warnings
        };
        // Ruling 2's definition, and the one the ratchet counts: a bitmap
        // came back. A page rendered with a JBIG2 placeholder on it rendered.
        rendered += 1;
        for warning in &warnings {
            *kinds
                .entry(format!("render:{}", render_warning_label(warning)))
                .or_default() += 1;
        }
    }
    say!(out, "rendered {rendered}");
    if tree.is_some() {
        say!(
            out,
            "tagged chars matched {} orphans {} unmarked {}",
            join.matched,
            join.orphans,
            join.unmarked
        );
    }
    marks.mark(out, "render");

    // What this document costs to work on, as properties of the document.
    //
    // Reported rather than acted on. It was measured so that the metamorphic
    // gate could stop being a clock, and the measurement said it could not:
    // bytes, objects and pixels do not predict the time a file takes, which is
    // why the gate was deleted rather than replaced. The three numbers stay
    // because a per-file report of what a corpus costs is worth having on its
    // own, and because the next reader deserves the evidence rather than the
    // conclusion.
    let bytes = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let objects = doc.cos().xref().len();
    let pixels = doc.page(0).map_or(0u64, |page| {
        let (width, height) = page.size();
        let scale = f64::from(options.dpi as f32) / 72.0;
        let w = (width * scale).abs().ceil().max(0.0);
        let h = (height * scale).abs().ceil().max(0.0);
        if w.is_finite() && h.is_finite() {
            (w as u64) * (h as u64)
        } else {
            0
        }
    });
    say!(out, "cost bytes {bytes} objects {objects} pixels {pixels}");

    say!(out, "phase strict");
    strict(out, &doc);
    marks.mark(out, "strict");
    metamorphic(out, &mut marks, &doc, options, fonts);
    marks.mark(out, "metamorphic");

    for (kind, count) in &kinds {
        say!(out, "warn {kind} {count}");
    }
    // Last of the measurements and after every phase, so it is the peak of the
    // whole file's work rather than of the part that had run when it was
    // asked. One file per process is what makes this a per-file number at all:
    // the runner spawns a child per path, so nothing another file allocated is
    // in this high-water mark.
    //
    // Omitted where the platform will not say. See [`peak_bytes`] for why that
    // is an omission rather than a zero.
    print_peak(out, &marks);
    say!(out, "ms {}", started.elapsed().as_millis());
    say!(out, "done");
}

/// Ruling 13's validator, over a **rewrite** of the file rather than over the
/// file itself.
///
/// The corpus is other people's documents, and the question the ratchet asks
/// is about *this writer*: given a document it could read cleanly, does it
/// produce a file that holds up to ISO 32000 read strictly. So the source is
/// re-serialised first and the verdict is passed on the result.
///
/// Only [`Tier::Structure`] is comparable that way, and the tier split is why:
/// a rewrite owns the header, the sections, the offsets and the extents
/// whatever it was handed, and inherits the page tree, the outline and the
/// resource dictionaries from its source. A `/Rect` written backwards in
/// somebody's 2003 invoice is reported here and belongs to the invoice.
///
/// A file that needed the leniency ladder to open is not eligible: its own
/// structure is already known to be damaged, so a rewrite of it says nothing
/// about the writer. An encrypted one is not eligible either, because without
/// the password the rewrite cannot carry its streams.
/// Why a document's own bytes cannot be trusted for a rewrite, or `None`.
///
/// One definition, used by the strict pass and by the metamorphic relations
/// that rewrite. Both are asking the same question — *is a rewrite of this
/// document a comparison or a repair?* — and two spellings of it would drift.
/// `--stages`: one page's render taken apart through announced stages, in
/// place of its one `page.render` (MS-20). Each stage is a `phase` line
/// before it and `time <stage> <micros>` after, so the stage a killed child
/// stopped in is the last one announced: `fonts` (the document's, once),
/// `images` (the decode without the conversion a render adds), `record` (the
/// page's display list), `draw` (the list rendered, annotations off) and
/// `annotations` (the same with them on, passed over after a cancelled
/// `draw`). A replay is the direct render byte for byte, so these are
/// `Page::render`'s own work taken apart.
///
/// Returns the warnings of the render whose annotations are the run's, which
/// the record counts as a page's.
fn stages(
    out: &mut dyn std::io::Write,
    doc: &Document,
    page: &tinker_pdf::Page,
    render: &RenderOptions,
    options: &Options,
    fonts_listed: &mut bool,
) -> Vec<tinker_pdf::RenderWarning> {
    if !*fonts_listed {
        *fonts_listed = true;
        say!(out, "phase fonts");
        let clock = std::time::Instant::now();
        let found = doc.fonts();
        let micros = clock.elapsed().as_micros();
        for font in &found {
            say!(
                out,
                "font {} {:?} {}",
                if font.name.is_empty() {
                    "(no /BaseFont)"
                } else {
                    font.name.as_str()
                },
                font.kind,
                match font.program {
                    Some(program) => format!("{:?}", program.key),
                    None => "not embedded".to_string(),
                }
            );
        }
        say!(out, "time fonts {micros}");
    }

    say!(out, "phase images");
    let clock = std::time::Instant::now();
    let images = page.images();
    let micros = clock.elapsed().as_micros();
    for image in &images {
        say!(out, "image {}", images::describe(image));
    }
    say!(out, "time images {micros}");

    say!(out, "phase record");
    let clock = std::time::Instant::now();
    let list = page.display_list();
    say!(out, "time record {}", clock.elapsed().as_micros());
    // A recording past its budget is not retained, and every render of it is
    // then a direct one, which the line says.
    say!(
        out,
        "list {} retained {}",
        list.len(),
        if list.is_retained() { "yes" } else { "no" }
    );

    let limit = options.stage_limit.map(std::time::Duration::from_secs);
    let mut drawn = Vec::new();
    for (stage, annotations) in [("draw", false), ("annotations", true)] {
        say!(out, "phase {stage}");
        let clock = std::time::Instant::now();
        let bitmap = within_limit(limit, |cancel| {
            list.render(&RenderOptions {
                annotations,
                stats: true,
                cancel,
                ..render.clone()
            })
        });
        say!(out, "time {stage} {}", clock.elapsed().as_micros());
        if let Some(stats) = &bitmap.stats {
            say!(out, "counts {stage} {stats:?}");
            if let Some(line) = most_decoded(doc.cos(), stage, stats) {
                say!(out, "{line}");
            }
        }
        let cancelled = bitmap
            .warnings
            .contains(&tinker_pdf::RenderWarning::Cancelled);
        if cancelled {
            say!(out, "cancelled {stage}");
        }
        if annotations == options.annotations || cancelled {
            drawn = bitmap.warnings;
        }
        if cancelled {
            break;
        }
    }
    drawn
}

/// Runs `stage` with a cancel token the probe cancels once `limit` has
/// passed, or with none where there is no limit; a limit of zero is
/// cancelled before the stage starts.
fn within_limit<T>(
    limit: Option<std::time::Duration>,
    stage: impl FnOnce(Option<tinker_pdf::CancelToken>) -> T,
) -> T {
    let Some(limit) = limit else {
        return stage(None);
    };
    let token = tinker_pdf::CancelToken::new();
    if limit.is_zero() {
        token.cancel();
        return stage(Some(token));
    }
    let (finished, waiting) = std::sync::mpsc::channel::<()>();
    let watcher = {
        let token = token.clone();
        std::thread::spawn(move || {
            if let Err(std::sync::mpsc::RecvTimeoutError::Timeout) = waiting.recv_timeout(limit) {
                token.cancel();
            }
        })
    };
    let out = stage(Some(token));
    let _ = finished.send(());
    let _ = watcher.join();
    out
}

fn cleanly_read(doc: &Document) -> Option<&'static str> {
    if doc.ladder_level() != LadderLevel::Trust {
        return Some("the file needed the leniency ladder to open");
    }
    if !doc.warnings().is_empty() {
        return Some("the file opened with warnings");
    }
    if doc.is_encrypted() {
        return Some("the file is encrypted");
    }
    None
}

fn strict(out: &mut dyn std::io::Write, doc: &Document) {
    if let Some(why) = cleanly_read(doc) {
        // With the repairs that made it so: objects load lazily, so a
        // leniency a page's drawing needed is a reason as much as one the open
        // needed, and a file that stops being eligible names what it started
        // needing rather than only that it did.
        let warnings = doc.warnings();
        if warnings.is_empty() {
            say!(out, "strict ineligible {why}");
        } else {
            say!(out, "strict ineligible {why}: {}", repairs(&warnings));
        }
        return;
    }

    say!(out, "strict eligible");
    let saved = doc.editor().save(&WriteOptions {
        mode: WriteMode::Rewrite,
        ..WriteOptions::default()
    });
    let Ok(again) = Document::open(saved) else {
        // Not an ineligibility: a rewrite this engine cannot re-open is the
        // worst defect on this axis, and filing it as "not measured" would
        // make the number go up by hiding it.
        say!(out, "strict structure 1");
        say!(out, "strict semantics 0");
        say!(out, "strict kind rewrite-did-not-open 1");
        return;
    };

    let defects = again.validate();
    let structure = defects
        .iter()
        .filter(|defect| defect.kind.tier() == Tier::Structure)
        .count();
    say!(out, "strict structure {structure}");
    say!(
        out,
        "strict semantics {}",
        defects.len().saturating_sub(structure)
    );
    // By kind rather than one line per defect: a damaged source can produce
    // thousands of the same finding, and the report wants to know which rules
    // a corpus breaks.
    for (kind, count) in tinker_pdf::kind_counts(&defects) {
        say!(out, "strict kind {kind} {count}");
    }
}

/// Anything that would break the one-record-per-line format, flattened.
/// The stream a stage decoded most, where it decoded one more than once: its
/// reference, how many times, and its dictionary on one line — what the
/// engine read of it, never its data — so a trace names the object a page
/// kept decoding, which the count alone cannot.
fn most_decoded(cos: &CosDocument, stage: &str, stats: &tinker_pdf::Stats) -> Option<String> {
    let reference = stats.most_decoded_stream?;
    if stats.most_decodes_of_one_stream < 2 {
        return None;
    }
    let described = match cos.get(reference) {
        Ok(object) => {
            let mut text = String::new();
            write_object(cos, &object, 0, &mut text);
            text.split_whitespace().collect::<Vec<_>>().join(" ")
        }
        Err(error) => format!("unreadable: {error:?}"),
    };
    Some(format!(
        "decoded {stage} {} {} {} times: {described}",
        reference.num, reference.gen, stats.most_decodes_of_one_stream
    ))
}

fn one_line(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .trim()
        .to_string()
}

/// A stable label per COS warning kind.
///
/// The variant name only: the payloads are byte offsets and object numbers,
/// which differ per file and would make every count one.
/// The repairs a document's warnings name, for a reason line: each kind once,
/// in the order it first arrived, with the object it was first raised on, and
/// at most [`REPAIRS_NAMED`] of them.
fn repairs(warnings: &[tinker_pdf::Warning]) -> String {
    let mut named: Vec<(String, Option<ObjRef>)> = Vec::new();
    for warning in warnings {
        let kind = repair_label(warning);
        if !named.iter().any(|(known, _)| *known == kind) {
            named.push((kind, warning.object));
        }
    }
    let mut shown: Vec<String> = named
        .iter()
        .take(REPAIRS_NAMED)
        .map(|(kind, object)| match object {
            Some(object) => format!("{kind} in object {} {}", object.num, object.gen),
            None => kind.clone(),
        })
        .collect();
    if named.len() > REPAIRS_NAMED {
        shown.push(format!("{} more", named.len() - REPAIRS_NAMED));
    }
    shown.join(", ")
}

/// How many kinds of repair a reason line names before it counts the rest.
const REPAIRS_NAMED: usize = 4;

/// A repair as a strict reason names it: its kind, and the variant the
/// kind carries where it carries one, so `Filter(AdlerMismatch)` says which
/// of the filters' leniencies a stream needed where `Filter` alone does not
/// (MS-22). No field's value is named, so two repairs of one kind are one.
fn repair_label(warning: &tinker_pdf::Warning) -> String {
    variant_names(&format!("{:?}", warning.kind))
}

/// The variant names at the head of a `Debug` rendering: the outer one, and
/// inside its parentheses the next where one begins there.
fn variant_names(debug: &str) -> String {
    let name: String = debug
        .chars()
        .take_while(char::is_ascii_alphanumeric)
        .collect();
    if name.is_empty() {
        return "Unknown".to_string();
    }
    match debug[name.len()..].strip_prefix('(') {
        Some(inner) if inner.starts_with(|c: char| c.is_ascii_uppercase()) => {
            format!("{name}({})", variant_names(inner))
        }
        _ => name,
    }
}

fn cos_warning_label(warning: &tinker_pdf::Warning) -> String {
    let debug = format!("{:?}", warning.kind);
    debug
        .split(|c: char| !c.is_ascii_alphanumeric())
        .next()
        .unwrap_or("Unknown")
        .to_string()
}

/// A stable label per render warning.
///
/// Spelled out rather than derived from `Debug`, because two of these carry
/// the payload that matters: which codec was refused and which shading type
/// was skipped are the hit-rate table's whole content, and a label that
/// dropped them would count every unsupported image together.
fn render_warning_label(warning: &tinker_pdf::RenderWarning) -> String {
    use tinker_pdf::RenderWarning as W;
    match warning {
        W::UnsupportedImage { codec } => format!("UnsupportedImage({codec})"),
        W::DamagedImage { reason, .. } => format!("DamagedImage({reason})"),
        W::ReducedImage { factor, .. } => format!("ReducedImage({factor})"),
        W::RepairedColorSpace { reason, .. } => format!("RepairedColorSpace({reason})"),
        W::PageScaledDown { .. } => "PageScaledDown".to_string(),
        W::EmptyTextClip => "EmptyTextClip".to_string(),
        W::UnreadableFont => "UnreadableFont".to_string(),
        W::UnsupportedShading { kind } => format!("UnsupportedShading({kind})"),
        W::UnsupportedPattern { .. } => "UnsupportedPattern".to_string(),
        W::HiddenOptionalContent { .. } => "HiddenOptionalContent".to_string(),
        W::UnreadableLayerConfiguration { .. } => "UnreadableLayerConfiguration".to_string(),
        W::GroupBudgetSpent { .. } => "GroupBudgetSpent".to_string(),
        W::RecursiveContent => "RecursiveContent".to_string(),
        W::DeviceParametersSpent => "DeviceParametersSpent".to_string(),
        W::UnsupportedHalftone { kind, reason } => format!("UnsupportedHalftone({kind}, {reason})"),
        W::NestedBudgetSpent => "NestedBudgetSpent".to_string(),
        W::NestedTooDeep => "NestedTooDeep".to_string(),
        W::ApproximatedGroupBlend => "ApproximatedGroupBlend".to_string(),
        W::Cancelled => "Cancelled".to_string(),
        W::RegionClamped { .. } => "RegionClamped".to_string(),
        W::LockedLayer { .. } => "LockedLayer".to_string(),
        W::PlatesCapped { .. } => "PlatesCapped".to_string(),
        W::ProofUnavailable { .. } => "ProofUnavailable".to_string(),
        W::UnhintedFont { reason, .. } => format!("UnhintedFont({reason})"),
        W::ScriptNotDrawn { script, .. } => format!("ScriptNotDrawn({script})"),
        W::UndrawnArtwork { reason, .. } => format!("UndrawnArtwork({reason})"),
        W::IncompleteArtwork { reason, .. } => format!("IncompleteArtwork({reason})"),
        W::ChangedArtwork { .. } => "ChangedArtwork".to_string(),
        W::LabGroup => "LabGroup".to_string(),
    }
}

/// What a file would need in order to render fully, read from its objects.
///
/// From the object graph rather than from the render warnings, and the
/// difference is the point of the table. A warning says "a page that was
/// rendered wanted JBIG2"; this says "the file contains JBIG2", which is the
/// question gaps 17 and 18 are asking. They differ for every file whose
/// JBIG2 image sits on a page behind an optional-content group, inside an
/// unreferenced object, or on a page a truncated run never reached — and
/// scheduling work by the warning count would systematically undercount
/// exactly the features that are hardest to reach.
fn capabilities(cos: &CosDocument) -> BTreeSet<&'static str> {
    let mut found = BTreeSet::new();
    // The same, and this one was measured: `probe` over
    // `pdfjs/test/pdfs/bug1980958.pdf` took 61 seconds, all of it here, for a
    // 219-byte file that opens and renders in a twentieth of a second.
    for (number, entry) in cos.xref().iter() {
        let generation = match entry {
            XrefEntry::Offset { gen, .. } => gen,
            XrefEntry::InStream { .. } => 0,
            XrefEntry::Free { .. } => continue,
        };
        let Ok(object) = cos.get(ObjRef::new(number, generation)) else {
            continue;
        };
        scan_capabilities(cos, &object, 0, &mut found);
    }
    found
}

fn scan_capabilities(
    cos: &CosDocument,
    object: &Object,
    depth: u32,
    found: &mut BTreeSet<&'static str>,
) {
    // The object graph is a graph rather than a tree, and a malformed file's
    // can cycle. Every capability this looks for sits within a few levels of
    // the object that owns it, so a bound costs nothing real.
    if depth > 8 {
        return;
    }
    match object {
        Object::Dict(dict) | Object::Stream(StreamObj { dict, .. }) => {
            scan_dict(cos, dict, depth, found);
        }
        Object::Array(items) => {
            for item in items {
                scan_capabilities(cos, item, depth + 1, found);
            }
        }
        _ => {}
    }
}

fn scan_dict(cos: &CosDocument, dict: &Dict, depth: u32, found: &mut BTreeSet<&'static str>) {
    for (key, value) in dict.iter() {
        let key = cos.name_bytes(*key).map(|b| b.to_vec()).unwrap_or_default();
        match key.as_slice() {
            b"Filter" | b"F" => {
                for name in filter_names(cos, value) {
                    match name.as_slice() {
                        b"JBIG2Decode" | b"JBIG2" => {
                            found.insert("jbig2");
                        }
                        b"JPXDecode" => {
                            found.insert("jpx");
                        }
                        _ => {}
                    }
                }
            }
            b"ColorSpace" | b"CS" => {
                // An `ICCBased` space names its profile in the second element
                // of an array (8.6.5.5). Counted because it is the highest
                // reachability in the engine — half the corpus's files carry a
                // profile — so the number is worth watching rather than
                // inferring from a warning that no longer fires.
                if names_iccbased(cos, value, depth) {
                    found.insert("iccbased");
                }
            }
            b"ByteRange" => {
                // 12.8.1: only a signature dictionary has one. Counted here
                // rather than inferred from a warning, because reading a
                // signature produces no warning when it succeeds — and the
                // number is what says whether the reader is still finding
                // them all.
                found.insert("signature");
            }
            b"ShadingType" => {
                // 8.7.4.5.5-8: types 4 to 7 are the mesh shadings, which is
                // exactly gap 10's scope. 1 to 3 are built.
                if let Some(4..=7) = value.as_int() {
                    found.insert("mesh-shading");
                }
            }
            b"Subtype" => {
                // 9.7.1: a composite font, the files a CJK fallback face is
                // for (`docs/design/fallback-faces.md`, FT-01).
                let subtype = cos.resolve(value);
                let named = subtype
                    .as_name()
                    .and_then(|name| cos.name_bytes(name))
                    .is_some_and(|name| &*name == b"Type0".as_slice());
                if named && is_unembedded_cjk(cos, dict) {
                    found.insert("cjk");
                }
            }
            _ => {}
        }
        scan_capabilities(cos, value, depth + 1, found);
    }
}

/// The orderings of the registry's CJK collections a substituted face is
/// read through (`docs/design/fallback-faces.md`): Adobe-Japan1, Adobe-GB1,
/// Adobe-CNS1, Adobe-Korea1 and Adobe-KR.
const CJK_ORDERINGS: [&[u8]; 5] = [b"Japan1", b"GB1", b"CNS1", b"Korea1", b"KR"];

/// Whether a `/Type0` font dictionary is a composite font a CJK fallback face
/// is for: its descendant — the first entry of `/DescendantFonts` (9.7.1) —
/// names in `/CIDSystemInfo` the registry `Adobe` and one of
/// [`CJK_ORDERINGS`], read as the font seam reads them, each a string or a
/// name; and that descendant's `/FontDescriptor` embeds no program, holding
/// no `/FontFile`, `/FontFile2` or `/FontFile3` reference (9.9). A font that
/// embeds one draws by it, and an `Identity` ordering is no collection.
fn is_unembedded_cjk(cos: &CosDocument, font: &Dict) -> bool {
    let descendants = cos.resolve_key(font, cos.intern(b"DescendantFonts"));
    let Some(first) = descendants.as_array().and_then(<[Object]>::first) else {
        return false;
    };
    let descendant = cos.resolve(first);
    let Some(descendant) = descendant.as_dict() else {
        return false;
    };
    let info = cos.resolve_key(descendant, cos.intern(b"CIDSystemInfo"));
    let Some(info) = info.as_dict() else {
        return false;
    };
    let text = |key: &[u8]| -> Option<Vec<u8>> {
        let value = cos.resolve_key(info, cos.intern(key));
        match value.as_ref() {
            Object::String(string) => Some(string.bytes.clone()),
            Object::Name(name) => cos.name_bytes(*name).map(|bytes| bytes.to_vec()),
            _ => None,
        }
    };
    if text(b"Registry").as_deref() != Some(b"Adobe".as_slice()) {
        return false;
    }
    let ordering = text(b"Ordering");
    if !ordering.is_some_and(|ordering| CJK_ORDERINGS.contains(&ordering.as_slice())) {
        return false;
    }
    let descriptor = cos.resolve_key(descendant, cos.intern(b"FontDescriptor"));
    let embeds = descriptor.as_dict().is_some_and(|descriptor| {
        [b"FontFile".as_slice(), b"FontFile2", b"FontFile3"]
            .into_iter()
            .any(|key| descriptor.get_ref(cos.intern(key)).is_some())
    });
    !embeds
}

/// Whether a `/ColorSpace` value names an `ICCBased` space.
///
/// The value may be the array itself, a reference to one, or a dictionary of
/// named spaces each of which is one — which is why this walks rather than
/// pattern-matching a single shape.
fn names_iccbased(cos: &CosDocument, value: &Object, depth: u32) -> bool {
    if depth > 8 {
        return false;
    }
    let resolved;
    let value = match value {
        Object::Ref(reference) => match cos.get(*reference) {
            Ok(object) => {
                resolved = object;
                &*resolved
            }
            Err(_) => return false,
        },
        other => other,
    };
    match value {
        Object::Array(items) => {
            let first = items
                .first()
                .and_then(Object::as_name)
                .and_then(|n| cos.name_bytes(n).map(|b| b.to_vec()));
            if first.as_deref() == Some(b"ICCBased") {
                return true;
            }
            items
                .iter()
                .any(|item| names_iccbased(cos, item, depth + 1))
        }
        Object::Dict(dict) => dict
            .iter()
            .any(|(_, entry)| names_iccbased(cos, entry, depth + 1)),
        _ => false,
    }
}

/// Every filter name a `/Filter` entry mentions, in either of 7.4's two
/// shapes, resolving one level of indirection.
fn filter_names(cos: &CosDocument, value: &Object) -> Vec<Vec<u8>> {
    let resolved;
    let value = match value {
        Object::Ref(reference) => match cos.get(*reference) {
            Ok(object) => {
                resolved = object;
                &*resolved
            }
            Err(_) => return Vec::new(),
        },
        other => other,
    };
    match value {
        Object::Name(name) => cos
            .name_bytes(*name)
            .map(|b| vec![b.to_vec()])
            .unwrap_or_default(),
        Object::Array(items) => items
            .iter()
            .filter_map(Object::as_name)
            .filter_map(|n| cos.name_bytes(n).map(|b| b.to_vec()))
            .collect(),
        _ => Vec::new(),
    }
}

// The validate-on-save helper's facade reading, compiled once for this
// crate's own test modules, each of which holds what it writes through
// `crate::written_support` (`docs/design/validate-on-save.md`). The CLI
// reaches the facade and nothing under it, which is what the reading names.
#[cfg(test)]
#[path = "../../../crates/tinker-pdf/tests/written_support/mod.rs"]
mod written_support;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::written_support::{authored, expecting, Expected};
    use tinker_pdf::{DocumentBuilder, ImageData, PdfString};

    /// The status file states its sizes in what it calls `kB` and means KiB;
    /// a field it does not state, or states as something else, is `None`
    /// rather than a zero, as a missing peak is.
    #[test]
    fn a_status_field_is_read_in_kib_and_a_missing_one_is_none() {
        let status = "Name:\ttpdf\nVmPeak:\t  20480 kB\nVmHWM:\t    1234 kB\n\
                      RssAnon:\t     900 kB\nRssFile:\t     334 kB\nVmHWMX:\t 7 kB\n";
        assert_eq!(status_field(status, "VmHWM"), Some(1234 * 1024));
        assert_eq!(status_field(status, "RssFile"), Some(334 * 1024));
        assert_eq!(status_field(status, "RssShmem"), None, "absent");
        assert_eq!(
            status_field("VmHWM:\tmany kB\n", "VmHWM"),
            None,
            "unparseable"
        );
        assert_eq!(
            status_field("VmHWMX:\t 7 kB\n", "VmHWM"),
            None,
            "another field"
        );
    }

    /// **A mark read lower than an earlier one lowers nothing** (MS-27): the
    /// record's peak is the platform's figure or the largest mark, whichever
    /// is higher, and either alone where only one was read.
    #[test]
    fn the_peak_is_never_under_a_mark_the_probe_read() {
        let mut marks = Marks::default();
        assert_eq!(marks.peak(None), None, "nothing read");
        assert_eq!(marks.peak(Some(5)), Some(5), "the platform's figure alone");
        marks.read(100);
        marks.read(80);
        assert_eq!(marks.highest, Some(100), "a lower reading keeps the higher");
        assert_eq!(
            marks.peak(Some(90)),
            Some(100),
            "the kernel's figure fell short"
        );
        assert_eq!(
            marks.peak(Some(120)),
            Some(120),
            "the kernel's figure rose past"
        );
        assert_eq!(marks.peak(None), Some(100), "the final read failed");
    }

    /// **A record states no peak under one of its own marks**: the line the
    /// runner keeps is no lower than any `hwm` the same child wrote before it.
    /// Off Linux a record has neither, and there is nothing to hold.
    #[test]
    fn a_record_states_no_peak_under_one_of_its_marks() {
        let mut builder = DocumentBuilder::new();
        builder.add_base_font(b"F0", b"Helvetica");
        builder.add_page(200.0, 100.0, |page| {
            page.text(b"F0", 12.0, 10.0, 50.0, "every part marked");
        });
        let bytes = builder.finish();
        authored("a page of text, every part marked", &bytes);
        let record = probe_record(&bytes, &["--dpi", "72"], "marks");
        let peak = record
            .iter()
            .find_map(|line| line.strip_prefix("peak "))
            .and_then(|bytes| bytes.parse::<u64>().ok());
        let marks: Vec<u64> = record
            .iter()
            .filter_map(|line| line.strip_prefix("hwm "))
            .filter_map(|rest| rest.split_whitespace().nth(1)?.parse().ok())
            .collect();
        if cfg!(target_os = "linux") {
            let peak = peak.expect("a Linux record states a peak");
            assert!(
                !marks.is_empty(),
                "a Linux record marks its parts: {record:?}"
            );
            for mark in &marks {
                assert!(peak >= *mark, "a peak of {peak} under a mark of {mark}");
            }
        } else {
            assert!(marks.is_empty(), "only Linux marks: {record:?}");
        }
    }

    /// **A page of another unit than a point is measured in points** (ISO
    /// 32000-1, Table 30): `info` gives its size on paper and says the unit
    /// its boxes are in, which a page in points has no need of, and the probe
    /// counts the pixels it renders and holds its turn, its crop — a box in
    /// the page's unit, a quarter in at whole pixels — and its doubled render
    /// to the page.
    #[test]
    fn a_page_of_another_unit_is_measured_in_points() {
        let page = |entries: &str| {
            file_of(&[
                b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
                b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
                format!(
                    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 60] {entries}\n\
                     /Contents 4 0 R >>"
                )
                .into_bytes(),
                stream_of(
                    "",
                    b"0.2 0.4 0.8 rg 12 8 70 40 re f 1 0 0 RG 3 w 20 10 m 80 50 l S",
                ),
            ])
        };
        let first = |bytes: &[u8]| {
            let doc = Document::open(bytes.to_vec()).expect("it opens");
            let lines = info_lines("a page", &doc);
            let line = lines.iter().find(|line| line.starts_with("  first page"));
            line.expect("the first page").clone()
        };
        assert_eq!(first(&page("")), "  first page  100 x 60 pt, rotated 0");
        let in_units = page("/UserUnit 2.5");
        assert_eq!(
            first(&in_units),
            "  first page  250 x 150 pt, rotated 0, in units of 2.5 pt"
        );

        let record = probe_record(&in_units, &["--dpi", "72"], "units");
        let cost = record.iter().find(|line| line.starts_with("cost "));
        let cost = cost.expect("the cost of the page");
        assert!(cost.ends_with(&format!(" pixels {}", 250 * 150)), "{cost}");
        for relation in ["rotate", "crop", "dpi"] {
            let held = format!("meta {relation} held ");
            assert!(
                record.iter().any(|line| line.starts_with(&held)),
                "{relation}: {record:#?}"
            );
        }
    }

    /// The probe's record of `bytes` under `args`, line by line, as the
    /// runner would read it from the capture file.
    fn probe_record(bytes: &[u8], args: &[&str], name: &str) -> Vec<String> {
        let path = std::env::temp_dir().join(format!("tpdf-{name}-{}.pdf", std::process::id()));
        std::fs::write(&path, bytes).expect("the fixture is written");
        let file = path.to_string_lossy().into_owned();
        let mut all: Vec<String> = args.iter().map(|arg| (*arg).to_string()).collect();
        all.push(file.clone());
        let options = Options::parse(&all).expect("the options parse");
        let mut out = Vec::new();
        probe_to(&mut out, &options, &file, None);
        let _ = std::fs::remove_file(&path);
        String::from_utf8(out)
            .expect("the record is text")
            .lines()
            .map(str::to_string)
            .collect()
    }

    /// A file of `objects`, numbered from 1, the first its catalog, with a
    /// cross-reference table stating each one's offset.
    pub(crate) fn file_of(objects: &[Vec<u8>]) -> Vec<u8> {
        let mut out = b"%PDF-1.7\n".to_vec();
        let mut offsets = Vec::new();
        for (at, body) in objects.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n", at + 1).as_bytes());
            out.extend_from_slice(body);
            out.extend_from_slice(b"\nendobj\n");
        }
        let table = out.len();
        let size = objects.len() + 1;
        out.extend_from_slice(format!("xref\n0 {size}\n0000000000 65535 f\r\n").as_bytes());
        for offset in offsets {
            out.extend_from_slice(format!("{offset:010} 00000 n\r\n").as_bytes());
        }
        out.extend_from_slice(
            format!("trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{table}\n%%EOF\n")
                .as_bytes(),
        );
        out
    }

    /// A stream object of `data`, its dictionary's other entries `entries`.
    pub(crate) fn stream_of(entries: &str, data: &[u8]) -> Vec<u8> {
        let mut out = format!("<< /Length {} {entries} >>\nstream\n", data.len()).into_bytes();
        out.extend_from_slice(data);
        out.extend_from_slice(b"\nendstream");
        out
    }

    /// A one-page file whose page shows a code in `font`, written verbatim as
    /// object 5, with `more` as objects 6 on: the page's content stream is
    /// object 4.
    fn font_file(font: &str, more: &[Vec<u8>]) -> Vec<u8> {
        let mut objects = vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] \
              /Resources << /Font << /F0 5 0 R >> >> /Contents 4 0 R >>"
                .to_vec(),
            stream_of("", b"BT /F0 12 Tf 10 50 Td <0022> Tj ET"),
            font.as_bytes().to_vec(),
        ];
        objects.extend(more.iter().cloned());
        file_of(&objects)
    }

    /// A Type 0 font over a `CIDFontType0` descendant (object 6) whose
    /// `/CIDSystemInfo` is `info` and whose descriptor (object 7) ends with
    /// `program`, both written verbatim, and `more` as objects 8 on.
    fn composite_file(info: &str, program: &str, more: &[Vec<u8>]) -> Vec<u8> {
        let mut objects = vec![
            format!(
                "<< /Type /Font /Subtype /CIDFontType0 /BaseFont /Census-CJK {info} \
                 /FontDescriptor 7 0 R /DW 1000 >>"
            )
            .into_bytes(),
            format!(
                "<< /Type /FontDescriptor /FontName /Census-CJK /Flags 4 \
                 /FontBBox [0 -120 1000 880] /ItalicAngle 0 /Ascent 880 /Descent -120 \
                 /CapHeight 740 /StemV 80{program} >>"
            )
            .into_bytes(),
        ];
        objects.extend(more.iter().cloned());
        font_file(
            "<< /Type /Font /Subtype /Type0 /BaseFont /Census-CJK /Encoding /Identity-H \
             /DescendantFonts [6 0 R] >>",
            &objects,
        )
    }

    /// The capabilities a record names.
    fn caps(record: &[String]) -> Vec<&str> {
        record
            .iter()
            .filter_map(|line| line.strip_prefix("cap "))
            .collect()
    }

    /// Whether the probe of `bytes` names the `cjk` capability.
    fn names_cjk(bytes: &[u8], name: &str) -> bool {
        let record = probe_record(bytes, &["--dpi", "72"], name);
        assert!(
            record.iter().any(|line| line == "opened yes"),
            "{name} opens: {record:?}"
        );
        caps(&record).contains(&"cjk")
    }

    /// **An unembedded CJK font is the `cjk` capability**
    /// (`docs/design/fallback-faces.md`, FT-01.5): a composite font whose
    /// descendant's `/CIDSystemInfo` reads `Adobe` and one of the registry's
    /// five CJK orderings, and whose descriptor embeds no program, prints
    /// `cap cjk` — each ordering, the entries as names as the seam reads them
    /// too, the dictionary behind a reference, no supplement, and a
    /// `/FontFile3` that is no reference. The same font embedding a program,
    /// an `Identity` ordering, another registry, a descendant naming no
    /// collection, and a simple font that embeds nothing do not.
    #[test]
    fn an_unembedded_cjk_font_is_the_cjk_capability() {
        let japan1 = "/CIDSystemInfo << /Registry (Adobe) /Ordering (Japan1) /Supplement 6 >>";
        assert!(names_cjk(&composite_file(japan1, "", &[]), "cjk-japan1"));
        for ordering in ["GB1", "CNS1", "Korea1", "KR"] {
            let info = format!(
                "/CIDSystemInfo << /Registry (Adobe) /Ordering ({ordering}) /Supplement 0 >>"
            );
            assert!(
                names_cjk(&composite_file(&info, "", &[]), &format!("cjk-{ordering}")),
                "{ordering}"
            );
        }
        let names = "/CIDSystemInfo << /Registry /Adobe /Ordering /Korea1 /Supplement 2 >>";
        assert!(names_cjk(&composite_file(names, "", &[]), "cjk-names"));
        let referenced = composite_file(
            "/CIDSystemInfo 8 0 R",
            "",
            &[b"<< /Registry (Adobe) /Ordering (CNS1) /Supplement 7 >>".to_vec()],
        );
        assert!(names_cjk(&referenced, "cjk-referenced"));
        let unsupplemented = "/CIDSystemInfo << /Registry (Adobe) /Ordering (GB1) >>";
        assert!(names_cjk(
            &composite_file(unsupplemented, "", &[]),
            "cjk-unsupplemented"
        ));
        assert!(names_cjk(
            &composite_file(japan1, " /FontFile3 null", &[]),
            "cjk-null-program"
        ));

        let embedded = composite_file(
            japan1,
            " /FontFile3 8 0 R",
            &[stream_of("/Subtype /CIDFontType0C", b"not a program")],
        );
        assert!(!names_cjk(&embedded, "cjk-embedded"), "embeds a program");
        let embedded_sfnt = composite_file(
            japan1,
            " /FontFile2 8 0 R",
            &[stream_of("", b"not a program")],
        );
        assert!(!names_cjk(&embedded_sfnt, "cjk-embedded-sfnt"));
        let identity = "/CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >>";
        assert!(!names_cjk(
            &composite_file(identity, "", &[]),
            "cjk-identity"
        ));
        let other = "/CIDSystemInfo << /Registry (Example) /Ordering (Japan1) /Supplement 0 >>";
        assert!(!names_cjk(&composite_file(other, "", &[]), "cjk-other"));
        assert!(!names_cjk(&composite_file("", "", &[]), "cjk-uncollected"));

        let simple = font_file(
            "<< /Type /Font /Subtype /TrueType /BaseFont /Census-Sans /FirstChar 34 \
             /LastChar 34 /Widths [500] /FontDescriptor 6 0 R >>",
            &[
                b"<< /Type /FontDescriptor /FontName /Census-Sans /Flags 32 \
                /FontBBox [0 -200 1000 800] /ItalicAngle 0 /Ascent 800 /Descent -200 \
                /CapHeight 700 /StemV 80 >>"
                    .to_vec(),
            ],
        );
        assert!(!names_cjk(&simple, "cjk-simple"), "a simple font");
    }

    /// The stage lines of a record, `phase <stage>` and `time <stage>`, in
    /// the order written.
    fn stage_lines(record: &[String]) -> Vec<String> {
        const STAGES: [&str; 6] = ["lookup", "fonts", "images", "record", "draw", "annotations"];
        record
            .iter()
            .filter_map(|line| {
                let mut words = line.split_whitespace();
                match (words.next(), words.next()) {
                    (Some(kind @ ("phase" | "time")), Some(stage)) if STAGES.contains(&stage) => {
                        Some(format!("{kind} {stage}"))
                    }
                    _ => None,
                }
            })
            .collect()
    }

    /// **Every stage is announced before it runs and timed after**, page by
    /// page, over a document with an embedded face, an image and an
    /// annotation on each page: the fonts once, then each page's images,
    /// recording, draw and annotations, with the font, image and `list`
    /// lines between, and a record ending as the probe's does without
    /// `--stages` — the same `rendered`, `warn` and relation lines.
    #[test]
    fn every_stage_is_announced_before_it_runs_and_timed_after() {
        let bytes = mixed_pages(2);
        let staged = probe_record(
            &bytes,
            &["--dpi", "72", "--stages", "--stage-limit", "600"],
            "stages",
        );
        let page = |fonts: bool| -> Vec<String> {
            ["lookup", "fonts", "images", "record", "draw", "annotations"]
                .into_iter()
                .filter(|stage| fonts || *stage != "fonts")
                .flat_map(|stage| [format!("phase {stage}"), format!("time {stage}")])
                .collect()
        };
        let mut expected = page(true);
        expected.extend(page(false));
        assert_eq!(stage_lines(&staged), expected, "{staged:#?}");

        let count = |prefix: &str| staged.iter().filter(|l| l.starts_with(prefix)).count();
        assert!(
            count("font ") >= 2,
            "the embedded face and Helvetica: {staged:#?}"
        );
        assert_eq!(count("image "), 2, "one image a page: {staged:#?}");
        assert_eq!(count("list "), 2, "one recording a page: {staged:#?}");
        assert_eq!(count("counts draw "), 2, "{staged:#?}");
        assert_eq!(count("cancelled "), 0, "nothing reached its limit");
        assert_eq!(staged.last().map(String::as_str), Some("done"));

        let plain = probe_record(&bytes, &["--dpi", "72"], "unstaged");
        let outcome = |record: &[String]| -> Vec<String> {
            record
                .iter()
                .filter(|l| {
                    l.starts_with("rendered ") || l.starts_with("warn ") || l.starts_with("meta ")
                })
                .cloned()
                .collect()
        };
        assert_eq!(outcome(&staged), outcome(&plain));
        assert!(
            outcome(&plain).iter().any(|l| l.starts_with("meta ")),
            "{plain:#?}"
        );
    }

    /// A stage past `--stage-limit` comes back `cancelled` with the counts it
    /// reached, and `annotations` is passed over after a cancelled `draw`.
    #[test]
    fn a_stage_past_its_limit_comes_back_cancelled_with_its_counts() {
        let record = probe_record(
            &mixed_pages(1),
            &["--dpi", "72", "--stages", "--stage-limit", "0"],
            "cancelled",
        );
        assert!(record.iter().any(|l| l == "cancelled draw"), "{record:#?}");
        assert!(
            record.iter().any(|l| l.starts_with("counts draw ")),
            "{record:#?}"
        );
        assert!(
            !record.iter().any(|l| l == "phase annotations"),
            "passed over after a cancelled draw: {record:#?}"
        );
        assert!(record.iter().any(|l| l == "rendered 1"), "{record:#?}");
        assert_eq!(record.last().map(String::as_str), Some("done"));
    }

    /// A stage that decoded a stream more than once names it, with its
    /// dictionary on one line; once, or nothing at all, is no finding.
    #[test]
    fn a_stream_decoded_more_than_once_is_named_with_its_dictionary() {
        let doc = document();
        let cos = doc.cos();
        let content = (1..cos.xref().len() as u32)
            .map(|number| ObjRef::new(number, 0))
            .find(|reference| matches!(cos.get(*reference).as_deref(), Ok(Object::Stream(_))))
            .expect("the page's content stream");
        let mut stats = tinker_pdf::Stats::default();
        assert_eq!(most_decoded(cos, "draw", &stats), None, "nothing decoded");
        stats.most_decoded_stream = Some(content);
        stats.most_decodes_of_one_stream = 1;
        assert_eq!(
            most_decoded(cos, "draw", &stats),
            None,
            "once is no finding"
        );
        stats.most_decodes_of_one_stream = 3;
        let line = most_decoded(cos, "draw", &stats).expect("a stream decoded thrice");
        assert!(
            line.starts_with(&format!("decoded draw {} 0 3 times: <<", content.num)),
            "{line}"
        );
        assert!(line.contains("/Length"), "its dictionary: {line}");
        assert!(!line.contains('\n') && !line.contains("  "), "{line:?}");
    }

    fn document() -> Document {
        let mut builder = DocumentBuilder::new();
        builder.add_base_font(b"F0", b"Helvetica");
        builder.set_info(b"Title", "a document");
        builder.add_page(200.0, 100.0, |page| {
            page.text(b"F0", 12.0, 10.0, 50.0, "hello");
        });
        let bytes = builder.finish();
        authored("a page of text with a title", &bytes);
        Document::open(bytes).expect("it opens")
    }

    /// A document of `count` pages, each doing a different amount of work.
    ///
    /// Unequal on purpose: a pool over pages that all cost the same tends to
    /// finish them in order anyway, and a test that cannot tell completion
    /// order from page order cannot catch a `render` that prints in the first.
    fn many_pages(count: u32) -> Document {
        let mut builder = DocumentBuilder::new();
        for page_number in 0..count {
            builder.add_page(60.0, 40.0, |page| {
                for n in 0..=page_number {
                    page.fill_rect(f64::from(n % 24), 1.0, 2.0, 2.0, 0.25);
                }
            });
        }
        let bytes = builder.finish();
        authored("pages of unequal work", &bytes);
        Document::open(bytes).expect("it opens")
    }

    /// An empty directory of this test's own, named after it.
    fn scratch(name: &str) -> String {
        crate::scratch::empty(&format!("render-{name}"))
    }

    fn render_options(dir: &str, jobs: &str) -> Options {
        Options::parse(&[
            "--out".to_string(),
            dir.to_string(),
            "--jobs".to_string(),
            jobs.to_string(),
            "doc.pdf".to_string(),
        ])
        .expect("parses")
    }

    /// `--jobs` changes the clock and nothing else.
    ///
    /// The pool's whole contract: `--jobs 8` renders the same pages to the
    /// same files and prints the same bytes as `--jobs 1`. Workers finish in
    /// whatever order the scheduler gives them, so the lines are buffered per
    /// page and ordered by page afterwards — the same reason `xtask`'s corpus
    /// pool sorts its results, that output which moves between runs is not
    /// diffable.
    ///
    /// Repeated, because one pooled run finishing in page order by luck is not
    /// evidence that it always would.
    #[test]
    fn jobs_changes_the_clock_and_not_one_byte_of_the_output() {
        let doc = many_pages(48);
        let dir = scratch("identical-output");

        let serial = render_walk(&render_options(&dir, "1"), &dir, "doc", &doc);
        assert_eq!(serial.len(), 48);
        assert!(
            serial.iter().all(Result::is_ok),
            "the serial baseline must itself succeed: {serial:?}"
        );
        // Page order absolutely, not merely stably: the first line names page
        // one and the last names page forty-eight.
        assert!(
            serial[0].as_ref().expect("page 1").contains("doc-0001.png"),
            "{:?}",
            serial[0]
        );
        assert!(
            serial[47]
                .as_ref()
                .expect("page 48")
                .contains("doc-0048.png"),
            "{:?}",
            serial[47]
        );

        for attempt in 0..5 {
            let pooled = render_walk(&render_options(&dir, "8"), &dir, "doc", &doc);
            assert_eq!(
                serial, pooled,
                "attempt {attempt}: `--jobs 8` must print exactly what `--jobs 1` printed"
            );
        }
    }

    /// **`tpdf render` renders on the facade's page walk.** At `--jobs 4`
    /// each page's render, counted, says one of the engine's pool's workers
    /// ran it and the caller did not, and at `--jobs 1` the one worker it
    /// starts; counting changes nothing a page prints or writes, and the
    /// pages come back in page order.
    #[test]
    fn render_goes_through_the_facades_page_walk() {
        let doc = many_pages(8);
        for jobs in ["4", "1"] {
            let dir = scratch(&format!("facade-walk-{jobs}"));
            let options = render_options(&dir, jobs);
            let walked = walk_to_files(&options, &dir, "doc", &doc, true);
            assert_eq!(walked.len(), 8, "--jobs {jobs}: every page");
            for (index, (report, stats)) in walked.iter().enumerate() {
                let stats = stats.expect("the walk counted");
                assert_eq!(
                    (stats.pool_items_on_workers, stats.pool_items_on_caller),
                    (1, 0),
                    "--jobs {jobs}: page {} ran on a worker of the pool",
                    index + 1
                );
                assert!(
                    report
                        .as_ref()
                        .is_ok_and(|lines| lines.contains(&format!("doc-{:04}.png", index + 1))),
                    "--jobs {jobs}: page {} in its place: {report:?}",
                    index + 1,
                );
            }
            let counted: Vec<Result<String, String>> =
                walked.into_iter().map(|(report, _)| report).collect();
            assert_eq!(
                counted,
                render_walk(&options, &dir, "doc", &doc),
                "--jobs {jobs}: counting changes nothing printed"
            );
        }
    }

    /// Liberation Serif, the face `bundled-fonts` carries, read from where the
    /// font crate vendors it, as `writing`'s tests read it.
    fn serif() -> Vec<u8> {
        let path = format!(
            "{}/../../crates/tinker-pdf-font/data/liberation/LiberationSerif-Regular.ttf",
            env!("CARGO_MANIFEST_DIR")
        );
        std::fs::read(path).expect("the vendored Liberation face")
    }

    /// `count` pages, no two alike and no two the same work, each drawing
    /// text in an embedded face, an image, anti-aliased edges and an
    /// annotation with an appearance stream, and naming a face it does not
    /// embed for one line, which `bundled-fonts` draws and the default build
    /// warns about.
    ///
    /// One font program and one image serve every page, because what threads
    /// rendering one document share is its objects. The pages differ so that
    /// a page written under another page's name is a different picture, and
    /// cost different amounts for the reason [`many_pages`] gives.
    fn mixed_pages(count: u32) -> Vec<u8> {
        let mut builder = DocumentBuilder::new();
        assert!(builder.add_embedded_font(b"F0", b"LiberationSerif", &serif()));
        builder.add_base_font(b"F1", b"Helvetica");
        let samples: Vec<u8> = (0..48u8).map(|n| n.wrapping_mul(53)).collect();
        assert!(builder.add_image(
            b"Im0",
            &ImageData::Rgb8 {
                width: 4,
                height: 4,
                data: &samples,
            }
        ));
        for n in 0..count {
            let step = f64::from(n);
            builder.add_page(90.0, 60.0, |page| {
                page.text(
                    b"F0",
                    11.0 + step % 4.0,
                    4.0,
                    44.0,
                    &format!("Page {}", n + 1),
                );
                page.text(b"F1", 7.0, 4.0, 33.0, "tinker-pdf");
                page.image(b"Im0", 52.0 + step % 3.0, 26.0, 31.0, 21.5);
                for k in 0..=n {
                    let k = f64::from(k);
                    page.fill_rect(
                        2.5 + k % 21.0 * 4.1,
                        3.3,
                        2.6,
                        7.0 + k % 5.0,
                        0.2 + k % 9.0 * 0.03,
                    );
                }
            });
        }

        let bytes = builder.finish();
        authored("pages of text, an image and squares", &bytes);
        let document = Document::open(bytes).expect("it opens");
        let mut editor = document.editor();
        for n in 0..count {
            let left = 40.0 + f64::from(n % 5);
            let mut square = Dict::new();
            square.insert(
                editor.intern(b"Type"),
                Object::Name(editor.intern(b"Annot")),
            );
            square.insert(
                editor.intern(b"Subtype"),
                Object::Name(editor.intern(b"Square")),
            );
            square.insert(
                editor.intern(b"Rect"),
                Object::Array(vec![
                    Object::Real(left),
                    Object::Real(8.5),
                    Object::Real(left + 40.0),
                    Object::Real(30.5),
                ]),
            );
            square.insert(
                editor.intern(b"C"),
                Object::Array(vec![
                    Object::Real(0.8),
                    Object::Real(0.1),
                    Object::Real(0.2),
                ]),
            );
            // 12.5.2: the print flag, so the page shows it on paper as well.
            square.insert(editor.intern(b"F"), Object::Int(4));
            assert!(
                editor.add_annotation(n, square).is_some(),
                "page {n} takes its annotation"
            );
        }
        let saved = editor.save(&WriteOptions::default());
        authored(
            "pages of text, an image, squares and an annotation each",
            &saved,
        );
        saved
    }

    /// What `tpdf render --out DIR --jobs N --quiet PATH` is given, parsed.
    fn render_into(out: &str, jobs: usize, path: &str) -> Options {
        Options::parse(&[
            "--out".to_string(),
            out.to_string(),
            "--jobs".to_string(),
            jobs.to_string(),
            "--quiet".to_string(),
            path.to_string(),
        ])
        .expect("parses")
    }

    /// Where two PNGs of one page part, in pixels: what the bytes of a
    /// compressed file cannot say.
    fn parted(mine: &[u8], theirs: &[u8]) -> String {
        let (Ok(mine), Ok(theirs)) = (Bitmap::from_png(mine), Bitmap::from_png(theirs)) else {
            return "one of the two does not decode as a PNG".to_string();
        };
        if (mine.width, mine.height, mine.format) != (theirs.width, theirs.height, theirs.format) {
            return format!(
                "a {}x{} {:?} picture against a {}x{} {:?} one",
                mine.width, mine.height, mine.format, theirs.width, theirs.height, theirs.format
            );
        }
        let components = mine.components();
        let pixels = mine
            .data
            .chunks(components)
            .zip(theirs.data.chunks(components));
        let (mut differing, mut worst, mut first) = (0usize, 0u8, None);
        for (at, (a, b)) in pixels.enumerate() {
            if a != b {
                differing += 1;
                for (x, y) in a.iter().zip(b) {
                    worst = worst.max(x.abs_diff(*y));
                }
                first.get_or_insert(at);
            }
        }
        let width = mine.width.max(1) as usize;
        match first {
            Some(at) => format!(
                "{differing} of {} pixels differ, worst component {worst} levels, first at ({}, {})",
                mine.data.len() / components.max(1),
                at % width,
                at / width
            ),
            None => "the same pixels, encoded differently".to_string(),
        }
    }

    /// **A9 for the CLI's walk: `tpdf render` at `--jobs` 2, 3, 4 and 7
    /// writes, byte for byte, the files `--jobs 1` writes.**
    ///
    /// [`jobs_changes_the_clock_and_not_one_byte_of_the_output`] holds what the
    /// pool prints, and both of its runs write into one directory, so the files
    /// of one run are overwritten by the next and never compared. Here each job
    /// count writes into a directory of its own and every file is read back.
    /// Through `run(&options, render)`, which is what `tpdf render` runs once
    /// its flags are parsed (the open, the walk, the encoder and the write),
    /// in-process, because no test here may spawn a program.
    ///
    /// `--jobs 1` goes through the same code as every other job count, so a
    /// defect keyed on a page's place in the queue rather than on the thread
    /// that draws it would write the same wrong bytes at every job count, and
    /// comparing job counts with each other could not see it. So one job's
    /// files are first held to each page drawn here, on the test's own
    /// thread, with the options `render` asks the facade for, through the same
    /// encoder; and the pages are first shown to draw differently without
    /// their annotations, the one option `render` sets besides the scale, so
    /// that a page handed other options is a different file.
    ///
    /// Twenty-three pages, which none of 2, 3, 4 and 7 divides.
    #[test]
    fn every_job_count_writes_the_bytes_one_job_writes() {
        const PAGES: u32 = 23;
        let bytes = mixed_pages(PAGES);
        let dir = scratch("every-job-count");
        let path = format!("{dir}/doc.pdf");
        std::fs::write(&path, &bytes).expect("the document is written");

        let written = |jobs: usize| -> BTreeMap<String, Vec<u8>> {
            let out = format!("{dir}/jobs-{jobs}");
            run(&render_into(&out, jobs, &path), render)
                .unwrap_or_else(|message| panic!("`--jobs {jobs}`: {message}"));
            std::fs::read_dir(&out)
                .expect("the directory it wrote")
                .map(|entry| {
                    let entry = entry.expect("an entry");
                    let png = std::fs::read(entry.path()).expect("a page it wrote");
                    (entry.file_name().to_string_lossy().into_owned(), png)
                })
                .collect()
        };

        let flags = render_into(&dir, 1, &path);
        let asked = RenderOptions {
            annotations: flags.annotations,
            ..RenderOptions::at_dpi(flags.dpi)
        };
        // Opened as `render` opens it, with its metric matching: in a
        // `bundled-fonts` build the annotations' text is drawn by a face the
        // build carries.
        let doc = Document::open(bytes)
            .expect("it opens")
            .with_metric_matching(flags.metric_matching);
        let first = doc.page(0).expect("a first page");
        let bare = RenderOptions {
            annotations: false,
            ..asked.clone()
        };
        assert!(
            first.render(&asked).data != first.render(&bare).data,
            "the annotations must show, or a page drawn without them is the same file"
        );
        let expected: BTreeMap<String, Vec<u8>> = (0..PAGES)
            .map(|index| {
                let bitmap = doc.page(index).expect("a page").render(&asked);
                let png = bitmap.to_png().expect("a picture");
                (format!("doc-{:04}.png", index + 1), png)
            })
            .collect();

        let one = written(1);
        assert_eq!(
            one.keys().collect::<Vec<_>>(),
            expected.keys().collect::<Vec<_>>(),
            "`--jobs 1` writes one file for every page, named for it"
        );
        for (name, png) in &expected {
            assert!(
                one[name] == *png,
                "`--jobs 1` wrote {name} as {} bytes, not the {} of the page drawn \
                 outside the pool: {}",
                one[name].len(),
                png.len(),
                parted(&one[name], png)
            );
        }

        for jobs in [2, 3, 4, 7] {
            let pooled = written(jobs);
            assert_eq!(
                pooled.keys().collect::<Vec<_>>(),
                one.keys().collect::<Vec<_>>(),
                "`--jobs {jobs}` writes the files `--jobs 1` writes"
            );
            for (name, png) in &one {
                assert!(
                    pooled[name] == *png,
                    "`--jobs {jobs}` wrote {name} as {} bytes, not the {} `--jobs 1` \
                     wrote: {}",
                    pooled[name].len(),
                    png.len(),
                    parted(&pooled[name], png)
                );
            }
        }

        // Kept when the test fails, for a person to look at.
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// One job unless asked, and a job count of zero is refused.
    ///
    /// The default matters as much as the parse: an existing invocation must
    /// not start spawning threads because a flag it never passes was added.
    /// Zero is an error rather than a clamp because `--jobs 0` is somebody
    /// asking for something, and a run that quietly did the opposite would be
    /// the wrong kind of forgiving.
    #[test]
    fn jobs_defaults_to_one_and_refuses_a_zero() {
        let unasked = Options::parse(&["a.pdf".to_string()]).expect("parses");
        assert_eq!(unasked.jobs, 1, "no flag, no threads");

        let asked = Options::parse(&["--jobs".to_string(), "4".to_string(), "a.pdf".to_string()])
            .expect("parses");
        assert_eq!(asked.jobs, 4);

        for raw in ["0", "-1", "some", ""] {
            let refused =
                Options::parse(&["--jobs".to_string(), raw.to_string(), "a.pdf".to_string()]);
            assert_eq!(
                refused.err().as_deref(),
                Some(format!("`--jobs {raw}` is not a positive number").as_str()),
                "`--jobs {raw}` must be refused"
            );
        }
    }

    /// **`--fonts system` is a provider, not a path** (FT-13.4): the word
    /// installs the host's provider over this machine's font directories,
    /// which reads nothing until a document asks for a face — so this test
    /// reads none of the machine's fonts — though no file or directory named
    /// `system` is beside it; the same name spelled as a path is a path, and
    /// there is none. The usage text says what the word means.
    #[test]
    fn fonts_system_is_a_provider_not_a_path() {
        let args = |list: &[&str]| -> Vec<String> { list.iter().map(|s| s.to_string()).collect() };
        assert!(!Path::new("system").exists(), "nothing of the name here");
        let system = Options::parse(&args(&["--fonts", "system", "a.pdf"])).expect("parses");
        let provider = system.font_provider().expect("not refused as a path");
        assert!(provider.is_some(), "a provider is installed");

        let path = Options::parse(&args(&["--fonts", "./system", "a.pdf"])).expect("parses");
        assert_eq!(
            path.font_provider().err().as_deref(),
            Some("--fonts ./system: no such file or directory"),
            "a path is still a path"
        );
        assert!(
            help().contains("--fonts system\n               the faces this machine has installed"),
            "the usage names the word"
        );
    }

    /// **`tpdf` asks for metric matching** (FT-14.6, ruling 23's H-147): a
    /// face drawn for a font the document does not embed is fitted, sheared,
    /// scaled and emboldened unless `--metric-matching off` says otherwise,
    /// and every document `prepared` hands a command carries the setting,
    /// with a provider and with none, since a `bundled-fonts` build
    /// substitutes with none. A value other than `on` or `off` is refused,
    /// and the usage text names both.
    #[test]
    fn tpdf_asks_for_metric_matching() {
        let args = |list: &[&str]| -> Vec<String> { list.iter().map(|s| s.to_string()).collect() };
        let default = Options::parse(&args(&["a.pdf"])).expect("parses");
        assert!(default.metric_matching, "on by default");
        let on = Options::parse(&args(&["--metric-matching", "on", "a.pdf"])).expect("parses");
        assert!(on.metric_matching);
        let off = Options::parse(&args(&["--metric-matching", "off", "a.pdf"])).expect("parses");
        assert!(!off.metric_matching);
        assert_eq!(
            Options::parse(&args(&["--metric-matching", "yes", "a.pdf"])).err(),
            Some("`--metric-matching yes` is not on or off".to_string())
        );
        assert!(help().contains("--metric-matching on|off\n               a face drawn for a font"));

        let mut builder = tinker_pdf::DocumentBuilder::new();
        builder.add_page(100.0, 100.0, |_| {});
        let bytes = builder.finish();
        let provider: Arc<dyn FontProvider> =
            Arc::new(tinker_pdf::SimpleFontProvider::new(Vec::new()));
        for fonts in [None, Some(&provider)] {
            for matching in [true, false] {
                let doc = Document::open(bytes.clone()).expect("it opens");
                let doc = prepared("a.pdf", doc, None, fonts, matching).expect("prepared");
                assert_eq!(
                    doc.metric_matching(),
                    matching,
                    "with a provider: {}",
                    fonts.is_some()
                );
            }
        }
    }

    /// **`--overprint` sets the switch and nothing else** (RC-03.4): parsed, it
    /// has `render` draw each page with `RenderOptions::simulate_overprint`
    /// and every other option as the same invocation without it does — at
    /// the default resolution and at one asked for, with annotations and
    /// without, counted or not; without it the switch is off. The usage text
    /// names it on `render`'s line and says what it does, and a writing
    /// command, which draws no page, refuses it.
    #[test]
    fn render_overprint_sets_the_switch_and_nothing_else() {
        let args = |list: &[&str]| -> Vec<String> { list.iter().map(|s| s.to_string()).collect() };
        for extra in [
            &[][..],
            &["--dpi", "72", "--no-annotations", "--jobs", "3"][..],
        ] {
            let mut without = args(extra);
            without.push("a.pdf".to_string());
            let mut with = args(&["--overprint"]);
            with.extend(without.iter().cloned());
            let plain = Options::parse(&without).expect("parses");
            let asked = Options::parse(&with).expect("parses");
            assert!(!plain.overprint && asked.overprint, "{extra:?}");
            assert_eq!(
                (&asked.files, asked.dpi, asked.jobs, asked.annotations),
                (&plain.files, plain.dpi, plain.jobs, plain.annotations),
                "{extra:?}: the rest of the invocation"
            );
            for counted in [false, true] {
                assert!(!plain.render_options(counted).simulate_overprint);
                let want = RenderOptions {
                    simulate_overprint: true,
                    ..plain.render_options(counted)
                };
                assert_eq!(
                    format!("{:?}", asked.render_options(counted)),
                    format!("{want:?}"),
                    "{extra:?}, counted {counted}: the switch and nothing else"
                );
            }
        }
        assert!(
            help().contains("[--jobs N] [--no-annotations] [--overprint]"),
            "render's line names it"
        );
        assert!(
            help().contains("--overprint  with render, each page drawn with overprint simulated"),
            "the options say what it does"
        );
        let rotating = Options::parse(&args(&[
            "a.pdf",
            "--by",
            "90",
            "--out",
            "b.pdf",
            "--overprint",
        ]))
        .expect("parses");
        assert_eq!(
            writing::rotate(&rotating).err().as_deref(),
            Some("rotate takes no --overprint")
        );
    }

    /// Plain text unless a format is asked for, and one format at most: two
    /// would be two documents on one stdout with nothing to split them by.
    #[test]
    fn text_takes_one_structured_format_or_none() {
        let args = |list: &[&str]| -> Vec<String> { list.iter().map(|s| s.to_string()).collect() };
        let plain = Options::parse(&args(&["a.pdf"])).expect("parses");
        assert_eq!(plain.format, None);
        for (flag, format) in [
            ("--json", TextFormat::Json),
            ("--xml", TextFormat::Xml),
            ("--html", TextFormat::Html),
        ] {
            let asked = Options::parse(&args(&[flag, "a.pdf"])).expect("parses");
            assert_eq!(asked.format, Some(format), "{flag}");
            let twice = Options::parse(&args(&[flag, flag, "a.pdf"])).expect("parses");
            assert_eq!(twice.format, Some(format), "{flag} twice is still {flag}");
        }
        assert_eq!(
            Options::parse(&args(&["--json", "--html", "a.pdf"]))
                .err()
                .as_deref(),
            Some("choose one of --json, --xml and --html")
        );
    }

    /// The stream's order unless another is asked for, by the names
    /// `ReadingOrder` gives them; neither another order nor tables combine
    /// with a structured format, which writes the stream's model, nor with
    /// each other.
    #[test]
    fn text_takes_an_order_or_tables_for_plain_text_only() {
        let args = |list: &[&str]| -> Vec<String> { list.iter().map(|s| s.to_string()).collect() };
        let plain = Options::parse(&args(&["a.pdf"])).expect("parses");
        assert_eq!((plain.order, plain.tables), (ReadingOrder::Stream, false));
        for (raw, order) in [
            ("stream", ReadingOrder::Stream),
            ("stated", ReadingOrder::Stated),
            ("inferred", ReadingOrder::Inferred),
        ] {
            let asked = Options::parse(&args(&["--order", raw, "a.pdf"])).expect("parses");
            assert_eq!(asked.order, order, "{raw}");
        }
        assert_eq!(
            Options::parse(&args(&["--order", "geometric", "a.pdf"]))
                .err()
                .as_deref(),
            Some("`--order geometric`: the orders are `stream`, `stated` and `inferred`")
        );
        assert!(
            Options::parse(&args(&["--tables", "a.pdf"]))
                .expect("parses")
                .tables
        );
        for refused in [
            &["--json", "--order", "inferred", "a.pdf"][..],
            &["--tables", "--html", "a.pdf"][..],
        ] {
            assert!(
                Options::parse(&args(refused))
                    .err()
                    .is_some_and(|e| e.contains("are for plain text")),
                "{refused:?}"
            );
        }
        // The stream's order named is the default, and combines with anything.
        assert!(Options::parse(&args(&["--json", "--order", "stream", "a.pdf"])).is_ok());
        assert_eq!(
            Options::parse(&args(&["--tables", "--order", "inferred", "a.pdf"]))
                .err()
                .as_deref(),
            Some("choose one of --order and --tables")
        );
        // `--regions` alone, or with the stream's order named; refused beside
        // another order and beside tables, as those two refuse each other,
        // and beside a structured format.
        assert!(
            Options::parse(&args(&["--regions", "a.pdf"]))
                .expect("parses")
                .regions
        );
        assert!(Options::parse(&args(&["--regions", "--order", "stream", "a.pdf"])).is_ok());
        for order in ["stated", "inferred"] {
            assert_eq!(
                Options::parse(&args(&["--regions", "--order", order, "a.pdf"]))
                    .err()
                    .as_deref(),
                Some("choose one of --order and --regions")
            );
        }
        assert_eq!(
            Options::parse(&args(&["--tables", "--regions", "a.pdf"]))
                .err()
                .as_deref(),
            Some("choose one of --tables and --regions")
        );
        assert!(Options::parse(&args(&["--regions", "--xml", "a.pdf"]))
            .err()
            .is_some_and(|e| e.contains("are for plain text")));
    }

    /// `--math` and the form a formula is written in, any other refused by
    /// name; a text of its own, refused beside every other and beside a
    /// structured format, and the usage names it.
    #[test]
    fn text_math_takes_a_form_and_refuses_the_other_texts() {
        let args = |list: &[&str]| -> Vec<String> { list.iter().map(|s| s.to_string()).collect() };
        let parsed = |list: &[&str]| Options::parse(&args(list));
        assert_eq!(parsed(&["a.pdf"]).expect("parses").math, None);
        for (raw, form) in [("mathml", MathForm::MathMl), ("latex", MathForm::Latex)] {
            let asked = parsed(&["--math", raw, "--order", "stream", "a.pdf"]).expect("parses");
            assert_eq!(asked.math, Some(form), "{raw}");
        }
        for (refused, message) in [
            (
                &["--math", "tex", "a.pdf"][..],
                "`--math tex`: the forms are `mathml` and `latex`",
            ),
            (&["a.pdf", "--math"][..], "`--math` needs a value"),
            (
                &["--math", "latex", "--order", "inferred", "a.pdf"][..],
                "choose one of --order and --math",
            ),
            (
                &["--math", "latex", "--tables", "a.pdf"][..],
                "choose one of --tables and --math",
            ),
            (
                &["--regions", "--math", "mathml", "a.pdf"][..],
                "choose one of --regions and --math",
            ),
        ] {
            assert_eq!(parsed(refused).err().as_deref(), Some(message));
        }
        for (beside, message) in [
            ("--json", "are for plain text"),
            ("--xml", "are for plain text"),
            ("--html", "are for plain text"),
            ("--layout", "are other texts"),
        ] {
            assert!(
                parsed(&["--math", "mathml", beside, "a.pdf"])
                    .err()
                    .is_some_and(|e| e.contains("--math") && e.contains(message)),
                "{beside}"
            );
        }
        assert!(
            help().contains("| --regions | --math FORM]"),
            "text's line names it"
        );
        assert!(
            help().contains("--math mathml|latex\n               with text, each page's formulas"),
            "the options say what it does"
        );
    }

    /// `--layout` and its flags, and what it is refused beside: no structured
    /// format, no other order, no tables and no regions, which are other
    /// texts; and its
    /// own flags refused without it, a value it would not take refused by
    /// name.
    #[test]
    fn text_layout_takes_its_flags_and_refuses_the_other_texts() {
        let args = |list: &[&str]| -> Vec<String> { list.iter().map(|s| s.to_string()).collect() };
        let plain = Options::parse(&args(&["a.pdf"])).expect("parses");
        assert!(!plain.layout);
        let asked = Options::parse(&args(&[
            "--layout",
            "--raw",
            "--pitch",
            "6",
            "--leading",
            "12.5",
            "--eol",
            "crlf",
            "--no-page-break",
            "a.pdf",
        ]))
        .expect("parses");
        assert!(asked.layout && asked.raw);
        assert_eq!((asked.pitch, asked.leading), (Some(6.0), Some(12.5)));
        assert_eq!(
            (asked.eol, asked.page_break),
            (LineEnding::CrLf, PageBreak::None)
        );
        for (raw, ending) in [
            ("lf", LineEnding::Lf),
            ("crlf", LineEnding::CrLf),
            ("cr", LineEnding::Cr),
        ] {
            let parsed =
                Options::parse(&args(&["--layout", "--eol", raw, "a.pdf"])).expect("parses");
            assert_eq!(parsed.eol, ending, "{raw}");
        }
        for refused in [
            &["--layout", "--json", "a.pdf"][..],
            &["--html", "--layout", "a.pdf"][..],
            &["--layout", "--tables", "a.pdf"][..],
            &["--tables", "--layout", "a.pdf"][..],
            &["--layout", "--order", "inferred", "a.pdf"][..],
            &["--layout", "--regions", "a.pdf"][..],
            &["--regions", "--layout", "a.pdf"][..],
        ] {
            assert!(
                Options::parse(&args(refused))
                    .err()
                    .is_some_and(|e| e.contains("are other texts")),
                "{refused:?}"
            );
        }
        for refused in [
            &["--eol", "crlf", "a.pdf"][..],
            &["--no-page-break", "a.pdf"][..],
            &["--pitch", "6", "a.pdf"][..],
            &["--no-diagonal", "a.pdf"][..],
            &["--region", "0,0,10,10", "a.pdf"][..],
        ] {
            assert_eq!(
                Options::parse(&args(refused)).err().as_deref(),
                Some(LAYOUT_ONLY),
                "{refused:?}"
            );
        }
        assert_eq!(
            Options::parse(&args(&["--layout", "--eol", "nl", "a.pdf"]))
                .err()
                .as_deref(),
            Some("`--eol nl`: the line endings are `lf`, `crlf` and `cr`")
        );
        for bad in ["0", "-3", "inf", "six"] {
            assert_eq!(
                Options::parse(&args(&["--layout", "--pitch", bad, "a.pdf"]))
                    .err()
                    .as_deref(),
                Some(format!("`--pitch {bad}` is not a length in points").as_str())
            );
        }
        // `--encoding` reaches the facade's label lookup: the Encoding
        // Standard's labels, Latin-1's among windows-1252's and a multi-byte
        // encoding's, and a label naming none refused.
        for label in [
            "latin1",
            "utf-16be",
            " UTF-8 ",
            "koi8-r",
            "sjis",
            "x-mac-cyrillic",
        ] {
            let parsed =
                Options::parse(&args(&["--layout", "--encoding", label, "a.pdf"])).expect("parses");
            assert_eq!(
                Some(parsed.encoding),
                TextEncoding::for_label(label),
                "{label:?}"
            );
        }
        assert_eq!(
            Options::parse(&args(&["--layout", "--encoding", "iso-8859-1", "a.pdf"]))
                .expect("parses")
                .encoding,
            TextEncoding::SingleByte(tinker_pdf::SingleByte::Windows1252)
        );
        for label in ["no-such-encoding", "replacement", "x-user-defined"] {
            assert_eq!(
                Options::parse(&args(&["--layout", "--encoding", label, "a.pdf"]))
                    .err()
                    .as_deref(),
                Some(
                    format!("`--encoding {label}` names no encoding layout text is written in")
                        .as_str()
                )
            );
        }
        assert!(Options::parse(&args(&["--encoding", "koi8-r", "a.pdf"])).is_err());
        // `--no-diagonal` and `--region`: the switch, and the rectangle its
        // four numbers name, corners in either order; a value that is not
        // four finite numbers refused by name.
        let asked = Options::parse(&args(&[
            "--layout",
            "--no-diagonal",
            "--region",
            "560, 740,300,600.5",
            "a.pdf",
        ]))
        .expect("parses");
        assert!(asked.drop_diagonal);
        assert_eq!(
            asked.region,
            Some(TextRect::new(300.0, 600.5, 560.0, 740.0))
        );
        assert!(!plain.drop_diagonal && plain.region.is_none());
        for bad in [
            "1,2,3",
            "1,2,3,4,5",
            "a,b,c,d",
            "0,0,inf,1",
            "0,0,NaN,1",
            "",
        ] {
            assert_eq!(
                Options::parse(&args(&["--layout", "--region", bad, "a.pdf"]))
                    .err()
                    .as_deref(),
                Some(
                    format!("`--region {bad}` is not a rectangle `x0,y0,x1,y1` in points").as_str()
                ),
                "{bad:?}"
            );
        }
    }

    /// **`text --layout` prints the facade's bytes**: for every page, for the
    /// pages a `--pages` list names in the order it names them, and for one
    /// `--page`, with each flag, what `text --layout` writes is
    /// `Document::layout_text`'s bytes for those ranges under the options the
    /// flags name, and nothing of its own (ruling 11).
    #[test]
    fn text_layout_prints_the_facades_bytes() {
        let mut builder = DocumentBuilder::new();
        builder.add_base_font(b"F0", b"Courier");
        for (first, second) in [("one", "uno"), ("two", "dos"), ("three", "tres")] {
            builder.add_page(612.0, 792.0, |page| {
                page.text(b"F0", 10.0, 72.0, 700.0, &format!("page {first}"));
                page.text(b"F0", 10.0, 300.0, 700.0, second);
                page.text(b"F0", 10.0, 72.0, 688.0, "a second line");
            });
        }
        let bytes = builder.finish();
        authored("three pages laid out", &bytes);
        let doc = Document::open(bytes).expect("it opens");
        let args = |list: &[&str]| -> Vec<String> { list.iter().map(|s| s.to_string()).collect() };
        // Each range as its first page and the page after its last, laid out
        // as one text.
        let facade = |ranges: &[(u32, u32)], options: &LayoutOptions| -> Vec<u8> {
            let ranges: Vec<std::ops::Range<u32>> =
                ranges.iter().map(|&(first, end)| first..end).collect();
            doc.layout_text_ranges(&ranges, options).bytes
        };
        // In UTF-8, one text of several ranges is each range's text in turn.
        let each = |ranges: &[(u32, u32)], options: &LayoutOptions| -> Vec<u8> {
            ranges
                .iter()
                .flat_map(|&(first, end)| doc.layout_text(first..end, options).bytes)
                .collect()
        };
        let default = LayoutOptions::default();
        for (flags, ranges, layout) in [
            (&["--layout"][..], vec![(0, 3)], default),
            (
                &["--layout", "--pages", "3,1-2"][..],
                vec![(2, 3), (0, 2)],
                default,
            ),
            (&["--layout", "--page", "2"][..], vec![(1, 2)], default),
            (
                &["--layout", "--eol", "crlf", "--no-page-break"][..],
                vec![(0, 3)],
                LayoutOptions {
                    line_ending: LineEnding::CrLf,
                    page_break: PageBreak::None,
                    ..default
                },
            ),
            (
                &["--layout", "--raw", "--eol", "cr", "--pages", "2-3"][..],
                vec![(1, 3)],
                LayoutOptions {
                    mode: LayoutMode::Raw,
                    line_ending: LineEnding::Cr,
                    ..default
                },
            ),
            (
                &["--layout", "--pitch", "12", "--leading", "6"][..],
                vec![(0, 3)],
                LayoutOptions {
                    pitch: Some(12.0),
                    leading: Some(6.0),
                    ..default
                },
            ),
            (
                &["--layout", "--no-diagonal", "--region", "290,600,400,720"][..],
                vec![(0, 3)],
                LayoutOptions {
                    text: TextOptions {
                        clip: TextClip::Rectangle(TextRect::new(290.0, 600.0, 400.0, 720.0)),
                        ..TextOptions::default()
                    },
                    drop_diagonal: true,
                    ..default
                },
            ),
        ] {
            let mut list = flags.to_vec();
            list.push("a.pdf");
            let parsed = Options::parse(&args(&list)).expect("parses");
            let printed = layout_text(&parsed, &doc);
            assert_eq!(printed.bytes, facade(&ranges, &layout), "{flags:?}");
            assert!(!printed.bytes.is_empty(), "{flags:?}");
            if layout.encoding == TextEncoding::Utf8 {
                assert_eq!(printed.bytes, each(&ranges, &layout), "{flags:?}");
            }
        }
        // In UTF-16 the pages a list names are one text, its byte-order mark
        // once at the start; in a single-byte encoding each character is its
        // byte.
        let sixteen = layout_text(
            &Options::parse(&args(&[
                "--layout",
                "--encoding",
                "utf-16le",
                "--pages",
                "3,1-2",
                "a.pdf",
            ]))
            .expect("parses"),
            &doc,
        );
        let utf16le = LayoutOptions {
            encoding: TextEncoding::Utf16Le,
            ..default
        };
        assert_eq!(sixteen.bytes, facade(&[(2, 3), (0, 2)], &utf16le));
        let units: Vec<u16> = sixteen
            .bytes
            .chunks(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        assert_eq!(units.iter().filter(|&&unit| unit == 0xFEFF).count(), 1);
        assert_eq!(units.first(), Some(&0xFEFF));
        let latin = layout_text(
            &Options::parse(&args(&["--layout", "--encoding", "latin1", "a.pdf"])).expect("parses"),
            &doc,
        );
        assert_eq!(latin.bytes, each(&[(0, 3)], &default), "ASCII is itself");
        assert_eq!(latin.unencodable, 0);
        // The default is a form feed after each page, as plain text writes.
        let every = layout_text(
            &Options::parse(&args(&["--layout", "a.pdf"])).expect("parses"),
            &doc,
        );
        assert_eq!(every.bytes.iter().filter(|&&b| b == 0x0C).count(), 3);
        assert!(String::from_utf8(every.bytes)
            .expect("UTF-8")
            .starts_with("page one"));
    }

    /// Two columns of twelve lines drawn across the page, line by line, and a
    /// ruled table of two rows by two columns under them, its second row one
    /// cell across both — no rule between them: untagged.
    fn columns_and_a_table() -> Document {
        let mut builder = DocumentBuilder::new();
        builder.add_base_font(b"F0", b"Helvetica");
        builder.add_page(612.0, 792.0, |page| {
            for row in 0..12 {
                let y = 680.0 - f64::from(row) * 12.0;
                page.text(
                    b"F0",
                    10.0,
                    72.0,
                    y,
                    &format!("left column line {row} of the page"),
                );
                page.text(
                    b"F0",
                    10.0,
                    324.0,
                    y,
                    &format!("right column line {row} of the page"),
                );
            }
            page.raw(
                b"0.5 w 72 500 m 272 500 l S 72 470 m 272 470 l S 72 440 m 272 440 l S\n\
                  72 440 m 72 500 l S 172 470 m 172 500 l S 272 440 m 272 500 l S\n",
            );
            for (x, y, text) in [(76.0, 482.0, "a"), (176.0, 482.0, "b"), (76.0, 452.0, "c")] {
                page.text(b"F0", 10.0, x, y, text);
            }
        });
        let bytes = builder.finish();
        authored("two columns and a table", &bytes);
        Document::open(bytes).expect("it opens")
    }

    /// Two columns of twenty lines drawn across the page, line by line, and an
    /// image in the left column between its tenth line and its eleventh:
    /// untagged.
    fn columns_and_an_image() -> Document {
        let mut builder = DocumentBuilder::new();
        builder.add_base_font(b"F0", b"Helvetica");
        assert!(builder.add_image(
            b"Im0",
            &ImageData::Gray8 {
                width: 1,
                height: 1,
                data: &[128],
            }
        ));
        builder.add_page(612.0, 792.0, |page| {
            for row in 0..20 {
                let y = 680.0 - f64::from(row) * 12.0 - if row >= 10 { 80.0 } else { 0.0 };
                page.text(
                    b"F0",
                    10.0,
                    72.0,
                    y,
                    &format!("left line {row} of the page"),
                );
                page.text(
                    b"F0",
                    10.0,
                    324.0,
                    y,
                    &format!("right line {row} of the page"),
                );
            }
            page.image(b"Im0", 72.0, 490.0, 150.0, 60.0);
        });
        let bytes = builder.finish();
        authored("two columns and an image", &bytes);
        Document::open(bytes).expect("it opens")
    }

    /// **`--regions` prints each region it was handed** (FT-30.4): on a
    /// built two-column page with an image, the lines printed are the
    /// facade's own regions, line for line — walked here, depth first in
    /// reading order, each region's role, its rectangle at three decimals and
    /// its band and column, and each block it holds with its text — the image
    /// among them in its column; and the label for standard error says the
    /// regions are inferred and from how many columns.
    #[test]
    fn text_regions_prints_each_region_it_was_handed() {
        let doc = columns_and_an_image();
        let page = doc.page(0).expect("a page");
        let (printed, label) = page_regions(&page, 0);

        let regions = page.regions(&InferenceOptions::default());
        fn lines_of(
            regions: &tinker_pdf::PageRegions,
            items: &[tinker_pdf::RegionItem],
            depth: usize,
            out: &mut Vec<String>,
        ) {
            use tinker_pdf::{RegionItem, RegionRole};
            for item in items {
                let indent = "  ".repeat(depth);
                match *item {
                    RegionItem::Region(at) => {
                        let region = &regions.regions[at];
                        let role = match region.role {
                            RegionRole::Band => "band",
                            RegionRole::Column => "column",
                            RegionRole::Spanner => "spanner",
                            RegionRole::Image => "image",
                            RegionRole::Unplaced => "unplaced",
                            other => panic!("{other:?} is not on this page"),
                        };
                        let (x0, y0, x1, y1) = region.rect;
                        let mut line = format!("{indent}{role}: {x0:.3} {y0:.3} {x1:.3} {y1:.3}");
                        if let Some(band) = region.section {
                            line.push_str(&format!(", band {}", band + 1));
                        }
                        if let Some(column) = region.column {
                            line.push_str(&format!(", column {}", column + 1));
                        }
                        out.push(line);
                        lines_of(regions, &region.content, depth + 1, out);
                    }
                    RegionItem::Block(at) => {
                        let block = &regions.order.blocks[at];
                        let text: Vec<&str> = block.lines.iter().map(|l| l.text.as_str()).collect();
                        out.push(format!("{indent}block {}: {}", at + 1, text.join(" ")));
                    }
                }
            }
        }
        let mut expected = vec!["page 1".to_string()];
        lines_of(&regions, &regions.root, 1, &mut expected);
        assert_eq!(printed.lines().collect::<Vec<_>>(), expected, "{printed}");

        // The page's regions are there to be printed: its band, its two
        // columns, the image in the left one, and every block once.
        assert_eq!(
            printed
                .lines()
                .filter(|l| l.trim_start().starts_with("column: "))
                .count(),
            2
        );
        assert!(
            printed.contains("\n      image: 72.000 490.000 222.000 550.000, band 1, column 1\n"),
            "{printed}"
        );
        assert_eq!(
            printed
                .lines()
                .filter(|l| l.trim_start().starts_with("block "))
                .count(),
            regions.order.blocks.len()
        );
        assert!(
            label.starts_with("page 1: inferred regions, 2 columns"),
            "{label}"
        );
    }

    /// **`--order inferred` reads down each column and says so**; the stream
    /// order is the one `text` always printed; `--order stated` of an
    /// untagged document is refused; and `--tables` lists the table's cells.
    #[test]
    fn text_prints_the_order_asked_for_and_the_tables() {
        let doc = columns_and_a_table();
        let page = doc.page(0).expect("a page");
        let (stream, label) = page_text(&page, 0, ReadingOrder::Stream).expect("the stream");
        assert_eq!(stream, page.text().plain_text());
        assert_eq!(label, None);

        let (inferred, label) = page_text(&page, 0, ReadingOrder::Inferred).expect("an inference");
        let lines: Vec<&str> = inferred.lines().collect();
        let left = lines
            .iter()
            .position(|l| *l == "left column line 11 of the page")
            .expect("the left column's last line");
        let right = lines
            .iter()
            .position(|l| *l == "right column line 0 of the page")
            .expect("the right column's first line");
        assert!(left < right, "{inferred}");
        let label = label.expect("a label");
        assert!(
            label.starts_with("page 1: an inferred order, 2 columns"),
            "{label}"
        );
        assert!(label.contains("TableSuspected"), "{label}");

        assert_eq!(
            page_text(&page, 0, ReadingOrder::Stated).err().as_deref(),
            Some("page 1: no order is stated: the document carries no structure tree")
        );

        assert_eq!(
            page_tables(&page, 0),
            "page 1, table 1: inferred from the page's rules, 2 rows by 2 columns\n\
             \x20 row 1, column 1: a\n\
             \x20 row 1, column 2: b\n\
             \x20 row 2, column 1-2: c\n"
        );
    }

    /// **`--tables` lists a table inside a cell beneath the cell**, whose own
    /// line is all it holds, the lines of it parted by a space.
    #[test]
    fn text_tables_lists_a_table_in_a_cell_beneath_it() {
        let mut builder = DocumentBuilder::new();
        builder.add_base_font(b"F0", b"Helvetica");
        builder.add_page(612.0, 792.0, |page| {
            page.raw(
                b"0.5 w 72 520 180 80 re S 252 520 180 80 re S\n\
                  90 560 60 20 re S 150 560 60 20 re S 90 540 60 20 re S 150 540 60 20 re S\n",
            );
            for (x, y, text) in [
                (76.0, 588.0, "Sizes"),
                (94.0, 566.0, "Small"),
                (154.0, 566.0, "36"),
                (94.0, 546.0, "Large"),
                (154.0, 546.0, "44"),
                (256.0, 588.0, "Price"),
            ] {
                page.text(b"F0", 10.0, x, y, text);
            }
        });
        let bytes = builder.finish();
        authored("a table in a cell", &bytes);
        let doc = Document::open(bytes).expect("it opens");
        assert_eq!(
            page_tables(&doc.page(0).expect("a page"), 0),
            "page 1, table 1: inferred from the page's rules, 1 rows by 2 columns\n\
             \x20 row 1, column 1: Sizes Small 36 Large 44\n\
             \x20   a table in it: inferred from the page's rules, 2 rows by 2 columns\n\
             \x20     row 1, column 1: Small\n\
             \x20     row 1, column 2: 36\n\
             \x20     row 2, column 1: Large\n\
             \x20     row 2, column 2: 44\n\
             \x20 row 1, column 2: Price\n"
        );
    }

    /// **`--math` writes each formula in the form asked for** (FT-34.7): of a
    /// page laid out from MathML, the formulas its structure tree states and
    /// one only its drawing says, each in MathML and in LaTeX under a line that
    /// names it and where it stands; and one too large to be read is named with
    /// what refused it, and nothing under it.
    #[test]
    fn text_math_writes_each_formula_in_the_form_asked_for() {
        use tinker_pdf::{FromHtml as _, MathZone, PageBox};
        const NAMESPACE: &str = "http://www.w3.org/1998/Math/MathML";
        let place = |zone: &MathZone| {
            let (x0, y0, x1, y1) = zone.quad.bounds();
            format!("{x0:.3} {y0:.3} {x1:.3} {y1:.3}")
        };

        let markup = "<!DOCTYPE html><html lang=\"en\"><head><title>t</title></head><body>\
            <p>Let <math><msup><mi>x</mi><mn>2</mn></msup><mo>≤</mo><mn>4</mn></math> hold.</p>\
            <math display=\"block\"><mfrac><mi>a</mi><mi>b</mi></mfrac><mo>≠</mo><mn>0</mn></math>\
            <p>Then y ≥ 3 is given.</p></body></html>";
        let (builder, _) =
            DocumentBuilder::from_html(markup, "", PageBox::new(612.0, 792.0)).expect("a document");
        let bytes = builder.finish();
        authored("a page of formulas", &bytes);
        let doc = Document::open(bytes).expect("it opens");
        let page = doc.page(0).expect("a page");
        let zones = page.math(&MathOptions::default());
        let names: Vec<String> = [
            "stated by the structure tree, in a line",
            "stated by the structure tree, displayed",
            "inferred from what the page draws, in a line",
        ]
        .iter()
        .zip(&zones)
        .enumerate()
        .map(|(at, (what, zone))| format!("page 1, formula {}: {what}, {}", at + 1, place(zone)))
        .collect();
        assert_eq!(names.len(), zones.len());
        for (form, written) in [
            (
                MathForm::MathMl,
                [
                    format!(
                        "<math xmlns=\"{NAMESPACE}\"><msup><mi>x</mi><mn>2</mn></msup>\
                         <mo>≤</mo><mn>4</mn></math>"
                    ),
                    format!(
                        "<math xmlns=\"{NAMESPACE}\" display=\"block\"><mfrac><mi>a</mi>\
                         <mi>b</mi></mfrac><mo>≠</mo><mn>0</mn></math>"
                    ),
                    format!(
                        "<math xmlns=\"{NAMESPACE}\"><mi mathvariant=\"normal\">y</mi>\
                         <mo>≥</mo><mn>3</mn></math>"
                    ),
                ],
            ),
            (
                MathForm::Latex,
                [
                    r"\( x^{2} \leq 4 \)".to_string(),
                    r"\[ \frac{a}{b} \neq 0 \]".to_string(),
                    r"\( \mathrm{y} \geq 3 \)".to_string(),
                ],
            ),
        ] {
            let expected: String = names
                .iter()
                .zip(&written)
                .map(|(name, formula)| format!("{name}\n  {formula}\n"))
                .collect();
            assert_eq!(page_formulas(&page, 0, form), expected);
        }

        // More signs on one another than a formula is read from.
        let glyphs = tinker_pdf::MAX_MATH_GLYPHS + 1;
        let mut builder = DocumentBuilder::new();
        assert!(builder.add_named_font(b"S", b"Symbol", b'!', &["lessequal"], &[549]));
        builder.add_page(612.0, 792.0, |page| {
            page.raw(b"BT /S 12 Tf ");
            page.raw("1 0 0 1 300 400 Tm (!) Tj ".repeat(glyphs).as_bytes());
            page.raw(b"ET");
        });
        let bytes = builder.finish();
        authored("signs heaped on one another", &bytes);
        let doc = Document::open(bytes).expect("it opens");
        let page = doc.page(0).expect("a page");
        let zones = page.math(&MathOptions::default());
        assert_eq!(
            page_formulas(&page, 0, MathForm::Latex),
            format!(
                "page 1, formula 1: inferred from what the page draws, in a line, {}, not read; \
                 ZoneTooLarge {{ glyphs: {glyphs} }}\n",
                place(&zones[0])
            )
        );
    }

    /// **`--order inferred` over many pages prints what each page alone
    /// would**: an untagged book whose running heads and page numbers are
    /// found only by reading the pages around each, listed in runs, out of
    /// order and with a page twice, reads through the batch inference, a run
    /// at a time, exactly the text and the label `page_text` gives each page.
    #[test]
    fn inferred_pages_print_what_each_page_alone_prints() {
        let mut builder = DocumentBuilder::new();
        builder.add_base_font(b"F0", b"Helvetica");
        for at in 0..6u32 {
            builder.add_page(612.0, 792.0, |page| {
                let head = if at % 2 == 0 {
                    "A Treatise On Columns"
                } else {
                    "Chapter Two: The Gap"
                };
                page.text(b"F0", 9.0, 72.0, 760.0, head);
                page.text(b"F0", 9.0, 300.0, 30.0, &(at + 1).to_string());
                for row in 0..12 {
                    let y = 680.0 - f64::from(row) * 12.0;
                    for (x, column) in [(72.0, "left"), (324.0, "right")] {
                        page.text(
                            b"F0",
                            10.0,
                            x,
                            y,
                            &format!("{column} column line {row} of page {at}"),
                        );
                    }
                }
            });
        }
        let bytes = builder.finish();
        authored("an untagged book of two columns", &bytes);
        let doc = Document::open(bytes).expect("it opens");
        assert!(doc.structure().is_none(), "the book is untagged");
        let pages = [4, 5, 0, 1, 2, 2, 3];
        let printed: Vec<(String, String)> = inferred_texts(&doc, &pages).collect();
        assert_eq!(printed.len(), pages.len());
        for (index, (text, label)) in pages.iter().zip(&printed) {
            let page = doc.page(*index).expect("a page");
            let alone = page_text(&page, *index, ReadingOrder::Inferred).expect("an order");
            assert_eq!(
                (text, Some(label)),
                (&alone.0, alone.1.as_ref()),
                "page {index}"
            );
        }
        let (_, head) = printed.first().expect("page 5");
        assert!(
            head.starts_with("page 5: an inferred order, 2 columns"),
            "{head}"
        );
        let first = printed[2].0.lines().next();
        assert_eq!(
            first,
            Some("A Treatise On Columns"),
            "the head is read first"
        );
    }

    /// **`--order stated` prints the order the tree states** (reading-order
    /// milestone 1's exit): on a tagged page drawn last paragraph first, it is
    /// `structured_text().plain_text()` — the tree's order, the paragraphs
    /// first to last — and not the stream's, which `text` prints otherwise;
    /// and it says on standard error that the order is the tree's.
    #[test]
    fn text_prints_the_stated_order_of_a_tagged_page() {
        let mut builder = DocumentBuilder::new();
        builder.add_base_font(b"F0", b"Helvetica");
        let paragraphs = ["first paragraph", "second paragraph", "third paragraph"];
        builder.add_page(612.0, 792.0, |page| {
            for (at, text) in paragraphs.iter().enumerate().rev() {
                let y = 700.0 - 40.0 * at as f64;
                page.tagged_keyed(b"P", at as u64 + 1, at as u64, |page| {
                    page.text(b"F0", 10.0, 72.0, y, text);
                });
            }
        });
        let bytes = builder.finish();
        authored("a tagged page of three paragraphs", &bytes);
        let doc = Document::open(bytes).expect("it opens");
        let page = doc.page(0).expect("a page");
        let structured = page.structured_text().expect("a tagged page");
        let (stated, label) = page_text(&page, 0, ReadingOrder::Stated).expect("a stated order");
        assert_eq!(stated, structured.plain_text());
        assert_eq!(label.as_deref(), Some("page 1: the structure tree's order"));
        let order: Vec<&str> = stated.lines().filter(|l| !l.is_empty()).collect();
        assert_eq!(order, paragraphs);
        let (stream, _) = page_text(&page, 0, ReadingOrder::Stream).expect("the stream");
        let drawn: Vec<&str> = stream.lines().filter(|l| !l.is_empty()).collect();
        assert_eq!(
            drawn,
            ["third paragraph", "second paragraph", "first paragraph"]
        );
    }

    /// `--pages` is pages and ranges, 1-based, in the order given; what it
    /// cannot mean is refused rather than guessed at, and it does not combine
    /// with `--page`.
    #[test]
    fn page_lists_parse_in_order_and_refuse_what_they_cannot_mean() {
        let args = |list: &[&str]| -> Vec<String> { list.iter().map(|s| s.to_string()).collect() };
        let items = |list: &[&str]| {
            let asked = Options::parse(&args(list)).expect("parses");
            asked.listed.map(|list| list.items(9))
        };
        assert_eq!(
            items(&["--pages", "5-6,1,2-4", "a.pdf"]),
            Some(vec![vec![4, 5], vec![0], vec![1, 2, 3]])
        );
        assert_eq!(
            items(&["--page", "3", "a.pdf"]),
            items(&["--pages", "3-3", "a.pdf"]),
            "--page N is the range N-N"
        );
        assert_eq!(items(&["--page", "3", "a.pdf"]), Some(vec![vec![2]]));
        assert_eq!(items(&["a.pdf"]), None, "every page");

        for (raw, why) in [
            ("3-1", "`--pages 3-1`: `3-1` runs backwards"),
            ("0-2", "pages are numbered from 1"),
            ("1,,2", "`--pages 1,,2`: `` is not a page or a range"),
            ("one", "`--pages one`: `one` is not a page or a range"),
            ("1-2-3", "`--pages 1-2-3`: `1-2-3` is not a page or a range"),
            (
                "1,3last-2",
                "`--pages 1,3last-2`: `3last-2` goes from a page counted from the \
              end to one counted from the start; the page before the last is `2last`",
            ),
            ("not 2-1", "`--pages not 2-1`: `not 2-1` runs backwards"),
        ] {
            assert_eq!(
                Options::parse(&args(&["--pages", raw, "a.pdf"]))
                    .err()
                    .as_deref(),
                Some(why),
                "--pages {raw}"
            );
        }
        assert_eq!(
            Options::parse(&args(&["--page", "1", "--pages", "2", "a.pdf"]))
                .err()
                .as_deref(),
            Some("choose one of --page and --pages")
        );
    }

    /// A command of two words is both of them, and neither alone; what follows it is
    /// its own, `list` or `remove` a file as well as any other.
    #[test]
    fn a_family_of_commands_takes_a_second_word() {
        let args = |list: &[&str]| -> Vec<String> { list.iter().map(|s| s.to_string()).collect() };
        for (given, name, rest) in [
            (&["info", "list"][..], "info", &["list"][..]),
            (&["annots", "list", "a.pdf"], "annots list", &["a.pdf"]),
            (&["annots", "remove", "list"], "annots remove", &["list"]),
            (&["forms", "flatten", "bake"], "forms flatten", &["bake"]),
            (&["forms", "fill", "a.pdf"], "forms fill", &["a.pdf"]),
            (&["bake", "a.pdf"], "bake", &["a.pdf"]),
            (&["help", "annots", "list"], "help", &["annots", "list"]),
        ] {
            let given = args(given);
            let found = command(&given).map(|(verb, rest)| (verb.name, rest));
            assert_eq!(found, Ok((name, &args(rest)[..])));
        }
        let told = |given: &[&str]| command(&args(given)).map(|(verb, _)| verb.name);
        let how = "annots is followed by what it does: \
                   list or export or import or remove or flatten";
        for given in [&["annots"][..], &["annots", "a.pdf"], &["annots", "--all"]] {
            assert_eq!(told(given), Err((2, how.to_string())), "{given:?}");
        }
        let how = "attachments is followed by what it does: list or add or remove or extract";
        assert_eq!(told(&["attachments"]), Err((2, how.to_string())));
        for given in [&["list", "annots"][..], &["list"], &["annot", "list"]] {
            let how = format!("unknown command `{}`; try --help", given[0]);
            assert_eq!(told(given), Err((1, how)), "{given:?}");
        }
        assert_eq!(told(&[]), Err((2, "no command".to_string())));
    }

    /// **The table is sound**: no two of its verbs are called the same, none of one
    /// word is a family too, each has the row that owns it, every usage begins with the
    /// verb it is of, and a note is about verbs there are.
    #[test]
    fn every_verb_has_a_name_a_row_and_a_usage_of_its_own() {
        let mut names = BTreeSet::new();
        for verb in VERBS {
            let name = verb.name;
            assert!(names.insert(name), "{name} is there twice");
            let words: Vec<&str> = name.split(' ').collect();
            let word = |word: &&str| {
                word.starts_with(|c: char| c.is_ascii_lowercase())
                    && word.chars().all(|c| c.is_ascii_lowercase() || c == '-')
            };
            assert!(words.len() < 3 && words.iter().all(word), "{name}");

            // `ED-36d`: the tier's prefix, the row's number, and the letter of a row
            // that is in parts.
            let (tier, number) = verb.row.split_once('-').expect(name);
            let digits = number.trim_end_matches(|c: char| c.is_ascii_lowercase());
            let numbered = !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit());
            assert!(numbered && number.len() - digits.len() < 2, "{}", verb.row);
            let steps = format!("../../docs/roadmap/{tier}.md");
            let steps = Path::new(env!("CARGO_MANIFEST_DIR")).join(steps);
            assert!(steps.is_file(), "{name}: the roadmap has no tier {tier}");

            assert!(!verb.usage.is_empty(), "{name} has no usage");
            for (_, usage) in verb.usage {
                assert!(usage.ends_with('\n'), "{usage}");
                for (at, line) in usage.lines().enumerate() {
                    let begins = line.strip_prefix("tpdf ");
                    assert!(at > 0 || begins.is_some(), "{line}");
                    let of_it = match begins {
                        Some(rest) => rest.strip_prefix(name),
                        None => Some(line),
                    };
                    assert!(of_it.is_some_and(|rest| rest.starts_with(' ')), "{line}");
                }
            }
        }
        for verb in VERBS {
            if let (family, Some(_)) = verb.words() {
                assert!(!names.contains(family), "{family} is a verb and a family");
            }
        }
        for note in NOTES {
            let there = note.of.iter().all(|name| names.contains(name));
            assert!(there, "a note about {:?}", note.of);
            assert!(note.text.ends_with('\n') && !note.text.ends_with("\n\n"));
        }
    }

    /// **The help is printed from the table**: each part has the usages that stand in it
    /// and nothing else, a family's together; and of one command, or of one family, there
    /// is its usage and what is said of it.
    #[test]
    fn the_help_is_printed_from_the_table() {
        let help = help();
        let parts = Part::ALL.map(|part| {
            let from = help.find(part.heading()).expect("the part is there");
            let of = &help[from + part.heading().len()..];
            (part, &of[..of.find("\n\n").expect("the part ends") + 1])
        });
        for (part, lines) in parts {
            let mut long = 0;
            for verb in VERBS {
                for (_, usage) in verb.usage.iter().filter(|(at, _)| *at == part) {
                    assert_eq!(lines.matches(&shown(usage)).count(), 1, "{part:?}: {usage}");
                    long += shown(usage).len();
                }
            }
            assert_eq!(
                long,
                lines.len(),
                "{part:?} has more than the usages of the table"
            );
            let begun = lines
                .lines()
                .filter_map(|line| line.strip_prefix("  tpdf "));
            let mut first: Vec<&str> = begun.filter_map(|line| line.split(' ').next()).collect();
            first.dedup();
            let apart: BTreeSet<&str> = first.iter().copied().collect();
            assert_eq!(
                apart.len(),
                first.len(),
                "{part:?} has a family apart: {first:?}"
            );
        }

        let of = |words: &[&str]| {
            let words: Vec<String> = words.iter().map(|word| word.to_string()).collect();
            help_of(&words)
        };
        let clean = of(&["clean"]).expect("it is a command");
        assert!(clean.starts_with("usage:\n  tpdf clean    <file.pdf> --out FILE "));
        assert!(clean.contains("\n\n`clean` changes nothing that is drawn or read"));
        assert!(!clean.contains("tpdf linearize") && !clean.contains("`repair` makes"));
        let layers = of(&["layers"]).expect("it is a family");
        assert_eq!(layers.matches("\n  tpdf layers ").count(), 4);
        assert_eq!(layers.matches("`layers list` prints a line").count(), 1);
        for name in [
            &["frobnicate"][..],
            &["layers", "list", "all"],
            &["list"],
            &[""],
        ] {
            let how = format!("unknown command `{}`; try --help", name.join(" "));
            assert_eq!(of(name), Err(how));
        }
    }

    /// A reading command cuts a range at the last page rather than counting
    /// out pages the document does not have.
    #[test]
    fn a_reading_command_cuts_a_range_at_the_last_page() {
        let doc = many_pages(3);
        let args = |list: &[&str]| -> Vec<String> { list.iter().map(|s| s.to_string()).collect() };
        let huge = Options::parse(&args(&["--pages", "2-4000000000", "a.pdf"])).expect("parses");
        assert_eq!(huge.pages(&doc), vec![1, 2]);
        let past = Options::parse(&args(&["--pages", "7-9,1", "a.pdf"])).expect("parses");
        assert_eq!(
            past.pages(&doc),
            vec![0],
            "a range wholly past the end is empty"
        );
    }

    /// **`--pages` is the facade's grammar**: each form of a list selects in a
    /// reading command the pages `PageRanges` gives of it, in its order, and
    /// `text` prints those pages' texts.
    #[test]
    fn page_lists_are_the_facades_grammar() {
        let mut builder = DocumentBuilder::new();
        builder.add_base_font(b"F0", b"Helvetica");
        for number in 1..=9 {
            builder.add_page(200.0, 100.0, |page| {
                page.text(b"F0", 12.0, 10.0, 50.0, &format!("page {number}"));
            });
        }
        let bytes = builder.finish();
        authored("nine pages, each saying its number", &bytes);
        let doc = Document::open(bytes).expect("it opens");
        let args = |list: &[&str]| -> Vec<String> { list.iter().map(|s| s.to_string()).collect() };
        for (list, numbers) in [
            ("2", &[2][..]),
            ("4-6,1", &[4, 5, 6, 1]),
            ("last", &[9]),
            ("2last,3last-last", &[8, 7, 8, 9]),
            ("7-last", &[7, 8, 9]),
            ("odd", &[1, 3, 5, 7, 9]),
            ("even 3-7", &[4, 6]),
            ("not 2-8", &[1, 9]),
            ("1-6,not even,not 3", &[1, 5]),
            ("not odd, not last", &[2, 4, 6, 8]),
            (" 1 - 3 , LAST", &[1, 2, 3, 9]),
            ("8-12,11last-1last", &[8, 9, 1, 2, 3, 4, 5, 6, 7, 8, 9]),
        ] {
            let asked = Options::parse(&args(&["--pages", list, "a.pdf"])).expect(list);
            let pages: Vec<u32> = numbers.iter().map(|number| number - 1).collect();
            assert_eq!(asked.pages(&doc), pages, "{list}");
            let facade = PageRanges::parse(list).expect(list);
            assert_eq!(asked.pages(&doc), facade.pages(9), "{list}");
            let laid = String::from_utf8(layout_text(&asked, &doc).bytes).expect("UTF-8");
            let said: Vec<&str> = laid.split_whitespace().collect();
            let each = numbers.iter().map(|number| format!("page {number}"));
            assert_eq!(said.join(" "), each.collect::<Vec<_>>().join(" "), "{list}");
        }
    }

    /// A page that will not write is counted, and every other page still runs.
    ///
    /// `run`'s policy over files, applied to pages. Rendering used to `?` on
    /// the first failed write and abandon the rest, which turns one full disk
    /// into a directory missing everything after it — and the pages are
    /// independent, each writing its own file.
    ///
    /// At **one** job as well as several, and that is not a formality: a
    /// worker that gives up on the queue when its own page fails is invisible
    /// at three jobs, because the other two drain the queue behind it. One
    /// worker is the only arrangement in which giving up loses pages, so it is
    /// the one that has to be checked.
    #[test]
    fn a_page_that_will_not_write_is_counted_and_the_rest_still_render() {
        for jobs in ["1", "3"] {
            let doc = many_pages(4);
            let dir = scratch(&format!("write-failure-{jobs}"));
            // A directory standing exactly where page two's file must go: no
            // `write` on any platform goes through one, which is the cheap
            // stand-in for the full disk this policy exists for.
            std::fs::create_dir_all(format!("{dir}/doc-0002.png")).expect("the blocking directory");

            let options = render_options(&dir, jobs);
            let reports = render_walk(&options, &dir, "doc", &doc);
            assert_eq!(
                reports.len(),
                4,
                "--jobs {jobs}: every page is accounted for"
            );
            assert!(
                reports[1].is_err(),
                "--jobs {jobs}: page 2 cannot write: {:?}",
                reports[1]
            );
            for (slot, report) in reports.iter().enumerate() {
                if slot == 1 {
                    continue;
                }
                assert!(
                    report.is_ok(),
                    "--jobs {jobs}: page {} still renders: {report:?}",
                    slot + 1
                );
            }
            assert!(
                Path::new(&format!("{dir}/doc-0004.png")).exists(),
                "--jobs {jobs}: the pages after the failure were still written"
            );

            // And the count reaches the exit code rather than being printed
            // and forgotten: `run` turns this into a failed file, and `main`
            // into a 1.
            assert_eq!(
                render(&options, "doc.pdf", &doc).err().as_deref(),
                Some("1 page failed"),
                "--jobs {jobs}: the failure must be counted, not swallowed"
            );
        }
    }

    /// `--pdfa` is off unless it is asked for, and asking for it does not
    /// imply `--strict`.
    ///
    /// The two answer different questions — whether the file is a valid PDF,
    /// and whether it is a valid *archival* PDF — and a flag that quietly
    /// turned the other on would make one verdict's exit code depend on the
    /// other's rules.
    #[test]
    fn the_two_validators_are_independent_flags() {
        let neither = Options::parse(&["a.pdf".to_string()]).expect("parses");
        assert!(!neither.strict && !neither.pdfa);

        let archival =
            Options::parse(&["--pdfa".to_string(), "a.pdf".to_string()]).expect("parses");
        assert!(archival.pdfa, "--pdfa asks for it");
        assert!(!archival.strict, "and does not imply --strict");

        let strict =
            Options::parse(&["--strict".to_string(), "a.pdf".to_string()]).expect("parses");
        assert!(strict.strict && !strict.pdfa, "nor the other way round");

        // ISO 14289 is a third question, and the same independence holds.
        let accessible =
            Options::parse(&["--pdfua".to_string(), "a.pdf".to_string()]).expect("parses");
        assert!(accessible.pdfua && !accessible.pdfa && !accessible.strict);
        assert!(!neither.pdfua);

        // ISO 15930 is a fourth, and implies none of the others.
        let print = Options::parse(&["--pdfx".to_string(), "a.pdf".to_string()]).expect("parses");
        assert!(print.pdfx && !print.pdfua && !print.pdfa && !print.strict);
        assert!(!neither.pdfx && !accessible.pdfx);
    }

    /// `check --pdfx` exits by the verdict, as `--pdfa` and `--pdfua` do and
    /// as `docs/features/pdfx.md` says it does: a file that breaks a
    /// requirement of the level it claims is an error, and a file that claims
    /// no level is not. The review of lane 7A found the count printed and
    /// never returned.
    #[test]
    fn check_pdfx_exits_by_the_verdict() {
        let dir = scratch("check-pdfx");
        let write = |name: &str, claim: Option<&str>| {
            let mut builder = DocumentBuilder::new();
            builder.add_base_font(b"F0", b"Helvetica");
            if let Some(claim) = claim {
                builder.set_info(b"GTS_PDFXVersion", claim);
            }
            builder.add_page(200.0, 100.0, |page| {
                page.text(b"F0", 12.0, 10.0, 50.0, "hello");
            });
            let bytes = builder.finish();
            // The claim's near miss: a page drawn in a face it does not embed,
            // with no output intent, no trim box and no `/Trapped`, which is
            // what the check exists to refuse. Without the claim it is clean.
            let expected = match claim {
                Some(_) => vec![
                    Expected::PdfX(tinker_pdf::FindingKind::TrappedMissing),
                    Expected::PdfX(tinker_pdf::FindingKind::TrimOrArtBoxMissing),
                    Expected::PdfX(tinker_pdf::FindingKind::OutputIntentMissing {
                        subtype: "GTS_PDFX".to_string(),
                    }),
                    Expected::PdfX(tinker_pdf::FindingKind::FontNotEmbedded {
                        subtype: "Type1".to_string(),
                    }),
                ],
                None => Vec::new(),
            };
            expecting(name, &bytes, &expected);
            let path = format!("{dir}/{name}.pdf");
            std::fs::write(&path, bytes).expect("written");
            path
        };
        let check_pdfx = |path: String| {
            check(
                &Options::parse(&["--pdfx".to_string(), "--quiet".to_string(), path])
                    .expect("parses"),
            )
        };
        // No output intent, no trim box, an unembedded font: anything but
        // clean under PDF/X-1a:2003.
        let claiming = write("claiming", Some("PDF/X-1a:2003"));
        let verdict = check_pdfx(claiming);
        assert!(
            verdict
                .as_ref()
                .is_err_and(|(status, message)| *status == 1 && message.contains("PDF/X")),
            "{verdict:?}"
        );
        assert_eq!(check_pdfx(write("unclaimed", None)), Ok(()));
    }

    /// A finding prints its clause first, then its object when it has one.
    ///
    /// The clause leads because a person reading findings is checking them
    /// against a standard organised by clause. An object-less finding must not
    /// print a placeholder: a rule about the file as a whole has no object,
    /// and saying so on every such line is noise.
    #[test]
    fn a_conformance_finding_reads_as_a_clause_and_then_its_object() {
        let about_the_file = tinker_pdf::ConformanceFinding {
            clause: tinker_pdf::Clause("6.1.2".to_string()),
            object: None,
            kind: tinker_pdf::FindingKind::MetadataMissing,
        };
        let text = about_the_file.to_string();
        assert!(text.starts_with("6.1.2: "), "{text}");
        assert!(!text.contains("object"), "{text}");

        let about_an_object = tinker_pdf::ConformanceFinding {
            object: Some(tinker_pdf::ObjRef::new(12, 0)),
            ..about_the_file
        };
        assert!(
            about_an_object
                .to_string()
                .starts_with("6.1.2 object 12 0: "),
            "{about_an_object}"
        );
    }

    /// Coverage names the groups that ran rather than counting them.
    ///
    /// "3 of 4" does not tell a caller *which* rules a clean verdict is silent
    /// about, and that is the entire reason the type exists.
    #[test]
    fn coverage_names_the_groups_that_ran() {
        // The list grows as the milestones land — `fonts` joined it at
        // milestone 5 and `structure` when the strict validator was joined
        // under ISO 19005's clauses — and this assertion is written to
        // *notice* that rather than to pin it: a group that quietly appeared
        // here would be a group this tool started claiming to have run without
        // anybody deciding it should. It has noticed twice now.
        assert_eq!(
            tinker_pdf::PdfACoverage::IMPLEMENTED.to_string(),
            "metadata, syntax, structure, fonts, colour"
        );
        assert_eq!(
            tinker_pdf::PdfACoverage::default().to_string(),
            "nothing",
            "a verdict that ran nothing says so rather than printing an empty line"
        );
    }

    /// The listing names every object the table claims, with what it is and
    /// where the table says it lives. A corpus failure is read off this, so an
    /// object silently missing from it is the whole command failing.
    #[test]
    fn the_summary_lists_every_object_with_its_kind() {
        let doc = document();
        let lines = object_lines(doc.cos()).join("\n");

        assert!(lines.contains("/Root"), "the trailer is shown: {lines}");
        assert!(lines.contains("dict /Catalog"), "the catalog: {lines}");
        assert!(lines.contains("dict /Pages"), "the page tree: {lines}");
        assert!(lines.contains("dict /Page "), "a page: {lines}");
        assert!(lines.contains("stream"), "a content stream: {lines}");
        assert!(
            lines.contains("dict /Font /Type1"),
            "and both /Type and /Subtype, which is what tells two fonts \
             apart: {lines}"
        );
    }

    /// Where the object came from is the point: an object the table places in
    /// an object stream and one at a byte offset read the same afterwards, and
    /// which it was is usually the bug.
    #[test]
    fn the_summary_says_where_each_object_lives() {
        let doc = document();
        let lines = object_lines(doc.cos()).join("\n");
        assert!(lines.contains(" at "), "byte offsets are shown: {lines}");
    }

    #[test]
    fn objects_are_written_the_way_the_file_spells_them() {
        let doc = document();
        let cos = doc.cos();
        let catalog = cos.catalog().expect("a catalog");

        let mut text = String::new();
        write_object(cos, &Object::Dict((*catalog).clone()), 0, &mut text);
        assert!(text.starts_with("<<"), "a dictionary: {text}");
        assert!(text.contains("/Type /Catalog"), "with names: {text}");
        assert!(text.contains(" R"), "and indirect references: {text}");
    }

    #[test]
    fn arrays_and_scalars_round_trip_into_readable_syntax() {
        let doc = document();
        let cos = doc.cos();

        let object = Object::Array(vec![
            Object::Int(1),
            Object::Real(2.5),
            Object::Bool(true),
            Object::Null,
            Object::Ref(ObjRef::new(7, 1)),
        ]);
        let mut text = String::new();
        write_object(cos, &object, 0, &mut text);
        assert_eq!(text, "[1 2.5 true null 7 1 R]");
    }

    /// A value too long for its line is cut between two characters, wherever
    /// those of a name end.
    #[test]
    fn a_long_value_is_cut_between_characters() {
        let doc = document();
        let cos = doc.cos();
        for before in 0..4 {
            let name = format!("{}{}", "a".repeat(before), "\u{20ac}".repeat(40));
            let line = inline(cos, &Object::Name(cos.intern(name.as_bytes())));
            let kept = line.strip_suffix("...").expect("it is cut");
            assert!(format!("/{name}").starts_with(kept), "{line}");
            assert!((91..=93).contains(&kept.len()), "{}: {line}", kept.len());
        }
        let short = Object::Name(cos.intern("\u{20ac}".repeat(31).as_bytes()));
        assert_eq!(inline(cos, &short), format!("/{}", "\u{20ac}".repeat(31)));
    }

    /// A title in UTF-16 printed as if it were ASCII is mojibake, which reads
    /// like a decoding bug in the engine rather than a display choice here.
    #[test]
    fn unprintable_strings_are_shown_as_hex() {
        assert_eq!(
            show_string(&PdfString::literal(b"hello".to_vec())),
            "(hello)"
        );
        assert_eq!(
            show_string(&PdfString::literal(vec![0xFE, 0xFF, 0x00, 0x41])),
            "<FEFF0041>"
        );
        assert_eq!(
            show_string(&PdfString::literal(br"a(b)c\d".to_vec())),
            r"(a\(b\)c\\d)",
            "and the characters that would end the string early are escaped"
        );
    }

    /// A file whose table promises an object the bytes do not contain is the
    /// case this command exists for. Whatever the ladder decided — trust the
    /// entry, or rescan and drop it — every number still in the table must
    /// appear in the listing, because an object silently missing from the
    /// diagnostic view is indistinguishable from an object that was never
    /// there.
    #[test]
    fn every_object_the_table_still_claims_is_listed() {
        let mut bytes = Vec::from(*b"%PDF-1.7\n");
        let first = bytes.len();
        bytes.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        let second = bytes.len();
        bytes.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n");

        let xref_at = bytes.len();
        bytes.extend_from_slice(b"xref\n0 4\n0000000000 65535 f \n");
        bytes.extend_from_slice(format!("{first:010} 00000 n \n").as_bytes());
        bytes.extend_from_slice(format!("{second:010} 00000 n \n").as_bytes());
        // Object 3 is promised at an offset past the end of the file.
        bytes.extend_from_slice(b"0000009999 00000 n \n");
        bytes.extend_from_slice(b"trailer\n<< /Size 4 /Root 1 0 R >>\nstartxref\n");
        bytes.extend_from_slice(format!("{xref_at}\n%%EOF\n").as_bytes());

        let doc = Document::open(bytes).expect("it opens");
        let cos = doc.cos();
        let lines = object_lines(cos).join("\n");

        for (number, _) in cos.xref().iter() {
            if number > 0 {
                assert!(
                    lines.contains(&format!("    {number:>6} ")),
                    "object {number} is in the table and must be listed: {lines}"
                );
            }
        }
        assert!(lines.contains("dict /Catalog"), "and read: {lines}");
    }

    // ---- Reading on demand (P-05.4) -------------------------------------------

    /// What `info` may read of [`heavy`]'s four megabytes on demand, in
    /// requests and in bytes the source handed over: about twice what it reads
    /// at the tip, seven requests of 6 869 bytes, and under two per cent of
    /// the file.
    const INFO_READS: usize = 16;
    const INFO_BYTES: u64 = 64 << 10;

    /// `bytes` written to a file of this test's, whose path comes back.
    fn on_disk(name: &str, bytes: &[u8]) -> String {
        let path =
            std::env::temp_dir().join(format!("tpdf-demand-{name}-{}.pdf", std::process::id()));
        std::fs::write(&path, bytes).expect("the fixture is written");
        path.to_string_lossy().into_owned()
    }

    /// `pages` pages of about `size` bytes of content each: few objects and
    /// many bytes, as a scan or a drawing is.
    fn heavy(pages: usize, size: usize) -> Vec<u8> {
        let mut content = Vec::with_capacity(size + 16);
        while content.len() < size {
            content.extend_from_slice(b"0 0 1 1 re f\n");
        }
        let mut builder = DocumentBuilder::new();
        for _ in 0..pages {
            builder.add_page(200.0, 100.0, |page| {
                page.raw(&content);
            });
        }
        let bytes = builder.finish();
        authored("heavy pages", &bytes);
        bytes
    }

    /// A tree of `pages` pages between two fillers of `filler` bytes each, so a
    /// streamed open reads none of it: the head holds the catalog, and the tail
    /// the table.
    fn hollow(pages: usize, filler: usize) -> Vec<u8> {
        let stream = |len: usize| {
            format!(
                "<< /Length {len} >>
stream
{}
endstream",
                "x".repeat(len)
            )
        };
        let kids: Vec<String> = (0..pages).map(|at| format!("{} 0 R", 4 + at)).collect();
        let mut bodies = vec![
            "<< /Type /Catalog /Pages 3 0 R >>".to_string(),
            stream(filler),
            format!(
                "<< /Type /Pages /Count {pages} /Kids [{}] >>",
                kids.join(" ")
            ),
        ];
        for _ in 0..pages {
            bodies.push("<< /Type /Page /Parent 3 0 R /MediaBox [0 0 200 100] >>".to_string());
        }
        bodies.push(stream(filler));
        let mut bytes = b"%PDF-1.7
"
        .to_vec();
        let mut offsets = Vec::new();
        for (at, body) in bodies.iter().enumerate() {
            offsets.push(bytes.len());
            bytes.extend_from_slice(
                format!(
                    "{} 0 obj
{body}
endobj
",
                    at + 1
                )
                .as_bytes(),
            );
        }
        let table = bytes.len();
        bytes.extend_from_slice(
            format!(
                "xref
0 {}
0000000000 65535 f 
",
                bodies.len() + 1
            )
            .as_bytes(),
        );
        for offset in &offsets {
            bytes.extend_from_slice(
                format!(
                    "{offset:010} 00000 n 
"
                )
                .as_bytes(),
            );
        }
        bytes.extend_from_slice(
            format!(
                "trailer
<< /Size {} /Root 1 0 R >>
startxref
{table}
%%EOF
",
                bodies.len() + 1
            )
            .as_bytes(),
        );
        bytes
    }

    /// A catalog and an empty tree whose table's second entry points into the
    /// first object: a buffered open patches it at open, a streamed one finds
    /// out at the read.
    fn damaged() -> Vec<u8> {
        let mut bytes = b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n\
xref\n0 3\n\
0000000000 65535 f \n\
0000000009 00000 n \n\
0000000058 00000 n \n\
trailer\n<< /Size 3 /Root 1 0 R >>\nstartxref\n110\n%%EOF\n"
            .to_vec();
        let table = bytes
            .windows(9)
            .position(|w| w == b"xref\n0 3\n")
            .expect("a classic table");
        let entry = table + 9 + 2 * 20;
        bytes[entry..entry + 10].copy_from_slice(b"0000000004");
        bytes
    }

    /// A file the strict pass declines says which repairs it needed, each
    /// kind once with the object it was raised on: a file that stops being
    /// eligible between two revisions then names what it started needing.
    #[test]
    fn an_ineligible_file_names_the_repairs_it_needed() {
        let doc = Document::open(damaged()).expect("the table is repaired");
        let warnings = doc.warnings();
        assert!(!warnings.is_empty(), "the patched entry is a repair");
        let mut out = Vec::new();
        strict(&mut out, &doc);
        let text = String::from_utf8(out).expect("utf-8");
        let line = text.lines().next().expect("a line");
        assert!(line.starts_with("strict ineligible the file "), "{line}");
        let (_, named) = line.split_once(": ").expect("the repairs named");
        let mut first: Vec<(String, Option<ObjRef>)> = Vec::new();
        for warning in &warnings {
            let kind = repair_label(warning);
            if !first.iter().any(|(known, _)| *known == kind) {
                first.push((kind, warning.object));
            }
        }
        for (kind, object) in first.iter().take(REPAIRS_NAMED) {
            let expected = match object {
                Some(object) => format!("{kind} in object {} {}", object.num, object.gen),
                None => kind.clone(),
            };
            assert!(named.contains(&expected), "{expected} in {line}");
        }
    }

    /// A filter's repair is named by its own leniency, a kind with fields
    /// by its name alone, and a value in parentheses not at all.
    #[test]
    fn a_repair_is_named_by_its_variants_and_never_its_values() {
        assert_eq!(
            variant_names("Filter(AdlerMismatch)"),
            "Filter(AdlerMismatch)"
        );
        assert_eq!(
            variant_names("Filter(Predictor(ShortRow))"),
            "Filter(Predictor(ShortRow))"
        );
        assert_eq!(variant_names("XrefRepaired { at: 5 }"), "XrefRepaired");
        assert_eq!(variant_names("Truncated(5)"), "Truncated");
        assert_eq!(variant_names("PageTreeCycle"), "PageTreeCycle");
        assert_eq!(variant_names(""), "Unknown");
    }

    /// Past four kinds, the rest are counted rather than named.
    #[test]
    fn a_reason_names_four_repairs_and_counts_the_rest() {
        let warnings: Vec<tinker_pdf::Warning> = Document::open(damaged())
            .expect("it opens")
            .warnings()
            .into_iter()
            .take(1)
            .collect();
        let one = repairs(&warnings);
        assert!(!one.contains("more"), "{one}");
        let kinds = [
            tinker_pdf::WarningKind::PageTreeCycle,
            tinker_pdf::WarningKind::PageTreeTruncated,
            tinker_pdf::WarningKind::MediaBoxMissing,
            tinker_pdf::WarningKind::PageCountMismatch,
            tinker_pdf::WarningKind::TreeCycle,
            tinker_pdf::WarningKind::PageTreeTruncated,
        ];
        let many: Vec<tinker_pdf::Warning> = kinds
            .iter()
            .enumerate()
            .map(|(index, kind)| tinker_pdf::Warning {
                offset: index as u64,
                object: Some(ObjRef::new(index as u32 + 1, 0)),
                kind: *kind,
            })
            .collect();
        let named = repairs(&many);
        assert_eq!(named.matches(" in object ").count(), 4, "{named}");
        assert!(named.ends_with(", 1 more"), "{named}");
        assert!(
            named.starts_with("PageTreeCycle in object 1 0, "),
            "{named}"
        );
    }

    /// A page of text behind bytes that are not its header: a buffered open
    /// shifts every entry, and a streamed one would repair each at its first
    /// read.
    fn shifted() -> Vec<u8> {
        let mut builder = DocumentBuilder::new();
        builder.add_base_font(b"F0", b"Helvetica");
        builder.add_page(200.0, 100.0, |page| {
            page.text(b"F0", 12.0, 10.0, 50.0, "on demand");
        });
        // What the builder wrote is held; the bytes in front of it are the
        // damage the reader is tested on, which no writer wrote.
        let built = builder.finish();
        authored("a page of text", &built);
        [b"leading bytes, not a header\n".as_slice(), &built].concat()
    }

    /// Three pages saved linearized, the root `/Pages` node carrying `/Rotate
    /// 90` when `rotated`, so that page one inherits it.
    fn linearized(rotated: bool) -> Vec<u8> {
        let mut builder = DocumentBuilder::new();
        for _ in 0..3 {
            builder.add_page(200.0, 100.0, |page| {
                page.raw(b"0 0 10 10 re f");
            });
        }
        let doc = authored("three pages", builder.finish());
        let mut editor = doc.editor();
        if rotated {
            let pages = editor.intern(b"Pages");
            let root = editor
                .catalog()
                .and_then(|catalog| catalog.get_ref(pages))
                .expect("a page tree");
            let Some(Object::Dict(mut tree)) = editor.get(root) else {
                panic!("the page tree is a dictionary");
            };
            tree.insert(editor.intern(b"Rotate"), Object::Int(90));
            editor.put(root, Object::Dict(tree));
        }
        let saved = editor.save(&WriteOptions {
            mode: WriteMode::Rewrite,
            linearize: true,
            ..WriteOptions::default()
        });
        authored("three pages, linearized", &saved);
        saved
    }

    /// [`linearized`] with an update appended, which leaves the length its
    /// linearization states behind.
    ///
    /// Damage on purpose, and held as exactly that: the parameter dictionary
    /// still states the linearized file's length as `/L`, and its `/T` the
    /// main table, which the update's `/Prev` chain no longer reaches second
    /// — the update is first, then the first-page table it chains to.
    fn updated() -> Vec<u8> {
        let doc = Document::open(linearized(false)).expect("it opens");
        let mut editor = doc.editor();
        let _ = editor.set_title("updated");
        let saved = editor.save(&WriteOptions {
            mode: WriteMode::Incremental,
            ..WriteOptions::default()
        });
        expecting(
            "a linearized file updated since",
            &saved,
            &[
                Expected::Defect(tinker_pdf::DefectKind::LinearizedParameterWrong { entry: "/L" }),
                Expected::Defect(tinker_pdf::DefectKind::LinearizedParameterWrong { entry: "/T" }),
            ],
        );
        saved
    }

    /// **On demand, the buffer's lines.** Over four megabytes of four heavy
    /// pages, which the rule keeps streamed, `info` prints what a buffered open
    /// prints, and its reads, counted through the file source, stay inside a
    /// budget of a small share of the file.
    #[test]
    fn info_reads_a_large_file_on_demand_and_says_what_a_buffer_says() {
        let bytes = heavy(4, 1 << 20);
        let path = on_disk("large", &bytes);
        let file = Arc::new(source::FileSource::open(&path).expect("it opens"));
        let counting = Arc::new(tinker_pdf::CountingSource::new(Arc::clone(&file)));
        let streamed = source::open_by_rule(
            &path,
            Arc::clone(&counting) as Arc<dyn tinker_pdf::ByteSource>,
            &tinker_pdf::OpenOptions::default(),
        )
        .expect("it opens");
        assert!(
            streamed.cos().is_streamed(),
            "the rule keeps a file a buffer reads the same"
        );
        let lines = info_lines(&path, &streamed);
        assert_eq!(file.failure(), None, "every read was made");
        let buffered = Document::open(bytes.clone()).expect("it opens");
        assert_eq!(lines, info_lines(&path, &buffered));
        let (reads, read) = (counting.reads(), counting.bytes_read());
        assert!(
            reads <= INFO_READS && read <= INFO_BYTES,
            "info read {read} bytes in {reads} reads of a {}-byte file",
            bytes.len()
        );
        println!(
            "RAN info on demand: {read} bytes in {reads} reads of a {}-byte file",
            bytes.len()
        );
        let _ = std::fs::remove_file(&path);
    }

    /// **The rule reads whole where a stream would answer otherwise.** A
    /// damaged file, which a buffered open patches; one behind leading bytes,
    /// whose every entry a buffered open shifts; a linearized file updated
    /// since, whose length is not the one it states; and a linearized file
    /// whose first page inherits `/Rotate`, which Annex F's head would build
    /// without it. On demand, `info` and `check` print a buffered open's lines
    /// for each, and the rotated page renders as a buffered open renders it.
    #[test]
    fn the_rule_reads_whole_where_a_stream_would_answer_otherwise() {
        let rotated = linearized(true);
        let fixtures = [
            ("damaged", damaged()),
            ("shifted", shifted()),
            ("updated", updated()),
            ("rotated", rotated.clone()),
        ];
        for (name, bytes) in fixtures {
            let path = on_disk(name, &bytes);
            let (demand, kept) = open(&path, Reads::OnDemand, None, None, true).expect("it opens");
            assert!(kept.is_none(), "{name}: read whole");
            let buffered = Document::open(bytes).expect("it opens");
            assert_eq!(
                info_lines(&path, &demand),
                info_lines(&path, &buffered),
                "{name}: info"
            );
            assert_eq!(
                checked(&path, &demand).0,
                checked(&path, &buffered).0,
                "{name}: check"
            );
            if name == "rotated" {
                let page = buffered.page(0).expect("a first page");
                assert_eq!(page.rotation(), 90, "page one inherits its tree's turn");
                let streamed = Document::open_streaming(Arc::new(tinker_pdf::SliceSource::new(
                    rotated.clone(),
                )))
                .expect("it opens streamed");
                assert!(
                    streamed.first_page_end().is_some(),
                    "a streamed open would answer page one from the head"
                );
                assert_eq!(
                    demand
                        .page(0)
                        .expect("a first page")
                        .render(&RenderOptions::default())
                        .data,
                    page.render(&RenderOptions::default()).data,
                    "the turned page renders as the buffer renders it"
                );
            }
            let _ = std::fs::remove_file(&path);
        }
    }

    /// **A failed read fails the file before it prints.** A file the rule
    /// keeps streamed shrinks after it opened, so the tree `info` counts, which
    /// the open never read, is no longer there to read: `info` fails the file,
    /// naming the bytes, and returns before it prints a line.
    #[test]
    fn a_failed_read_fails_the_file_before_it_prints() {
        let bytes = hollow(8, 64 << 10);
        let path = on_disk("shrinks", &bytes);
        let (doc, kept) = open(&path, Reads::OnDemand, None, None, true).expect("it opens");
        let kept = kept.expect("the rule keeps the file streamed");
        std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .and_then(|file| file.set_len(16 << 10))
            .expect("the file shrinks");
        let printed = reading(&path, Some(kept), || info_report(&path, &doc));
        let message = printed.expect_err("the file fails");
        assert!(
            message.starts_with(&format!("reading {path}: ")) && message.contains(" at bytes "),
            "{message}"
        );
        let _ = std::fs::remove_file(&path);
    }

    /// **A verdict flag reads the whole file.** `check --strict` opens the
    /// linearized file updated since from one buffer, and reports the defects
    /// a buffered open's validation reports.
    #[test]
    fn a_verdict_flag_reads_the_whole_file() {
        let bytes = updated();
        let path = on_disk("strict", &bytes);
        let options =
            Options::parse(&["--strict".to_string(), path.clone()]).expect("the options parse");
        assert_eq!(check_reads(&options), Reads::Whole);
        let (doc, kept) = open(&path, check_reads(&options), None, None, true).expect("it opens");
        assert!(kept.is_none() && !doc.cos().is_streamed(), "one buffer");
        let buffered = Document::open(bytes).expect("it opens");
        let defects = |doc: &Document| -> Vec<String> {
            doc.validate().iter().map(ToString::to_string).collect()
        };
        assert_eq!(defects(&doc), defects(&buffered));
        assert_eq!(checked(&path, &doc).0, checked(&path, &buffered).0);
        let _ = std::fs::remove_file(&path);
    }

    /// **`--format` writes each page through the facade's own writer**: a
    /// PNG, a PBM of the page rendered to one bit by each screening, a PGM of
    /// the page rendered in grey, a PPM and a PAM of the PNG's render, and an
    /// inkmap of the page rendered as ink by each screening, each file the
    /// bytes the facade writes for that page and named by its member; and a
    /// screening asked of a format that keeps every level, or a format or a
    /// screening this tool does not know, is refused.
    #[test]
    fn render_writes_each_format_through_the_facades_writer() {
        let doc = many_pages(2);
        let page = doc.page(1).expect("a second page");
        let args = |list: &[&str]| -> Vec<String> { list.iter().map(|s| s.to_string()).collect() };
        let base = Options::parse(&args(&["a.pdf"]))
            .expect("parses")
            .render_options(false);
        let grey = RenderOptions {
            format: PixelFormat::Gray8,
            ..base.clone()
        };
        let ink = RenderOptions {
            format: PixelFormat::CmykA8,
            allow_cmyk: true,
            ..base.clone()
        };
        let screenings = [
            ("dither", Screening::OrderedDither),
            ("diffusion", Screening::ErrorDiffusion),
            ("halftones", Screening::Halftones),
        ];
        // The flags, the extension the file is named with, and the facade's
        // own file for the page.
        type Case<'a> = (Vec<&'a str>, &'a str, Option<Vec<u8>>);
        let mut cases: Vec<Case<'_>> = vec![
            (vec![], "png", page.render(&base).to_png()),
            (
                vec!["--format", "pgm"],
                "pgm",
                page.render(&grey).to_netpbm(NetpbmKind::Pgm),
            ),
            (
                vec!["--format", "ppm"],
                "ppm",
                page.render(&base).to_netpbm(NetpbmKind::Ppm),
            ),
            (
                vec!["--format", "pam"],
                "pam",
                page.render(&base).to_netpbm(NetpbmKind::Pam),
            ),
        ];
        for (name, screening) in screenings {
            cases.push((
                vec!["--format", "pbm", "--screening", name],
                "pbm",
                page.render_bilevel(&base, screening).to_pbm(),
            ));
            cases.push((
                vec!["--format", "pkm", "--screening", name],
                "pkm",
                page.render(&ink).to_netpbm(NetpbmKind::Pkm(screening)),
            ));
        }
        cases.push((
            vec!["--format", "pbm"],
            "pbm",
            page.render_bilevel(&base, Screening::OrderedDither)
                .to_pbm(),
        ));
        for (flags, extension, expected) in cases {
            let dir = scratch(&format!("format-{}", flags.join("-")));
            let mut given = args(&flags);
            given.extend(args(&["--out", &dir, "--page", "2", "doc.pdf"]));
            let options = Options::parse(&given).expect("parses");
            let walked = render_walk(&options, &dir, "doc", &doc);
            assert_eq!(walked.len(), 1, "{flags:?}");
            let line = walked[0].as_ref().expect("the page is written");
            let path = format!("{dir}/doc-0002.{extension}");
            assert!(line.contains(&path), "{flags:?}: {line}");
            let written = std::fs::read(&path).expect("the file is there");
            assert_eq!(
                Some(written),
                expected,
                "{flags:?}: the facade's file for the page"
            );
            let _ = std::fs::remove_dir_all(&dir);
        }
        for (flags, refusal) in [
            (
                &["--screening", "dither"][..],
                "--screening halftones a page to one bit: give it with --format pbm or pkm",
            ),
            (
                &["--format", "ppm", "--screening", "dither"][..],
                "--screening halftones a page to one bit: give it with --format pbm or pkm",
            ),
            (
                &["--format", "tiff"][..],
                "`--format tiff`: the formats are `png`, `pbm`, `pgm`, `ppm`, `pam` and `pkm` \
                 for a page, and `csv`, `json`, `md` and `html` for its tables",
            ),
            (
                &["--format", "pbm", "--screening", "stochastic"][..],
                "`--screening stochastic`: the screenings are `dither`, `diffusion` and \
                 `halftones`",
            ),
        ] {
            let mut given = args(flags);
            given.push("a.pdf".to_string());
            assert_eq!(
                Options::parse(&given).err().as_deref(),
                Some(refusal),
                "{flags:?}"
            );
        }
        assert!(
            help().contains("[--format FORMAT [--screening S]]"),
            "render's line names them"
        );
    }
}
