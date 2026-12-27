//! A document taken out of the gzip file (RFC 1952) it is wrapped in: a
//! `report.pdf.gz`, an `.svgz`, a book that was compressed to be sent.
//!
//! Feature documentation: `docs/features/opening.md`, "A gzip file is what it
//! wraps".
//!
//! A gzip file says nothing of what it holds but a name nobody checks, so what it
//! holds is opened as any other bytes are and this module knows nothing of it:
//! it is the reader of the wrapping, over [`tinker_pdf_filters::gzip_decode`],
//! and the bounds of what one open may unwrap.
//!
//! # The bounds are one open's, not one file's
//!
//! A member says how long it is only after its data, a file is any number of
//! members, and what a file wraps may be a gzip file again. So nothing here is
//! held to a file or to a member: [`Unwrapping`] is spent by the open, member
//! after member and wrapping after wrapping, and is never refunded.

#[cfg(any(feature = "markdown", feature = "text", test))]
use std::sync::Arc;

use tinker_pdf_filters::{gzip_decode, is_gzip, GzipError, Limits};

use crate::DocumentLimits;

/// How many gzip files, one inside the other, a document is taken out of.
///
/// A file is wrapped twice where one that was compressed is compressed once more
/// on its way, by a server or by an archiver that does not look. Each wrapping
/// costs a walk over all that the one round it held, and one of twenty bytes more
/// than the last is as easy to make a thousand times as once.
///
/// | | Files |
/// | --- | --- |
/// | The most any fixture in this repository spends | 4 (the firing test wraps a drawing so often, and once more) |
/// | A comic archive, a fixed document or a book that was compressed and sent compressed | 2 |
/// | **This cap** | **4** |
///
/// Reachable: `gzip_documents.rs`'s
/// `a_gzip_in_a_gzip_is_followed_to_its_stated_depth` wraps a document five times,
/// which is refused by name, [`GzipRefusal::TooDeep`].
///
/// A page that was compressed so often opens, and compressed once more it does
/// not:
///
/// ```
/// # fn gzip(data: &[u8]) -> Vec<u8> {
/// #     let mut file = vec![0x1F, 0x8B, 8, 0, 0, 0, 0, 0, 0, 255];
/// #     file.extend(tinker_pdf_filters::deflate(data));
/// #     file.extend(tinker_pdf_filters::crc32(data).to_le_bytes());
/// #     file.extend((data.len() as u32).to_le_bytes());
/// #     file
/// # }
/// use tinker_pdf::{Document, GzipRefusal, OpenError, MAX_GZIP_NESTING};
///
/// let mut file = b"<p>Paid on 9 March".to_vec();
/// for _ in 0..MAX_GZIP_NESTING {
///     file = gzip(&file);
/// }
/// assert_eq!(Document::open(file.clone())?.gzip_layers(), MAX_GZIP_NESTING);
/// let refused = Document::open(gzip(&file)).err();
/// assert_eq!(refused, Some(OpenError::Gzip(GzipRefusal::TooDeep)));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub const MAX_GZIP_NESTING: usize = 4;

/// The most bytes that taking one document out of its gzip files may inflate, over
/// every member of them and every wrapping.
///
/// The same number as [`crate::cbz::MAX_SYNTHESISED_PDF`] and for its reason: a
/// document is held twice while it changes hands, as what was inflated and as the
/// buffer it is opened from, and `usize` is 32 bits on `wasm32-unknown-unknown`,
/// where twice as much would be past what the allocator has beside the file.
///
/// | | Bytes |
/// | --- | --- |
/// | The most any fixture in this repository spends | 424 611 (a book with a font in it) |
/// | A 200-page comic at 2000 x 3000, 1.5 MB a page | 300 000 000 |
/// | **This cap** | **512 MiB** |
///
/// Reachable: deflate makes 1 032 bytes of one (RFC 1951 3.2.5: a length of 258 in
/// two bits), so half a megabyte asks for all of it.
/// `what_one_open_inflates_is_bounded_over_members_and_wrappings` lowers it, since
/// what it holds is a total whatever its size. Past it the file is refused, never
/// cut: a document cut short is another document ([`GzipRefusal::TooLarge`]).
///
/// A gzip file ends with how long what it wraps is, so a host may look before
/// it opens one:
///
/// ```
/// # fn gzip(data: &[u8]) -> Vec<u8> {
/// #     let mut file = vec![0x1F, 0x8B, 8, 0, 0, 0, 0, 0, 0, 255];
/// #     file.extend(tinker_pdf_filters::deflate(data));
/// #     file.extend(tinker_pdf_filters::crc32(data).to_le_bytes());
/// #     file.extend((data.len() as u32).to_le_bytes());
/// #     file
/// # }
/// # let file = gzip(b"<p>Paid on 9 March");
/// use tinker_pdf::{Document, MAX_GUNZIPPED_BYTES};
///
/// let says: [u8; 4] = file[file.len() - 4..].try_into()?;
/// if u32::from_le_bytes(says) as usize > MAX_GUNZIPPED_BYTES {
///     return Err("unpack it first, and open it from where it was unpacked to".into());
/// }
/// assert_eq!(Document::open(file)?.page_count(), 1);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub const MAX_GUNZIPPED_BYTES: usize = 512 << 20;

/// Why a gzip file did not open as the document it wraps.
///
/// A download that broke off, which is not the same as a file that is no
/// document:
///
/// ```
/// # fn gzip(data: &[u8]) -> Vec<u8> {
/// #     let mut file = vec![0x1F, 0x8B, 8, 0, 0, 0, 0, 0, 0, 255];
/// #     file.extend(tinker_pdf_filters::deflate(data));
/// #     file.extend(tinker_pdf_filters::crc32(data).to_le_bytes());
/// #     file.extend((data.len() as u32).to_le_bytes());
/// #     file
/// # }
/// # let file = gzip(b"<p>Paid on 9 March");
/// use tinker_pdf::{Document, GzipRefusal, OpenError};
///
/// let refused = Document::open(&file[..file.len() - 5]).err();
/// let Some(OpenError::Gzip(why)) = refused else {
///     return Err("it is a gzip file".into());
/// };
/// assert!(matches!(why, GzipRefusal::Unreadable(_)), "{why}");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum GzipRefusal {
    /// It does not read: its header or its data is damaged or cut off, or what
    /// inflated is not what its checksum and its size say (RFC 1952 2.3).
    Unreadable(GzipError),
    /// It is wrapped in more gzip files than [`MAX_GZIP_NESTING`].
    ///
    /// Remedy: raise `formats.max_gzip_nesting`, of `OpenOptions::limits`, or
    /// unpack the file once or twice yourself, and open what is in it.
    TooDeep,
    /// What it wraps is past [`MAX_GUNZIPPED_BYTES`].
    ///
    /// Remedy: raise `formats.max_gunzipped_bytes`, of `OpenOptions::limits`,
    /// or unpack the file yourself, and open it from a source
    /// (`Document::open_streaming`).
    TooLarge,
}

impl core::fmt::Display for GzipRefusal {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            GzipRefusal::Unreadable(why) => why.fmt(f),
            GzipRefusal::TooDeep => {
                f.write_str("a gzip file inside more gzip files than this build unwraps")
            }
            GzipRefusal::TooLarge => {
                f.write_str("what the gzip file wraps is past a bound this build enforces")
            }
        }
    }
}

impl std::error::Error for GzipRefusal {}

/// What one open may yet unwrap.
pub(crate) struct Unwrapping {
    /// How many files all together.
    #[cfg(any(feature = "markdown", feature = "text", test))]
    most: usize,
    files: usize,
    bytes: usize,
}

impl Unwrapping {
    /// All that an open may under `limits`, [`MAX_GZIP_NESTING`] and
    /// [`MAX_GUNZIPPED_BYTES`] where nobody set them.
    pub(crate) const fn under(limits: &DocumentLimits) -> Unwrapping {
        Unwrapping {
            #[cfg(any(feature = "markdown", feature = "text", test))]
            most: limits.formats.max_gzip_nesting,
            files: limits.formats.max_gzip_nesting,
            bytes: limits.formats.max_gunzipped_bytes,
        }
    }

    /// What the gzip file `bytes` are wraps, its members one after another, or why
    /// it does not say; `None` where they are none.
    pub(crate) fn unwrap(&mut self, bytes: &[u8]) -> Option<Result<Vec<u8>, GzipRefusal>> {
        if !is_gzip(bytes) {
            return None;
        }
        let Some(files) = self.files.checked_sub(1) else {
            return Some(Err(GzipRefusal::TooDeep));
        };
        self.files = files;
        let unwrapped = gzip_decode(bytes, &Limits::new(self.bytes)).map_err(|why| match why {
            GzipError::ExceedsOutputLimit { .. } => GzipRefusal::TooLarge,
            why => GzipRefusal::Unreadable(why),
        });
        if let Ok(inner) = &unwrapped {
            self.bytes = self.bytes.saturating_sub(inner.len());
        }
        Some(unwrapped)
    }

    /// What `bytes` wrap at last, or themselves where they are no gzip file, and how
    /// many they were taken out of: for a format that only its caller can name.
    ///
    /// # Errors
    /// The first [`GzipRefusal`] on the way in.
    #[cfg(any(feature = "markdown", feature = "text", test))]
    pub(crate) fn innermost(
        mut self,
        mut bytes: Arc<[u8]>,
    ) -> Result<(Arc<[u8]>, usize), GzipRefusal> {
        while let Some(unwrapped) = self.unwrap(&bytes) {
            bytes = unwrapped?.into();
        }
        Ok((bytes, self.most.saturating_sub(self.files)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tinker_pdf_filters::{crc32, deflate};

    /// `data` as a member of a gzip file, with the header RFC 1952 2.3 has at
    /// least.
    fn member(data: &[u8]) -> Vec<u8> {
        let mut out = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 255];
        out.extend_from_slice(&deflate(data));
        out.extend_from_slice(&crc32(data).to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out
    }

    /// What an open has to unwrap that was given no limits.
    fn whole() -> Unwrapping {
        Unwrapping::under(&DocumentLimits::DEFAULT)
    }

    fn within(bytes: usize) -> Unwrapping {
        Unwrapping { bytes, ..whole() }
    }

    /// **The bytes are counted over all the members of a file and over all the files
    /// a document is wrapped in**, so that neither many small ones nor many deep ones
    /// come to more.
    #[test]
    fn what_one_open_inflates_is_bounded_over_members_and_wrappings() {
        let thousand = member(&[b'a'; 1_000]);
        let three = thousand.repeat(3);
        let read = |limit: usize, file: &[u8]| within(limit).unwrap(file).expect("a gzip file");
        assert_eq!(read(3_000, &three).map(|data| data.len()), Ok(3_000));
        assert_eq!(read(2_999, &three), Err(GzipRefusal::TooLarge));
        assert_eq!(read(1_000, &thousand).map(|data| data.len()), Ok(1_000));

        // What the outer one held is spent when the inner one is asked for.
        let twice = member(&three);
        let all = three.len() + 3_000;
        let opened = |limit: usize| within(limit).innermost(twice.clone().into());
        let read = opened(all).map(|(data, files)| (data.len(), files));
        assert_eq!(read, Ok((3_000, 2)));
        assert_eq!(opened(all - 1), Err(GzipRefusal::TooLarge));
        assert_eq!(opened(three.len() - 1), Err(GzipRefusal::TooLarge));
    }

    /// A thousand of nothing are nothing, and are read once each.
    #[test]
    fn members_that_hold_nothing_are_members() {
        let file = [member(b"").repeat(1_000), member(b"<svg/>")].concat();
        let read = whole().unwrap(&file).expect("a gzip file");
        assert_eq!(read.as_deref(), Ok(b"<svg/>".as_slice()));
    }

    #[test]
    fn what_is_no_gzip_file_is_what_it_is() {
        for bytes in [
            b"".as_slice(),
            b"%PDF-1.7",
            b"\x1f\x8b",
            b"\x1f\x8b\x07and a method RFC 1952 reserves",
        ] {
            assert!(whole().unwrap(bytes).is_none());
            let kept = whole().innermost(bytes.into());
            assert_eq!(kept, Ok((bytes.into(), 0)));
        }
    }
}
