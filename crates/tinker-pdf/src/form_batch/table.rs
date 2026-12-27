//! The table that a batch is filled from and that copies are gathered in, and the texts it is
//! read from and written as.

use std::borrow::Cow;
use std::collections::HashMap;
use std::mem::size_of;

use tinker_pdf_cos::{limits, FieldKind, FieldValue};

use super::export::{json_value, ObjectWriter, MAX_EXPORT_BYTES};
use super::{csv, lines_of, not_json, wrong, ExportError, ImportDefect, ImportError};
use crate::form_data::{FieldData, FormData, MAX_FORM_DATA_BYTES};
use crate::json::{self, Json, Value};
use crate::Document;

/// How many values a table has room for, a row one for each of its columns whether or not it
/// has something there: a file of comma-separated values has a comma for each.
const MAX_TABLE_VALUES: usize = 1 << 26;

/// Values for the fields of a form, a row for each copy of it.
///
/// A column is a field, by its fully qualified name (12.7.3.2), and what a row has in it is
/// what the field is given: a text, or the texts that are selected in a list box. A row that
/// has nothing in a column leaves the field as it is.
///
/// Forms that came back filled in become a table:
///
/// ```
/// # use tinker_pdf::form_batch::FormTable;
/// # use tinker_pdf::{Document, DocumentBuilder, NewField, NewFieldKind, Rect};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # for (name, y0) in [("name", 60.0), ("town", 20.0)] {
/// #     let rect = Rect { x0: 20.0, y0, x1: 180.0, y1: y0 + 20.0 };
/// #     let kind = NewFieldKind::Text { page: 0, rect, value: None, max_len: None };
/// #     editor.add_field(&NewField::new(name, kind))?;
/// # }
/// # let copy = |name: &str, town: &str| -> Result<Document, Box<dyn std::error::Error>> {
/// #     let mut editor = Document::open(editor.save(&Default::default()))?.editor();
/// #     editor.fill_field("name", name)?;
/// #     editor.fill_field("town", town)?;
/// #     Ok(Document::open(editor.save(&Default::default()))?)
/// # };
/// # let copies = [copy("Ada", "London")?, copy("Charles", "Walworth, Surrey")?];
/// let mut table = FormTable::default();
/// assert!(table.is_empty());
/// for copy in &copies {
///     assert!(table.push_copy(copy));
/// }
/// assert_eq!((table.columns(), table.len()), (&["name", "town"].map(String::from)[..], 2));
/// let text = table.to_csv();
/// assert_eq!(text, "name,town\r\nAda,London\r\nCharles,\"Walworth, Surrey\"\r\n");
/// assert_eq!(FormTable::from_csv(&text)?, table);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FormTable {
    columns: Columns,
    /// The columns that each row has something in, with what that is, in the order in which
    /// it was said.
    rows: Vec<Vec<(usize, FieldValue)>>,
}

/// The names of the fields, and where each is among them.
#[derive(Clone, Debug)]
struct Columns {
    names: Vec<String>,
    /// The places by the parts of the names, between the full stops: a group that a hundred
    /// thousand fields are in is looked for once, and not in the name of each.
    tree: Vec<Node>,
    /// What there is room for of both, in bytes.
    left: usize,
}

/// A part of a name, after those that led to it. The first of a tree is before any part.
#[derive(Clone, Debug, Default)]
struct Node {
    column: Option<usize>,
    next: HashMap<String, usize>,
}

impl Default for Columns {
    fn default() -> Columns {
        Columns {
            names: Vec::new(),
            tree: vec![Node::default()],
            left: MAX_FORM_DATA_BYTES,
        }
    }
}

impl PartialEq for Columns {
    fn eq(&self, other: &Columns) -> bool {
        self.names == other.names
    }
}

impl Columns {
    /// The node after every part of `name`, from the node `from`, which is 0 for the first.
    /// `None` where there is no room for one that there was none of.
    fn walk(&mut self, from: usize, name: &str) -> Option<usize> {
        let mut at = from;
        for part in name.split('.') {
            let new = self.tree.len();
            let node = self.tree.get_mut(at)?;
            at = match node.next.get(part) {
                Some(next) => *next,
                None => {
                    let room = size_of::<Node>() + size_of::<(String, usize)>() + part.len();
                    self.left = self.left.checked_sub(room)?;
                    node.next.insert(part.to_owned(), new);
                    self.tree.push(Node::default());
                    new
                }
            };
        }
        Some(at)
    }

    /// The column at `node`, made for the field `name` where there is none. `None` where
    /// there is no room for its name.
    fn at(&mut self, node: usize, name: &str) -> Option<usize> {
        let new = self.names.len();
        let node = self.tree.get_mut(node)?;
        if node.column.is_none() {
            self.left = self.left.checked_sub(size_of::<String>() + name.len())?;
            node.column = Some(new);
            self.names.push(name.to_owned());
        }
        node.column
    }

    /// Leaves the first `count` of them.
    fn cut(&mut self, count: usize) {
        for name in self.names.drain(count.min(self.names.len())..) {
            self.left += size_of::<String>() + name.len();
        }
        for node in &mut self.tree {
            node.column = node.column.filter(|column| *column < count);
        }
    }
}

impl FormTable {
    /// Reads comma-separated values (RFC 4180): the names of the fields first, and then a
    /// record for each row, with a value for every field.
    ///
    /// A value that is empty is none, and the row says nothing of its field; one that is
    /// empty in quotation marks, `""`, is a text of no characters. The texts that are selected
    /// in a list box are a value of as many lines, where they are several. A line may be ended
    /// by a line feed or by a carriage return alone, and one with nothing on it is no row,
    /// unless there is but one field that it can have nothing for.
    ///
    /// # Errors
    ///
    /// [`ImportError`], with the line on which the text is no table.
    pub fn from_csv(text: &str) -> Result<FormTable, ImportError> {
        let syntax = |(line, what): csv::NotCsv| wrong(line, ImportDefect::Syntax(what.into()));
        let mut records = csv::Records::of(text);
        let mut cells = Vec::new();
        let first = records.next(&mut cells).map_err(syntax)?;
        let first = first.ok_or_else(|| syntax((1, "the names of the fields")))?;
        let mut table = FormTable::default();
        for (at, cell) in cells.iter().enumerate() {
            if cell.text.is_empty() {
                return Err(wrong(first, ImportDefect::Unnamed));
            }
            let node = table.columns.walk(0, &cell.text);
            match node.and_then(|node| table.columns.at(node, &cell.text)) {
                Some(column) if column == at => {}
                Some(_) => return Err(wrong(first, ImportDefect::Twice(cell.text.to_string()))),
                None => return Err(wrong(first, ImportDefect::TooLarge)),
            }
        }
        let columns = table.columns.names.len();
        while let Some(line) = records.next(&mut cells).map_err(syntax)? {
            let is_blank = matches!(&cells[..], [only] if only.is_none());
            if is_blank && columns > 1 {
                continue;
            }
            if cells.len() != columns {
                let values = cells.len();
                return Err(wrong(line, ImportDefect::Width { values, columns }));
            }
            let said = cells.iter().enumerate().filter(|(_, cell)| !cell.is_none());
            let said = said.map(|(at, cell)| (at, FieldValue::Text(cell.text.to_string())));
            table.rows.push(said.collect());
            if !table.is_held() {
                return Err(wrong(line, ImportDefect::TooLarge));
            }
        }
        Ok(table)
    }

    /// Reads JSON (RFC 8259): a list of objects, one for each row, or the object of a single
    /// one.
    ///
    /// The members of an object are the fields it has something for: a text; a number, which
    /// is the text it is written as; `true` or `false`; or a list of these, the texts that are
    /// selected in a list box, any number of them. One that is `null` is none. One that is an
    /// object has the fields of a group: `{"person": {"name": "Ada"}}` says of the field
    /// `person.name` what `{"person.name": "Ada"}` does.
    ///
    /// ```
    /// # use tinker_pdf::form_batch::FormTable;
    /// let table = FormTable::from_json(
    ///     r#"[{"person": {"name": "Ada", "born": 1815}}, {"person": {"name": "Charles"}}]"#,
    /// )?;
    /// assert_eq!(table.columns(), ["person.name", "person.born"]);
    /// let second = table.row(1).ok_or("one row")?;
    /// assert_eq!(second.fields.len(), 1, "it says nothing of when he was born");
    /// assert_eq!(FormTable::from_json(&table.to_json()?)?, table);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// [`ImportError`], with the line on which the text is no table.
    pub fn from_json(text: &str) -> Result<FormTable, ImportError> {
        // The list of the rows, one of them, the groups that a field is in, and a list of
        // what is selected.
        let read = json::read(text, limits::MAX_NEST_DEPTH + 3).map_err(not_json)?;
        let rows = match read.value {
            Value::List(rows) => rows,
            row @ Value::Object(_) => vec![Json {
                line: read.line,
                value: row,
            }],
            _ => {
                let what = "a list of the rows, or the object of one";
                return Err(wrong(read.line, ImportDefect::Syntax(what.into())));
            }
        };
        let mut table = FormTable::default();
        // For each column, the row that last said something of it, counted from 1.
        let mut said = Vec::new();
        for Json { line, value } in rows {
            let Value::Object(members) = value else {
                let what = "the object of a row";
                return Err(wrong(line, ImportDefect::Syntax(what.into())));
            };
            let row = table.row_of(members, &mut said)?;
            table.rows.push(row);
            if !table.is_held() {
                return Err(wrong(line, ImportDefect::TooLarge));
            }
        }
        Ok(table)
    }

    /// What the object of `members`, the next row, says of each field.
    fn row_of(
        &mut self,
        members: Vec<(String, Json)>,
        said: &mut Vec<usize>,
    ) -> Result<Vec<(usize, FieldValue)>, ImportError> {
        let number = self.rows.len() + 1;
        let mut row = Vec::new();
        // The objects that the member in hand is in, each with how long the name of its
        // group is, and the node that this leads to.
        let mut open = vec![(members.into_iter(), 0, 0)];
        let mut called = String::new();
        while let Some((members, length, group)) = open.last_mut() {
            called.truncate(*length);
            let group = *group;
            let Some((name, Json { line, value })) = members.next() else {
                open.pop();
                continue;
            };
            let too_large = || wrong(line, ImportDefect::TooLarge);
            let node = self.columns.walk(group, &name).ok_or_else(too_large)?;
            if open.len() > 1 {
                called.push('.');
            }
            called.push_str(&name);
            let value = match value {
                Value::Object(members) => {
                    open.push((members.into_iter(), called.len(), node));
                    continue;
                }
                Value::Null => Some(FieldValue::None),
                Value::List(items) => {
                    let texts = items.into_iter().map(|item| text_of(item.value));
                    texts.collect::<Option<_>>().map(FieldValue::Many)
                }
                one => text_of(one).map(FieldValue::Text),
            };
            let of_it = || called.clone();
            let value = value.ok_or_else(|| wrong(line, ImportDefect::Value(of_it())))?;
            if called.is_empty() {
                return Err(wrong(line, ImportDefect::Unnamed));
            }
            let column = self.columns.at(node, &called).ok_or_else(too_large)?;
            said.resize(said.len().max(column + 1), 0);
            if let Some(last) = said.get_mut(column) {
                if std::mem::replace(last, number) == number {
                    return Err(wrong(line, ImportDefect::Twice(of_it())));
                }
            }
            if value != FieldValue::None {
                row.push((column, value));
            }
        }
        Ok(row)
    }

    /// Whether the table is no larger than one is to be.
    fn is_held(&self) -> bool {
        self.rows.len().saturating_mul(self.columns.names.len()) <= MAX_TABLE_VALUES
    }

    /// The table as comma-separated values (RFC 4180), as [`FormTable::from_csv`] reads them:
    /// a record of the names of the fields, and one for each row.
    ///
    /// Several selections are a line each of their value; one of them that is empty, begins
    /// with a quotation mark or has a control character in it is written as a string of JSON,
    /// which [`fill`](super::fill) takes for what it says. Where a row has nothing the value is
    /// empty, and a text of no characters is two quotation marks. Of a table without a column
    /// there is nothing to write.
    #[must_use]
    pub fn to_csv(&self) -> String {
        let mut out = String::new();
        let names = &self.columns.names;
        if names.is_empty() {
            return out;
        }
        let first = names.iter().map(|name| Some(Cow::Borrowed(name.as_str())));
        csv::write_record(&mut out, first);
        let mut cells = vec![None; names.len()];
        for row in &self.rows {
            for (column, value) in row {
                if let Some(cell) = cells.get_mut(*column) {
                    *cell = match value {
                        FieldValue::Text(text) | FieldValue::State(text) => {
                            Some(Cow::Borrowed(text.as_str()))
                        }
                        FieldValue::Many(texts) => Some(Cow::Owned(lines_of(texts))),
                        FieldValue::None => None,
                    };
                }
            }
            csv::write_record(&mut out, cells.iter_mut().map(Option::take));
        }
        out
    }

    /// The table as JSON (RFC 8259), as [`FormTable::from_json`] reads it: a list of an object
    /// for each row, whose members are the fields that the row has something for, each with
    /// its text or the list of those that are selected. The first says of every other field
    /// that it has nothing for it, so that no column is lost, nor its place.
    ///
    /// # Errors
    ///
    /// [`ExportError::TooLarge`], where that is more than 2^28 bytes: each row has the names of
    /// its fields. [`FormTable::to_csv`] has them once.
    pub fn to_json(&self) -> Result<String, ExportError> {
        self.json_within(MAX_EXPORT_BYTES)
    }

    /// [`FormTable::to_json`], of a text of `most` bytes at most.
    fn json_within(&self, most: usize) -> Result<String, ExportError> {
        let mut out = String::from("[");
        // What the first row has in each column.
        let mut first = vec![None; self.columns.names.len()];
        for (column, value) in self.rows.first().into_iter().flatten() {
            if let Some(cell) = first.get_mut(*column) {
                *cell = Some(value);
            }
        }
        let first = self.columns.names.iter().map(String::as_str).zip(first);
        for at in 0..self.rows.len() {
            out.push_str(if at == 0 { "\n" } else { ",\n" });
            let mut object = ObjectWriter::of(&mut out);
            let mut write = |name: &str, value: Option<&FieldValue>| {
                let to = object.key(name);
                match value {
                    Some(value) => json_value(to, value),
                    None => to.push_str("null"),
                }
                (object.len() <= most).then_some(())
            };
            let written = match at {
                0 => first
                    .clone()
                    .try_for_each(|(name, value)| write(name, value)),
                _ => self
                    .values(at)
                    .try_for_each(|(name, value)| write(name, Some(value))),
            };
            written.ok_or(ExportError::TooLarge)?;
            object.end();
        }
        out.push_str(if self.rows.is_empty() { "]\n" } else { "\n]\n" });
        match out.len() > most {
            true => Err(ExportError::TooLarge),
            false => Ok(out),
        }
    }

    /// Adds a row of what the fields of `copy` have, a form that was filled in, as data
    /// exported of it has them ([`Field::exported_value`](crate::Field::exported_value)): how
    /// many returned copies come to one table, whose columns are the fields of the form, and
    /// those besides that any of them has.
    ///
    /// A push button and a signature field have no column: the one never has a value, and that
    /// of the other is no text (12.7.4.2.2, 12.7.4.5).
    ///
    /// False, and nothing was added, where the table has no room for it ([`FormTable::push`]).
    #[must_use = "a copy there is no room for is not added"]
    pub fn push_copy(&mut self, copy: &Document) -> bool {
        let mut fields = copy.form_fields();
        fields.retain(|field| {
            let has_none = [FieldKind::PushButton, FieldKind::Signature];
            !has_none.contains(&field.kind)
        });
        self.push(&FormData::from_fields(&fields))
    }

    /// Adds a row of what `data` has, with a column for each field that there was none for.
    /// Of a field that `data` has twice, the row has what it has last, and one with no name is
    /// passed over.
    ///
    /// False, and nothing was added, where the table has no room for it: for more than 2^26
    /// values, a row having one for each column, or for more of the fields' names than
    /// [`MAX_FORM_DATA_BYTES`].
    ///
    /// ```
    /// # use tinker_pdf::form_batch::FormTable;
    /// # use tinker_pdf::FieldValue;
    /// # use tinker_pdf::form_data::{FieldData, FormData};
    /// let mut table = FormTable::from_csv("name\r\nAda\r\n")?;
    /// let (name, value) = ("town".to_string(), FieldValue::Text("London".to_string()));
    /// let data = FormData { fields: vec![FieldData { name, value }], ..FormData::default() };
    /// // A row of a field that there was no column for yet.
    /// assert!(table.push(&data));
    /// assert_eq!(table.columns(), ["name", "town"]);
    /// assert_eq!(table.row(1).map(|row| row.fields), Some(data.fields));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use = "a row there is no room for is not added"]
    pub fn push(&mut self, data: &FormData) -> bool {
        let before = self.columns.names.len();
        let mut row: Vec<(usize, FieldValue)> = Vec::new();
        let mut places = HashMap::new();
        let mut is_held = true;
        let named = data.fields.iter().filter(|field| !field.name.is_empty());
        for FieldData { name, value } in named {
            let node = self.columns.walk(0, name);
            let Some(column) = node.and_then(|node| self.columns.at(node, name)) else {
                is_held = false;
                break;
            };
            if *value == FieldValue::None {
                continue;
            }
            let at = *places.entry(column).or_insert(row.len());
            match row.get_mut(at) {
                Some((_, there)) => there.clone_from(value),
                None => row.push((column, value.clone())),
            }
        }
        self.rows.push(row);
        if is_held && self.is_held() {
            return true;
        }
        self.rows.pop();
        self.columns.cut(before);
        false
    }

    /// The names of the fields that there is a column for, in their order.
    #[must_use]
    pub fn columns(&self) -> &[String] {
        &self.columns.names
    }

    /// How many rows there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Whether there is no row.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// What the row at `at`, counted from 0, has: each field it says something of, with that.
    #[must_use]
    pub fn row(&self, at: usize) -> Option<FormData> {
        self.rows.get(at)?;
        let fields = self.values(at).map(|(name, value)| FieldData {
            name: name.to_owned(),
            value: value.clone(),
        });
        Some(FormData {
            fields: fields.collect(),
            ..FormData::default()
        })
    }

    /// The fields that the row at `at` says something of, each with that.
    pub(super) fn values(&self, at: usize) -> impl Iterator<Item = (&str, &FieldValue)> {
        let row = self.rows.get(at).map(Vec::as_slice).unwrap_or_default();
        row.iter().filter_map(|(column, value)| {
            let name = self.columns.names.get(*column)?;
            Some((name.as_str(), value))
        })
    }
}

/// What a value of JSON is as the text of a field, where it is one.
pub(super) fn text_of(value: Value) -> Option<String> {
    match value {
        Value::Text(text) => Some(text),
        Value::Number(number) => Some(number.written),
        Value::Bool(is_on) => Some(is_on.to_string()),
        Value::Null | Value::List(_) | Value::Object(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failed(read: Result<FormTable, ImportError>) -> (u32, ImportDefect) {
        let error = read.expect_err("no table");
        (error.line, error.defect)
    }

    fn syntax(line: u32, what: &str) -> (u32, ImportDefect) {
        (line, ImportDefect::Syntax(what.to_owned()))
    }

    #[test]
    fn a_text_that_is_no_table_is_told_with_its_line() {
        let csv = |text: &str| failed(FormTable::from_csv(text));
        assert_eq!(csv(""), syntax(1, "the names of the fields"));
        assert_eq!(csv("a,,b\n"), (1, ImportDefect::Unnamed));
        assert_eq!(csv("a,b,a\n"), (1, ImportDefect::Twice("a".to_owned())));
        let values = |values, columns| ImportDefect::Width { values, columns };
        assert_eq!(csv("a,b\n1,2\n\"1\n\",2,3\n"), (3, values(3, 2)));
        assert_eq!(csv("a,b\n\n1\n"), (3, values(1, 2)));
        assert_eq!(
            csv("a,b\n1,\"2"),
            syntax(2, "the quotation mark after a value")
        );

        let json = |text: &str| failed(FormTable::from_json(text));
        let rows = "a list of the rows, or the object of one";
        assert_eq!(json("\n7"), syntax(2, rows));
        assert_eq!(json("[{},\n[]]"), syntax(2, "the object of a row"));
        assert_eq!(json("{\"a\" 1}"), syntax(1, "`:`"));
        assert_eq!(
            json("{\"a\":\n[1,[2]]}"),
            (2, ImportDefect::Value("a".to_owned()))
        );
        assert_eq!(json("{\"\": 1}"), (1, ImportDefect::Unnamed));
        let twice = "[{\"a.b\": 1},\n{\"a\": {\"b\": null},\n\"a.b\": 1}]";
        assert_eq!(json(twice), (3, ImportDefect::Twice("a.b".to_owned())));
    }

    /// With one column, a line with nothing on it is a row that has nothing.
    #[test]
    fn a_blank_line_is_a_row_of_a_single_column() {
        let of = |text| FormTable::from_csv(text).expect("a table").len();
        assert_eq!(of("a\n1\n\n2\n"), 3);
        assert_eq!(of("a,b\n1,\n\n2,\n"), 2);
    }

    #[test]
    fn a_table_has_room_for_so_many_values() {
        const SIDE: usize = 1 << 13;
        let wide: Vec<String> = (0..SIDE).map(|at| format!("\"{at}\":{at}")).collect();
        let rows = |rows: usize| format!("[{{{}}}{}]", wide.join(","), ",{}".repeat(rows - 1));
        let mut full = FormTable::from_json(&rows(SIDE)).expect("2^26 values");
        assert_eq!((full.len(), full.columns().len()), (SIDE, SIDE));
        let one_more = failed(FormTable::from_json(&rows(SIDE + 1)));
        assert_eq!(one_more, (1, ImportDefect::TooLarge));
        assert!(!full.push(&FormData::default()));
        assert_eq!(full.len(), SIDE);
    }

    /// A row says its fields in its own order, and the first of a table may say them in another
    /// than its columns have; and what is written as JSON is all of it or nothing.
    #[test]
    fn a_table_is_written_by_its_columns() {
        let mut table = FormTable::from_csv("a,b\n").expect("a table");
        assert_eq!(table.to_csv(), "a,b\r\n");
        assert_eq!(table.to_json().as_deref(), Ok("[]\n"));
        let fields = [("b", "1"), ("a", "2")].map(|(name, value)| FieldData {
            name: name.to_owned(),
            value: FieldValue::Text(value.to_owned()),
        });
        let row = FormData {
            fields: fields.to_vec(),
            ..FormData::default()
        };
        assert!(table.push(&row) && table.push(&row));
        assert_eq!(table.to_csv(), "a,b\r\n2,1\r\n2,1\r\n");
        let json = "[\n{\"a\":\"2\",\"b\":\"1\"},\n{\"b\":\"1\",\"a\":\"2\"}\n]\n";
        assert_eq!(table.to_json().as_deref(), Ok(json));
        assert!(table.json_within(json.len()).is_ok());
        for most in [json.len() - 1, 20, 2] {
            assert_eq!(
                table.json_within(most),
                Err(ExportError::TooLarge),
                "{most}"
            );
        }
        assert_eq!(FormTable::default().to_csv(), "");
    }

    /// The names that a group is said for are as long as they are many: a megabyte that two
    /// hundred fields are in is two hundred of it.
    #[test]
    fn a_table_has_room_for_so_much_of_its_names() {
        let group = "g".repeat(1 << 20);
        let fields =
            |count: usize| -> Vec<String> { (0..count).map(|at| format!("\"{at}\":0")).collect() };
        let text = |count| format!("{{\"{group}\":{{{}}}}}", fields(count).join(","));
        assert!(FormTable::from_json(&text(32)).is_ok());
        let failed = failed(FormTable::from_json(&text(200)));
        assert_eq!(failed, (1, ImportDefect::TooLarge));

        // And one that is added says nothing where there is no room for all of it.
        let value = FieldValue::Text(String::new());
        let data = |name: String| FormData {
            fields: vec![FieldData {
                name,
                value: value.clone(),
            }],
            ..FormData::default()
        };
        let mut table = FormTable::default();
        for at in 0..31 {
            assert!(table.push(&data(format!("{group}.{at}"))));
        }
        let mut more = data("before".to_owned());
        let rest = (31..100).map(|at| FieldData {
            name: format!("{group}.{at}"),
            value: value.clone(),
        });
        more.fields.extend(rest);
        assert!(!table.push(&more));
        assert_eq!((table.len(), table.columns().len()), (31, 31));
        assert!(table.push(&data("after".to_owned())));
        assert_eq!(table.columns().last().map(String::as_str), Some("after"));
        assert_eq!(table.row(31), Some(data("after".to_owned())));
    }
}
