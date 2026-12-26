//! An archive that is handed its bytes keeps them: it reads what one over lent
//! bytes does, and lends out nothing of its own.

use std::borrow::Cow;
use std::path::Path;

use tinker_pdf_archive::{rar, sevenz, tar};

/// One of the comics the facade's tests are over.
fn comic(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../tinker-pdf/tests/cbz")
        .join(name);
    std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn is_lent<E>(read: &Result<Cow<'_, [u8]>, E>) -> bool {
    matches!(read, Ok(Cow::Borrowed(_)))
}

#[test]
fn a_tar_handed_its_bytes_reads_as_one_lent_them() {
    let bytes = comic("7z-tar.cbt");
    let lent = tar::Archive::open(&bytes, &tar::Limits::DEFAULT).expect("it opens");
    let own: tar::Archive<'static> =
        tar::Archive::open(bytes.clone(), &tar::Limits::DEFAULT).expect("it opens");
    assert_eq!(own, lent);
    let mut files = 0;
    for index in 0..=lent.entries().len() {
        assert_eq!(own.read(index), lent.read(index), "{index}");
        assert!(!is_lent(&own.read(index)), "{index}");
        files += usize::from(is_lent(&lent.read(index)));
    }
    assert!(files > 0, "it holds a file");
}

#[test]
fn a_rar_handed_its_bytes_reads_as_one_lent_them() {
    let bytes = comic("winrar-rar5.cbr");
    let lent = rar::Archive::open(&bytes, &rar::Limits::DEFAULT).expect("it opens");
    let own: rar::Archive<'static> =
        rar::Archive::open(bytes.clone(), &rar::Limits::DEFAULT).expect("it opens");
    assert_eq!(own, lent);
    let mut files = 0;
    for index in 0..=lent.entries().len() {
        assert_eq!(own.read(index), lent.read(index), "{index}");
        assert!(!is_lent(&own.read(index)), "{index}");
        files += usize::from(is_lent(&lent.read(index)));
    }
    assert!(files > 0, "it holds a stored file");
}

#[test]
fn a_7z_handed_its_bytes_reads_as_one_lent_them() {
    let bytes = comic("7z-lzma2.cb7");
    let limits = sevenz::Limits::DEFAULT;
    let mut lent = sevenz::Archive::open(&bytes, &limits).expect("it opens");
    let mut own: sevenz::Archive<'static> =
        sevenz::Archive::open(bytes.clone(), &limits).expect("it opens");
    assert_eq!(own.entries(), lent.entries());
    let mut files = 0;
    for index in 0..=lent.entries().len() {
        let (kept, read) = (own.read(index), lent.read(index));
        assert_eq!(kept, read, "{index}");
        files += usize::from(read.is_ok());
    }
    assert!(files > 0, "it holds a file");
}
