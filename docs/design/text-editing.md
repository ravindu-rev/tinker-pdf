# Text editing

An edit to a page object ([page-objects](page-objects.md)) shows other text in
the place of one run, and what follows it stays where it was however long the
new text is. This design edits a **paragraph** (ROADMAP row ED-02): the lines a
page shows are read as one text, a caller says what the text is to be, and what
changed is set again in the paragraph's own fonts, broken into lines inside the
paragraph's own box, aligned as it was, and written back where the old text
stood. What did not change keeps its glyphs, and where it does not move its
bytes; the structure tree goes on claiming the words it claimed.

Everything here stands on what other rows built: the page's objects, their
spans, their writer and their splice (ED-01), a text set in a run's style with
the faces that show what its font lacks (ED-03), the subset extended by glyphs
of its source (FT-11), the page's lines grouped into blocks (FT-30), the shaper
and the bidi algorithm, and UAX #14, which the layout crate breaks its lines by.
There is no second one of any of these.

## Scope

- **Reading paragraphs**: what an element of the structure tree claims (ED-02.2),
  or on a page no tree claims the lines the region segmentation groups
  (ED-02.3), with the text, the lines, the runs, the fonts, the `/MCID`s and the
  `/ActualText`s; and its box, its leading, its word spacing and its alignment
  (ED-02.4).
- **New text in the paragraph's font**: shaped, shown by the codes the font has
  or is given (ED-02.5), out of a subset extended from its source where it lacks
  a glyph (ED-02.6), and in another face where it can be shown no other way
  (ED-02.7).
- **Reflow** inside the box, justified where the paragraph is (ED-02.8,
  ED-02.9), written back so that the marked content and the structure hold
  (ED-02.10).
- **Every direction**: left to right, right to left and the two mixed
  (ED-02.11), and down a column (ED-02.12).
- **Refusal** of what does not fit, with nothing changed (ED-02.13).
- The surface, the fuzz target, the speed row and the fingerprint (ED-02.14 to
  ED-02.16).

## Non-goals

- **What is drawn beside the text**: an underline, a highlight, a picture in a
  line, a rule of a formula, the rectangle of a link's annotation. None of it is
  text, nothing in the file says that it belongs to the words over it, and it
  stays where it is. `Edit::Matrix` and `Edit::Remove` move it and take it off.
- **Text flowing between boxes.** A paragraph that goes on in another column or on
  another page is a paragraph in each: what one takes on or gives up never moves a
  line of the other.
- **Another setting.** The font, the size, the colour, the leading and the
  alignment are read and kept. A run's font and colour are ED-01's edits.
- **Hyphenation.** A line breaks inside a word where the text has a soft hyphen or
  a hyphen, and nowhere else. A dictionary would hyphenate a document that its
  producer did not.
- **The bindings.** The surface is of values, so it crosses, and the generator of
  the projections writes it for each ([bindings-write](bindings-write.md)).

## Design

### What a paragraph is

A paragraph is a text whose lines one box holds. It is found in one of two ways,
and is the same thing afterwards.

**On a page a structure tree claims**, it is what one element claims of the text
one stream draws: the page's own content or, by an `/MCR` whose `/Stm` names it, a
form's (14.7.4.2). The element is a `P` or any other that holds text of its own: a
heading, a list item's label or body, a table's cell, a caption. Its text is what it
claims itself and what the elements inside it that stand in a line of it claim
(14.8.4.4: `Span`, `Quote`, `Link`, `Reference`, `Code`, `Em`, `Strong` and their
like, and whatever else a paragraph or a heading holds), in the order of the tree. A
note, a figure, a formula, a form field, a warichu and the annotation over a ruby are
apart from its lines, and their text is a paragraph of their own.

**Where no element claims the text**, its lines say it, and they say it of the text of
an element that only groups others too, a `Sect` or a `Div`. A page may have both, some
of its text tagged and some not: the paragraphs of the tree come first, and the rest is
grouped in three steps.

1. The page's text is in **blocks**, those of the region segmentation
   ([reading-order](reading-order.md)): a column is a region, so no block spans two, a
   wide step down or another size begins another block, and a cell of a table is a block
   of its own. The segmentation has all of the page's text as it is drawn, whatever is
   stated in its place, and what artifacts draw and the tree claims among it, since what
   stands beside a line says where its column ends.
2. The lines of a block are cut where a **column** goes down between two parts of them,
   as between a list's labels and its items, two fields side by side, and columns too
   short for the segmentation to tell. A space says so by itself where it is 2.75 ems
   wider than one between two words. One a quarter of an em wider says so where the line
   above or the one below has an edge at either end of it and neither goes on over it;
   and one three quarters of an em wider where they say nothing, but not in a line that
   fills the box as one of them does, whose spaces are stretched. How wide a space
   between two words is is the font's to say, or two of them, as a typewriter ends a
   sentence. A part of a line is in the column of the lines over it where it stands
   under that column alone, nothing else of its line does, and the two are of one size.
3. A column is divided into **paragraphs**. Another one begins:

   - after a step down a quarter wider than those beside it;
   - after a line that had room for the word that begins the next one, with a space
     before it and a tenth of an em to spare. The word goes to the first space, or to
     where a line may end beside an ideograph (UAX #14): not everything that sets text
     ends a line after a hyphen. The room is behind a line that stands by its beginning,
     before one that stands by its end, and on both sides of one in the middle;
   - with the next item of a list, told by the mark, the number or the letter that
     stands before it, in its line or in the column beside it;
   - where a line begins half an em further in or out than the one over it, which is an
     indent. But the first line of a paragraph may itself stand in or out from the
     others, so the second one begins no paragraph by standing further in, unless the
     third goes back out: then the first was a paragraph by itself.

They come in the order the segmentation reads the first glyph of each. A glyph is found
in the segmentation's blocks by its em box, which both have from one interpretation's
arithmetic, bit for bit; one that says nothing is in no block, and goes with the one
before it in its run, or with the text beside the run where nothing in that says
anything.

Either way the glyphs of the runs are put on **lines** by where they are drawn. A line
is what stands along one baseline, by the rule a placeholder is looked for by: `Ts`
moves no baseline, half an em off that of the largest of its glyphs is still on it, and
a glyph drawn over another is on another line. Runs drawn out of order, or a line drawn
in several pieces, come to the same lines. Lines follow one another from the top of the
text down, a column of vertical text from right to left.

**One box.** Glyphs whose baseline turns from the others', or that go on back above the
lowest line and more than an em beside all of them, are of another box: a `P` that runs
from the foot of one column to the head of the next is two paragraphs.

A run belongs to a paragraph by its glyphs and not whole, since one `TJ` may show
the cells of two columns. What another paragraph or nothing claims of it stays. A run
that a layer hides (8.11.3.2) is of no paragraph with one that is seen, or that another
layer hides: a page in two languages has the lines of one over those of the other.

### What it reads as

A line reads as extraction reads it (ruling 14): its glyphs as they stand, marks with
their letters, with a space where the glyphs stand apart as far as extraction has a
space from. Down a column it has none, however far apart they stand: a column is filled
by what stands between its characters. A glyph that says nothing and is drawn over a
letter is of that, as the dots of an Arabic letter are in a font that has them apart. One
drawn between two letters is of a word with them, as the later parts of a syllable are
where the first says all of it; but one that draws nothing either is a space, which a font
may state no text for.

**It is read as a line of its paragraph**: in the logical order that UAX #9 has drawn so
there. A line by itself does not always say which that is. One that begins and ends in
Latin words is drawn by a paragraph that goes from the left and, of the same runs the
other way about, by one that goes from the right. A paragraph goes the way the structure
says, where all of its text is in elements with one horizontal `/WritingMode`
(14.8.5.4); else the way its lines do by themselves, one with no letter that goes that
way saying nothing. Where some go one way and some the other, as lines do that end in
words of the other direction, it is that of the side they are flush with; where they are
with neither side or with both, the way most of them go; and else the way more of its
letters do. One that holds nothing that is ever drawn from the right goes from the left.

What the lines before a line hold and those after it, up to one that ended by itself,
decides how a number and its sign, a bracket or a mark between two words stand in it, as
extraction has it for the paragraphs it is sure of ([rtl-read-back](rtl-read-back.md)).
Where the line is drawn alike with a mark at one word and at another, that is read with
the word it is of, as UAX #14 keeps the two on one line: a closing bracket, a comma and
their like with the word before them (LB13), an opening bracket with the one after it
(LB14), and the hyphen of a word (LB21) at the end of the line and not at its beginning.
White space at the side the line ends on is what it ends in, whichever way the text
before it goes (UAX #9, L1).

**A text stated for glyphs** (14.9.4) is shared out among them where they are what shows
it. A line of that text is drawn as UAX #9 has it, one way and the other, and where each
letter of it stands at the glyph that shows it, each glyph reads as what it shows. White
space that only the text has, or only the line, is no difference, and nor is the hyphen
a line shows for a soft one or the bracket that is drawn from the right for the other. A
text that only one of the two ways has drawn so says which way the line goes. Glyphs
that show something else are one unit with that text, and those of one text that stand
on several lines are read on the first of them.

Lines are joined into the paragraph's text by what a break between them stood for:

| The line ends | and the next begins | the two are joined by |
| --- | --- | --- |
| in a soft hyphen | with anything | nothing, the soft hyphen staying in the text |
| in a hyphen after a letter | with a small letter | nothing, a soft hyphen in the hyphen's place |
| in white space | with anything | nothing |
| with anything | with white space | nothing |
| in another hyphen, a dash or a slash that no space stands before | with anything | nothing |
| in a script that sets no space between words, or not | in one, or not in one after a line that is | nothing, where a line may break between the two (UAX #14) |
| otherwise | | a space |

The hyphen rule is extraction's, `hyphen_join`. The scripts are the ideographs and the
kana, Hangul after Hangul, which a line may end inside a word of, and Thai after Thai
and its like, whose words a dictionary finds and UAX #14 does not. That a line may break
is not enough by itself: it may after `!` and `}`, and a space stands there in a script
that has them. A soft hyphen in the text is drawn only where a line ends in it, so a text
handed back unchanged breaks where it broke.

### Its box, its leading and its alignment

All of it is measured in the paragraph's own frame: along the baseline, and across it
from line to line, so a turned paragraph and a column read as any other.

- The **box** goes from the least place a line begins to the greatest one ends, and
  from an em box above the first baseline to one below the last: 0.8 of an em over
  the baseline and 0.2 under it, as extraction has a glyph's.
- The **leading** is the usual step from one baseline to the next: the middle one of
  the steps. A line alone has none of its own and is given 1.2 of an em.
- The **word spacing** is the gap between words that no line stretched: in a justified
  paragraph that of its last line. Where there is none there, or that line is filled as
  well, it is what the spaces shown are as wide as in their font, with the spacing on
  either side of them; and where no glyph shows one, the least gap. The gap of a line is
  the middle one of its gaps.
- The **alignment** is read from the edges, which are flush within a quarter of an em,
  as extraction's block alignment has it. The first of these that holds is it:
  1. **justified**: every line but the last ends at the box's edge or ended though it had
     room for more, every one but the first begins with the others, and one of those at
     the edge was made to end there: its gap is not the word spacing by more than a kern
     beside a space makes it, or its ideographs stand further apart than they do by
     themselves, or it ends within a hundredth of an em of where another does and neither
     has gaps as wide as a space is, or two of the lines have no gap at all, as lines of
     Chinese have none. The first may be indented. Without that evidence the lines happened
     to fill the box. A line that stops near the edge says nothing where more lines than
     such ones are at it, two of them made to be: a line feed ended it;
  2. **left**: all begin at one edge;
  3. **right**: all end at the other;
  4. **centred**: all have one middle;
  5. **left** otherwise, the first line's start apart from the others' being an indent.

  Two lines whose first is indented and that end at one edge, or have one middle, are
  right or centred before they are justified. A line alone is left. Of a paragraph that
  reads from right to left the sides change places.

White space at the end of a line is outside all of it.

### What an edit changes

A caller gives the paragraph's whole text as it is to be, a line feed in it being a
line that ends there. What differs is found word by word. A word is what stands
between two places a line may break, the white space after it apart. The words both
texts begin with and end in are the same; between those, the words that stand once in
each text and in the same order; and so on between those. It costs what the texts are
long, and no text costs the product of the two.

- **A word that is the same keeps its glyphs**, their codes and what stood between them,
  whatever they read as: a ligature stays one, a letter shown by a code of its own keeps
  it, a kern is kept. One that is drawn the other way about now, for what stands beside
  it, is set anew: a number whose sign goes to its other side, a bracket.
- **A word that is not is set anew**, whole, since letters join and kern across all of
  it. It stands for the word it is most like of those between the same two that stay, by
  the letters the two begin and end alike with, one after another. Each of its
  characters has the style of the character it stands for, by the same, and of one whose
  dots are drawn apart that of the letter; what stands for nothing has the style of what
  it is put in the place of, or else of the character before it in that word, or at its
  beginning after it.
- **A word put in between two** stands for none, and has the style of the letter before
  it, or of the one after it where the white space between the two is in the style of
  that one alone. White space is often in a font that nothing else is in, and says no
  more than that.
- **A style is a run**: its font, its size, its spacing, its colour, its layer and its
  marked content all at once. No style is made that the paragraph has none of.

### The font a word is set in

A word is set by ED-03's chain ([page-objects](page-objects.md), "A character the
run's font lacks") with one more way to show text in the run's own font before any
other face is asked: **by its glyphs**, and not only by the codes something in the
file says a character of.

The font's **program** has the glyphs. What says which of them a text is drawn by is a
face with the program's glyph numbers: the program itself, where it has kept the tables
that say so, or a **full face** the caller hands over that it was cut from. Which face
that is is proven and never guessed: `extend_subset`'s source test holds the two to be
one face, glyph by glyph ([subsetting](subsetting.md), "Extension"). By itself a program
is asked only where the characters its font has codes for agree with it, at least as
many of them as not, since a producer may have left it saying which glyph each code has,
or nothing. The shaper then has what it needs, so letters join, conjuncts form, marks
stand where the face puts them and pairs are kerned. A ligature the program lacks where
it has the letters is not asked for.

**A glyph is shown by a code of the font** (`gains.rs`). One that has a code keeps it:
the code that stands for what it is to say, or in a composite font the one its encoding
has for the CID of the glyph (9.7.4.2), whether the program holds the glyph yet or not.
A character that nothing beside it changes is shown as the text around it shows it, by
the code its run or else most of the paragraph has for it, so among small capitals or
old-style figures it is one of those. A glyph that has no code is given one where the
font can say which glyph a code selects:

| The font | A glyph with no code is given |
| --- | --- |
| composite | none: one its encoding has no code for the CID of is not shown by it |
| simple, over a Type 1 or a CFF program | the first code that shows nothing, by the glyph's name in the program |
| simple, over a TrueType program, not symbolic and with an `/Encoding` | the first code that shows nothing, by the name of the character that the program's `cmap` has the glyph for (9.6.6.4) |
| simple, over another TrueType program | none: its codes are its program's, and an encoding would have them read otherwise |

**The font then says what it did not** of a code it is to show: its name in
`/Differences`, its width in `/Widths` or `/W`, how it goes down a column in `/W2`, and
what it stands for in `/ToUnicode`, where the name does not say that. What it says
already stays as it is, but for a width of nothing that a glyph taken out of the program
was left with; and a width is left unsaid where text elsewhere may be spaced by there
being none. A code shows nothing that has no name in the encoding, no text and no glyph.
Annex D has no names for the codes of the control characters, so those are among them
but for the tab, the line feed and the carriage return, which a string may hold as they
were typed; and code 32 never is, which word spacing moves (9.3.3). A font of a
published character collection that has no `/ToUnicode` is given none, since one of a
few codes would have a reader ask for no other's (9.10.2). A font that is written in a
page's resources and is no object of its own says no more than it did.

**A glyph the program lacks is taken from the full face**, and the program written again
with it: the subset keeps every glyph it had and gains exactly the ones asked for and
what those are composed of, under a new subset tag. All that a list of edits asks of a
font is asked for at once, and it is worked out whole before anything is written. Where
that shows that a program cannot be written again, or a font not say more, the list is
planned without it. Where the caller hands over no face the program was cut from, where
the source test fails, or where the licence of the face forbids it to be embedded or to
be cut (OS/2 `fsType`), the program stays as it is and the next face is asked.

**A mark is drawn as it is down a column.** A comma, a bracket, a long vowel and a small
kana have another glyph there, in another corner of the cell or turned (UAX #50, `Tu` and
`Tr`, and `R` for what is no letter and no figure). A code says which character it stands
for, and not which of the two it draws, so it is taken where the paragraph shows the
character by it, or where its glyph is not the one the font's program has for the
character by itself. Else the program says which one it is, where it has kept its `vert`
feature, or the face it was cut from does; and else the first face at hand that has one
shows it. Where none has, the glyph for a line is shown, by the font's own code.

**What is drawn as one is shown in one font.** The font shows all the glyphs of what is
shaped together, or the next one does. A ligature that no code can be had for is shown
by its letters before another face is asked.

**The other fonts of the paragraph are asked next.** A text may hold two languages, each
in a font of its own, and a word of the one may be put in the place of a word of the
other. What the font of a run does not show is asked of the other fonts the paragraph is
drawn in, the one whose text is nearest first: of those as heavy and as slanted as the
run's before any other face is, and of the rest only where no face at hand has it,
before it is left to a font of names. So is a space, in a paragraph that shows any of
its own. The word is of its run all the same, in its marked content, its order, its
colour and its size; the font alone is another, selected as large as any other face is
there, and nothing is told of it. In a column a mark is looked for as it stands there in
all of them before it is shown as along a line. A paragraph has sixteen of its fonts
asked at most. Text that is seen is not shown in the font of text that is not, nor by a
code the document does not say the meaning of, a bullet's in a font of symbols, though a
reader takes it for a letter (9.10.2).

**What is missing is told.** `PageObjects::shaped` answers for a paragraph and a text
the glyphs its fonts show it by, and exactly the characters they do not, so a host can
ask for the face before it edits. One that only a font of another weight has is among
those, since a face at hand comes before that.

**Other faces** follow as ED-03 has them: those handed over, the stand-in of the
build, its fallback faces by script, and a font of names. What is shown so is its own
run, in a font of its own, and is named by a `FaceWarning`.

### The lines

**Where a line ends is as the layout crate has it.** UAX #14 says where one may
(`tinker-pdf-unicode`), which is what parts the words. How many of them a line holds is
asked for each line by itself, since each has a room of its own: as many as it has room
for, the white space at its end hanging past it, and room kept for a hyphen at a soft one
(`page_objects/lines.rs`). That is how `tinker-pdf-layout` fills a line whose white space
is kept, and it is written here once more because a build may be without that crate; where
it is there the two are held to one answer over many texts
(`a_line_is_the_layout_crates`). A word too wide for the box is not broken: it does not fit. A script
that sets no space between its words and has none of its rules in UAX #14, as Thai, is
broken at a space or where a line of the paragraph ended, for want of a dictionary.

**Only what the edit reaches is broken again.** Lines before the first word changed
stay, but for the one before it where that word begins its line, since the word may now
fit there. A word that is the same and is drawn otherwise now has changed. Breaking goes
on until a line begins with a word that an old line began with and every word from there
on is the same: the lines from there on are the old ones, and are moved by whole lines
where there are more or fewer of them than there were, unless one of them has a place of
its own by its number.

**A line that ended by itself does so still.** One that had room for the next two words,
or for the next and three ems more, was ended by whoever set the paragraph, as each line
of an address is. It ends where it did as long as something tells where that was: the word
it ended in, or the one the next began with. A line feed the new text has does the same.
Every other line goes on as far as it can, whatever its end was: what a producer evened
out over the paragraph is not told from what it could not avoid.

**Where a line stands.** The first keeps its baseline. A line stands on the baseline of
the old line of its number, and past the last of those a leading below the one before
it. Along it, as the paragraph is aligned, the line begins where the old lines after the
first did, those that go on from the one before them best; ends where they did; or has
its middle at the middle of theirs. The first begins where it did, and so does a line
whose number had another place than the rest, as the second of a hanging indent. One that
is held by its end or its middle stays inside the box as long as it fits it. Trailing
white space is outside of it, as every reader has it.

**What stands beside what.** Two words that stood side by side and still do are as far
apart as they were, less what filled the line they were on. Others are apart by what the
white space between them says: a space is as wide as the paragraph's are, and one that
is a place, wider than that by more than an em, has what comes after it stand where it
did while there is room. Glyphs that say nothing, a bullet's for one, go with what they
stood beside, and what comes after one that begins the paragraph stays where it was.
Where nothing shows the spaces between the words, and their font has none, none is shown
between the new ones either.

**A hyphen is shown where a line ends in it.** A soft hyphen of the text takes up no
room inside a line and shows nothing there. At a line's end it is shown by the font's
own or by its `-`, or by another font as what else the font lacks is, in a sequence that
states U+00AD (14.9.4), so that the text reads back as it was given. One the paragraph
had where a line ended is gone with the end of that line.

**A justified line is filled by its word spaces**: each is as wide as the paragraph's
word spacing and an equal share of what is left of the box. Ideographs have no space
between them, and in a line with any each place it could end at beside one is widened as
a space is: alone where the line has no space, and where it has some once those are as
wide as the paragraph's widest. What comes after a place that is kept, as a tab's, is
filled, and nothing before it is moved. A line with nothing to fill it by stands at the
start. The last line, and one that ended by itself, is set as the paragraph's own was
that ended there: at the start with the spaces a line has by itself, and filled only
where that was.

**It ends where one of the paragraph's did, if it can**: wherever that leaves all after it
as it was, and has its own spaces between the narrowest and the widest the paragraph's
lines have. Else it holds the words that fit it with the spaces they have by themselves,
or as many more as fit it with those of the tightest of the paragraph's lines, whichever
is nearer to what a space is by itself: one is stretched by half as much again as it is
drawn in and is as far from that. No line is drawn in where none of the paragraph's is.

**What fits.** The box is the paragraph's own, so a text that needs another line does
not fit unless its last line has room. A caller that knows of more room gives an area,
and the lines may go as far as that: below the box, and beside it where the area is
wider and is there over the whole height of a line, turned as it may be. An area that
has no room beyond the box takes none of the box away.

**How wide a line may be in an area** the paragraph's own lines say. Each word that
begins one of them did not fit the line before it, so no line was wider than the least
width that would have held one. A paragraph whose lines say nothing of it, one of a
single line or one every line of which ended by itself, may use all of the area. One
held by its end has that room before its lines, and one about a middle on both sides of
it. A justified one stays as wide as it is, since its lines are drawn to say so.

**A text that does not fit is refused**, by `EditError::Overflow`, which has the text of
each line that stands outside: below the last line there is room for, or wider than its
room, as a word is that nothing breaks. A justified text is set once more before that,
every line as tight as the tightest of the paragraph's. Nothing is written then.

### Writing it back

**Each word is shown where its run is in the stream**, wherever its line stands on the
page. What a run sets of colour, font, layer and marked content is in force there and
nowhere else, and the order of a stream is the order of its structure (14.8.2.3), so
text that stays with its run stays with its element and in its order. Two things may ask
for more than that: what else is painted there, and text from the right to the left
("What a reader has of the lines"). A `Tm` takes the pen to the place, by the run's own
scale and slant and a translation that the inverse of the CTM gives; the words of one
line that one run shows are one `TJ` as far as they go on.

**Text stays over what it was over, and under what it was under.** Of what else is
painted between the runs of a paragraph, a box behind a word or a cover over it, each
word is drawn after what the text that stood there was drawn after, and before what that
was drawn before; and over what had no text on it. Where its own run is not drawn there
another shows it as that did, one of those "What a reader has of the lines" says may.
The words of the line it stands on are drawn one after another then, and those of the
lines after it, though they stay where they were, once it is drawn. A line under a word,
or one through it, covers as good as nothing of it, and asks for nothing.

- A run no word of which changes or moves is not written.
- A run of which something else shows a part has the paragraph's glyphs cut out of it,
  as a placeholder is, and what is left of it stays to the bit where it was.
- What reads the text matrix or the line matrix after a run that was written has them
  put back, by ED-01's rule.
- A run with nothing left to show is taken off. The sequence it stood in stays, empty,
  as ED-01 has it.
- **No clip cuts what it did not.** No operator enlarges a clip (8.5.4), so a word that
  goes where the one its run is drawn under would cut it is shown by another run, as
  where a box would cover it ("What a reader has of the lines" says which may), and
  where none has room for it the text is refused, by `EditError::CutByClip`. A clip of
  three or four straight sides cuts a word no further than it did where it is no further
  over any of them than the paragraph's text was, since fonts draw past their em boxes
  and a clip may be tighter than those; any other shape, of however many parts and
  however often it goes round one place (8.5.3.3), has to hold all of the word's em
  boxes, or the word has to stand where one of the paragraph's lines did, and no further
  along. A clip whose shape is not known, of a text's outlines, is of the second kind.
- A form is written as ED-01 has an edit inside a form: in place where nothing else
  draws it, and in a copy otherwise.

### What a reader has of the lines

Extraction has the text of a page in the order it is drawn in, a line at a time, and
puts the letters of a line in the order they read afterwards (ruling 14,
[rtl-read-back](rtl-read-back.md)). Text that goes from the left is drawn as it reads,
and stays so with each word shown by its own run. The words of a line with text from the
right in it may be drawn from the left on, which is not how they read: one that goes to
another line, and is shown by its run still, is drawn between the words of the one it
was on, and a reader has both lines in pieces. And a line is read the way what stands on
it says, so that one which begins and ends in a Latin word reads from the left whatever
its paragraph does.

So a paragraph that has text from the right, or had, is **read back before anything is
written**: each glyph where it is to stand, in the order it is to be drawn in, by the
functions extraction reads a page by. Where every line reads as what it says, each run
shows its own words, as above. Where one does not, the runs share out anew what stands
on the lines that change:

- **Each line is drawn after the one before it**, its words one after another along it.
  A line that is one the paragraph had, all of it and nothing else, stays where it is in
  the stream as long as it reads right, and so does a word its own run shows in its
  turn.
- **A run shows a word of another as that one did**: in its font, its size, its colour
  and its state, after which its own are set again. The two are of one marked-content
  sequence. Where that does not do they are of two that say the same: two without a
  number that are written alike, or two that one element claims, of one tag and one
  language, and then the element has its text in the order it claims it in still. They
  are inside the same clip, under the same mask, and their text is turned and stretched
  alike. What no operator sets again, the black a page begins with where its resources
  have DeviceGray stand for another space (8.6.5.6), only a run that has it shows.
- **What no run can show in its turn stays with its own**, as little as may be for all
  the rest to be drawn in turn: the word of a `Span` that stands before all of the line
  it goes behind. A reader has it where it is drawn, by itself.
- **A sequence that only states what its letters read as** (`/ActualText`) is taken off
  what moves, and each of them that shows something else states its own.

A line that is read otherwise than it goes still has that said of it. The paragraph's
**element is made to say which way it goes**, by a `/WritingMode` of the `/Layout` owner
(ISO 32000-2 14.8.5.4.2) after all the attributes it has: where that claims all of the
paragraph and is one, neither it nor what is around it says so yet, and nothing else it
claims goes the other way, on this page or, where the edit turns the paragraph, on
another. Where that may not be said, or does not do, one run shows the **line in a
sequence that states it**, as far as one may show all of it.

Of the ways there are the one is taken that has the fewest lines over what they were not
over, and of those the one a reader has the most lines right by; where two are alike,
the one that changes less. A line that none of them has read right is left as a reader
has it.

### What states the text

- **A sequence that states a text** (`/ActualText`, 14.9.4) states what is shown in it
  now, where the edit changed that. One that goes on being right stays as it is.
- **An element that states a text** — the paragraph's, one inside it, or one around it —
  is what a reader takes in place of the content, so an edit that left it would not
  be read. Where what it states is the old text of what it holds, it states the new
  one. Where it is something else, no longer said of what is there, it states nothing.
- **Of several around a text the outermost is read.** That one states the new text, and
  those inside it, around what changed, state nothing any more.
- **The old text is looked for by its letters** in what is stated: white space, a soft
  hyphen and a hyphen that may part a word where a line ends are no difference. The
  texts that change under one statement are found one after another, in the order of the
  content, none inside a longer word. They have to be the only ones, so that looking for
  them from the end finds the same: where a text stands twice in a statement and one of
  the two changes, nothing says which, and it states nothing. Every placeholder of a
  page like it changes with one, so there any of them will do. What the old text and the
  new one have in common at either end stays as it is stated.
- **What an abbreviation stands for** (`/E`, 14.9.5) goes with the text it was of, where
  that changed: it would be spoken in place of the new one.
- A description (`/Alt`, 14.9.3) is of the thing and not of its words, and stays; but
  one that is the old text itself is the new one then.
- **White space of a column that no glyph shows is stated.** Where the font has none and
  what comes next only stands that far on, a reader would have nothing of it. The
  character before it states it with its own text, or at the beginning of a text the one
  after it, and an edit that takes it out takes that off.

A placeholder and a run given other text, or taken off, change the same sequences and
elements, so they do the same.

**An element is found by what it claims** (14.7.4.2): the innermost sequence with an
`/MCID` around a run is claimed by an element, and what is around that is around the run
too. Paragraphs are read by the whole tree, so an edit of one goes by it. An edit of an
object or of a placeholder asks the `/ParentTree` first (14.7.4.4) whether the elements
over the sequences it changes say anything of the kind, and reads the tree only where
one does, or where the parent tree has none for one of them. So the pages of a long
document edited one after another cost what they hold, and not the tree each.

**It is written where it is.** One with an object of its own is written there. One
written in the `/K` of another, or of the root, is written in the object that has it,
the catalog where that has the root in it, and an array of kids that is an object is
written alone. What an element holds is what it held.

**What a form draws in several places** an element that claims it by the form's stream
claims in all of them, and it has one text for them. It states another once each of
those drawings on the page shows another. A claim that names the stream goes on naming
it where the edit has the page draw a copy, and what it states stays with it.

### The directions

| Text | Its lines | Its order | Its alignment |
| --- | --- | --- | --- |
| Left to right | from the top down | the bidi algorithm's, over the whole paragraph, then line by line (UAX #9 L1, L2) | begins at the left |
| Right to left, and mixed | from the top down | the same, of a paragraph that goes from right to left; a number and a Latin word keep their own order inside it | begins at the right |
| Down a column (`Identity-V` and its like, 9.7.4.3) | from right to left | as it reads: a column goes down whatever it holds | begins at the top |

**A text goes the way the paragraph did**, so an edit that leaves a line with nothing
but a number in it does not turn it. The first of these that holds says which way that
is:

1. one that holds nothing that is ever drawn from the right goes from the left, as it is
   read then;
2. where the structure says which way the paragraph goes, the text goes that way;
3. where at least half of the letters that go the way the paragraph went are in the text
   still, it goes that way, whatever else it holds: a name or a quotation in another
   script does not turn what it is put into;
4. otherwise another text has taken the place of the paragraph's, as in a translation,
   and it goes the way more of its letters do.

What the paragraph was flush with it stays flush with: the alignment is of the page, and
not of the text.

**A column is a line** to all that is said here: it begins at its top, is broken where
UAX #14 has it end, is filled by what stands between its characters, and the next one
stands a leading to the left of it. Its characters stand upright, a Latin letter under
another, as such a font has them (9.7.4.3). What is drawn along lines beside it, or turned,
is of another paragraph.

**Levels are of the paragraph** and not of a line: a line that begins with a Latin word
is not a line of a Latin paragraph, and a number that begins one is of the word that
ends the line before. To the algorithm a paragraph ends (UAX #9, P1) at a line feed of
the text, and where a line of the paragraph ended by itself, as it does to whoever reads
the lines.

Letters join within a word, and are shaped by the paragraph's text around them.

### The surface

```text
PageObjects::paragraphs() -> &[Paragraph]
PageObjects::shaped(paragraph, text, faces) -> Shaped { glyphs, missing }
apply_with_faces(editor, page, &[Edit], faces) -> Result<Edited, EditError>
edit_paragraphs(editor, page, &[ParagraphEdit], faces) -> Result<Edited, EditError>
```

A `ParagraphEdit` names the paragraph by its index among the page's, or by a text it
holds, which one paragraph and no other has to hold. It has the new text, and an area
where the caller gives one. The faces are those a placeholder's value is shown in, and
`apply_with_faces` has them at hand for the text a run is given by itself. The
answer has what was written and the warnings; an error has nothing written. All of it
is of values, so it crosses.

### The caps and the counted work

A paragraph costs what its glyphs and its texts are long: glyphs are put on lines by
sorting, the words are compared by sorting, and the lines are looked for among no more
than some two million places where one may end (`MAX_ATOMS`). One with text from the right is read back for each of the few ways its
runs may show it, and no more of what is painted between them is looked at than a
bounded number of things. A clip is looked at side by side as often as some millions of
times for a paragraph, and is taken to cut what is left then. Beside ED-01's caps nothing
here has another of its own; a paragraph with more places than that is refused as
`TooLarge`. What is read of the elements that state a text is bounded as
`Document::structure` bounds it, by `MAX_STRUCTURE_BYTES`; one past that is read as
stating nothing. Reading paragraphs and editing them count into the reader's tally. The
arithmetic is IEEE 754's four operations and its square root (ruling 4), so an edited
paragraph is the same bytes on every target.

## Milestones

1. **ED-02.2, tagged paragraphs.** `a_tagged_paragraph_is_read_with_its_lines`:
   paragraphs the builder tagged `P` read back with the lines, the runs and the
   `/MCID`s it wrote.
2. **ED-02.4, box and alignment.** `box_and_alignment_are_read`: for a paragraph of
   each alignment the box, the leading and the alignment are what the test works out
   of what it had the builder draw.
3. **ED-02.3, untagged paragraphs.** `an_untagged_paragraph_is_grouped`: pages of
   several paragraphs and of two columns group into the paragraphs drawn, none across
   a column.
4. **ED-02.5, shaping.** `new_text_is_shaped_with_the_subset`: Latin, Arabic and
   Devanagari come to the glyphs the test expects where the subset holds them, and to
   exactly the characters missing where it does not.
5. **ED-02.6, extension.** `the_subset_gains_exactly_the_new_glyphs`: an edit that
   needs three glyphs leaves the old ones and those three in the program, by count and
   by number, and the page draws and reads the new text.
6. **ED-02.7, fallback.** `missing_glyphs_fall_back`: characters no face handed over
   has read back in both builds, their runs named by a warning.
7. **ED-02.8, reflow.** `a_reflowed_paragraph_stays_in_its_box`: longer and shorter
   texts break into lines whose ink is inside the box, at the places the test works
   out for each alignment.
8. **ED-02.9, justification.** `justified_lines_fill_the_box`: every line but the last
   ends at the edge of the box, and the last is as the last was.
9. **ED-02.10, write-back.** `an_edited_paragraph_keeps_its_structure`: the paragraph
   and its element read as the new text, and every other element as it did.
10. **ED-02.11, right to left.** `right_to_left_paragraphs_edit`: Arabic and Hebrew
    with numbers and Latin in them read in logical order as the new text and are drawn
    inside the box, in both builds.
11. **ED-02.12, vertical.** `vertical_paragraphs_edit`: a Japanese paragraph set down
    columns reads as the new text and is drawn inside its box.
12. **ED-02.13, overflow.** `overflow_is_refused_and_changes_nothing`: a text too long
    is refused by the lines that do not fit, and the page saved is byte for byte the
    one that was opened.
13. **ED-02.14, the surface.** The facade's tests reach every path — tagged, untagged,
    extended, fallback, overflow — by its public functions, by index and by text.
14. **ED-02.15, the fuzz target.** `cargo xtask fuzz` with `paragraph_edit`: arbitrary
    content over fixed resources, an edit, and the result read again.
15. **ED-02.16, speed and determinism.** The write group's operation, one paragraph
    edited on each of 100 pages, and
    `an_edited_paragraph_is_the_same_bytes_on_every_target`.

## Risks

| Risk | Mitigation |
| --- | --- |
| A producer's lines are not one paragraph, and what is read as one is two | Where the text is tagged, the tree says; where it is not, the segmentation's rules divide it, and a caller sees the text it edits before it does |
| Breaking lines greedily changes breaks a producer chose over the whole paragraph | Only the lines the edit reaches are broken again, and breaking stops where the old lines go on |
| A word set anew stands beside one kept, and the two are spaced otherwise | Kept words keep what stood between them, new ones have the shaper's advances and the run's spacing, and a justified line has all of its spaces alike |
| The program is not the face the caller believes it is | The source test compares the two glyph by glyph; where it fails nothing is extended, and the word is shown in another face, which is told |
| An extended program changes what another font of the document draws | Every font that names the program goes on drawing the glyphs it did: extension only adds, and codes are given only where they showed nothing |
| Text moves out from under a clip, or into a hidden layer | A word stays with the state of its run, layer and clip among it, and one its clip would cut is refused |
| A hostile page asks for the square of its size | Lines and words are found by sorting, each caller's list is planned once, and the places that a line is looked for in are bounded |
