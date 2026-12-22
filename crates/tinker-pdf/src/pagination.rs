//! Text that differs from page to page: page numbers, dates, the name of the
//! file.
//!
//! Feature documentation: `docs/features/editing.md`, *Text that differs from
//! page to page*.
//!
//! What stands at the top and the foot of every page is one text with what
//! differs from page to page written as a token: `Page {page} of {pages}`.
//! [`Tokens`] says what each stands for.

mod tokens;
pub use tokens::{BatesCounter, PageSet, Parity, TokenError, TokenProblem, Tokens};
