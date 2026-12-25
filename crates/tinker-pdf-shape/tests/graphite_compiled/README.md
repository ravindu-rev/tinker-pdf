# A face its Graphite description was compiled into

`justify.ttf` is **this repository's own face and its own program**, compiled
once by the Graphite Description Language's compiler. It is read for one
thing: the numbers compiled code gives the attributes a line is justified by
and the mode it is justified under. The language's manual says what
`justify.stretch`, `justify.width` and `JustifyMode` mean, and no published
document says which number an instruction names each by.

| File | What it is |
| --- | --- |
| `justify.gdl` | The program: what each glyph of the face states of justification, and rules that name every justification attribute at every level and test the mode against the two a face is run in here, no line justified and one justified. |
| `make-fixture.py` | Writes the face the program is compiled over — nine glyphs, each a box as wide as its advance less a margin, in no layout table — and runs the compiler. |
| `justify.ttf` | What the compiler wrote. `tests/graphite.rs`, `tests/fingerprints.rs` and `crates/tinker-pdf/tests/epub_shaped.rs` read it. |

Ruling 13 ([`docs/rulings.md`](../../../../docs/rulings.md)) lets a
third-party program generate an input and never say whether the output is
right. The compiler makes an input here. What a justified line in the face has
to be is worked out in the tests from `justify.gdl` and the manual, and
nothing that lays text out was run on it. Its published documentation was read
and its code was not (ruling 21).

## What is read off it

`tests/graphite.rs` `the_compiled_faces_code_numbers_what_a_line_is_justified_by`
holds the machine's numbers to the compiled code, each instruction against the
line of `justify.gdl` it comes from:

- **The slot attributes.** `justify.X.stretch`, `.shrink`, `.step`, `.weight`
  and `.width` are 25 to 29 at level 0, and five further on for each level
  after it, to 44 at level 3. An attribute written without a level is level
  0's.
- **The mode.** `JustifyMode` is state 1 of `PushProcState`, an instruction
  with two operand bytes, the state the first; `JMODE_NORMAL` is 0 and
  `JMODE_JUSTIFY` 2.
- **The glyph attributes.** Those of the four levels the program names stand
  one kind after another, a level at a time within each: the stretches, the
  high words of the stretches, the shrinks, the steps and the weights. A
  stretch is 32 bits — 9,000 times a space's width is more than a `SHORT`
  holds — and the level's record names its low word alone.
- **The weight.** A glyph that states a stretch or a shrink and no weight is
  given the weight 1.
- **The levels stated.** The one level record is level 0's: the program states
  attributes at levels 1 to 3 for the glyphs its rules name and the compiler
  writes no record for them. The faces `tests/graphite_face` builds hold what
  several records mean.

## Producing it again

```bash
python3 -I make-fixture.py /path/to/grcompiler /path/to/gdlpp /path/to/stddef.gdh
```

The compiler, its preprocessor and the header of names a program includes are
those of one package, which [`THIRDPARTY.md`](../../../../THIRDPARTY.md) names
with its version and hash, *Test fixtures*. The same three write the same
bytes. The header is copied into a temporary directory for the compile and is
not kept.

`justify.ttf` is 2 316 bytes, SHA-256
`b3f0af14aa582ec42d802336a7b705b6fb3ac50aebfeda8ac2ecc0ad2c6d5887`.
