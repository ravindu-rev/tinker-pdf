//! Where this command's tests write their files: beside the test program, so that two
//! checkouts tested at once have directories of their own.

use std::path::PathBuf;

/// The tests' directory `name`, with whatever an earlier run left in it.
pub(crate) fn directory(name: &str) -> PathBuf {
    let program = std::env::current_exe().expect("the test program's path");
    let dir = program.with_extension("scratch").join(name);
    std::fs::create_dir_all(&dir).expect("a scratch directory");
    dir
}

/// The tests' directory `name`, empty: a file left by an earlier run would make "the
/// page after the failure was written" true for the wrong reason.
pub(crate) fn empty(name: &str) -> String {
    let _ = std::fs::remove_dir_all(directory(name));
    directory(name).to_string_lossy().replace('\\', "/")
}
