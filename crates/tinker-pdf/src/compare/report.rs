//! A comparison written out ([`Comparison::serialize`]): as JSON, which holds
//! all of it, and as lines to be read, which are also what a mark on a page
//! says of its change ([`note`]).

use std::collections::BTreeSet;
use std::fmt::Write as _;

use tinker_pdf_content::serialize::{json_quad, json_string};

use super::{
    ChangeClass, ChangeFormat, ChangeRegion, ChangeSide, CompareWarning, ComparedDocument,
    Comparison, ComparisonChange,
};

/// The version of the JSON object a comparison is written as. It changes when
/// a key changes meaning or goes away; a new key does not change it.
///
/// ```
/// # use tinker_pdf::{ComparisonFormat, Document, DocumentBuilder, COMPARISON_FORMAT_VERSION};
/// # let draft = |lines: &[&str]| {
/// #     let mut builder = DocumentBuilder::new();
/// #     builder.add_base_font(b"F", b"Helvetica");
/// #     builder.add_page(400.0, 400.0, |page| {
/// #         for (line, y) in lines.iter().zip((1..).map(|line| 380.0 - 20.0 * f64::from(line))) {
/// #             page.text(b"F", 12.0, 20.0, y, line);
/// #         }
/// #     });
/// #     Document::open(builder.finish())
/// # };
/// # let old = draft(&["The rent is 900 a month."])?;
/// # let new = draft(&["The rent is 950 a month."])?;
/// // What a program that reads a comparison looks at before anything else.
/// let json = old.compare_text(&new)?.serialize(ComparisonFormat::Json);
/// let version = COMPARISON_FORMAT_VERSION;
/// assert!(json.contains(&format!("\"version\":{version}")));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub const COMPARISON_FORMAT_VERSION: u32 = 1;

/// The form a comparison is written out in ([`Comparison::serialize`]).
///
/// ```
/// # use tinker_pdf::{ComparisonFormat, Document, DocumentBuilder};
/// # let draft = |lines: &[&str]| {
/// #     let mut builder = DocumentBuilder::new();
/// #     builder.add_base_font(b"F", b"Helvetica");
/// #     builder.add_page(400.0, 400.0, |page| {
/// #         for (line, y) in lines.iter().zip((1..).map(|line| 380.0 - 20.0 * f64::from(line))) {
/// #             page.text(b"F", 12.0, 20.0, y, line);
/// #         }
/// #     });
/// #     Document::open(builder.finish())
/// # };
/// # let old = draft(&["The rent is 900 a month."])?;
/// # let new = draft(&["The rent is 950 a month."])?;
/// let comparison = old.compare_text(&new)?;
/// let lines = comparison.serialize(ComparisonFormat::Text);
/// assert_eq!(lines, "page 1: replaced\n- 900\n+ 950\n");
/// let json = comparison.serialize(ComparisonFormat::Json);
/// assert!(json.starts_with('{') && json.contains("\"class\":\"replace\""));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ComparisonFormat {
    /// JSON (RFC 8259), which says all a comparison holds: one object of
    /// `format`, `version`, `changes` and `warnings`, a change a line.
    ///
    /// A change has its `class` — `insert`, `delete`, `replace`, `move` or
    /// `format` — and its sides, `old` and `new`. A side has its `text` and its
    /// `regions`; its `place`, where it has one; and, on a change of format, its
    /// `format`: a `font`, a `size` and a `color` of three numbers from 0 to
    /// 255, the first and the last `null` where there is none. A region is a
    /// `page`, counted from 0, and a `quad`, eight numbers of three decimals:
    /// the corner at the upper left, the upper right, the lower left and the
    /// lower right. A warning has its `kind` and what it says by name.
    Json,
    /// Lines to be read.
    ///
    /// A change's first line is where it is and what it is, `page 2, now page
    /// 3: replaced`: its pages in the old document and, where they are others,
    /// in the new one, counted from 1, and `inserted`, `deleted`, `replaced`,
    /// `moved` or `set another way`. Its words follow, the old document's
    /// after `- ` and the new one's after `+ `, or once, after two spaces,
    /// where both have the same; and last, for words set another way, how each
    /// document sets them, after the same signs. The warnings stand at the
    /// end. A comparison with no change is the line `nothing changed`. A
    /// control character is written as U+FFFD.
    Text,
}

impl Comparison {
    /// The comparison written out in `format`.
    ///
    /// ```
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// use tinker_pdf::{ComparisonFormat, Document};
    /// # use tinker_pdf::{DocumentBuilder, WriteMode, WriteOptions};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_base_font(b"F", b"Helvetica");
    /// # let rent = "The rent is 900.";
    /// # builder.add_page(400.0, 400.0, |page| page.text(b"F", 12.0, 20.0, 340.0, rent));
    /// # let mut editor = Document::open(builder.finish())?.editor();
    /// # editor.append_content(0, b"BT /F 12 Tf 20 320 Td (No dogs.) Tj ET");
    /// # let options = WriteOptions { mode: WriteMode::Incremental, ..WriteOptions::default() };
    /// # let signed = Document::open(editor.save(&options))?;
    /// // What was changed in the file since it was first saved.
    /// let changes = signed.at_revision(1)?.compare_text(&signed)?;
    /// assert_eq!(changes.serialize(ComparisonFormat::Text), "page 1: inserted\n+ No dogs.\n");
    /// # Ok(())
    /// # }
    /// ```
    #[must_use]
    pub fn serialize(&self, format: ComparisonFormat) -> String {
        let mut out = String::new();
        match format {
            ComparisonFormat::Json => self.json(&mut out),
            ComparisonFormat::Text => self.lines(&mut out),
        }
        out
    }

    fn json(&self, out: &mut String) {
        let _ = write!(
            out,
            "{{\"format\":\"tinker-pdf/comparison\",\"version\":{COMPARISON_FORMAT_VERSION},\"changes\":["
        );
        for (at, change) in self.changes.iter().enumerate() {
            let _ = write!(
                out,
                "{}\n{{\"class\":\"{}\",\"old\":",
                if at > 0 { "," } else { "" },
                name(change.class)
            );
            json_side(out, &change.old);
            out.push_str(",\"new\":");
            json_side(out, &change.new);
            out.push('}');
        }
        out.push_str("\n],\"warnings\":[");
        for (at, warning) in self.warnings.iter().enumerate() {
            if at > 0 {
                out.push(',');
            }
            let _ = match warning {
                CompareWarning::NotTheFewest { cuts } => {
                    write!(out, "{{\"kind\":\"not-the-fewest\",\"cuts\":{cuts}}}")
                }
                CompareWarning::TooManyWords { document, page } => write!(
                    out,
                    "{{\"kind\":\"too-many-words\",\"document\":\"{}\",\"page\":{page}}}",
                    which(*document)
                ),
            };
        }
        out.push_str("]}\n");
    }

    fn lines(&self, out: &mut String) {
        if self.changes.is_empty() {
            out.push_str("nothing changed\n");
        }
        for change in &self.changes {
            write_change(change, |line| {
                out.push_str(line);
                out.push('\n');
            });
        }
        for warning in &self.warnings {
            let _ = writeln!(out, "warning: {warning}");
        }
    }
}

fn name(class: ChangeClass) -> &'static str {
    match class {
        ChangeClass::Insert => "insert",
        ChangeClass::Delete => "delete",
        ChangeClass::Replace => "replace",
        ChangeClass::Move => "move",
        ChangeClass::Format => "format",
    }
}

/// Which of the two a document is, in a word.
pub(super) fn which(document: ComparedDocument) -> &'static str {
    match document {
        ComparedDocument::Old => "old",
        ComparedDocument::New => "new",
    }
}

fn json_side(out: &mut String, side: &ChangeSide) {
    out.push_str("{\"text\":");
    json_string(out, &side.text);
    out.push_str(",\"regions\":[");
    for (at, region) in side.regions.iter().enumerate() {
        if at > 0 {
            out.push(',');
        }
        json_region(out, region);
    }
    out.push(']');
    if let Some(place) = &side.place {
        out.push_str(",\"place\":");
        json_region(out, place);
    }
    if let Some(ChangeFormat { font, size, color }) = &side.format {
        out.push_str(",\"format\":{\"font\":");
        match font {
            Some(font) => json_string(out, font),
            None => out.push_str("null"),
        }
        let _ = write!(out, ",\"size\":{size},\"color\":");
        let _ = match color {
            Some([r, g, b]) => write!(out, "[{r},{g},{b}]}}"),
            None => write!(out, "null}}"),
        };
    }
    out.push('}');
}

fn json_region(out: &mut String, region: &ChangeRegion) {
    let _ = write!(out, "{{\"page\":{},\"quad\":", region.page);
    json_quad(out, &region.quad);
    out.push('}');
}

/// What a change is, in one or a few words.
pub(super) fn said(class: ChangeClass) -> &'static str {
    match class {
        ChangeClass::Insert => "inserted",
        ChangeClass::Delete => "deleted",
        ChangeClass::Replace => "replaced",
        ChangeClass::Move => "moved",
        ChangeClass::Format => "set another way",
    }
}

/// Hands each line [`ComparisonFormat::Text`] has of `change` to `each`.
fn write_change(change: &ComparisonChange, mut each: impl FnMut(&str)) {
    let ComparisonChange { class, old, new } = change;
    let (before, now) = (pages(old), pages(new));
    let place = match (before.as_str(), now.as_str()) {
        ("", "") => String::new(),
        (before, "") => format!("{before}: "),
        ("", now) => format!("now {now}: "),
        (before, now) if before == now => format!("{before}: "),
        (before, now) => format!("{before}, now {now}: "),
    };
    each(&(place + said(*class)));
    if old.text == new.text {
        each(&("  ".to_owned() + &printed(&old.text)));
    } else {
        for (sign, side) in [("- ", old), ("+ ", new)] {
            if !side.text.is_empty() {
                each(&(sign.to_owned() + &printed(&side.text)));
            }
        }
    }
    for (sign, side) in [("-", old), ("+", new)] {
        if let Some(ChangeFormat { font, size, color }) = &side.format {
            let font = font.as_deref().map_or_else(
                || "a font with no name".to_owned(),
                |font| printed(font).into_owned(),
            );
            let color = match color {
                Some([r, g, b]) => format!("#{r:02x}{g:02x}{b:02x}"),
                None => "in no one colour".to_owned(),
            };
            each(&format!("{sign} in {font} {size} {color}"));
        }
    }
}

/// `text` with each control character as U+FFFD, so that it is one line and
/// tells a terminal nothing.
pub(super) fn printed(text: &str) -> std::borrow::Cow<'_, str> {
    if text.contains(char::is_control) {
        text.replace(char::is_control, "\u{FFFD}").into()
    } else {
        text.into()
    }
}

/// The pages a side is on, or would stand on, counted from 1: `page 2`, or
/// `pages 1-3, 7`. Empty for one that is on none.
fn pages(side: &ChangeSide) -> String {
    let regions = side.regions.iter().chain(&side.place);
    let pages: BTreeSet<u64> = regions.map(|region| u64::from(region.page) + 1).collect();
    let mut ranges: Vec<(u64, u64)> = Vec::new();
    for page in pages {
        match ranges.last_mut() {
            Some((_, last)) if *last + 1 == page => *last = page,
            _ => ranges.push((page, page)),
        }
    }
    let mut out = match ranges.as_slice() {
        [] => return String::new(),
        [(first, last)] if first == last => "page ".to_owned(),
        _ => "pages ".to_owned(),
    };
    for (at, (first, last)) in ranges.into_iter().enumerate() {
        let between = if at > 0 { ", " } else { "" };
        let _ = match last - first {
            0 => write!(out, "{between}{first}"),
            _ => write!(out, "{between}{first}-{last}"),
        };
    }
    out
}

/// The most characters of a line that a mark's note has.
const NOTE_LINE: usize = 400;

/// What a mark on a page says of its change: the lines
/// [`ComparisonFormat::Text`] has of it, each cut at [`NOTE_LINE`] characters
/// so that a note is short however much was put in or taken out, and ended by
/// a carriage return, as 12.5.6.2 has the paragraphs of a note.
pub(super) fn note(change: &ComparisonChange) -> String {
    let mut out = String::new();
    write_change(change, |line| {
        if !out.is_empty() {
            out.push('\r');
        }
        match line.char_indices().nth(NOTE_LINE) {
            Some((end, _)) => {
                out.push_str(line.get(..end).unwrap_or_default().trim_end());
                out.push('\u{2026}');
            }
            None => out.push_str(line),
        }
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use tinker_pdf_content::Quad;

    fn region(page: u32) -> ChangeRegion {
        ChangeRegion {
            page,
            quad: Quad {
                ul: (10.0, 21.5),
                ur: (30.25, 21.5),
                ll: (10.0, 12.0004),
                lr: (30.25, 12.0004),
            },
        }
    }

    fn side(text: &str, pages: &[u32]) -> ChangeSide {
        ChangeSide {
            text: text.to_owned(),
            regions: pages.iter().map(|page| region(*page)).collect(),
            ..ChangeSide::default()
        }
    }

    fn change(class: ChangeClass, old: ChangeSide, new: ChangeSide) -> ComparisonChange {
        ComparisonChange { class, old, new }
    }

    fn all() -> Comparison {
        let gone = ChangeSide {
            place: Some(region(1)),
            ..ChangeSide::default()
        };
        let set = |side: ChangeSide, font: Option<&str>, size, color| ChangeSide {
            format: Some(ChangeFormat {
                font: font.map(str::to_owned),
                size,
                color,
            }),
            ..side
        };
        Comparison {
            changes: vec![
                change(ChangeClass::Insert, gone.clone(), side("in \"ink\"", &[2])),
                change(ChangeClass::Delete, side("and costs", &[1]), gone),
                change(
                    ChangeClass::Replace,
                    side("Draft\u{1B}[2J", &[0, 1, 2, 4]),
                    side("Final", &[2, 1, 0, 0, 6]),
                ),
                change(
                    ChangeClass::Move,
                    side("The rent is due.", &[3]),
                    side("The rent is due.", &[8]),
                ),
                change(
                    ChangeClass::Format,
                    set(side("Total", &[0]), Some("Alpha"), 11.0, Some([0, 0, 0])),
                    set(side("Total", &[0]), None, 12.125, None),
                ),
                change(
                    ChangeClass::Insert,
                    ChangeSide::default(),
                    side("A picture", &[]),
                ),
                change(
                    ChangeClass::Insert,
                    ChangeSide::default(),
                    side("Alone", &[0]),
                ),
            ],
            warnings: vec![
                CompareWarning::NotTheFewest { cuts: 2 },
                CompareWarning::TooManyWords {
                    document: ComparedDocument::New,
                    page: 9,
                },
            ],
        }
    }

    /// Every class and warning as lines, pages from 1, and neither a page nor
    /// words said twice that both documents have.
    #[test]
    fn a_comparison_is_lines_to_be_read() {
        assert_eq!(
            all().serialize(ComparisonFormat::Text),
            "page 2, now page 3: inserted\n\
             + in \"ink\"\n\
             page 2: deleted\n\
             - and costs\n\
             pages 1-3, 5, now pages 1-3, 7: replaced\n\
             - Draft\u{FFFD}[2J\n\
             + Final\n\
             page 4, now page 9: moved\n\
             \u{20} The rent is due.\n\
             page 1: set another way\n\
             \u{20} Total\n\
             - in Alpha 11 #000000\n\
             + in a font with no name 12.125 in no one colour\n\
             inserted\n\
             + A picture\n\
             now page 1: inserted\n\
             + Alone\n\
             warning: there may be fewer changes: the texts are too far apart to look for the \
             fewest, and were cut in 2 places\n\
             warning: the new document has more words than are compared, and was not read from \
             page 10 on\n"
        );
        let nothing = Comparison::default();
        assert_eq!(
            nothing.serialize(ComparisonFormat::Text),
            "nothing changed\n"
        );
    }

    /// The JSON a caller parses, byte for byte: its keys are a promise
    /// [`COMPARISON_FORMAT_VERSION`] makes.
    #[test]
    fn a_comparison_is_one_json_object() {
        let region =
            |page: u32| format!("{{\"page\":{page},\"quad\":[10,21.5,30.25,21.5,10,12,30.25,12]}}");
        let mut few = all();
        few.changes.truncate(5);
        few.changes.drain(1..4);
        assert_eq!(
            few.serialize(ComparisonFormat::Json),
            format!(
                "{{\"format\":\"tinker-pdf/comparison\",\"version\":1,\"changes\":[\n\
                 {{\"class\":\"insert\",\"old\":{{\"text\":\"\",\"regions\":[],\"place\":{}}},\
                 \"new\":{{\"text\":\"in \\\"ink\\\"\",\"regions\":[{}]}}}},\n\
                 {{\"class\":\"format\",\"old\":{{\"text\":\"Total\",\"regions\":[{}],\
                 \"format\":{{\"font\":\"Alpha\",\"size\":11,\"color\":[0,0,0]}}}},\
                 \"new\":{{\"text\":\"Total\",\"regions\":[{}],\
                 \"format\":{{\"font\":null,\"size\":12.125,\"color\":null}}}}}}\n\
                 ],\"warnings\":[{{\"kind\":\"not-the-fewest\",\"cuts\":2}},\
                 {{\"kind\":\"too-many-words\",\"document\":\"new\",\"page\":9}}]}}\n",
                region(1),
                region(2),
                region(0),
                region(0),
            )
        );
        assert_eq!(
            Comparison::default().serialize(ComparisonFormat::Json),
            "{\"format\":\"tinker-pdf/comparison\",\"version\":1,\"changes\":[\n],\"warnings\":[]}\n"
        );
    }

    /// A note is the change's lines, however long its words are.
    #[test]
    fn a_note_is_short() {
        let long = "word ".repeat(1_000);
        let old = side("Alpha", &[0]);
        let replaced = change(ChangeClass::Replace, old, side(long.trim_end(), &[1]));
        let note = note(&replaced);
        // 400 characters: the sign's two, 79 words and most of another.
        let cut = format!("+ {}wor\u{2026}", "word ".repeat(79));
        let lines: Vec<&str> = note.split('\r').collect();
        assert_eq!(lines, ["page 1, now page 2: replaced", "- Alpha", &cut]);
        assert_eq!(cut.chars().count(), NOTE_LINE + 1);
    }
}
