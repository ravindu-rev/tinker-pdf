//! Portfolios (12.3.5): a document that is shown as a collection of the files attached to
//! it, in folders, with what is listed of each.
//!
//! [`Document::portfolio`](crate::Document::portfolio) reads what one says of the whole
//! and [`Document::portfolio_files`](crate::Document::portfolio_files) its files. A file
//! is in a folder by the name it is attached under, [`PortfolioFolder::file_name`].
//!
//! Feature documentation: `docs/features/document-model.md` and, for writing one,
//! `docs/features/editing.md`, *Portfolios*.

pub use tinker_pdf_cos::collection::{
    Portfolio, PortfolioDetail, PortfolioField, PortfolioFieldKind, PortfolioFile, PortfolioFolder,
    PortfolioSort, PortfolioValue, PortfolioView,
};
