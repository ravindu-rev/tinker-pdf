//! Multimedia (ISO 32000-1 13.2 to 13.4, and the rich media of ISO 32000-2 13.7): what a
//! document has for its host to play, and how it asks for that to be played.
//!
//! **Nothing here plays, opens or fetches anything.** What the document has is read
//! into types, and the bytes of a file that it holds itself are handed over by
//! [`Document::embedded_file_data`]. The player, the window it plays in, and whether a
//! file is fetched that the document only names, are the host's.
//!
//! [`Page::media`] has the annotations of a page that media play on, and
//! [`Document::media`] one of them. A medium is set off by an action, as anything else
//! is ([`crate::form_actions`]): a
//! [`RenditionAction`](crate::form_actions::RenditionAction) names a rendition, which
//! [`Document::rendition`] reads, and the annotation it is played on. A [`Rendition`] is
//! a medium with how and where it is to be played, or a choice of several, of which
//! [`Rendition::choose`] finds the one a host is to play. A [`Sound`] is samples, which
//! [`Sound::samples`] decodes and [`Sound::wave`] makes a file of; [`Document::sound`]
//! reads the one that the action of a sound names. A [`Movie`] is a file with how it is
//! played, and [`RichMedia`] are files that are played together.
//!
//! ```
//! use tinker_pdf::media::{MediaContent, MediaSource};
//! use tinker_pdf::{Action, Document};
//!
//! # let file: &[u8] = b"%PDF-1.7
//! # 1 0 obj
//! # << /Type /Catalog /Pages 2 0 R >>
//! # endobj
//! # 2 0 obj
//! # << /Type /Pages /Kids [3 0 R] /Count 1 >>
//! # endobj
//! # 3 0 obj
//! # << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Annots [4 0 R] >>
//! # endobj
//! # 4 0 obj
//! # << /Type /Annot /Subtype /Screen /Rect [20 20 180 140] /T (Trailer)
//! #    /A << /S /Rendition /OP 0 /AN 4 0 R /R 5 0 R >> >>
//! # endobj
//! # 5 0 obj
//! # << /S /MR /C << /S /MCD /CT (video/mp4) /D 6 0 R >> >>
//! # endobj
//! # 6 0 obj
//! # << /Type /Filespec /F (trailer.mp4) /EF << /F 7 0 R >> >>
//! # endobj
//! # 7 0 obj
//! # << /Type /EmbeddedFile /Length 5 >>
//! # stream
//! # movie
//! # endstream
//! # endobj
//! # trailer
//! # << /Size 8 /Root 1 0 R >>
//! # %%EOF";
//! let document = Document::open(file)?;
//! let page = document.page(0).expect("a page");
//! let media = page.media();
//! let MediaContent::Screen(screen) = &media[0].content else {
//!     unreachable!("a screen annotation");
//! };
//! // What a click on it does.
//! let Action::Rendition(play) = &screen.actions[0].actions[0] else {
//!     unreachable!("a rendition action");
//! };
//! let rendition = play.rendition.as_ref().expect("a rendition");
//! let rendition = document.rendition(rendition).expect("a rendition");
//! // A host says of each rendition whether it can play it; this one can play them all.
//! let medium = rendition.choose(&mut |_| true).expect("a medium");
//! let clip = medium.clip.as_ref().and_then(|clip| clip.data.as_ref());
//! let clip = clip.expect("a clip's data");
//! assert_eq!(clip.content_type.as_deref(), Some("video/mp4"));
//! let Some(MediaSource::File(file)) = &clip.source else {
//!     unreachable!("a file");
//! };
//! let stream = file.stream.expect("the file is in the document");
//! assert_eq!(document.embedded_file_data(stream)?.data, b"movie");
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! A film in two sizes, of which a host plays the one that its screen and its line have room for:
//!
//! ```
//! # use tinker_pdf::media::{Criteria, MinimumDepth, MinimumSize};
//! # use tinker_pdf::{Document, ObjRef, Object};
//! # let file: &[u8] = b"%PDF-1.7
//! # 1 0 obj
//! # << /Type /Catalog /Pages 2 0 R >>
//! # endobj
//! # 2 0 obj
//! # << /Type /Pages /Kids [3 0 R] /Count 1 >>
//! # endobj
//! # 3 0 obj
//! # << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] >>
//! # endobj
//! # 5 0 obj
//! # << /S /SR /R [
//! # << /S /MR /C << /S /MCD /N (large) /CT (video/mp4) /D 6 0 R >>
//! # /MH << /C << /R 8000000 /D << /V 24 >> /Z << /V [1280 720] >> /L [(en)] >> >> >>
//! # << /S /MR /C << /S /MCD /N (small) /CT (video/mp4) /D 6 0 R >> >>
//! # ] >>
//! # endobj
//! # 6 0 obj
//! # << /Type /Filespec /F (film.mp4) /EF << /F 7 0 R >> >>
//! # endobj
//! # 7 0 obj
//! # << /Type /EmbeddedFile /Length 5 >>
//! # stream
//! # movie
//! # endstream
//! # endobj
//! # trailer
//! # << /Size 8 /Root 1 0 R >>
//! # %%EOF";
//! # let document = Document::open(file)?;
//! # let rendition = document.rendition(&Object::Ref(ObjRef::new(5, 0))).ok_or("no rendition")?;
//! // What this host has, held to what a rendition asks for.
//! let (line, screen, colours) = (2_000_000, [1920, 1080], 24);
//! let is_met = |asked: &Criteria| {
//!     let fits = |size: MinimumSize| size.pixels[0] <= screen[0] && size.pixels[1] <= screen[1];
//!     let shows = |depth: MinimumDepth| depth.bits <= colours;
//!     asked.is_empty()
//!         || asked.admits_language("en-GB")
//!             && asked.bandwidth.is_none_or(|bits| bits <= line)
//!             && asked.size.is_none_or(fits)
//!             && asked.depth.is_none_or(shows)
//! };
//! let medium = rendition.choose(&mut |one| is_met(&one.criteria)).ok_or("neither")?;
//! let clip = medium.clip.as_ref().and_then(|clip| clip.data.as_ref()).ok_or("no clip")?;
//! assert_eq!(clip.name.as_deref(), Some("small"), "the line is too slow for the large one");
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! Where a film is to be played: in a window of its own, at the lower right of the main monitor,
//! which has to be so, and with room to make it larger, which need not be:
//!
//! ```
//! # use tinker_pdf::media::{Asked, FloatingWindow, Monitor, Offscreen, PlayWindow, RenditionKind};
//! # use tinker_pdf::media::{Resizing, ScreenParameters, WindowAnchor, WindowPosition};
//! # use tinker_pdf::{Document, ObjRef, Object};
//! # let file: &[u8] = b"%PDF-1.7
//! # 1 0 obj
//! # << /Type /Catalog /Pages 2 0 R >>
//! # endobj
//! # 2 0 obj
//! # << /Type /Pages /Kids [3 0 R] /Count 1 >>
//! # endobj
//! # 3 0 obj
//! # << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] >>
//! # endobj
//! # 5 0 obj
//! # << /S /MR /C << /S /MCD /CT (video/mp4) /D 6 0 R >> /SP <<
//! # /MH << /W 0 /M 2 /F << /D [320 240] /RT 3 /P 8 /O 1 >> >> /BE << /F << /R 1 >> >>
//! # >> >>
//! # endobj
//! # 6 0 obj
//! # << /Type /Filespec /F (film.mp4) /EF << /F 7 0 R >> >>
//! # endobj
//! # 7 0 obj
//! # << /Type /EmbeddedFile /Length 5 >>
//! # stream
//! # movie
//! # endstream
//! # endobj
//! # trailer
//! # << /Size 8 /Root 1 0 R >>
//! # %%EOF";
//! # let document = Document::open(file)?;
//! # let rendition = document.rendition(&Object::Ref(ObjRef::new(5, 0))).ok_or("no rendition")?;
//! # let RenditionKind::Media(medium) = rendition.kind else { return Err("a choice".into()) };
//! let ScreenParameters { window, monitor, floating, .. } = &medium.screen;
//! assert_eq!(*window, Asked { value: PlayWindow::Floating, must: true });
//! let floating: &FloatingWindow = floating.as_ref().ok_or("in no window of its own")?;
//! let size = floating.size.ok_or("of no size")?.value;
//! let corner = match (floating.against.value, floating.position.value) {
//!     (WindowAnchor::Monitor, WindowPosition::LowerRight) => [1920 - size[0], 1080 - size[1]],
//!     _ => [0, 0],
//! };
//! assert_eq!((monitor.value, corner), (Monitor::Primary, [1600, 840]));
//! assert_eq!(floating.offscreen.value, Offscreen::Moved);
//! assert_eq!(floating.resizing, Asked { value: Resizing::KeepingShape, must: false });
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! How it is to be played, and by whom:
//!
//! ```
//! # use tinker_pdf::media::{Fit, PlayDuration, PlayParameters, Players, RenditionKind, Software};
//! # use tinker_pdf::media::SoftwareIdentifier;
//! # use tinker_pdf::{Document, ObjRef, Object};
//! # let file: &[u8] = b"%PDF-1.7
//! # 1 0 obj
//! # << /Type /Catalog /Pages 2 0 R >>
//! # endobj
//! # 2 0 obj
//! # << /Type /Pages /Kids [3 0 R] /Count 1 >>
//! # endobj
//! # 3 0 obj
//! # << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] >>
//! # endobj
//! # 5 0 obj
//! # << /S /MR /C << /S /MCD /CT (video/mp4) /D 6 0 R >> /P <<
//! # /PL << /MU [<< /PID << /U (vnd.adobe.swname:EXMP_Player) /L [6] >> >>] >>
//! # /MH << /F 1 /D << /S /T /T << /S /S /V 30 >> >> >> /BE << /RC 2 >>
//! # >> >>
//! # endobj
//! # 6 0 obj
//! # << /Type /Filespec /F (film.mp4) /EF << /F 7 0 R >> >>
//! # endobj
//! # 7 0 obj
//! # << /Type /EmbeddedFile /Length 5 >>
//! # stream
//! # movie
//! # endstream
//! # endobj
//! # trailer
//! # << /Size 8 /Root 1 0 R >>
//! # %%EOF";
//! # let document = Document::open(file)?;
//! # let rendition = document.rendition(&Object::Ref(ObjRef::new(5, 0))).ok_or("no rendition")?;
//! # let RenditionKind::Media(medium) = rendition.kind else { return Err("a choice".into()) };
//! let play: &PlayParameters = &medium.play;
//! assert_eq!((play.fit.value, play.duration.value), (Fit::Slice, PlayDuration::Seconds(30.0)));
//! assert_eq!(play.repeat.value, Some(2.0));
//! // Whether the player that is at hand will do, from its version 6 on.
//! let ours = Software { name: "EXMP_Player", version: &[7, 1], system: "linux" };
//! assert!(medium.admits(&ours, Some(true)));
//! let Players { required, .. } = &play.players;
//! let asked: &SoftwareIdentifier = &required[0];
//! assert_eq!(asked.name().as_deref(), Some("EXMP_Player"));
//! assert!(!asked.matches(&Software { version: &[5], ..ours }));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! A part of a film, and whether it may be written to a disk on its way to the player:
//!
//! ```
//! # use tinker_pdf::media::{Asked, ClipSection, MediaOffset, RenditionKind, TemporaryFiles};
//! # use tinker_pdf::{Document, ObjRef, Object};
//! # let file: &[u8] = b"%PDF-1.7
//! # 1 0 obj
//! # << /Type /Catalog /Pages 2 0 R >>
//! # endobj
//! # 2 0 obj
//! # << /Type /Pages /Kids [3 0 R] /Count 1 >>
//! # endobj
//! # 3 0 obj
//! # << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] >>
//! # endobj
//! # 5 0 obj
//! # << /S /MR /C << /S /MCS /MH << /B << /S /T /T << /S /S /V 12 >> >>
//! # /E << /S /T /T << /S /S /V 42.5 >> >> >>
//! # /D << /S /MCD /CT (video/mp4) /D 6 0 R /P << /TF (TEMPACCESS) >> >> >> >>
//! # endobj
//! # 6 0 obj
//! # << /Type /Filespec /F (film.mp4) /EF << /F 7 0 R >> >>
//! # endobj
//! # 7 0 obj
//! # << /Type /EmbeddedFile /Length 5 >>
//! # stream
//! # movie
//! # endstream
//! # endobj
//! # trailer
//! # << /Size 8 /Root 1 0 R >>
//! # %%EOF";
//! # let document = Document::open(file)?;
//! # let rendition = document.rendition(&Object::Ref(ObjRef::new(5, 0))).ok_or("no rendition")?;
//! # let RenditionKind::Media(medium) = rendition.kind else { return Err("a choice".into()) };
//! let clip = medium.clip.ok_or("no clip")?;
//! let ClipSection { begin, end, .. } = &clip.sections[0];
//! let seconds = |at: &Option<Asked<MediaOffset>>| match at {
//!     Some(Asked { value: MediaOffset::Seconds(at), .. }) => Some(*at),
//!     _ => None,
//! };
//! assert_eq!((seconds(begin), seconds(end)), (Some(12.0), Some(42.5)));
//! let files: TemporaryFiles = clip.data.ok_or("no data")?.temporary_files;
//! assert!(files.allowed(document.permissions()));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! What of rich media is played when their annotation is, and out of which of their files:
//!
//! ```
//! # use tinker_pdf::media::{
//! #     Chosen, InstanceState, RichMedia, RichMediaActivation, RichMediaAsset,
//! # };
//! # use tinker_pdf::media::{
//! #     RichMediaConfiguration, RichMediaInstance, RichMediaKind, RichMediaView,
//! # };
//! # use tinker_pdf::media::TextOrStream;
//! # use tinker_pdf::{Document, ObjRef};
//! # let file: &[u8] = b"%PDF-1.7
//! # 1 0 obj
//! # << /Type /Catalog /Pages 2 0 R >>
//! # endobj
//! # 2 0 obj
//! # << /Type /Pages /Kids [3 0 R] /Count 1 >>
//! # endobj
//! # 3 0 obj
//! # << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Annots [4 0 R] >>
//! # endobj
//! # 4 0 obj
//! # << /Type /Annot /Subtype /RichMedia /Rect [20 20 180 140] /RichMediaContent 5 0 R
//! # /RichMediaSettings << /Activation << /Condition /PV /Configuration 8 0 R /View 9 0 R >> >> >>
//! # endobj
//! # 5 0 obj
//! # << /Type /RichMediaContent /Assets << /Names [(harbour.mp4) 6 0 R] >>
//! # /Configurations [<< /Subtype /3D /Instances [10 0 R] >> 8 0 R] /Views [9 0 R] >>
//! # endobj
//! # 6 0 obj
//! # << /Type /Filespec /F (harbour.mp4) /EF << /F 7 0 R >> >>
//! # endobj
//! # 7 0 obj
//! # << /Type /EmbeddedFile /Length 5 >>
//! # stream
//! # movie
//! # endstream
//! # endobj
//! # 8 0 obj
//! # << /Subtype /Video /Name (Film) /Instances [<< /Subtype /Video /Asset 6 0 R >>] >>
//! # endobj
//! # 9 0 obj
//! # << /Type /3DView /XN (Stern) /Params [<< /Instance 10 0 R /Data (lamp=on) >>] >>
//! # endobj
//! # 10 0 obj
//! # << /Subtype /3D /Asset 6 0 R >>
//! # endobj
//! # trailer
//! # << /Size 11 /Root 1 0 R >>
//! # %%EOF";
//! # let document = Document::open(file)?;
//! # let annotation = ObjRef::new(4, 0);
//! let rich: RichMedia = document.rich_media(annotation).ok_or("no rich media")?;
//! let film: &RichMediaConfiguration = rich.configuration().ok_or("nothing is")?;
//! let instance: &RichMediaInstance = &film.instances[0];
//! assert_eq!(instance.kind, Some(RichMediaKind::Video));
//! let is_it = |asset: &&RichMediaAsset| Some(&asset.file) == instance.asset.as_ref();
//! let asset = rich.assets.iter().find(is_it).ok_or("none of them")?;
//! assert_eq!(asset.name, "harbour.mp4");
//!
//! // It is the second of two, and how the first would stand in the view that is begun with.
//! let RichMediaActivation { configuration, .. } = &rich.activation;
//! assert!(matches!(configuration, Some(Chosen::Listed(1))));
//! let view: &RichMediaView = rich.view().ok_or("no view")?;
//! let InstanceState { data, .. } = &view.states[0];
//! assert_eq!(*data, Some(TextOrStream::Text("lamp=on".to_string())));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! What the player of a film is given that is one of the files itself, as documents before PDF 2.0
//! have it:
//!
//! ```
//! # use tinker_pdf::media::{CuePoint, RichMediaBinding, RichMediaParameters, TextOrStream};
//! # use tinker_pdf::{Document, ObjRef};
//! # let file: &[u8] = b"%PDF-1.7
//! # 1 0 obj
//! # << /Type /Catalog /Pages 2 0 R >>
//! # endobj
//! # 2 0 obj
//! # << /Type /Pages /Kids [3 0 R] /Count 1 >>
//! # endobj
//! # 3 0 obj
//! # << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Annots [4 0 R] >>
//! # endobj
//! # 4 0 obj
//! # << /Type /Annot /Subtype /RichMedia /Rect [20 20 180 140]
//! # /RichMediaContent << /Configurations [
//! # << /Subtype /Flash /Instances [<< /Subtype /Flash /Asset 6 0 R /Params <<
//! # /FlashVars (source=harbour.mp4) /Binding /Foreground
//! # /CuePoints [
//! # << /Subtype /Navigation /Name (Ships) /Time 1200 >> << /Subtype /Event /Time 1500 >>
//! # ]
//! # >> >>] >>] >> >>
//! # endobj
//! # 6 0 obj
//! # << /Type /Filespec /F (player.swf) /EF << /F 7 0 R >> >>
//! # endobj
//! # 7 0 obj
//! # << /Type /EmbeddedFile /Length 5 >>
//! # stream
//! # movie
//! # endstream
//! # endobj
//! # trailer
//! # << /Size 8 /Root 1 0 R >>
//! # %%EOF";
//! # let document = Document::open(file)?;
//! # let rich = document.rich_media(ObjRef::new(4, 0)).ok_or("no rich media")?;
//! let player = &rich.configuration().ok_or("nothing is played")?.instances[0];
//! let given: &RichMediaParameters = player.parameters.as_ref().ok_or("it is given nothing")?;
//! assert_eq!(given.variables, Some(TextOrStream::Text("source=harbour.mp4".to_string())));
//! assert_eq!(given.binding, RichMediaBinding::Foreground);
//! let is_chapter = |cue: &&CuePoint| cue.navigation == Some(true);
//! let chapters = given.cue_points.iter().filter(is_chapter).map(|cue| cue.name.as_deref());
//! assert_eq!(chapters.collect::<Vec<_>>(), [Some("Ships")]);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! A movie of the older kind, and how large it is on the page as it stands:
//!
//! ```
//! # use tinker_pdf::media::{MediaContent, Movie, MovieAnnotation, MoviePoster};
//! # use tinker_pdf::Document;
//! # let file: &[u8] = b"%PDF-1.7
//! # 1 0 obj
//! # << /Type /Catalog /Pages 2 0 R >>
//! # endobj
//! # 2 0 obj
//! # << /Type /Pages /Kids [3 0 R] /Count 1 >>
//! # endobj
//! # 3 0 obj
//! # << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Annots [4 0 R] >>
//! # endobj
//! # 4 0 obj
//! # << /Type /Annot /Subtype /Movie /Rect [20 20 180 140] /T (Harbour)
//! # /Movie << /F (harbour.mov) /Aspect [320 240] /Rotate 90 /Poster true >> >>
//! # endobj
//! # trailer
//! # << /Size 5 /Root 1 0 R >>
//! # %%EOF";
//! # let document = Document::open(file)?;
//! let media = document.page(0).ok_or("no page")?.media();
//! let MediaContent::Movie(annotation) = &media[0].content else { return Err("no movie".into()) };
//! let MovieAnnotation { title, movie, .. } = &**annotation;
//! let movie: &Movie = movie.as_ref().ok_or("no movie")?;
//! assert_eq!((title.as_deref(), movie.size), (Some("Harbour"), Some((320.0, 240.0))));
//! assert_eq!(movie.rotation, 90, "so that it is 240 wide and 320 high");
//! assert_eq!(movie.poster, MoviePoster::Movie, "a picture that its file has");
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # What is asked for and what has to be
//!
//! Most of how a medium is to be played is said in one of two dictionaries: what is in
//! `/MH` has to be honoured, or the object it is said of is of no use, and what is in
//! `/BE` as well as can be (13.2.2). An [`Asked`] is a value with which of the two it is.
//! Where both have an entry `/MH`'s holds, and where neither has it, its table's default.
//! What `/BE` has and no table does is passed over; in an `/MH` it keeps the rendition
//! from being played, and [`Rendition::non_viable`] says so. What is read is read whether
//! it is viable or not.
//!
//! # What it costs
//!
//! A listing, and a rendition by itself, copies at most
//! [`MAX_ANNOTATION_BYTES`](crate::MAX_ANNOTATION_BYTES) out of the document, as a listing
//! of a page's annotations does: any number of annotations may name one rendition, and
//! any number of renditions one clip. A dictionary costs what it is read into and the
//! size of its entries, a string its bytes before decoding, and an entry of a list
//! something whatever it is. What cannot be paid for is left out, as is what is in more
//! than `limits::MAX_RESOLVE_DEPTH` renditions or clips, and `incomplete` says so; and a
//! listing ends with the first of which nothing can be paid for. What the actions of a
//! listing come to is bounded apart, by `limits::MAX_ACTION_BYTES`. A rendition that is in
//! itself, and a clip that is a section of itself, is left out where it comes round.
//!
//! Feature documentation: `docs/features/editing.md`.

mod movie;
mod reader;
mod rendition;
mod rich;
mod sound;

use tinker_pdf_cos::{limits, trees, Action, ObjRef, Object};

use self::reader::Reader;
pub(crate) use self::reader::EVENTS;
use crate::copies::{followed, value};
use crate::form_actions::NamedFile;
use crate::{Document, Page};

pub use movie::{Movie, MovieAnnotation, MoviePoster};
pub use rendition::{
    ClipData, ClipSection, Criteria, Fit, FloatingWindow, MediaClip, MediaOffset, MediaRendition,
    MediaSource, MinimumDepth, MinimumSize, Monitor, NonViable, Offscreen, PlayDuration,
    PlayParameters, PlayWindow, Players, Rendition, RenditionKind, Resizing, ScreenParameters,
    Software, SoftwareIdentifier, TemporaryFiles, WindowAnchor, WindowPosition,
};
pub use rich::{
    Chosen, CuePoint, InstanceState, RichMedia, RichMediaActivation, RichMediaAsset,
    RichMediaBinding, RichMediaConfiguration, RichMediaInstance, RichMediaKind,
    RichMediaParameters, RichMediaView, TextOrStream,
};
pub use sound::{Samples, Sound, SoundEncoding, SoundError};

/// An annotation that media play on, or that has any played, and what it has for its host to
/// play.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct MediaAnnotation {
    /// Its place in `/Annots`, counted from zero as [`Page::annotations_from`] does, or
    /// `None` where it is read by itself ([`Document::media`]).
    pub place: Option<usize>,
    /// The annotation, or `None` for one written into `/Annots` itself.
    pub annotation: Option<ObjRef>,
    /// `/Rect` as `(x0, y0, x1, y1)`: where on the page a medium plays that is given no
    /// window of its own.
    pub rect: (f64, f64, f64, f64),
    /// What it has.
    pub content: MediaContent,
    /// Whether something it states was left unread, for what a listing may copy or for
    /// how deep it lies.
    pub incomplete: bool,
}

/// What an annotation has for its host to play, by the kind of the annotation.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum MediaContent {
    /// `/Screen` (12.5.6.18): what its actions play.
    Screen(Screen),
    /// `/Sound` (12.5.6.16): the sound that its `/Sound` is, which activating it plays, or
    /// `None` where that names none.
    Sound(Option<Sound>),
    /// `/Movie` (12.5.6.17).
    Movie(Box<MovieAnnotation>),
    /// `/RichMedia` (ISO 32000-2 13.7.2), whose tables Adobe's supplement to PDF 1.7 of
    /// extension level 3 had before.
    RichMedia(Box<RichMedia>),
    /// Any other annotation, a button or a link for one, that has something played: all that
    /// is set off at it, as [`Screen::actions`] has that.
    Trigger(Vec<EventActions>),
}

/// A screen annotation (12.5.6.18 Table 187): a part of a page that media play on.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Screen {
    /// `/T`: its title.
    pub title: Option<String>,
    /// What it sets off, and when: what its `/A` says and then what its `/AA` does, in
    /// the order of Table 194.
    pub actions: Vec<EventActions>,
}

/// The actions that something that happens at an annotation sets off.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct EventActions {
    /// What happens.
    pub event: AnnotationEvent,
    /// The actions, in the order in which they are performed
    /// ([`Document::actions_of`]).
    pub actions: Vec<Action>,
}

/// What happens at an annotation (12.6.3 Table 194).
///
/// ```
/// # use tinker_pdf::media::{AnnotationEvent, MediaContent};
/// # use tinker_pdf::Document;
/// # let file: &[u8] = b"%PDF-1.7
/// # 1 0 obj
/// # << /Type /Catalog /Pages 2 0 R >>
/// # endobj
/// # 2 0 obj
/// # << /Type /Pages /Kids [3 0 R] /Count 1 >>
/// # endobj
/// # 3 0 obj
/// # << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Annots [4 0 R] >>
/// # endobj
/// # 4 0 obj
/// # << /Type /Annot /Subtype /Screen /Rect [20 20 80 40] /A 5 0 R /AA << /E 5 0 R /PC 5 0 R >> >>
/// # endobj
/// # 5 0 obj
/// # << /S /Rendition /OP 0 /R << /S /MR /C << /S /MCD /D (tune.wav) >> >> >>
/// # endobj
/// # trailer
/// # << /Size 6 /Root 1 0 R >>
/// # %%EOF";
/// # let document = Document::open(file)?;
/// // What a program for a screen that is touched leaves out: there is no cursor on it.
/// let media = document.page(0).ok_or("no page")?.media();
/// let MediaContent::Screen(screen) = &media[0].content else { return Err("no screen".into()) };
/// let of_a_cursor = [AnnotationEvent::CursorEntered, AnnotationEvent::CursorLeft];
/// let events = screen.actions.iter().map(|one| one.event);
/// let left: Vec<_> = events.filter(|event| !of_a_cursor.contains(event)).collect();
/// assert_eq!(left, [AnnotationEvent::Activated, AnnotationEvent::PageClosed]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum AnnotationEvent {
    /// `/A`: it is activated, as by a click. An annotation that has this has no
    /// [`AnnotationEvent::ButtonReleased`], which it stands before.
    Activated,
    /// `/E`: the cursor comes into it.
    CursorEntered,
    /// `/X`: the cursor leaves it.
    CursorLeft,
    /// `/D`: the button of the mouse is pressed in it.
    ButtonPressed,
    /// `/U`: the button of the mouse is let go in it.
    ButtonReleased,
    /// `/Fo`: it gains the input focus, which a widget alone does.
    FocusGained,
    /// `/Bl`: it loses that.
    FocusLost,
    /// `/PO`: its page is opened.
    PageOpened,
    /// `/PC`: its page is closed.
    PageClosed,
    /// `/PV`: its page comes to be seen.
    PageSeen,
    /// `/PI`: its page is seen no longer.
    PageHidden,
}

/// Something a document asks of whatever plays a medium (13.2.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Asked<T> {
    /// What is asked for.
    pub value: T,
    /// Whether it has to be honoured (`/MH`), and what it is said of is not played where it
    /// cannot be; otherwise it is honoured as well as can be, as what `/BE` has is and what
    /// is only a default.
    pub must: bool,
}

/// A rendition by the name a document has for it (7.7.4 Table 31's `/Renditions`).
///
/// ```
/// # use tinker_pdf::media::{NamedRendition, RenditionKind};
/// # use tinker_pdf::Document;
/// # let file: &[u8] = b"%PDF-1.7
/// # 1 0 obj
/// # << /Type /Catalog /Pages 2 0 R /Names << /Renditions
/// # << /Names [(Harbour) 5 0 R (Tune) << /S /SR /R [5 0 R] >>] >> >> >>
/// # endobj
/// # 2 0 obj
/// # << /Type /Pages /Kids [3 0 R] /Count 1 >>
/// # endobj
/// # 3 0 obj
/// # << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] >>
/// # endobj
/// # 5 0 obj
/// # << /S /MR /N (Harbour) /C << /S /MCD /CT (video/mp4) /D 6 0 R >> >>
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
/// // The names of those that leave a choice to the host.
/// let is_choice = |one: &NamedRendition| matches!(one.rendition.kind, RenditionKind::Selector(_));
/// let choices = document.renditions().into_iter().filter(is_choice);
/// assert_eq!(choices.map(|one| one.name).collect::<Vec<_>>(), ["Tune"]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct NamedRendition {
    /// The name, which is the rendition's own `/N` too in a document that is as it
    /// should be.
    pub name: String,
    /// The rendition.
    pub rendition: Rendition,
}

/// A file that a medium is (7.11.3).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct MediaFile {
    /// The file specification, where it is an object of its own.
    pub specification: Option<ObjRef>,
    /// `/UF`, or `/F` where there is none: what to call the file when it is saved.
    pub filename: Option<String>,
    /// `/Desc`.
    pub description: Option<String>,
    /// The stream the file is embedded in (`/EF`): [`Document::embedded_file_data`] has its
    /// bytes, as they were embedded.
    pub stream: Option<ObjRef>,
    /// What the file is outside the document, for its host to find or to leave: a path, or
    /// a URL that it is played from. Neither is checked beyond its grammar, and both are the
    /// document's own words.
    pub outside: Option<NamedFile>,
}

/// A text in several languages (14.9.2.4).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct LanguageTexts {
    /// Each text after the language it is in, which is empty for the text of any other, in
    /// the order of the file.
    pub texts: Vec<(String, String)>,
}

impl LanguageTexts {
    /// The text for someone who reads `language`, an identifier as `fr` or `en-US` is: the
    /// one in that language, else the first in a language that is a part of it, as `en-US`
    /// is of `en`, else the one for any other. Capitals and small letters are one.
    ///
    /// ```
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
    /// # << /S /MR /C << /S /MCD /D (a.mp4)
    /// #    /Alt [(en-US) (My vacation) (fr) (mes vacances) () (default text)] >> >>
    /// # endobj
    /// # trailer
    /// # << /Size 6 /Root 1 0 R >>
    /// # %%EOF";
    /// # use tinker_pdf::{media::RenditionKind, Document, ObjRef, Object};
    /// # let document = Document::open(file)?;
    /// # let rendition = document.rendition(&Object::Ref(ObjRef::new(5, 0))).unwrap();
    /// # let RenditionKind::Media(medium) = rendition.kind else { panic!() };
    /// # let alternate = medium.clip.unwrap().data.unwrap().alternate;
    /// // The array `[(en-US) (My vacation) (fr) (mes vacances) () (default text)]`:
    /// assert_eq!(alternate.text("fr"), Some("mes vacances"));
    /// assert_eq!(alternate.text("EN"), Some("My vacation"));
    /// assert_eq!(alternate.text("en-GB"), Some("default text"));
    /// # Ok::<(), tinker_pdf::OpenError>(())
    /// ```
    #[must_use]
    pub fn text(&self, language: &str) -> Option<&str> {
        let is_part = |held: &str| {
            let rest = held
                .get(language.len()..)
                .filter(|rest| rest.starts_with('-'));
            rest.is_some()
                && held
                    .get(..language.len())
                    .is_some_and(|of| of.eq_ignore_ascii_case(language))
        };
        let of = |wanted: &dyn Fn(&str) -> bool| {
            let found = self.texts.iter().find(|(held, _)| wanted(held));
            found.map(|(_, text)| text.as_str())
        };
        of(&|held| !held.is_empty() && held.eq_ignore_ascii_case(language))
            .or_else(|| of(&is_part).filter(|_| !language.is_empty()))
            .or_else(|| of(&str::is_empty))
    }
}

impl Page {
    /// What each annotation of the page that media play on has, and each that has any played,
    /// in the order of `/Annots`.
    ///
    /// Where they have more than a listing may copy, the first of which nothing can be paid
    /// for is the last there is: nothing is said of what it has, and it is `incomplete`.
    ///
    /// Whether a page has anything to be played, and what sets it off:
    ///
    /// ```
    /// # use tinker_pdf::media::{AnnotationEvent, MediaContent};
    /// # use tinker_pdf::Document;
    /// # let file: &[u8] = b"%PDF-1.7
    /// # 1 0 obj
    /// # << /Type /Catalog /Pages 2 0 R >>
    /// # endobj
    /// # 2 0 obj
    /// # << /Type /Pages /Kids [3 0 R] /Count 1 >>
    /// # endobj
    /// # 3 0 obj
    /// # << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Annots [4 0 R] >>
    /// # endobj
    /// # 4 0 obj
    /// # << /Type /Annot /Subtype /Link /Rect [20 20 80 40]
    /// # /AA << /PO << /S /Rendition /OP 0 /R << /S /MR /C << /S /MCD /D (tune.wav) >> >> >> >> >>
    /// # endobj
    /// # trailer
    /// # << /Size 5 /Root 1 0 R >>
    /// # %%EOF";
    /// # let document = Document::open(file)?;
    /// let media = document.page(0).ok_or("no page")?.media();
    /// let MediaContent::Trigger(events) = &media[0].content else {
    ///     return Err("of its own".into());
    /// };
    /// let begins_by_itself = events.iter().any(|one| one.event == AnnotationEvent::PageOpened);
    /// assert!(begins_by_itself, "as soon as the page is opened");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn media(&self) -> Vec<MediaAnnotation> {
        let doc = &*self.doc;
        let Ok(object) = doc.get(self.inner.reference) else {
            return Vec::new();
        };
        let mut held = None;
        let annotations = object
            .as_dict()
            .and_then(|page| value(doc, page, b"Annots", &mut held))
            .and_then(Object::as_array);
        let annotations = annotations.into_iter().flatten();
        let mut reader = Reader::new(doc);
        let mut media = Vec::new();
        for (place, entry) in annotations.take(limits::MAX_ARRAY_LEN).enumerate() {
            let mut held = None;
            let dict = followed(doc, entry, &mut held).as_dict();
            let read = dict.and_then(|dict| reader.annotation(entry.as_objref(), dict));
            media.extend(read.map(|annotation| MediaAnnotation {
                place: Some(place),
                ..annotation
            }));
            if reader.is_spent {
                break;
            }
        }
        media
    }
}

impl Document {
    /// What an annotation has for its host to play, or `None` where the reference names no
    /// annotation that media play on or that has any played.
    ///
    /// ```
    /// # use tinker_pdf::media::MediaContent;
    /// # use tinker_pdf::{Document, ObjRef};
    /// # let file: &[u8] = b"%PDF-1.7
    /// # 1 0 obj
    /// # << /Type /Catalog /Pages 2 0 R >>
    /// # endobj
    /// # 2 0 obj
    /// # << /Type /Pages /Kids [3 0 R] /Count 1 >>
    /// # endobj
    /// # 3 0 obj
    /// # << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Annots [4 0 R] >>
    /// # endobj
    /// # 4 0 obj
    /// # << /Type /Annot /Subtype /Movie /Rect [20 20 180 140] /T (Harbour)
    /// # /Movie << /F (harbour.mov) /Aspect [320 240] /Rotate 90 /Poster true >> >>
    /// # endobj
    /// # trailer
    /// # << /Size 5 /Root 1 0 R >>
    /// # %%EOF";
    /// # let document = Document::open(file)?;
    /// // The annotation that an action names, which may be on any page.
    /// let named = ObjRef::new(4, 0);
    /// let shown = document.media(named).ok_or("nothing is played on it")?;
    /// assert!(matches!(shown.content, MediaContent::Movie(_)));
    /// assert_eq!((shown.annotation, shown.place), (Some(named), None));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn media(&self, annotation: ObjRef) -> Option<MediaAnnotation> {
        let doc = &*self.inner;
        let object = doc.get(annotation).ok()?;
        Reader::new(doc).annotation(Some(annotation), object.as_dict()?)
    }

    /// What the rich media annotation that `annotation` is has, of all that
    /// [`Document::media`] says of it, or `None` where the reference names none.
    ///
    /// ```
    /// # use tinker_pdf::{Document, ObjRef};
    /// # let file: &[u8] = b"%PDF-1.7
    /// # 1 0 obj
    /// # << /Type /Catalog /Pages 2 0 R >>
    /// # endobj
    /// # 2 0 obj
    /// # << /Type /Pages /Kids [3 0 R] /Count 1 >>
    /// # endobj
    /// # 3 0 obj
    /// # << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Annots [4 0 R] >>
    /// # endobj
    /// # 4 0 obj
    /// # << /Type /Annot /Subtype /RichMedia /Rect [20 20 180 140] /RichMediaContent 5 0 R
    /// # /RichMediaSettings << /Activation
    /// # << /Condition /PV /Configuration 8 0 R /View 9 0 R >> >> >>
    /// # endobj
    /// # 5 0 obj
    /// # << /Type /RichMediaContent /Assets << /Names [(harbour.mp4) 6 0 R] >>
    /// # /Configurations [<< /Subtype /3D /Instances [10 0 R] >> 8 0 R] /Views [9 0 R] >>
    /// # endobj
    /// # 6 0 obj
    /// # << /Type /Filespec /F (harbour.mp4) /EF << /F 7 0 R >> >>
    /// # endobj
    /// # 7 0 obj
    /// # << /Type /EmbeddedFile /Length 5 >>
    /// # stream
    /// # movie
    /// # endstream
    /// # endobj
    /// # 8 0 obj
    /// # << /Subtype /Video /Name (Film) /Instances [<< /Subtype /Video /Asset 6 0 R >>] >>
    /// # endobj
    /// # 9 0 obj
    /// # << /Type /3DView /XN (Stern) /Params [<< /Instance 10 0 R /Data (lamp=on) >>] >>
    /// # endobj
    /// # 10 0 obj
    /// # << /Subtype /3D /Asset 6 0 R >>
    /// # endobj
    /// # trailer
    /// # << /Size 11 /Root 1 0 R >>
    /// # %%EOF";
    /// # let document = Document::open(file)?;
    /// let rich = document.rich_media(ObjRef::new(4, 0)).ok_or("no rich media")?;
    /// let names = rich.configurations.iter().map(|one| one.name.as_deref());
    /// assert_eq!(names.collect::<Vec<_>>(), [None, Some("Film")]);
    /// assert!(document.rich_media(ObjRef::new(3, 0)).is_none(), "a page is none");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn rich_media(&self, annotation: ObjRef) -> Option<RichMedia> {
        match self.media(annotation)?.content {
            MediaContent::RichMedia(rich) => Some(*rich),
            _ => None,
        }
    }

    /// The rendition that `rendition` is, the dictionary itself or a reference to it, as a
    /// [`RenditionAction`](crate::form_actions::RenditionAction) names one; `None` where it
    /// is neither.
    ///
    /// ```
    /// # use tinker_pdf::media::RenditionKind;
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
    /// # << /S /MR /N (Harbour) /C << /S /MCD /CT (video/mp4) /D 6 0 R >> >>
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
    /// let named = Object::Ref(ObjRef::new(5, 0));
    /// let rendition = document.rendition(&named).ok_or("no rendition")?;
    /// assert_eq!(rendition.name.as_deref(), Some("Harbour"));
    /// assert!(matches!(rendition.kind, RenditionKind::Media(_)));
    /// assert_eq!(rendition.non_viable, None, "it is the host's to say whether it plays");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn rendition(&self, rendition: &Object) -> Option<Rendition> {
        Reader::new(&self.inner).rendition(rendition)
    }

    /// The renditions that the document has by name, for its scripts to find, in the order
    /// of their names (7.7.4 Table 31, 13.2.3.1). They end as those of [`Page::media`] do
    /// where there is more than a listing may copy.
    ///
    /// ```
    /// # use tinker_pdf::media::NamedRendition;
    /// # use tinker_pdf::Document;
    /// # let file: &[u8] = b"%PDF-1.7
    /// # 1 0 obj
    /// # << /Type /Catalog /Pages 2 0 R /Names << /Renditions << /Names [(Harbour) 5 0 R] >> >> >>
    /// # endobj
    /// # 2 0 obj
    /// # << /Type /Pages /Kids [3 0 R] /Count 1 >>
    /// # endobj
    /// # 3 0 obj
    /// # << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] >>
    /// # endobj
    /// # 5 0 obj
    /// # << /S /MR /N (Harbour) /C << /S /MCD /CT (video/mp4) /D 6 0 R >> >>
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
    /// // What a script of the document finds by its name.
    /// let find = |name: &str| document.renditions().into_iter().find(|one| one.name == name);
    /// let NamedRendition { rendition, .. } = find("Harbour").ok_or("it has none of that name")?;
    /// assert_eq!(rendition.name.as_deref(), Some("Harbour"));
    /// assert!(find("Lighthouse").is_none());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn renditions(&self) -> Vec<NamedRendition> {
        let doc = self.inner.as_ref();
        let Some(catalog) = doc.catalog() else {
            return Vec::new();
        };
        let mut held = None;
        let names = value(doc, &catalog, b"Names", &mut held).and_then(Object::as_dict);
        let tree = names.and_then(|names| names.get(doc.intern(b"Renditions")));
        let Some(tree) = tree else {
            return Vec::new();
        };
        let mut reader = Reader::new(doc);
        let mut renditions = Vec::new();
        for (name, entry) in trees::name_tree_of(doc, tree) {
            renditions.extend(reader.named(&name, &entry));
            if reader.is_spent {
                break;
            }
        }
        renditions
    }
}
