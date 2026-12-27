//! A formula's tree written as LaTeX (`docs/design/math-extraction.md`, "The
//! writings").
//!
//! What is written is the tree's canonical form, in which formulas that are drawn
//! alike are one, so that a formula its page states and the same one read off the
//! page are one string. [`part`] has the form of each element, [`COMMANDS`] the
//! command of each character that has one, and [`OVER`] and [`UNDER`] those of
//! the marks. The commands are those the LaTeX format defines by itself, so that
//! the string needs no package, and a character that has none is written as
//! itself.

use tinker_pdf_unicode::math::boolean;
use tinker_pdf_unicode::math::letters::{self, Variant};
use tinker_pdf_unicode::math::operators::{entry, lookup, Form};

use super::element::{self, MathElement};
use super::units::{is_function, operator, Kind};

/// The characters the LaTeX format has a command for in mathematics, or writes
/// otherwise than as themselves, in order.
const COMMANDS: [(char, &str); 252] = [
    ('#', "\\#"),
    ('$', "\\$"),
    ('%', "\\%"),
    ('&', "\\&"),
    ('\'', "\\prime"),
    ('\\', "\\backslash"),
    ('^', "\\textrm{\\^{}}"),
    ('_', "\\_"),
    ('{', "\\{"),
    ('}', "\\}"),
    ('~', "\\sim"),
    ('\u{00AC}', "\\neg"),
    ('\u{00B0}', "{}^{\\circ}"),
    ('\u{00B1}', "\\pm"),
    ('\u{00B2}', "{}^{2}"),
    ('\u{00B3}', "{}^{3}"),
    ('\u{00B5}', "\\mu"),
    ('\u{00B7}', "\\cdot"),
    ('\u{00B9}', "{}^{1}"),
    ('\u{00D7}', "\\times"),
    ('\u{00F7}', "\\div"),
    ('\u{0131}', "\\imath"),
    ('\u{0237}', "\\jmath"),
    ('\u{0393}', "\\Gamma"),
    ('\u{0394}', "\\Delta"),
    ('\u{0398}', "\\Theta"),
    ('\u{039B}', "\\Lambda"),
    ('\u{039E}', "\\Xi"),
    ('\u{03A0}', "\\Pi"),
    ('\u{03A3}', "\\Sigma"),
    ('\u{03A5}', "\\Upsilon"),
    ('\u{03A6}', "\\Phi"),
    ('\u{03A8}', "\\Psi"),
    ('\u{03A9}', "\\Omega"),
    ('\u{03B1}', "\\alpha"),
    ('\u{03B2}', "\\beta"),
    ('\u{03B3}', "\\gamma"),
    ('\u{03B4}', "\\delta"),
    ('\u{03B5}', "\\varepsilon"),
    ('\u{03B6}', "\\zeta"),
    ('\u{03B7}', "\\eta"),
    ('\u{03B8}', "\\theta"),
    ('\u{03B9}', "\\iota"),
    ('\u{03BA}', "\\kappa"),
    ('\u{03BB}', "\\lambda"),
    ('\u{03BC}', "\\mu"),
    ('\u{03BD}', "\\nu"),
    ('\u{03BE}', "\\xi"),
    ('\u{03C0}', "\\pi"),
    ('\u{03C1}', "\\rho"),
    ('\u{03C2}', "\\varsigma"),
    ('\u{03C3}', "\\sigma"),
    ('\u{03C4}', "\\tau"),
    ('\u{03C5}', "\\upsilon"),
    ('\u{03C6}', "\\varphi"),
    ('\u{03C7}', "\\chi"),
    ('\u{03C8}', "\\psi"),
    ('\u{03C9}', "\\omega"),
    ('\u{03D1}', "\\vartheta"),
    ('\u{03D5}', "\\phi"),
    ('\u{03D6}', "\\varpi"),
    ('\u{03F1}', "\\varrho"),
    ('\u{03F5}', "\\epsilon"),
    ('\u{2016}', "\\|"),
    ('\u{2020}', "\\dagger"),
    ('\u{2021}', "\\ddagger"),
    ('\u{2022}', "\\bullet"),
    ('\u{2026}', "\\ldots"),
    ('\u{2032}', "\\prime"),
    ('\u{2033}', "\\prime\\prime"),
    ('\u{2034}', "\\prime\\prime\\prime"),
    ('\u{2044}', "/"),
    ('\u{2057}', "\\prime\\prime\\prime\\prime"),
    ('\u{210F}', "\\hbar"),
    ('\u{2111}', "\\Im"),
    ('\u{2113}', "\\ell"),
    ('\u{2118}', "\\wp"),
    ('\u{211C}', "\\Re"),
    ('\u{2126}', "\\Omega"),
    ('\u{2135}', "\\aleph"),
    ('\u{2190}', "\\leftarrow"),
    ('\u{2191}', "\\uparrow"),
    ('\u{2192}', "\\rightarrow"),
    ('\u{2193}', "\\downarrow"),
    ('\u{2194}', "\\leftrightarrow"),
    ('\u{2195}', "\\updownarrow"),
    ('\u{2196}', "\\nwarrow"),
    ('\u{2197}', "\\nearrow"),
    ('\u{2198}', "\\searrow"),
    ('\u{2199}', "\\swarrow"),
    ('\u{21A6}', "\\mapsto"),
    ('\u{21A9}', "\\hookleftarrow"),
    ('\u{21AA}', "\\hookrightarrow"),
    ('\u{21BC}', "\\leftharpoonup"),
    ('\u{21BD}', "\\leftharpoondown"),
    ('\u{21C0}', "\\rightharpoonup"),
    ('\u{21C1}', "\\rightharpoondown"),
    ('\u{21CC}', "\\rightleftharpoons"),
    ('\u{21D0}', "\\Leftarrow"),
    ('\u{21D1}', "\\Uparrow"),
    ('\u{21D2}', "\\Rightarrow"),
    ('\u{21D3}', "\\Downarrow"),
    ('\u{21D4}', "\\Leftrightarrow"),
    ('\u{21D5}', "\\Updownarrow"),
    ('\u{2200}', "\\forall"),
    ('\u{2202}', "\\partial"),
    ('\u{2203}', "\\exists"),
    ('\u{2204}', "\\not\\exists"),
    ('\u{2205}', "\\emptyset"),
    ('\u{2206}', "\\Delta"),
    ('\u{2207}', "\\nabla"),
    ('\u{2208}', "\\in"),
    ('\u{2209}', "\\notin"),
    ('\u{220B}', "\\ni"),
    ('\u{220C}', "\\not\\ni"),
    ('\u{220F}', "\\prod"),
    ('\u{2210}', "\\coprod"),
    ('\u{2211}', "\\sum"),
    ('\u{2212}', "-"),
    ('\u{2213}', "\\mp"),
    ('\u{2215}', "/"),
    ('\u{2216}', "\\setminus"),
    ('\u{2217}', "\\ast"),
    ('\u{2218}', "\\circ"),
    ('\u{2219}', "\\bullet"),
    ('\u{221A}', "\\surd"),
    ('\u{221D}', "\\propto"),
    ('\u{221E}', "\\infty"),
    ('\u{2220}', "\\angle"),
    ('\u{2223}', "\\mid"),
    ('\u{2224}', "\\not\\mid"),
    ('\u{2225}', "\\parallel"),
    ('\u{2226}', "\\not\\parallel"),
    ('\u{2227}', "\\wedge"),
    ('\u{2228}', "\\vee"),
    ('\u{2229}', "\\cap"),
    ('\u{222A}', "\\cup"),
    ('\u{222B}', "\\int"),
    ('\u{222E}', "\\oint"),
    ('\u{2236}', ":"),
    ('\u{223C}', "\\sim"),
    ('\u{2240}', "\\wr"),
    ('\u{2241}', "\\not\\sim"),
    ('\u{2243}', "\\simeq"),
    ('\u{2244}', "\\not\\simeq"),
    ('\u{2245}', "\\cong"),
    ('\u{2247}', "\\not\\cong"),
    ('\u{2248}', "\\approx"),
    ('\u{2249}', "\\not\\approx"),
    ('\u{224D}', "\\asymp"),
    ('\u{2250}', "\\doteq"),
    ('\u{2254}', ":="),
    ('\u{2255}', "=:"),
    ('\u{2260}', "\\neq"),
    ('\u{2261}', "\\equiv"),
    ('\u{2262}', "\\not\\equiv"),
    ('\u{2264}', "\\leq"),
    ('\u{2265}', "\\geq"),
    ('\u{226A}', "\\ll"),
    ('\u{226B}', "\\gg"),
    ('\u{226E}', "\\not<"),
    ('\u{226F}', "\\not>"),
    ('\u{2270}', "\\not\\leq"),
    ('\u{2271}', "\\not\\geq"),
    ('\u{227A}', "\\prec"),
    ('\u{227B}', "\\succ"),
    ('\u{227C}', "\\preceq"),
    ('\u{227D}', "\\succeq"),
    ('\u{2280}', "\\not\\prec"),
    ('\u{2281}', "\\not\\succ"),
    ('\u{2282}', "\\subset"),
    ('\u{2283}', "\\supset"),
    ('\u{2284}', "\\not\\subset"),
    ('\u{2285}', "\\not\\supset"),
    ('\u{2286}', "\\subseteq"),
    ('\u{2287}', "\\supseteq"),
    ('\u{2288}', "\\not\\subseteq"),
    ('\u{2289}', "\\not\\supseteq"),
    ('\u{228E}', "\\uplus"),
    ('\u{2291}', "\\sqsubseteq"),
    ('\u{2292}', "\\sqsupseteq"),
    ('\u{2293}', "\\sqcap"),
    ('\u{2294}', "\\sqcup"),
    ('\u{2295}', "\\oplus"),
    ('\u{2296}', "\\ominus"),
    ('\u{2297}', "\\otimes"),
    ('\u{2298}', "\\oslash"),
    ('\u{2299}', "\\odot"),
    ('\u{22A2}', "\\vdash"),
    ('\u{22A3}', "\\dashv"),
    ('\u{22A4}', "\\top"),
    ('\u{22A5}', "\\bot"),
    ('\u{22A7}', "\\models"),
    ('\u{22A8}', "\\models"),
    ('\u{22C0}', "\\bigwedge"),
    ('\u{22C1}', "\\bigvee"),
    ('\u{22C2}', "\\bigcap"),
    ('\u{22C3}', "\\bigcup"),
    ('\u{22C4}', "\\diamond"),
    ('\u{22C5}', "\\cdot"),
    ('\u{22C6}', "\\star"),
    ('\u{22C8}', "\\bowtie"),
    ('\u{22EE}', "\\vdots"),
    ('\u{22EF}', "\\cdots"),
    ('\u{22F1}', "\\ddots"),
    ('\u{2308}', "\\lceil"),
    ('\u{2309}', "\\rceil"),
    ('\u{230A}', "\\lfloor"),
    ('\u{230B}', "\\rfloor"),
    ('\u{2322}', "\\frown"),
    ('\u{2323}', "\\smile"),
    ('\u{2329}', "\\langle"),
    ('\u{232A}', "\\rangle"),
    ('\u{23B0}', "\\lmoustache"),
    ('\u{23B1}', "\\rmoustache"),
    ('\u{25B3}', "\\bigtriangleup"),
    ('\u{25B5}', "\\triangle"),
    ('\u{25B7}', "\\triangleright"),
    ('\u{25B9}', "\\triangleright"),
    ('\u{25BD}', "\\bigtriangledown"),
    ('\u{25C1}', "\\triangleleft"),
    ('\u{25C3}', "\\triangleleft"),
    ('\u{25EF}', "\\bigcirc"),
    ('\u{2660}', "\\spadesuit"),
    ('\u{2661}', "\\heartsuit"),
    ('\u{2662}', "\\diamondsuit"),
    ('\u{2663}', "\\clubsuit"),
    ('\u{266D}', "\\flat"),
    ('\u{266E}', "\\natural"),
    ('\u{266F}', "\\sharp"),
    ('\u{27C2}', "\\perp"),
    ('\u{27E8}', "\\langle"),
    ('\u{27E9}', "\\rangle"),
    ('\u{27EE}', "\\lgroup"),
    ('\u{27EF}', "\\rgroup"),
    ('\u{27F5}', "\\longleftarrow"),
    ('\u{27F6}', "\\longrightarrow"),
    ('\u{27F7}', "\\longleftrightarrow"),
    ('\u{27F8}', "\\Longleftarrow"),
    ('\u{27F9}', "\\Longrightarrow"),
    ('\u{27FA}', "\\Longleftrightarrow"),
    ('\u{27FC}', "\\longmapsto"),
    ('\u{29F5}', "\\setminus"),
    ('\u{2A00}', "\\bigodot"),
    ('\u{2A01}', "\\bigoplus"),
    ('\u{2A02}', "\\bigotimes"),
    ('\u{2A04}', "\\biguplus"),
    ('\u{2A06}', "\\bigsqcup"),
    ('\u{2A2F}', "\\times"),
    ('\u{2A3F}', "\\amalg"),
    ('\u{2AAF}', "\\preceq"),
    ('\u{2AB0}', "\\succeq"),
];

/// The marks that are drawn over a base, by each of the characters that is one:
/// the command of one over a letter, and of one over a row.
const OVER: [(&str, &str, &str); 13] = [
    ("^\u{02C6}\u{0302}", "\\hat", "\\widehat"),
    ("~\u{02DC}\u{0303}", "\\tilde", "\\widetilde"),
    (
        "\u{00AF}\u{02C9}\u{0304}\u{0305}\u{203E}",
        "\\bar",
        "\\overline",
    ),
    ("\u{2192}\u{20D7}", "\\vec", "\\overrightarrow"),
    ("\u{2190}\u{20D6}", "\\overleftarrow", "\\overleftarrow"),
    ("\u{02D9}\u{0307}", "\\dot", "\\dot"),
    ("\u{00A8}\u{0308}", "\\ddot", "\\ddot"),
    ("\u{00B4}\u{0301}", "\\acute", "\\acute"),
    ("`\u{0300}", "\\grave", "\\grave"),
    ("\u{02C7}\u{030C}", "\\check", "\\check"),
    ("\u{02D8}\u{0306}", "\\breve", "\\breve"),
    ("\u{02DA}\u{030A}", "\\mathring", "\\mathring"),
    ("\u{23DE}", "\\overbrace", "\\overbrace"),
];

/// The marks that are drawn under a base, with the command of each.
const UNDER: [(&str, &str); 2] = [
    ("_\u{00AF}\u{0331}\u{0332}\u{203E}", "\\underline"),
    ("\u{23DF}", "\\underbrace"),
];

/// Those of the marks' commands that set what they are of displayed.
const DISPLAYS: [&str; 4] = [
    "\\overbrace",
    "\\overleftarrow",
    "\\overrightarrow",
    "\\underbrace",
];

/// The names the format sets limits on where a formula is displayed, of those
/// it sets as one operator.
const WITH_LIMITS: [&str; 10] = [
    "Pr", "det", "gcd", "inf", "lim", "liminf", "limsup", "max", "min", "sup",
];

/// The delimiters that `\left` and `\right` take.
const DELIMITERS: &str = "()[]{}|\u{2016}\u{2308}\u{2309}\u{230A}\u{230B}\u{2329}\u{232A}\
     \u{23B0}\u{23B1}\u{27E8}\u{27E9}\u{27EE}\u{27EF}";

/// The formula `math`, a `math` element.
pub(super) fn write(math: &MathElement) -> String {
    let math = element::reduced(math.clone());
    let displayed = math.is_displayed();
    let row = row(&math.children, Form::Infix, displayed);
    let gap = if row.is_empty() { "" } else { " " };
    if displayed {
        format!("\\[ {row}{gap}\\]")
    } else {
        format!("\\( {row}{gap}\\)")
    }
}

/// What is written so far, and whether it ends with the name of a command.
#[derive(Default)]
struct Written {
    text: String,
    is_named: bool,
}

impl Written {
    /// Writes `next`, after a space where that would go on with the name.
    fn push(&mut self, next: &str) {
        if next.is_empty() {
            return;
        }
        if self.is_named && next.starts_with(|c: char| !c.is_ascii() || c.is_ascii_alphabetic()) {
            self.text.push(' ');
        }
        self.text.push_str(next);
        let name = next.trim_end_matches(|c: char| c.is_ascii_alphabetic());
        self.is_named = name.len() < next.len() && name.ends_with('\\');
    }

    /// Writes the character `c`, by its command where it has one.
    fn put(&mut self, c: char) {
        match character(c) {
            Some(command) => self.push(command),
            None => self.push(c.encode_utf8(&mut [0; 4])),
        }
    }
}

/// How one end of what is written stands to what comes there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum End {
    /// Against it: a bracket, or a sign before its operand.
    Against,
    /// Apart from it: an operator between two operands.
    Apart,
    /// As two operands stand, apart where either is more than characters.
    Own,
}

/// What stands between two operands, and what is one.
const BETWEEN: (End, End) = (End::Apart, End::Apart);
const OPERAND: (End, End) = (End::Own, End::Own);

/// A row as far as it is written.
struct Line {
    out: Written,
    /// How it ends, and whether what ends it is characters alone.
    end: End,
    is_plain: bool,
    /// Whether an operand is still to come: at its start, and after an operator
    /// or a delimiter that opens.
    starts: bool,
}

impl Line {
    fn push(&mut self, text: &str, (start, end): (End, End)) {
        if text.is_empty() {
            return;
        }
        let is_plain = !text.contains(['\\', '{']);
        let is_apart = match (self.end, start) {
            (End::Apart, _) | (_, End::Apart) => true,
            (End::Against, _) | (_, End::Against) => false,
            (End::Own, End::Own) => !(is_plain && self.is_plain),
        };
        // Two numbers side by side are two.
        let digit = |c: char| c.is_ascii_digit();
        let goes_on = self.out.text.ends_with(digit) && text.starts_with(digit);
        if (is_apart || goes_on) && !self.out.text.is_empty() {
            self.out.push(" ");
        }
        self.out.push(text);
        (self.end, self.is_plain, self.starts) = (end, is_plain, end != End::Own);
    }
}

/// The elements side by side in a row, each written and joined to the one before.
/// A row of one is in `form` what that one is.
fn row(row: &[MathElement], form: Form, displayed: bool) -> String {
    // Words are space to the operators beside them (MathML Core 3.2.5.1).
    let solid = |element: &MathElement| element.name != "mtext";
    let first = row.iter().position(solid);
    let last = row.iter().rposition(solid);
    let delimiters = Delimiters::of(row);
    let mut line = Line {
        out: Written::default(),
        end: End::Against,
        is_plain: true,
        starts: true,
    };
    for (at, element) in row.iter().enumerate() {
        delimiters.put_missing(at, &mut line);
        if let Some(place) = delimiters.of[at] {
            let (text, ends) = delimiter(element, place, displayed);
            line.push(&text, ends);
            continue;
        }
        let form = if first == last {
            form
        } else if first == Some(at) || line.starts {
            Form::Prefix
        } else if last == Some(at) {
            Form::Postfix
        } else {
            Form::Infix
        };
        let on = core(element);
        let ends = match on.map(|on| ends(&on.text, form)) {
            // With what hangs on it, a sign before its operand is one itself.
            Some((start, End::Against)) if element.name != "mo" => (start, End::Own),
            Some(ends) => ends,
            None => OPERAND,
        };
        line.push(&part(element, form, displayed), ends);
        // What a large operator is of comes after it.
        line.starts |= element.name == "mtext" || on.is_some_and(is_large);
    }
    delimiters.put_missing(row.len(), &mut line);
    line.out.text
}

/// The operator an element of a row is, or is made on.
fn core(element: &MathElement) -> Option<&MathElement> {
    let mut on = element;
    while element::is_scripted(&on.name) {
        on = on.children.first()?;
    }
    (on.name == "mo").then_some(on)
}

/// How the operator `text` stands beside its neighbours in `form`, or in the one
/// the dictionary has for it.
fn ends(text: &str, form: Form) -> (End, End) {
    if matches!(text, "." | "?") {
        return (End::Against, End::Apart);
    }
    if is_function(text) {
        return OPERAND;
    }
    let forms = [form, Form::Infix, Form::Postfix, Form::Prefix].into_iter();
    let mut known = forms.filter_map(|form| Some((form, entry(text, form)?)));
    let Some((form, entry)) = known.next() else {
        return BETWEEN;
    };
    match form {
        _ if entry.separator => (End::Against, End::Apart),
        Form::Infix if entry.lspace + entry.rspace > 0 => BETWEEN,
        Form::Infix => (End::Against, End::Against),
        Form::Prefix if entry.largeop => OPERAND,
        Form::Prefix => (End::Own, End::Against),
        Form::Postfix => (End::Against, End::Own),
    }
}

/// What a delimiter of a row is there, and whether it is as tall as what it stands
/// about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    Opens {
        grows: bool,
    },
    Closes {
        grows: bool,
    },
    /// A bar between two parts of a row.
    Divides {
        grows: bool,
    },
}

/// The delimiters of a row.
struct Delimiters {
    /// What each of its elements is as one.
    of: Vec<Option<Place>>,
    /// How many that open and that close are missing before each of its elements
    /// and after the last: every `\left` has its `\right`.
    missing: Vec<(usize, usize)>,
    /// Whether the first and the last of its elements enclose all between them.
    is_whole: bool,
}

impl Delimiters {
    fn of(row: &[MathElement]) -> Delimiters {
        // How many of those before each are taller than a line.
        let mut tall = vec![0_usize];
        for element in row {
            tall.push(tall.last().copied().unwrap_or(0) + usize::from(is_tall(element)));
        }
        let stretches = |at: usize, form: Form| {
            bracket(&row[at]).is_some_and(|(on, _)| {
                let mut chars = on.text.chars();
                let known = chars.next().is_some_and(|c| DELIMITERS.contains(c));
                let stated = boolean(on.attribute("stretchy"));
                known
                    && chars.next().is_none()
                    && stated.unwrap_or(lookup(&on.text, form, false).stretchy)
            })
        };
        let mut found = Delimiters {
            of: vec![None; row.len()],
            missing: vec![(0, 0); row.len() + 1],
            is_whole: false,
        };
        // Those that nothing has closed yet, the places among them of those that
        // are no bars, and where the last thing taller than a line starts.
        let mut open: Vec<usize> = Vec::new();
        let mut brackets: Vec<usize> = Vec::new();
        let mut last_tall: Option<usize> = None;
        // Those that nothing closes, with where what each is in ends, and whether
        // that is between two that grow.
        let mut alone: Vec<(usize, usize, bool)> = Vec::new();
        for (at, element) in row.iter().enumerate() {
            let Some((on, kind)) = bracket(element) else {
                if tall[at + 1] > tall[at] {
                    last_tall = Some(at);
                }
                continue;
            };
            let partner = match kind {
                Kind::Close => brackets.pop(),
                Kind::Either => open.len().checked_sub(1).filter(|last| {
                    let start = open[*last];
                    let is_same = |(other, _): (&MathElement, Kind)| other.text == on.text;
                    at > start + 1 && bracket(&row[start]).is_some_and(is_same)
                }),
                _ => None,
            };
            if let Some(partner) = partner {
                let start = open[partner];
                let holds_tall = tall[at] > tall[start + 1];
                let grows =
                    holds_tall && stretches(start, Form::Prefix) && stretches(at, Form::Postfix);
                alone.extend(open.drain(partner..).skip(1).map(|one| (one, at, grows)));
                found.of[start] = Some(Place::Opens { grows });
                found.of[at] = Some(Place::Closes { grows });
                found.is_whole |= start == 0 && at + 1 == row.len();
                if holds_tall {
                    last_tall = Some(start);
                }
            } else if kind == Kind::Open
                || (kind == Kind::Either && element.name == "mo" && at + 1 < row.len())
            {
                if kind == Kind::Open {
                    brackets.push(open.len());
                }
                open.push(at);
            } else {
                // It closes what nothing opens: the last that is tall before it.
                let inside = open.last().map_or(0, |open| open + 1);
                let from = last_tall.filter(|from| *from >= inside);
                let from = from.filter(|_| stretches(at, Form::Postfix));
                if let Some(from) = from {
                    found.missing[from].0 += 1;
                }
                let grows = from.is_some();
                found.of[at] = Some(Place::Closes { grows });
            }
        }
        alone.extend(open.into_iter().map(|one| (one, row.len(), false)));
        for (at, end, inside) in alone {
            let is_bar = bracket(&row[at]).is_some_and(|(_, kind)| kind == Kind::Either);
            found.of[at] = Some(if is_bar && at > 0 {
                let grows = inside && stretches(at, Form::Infix);
                Place::Divides { grows }
            } else {
                // The rows after a brace are what it is there for.
                let is_table = |element: &MathElement| element.name == "mtable";
                let end = if row.get(at + 1).is_some_and(is_table) {
                    at + 2
                } else {
                    end
                };
                let grows = tall[end] > tall[at + 1] && stretches(at, Form::Prefix);
                found.missing[end].1 += usize::from(grows);
                Place::Opens { grows }
            });
        }
        found
    }

    /// Writes what is missing before the element at `at`.
    fn put_missing(&self, at: usize, line: &mut Line) {
        let (opens, closes) = self.missing[at];
        for _ in 0..closes {
            line.push("\\right.", (End::Apart, End::Own));
        }
        for _ in 0..opens {
            line.push("\\left.", (End::Own, End::Apart));
        }
    }
}

/// The delimiter an element of a row is, or has its scripts on, and which side of
/// what it encloses it is for.
fn bracket(element: &MathElement) -> Option<(&MathElement, Kind)> {
    let on = match element.name.as_str() {
        "msub" | "msup" | "msubsup" => element.children.first()?,
        _ => element,
    };
    let kind = operator(&on.text).filter(|_| on.name == "mo")?;
    matches!(kind, Kind::Open | Kind::Close | Kind::Either).then_some((on, kind))
}

/// A delimiter with what hangs on it, and how it stands in its row.
fn delimiter(element: &MathElement, place: Place, displayed: bool) -> (String, (End, End)) {
    let on = bracket(element).map_or(element, |(on, _)| on);
    let text = sign(&on.text);
    // A command has a space on the side of what it encloses.
    let inner = if text.ends_with(|c: char| c.is_ascii_alphabetic()) {
        End::Apart
    } else {
        End::Against
    };
    let (text, ends) = match place {
        Place::Opens { grows: true } => (format!("\\left{text}"), (End::Own, End::Apart)),
        Place::Closes { grows: true } => (format!("\\right{text}"), (End::Apart, End::Own)),
        Place::Divides { grows: true } => (format!("\\middle{text}"), BETWEEN),
        Place::Opens { .. } => (text, (End::Against, inner)),
        Place::Closes { .. } => (text, (inner, End::Own)),
        Place::Divides { .. } => {
            let between = match on.text.as_str() {
                "|" => "\\mid".to_owned(),
                "\u{2016}" => "\\parallel".to_owned(),
                _ => text,
            };
            (between, BETWEEN)
        }
    };
    if element.name == "mo" {
        (text, ends)
    } else {
        (scripted(element, &text, displayed), ends)
    }
}

/// Whether what an element holds is drawn taller than a line: more than tokens,
/// their scripts and the marks over them and under them.
fn is_tall(element: &MathElement) -> bool {
    let on = || element.children.first().is_some_and(is_tall);
    match element.name.as_str() {
        "msub" | "msup" | "msubsup" | "mmultiscripts" => on(),
        "munder" | "mover" if is_marked(element) => on(),
        "mrow" => element.children.iter().any(is_tall),
        name => !element::is_token(name),
    }
}

/// One element, in `form` where it is an operator, where the formula is
/// `displayed` or not.
fn part(element: &MathElement, form: Form, displayed: bool) -> String {
    let children = &element.children[..];
    match (element.name.as_str(), children) {
        ("mi", _) => identifier(element),
        ("mn", _) => number(&element.text),
        ("mo", _) => sign(&element.text),
        ("mtext", _) => words(&element.text),
        ("ms", _) => words(&format!("\"{}\"", element.text)),
        ("mfrac", [above, below]) => fraction(element, above, below),
        ("msqrt", _) => grouped("\\sqrt", &row(children, Form::Infix, displayed)),
        ("mroot", [under, index]) => root(under, index, displayed),
        ("msub" | "msup" | "msubsup", [on, ..]) => {
            scripted(element, &base(on, form, displayed), displayed)
        }
        ("munder" | "mover" | "munderover", [on, ..]) => stacked(element, on, form, displayed),
        ("mmultiscripts", [on, scripts @ ..]) => {
            surrounded(on, scripts, &base(on, form, displayed), displayed)
        }
        ("mtable", rows) => table(element, rows),
        ("none" | "mprescripts", _) => String::new(),
        _ => row(children, form, displayed),
    }
}

/// `command` of `argument`.
fn grouped(command: &str, argument: &str) -> String {
    format!("{command}{{{argument}}}")
}

/// `element` where it is the argument of a command, or a script.
fn argument(element: &MathElement, displayed: bool) -> String {
    part(element, Form::Infix, displayed)
}

fn fraction(element: &MathElement, above: &MathElement, below: &MathElement) -> String {
    let [above, below] = [above, below].map(|part| argument(part, false));
    // The canonical form keeps it where it is nothing.
    if element.attribute("linethickness").is_some() {
        format!("{{{above} \\atop {below}}}")
    } else {
        format!("\\frac{{{above}}}{{{below}}}")
    }
}

fn root(under: &MathElement, index: &MathElement, displayed: bool) -> String {
    let index = argument(index, false);
    let under = argument(under, displayed);
    // What stands in brackets ends at the first that closes.
    if index.contains(']') {
        format!("\\sqrt[{{{index}}}]{{{under}}}")
    } else {
        format!("\\sqrt[{index}]{{{under}}}")
    }
}

/// `on` as what scripts hang on: in a group, but for a token, what stands under a
/// mark, and what two delimiters enclose.
fn base(on: &MathElement, form: Form, displayed: bool) -> String {
    let text = part(on, form, displayed);
    let is_one = match on.name.as_str() {
        "munder" | "mover" => is_marked(on),
        "mrow" => Delimiters::of(&on.children).is_whole,
        name => element::is_token(name),
    };
    if is_one && !text.is_empty() {
        text
    } else {
        grouped("", &text)
    }
}

/// The subscript `sub` and the superscript `sup`, each where there is one.
fn hanging(sub: Option<&MathElement>, sup: Option<&MathElement>) -> String {
    let mut out = String::new();
    for (sign, script) in [("_", sub), ("^", sup)] {
        let script = script.map(|script| argument(script, false));
        if let Some(script) = script.filter(|script| !script.is_empty()) {
            out += &grouped(sign, &script);
        }
    }
    out
}

/// The children after the first of a scripted element: what is under its base or
/// lowered beside it, and what is over it or raised.
fn low_and_high(element: &MathElement) -> (Option<&MathElement>, Option<&MathElement>) {
    let mut scripts = element.children.iter().skip(1);
    let low = if matches!(element.name.as_str(), "msup" | "mover") {
        None
    } else {
        scripts.next()
    };
    (low, scripts.next())
}

/// The base of the element `element`, written as `base`, with its scripts beside
/// it.
fn scripted(element: &MathElement, base: &str, displayed: bool) -> String {
    let (sub, sup) = low_and_high(element);
    let beside = beside(element.children.first(), displayed);
    format!("{base}{beside}{}", hanging(sub, sup))
}

/// What tells an operator that would have what hangs on it over it and under it
/// to have it beside.
fn beside(on: Option<&MathElement>, displayed: bool) -> &'static str {
    let takes_limits = on.is_some_and(|on| {
        WITH_LIMITS.contains(&on.text.as_str()) && is_name(on)
            || is_large(on) && lookup(&on.text, Form::Prefix, false).movablelimits
    });
    if displayed && takes_limits {
        "\\nolimits"
    } else {
        ""
    }
}

/// Whether `on` is a name the format sets as one operator.
fn is_name(on: &MathElement) -> bool {
    matches!(on.name.as_str(), "mi" | "mo") && is_function(&on.text)
}

/// Whether `on` is a large operator the format has a command for.
fn is_large(on: &MathElement) -> bool {
    let mut chars = on.text.chars();
    let command = chars.next().and_then(character);
    on.name == "mo"
        && command.is_some()
        && chars.next().is_none()
        && lookup(&on.text, Form::Prefix, false).largeop
}

/// `on`, written as `base`, with the scripts `scripts`, two by two, on both its
/// sides.
fn surrounded(on: &MathElement, scripts: &[MathElement], base: &str, displayed: bool) -> String {
    let mut sides = scripts.splitn(2, |script| script.name == "mprescripts");
    let mut pairs = || -> Vec<String> {
        let pairs = sides.next().unwrap_or_default().chunks(2);
        let pairs = pairs.map(|pair| hanging(pair.first(), pair.get(1)));
        pairs.filter(|pair| !pair.is_empty()).collect()
    };
    let (after, before) = (pairs(), pairs());
    let mut out = Written::default();
    for pair in before {
        out.push("{}");
        out.push(&pair);
    }
    out.push(base);
    for (at, pair) in after.iter().enumerate() {
        out.push(if at > 0 {
            "{}"
        } else {
            beside(Some(on), displayed)
        });
        out.push(pair);
    }
    out.text
}

/// The command of the mark `limit` where that is one, `over` a letter or a row or
/// under it.
fn mark(limit: &MathElement, over: bool, letter: bool) -> Option<&'static str> {
    let mut chars = limit.text.chars();
    let (Some(only), None) = (chars.next(), chars.next()) else {
        return None;
    };
    if limit.name != "mo" {
        return None;
    }
    if over {
        let known = OVER.iter().find(|(marks, ..)| marks.contains(only));
        known.map(|(_, short, long)| if letter { *short } else { *long })
    } else {
        let known = UNDER.iter().find(|(marks, _)| marks.contains(only));
        known.map(|(_, command)| *command)
    }
}

/// Whether `mark` is a brace, which is an operator with limits: its label.
fn is_brace(mark: &MathElement) -> bool {
    matches!(mark.text.as_str(), "\u{23DE}" | "\u{23DF}")
}

/// Whether `element`, an `munder` or an `mover`, is its base under or over a mark
/// that is no brace.
fn is_marked(element: &MathElement) -> bool {
    element
        .children
        .last()
        .is_some_and(|last| !is_brace(last) && mark(last, element.name == "mover", true).is_some())
}

/// `element`, what stands over `on` and under it: marks, and limits.
fn stacked(element: &MathElement, on: &MathElement, form: Form, displayed: bool) -> String {
    let (under, over) = low_and_high(element);
    let letter = element::is_token(&on.name) && on.text.chars().count() == 1;
    let marks = [
        over.and_then(|limit| mark(limit, true, letter)),
        under.and_then(|limit| mark(limit, false, letter)),
    ];
    let is_bare = marks == [None, None];
    let displays = |command: &&str| DISPLAYS.contains(command);
    let displayed = displayed || marks.iter().flatten().any(displays);
    let mut text = part(on, form, displayed);
    for command in marks.into_iter().flatten() {
        text = grouped(command, &text);
    }
    let over = over.filter(|_| marks[0].is_none());
    let under = under.filter(|_| marks[1].is_none());
    let limits = hanging(under, over);
    // An operator between two operands is one still.
    let is_between = on.name == "mo" && ends(&on.text, Form::Infix) == BETWEEN;
    if limits.is_empty() {
        return if is_between && !is_bare {
            grouped("\\mathrel", &text)
        } else {
            text
        };
    }
    // A brace has its label as a limit, whichever element that is in.
    let is_braced = |on: &MathElement| {
        matches!(on.name.as_str(), "munder" | "mover") && on.children.last().is_some_and(is_brace)
    };
    if element.children.iter().skip(1).any(is_brace) || (is_bare && is_braced(on)) {
        return text + &limits;
    }
    if is_bare && (is_name(on) || is_large(on)) {
        return format!("{text}\\limits{limits}");
    }
    match (under, over) {
        (None, Some(over)) if is_between => {
            format!("\\stackrel{{{}}}{{{text}}}", argument(over, false))
        }
        _ if is_between => format!("\\mathrel{{\\mathop{{{text}}}\\limits{limits}}}"),
        _ => format!("\\mathop{{{text}}}\\limits{limits}"),
    }
}

/// The rows of a table, its columns set as it says.
fn table(table: &MathElement, rows: &[MathElement]) -> String {
    let stated = table.attribute("columnalign").unwrap_or_default();
    let mut stated = stated.split_whitespace().map(|align| match align {
        "left" => 'l',
        "right" => 'r',
        _ => 'c',
    });
    let columns = rows.iter().map(|row| row.children.len()).max();
    // The last that is stated goes for the columns after it.
    let mut align = 'c';
    let mut out = String::from("\\begin{array}{");
    for _ in 0..columns.unwrap_or(0) {
        align = stated.next().unwrap_or(align);
        out.push(align);
    }
    out.push('}');
    for (index, row) in rows.iter().enumerate() {
        out += if index > 0 { " \\\\" } else { "" };
        for (at, cell) in row.children.iter().enumerate() {
            out += if at > 0 { " &" } else { "" };
            let cell = self::row(&cell.children, Form::Infix, false);
            if cell.is_empty() {
                continue;
            }
            // What the end of a line would take for its own.
            if index > 0 && at == 0 && cell.starts_with(['[', '*']) {
                out += " {}";
            } else {
                out.push(' ');
            }
            out += &cell;
        }
    }
    out + " \\end{array}"
}

/// How the character `c` is written in mathematics, where that is not as itself.
fn character(c: char) -> Option<&'static str> {
    let at = COMMANDS
        .binary_search_by_key(&c, |(known, _)| *known)
        .ok()?;
    Some(COMMANDS[at].1)
}

/// An operator's characters.
fn sign(text: &str) -> String {
    // The relation, which an identifier is not.
    if text == "\u{22A5}" {
        return "\\perp".to_owned();
    }
    if text.chars().all(char::is_alphabetic) {
        return name(text);
    }
    let mut out = Written::default();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        // A long solidus over a sign is drawn before it.
        if chars.next_if_eq(&'\u{0338}').is_some() {
            out.push("\\not");
        }
        out.put(c);
    }
    out.text
}

fn identifier(element: &MathElement) -> String {
    let text = element.text.as_str();
    let mut chars = text.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    // The marks that go over a letter in its text.
    let combines = |c: char| matches!(c, '\u{0300}'..='\u{036F}' | '\u{20D0}'..='\u{20FF}');
    let over = |c: char| {
        OVER.iter()
            .find(|(marks, ..)| combines(c) && marks.contains(c))
    };
    let Some(marks) = chars
        .map(|c| over(c).map(|(_, command, _)| *command))
        .collect::<Option<Vec<&str>>>()
    else {
        return name(text);
    };
    let letter = match character(first) {
        Some(command) => command.to_owned(),
        None => {
            let upright = element.attribute("mathvariant").is_some();
            let letter = first.encode_utf8(&mut [0; 4]).to_owned();
            spelled(&letter, if upright { "\\mathrm" } else { "" })
        }
    };
    marks
        .into_iter()
        .fold(letter, |under, mark| grouped(mark, &under))
}

/// A name, which is set upright: that of an operator the format has, or its
/// letters.
fn name(text: &str) -> String {
    if is_function(text) {
        format!("\\{text}")
    } else if text.contains([' ', '-']) {
        words(text)
    } else {
        spelled(text, "\\mathrm")
    }
}

fn number(text: &str) -> String {
    if text.chars().any(char::is_alphabetic) {
        spelled(text, "\\mathrm")
    } else {
        spelled(text, "")
    }
}

/// `text`, each of its characters in the alphabet that it is a letter or a digit
/// of, or in `plain` where it is of none.
fn spelled(text: &str, plain: &'static str) -> String {
    let mut out = Written::default();
    let mut last = "";
    for c in text.chars() {
        let (alphabet, c) = alphabet(c).unwrap_or((plain, c));
        if alphabet != last {
            out.push(if last.is_empty() { "" } else { "}" });
            if !alphabet.is_empty() {
                out.push(alphabet);
                out.push("{");
            }
            last = alphabet;
        }
        match c {
            // A comma in a number has no space after it, and a space is one.
            ',' => out.push("{,}"),
            ' ' => out.push("\\ "),
            c => out.put(c),
        }
    }
    out.push(if last.is_empty() { "" } else { "}" });
    out.text
}

/// The alphabet of the format's that `c` is a character of, and which one.
fn alphabet(c: char) -> Option<(&'static str, char)> {
    let (plain, variant) = letters::plain(c)?;
    let command = match variant {
        Variant::Bold => "\\mathbf",
        Variant::Italic => "\\mathit",
        Variant::SansSerif => "\\mathsf",
        Variant::Monospace => "\\mathtt",
        Variant::Script if plain.is_ascii_uppercase() => "\\mathcal",
        _ => return None,
    };
    let has_it = plain.is_ascii_alphanumeric() || ('\u{0393}'..='\u{03A9}').contains(&plain);
    has_it.then_some((command, plain))
}

/// Words, upright.
fn words(text: &str) -> String {
    let mut out = String::from("\\textrm{");
    for c in text.chars() {
        match c {
            '\\' => out += "\\textbackslash{}",
            '<' => out += "\\textless{}",
            '>' => out += "\\textgreater{}",
            '|' => out += "\\textbar{}",
            '^' => out += "\\^{}",
            '~' => out += "\\~{}",
            '{' | '}' | '$' | '&' | '#' | '_' | '%' => out.extend(['\\', c]),
            '\'' | '\u{0131}' | '\u{0237}' => out.push(c),
            c => match character(c) {
                Some(command) => out += &grouped("\\ensuremath", command),
                None => out.push(c),
            },
        }
    }
    out.push('}');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::MAX_MATH_DEPTH;

    /// What `inside` is written as, displayed.
    #[track_caller]
    fn displayed(inside: &str) -> String {
        let markup = format!("<math display=\"block\">{inside}</math>");
        let written = write(&element::parse(&markup).expect("well formed"));
        let formula = written.strip_prefix("\\[ ").expect("displayed");
        formula.strip_suffix(" \\]").expect("closed").to_owned()
    }

    /// The same where it stands in a line.
    #[track_caller]
    fn inline(inside: &str) -> String {
        let markup = format!("<math>{inside}</math>");
        let written = write(&element::parse(&markup).expect("well formed"));
        let formula = written.strip_prefix("\\( ").expect("inline");
        formula.strip_suffix(" \\)").expect("closed").to_owned()
    }

    const HALF: &str = "<mfrac><mi>a</mi><mn>2</mn></mfrac>";
    const ROWS: &str = "<mtable><mtr><mtd><mi>a</mi></mtd></mtr>\
         <mtr><mtd><mi>b</mi></mtd></mtr></mtable>";

    #[test]
    fn the_commands_are_in_order() {
        assert!(COMMANDS.windows(2).all(|pair| pair[0].0 < pair[1].0));
        let commands = COMMANDS.iter().map(|(_, command)| *command);
        let marks = OVER.iter().flat_map(|(_, short, long)| [*short, *long]);
        let under = UNDER.iter().map(|(_, command)| *command);
        for command in commands.chain(marks).chain(under) {
            assert!(!command.is_empty() && command.is_ascii(), "{command}");
        }
    }

    #[test]
    fn nothing_is_written_of_nothing() {
        let empty = element::parse("<math><mrow></mrow><mspace/></math>").expect("well formed");
        assert_eq!(write(&empty), "\\( \\)");
        let empty = element::parse("<math display=\"block\"/>").expect("well formed");
        assert_eq!(write(&empty), "\\[ \\]");
    }

    /// Those round what is taller than a line are as tall as it is, unless they
    /// say they are not, and each of those has another: `\left` its `\right`.
    #[test]
    fn delimiters_are_as_tall_as_what_they_stand_about() {
        let close = "<mo>)</mo>";
        for (inside, latex) in [
            (
                format!("<mo>(</mo>{HALF}{close}"),
                "\\left( \\frac{a}{2} \\right)",
            ),
            ("<mo>(</mo><mi>a</mi><mo>)</mo>".to_owned(), "(a)"),
            (
                format!(
                    "<mo stretchy=\"false\">(</mo>{HALF}<mo stretchy=\"false\">)</mo><mi>b</mi>"
                ),
                "(\\frac{a}{2})b",
            ),
            (
                format!("<mo>(</mo>{HALF}<mo stretchy=\"false\">)</mo>"),
                "(\\frac{a}{2})",
            ),
            (
                format!("<mo>⟨</mo>{HALF}<mo>⟩</mo><mo>⟨</mo><mi>a</mi><mo>⟩</mo>"),
                "\\left\\langle \\frac{a}{2} \\right\\rangle\\langle a \\rangle",
            ),
            (
                format!("<mo>(</mo><mo>|</mo>{HALF}<mo>|</mo>{close}"),
                "\\left( \\left| \\frac{a}{2} \\right| \\right)",
            ),
            // One that no `\left` takes is natural, and its partner with it.
            (format!("<mo>⟦</mo>{HALF}<mo>⟧</mo>"), "⟦\\frac{a}{2}⟧"),
            // Two of one character are no pair with nothing between them.
            (
                "<mo>|</mo><mo>|</mo><mi>x</mi><mo>|</mo><mo>|</mo>".to_owned(),
                "||x||",
            ),
            (
                "<mo>[</mo><mn>0</mn><mo>,</mo><mn>1</mn><mo>)</mo>".to_owned(),
                "[0, 1)",
            ),
        ] {
            assert_eq!(displayed(&inside), latex);
            assert_eq!(inline(&inside), latex);
        }
    }

    /// One with no partner is of the rows beside it, of what is tall before it,
    /// or of all to the end of what it is in.
    #[test]
    fn a_delimiter_alone_has_an_empty_partner() {
        let (x, sub) = ("<mi>x</mi>", "<msub><mo>|</mo><mi>t</mi></msub>");
        for (inside, latex) in [
            (
                format!("{x}<mo>=</mo><mo>{{</mo>{ROWS}<mo>,</mo><mi>n</mi><mo>≥</mo><mn>1</mn>"),
                "x = \\left\\{ \\begin{array}{c} a \\\\ b \\end{array} \\right., n \\geq 1",
            ),
            (
                format!("{ROWS}<mo>}}</mo><mo>=</mo>{x}"),
                "\\left. \\begin{array}{c} a \\\\ b \\end{array} \\right\\} = x",
            ),
            (
                format!("<mo>(</mo>{HALF}<mo>+</mo>{x}"),
                "\\left( \\frac{a}{2} + x \\right.",
            ),
            (
                format!("<mo>[</mo><mo>(</mo>{HALF}<mo>+</mo>{x}<mo>]</mo>{x}"),
                "\\left[ \\left( \\frac{a}{2} + x \\right] x \\right.",
            ),
            (
                format!("{x}<mo>=</mo>{HALF}{sub}<mo>+</mo>{x}"),
                "x = \\left. \\frac{a}{2} \\right|_{t} + x",
            ),
            (format!("{x}{sub}"), "x|_{t}"),
            // What is tall before the delimiter that it is after is not its own.
            (
                format!("{HALF}<mo>(</mo>{x}{sub}<mo>)</mo>"),
                "\\frac{a}{2}(x|_{t})",
            ),
            (
                format!("<mo>(</mo>{x}<mo>+</mo>{HALF}{sub}<mo>)</mo>"),
                "\\left( x + \\left. \\frac{a}{2} \\right|_{t} \\right)",
            ),
        ] {
            assert_eq!(displayed(&inside), latex);
        }
    }

    #[test]
    fn a_bar_between_two_parts_is_between_them() {
        for (inside, latex) in [
            (
                "<mo>(</mo><mi>a</mi><mo>|</mo><mi>b</mi><mo>)</mo>",
                "(a \\mid b)",
            ),
            ("<mi>a</mi><mo>‖</mo><mi>b</mi>", "a \\parallel b"),
            (
                "<mo>(</mo><mfrac><mi>a</mi><mi>b</mi></mfrac><mo>|</mo><mi>c</mi><mo>)</mo>",
                "\\left( \\frac{a}{b} \\mid c \\right)",
            ),
            (
                "<mo>(</mo><mfrac><mi>a</mi><mi>b</mi></mfrac><mo stretchy=\"true\">|</mo>\
                 <mi>c</mi><mo>)</mo>",
                "\\left( \\frac{a}{b} \\middle| c \\right)",
            ),
        ] {
            assert_eq!(displayed(inside), latex);
        }
    }

    /// Beside its operator what is a script, and over it and under it what is a
    /// limit, whichever of them the format would do by itself.
    #[test]
    fn what_hangs_on_an_operator_is_where_it_is_drawn() {
        let on = |name: &str, on: &str| format!("<{name}>{on}<mi>i</mi></{name}>");
        for (inside, latex, in_a_line) in [
            (on("msub", "<mo>∑</mo>"), "\\sum\\nolimits_{i}", "\\sum_{i}"),
            (on("munder", "<mo>∑</mo>"), "\\sum\\limits_{i}", "\\sum_{i}"),
            (
                on("msub", "<mi>max</mi>"),
                "\\max\\nolimits_{i}",
                "\\max_{i}",
            ),
            (
                on("munder", "<mi>max</mi>"),
                "\\max\\limits_{i}",
                "\\max\\limits_{i}",
            ),
            (on("msub", "<mi>log</mi>"), "\\log_{i}", "\\log_{i}"),
            (on("msup", "<mo>∫</mo>"), "\\int^{i}", "\\int^{i}"),
            (
                on("mover", "<mo>∫</mo>"),
                "\\int\\limits^{i}",
                "\\int\\limits^{i}",
            ),
            (
                on("munder", "<mo movablelimits=\"false\">∏</mo>"),
                "\\prod\\limits_{i}",
                "\\prod\\limits_{i}",
            ),
            // What the format has no operator of its own for.
            (
                on("munder", "<mo>⨅</mo>"),
                "\\mathop{⨅}\\limits_{i}",
                "⨅_{i}",
            ),
            (
                on("munder", "<mi>argmax</mi>"),
                "\\mathop{\\mathrm{argmax}}\\limits_{i}",
                "\\mathop{\\mathrm{argmax}}\\limits_{i}",
            ),
            (
                on("munder", "<mtext>lim</mtext>"),
                "\\mathop{\\textrm{lim}}\\limits_{i}",
                "\\mathop{\\textrm{lim}}\\limits_{i}",
            ),
            (
                "<mmultiscripts><mo>∑</mo><mi>i</mi><none/><mprescripts/><none/><mi>j</mi>\
                 </mmultiscripts>"
                    .to_owned(),
                "{}^{j}\\sum\\nolimits_{i}",
                "{}^{j}\\sum_{i}",
            ),
        ] {
            assert_eq!(displayed(&inside), latex);
            assert_eq!(inline(&inside), in_a_line);
        }
        // What is over a relation, or under it, is a part of one.
        for (inside, latex) in [
            (
                "<mover><mo>=</mo><mi>f</mi></mover>",
                "a \\stackrel{f}{=} b",
            ),
            (
                "<munder><mo>→</mo><mi>f</mi></munder>",
                "a \\mathrel{\\mathop{\\rightarrow}\\limits_{f}} b",
            ),
            (
                "<mover><mo>=</mo><mo>^</mo></mover>",
                "a \\mathrel{\\hat{=}} b",
            ),
        ] {
            assert_eq!(displayed(&format!("<mi>a</mi>{inside}<mi>b</mi>")), latex);
        }
    }

    #[test]
    fn marks_are_the_commands_of_what_they_are_over() {
        let row = "<mrow><mi>a</mi><mo>+</mo><mi>b</mi></mrow>";
        for (inside, latex) in [
            (
                "<mover><mi>a</mi><mo>~</mo></mover>".to_owned(),
                "\\tilde{a}",
            ),
            (
                format!("<mover>{row}<mo>~</mo></mover>"),
                "\\widetilde{a + b}",
            ),
            (
                format!("<mover>{row}<mo>¯</mo></mover>"),
                "\\overline{a + b}",
            ),
            (
                "<munder><mi>a</mi><mo>_</mo></munder>".to_owned(),
                "\\underline{a}",
            ),
            (
                "<msup><mover><mi>a</mi><mo>→</mo></mover><mn>2</mn></msup>".to_owned(),
                "\\vec{a}^{2}",
            ),
            (
                "<munderover><mi>a</mi><mo>_</mo><mo>˙</mo></munderover>".to_owned(),
                "\\underline{\\dot{a}}",
            ),
            // A brace has what is written at it, on either side.
            (
                format!("<mover><mover>{row}<mo>⏞</mo></mover><mi>n</mi></mover>"),
                "\\overbrace{a + b}^{n}",
            ),
            (
                format!("<munderover>{row}<mi>n</mi><mo>⏞</mo></munderover>"),
                "\\overbrace{a + b}_{n}",
            ),
            (
                format!("<msup><munder>{row}<mo>⏟</mo></munder><mi>n</mi></msup>"),
                "{\\underbrace{a + b}}^{n}",
            ),
            // What one is over is displayed whatever the formula is.
            (
                "<mover><mrow><msub><mo>∑</mo><mi>i</mi></msub><mi>x</mi></mrow><mo>⏞</mo></mover>"
                    .to_owned(),
                "\\overbrace{\\sum\\nolimits_{i} x}",
            ),
        ] {
            assert_eq!(inline(&inside), latex);
        }
    }

    /// Every character of a token by its command, in the alphabet it is of, or
    /// as itself, and nothing in it that the format would take for its own.
    #[test]
    fn a_token_is_its_characters() {
        for (inside, latex) in [
            ("<mn>1,234.5</mn>", "1{,}234.5"),
            ("<mn>1 000</mn>", "1\\ 000"),
            ("<mn>12</mn><mn>34</mn>", "12 34"),
            ("<mn>0x1F</mn>", "\\mathrm{0x1F}"),
            ("<mn>𝟏𝟐</mn>", "\\mathbf{12}"),
            ("<mi>x</mi><mi>y</mi>", "xy"),
            ("<mi mathvariant=\"normal\">x</mi>", "\\mathrm{x}"),
            ("<mi>arg</mi><mi>f</mi>", "\\arg f"),
            ("<mi>arg max</mi>", "\\textrm{arg max}"),
            ("<mi>x-ray</mi>", "\\textrm{x-ray}"),
            ("<mi>kin</mi>", "\\mathrm{kin}"),
            ("<mi mathvariant=\"bold\">AB</mi>", "\\mathbf{AB}"),
            ("<mi mathvariant=\"bold\">Γ</mi>", "\\mathbf{\\Gamma}"),
            ("<mi mathvariant=\"bold\">α</mi>", "𝛂"),
            ("<mi>𝐀b𝖢</mi>", "\\mathbf{A}\\mathrm{b}\\mathsf{C}"),
            ("<mi>𝒜</mi><mi>𝒶</mi>", "\\mathcal{A} 𝒶"),
            ("<mi>𝚊</mi>", "\\mathtt{a}"),
            ("<mi>α</mi><mi>ℝ</mi>", "\\alpha ℝ"),
            ("<mi>x\u{0304}</mi>", "\\bar{x}"),
            ("<mi>α\u{0302}\u{0307}</mi>", "\\dot{\\hat{\\alpha}}"),
            ("<mi>a</mi><mo>⊥</mo><mi>⊥</mi>", "a \\perp \\bot"),
            ("<mi>a</mi><mo>=\u{0338}</mo><mi>b</mi>", "a \\not= b"),
            ("<mi>a</mi><mo>∈\u{0338}</mo><mi>B</mi>", "a \\not\\in B"),
            ("<mi>a</mi><mo>:=</mo><mi>b</mi>", "a := b"),
            ("<mi>a</mi><mo>mod</mo><mi>b</mi>", "a \\mathrm{mod} b"),
            ("<mn>90</mn><mi>°</mi>", "90 {}^{\\circ}"),
            ("<mi>#</mi><mi>%</mi>", "\\# \\%"),
            (
                "<mtext>a_b &amp; {c} ~ ^ \\ $1 #2 3% &lt;|&gt; it's é α</mtext>",
                "\\textrm{a\\_b \\& \\{c\\} \\~{} \\^{} \\textbackslash{} \\$1 \\#2 3\\% \
                 \\textless{}\\textbar{}\\textgreater{} it's é \\ensuremath{\\alpha}}",
            ),
            ("<ms>a</ms>", "\\textrm{\"a\"}"),
        ] {
            assert_eq!(inline(inside), latex);
        }
    }

    /// An operator has its spaces by the form it is in, and a sign before its
    /// operand none.
    #[test]
    fn an_operator_stands_as_its_form_has_it() {
        for (inside, latex) in [
            ("<mo>-</mo><mi>x</mi><mo>-</mo><mi>y</mi>", "-x - y"),
            ("<mi>x</mi><mo>=</mo><mo>-</mo><mi>y</mi>", "x = -y"),
            (
                "<mi>f</mi><mo>(</mo><mo>-</mo><mi>y</mi><mo>)</mo>",
                "f(-y)",
            ),
            ("<mo>∑</mo><mo>-</mo><mi>y</mi>", "\\sum -y"),
            ("<mtext>if</mtext><mo>-</mo><mi>y</mi>", "\\textrm{if} -y"),
            ("<mi>a</mi><mo>/</mo><mi>b</mi><mo>!</mo>", "a/b!"),
            ("<mi>a</mi><mo>,</mo><mi>b</mi>", "a, b"),
            (
                "<msup><mo>∇</mo><mn>2</mn></msup><mi>f</mi><mo>∂</mo><mi>x</mi>",
                "\\nabla^{2} f \\partial x",
            ),
        ] {
            assert_eq!(displayed(inside), latex);
        }
    }

    #[test]
    fn a_table_is_an_array_of_its_columns() {
        let cells = |cells: [&str; 3]| -> String {
            let cells = cells.map(|cell| format!("<mtd>{cell}</mtd>"));
            format!("<mtr>{}</mtr>", cells.concat())
        };
        let rows = |attribute: &str| {
            let rows = [
                cells(["<mi>a</mi>", "", "<mi>b</mi>"]),
                cells(["<mo>[</mo><mi>c</mi><mo>]</mo>", "", ""]),
                cells(["", "", "<mo>*</mo>"]),
                cells(["<mo>*</mo>", "", "<mi>d</mi>"]),
            ];
            format!("<mtable {attribute}>{}</mtable>", rows.concat())
        };
        // The column that holds nothing is none, and what says how it is set is
        // left out with it; a line that would start as what ends one may go on
        // does not.
        let body = "a & b \\\\ {}[c] \\\\ & * \\\\ {}* & d";
        for (attribute, columns) in [
            ("", "cc"),
            ("columnalign=\"left\"", "ll"),
            ("columnalign=\"right left\"", "rl"),
            ("columnalign=\"left right center\"", "lc"),
        ] {
            assert_eq!(
                inline(&rows(attribute)),
                format!("\\begin{{array}}{{{columns}}} {body} \\end{{array}}")
            );
        }
        // The canonical form says nothing of it.
        let math = |attribute: &str| format!("<math>{}</math>", rows(attribute));
        assert_eq!(
            element::canonical(&math("columnalign=\"left\"")),
            element::canonical(&math(""))
        );
    }

    #[test]
    fn a_group_is_what_scripts_and_brackets_need() {
        for (inside, latex) in [
            (
                format!("<msup>{HALF}<mn>2</mn></msup>"),
                "{\\frac{a}{2}}^{2}",
            ),
            (
                "<msup><mrow><mo>(</mo><mi>a</mi><mo>)</mo></mrow><mn>2</mn></msup>".to_owned(),
                "(a)^{2}",
            ),
            (
                "<msup><mrow><mo>(</mo><mi>a</mi><mo>)</mo><mo>(</mo><mi>b</mi><mo>)</mo></mrow>\
                 <mn>2</mn></msup>"
                    .to_owned(),
                "{(a)(b)}^{2}",
            ),
            ("<msup><mrow/><mn>2</mn></msup>".to_owned(), "{}^{2}"),
            (
                "<mroot><mi>x</mi><mrow><mo>[</mo><mi>n</mi><mo>]</mo></mrow></mroot>".to_owned(),
                "\\sqrt[{[n]}]{x}",
            ),
            // What takes more children than it has is a row of them.
            (
                "<mfrac><mi>a</mi><mi>b</mi><mi>c</mi></mfrac>".to_owned(),
                "abc",
            ),
        ] {
            assert_eq!(inline(&inside), latex);
        }
    }

    /// A control character is no part of what is written: nothing draws one, and
    /// the format takes it for an error.
    #[test]
    fn a_control_character_is_not_written() {
        let tokens = vec![
            MathElement::token("mtext", "a\u{0}\u{1B}\u{7F} \t\n\n b\u{9F}\u{FFFF}"),
            MathElement::token("mo", "\u{2}"),
            MathElement::token("mi", "x\u{8}"),
        ];
        let math = MathElement::holding("math", tokens);
        assert_eq!(write(&math), "\\( \\textrm{a b} x \\)");
    }

    /// The deepest a formula goes is written on a stack no larger than a thread
    /// may have, and the longest without looking back over what is written.
    #[test]
    fn a_formula_past_all_use_is_written() {
        let depth = MAX_MATH_DEPTH - 2;
        let nested = |open: &str, close: &str| {
            let markup = [
                "<math>",
                &open.repeat(depth),
                "<mi>x</mi>",
                &close.repeat(depth),
                "</math>",
            ];
            element::parse(&markup.concat()).expect("no deeper than one may be")
        };
        let deep = [
            nested("<msqrt>", "</msqrt>"),
            nested("<mfrac><mn>1</mn>", "</mfrac>"),
            nested("<mover>", "<mi>n</mi></mover>"),
            nested("<msup><mi>x</mi>", "</msup>"),
        ];
        let write_all = move || deep.map(|math| write(&math).len());
        let thread = std::thread::Builder::new().stack_size(512 << 10);
        let written = thread.spawn(write_all).expect("a thread").join();
        assert!(written.expect("no overflow").iter().all(|len| *len > depth));

        let long = |token: &str| {
            let markup = format!("<math>{}</math>", token.repeat(100_000));
            write(&element::parse(&markup).expect("well formed")).len()
        };
        assert_eq!(long("<mi>x</mi>"), 100_000 + "\\(  \\)".len());
        assert!(long("<mo>|</mo><mo>)</mo>") > 200_000);
        assert!(long("<mo>(</mo><mo>|</mo>") > 200_000);
    }
}
