//! `tpdf trace`: what a document's pages have a device do, as one XML document.

use std::io::{self, BufWriter};

use tinker_pdf::{Document, TraceOptions, TraceWriter};

use crate::writing::takes_only;
use crate::{run, sound, Options};

/// Prints the trace of the pages asked for, each call as it is made.
pub(crate) fn trace(options: &Options) -> Result<(), String> {
    let own = [
        "--boxes",
        "--fonts",
        "--glyphs",
        "--metric-matching",
        "--no-annotations",
        "--page",
        "--pages",
        "--password",
    ];
    takes_only(options, "trace", &own)?;
    if options.files.len() > 1 {
        let files = options.files.len();
        return Err(format!(
            "trace prints the calls of one file and was given {files}"
        ));
    }
    run(options, traced)
}

fn traced(options: &Options, _path: &str, doc: &Document) -> Result<(), String> {
    let mut asked = TraceOptions::default();
    asked.parameters = !options.boxes;
    asked.glyphs = options.glyphs;
    asked.annotations = options.annotations;
    let failed = |error: io::Error| format!("writing the trace: {error}");
    let mut writer = TraceWriter::new(asked, BufWriter::new(io::stdout().lock()));
    for index in options.pages(doc) {
        if let Some(page) = doc.page(index) {
            writer.page(&page).map_err(failed)?;
            sound()?;
        }
    }
    writer.finish().map(|_| ()).map_err(failed)
}
