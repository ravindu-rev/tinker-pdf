//! `tpdf media`: what a document has to be played, listed and written out of it.
//!
//! Wrappers over the facade (ruling 11). The annotations of a page have media, which
//! [`Page::media`](tinker_pdf::Page::media) reads: a screen, a button and a link what their
//! actions play (13.2), a sound its samples (13.3), a movie its file (13.4) and rich media
//! their files (ISO 32000-2 13.7). The document has renditions by name for its scripts too.
//! Each file and each sound is on one line, by the first of these that has it.
//!
//! Nothing is played. `list` prints what the document says of each, and `extract` writes the
//! files it carries as they were embedded, and its sounds as WAVE files, which is
//! [`Sound::wave`]'s form for them.

use std::collections::BTreeSet;

use tinker_pdf::media::{
    EventActions, MediaAnnotation, MediaContent, MediaFile, MediaRendition, MediaSource, Rendition,
    RenditionKind, RichMedia, Sound,
};
use tinker_pdf::{Action, Document, FileChecksum, ObjRef, Object};

use crate::annots::{is_given, is_numbered, place};
use crate::attachments::{room_for, said_of, write_new, Names};
use crate::writing::{needs_out, only_input, open_input, plural, takes_only, write_pages};
use crate::Options;

/// The flags that say which annotations are meant.
const WHICH: [&str; 3] = ["--page", "--pages", "--number"];

/// Something to be played, by what has it.
struct Medium {
    /// How a line begins that is about it: the annotation, and what that is, or the rendition.
    by: String,
    what: What,
}

enum What {
    /// A file, and the type that is stated of it where it is played.
    File(MediaFile, Option<String>),
    Sound(Sound),
    /// A form XObject, which is played as a picture.
    Form(ObjRef),
}

impl What {
    /// The file it is written as, and how that stands to its checksum; or why there is none.
    fn bytes(&self, doc: &Document) -> Result<(Vec<u8>, FileChecksum), String> {
        match self {
            What::File(file, _) => {
                let stream = file.stream.ok_or("the document does not carry it")?;
                let read = doc.embedded_file_data(stream);
                let read = read.map_err(|e| e.to_string())?;
                Ok((read.data, read.checksum))
            }
            What::Sound(sound) => {
                let file = sound.wave(doc).map_err(|refusal| refusal.to_string())?;
                Ok((file, FileChecksum::Absent))
            }
            What::Form(_) => Err("it is a form, and no file".to_string()),
        }
    }
}

/// What of a document has been found so far.
#[derive(Default)]
struct Found {
    media: Vec<Medium>,
    /// The files, sounds and forms among them, each once.
    seen: BTreeSet<String>,
    /// The renditions gone through, any number of which may be the same one.
    renditions: BTreeSet<ObjRef>,
    /// What there may be more of than was read.
    cut: Vec<String>,
}

impl Found {
    fn add(&mut self, by: &str, what: What) {
        let key = match &what {
            What::File(file, _) => file.stream.map_or_else(|| format!("{file:?}"), object),
            What::Sound(sound) => object(sound.stream),
            What::Form(form) => object(*form),
        };
        if self.seen.insert(key) {
            let by = by.to_string();
            self.media.push(Medium { by, what });
        }
    }

    fn sound(&mut self, by: &str, sound: Sound) {
        match sound.file {
            Some(file) => self.add(by, What::File(file, None)),
            None => self.add(by, What::Sound(sound)),
        }
    }

    /// Says so where not all of what `by` has was read.
    fn read(&mut self, by: &str, incomplete: bool) {
        if incomplete {
            self.cut.push(format!("  {by}: not read whole"));
        }
    }

    /// Every medium of a rendition, and of each that it is a choice of.
    fn rendition(&mut self, by: &str, rendition: Rendition) {
        self.read(by, rendition.incomplete);
        let mut left = vec![rendition];
        while let Some(rendition) = left.pop() {
            match rendition.kind {
                RenditionKind::Media(medium) => self.medium(by, *medium),
                RenditionKind::Selector(choice) => left.extend(choice.into_iter().rev()),
                _ => {}
            }
        }
    }

    fn medium(&mut self, by: &str, medium: MediaRendition) {
        let Some(data) = medium.clip.and_then(|clip| clip.data) else {
            return;
        };
        match data.source {
            Some(MediaSource::File(file)) => self.add(by, What::File(file, data.content_type)),
            Some(MediaSource::Form(form)) => self.add(by, What::Form(form)),
            _ => {}
        }
    }

    fn actions(&mut self, doc: &Document, by: &str, events: &[EventActions]) {
        for action in events.iter().flat_map(|event| &event.actions) {
            match action {
                Action::Rendition(action) => {
                    let of = action.rendition.as_ref();
                    let reference = of.and_then(Object::as_objref);
                    if reference.is_none_or(|of| self.renditions.insert(of)) {
                        let rendition = of.and_then(|of| doc.rendition(of));
                        rendition.into_iter().for_each(|of| self.rendition(by, of));
                    }
                }
                Action::Sound {
                    sound: Some(sound), ..
                } => {
                    let sound = doc.sound(*sound);
                    sound.into_iter().for_each(|sound| self.sound(by, sound));
                }
                _ => {}
            }
        }
    }

    /// What an annotation has for its host to play, `by` its place.
    fn annotation(&mut self, doc: &Document, by: &str, annotation: MediaAnnotation) {
        self.read(by, annotation.incomplete);
        let titled = |what: &str, title: Option<&String>| {
            let title = title.map_or_else(String::new, |title| format!(" {title:?}"));
            format!("{by}, {what}{title}")
        };
        match annotation.content {
            MediaContent::Screen(screen) => {
                let by = titled("a screen", screen.title.as_ref());
                self.actions(doc, &by, &screen.actions);
            }
            MediaContent::Sound(sound) => {
                let sound = sound.into_iter();
                sound.for_each(|sound| self.sound(&titled("a sound", None), sound));
            }
            MediaContent::Movie(movie) => {
                let by = titled("a movie", movie.title.as_ref());
                let file = movie.movie.and_then(|movie| movie.file);
                file.into_iter()
                    .for_each(|file| self.add(&by, What::File(file, None)));
            }
            MediaContent::RichMedia(rich) => self.rich(&titled("rich media", None), *rich),
            MediaContent::Trigger(events) => self.actions(doc, by, &events),
            _ => {}
        }
    }

    fn rich(&mut self, by: &str, rich: RichMedia) {
        // What the media ask for a file by is its name where it says none itself.
        let assets = rich.assets.into_iter().map(|mut asset| {
            asset.file.filename.get_or_insert(asset.name);
            asset.file
        });
        let configurations = rich.configurations.into_iter();
        let instances = configurations.flat_map(|configuration| configuration.instances);
        let instances = instances.filter_map(|instance| instance.asset);
        for file in assets.chain(instances).chain(rich.activation.scripts) {
            self.add(by, What::File(file, None));
        }
    }
}

fn object(of: ObjRef) -> String {
    format!("{} {}", of.num, of.gen)
}

/// The media the flags ask for: those of the annotations of the pages `of`, and where none of
/// [`WHICH`] is given those that the document has by name too.
fn asked(options: &Options, doc: &Document, of: &[u32]) -> Result<Found, String> {
    let mut found = Found::default();
    for &index in of {
        let Some(page) = doc.page(index) else {
            continue;
        };
        for annotation in page.media() {
            let at = annotation.place.unwrap_or_default();
            if is_numbered(options, at) {
                found.annotation(doc, &place(index, at), annotation);
            }
        }
        crate::sound()?;
    }
    if !WHICH.iter().any(|flag| is_given(options, flag)) {
        for named in doc.renditions() {
            let by = format!("rendition {:?}", named.name);
            found.rendition(&by, named.rendition);
        }
    }
    Ok(found)
}

/// `tpdf media list <file.pdf>...`: a line for each medium the flags ask for.
pub(crate) fn list(options: &Options, path: &str, doc: &Document) -> Result<(), String> {
    for line in list_lines(options, path, doc)? {
        println!("{line}");
    }
    Ok(())
}

/// What `media list` prints, built rather than printed so it can be asserted on.
fn list_lines(options: &Options, path: &str, doc: &Document) -> Result<Vec<String>, String> {
    takes_only(
        options,
        "media list",
        &[&WHICH[..], &["--password"]].concat(),
    )?;
    let found = asked(options, doc, &options.pages(doc))?;
    let mut lines = vec![format!("{path}: {}", counted(found.media.len()))];
    for medium in &found.media {
        let what = match &medium.what {
            What::File(file, content_type) => {
                let mime = content_type.as_deref();
                let description = file.description.as_deref();
                said_of(
                    doc,
                    file.filename.as_deref(),
                    mime,
                    file.stream,
                    description,
                )
            }
            What::Sound(sound) => sounded(doc, sound),
            What::Form(form) => format!("a form of the document's, {} R", object(*form)),
        };
        lines.push(format!("  {}: {what}", medium.by));
    }
    lines.extend(found.cut);
    crate::sound()?;
    Ok(lines)
}

fn counted(media: usize) -> String {
    match media {
        0 => "no media".to_string(),
        media => plural(media, "medium", "media"),
    }
}

/// What a line says of a sound that is in the document.
fn sounded(doc: &Document, sound: &Sound) -> String {
    let channels = usize::try_from(sound.channels).unwrap_or(0);
    let of = match sound.samples(doc) {
        Ok(samples) => {
            let each = plural(samples.len() / channels.max(1), "sample", "samples");
            let channels = plural(channels, "channel", "channels");
            format!("{channels} of {each}")
        }
        Err(refusal) => refusal.to_string(),
    };
    let rate = sound.rate.map(|rate| format!(", {rate} a second"));
    let (encoding, bits) = (sound.encoding.to_string(), sound.bits);
    let encoding = encoding.escape_debug();
    format!("{of}{}, {encoding}, {bits} bits", rate.unwrap_or_default())
}

/// `tpdf media extract <file.pdf> --out DIR [--page N | --pages LIST [--number LIST]]`: the
/// media the flags ask for, each written into the directory under a name of its own: a file as
/// it was embedded, and a sound that is in the document as a WAVE file.
///
/// One the document does not carry, or that is no file, is named with why. A file that is
/// already in the directory is never written over, and then nothing is written.
pub(crate) fn extract(options: &Options) -> Result<Vec<String>, String> {
    const COMMAND: &str = "media extract";
    let own = [&WHICH[..], &["--out", "--quiet", "--password"]].concat();
    takes_only(options, COMMAND, &own)?;
    let out = needs_out(options, COMMAND, "DIR")?;
    let path = only_input(options, COMMAND)?;
    let doc = open_input(path, options)?;
    let of = write_pages(options, doc.page_count(), path)?;
    let Found { media, cut, .. } = asked(options, &doc, &of)?;
    if media.is_empty() {
        let none = format!("{path}: {}", counted(0));
        return Ok([vec![none], cut].concat());
    }

    let mut names = Names::default();
    let named = media.iter().map(|medium| match &medium.what {
        What::File(file, _) => file.stream.map(|_| names.of(file.filename.as_deref())),
        What::Sound(_) => Some(names.of(Some("sound.wav"))),
        What::Form(_) => None,
    });
    let named: Vec<Option<String>> = named.collect();
    room_for(out, named.iter().flatten().map(String::as_str))?;
    let mut lines = Vec::new();
    let mut written = 0;
    for (medium, name) in media.iter().zip(&named) {
        crate::sound()?;
        let name = name.as_deref().unwrap_or_default();
        let what = match medium.what.bytes(&doc) {
            Ok((data, checksum)) => {
                written += 1;
                write_new(&format!("{out}/{name}"), &data, checksum)?
            }
            Err(why) => format!("not written, {why}"),
        };
        lines.push(format!("  {}: {what}", medium.by));
    }
    lines.insert(0, format!("{path}: {} written to {out}", counted(written)));
    lines.extend(cut);
    Ok(lines)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{file_of, stream_of};
    use crate::writing::tests::{fixture, parse, reopen, scratch, write};

    /// The bytes of a file, other ones for each `seed`.
    fn bytes(seed: u8) -> Vec<u8> {
        let bytes = (0..=255_u8).map(|byte| byte.wrapping_mul(seed) ^ seed);
        bytes.chain(*b"\r\nendstream\n\0").collect()
    }

    /// A document with a medium of each kind: on its first page a screen whose click plays one
    /// of two clips, a sound, a movie, rich media whose files are the movie's and one more, and a
    /// link that plays a sound that is in a file; on its second the first sound again; and a
    /// rendition that only its name leads to. Its files are `bytes` of 1 to 5.
    fn every_kind(dir: &str) -> String {
        let text = |body: &str| body.as_bytes().to_vec();
        let file = |name: &str, stream: u32| {
            let names = format!("/F ({name}) /UF ({name})");
            text(&format!(
                "<< /Type /Filespec {names} /EF << /F {stream} 0 R >> >>"
            ))
        };
        let embedded = |seed| {
            let entries = "/Type /EmbeddedFile /Subtype /video#2Fmp4 /Params << /Size 269 >>";
            stream_of(entries, &bytes(seed))
        };
        let bodies = [
            text(
                "<< /Type /Catalog /Pages 2 0 R /Names << /Renditions << /Names \
                 [(Again) 6 0 R (Harbour) 19 0 R] >> >> >>",
            ),
            text("<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 /MediaBox [0 0 300 300] >>"),
            text(
                "<< /Type /Page /Parent 2 0 R /Annots [5 0 R 9 0 R 11 0 R 14 0 R 16 0 R \
                 << /Type /Annot /Subtype /Text /Rect [0 0 9 9] >>] >>",
            ),
            text(
                "<< /Type /Page /Parent 2 0 R /Annots [<< /Type /Annot /Subtype /Sound \
                 /Rect [0 0 9 9] /Sound 10 0 R >>] >>",
            ),
            text(
                "<< /Type /Annot /Subtype /Screen /Rect [10 10 90 90] /T (Trailer) \
                 /A << /S /Rendition /OP 0 /AN 5 0 R /R 6 0 R >> >>",
            ),
            text(
                "<< /S /SR /R [<< /S /MR /C << /S /MCS /D << /S /MCD /CT (video/webm) \
                 /D 7 0 R >> >> >> << /S /MR /C << /S /MCD /D (http://media.example/t.mp4) >> >> \
                 << /S /MR /C << /S /MCD /D 20 0 R >> >>] >>",
            ),
            file("Trailer.webm", 8),
            embedded(1),
            text("<< /Type /Annot /Subtype /Sound /Rect [100 10 120 30] /Sound 10 0 R >>"),
            stream_of("/R 8000 /C 2 /E /muLaw", &[0xFF, 0x00, 0x80, 0x7F, 0x01]),
            text(
                "<< /Type /Annot /Subtype /Movie /Rect [130 10 200 90] /T (Tide) \
                 /Movie << /F 12 0 R >> >>",
            ),
            file("../tide.mp4", 13),
            embedded(2),
            text(
                "<< /Type /Annot /Subtype /RichMedia /Rect [10 100 90 190] /RichMediaContent \
                 << /Assets << /Names [(tide.mp4) 12 0 R (turn.js) 15 0 R] >> \
                 /Configurations [<< /Instances [<< /Asset 12 0 R >>] >>] >> >>",
            ),
            text("<< /Type /Filespec /Desc (Turns it) /EF << /F 21 0 R >> >>"),
            text(
                "<< /Type /Annot /Subtype /Link /Rect [100 100 190 190] \
                 /A << /S /Sound /Sound 17 0 R >> >>",
            ),
            stream_of("/F << /F (sound.wav) /EF << /F 18 0 R >> >>", b""),
            stream_of("/Type /EmbeddedFile", &bytes(4)),
            text("<< /S /MR /N (Harbour) /C << /S /MCD /D 22 0 R >> >>"),
            stream_of(
                "/Type /XObject /Subtype /Form /BBox [0 0 9 9]",
                b"0 0 9 9 re f",
            ),
            stream_of("/Type /EmbeddedFile", &bytes(3)),
            file("Trailer.webm", 23),
            embedded(5),
        ];
        write(dir, "media.pdf", &file_of(&bodies))
    }

    fn listed(args: &[&str]) -> Vec<String> {
        let options = parse(args);
        let path = options.files.first().expect("a file");
        list_lines(&options, path, &reopen(path, None)).expect("it lists")
    }

    /// Each medium is on a line of its own, by the first thing that has it, with what the document
    /// says of it; or those that the flags ask for.
    #[test]
    fn list_prints_what_the_document_has_to_be_played() {
        let dir = scratch("media-list");
        let path = every_kind(&dir);
        let trailer = "  annotation 1 on page 1, a screen \"Trailer\": ";
        let first = [
            format!("{trailer}\"Trailer.webm\", video/webm, 269 bytes"),
            format!("{trailer}\"http://media.example/t.mp4\", which the document does not carry"),
            format!("{trailer}a form of the document's, 20 0 R"),
        ];
        let sound = "2 channels of 2 samples, 8000 a second, muLaw, 8 bits";
        let rest = [
            format!("  annotation 2 on page 1, a sound: {sound}"),
            "  annotation 3 on page 1, a movie \"Tide\": \"../tide.mp4\", video/mp4, 269 bytes"
                .to_string(),
            "  annotation 4 on page 1, rich media: \"turn.js\": \"Turns it\"".to_string(),
            "  annotation 5 on page 1: \"sound.wav\"".to_string(),
        ];
        let named = "  rendition \"Harbour\": \"Trailer.webm\", video/mp4, 269 bytes";
        let head = |count: &str| vec![format!("{path}: {count}")];
        let all = [
            head("8 media"),
            first.to_vec(),
            rest.to_vec(),
            vec![named.to_string()],
        ];
        assert_eq!(listed(&[&path]), all.concat());
        let page = [head("7 media"), first.to_vec(), rest.to_vec()];
        assert_eq!(listed(&[&path, "--page", "1"]), page.concat());
        let one = format!("  annotation 1 on page 2, a sound: {sound}");
        assert_eq!(
            listed(&[&path, "--page", "2"]),
            [head("1 medium"), vec![one]].concat()
        );
        assert_eq!(
            listed(&[&path, "--page", "1", "--number", "2-3"]),
            [head("2 media"), rest[..2].to_vec()].concat()
        );
        assert_eq!(listed(&[&path, "--number", "6"]), head("no media"));
        let plain = fixture("simple-text.pdf");
        assert_eq!(listed(&[&plain]), [format!("{plain}: no media")]);
        let named = parse(&[&path, "--name", "Trailer"]);
        assert_eq!(
            list_lines(&named, &path, &reopen(&path, None)),
            Err("media list takes no --name".to_string())
        );
    }

    /// Every file that the document has is written byte for byte, each under a name of its own in
    /// the directory and none outside it, and a sound of the document's as a file; and one that is
    /// there is not written over.
    #[test]
    fn extract_writes_each_medium_byte_for_byte() {
        let dir = scratch("media-extract");
        let path = every_kind(&dir);
        let out = format!("{dir}/out");
        let lines = extract(&parse(&[&path, "--out", &out])).expect("it extracts");
        let wave = {
            let doc = reopen(&path, None);
            let sound = doc.sound(ObjRef::new(10, 0)).expect("a sound");
            let samples = sound.samples(&doc).expect("samples");
            assert_eq!(samples.collect::<Vec<_>>(), [0, -32124, 32124, 0]);
            sound.wave(&doc).expect("a file")
        };
        let written = [
            ("Trailer.webm", bytes(1)),
            ("sound.wav", wave),
            ("tide.mp4", bytes(2)),
            ("turn.js", bytes(3)),
            ("sound-2.wav", bytes(4)),
            ("Trailer-2.webm", bytes(5)),
        ];
        for (name, held) in &written {
            let file = std::fs::read(format!("{out}/{name}")).expect(name);
            assert_eq!(file, *held, "{name}");
        }
        let there = std::fs::read_dir(&out).expect("a directory").count();
        assert_eq!(there, written.len());
        assert_eq!(lines[0], format!("{path}: 6 media written to {out}"));
        let trailer = "  annotation 1 on page 1, a screen \"Trailer\"";
        assert_eq!(
            lines[1..4],
            [
                format!("{trailer}: wrote {out}/Trailer.webm (269 bytes)"),
                format!("{trailer}: not written, the document does not carry it"),
                format!("{trailer}: not written, it is a form, and no file"),
            ]
        );
        assert_eq!(lines.len(), 9);

        let again = extract(&parse(&[&path, "--out", &out]));
        assert!(again.is_err_and(|why| why.contains("is there already")));
        let other = extract(&parse(&[&path, "--out", &out, "--folders"]));
        assert_eq!(other, Err("media extract takes no --folders".to_string()));
        let plain = fixture("simple-text.pdf");
        let none = extract(&parse(&[&plain, "--out", &out]));
        assert_eq!(none, Ok(vec![format!("{plain}: no media")]));
    }
}
