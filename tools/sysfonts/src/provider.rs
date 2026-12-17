//! The native provider (`docs/design/system-fonts.md`, "The provider"): the
//! faces a machine has installed, or those below the roots a caller names,
//! answering [`FontProvider::substitute`] through the [policy](crate::policy).
//!
//! **What it reads, and when.** Nothing at construction. The first request
//! lists the directories and describes every face of every font file below
//! them once ([`tinker_pdf::describe_faces`]), so a process that never asks
//! reads nothing. A chosen face's bytes are read when it is first chosen and
//! kept — a collection's member, or the face a WOFF container holds, written
//! out as a face of its own ([`tinker_pdf::face_of_member`]) — and each
//! distinct query's answer is kept beside them, so a document asking for
//! `Arial,Bold` on every page reads one file once. Nothing is written to
//! disk, and a face installed after the first request is not seen until a
//! new provider is made.
//!
//! **The search.** A file is read where its extension is `.ttf`, `.otf`,
//! `.ttc`, `.otc`, `.woff` or `.woff2`, in any case, and is then described
//! by its bytes, not its name. A symbolic link is followed, and a directory
//! or file reached twice by its canonical path is read once. Each
//! directory's entries are taken in the order of their names, so the search
//! runs alike on every run. It is bounded (ruling 1): directories
//! [`MAX_DEPTH`] below a root, [`MAX_FILES`] font files, [`MAX_FILE_BYTES`]
//! a file. What passes a bound is passed over and named, as is a file that
//! will not read, describes no face, or holds no face that draws a character
//! ([`SystemFontProvider::skipped`]): the policy answers no such face, which
//! would draw nothing.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::ffi::OsString;
use std::fs;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use tinker_pdf::{describe_faces, face_of_member, FaceDescription, FontProvider, FontRequest};

use crate::policy::{family_key, resolve, Query};

/// How far below a root the search reads: a directory eight below one is
/// read, and one nine below is passed over and named.
pub const MAX_DEPTH: usize = 8;

/// The most font files the search reads. The search ends at the first font
/// file past them, which it names.
pub const MAX_FILES: usize = 65_536;

/// The most bytes of one font file the search reads; a longer file is passed
/// over and named.
pub const MAX_FILE_BYTES: u64 = 256 << 20;

/// The extensions a font file is read by, compared without case.
const EXTENSIONS: [&str; 6] = ["ttf", "otf", "ttc", "otc", "woff", "woff2"];

/// A file or directory the provider passed over, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Skipped {
    /// The path, as the search reached it.
    pub path: PathBuf,
    /// Why it was passed over.
    pub reason: SkipReason,
}

/// Why a file or directory was passed over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkipReason {
    /// It would not read: the kind of the error reading it gave. A root the
    /// caller named that does not exist is named so; one of the system's
    /// directories that does not exist is not, as most machines lack some.
    Unreadable(ErrorKind),
    /// A file longer than [`MAX_FILE_BYTES`], with its length.
    TooLarge(u64),
    /// A directory more than [`MAX_DEPTH`] below its root, not entered.
    TooDeep,
    /// The first font file past [`MAX_FILES`]: the search ended there.
    TooMany,
    /// A file whose bytes describe no face: no font, or a damaged one. A
    /// face whose file no longer holds it when it is first chosen is named
    /// so too, and the query is answered again without it.
    NoFace,
    /// A file whose faces draw no character: their glyphs have no outlines,
    /// as a colour emoji face's, or their tables do not read.
    DrawsNothing,
}

/// The bounds the search keeps; the constants above, but smaller in this
/// module's tests.
#[derive(Clone, Copy, Debug)]
struct Bounds {
    depth: usize,
    files: usize,
    bytes: u64,
}

/// The bounds the provider searches under.
const BOUNDS: Bounds = Bounds {
    depth: MAX_DEPTH,
    files: MAX_FILES,
    bytes: MAX_FILE_BYTES,
};

/// The faces a machine has installed, or those below the roots a caller
/// names, as a [`FontProvider`] (`docs/design/system-fonts.md`, "The
/// provider"). Installed as any host's provider is
/// ([`tinker_pdf::OpenOptions::with_fonts`],
/// [`tinker_pdf::Document::with_fonts`]); a `bundled-fonts` build still asks
/// its own faces after it.
///
/// `Send + Sync`, as [`FontProvider`] requires: the index is built once
/// behind a lock, and what it has read and answered sits behind a mutex.
pub struct SystemFontProvider {
    /// The roots the caller named; none for the system's directories.
    roots: Vec<PathBuf>,
    bounds: Bounds,
    index: OnceLock<Index>,
    kept: Mutex<Kept>,
}

/// What the first request found.
struct Index {
    /// Every face, ordered by family as names are compared, then by the
    /// path of its file, then by its member.
    faces: Vec<FaceDescription>,
    /// The file each face is in, an index into `files`.
    file: Vec<usize>,
    /// The font files the search read, as it reached them.
    files: Vec<PathBuf>,
    /// What the search passed over.
    skipped: Vec<Skipped>,
}

/// What the provider has read and answered since.
#[derive(Default)]
struct Kept {
    /// Each chosen face's bytes, by its place in the index.
    faces: HashMap<usize, Arc<Vec<u8>>>,
    /// Each distinct query's answer: the face's place in the index, or none.
    answers: HashMap<Query, Option<usize>>,
    /// The faces whose file did not hold them when they were chosen.
    dropped: BTreeSet<usize>,
    /// Those files, each named once.
    skipped: Vec<Skipped>,
}

impl SystemFontProvider {
    /// A provider over the font files below `roots`, or, given none, below
    /// the running system's font directories ([`system_directories`]).
    /// Nothing is read until the first request.
    #[must_use]
    pub fn new(roots: Vec<PathBuf>) -> SystemFontProvider {
        SystemFontProvider::bounded(roots, BOUNDS)
    }

    /// [`SystemFontProvider::new`] under `bounds`.
    fn bounded(roots: Vec<PathBuf>, bounds: Bounds) -> SystemFontProvider {
        SystemFontProvider {
            roots,
            bounds,
            index: OnceLock::new(),
            kept: Mutex::new(Kept::default()),
        }
    }

    /// The face [`policy::resolve`](crate::policy::resolve) answers `query`
    /// with among the faces found, as a face of its own: a lone face's file
    /// as it is, and a collection's member or a WOFF container's face written
    /// out. `None` where the policy answers none. The first call searches;
    /// a face's bytes are read the first time it is chosen, and each
    /// distinct query's answer is kept.
    #[must_use]
    pub fn answer(&self, query: &Query) -> Option<Arc<Vec<u8>>> {
        let index = self.index();
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        let at = match kept.answers.get(query) {
            Some(answer) => *answer,
            None => {
                let answer = kept.choose(query, index, self.bounds);
                kept.answers.insert(query.clone(), answer);
                answer
            }
        };
        at.and_then(|at| kept.faces.get(&at).cloned())
    }

    /// Each file and directory passed over, and why: those the search passed
    /// over, in the order it reached them, then each file that no longer
    /// held a face when the face was chosen. Searches, if no request has.
    #[must_use]
    pub fn skipped(&self) -> Vec<Skipped> {
        let index = self.index();
        let kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        index.skipped.iter().chain(&kept.skipped).cloned().collect()
    }

    /// The index, built by the first caller.
    fn index(&self) -> &Index {
        self.index.get_or_init(|| {
            if self.roots.is_empty() {
                Index::build(&system_directories(), false, self.bounds)
            } else {
                Index::build(&self.roots, true, self.bounds)
            }
        })
    }
}

impl FontProvider for SystemFontProvider {
    /// [`SystemFontProvider::answer`] for what the request says
    /// ([`Query::of`]).
    fn substitute(&self, request: &FontRequest) -> Option<Arc<Vec<u8>>> {
        self.answer(&Query::of(request))
    }
}

impl std::fmt::Debug for SystemFontProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SystemFontProvider")
            .field("roots", &self.roots)
            .field("searched", &self.index.get().is_some())
            .finish_non_exhaustive()
    }
}

impl Kept {
    /// The face `query` is answered with, its bytes read and kept: the
    /// policy's answer over the faces not dropped, and where that face's
    /// file no longer holds it, the face dropped, its file named and the
    /// policy asked again.
    fn choose(&mut self, query: &Query, index: &Index, bounds: Bounds) -> Option<usize> {
        loop {
            let at = self.resolve(query, index)?;
            if self.faces.contains_key(&at) {
                return Some(at);
            }
            match read_face(index, at, bounds) {
                Ok(bytes) => {
                    self.faces.insert(at, Arc::new(bytes));
                    return Some(at);
                }
                Err(reason) => {
                    self.dropped.insert(at);
                    let skipped = Skipped {
                        path: index.files[index.file[at]].clone(),
                        reason,
                    };
                    if !self.skipped.contains(&skipped) {
                        self.skipped.push(skipped);
                    }
                }
            }
        }
    }

    /// The policy's answer over the faces not dropped, as a place in the
    /// index. Dropping a face keeps the others' order, so a tie breaks as
    /// it did.
    fn resolve(&self, query: &Query, index: &Index) -> Option<usize> {
        if self.dropped.is_empty() {
            return resolve(query, &index.faces);
        }
        let places: Vec<usize> = (0..index.faces.len())
            .filter(|at| !self.dropped.contains(at))
            .collect();
        let faces: Vec<FaceDescription> =
            places.iter().map(|&at| index.faces[at].clone()).collect();
        resolve(query, &faces).map(|chosen| places[chosen])
    }
}

/// The bytes of the face at `at`: its file as it is for a lone face, and the
/// member written out for a collection's member or a WOFF container's face.
fn read_face(index: &Index, at: usize, bounds: Bounds) -> Result<Vec<u8>, SkipReason> {
    let bytes = read(&index.files[index.file[at]], bounds.bytes)?;
    let member = index.faces[at].index;
    let container = [b"ttcf", b"wOFF", b"wOF2"]
        .iter()
        .any(|magic| bytes.starts_with(*magic));
    if container {
        face_of_member(&bytes, member).ok_or(SkipReason::NoFace)
    } else if member == 0 {
        Ok(bytes)
    } else {
        Err(SkipReason::NoFace)
    }
}

/// A file's bytes, at most `most` of them.
fn read(path: &Path, most: u64) -> Result<Vec<u8>, SkipReason> {
    let unreadable = |error: std::io::Error| SkipReason::Unreadable(error.kind());
    let file = fs::File::open(path).map_err(unreadable)?;
    let length = file.metadata().map_err(unreadable)?.len();
    if length > most {
        return Err(SkipReason::TooLarge(length));
    }
    let mut bytes = Vec::with_capacity(usize::try_from(length).unwrap_or(0));
    file.take(most.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(unreadable)?;
    let read = bytes.len() as u64;
    if read > most {
        return Err(SkipReason::TooLarge(read));
    }
    Ok(bytes)
}

impl Index {
    /// Every face of every font file below `roots`, described and ordered;
    /// `named` when the caller named the roots, so that one missing is
    /// named too.
    fn build(roots: &[PathBuf], named: bool, bounds: Bounds) -> Index {
        let mut search = Search {
            bounds,
            directories: HashSet::new(),
            seen: HashSet::new(),
            files: Vec::new(),
            skipped: Vec::new(),
            ended: false,
        };
        for root in roots {
            search.root(root, named);
        }
        let Search {
            files, mut skipped, ..
        } = search;

        let mut found: Vec<(String, usize, FaceDescription)> = Vec::new();
        for (file, path) in files.iter().enumerate() {
            match read(path, bounds.bytes) {
                Ok(bytes) => {
                    let faces = describe_faces(&bytes);
                    let described = !faces.is_empty();
                    let drawing: Vec<FaceDescription> = faces
                        .into_iter()
                        .filter(|face| !face.drawn.is_empty())
                        .collect();
                    if drawing.is_empty() {
                        skipped.push(Skipped {
                            path: path.clone(),
                            reason: if described {
                                SkipReason::DrawsNothing
                            } else {
                                SkipReason::NoFace
                            },
                        });
                    }
                    found.extend(
                        drawing
                            .into_iter()
                            .map(|face| (family_key(&face), file, face)),
                    );
                }
                Err(reason) => skipped.push(Skipped {
                    path: path.clone(),
                    reason,
                }),
            }
        }
        found.sort_by(|a, b| {
            a.0.cmp(&b.0)
                .then_with(|| files[a.1].cmp(&files[b.1]))
                .then(a.2.index.cmp(&b.2.index))
        });

        let mut faces = Vec::with_capacity(found.len());
        let mut file = Vec::with_capacity(found.len());
        for (_, at, face) in found {
            faces.push(face);
            file.push(at);
        }
        Index {
            faces,
            file,
            files,
            skipped,
        }
    }
}

/// The search below the roots: the font files it reaches and what it passes
/// over.
struct Search {
    bounds: Bounds,
    /// The directories read, by canonical path.
    directories: HashSet<PathBuf>,
    /// The font files taken, by canonical path.
    seen: HashSet<PathBuf>,
    /// The font files taken, as the search reached them, in that order.
    files: Vec<PathBuf>,
    skipped: Vec<Skipped>,
    /// Whether the file bound was passed, which ends the search.
    ended: bool,
}

impl Search {
    /// Passes over `path` for `reason`, naming it.
    fn skip(&mut self, path: &Path, reason: SkipReason) {
        self.skipped.push(Skipped {
            path: path.to_path_buf(),
            reason,
        });
    }

    /// A root: a directory searched, or a file the caller named, read
    /// whatever its extension. One that does not exist is named only where
    /// the caller named it.
    fn root(&mut self, root: &Path, named: bool) {
        match fs::metadata(root) {
            Ok(meta) if meta.is_dir() => {
                if self.directories.insert(canonical(root)) {
                    self.directory(root, 0);
                }
            }
            Ok(_) => self.file(root),
            Err(error) if error.kind() == ErrorKind::NotFound && !named => {}
            Err(error) => self.skip(root, SkipReason::Unreadable(error.kind())),
        }
    }

    /// The directory `dir`, `depth` below its root and not read before: its
    /// font files taken and its directories searched, in the order of their
    /// names.
    fn directory(&mut self, dir: &Path, depth: usize) {
        let entries = match fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(error) => return self.skip(dir, SkipReason::Unreadable(error.kind())),
        };
        let mut paths = Vec::new();
        for entry in entries {
            match entry {
                Ok(entry) => paths.push(entry.path()),
                Err(error) => self.skip(dir, SkipReason::Unreadable(error.kind())),
            }
        }
        paths.sort();
        for path in paths {
            if self.ended {
                return;
            }
            match fs::metadata(&path) {
                Ok(meta) if meta.is_dir() => {
                    let canonical = canonical(&path);
                    if self.directories.contains(&canonical) {
                        continue;
                    }
                    if depth >= self.bounds.depth {
                        self.skip(&path, SkipReason::TooDeep);
                        continue;
                    }
                    self.directories.insert(canonical);
                    self.directory(&path, depth + 1);
                }
                Ok(_) => {
                    if is_font(&path) {
                        self.file(&path);
                    }
                }
                // A link to nothing, or an entry gone since the listing: a
                // font file by its name is named.
                Err(error) => {
                    if is_font(&path) {
                        self.skip(&path, SkipReason::Unreadable(error.kind()));
                    }
                }
            }
        }
    }

    /// The font file `path`, taken unless it was before or the file bound
    /// is reached, which ends the search.
    fn file(&mut self, path: &Path) {
        let canonical = canonical(path);
        if self.seen.contains(&canonical) {
            return;
        }
        if self.files.len() >= self.bounds.files {
            self.ended = true;
            return self.skip(path, SkipReason::TooMany);
        }
        self.seen.insert(canonical);
        self.files.push(path.to_path_buf());
    }
}

/// `path`'s canonical form, or `path` itself where it has none.
fn canonical(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Whether `path` names a font file by its extension.
fn is_font(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            EXTENSIONS
                .iter()
                .any(|known| extension.eq_ignore_ascii_case(known))
        })
}

/// The systems whose font directories the provider knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum System {
    Windows,
    MacOs,
    /// Linux and the other freedesktop systems.
    Freedesktop,
    Android,
    /// Any other, `wasm32-wasip1` among them: none.
    Other,
}

/// The system this was built for.
fn running() -> System {
    if cfg!(windows) {
        System::Windows
    } else if cfg!(target_os = "macos") {
        System::MacOs
    } else if cfg!(target_os = "android") {
        System::Android
    } else if cfg!(all(unix, not(target_vendor = "apple"))) {
        System::Freedesktop
    } else {
        System::Other
    }
}

/// The running system's font directories (`docs/design/system-fonts.md`,
/// "The directories read"), as its environment names them; those a
/// provider over no roots searches.
///
/// - Windows: `%SystemRoot%\Fonts` (`C:\Windows\Fonts` where the variable
///   is unset), and the user's `%LOCALAPPDATA%\Microsoft\Windows\Fonts`.
/// - macOS: `/System/Library/Fonts`, `/Library/Fonts` and `~/Library/Fonts`.
/// - Linux and the other freedesktop systems: `$XDG_DATA_HOME/fonts`
///   (`~/.local/share/fonts` where unset), `~/.fonts`, and `fonts` under each
///   of `$XDG_DATA_DIRS` (`/usr/local/share` and `/usr/share` where unset).
/// - Android: `/system/fonts`.
/// - Any other, `wasm32-wasip1` among them: none.
///
/// A variable set to nothing is unset, and an XDG directory that is not an
/// absolute path is passed over, as the XDG Base Directory specification
/// reads them; `$XDG_DATA_DIRS` is split at its colons.
#[must_use]
pub fn system_directories() -> Vec<PathBuf> {
    directories(running(), &|name| std::env::var_os(name))
}

/// The font directories of `system` in the environment `var` reads.
fn directories(system: System, var: &dyn Fn(&str) -> Option<OsString>) -> Vec<PathBuf> {
    let set = |name: &str| var(name).filter(|value| !value.is_empty());
    let home = set("HOME").map(PathBuf::from);
    match system {
        System::Windows => {
            let root =
                set("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
            let mut directories = vec![root.join("Fonts")];
            if let Some(local) = set("LOCALAPPDATA") {
                directories.push(PathBuf::from(local).join(r"Microsoft\Windows\Fonts"));
            }
            directories
        }
        System::MacOs => {
            let mut directories = vec![
                PathBuf::from("/System/Library/Fonts"),
                PathBuf::from("/Library/Fonts"),
            ];
            directories.extend(home.map(|home| home.join("Library/Fonts")));
            directories
        }
        System::Freedesktop => {
            // Absolute: from the root, which a freedesktop path names with
            // its leading slash.
            let absolute = |path: PathBuf| path.has_root().then_some(path);
            let mut directories = Vec::new();
            let data_home = set("XDG_DATA_HOME")
                .map(PathBuf::from)
                .and_then(absolute)
                .or_else(|| home.as_ref().map(|home| home.join(".local/share")));
            directories.extend(data_home.map(|data| data.join("fonts")));
            directories.extend(home.map(|home| home.join(".fonts")));
            let data_dirs = set("XDG_DATA_DIRS")
                .unwrap_or_else(|| OsString::from("/usr/local/share:/usr/share"));
            let data_dirs: Vec<PathBuf> = match data_dirs.to_str() {
                Some(text) => text.split(':').map(PathBuf::from).collect(),
                // Not UTF-8: split as the host splits a path list, which on
                // a freedesktop system is at its colons too.
                None => std::env::split_paths(&data_dirs).collect(),
            };
            directories.extend(
                data_dirs
                    .into_iter()
                    .filter_map(absolute)
                    .map(|data| data.join("fonts")),
            );
            directories
        }
        System::Android => vec![PathBuf::from("/system/fonts")],
        System::Other => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh directory under the system's temporary one, for `name`.
    fn fresh(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "tinker-pdf-sysfonts-unit-{name}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("the root is made");
        root
    }

    /// `path`, its directories made, holding `bytes`.
    fn write(path: &Path, bytes: &[u8]) {
        fs::create_dir_all(path.parent().expect("a parent")).expect("the directory is made");
        fs::write(path, bytes).expect("the file is written");
    }

    /// An environment holding `pairs`, names to values.
    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<OsString> {
        let pairs: Vec<(String, OsString)> = pairs
            .iter()
            .map(|(name, value)| ((*name).to_string(), OsString::from(value)))
            .collect();
        move |name| {
            pairs
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.clone())
        }
    }

    /// What a provider over `root` under `bounds` passed over.
    fn skipped(root: &Path, bounds: Bounds) -> Vec<Skipped> {
        SystemFontProvider::bounded(vec![root.to_path_buf()], bounds).skipped()
    }

    /// **Each bound passes over what passes it, and names it** (ruling 1): a
    /// directory past the depth is not entered, the search ends at the first
    /// font file past the count, and a file past the length is not read; a
    /// file inside every bound that is no font is named for describing no
    /// face, and a file whose name is no font's is not read at all.
    #[test]
    fn each_bound_passes_over_what_passes_it_and_names_it() {
        const LONGER: &[u8] = b"no font, and longer";
        let root = fresh("bounds");
        write(&root.join("a/b/c.ttf"), b"no font");
        write(&root.join("a/b/d/e.ttf"), b"no font");
        write(&root.join("f.OTF"), LONGER);
        write(&root.join("notes.txt"), b"no font by its name");
        let bounds = Bounds {
            depth: 2,
            files: 8,
            bytes: 1024,
        };
        assert_eq!(
            skipped(&root, bounds),
            vec![
                Skipped {
                    path: root.join("a/b/d"),
                    reason: SkipReason::TooDeep,
                },
                Skipped {
                    path: root.join("a/b/c.ttf"),
                    reason: SkipReason::NoFace,
                },
                Skipped {
                    path: root.join("f.OTF"),
                    reason: SkipReason::NoFace,
                },
            ]
        );
        assert_eq!(
            skipped(&root, Bounds { files: 1, ..bounds }),
            vec![
                Skipped {
                    path: root.join("a/b/d"),
                    reason: SkipReason::TooDeep,
                },
                Skipped {
                    path: root.join("f.OTF"),
                    reason: SkipReason::TooMany,
                },
                Skipped {
                    path: root.join("a/b/c.ttf"),
                    reason: SkipReason::NoFace,
                },
            ],
            "the search ends at the file past the count"
        );
        assert_eq!(
            skipped(
                &root,
                Bounds {
                    bytes: 10,
                    ..bounds
                }
            ),
            vec![
                Skipped {
                    path: root.join("a/b/d"),
                    reason: SkipReason::TooDeep,
                },
                Skipped {
                    path: root.join("a/b/c.ttf"),
                    reason: SkipReason::NoFace,
                },
                Skipped {
                    path: root.join("f.OTF"),
                    reason: SkipReason::TooLarge(LONGER.len() as u64),
                },
            ]
        );
        let _ = fs::remove_dir_all(&root);
    }

    /// **A directory reached twice is read once**: a link back to the root
    /// is not followed into it again, and a root named twice, or a link to a
    /// file already taken, adds nothing. A root the caller named that does
    /// not exist is named.
    #[cfg(unix)]
    #[test]
    fn a_directory_reached_twice_is_read_once() {
        let root = fresh("links");
        write(&root.join("a/c.ttf"), b"no font");
        std::os::unix::fs::symlink(&root, root.join("a/again")).expect("a link to the root");
        std::os::unix::fs::symlink(root.join("a/c.ttf"), root.join("b.ttf"))
            .expect("a link to a file");
        let missing = root.join("missing");
        let provider = SystemFontProvider::new(vec![root.clone(), root.clone(), missing.clone()]);
        assert_eq!(
            provider.skipped(),
            vec![
                Skipped {
                    path: missing,
                    reason: SkipReason::Unreadable(ErrorKind::NotFound),
                },
                Skipped {
                    path: root.join("a/c.ttf"),
                    reason: SkipReason::NoFace,
                },
            ]
        );
        let _ = fs::remove_dir_all(&root);
    }

    /// **The directories read** are each system's, as its environment names
    /// them: a variable unset or empty takes its default, and an XDG
    /// directory that is not absolute is passed over.
    #[test]
    fn each_system_reads_its_own_directories() {
        let paths = |list: &[&str]| list.iter().map(PathBuf::from).collect::<Vec<_>>();

        assert_eq!(
            directories(System::Windows, &env(&[])),
            vec![PathBuf::from(r"C:\Windows").join("Fonts")]
        );
        assert_eq!(
            directories(
                System::Windows,
                &env(&[("SystemRoot", r"D:\Win"), ("LOCALAPPDATA", r"E:\Local")])
            ),
            vec![
                PathBuf::from(r"D:\Win").join("Fonts"),
                PathBuf::from(r"E:\Local").join(r"Microsoft\Windows\Fonts"),
            ]
        );
        assert_eq!(
            directories(System::MacOs, &env(&[("HOME", "/Users/u")])),
            paths(&[
                "/System/Library/Fonts",
                "/Library/Fonts",
                "/Users/u/Library/Fonts"
            ])
        );
        assert_eq!(
            directories(System::MacOs, &env(&[("HOME", "")])),
            paths(&["/System/Library/Fonts", "/Library/Fonts"]),
            "an empty variable is unset"
        );
        assert_eq!(
            directories(System::Freedesktop, &env(&[("HOME", "/home/u")])),
            paths(&[
                "/home/u/.local/share/fonts",
                "/home/u/.fonts",
                "/usr/local/share/fonts",
                "/usr/share/fonts"
            ])
        );
        assert_eq!(
            directories(
                System::Freedesktop,
                &env(&[
                    ("HOME", "/home/u"),
                    ("XDG_DATA_HOME", "/data"),
                    ("XDG_DATA_DIRS", "/opt/share:relative:/srv/share"),
                ])
            ),
            paths(&[
                "/data/fonts",
                "/home/u/.fonts",
                "/opt/share/fonts",
                "/srv/share/fonts"
            ])
        );
        assert_eq!(
            directories(
                System::Freedesktop,
                &env(&[("HOME", "/home/u"), ("XDG_DATA_HOME", "data")])
            ),
            paths(&[
                "/home/u/.local/share/fonts",
                "/home/u/.fonts",
                "/usr/local/share/fonts",
                "/usr/share/fonts"
            ]),
            "a relative XDG_DATA_HOME is passed over"
        );
        assert_eq!(
            directories(System::Android, &env(&[])),
            paths(&["/system/fonts"])
        );
        assert_eq!(directories(System::Other, &env(&[])), Vec::<PathBuf>::new());
    }
}
