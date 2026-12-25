# The looks of annotations

ISO 32000 says what most markup annotations look like by saying what is in them:
a line is its two points, a highlight its quadrilaterals. For the rest it names a
picture and draws none — a stamp is "Approved", a file is attached with a
"PushPin", a border "shall appear cloudy". This document draws them. Each look
below is this repository's own: stated here in its own words and its own
geometry, built from these numbers alone, and held to them by tests that compute
the same geometry again. The [editing](../features/editing.md) feature doc says
how the engine draws them.

Ruling 23 (H-12) is why they are drawn: a file whose annotation has no
appearance shows nothing in a reader that draws only `/AP`, and a stated look
is better than none. Ruling 21 is why none of them copies another product's
icon, stamp art or wording. Each look is a golden a person reads against this
document (H-66).

## Scope

- **Pictures the standard names and does not draw**: rubber stamps (12.5.6.12),
  the icons of text notes, file attachments and sounds (12.5.6.4, .15, .16),
  a caret's paragraph symbol (12.5.6.11).
- **Windows, marks and placements**: a pop-up's window (12.5.6.14), a
  redaction's mark and its overlay (12.5.6.23), a watermark (12.5.6.22), a
  printer's mark (12.5.6.20), a projection (ISO 32000-2 12.5.6.24).
- **Posters** for a movie, a screen, a 3D artwork and rich media (12.5.6.17,
  12.5.6.18, 13.6.2, ISO 32000-2 13.7.2).
- **Borders**: the cloudy effect, the beveled, inset and underline styles, and
  a `/Border`'s rounded corners (12.5.2, 12.5.4).
- **A line's caption** (12.5.6.7) and a dimension's (12.5.6.9), and a free text's
  callout and its typewriter (12.5.6.6).
- **Rich text** (12.7.3.4), for what the clause leaves open: which font draws it, how
  large it is where nothing says so, and what is shown where it cannot be.
- **The box of a form field's widget**, and a push button's face (12.5.6.19).

## Non-goals

- **An appearance a file already has.** What a file draws from its own `/AP` is
  never replaced by a look.
- **A look for `TrapNet`, or for a `Widget` apart from its field**
  ([below](#what-has-no-look)).
- **A medium.** A poster stands where a movie would play. Nothing here plays
  one, or reads a still out of one.

## What every look shares

**The box.** The appearance of an annotation that stands upright is a form whose
`/BBox` is the annotation's `/Rect` and whose matrix is the identity, so a look is
written in the page's own coordinates and nothing outside `/Rect` shows. A look's
size is `/Rect`'s: a picture is drawn in the largest square that fits, centred, and
called *the square* below; its side is divided into 24 units, `u`, from the lower
left.

An annotation that its own points place — a line, a polygon, a polyline, ink, a text
markup, a redaction's regions — is made without a `/Rect`, and is given the one that
holds what its look paints: every path as far as its stroke reaches, joins and
endings and all, out to the hundredth of a unit, and a unit more on every side. A
callout's `/Rect` is widened by the same rule to hold its line, and its `/RD` as much.

**The turn.** An annotation its `/Rect` places can stand turned, by any angle, and its
look is then drawn as though it did not: in the box it would have upright, with the
callout and the `/RD` it would have there. The form's `/BBox` is that box, its `/Matrix`
the turn about the box's middle, and the annotation's `/Rect` the smallest upright
rectangle round the box as it stands, which 12.5.5 then fits it to at its own size. The
`/RD` in the file is of that rectangle: of each side, as large a part as it is of the
side of the box that the nearest number of quarter turns brings there, so that a quarter
turn is exact.

**The colour.** `/C` is what 12.5.2 says it is, the background of the
annotation's icon: the body of an icon is filled with it. An absent `/C` takes
the default each look states. An empty one is 12.5.2's transparent: the body is
not filled, and a look that is nothing but its colour is not drawn. Outlines
are black, as thick as a twentieth of the square's side, no thinner than 0.4 of
a unit of user space and no thicker than 1.5.

**The opacity.** `/CA`, and ISO 32000-2's `/ca` for what is filled, apply to
every look as to every other appearance, but for a pop-up's window (Table 170)
and a redaction's overlay, which is the page's.

**The blend mode.** ISO 32000-2's `/BM` is for whoever paints an appearance to
paint it in (12.5.5), so no look selects the mode its annotation names. A highlight
whose annotation names none, or `Normal`, multiplies by itself, so that the text it
marks reads through it in every reader.

**Contrast.** Where a mark sits on a colour the dictionary gives, it is black
on a light ground and white on a dark one. A ground is light when
0.299 r + 0.587 g + 0.114 b is a half or more.

**No transcendental function.** Every curve is a cubic whose control points
come from the constant for a quarter turn, 0.552 284 749 83, or from square
roots, so an appearance is the same bytes on every target (ruling 4).

**Letters.** A stamp's words, a printer's mark's label and the caret's ¶ are
paths, not text: they must look the same in a reader with no fonts and on a
press, and a font is what neither has to have. The letters are this document's
own ([Lettering](#lettering)). Everything a person wrote — a pop-up's note, a
watermark's words, a redaction's overlay, a caption — is text in a font, so it
can be selected and searched ([Text](#text)).

## Lettering

Capitals, figures and ASCII's other printable characters, each a set of strokes
on a grid six units from baseline to cap line, drawn 0.9 of a unit thick with
round caps and joins, and none reaching below the one or above the other. Curves
are quarter ellipses between the points of the grid, and a few cubics. Two
letters stand 1.9 units apart, from the last stroke's middle to the first's, two
words 4.6, and two baselines nine. The widths run from nothing, an `I`, to six
units, a `W`. `appearance/lettering.rs` lists every stroke.

What is lettered is a *name* (7.3.5), so the words are found in it: a name is
cut where a small letter or a figure is followed by a capital, where a run of
capitals is followed by a word (`SBApproved` is `SB` and `Approved`), and at an
underscore, a hyphen or a space, and is written in capitals. A name that holds
any other character than those — one past ASCII, or a control — or that is longer
than Annex C's 127 bytes has no lettering, and what would show it is not drawn.

## Text

Text a person wrote asks for one font: the one the annotation's `/DA` names from
the interactive form's `/DR`, at the size and in the colour it says where the look
states none of its own. An annotation with no `/DA` asks for the face the form's
own `/DA` names (12.7.2), which is the document's choice for text its
dictionaries do not style; that one's size and colour are for the form's fields,
and are not taken. A name the `/DR` does not hold is the standard font it names
(9.6.2.2), in full or by the short name forms give it (`TiRo`, `CoBO`, `ZaDb`),
or the one nearest to what the name says; and no name at all is Helvetica.

**Which font draws it.** The words are seldom all in one font's reach, so each
piece of them that is drawn as one thing — a word whose letters join or make
conjuncts, and otherwise an extended grapheme cluster (UAX #29) — is in the first
of these that draws it:

1. **The font asked for.** A composite font is shaped through the program it
   embeds, and where that cannot be, by its codes: the ones its `/ToUnicode` reads
   as the character, and those its registered collection gives it (9.7.3). A simple
   font draws what its encoding has a byte for and a Type 3 font what it has a
   procedure for, as far as the program has the glyph. A symbolic font's codes are
   its own glyphs', so what is typed in one is its codes.
2. **The program it embeds**, through a composite font of the appearance's own, for
   a glyph none of its codes reach.
3. **The standard text face nearest to it**: serif, sans or fixed-pitch, bold and
   italic by its name, or by its descriptor's `/Flags` where the name says nothing;
   and that face again for the thirteen characters of the standard Latin set
   (Annex D.2) WinAnsiEncoding has no code for.
4. **A face the editor was given**, embedded, cut down to what is drawn. The
   facade's editor has the ones its build carries: a text face near to the font
   asked for, then what the fallback lookup finds ([fallback-faces.md](fallback-faces.md)).
5. **Symbol**, then **ZapfDingbats**.
6. **A font of a registered collection**, named and not embedded, for the
   characters that are an em wide in every one: ideographs, kana, Hangul. Which
   region's is the font asked for's collection, else the text's language, else what
   its other characters say, else mainland China's.

Which glyph a registered collection has for a character is in its predefined CMaps
(9.7.5.2). A build that leaves them out (`cmap-predefined`) has no such font to name,
and of the font asked for it knows nothing that only the collection says. It draws
such a character where a program has it, the document's or a face's, and nowhere
else.

So the only fonts left to a reader are the ones it can be relied on to have: the
standard fourteen, and those of the registered collections. The rest are the
document's own or come with the appearance. Text none of the six draws is not
drawn, and neither is the look that shows it: never `.notdef`, a question mark or
some other font's letter. Where letters join, stack or stand before the letter they
follow, only a font with a program says how, so in one without they are among what
it does not draw.

**Characters drawn as others.** A letter and its marks are the one letter they are
equivalent to where the font has that, and otherwise each mark over the middle of
the letter; jamo are the syllable they spell. A space of a stated width (the Unicode
Standard's Table 6-2) is a space and the rest of its width; a no-break hyphen is a
hyphen; the Greek letters Delta, Omega and mu are the increment, the ohm and the
micro sign, whose glyphs a font names the same, and those signs the letters; and
what draws nothing, a joiner or a directional mark, asks nothing of a font. A soft
hyphen is a hyphen where a line is broken at it and nothing where it is not
(UAX #14, §5.4).

**Lines** are broken by UAX #14, between #29's clusters where a word is wider than
the box, are 1.15 of the size apart, and have their first baseline 0.85 of the size
below the top. Each is measured as it is drawn on a line of its own, joined and
kerned, and ordered by UAX #9: from the right where it reads from the right, the
white space at its end at its paragraph's end. A free text annotation in a font that
writes columns (9.7.4.3), where that font draws all of it, is set in columns from
the right instead, each as wide as a line is high.

**What it reads as.** Its codes read back as the text. A font of the appearance's
own, and one of a registered collection, says in a `/ToUnicode` what each code it
draws stands for. A composite font of the document's may say nothing of one — it has
no `/ToUnicode`, or one that leaves out the glyphs letters join into — and the
appearance then names a font of its own, which is that one but for a `/ToUnicode`
that does. Where a reader taking the codes in the order they are drawn would have
something other than the line — it reads from the right, it holds a soft hyphen, a
character is drawn as another — the line is marked content whose `/ActualText` is
the line (14.9.4).

## Rich text

Text whose elements say how they look (12.7.3.4) is shown as they do, over a default
style, `/DS`, and over what the `/DA` and the `/Q` beside it have for what neither says:
the font, the size, the colour and the edge. It is in the box that plain text would be in
and is cut at that box's edges; what is cut is still in the text that the look reads as. A
[caption](#a-lines-caption), which has no box, is in lines of its own.

**Who lays it out.** The core crate reads no markup. An editor is given somebody who does
(`RichTexts`), as it is given faces: it hands over the text and what is beside it, and is
handed a page as large as the box, or as the lines where they are to be their own, which
it draws as its look's own content, the page's fonts and pictures with it. The facade's
editors have the one that lays out markup in a box
(`crates/tinker-pdf/src/rich_text/set.rs`): the reader, the cascade, the layout and
the painter that an EPUB's chapter goes through and no others, so what those have beyond
12.7.3.4 — a list, a table, a rule of a `<style>` — a look has too. Nothing that the text
names is fetched, and a link in it is its words.

**Which font draws it.** Each piece of text is in the first of these that has it:

1. **A font of the form's**, of the family asked for, which 12.7.3.4 has looked for first:
   one in `/DR` whose `/FontFamily`, or whose name without the part that says its style,
   is that family, the nearest to the width, the slope and the weight that are asked for.
   It is drawn from the program that the file embeds, by the glyphs that the font's own
   codes have. One whose program is not in the file has nothing to lend.
2. **The face that the family is in this build**, as in a book: a standard one, or one of
   the bundled ones.
3. **The standard text face nearest to it** by its name.
4. **A face the editor was given**, as for [plain text](#text).

**A size of nought** in the `/DA`, for text that says none of its own, is the largest whole
size from twelve down to four at which all of the text is in the box, or no more of it is past
an edge than is at four.

**Where it cannot be shown**, the plain text beside it is drawn as it is without one, and a
`WarningKind::RichText` says why: there is no text in it, it cannot be read or not to its
end, no font at hand has a character of it, or its `/DA` names a font that writes columns.
What is not honoured of one that is shown is said the same way. One that says what the
plain text does and nothing of its looks, as an editor writes one for a plain text, is
drawn as that text.

A text that says nothing of its direction has each paragraph go the way of its first
letter, as plain text does; its lines keep to the edge that `/Q` says all the same.

It reads as it is written: the mark of an item in a list is drawn and is an artifact there
(14.8.2.2), as it is on a book's page.

## Free text

A text box is what its dictionary states (12.5.6.6): its border, its ground, and its
text in the box, which is its [rich text](#rich-text) where it has an `/RC`. Two of the
intents `/IT` can name (Table 174) make it something else.

**A callout** (`FreeTextCallout`) has a line too, `/CL`'s, from the point it is about
to the box, drawn as the border is: at its width and dash, in the text's colour. At the
point is the ending `/LE` names, as large as a line's and filled with `/IC`. A callout
whose border has no width has no line.

**A typewriter's text** (`FreeTextTypeWriter`, which files spell `FreeTextTypewriter`
too) is typed on the page, with nothing round it: the text alone, where a box with no
border has it. An annotation that says nothing of a border has one a unit wide
(12.5.2), and this one has a border only where a `/BS` or a `/Border` is there to ask
for it. Its ground is `/C`, where it has one, and no `/CL` is drawn.

## Rubber stamps

A stamp is an inked frame around its words. The ink is `/C`, and a deep red
where there is none (0.70, 0.10, 0.12); an empty `/C` is no ink, and no stamp.
Nothing is filled, so what is stamped still reads.

With `s` the shorter side of `/Rect` and `t` a twentieth of `s`, no less than
0.75 and no more than 3:

- the frame is a rounded rectangle `t` thick, its middle half of `t` inside
  `/Rect`, its corners' radius a fifth of `s`;
- a second rule a third of `t` thick runs inside it, two `t` inside `/Rect`, its
  corners' radius less by one and a half `t`;
- the words are lettered in the box three and a half `t` inside `/Rect`, on the
  one, two or three lines that make the letters largest — the fewest where two
  ways are as large, and then those whose longest is shortest — each line
  centred.

The words are `/Name`'s: the standard's fourteen names give `APPROVED`, `AS IS`,
`CONFIDENTIAL`, `DEPARTMENTAL`, `DRAFT`, `EXPERIMENTAL`, `EXPIRED`, `FINAL`,
`FOR COMMENT`, `FOR PUBLIC RELEASE`, `NOT APPROVED`,
`NOT FOR PUBLIC RELEASE`, `SOLD` and `TOP SECRET`, and a name of the producer's
own gives its own words. No `/Name` is `Draft` (Table 181).

**An image stamp** — ISO 32000-2's `/IT /StampImage` — is its image: as large
as fits `/Rect` in the image's own proportions, centred, with `/C`, where there
is one, filling `/Rect` behind it. The dictionary has no entry for the image, so
whoever adds the stamp hands it over (`add_image_stamp`). An `/IT` of `StampImage` or
`StampSnapshot` with neither an image nor an appearance says the look was
somewhere this file does not have, and none is drawn.

## Icons

In the square, body in `/C`, outline black with round joins and ends.
Coordinates are in units from its lower left. A line or a mark on the body is as
thick as the outline, and in the colour that contrasts with the body.

**A text note** (Table 172), its body the yellow (1, 0.82, 0) without a `/C`:

| `/Name` | Drawn |
| --- | --- |
| `Note` | a sheet as wide and high as `/Rect` allows, one unit of user space inside it, its outline a twentieth of its height, with two ruled lines at 0.35 and 0.6 of its height, a fifth of its width in from each side, all black whatever the body |
| `Comment` | a speech balloon: a box from (2, 7) to (22, 21) with corners of radius 3, its tail from (11, 7) to (7, 2.5) to (7, 7), and two ruled lines, from 6 to 18 at 16 and from 6 to 14 at 12 |
| `Key` | a key lying on its side: a bow of radius 5 at (7.5, 12) with a hole of radius 2, a blade from 12 to 22 between 11 and 13, and two teeth down to 8, from 16.5 to 18 and from 19.5 to 21 |
| `Help` | a disc of radius 10 at the centre with a question mark two units thick: a hook from (8.5, 15.5) over (12, 19) to (15.5, 15.5), a cubic by (15.5, 12.9) and (12, 12.7) down to (12, 9.5), and a dot at (12, 6) |
| `NewParagraph` | a sheet from (2, 2) to (22, 22) with the end of one paragraph — a line from 5 to 19 at 18.5 and one from 5 to 13 at 15 — an arrowhead from (5, 11.5) to (9, 9.5) to (5, 7.5), and the start of the next, from 11 to 19 at 9.5 and from 5 to 19 at 5 |
| `Paragraph` | the same sheet with a [pilcrow](#the-pilcrow) 14 units high standing at 5, its middle at 12 |
| `Insert` | an insertion mark: (12, 21), (22, 3), (16.5, 3), (12, 11.5), (7.5, 3), (2, 3) |

**A file attachment** (Table 184), its body a steel blue (0.55, 0.70, 0.86)
without a `/C`:

| `/Name` | Drawn |
| --- | --- |
| `PushPin` | a pin standing on its point: a needle from (12, 9) to (12, 1.5), a collar from (5, 9) to (19, 11.5) and a cap from (6.5, 19) to (17.5, 22), their corners of radius 1, and between them a body from (9.5, 11.5) and (14.5, 11.5) to (15.5, 19) and (8.5, 19) |
| `Paperclip` | one wire, 2.6 units thick in black with 1.2 in `/C` along its middle, or black through where `/C` is empty: from (14, 15.5) down to 8, round a half turn of radius 2.5 to (9, 8), up to 17, round a half turn of radius 4 to (17, 17), down to 7, round a half turn of radius 5.5 to (6, 7) and up to 15 |
| `Graph` | three bars 4 units wide standing on 3, at 5.5, 10.5 and 15.5, to 8, 13 and 18, and their two axes, from (3, 21) down to (3, 3) and along to (21, 3) |
| `Tag` | a luggage label: (2, 12), (8, 19), (22, 19), (22, 5), (8, 5), with a hole of radius 1.6 at (7.5, 12) and two ruled lines from 12 to 19 at 14 and at 10 |

**A sound** (Table 185), its body a soft green (0.62, 0.80, 0.62) without a
`/C`:

| `/Name` | Drawn |
| --- | --- |
| `Speaker` | a cone — (2, 9), (7, 9), (13, 3.5), (13, 20.5), (7, 15), (2, 15) — and two quarter circles about (13, 12) to its right, of radius 4 and 8 |
| `Mic` | a capsule from (8.5, 10) to (15.5, 22) with ends of radius 3.5, a cradle of radius 7 hanging from (5, 13) and (19, 13), a stem from (12, 6) to (12, 2.5) and a foot from 8 to 16 |

**A projection** (ISO 32000-2 12.5.6.24), its body the note's yellow: a cube
seen on its corner — (12, 22), (19, 18), (19, 10), (12, 6), (5, 10), (5, 18),
its near corner at (12, 14) with an edge to (5, 18), to (19, 18) and to (12, 6)
— over a dimension line from 5 to 19 at 2.5 with a tick 3 units high at each
end, for the measurement such an annotation carries.

The standard lets a producer name icons of its own. One this document does not
draw is drawn as the entry's default: `Note`, `PushPin`, `Speaker`.

### The pilcrow

A ¶ is drawn in sixteenths of its height from its lower left: two stems, from
3.5 to 4.5 and from 7.5 to 8.5, as high as it is; a bar along their heads, from
3.5 to 9.5 and a sixteenth thick; and a filled bowl on the left of the first, the
left half of a disc of radius 3.5 about (3.5, 12.5). It is nine and a half
sixteenths of its height wide, and its middle is the middle of that.

## A pop-up's window

12.5.6.14 has a pop-up show its parent's text in a window, and says it "shall
have no appearance stream" of its own. So the window is a look with nowhere to
be written: `synthesize` draws it, `add_popup_window` puts it in a file as a form
for whoever shows an open pop-up or prints one, and no `/AP` is ever added to
the annotation.

`/Rect` is the window. `/T`, `/M`, `/Contents` and `/C` are its parent's, which
Table 183 has override its own, all four of them; a pop-up with no `/Parent`
shows its own, and a pop-up is no pop-up's parent. The title bar runs along the
top, sixteen units high or a third of the window where that is less, filled with
`/C` — the note's yellow without one, white where it is empty — with the title
at its left and the date at its right, each one line, 0.6 of the bar high, its
capitals in the bar's middle, and in the colour that contrasts. The title is cut
where the bar's text ends, four units in from the window's side; the date is left
out where it, the title and a space as wide as the text is high do not go side
by side. A date string (7.9.4) is written as `2026-01-31 09:30`, as far as it
goes and in its own time zone, and any other `/M` as it stands, which 12.5.2 has
a reader show. The rest is white with the text in black, nine units high, four
units in from the sides and from the bar, and cut where the window ends. A line
one unit thick frames the window and another is the lowest unit of the bar, both
in the bar's colour at half its brightness.

A parent that has an `/RC` has the window show that (Table 170), as
[rich text](#rich-text) over black letters nine units high, in the room that is
four units in from the sides and from the bar and ends at the line that frames the
window. It is a form XObject of its own in the window's look, so that the fonts of
the page it is laid out on do not stand in the way of the title's.

## A redaction

A redaction has two looks, because 12.5.6.23 gives it two lives. A region is
each of `/QuadPoints`, or `/Rect` where there is none.

**The mark** is its normal appearance: what a reviewer sees while the content is
still there. Each region is outlined just inside its edges in `/C`, a red (0.85,
0.10, 0.10) without one, a unit thick or a tenth of the region's shorter side
where that is less, and crossed by both diagonals at half that. Nothing is
filled, so what would be removed can still be read.

**The overlay** is its rollover appearance, and what is left when the redaction
is applied: `/RO`, its origin at the lower left of `/Rect`, where there is one;
otherwise each region filled with `/IC` — left transparent without one — with
`/OverlayText` over it in `/DA`'s font, size and colour. A redaction with no
`/DA` of its own has its text in the colour that contrasts with the fill. The
text is set along the region's own baseline, the right way up whichever way the
corners are given, aligned by `/Q`, its first line at the top, and cut where the
region ends. A size of zero, which no `/DA` is too, is the largest whole size
from twelve down to four at which every line fits. Under `/Repeat` the text is
written again after a space until it fills the line, and the lines until they
fill the region; its size is the one at which it fits once. No more than 65 536
characters are written over all of the regions, a page of small print several
times over, since how often a text goes into a region is a ratio of two numbers
and not the size of anything in the file.

## A watermark

`/Contents`, along the diagonal of `/Rect` from its lower left to its upper
right, centred on its middle, in `/C` or a light grey (0.75) without one, an
empty `/C` drawing nothing. The lines are the text's own, centred on each other,
the blank ones at its head and its foot left out. The size is the largest at
which the lines' rectangle, turned with them, lies inside `/Rect`. `/FixedPrint`
says where a printer puts the annotation on its sheet and not what it looks like,
so it changes nothing here. A watermark with no text has no look.

## Posters

A poster stands where a medium would play: a ground, a border just inside its
edges, and in the middle the medium's own picture or a mark that says what plays
there.

- **The ground** is `/Rect` filled with `/C`, a dark slate (0.20, 0.22, 0.26)
  without one; an empty `/C` fills nothing.
- **The border** is black, at the width and the dash `/BS` or `/Border` gives,
  one unit and solid without either.
- **The mark** is in the middle, in a square half the shorter side of `/Rect`,
  and in one colour, the one that contrasts with the ground. *Play* is a ring of
  radius 10 at the square's centre and a filled triangle (8.5, 6), (8.5, 18),
  (18.5, 12). *Speaker* is the sound icon's, its cone filled. *Cube* is the
  projection's, in outline, without its dimension line and 2 units lower, so
  that it is in the middle.

What the dictionary has turned — a movie's `/Rotate`, clockwise, a screen's
`/R`, counter-clockwise — turns the picture and the mark, and not the box.

- **A movie** (12.5.6.17): the image its movie dictionary's `/Poster` is (13.4),
  as large as fits inside the border in `/Aspect`'s proportions, or in its own
  where there is no `/Aspect`. `true` asks for a still out of the movie file,
  which no look can read, and `false`, the default, for none: both are the play
  mark.
- **A screen** (12.5.6.18): `/MK`'s `/BG` is the ground before `/C`, and its
  `/BC` the border. Its `/I`, "the icon used in generating the appearance", is
  drawn as `/IF` fits it: scaled always, only when it is too large, only when it
  is too small or never (`/SW`), in proportion or not (`/S`), what is left over
  at its left and under it `/A`'s shares, and over the border too where `/FB`
  says so. The icon is then the look: no ground and no border is drawn that `/BG`,
  `/C` and `/BC` give no colour. Without an `/I`, the play mark.
- **A 3D artwork** (13.6.2): the cube, in the middle of its view box (`/3DB`), on
  the background of the view it opens with — `/3DV`, or the artwork's own `/DV`,
  or the first of its `/VA` — where that view has a `/BG`: over the view box, or
  over all of `/Rect` where `/EA` says so.
- **Rich media** (ISO 32000-2 13.7.2): the mark of its configuration, the one its
  activation names or the first: play for `Video` and `Flash`, the speaker for
  `Sound`, the cube for `3D`, on the background of the view its activation names
  or the first of its views. A configuration with no `/Subtype` is what its first
  instance is, by that one's `/Subtype` or by the media type of its asset
  (`audio/`, `model/`), and play where nothing says.

## A printer's mark

14.11.3's two named marks, by `/MN`. A mark is ink on the sheet and not an icon,
so its colour is the press's and `/C` is not read:

- **`RegistrationTarget`**, and a mark with no `/MN`: in the square, a ring of
  radius 8 about its centre and a cross through it from edge to edge, a hundredth
  of the square thick and no thinner than 0.25, in the `All` colorant
  (8.6.6.4), so that every plate carries it.
- **`ColorBar`**: `/Rect` divided along its longer side, from the left or from
  the top, into eleven equal patches in process colours: cyan, magenta, yellow,
  black; magenta with yellow, cyan with yellow, cyan with magenta; the three
  together; black at three quarters, a half and a quarter.

Any other name is a mark this document has no picture of, and is lettered: its
words on one line, as large as `/Rect` allows, in the `All` colorant.

## Borders

**Cloudy** (`/BE`, Table 167). A cloud is the shape and a disc at each of a row
of points along its outline, taken together, and its border goes round the two:
the arcs of the discs' circles that are outside the shape and outside every
other disc.

- **The discs** have a radius of five times the intensity `/I`, and no more than
  a quarter of the shorter side of `/Rect`. An intensity of zero, the default, is
  no cloud, and the border is straight; one outside 0 to 2 is taken as the nearer
  of them.
- **The outline** is the shape's own — `/Rect` less `/RD` for a square and a text
  box, the ellipse inside that for a circle, the vertices for a polygon, or the
  lines of its `/Path` and each of that one's curves as thirty-two — with
  each corner of it, and of a circle's box, brought inside `/Rect` by a disc's
  radius and half the border's width, so that no scallop is cut off.
- **The points** are at each corner, and evenly between one and the next, as few
  as leave no more than one and a half radii between two. A corner less than a
  radius along the outline from the last point's is passed over, so that a line
  drawn freehand has scallops as large as a straight one's. A circle has points at
  its left and its right end, and evenly along its length between them.
- **The bounds.** An outline longer than 4 096 radii has its discs grow until it
  is not. A disc whose centre is within an eighth of a radius of another's is left
  out, so that an outline that runs back over itself has one row of scallops there.

The inside is filled out to the arcs, and the arcs are stroked at the border's
width and dash, which Table 167 has a cloud honour, with round joins. What the
discs enclose that is no part of the shape is not filled, and has a border of its
own.

**Beveled and inset** (`/BS /S /B` and `/I`, Table 166) are embossed as though
lit from the upper left. The border is drawn at its width, and just inside it a
second band of the same width: above and to the left in the light shade, below
and to the right in the dark one, the two meeting on the corners' diagonals; an
inset swaps them. The light shade is the interior half way to white and the dark
half way to black, the interior being the fill, or white where there is none.
On an ellipse the bands meet where it is at forty-five degrees. A border of no
colour or no width has no bands.

**Underline** (`/U`) is one line along the bottom of the box, its middle half
the width above it, in place of the border; what the shape is filled with goes
to the box's edges.

**Rounded corners.** A `/Border` whose first two numbers are both more than zero
rounds a box's corners by quarters of an ellipse of those radii (12.5.2), each no
more than half the side it is on, on the line the border is centred on. A `/BS`
stands in for a `/Border` (12.5.4) and names no radii, so a box with one has
square corners.

A style and a corner are a box's: a square's, a text box's, a poster's, and a
circle's but for the corners. A line, an ink path, a polygon and a polyline have
none, and take only the width and the dash their tables read from `/BS`; so does
a cloud. What is in a box — a text box's text, a poster's picture — is inside the
band, and inside the box whose corners are on a rounded one's arcs.

## A line's caption

`/Cap true` shows `/Contents` along the line proper, or its [rich
text](#rich-text) where the annotation has an `/RC` (Table 175), at the size and in
the colour the annotation's `/DA` says, or nine units high and in the line's colour
where it has none. It reads from left to right whichever way the line was drawn,
and up an upright one. Its lines are the text's own, each centred over the next,
less the blank ones before the first and after the last.

`/CP /Inline`, the default, has them centred on the line's middle — a single
line's capitals, 0.72 of its size high, half above the line and half below — and
the line is not drawn behind them, nor for a quarter of the size to each side.
`/Top` stands the last baseline a quarter of the size above the line's edge, and
the line is whole. A caption with no room in the line, being with those quarters
as long as what the line's endings leave of it, is on top of it too. `/CO` moves
the caption, to the right and up as it reads. The line is broken where the
caption is then: an end of the line that the caption covers is not drawn, and a
caption that is off the line leaves it whole.

A rich caption is as wide as its widest line and as high as all of them, with each
line centred where it says nothing else, and is broken only where it breaks itself.
It stands where a plain one does by the largest letters of its first line and of its
last: about the line, the capitals of the first are as far over it as the baseline of
the last is under; on top of it, that baseline is a quarter of the last's size above
the edge; and the line is clear for a quarter of the first's size to each side. One
that says what `/Contents` does in the style of the `/DA` is where that is.

## A dimension's caption

A polyline whose `/IT` is `/PolyLineDimension` and a polygon whose `/IT` is
`/PolygonDimension` are on a drawing to show what they measure, and show their
`/Contents` or their `/RC`; Table 178 has no entry that turns it off. The words
are set as a line's caption is, at the size and in the colour of the annotation's
`/DA`, or nine units high where it has none: in the outline's colour, and over a
polygon's interior in black or in white, as the contrast rule has it. The outline
is whole behind them.

A polyline's stand on top of its longest side, the one whose ends are the
farthest apart, and of several as long the first: the last baseline a quarter of
the size above the side's edge, over the middle of its ends, reading as a line's
caption does. Over a side that is curved they stand as much higher as the curve,
under the words and for a quarter of the size to each side of them, rises over the
line that joins its ends.

A polygon's are level, each line centred over the next, and stand in the middle of
the shape: on the level of its centre of area, half above it and half below, in the
middle of the widest part of the shape there is on that level. A shape that crosses
itself so that it has no such centre within its own height has them half way up.

A line that is a dimension, `/IT /LineDimension`, shows its caption where any line
does, which `/Cap` says.

## A caret's paragraph symbol

`/Sy /P` draws a [pilcrow](#the-pilcrow) beside the caret, in its colour, in the
upper right quarter of the caret's box: its foot at half the box's height, nine
tenths of the quarter high, or nine tenths of its width wide where that is less,
and in the middle of its width.

## A field's widget

A widget (12.5.6.19) shows its field: its value, its state, what a button says.
The [form filler](../features/forms.md) draws it when the field is made or its
value is set, and draws it in the box this section has.

**The box** is as large as `/Rect`, from the origin. `/MK`'s `/R` turns what is
in it, by quarters and counter-clockwise: it is laid out in the box as it then
stands, which an odd number of quarters has as wide as `/Rect` is high, and the
form's `/Matrix` turns that. The ground is `/MK`'s `/BG` over all of the box, and
the border its `/BC` at the width, the dash and in the style `/BS` or `/Border`
gives, one unit and solid without either, just inside the edges, its
[bands](#borders) in it. A radio button's are the largest circle in the box and a
ring just inside that. Without the colour there is neither: `/BS` alone draws
nothing. A colour is written as the `g`, `rg` or `k` that its one, three or four
numbers are of. A field shows its value whatever its widget says of the look of it,
so what is not as its table has it be is here as though it were not said, where any
other look is then not drawn.

**What is in it.** Text stands two units in from the edges, or twice as far as the
border and its bands go where that is more, and is clipped there. A mark, a check
box's tick or a radio button's dot, is anywhere inside the border, in the colour of
the field's `/DA`; a check box or a radio button whose widget says neither a ground
nor a border has a black frame, so that one that is off still shows where it is. One
whose border is said to have no width has none: it stands in a box the page has.

**A push button's face** is `/MK`'s `/CA`, set as the field's `/DA` says, and its
`/I`, as `/TP` has the one beside the other. An icon is drawn as `/IF` fits it, as a
[screen's](#posters) is, inside the border or, by `/FB`, in all of the box.

- Below the icon and above it, the caption has a strip as high as its lines, 1.15 of
  the size each, at the foot or the head of the room text has; to its right and its
  left, a column as wide as its longest line there, and two units between the two.
  The icon has the rest of its own room.
- On the icon, or alone, the caption has all of the room text has, as an icon alone
  has all of its own.
- Its lines are where `/CA` breaks them, each in the middle and all of them in the
  middle together by the height of their capitals; one longer than its room begins
  where that does. In a font that writes columns, the columns are from the right.
- A `/DA` that leaves the size open has it be the largest that fits, a line by itself
  to its capitals, from one to twelve units, and beside an icon in no more than half
  of the room.

**A list box** has its options in rows, each 1.15 of the size high, from the one its
`/TI` says is the first at the head of the room text has, for as far as that goes: the
last is cut off by its foot. An option stands 0.85 of the size below the top of its row,
and along it where `/Q` has it.

- A row goes from one side of the border to the other. That of an option that is
  selected is a band, a quarter of the way from the ground, or from white without one,
  to the colour of the text, or to black where that is no colour of a device's.
- A `/DA` that leaves the size open has it be the largest that all the options fit
  across at, from one to twelve units, so a list is as large wherever it is scrolled to.
- In a font that writes columns, the rows are columns, from the right.

**A value of several lines**, a Multiline field's (12.7.4.3 Table 228), is broken as an
annotation's [text](#text) is, at its own breaks and where a line is longer than the room
text has. The lines are in rows as those of a list are, from the head of that room; all of
them are written, and the box cuts off what is past its foot. A field of one line shows its
value up to the first break.

- A `/DA` that leaves the size open has it be one, from one to twelve units, at which there
  is room for all of the value: the largest at which there is for its own lines, and half a
  unit less until there is for those they are broken into.

**Rich text** (12.7.4.3 Table 228) is set as an annotation's [is](#rich-text), over the
field's `/DS`, its `/DA` and its `/Q`, in the room that a value has. In a field of several
lines it is at the head of that room. One of a single line shows the first, which the end of
a paragraph, a `<br>` or a line feed that is kept ends; it is broken nowhere, and the
baseline of its largest letters is where a value of their size has its own.

- A `/DA` that leaves the size open, for a text that says none itself, has it be the largest
  at which all of the text is in the room, or at which the line goes across it: from twelve
  units, and for a line from no more than the size whose capitals are as high as the room,
  by halves down to one.
- One that says what the value does, in the style that the `/DA` has, is drawn as the value.
  So is one in a comb, or in a field whose `/DA` names a font that writes columns, and one
  that cannot be set, which the document says of the field.

**A comb** (12.7.4.3 Table 228) has its cells over all of the width of the box, as wide as
one another and as many as `/MaxLen` says, so they are where a form has printed them. A
character stands in the middle of its cell, as high as a value of one line does, and is
clipped by the border rather than by the room text has.

- A value that is shorter than the comb begins in the first of its cells, or by `/Q` has
  as many free before it as behind it, or ends in the last.
- A `/DA` that leaves the size open has the widest character fit its cell.

**A password** is drawn as an asterisk for each of its characters.

## What has no look

- **`Widget`** (12.5.6.19), from the annotation alone: it would say something
  about the field that the field does not.
- **`TrapNet`** (12.5.6.21). A trap network's appearance *is* its traps —
  14.11.6.2: a form "containing graphics objects for painting the required
  traps" — worked out from the colours that meet on the page and the inks they
  print in, and printed last, over everything. Nothing in the dictionary says
  what they are, and any picture put there instead would be ink on the sheet.
  Making the traps is [ROADMAP](../ROADMAP.md) FO-24.

`Link` draws none either, by 12.5.6.5's own convention: a link's appearance is
the border it does not have.

## Verification

- **Geometry.** Each look's test computes, from this document's numbers and the
  dictionary's entries, where its paths and its colours are, and reads the
  appearance and the rendered page against them.
- **Goldens.** Each family of looks is one page in
  `crates/tinker-pdf/tests/surface_goldens.rs`, held byte for byte in the
  default and `bundled-fonts` builds, and listed there as unreviewed until a
  person reads it against this document (H-66). Text on them is set in the
  tests' own face, which the page's form names, so both builds draw the same
  page.
- **Rich text** is held to the same XHTML laid out in the same box, pixel for pixel and
  by what the two read as (`crates/tinker-pdf/tests/rich_text.rs`), in the default and
  `bundled-fonts` builds.
- **Hostile dictionaries.** Every look goes through the synthesis proptest and
  the `annotation_appearance` fuzz target: no panic, nothing a lexer would
  refuse, and no output that grows with a number rather than with the input
  beyond the bounds stated above.
