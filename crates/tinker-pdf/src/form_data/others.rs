//! The files that an FDF file has named pages in, where that is not the document that it is for
//! (12.7.7.3.3 Table 250 `/F`): those that are within it, and those that a host has.
//!
//! Feature documentation: `docs/features/forms.md`.

use std::collections::HashMap;
use std::sync::Arc;

use tinker_pdf_cos::filespec::FilePath;
use tinker_pdf_cos::{decode_text_string, AuthError, CosDocument, PageTemplate, TemplateSource};

use super::applied::PageError;
use super::file::{FdfData, FdfNamedFile, WhichData};
use crate::epub::Limits;
use crate::host_resources::{HostResources, ResourceName};

/// The pages of a document that have a name, by what they are filed under, and by the text that
/// this is.
#[derive(Default)]
pub(super) struct NamedPages {
    pages: Vec<PageTemplate>,
    by_name: HashMap<Vec<u8>, usize>,
    by_text: HashMap<String, usize>,
}

impl NamedPages {
    pub(super) fn of(pages: Vec<PageTemplate>) -> NamedPages {
        let mut named = NamedPages {
            pages,
            ..NamedPages::default()
        };
        for (at, page) in named.pages.iter().enumerate() {
            named.by_name.entry(page.name.clone()).or_insert(at);
            let text = decode_text_string(&page.name);
            named.by_text.entry(text).or_insert(at);
        }
        named
    }

    /// The one that is called `name`, or else the first that says the same in another encoding.
    pub(super) fn find(&self, name: &[u8]) -> Option<&PageTemplate> {
        let by_text = || self.by_text.get(&decode_text_string(name));
        let at = self.by_name.get(name).or_else(by_text)?;
        self.pages.get(*at)
    }
}

/// What tells one file from another, whatever the FDF file calls it.
#[derive(PartialEq, Eq, Hash)]
enum Which {
    Within(WhichData),
    Host(ResourceName),
}

/// Why a file has no page for anything.
#[derive(Clone, Copy)]
enum Unopened {
    /// Nobody has it.
    Missing,
    /// It is no document that can be read.
    Unreadable,
    /// It is encrypted, and does not open without a password.
    Locked,
    /// There is no room for it.
    TooMuch,
}

impl Unopened {
    /// The same of the file that is called `name`.
    fn of(self, name: &str) -> PageError {
        let file = name.to_owned();
        match self {
            Unopened::Missing => PageError::NoSuchFile { file },
            Unopened::Unreadable => PageError::NoDocument { file },
            Unopened::Locked => PageError::NeedsPassword { file },
            Unopened::TooMuch => PageError::TooMuch,
        }
    }
}

/// How many bytes one of the files counts for beside those that it has, for what opening it takes.
const OPENED: usize = 1 << 20;

/// The other files that named pages are in, each opened once.
#[derive(Default)]
pub(super) struct Others<'h> {
    host: Option<&'h mut HostResources>,
    /// Whether their pages are to do nothing.
    is_idle: bool,
    /// The place of each that has been asked for among those that are open.
    known: HashMap<Which, Result<usize, Unopened>>,
    /// Those that are open, and the pages of each that have a name.
    pub(super) sources: Vec<TemplateSource>,
    named: Vec<NamedPages>,
}

impl<'h> Others<'h> {
    /// None is open yet, and those that are not within the FDF file are asked of `host`. Whether
    /// what the pages of each do is left out is for all of them, whosever they are.
    pub(super) fn of(host: Option<&'h mut HostResources>, is_idle: bool) -> Others<'h> {
        Others {
            host,
            is_idle,
            ..Others::default()
        }
    }

    /// The named pages of the one at `other`.
    pub(super) fn named(&self, other: usize) -> Option<&NamedPages> {
        self.named.get(other)
    }

    /// The place of `file` among those that are open: as the FDF file has it within or, where
    /// that has not or it cannot be read, as the host has it. All of them come to no more than
    /// `room` bytes, [`OPENED`] more for each, which has what is left of it after.
    pub(super) fn place_of(
        &mut self,
        file: &FdfNamedFile,
        room: &mut usize,
    ) -> Result<usize, PageError> {
        let mut found = Err(Unopened::Missing);
        if let Some(data) = &file.data {
            found = self.opened(Which::Within(data.which()), Some(data), room);
        }
        if let (Err(_), Some(name)) = (found, self.asked_for(file)) {
            let there = self.opened(Which::Host(name), None, room);
            // Where the host has none it is told what is wrong with the one that is within.
            if !matches!(there, Err(Unopened::Missing)) {
                found = there;
            }
        }
        found.map_err(|why| why.of(&file.name))
    }

    /// What a host is asked for that is to have `file`.
    fn asked_for(&self, file: &FdfNamedFile) -> Option<ResourceName> {
        let host = self.host.as_ref()?;
        let limits = &Limits::DEFAULT;
        match file.is_url {
            true => host.name("", &file.name, limits),
            false => host.file(&FilePath::parse(&file.name), limits),
        }
    }

    /// The place of the file that is `which`: `within` the FDF file, or the host's.
    fn opened(
        &mut self,
        which: Which,
        within: Option<&FdfData>,
        room: &mut usize,
    ) -> Result<usize, Unopened> {
        if let Some(known) = self.known.get(&which) {
            return *known;
        }
        let place = self.open(&which, within, room);
        self.known.insert(which, place);
        place
    }

    fn open(
        &mut self,
        which: &Which,
        within: Option<&FdfData>,
        room: &mut usize,
    ) -> Result<usize, Unopened> {
        if *room == 0 {
            return Err(Unopened::TooMuch);
        }
        let mut takes = |bytes: usize| {
            let left = room.checked_sub(bytes);
            *room = left.unwrap_or(0);
            left.map(|_| ()).ok_or(Unopened::TooMuch)
        };
        let bytes = match (which, within, &mut self.host) {
            (Which::Within(_), Some(data), _) => {
                takes(OPENED)?;
                data.read().map_err(|_| Unopened::Unreadable)?
            }
            (Which::Host(name), _, Some(host)) => {
                // What is refused of what a host has is more than it may have.
                let bytes = host.answer(name);
                let bytes = bytes.map_err(|why| match why {
                    Some(_) => Unopened::TooMuch,
                    None => Unopened::Missing,
                })?;
                takes(OPENED)?;
                bytes.to_vec()
            }
            _ => return Err(Unopened::Missing),
        };
        takes(bytes.len())?;
        let document = Arc::new(document_of(bytes)?);
        let source = match self.is_idle {
            true => TemplateSource::idle(&document),
            false => TemplateSource::new(&document),
        };
        let place = self.sources.len();
        self.named
            .push(NamedPages::of(source.page_templates().to_vec()));
        self.sources.push(source);
        Ok(place)
    }
}

/// The document that `bytes` are.
fn document_of(bytes: Vec<u8>) -> Result<CosDocument, Unopened> {
    let document = CosDocument::open(bytes).map_err(|_| Unopened::Unreadable)?;
    if document.is_encrypted() {
        // Nobody is asked for the password of one that opens with the empty one (7.6.3.1).
        match document.authenticate("") {
            Ok(_) => {}
            Err(AuthError::WrongPassword) => return Err(Unopened::Locked),
            Err(_) => return Err(Unopened::Unreadable),
        }
    }
    Ok(document)
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::host_resources::ResourceProvider;

    /// A document of no page, that has a template which is called `T`.
    const NAMED: &[u8] = b"%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R /Names << \
        /Templates << /Names [(T) 3 0 R] >> >> >>\nendobj\n\
        2 0 obj\n<< /Type /Pages /Kids [] /Count 0 >>\nendobj\n\
        3 0 obj\n<< /Type /Template /MediaBox [0 0 9 9] >>\nendobj\n\
        trailer\n<< /Root 1 0 R >>\n%%EOF";

    /// A host that has that document by any name but `gone.pdf`, and keeps what it is asked for.
    #[derive(Default)]
    struct Shelf(Mutex<Vec<String>>);

    impl Shelf {
        fn asked(&self) -> Vec<String> {
            self.0.lock().expect("no one else asks").clone()
        }
    }

    impl ResourceProvider for Shelf {
        fn resource(&self, name: &ResourceName) -> Option<Vec<u8>> {
            let mut asked = self.0.lock().expect("no one else asks");
            asked.push(name.to_string());
            (name.as_str() != "gone.pdf").then(|| NAMED.to_vec())
        }
    }

    /// A file is opened once, whatever it is called, and counts for its bytes and for what opening
    /// one takes. What finds no room is not opened, and nor is any after it.
    #[test]
    fn a_file_is_opened_once_as_far_as_there_is_room() {
        let shelf = Arc::new(Shelf::default());
        let mut host = HostResources::new(shelf.clone());
        let mut others = Others::of(Some(&mut host), false);
        let one = OPENED + NAMED.len();
        let mut room = 3 * one - 1;
        let within = FdfNamedFile::new("a.pdf").with_data(NAMED);
        let of = |name: &str| FdfNamedFile::new(name);
        let too_much = || Err(PageError::TooMuch);
        for (file, place, left) in [
            (&within, Ok(0), 2 * one - 1),
            (&within, Ok(0), 2 * one - 1),
            (&of("b.pdf"), Ok(1), one - 1),
            (&of("./b.pdf"), Ok(1), one - 1),
            (&of("c.pdf"), too_much(), 0),
            (&of("d.pdf"), too_much(), 0),
            (&of("b.pdf"), Ok(1), 0),
            (&within, Ok(0), 0),
        ] {
            assert_eq!(others.place_of(file, &mut room), place, "{file:?}");
            assert_eq!(room, left, "{file:?}");
        }
        assert_eq!((others.sources.len(), others.named.len()), (2, 2));
        assert_eq!(shelf.asked(), ["b.pdf", "c.pdf"]);
    }

    /// The file that is within is taken before the one that a host has, unless it cannot be read;
    /// and what is wrong with it is told where a host has none.
    #[test]
    fn the_file_within_comes_before_the_hosts() {
        let none: &[u8] = b"nothing";
        let error = |error: fn(String) -> PageError| move |name: &str| Err(error(name.to_owned()));
        let is_missing = error(|file| PageError::NoSuchFile { file });
        let is_none = error(|file| PageError::NoDocument { file });
        for (name, data, place, asked) in [
            ("a.pdf", Some(NAMED), Ok(0), None),
            ("a.pdf", Some(none), Ok(0), Some("a.pdf")),
            (
                "gone.pdf",
                Some(none),
                is_none("gone.pdf"),
                Some("gone.pdf"),
            ),
            ("gone.pdf", None, is_missing("gone.pdf"), Some("gone.pdf")),
            ("../a.pdf", None, is_missing("../a.pdf"), None),
            ("", None, is_missing(""), None),
        ] {
            let mut file = FdfNamedFile::new(name);
            file.data = data.map(FdfData::new);
            let shelf = Arc::new(Shelf::default());
            let mut host = HostResources::new(shelf.clone());
            let mut others = Others::of(Some(&mut host), false);
            let mut room = usize::MAX;
            assert_eq!(others.place_of(&file, &mut room), place, "{name}");
            assert_eq!(shelf.asked(), Vec::from_iter(asked), "{name}");

            // With nobody to be asked there is the one within, or none.
            let expected = match data {
                Some(NAMED) => Ok(0),
                Some(_) => is_none(name),
                None => is_missing(name),
            };
            let mut others = Others::of(None, false);
            assert_eq!(others.place_of(&file, &mut room), expected, "{name}");
        }
    }
}
