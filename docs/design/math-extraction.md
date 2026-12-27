# Mathematics from born-digital text

A formula on a page is glyphs placed in two dimensions — a superscript raised
and smaller, a numerator over a rule over a denominator, a radical sign with a
bar over what it encloses, a sum with its limits stacked on it, a grid of
entries between two tall brackets — and a page's text reads it as a line of
characters that has lost all of that. This design reads it back (ROADMAP row
FT-34): what makes a run mathematical, the tree built from the glyphs' boxes
and the rules beside them, Presentation MathML and LaTeX as two writings of
that tree, and CD-04's MathML layout as the source of known answers — a
formula laid out by this engine from known MathML and read back to that
MathML.

## Scope

- **Math zones** (FT-34.2): which glyphs are mathematics, how a zone grows from
  them, inline and displayed.
- **The tree** (FT-34.3 to FT-34.5): tokens, scripts, fractions, radicals,
  large operators with limits, matrices and stretched fences, each from
  stated geometry.
- **The writings** (FT-34.6): Presentation MathML 3 and MathML Core's elements,
  and LaTeX by a mapping table.
- **The known answers**: CD-04's layout of known MathML, and the canonical
  form both sides are compared in.
- **The surface** (FT-34.7): `Page::math`, `tpdf text --math`, the fingerprint
  and the speed row.

## Non-goals

- **Scanned formulas.** Recognising mathematics from pixels is OCR's, the last
  tier's; this reads glyphs a page states.
- **Content MathML** or any meaning beyond the layout: `<mo>+</mo>` is an
  operator drawn, not an addition. Presentation MathML is what the page shows.
- **Mathematics set in a text face with no mathematical evidence** — `x2 + y2`
  in a body face with its exponents raised by `Ts` and nothing else — which is
  indistinguishable from prose with footnote markers; the zone seeds below say
  what evidence is read.
- **Writing a formula into a PDF**, which is CD-04's.
- **Chemistry and other notations** that borrow mathematical layout.

## Design

### Where it reads from

The page is read through the tee (`observe.rs`) the inference already uses:
`Page::text()`'s characters, every one with its quad, origin, size and font, the
box of its outline beside it, and the rules the tee keeps, which are the
fraction bars and radical overbars a math layout draws. A bar's weight is a
share of the size it is set at, and it is as long as what it divides, so this
reading keeps a filled rectangle or a stroke of any weight that is a point long,
where a table's stops at two points of weight and starts at two of length.

A glyph of a face the file does not embed has no outline to measure. What the
standard face of its name draws (9.6.2.2) is known from that face's metrics, by
which its page was laid out; the face a build carries or its host hands over to
draw it with is another one and is not asked, so a formula reads the same
whichever faces are at hand. A character several glyphs draw, a delimiter or a
brace built of parts under one `/ActualText`, is as large as all of them, but no
taller than the outline of the one that has one where the box of another is all
that is known of it, and ends at its foot and its top where a standard face's
parts for it do.

A tagged page that states a formula's MathML (a `Formula` element carrying it by
namespace inclusion, as CD-04.8 writes it) is answered from the tree, the zone
labelled `MathSource::Stated`; elsewhere, and everywhere under
`MathOptions::hide_structure`, from geometry, `MathSource::Inferred`. The
characters a stated formula is drawn with are read for no other, and what stands
beside its `math` as a text of its own, an equation's number, a caption or a
note, is none of them. So a guess is never preferred to a statement, as the
inferred reading order is never preferred to a stated one, and the tests read
CD-04's tagged formulas with the structure hidden, so it is the geometry they
test.

### Units (FT-34.2)

A line of a page's text is what prose reads, and a formula has none: its
exponent is a line of its own on one page and joined to its base on the next. So
the characters are taken out of their lines and turned upright. A page's
characters stand in one of four quarter turns, each a sheet of its own; text at
another angle, drawn mirrored or set vertically is read for no formula. They are
grouped only where they are one token whatever surrounds them:

- a word's letters, of one font, no more than 0.12 em apart, and a function's
  name (`sin`, `lim`, the names the LaTeX format sets upright as one operator);
- a number's digits, with the point or the comma that stands between two;
- the parts of a tall delimiter, a radical sign or a large operator, stacked on
  one vertical and meeting or lapping, as the character they build. Unicode names
  the parts (U+239B to U+23B3, U+23B7, U+23D0, U+2320, U+2321), and the Adobe
  Glyph List's private characters U+F8E6 to U+F8FE stand for them.

`²` is a two set small and raised, and every other raised or lowered character
the character it is. A unit is then a number, a letter, a function's name, a
word, a symbol, an operator, a sentence's punctuation (`, ; : . ?`, an operator
where a space stands before it), a delimiter that opens, closes or does either,
or **prose**: a word, what stands against one within 0.06 em (the bracket of
`(see`, the `2` of `2nd`), a quotation mark, a bullet, `&`, `@`, and the letter of
a scale of temperature. What is an operator or a delimiter is the operator
dictionary's to say, and an accent that stands by itself is one, though Unicode
counts the circumflex and the caron among its letters.

Two kinds of face make a run of letters something else than a word of prose:

- a **mathematical** face, whose program carries an OpenType `MATH` table or in
  which the page draws letters of the Mathematical Alphanumeric Symbols, and
  whose letters stand alone at least as often as in words. Its words are a
  formula's. A page that sets its prose in such a face is a page of prose.
- an **italic** one, by its name, its flags or its `/ItalicAngle`, or the
  standard Symbol face, whose letters are the Greek ones: one whose runs of more
  than three letters are no more than its letters alone. It is the face a
  formula's letters are drawn in where the file has no styled letters, so a run
  of up to three is as many letters and a longer one a name.

### Math zones (FT-34.2)

A zone starts at a **seed**:

- a character with Unicode's `Math` property (`DerivedCoreProperties.txt`,
  which `tinker-pdf-unicode` vendors) outside Basic Latin and Latin-1: the
  Mathematical Alphanumeric Symbols, `∑`, `≤`, `√`, `∫`. `+`, `=`, `<`, `(` and
  `±`, which prose uses, seed nothing by themselves, nor do `‖`, the fraction
  slash, the geometric shapes and signs prose is decorated with (U+25A0 to
  U+26FF), and a character that is itself raised or lowered, `²`;
- a delimiter built of parts;
- a number, a letter, a symbol, an operator or a delimiter set in a mathematical
  face whose program carries a `MATH` table.

A zone is what its seeds reach through the ways a formula's glyphs touch. Each is
a relation between two units, or between a bar and the units beside it, in ems of
the row it is on; a delimiter, a radical sign and a large operator **grow**, by
being set larger or built of parts, so their row is that of what they stand
beside.

| Relation | Holds where |
| --- | --- |
| Beside, on one row | the baselines agree to 0.07 em, or what grows covers the other's axis, its own middle within 0.3 em of that; and the gap is no more than 0.2 em between two operands, 0.45 em between an operand and an operator that is of what follows it, a sum or a radical, 0.6 em between two operators, 0.72 em between a letter, which is spaced for its lean too, and an operator, and 0.55 em beside any other; and no more than 2 em, whatever the two are, between a delimiter of the row and its partner, with no word in the gap |
| Script | the smaller is at most 0.86 and at least 0.3 of its base's size, and at most that of its row where the base is a delimiter; its baseline is 0.08 em off the base's at least, no higher than the base's top and its middle no lower than the base's foot, a letter's of each at the least; and it starts within 0.34 em of the base's end, or ends before its start as near as an operand or an operator stands. Nothing is the script after a delimiter that opens or before one that closes, and nothing within a quarter of its height of a tall one's middle is a script of that |
| Script by its own | a script that stands over or under all of its base, by up to 0.8 em, or parted from it by what hangs on its own first or last glyph, is measured from the box of all that hangs on it; one level with what hangs on the base's other side hangs there as well |
| Index after index | one as large starts at the end of a script, within 0.25 em of its own, on the other side of the base's row: it hangs on the same base, as a tensor's indices do |
| Words | a word hangs on an operand or a delimiter that closes as its script, with those after it on its line no more than 0.4 em apart; no formula goes on through them |
| Limit | the smaller stands over or under its base: within 0.45 em of a large operator, a function's name or a brace, 0.35 em of what stretches along the line, and 0.3 em of anything else, on whose middle it is centred. A brace's label stands beyond the brace, and is as small beside all that the brace is of as a script is |
| Accent | a mark, a brace, an arrow or a line stands over or under its base, or a row that starts and ends within 0.45 em of where it does, no more than 0.4 em off and lapping it by no more than 0.12 em, on the side its character is drawn on |
| Radical | a bar starts at the top of a radical sign: everything between the bar and the sign's foot, and what is smaller over the sign's hook |
| Bar | what stands within 0.65 em of a bar on both sides, no more than an em shorter than it, or on one side and as long as it, all of a row or some of one; and what stands beside the bar on its axis |
| Tall fences | everything between two delimiters taller than 1.2 em that stand as high as each other, words among it; and after one that opens and nothing closes, the rows within its height, their columns no more than 2 em apart. On that one's own line what stands past the end of the other rows, 0.35 em and more after what is before it there, is what the sentence goes on with, and an operator no more than an em past the rows what the formula does |

The delimiters are paired first, for the row a pair stands on is as large as the
largest of what is between the two on their axis, or, for a tall pair with
something larger off it, as round two rows, as the largest there is; the marks
over others say nothing of it. One closes another of its height on its line, its
own mirror image before any other; a bar closes the same bar, as tall to a
twentieth of an em, where that is what was opened last and something stands
between the two, and opens otherwise. A large operator set up to 1.6 times as
large as what follows it on its axis is on the row of that.

A gap on a row is measured last, between all that the one side holds and all that
the other does, so that a limit wider than its sum parts nothing. What is as long
as a row, a mark or a limit of several units, waits for the row, and a bar over a
row that a shorter bar is part of for that one.

What a line of text sets over another is told from what a formula stacks: what is
a script on another row or stands on the row of one, starts where its base ends,
or stands against the bar of a fraction its base is no part of, is no limit;
nothing is a limit or an accent across a bar that goes on past both; and an arrow
between two operands of its own row is no accent. A bar that meets a rule across
the line, or goes on into another bar, is the edge of a frame or a ruled table, and
nothing joins across it; the bar of a radical, which may start where one in its
index ends, is none. A set of units with a seed and no operand is no formula, and
neither are numbers with their signs, their units and their fractions alone,
`−5 °C` and `5′ 10″`.

A zone is **displayed** where nothing but formulas stands within 1.5 em of its
ends on the lines it stands on, so an equation with its number at the margin is
one, and a formula alone in a table's cell; and **inline** otherwise. An inline
zone's ends are trimmed of what is the sentence's: its punctuation, a delimiter
whose partner is not in the zone, and an operator with nothing on its other side,
unless it hangs on something as its script, limit or accent.

A zone of more than `MAX_MATH_GLYPHS`, 4 096, glyphs and bars is refused by name
(`MathWarning::ZoneTooLarge`) rather than read in part. A unit is compared with
what stands in the cells of the page near it, an em each, under a budget the
page's glyphs give; a page that heaps its glyphs on one another past it is one
zone refused the same way. A page whose bars were not read, for there being more
than `MAX_TABLE_RULES` or for a clip that is no rectangle, says so on each of its
zones (`MathWarning::RulesUnread`).

**What stays a guess.** `(𝑥 ≤ 1)` set in a sentence reads its brackets as the
formula's, whether the sentence or the formula opened them. A formula whose
letters are upright and that holds nothing only mathematics uses is not found.

### The tree (FT-34.3 to FT-34.5)

A zone's `tree` is its `math` element, a `MathElement` of a name, attributes and
either text or children. Every threshold it is read by is in ems of what a
relation's base is set at, and wide enough round the OpenType `MATH` table's
published constants and TeX's own (the scale-down of a script and of a script's
script, their shifts, the gaps of a fraction) that a page set by either reads.

What stands on a row is an **atom**: a token, or what has been read as one thing
already. A **frame** is what stands about other glyphs — a radical sign with its
bar, two tall delimiters about several rows, a mark, an arrow or a brace over a
row or under it, a fraction's bar — and is read with those as one atom. The
narrowest is read first, so that what a frame holds has been read by the time it
is. Of those as wide as one another, to 0.02 em, a radical comes before
delimiters, those before a mark and a mark before a bar; a mark over another
frame, or over two delimiters however short it is, counts as wide as that, and a
radical comes after all that is in its index; of two marks the nearer to what
they are of comes first, of two bars one with something on one side alone before
a fraction's, and the fraction with the smaller parts before the other. What a
frame holds is settled as the formula's own row is, by itself.

- **Tokens** (FT-34.3): a number is an `mn`; what the operator dictionary lists,
  a delimiter and a sentence's punctuation an `mo`; a letter, a function's name
  and a mathematical character that is no operator an `mi`; words an `mtext`,
  those side by side one, with a space where the page has one. A letter is the
  character MathML Core draws it as: one in an italic face, or an italic
  Mathematical Alphanumeric one, the plain letter; one in a bold face its bold
  character; one in an upright face the letter with `mathvariant="normal"`; and
  any other alphanumeric — script, fraktur, double-struck — itself.
- **Scripts** (FT-34.3): the atoms are taken by size, those within a twentieth
  of each other as one, the smallest first, so that a script holds its own
  scripts by the time it is hung on its base, and what hangs on nothing is the
  formula's own row. Atoms of one size on one line no more than an em of theirs
  apart are one script, unless what stands in a space between two of them tells
  them apart: a larger atom that the second is a script of, or, where no
  operator explains the space, one of their size that ends there on the other
  side of the base. Nothing does where the two end a limit, whose middle is its
  operator's to 0.05 em, and nothing past the ends of a space as wide as the one
  on its operator's other side. The script hangs on the atom it stands nearest,
  after it or before it as the zone's relation has it, where the distance is
  measured from the base with what hangs on it already, and is taken as longer:
  before a base (0.3 em) than after one, for most scripts are the one's they
  follow; on an operator (0.2 em) than on an operand; where the formula has a
  size between the two (0.4 em), for each script is one size smaller than its
  base; and by half of what it is raised or lowered other than a face has it.
  What is level with a script that hangs on a base already hangs there however
  far off it is, since the two sides of a base are lowered together. A base's
  scripts are `msub`, `msup` or, one over the other, `msubsup`; more pairs of
  them, and those before it, an `mmultiscripts`.
- **Rows** (FT-34.3): a delimiter, its partner and what stands between them are
  an `mrow`, and scripts after the partner hang on all of it. Partners are found
  as they are nested; a bar, which may open and may close, closes where an
  operand stands before it and the last delimiter open is the same, and opens
  otherwise, or where an odd number of the same follow it at its depth and it
  stands against what comes next, as the third of `|a||b|` does, or a grid does.
  A delimiter that is taller than 1.2 em, set larger or built of parts, states
  `stretchy="true"`, and two that their content reaches 0.15 em past
  `stretchy="false"`: they did not grow.
- **Fractions** (FT-34.4): a bar with a row over it and a row under it that stand
  within 0.65 em of it and between its ends, give or take 0.2 em, is an `mfrac` of
  the two. Where the nearest is the limit of an operator further off, the
  fraction's parts are the outermost rows that are as large as each other. A
  fraction stands on the axis its bar is on. Its row is as large as its parts or up
  to twice as large, for a fraction in a line sets them a size smaller: as large as
  the nearest of the others on its axis, or, by itself, as its parts, but where
  something as large as those hangs on it a size larger.
- **Radicals** (FT-34.4): a radical sign with the bar that starts at its top is an
  `msqrt` of the row under the bar. A row at most 0.86 of its size over its hook,
  that laps the sign by 0.1 em at least and stands 0.45 of the sign's height up, is
  its index, and the whole an `mroot`: the superscript of what is before the sign
  ends where the sign starts.
- **Marks and lines** (FT-34.4): a mark is of the row between its ends, where that
  is several atoms or starts and ends within 0.45 em of where the mark does; of the
  one letter it is centred on; or of the two it is centred between. It is an `mover`
  or an `munder` of that, `accent` or `accentunder` where it is as large as what it
  is of or stands within 0.08 em of it: a smaller one with a gap is a limit. What may
  be drawn on either side, an arrow, is of the nearer, and is as long as what it is
  of by its advance, however short its face draws it: longer than a fraction's bar or
  than a radical, it is over all of that. A bar with a row on one side alone, as long
  as that to 0.3 em, is the accent `¯` or `_`.
- **Limits** (FT-34.4): an atom or a row that is smaller than another and stands over
  it or under it, as the zone's relation has it and centred on it to 0.2 em, or 0.4 em
  on a large operator, which may lean, is its limit: an `munder`, an `mover` or an
  `munderover`, or several, the nearest inside. Off anything but a large operator, a
  function's name or a brace it counts as 0.3 em further. The limits of operators
  side by side, which may go on into one another, are taken apart so that each stands
  on the middle of its own. What stands beside a large operator hangs on it as on any
  base.
- **Depth** (FT-34.3): elements nest to `MAX_MATH_DEPTH`, 128, the `math` element
  among them, on any stack, for a reader goes down them. What nests past it is
  its tokens side by side, and the zone says so (`MathWarning::NestedTooDeep`).
- **Grids** (FT-34.5): what stands between two tall delimiters settles as the
  formula's own row does, but that the lines it leaves are the rows of a grid,
  all as large: a fraction by itself in one is as large as the others and not as
  its parts, and a table is as large as its entries. Two lines and more are an
  `mtable`, each an `mtr` of its `mtd`s. Its columns stand between the spaces
  that go through all of the rows and are 0.6 em wide, or 0.3 em with neither an
  operator nor a word beside them, two delimiters in an entry counting as one
  thing with what they enclose; a cell with nothing in it is empty. One line is
  a row of several columns where it has a space 0.6 em wide that is no comma's,
  nor an operator's with one at least half as wide on its other side, and that
  is read between delimiters of any height. `columnalign` is stated where the
  entries of a column start within 0.05 em of one another, or end so, and their
  middles are more than 0.15 em apart.
- **Cases** (FT-34.5): after a tall delimiter that opens and nothing closes
  stand the rows within its height, and the two are an `mrow`. Of three rows and
  more, what stands on the delimiter's own line past the end of the others, 0.35
  em and more after what is before it there, is what the formula goes on with.
- **A row over another with no bar** (FT-34.5): two lines of one column between
  `(`, `[`, `{` or `⟨` and its partner are the binomial's `mfrac` with
  `linethickness="0"`, and no column of a matrix, where they are no more than
  0.3 em from the nearer delimiter with 0.1 em between their ink; but for two
  that stand against it, to 0.05 em, and as far apart as the lines of a text,
  1.17 to 1.27 em, as a matrix's entries do.

What is not read so has no tree, for a part of it is more than one row or a bar
is part of nothing: rows after a lone bar, a grid of rows of two sizes, and a
matrix that is the exponent of a base no larger than its entries. An entry that
spans several columns makes one of them, for the page draws no space there.

The **operator dictionary** is CD-04.3's, vendored under its licence for the
layout, and read here: one table for drawing and reading, so the two cannot
disagree about what an operator is.

### The writings (FT-34.6)

`MathZone::mathml()` writes the tree: `<math
xmlns="http://www.w3.org/1998/Math/MathML">` and the elements above, MathML
Core's subset of MathML 3, with `display="block"` where the zone is displayed.
Attributes are written only where the reading decided them:
`mathvariant="normal"` on an upright letter, `stretchy` on a delimiter
(`"true"` for one that grew, `"false"` for one its content outgrew),
`accent` and `accentunder` on what a mark is of, `movablelimits="false"` on an
operator whose limits stand over it and under it where the formula is not
displayed (MathML Core 3.4.4), `linethickness="0"` on a fraction stacked with no
rule. Text is escaped as XML 1.0 escapes it (§2.4). A formula the structure states
is written as its elements state it: each with its attributes in the MathML
namespace, its text what the page draws of it or its `/ActualText`; one that other
pages draw all of is left to them. The names are MathML's own, for what is written
goes into HTML and Markdown, where a name that a file made up would be markup of
another kind: an element of another namespace, or of a name that Presentation MathML
does not have, is an `mrow` of what it holds, and an attribute that says nothing of
how the formula reads or is set, a handler or an address, is left out
(`a_stated_formula_has_the_names_of_mathml_alone`).

`MathZone::latex()` writes the same tree as LaTeX, a mathematics-mode string,
`\[ … \]` for a displayed zone and `\( … \)` for an inline one. It writes the
canonical form below, and how the columns of a table are set where they are not
centred, so that a formula its page states and the same one read off the page
are one string. Only commands the LaTeX format itself defines are used, so the
string needs no package. Each element has its form:

| Element | Written as |
| --- | --- |
| `mfrac` | `\frac{…}{…}`, and `{… \atop …}` where it has no bar |
| `msqrt`, `mroot` | `\sqrt{…}`, `\sqrt[…]{…}` |
| `msub`, `msup`, `msubsup` | `…_{…}^{…}` after its base, which is in a group of its own unless it is a token, has a mark, or stands in delimiters; `\nolimits` before them on an operator the format would give limits |
| `mmultiscripts` | the same, with `{}_{…}^{…}` for each pair before the base and each after the first |
| `munder`, `mover`, `munderover` | `\limits_{…}^{…}` on a large operator and a function's name, `\mathop{…}\limits…` on anything else, `\stackrel{…}{…}` for what is over a relation; a mark is its command, `\hat{…}` or `\vec{…}` over a letter and `\widehat{…}` or `\overrightarrow{…}` over a row, and a brace has its label, `\overbrace{…}^{…}` |
| `mtable` | `\begin{array}{…} … \end{array}`, with `c`, `l` or `r` for each column |
| `mi`, `mn`, `mo` | the command of each character that has one, by a table committed here (`≤` `\leq`, `α` `\alpha`, `∞` `\infty`), or of a function's name (`\sin`), and any other character as itself, LaTeX read as UTF-8; letters in the alphabet they are of, `\mathrm{…}`, `\mathbf{…}`, `\mathit{…}`, `\mathsf{…}`, `\mathtt{…}` or, of capitals, `\mathcal{…}` |
| `mtext`, `ms` | `\textrm{…}`, with LaTeX's special characters (`\ { } $ & # ^ _ % ~ < > \|`) escaped |

A delimiter is a `\left` and its partner a `\right` where what they enclose is
more than tokens, their scripts and their marks, unless one of them says it is
not stretched; a bar that grew between them is a `\middle|`, and one as small as
its line a `\mid`. One that opens and that nothing closes has a `\right.` after
the table it stands before, or at the end of the row or of the delimiters it is
in; one that closes what nothing opens has a `\left.` before the last thing
before it that is taller than a line. Operators have the spaces of their form in
the operator dictionary: one on each side of an infix one, none between a sign
and its operand. What MathML Core leaves out, an `menclose` and MathML 3's
elementary mathematics, is the row of what it holds, as the layout draws it.

### The known answers, and the canonical form

The fixtures are CD-04's: formulas laid out by this engine from known MathML,
in an HTML document, with the math face CD-04.2 commits as test data and with
the standard faces. The known MathML and the one read back are compared in a
**canonical form**, `math::canonical`, in which two formulas that are drawn alike
read alike. What it leaves out is what a page does not say, and is named here so
that what the comparison forgives is:

- **grouping**: an `mrow` in a row is its children, one of a single child that
  child, and `mstyle`, `mpadded`, `maction` and `semantics` what they show;
- **what draws nothing**: `mspace`, `mphantom`, annotations, the invisible
  operators, an empty script, the empty cells after a row's last, a row or a
  column of a table that holds nothing, the table round one cell, control
  characters, and white space round a token's text;
- **spelling**: an `mfenced` is its fences and what they enclose; scripts set
  one after another on one base are one `mmultiscripts`, those at one height
  with nothing between them at the other one script; limits that MathML moves
  beside their operator where the formula is not displayed are the scripts they
  are drawn as (MathML Core 3.2.4.3 and 2.1.7), and of those set over and under
  one base in several elements the nearest on each side are one element's; what
  stands in a table outside a row or a cell is one, and a row's label none; `-`
  in an `mo` is `−`; a letter `mathvariant` styles is the character of that
  style, and an italic one, drawn as a lone letter is, the plain letter;
- **attributes**, but for `display="block"`, `linethickness` where it is nothing,
  `accent` and `accentunder` where they are true, `mathvariant="normal"` on a lone
  letter, and `stretchy` where it says other than the operator dictionary does and
  that shows: where what a delimiter encloses, or the row another operator stands
  in, holds more than tokens and their scripts.

### The surface (FT-34.7)

`Page::math(&MathOptions) -> Vec<MathZone>`, `MathZone { display, quad, chars,
source, tree, warnings }`, `chars` the page's characters it covers by their places
in `Page::text`; `tpdf text --math mathml|latex` prints each zone of each page,
a line that says where it came from and where it stands and the formula under
it, a wrapper with no logic of its own (ruling 11). The zones read the one
interpretation the tee makes. A unit is compared with the few near it, and the
parts of a formula with one another under a budget of `MAX_MATH_GLYPHS` squared,
so a page's math costs its text's interpretation, a pass over its glyphs and,
for each formula, what grows with the square of its glyphs at most. MS-04's
analysis group times it over generated pages, beside the text of the same pages,
which is what the planning baseline has of them.

## Milestones

1. **FT-34.2, zones.** Exit: `math_extraction.rs` (new)
   `zones_are_found_on_generated_formulas`: pages CD-04's builder lays out from
   known MathML, read with the structure hidden, yield exactly their formulas'
   zones, inline and displayed; prose pages, a page of footnote markers and a
   page of `x = 1 + 2` in a text face yield none; a zone past `MAX_MATH_GLYPHS`
   is refused by name, `bounds_ledger.rs` holding the cap.
2. **FT-34.3, scripts.** Exit: `math_extraction.rs`
   `scripts_read_back_to_their_mathml`: every generated formula with scripts,
   nested to three levels and with prescripts, reads back to its MathML in the
   canonical form.
3. **FT-34.4, fractions, radicals and large operators.** Exit:
   `math_extraction.rs` `fractions_radicals_and_operators_read_back`: each
   generated formula of those kinds, nested in one another, reads back to its
   MathML.
4. **FT-34.5, matrices and fences.** Exit: `math_extraction.rs`
   `matrices_and_fences_read_back`: generated matrices, cases and fenced
   expressions, fences drawn whole and from assembly pieces, read back.
5. **FT-34.6, LaTeX.** Exit: `math_extraction.rs`
   `latex_is_written_from_the_tree`: every fixture's LaTeX equals the
   expectation committed beside its MathML, written by hand from the MathML.
6. **FT-34.7, the surface.** Exit: `tools/tpdf/src/main.rs`'s
   `text_math_writes_each_formula_in_the_form_asked_for` writes both forms for a
   generated page; `determinism.rs`'s
   `page_mathematics_is_stable_across_targets`, the fingerprint of one page's
   MathML and LaTeX, holds on every target in the roster; `xtask/src/bench.rs`'s
   `the_committed_baseline_agrees_with_the_tree` holds MS-04's analysis group's
   `mathematics inferred over 5 pages`, over pages `bench_inputs.rs`'s
   `the_pages_of_mathematics_hold_two_formulas_a_paragraph` reads; a tagged page
   answers `Stated` from its tree.

## Risks

| Risk | Mitigation |
| --- | --- |
| Prose read as mathematics | Zones start only at stated seeds — a `MATH` face, the math alphanumerics, `Math` characters outside Latin-1, assembly pieces — and stop at a prose word; FT-34.2 holds prose and footnote markers to no zone |
| Mathematics in a text face missed | Named as a non-goal: without a seed nothing on the page says it is a formula |
| A face's constants outside the thresholds | Each threshold sits inside the `MATH` table's published ranges for its constant; the fixtures use a committed math face, and a face that reads otherwise is a fixture with its numbers |
| The comparison forgives too much | The canonical form names exactly what it drops, and nothing it drops is drawn on the page |
| The structure's MathML makes the test vacuous | The tests read with the structure hidden; a tagged page's stated answer is labelled `Stated` |
