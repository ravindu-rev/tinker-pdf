//! What a document names outside itself, asked of its host.
//!
//! **The engine performs no I/O.** A loose HTML, SVG, Markdown or FB2 file
//! names its style sheets, pictures and faces beside itself, and an EPUB names
//! its remote resources by URL (EPUB 3.3 §3.6); the bytes of neither are among
//! those the engine was handed. A host that gives a [`ResourceProvider`] is
//! asked for each by its [`ResourceName`], and answers with its bytes or with
//! nothing. With no provider nothing is asked, and every reference is named as
//! missing by the warning that is there for it.
//!
//! # What a name is
//!
//! A reference is text an untrusted document wrote, and a provider never sees
//! it as it was written. It is resolved against the document that made it, a
//! style sheet for what a sheet names, and comes to one of two names:
//!
//! - **[`ResourceName::Beside`]**, a path below the root the host serves. A
//!   query and a fragment are no part of a path and are dropped, a `\` is read
//!   as the `/` a browser reads it as, a doubled `/` is one, dot segments are
//!   removed (RFC 3986 §5.2.4), and each name is percent-decoded as UTF-8. What
//!   is left holds no `..`, begins with no `/` and has no character OCF §4.2.3
//!   keeps out of a file's name, a `:` among them, so that a host may join it
//!   to a folder of its own. **A reference that climbs above the root is never
//!   asked for**, and nor is one from the root (`/style.css`) where the host
//!   did not say where the document lies below it
//!   ([`crate::OpenOptions::address`]).
//! - **[`ResourceName::Url`]**, an absolute URL, in the normal form RFC 3986
//!   §6.2 gives it: the scheme and the host in lower case, no port that is the
//!   scheme's own, no dot segments, an escape of an unreserved character undone
//!   and every other in upper case, and what no URL may hold written as escapes
//!   (RFC 3987 §3.1). A URL that carries a user name is never asked for, since
//!   it reads as one host's and is another's.
//!
//! So two references that name one resource come to one name, however they are
//! spelled.
//!
//! # What it costs
//!
//! **No name is asked for twice in one open**: what the host answered, with
//! nothing too, is what the name means until the document is made. What is
//! taken is bounded as the entries of a container are, by the same numbers: a
//! document asks for at most [`tinker_pdf_zip::limits::MAX_ZIP_ENTRIES`] names,
//! and takes at most [`tinker_pdf_zip::limits::MAX_ZIP_ENTRY_BYTES`] of one and
//! [`tinker_pdf_zip::limits::MAX_ZIP_INFLATED`] of them all. What is past one
//! of these is not taken, and [`crate::ArchiveWarning::HostResourceRefused`]
//! says so. A name is at most 65 535 bytes, as a path in an EPUB is, and what
//! it is resolved against at most [`tinker_pdf_zip::limits::MAX_ZIP_NAME_LEN`]
//! up to its last `/`, so that a short document cannot make many long names; a
//! reference past either names nothing.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::Arc;

use tinker_pdf_cos::dest::uri_of;
use tinker_pdf_cos::filespec::FilePath;
use tinker_pdf_zip::limits::MAX_ZIP_NAME_LEN;
use tinker_pdf_zip::Limits as ContainerLimits;

#[cfg(feature = "html")]
use crate::epub::read::{Resources, Unavailable};
#[cfg(feature = "html")]
use crate::epub::Limits;
use crate::paths::{self, OCF_ROOT};

/// A host that answers for what a document names outside itself.
///
/// ```
/// use std::sync::Arc;
/// use tinker_pdf::{Document, OpenOptions, ResourceName, ResourceProvider};
///
/// /// A folder of the host's, held in memory.
/// struct Folder(Vec<(&'static str, Vec<u8>)>);
///
/// impl ResourceProvider for Folder {
///     fn resource(&self, name: &ResourceName) -> Option<Vec<u8>> {
///         let ResourceName::Beside(path) = name else {
///             return None; // This host reaches no network.
///         };
///         let (_, bytes) = self.0.iter().find(|(held, _)| held == path)?;
///         Some(bytes.clone())
///     }
/// }
///
/// let folder = Folder(vec![("note.css", b"p { color: #006 }".to_vec())]);
/// let options = OpenOptions::default().with_resources(Arc::new(folder));
/// let markup = r#"<!DOCTYPE html><link rel="stylesheet" href="./note.css"><p>A note.</p>"#;
/// let document = Document::open_with(markup.as_bytes(), &options)?;
/// assert_eq!(document.archive().and_then(|r| r.host_tally()).map(|t| t.answered), Some(1));
/// # Ok::<(), tinker_pdf::OpenError>(())
/// ```
pub trait ResourceProvider: Send + Sync {
    /// The bytes `name` stands for, or `None` for a name this host does not
    /// answer.
    ///
    /// **The name was chosen by an untrusted document.** Its form is the
    /// engine's ([`ResourceName`]), so a [`ResourceName::Beside`] may be joined
    /// to a folder; whether that folder's files, or the address a
    /// [`ResourceName::Url`] gives, may be read for this document is the
    /// host's to decide, and `None` is always an answer.
    ///
    /// A document asks for a name once, and holds what comes back until it is
    /// open.
    fn resource(&self, name: &ResourceName) -> Option<Vec<u8>>;
}

/// A function that takes what [`ResourceProvider::resource`] is asked is one.
impl<F: Fn(&ResourceName) -> Option<Vec<u8>> + Send + Sync> ResourceProvider for F {
    fn resource(&self, name: &ResourceName) -> Option<Vec<u8>> {
        self(name)
    }
}

/// What a document asks its host for: a reference it wrote, resolved and in
/// its normal form ([`crate::host_resources`]).
///
/// A host that answers from a folder and never from a network, however it is asked:
///
/// ```
/// use std::path::{Path, PathBuf};
/// use tinker_pdf::ResourceName;
///
/// let file = |folder: &Path, name: &ResourceName| -> Option<PathBuf> {
///     match name {
///         ResourceName::Beside(path) => Some(folder.join(path)), // It never climbs out.
///         _ => None,                                             // It is on a network.
///     }
/// };
/// let picture = ResourceName::Beside("img/seal.png".to_string());
/// assert_eq!(picture.as_str(), "img/seal.png");
/// assert_eq!(file(Path::new("/srv/notes"), &picture), Some("/srv/notes/img/seal.png".into()));
/// assert_eq!(file(Path::new("/srv"), &ResourceName::Url("https://example.com/a".into())), None);
/// ```
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum ResourceName {
    /// A path below the root the host serves, which is the folder the document
    /// lies in unless the host said where it lies
    /// ([`crate::OpenOptions::address`]). Names joined by `/`: none of them
    /// empty, `.` or `..`.
    Beside(String),
    /// An absolute URL, of whatever scheme the document wrote but `data:`,
    /// which carries its own bytes, and `javascript:`, which is a script and no
    /// resource.
    Url(String),
}

impl ResourceName {
    /// The name as text: the path or the URL.
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            ResourceName::Beside(path) => path,
            ResourceName::Url(url) => url,
        }
    }
}

impl core::fmt::Display for ResourceName {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What came of the names a document asked its host for
/// ([`crate::ArchiveReport::host_tally`]).
///
/// Whether a page looks as it was meant to, or something of it did not come:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf::{DocumentBuilder, FromHtml, HostResources, PageBox};
/// # use tinker_pdf::{ResourceName, ResourceProvider};
/// use tinker_pdf::HostTally;
///
/// # struct Empty;
/// # impl ResourceProvider for Empty {
/// #     fn resource(&self, _: &ResourceName) -> Option<Vec<u8>> {
/// #         None
/// #     }
/// # }
/// # let mut resources = HostResources::new(Arc::new(Empty));
/// let is_whole = |tally: HostTally| tally.unanswered == 0 && tally.refused == 0;
/// let page = PageBox::new(300.0, 200.0);
/// let markup = "<p>A note.</p><img src='seal.png'>";
/// assert!(is_whole(resources.tally()), "nothing was asked for yet");
/// let _made = DocumentBuilder::from_html_with(markup, "", page, &mut resources)?;
/// assert!(!is_whole(resources.tally()), "nobody had the seal");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct HostTally {
    /// Names the host answered with bytes.
    pub answered: usize,
    /// Names it answered with nothing.
    pub unanswered: usize,
    /// Names whose bytes were past a bound, and references to a name more than
    /// the document may ask for. Each name of the first kind is an
    /// [`crate::ArchiveWarning::HostResourceRefused`], and so is the first of
    /// the second; the rest are counted here alone.
    pub refused: usize,
}

/// Why a resource a document named was not taken from its host.
///
/// What to say of a picture that a page is without, though it is there:
///
/// ```
/// use tinker_pdf::HostRefusal;
///
/// let told = |refusal: &HostRefusal| match refusal {
///     HostRefusal::TooLarge { bytes } => format!("It has {} MB.", bytes >> 20),
///     other => format!("It was left out: {other}."),
/// };
/// assert_eq!(told(&HostRefusal::TooLarge { bytes: 900 << 20 }), "It has 900 MB.");
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum HostRefusal {
    /// The host answered with more than
    /// [`tinker_pdf_zip::limits::MAX_ZIP_ENTRY_BYTES`].
    ///
    /// Remedy: raise `zip.max_entry_bytes`, of `OpenOptions::limits`, or have
    /// the host answer with a smaller file.
    TooLarge {
        /// How many bytes it answered with.
        bytes: usize,
    },
    /// The bytes would have taken all the document holds of its host past
    /// [`tinker_pdf_zip::limits::MAX_ZIP_INFLATED`].
    ///
    /// Remedy: raise `zip.max_inflated_total`, of `OpenOptions::limits`, or
    /// name fewer or smaller files in the document.
    BudgetSpent {
        /// How many bytes it answered with.
        bytes: usize,
    },
    /// The document had asked for
    /// [`tinker_pdf_zip::limits::MAX_ZIP_ENTRIES`] names already, so this one
    /// was not asked for.
    ///
    /// Remedy: raise `zip.max_entries`, of `OpenOptions::limits`, or name fewer
    /// files in the document.
    TooMany,
}

impl core::fmt::Display for HostRefusal {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            HostRefusal::TooLarge { bytes } => {
                write!(f, "{bytes} bytes are more than one resource may have")
            }
            HostRefusal::BudgetSpent { bytes } => {
                write!(f, "{bytes} bytes are more than the document may still take")
            }
            HostRefusal::TooMany => f.write_str("the document names more than it may ask for"),
        }
    }
}

/// A [`ResourceProvider`] as what a content document's references are read
/// from: it names each, asks for it once, and holds what came back.
///
/// [`crate::Document::open_with`] makes one from its options. A creation call
/// is handed one:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf::{ResourceName, ResourceProvider};
/// # struct Folder;
/// # impl ResourceProvider for Folder {
/// #     fn resource(&self, _: &ResourceName) -> Option<Vec<u8>> { None }
/// # }
/// use tinker_pdf::{DocumentBuilder, FromHtml, HostResources, PageBox};
///
/// let mut resources = HostResources::new(Arc::new(Folder));
/// let (builder, report) = DocumentBuilder::from_html_with(
///     r#"<p>A note.</p><img src="seal.png">"#,
///     "",
///     PageBox::new(300.0, 200.0),
///     &mut resources,
/// )?;
/// assert_eq!(resources.tally().unanswered, 1);
/// # let _ = (builder, report);
/// # Ok::<(), tinker_pdf::HtmlError>(())
/// ```
///
/// A clone asks the same provider, and has what that has answered already.
#[derive(Clone)]
pub struct HostResources {
    provider: Arc<dyn ResourceProvider>,
    place: Place,
    /// Every name asked for, and what came of it.
    asked: BTreeMap<ResourceName, Answer>,
    /// Bytes in `asked`.
    held: usize,
    tally: HostTally,
    refusals: Vec<(ResourceName, HostRefusal)>,
    limits: ContainerLimits,
}

/// What came of a name: the bytes a host has by it, or why there are none, which
/// is no reason where it has nothing.
type Answer = Result<Vec<u8>, Option<HostRefusal>>;

impl HostResources {
    /// What `provider` answers for a document that lies at the root it serves.
    #[must_use]
    pub fn new(provider: Arc<dyn ResourceProvider>) -> HostResources {
        HostResources {
            provider,
            place: Place::of(Base::Path(String::new()), false),
            asked: BTreeMap::new(),
            held: 0,
            tally: HostTally::default(),
            refusals: Vec::new(),
            limits: ContainerLimits::DEFAULT,
        }
    }

    /// What `provider` answers for a document that lies at `address`, as
    /// [`crate::OpenOptions::address`] says; `None` where `address` is no
    /// address.
    ///
    /// A page read from a folder further down, whose picture lies beside it there:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf::{DocumentBuilder, FromHtml, PageBox, ResourceProvider};
    /// use tinker_pdf::{HostResources, ResourceName};
    ///
    /// /// It has the one picture.
    /// struct Site;
    ///
    /// impl ResourceProvider for Site {
    ///     fn resource(&self, name: &ResourceName) -> Option<Vec<u8>> {
    ///         (name.as_str() == "2024/may/seal.svg").then(|| {
    ///             br#"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9"/>"#.to_vec()
    ///         })
    ///     }
    /// }
    ///
    /// let mut resources =
    ///     HostResources::at(Arc::new(Site), "2024/may/rules.html").ok_or("no address")?;
    /// let markup = r#"<p>A note.</p><img src="seal.svg">"#;
    /// let page = PageBox::new(300.0, 200.0);
    /// let (_builder, _report) =
    ///     DocumentBuilder::from_html_with(markup, "", page, &mut resources)?;
    /// assert_eq!((resources.tally().answered, resources.refusals().len()), (1, 0));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn at(provider: Arc<dyn ResourceProvider>, address: &str) -> Option<HostResources> {
        Some(HostResources {
            place: Place::at(address)?,
            ..HostResources::new(provider)
        })
    }

    /// The same, its answers held to `limits` as the entries of a container are.
    pub(crate) fn within(mut self, limits: ContainerLimits) -> HostResources {
        self.limits = limits;
        self
    }

    /// What came of the names asked for so far.
    #[must_use]
    pub fn tally(&self) -> HostTally {
        self.tally
    }

    /// Each resource the host answered with that was not taken, and the first
    /// that was not asked for, in the order they were named.
    #[must_use]
    pub fn refusals(&self) -> &[(ResourceName, HostRefusal)] {
        &self.refusals
    }

    /// The name of what `reference`, made at `referring`, names, where it names
    /// anything a host could answer for and is no more than `most` bytes.
    pub(crate) fn name(
        &self,
        referring: &str,
        reference: &str,
        most: usize,
    ) -> Option<ResourceName> {
        self.place.name(referring, reference, most)
    }

    /// The name of the file at `path`, a path in a file specification, which is
    /// from where the document lies or from the root (7.11.2.2): its names are
    /// what they are, and not the parts of a URL with escapes to undo.
    pub(crate) fn file(&self, path: &FilePath, most: usize) -> Option<ResourceName> {
        // One that ends at a folder names no file.
        let last = path.names.last()?;
        if matches!(last.as_str(), "" | "." | "..") {
            return None;
        }
        // Charged before anything is built from it, as `Place::name` charges
        // what it is handed.
        let long = path.names.iter().map(|name| name.len() + 1).sum::<usize>();
        if long > most {
            return None;
        }
        let mut reference = String::with_capacity(long);
        for (at, name) in path.names.iter().enumerate() {
            if at > 0 || path.absolute {
                reference.push('/');
            }
            for byte in name.bytes() {
                if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
                    reference.push(char::from(byte));
                } else {
                    reference.push_str(&format!("%{byte:02X}"));
                }
            }
        }
        self.name("", &reference, most)
    }

    /// What `name` stands for, asked for the first time and remembered after.
    #[cfg(feature = "html")]
    pub(crate) fn ask(&mut self, name: ResourceName) -> Result<(String, Vec<u8>), Unavailable> {
        match self.answer(&name) {
            Ok(bytes) => Ok((name.as_str().to_owned(), bytes.to_vec())),
            Err(_) => Err(Unavailable::Missing),
        }
    }

    /// The bytes [`HostResources::ask`] hands back, or why there are none, which
    /// is no reason where the host has nothing by the name.
    pub(crate) fn answer(&mut self, name: &ResourceName) -> Result<&[u8], Option<HostRefusal>> {
        if !self.asked.contains_key(name) {
            if self.asked.len() >= self.limits.max_entries {
                // One sentence for them all: what is past the count is as many
                // as the document cares to name.
                if !matches!(self.refusals.last(), Some((_, HostRefusal::TooMany))) {
                    self.refusals.push((name.clone(), HostRefusal::TooMany));
                }
                self.tally.refused += 1;
                return Err(Some(HostRefusal::TooMany));
            }
            let answer = self.provider.resource(name);
            let taken = self.take(name, answer);
            self.asked.insert(name.clone(), taken);
        }
        match self.asked.get(name) {
            Some(Ok(bytes)) => Ok(bytes),
            Some(Err(why)) => Err(*why),
            None => Err(None),
        }
    }

    /// What of an answer is inside the bounds, counted.
    fn take(&mut self, name: &ResourceName, answer: Option<Vec<u8>>) -> Answer {
        let Some(bytes) = answer else {
            self.tally.unanswered += 1;
            return Err(None);
        };
        let refusal = if bytes.len() > self.limits.max_entry_bytes {
            HostRefusal::TooLarge { bytes: bytes.len() }
        } else if bytes.len() > self.limits.max_inflated_total.saturating_sub(self.held) {
            HostRefusal::BudgetSpent { bytes: bytes.len() }
        } else {
            self.held += bytes.len();
            self.tally.answered += 1;
            return Ok(bytes);
        };
        self.refusals.push((name.clone(), refusal));
        self.tally.refused += 1;
        Err(Some(refusal))
    }
}

impl core::fmt::Debug for HostResources {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("HostResources")
            .field("tally", &self.tally)
            .field("refusals", &self.refusals)
            .finish_non_exhaustive()
    }
}

#[cfg(feature = "html")]
impl Resources for HostResources {
    fn fetch(
        &mut self,
        referring: &str,
        reference: &str,
        limits: &Limits,
    ) -> Result<(String, Vec<u8>), Unavailable> {
        let name = self
            .name(referring, reference, limits.max_path_len)
            .ok_or(Unavailable::Missing)?;
        self.ask(name)
    }

    fn rebase(&mut self, href: Option<&str>, limits: &Limits) {
        self.place.rebase(href, limits.max_path_len);
    }
}

/// Whether a reference made at `referring` names something outside a container
/// that holds it: it states a scheme, or what makes it was itself named by one.
#[cfg(feature = "epub")]
pub(crate) fn is_outside(referring: &str, reference: &str) -> bool {
    scheme_of(&stripped(reference)).is_some() || scheme_of(referring).is_some()
}

// ---- Where a document lies ---------------------------------------------------

/// Where a document lies, and what its own references resolve against.
#[derive(Clone)]
struct Place {
    /// The document's own address.
    #[cfg(feature = "html")]
    address: Base,
    /// That, or what its `<base href>` names.
    base: Base,
    /// Whether the root of the paths is known, so that a reference from it
    /// names something.
    rooted: bool,
}

/// An address a reference is resolved from.
#[derive(Clone, Debug, PartialEq)]
enum Base {
    /// A path below the host's root: a resolved name, or the folder of one
    /// ending in `/`.
    Path(String),
    /// An absolute URL.
    Url(String),
    /// Somewhere no name reaches: a `<base>` that climbs above the root, or one
    /// that names a host and no scheme to reach it by.
    #[cfg(feature = "html")]
    Nowhere,
}

impl Place {
    fn of(address: Base, rooted: bool) -> Place {
        Place {
            base: address.clone(),
            #[cfg(feature = "html")]
            address,
            rooted,
        }
    }

    /// Where [`crate::OpenOptions::address`] says a document lies.
    fn at(address: &str) -> Option<Place> {
        let address = if scheme_of(address).is_some() {
            let url = absolute(address.split('#').next()?)?;
            let (_, rest) = scheme_of(&url)?;
            // One that nothing resolves against places nothing.
            Parts::of(rest).is_hierarchical().then_some(())?;
            Base::Url(url)
        } else {
            Base::Path(host_path(address)?)
        };
        let text = match &address {
            Base::Url(text) | Base::Path(text) => text,
            #[cfg(feature = "html")]
            Base::Nowhere => return None,
        };
        is_near(text).then(|| Place::of(address, true))
    }

    /// The name of what `reference` names, written in the document at
    /// `referring`: this one where that is empty, and else a resource it was
    /// answered with, by its name.
    fn name(&self, referring: &str, reference: &str, most: usize) -> Option<ResourceName> {
        // Charged before anything is built from it, as `resolve_reference`
        // charges a container's.
        if reference.len() > most {
            return None;
        }
        let reference = stripped(reference);
        let reference = reference.split('#').next().filter(|r| !r.is_empty())?;
        let url = |url: String| (url.len() <= most).then_some(ResourceName::Url(url));
        if scheme_of(reference).is_some() {
            return url(absolute(reference)?);
        }
        if scheme_of(referring).is_some() {
            return url(relative(referring, reference)?);
        }
        let from = match &self.base {
            _ if !referring.is_empty() => referring,
            Base::Path(path) => path,
            Base::Url(base) => return url(relative(base, reference)?),
            #[cfg(feature = "html")]
            Base::Nowhere => return None,
        };
        beside(from, self.rooted, reference, most).map(ResourceName::Beside)
    }

    /// Sets what the document's references resolve against: what its
    /// `<base href>` names (HTML §4.2.3), itself resolved against where the
    /// document lies, and that address where it has none that is a base.
    #[cfg(feature = "html")]
    fn rebase(&mut self, href: Option<&str>, most: usize) {
        let href = href.filter(|href| href.len() <= most);
        let href = stripped(href.unwrap_or_default());
        self.base = match href.split('#').next() {
            None | Some("") => self.address.clone(),
            // HTML: a `data:` or a `javascript:` URL is no base.
            Some(href) if scheme_of(href).is_some() => {
                absolute(href).map_or_else(|| self.address.clone(), Base::Url)
            }
            Some(href) => match &self.address {
                Base::Url(from) => relative(from, href).map_or(Base::Nowhere, Base::Url),
                Base::Path(from) => {
                    folder(from, self.rooted, href, most).map_or(Base::Nowhere, Base::Path)
                }
                Base::Nowhere => Base::Nowhere,
            },
        };
    }
}

/// Whether references are resolved from `base`. Every name made from one
/// begins with what is before its last `/`, so that is held to the length of a
/// container's names.
fn is_near(base: &str) -> bool {
    let path = base.split('?').next().unwrap_or(base);
    path.rfind('/').is_none_or(|at| at < MAX_ZIP_NAME_LEN)
}

/// A reference without the white space a browser takes off it: controls and
/// spaces at either end, and tabs and line ends anywhere.
fn stripped(reference: &str) -> Cow<'_, str> {
    let trimmed = reference.trim_matches(|c: char| c <= ' ');
    if trimmed.contains(['\t', '\n', '\r']) {
        Cow::Owned(trimmed.replace(['\t', '\n', '\r'], ""))
    } else {
        Cow::Borrowed(trimmed)
    }
}

// ---- Paths --------------------------------------------------------------------

/// The path a host said a document lies at: names as they are and not a
/// reference, so nothing in it is an escape.
fn host_path(address: &str) -> Option<String> {
    let mut names: Vec<&str> = Vec::new();
    let mut folder = false;
    for name in address.split(['/', '\\']) {
        folder = matches!(name, "" | "." | "..");
        match name {
            "" | "." => {}
            ".." => {
                names.pop()?;
            }
            _ if paths::segment_defect(name).is_some() => return None,
            _ => names.push(name),
        }
    }
    let mut path = names.join("/");
    if folder && !path.is_empty() {
        path.push('/');
    }
    Some(path)
}

/// The path `reference` names from the document at `from`, or `None` where it
/// names none below the root.
fn beside(from: &str, rooted: bool, reference: &str, most: usize) -> Option<String> {
    let path = reference.split('?').next()?.replace('\\', "/");
    // `//host/a` names another host, with no scheme to reach it by, and `a/`,
    // `a/.` and `a/..` name folders.
    let last = unescaped(path.rsplit('/').next()?);
    if path.starts_with("//") || matches!(&*last, "" | "." | "..") || !is_near(from) {
        return None;
    }
    let (from, path) = match path.strip_prefix('/') {
        Some(rest) if rooted => (OCF_ROOT, rest),
        Some(_) => return None,
        None => (from, path.as_str()),
    };
    // An escaped `.` is a `.` (RFC 3986 §6.2.2.2), a dot segment's among them.
    let path = unescaped(path);
    let names: Vec<&str> = path.split('/').filter(|name| !name.is_empty()).collect();
    paths::resolve(from, &names.join("/"), most).ok()
}

/// The folder `href` names from the document at `from`, ending in `/` where it
/// is not the root: what is left of its path once its last name is taken off,
/// `.` and `..` being folders.
#[cfg(feature = "html")]
fn folder(from: &str, rooted: bool, href: &str, most: usize) -> Option<String> {
    let path = href.split('?').next()?.replace('\\', "/");
    let last = path.rsplit('/').next()?;
    let up_to = if matches!(last, "." | "..") {
        format!("{path}/")
    } else {
        path.get(..path.len() - last.len())?.to_owned()
    };
    // A file in the folder is named, and its name taken off again.
    beside(from, rooted, &format!("{up_to}x"), most)?
        .strip_suffix('x')
        .map(str::to_owned)
}

// ---- URLs ---------------------------------------------------------------------

/// The scheme a reference states and what follows its `:` (RFC 3986 §3.1), or
/// `None` for one that states none.
fn scheme_of(reference: &str) -> Option<(&str, &str)> {
    let at = reference.find([':', '/', '\\', '?', '#'])?;
    let rest = reference.get(at..)?.strip_prefix(':')?;
    let scheme = reference.get(..at)?;
    let mut bytes = scheme.bytes();
    let begins = bytes.next()?.is_ascii_alphabetic();
    let goes_on = bytes.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'));
    (begins && goes_on).then_some((scheme, rest))
}

/// Whether a scheme is one WHATWG's URL Standard calls special: its URLs have a
/// host and a path, and a `\` in them is a `/`.
fn is_special(scheme: &str) -> bool {
    matches!(scheme, "http" | "https" | "ws" | "wss" | "ftp" | "file")
}

/// Whether a scheme's URLs are their own content, so that there is nothing to
/// ask a host for by one and nothing beside it.
fn carries_itself(scheme: &str) -> bool {
    ["data", "javascript"]
        .iter()
        .any(|own| scheme.eq_ignore_ascii_case(own))
}

/// The port a scheme's URLs are at where they state none.
fn port_of(scheme: &str) -> Option<u16> {
    match scheme {
        "http" | "ws" => Some(80),
        "https" | "wss" => Some(443),
        "ftp" => Some(21),
        _ => None,
    }
}

/// What follows a URL's scheme (RFC 3986 §3), or a reference that states none.
/// A fragment is gone by here.
#[derive(Clone, Copy)]
struct Parts<'a> {
    authority: Option<&'a str>,
    path: &'a str,
    query: Option<&'a str>,
}

impl<'a> Parts<'a> {
    fn of(rest: &'a str) -> Parts<'a> {
        let (rest, query) = match rest.split_once('?') {
            Some((rest, query)) => (rest, Some(query)),
            None => (rest, None),
        };
        let Some(after) = rest.strip_prefix("//") else {
            return Parts {
                authority: None,
                path: rest,
                query,
            };
        };
        let cut = after.find('/').unwrap_or(after.len());
        Parts {
            authority: after.get(..cut),
            path: after.get(cut..).unwrap_or_default(),
            query,
        }
    }

    /// Whether a relative reference has something to resolve against here:
    /// `cid:seal` and `urn:x` are names with no parts.
    fn is_hierarchical(&self) -> bool {
        self.authority.is_some() || self.path.starts_with('/')
    }
}

/// `rest` with the `\` a special scheme reads as `/`, up to its query.
fn slashed<'a>(scheme: &str, rest: &'a str) -> Cow<'a, str> {
    if !is_special(scheme) || !rest.contains('\\') {
        return Cow::Borrowed(rest);
    }
    Cow::Owned(match rest.split_once('?') {
        Some((path, query)) => format!("{}?{query}", path.replace('\\', "/")),
        None => rest.replace('\\', "/"),
    })
}

/// A URL a document wrote, in its normal form.
fn absolute(url: &str) -> Option<String> {
    let (scheme, rest) = scheme_of(url)?;
    let scheme = scheme.to_ascii_lowercase();
    if carries_itself(&scheme) {
        return None;
    }
    let rest = slashed(&scheme, rest);
    composed(&scheme, Parts::of(&rest))
}

/// RFC 3986 §5.2.2: what a reference that states no scheme names from the URL
/// `base`, in its normal form.
fn relative(base: &str, reference: &str) -> Option<String> {
    let (scheme, rest) = scheme_of(base)?;
    if carries_itself(scheme) || !is_near(base) {
        return None;
    }
    let from = Parts::of(rest);
    if !from.is_hierarchical() {
        return None;
    }
    let reference = slashed(scheme, reference);
    let to = Parts::of(&reference);
    if to.authority.is_some() {
        return composed(scheme, to);
    }
    let merged;
    let (path, query) = if to.path.is_empty() {
        // The base's own path. With no query either, it is the document itself.
        (from.path, Some(to.query?))
    } else if to.path.starts_with('/') {
        (to.path, to.query)
    } else {
        let cut = from.path.rfind('/').map_or(0, |at| at + 1);
        merged = format!("{}{}", from.path.get(..cut).unwrap_or("/"), to.path);
        (merged.as_str(), to.query)
    };
    composed(
        scheme,
        Parts {
            authority: from.authority,
            path,
            query,
        },
    )
}

/// The URL of these parts, in its normal form (RFC 3986 §6.2.2 and §6.2.3).
fn composed(scheme: &str, parts: Parts<'_>) -> Option<String> {
    let mut out = format!("{scheme}:");
    match parts.authority {
        Some(authority) => {
            out.push_str("//");
            out.push_str(&host_of(scheme, authority)?);
            out.push_str(&without_dots(&unescaped(parts.path)));
        }
        // `file:/a` is `file:///a`: the file's host is this one.
        None if scheme == "file" && parts.path.starts_with('/') => {
            out.push_str("//");
            out.push_str(&without_dots(&unescaped(parts.path)));
        }
        None if is_special(scheme) || parts.path.is_empty() => return None,
        None if parts.path.starts_with('/') => {
            let path = without_dots(&unescaped(parts.path));
            // Written after the scheme it would read as a host.
            if path.starts_with("//") {
                return None;
            }
            out.push_str(&path);
        }
        None => out.push_str(&unescaped(parts.path)),
    }
    if let Some(query) = parts.query {
        out.push('?');
        out.push_str(&unescaped(query));
    }
    uri_of(&out)
}

/// The host and port of an authority, in their normal form, or `None` for one
/// that carries a user name or is no host.
fn host_of(scheme: &str, authority: &str) -> Option<String> {
    if authority.contains('@') {
        return None;
    }
    // The colons of an address in brackets are its own.
    let (host, port) = match authority.rfind(':') {
        Some(at) if !authority.get(at..)?.contains(']') => {
            (authority.get(..at)?, authority.get(at + 1..)?)
        }
        _ => (authority, ""),
    };
    let port = if port.is_empty() {
        None
    } else if port.bytes().all(|b| b.is_ascii_digit()) {
        Some(port.parse::<u16>().ok()?)
    } else {
        return None;
    };
    // An escape undone may be a letter in upper case, and putting the host in
    // lower case puts its escapes in it too.
    let host = unescaped(&unescaped(host).to_ascii_lowercase()).into_owned();
    let is_name =
        |c: char| !c.is_ascii() || c.is_ascii_alphanumeric() || "-._~!$&'()*+,;=[]:%".contains(c);
    // What is still escaped may only be what is not ASCII (RFC 3986 §3.2.2):
    // `example.com%2Fa` is a host to one reader and a host and a path to
    // another.
    let is_foreign = |after: &str| {
        let octet = after.get(..2).map(|digits| u8::from_str_radix(digits, 16));
        matches!(octet, Some(Ok(0x80..)))
    };
    if !host.chars().all(is_name) || !host.split('%').skip(1).all(is_foreign) {
        return None;
    }
    let host = match (scheme, host.as_str()) {
        // A file is at no port.
        ("file", _) if port.is_some() => return None,
        ("file", "localhost") => String::new(),
        ("file", _) => host,
        (_, "") => return None,
        _ => host,
    };
    Some(match port.filter(|port| port_of(scheme) != Some(*port)) {
        Some(port) => format!("{host}:{port}"),
        None => host,
    })
}

/// RFC 3986 §5.2.4: an absolute path with no `.` and no `..` in it. One that
/// climbs above the root stays at the root, and an empty path is the root.
fn without_dots(path: &str) -> String {
    let mut names: Vec<&str> = Vec::new();
    let mut folder = false;
    for name in path.strip_prefix('/').unwrap_or(path).split('/') {
        folder = matches!(name, "." | "..");
        match name {
            "." => {}
            ".." => {
                names.pop();
            }
            _ => names.push(name),
        }
    }
    let mut out = format!("/{}", names.join("/"));
    if folder && !names.is_empty() {
        out.push('/');
    }
    out
}

/// RFC 3986 §6.2.2: the escape of an unreserved character undone, and the
/// digits of every other in upper case. A `%` that begins no escape stays.
fn unescaped(text: &str) -> Cow<'_, str> {
    if !text.contains('%') {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('%') {
        out.push_str(before);
        let octet = after
            .get(..2)
            .filter(|digits| digits.bytes().all(|b| b.is_ascii_hexdigit()))
            .and_then(|digits| u8::from_str_radix(digits, 16).ok());
        rest = match octet {
            Some(octet) => {
                if octet.is_ascii_alphanumeric() || b"-._~".contains(&octet) {
                    out.push(char::from(octet));
                } else {
                    out.push_str(&format!("%{octet:02X}"));
                }
                after.get(2..).unwrap_or_default()
            }
            None => {
                out.push('%');
                after
            }
        };
    }
    out.push_str(rest);
    Cow::Owned(out)
}

#[cfg(test)]
mod tests;
