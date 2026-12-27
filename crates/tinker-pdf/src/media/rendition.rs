//! Renditions (ISO 32000-1 13.2.3 to 13.2.7): a medium with how and where it is to be played,
//! or a choice of several.

use tinker_pdf_cos::ObjRef;

use super::{Asked, LanguageTexts, MediaFile};
use crate::bookmarks::percent_decoded;
use crate::Permissions;

/// A medium with how and where it is to be played, or a choice of several (13.2.3).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Rendition {
    /// Its object, where it is one of its own.
    pub reference: Option<ObjRef>,
    /// `/N`: its name, for a person and among the document's own
    /// ([`Document::renditions`](crate::Document::renditions)).
    pub name: Option<String>,
    /// `/C`: what has to hold of its host for it to be played.
    pub criteria: Criteria,
    /// What it is.
    pub kind: RenditionKind,
    /// Why it is not to be played whatever its host has (13.2.2), the first reason there is.
    /// `None` leaves that to the host. A choice says it of itself alone, and each rendition in
    /// it of its own.
    pub non_viable: Option<NonViable>,
    /// Whether something that it or a rendition in it states was left unread, for what may be
    /// copied or for how deep it lies.
    pub incomplete: bool,
}

impl Rendition {
    /// One that is `kind`, with no object, no name and nothing asked of its host.
    ///
    /// A host tries what it would play on renditions of its own making:
    ///
    /// ```
    /// # use tinker_pdf::media::{MediaRendition, MinimumDepth, MinimumSize, Monitor, Rendition};
    /// # use tinker_pdf::media::RenditionKind;
    /// let small = Rendition::new(RenditionKind::Media(Box::new(MediaRendition::default())));
    /// let mut large = small.clone();
    /// large.criteria.size = Some(MinimumSize::new([1280, 720], Monitor::Document));
    /// large.criteria.depth = Some(MinimumDepth::new(24, Monitor::Document));
    /// let either = Rendition::new(RenditionKind::Selector(vec![large, small]));
    ///
    /// let mut asked = 0;
    /// let played = either.choose(&mut |one| {
    ///     asked += 1;
    ///     one.criteria.is_empty()
    /// });
    /// assert!(played.is_some());
    /// assert_eq!(asked, 3, "of the choice, and of each of the two in it");
    /// ```
    #[must_use]
    pub fn new(kind: RenditionKind) -> Rendition {
        Rendition {
            reference: None,
            name: None,
            criteria: Criteria::default(),
            kind,
            non_viable: None,
            incomplete: false,
        }
    }
}

/// What a rendition is (Table 266's `/S`).
///
/// ```
/// # use tinker_pdf::media::{Rendition, RenditionKind};
/// # use tinker_pdf::{Document, ObjRef, Object};
/// # let file: &[u8] = b"%PDF-1.7
/// # 1 0 obj
/// # << /Type /Catalog /Pages 2 0 R >>
/// # endobj
/// # 2 0 obj
/// # << /Type /Pages /Kids [3 0 R] /Count 1 >>
/// # endobj
/// # 3 0 obj
/// # << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] >>
/// # endobj
/// # 5 0 obj
/// # << /S /SR /R [<< /S /MR /C << /S /MCD /D (a.mp4) >> >> << /S /SR /R [<< /S /MR >>] >>] >>
/// # endobj
/// # trailer
/// # << /Size 6 /Root 1 0 R >>
/// # %%EOF";
/// # let document = Document::open(file)?;
/// # let rendition = document.rendition(&Object::Ref(ObjRef::new(5, 0))).ok_or("no rendition")?;
/// /// How many media there are to choose from, however deep a choice is in another.
/// fn media(rendition: &Rendition) -> usize {
///     match &rendition.kind {
///         RenditionKind::Media(_) => 1,
///         RenditionKind::Selector(several) => several.iter().map(media).sum(),
///         _ => 0,
///     }
/// }
/// assert_eq!(media(&rendition), 2);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum RenditionKind {
    /// `/MR`: a medium.
    Media(Box<MediaRendition>),
    /// `/SR`: a choice of several, the one to be preferred first (`/R`).
    Selector(Vec<Rendition>),
    /// Anything else, which [`NonViable::Kind`] names.
    Unknown,
}

/// A medium, how it is to be played and where (13.2.3.2 Table 271).
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct MediaRendition {
    /// `/C`: what is played. `None` where a player that needs nothing to play is what is asked
    /// for.
    pub clip: Option<MediaClip>,
    /// `/P`: how.
    pub play: PlayParameters,
    /// `/SP`: where.
    pub screen: ScreenParameters,
}

/// Why a rendition is not to be played, whatever its host has (13.2.2).
///
/// What somebody is told of a film that no host plays:
///
/// ```
/// # use tinker_pdf::media::NonViable;
/// # use tinker_pdf::{Document, ObjRef, Object};
/// # let file: &[u8] = b"%PDF-1.7
/// # 1 0 obj
/// # << /Type /Catalog /Pages 2 0 R >>
/// # endobj
/// # 2 0 obj
/// # << /Type /Pages /Kids [3 0 R] /Count 1 >>
/// # endobj
/// # 3 0 obj
/// # << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] >>
/// # endobj
/// # 5 0 obj
/// # << /S /MR /C << /S /MCD /CT (video/mp4) /D 6 0 R >> /MH << /Smell /Tar >> >>
/// # endobj
/// # 6 0 obj
/// # << /Type /Filespec /F (film.mp4) /EF << /F 7 0 R >> >>
/// # endobj
/// # 7 0 obj
/// # << /Type /EmbeddedFile /Length 5 >>
/// # stream
/// # movie
/// # endstream
/// # endobj
/// # trailer
/// # << /Size 8 /Root 1 0 R >>
/// # %%EOF";
/// # let document = Document::open(file)?;
/// # let rendition = document.rendition(&Object::Ref(ObjRef::new(5, 0))).ok_or("no rendition")?;
/// let told = match rendition.non_viable {
///     Some(NonViable::Requirement(entry)) => format!("it asks for /{entry}, whatever that is"),
///     Some(other) => other.to_string(),
///     None => "it can be played".to_string(),
/// };
/// assert_eq!(told, "it asks for /Smell, whatever that is");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum NonViable {
    /// The rendition, its clip, or a place or a length of time in that, is of a kind that 13.2
    /// does not have: the `/S` it states, or nothing where it states none.
    Kind(String),
    /// An `/MH` has an entry that no table has, or one whose value its table does not: the
    /// entry's key.
    Requirement(String),
    /// Its criteria ask something of a monitor that Table 293 does not have.
    Monitor,
    /// It has no clip, and asks for no player that needs none (13.2.3.2).
    NoClip,
    /// Its clip comes to no data: it is a section of nothing, or of itself, or it names neither
    /// a file nor a form XObject.
    NoData,
    /// What its clip's data are in does not state a `/Type` that is known, as a file that is
    /// given by its name alone does not (13.2.4.2).
    Untyped,
    /// Its clip's permissions have an entry, or a value of one, that Table 275 does not.
    Permissions,
}

impl core::fmt::Display for NonViable {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            NonViable::Kind(kind) if kind.is_empty() => f.write_str("a part of it has no kind"),
            NonViable::Kind(kind) => {
                write!(f, "a part of it is of the kind /{kind}, which there is not")
            }
            NonViable::Requirement(key) => {
                write!(f, "its /{key} has to be honoured, and is not known")
            }
            NonViable::Monitor => f.write_str("it asks for a monitor there is no number for"),
            NonViable::NoClip => f.write_str("it has nothing to play"),
            NonViable::NoData => f.write_str("its clip has no data"),
            NonViable::Untyped => f.write_str("its clip's data do not say what they are"),
            NonViable::Permissions => f.write_str("its clip's permissions are not known"),
        }
    }
}

impl Rendition {
    /// The medium a host is to play: the first there is that it can, a choice searched before
    /// what comes after it (13.2.3.3).
    ///
    /// `viable` says of a rendition whether the host can play it: whether what it has meets the
    /// [`Criteria`], and of a medium whether all of it that has to be honoured can be. It is
    /// asked of a choice before the renditions in it, and where it says no of that it is asked of
    /// none of them. It is not asked of a rendition that is [`Rendition::non_viable`].
    pub fn choose(&self, viable: &mut dyn FnMut(&Rendition) -> bool) -> Option<&MediaRendition> {
        if self.non_viable.is_some() || !viable(self) {
            return None;
        }
        match &self.kind {
            RenditionKind::Media(medium) => Some(medium),
            RenditionKind::Selector(renditions) => {
                let mut renditions = renditions.iter();
                renditions.find_map(|rendition| rendition.choose(viable))
            }
            RenditionKind::Unknown => None,
        }
    }
}

/// What has to hold of a host for a rendition to be played, all of it (13.2.3.1 Table 268):
/// what the rendition's `/MH` has, and of its `/BE` what that has not.
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct Criteria {
    /// `/A`: that whoever plays it wants to hear audio descriptions, or wants not to.
    pub audio_descriptions: Option<bool>,
    /// `/C`: that they want to see captions, or want not to.
    pub captions: Option<bool>,
    /// `/O`: that they want to hear overdubs, or want not to.
    pub overdubs: Option<bool>,
    /// `/S`: that they want to see subtitles, or want not to.
    pub subtitles: Option<bool>,
    /// `/R`: how many bits a second the host's connection carries at the least.
    pub bandwidth: Option<i64>,
    /// `/D`: how many colours a monitor shows at the least.
    pub depth: Option<MinimumDepth>,
    /// `/Z`: how large a monitor is at the least.
    pub size: Option<MinimumSize>,
    /// `/V`: which software the host is, one of these where there are any.
    pub software: Vec<SoftwareIdentifier>,
    /// `/P`: the version of PDF whose multimedia the host reads all of, at the least.
    pub version: Option<(u8, u8)>,
    /// `/P`: that version at the most, where there is one.
    pub last_version: Option<(u8, u8)>,
    /// `/L`: which languages the host speaks, one of these where there are any.
    pub languages: Vec<String>,
}

impl Criteria {
    /// Whether nothing is asked.
    ///
    /// ```
    /// # use tinker_pdf::media::Criteria;
    /// let mut asked = Criteria::default();
    /// assert!(asked.is_empty(), "any host will do");
    /// asked.captions = Some(true);
    /// assert!(!asked.is_empty());
    /// ```
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Criteria::default()
    }

    /// Whether a host that runs in `language`, an identifier as `fr` or `en-US` is, is one that
    /// [`Criteria::languages`] asks for: where one of them is its own, or where it states no more
    /// than what the language is and one of them is of that. Any is, where there are none.
    ///
    /// ```
    /// # use tinker_pdf::media::Criteria;
    /// let mut asked = Criteria::default();
    /// assert!(asked.admits_language("fi"), "nothing is said of one");
    /// asked.languages = vec!["en-US".to_string(), "fr".to_string()];
    /// assert!(asked.admits_language("fr"));
    /// assert!(asked.admits_language("en"), "which does not say whose English");
    /// assert!(!asked.admits_language("en-GB"));
    /// ```
    #[must_use]
    pub fn admits_language(&self, language: &str) -> bool {
        let primary = |of: &str| of.split('-').next().map(str::to_ascii_lowercase);
        let is_primary = !language.contains('-');
        self.languages.is_empty()
            || self.languages.iter().any(|held| {
                held.eq_ignore_ascii_case(language)
                    || is_primary && primary(held) == primary(language)
            })
    }
}

/// How many colours a monitor is to show at the least (Table 269).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct MinimumDepth {
    /// `/V`: in bits.
    pub bits: i64,
    /// `/M`: which monitor.
    pub monitor: Monitor,
}

impl MinimumDepth {
    /// `bits` on `monitor`.
    ///
    /// ```
    /// # use tinker_pdf::media::{MinimumDepth, Monitor};
    /// let asked = MinimumDepth::new(24, Monitor::Deepest);
    /// // Of a host with two monitors it is the one with the most colours that has to show them.
    /// let monitors = [8, 30];
    /// assert!(monitors.iter().max().is_some_and(|bits| *bits >= asked.bits));
    /// assert_eq!(asked.monitor, Monitor::Deepest);
    /// ```
    #[must_use]
    pub const fn new(bits: i64, monitor: Monitor) -> MinimumDepth {
        MinimumDepth { bits, monitor }
    }
}

/// How large a monitor is to be at the least (Table 270).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct MinimumSize {
    /// `/V`: its width and its height, in pixels.
    pub pixels: [i64; 2],
    /// `/M`: which monitor.
    pub monitor: Monitor,
}

impl MinimumSize {
    /// `pixels`, a width and a height, on `monitor`.
    ///
    /// ```
    /// # use tinker_pdf::media::{MinimumSize, Monitor};
    /// let asked = MinimumSize::new([1280, 720], Monitor::Primary);
    /// let [width, height] = asked.pixels;
    /// let has_room = |monitor: [i64; 2]| monitor[0] >= width && monitor[1] >= height;
    /// assert!(has_room([1920, 1080]) && !has_room([1024, 768]));
    /// ```
    #[must_use]
    pub const fn new(pixels: [i64; 2], monitor: Monitor) -> MinimumSize {
        MinimumSize { pixels, monitor }
    }
}

/// One of the monitors a system has (13.2.7.5 Table 293).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Monitor {
    /// 0: the one with most of the document's window.
    Document,
    /// 1: the one with least of the document's window.
    LeastOfDocument,
    /// 2: the primary one, or [`Monitor::Document`] where none is.
    Primary,
    /// 3: the one with most colours.
    Deepest,
    /// 4: the one with most pixels.
    Largest,
    /// 5: the highest, in pixels.
    Highest,
    /// 6: the widest.
    Widest,
}

/// A medium's data, or a part of them (13.2.4).
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct MediaClip {
    /// The sections it is, each a part of the next and the last a part of the data; nothing
    /// where it is all of them.
    pub sections: Vec<ClipSection>,
    /// The data. `None` where the sections come to none.
    pub data: Option<ClipData>,
}

/// A part of a clip (13.2.4.3 Table 277).
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct ClipSection {
    /// Its object, where it is one of its own.
    pub reference: Option<ObjRef>,
    /// `/N`: its name, for a person.
    pub name: Option<String>,
    /// `/Alt`: what is said in its place where it cannot be played.
    pub alternate: LanguageTexts,
    /// `/B`: where it begins in the clip it is a part of, or `None` for where that does. Where
    /// the section it is given in has to honour one, so has each that is a part of that.
    pub begin: Option<Asked<MediaOffset>>,
    /// `/E`: where it ends in the clip it is a part of, or `None` for where that does.
    pub end: Option<Asked<MediaOffset>>,
}

/// A place in a medium (13.2.6.2 Tables 285 to 288).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum MediaOffset {
    /// `/T`: so many seconds from its beginning.
    Seconds(f64),
    /// `/F`: a frame, from zero.
    Frame(i64),
    /// `/M`: a place that the medium has a name for.
    Marker(String),
}

/// The data of a medium (13.2.4.2 Table 274).
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct ClipData {
    /// The clip's object, where it is one of its own.
    pub reference: Option<ObjRef>,
    /// `/N`: its name, for a person.
    pub name: Option<String>,
    /// `/D`: what it is, or `None` where it names nothing that can be played.
    pub source: Option<MediaSource>,
    /// `/CT`: what it is written in, a MIME type. What the file says of itself in the document
    /// does not count (13.2.4.2).
    pub content_type: Option<String>,
    /// `/P`: when a host may write it into a file of its own to play it.
    pub temporary_files: TemporaryFiles,
    /// `/Alt`: what is said in its place where it cannot be played.
    pub alternate: LanguageTexts,
    /// `/PL`: which players may play it.
    pub players: Players,
    /// `/BU`: the URL that relative ones in the medium start from. Where there is none and the
    /// file is in the document, that is the document's own, as well as can be.
    pub base_url: Option<Asked<String>>,
}

/// What a clip's data are (Table 274's `/D`).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum MediaSource {
    /// A file.
    File(MediaFile),
    /// A form XObject, which whatever shows the document draws as the medium.
    Form(ObjRef),
}

/// When a host may write a medium into a file of its own to play it (Table 275's `/TF`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum TemporaryFiles {
    /// `(TEMPNEVER)`: never, which is so where nothing is said or nothing that is known.
    #[default]
    Never,
    /// `(TEMPEXTRACT)`: where the document's content may be extracted.
    Extraction,
    /// `(TEMPACCESS)`: where it may be, if for accessibility alone.
    Accessibility,
    /// `(TEMPALWAYS)`: always.
    Always,
}

impl TemporaryFiles {
    /// Whether a host may, in a document of these permissions
    /// ([`Document::permissions`](crate::Document::permissions)).
    ///
    /// ```
    /// # use tinker_pdf::media::TemporaryFiles;
    /// # use tinker_pdf::Document;
    /// # let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata");
    /// # let document = Document::open(std::fs::read(format!("{folder}/simple-text.pdf"))?)?;
    /// // A document that forbids nothing, and a film of it that forbids it by itself.
    /// let permissions = document.permissions();
    /// assert!(TemporaryFiles::Extraction.allowed(permissions));
    /// assert!(!TemporaryFiles::Never.allowed(permissions));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn allowed(self, permissions: Permissions) -> bool {
        match self {
            TemporaryFiles::Never => false,
            TemporaryFiles::Extraction => permissions.copy(),
            TemporaryFiles::Accessibility => permissions.copy() || permissions.accessibility(),
            TemporaryFiles::Always => true,
        }
    }
}

/// Which players may play a medium (13.2.7.2 Table 290).
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct Players {
    /// `/MU`: those one of which has to be used, where there are any.
    pub required: Vec<SoftwareIdentifier>,
    /// `/A`: those any of which may be, where none is required.
    pub allowed: Vec<SoftwareIdentifier>,
    /// `/NU`: those that may not, whatever the others say; and those of the others that say more
    /// than is known (13.2.7.2).
    pub barred: Vec<SoftwareIdentifier>,
}

/// Software as a host knows it: what [`SoftwareIdentifier::matches`] is asked of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Software<'s> {
    /// Its name, `ADBE_Acrobat` for one (Annex E).
    pub name: &'s str,
    /// Its version, the greatest part first.
    pub version: &'s [u32],
    /// The system it runs on, as SMIL 2.0's `systemOperatingSystem` calls it.
    pub system: &'s str,
}

/// Some software, by its name, its versions and the systems it runs on (13.2.7.4 Table 292).
///
/// The default is any version of what no URI names, on any system.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct SoftwareIdentifier {
    /// `/U`: the URI that names it.
    pub uri: Option<String>,
    /// `/L`: the version it begins with, the greatest part first. One that is empty is later
    /// than any other.
    pub first: Vec<i64>,
    /// `/LI`: whether that version is one of them.
    pub with_first: bool,
    /// `/H`: the version it ends with.
    pub last: Vec<i64>,
    /// `/HI`: whether that version is one of them.
    pub with_last: bool,
    /// `/OS`: the systems, any where there are none here.
    pub systems: Vec<String>,
}

impl Default for SoftwareIdentifier {
    /// Table 292's own: from the version 0 on, with that, and without end.
    fn default() -> SoftwareIdentifier {
        SoftwareIdentifier {
            uri: None,
            first: vec![0],
            with_first: true,
            last: Vec::new(),
            with_last: true,
            systems: Vec::new(),
        }
    }
}

/// The scheme of a URI that names software (13.2.7.4.2).
const SOFTWARE_NAME: &str = "vnd.adobe.swname:";

impl SoftwareIdentifier {
    /// The software's name, out of [`SoftwareIdentifier::uri`]; `None` where that is in no scheme
    /// that is known, or no URI.
    ///
    /// ```
    /// # use tinker_pdf::media::{Software, SoftwareIdentifier};
    /// let mut player = SoftwareIdentifier::default();
    /// assert_eq!(player.name(), None);
    /// player.uri = Some("vnd.adobe.swname:EXMP_Player".to_string());
    /// assert_eq!(player.name().as_deref(), Some("EXMP_Player"));
    /// ```
    #[must_use]
    pub fn name(&self) -> Option<String> {
        let uri = self.uri.as_deref()?;
        let (scheme, name) = uri.split_at_checked(SOFTWARE_NAME.len())?;
        if !scheme.eq_ignore_ascii_case(SOFTWARE_NAME) {
            return None;
        }
        String::from_utf8(percent_decoded(name)?).ok()
    }

    /// Whether this names `software` (13.2.7.4.1).
    ///
    /// ```
    /// # use tinker_pdf::media::{Software, SoftwareIdentifier};
    /// // From version 6 on, and before version 9.
    /// let mut player = SoftwareIdentifier::default();
    /// player.uri = Some("vnd.adobe.swname:EXMP_Player".to_string());
    /// (player.first, player.last, player.with_last) = (vec![6], vec![9], false);
    /// let is_it = |version: &[u32]| {
    ///     player.matches(&Software { name: "EXMP_Player", version, system: "linux" })
    /// };
    /// assert!(is_it(&[6]) && is_it(&[8, 2]));
    /// assert!(!is_it(&[5, 9]) && !is_it(&[9]));
    /// ```
    #[must_use]
    pub fn matches(&self, software: &Software<'_>) -> bool {
        let is_version = |version: &[i64]| version.iter().all(|part| *part >= 0);
        if !is_version(&self.first) || !is_version(&self.last) {
            return false;
        }
        let version: Vec<i64> = software
            .version
            .iter()
            .map(|part| i64::from(*part))
            .collect();
        let from = compared(&version, &self.first);
        let to = compared(&version, &self.last);
        (from.is_gt() || from.is_eq() && self.with_first)
            && (to.is_lt() || to.is_eq() && self.with_last)
            && (self.systems.is_empty() || self.systems.iter().any(|held| held == software.system))
            && self.name().is_some_and(|name| name == software.name)
    }
}

/// How the version `a` stands to `b` (13.2.7.4.3): an empty one is later than any other, and the
/// parts one has and the other has not are compared with nought.
fn compared(a: &[i64], b: &[i64]) -> core::cmp::Ordering {
    if a.is_empty() || b.is_empty() {
        return a.is_empty().cmp(&b.is_empty());
    }
    let part = |version: &[i64], at: usize| version.get(at).copied().unwrap_or(0);
    let parts = (0..a.len().max(b.len())).map(|at| part(a, at).cmp(&part(b, at)));
    parts
        .into_iter()
        .find(|order| order.is_ne())
        .unwrap_or(core::cmp::Ordering::Equal)
}

impl MediaRendition {
    /// Whether `player` may be used to play this (13.2.7.2), going by what its clip and
    /// [`MediaRendition::play`] say of players. `plays` is whether it plays what the clip's
    /// [`content_type`](ClipData::content_type) is, and `None` where that is not known.
    ///
    /// ```
    /// # use tinker_pdf::media::{MediaRendition, Software, SoftwareIdentifier};
    /// // A film that one player is not to be used for, whatever it plays.
    /// let mut barred = SoftwareIdentifier::default();
    /// barred.uri = Some("vnd.adobe.swname:EXMP_Player".to_string());
    /// let mut medium = MediaRendition::default();
    /// medium.play.players.barred.push(barred);
    /// let named = |name| Software { name, version: &[1], system: "linux" };
    /// assert!(!medium.admits(&named("EXMP_Player"), Some(true)));
    /// assert!(medium.admits(&named("EXMP_Other"), Some(true)));
    /// ```
    #[must_use]
    pub fn admits(&self, player: &Software<'_>, plays: Option<bool>) -> bool {
        let data = self.clip.as_ref().and_then(|clip| clip.data.as_ref());
        let players = data.map(|data| &data.players).into_iter();
        let players: Vec<&Players> = players.chain([&self.play.players]).collect();
        let is_in = |list: &[SoftwareIdentifier]| list.iter().any(|held| held.matches(player));
        if plays == Some(false) || players.iter().any(|players| is_in(&players.barred)) {
            return false;
        }
        let mut required = players
            .iter()
            .filter(|players| !players.required.is_empty())
            .peekable();
        if required.peek().is_some() {
            return required.all(|players| is_in(&players.required));
        }
        plays.is_some() || players.iter().any(|players| is_in(&players.allowed))
    }
}

/// How a medium is to be played (13.2.5 Tables 279 and 280).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct PlayParameters {
    /// `/PL`: by which players.
    pub players: Players,
    /// `/V`: how loud, in hundredths of how loud it was recorded. Nought is mute.
    pub volume: Asked<i64>,
    /// `/C`: whether the player shows its controls.
    pub controls: Asked<bool>,
    /// `/F`: how it is fitted into the rectangle it plays in.
    pub fit: Asked<Fit>,
    /// `/D`: how long.
    pub duration: Asked<PlayDuration>,
    /// `/A`: whether it plays as soon as it is there, and does not begin halted.
    pub autoplay: Asked<bool>,
    /// `/RC`: how many times over it is played for that long, or `None` for without end.
    pub repeat: Asked<Option<f64>>,
}

impl Default for PlayParameters {
    /// What a rendition has that states nothing.
    fn default() -> PlayParameters {
        PlayParameters {
            players: Players::default(),
            volume: Asked::by_default(100),
            controls: Asked::by_default(false),
            fit: Asked::by_default(Fit::Player),
            duration: Asked::by_default(PlayDuration::Intrinsic),
            autoplay: Asked::by_default(true),
            repeat: Asked::by_default(Some(1.0)),
        }
    }
}

/// How a medium is fitted into the rectangle it plays in (Table 280's `/F`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Fit {
    /// 0: as large as it is all seen, its shape kept.
    Meet,
    /// 1: as small as it covers the rectangle, its shape kept, and cut to it.
    Slice,
    /// 2: to the rectangle, whatever becomes of its shape.
    Fill,
    /// 3: at its own size, to be scrolled where it is larger.
    Scroll,
    /// 4: at its own size, and cut to the rectangle.
    Hidden,
    /// 5: as the player does.
    Player,
}

/// How long a medium is played (Table 281).
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum PlayDuration {
    /// `/I`: as long as it is.
    Intrinsic,
    /// `/F`: without end.
    Endless,
    /// `/T`: for so many seconds, standing still at its end where it is shorter.
    Seconds(f64),
}

/// Where a medium is to be played (13.2.6 Tables 282 and 283).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct ScreenParameters {
    /// `/W`: in what.
    pub window: Asked<PlayWindow>,
    /// `/B`: over which red, green and blue, each from nought to one, where it does not cover the
    /// rectangle it plays in; `None` leaves that to the host.
    pub background: Option<Asked<[f64; 3]>>,
    /// `/O`: how opaque that is.
    pub opacity: Asked<f64>,
    /// `/M`: on which monitor a window of its own is.
    pub monitor: Asked<Monitor>,
    /// `/F`: how that window is where it is [`PlayWindow::Floating`], and `None` where it is not.
    pub floating: Option<FloatingWindow>,
}

impl Default for ScreenParameters {
    /// What a rendition has that states nothing.
    fn default() -> ScreenParameters {
        ScreenParameters {
            window: Asked::by_default(PlayWindow::Annotation),
            background: None,
            opacity: Asked::by_default(1.0),
            monitor: Asked::by_default(Monitor::Document),
            floating: None,
        }
    }
}

/// What a medium is played in (Table 283's `/W`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PlayWindow {
    /// 0: a window of its own.
    Floating,
    /// 1: the whole of a monitor.
    FullScreen,
    /// 2: none that is seen.
    Hidden,
    /// 3: the rectangle of the annotation it is played on.
    Annotation,
}

/// A window of its own that a medium is played in (Table 284).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct FloatingWindow {
    /// `/D`: how wide and how high it is in pixels, without its title bar and its edges. The
    /// table has it stated always, and `None` is where it is not.
    pub size: Option<Asked<[i64; 2]>>,
    /// `/RT`: what it is placed against.
    pub against: Asked<WindowAnchor>,
    /// `/P`: where it is against that.
    pub position: Asked<WindowPosition>,
    /// `/O`: what is done where not all of it would be seen.
    pub offscreen: Asked<Offscreen>,
    /// `/T`: whether it has a title bar.
    pub title_bar: Asked<bool>,
    /// `/UC`: whether that has something to close the window by.
    pub closable: Asked<bool>,
    /// `/R`: whether a person may make it larger and smaller.
    pub resizing: Asked<Resizing>,
    /// `/TT`: what the title bar says; `None` leaves that to the host.
    pub title: Option<Asked<LanguageTexts>>,
}

impl Default for FloatingWindow {
    /// What a window has of which nothing is stated.
    fn default() -> FloatingWindow {
        FloatingWindow {
            size: None,
            against: Asked::by_default(WindowAnchor::Document),
            position: Asked::by_default(WindowPosition::Centre),
            offscreen: Asked::by_default(Offscreen::Moved),
            title_bar: Asked::by_default(true),
            closable: Asked::by_default(true),
            resizing: Asked::by_default(Resizing::None),
            title: None,
        }
    }
}

/// What a floating window is placed against (Table 284's `/RT`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum WindowAnchor {
    /// 0: the document's window.
    Document,
    /// 1: the application's.
    Application,
    /// 2: all monitors as one.
    Desktop,
    /// 3: the monitor that [`ScreenParameters::monitor`] says.
    Monitor,
}

/// Where a floating window is against its [`WindowAnchor`] (Table 284's `/P`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum WindowPosition {
    /// 0.
    UpperLeft,
    /// 1.
    UpperCentre,
    /// 2.
    UpperRight,
    /// 3.
    CentreLeft,
    /// 4.
    Centre,
    /// 5.
    CentreRight,
    /// 6.
    LowerLeft,
    /// 7.
    LowerCentre,
    /// 8.
    LowerRight,
}

/// What is done with a floating window not all of which would be seen (Table 284's `/O`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Offscreen {
    /// 0: nothing.
    Left,
    /// 1: it is moved or made smaller, so that it is.
    Moved,
    /// 2: the medium is not viable then.
    NotViable,
}

/// Whether a person may make a floating window larger and smaller (Table 284's `/R`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Resizing {
    /// 0: no.
    None,
    /// 1: where it keeps its shape.
    KeepingShape,
    /// 2: as they like.
    Free,
}

impl<T> Asked<T> {
    /// A value that nothing states, which is as if a `/BE` had it (13.2.2).
    fn by_default(value: T) -> Asked<T> {
        Asked { value, must: false }
    }
}
