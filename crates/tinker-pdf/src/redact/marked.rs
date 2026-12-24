//! The marked-content sequences of a stream (14.6), and what went of each.
//!
//! The property list of one says something of what stands in it, for whoever does not see
//! that: the text it is (`/ActualText`), a description (`/Alt`), what it is short for (`/E`),
//! all of 14.9, and whatever else its writer has it say (14.6.2). No rectangle is over that,
//! for it stands nowhere on the page, and it says what was under one in other words. So the
//! list of a sequence that anything went of says no words any more, be that all of it or a
//! letter.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use tinker_pdf_content::filter::Operations;
use tinker_pdf_content::{write_operation, GraphicsState, Operation, Token, Tokenizer};
use tinker_pdf_cos::{decode_text_string, Dict, DocumentEditor, Name, ObjRef, Object, Resolve};

use crate::content_filter::{CameTo, Drawn, DrawnFilter, Flat, How, Mark, Objects, Running};

/// What became of what a stream draws, or of what of it is drawn in one sequence.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Fate {
    /// Whether anything went that was not blank.
    pub(super) lost: bool,
    /// Whether anything stays that is not known to be.
    pub(super) stays: bool,
}

impl Fate {
    pub(super) const LOST: Fate = Fate {
        lost: true,
        stays: false,
    };
    pub(super) const STAYS: Fate = Fate {
        lost: false,
        stays: true,
    };

    /// Has it be that of both. Whether that is another than it was.
    pub(super) fn join(&mut self, other: Fate) -> bool {
        let was = *self;
        self.lost |= other.lost;
        self.stays |= other.stays;
        *self != was
    }
}

/// A sequence whose operator has a property list, or a point that has one (14.6.1).
#[derive(Clone, Debug)]
struct Sequence {
    /// The operation that has the list, in the stream as it is written.
    at: Range<usize>,
    /// The sequence it is in.
    within: Option<usize>,
    /// Whether it is a point, which nothing is drawn in, and whether it is in no other
    /// sequence, be that one without a list.
    is_point: bool,
    is_outermost: bool,
    /// What became of what the stream draws in it itself.
    own: Fate,
}

/// What the content at hand is painted with, or is seen through: a use of the stream, or what
/// that began with, which is whoever draws it to say.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum With {
    #[default]
    Begun,
    Used(usize),
    /// A colour, which has nothing that could go.
    Colour,
}

/// Which of the things in force it is that content is painted with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Part {
    Strokes,
    Fills,
    Mask,
}

/// The sequences of one stream that have property lists, as far as that is read. One
/// begins after those it is in.
#[derive(Clone, Debug, Default)]
pub(super) struct Sequences {
    all: Vec<Sequence>,
    /// Those that are open, the innermost last: for one without a list the one it is in.
    open: Vec<Option<usize>>,
    /// What is drawn in which by another stream, or painted with one: its place among the
    /// uses of the stream.
    drawn: Vec<(usize, usize)>,
    /// Those in which something is painted with what the stream began with.
    begun: Vec<usize>,
    /// What is in force, by [`Part`], and what is again at each `Q` to come.
    with: [With; 3],
    saved: Vec<[With; 3]>,
    /// In which sequence something was painted last, and with what.
    painted: Option<(usize, [With; 3])>,
    /// Whether the operation at hand is that of the last, whose place is not known yet.
    is_new: bool,
    /// What became of what the stream draws itself.
    pub(super) own: Fate,
}

impl Sequences {
    fn innermost(&self) -> Option<usize> {
        self.open.last().copied().flatten()
    }

    /// `operator` is about to be written.
    pub(super) fn reads(&mut self, operator: &[u8]) {
        let is_point = operator == b"DP";
        match operator {
            b"BMC" => self.open.push(self.innermost()),
            b"BDC" | b"DP" => {
                self.all.push(Sequence {
                    at: 0..0,
                    within: self.innermost(),
                    is_point,
                    is_outermost: self.open.is_empty(),
                    own: Fate::default(),
                });
                self.is_new = true;
                if !is_point {
                    self.open.push(Some(self.all.len() - 1));
                }
            }
            b"EMC" => {
                self.open.pop();
            }
            _ => {}
        }
    }

    /// `q`, and `Q` where there is one that it ends (8.4.2).
    pub(super) fn save(&mut self) {
        self.saved.push(self.with);
    }

    pub(super) fn restore(&mut self) {
        self.with = self.saved.pop().unwrap_or_default();
    }

    /// From here on `part` is what the stream has by its use `used`, or a colour where that
    /// is none.
    pub(super) fn selects(&mut self, part: Part, used: Option<usize>) {
        self.with[part as usize] = used.map_or(With::Colour, With::Used);
    }

    /// Something is painted in `sequence`.
    fn paints(&mut self, sequence: usize) {
        let painted = Some((sequence, self.with));
        if std::mem::replace(&mut self.painted, painted) == painted {
            return;
        }
        for with in self.with {
            match with {
                With::Used(used) => self.drawn.push((used, sequence)),
                With::Begun if self.begun.last() != Some(&sequence) => self.begun.push(sequence),
                With::Begun | With::Colour => {}
            }
        }
    }

    /// The operation at hand was written at `at`.
    pub(super) fn written(&mut self, at: Range<usize>) {
        if std::mem::take(&mut self.is_new) {
            if let Some(last) = self.all.last_mut() {
                last.at = at;
            }
        }
    }

    /// The stream draws something itself, and `fate` became of that.
    pub(super) fn came(&mut self, fate: Fate) {
        self.own.join(fate);
        let Some(at) = self.innermost() else {
            return;
        };
        if let Some(sequence) = self.all.get_mut(at) {
            sequence.own.join(fate);
        }
        self.paints(at);
    }

    /// The stream draws another by its use `used`.
    pub(super) fn draws(&mut self, used: usize) {
        if let Some(sequence) = self.innermost() {
            if self.drawn.last() != Some(&(used, sequence)) {
                self.drawn.push((used, sequence));
            }
            self.paints(sequence);
        }
    }

    /// What became of what is drawn in each, `of` having what became of each other stream
    /// that this one draws or paints with. `is_begun_lost` where something may have gone of
    /// what the stream began with.
    pub(super) fn fates(&self, of: impl Fn(usize) -> Fate, is_begun_lost: bool) -> Vec<Fate> {
        let mut fates: Vec<Fate> = self.all.iter().map(|sequence| sequence.own).collect();
        for (used, sequence) in &self.drawn {
            if let Some(fate) = fates.get_mut(*sequence) {
                fate.join(of(*used));
            }
        }
        for sequence in self.begun.iter().filter(|_| is_begun_lost) {
            if let Some(fate) = fates.get_mut(*sequence) {
                fate.lost = true;
            }
        }
        for (at, sequence) in self.all.iter().enumerate().rev() {
            let fate = fates.get(at).copied().unwrap_or_default();
            if let Some(around) = sequence.within.and_then(|around| fates.get_mut(around)) {
                around.join(fate);
            }
        }
        // A point says something of where it stands.
        let around = |sequence: &Sequence| sequence.within.and_then(|at| fates.get(at).copied());
        let points = self.all.iter().enumerate();
        let points = points.filter(|(_, sequence)| sequence.is_point);
        let points: Vec<(usize, Fate)> = points
            .map(|(at, point)| (at, around(point).unwrap_or(self.own)))
            .collect();
        for (at, fate) in points {
            fates[at] = fate;
        }
        fates
    }

    /// The same stream was cut before that, and `before` came of it.
    pub(super) fn follows(&mut self, before: &Sequences) {
        let lost = |fate: Fate| Fate {
            stays: false,
            ..fate
        };
        self.own.join(lost(before.own));
        for (sequence, before) in self.all.iter_mut().zip(&before.all) {
            sequence.own.join(lost(before.own));
        }
    }

    /// The operation that has the property list of the sequence `at`.
    pub(super) fn place(&self, at: usize) -> Range<usize> {
        self.all
            .get(at)
            .map_or(0..0, |sequence| sequence.at.clone())
    }

    /// The memory it is held in.
    pub(super) fn held(&self) -> usize {
        self.all.len() * size_of::<Sequence>()
            + self.drawn.len() * size_of::<(usize, usize)>()
            + self.begun.len() * size_of::<usize>()
    }
}

/// The property list of a sequence without what says words.
enum Quiet {
    /// The operation with the list in it.
    InPlace(Vec<u8>),
    /// The list that it names.
    Named(Vec<u8>, Dict),
}

/// The operation of a sequence, `operands` and `operator`, with a list that says no words;
/// `None` where it says none. `named` has what a name of a list stands for.
///
/// Of the entries of a list one stays whose value is plain, and the language. A list that
/// is a layer (8.11.2.1) says nothing of what is in it.
fn quiet(
    editor: &DocumentEditor,
    (operands, operator): (&[Token], &[u8]),
    named: impl FnOnce(&[u8]) -> Option<Object>,
) -> Option<Quiet> {
    match operands.last()? {
        Token::Name(name) => {
            let tag = operands.iter().nth_back(1);
            let is_layer = matches!(tag, Some(Token::Name(tag)) if tag == b"OC");
            let list = named(name).filter(|_| !is_layer)?;
            let list = Resolve::resolve(editor, &list);
            let list = list.as_dict().filter(|list| !is_a_layer(editor, list))?;
            let language = editor.intern(b"Lang");
            let stays = |(key, value): &&(Name, Object)| *key == language || !says(editor, value);
            let left: Dict = list.iter().filter(stays).cloned().collect();
            (left.len() < list.len()).then(|| Quiet::Named(name.clone(), left))
        }
        Token::DictClose => {
            let open = opening(operands)?;
            let (before, list) = operands.split_at(open + 1);
            let mut left: Vec<Token> = before.last_chunk::<2>()?.to_vec();
            let mut rest = list.split_last()?.1;
            let mut is_less = false;
            while let Some((key, after)) = rest.split_first() {
                let (value, after) = after.split_at(value_length(after));
                let is_word = |token: &Token| matches!(token, Token::String(_));
                let is_language = *key == Token::Name(b"Lang".to_vec());
                if is_language || !value.iter().any(is_word) {
                    left.push(key.clone());
                    left.extend_from_slice(value);
                } else {
                    is_less = true;
                }
                rest = after;
            }
            left.push(Token::DictClose);
            let mut out = Vec::new();
            write_operation(&mut out, &left, operator);
            is_less.then_some(Quiet::InPlace(out))
        }
        _ => None,
    }
}

/// Where the dictionary begins that `operands` end with.
pub(super) fn opening(operands: &[Token]) -> Option<usize> {
    let mut depth = 0usize;
    for (at, token) in operands.iter().enumerate().rev() {
        match token {
            Token::DictClose => depth += 1,
            Token::DictOpen => depth = depth.checked_sub(1)?,
            _ => {}
        }
        if depth == 0 {
            return matches!(token, Token::DictOpen).then_some(at);
        }
    }
    None
}

/// How many of `tokens` the value is that they begin with.
fn value_length(tokens: &[Token]) -> usize {
    let mut depth = 0usize;
    for (at, token) in tokens.iter().enumerate() {
        match token {
            Token::ArrayOpen | Token::DictOpen => depth += 1,
            Token::ArrayClose | Token::DictClose => depth = depth.saturating_sub(1),
            _ => {}
        }
        if depth == 0 {
            return at + 1;
        }
    }
    tokens.len()
}

/// Whether `list` is a layer, or a membership in some (8.11.2).
fn is_a_layer(editor: &DocumentEditor, list: &Dict) -> bool {
    let kind = Resolve::resolve_key(editor, list, Name::TYPE).as_name();
    kind.is_some_and(|kind| {
        [b"OCG".as_slice(), b"OCMD"]
            .map(|kind| editor.intern(kind))
            .contains(&kind)
    })
}

/// The operation that `written` begins with.
fn operation(written: &[u8]) -> Option<(Vec<Token>, Vec<u8>)> {
    let mut tokenizer = Tokenizer::new(written);
    let mut operands = Vec::new();
    loop {
        match tokenizer.next_token()? {
            Token::Operator(operator) => return Some((operands, operator)),
            operand => operands.push(operand),
        }
    }
}

/// The property lists of the streams whose names stand in `resources`.
fn lists_of(editor: &DocumentEditor, resources: &Dict) -> Dict {
    let key = editor.intern(b"Properties");
    let table = Resolve::resolve_key(editor, resources, key);
    table.as_dict().cloned().unwrap_or_default()
}

/// The same of `written`, an operation of a stream whose lists are `table`.
fn quiet_of(editor: &DocumentEditor, table: &Dict, written: &[u8]) -> Option<Quiet> {
    let (operands, operator) = operation(written)?;
    quiet(editor, (&operands, &operator), |name| {
        table.get(editor.intern(name)).cloned()
    })
}

/// Whether `value` may say words: it is a string or has one, or is an object that may.
fn says(editor: &DocumentEditor, value: &Object) -> bool {
    match value {
        Object::Array(items) => items.iter().any(|item| says(editor, item)),
        Object::Dict(dict) => dict.iter().any(|(_, value)| says(editor, value)),
        Object::Ref(_) => !matches!(
            *Resolve::resolve(editor, value),
            Object::Null | Object::Bool(_) | Object::Int(_) | Object::Real(_) | Object::Name(_)
        ),
        Object::String(_) | Object::Stream(_) => true,
        _ => false,
    }
}

/// What is to be said of a stream that something went of.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Told {
    /// The sequences whose lists are to say no words, in order.
    pub(super) quiet: Vec<usize>,
    /// Those that nothing is left in and that are content of an element, in order: they are
    /// to be none of its any more.
    pub(super) emptied: Vec<usize>,
    /// The content of elements that something went of, by its number in the stream
    /// (14.7.4.2), and whether that was all of it.
    pub(super) items: BTreeMap<i64, bool>,
    /// What the sequences said was their text (14.9.4).
    pub(super) said: Vec<String>,
}

impl Told {
    /// Whether the stream stays as it is.
    pub(super) fn is_nothing(&self) -> bool {
        self.quiet.is_empty() && self.emptied.is_empty()
    }
}

/// What is to be said of the stream `data`, `fates` having what became of what is drawn in
/// each of its sequences. `is_held` says whether an element has the content of a number.
pub(super) fn telling(
    editor: &DocumentEditor,
    resources: &Dict,
    (data, sequences): (&[u8], &Sequences),
    (fates, is_held): (&[Fate], &dyn Fn(i64) -> bool),
) -> Told {
    let mut told = Told::default();
    if !fates.iter().any(|fate| fate.lost) {
        return told;
    }
    let table = lists_of(editor, resources);
    let mut numbered: BTreeMap<i64, (Fate, Vec<usize>)> = BTreeMap::new();
    for (at, (sequence, fate)) in sequences.all.iter().zip(fates).enumerate() {
        let written = data.get(sequence.at.clone()).unwrap_or_default();
        if fate.lost && quiet_of(editor, &table, written).is_some() {
            told.quiet.push(at);
            told.said.extend(text_in(editor, &table, written));
        }
        let number = operation(written).and_then(|(list, _)| number_of(editor, &table, &list));
        if let Some(number) = number.filter(|_| !sequence.is_point) {
            let (all, places) = numbered.entry(number).or_default();
            all.join(*fate);
            places.push(at);
        }
    }
    for (number, (fate, places)) in numbered {
        if fate.lost && is_held(number) {
            told.items.insert(number, !fate.stays);
            told.emptied.extend(places.iter().filter(|_| !fate.stays));
        }
    }
    crate::sort::ascending(&mut told.emptied);
    told
}

/// A string of a property list that stands in content.
#[derive(Debug, PartialEq)]
pub(super) struct Listed {
    /// Where it is written.
    pub(super) at: Range<usize>,
    pub(super) bytes: Vec<u8>,
    /// Whether it is to be read in the place of what is drawn there (14.9.4).
    pub(super) is_replacement: bool,
}

/// The strings of the property lists that stand in `content`, but for the languages.
pub(super) fn strings_in_lists(content: &[u8]) -> Vec<Listed> {
    let mut strings = Vec::new();
    let has = |what: &[u8]| content.windows(what.len()).any(|at| at == what);
    if !has(b"<<") || !(has(b"BDC") || has(b"DP")) {
        return strings;
    }
    let mut operations = Operations::whole(content);
    while let Some(operation) = operations.next_operation() {
        if matches!(operation.operator, b"BDC" | b"DP") {
            list_of(&operation, &mut strings);
        }
    }
    strings
}

/// Those of the list that the operands of `operation` end with, where they do with one.
fn list_of(operation: &Operation<'_>, strings: &mut Vec<Listed>) {
    let operands = operation.operands;
    let Some(open) = opening(operands) else {
        return;
    };
    let mut tokens = Tokenizer::new(operation.written);
    let mut places: Vec<Range<usize>> = Vec::with_capacity(operands.len());
    for _ in operands {
        let before = tokens.position();
        if tokens.next_token().is_none() {
            return;
        }
        places.push(before..tokens.position());
    }
    let (mut at, end) = (open + 1, operands.len() - 1);
    while at < end {
        let after = at + 1 + value_length(&operands[at + 1..end]);
        let is = |key: &[u8]| matches!(&operands[at], Token::Name(name) if name == key);
        let is_replacement = is(b"ActualText") && after == at + 2;
        let entry = operands[at..after].iter().zip(&places[at..after]);
        for (token, place) in entry.filter(|_| !is(b"Lang")) {
            if let Token::String(bytes) = token {
                let begun = begins(operation.written, place);
                let from = operation.span.start;
                strings.push(Listed {
                    at: from + begun..from + place.end,
                    bytes: bytes.clone(),
                    is_replacement,
                });
            }
        }
        at = after;
    }
}

/// Where the string itself begins that is read from `place` of `written`, past the white
/// space and the comments that stand before it (7.2.3).
fn begins(written: &[u8], place: &Range<usize>) -> usize {
    let mut is_comment = false;
    let mut before = written.get(place.clone()).unwrap_or_default().iter();
    let first = before.position(|byte| {
        match byte {
            b'%' => is_comment = true,
            b'\n' | b'\r' => is_comment = false,
            _ => {}
        }
        !is_comment && matches!(byte, b'(' | b'<')
    });
    place.start + first.unwrap_or(0)
}

/// The `/ActualText` of the property list of the operation `written` (14.9.4).
fn text_in(editor: &DocumentEditor, table: &Dict, written: &[u8]) -> Option<String> {
    let key = b"ActualText";
    let (operands, _) = operation(written)?;
    let text = match operands.last()? {
        Token::Name(name) => {
            let list = Resolve::resolve_key(editor, table, editor.intern(name));
            let text = Resolve::resolve_key(editor, list.as_dict()?, editor.intern(key));
            text.as_string()?.bytes.clone()
        }
        _ => match value_in(&operands, key)? {
            [Token::String(text)] => text.clone(),
            _ => return None,
        },
    };
    Some(decode_text_string(&text))
}

/// The value of `key` in the dictionary that `operands` end with.
fn value_in<'a>(operands: &'a [Token], key: &[u8]) -> Option<&'a [Token]> {
    let mut rest = operands.get(opening(operands)? + 1..operands.len() - 1)?;
    while let Some((name, after)) = rest.split_first() {
        let (value, after) = after.split_at(value_length(after));
        if matches!(name, Token::Name(name) if name == key) {
            return Some(value);
        }
        rest = after;
    }
    None
}

/// The `/MCID` of the property list that `operands` end with (14.7.4.2).
fn number_of(editor: &DocumentEditor, table: &Dict, operands: &[Token]) -> Option<i64> {
    let key = b"MCID";
    match operands.last()? {
        Token::Name(name) => {
            let list = Resolve::resolve_key(editor, table, editor.intern(name));
            Resolve::resolve_key(editor, list.as_dict()?, editor.intern(key)).as_int()
        }
        Token::DictClose => match value_in(operands, key)? {
            [Token::Number(number)] => {
                let is_whole = number.fract() == 0.0 && number.abs() < 1e15;
                is_whole.then_some(*number as i64)
            }
            _ => None,
        },
        _ => None,
    }
}

/// What of a stream is to be written anew for its lists to say no words, and what they are
/// to be by then.
#[derive(Default)]
pub(super) struct Quieted {
    /// The operations, each with what is to stand for it.
    pub(super) edits: Vec<(Range<usize>, Vec<u8>)>,
    /// The lists, by their names in the resources: none where the name is to stand for
    /// nothing.
    pub(super) lists: Vec<(Vec<u8>, Option<Dict>)>,
}

/// Has the stream `data` say what `told` has.
///
/// A list that the stream names in another sequence too, which goes on saying what it says,
/// is another by another name where it does not. A sequence that is no content of an element
/// any more has no list: it is an artifact (14.8.2.2), as what is left in it is, which is
/// blank.
pub(super) fn quieted(
    editor: &DocumentEditor,
    resources: &Dict,
    (data, sequences): (&[u8], &Sequences),
    told: &Told,
) -> Quieted {
    let mut quieted = Quieted::default();
    if told.is_nothing() {
        return quieted;
    }
    let table = lists_of(editor, resources);
    let written = |at: usize| data.get(sequences.place(at)).unwrap_or_default();
    let is_emptied = |at: usize| told.emptied.binary_search(&at).is_ok();
    let mut unnamed: BTreeSet<Vec<u8>> = BTreeSet::new();
    for sequence in told.emptied.iter().filter_map(|at| sequences.all.get(*at)) {
        let written = data.get(sequence.at.clone()).unwrap_or_default();
        unnamed.extend(name_in(written));
        let tag = match sequence.is_outermost {
            true => Some(Token::Name(b"Artifact".to_vec())),
            false => tag_of(written),
        };
        let mut with = Vec::new();
        write_operation(&mut with, tag.as_slice(), b"BMC");
        quieted.edits.push((sequence.at.clone(), with));
    }
    let mut named: BTreeMap<Vec<u8>, (Dict, Vec<usize>)> = BTreeMap::new();
    for &at in told.quiet.iter().filter(|at| !is_emptied(**at)) {
        match quiet_of(editor, &table, written(at)) {
            Some(Quiet::InPlace(with)) => quieted.edits.push((sequences.place(at), with)),
            Some(Quiet::Named(name, list)) => {
                let (_, places) = named.entry(name).or_insert((list, Vec::new()));
                places.push(at);
            }
            None => {}
        }
    }
    if named.is_empty() && unnamed.is_empty() {
        return quieted;
    }
    let others = (0..sequences.all.len()).filter(|at| told.quiet.binary_search(at).is_err());
    let others = others.filter(|at| !is_emptied(*at));
    let kept = crate::sort::set(others.filter_map(|at| name_in(written(at))));
    for name in unnamed {
        if !kept.contains(&name) && !named.contains_key(&name) {
            quieted.lists.push((name, None));
        }
    }
    let mut given: BTreeSet<Vec<u8>> = BTreeSet::new();
    for (name, (list, places)) in named {
        if !kept.contains(&name) {
            quieted.lists.push((name, Some(list)));
            continue;
        }
        let mut new = name;
        // It is one longer each time, and the names are finitely many.
        while given.contains(&new) || table.get(editor.intern(&new)).is_some() {
            new.push(b'q');
        }
        for at in places {
            quieted
                .edits
                .push((sequences.place(at), renamed(written(at), &new)));
        }
        given.insert(new.clone());
        quieted.lists.push((new, Some(list)));
    }
    quieted
}

/// The tag of the operation `written`, which stands before its list.
fn tag_of(written: &[u8]) -> Option<Token> {
    let (mut operands, _) = operation(written)?;
    let list = match operands.last()? {
        Token::DictClose => opening(&operands)?,
        _ => operands.len() - 1,
    };
    operands.truncate(list);
    operands.pop().filter(|tag| matches!(tag, Token::Name(_)))
}

/// The name of the list of the operation `written`, where it names one.
fn name_in(written: &[u8]) -> Option<Vec<u8>> {
    let (mut operands, _) = operation(written)?;
    match operands.pop()? {
        Token::Name(name) => Some(name),
        _ => None,
    }
}

/// The operation `written` with its list named `name`.
fn renamed(written: &[u8], name: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    if let Some((mut operands, operator)) = operation(written) {
        if let Some(last) = operands.last_mut() {
            *last = Token::Name(name.to_vec());
        }
        write_operation(&mut out, &operands, &operator);
    }
    out
}

/// What a filter does with a stream and all that it draws, and has none of their property
/// lists say words: for a stream that is to say none at all.
///
/// A list that is named says none under the same name from then on, for whatever else names
/// it in those resources. Where they are not to be another than they are the list is written
/// where its name was, and they have it as it was.
pub(super) struct Unsaid<F> {
    filter: F,
    /// Whether the lists are left as they are.
    is_left: bool,
    /// Whether the resources may be others.
    is_named: bool,
    /// How many say none any more.
    pub(super) marks: usize,
}

impl<F: DrawnFilter> Unsaid<F> {
    pub(super) fn new(filter: F, (is_left, is_named): (bool, bool)) -> Unsaid<F> {
        Unsaid {
            filter,
            is_left,
            is_named,
            marks: 0,
        }
    }

    pub(super) fn filter(&self) -> &F {
        &self.filter
    }
}

impl<F: DrawnFilter> DrawnFilter for Unsaid<F> {
    type Held = F::Held;

    fn begin(&mut self, how: How, around: Option<&mut Running<F::Held>>) -> F::Held {
        self.filter.begin(how, around)
    }

    fn operation(
        &mut self,
        at: &mut Running<F::Held>,
        operation: &Operation<'_>,
        state: &GraphicsState,
        objects: &mut Objects<'_>,
    ) {
        self.filter.operation(at, operation, state, objects);
        if self.is_left || !matches!(operation.operator, b"BDC" | b"DP") {
            return;
        }
        let properties = b"Properties";
        let own = |name: &[u8]| objects.own(at, (properties, name));
        let told = (operation.operands, operation.operator);
        let written = match quiet(objects.editor(), told, own) {
            None => return,
            Some(Quiet::InPlace(written)) => written,
            Some(Quiet::Named(name, list)) if self.is_named => {
                let name = objects.intern(&name);
                objects.replace_each(at, properties, |named, _| {
                    (named == name).then(|| Object::Dict(list.clone()))
                });
                self.marks += 1;
                return;
            }
            Some(Quiet::Named(_, list)) => {
                let mut operands = operation.operands.to_vec();
                operands.pop();
                spelled_out(objects.editor(), &Object::Dict(list), &mut operands);
                let mut out = Vec::new();
                write_operation(&mut out, &operands, operation.operator);
                out
            }
        };
        self.marks += 1;
        at.edits.remove();
        at.edits.withdraw();
        at.edits.write_bytes(&written);
    }

    fn draws(&mut self, at: &mut Running<F::Held>, drawn: Drawn<'_>) {
        self.filter.draws(at, drawn);
    }

    fn enters(&self, at: &Running<F::Held>) -> bool {
        self.filter.enters(at)
    }

    fn ran(&mut self, at: &mut Running<F::Held>, passed_over: bool) {
        self.filter.ran(at, passed_over);
    }

    fn declines(&self, held: &mut F::Held, repeats: bool) -> bool {
        self.filter.declines(held, repeats)
    }

    fn ended(&mut self, held: F::Held, came_to: CameTo, around: Option<&mut Running<F::Held>>) {
        self.filter.ended(held, came_to, around);
    }

    fn stays(&mut self, objects: &[ObjRef]) {
        self.filter.stays(objects);
    }

    fn keeps_glyphs(&self) -> bool {
        self.filter.keeps_glyphs()
    }

    fn flattened(&mut self, held: F::Held, flat: Flat, around: &mut Running<F::Held>) {
        self.filter.flattened(held, flat, around);
    }

    fn passes(&mut self, at: &mut Running<F::Held>, operation: &Operation<'_>) {
        self.filter.passes(at, operation);
    }

    fn reads_marks(&self) -> bool {
        self.filter.reads_marks()
    }

    fn marks(&mut self, at: &mut Running<F::Held>, mark: &Mark<'_>) {
        self.filter.marks(at, mark);
    }

    fn goes(&self, held: &F::Held) -> bool {
        self.filter.goes(held)
    }
}

/// Writes `value` as tokens of a content stream, which refers to nothing.
fn spelled_out(editor: &DocumentEditor, value: &Object, out: &mut Vec<Token>) {
    let named = |name: &Name| {
        let bytes = Resolve::name_bytes(editor, *name);
        Token::Name(bytes.map_or(Vec::new(), |bytes| bytes.to_vec()))
    };
    match value {
        Object::Null => out.push(Token::Null),
        Object::Bool(value) => out.push(Token::Bool(*value)),
        Object::Int(value) => out.push(Token::Number(*value as f64)),
        Object::Real(value) => out.push(Token::Number(*value)),
        Object::Name(name) => out.push(named(name)),
        Object::String(string) => out.push(Token::String(string.bytes.clone())),
        Object::Array(items) => {
            out.push(Token::ArrayOpen);
            items.iter().for_each(|item| spelled_out(editor, item, out));
            out.push(Token::ArrayClose);
        }
        Object::Dict(dict) => {
            out.push(Token::DictOpen);
            for (key, value) in dict.iter() {
                out.push(named(key));
                spelled_out(editor, value, out);
            }
            out.push(Token::DictClose);
        }
        // One that stands for something plain is that (`says`).
        Object::Ref(_) => match &*Resolve::resolve(editor, value) {
            plain @ (Object::Bool(_) | Object::Int(_) | Object::Real(_) | Object::Name(_)) => {
                spelled_out(editor, plain, out);
            }
            _ => out.push(Token::Null),
        },
        Object::Stream(_) => out.push(Token::Null),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What became of each sequence of `content`, where every `Tj` in it goes that shows an
    /// upper case letter, and what is drawn by a use or painted with one is of `uses`. The
    /// last of those is what the stream begins with.
    fn fates(content: &[&str], uses: &[Fate]) -> Vec<Fate> {
        let mut sequences = Sequences::default();
        for operation in content {
            match operation.split_once(' ') {
                Some((used, "Do")) => sequences.draws(used.parse().expect("a use")),
                Some((used, "scn")) => {
                    let used = Some(used.parse().expect("a use"));
                    for part in PARTS {
                        sequences.selects(part, used);
                    }
                }
                Some((_, "g")) => {
                    for part in PARTS {
                        sequences.selects(part, None);
                    }
                }
                Some((shown, "Tj")) => {
                    sequences.came(match shown.chars().all(char::is_uppercase) {
                        true => Fate::LOST,
                        false => Fate::STAYS,
                    })
                }
                _ => match *operation {
                    "q" => sequences.save(),
                    "Q" => sequences.restore(),
                    operator => sequences.reads(operator.as_bytes()),
                },
            }
            sequences.written(0..0);
        }
        let is_begun_lost = uses.last().is_some_and(|begun| begun.lost);
        let of = |used: usize| uses.get(used).copied().unwrap_or_default();
        sequences.fates(of, is_begun_lost)
    }

    const PARTS: [Part; 3] = [Part::Strokes, Part::Fills, Part::Mask];

    const BOTH: Fate = Fate {
        lost: true,
        stays: true,
    };

    /// What goes of one is gone of those around it, whether they have a list or not, and of
    /// none beside it; and an end that begins nowhere ends nothing.
    #[test]
    fn a_sequence_loses_what_those_in_it_do() {
        let nested = [
            "BDC", "BMC", "BDC", "A Tj", "EMC", "a Tj", "EMC", "EMC", "a Tj",
        ];
        assert_eq!(fates(&nested, &[]), [BOTH, Fate::LOST]);
        let beside = ["EMC", "BDC", "A Tj", "EMC", "BDC", "a Tj", "EMC", "A Tj"];
        assert_eq!(fates(&beside, &[]), [Fate::LOST, Fate::STAYS]);
        // One that does not end is open to the end.
        assert_eq!(
            fates(&["BDC", "A Tj", "BDC"], &[]),
            [Fate::LOST, Fate::default()]
        );
    }

    /// A point says something of what is around it, and of all the stream where that is none.
    #[test]
    fn a_point_is_of_what_it_stands_in() {
        let within = ["BDC", "DP", "A Tj", "EMC", "DP"];
        let lost = Fate::LOST;
        assert_eq!(fates(&within, &[]), [lost, lost, lost]);
        let beside = ["BDC", "DP", "a Tj", "EMC", "BDC", "A Tj", "EMC"];
        assert_eq!(fates(&beside, &[]), [Fate::STAYS, Fate::STAYS, lost]);
    }

    /// What another stream lost that is drawn in one is lost there, and what is painted with
    /// is lost where something is, as long as it is in force.
    #[test]
    fn what_another_stream_lost_is_lost_where_it_is_drawn() {
        let nothing = Fate::default();
        let drawn = [
            "BDC", "0 Do", "EMC", "BDC", "1 Do", "0 Do", "EMC", "BDC", "EMC",
        ];
        let came = fates(&drawn, &[Fate::STAYS, Fate::LOST, nothing]);
        assert_eq!(came, [Fate::STAYS, BOTH, nothing]);
        let painted = [
            "BDC", "a Tj", "EMC", "q", "BDC", "0 scn", "a Tj", "EMC", "BDC", "a Tj", "EMC", "BDC",
            "EMC", "BDC", "0 g", "a Tj", "EMC", "Q", "BDC", "a Tj", "EMC",
        ];
        let stays = Fate::STAYS;
        let came = fates(&painted, &[Fate::LOST, nothing]);
        assert_eq!(came, [stays, BOTH, BOTH, nothing, stays, stays]);
        // What the stream began with is in force until another is, and again after that.
        let came = fates(&painted, &[nothing, Fate::LOST]);
        assert_eq!(came, [BOTH, stays, stays, nothing, stays, BOTH]);
    }

    /// Each string of a list is found where it is written, whatever is written around it, and
    /// none that is of no list.
    #[test]
    fn the_strings_of_a_list_are_where_they_are_written() {
        let content = b"/Span <</ActualText(a)/Lang (en) /App <</B [ % (no)\n (b) /C <63>]>>\
                        >> BDC (d) Tj EMC /Name << /ActualText [(e)] >> DP /P /P1 BDC EMC";
        let strings = strings_in_lists(content);
        let read = |listed: &Listed| {
            let written = String::from_utf8_lossy(&content[listed.at.clone()]).into_owned();
            let bytes = String::from_utf8_lossy(&listed.bytes).into_owned();
            (written, bytes, listed.is_replacement)
        };
        let read: Vec<(String, String, bool)> = strings.iter().map(read).collect();
        let expected = [
            ("(a)", "a", true),
            ("(b)", "b", false),
            ("<63>", "c", false),
        ];
        let mut expected = expected.to_vec();
        expected.push(("(e)", "e", false));
        let expected = expected.iter().map(|(written, bytes, is_replacement)| {
            ((*written).to_owned(), (*bytes).to_owned(), *is_replacement)
        });
        assert_eq!(read, expected.collect::<Vec<_>>());
        for (damaged, count) in [
            (&b"/Span << /A (b) BDC"[..], 0),
            (b"<< /A >> BDC", 0),
            (b">> DP", 0),
            (b"<< (a) >> BDC", 1),
            (b"<< /A [ (a) >> >> DP", 0),
        ] {
            let found = strings_in_lists(damaged).len();
            assert_eq!(found, count, "{}", String::from_utf8_lossy(damaged));
        }
    }

    /// A list is told by what closes it, however little of it is one.
    #[test]
    fn a_list_is_what_its_last_operand_closes() {
        use Token::{ArrayClose, ArrayOpen, DictClose, DictOpen, Number};
        let one = Number(1.0);
        let nested = [one.clone(), DictOpen, DictOpen, DictClose, DictClose];
        assert_eq!(opening(&nested), Some(1));
        assert_eq!(opening(&[DictClose]), None);
        assert_eq!(opening(std::slice::from_ref(&one)), None);
        assert_eq!(opening(&[]), None);
        assert_eq!(
            value_length(&[ArrayOpen, one.clone(), ArrayClose, one.clone()]),
            3
        );
        assert_eq!(value_length(&[ArrayOpen, one]), 2);
        assert_eq!(value_length(&[]), 0);
    }
}
