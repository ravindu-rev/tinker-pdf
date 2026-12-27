//! Portfolios (12.3.5): a document that is shown as a collection of the files attached to
//! it, in folders, with what is listed of each.
//!
//! [`Document::portfolio`](crate::Document::portfolio) reads what one says of the whole
//! and [`Document::portfolio_files`](crate::Document::portfolio_files) its files. A file
//! is in a folder by the name it is attached under, [`PortfolioFolder::file_name`].
//!
//! [`DocumentEditor::set_portfolio`](crate::DocumentEditor::set_portfolio) makes a
//! document one or changes the one it is,
//! [`DocumentEditor::set_portfolio_details`](crate::DocumentEditor::set_portfolio_details)
//! says what is listed of a file, and
//! [`DocumentEditor::move_portfolio_file`](crate::DocumentEditor::move_portfolio_file)
//! puts it in another folder. A file comes in and goes as any attached file does.
//!
//! [`paths`] says where the files go in a directory that they are written into:
//!
//! ```
//! # use tinker_pdf::portfolio::{Portfolio, PortfolioFolder};
//! # use tinker_pdf::{Document, DocumentBuilder, EmbeddedFile};
//! # let mut builder = DocumentBuilder::new();
//! # builder.add_page(200.0, 100.0, |_| {});
//! # let mut editor = Document::open(builder.finish())?.editor();
//! # let letters = PortfolioFolder { id: Some(1), ..PortfolioFolder::new("Letters") };
//! # let root = PortfolioFolder { folders: vec![letters], ..PortfolioFolder::new("All") };
//! # editor.set_portfolio(Some(&Portfolio { folders: Some(root), ..Portfolio::default() }))?;
//! # for (folder, name) in [(0, "terms.pdf"), (1, "../../to-ada.txt")] {
//! #     let data = b"Dear Ada".to_vec();
//! #     let filename = name.to_string();
//! #     let name = PortfolioFolder::file_name(folder, name);
//! #     editor.attach_file(&EmbeddedFile { name, filename, data, ..EmbeddedFile::default() })?;
//! # }
//! # let document = Document::open(editor.save(&Default::default()))?;
//! let files = document.portfolio_files();
//! let mut written = std::collections::BTreeMap::new();
//! for (file, path) in files.iter().zip(tinker_pdf::portfolio::paths(&files)) {
//!     if let Some(stream) = file.file.stream {
//!         written.insert(path, document.embedded_file_data(stream)?.data);
//!     }
//! }
//! // One is called `../../to-ada.txt`, and is written into its own folder all the same.
//! assert_eq!(written.keys().collect::<Vec<_>>(), ["Letters/to-ada.txt", "terms.pdf"]);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! Feature documentation: `docs/features/document-model.md` and, for writing one,
//! `docs/features/editing.md`, *Portfolios*.

pub use tinker_pdf_cos::collection::{
    Portfolio, PortfolioDetail, PortfolioField, PortfolioFieldKind, PortfolioFile, PortfolioFolder,
    PortfolioSort, PortfolioValue, PortfolioView,
};
pub use tinker_pdf_cos::PortfolioError;

use std::collections::HashMap;

use crate::split::{file_name, Names};

/// Where `files` go in a directory that they are written into, each under its folders: for
/// each its path from there, the names of the folders and its own with a `/` between them.
///
/// What a document calls a folder or a file is any text at all, and each part of a path is
/// made of that as a name that a file can have on every system. None leads anywhere else,
/// as `..`, the letter of a drive or a whole path would; none is a device's; and none
/// begins with a full stop, by which some systems hide a file. A file is called what its
/// specification calls it ([`Attachment::filename`]), by the last part where that is a
/// path, and has its extension however long its name is.
///
/// No two of the files have one path, and none has that of a folder, also where a system
/// passes over capitals and accents: one that comes later has a number, and a file one
/// where a folder is called as it is.
///
/// [`Attachment::filename`]: tinker_pdf_cos::outline::Attachment::filename
#[must_use]
pub fn paths(files: &[PortfolioFile]) -> Vec<String> {
    let mut directories = vec![Directory::default()];
    // The folders by the one they are in and what the document calls them.
    let mut known: HashMap<(usize, &str), usize> = HashMap::new();
    let mut places = Vec::with_capacity(files.len());
    for file in files {
        let mut at = 0;
        for folder in &file.path {
            let next = directories.len();
            let inner = *known.entry((at, folder)).or_insert(next);
            if inner == next {
                let called = file_name(folder).unwrap_or_else(|| "folder".to_owned());
                let above = directories.get_mut(at);
                let called = above.map_or_else(String::new, |above| above.names.give(&called));
                directories.push(Directory {
                    place: Some((at, called)),
                    names: Names::default(),
                });
            }
            at = inner;
        }
        places.push(at);
    }
    let mut paths = Vec::with_capacity(files.len());
    for (file, mut at) in files.iter().zip(places) {
        let (name, extension) = called(&file.file.filename);
        let directory = directories.get_mut(at);
        let name = directory.map_or_else(String::new, |directory| {
            directory.names.give_before(&name, &extension)
        });
        let mut parts = vec![name.as_str()];
        let place = |at: usize| directories.get(at)?.place.as_ref();
        while let Some((above, folder)) = place(at) {
            parts.push(folder);
            at = *above;
        }
        parts.reverse();
        paths.push(parts.join("/"));
    }
    paths
}

/// A directory that [`paths`] puts files in.
#[derive(Default)]
struct Directory {
    /// The one that it is in and what it is called there, but for the first.
    place: Option<(usize, String)>,
    names: Names,
}

/// The most bytes that an extension has, its full stop among them; what is longer is none.
const LONGEST_EXTENSION: usize = 16;

/// What a file that a document calls `name` can be called, and the extension it keeps.
fn called(name: &str) -> (String, String) {
    // It may be a path (7.11.2).
    let last = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let dot = last.rfind('.').filter(|dot| *dot > 0);
    let dot = dot.filter(|dot| last.len() - dot <= LONGEST_EXTENSION);
    let (name, extension) = last.split_at(dot.unwrap_or(last.len()));
    let name = file_name(name).unwrap_or_else(|| "attachment".to_owned());
    // Its full stop is one that a name may not begin with.
    let extension = file_name(&format!("_{extension}")).unwrap_or_default();
    let extension = extension.strip_prefix('_').unwrap_or_default();
    (name, extension.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tinker_pdf_cos::outline::Attachment;

    /// A file called `filename` that is in the folders `path`.
    fn file(path: &[&str], filename: &str) -> PortfolioFile {
        PortfolioFile {
            file: Attachment {
                name: String::new(),
                filename: filename.to_owned(),
                description: None,
                stream: None,
                size: None,
            },
            folder: None,
            path: path.iter().map(|&name| name.to_owned()).collect(),
            name: filename.to_owned(),
            details: Vec::new(),
        }
    }

    /// Every part of a path is a name that a file can have anywhere, and no two are one.
    #[test]
    fn a_path_leads_to_one_file_and_nowhere_else() {
        let long = "n".repeat(300);
        let cut = "n".repeat(120);
        let files: Vec<(PortfolioFile, String)> = [
            (file(&[], "notes.txt"), "notes.txt"),
            (file(&[], "Notes.TXT"), "Notes (2).TXT"),
            (file(&["Sea", "2024"], "tide.csv"), "Sea/2024/tide.csv"),
            (file(&["Sea"], "tide.csv"), "Sea/tide.csv"),
            // Called as a folder is that comes after it.
            (file(&["Sea"], "2025"), "Sea/2025 (2)"),
            (file(&["Sea", "2025"], "a"), "Sea/2025/a"),
            // Two folders whose names a system takes for one, and two that are one here.
            (file(&["SEA"], "tide.csv"), "SEA (2)/tide.csv"),
            (file(&["a:b"], "1"), "a_b/1"),
            (file(&["a?b"], "1"), "a_b (2)/1"),
            // What leads elsewhere.
            (file(&["..", ".."], "up.txt"), "folder/folder/up.txt"),
            (file(&["../.."], "../../up.txt"), "_/up.txt"),
            (file(&["/etc"], "/etc/up.txt"), "_etc/up.txt"),
            (file(&["C:"], "C:\\temp\\up.txt"), "C_/up.txt"),
            (file(&["C:\\"], "C:up.txt"), "C__/C_up.txt"),
            (file(&["", "a"], ""), "folder (2)/a/attachment"),
            (file(&["nul"], "nul.tar.gz"), "_nul/_nul.tar.gz"),
            (file(&["Com1"], "aux .txt"), "_Com1/_aux.txt"),
            (file(&[".ssh"], ".profile"), "ssh/profile"),
            (file(&["end. "], "end.. "), "end/end"),
            (
                file(&["line\nend"], "a\u{202e}gpj.exe"),
                "line end/agpj.exe",
            ),
            (file(&["é"], "é"), "é/é"),
            (file(&["e\u{301}"], "x.:"), "e\u{301} (2)/x._"),
            (
                file(&[&long], &format!("{long}.tar.gz")),
                format!("{cut}/{cut}.gz").as_str(),
            ),
            (
                file(&[], &format!("a.{long}")),
                format!("a.{}", &cut[2..]).as_str(),
            ),
        ]
        .map(|(file, path)| (file, path.to_owned()))
        .into();
        let (files, expected): (Vec<_>, Vec<_>) = files.into_iter().unzip();
        assert_eq!(paths(&files), expected);
        assert!(paths(&[]).is_empty());
    }

    /// Files without number that have one name each have a path of their own, and a folder
    /// further down than any document has one is no harder.
    #[test]
    fn a_path_is_as_long_as_its_folders_are_deep() {
        let deep = vec!["a"; 5000];
        let files = [file(&deep, "x"), file(&deep, "x")];
        let above = "a/".repeat(5000);
        assert_eq!(
            paths(&files),
            [format!("{above}x"), format!("{above}x (2)")]
        );

        let same = vec![file(&["a"], "x.txt"); 3000];
        let paths = paths(&same);
        assert_eq!(paths[2999], "a/x (3000).txt");
        let apart: std::collections::HashSet<&String> = paths.iter().collect();
        assert_eq!(apart.len(), same.len());
    }
}
