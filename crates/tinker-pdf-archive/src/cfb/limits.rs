//! Every bound the compound file reader enforces, in one place, with the numbers
//! that set it.
//!
//! There is one, for the reason [`crate::tar::limits`] gives and a second. Nothing
//! in a compound file is compressed, so a stream is no longer than the file; and no
//! two of its chains share a sector, which the reader holds each to, so all of them
//! together are no longer either, however many entries say that they are. What is
//! left is the list of the entries.

/// The most storages and streams one compound file may list.
///
/// An entry takes 128 bytes of the file, and about as many again once it is read, so
/// this holds the list to what a host can walk rather than to what memory has.
///
/// | | Entries |
/// | --- | --- |
/// | The most any fixture here spends | 16 384 (the firing test's file, and 1 001 of the rest) |
/// | A message with fifty attachments and as many recipients, of some thirty properties each | 3 100 |
/// | **This cap** | **16 384** |
///
/// The same number as [`crate::tar::limits::MAX_TAR_ENTRIES`], which every container
/// this engine reads is held to.
///
/// Reachable: 16 385 entries are 2 MB, which
/// `a_file_with_more_entries_than_the_cap_is_refused_by_name` writes.
pub const MAX_CFB_ENTRIES: usize = 16_384;
