//! The WHATWG Encoding Standard's labels, its single-byte decoders and
//! encoders, its multi-byte encoders, and five of its multi-byte decoders.
//!
//! Five jobs, all of them tables: which encoding a label names (§4.2's *get
//! an encoding*), what each byte of a single-byte encoding is (§9's *single-
//! byte decoder* over the encoding's index), which byte a character is in
//! one (§9's *single-byte encoder*, the same index read backwards), which
//! bytes one is in a multi-byte encoding (§10 to §13's encoders over theirs),
//! and which character some bytes of one are (the same sections' decoders).
//! The tables are vendored verbatim from `whatwg/encoding` under
//! `data/encoding-indexes` and compiled by `build.rs`; nothing under `data/`
//! is opened at run time.
//!
//! **Why the Encoding Standard and not the IANA registry or ISO 8859 itself.**
//! The standard is what every reader of real documents decodes by, and its
//! tables are the measured ones: `iso-8859-1`, `latin1` and `us-ascii` are
//! labels of **windows-1252** there, because a document that says Latin-1 and
//! holds a byte in 0x80–0x9F means a curly quote or a dash by it and never the
//! C1 control ISO 8859-1 puts there. A reader that took the label at its word
//! would set every such byte as an invisible control.
//!
//! **A document is read in a single-byte encoding, or in a Unicode one.** The
//! multi-byte ones — GBK, gb18030, Big5, EUC-JP, ISO-2022-JP, Shift_JIS,
//! EUC-KR — are labels this module recognises and answers
//! [`Label::Unsupported`], whose name [`MultiByte::named`] reads. It writes all
//! seven ([`MultiByte::encode`]), which layout text asks for, and has the
//! decoders of five ([`MultiByte::decode`]), which form data is read by.
//!
//! Decoding cannot expand: a byte in is one `char` out at most, three bytes of
//! UTF-8, and bytes that are none are U+FFFD — the standard's own *replacement*
//! error mode — counted so the caller can say how many there were.
//!
//! **Encoding goes by the standard's own choice of pointer.** An index may map
//! several pointers to one character, and the encoders do not all take the
//! first: Shift_JIS passes over NEC's selection of IBM's extensions, and Big5
//! passes over the Hong Kong extensions its decoder reads and takes the last
//! pointer of six characters (§5). gb18030 writes every character but one, by
//! its index or by arithmetic from its ranges, and GBK what its index holds.
//! A character costs a binary search of its index and is at most five bytes:
//! gb18030's four, or ISO-2022-JP's two after an escape sequence of three.

include!(concat!(env!("OUT_DIR"), "/single_byte.rs"));
include!(concat!(env!("OUT_DIR"), "/multi_byte.rs"));

/// One of the Encoding Standard's single-byte encodings.
///
/// ```
/// use tinker_pdf_xml::encoding::SingleByte;
///
/// let found = SingleByte::ALL.into_iter().find(|encoding| encoding.name() == "KOI8-R");
/// let koi8 = found.ok_or("it is one of them")?;
/// assert_eq!(koi8, SingleByte::Koi8R);
/// // "Привет", a byte to a letter, and none of them without one.
/// assert_eq!(koi8.decode(b"\xF0\xD2\xC9\xD7\xC5\xD4"), ("Привет".to_owned(), 0));
/// assert_eq!((koi8.char(0xF0), koi8.encode('П')), (Some('П'), Some(0xF0)));
/// assert_eq!(koi8.encode('é'), None);
/// # Ok::<(), &str>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SingleByte {
    Ibm866,
    Iso8859_2,
    Iso8859_3,
    Iso8859_4,
    Iso8859_5,
    Iso8859_6,
    Iso8859_7,
    Iso8859_8,
    /// ISO-8859-8 in logical order: the same bytes to the same characters.
    Iso8859_8I,
    Iso8859_10,
    Iso8859_13,
    Iso8859_14,
    Iso8859_15,
    Iso8859_16,
    Koi8R,
    Koi8U,
    Macintosh,
    Windows874,
    Windows1250,
    Windows1251,
    /// Also what `iso-8859-1`, `latin1`, `ascii` and `us-ascii` name.
    Windows1252,
    Windows1253,
    Windows1254,
    Windows1255,
    Windows1256,
    Windows1257,
    Windows1258,
    XMacCyrillic,
}

impl SingleByte {
    /// Every single-byte encoding, in the standard's order.
    pub const ALL: [SingleByte; 28] = [
        SingleByte::Ibm866,
        SingleByte::Iso8859_2,
        SingleByte::Iso8859_3,
        SingleByte::Iso8859_4,
        SingleByte::Iso8859_5,
        SingleByte::Iso8859_6,
        SingleByte::Iso8859_7,
        SingleByte::Iso8859_8,
        SingleByte::Iso8859_8I,
        SingleByte::Iso8859_10,
        SingleByte::Iso8859_13,
        SingleByte::Iso8859_14,
        SingleByte::Iso8859_15,
        SingleByte::Iso8859_16,
        SingleByte::Koi8R,
        SingleByte::Koi8U,
        SingleByte::Macintosh,
        SingleByte::Windows874,
        SingleByte::Windows1250,
        SingleByte::Windows1251,
        SingleByte::Windows1252,
        SingleByte::Windows1253,
        SingleByte::Windows1254,
        SingleByte::Windows1255,
        SingleByte::Windows1256,
        SingleByte::Windows1257,
        SingleByte::Windows1258,
        SingleByte::XMacCyrillic,
    ];

    /// The name the Encoding Standard gives this encoding.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            SingleByte::Ibm866 => "IBM866",
            SingleByte::Iso8859_2 => "ISO-8859-2",
            SingleByte::Iso8859_3 => "ISO-8859-3",
            SingleByte::Iso8859_4 => "ISO-8859-4",
            SingleByte::Iso8859_5 => "ISO-8859-5",
            SingleByte::Iso8859_6 => "ISO-8859-6",
            SingleByte::Iso8859_7 => "ISO-8859-7",
            SingleByte::Iso8859_8 => "ISO-8859-8",
            SingleByte::Iso8859_8I => "ISO-8859-8-I",
            SingleByte::Iso8859_10 => "ISO-8859-10",
            SingleByte::Iso8859_13 => "ISO-8859-13",
            SingleByte::Iso8859_14 => "ISO-8859-14",
            SingleByte::Iso8859_15 => "ISO-8859-15",
            SingleByte::Iso8859_16 => "ISO-8859-16",
            SingleByte::Koi8R => "KOI8-R",
            SingleByte::Koi8U => "KOI8-U",
            SingleByte::Macintosh => "macintosh",
            SingleByte::Windows874 => "windows-874",
            SingleByte::Windows1250 => "windows-1250",
            SingleByte::Windows1251 => "windows-1251",
            SingleByte::Windows1252 => "windows-1252",
            SingleByte::Windows1253 => "windows-1253",
            SingleByte::Windows1254 => "windows-1254",
            SingleByte::Windows1255 => "windows-1255",
            SingleByte::Windows1256 => "windows-1256",
            SingleByte::Windows1257 => "windows-1257",
            SingleByte::Windows1258 => "windows-1258",
            SingleByte::XMacCyrillic => "x-mac-cyrillic",
        }
    }

    /// The index's 128 entries for bytes 0x80 to 0xFF, 0 for one it leaves
    /// unmapped.
    fn table(self) -> &'static [u16; 128] {
        let name = self.name();
        SINGLE_BYTE_TABLES
            .iter()
            .find(|(entry, _)| *entry == name)
            .map_or(&EMPTY, |(_, table)| table)
    }

    /// One byte as the character it is, or `None` for a byte the index leaves
    /// unmapped. §9's single-byte decoder: below 0x80 a byte is the ASCII
    /// character it is, in every one of these encodings.
    #[must_use]
    pub fn char(self, byte: u8) -> Option<char> {
        if byte < 0x80 {
            return Some(char::from(byte));
        }
        let scalar = *self.table().get(usize::from(byte - 0x80))?;
        if scalar == 0 {
            return None;
        }
        char::from_u32(u32::from(scalar))
    }

    /// One character as the byte it is, or `None` for a character the
    /// encoding lacks. §9's single-byte encoder: an ASCII code point is the
    /// byte of its value, in every one of these encodings, and any other is
    /// the index pointer for it plus 0x80 — the first pointer the index maps
    /// to it, the arithmetic [`SingleByte::char`] decodes by, read backwards.
    #[must_use]
    pub fn encode(self, c: char) -> Option<u8> {
        if c.is_ascii() {
            return u8::try_from(u32::from(c)).ok();
        }
        // Every index maps only scalar values below U+10000 (`build.rs`
        // holds it), and never U+0000, which is ASCII.
        let scalar = u16::try_from(u32::from(c)).ok()?;
        let pointer = self.table().iter().position(|&mapped| mapped == scalar)?;
        u8::try_from(pointer + 0x80).ok()
    }

    /// The bytes as text, each unmapped byte read as U+FFFD, and how many
    /// there were.
    #[must_use]
    pub fn decode(self, bytes: &[u8]) -> (String, usize) {
        let mut out = String::with_capacity(bytes.len());
        let mut unmapped = 0;
        for &byte in bytes {
            match self.char(byte) {
                Some(c) => out.push(c),
                None => {
                    out.push('\u{FFFD}');
                    unmapped += 1;
                }
            }
        }
        (out, unmapped)
    }
}

/// Every pointer unmapped: what a table lookup falls back to, which no
/// variant reaches — `single_byte_tables_cover_every_variant` holds that.
static EMPTY: [u16; 128] = [0; 128];

/// One of the Encoding Standard's multi-byte encodings: [`lookup`] answers its
/// labels [`Label::Unsupported`] with the name [`MultiByte::name`] gives,
/// [`MultiByte::encode`] is the standard's encoder for it, and
/// [`MultiByte::decode`] its decoder, of all but EUC-JP and ISO-2022-JP.
///
/// ```
/// use tinker_pdf_xml::encoding::MultiByte;
///
/// let names = MultiByte::ALL.map(|encoding| encoding.name());
/// assert_eq!(names[..3], ["GBK", "gb18030", "Big5"]);
/// let shift_jis = MultiByte::named("Shift_JIS").ok_or("it is one of them")?;
/// assert_eq!(shift_jis.encode("日本"), (b"\x93\xFA\x96\x7B".to_vec(), 0));
/// assert_eq!(shift_jis.decode(b"\x93\xFA\x96\x7B"), Some(("日本".to_owned(), 0)));
/// // A letter that it has no bytes for is written as a question mark, and counted.
/// assert!(!shift_jis.holds('é'));
/// assert_eq!(shift_jis.encode("é"), (b"?".to_vec(), 1));
/// # Ok::<(), &str>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum MultiByte {
    Gbk,
    Gb18030,
    Big5,
    EucJp,
    Iso2022Jp,
    ShiftJis,
    EucKr,
}

impl MultiByte {
    /// Every multi-byte encoding, in the standard's order.
    pub const ALL: [MultiByte; 7] = [
        MultiByte::Gbk,
        MultiByte::Gb18030,
        MultiByte::Big5,
        MultiByte::EucJp,
        MultiByte::Iso2022Jp,
        MultiByte::ShiftJis,
        MultiByte::EucKr,
    ];

    /// The name the Encoding Standard gives this encoding.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            MultiByte::Gbk => "GBK",
            MultiByte::Gb18030 => "gb18030",
            MultiByte::Big5 => "Big5",
            MultiByte::EucJp => "EUC-JP",
            MultiByte::Iso2022Jp => "ISO-2022-JP",
            MultiByte::ShiftJis => "Shift_JIS",
            MultiByte::EucKr => "EUC-KR",
        }
    }

    /// The multi-byte encoding the standard names `name`, as
    /// [`Label::Unsupported`] carries it; `None` for `replacement`,
    /// `x-user-defined` and every other name.
    #[must_use]
    pub fn named(name: &str) -> Option<MultiByte> {
        MultiByte::ALL.into_iter().find(|m| m.name() == name)
    }

    /// Whether the encoding has bytes for `c`. gb18030 has them for every
    /// character but the private use U+E5E5; ISO-2022-JP has none for
    /// U+000E, U+000F and U+001B, which are its own shifts.
    #[must_use]
    pub fn holds(self, c: char) -> bool {
        self.written(u32::from(c)).is_some()
    }

    /// `text` in this encoding, by the standard's encoder for it, each
    /// character the encoding lacks written as `?`, and how many there were.
    ///
    /// ISO-2022-JP writes the escape sequence of a character's set where the
    /// one before it was in another, and ends in ASCII, as the standard's
    /// encoder does; the others write each character by itself.
    #[must_use]
    pub fn encode(self, text: &str) -> (Vec<u8>, usize) {
        let mut out = Vec::with_capacity(text.len());
        let mut lacked = 0;
        let mut set = Iso2022Set::Ascii;
        for c in text.chars() {
            let mut code = u32::from(c);
            let written = self.written(code).unwrap_or_else(|| {
                lacked += 1;
                code = u32::from(b'?');
                Written::One(b'?')
            });
            if self == MultiByte::Iso2022Jp {
                let next = set.after(code);
                if next != set {
                    out.extend_from_slice(next.escape());
                    set = next;
                }
            }
            out.extend_from_slice(written.bytes());
        }
        if set != Iso2022Set::Ascii {
            out.extend_from_slice(Iso2022Set::Ascii.escape());
        }
        (out, lacked)
    }

    /// `bytes` as text, by the standard's decoder for this encoding (§10 to
    /// §13), and how many errors it has in them: bytes that are no character,
    /// or the first ones of one that ends too early, each of which is read as
    /// U+FFFD. An ASCII byte is itself wherever it does not complete a
    /// character.
    ///
    /// GBK is read as gb18030 is, which has all of it and more. `None` for
    /// EUC-JP and ISO-2022-JP, which nothing here reads.
    #[must_use]
    pub fn decode(self, bytes: &[u8]) -> Option<(String, usize)> {
        if matches!(self, MultiByte::EucJp | MultiByte::Iso2022Jp) {
            return None;
        }
        let mut out = String::with_capacity(bytes.len());
        let mut errors = 0;
        let mut rest = bytes;
        while let Some(&first) = rest.first() {
            let taken = if first.is_ascii() {
                out.push(char::from(first));
                1
            } else if let Some(pair) = self.pair(rest) {
                out.extend(pair);
                2
            } else {
                let (code, taken) = self.read(first, rest);
                out.push(code.and_then(char::from_u32).unwrap_or_else(|| {
                    errors += 1;
                    '\u{FFFD}'
                }));
                taken
            };
            rest = rest.get(taken..).unwrap_or(&[]);
        }
        Some((out, errors))
    }

    /// The two characters that `bytes` begin with where the two bytes they are in
    /// are both of them: a letter and the mark over it, which Big5 has and
    /// Unicode has no one character for (§11.1).
    fn pair(self, bytes: &[u8]) -> Option<[char; 2]> {
        match (self, bytes) {
            (MultiByte::Big5, [0x88, 0x62, ..]) => Some(['\u{CA}', '\u{304}']),
            (MultiByte::Big5, [0x88, 0x64, ..]) => Some(['\u{CA}', '\u{30C}']),
            (MultiByte::Big5, [0x88, 0xA3, ..]) => Some(['\u{EA}', '\u{304}']),
            (MultiByte::Big5, [0x88, 0xA5, ..]) => Some(['\u{EA}', '\u{30C}']),
            _ => None,
        }
    }

    /// The code point that `bytes`, which begin with `lead`, past ASCII, begin
    /// with, and how many of them it is; `None` for an error, and how many bytes
    /// that is: an ASCII one that follows is read by itself.
    fn read(self, lead: u8, bytes: &[u8]) -> (Option<u32>, usize) {
        let is_gb = matches!(self, MultiByte::Gbk | MultiByte::Gb18030);
        let is_lead = match (self, lead) {
            (MultiByte::Gbk | MultiByte::Gb18030, 0x80) => return (Some(0x20AC), 1),
            (MultiByte::ShiftJis, 0x80) => return (Some(0x80), 1),
            (MultiByte::ShiftJis, 0xA1..=0xDF) => {
                return (Some(0xFF61 + u32::from(lead - 0xA1)), 1);
            }
            (MultiByte::ShiftJis, _) => matches!(lead, 0x81..=0x9F | 0xE0..=0xFC),
            _ => matches!(lead, 0x81..=0xFE),
        };
        let trail = match bytes.get(1) {
            Some(&trail) if is_lead => trail,
            _ => return (None, 1),
        };
        if is_gb && trail.is_ascii_digit() {
            return match (bytes.get(2), bytes.get(3)) {
                (Some(&third @ 0x81..=0xFE), Some(&fourth @ b'0'..=b'9')) => {
                    (gb18030_of([lead, trail, third, fourth]), 4)
                }
                (None, _) | (Some(0x81..=0xFE), None) => (None, bytes.len()),
                // The digit and what is after it are read again.
                _ => (None, 1),
            };
        }
        let code = self.pointer(lead, trail).and_then(|pointer| match self {
            // The user's own, which Shift_JIS has private use characters for.
            MultiByte::ShiftJis if (8836..=10_715).contains(&pointer) => {
                Some(0xE000 - 8836 + u32::from(pointer))
            }
            MultiByte::ShiftJis => JIS0208.code(pointer),
            MultiByte::Big5 => BIG5.code(pointer),
            MultiByte::EucKr => EUC_KR.code(pointer),
            _ => GB18030.code(pointer),
        });
        let taken = if code.is_none() && trail.is_ascii() {
            1
        } else {
            2
        };
        (code, taken)
    }

    /// The pointer that a lead byte and the byte after it are in this encoding's
    /// index: the arithmetic [`MultiByte::written`] writes a pointer by, read
    /// backwards. `None` for a byte that is none a character ends in.
    fn pointer(self, lead: u8, trail: u8) -> Option<u16> {
        let (first, row, start) = match (self, trail) {
            (MultiByte::Gbk | MultiByte::Gb18030, 0x40..=0x7E) => (0x81, 190, 0x40),
            (MultiByte::Gbk | MultiByte::Gb18030, 0x80..=0xFE) => (0x81, 190, 0x41),
            (MultiByte::Big5, 0x40..=0x7E) => (0x81, 157, 0x40),
            (MultiByte::Big5, 0xA1..=0xFE) => (0x81, 157, 0x62),
            (MultiByte::EucKr, 0x41..=0xFE) => (0x81, 190, 0x41),
            (MultiByte::ShiftJis, 0x40..=0x7E) if lead < 0xA0 => (0x81, 188, 0x40),
            (MultiByte::ShiftJis, 0x40..=0x7E) => (0xC1, 188, 0x40),
            (MultiByte::ShiftJis, 0x80..=0xFC) if lead < 0xA0 => (0x81, 188, 0x41),
            (MultiByte::ShiftJis, 0x80..=0xFC) => (0xC1, 188, 0x41),
            _ => return None,
        };
        let lead = u16::from(lead.checked_sub(first)?);
        Some(lead * row + u16::from(trail.checked_sub(start)?))
    }

    /// `code`'s bytes in this encoding, or `None` where it lacks it: §10 to
    /// §13's encoders, each step of them but ISO-2022-JP's state, which is
    /// [`Iso2022Set`]'s.
    fn written(self, code: u32) -> Option<Written> {
        if let Ok(ascii @ 0..=0x7F) = u8::try_from(code) {
            // Shift out, shift in and escape are how ISO-2022-JP writes its
            // sets, so its text holds none of them.
            let shift = matches!(ascii, 0x0E | 0x0F | 0x1B);
            return (self != MultiByte::Iso2022Jp || !shift).then_some(Written::One(ascii));
        }
        match self {
            MultiByte::Gbk if code == 0x20AC => Some(Written::One(0x80)),
            MultiByte::Gbk => gb18030_two(code),
            MultiByte::Gb18030 => gb18030_two(code).or_else(|| gb18030_four(code)),
            MultiByte::Big5 => {
                let pointer = big5_pointer(code)?;
                let trail = pointer % 157;
                let offset = if trail < 0x3F { 0x40 } else { 0x62 };
                Written::two(pointer / 157 + 0x81, trail + offset)
            }
            MultiByte::EucKr => {
                let pointer = EUC_KR.pointers(code).first()?;
                Written::two(pointer / 190 + 0x81, pointer % 190 + 0x41)
            }
            MultiByte::EucJp | MultiByte::ShiftJis | MultiByte::Iso2022Jp => self.japanese(code),
        }
    }

    /// `code`, past ASCII, in one of the three Japanese encodings (§12): the
    /// yen sign and the overline are the two places JIS X 0201's Roman set
    /// parts from ASCII, half-width katakana is a byte of its own in two of
    /// them and full-width in the third, the minus sign is the full-width
    /// hyphen, and the rest index jis0208's.
    fn japanese(self, code: u32) -> Option<Written> {
        let katakana = code
            .checked_sub(0xFF61)
            .filter(|at| *at <= 0xFF9F - 0xFF61)
            .and_then(|at| u8::try_from(at).ok());
        let code = match (code, katakana) {
            (0xA5, _) => return Some(Written::One(0x5C)),
            (0x203E, _) => return Some(Written::One(0x7E)),
            (0x80, _) if self == MultiByte::ShiftJis => return Some(Written::One(0x80)),
            (_, Some(at)) => match self {
                MultiByte::EucJp => return Some(Written::Two([0x8E, at + 0xA1])),
                MultiByte::ShiftJis => return Some(Written::One(at + 0xA1)),
                _ => *KATAKANA.get(usize::from(at))?,
            },
            (0x2212, _) => 0xFF0D,
            _ => code,
        };
        let pointers = JIS0208.pointers(code);
        if self == MultiByte::ShiftJis {
            // §5's index Shift_JIS pointer.
            let pointer = pointers.iter().find(|p| !(8272..=8835).contains(*p))?;
            let (lead, trail) = (pointer / 188, pointer % 188);
            let lead_offset = if lead < 0x1F { 0x81 } else { 0xC1 };
            let offset = if trail < 0x3F { 0x40 } else { 0x41 };
            return Written::two(lead + lead_offset, trail + offset);
        }
        let pointer = pointers.first()?;
        let offset = if self == MultiByte::EucJp { 0xA1 } else { 0x21 };
        Written::two(pointer / 94 + offset, pointer % 94 + offset)
    }
}

/// A character's bytes in a multi-byte encoding.
enum Written {
    One(u8),
    Two([u8; 2]),
    Four([u8; 4]),
}

impl Written {
    /// Two bytes, where both are bytes, as every pointer of an index gives.
    fn two(lead: u16, trail: u16) -> Option<Written> {
        Some(Written::Two([
            u8::try_from(lead).ok()?,
            u8::try_from(trail).ok()?,
        ]))
    }

    fn bytes(&self) -> &[u8] {
        match self {
            Written::One(byte) => core::slice::from_ref(byte),
            Written::Two(bytes) => bytes,
            Written::Four(bytes) => bytes,
        }
    }
}

/// The set ISO-2022-JP's encoder has shifted to (§12.2's *ISO-2022-JP encoder
/// state*).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Iso2022Set {
    Ascii,
    /// JIS X 0201's Roman set, ASCII but for U+005C and U+007E, whose places
    /// hold the yen sign and the overline.
    Roman,
    Jis0208,
}

impl Iso2022Set {
    /// The set `code` is written in after a character of this one: an ASCII
    /// character stays in Roman where Roman holds it, as the standard's encoder
    /// has it stay.
    fn after(self, code: u32) -> Iso2022Set {
        match code {
            0xA5 | 0x203E => Iso2022Set::Roman,
            0x5C | 0x7E => Iso2022Set::Ascii,
            0..=0x7F if self == Iso2022Set::Roman => Iso2022Set::Roman,
            0..=0x7F => Iso2022Set::Ascii,
            _ => Iso2022Set::Jis0208,
        }
    }

    /// The escape sequence that shifts to the set.
    fn escape(self) -> &'static [u8] {
        match self {
            Iso2022Set::Ascii => b"\x1B(B",
            Iso2022Set::Roman => b"\x1B(J",
            Iso2022Set::Jis0208 => b"\x1B$B",
        }
    }
}

/// One of the standard's multi-byte indexes (§5): pointers, and the code point
/// each maps to. `build.rs` compiles each from its file.
struct Index {
    /// The low sixteen bits of each pointer's code point, 0 for a pointer the
    /// index does not map.
    codes: &'static [u16],
    /// Every pointer the index maps, in the order of its code point, and in
    /// its own where several map to one.
    order: &'static [u16],
    /// How many of `order` map below U+10000. The rest map into plane 2, the
    /// one plane past the first an index reaches.
    basic: usize,
}

impl Index {
    /// The code point `pointer` maps to: the low sixteen bits of it in the plane
    /// that has the pointer among those of such a code point.
    fn code(&self, pointer: u16) -> Option<u32> {
        let low = *self.codes.get(usize::from(pointer))?;
        let low = u32::from(low);
        let planes = [0, 0x2_0000].into_iter();
        let mut codes = planes.map(|plane| plane + low);
        codes.find(|code| *code != 0 && self.pointers(*code).contains(&pointer))
    }

    /// The pointers that map to `code`, the first first.
    fn pointers(&self, code: u32) -> &'static [u16] {
        let (plane, order) = if code < 0x1_0000 {
            (0, self.order.get(..self.basic))
        } else {
            (0x2_0000, self.order.get(self.basic..))
        };
        let low = code
            .checked_sub(plane)
            .and_then(|low| u16::try_from(low).ok());
        let (Some(order), Some(low)) = (order, low) else {
            return &[];
        };
        let mapped = |pointer: u16| self.codes.get(usize::from(pointer)).copied();
        let start = order.partition_point(|&pointer| mapped(pointer) < Some(low));
        let from = order.get(start..).unwrap_or(&[]);
        let count = from.partition_point(|&pointer| mapped(pointer) == Some(low));
        from.get(..count).unwrap_or(&[])
    }
}

/// §5's *index Big5 pointer*: past the Hong Kong extensions, which the encoder
/// writes none of, the last pointer of six characters and the first of every
/// other.
fn big5_pointer(code: u32) -> Option<u16> {
    let mut pointers = BIG5
        .pointers(code)
        .iter()
        .copied()
        .filter(|&pointer| pointer >= (0xA1 - 0x81) * 157);
    match code {
        0x2550 | 0x255E | 0x2561 | 0x256A | 0x5341 | 0x5345 => pointers.next_back(),
        _ => pointers.next(),
    }
}

/// The private use characters gb18030's encoder writes where GB18030-2005 put
/// them, though its index gives those bytes to the characters Unicode has since
/// assigned (§10.2's encoder's table).
const GB18030_2005: [(u32, [u8; 2]); 18] = [
    (0xE78D, [0xA6, 0xD9]),
    (0xE78E, [0xA6, 0xDA]),
    (0xE78F, [0xA6, 0xDB]),
    (0xE790, [0xA6, 0xDC]),
    (0xE791, [0xA6, 0xDD]),
    (0xE792, [0xA6, 0xDE]),
    (0xE793, [0xA6, 0xDF]),
    (0xE794, [0xA6, 0xEC]),
    (0xE795, [0xA6, 0xED]),
    (0xE796, [0xA6, 0xF3]),
    (0xE81E, [0xFE, 0x59]),
    (0xE826, [0xFE, 0x61]),
    (0xE82B, [0xFE, 0x66]),
    (0xE82C, [0xFE, 0x67]),
    (0xE832, [0xFE, 0x6D]),
    (0xE843, [0xFE, 0x7E]),
    (0xE854, [0xFE, 0x90]),
    (0xE864, [0xFE, 0xA0]),
];

/// `code`'s two bytes in GBK and gb18030, from the table above or the index.
fn gb18030_two(code: u32) -> Option<Written> {
    if let Some((_, bytes)) = GB18030_2005.iter().find(|(from, _)| *from == code) {
        return Some(Written::Two(*bytes));
    }
    let pointer = GB18030.pointers(code).first()?;
    let trail = pointer % 190;
    let offset = if trail < 0x3F { 0x40 } else { 0x41 };
    Written::two(pointer / 190 + 0x81, trail + offset)
}

/// `code`'s four bytes in gb18030, by §5's *index gb18030 ranges pointer*:
/// every character its index lacks but U+E5E5, whose two bytes the index gives
/// to U+3000.
fn gb18030_four(code: u32) -> Option<Written> {
    let pointer = match code {
        0xE5E5 => return None,
        0xE7C7 => 7457,
        _ => {
            let past = GB18030_RANGES.partition_point(|&(_, start)| start <= code);
            let (pointer, start) = GB18030_RANGES.get(past.checked_sub(1)?)?;
            pointer + (code - start)
        }
    };
    // Four digits, the second and the last of ten, the third of 126.
    let digit = |value: u32, offset: u32| u8::try_from(value + offset).ok();
    Some(Written::Four([
        digit(pointer / 12_600, 0x81)?,
        digit(pointer / 1_260 % 10, 0x30)?,
        digit(pointer / 10 % 126, 0x81)?,
        digit(pointer % 10, 0x30)?,
    ]))
}

/// The code point that four bytes of gb18030 are, [`gb18030_four`] read
/// backwards (§5's *index gb18030 ranges code point*); `None` for a pointer
/// between the ranges of plane 0 and the planes past it, or past them.
fn gb18030_of([first, second, third, fourth]: [u8; 4]) -> Option<u32> {
    let digit = |byte: u8, offset: u8| byte.checked_sub(offset).map(u32::from);
    let pointer = ((digit(first, 0x81)? * 10 + digit(second, 0x30)?) * 126 + digit(third, 0x81)?)
        * 10
        + digit(fourth, 0x30)?;
    if matches!(pointer, 39_420..=188_999) || pointer > 1_237_575 {
        return None;
    }
    if pointer == 7457 {
        return Some(0xE7C7);
    }
    let past = GB18030_RANGES.partition_point(|&(start, _)| start <= pointer);
    let (start, code) = GB18030_RANGES.get(past.checked_sub(1)?)?;
    Some(code + (pointer - start))
}

/// What a label names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Label {
    /// UTF-8.
    Utf8,
    /// UTF-16LE — which is also what the bare label `utf-16` names.
    Utf16LittleEndian,
    /// UTF-16BE.
    Utf16BigEndian,
    /// A single-byte encoding, which [`SingleByte::decode`] reads.
    SingleByte(SingleByte),
    /// An encoding the standard defines and this crate reads no document in, by
    /// the standard's name for it: one of the multi-byte encodings,
    /// `replacement`, or `x-user-defined`.
    Unsupported(&'static str),
}

/// §4.2's *get an encoding*: the label with ASCII white space trimmed from
/// both ends, compared case-insensitively against every label the standard
/// gives. `None` for a label the standard does not give at all.
#[must_use]
pub fn lookup(label: &str) -> Option<Label> {
    let trimmed = label.trim_matches(|c: char| matches!(c, '\t' | '\n' | '\x0C' | '\r' | ' '));
    let lower = trimmed.to_ascii_lowercase();
    let at = ENCODING_LABELS
        .binary_search_by(|(entry, _)| entry.as_bytes().cmp(lower.as_bytes()))
        .ok()?;
    let (_, name) = ENCODING_LABELS.get(at)?;
    Some(match *name {
        "UTF-8" => Label::Utf8,
        "UTF-16LE" => Label::Utf16LittleEndian,
        "UTF-16BE" => Label::Utf16BigEndian,
        other => match SingleByte::ALL.iter().find(|s| s.name() == other) {
            Some(single) => Label::SingleByte(*single),
            None => Label::Unsupported(name),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every variant finds its table, and every table belongs to a variant —
    /// so `EMPTY` is a fallback nothing reaches.
    #[test]
    fn single_byte_tables_cover_every_variant() {
        assert_eq!(SINGLE_BYTE_TABLES.len(), SingleByte::ALL.len());
        for single in SingleByte::ALL {
            assert!(
                SINGLE_BYTE_TABLES
                    .iter()
                    .any(|(name, _)| *name == single.name()),
                "{single:?}"
            );
            assert!(!std::ptr::eq(single.table(), &EMPTY), "{single:?}");
        }
    }

    /// The word for *hello* in Russian, in the two encodings Russian books are
    /// written in, against the bytes each gives it — written out by hand from
    /// the code charts rather than by running a decoder.
    #[test]
    fn cyrillic_decodes_from_both_of_its_encodings() {
        let windows = [0xCF, 0xF0, 0xE8, 0xE2, 0xE5, 0xF2];
        let koi = [0xF0, 0xD2, 0xC9, 0xD7, 0xC5, 0xD4];
        assert_eq!(
            SingleByte::Windows1251.decode(&windows),
            ("Привет".to_owned(), 0)
        );
        assert_eq!(SingleByte::Koi8R.decode(&koi), ("Привет".to_owned(), 0));
        assert_eq!(
            SingleByte::Windows1251.decode(b"<p>ok</p>"),
            ("<p>ok</p>".to_owned(), 0),
            "ASCII is itself"
        );
        // Ё and ё sit outside the contiguous block in both.
        assert_eq!(SingleByte::Windows1251.char(0xA8), Some('Ё'));
        assert_eq!(SingleByte::Koi8R.char(0xA3), Some('ё'));
    }

    /// A byte an index leaves out is U+FFFD and counted. windows-1252 leaves
    /// none out: the C1 range it fills is the typography that range means in
    /// real documents, and the five bytes Windows leaves undefined are the C1
    /// controls in the standard's index, so its decoder never replaces.
    #[test]
    fn an_unmapped_byte_is_a_replacement_and_counted() {
        assert_eq!(SingleByte::Windows1252.char(0x80), Some('€'));
        assert_eq!(SingleByte::Windows1252.char(0x93), Some('\u{201C}'));
        for (byte, control) in [
            (0x81, '\u{81}'),
            (0x8D, '\u{8D}'),
            (0x8F, '\u{8F}'),
            (0x90, '\u{90}'),
            (0x9D, '\u{9D}'),
        ] {
            assert_eq!(SingleByte::Windows1252.char(byte), Some(control));
        }
        let every: Vec<u8> = (0..=255).collect();
        assert_eq!(SingleByte::Windows1252.decode(&every).1, 0);
        // windows-1253's 0xAA is one of the bytes its index leaves out.
        assert_eq!(SingleByte::Windows1253.char(0xAA), None);
        assert_eq!(
            SingleByte::Windows1253.decode(&[b'a', 0xAA, b'b']),
            ("a\u{FFFD}b".to_owned(), 1)
        );
    }

    /// The encoder is the decoder read backwards: every byte a table maps
    /// encodes back from its character, ASCII is itself, and a character the
    /// table lacks — or one past U+FFFF — is none.
    #[test]
    fn the_encoder_reads_the_decoder_backwards() {
        for single in SingleByte::ALL {
            for byte in 0..=255u8 {
                if let Some(c) = single.char(byte) {
                    let back = single.encode(c).expect("a mapped character encodes");
                    assert_eq!(single.char(back), Some(c), "{single:?} {byte:#04x}");
                }
            }
            assert_eq!(single.encode('a'), Some(b'a'));
            assert_eq!(single.encode('\u{1F600}'), None, "{single:?}");
        }
        assert_eq!(SingleByte::Windows1252.encode('\u{e9}'), Some(0xE9));
        assert_eq!(SingleByte::Windows1252.encode('\u{20AC}'), Some(0x80));
        assert_eq!(SingleByte::Windows1252.encode('\u{5E9}'), None);
        assert_eq!(SingleByte::Windows1251.encode('\u{416}'), Some(0xC6));
        assert_eq!(SingleByte::Koi8R.encode('\u{416}'), Some(0xF6));
    }

    /// A word in each multi-byte encoding, against the bytes its code chart
    /// gives it — written out by hand rather than by running an encoder — and
    /// a character each lacks as a `?`, counted. gb18030 lacks one alone.
    #[test]
    fn a_word_is_written_in_each_multi_byte_encoding() {
        for (multi, text, bytes, lacked) in [
            (
                MultiByte::Gbk,
                "汉字 €\u{F4}",
                &b"\xBA\xBA\xD7\xD6 \x80?"[..],
                1,
            ),
            (
                MultiByte::Gb18030,
                "汉字 €\u{F4}\u{1F600}\u{E5E5}",
                b"\xBA\xBA\xD7\xD6 \xA2\xE3\x81\x30\x8B\x30\x94\x39\xFC\x36?",
                1,
            ),
            (MultiByte::Big5, "漢字 é", b"\xBA\x7E\xA6\x72 ?", 1),
            (
                MultiByte::EucJp,
                "漢字カナｶﾅ é",
                b"\xB4\xC1\xBB\xFA\xA5\xAB\xA5\xCA\x8E\xB6\x8E\xC5 ?",
                1,
            ),
            (
                MultiByte::ShiftJis,
                "漢字カナｶﾅ é",
                b"\x8A\xBF\x8E\x9A\x83\x4A\x83\x69\xB6\xC5 ?",
                1,
            ),
            (
                MultiByte::Iso2022Jp,
                "漢字カナｶﾅ é",
                b"\x1B$B\x34\x41\x3B\x7A\x25\x2B\x25\x4A\x25\x2B\x25\x4A\x1B(B ?",
                1,
            ),
            (MultiByte::EucKr, "한글 é", b"\xC7\xD1\xB1\xDB ?", 1),
        ] {
            assert_eq!(
                multi.encode(text),
                (bytes.to_vec(), lacked),
                "{}",
                multi.name()
            );
            assert_eq!(multi.encode(""), (Vec::new(), 0), "{}", multi.name());
            // Read back, but for what it lacks.
            let is_read = !matches!(multi, MultiByte::EucJp | MultiByte::Iso2022Jp);
            let lacks = |c: char| if multi.holds(c) { c } else { '?' };
            let back = is_read.then(|| (text.chars().map(lacks).collect(), 0));
            assert_eq!(multi.decode(bytes), back, "{}", multi.name());
            assert!(multi.holds('?') && multi.holds('\n') && !multi.holds('\u{E5E5}'));
        }
    }

    /// Bytes that are no character are one U+FFFD each time the standard's decoder
    /// has an error: a byte that begins none, a lead byte with nothing after it or
    /// with a byte that ends no character, of which an ASCII one is itself, and four
    /// bytes of gb18030 that end too early or are past Unicode. Two bytes of Big5 are
    /// two characters.
    #[test]
    fn what_is_no_character_is_a_replacement() {
        for (multi, bytes, text, errors) in [
            (MultiByte::Gbk, &b"a\xFFb\xBA"[..], "a\u{FFFD}b\u{FFFD}", 2),
            // A lead byte before a quotation mark, and before a byte of no character.
            (
                MultiByte::Gbk,
                b"\xBA\"x\xBA\xFFy",
                "\u{FFFD}\"x\u{FFFD}y",
                2,
            ),
            // The digit after a lead byte is read again where no four bytes are.
            (MultiByte::Gb18030, b"\x810x", "\u{FFFD}0x", 1),
            (
                MultiByte::Gb18030,
                b"\x810\x81\xFFx",
                "\u{FFFD}0\u{FFFD}x",
                2,
            ),
            (MultiByte::Gb18030, b"\x810", "\u{FFFD}", 1),
            (MultiByte::Gb18030, b"\x810\x81", "\u{FFFD}", 1),
            (MultiByte::Gb18030, b"\x810\x810", "\u{80}", 0),
            (MultiByte::Gb18030, b"\xE32\x9A5", "\u{10FFFF}", 0),
            (MultiByte::Gb18030, b"\xE32\x9A6", "\u{FFFD}", 1),
            (MultiByte::Gb18030, b"\x841\xA50", "\u{FFFD}", 1),
            (
                MultiByte::Big5,
                b"\x88\x62\x88\xA5\x80",
                "\u{CA}\u{304}\u{EA}\u{30C}\u{FFFD}",
                1,
            ),
            (MultiByte::Big5, b"\x81\x40\x81\x90", "\u{FFFD}@\u{FFFD}", 2),
            (
                MultiByte::EucKr,
                b"\x81A\xC7\x20\xC7",
                "\u{AC02}\u{FFFD} \u{FFFD}",
                2,
            ),
            (
                MultiByte::ShiftJis,
                b"\x80\xA0\xF0\x40\xFD\x81",
                "\u{80}\u{FFFD}\u{E000}\u{FFFD}\u{FFFD}",
                3,
            ),
        ] {
            let read = multi.decode(bytes);
            assert_eq!(
                read,
                Some((text.to_owned(), errors)),
                "{} {bytes:X?}",
                multi.name()
            );
        }
        for multi in [MultiByte::EucJp, MultiByte::Iso2022Jp] {
            assert_eq!(multi.decode(b"a"), None, "{}", multi.name());
        }
    }

    /// ISO-2022-JP shifts between its sets as the standard's encoder does: its
    /// published example, the yen sign alone, shifts to Roman and back; an
    /// ASCII letter after it stays in Roman, a tilde, which Roman lacks, does
    /// not; a line feed after a kanji is ASCII's; a character the encoding
    /// lacks is a `?` in the set an ASCII character would take there; and its
    /// own shifts, as text, are lacked.
    #[test]
    fn iso_2022_jp_shifts_between_its_sets() {
        let encode = |text: &str| MultiByte::Iso2022Jp.encode(text);
        assert_eq!(encode("\u{A5}"), (b"\x1B(J\x5C\x1B(B".to_vec(), 0));
        assert_eq!(
            encode("a\u{A5}b\u{203E}c~\\d"),
            (b"a\x1B(J\x5Cb\x7Ec\x1B(B~\\d".to_vec(), 0)
        );
        assert_eq!(
            encode("漢\n漢\u{A5}漢"),
            (
                b"\x1B$B\x34\x41\x1B(B\n\x1B$B\x34\x41\x1B(J\x5C\x1B$B\x34\x41\x1B(B".to_vec(),
                0
            )
        );
        assert_eq!(
            encode("漢é\u{A5}é漢"),
            (
                b"\x1B$B\x34\x41\x1B(B?\x1B(J\x5C?\x1B$B\x34\x41\x1B(B".to_vec(),
                2
            )
        );
        assert_eq!(encode("a\u{E}\u{F}\u{1B}(J"), (b"a???(J".to_vec(), 3));
        assert_eq!(
            MultiByte::EucJp.encode("\u{E}\u{F}\u{1B}"),
            (b"\x0E\x0F\x1B".to_vec(), 0)
        );
    }

    /// The seven multi-byte encodings are found by the names `lookup` gives
    /// them, and nothing else is.
    #[test]
    fn a_multi_byte_encoding_is_found_by_its_name() {
        for multi in MultiByte::ALL {
            assert_eq!(MultiByte::named(multi.name()), Some(multi));
        }
        assert_eq!(
            lookup("sjis").and_then(|label| match label {
                Label::Unsupported(name) => MultiByte::named(name),
                _ => None,
            }),
            Some(MultiByte::ShiftJis)
        );
        assert_eq!(MultiByte::named("replacement"), None);
        assert_eq!(MultiByte::named("x-user-defined"), None);
        assert_eq!(
            MultiByte::named("shift_jis"),
            None,
            "names are the standard's"
        );
    }

    #[test]
    fn a_label_is_trimmed_and_compared_without_case() {
        assert_eq!(
            lookup(" Windows-1251\n"),
            Some(Label::SingleByte(SingleByte::Windows1251))
        );
        assert_eq!(lookup("koi8-r"), Some(Label::SingleByte(SingleByte::Koi8R)));
        assert_eq!(
            lookup("cp1251"),
            Some(Label::SingleByte(SingleByte::Windows1251))
        );
        assert_eq!(
            lookup("ISO-8859-1"),
            Some(Label::SingleByte(SingleByte::Windows1252)),
            "Latin-1 is windows-1252 by the standard"
        );
        assert_eq!(lookup("utf8"), Some(Label::Utf8));
        assert_eq!(lookup("utf-16"), Some(Label::Utf16LittleEndian));
        assert_eq!(lookup("shift_jis"), Some(Label::Unsupported("Shift_JIS")));
        assert_eq!(lookup("gb2312"), Some(Label::Unsupported("GBK")));
        assert_eq!(lookup("no-such-encoding"), None);
        assert_eq!(lookup("windows-1251x"), None);
    }
}
