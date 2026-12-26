//! `tpdf barcode`: a symbol on a page of its own size.
//!
//! A wrapper over the facade (ruling 11): the encoders say what their data may
//! be and the drawing door what a symbol looks like, and this names them on a
//! command line. Its arguments are a symbology's data rather than files, so it
//! reads them itself rather than through [`crate::Options`]: `--format` means
//! here what the symbology says it does.

use std::ops::RangeInclusive;

use tinker_pdf::barcode::{
    self, AustraliaPostFormat, Bar, BarcodeError, CustomerInformation, Symbol, SymbolStyle,
};
use tinker_pdf::DocumentBuilder;

/// The font resource a symbol's text is set in.
const FONT: &[u8] = b"F1";

/// What the command line asks for, unread.
#[derive(Default)]
struct Asked<'a> {
    /// The symbology and its data, in order.
    words: Vec<&'a str>,
    out: Option<&'a str>,
    scale: Option<&'a str>,
    text: Option<&'a str>,
    quiet: bool,
    /// The options one symbology or another has of its own, each with its
    /// value.
    own: Vec<(&'a str, &'a str)>,
}

impl<'a> Asked<'a> {
    fn parse(args: &'a [String]) -> Result<Asked<'a>, String> {
        let mut asked = Asked::default();
        let mut args = args.iter().map(String::as_str);
        while let Some(arg) = args.next() {
            if arg == "--" {
                // What is left is data, whatever it starts with.
                asked.words.extend(args);
                break;
            }
            let mut value = || args.next().ok_or_else(|| format!("{arg} needs a value"));
            match arg {
                "--quiet" => asked.quiet = true,
                "--out" => asked.out = Some(value()?),
                "--scale" => asked.scale = Some(value()?),
                "--text" => asked.text = Some(value()?),
                "--digits" | "--characters" | "--bars" | "--format" => {
                    asked.own.push((arg, value()?));
                }
                _ if arg.starts_with("--") => return Err(format!("unknown option `{arg}`")),
                _ => asked.words.push(arg),
            }
        }
        Ok(asked)
    }
}

/// `tpdf barcode <symbology> <data>... --out FILE`: what it reports.
pub(crate) fn run(args: &[String]) -> Result<Vec<String>, String> {
    let asked = Asked::parse(args)?;
    let out = asked.out.ok_or("barcode needs --out FILE")?;
    let symbol = encoded(&asked)?;
    let mut style = SymbolStyle::default();
    if let Some(scale) = asked.scale {
        style.scale = positive("--scale", scale)?;
    }
    if let Some(size) = asked.text {
        if symbol.text.is_empty() {
            return Err(format!("{} prints no text", asked.words[0]));
        }
        style.font = Some(FONT);
        style.text_size = positive("--text", size)?;
    }

    let (width, height) = barcode::extent(&symbol, &style);
    let mut builder = DocumentBuilder::new();
    if style.font.is_some() {
        builder.add_base_font(FONT, b"Helvetica");
    }
    builder.add_page(width, height, |page| {
        barcode::draw(page, &symbol, 0.0, 0.0, &style);
    });
    let bytes = builder.finish();
    std::fs::write(out, &bytes).map_err(|e| format!("writing {out}: {e}"))?;
    if asked.quiet {
        return Ok(Vec::new());
    }
    Ok(vec![format!(
        "wrote {out} ({width:.1} x {height:.1} points, {} bytes)",
        bytes.len()
    )])
}

/// The symbol the command line's words and options make.
fn encoded(asked: &Asked<'_>) -> Result<Symbol, String> {
    let Some((&symbology, data)) = asked.words.split_first() else {
        return Err("barcode needs a symbology; try --help".to_string());
    };
    let takes = |words: RangeInclusive<usize>, names: &str, own: &[&str]| {
        if let Some((option, _)) = asked.own.iter().find(|(option, _)| !own.contains(option)) {
            return Err(format!("{symbology} takes no {option}"));
        }
        if !words.contains(&data.len()) {
            return Err(format!("{symbology} takes {names}"));
        }
        Ok(())
    };
    let refused = |error: BarcodeError| format!("{symbology}: {error}");
    let second = data.get(1).copied().unwrap_or_default();
    match symbology {
        "intelligent-mail" => {
            takes(1..=2, "TRACKING [ROUTING]", &[])?;
            barcode::intelligent_mail(data[0], second).map_err(refused)
        }
        "australia-post" => {
            let own = ["--digits", "--characters", "--bars", "--format"];
            takes(1..=1, "SORTING-CODE", &own)?;
            let (information, format) = customer(&asked.own)?;
            barcode::australia_post(data[0], information.borrowed(), format).map_err(refused)
        }
        "japan-post" => {
            takes(1..=2, "POSTCODE [ADDRESS-NUMBER]", &[])?;
            barcode::japan_post(data[0], second).map_err(refused)
        }
        _ => Err(format!(
            "unknown symbology `{symbology}`: there are intelligent-mail, australia-post and \
             japan-post"
        )),
    }
}

/// What `australia-post`'s options fill the customer information field with.
#[derive(Default)]
enum Information<'a> {
    #[default]
    None,
    Digits(&'a str),
    Characters(&'a str),
    Bars(Vec<Bar>),
}

impl Information<'_> {
    fn borrowed(&self) -> CustomerInformation<'_> {
        match self {
            Information::None => CustomerInformation::None,
            Information::Digits(digits) => CustomerInformation::Digits(digits),
            Information::Characters(characters) => CustomerInformation::Characters(characters),
            Information::Bars(bars) => CustomerInformation::Bars(bars),
        }
    }
}

/// `australia-post`'s own options: the customer information, given one way at
/// most, and the format.
fn customer<'a>(
    own: &[(&str, &'a str)],
) -> Result<(Information<'a>, Option<AustraliaPostFormat>), String> {
    let (mut information, mut format) = (Information::None, None);
    for &(option, value) in own {
        if option == "--format" {
            format = Some(match value {
                "11" => AustraliaPostFormat::Standard,
                "59" => AustraliaPostFormat::Customer2,
                "62" => AustraliaPostFormat::Customer3,
                _ => return Err(format!("`--format {value}`: the formats are 11, 59 and 62")),
            });
            continue;
        }
        if !matches!(information, Information::None) {
            return Err("choose one of --digits, --characters and --bars".to_string());
        }
        information = match option {
            "--digits" => Information::Digits(value),
            "--characters" => Information::Characters(value),
            _ => Information::Bars(value.chars().map(bar).collect::<Result<_, _>>()?),
        };
    }
    Ok((information, format))
}

/// A bar as `--bars` spells it.
fn bar(state: char) -> Result<Bar, String> {
    match state {
        'F' => Ok(Bar::Full),
        'A' => Ok(Bar::Ascender),
        'D' => Ok(Bar::Descender),
        'T' => Ok(Bar::Tracker),
        _ => Err(format!("`--bars`: a bar is F, A, D or T, not {state:?}")),
    }
}

fn positive(option: &str, raw: &str) -> Result<f64, String> {
    raw.parse()
        .ok()
        .filter(|value: &f64| value.is_finite() && *value > 0.0)
        .ok_or_else(|| format!("`{option} {raw}` is not a size"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::written_support::authored;

    /// Runs the command over `args` and a file of this test's own, and hands
    /// back what it reported and the file, where it wrote one.
    fn ran(name: &str, args: &[&str]) -> (Result<Vec<String>, String>, Option<Vec<u8>>) {
        let out =
            std::env::temp_dir().join(format!("tpdf-barcode-{name}-{}.pdf", std::process::id()));
        let _ = std::fs::remove_file(&out);
        let args: Vec<String> = args
            .iter()
            .map(|arg| arg.replace("OUT", &out.to_string_lossy()))
            .collect();
        let report = run(&args);
        let written = std::fs::read(&out).ok();
        let _ = std::fs::remove_file(&out);
        (report, written)
    }

    /// The page the facade draws `symbol` on in `style`, as the command does:
    /// the size of its extent.
    fn page_of(symbol: &Symbol, style: &SymbolStyle<'_>) -> Vec<u8> {
        let (width, height) = barcode::extent(symbol, style);
        let mut builder = DocumentBuilder::new();
        if style.font.is_some() {
            builder.add_base_font(b"F1", b"Helvetica");
        }
        builder.add_page(width, height, |page| {
            assert!(barcode::draw(page, symbol, 0.0, 0.0, style));
        });
        let bytes = builder.finish();
        authored("a symbol's page", &bytes);
        bytes
    }

    /// Every symbology, with every option it has, writes the page the facade
    /// draws from the same data.
    #[test]
    fn every_symbology_is_written_as_the_facade_draws_it() {
        let (plain, lettered) = (
            SymbolStyle::default(),
            SymbolStyle {
                font: Some(b"F1"),
                text_size: 12.0,
                scale: 0.95,
                ..SymbolStyle::default()
            },
        );
        let mail = |routing| barcode::intelligent_mail("01234567094987654321", routing);
        let post = |information, format| barcode::australia_post("39549554", information, format);
        let japan = |address| barcode::japan_post("263-0023", address);
        let cases: [(&[&str], Result<Symbol, BarcodeError>, SymbolStyle<'_>); 10] = [
            (
                &["intelligent-mail", "01234567094987654321"],
                mail(""),
                plain,
            ),
            (
                &[
                    "intelligent-mail",
                    "01234567094987654321",
                    "01234567891",
                    "--text",
                    "12",
                    "--scale",
                    "0.95",
                ],
                mail("01234567891"),
                lettered,
            ),
            (
                &["australia-post", "39549554"],
                post(CustomerInformation::None, None),
                plain,
            ),
            (
                &["australia-post", "39549554", "--digits", "32211324"],
                post(CustomerInformation::Digits("32211324"), None),
                plain,
            ),
            (
                &[
                    "australia-post",
                    "39549554",
                    "--characters",
                    "A124B",
                    "--format",
                    "62",
                    "--scale",
                    "0.95",
                    "--text",
                    "12",
                ],
                post(
                    CustomerInformation::Characters("A124B"),
                    Some(AustraliaPostFormat::Customer3),
                ),
                lettered,
            ),
            (
                &["australia-post", "39549554", "--bars", "FADT"],
                post(
                    CustomerInformation::Bars(&[
                        Bar::Full,
                        Bar::Ascender,
                        Bar::Descender,
                        Bar::Tracker,
                    ]),
                    None,
                ),
                plain,
            ),
            (
                &["australia-post", "--format", "59", "39549554"],
                post(
                    CustomerInformation::None,
                    Some(AustraliaPostFormat::Customer2),
                ),
                plain,
            ),
            (
                &["australia-post", "39549554", "--format", "11"],
                post(
                    CustomerInformation::None,
                    Some(AustraliaPostFormat::Standard),
                ),
                plain,
            ),
            (&["japan-post", "263-0023"], japan(""), plain),
            (
                &["japan-post", "--", "263-0023", "3-20-5-403"],
                japan("3-20-5-403"),
                plain,
            ),
        ];
        for (args, symbol, style) in cases {
            let want = page_of(&symbol.expect("the facade's symbol"), &style);
            let args = [&["--out", "OUT"], args].concat();
            let (report, written) = ran("drawn", &args);
            let report = report.unwrap_or_else(|error| panic!("{args:?}: {error}"));
            assert_eq!(written.as_deref(), Some(want.as_slice()), "{args:?}");
            assert!(
                matches!(report.as_slice(), [line] if line.starts_with("wrote ")),
                "{args:?}: {report:?}"
            );
        }
        let (report, written) = ran(
            "quiet",
            &["japan-post", "263-0023", "--quiet", "--out", "OUT"],
        );
        assert_eq!(report, Ok(Vec::new()));
        assert!(written.is_some());
    }

    /// What makes no symbol says what is wrong with it, and writes nothing.
    #[test]
    fn a_command_that_makes_no_symbol_says_why() {
        let post = ["--out", "OUT", "australia-post", "39549554"];
        let mail = ["--out", "OUT", "intelligent-mail"];
        let cases: [(&[&str], &[&str], &str); 17] = [
            (&[], &["japan-post", "263-0023"], "--out FILE"),
            (&[], &["--out"], "--out needs a value"),
            (&["--out", "OUT"], &[], "needs a symbology"),
            (&["--out", "OUT"], &["qr", "text"], "unknown symbology `qr`"),
            (&mail, &[], "takes TRACKING [ROUTING]"),
            (&mail, &["1", "2", "3"], "takes TRACKING [ROUTING]"),
            (&mail, &["1"], "tracking code has 1 digits"),
            (
                &mail,
                &["01234567094987654321", "--digits", "1"],
                "intelligent-mail takes no --digits",
            ),
            (&post, &["--dpi", "3"], "unknown option `--dpi`"),
            (&post, &["--scale", "0"], "`--scale 0` is not a size"),
            (&post, &["--text", "large"], "`--text large` is not a size"),
            (&post, &["--format", "00"], "the formats are 11, 59 and 62"),
            (&post, &["--bars", "FAX"], "a bar is F, A, D or T, not 'X'"),
            (
                &post,
                &["--digits", "1", "--characters", "A"],
                "choose one of --digits, --characters and --bars",
            ),
            (
                &post,
                &["--characters", "A?"],
                "customer information cannot hold '?'",
            ),
            (
                &post,
                &["--digits", "1", "--format", "11"],
                "comes to 2 bars, and the format holds 0",
            ),
            (
                &["--out", "OUT", "japan-post", "263-0023"],
                &["--text", "10"],
                "japan-post prints no text",
            ),
        ];
        for (start, end, why) in cases {
            let args = [start, end].concat();
            let (report, written) = ran("refused", &args);
            let error = report.expect_err("no symbol");
            assert!(error.contains(why), "{args:?}: {error}");
            assert_eq!(written, None, "{args:?}");
        }
    }

    /// The help names each symbology with what it takes, and each option.
    #[test]
    fn the_help_names_every_symbology_and_option() {
        for named in [
            "tpdf barcode <symbology> <data>... --out FILE",
            "intelligent-mail TRACKING [ROUTING]",
            "australia-post   SORTING-CODE",
            "japan-post       POSTCODE [ADDRESS-NUMBER]",
            "--scale S",
            "--text SIZE",
            "--digits D, --characters C, --bars B",
            "--format 11|59|62",
        ] {
            assert!(crate::help().contains(named), "{named}");
        }
    }
}
