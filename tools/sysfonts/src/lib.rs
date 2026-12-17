//! The host's system fonts, outside the engine crates: what a machine's
//! installed faces offer a document whose fonts are not embedded (ruling 11,
//! H-24; `docs/design/system-fonts.md`).
//!
//! The engine reads no font directory; a host hands it faces through
//! [`tinker_pdf::FontProvider`]. This crate is a host's: it depends on the
//! facade alone, as `xtask`'s `TOOLS` table holds every tool to, describes a
//! face through what the facade hands back about one
//! ([`tinker_pdf::describe_faces`]), and decides which face a request is
//! drawn with by [`policy`], which is pure. [`SystemFontProvider`] is the
//! provider over a machine's font directories, or the roots a caller names,
//! that answers through it.
//!
//! Feature documentation: `docs/features/fonts.md`, "System fonts".

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod policy;
pub mod provider;

pub use policy::{normalise, resolve, Normalised, Query};
pub use provider::{SkipReason, Skipped, SystemFontProvider};
