//! Sounds (ISO 32000-1 13.3): the samples a document has of one, made into numbers and into a
//! file that a player reads.

use std::mem::size_of;

use tinker_pdf_cos::{Dict, ObjRef, Object, Resolve};

use super::reader::Reader;
use super::MediaFile;
use crate::copies::value;
use crate::external::{self, ExternalFiles, ExternalRefusal};
use crate::measure::{name_of, number};
use crate::Document;

/// A sound (13.3 Table 294): a stream of samples, or the name of a file that a sound is in.
///
/// ```
/// use tinker_pdf::media::MediaContent;
/// use tinker_pdf::Document;
///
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
/// # << /Type /Annot /Subtype /Sound /Rect [20 20 40 40] /Sound 5 0 R >>
/// # endobj
/// # 5 0 obj
/// # << /Type /Sound /R 11025 /B 8 /E /Signed /Filter /ASCIIHexDecode /Length 9 >>
/// # stream
/// # 007F0080>
/// # endstream
/// # endobj
/// # trailer
/// # << /Size 6 /Root 1 0 R >>
/// # %%EOF";
/// let document = Document::open(file)?;
/// let media = document.page(0).expect("a page").media();
/// let MediaContent::Sound(Some(sound)) = &media[0].content else {
///     unreachable!("a sound annotation");
/// };
/// assert_eq!((sound.rate, sound.channels), (Some(11025.0), 1));
/// let samples = sound.samples(&document)?;
/// assert_eq!(samples.bits(), 8);
/// assert_eq!(samples.collect::<Vec<_>>(), [0, 127, 0, -128]);
/// // Or as a file that any player reads.
/// assert_eq!(&sound.wave(&document)?[8..12], b"WAVE");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Sound {
    /// The stream that is the sound.
    pub stream: ObjRef,
    /// `/F`: the file that the sound is in, where it is in one of its own. That file says itself
    /// what it is (13.3), so that nothing below holds of it, and [`Sound::file_data`] asks a host
    /// for it.
    pub file: Option<MediaFile>,
    /// `/R`: how many samples of each channel there are to a second. The table has it stated
    /// always, and `None` is where it is not.
    pub rate: Option<f64>,
    /// `/C`: how many channels there are.
    pub channels: i64,
    /// `/B`: how many bits a sample has in the stream. One of `/muLaw` and of `/ALaw` has eight,
    /// whatever this says.
    pub bits: i64,
    /// `/E`: how a sample is written.
    pub encoding: SoundEncoding,
    /// `/CO`: what the samples are compressed by, apart from the filters of their stream. No
    /// name for that has a meaning that all readers know.
    pub compression: Option<String>,
}

impl Sound {
    /// The sound that the stream `stream` is, with what Table 294 has it be that states
    /// nothing: one channel of eight bits, as numbers from nought up.
    ///
    /// A tune that a program puts into a document, and makes a file of for its player:
    ///
    /// ```
    /// # use tinker_pdf::media::{Sound, SoundEncoding};
    /// # use tinker_pdf::{Dict, Document, DocumentBuilder, StreamData};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 200.0, |_| {});
    /// # let mut editor = Document::open(builder.finish())?.editor();
    /// let stream = editor.allocate();
    /// let data: Vec<u8> = (0..200u8).flat_map(|at| [at, 255 - at]).collect();
    /// editor.put_stream(stream, StreamData { dict: Dict::new(), data });
    /// let document = Document::open(editor.save(&Default::default()))?;
    ///
    /// // What the stream does not say of itself: two channels, eight thousand times a second.
    /// let mut tune = Sound::new(stream);
    /// (tune.rate, tune.channels) = (Some(8000.0), 2);
    /// assert_eq!((tune.bits, &tune.encoding), (8, &SoundEncoding::Raw));
    /// assert_eq!(tune.samples(&document)?.len(), 400);
    /// assert!(tune.wave(&document)?.starts_with(b"RIFF"));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn new(stream: ObjRef) -> Sound {
        Sound {
            stream,
            file: None,
            rate: None,
            channels: 1,
            bits: 8,
            encoding: SoundEncoding::default(),
            compression: None,
        }
    }
}

/// How the samples of a sound are written (Table 294's `/E`).
///
/// ```
/// # use tinker_pdf::media::SoundEncoding;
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
/// # << /Type /Annot /Subtype /Sound /Rect [20 20 40 40] /Sound 5 0 R >>
/// # endobj
/// # 5 0 obj
/// # << /Type /Sound /R 11025 /E /muLaw /Filter /ASCIIHexDecode /Length 5 >>
/// # stream
/// # FF80>
/// # endstream
/// # endobj
/// # trailer
/// # << /Size 6 /Root 1 0 R >>
/// # %%EOF";
/// # let document = Document::open(file)?;
/// let sound = document.sound(ObjRef::new(5, 0)).ok_or("no sound")?;
/// assert_eq!(sound.encoding, SoundEncoding::MuLaw);
/// // Eight bits in the file, which stand for fourteen, at the top of sixteen.
/// assert_eq!(sound.samples(&document)?.bits(), 16);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SoundEncoding {
    /// `/Raw`: from nought up, silence in the middle.
    #[default]
    Raw,
    /// `/Signed`: in two's complement, silence at nought.
    Signed,
    /// `/muLaw`: in the μ-law of ITU-T G.711.
    MuLaw,
    /// `/ALaw`: in its A-law.
    ALaw,
    /// Any other name.
    Other(String),
}

impl core::fmt::Display for SoundEncoding {
    /// The name that the table has for it.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            SoundEncoding::Raw => "Raw",
            SoundEncoding::Signed => "Signed",
            SoundEncoding::MuLaw => "muLaw",
            SoundEncoding::ALaw => "ALaw",
            SoundEncoding::Other(name) => name,
        })
    }
}

/// Why the samples of a sound, or the file of one, are not to be had.
///
/// ```
/// # use tinker_pdf::media::SoundError;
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
/// # << /Type /Annot /Subtype /Sound /Rect [20 20 40 40] /Sound 5 0 R >>
/// # endobj
/// # 5 0 obj
/// # << /Type /Sound /R 11025 /B 8 /CO /Squeezed /Filter /ASCIIHexDecode /Length 9 >>
/// # stream
/// # 007F0080>
/// # endstream
/// # endobj
/// # trailer
/// # << /Size 6 /Root 1 0 R >>
/// # %%EOF";
/// # let document = Document::open(file)?;
/// let sound = document.sound(ObjRef::new(5, 0)).ok_or("no sound")?;
/// let refused = sound.samples(&document).err();
/// assert_eq!(refused, Some(SoundError::Compressed("Squeezed".to_string())));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SoundError {
    /// It is in a file of its own ([`Sound::file`]), which says itself how its samples are
    /// written.
    ///
    /// Remedy: open the file itself, which `media::Sound::file` names.
    External,
    /// It is in the document, and no other file has it.
    ///
    /// Remedy: ask for its samples, or for a WAVE file of them.
    Internal,
    /// Its samples are compressed by something that no table has: its name.
    ///
    /// Remedy: play it with the program that made it.
    Compressed(String),
    /// Its samples are written in no way that a table has: its name.
    ///
    /// Remedy: play it with the program that made it.
    Encoding(String),
    /// No sample has so many bits as it says that its samples have: from 1 to 32 are read.
    ///
    /// Remedy: have the program that made the document write the sound again.
    Bits(i64),
    /// No sound has so many channels, or no WAVE file has.
    ///
    /// Remedy: have the program that made the document write the sound again.
    Channels(i64),
    /// It does not say how many samples there are to a second, or it says what no WAVE file does.
    ///
    /// Remedy: have the program that made the document write the sound again.
    Rate,
    /// Its stream does not decode.
    ///
    /// Remedy: get a whole copy of the file.
    Unreadable,
    /// The WAVE file would be longer than the longest stream that is decoded
    /// (`limits::MAX_DECODED_STREAM`).
    ///
    /// Remedy: take the samples a part at a time.
    /// (`tinker_pdf_cos::limits::MAX_DECODED_STREAM`).
    TooLong,
    /// The file it is in is not to be had.
    File(ExternalRefusal),
}

impl core::fmt::Display for SoundError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            SoundError::External => f.write_str("it is in a file of its own"),
            SoundError::Internal => f.write_str("it is in no other file"),
            SoundError::Compressed(by) => {
                write!(f, "it is compressed by /{by}, which nothing defines")
            }
            SoundError::Encoding(name) => {
                write!(f, "it is encoded as /{name}, which nothing defines")
            }
            SoundError::Bits(bits) => write!(f, "it says that a sample has {bits} bits"),
            SoundError::Channels(channels) => write!(f, "it says that it has {channels} channels"),
            SoundError::Rate => f.write_str(
                "how many samples it has to a second is not stated, or is no number a file can state",
            ),
            SoundError::Unreadable => f.write_str("its stream does not decode"),
            SoundError::TooLong => f.write_str("it is too long"),
            SoundError::File(refusal) => write!(f, "{refusal}"),
        }
    }
}

impl std::error::Error for SoundError {}

/// How a sample is read out of its bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Coding {
    Raw,
    Signed,
    MuLaw,
    ALaw,
}

/// The samples of a sound in their order, those of one moment after one another from the first
/// channel to the last. Each is a whole number with a sign, silence at nought, in as many bits as
/// [`Samples::bits`] says; they are decoded as they are asked for.
///
/// What is left at the end, and is not a sample of every channel, is not among them.
///
/// How loud a sound is at its loudest, sample by sample:
///
/// ```
/// # use tinker_pdf::media::Samples;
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
/// # << /Type /Annot /Subtype /Sound /Rect [20 20 40 40] /Sound 5 0 R >>
/// # endobj
/// # 5 0 obj
/// # << /Type /Sound /R 11025 /B 8 /E /Signed /Filter /ASCIIHexDecode /Length 9 >>
/// # stream
/// # 007F0080>
/// # endstream
/// # endobj
/// # trailer
/// # << /Size 6 /Root 1 0 R >>
/// # %%EOF";
/// # let document = Document::open(file)?;
/// # let sound = document.sound(ObjRef::new(5, 0)).ok_or("no sound")?;
/// let mut samples: Samples = sound.samples(&document)?;
/// let most = 1 << (samples.bits() - 1);
/// assert_eq!((samples.len(), samples.next()), (4, Some(0)));
/// let loudest = samples.map(|sample| sample.abs()).max().unwrap_or(0);
/// assert_eq!((loudest, most), (128, 128));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug)]
pub struct Samples {
    data: Vec<u8>,
    coding: Coding,
    /// How many bits a sample has in `data`, from 1 to 32.
    width: usize,
    /// The next one, and the one past the last.
    at: usize,
    end: usize,
}

impl Samples {
    /// Of how many bits a sample is: the sound's own, and 16 for one of G.711, whose decoder has
    /// 14 or 13, at the top of 16 here.
    #[must_use]
    pub fn bits(&self) -> u32 {
        match self.coding {
            Coding::Raw | Coding::Signed => self.width as u32,
            Coding::MuLaw | Coding::ALaw => 16,
        }
    }

    /// The bits of the sample `at`: the most significant first, and each sample next to the one
    /// before it whatever becomes of the bytes (13.3).
    fn stored(&self, at: usize) -> Option<u32> {
        let first = at.checked_mul(self.width)?;
        let bytes = self.data.get(first / 8..)?.iter().chain(&[0; 4]).take(5);
        // Five bytes hold 32 bits wherever in the first of them they begin.
        let window = bytes.fold(0_u64, |window, byte| window << 8 | u64::from(*byte));
        let after = 40 - first % 8 - self.width;
        let mask = (1_u64 << self.width) - 1;
        Some((window >> after & mask) as u32)
    }
}

impl Iterator for Samples {
    type Item = i32;

    fn next(&mut self) -> Option<i32> {
        if self.at >= self.end {
            return None;
        }
        let stored = self.stored(self.at)?;
        self.at += 1;
        // The sample at the top of 32 bits, so that its first is the sign.
        let top = stored << (32 - self.width);
        Some(match self.coding {
            Coding::Raw => (top ^ 1 << 31) as i32 >> (32 - self.width),
            Coding::Signed => top as i32 >> (32 - self.width),
            Coding::MuLaw => mu_law(stored as u8),
            Coding::ALaw => a_law(stored as u8),
        })
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let left = self.end - self.at;
        (left, Some(left))
    }
}

impl ExactSizeIterator for Samples {}

/// What a character signal of the μ-law is at its decoder (ITU-T G.711 Table 2), of 16 bits. The
/// signal has the number of an interval with every bit but the sign's inverted, a segment of
/// sixteen and one in that, and each segment's intervals are twice as long as the last one's.
fn mu_law(signal: u8) -> i32 {
    let interval = i32::from(!signal & 0x7F);
    let value = ((2 * (interval & 15) + 33) << (interval >> 4)) - 33;
    // Of 14 bits.
    with_sign(signal, value * 4)
}

/// What one of the A-law is (Table 1), whose even bits are inverted and whose first two segments
/// have intervals of one length.
fn a_law(signal: u8) -> i32 {
    let signal = signal ^ 0x55;
    let interval = i32::from(signal & 0x7F);
    let place = 2 * (interval & 15) + 1;
    let value = match interval >> 4 {
        0 => place,
        segment => (place + 32) << (segment - 1),
    };
    // Of 13 bits.
    with_sign(signal, value * 8)
}

/// The first bit of a signal says that its value is positive.
fn with_sign(signal: u8, value: i32) -> i32 {
    if signal & 0x80 == 0 {
        -value
    } else {
        value
    }
}

impl Sound {
    /// The samples, decoded.
    ///
    /// # Errors
    ///
    /// [`SoundError`], where the sound is in a file of its own, where nothing says what its
    /// samples are, and where its stream does not decode.
    pub fn samples(&self, document: &Document) -> Result<Samples, SoundError> {
        if self.file.is_some() {
            return Err(SoundError::External);
        }
        if let Some(by) = &self.compression {
            return Err(SoundError::Compressed(by.clone()));
        }
        let coding = match &self.encoding {
            SoundEncoding::Raw => Coding::Raw,
            SoundEncoding::Signed => Coding::Signed,
            SoundEncoding::MuLaw => Coding::MuLaw,
            SoundEncoding::ALaw => Coding::ALaw,
            SoundEncoding::Other(name) => return Err(SoundError::Encoding(name.clone())),
        };
        let width = match coding {
            Coding::MuLaw | Coding::ALaw => 8,
            Coding::Raw | Coding::Signed => usize::try_from(self.bits)
                .ok()
                .filter(|bits| (1..=32).contains(bits))
                .ok_or(SoundError::Bits(self.bits))?,
        };
        let channels = usize::try_from(self.channels)
            .ok()
            .filter(|channels| *channels > 0);
        let channels = channels.ok_or(SoundError::Channels(self.channels))?;
        let data = document.inner.stream_decoded(self.stream);
        let data = data.map_err(|_| SoundError::Unreadable)?;
        let samples = data.len().saturating_mul(8) / width;
        Ok(Samples {
            data,
            coding,
            width,
            at: 0,
            end: samples - samples % channels,
        })
    }

    /// The sound as a WAVE file of its samples: a file that says itself what it holds, for a host
    /// whose player takes one. A sample has as many whole bytes there as it needs and is at the
    /// top of them, which is as loud as it is here (*Multimedia Programming Interface and Data
    /// Specifications 1.0*, "Data Format of the Samples").
    ///
    /// # Errors
    ///
    /// Those of [`Sound::samples`]; and where a WAVE file cannot say how many channels or how many
    /// samples a second there are, or would be longer than a stream that is decoded may be.
    pub fn wave(&self, document: &Document) -> Result<Vec<u8>, SoundError> {
        let samples = self.samples(document)?;
        let rate = self.rate.map(f64::round);
        let rate = rate.filter(|rate| (1.0..=f64::from(u32::MAX)).contains(rate));
        let rate = rate.ok_or(SoundError::Rate)? as u32;
        let bits = samples.bits();
        let size = bits.div_ceil(8) as usize;
        let block = u16::try_from(self.channels).ok();
        let block = block.and_then(|channels| Some((channels, channels.checked_mul(size as u16)?)));
        let (channels, block) = block.ok_or(SoundError::Channels(self.channels))?;
        let length = samples.len().saturating_mul(size);
        if length > document.cos().limits().objects.max_decoded_stream {
            return Err(SoundError::TooLong);
        }
        // A chunk is of an even length, and says how long it is without what makes it so.
        let padding = length % 2;
        let mut out = Vec::with_capacity(44 + length + padding);
        out.extend(b"RIFF");
        out.extend((36 + length as u32 + padding as u32).to_le_bytes());
        out.extend(b"WAVEfmt ");
        out.extend(16_u32.to_le_bytes());
        // PCM.
        out.extend(1_u16.to_le_bytes());
        out.extend(channels.to_le_bytes());
        out.extend(rate.to_le_bytes());
        out.extend(rate.saturating_mul(u32::from(block)).to_le_bytes());
        out.extend(block.to_le_bytes());
        out.extend((8 * size as u16).to_le_bytes());
        out.extend(b"data");
        out.extend((length as u32).to_le_bytes());
        for sample in samples {
            let top = (sample << (32 - bits)) as u32;
            // One of a byte is from nought up, and one of more has a sign.
            let top = if size == 1 { top ^ 1 << 31 } else { top };
            out.extend(top.to_be_bytes().iter().take(size).rev());
        }
        out.resize(out.len() + padding, 0);
        Ok(out)
    }

    /// The bytes of the file that a sound is in which is in one of its own, as `files` has it, or
    /// as the document has it where its file specification embeds it: a file that says itself what
    /// it holds, as AIFF, WAVE and AU do. What its `/FFilter` says of it is undone.
    ///
    /// A sound that is in a file of its own, which the program that shows the document has:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf::media::SoundError;
    /// # use tinker_pdf::write::ExternalFiles;
    /// # use tinker_pdf::{Document, ObjRef, ResourceName};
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
    /// # << /Type /Annot /Subtype /Sound /Rect [20 20 40 40] /Sound 5 0 R >>
    /// # endobj
    /// # 5 0 obj
    /// # << /Type /Sound /R 11025 /F (bell.wav) /Length 0 >>
    /// # stream
    /// #
    /// # endstream
    /// # endobj
    /// # trailer
    /// # << /Size 6 /Root 1 0 R >>
    /// # %%EOF";
    /// # let document = Document::open(file)?;
    /// let sound = document.sound(ObjRef::new(5, 0)).ok_or("no sound")?;
    /// assert_eq!(sound.samples(&document).err(), Some(SoundError::External));
    /// let ours = |name: &ResourceName| {
    ///     name.as_str().ends_with("bell.wav").then(|| b"RIFF".to_vec())
    /// };
    /// let files = ExternalFiles::new(Arc::new(ours));
    /// assert_eq!(sound.file_data(&document, &files)?, b"RIFF");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// [`SoundError::Internal`], where the sound is in the document; [`SoundError::File`], where
    /// the file is not to be had; and [`SoundError::Unreadable`], where it is not what `/FFilter`
    /// says.
    pub fn file_data(
        &self,
        document: &Document,
        files: &ExternalFiles,
    ) -> Result<Vec<u8>, SoundError> {
        let file = external::read(document, files, self.stream);
        let file = file
            .ok_or(SoundError::Internal)?
            .map_err(SoundError::File)?;
        file.ok_or(SoundError::Unreadable)
    }
}

impl Document {
    /// The sound that a stream is, as the action of a sound names one
    /// ([`Action::Sound`](crate::Action::Sound)); `None` where the reference names no stream.
    ///
    /// The sound that a link plays:
    ///
    /// ```
    /// # use tinker_pdf::{Action, Document, ObjRef};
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
    /// # << /Type /Annot /Subtype /Link /Rect [20 20 40 40] /A << /S /Sound /Sound 5 0 R >> >>
    /// # endobj
    /// # 5 0 obj
    /// # << /Type /Sound /R 8000 /Length 3 >>
    /// # stream
    /// # abc
    /// # endstream
    /// # endobj
    /// # trailer
    /// # << /Size 6 /Root 1 0 R >>
    /// # %%EOF";
    /// # let document = Document::open(file)?;
    /// let actions = document.actions_of(ObjRef::new(4, 0));
    /// let Some(Action::Sound { sound: Some(sound), .. }) = actions.first() else {
    ///     return Err("no sound".into());
    /// };
    /// let sound = document.sound(*sound).ok_or("no stream")?;
    /// assert_eq!((sound.rate, sound.samples(&document)?.len()), (Some(8000.0), 3));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn sound(&self, sound: ObjRef) -> Option<Sound> {
        Reader::new(&self.inner).sound(&Object::Ref(sound))
    }
}

impl Reader<'_> {
    /// The sound that `entry` names.
    pub(super) fn sound(&mut self, entry: &Object) -> Option<Sound> {
        let doc = self.doc;
        let stream = doc.stream_named(entry)?;
        let object = doc.get(stream).ok()?;
        let dict = object.as_dict()?;
        if !self.pays(dict, size_of::<Sound>()) {
            return None;
        }
        let count = |key: &[u8], default: i64| {
            let mut held = None;
            let stated = value(doc, dict, key, &mut held).and_then(Object::as_int);
            stated.unwrap_or(default)
        };
        let mut held = None;
        let file = value(doc, dict, b"F", &mut held).filter(|file| !file.is_null());
        let file = file.and(dict.get(doc.intern(b"F")));
        Some(Sound {
            stream,
            file: file.map(|entry| self.specified(entry).unwrap_or_default()),
            rate: number(doc, dict, b"R"),
            channels: count(b"C", 1),
            bits: count(b"B", 8),
            encoding: self.sound_encoding(dict),
            compression: self.copies.name(doc, dict, b"CO"),
        })
    }

    fn sound_encoding(&mut self, dict: &Dict) -> SoundEncoding {
        match name_of(self.doc, dict, b"E").as_deref() {
            None | Some(b"Raw") => SoundEncoding::Raw,
            Some(b"Signed") => SoundEncoding::Signed,
            Some(b"muLaw") => SoundEncoding::MuLaw,
            Some(b"ALaw") => SoundEncoding::ALaw,
            Some(_) => {
                let name = self.copies.name(self.doc, dict, b"E");
                SoundEncoding::Other(name.unwrap_or_default())
            }
        }
    }
}
