//! Portfolios written (12.3.5): a document made one, its fields, its folders and its order
//! changed, what is listed of a file, and a file moved from one folder to another.
//!
//! Its files are the document's attached files, which `files.rs` writes: one is put in a
//! folder by the name it is attached under ([`PortfolioFolder::file_name`]).
//!
//! What is written reads back through [`crate::collection`]. A call that refuses writes
//! nothing.

use std::collections::{BTreeSet, HashMap, HashSet};

use super::docops::pdf_date;
use super::files::{filed, is_name};
use super::{without, AttachError, DocumentEditor};
use crate::collection::{
    self, in_folder, Folders, Portfolio, PortfolioDetail, PortfolioField, PortfolioFieldKind,
    PortfolioFolder, PortfolioValue, PortfolioView, Reading,
};
use crate::limits;
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object, PdfString};
use crate::resolve::Resolve;
use crate::text_string::{decode_text_string, encode_text_string, parse_date, Date};

/// Why a call that writes a portfolio did not, and wrote nothing.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::collection::{Portfolio, PortfolioFolder};
/// # use tinker_pdf_cos::{
/// #     CosDocument, DocumentBuilder, DocumentEditor, PortfolioError,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// let mut everything = PortfolioFolder::new("All files");
/// everything.folders = vec![PortfolioFolder::new("Plans"), PortfolioFolder::new("plans")];
/// let folders = Portfolio { folders: Some(everything), ..Portfolio::default() };
/// let refused = editor.set_portfolio(Some(&folders));
/// assert_eq!(refused, Err(PortfolioError::FolderTwice("plans".to_string())));
/// assert!(!editor.is_dirty());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PortfolioError {
    /// The trailer has no `/Root` naming a catalog.
    ///
    /// Remedy: repair the document first (`Document::repaired`), or open a
    /// whole copy of it.
    NoCatalog,
    /// The file that is asked for is not one of the document's, or its files cannot be
    /// written anew.
    File(AttachError),
    /// A field has no key, or one that another has or that the document needs for itself
    /// (`Type`).
    ///
    /// Remedy: give each field a key of its own that is not `Type`.
    FieldKey(String),
    /// What is sorted by, or listed of a file or a folder, is under a field that the
    /// portfolio does not have.
    ///
    /// Remedy: name a field that the portfolio has, or add the field to it.
    NoSuchField(String),
    /// What is listed under the field of this key is not of its kind: a text, a date or a
    /// finite number where it lists that, and nothing where it lists what is known of the
    /// file itself.
    ///
    /// Remedy: give a value of the field's own kind.
    WrongKind(String),
    /// The files are to be shown by a navigator of the document's own, and it has none.
    ///
    /// Remedy: ask for the details, the tiles or none of them as the view.
    NoNavigator,
    /// No folder has this number.
    ///
    /// Remedy: name a folder by a number that the portfolio has, or add the
    /// folder.
    NoSuchFolder(u32),
    /// Two folders have this number.
    ///
    /// Remedy: give each folder a number of its own.
    FolderNumber(u32),
    /// A folder's name is none that a file can have: nothing, more than 255 characters, a
    /// control character or one of `/ \ : * ? " < > |` in it, or a full stop at its end.
    ///
    /// Remedy: give the folder a name that a file can have.
    FolderName(String),
    /// Two folders that are in one folder have this name, whether its letters are capitals
    /// or not.
    ///
    /// Remedy: give the two folders different names, in more than their
    /// capitals.
    FolderTwice(String),
    /// The folder of this number is not among those the portfolio is to have, and this file
    /// is in it.
    ///
    /// Remedy: move the file elsewhere first with
    /// `DocumentEditor::move_portfolio_file`, or keep its folder.
    FolderInUse {
        /// The folder's number.
        folder: u32,
        /// The name the file is filed under.
        file: String,
    },
    /// More folders than are read of a document, or one that is further down than is read.
    ///
    /// Remedy: use fewer folders, or folders less deep in each other.
    TooManyFolders,
    /// A date with a part out of range (7.9.4).
    ///
    /// Remedy: give a date that the calendar has.
    Date(Date),
}

impl core::fmt::Display for PortfolioError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            PortfolioError::NoCatalog => f.write_str("the document has no catalog"),
            PortfolioError::File(error) => error.fmt(f),
            PortfolioError::FieldKey(key) => {
                write!(f, "{key:?} is not a key that one field can have")
            }
            PortfolioError::NoSuchField(key) => write!(f, "the portfolio has no field {key:?}"),
            PortfolioError::WrongKind(key) => {
                write!(f, "what is listed under {key:?} is not of its kind")
            }
            PortfolioError::NoNavigator => {
                f.write_str("the document has no navigator to show its files by")
            }
            PortfolioError::NoSuchFolder(id) => write!(f, "no folder has the number {id}"),
            PortfolioError::FolderNumber(id) => write!(f, "two folders have the number {id}"),
            PortfolioError::FolderName(name) => write!(f, "{name:?} cannot be a folder's name"),
            PortfolioError::FolderTwice(name) => {
                write!(f, "two folders beside each other are called {name:?}")
            }
            PortfolioError::FolderInUse { folder, file } => {
                write!(f, "the folder {folder} has the file {file:?} in it")
            }
            PortfolioError::TooManyFolders => {
                f.write_str("more folders, or one further down, than a reader follows")
            }
            PortfolioError::Date(date) => write!(f, "{date:?} is not a date 7.9.4 can spell"),
        }
    }
}

impl std::error::Error for PortfolioError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            PortfolioError::File(error) => Some(error),
            _ => None,
        }
    }
}

impl From<AttachError> for PortfolioError {
    fn from(error: AttachError) -> PortfolioError {
        match error {
            AttachError::NoCatalog => PortfolioError::NoCatalog,
            other => PortfolioError::File(other),
        }
    }
}

/// The portfolio a document has, as its editor finds it.
#[derive(Default)]
struct Now {
    /// `/Collection`, and the object it is where it is one of its own.
    dict: Dict,
    holder: Option<ObjRef>,
    fields: Vec<PortfolioField>,
    folders: Option<Folders>,
}

impl Now {
    /// The folders there are and the object each of them is, by their numbers.
    fn by_number(&self) -> HashMap<u32, (&PortfolioFolder, ObjRef)> {
        let folders = self.folders.iter();
        folders
            .flat_map(|folders| folders.root.flatten().into_iter().zip(&folders.objects))
            .filter_map(|(folder, r)| Some((folder.id?, (folder, *r))))
            .collect()
    }
}

impl DocumentEditor {
    /// Makes the document the portfolio that `portfolio` says (12.3.5), whether or not it
    /// is one already. With `None` it is none any longer: its files stay attached, each
    /// under the name it has.
    ///
    /// To change a portfolio, change what [`crate::collection::portfolio`] reads of it and
    /// hand that back. A folder is known by its number, so one that is moved into another
    /// or renamed keeps its files. One that is left out is deleted, and no file may be in
    /// it by then ([`DocumentEditor::move_portfolio_file`],
    /// [`DocumentEditor::detach_file`]). A field that is left out takes with it what the
    /// files list under it.
    ///
    /// What the document says of its portfolio and a [`Portfolio`] does not, such as the
    /// colours it is shown in or the picture of a folder, stays. The numbers that a root
    /// folder says are free (`/Free`) are of the folders that were there, and go.
    ///
    /// Two files are listed with what each cost, the dearest first:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::collection::{
    /// #     portfolio, portfolio_files, Portfolio, PortfolioDetail, PortfolioField,
    /// #     PortfolioFieldKind, PortfolioSort, PortfolioValue,
    /// # };
    /// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor, EmbeddedFile};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// let list = Portfolio {
    ///     fields: vec![
    ///         PortfolioField::new("file", "File", PortfolioFieldKind::FileName),
    ///         PortfolioField::new("cost", "Cost", PortfolioFieldKind::Number),
    ///     ],
    ///     sort: vec![PortfolioSort { field: "cost".to_string(), ascending: false }],
    ///     ..Portfolio::default()
    /// };
    /// editor.set_portfolio(Some(&list))?;
    /// for (name, cost) in [("chairs.pdf", 340.0), ("tables.pdf", 1200.0)] {
    ///     let name = name.to_string();
    ///     let file = EmbeddedFile { filename: name.clone(), name, ..EmbeddedFile::default() };
    ///     editor.attach_file(&file)?;
    ///     let cost = PortfolioDetail::new("cost", PortfolioValue::Number(cost));
    ///     editor.set_portfolio_details(&file.name, &[cost])?;
    /// }
    /// assert_eq!(portfolio(&editor), Some(list));
    /// let listed = &portfolio_files(&editor)[1];
    /// assert_eq!(listed.name, "tables.pdf");
    /// assert_eq!(listed.details[0].value, Some(PortfolioValue::Number(1200.0)));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// [`PortfolioError`], and then **nothing was written**.
    pub fn set_portfolio(&mut self, portfolio: Option<&Portfolio>) -> Result<(), PortfolioError> {
        let _entry = self.enter("set_portfolio");
        let key = self.intern(b"Collection");
        let catalog = self.catalog().ok_or(PortfolioError::NoCatalog)?;
        let now = self.portfolio_now();
        let left = catalog
            .get(key)
            .map_or_else(Vec::new, |value| self.referred(value, None));
        let objects = now.folders.iter().flat_map(|folders| &folders.objects);
        let left: Vec<ObjRef> = left.into_iter().chain(objects.copied()).collect();
        let Some(portfolio) = portfolio else {
            if catalog.contains_key(key) {
                self.update_catalog(|catalog| *catalog = without(catalog, key));
                self.let_go(left);
            }
            return Ok(());
        };

        let entries = self.files_to_change()?;
        check_fields(portfolio)?;
        let initial = match &portfolio.initial {
            None => None,
            Some(name) => {
                let of_it = entries.iter().find(|(key, _)| is_name(key, name));
                let missing = || AttachError::NotAttached(name.clone());
                Some(of_it.ok_or_else(missing)?.0.clone())
            }
        };
        let navigator = self.intern(b"Navigator");
        if portfolio.view == PortfolioView::Navigator && !now.dict.contains_key(navigator) {
            return Err(PortfolioError::NoNavigator);
        }
        let numbers = numbered(portfolio, &now, &entries)?;
        let items = self.items_without(&now, portfolio, &entries)?;

        self.transaction(|editor| {
            let folders = editor.put_folders(portfolio, &now, &numbers)?;
            let mut dict = now.dict.clone();
            dict.insert(Name::TYPE, editor.name_object(b"Collection"));
            let entries = [
                (&b"Schema"[..], editor.schema(&portfolio.fields)),
                (b"View", Some(editor.name_object(portfolio.view.name()))),
                (
                    b"D",
                    initial.map(|name| Object::String(PdfString::literal(name))),
                ),
                (b"Sort", editor.sort(portfolio)),
                (b"Folders", folders.map(Object::Ref)),
            ];
            for (key, value) in entries {
                let key = editor.intern(key);
                match value {
                    Some(value) => {
                        dict.insert(key, value);
                    }
                    None => dict = without(&dict, key),
                }
            }
            match now.holder {
                Some(r) => editor.put(r, Object::Dict(dict)),
                None => {
                    editor.update_catalog(|catalog| {
                        catalog.insert(key, Object::Dict(dict));
                    });
                }
            }
            let left = left.into_iter().chain(editor.put_items(items)?);
            editor.let_go(left.collect());
            Ok(())
        })
    }

    /// Says what the portfolio lists of the file that is filed under `file`, in the place of
    /// what it says now (7.11.6): `details`, each under a field of the portfolio's and of
    /// that field's kind. One that the file has already is kept as it is stated.
    ///
    /// # Errors
    ///
    /// [`PortfolioError`], and then **nothing was written**.
    pub fn set_portfolio_details(
        &mut self,
        file: &str,
        details: &[PortfolioDetail],
    ) -> Result<(), PortfolioError> {
        let _entry = self.enter("set_portfolio_details");
        let entries = self.files_to_change()?;
        let (at, value) = filed(&entries, file)?;
        let (_, spec) = self.dictionary_that_is(value).unwrap_or_default();
        let fields = self.portfolio_now().fields;
        let was = Resolve::resolve_key(self, &spec, self.intern(b"CI"));
        let item = self.item(was.as_dict(), details, &fields)?;
        self.transaction(|editor| {
            let left = editor.put_items(vec![Listed { at, spec, item }])?;
            editor.let_go(left);
            Ok(())
        })
    }

    /// Moves the file that is filed under `file` into the folder of the number `folder`, or
    /// with `None` into the one that everything is in. Returns the name it is filed under
    /// now, which says where it is ([`PortfolioFolder::file_name`]).
    ///
    /// The file that is opened first stays that. An action that goes to the file by its name
    /// (12.6.4.4) is left with the name it had.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::collection::{portfolio_files, Portfolio, PortfolioFolder};
    /// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor, EmbeddedFile};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// # editor.attach_file(&EmbeddedFile {
    /// #     name: "plan.pdf".to_string(),
    /// #     filename: "plan.pdf".to_string(),
    /// #     ..EmbeddedFile::default()
    /// # })?;
    /// let mut everything = PortfolioFolder::new("All files");
    /// everything.folders = vec![PortfolioFolder { id: Some(3), ..PortfolioFolder::new("Plans") }];
    /// let folders = Portfolio { folders: Some(everything), ..Portfolio::default() };
    /// editor.set_portfolio(Some(&folders))?;
    /// let filed = editor.move_portfolio_file("plan.pdf", Some(3))?;
    /// assert_eq!(filed, PortfolioFolder::file_name(3, "plan.pdf"));
    /// let file = portfolio_files(&editor).remove(0);
    /// assert_eq!((file.name.as_str(), file.path), ("plan.pdf", vec!["Plans".to_string()]));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// [`PortfolioError`], and then **nothing was written**:
    /// [`PortfolioError::NoSuchFolder`], or [`PortfolioError::File`] where no file is filed
    /// under the name or the folder has one that is called so.
    pub fn move_portfolio_file(
        &mut self,
        file: &str,
        folder: Option<u32>,
    ) -> Result<String, PortfolioError> {
        let _entry = self.enter("move_portfolio_file");
        let mut entries = self.files_to_change()?;
        let (at, _) = filed(&entries, file)?;
        let now = self.portfolio_now();
        let numbers = now.by_number();
        if let Some(id) = folder.filter(|id| !numbers.contains_key(id)) {
            return Err(PortfolioError::NoSuchFolder(id));
        }
        let is_folder = |(id, _): &(u32, &str)| numbers.contains_key(id);
        let name = in_folder(file)
            .filter(is_folder)
            .map_or(file, |(_, name)| name);
        let root = now.folders.as_ref().and_then(|folders| folders.root.id);
        let to = match (folder, root) {
            (Some(id), _) => PortfolioFolder::file_name(id, name),
            // A name that says a folder by itself says the one it is in before that.
            (None, Some(root)) if in_folder(name).is_some_and(|said| is_folder(&said)) => {
                PortfolioFolder::file_name(root, name)
            }
            (None, _) => name.to_owned(),
        };
        if to == file {
            return Ok(to);
        }
        if entries.iter().any(|(key, _)| is_name(key, &to)) {
            return Err(AttachError::NameTaken(to).into());
        }
        let first = self.intern(b"D");
        let stated = Resolve::resolve_key(self, &now.dict, first);
        let is_first = stated
            .as_string()
            .is_some_and(|name| is_name(&name.bytes, file));
        let key = encode_text_string(&to, self.text_version());
        if let Some(entry) = entries.get_mut(at) {
            entry.0 = key.bytes.clone();
        }
        self.transaction(|editor| {
            editor.file_entries(entries)?;
            if is_first {
                let mut dict = now.dict.clone();
                dict.insert(first, Object::String(key));
                match now.holder {
                    Some(r) => editor.put(r, Object::Dict(dict)),
                    None => {
                        let collection = editor.intern(b"Collection");
                        editor.update_catalog(|catalog| {
                            catalog.insert(collection, Object::Dict(dict));
                        });
                    }
                }
            }
            Ok(to)
        })
    }

    /// The portfolio as it is before a call changes it.
    fn portfolio_now(&self) -> Now {
        let catalog = self.catalog();
        let value = catalog.and_then(|catalog| catalog.get(self.intern(b"Collection")).cloned());
        let Some((holder, dict)) = value.and_then(|value| self.dictionary_that_is(&value)) else {
            return Now::default();
        };
        let fields = collection::portfolio(self).map_or_else(Vec::new, |now| now.fields);
        Now {
            folders: Reading::of(self).folders(&dict, &fields),
            dict,
            holder,
            fields,
        }
    }

    /// `/Schema` with these fields, each in its place.
    fn schema(&self, fields: &[PortfolioField]) -> Option<Object> {
        let version = self.text_version();
        let mut schema = Dict::new();
        schema.insert(Name::TYPE, self.name_object(b"CollectionSchema"));
        for (at, field) in fields.iter().enumerate() {
            let mut dict = Dict::new();
            dict.insert(Name::TYPE, self.name_object(b"CollectionField"));
            dict.insert(self.intern(b"Subtype"), self.name_object(field.kind.name()));
            let name = encode_text_string(&field.name, version);
            dict.insert(self.intern(b"N"), Object::String(name));
            dict.insert(self.intern(b"O"), Object::Int(at as i64));
            if !field.visible {
                dict.insert(self.intern(b"V"), Object::Bool(false));
            }
            if field.editable {
                dict.insert(self.intern(b"E"), Object::Bool(true));
            }
            schema.insert(self.intern(field.key.as_bytes()), Object::Dict(dict));
        }
        (!fields.is_empty()).then_some(Object::Dict(schema))
    }

    /// `/Sort` with what the portfolio sorts by.
    fn sort(&self, portfolio: &Portfolio) -> Option<Object> {
        let by = portfolio.sort.iter();
        let names = by.map(|by| self.name_object(by.field.as_bytes()));
        let ways = portfolio.sort.iter().map(|by| Object::Bool(by.ascending));
        let (mut names, mut ways): (Vec<Object>, Vec<Object>) = names.zip(ways).unzip();
        let (names, ways) = match portfolio.sort.len() {
            0 => return None,
            1 => (names.pop()?, ways.pop()?),
            _ => (Object::Array(names), Object::Array(ways)),
        };
        let mut sort = Dict::new();
        sort.insert(Name::TYPE, self.name_object(b"CollectionSort"));
        sort.insert(self.intern(b"S"), names);
        sort.insert(self.intern(b"A"), ways);
        Some(Object::Dict(sort))
    }

    /// Writes the folders, each at the object it was where the document had it, and returns
    /// the first. `numbers` has the number of each, in the order of
    /// [`PortfolioFolder::flatten`].
    fn put_folders(
        &mut self,
        portfolio: &Portfolio,
        now: &Now,
        numbers: &[u32],
    ) -> Result<Option<ObjRef>, PortfolioError> {
        let Some(root) = &portfolio.folders else {
            return Ok(None);
        };
        let known = now.by_number();
        let folders = root.placed();
        let mut at = Vec::with_capacity(numbers.len());
        for id in numbers {
            at.push(match known.get(id) {
                Some((_, r)) => *r,
                None => self.allocate(),
            });
        }
        // What stands beside each: the folder it is in, the first that is in it and the one
        // after it.
        let mut links = vec![[None; 3]; folders.len()];
        let mut last: Vec<Option<usize>> = vec![None; folders.len()];
        for (index, (above, _)) in folders.iter().enumerate() {
            let (Some(above), here) = (*above, at.get(index).copied()) else {
                continue;
            };
            let before = last.get_mut(above).and_then(|last| last.replace(index));
            let (from, link) = before.map_or((above, 1), |before| (before, 2));
            for (from, link, to) in [(index, 0, at.get(above).copied()), (from, link, here)] {
                if let Some(links) = links.get_mut(from).and_then(|links| links.get_mut(link)) {
                    *links = to;
                }
            }
        }
        let keys = [&b"Parent"[..], b"Child", b"Next"].map(|key| self.intern(key));
        let free = self.intern(b"Free");
        for ((((_, folder), id), r), links) in folders.iter().zip(numbers).zip(&at).zip(links) {
            let was = known.contains_key(id).then(|| self.dictionary_at(*r));
            let (_, was) = was.flatten().unwrap_or((*r, Dict::new()));
            let mut dict = self.folder(folder, *id, &was, &portfolio.fields)?;
            for (key, link) in keys.into_iter().zip(links) {
                match link {
                    Some(link) => {
                        dict.insert(key, Object::Ref(link));
                    }
                    None => dict = without(&dict, key),
                }
            }
            self.put_stated(*r, Object::Dict(without(&dict, free)));
        }
        Ok(at.first().copied())
    }

    /// What the dictionary of `folder` says of it, whose number is `id`, in the place of
    /// `was`: with whatever else that says, and as that says it where it says the same.
    fn folder(
        &self,
        folder: &PortfolioFolder,
        id: u32,
        was: &Dict,
        fields: &[PortfolioField],
    ) -> Result<Dict, PortfolioError> {
        let version = self.text_version();
        let stated = |key: Name| {
            let text = Resolve::resolve_key(self, was, key);
            Some(decode_text_string(&text.as_string()?.bytes))
        };
        let mut dict = was.clone();
        dict.insert(Name::TYPE, self.name_object(b"Folder"));
        dict.insert(self.intern(b"ID"), Object::Int(i64::from(id)));
        let texts = [
            (&b"Name"[..], Some(&folder.name)),
            (b"Desc", folder.description.as_ref()),
        ];
        for (key, text) in texts {
            let key = self.intern(key);
            match text {
                Some(text) if stated(key).as_ref() == Some(text) => {}
                Some(text) => {
                    dict.insert(key, Object::String(encode_text_string(text, version)));
                }
                None => dict = without(&dict, key),
            }
        }
        for (key, date) in [
            (&b"CreationDate"[..], folder.created),
            (b"ModDate", folder.modified),
        ] {
            let key = self.intern(key);
            match date {
                Some(date) if stated(key).and_then(|text| parse_date(&text)) == Some(date) => {}
                Some(date) => {
                    dict.insert(key, self.date(date)?);
                }
                None => dict = without(&dict, key),
            }
        }
        let key = self.intern(b"CI");
        let item = Resolve::resolve_key(self, was, key);
        match self.item(item.as_dict(), &folder.details, fields)? {
            Some(item) => {
                dict.insert(key, Object::Dict(item));
            }
            None => dict = without(&dict, key),
        }
        Ok(dict)
    }

    /// `date` as the document writes one.
    fn date(&self, date: Date) -> Result<Object, PortfolioError> {
        let text = pdf_date(&date, self.text_version()).ok_or(PortfolioError::Date(date))?;
        Ok(Object::String(PdfString::literal(text.into_bytes())))
    }

    /// The item (7.11.6) that lists `details`, each of which is of one of `fields`, with
    /// what `was`, the one before it, lists as it lists it; or `None` for no details.
    fn item(
        &self,
        was: Option<&Dict>,
        details: &[PortfolioDetail],
        fields: &[PortfolioField],
    ) -> Result<Option<Dict>, PortfolioError> {
        let mut item = Dict::new();
        item.insert(Name::TYPE, self.name_object(b"CollectionItem"));
        let stated = Reading::of(self).details(was, fields);
        for detail in details {
            let key = self.intern(detail.field.as_bytes());
            let kept = stated.iter().any(|stated| stated == detail);
            if let Some(value) = was.and_then(|was| was.get(key)).filter(|_| kept) {
                item.insert(key, value.clone());
                continue;
            }
            let field = fields.iter().find(|field| field.key == detail.field);
            let Some(field) = field else {
                return Err(PortfolioError::NoSuchField(detail.field.clone()));
            };
            let wrong = || PortfolioError::WrongKind(detail.field.clone());
            let value = match (field.kind, &detail.value) {
                (kind, None) if kind.is_a_detail() => None,
                (PortfolioFieldKind::Text, Some(PortfolioValue::Text(text))) => {
                    let text = encode_text_string(text, self.text_version());
                    Some(Object::String(text))
                }
                (PortfolioFieldKind::Date, Some(PortfolioValue::Date(date))) => {
                    Some(self.date(*date)?)
                }
                (PortfolioFieldKind::Number, Some(PortfolioValue::Number(number))) => {
                    Some(number_object(*number).ok_or_else(wrong)?)
                }
                _ => return Err(wrong()),
            };
            let value = match (value, &detail.prefix) {
                (Some(value), None) => value,
                (value, prefix) => {
                    let mut sub = Dict::new();
                    sub.insert(Name::TYPE, self.name_object(b"CollectionSubitem"));
                    if let Some(value) = value {
                        sub.insert(self.intern(b"D"), value);
                    }
                    if let Some(prefix) = prefix {
                        let prefix = encode_text_string(prefix, self.text_version());
                        sub.insert(self.intern(b"P"), Object::String(prefix));
                    }
                    Object::Dict(sub)
                }
            };
            item.insert(key, value);
        }
        Ok((!details.is_empty()).then_some(item))
    }

    /// The items that a change of the fields from those of `now` to those of `portfolio`
    /// changes, of the files that are `entries`.
    ///
    /// # Errors
    ///
    /// [`PortfolioError::WrongKind`] for a field that lists what files have under it as
    /// another kind of value.
    fn items_without(
        &self,
        now: &Now,
        portfolio: &Portfolio,
        entries: &[(Vec<u8>, Object)],
    ) -> Result<Vec<Listed>, PortfolioError> {
        let is_there = |field: &PortfolioField| {
            let mut fields = portfolio.fields.iter();
            fields.any(|now| now.key == field.key && now.kind == field.kind)
        };
        let changed = now.fields.iter().filter(|field| !is_there(field));
        let changed: Vec<(Name, &str)> = changed
            .map(|field| (self.intern(field.key.as_bytes()), field.key.as_str()))
            .collect();
        let mut items = Vec::new();
        if changed.is_empty() {
            return Ok(items);
        }
        let key = self.intern(b"CI");
        for (at, (_, value)) in entries.iter().enumerate() {
            let Some((_, spec)) = self.dictionary_that_is(value) else {
                continue;
            };
            let was = Resolve::resolve_key(self, &spec, key);
            let Some(was) = was.as_dict() else {
                continue;
            };
            let mut item = was.clone();
            for (key, field) in &changed {
                if !item.contains_key(*key) {
                    continue;
                }
                if portfolio.fields.iter().any(|other| other.key == *field) {
                    return Err(PortfolioError::WrongKind((*field).to_owned()));
                }
                item = without(&item, *key);
            }
            if item.len() < was.len() {
                let is_empty = item.iter().all(|(key, _)| *key == Name::TYPE);
                let item = (!is_empty).then_some(item);
                items.push(Listed { at, spec, item });
            }
        }
        Ok(items)
    }

    /// Writes what is listed of files, and returns what the specifications of these named
    /// before that, for the caller to let go.
    fn put_items(&mut self, items: Vec<Listed>) -> Result<Vec<ObjRef>, PortfolioError> {
        let mut left = Vec::new();
        if items.is_empty() {
            return Ok(left);
        }
        let key = self.intern(b"CI");
        let mut entries = self.files_to_change()?;
        let mut is_filed_anew = false;
        // One specification can be filed under many names.
        let mut written = HashSet::new();
        for Listed { at, spec, item } in items {
            let Some((_, value)) = entries.get_mut(at) else {
                continue;
            };
            let holder = self
                .dictionary_that_is(value)
                .and_then(|(holder, _)| holder);
            if holder.is_some_and(|r| !written.insert(r.num)) {
                continue;
            }
            if let Some(was) = spec.get(key) {
                left.extend(self.referred(was, holder));
            }
            let mut spec = without(&spec, key);
            if let Some(item) = item {
                // It is to be an object of its own (7.11.3, Table 43).
                let r = self.allocate();
                self.put_stated(r, Object::Dict(item));
                spec.insert(key, Object::Ref(r));
            }
            let r = holder.unwrap_or_else(|| self.allocate());
            self.put_stated(r, Object::Dict(spec));
            if holder.is_none() {
                *value = Object::Ref(r);
                is_filed_anew = true;
            }
        }
        if is_filed_anew {
            self.file_entries(entries)?;
        }
        Ok(left)
    }
}

/// What is to be listed of a file.
struct Listed {
    /// Which entry of the tree of files the file is.
    at: usize,
    /// Its specification as it is.
    spec: Dict,
    /// Its item, or `None` where nothing is listed of it.
    item: Option<Dict>,
}

/// `number` as an object, where it is one that can be written.
fn number_object(number: f64) -> Option<Object> {
    // As far as every whole number has its own.
    let is_whole = number.fract() == 0.0 && number.abs() <= 9_007_199_254_740_992.0;
    match is_whole {
        true => Some(Object::Int(number as i64)),
        false => number.is_finite().then_some(Object::Real(number)),
    }
}

/// Whether the fields of `portfolio` and what it sorts by are what a document can say.
fn check_fields(portfolio: &Portfolio) -> Result<(), PortfolioError> {
    let mut keys = BTreeSet::new();
    for field in &portfolio.fields {
        let key = field.key.as_str();
        if key.is_empty() || key == "Type" || !keys.insert(key) {
            return Err(PortfolioError::FieldKey(field.key.clone()));
        }
    }
    let mut by = portfolio.sort.iter().map(|by| &by.field);
    match by.find(|by| !keys.contains(by.as_str())) {
        Some(missing) => Err(PortfolioError::NoSuchField(missing.clone())),
        None => Ok(()),
    }
}

/// The numbers of the folders of `portfolio`, in the order of [`PortfolioFolder::flatten`]:
/// each its own, or the least that no folder has and no name of `entries` says.
///
/// # Errors
///
/// What is wrong with the folders, or a file of `entries` that is in one `now` has and
/// `portfolio` does not.
fn numbered(
    portfolio: &Portfolio,
    now: &Now,
    entries: &[(Vec<u8>, Object)],
) -> Result<Vec<u32>, PortfolioError> {
    let known = now.by_number();
    let folders = portfolio
        .folders
        .as_ref()
        .map_or_else(Vec::new, PortfolioFolder::placed);
    if folders.len() > limits::MAX_TREE_ENTRIES {
        return Err(PortfolioError::TooManyFolders);
    }
    let mut taken = HashSet::new();
    let mut names = HashSet::new();
    let mut depths: Vec<u32> = Vec::with_capacity(folders.len());
    for (above, folder) in &folders {
        let depth = above
            .and_then(|above| depths.get(above))
            .map_or(0, |depth| depth + 1);
        if depth > limits::MAX_NEST_DEPTH {
            return Err(PortfolioError::TooManyFolders);
        }
        depths.push(depth);
        if let Some(id) = folder.id.filter(|id| !taken.insert(*id)) {
            return Err(PortfolioError::FolderNumber(id));
        }
        // One that the document has under this name is left to have it.
        let was = folder.id.and_then(|id| known.get(&id));
        if was.is_none_or(|(was, _)| was.name != folder.name) && !is_a_file_name(&folder.name) {
            return Err(PortfolioError::FolderName(folder.name.clone()));
        }
        if !names.insert((*above, folder.name.to_lowercase())) {
            return Err(PortfolioError::FolderTwice(folder.name.clone()));
        }
    }
    let named = |(key, _): &(Vec<u8>, Object)| {
        let name = decode_text_string(key);
        let (id, _) = in_folder(&name)?;
        Some((id, name))
    };
    let mut said = HashSet::new();
    for (id, name) in entries.iter().filter_map(named) {
        if known.contains_key(&id) && !taken.contains(&id) {
            return Err(PortfolioError::FolderInUse {
                folder: id,
                file: name,
            });
        }
        said.insert(id);
    }
    let mut free = (0..u32::MAX).filter(|id| !taken.contains(id) && !said.contains(id));
    let numbers = folders
        .iter()
        .map(|(_, folder)| folder.id.or_else(|| free.next()));
    numbers
        .collect::<Option<_>>()
        .ok_or(PortfolioError::TooManyFolders)
}

/// Whether a file can be called `name` (12.3.5.4).
fn is_a_file_name(name: &str) -> bool {
    let is_unfit = |c: char| c.is_control() || "/\\:*?\"<>|".contains(c);
    (1..=255).contains(&name.chars().count()) && !name.contains(is_unfit) && !name.ends_with('.')
}
