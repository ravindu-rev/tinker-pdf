//! `collate`: a document put together of pages that were apart.
//!
//! The facade says how ([`tinker_pdf::page_ranges`]): the order the sides of a
//! stack of sheets have once they are together is [`DuplexScan`]'s. What this
//! adds is opening the files the pages are in and saving the one they come to.

use tinker_pdf::page_ranges::{BackOrder, DuplexScan};
use tinker_pdf::WriteOptions;

use super::{check, needs_out, open_input, pages, plural, rewrite, save_to, takes};
use crate::Options;

/// The flags of this module's commands, as they were given.
#[derive(Clone, Debug, Default)]
pub(crate) struct Assembly {
    /// `--backs reversed|forward`: the order the backs were scanned in.
    backs: BackOrder,
}

impl Assembly {
    /// Reads `flag` if it is one of these, `value` being what gives the
    /// argument after it. Returns whether it is.
    pub(crate) fn take(
        &mut self,
        flag: &str,
        mut value: impl FnMut() -> Result<String, String>,
    ) -> Result<bool, String> {
        match flag {
            // Refused where it is neither: the other order puts every back
            // with a sheet that is not its own.
            "--backs" => {
                let raw = value()?;
                self.backs = match raw.as_str() {
                    "reversed" => BackOrder::Reversed,
                    "forward" => BackOrder::Forward,
                    _ => {
                        return Err(format!(
                            "`--backs {raw}`: the orders are `reversed` and `forward`"
                        ))
                    }
                };
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}

/// `tpdf collate <scan.pdf> [--backs ORDER] --out FILE`, or `tpdf collate
/// <fronts.pdf> <backs.pdf> [--backs ORDER] --out FILE`: the two sides of a
/// stack of sheets, scanned one after the other, put together sheet by sheet.
///
/// One file has every front and after them every back; of two, the first has
/// the fronts. The first is the document that is written, as `merge`'s is: its
/// outline and its destinations go with their pages, and its page labels stay
/// with the places, so a scan that numbers its pages numbers them as they are
/// read.
pub(crate) fn collate(options: &Options) -> Result<Vec<String>, String> {
    takes(options, "collate", &["--backs"])?;
    let out = needs_out(options, "collate", "FILE")?;
    let (first, second) = match options.files.as_slice() {
        [scan] => (scan, None),
        [fronts, backs] => (fronts, Some(backs)),
        files => {
            return Err(format!(
                "collate puts together the sides of one file, or of two, and was given {}",
                files.len()
            ))
        }
    };
    let doc = open_input(first, options)?;
    let mut editor = doc.editor();
    let mut inputs = vec![(first.as_str(), doc.is_encrypted())];
    let write = WriteOptions {
        deduplicate_streams: second.is_some(),
        ..rewrite()
    };
    check(&editor, &write, &inputs, "collating it")?;
    let mut scan = DuplexScan::of(doc.page_count());
    if let Some(second) = second {
        let doc = open_input(second, options)?;
        (scan.fronts, scan.backs) = (scan.fronts + scan.backs, doc.page_count());
        let every: Vec<u32> = (0..scan.backs).collect();
        editor
            .import_pages(doc.cos(), &every, scan.fronts)
            .ok_or_else(|| format!("{second}: its pages could not be imported"))?;
        inputs.push((second.as_str(), doc.is_encrypted()));
        check(&editor, &write, &inputs, "collating it")?;
    }
    scan.order = options.assembly.backs;
    let read = scan
        .collated()
        .map_err(|uneven| format!("{}: {uneven}", inputs[inputs.len() - 1].0))?;
    if !editor.keep_pages(&read) {
        return Err(format!("{first}: its pages could not be put in order"));
    }
    let mut lines = vec![format!(
        "  {}: {}, {} and {}",
        inputs
            .iter()
            .map(|(path, _)| *path)
            .collect::<Vec<_>>()
            .join(" with "),
        pages(read.len()),
        plural(scan.fronts as usize, "front", "fronts"),
        plural(scan.backs as usize, "back", "backs")
    )];
    lines.extend(save_to(options, &mut editor, out, write)?);
    Ok(lines)
}

#[cfg(test)]
mod tests {
    use super::super::rotate;
    use super::super::tests::{count_named, held, parse, reopen, scratch, texts, write};
    use super::*;
    use crate::written_support::authored;
    use tinker_pdf::{DocumentBuilder, ImageData};

    /// What a scanner reads of a side of a sheet.
    fn side(sheet: u32, name: &str) -> String {
        format!("sheet {sheet} {name}")
    }

    /// A scan: a picture for every side, the light of the paper in it that of
    /// its place, with the text a recogniser found laid over it.
    fn scan(dir: &str, name: &str, sides: &[String]) -> String {
        let mut builder = DocumentBuilder::new();
        builder.add_base_font(b"F0", b"Helvetica");
        for (at, _) in sides.iter().enumerate() {
            let light = 255 - u8::try_from(at).expect("few sides");
            assert!(builder.add_image(
                format!("Im{at}").as_bytes(),
                &ImageData::Gray8 {
                    width: 4,
                    height: 6,
                    data: &[light; 24],
                }
            ));
        }
        for (at, text) in sides.iter().enumerate() {
            builder.add_page(200.0, 300.0, |page| {
                page.image(format!("Im{at}").as_bytes(), 0.0, 0.0, 200.0, 300.0);
                page.text(b"F0", 12.0, 10.0, 50.0, text);
            });
        }
        let bytes = builder.finish();
        authored("a scan of a stack", &bytes);
        write(dir, name, &bytes)
    }

    /// The two sides of a stack of `sheets` as they are read one after the
    /// other, the backs in `order`, the last one there where `whole`; and the
    /// sides as they are read of the sheets.
    fn stack(sheets: u32, order: &str, whole: bool) -> (Vec<String>, Vec<String>, Vec<String>) {
        let backs = 1..=(if whole { sheets } else { sheets - 1 });
        let fronts: Vec<String> = (1..=sheets).map(|sheet| side(sheet, "front")).collect();
        let mut read = Vec::new();
        for sheet in 1..=sheets {
            read.push(side(sheet, "front"));
            if backs.contains(&sheet) {
                read.push(side(sheet, "back"));
            }
        }
        let mut backs: Vec<String> = backs.map(|sheet| side(sheet, "back")).collect();
        if order == "reversed" {
            backs.reverse();
        }
        (fronts, backs, read)
    }

    #[test]
    fn collate_puts_the_sides_of_a_stack_together() {
        let dir = scratch("collate");
        for sheets in [1, 2, 5] {
            for (order, whole) in [
                ("reversed", true),
                ("forward", true),
                ("reversed", false),
                ("forward", false),
            ] {
                let (fronts, backs, read) = stack(sheets, order, whole);
                let what = format!("{sheets} sheets, the backs {order}, whole: {whole}");
                let one = scan(&dir, "one.pdf", &[&fronts[..], &backs[..]].concat());
                let out = format!("{dir}/of-one.pdf");
                let lines = collate(&parse(&[&one, "--backs", order, "--out", &out])).expect(&what);
                let said = |inputs: String| {
                    format!(
                        "  {inputs}: {}, {} and {}",
                        plural(read.len(), "page", "pages"),
                        plural(fronts.len(), "front", "fronts"),
                        plural(backs.len(), "back", "backs")
                    )
                };
                assert_eq!(lines[0], said(one.clone()));
                let together = reopen(&out, None);
                assert_eq!(texts(&together), read, "{what}");
                for page in 0..together.page_count() {
                    assert_eq!(together.page(page).expect("a page").images().len(), 1);
                }
                held(&what, (&one, None), &out, None);
                if backs.is_empty() {
                    continue;
                }

                let first = scan(&dir, "fronts.pdf", &fronts);
                let second = scan(&dir, "backs.pdf", &backs);
                let out = format!("{dir}/of-two.pdf");
                let asked = [&first, &second, "--backs", order, "--out", &out];
                let lines = collate(&parse(&asked)).expect(&what);
                assert_eq!(lines[0], said(format!("{first} with {second}")));
                let together = reopen(&out, None);
                assert_eq!(texts(&together), read, "{what}");
                assert_eq!(
                    count_named(&together, b"Subtype", b"Image"),
                    fronts.len(),
                    "a picture both files have is in the one once"
                );
                held(&what, (&first, None), &out, None);
            }
        }
    }

    /// The order is the one a stack that is turned over comes in, unless
    /// another is asked for.
    #[test]
    fn collate_takes_the_backs_as_a_turned_stack_has_them() {
        let dir = scratch("collate-order");
        let (fronts, backs, read) = stack(3, "reversed", true);
        let source = scan(&dir, "scan.pdf", &[fronts, backs].concat());
        let out = format!("{dir}/out.pdf");
        collate(&parse(&[&source, "--out", &out])).expect("collates");
        assert_eq!(texts(&reopen(&out, None)), read);
        held("a turned stack", (&source, None), &out, None);

        let args = ["scan.pdf", "--backs", "up"].map(str::to_string);
        assert_eq!(
            Options::parse(&args).err().as_deref(),
            Some("`--backs up`: the orders are `reversed` and `forward`")
        );
    }

    /// Nothing is written of sides that do not go together, and nothing of what
    /// is not one scan or two.
    #[test]
    fn collate_refuses_what_is_not_the_sides_of_one_stack() {
        let dir = scratch("collate-refused");
        let out = format!("{dir}/out.pdf");
        let (fronts, backs, _) = stack(4, "reversed", true);
        let four = scan(&dir, "four.pdf", &fronts);
        let two = scan(&dir, "two.pdf", &backs[..2]);
        let refused = |args: &[&str]| collate(&parse(args)).expect_err("it is refused");
        assert_eq!(
            refused(&[&four, &two, "--out", &out]),
            format!(
                "{two}: {}",
                DuplexScan {
                    fronts: 4,
                    backs: 2,
                    order: BackOrder::Reversed
                }
                .collated()
                .expect_err("uneven")
            )
        );
        assert!(refused(&[&two, &four, "--out", &out]).starts_with(&format!("{four}: ")));
        assert_eq!(
            refused(&[&four, &two, &two, "--out", &out]),
            "collate puts together the sides of one file, or of two, and was given 3"
        );
        assert_eq!(refused(&[&four]), "collate needs --out FILE");
        let other = refused(&[&four, "--pages", "1", "--out", &out]);
        assert!(other.contains("--pages"), "{other}");
        assert!(rotate(&parse(&[
            &four, "--by", "90", "--backs", "forward", "--out", &out
        ]))
        .is_err());
        assert!(!std::path::Path::new(&out).exists());
    }
}
