# Form-field detection on flat forms

A flat form is a page to be filled in by hand: its boxes, its lines to write on
and its squares to tick are drawn on the page, and the file has no field for any
of them. This design finds those places from what the page draws, says what each
one asks for from the text beside it, and has the editor make a field of each
(ROADMAP row AN-25). Everything it answers is inferred from ink. Nothing in the
file says that a rectangle is there to be written in, so what counts as such a
place is stated here with the reason for each threshold, and how often it has to
be right is stated as a floor that generated forms are held to.

## Scope

- **Candidates** (AN-25.2): the places a page leaves to be written in, by kind:
  a box, a line to write on, a comb (a run of equal cells, a character in each)
  and a square to tick. They are read from the paths the page draws, and from
  the characters some forms draw the same things with.
- **What is no such place**: the cells of a table, frames, separators, underlined
  words, charts, and a place that has a field already.
- **Labels** (AN-25.3): the text that says what a place is for, found by where it
  stands and by the inferred reading order of the page
  ([reading-order](reading-order.md)), and a name made from it.
- **Fields** (AN-25.4): a text field, a comb with its length, or a check box for
  each place, made by the editor.
- `tpdf forms detect`, the speed row and the fingerprint (AN-25.5).

## Non-goals

- **Scanned forms.** A scan is an image, and its lines are pixels. Nothing here
  reads one.
- **What a value should be.** A date, an amount and a signature are each written
  in a text field. A label that says "Date" is a label, not a format.
- **Radio buttons.** A circle is no box here, and that only one of several
  squares may be ticked is said in words where it is said at all: each square is
  a check box by itself.
- **Values already written.** A place with something in it is not empty, and is
  not reported. Reading it is [`Page::text`](structured-text.md)'s work.
- **Probabilities.** A place is reported or it is not. There is no calibration
  data that would make a number beside it honest.
- **A field without being asked.** Detection changes nothing. The caller hands
  back the places it wants made into fields.

## Design

### What is read

The page is read twice: once for its text and its images, as an untagged reader
sees them ([reading-order](reading-order.md)), and once for its paths
([vector-data](vector-data.md)), each path with the paint, the clip and the
scopes it was painted under. What is in a hidden layer, what a soft mask is made
of, what a clip or the crop box cuts away and what a Type 3 glyph paints is not a
line of the page. Annotations are not read for ink: a widget's own border is the
field that is there already.

### The way the page is read

A form may be turned by `/Rotate`, set sideways by its content, or written down
the page in columns. So the page is first brought into one frame. Each printed
character votes for the quarter turn its line runs in, a horizontal line's from
its glyphs' left edge to their right one and a vertical line's from their top
down; the turn with the most votes is the page's, and a page without text is
taken the way `/Rotate` shows it. In the frame, lines run to the right and follow
each other downwards. Lengths in it are points on paper: `/UserUnit` is applied.
What is found is carried back to default user space, which for a quarter turn
changes signs and order and rounds nothing.

A page on which most lines read right to left is read from the right: *before*
is to the right of a place there, and *after* to its left.

An **em** below is the median size of the page's printed characters, or 10
points on a page that has none. Distances between a place and its label are in
ems, because a typesetter chooses them by the text. The size of a place is in
points, because a hand or a pen does not get smaller with the text.

### Lines, grounds and marks

Each path is taken apart into its subpaths, and what each of them paints is one
of three things:

- **A line**: a straight piece of a stroke that leans no more than half a point
  over its length, or a filled rectangle, its ends mitred or not; no thicker than
  4 points either way, since a comb's cell and a square to tick are wider and a
  bar is no rule. One that is less than half as long again as it is thick is a dot,
  which may belong to a line of either axis.
- **A ground**: a filled rectangle that is larger.
- **A mark**: anything else, such as a curve, a slanted stroke or a filled
  shape.

A border drawn as one filled ring, a rectangle inside another in one path, is its
four lines. A rectangle with rounded corners is a rectangle.

Paint shows only against what it lies on. The colour of a point of the page is
that of the last ground over it, white where there is none, and a line or a
ground less than two hundredths away from what is around it in every channel is
not seen: this is what tells a white box on a tinted panel, which is a place to
write, from a white patch on white paper, which is nothing. A line that a later
ground covers is not seen either.

Lines along one axis whose ink touches, or which are within half a point of each
other, are one line, as where two cells each draw the border between them.
Pieces that follow each other with no more than three quarters of a point
between them are one piece, and so is a row of dots.

### Boxes

Lines that meet, to within a point and half their width, make up a net. Its
positions along both axes divide it into slots; two slots with no line for nine
tenths of the side between them are one, and slots open to the outside of the net
are no box. What is left as a rectangle is a **box**, and its place is what is
inside its lines. So a box is the same box whether it was drawn as one stroked
rectangle, as four lines, as four thin filled rectangles, or by a form XObject.

Some tables have no line at their left and their right end. Where the flat lines of
a net all end together, and no upright line stands within 12 points of that end,
the net is closed there. Lines that do no more than cross would make boxes in this
way too, so a box closed by nothing is a place only in a grid that has text.

A ground that is seen on all four sides, and has no lines round it, is a box as
well. Upright lines that run across it from its foot to its head part it into boxes,
and with those the flat lines that run from side to side: a strip of tinted columns
is drawn like this. Flat lines alone are lines to write on that stand on a panel. A
line that lies along a side of a ground is that side of it.

A panel is bounded by its colour as well as a box is, so a ground that stands by
itself, with none of its own colour within 4 points of it, is a place only where a
text names it, or where it follows a place that a text names. Two or more grounds
that begin on one drawn line, or side by side on one foot, and end at different
distances from it are the bars of a chart. An empty box, a ground or as small as a
square to tick, is a **sample** of a colour rather than a place where it is filled
with the colour of such a bar, or where the empty box of its size next to it is
filled with another colour and none next to it with the same.

A box is **empty** when it has nothing in it: no character that is printed, no
image, no mark, no other box, no line but the ticks of a comb, and no ground too
dark to write on (a luminance under 0.6). An image or a mark that reaches past the
box on every side, or a character larger than the box, is what the box and the
page around it are drawn over or stamped with, not what is in it.

| What an empty box is | When |
| --- | --- |
| the cell of a **comb** | it is 6 to 28 points wide, at least 8 high and no wider than 1.6 times its height, and beside it in its row, no further off than half its width, is one of the same size, both to within a tenth |
| a **comb** by itself | ticks from its foot or its head part it into equal cells of that size |
| a **square to tick** | its sides are 5 to 24 points and within a quarter of each other |
| a **place for text** | it is at least 8 points high and 12 wide, and not a frame round the page, both wider and higher than three quarters of it |

A comb ends where the gap between two of its cells is more than a point wider than
the narrowest between any: the cells of a day and those of the month after it are two
combs. Cells that each stand under a heading, no two of them alike, are none: *Yes* and
*No* over two squares name two places. A net open at its top, a line with equal ticks
standing on it, is a comb too. A comb's place is as wide as its cells are from the
middle of one gap to the next, so that each of its characters has the same part of it.

### Tables and forms

Boxes that stand side by side, no more than 4 points apart, are a **grid**. A
table's cells are drawn as a form's boxes are, so what tells them apart is what
is written in them. In a table a column holds values under its heading, and an
empty cell among them is a value that is missing. In a form's grid each text says
what goes in the empty box after it or under it.

The **column** of a box is the boxes over and under it that begin and end where
it does, without a break. A text in it is a **value** unless it heads the column,
or it is the first of its row and the box after it is empty. An empty box in a
grid that has text is a place to write only where

1. no value stands in its column; and
2. something names it: a text before it in its row, with nothing but empty boxes
   between them; the text that heads its column, unless an empty box follows that
   text in its own row, which is then what it names; or, where an empty box heads the
   column, the text of a box over that and at least as wide.

A form may also set each text over the box it is about, row by row. A column whose
texts and empty boxes take turns from the top, a text first, in rows that are all text
or all empty, has no values: each of its texts heads the box under it.

A box may stand in another: a square to tick in the middle of a table's cell. The outer
one, where there is nothing else in it, counts as empty in its grid, and the texts that
would name it name the one inside.

So the empty right-hand column of a page of questions is found, and the rows under
a heading, and the one empty column of an order form; a missing price is not, nor
the empty cells beside a table's section heads, nor the free hours and the corner
of a timetable. A grid with no text in it at all is a grid of empty boxes, and
each of them is a place.

### Boxes with their caption in them

Many forms print what is asked for inside the box, small, at its top. A box whose
only text begins at its top, with no more than a third as much white over it as
under it, and leaves under it a room as high as itself is a place too: the room
under the text. So is a box whose text ends in a colon, or is a sign without a
letter or a digit such as `$`, and leaves three ems after it on its line: the room
after the text. A table whose rows are high and whose cells begin at their top
looks the same but for its heading, so in a grid every text of the box's row, and
every one over it in its column, has to leave that room as well, and the box's own
text names no empty box after it or under it.

### Lines to write on

A line along the text that is part of no box is a place where there is room over
it, at least 0.8 of an em with nothing in it, and the page says that it is written
on, by one of these:

- **a text before it** on its line, no further off than twenty ems, or one after it
  that begins within an em of its end; the line is no higher than the text's middle
  and no lower than a third of an em under its foot, and is an em long or longer;
- **a place before it** on its line, within an em, with nothing between the two but
  a text without a letter or a digit, such as the sign between a day and a month;
- **a text on its beginning** that ends in a colon: the rest of the line is the
  place, and is an em long or longer;
- **a caption under it**, or **a question over it**: one text and no more, that
  begins and ends within the line's length or no more than an em past its ends. A
  caption is no further from it than 0.6 of an em, and its line no longer than
  three quarters of what the page prints. A question ends in a colon or a question
  mark, or the lines under it are two or more, and is no more than two and a half
  ems over it;
- **another such line** over or under it: lines that begin and end together, one
  to three ems apart with nothing between them, are written on together, and one
  line of a run of them is enough to say what they are for. A line with a text close
  before it begins where the text does as well, since the next line of its answer may
  begin under what is asked;
- **a text and another line under it**, turn by turn: two lines that begin together
  with one text between them, which leaves half as much room again over the lower
  line as there is over the text, since a caption stands close under its line and a
  question leaves room to write.

Those with no text on their own line are 1.5 ems long or longer. A line with text
standing on it is an underline or a table's rule, one with a row of several texts
close under it is the head of a table, one that an upright line higher than three ems
stands on is the axis of a chart, and one with none of these is a separator. The place
is the line's length, from the top of the line up to 1.4 ems, or as far as what is over
it leaves.

Shorter lines in a row, equal, and with nothing in the equal gaps between them, which
are no wider than the lines are long to within a tenth, are a comb: three or more that
are drawn, two or more that are single underscores, as in `_ _ _ _`.

### What characters draw

A form typed in a word processor draws the same things with characters. A run of
underscores is a line, a line to write on or a cell of a comb by the same rules.
So is a run of eight dots or more, unless a number after it ends its line, which
is what a table of contents looks like. An empty square of Unicode's (U+2610,
U+25A1, U+25FB, U+25FD, U+2B1C, U+274F to U+2752), or one of Wingdings', which a text
in that face has as a character for private use, is a square to tick.

### Fields that are there

A candidate is dropped where a widget of the page has its centre in it or the
candidate's centre is in the widget, whether the widget is shown or not. Detecting
twice finds nothing the second time.

### Labels

The page's lines are taken in the inferred reading order
([reading-order](reading-order.md)), which cuts a line that runs across a gap
between columns, and is computed in the frame above, so that a turned page has
one too. Each line is cut into **phrases** where white wider than an em, a box
or a line to write on stands in it. A phrase with no letter and no digit names
nothing and is looked past: the sign in a box, the stroke between a day and a
month.

A place is named by the first of these that there is:

1. the caption in its box; or in a grid, the text before it in its row and the
   one that heads its column, both where there are both. The text before it is
   the nearest that has a letter, where one has: what is wanted of *Apples* at
   *12.50* is a number of apples;
2. the text before it on its line, no more than two ems away;
3. the phrase over it, or the caption under a line to write on;
4. the text before it on its line, no more than twenty ems away;
5. what names the place before it, no more than three ems away: the month after
   the day;
6. the text after it that begins within an em of its end: the unit of an amount;
7. what names the place that is over it and begins with it, a line of writing
   away, or the one before it on its line, no more than twenty ems away: the
   next line of an answer.

Nothing may stand between a text and what it names, and of two that are as near
the one that is read later before the place names it. A box with a line of text
in it and nothing else stands for its text. The phrase over a place begins where
it does, within an em, or stands within its width or in the middle of it, and is
no more than 1.2 ems over a box, or two and a half over a line. Of several over
one place it is the one that begins with it, and there is none where no one
does. A phrase that names a place on its own line is over another only where the
two begin together, and is a caption of none.

A text between two lines may be the caption of the upper one or the question
over the lower one, and which is nearer does not say: a line leaves more room
over it than under it. So lines and texts that take turns down the page are read
as one run. Its texts are what is asked for, each over its line, where the first
of them ends in a colon or a question mark. Otherwise they are captions where
each stands as close under its line as the caption of a line by itself does, or
where the last line has one under it and the first has none over it at the
distance the others stand; and each is over its line where they are not.

**The squares to tick** of a row are named together: a row is squares and
phrases on one line, with nothing between any of them and the next. One that
begins with a square has the text of each after it, no more than three ems away.
So has one that begins with a phrase and ends with one: the first phrase asks
the question that the others answer, and stands before each of them, *Married?*
and *Yes*. In a row that begins with a phrase and ends with a square, each is
named by the phrase before it, or, where several follow one phrase, by that and
by the **head** over each: the phrase over it, or over the square that is over
it in its column. A square with no phrase in its row is named by its head alone,
and one without a head by a text over it or before it, as any other place is.

A label that was broken over several lines is read whole. The line over a
phrase, or under it, is of one text with it where it is in the same box, in the
same size, no more than 0.4 of an em of white away and in line with it at either
end or in the middle; where it names nothing by itself; and where the upper of
the two did not end there: with a colon, with its sentence, or with room left
for the first word of the lower. The break stands for a space in a script that
sets one between words, and a hyphen that it put in a word is left out. A label
is given as it is printed, without the colon at its end, and cut at a word where
it is longer than 256 characters. A place that nothing names is reported without
one.

Places are listed in rows down the page, each row in the direction the page is
read: the order in which `/Tabs` `/R` has a reader visit them (12.5.1).

### Names

A field's name is its label in lower case, each run of what is no letter, digit
or combining mark written as one `_`, none at either end, cut at the last of
them within 40 characters. A character that is not seen, a joiner or a soft
hyphen, is left out. So it holds no full stop, which would make a group of it
(ISO 32000-1 12.7.3.2), nothing that a script, a spreadsheet or a web form reads
as its own, and the letters of whatever script the form is in. A place without a
label is `text` or `check`. A name that is taken, by another place of the page
or by a field or a group of fields at the root of the document's form, is
followed by `_2`, `_3` and so on. When the field is made something else may have
the name by then, as a field of another page that asks the same: it has the next
number that is free, and not a number after the one it has. A caller may give a
place any other name, in a group as well, and that is numbered in the group.

### Fields

`create_fields(&mut editor, page, &fields)` makes them, all or none, through
`DocumentEditor::add_fields`:

| Place | Field |
| --- | --- |
| for text | a text field, multiline where the box is two and a half ems high or higher |
| a comb | a text field with `COMB` and a `/MaxLen` of its cells, its rectangle set so that each cell's part of it is the cell |
| a square | a check box whose border has no width, so that no second frame is drawn in the printed one |

What is written in a field runs the way the page is read: its widget has that turn
in its `/MK` `/R` (12.5.6.19 Table 189). On a form that is written down the page the
characters lie on their sides, since a field is made in Helvetica, which has no
vertical writing.

### How it is measured, and the floor

`form_detection.rs` generates flat forms and knows what it put on them. A sheet is
a list of shapes and texts in the frame above, with no word about how they are
drawn. There is one of boxes and combs, one of lines and squares, one of grids and
one of what is no place, and each of them is drawn once in every combination of
these:

- **construction**: a box as one stroked rectangle, as four lines, as four thin
  filled rectangles, inside a form XObject, as a light ground on a tinted one, or
  with rounded corners;
- **turn**: none, a quarter, a half or three quarters;
- **script**: left to right, right to left, or down the page.

The crop box begins at zero on some and not on others, `/UserUnit` is 1 on some and
2 on others, and sizes and distances vary from form to form. The sheets have every
kind of place this design names, in the arrangements it names, and beside them what
is no place: tables with values missing and with section heads, a timetable, a
table with horizontal rules alone, headings over page-wide rules, separators, a
frame with a title, a notice in a box, a panel, underlined words, a contents list,
a chart with its keys, a picture, samples of colours, boxes that are hidden, clipped
away, outside the crop box or white on white, and places that have a field.

A place is **found** when a detected field is of its kind, a comb with its number
of cells, and each edge of its rectangle is within two points of the place's. A
line to write on has no top of its own: there the field ends under what is printed
over the line, and no less than 0.8 of an em above it. Of several fields on one
place, one is counted. **Recall** is how many of the places were found, and
**precision** how many of the detected fields found one. A **label** is right when
its text is the text that the form has for that place.

**The floor is 95 in 100 for recall, for precision and for labels**: over all the
forms together, over the forms of each construction, of each turn, of each script
and of each sheet, and over the places of each kind. On every form by itself it is
90 in 100. Of each sort of thing that is no place, no more than 5 in 100 may be
taken for one.

The number follows from the set. One construction of six, one turn of four, one
script of three and one kind of four is each more than a twentieth of what it is
counted among, so a floor of 95 cannot be met by a detection that misses any of
them altogether, and a single place misjudged for a reason of its own is what it
allows. What is no place is counted by its sort, since a contents list that is
taken for a form would be lost among so many places that are found. A detection
that does not reach the floor is not finished: the floor is not a measurement, and
does not move to meet one.

What the set comes to is computed by the test on every run. It is no proof about
forms other people drew: those differ in ways that a generator does not think of,
which is why every rule above is stated with its reason and none was fitted to the
set.

### Bounds

A page draws at most `MAX_TABLE_RULES` lines, and as many grounds, marks and
images, that are read: a page past any of these is not read for fields, and its
answer says so, as [table-reconstruction](table-reconstruction.md) has it. The nets
of a page are divided into no more than four times as many slots, which is a sheet of
millimetre paper: a net that would go past it has no boxes, and the answer says that
too. What lies over a point and what stands next to a box are asked of an index of
rectangles, not of every one of them, so what a page costs grows little faster than
what it draws.

## Milestones

1. **AN-25.2, candidates.** Exit: `form_detection.rs` `candidates_are_found`: the
   places of the generated forms are found with recall and precision at or above
   the floor.
2. **AN-25.3, labels.** Exit: `form_detection.rs` `labels_name_their_fields`: the
   labels of the generated forms are right at or above the floor, and each name is
   the one its label makes, safe and used once.
3. **AN-25.4, fields.** Exit: `form_detection.rs` `detected_fields_meet_the_floor`:
   the fields made of what was detected, read back from the saved document, meet
   the floor against the places the forms have, and every one of them fills.
4. **AN-25.5, the surface.** Exit: `tools/tpdf/src/forms.rs`
   `forms_detect_prints_what_the_facade_finds` over the fixtures of `testdata/`;
   the analysis group of the benchmark set detects the fields of generated forms;
   and `determinism.rs` `a_detected_form_is_stable_across_targets`, the
   fingerprint of one form's fields, holds on every target in the roster.

## Dependencies

- **[vector-data](vector-data.md)**: the paths, their paints, clips and scopes.
- **`observe.rs`** and **[reading-order](reading-order.md)**: the text, the images
  and the order they are read in.
- **`DocumentEditor::add_fields`** and `/MK` `/R` in the look of a field
  ([forms](../features/forms.md)).

## Risks

| Risk | Mitigation |
| --- | --- |
| **A box that is there for its looks is taken for a place.** | Nothing is made of a detection until the caller asks for it, and each place carries its rectangle and its label, so a caller can show them first. The set has frames, notices, panels, charts and pictures, and a floor for each |
| The generator and the detector share one idea of what a form looks like | Each arrangement is stated here in words, a sheet says nothing of how its shapes are drawn, and what the page has is what the generator put on it, never what was read back |
| A table's empty column is taken for a form's | It is one, by this design: a column with a heading and nothing under it is what an order form has. What a table leaves empty here and there is told apart by the values around it, which the set holds |
| Squared paper, a crossword or a calendar is a page of combs and boxes | They are, and are reported: nothing on the page tells them from a form's |
| A page of tens of thousands of lines costs more than a page | The caps above, and an index in place of comparing every pair |
| A label far from its place, or one that a text on the other side names better | The order of the rules is stated, and a wrong name is a name: the field is still where it belongs |
