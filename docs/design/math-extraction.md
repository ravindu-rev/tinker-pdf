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
`Page::text()`'s characters, every one with its quad, origin, size and font,
and the rules the tee keeps — horizontal and vertical strokes and thin filled
rectangles, at most two points thick — which are the fraction bars and radical
overbars a math layout draws. A tagged page that states a formula's MathML (a
`Formula` element carrying it by namespace inclusion, as CD-04.8 writes it) is
answered from the tree, the zone labelled `MathSource::Stated`; elsewhere, and
everywhere under `MathOptions::hide_structure`, from geometry,
`MathSource::Inferred`. So a guess is never preferred to a statement, as the
inferred reading order is never preferred to a stated one, and the tests read
CD-04's tagged formulas with the structure hidden, so it is the geometry they
test.

### Math zones (FT-34.2)

A zone starts at a **seed**:

- a glyph of a face whose embedded program carries an OpenType `MATH` table,
  read once a font by CD-04.2's reader through the `/BaseFont` each character
  carries;
- a character of the Mathematical Alphanumeric Symbols block (U+1D400 to
  U+1D7FF);
- a character with Unicode's `Math` property (`DerivedCoreProperties.txt`,
  which `tinker-pdf-unicode` vendors) outside Basic Latin and Latin-1, so
  that `+`, `=`, `<`, `(` and `±`, which prose uses, seed nothing by
  themselves, and `∑`, `≤`, `√` and `∫` do;
- a glyph that is one of a stretched delimiter's or a radical's assembly pieces
  (the Miscellaneous Technical block's U+239B to U+23B3 and U+23B7).

A zone **grows** from its seeds over the glyphs that touch it — in its line,
through characters within half an em of each other along the baseline, and
across lines, through characters within an em of its box above or below whose
boxes overlap its horizontal extent — while they are mathematical: digits;
ASCII and Latin-1 operators and delimiters; a letter that is a word of one
letter; the letters of a function name of the operator dictionary drawn
upright (`sin`, `log`, `lim`, `max`, …); a glyph raised or lowered and smaller
(a script, below); and the rules the tee kept within its extent. It stops at a
word of two or more letters in a face without a `MATH` table that is not a
function name, which is prose. A zone is **displayed** where no character of
its lines is outside it — the formula stands alone — and **inline** otherwise.
Zones that touch merge. A zone of more than `MAX_MATH_GLYPHS`, 4 096, glyphs
is refused by name (`MathWarning::ZoneTooLarge`) rather than read in part.

### The tree (FT-34.3 to FT-34.5)

Every threshold is in ems of the **base size**, the size of the zone's largest
run on its main baseline, and is stated against the OpenType `MATH` table's
constants a math layout sets by — the scale-down of a script and of a script's
script, the shifts of scripts and limits, the gaps of a fraction — so that a
face setting its constants anywhere in their published ranges reads alike. The
tree is built from the outside in: fences and grids first, then fractions,
radicals and large operators, then scripts, then tokens.

- **Stretched fences** (FT-34.5): a delimiter — `(` `)` `[` `]` `{` `}` `|` `‖`
  `⟨` `⟩` `⌊` `⌋` `⌈` `⌉` — whose glyph box is taller than 1.2 em, or that is
  built of assembly pieces stacked on one vertical, is a stretchy `mo` around
  the content between it and its partner at the same height, the pieces read as
  the one delimiter they build. A left fence with no partner and a grid after
  it is the fence of a `cases` layout.
- **Matrices** (FT-34.5): inside a pair of stretched fences or after a lone
  one, two rows or more of runs whose baselines are apart by at least an em,
  and whose runs fall into columns — runs of different rows whose horizontal
  centres, or whose left edges, lie within half an em — are an `mtable`, a row
  an `mtr`, a cell an `mtd`.
- **Fractions** (FT-34.4): a horizontal rule no thicker than 0.15 em with
  content stacked above it and below it, each within the rule's extent widened
  by half an em at each end, is an `mfrac`, the numerator what is above and the
  denominator what is below.
- **Radicals** (FT-34.4): a radical sign (U+221A, or its assembly) whose top
  meets the left end of a horizontal rule is an `msqrt` of what stands under
  the rule; a smaller run raised over the sign's hook, left of its stem, makes
  it an `mroot` with that index.
- **Large operators** (FT-34.4): an operator the operator dictionary marks
  `largeop` (`∑`, `∏`, `∫`, `⋃`, …), drawn at more than 1.2 times the base
  size, with content centred under or over it within half an em of its centre
  line, is an `munder`, `mover` or `munderover`; with content after it, raised
  or lowered, it takes scripts as any base does.
- **Scripts** (FT-34.3): a run starting within a third of an em after its base
  ends, set at no more than 0.85 times its base's size, whose baseline is at
  least 0.2 em above the base's is a superscript, and one at least 0.1 em below
  a subscript; a superscript and a subscript of one base that overlap
  horizontally are an `msubsup`. A script's own scripts are read the same way
  against its size, so nesting is read to any depth. A prescript, before its
  base, is an `mmultiscripts`.
- **Tokens** (FT-34.3): a run of digits, with a decimal point between digits,
  is an `mn`; a character the operator dictionary lists is an `mo`; a letter is
  an `mi`, a single italic Mathematical Alphanumeric letter written as the
  plain letter MathML Core's automatic italic would draw it as, and any other
  alphanumeric — bold, script, fraktur, double-struck — kept as its character;
  an upright function name is one `mi`; a run of words in a text face is an
  `mtext`. Consecutive siblings are an `mrow`.

The **operator dictionary** is CD-04.3's, vendored under its licence for the
layout, and read here: one table for drawing and reading, so the two cannot
disagree about what an operator is.

### The writings (FT-34.6)

`MathZone::mathml()` writes Presentation MathML: `<math
xmlns="http://www.w3.org/1998/Math/MathML" display="block|inline">` and the
elements above, MathML Core's subset of MathML 3, attributes only where the
reading decided them (`stretchy="true"` on a fence, `linethickness="0"` on a
fraction stacked with no rule), text escaped as XML 1.0 escapes it (§2.4).

`MathZone::latex()` writes the same tree as LaTeX, a mathematics-mode string,
`\[ … \]` for a displayed zone and `\( … \)` for an inline one, by a mapping
table committed here: each element to its form — `\frac{…}{…}`, `\sqrt{…}`,
`\sqrt[…]{…}`, `{…}^{…}`, `{…}_{…}`, `\sum\limits_{…}^{…}`, a matrix as
`\begin{array}{…} … \end{array}` between `\left` and `\right` delimiters, an
`mtext` as `\text{…}` — and each operator and letter with a command to that
command (`≤` `\leq`, `α` `\alpha`, `∞` `\infty`); a character with none is
written as itself, LaTeX read as UTF-8. Only commands the LaTeX format itself
defines are used, so the string needs no package. LaTeX's special characters
in text (`\ { } $ & # ^ _ % ~`) are escaped.

### The known answers, and the canonical form

The fixtures are CD-04's: formulas laid out by this engine from known MathML,
in a book, an HTML document or a Markdown file, with the math face CD-04.2
commits as test data. Both the known MathML and the read-back are compared in a
**canonical form**, `math::canonical`: an `mrow` of one child replaced by that
child, an `mrow` nested in an `mrow` flattened, white space between elements
dropped, a token's text trimmed, attributes other than `display`, `stretchy`
and `linethickness` dropped, and a single italic letter in an `mi` written as
its plain letter. The form is stated so that what the comparison forgives is
named: the inferred grouping of an operator's operands is not on the page and
is not compared.

### The surface (FT-34.7)

`Page::math(&MathOptions) -> Vec<MathZone>`, `MathZone { display, quad, chars,
source, tree }`, `chars` the page's characters it covers by their places in
`Page::text`; `tpdf text --math mathml|latex` prints each zone of each page,
a wrapper with no logic of its own (ruling 11). The zones read the one
interpretation the tee makes and walk each zone's glyphs a bounded number of
times, so a page's math costs its text's interpretation and a pass linear in
the zones' glyphs.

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
6. **FT-34.7, the surface.** Exit: a CLI test writes both forms for a generated
   page; `determinism.rs`'s fingerprint of one page's MathML holds on every
   target in the roster; `xtask/src/bench.rs`'s
   `the_committed_baseline_agrees_with_the_tree` holds MS-04's analysis group's
   math-extraction operation over generated pages; a tagged page answers
   `Stated` from its tree.

## Risks

| Risk | Mitigation |
| --- | --- |
| Prose read as mathematics | Zones start only at stated seeds — a `MATH` face, the math alphanumerics, `Math` characters outside Latin-1, assembly pieces — and stop at a prose word; FT-34.2 holds prose and footnote markers to no zone |
| Mathematics in a text face missed | Named as a non-goal: without a seed nothing on the page says it is a formula |
| A face's constants outside the thresholds | Each threshold sits inside the `MATH` table's published ranges for its constant; the fixtures use a committed math face, and a face that reads otherwise is a fixture with its numbers |
| The comparison forgives too much | The canonical form names exactly what it drops, and nothing it drops is drawn on the page |
| The structure's MathML makes the test vacuous | The tests read with the structure hidden; a tagged page's stated answer is labelled `Stated` |
