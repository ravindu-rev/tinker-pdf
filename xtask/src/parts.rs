//! What each part of the engine brings to a build (`docs/architecture.md`, "What a build leaves
//! out"): the facade's Cargo features that turn a part on, and the crates of this workspace
//! that a build has for each and that the PDF build has not.
//!
//! Nothing else would catch a crate that comes back. A dependency that is no longer optional,
//! or a part that turns on another, compiles and passes every test, and all that says so is
//! that the build a host takes for its size is larger. So the graph that cargo makes of the PDF
//! build, of each part by itself and of all of them is held to this table.

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

/// The facade's parts, each by its feature, with the crates it brings: those that a build with
/// that part and what it turns on has beyond the PDF build.
pub const PARTS: &[(&str, &[&str])] = &[
    ("comics", &["tinker-pdf-archive"]),
    (
        "epub",
        &["tinker-pdf-css", "tinker-pdf-layout", "tinker-pdf-svg"],
    ),
    ("fb2", &["tinker-pdf-css", "tinker-pdf-layout"]),
    ("html", &["tinker-pdf-css", "tinker-pdf-layout"]),
    ("images", &[]),
    ("mail", &["tinker-pdf-css", "tinker-pdf-layout"]),
    ("markdown", &["tinker-pdf-css", "tinker-pdf-layout"]),
    ("mobi", &[]),
    ("ocr", &[]),
    ("ofd", &[]),
    ("scripts", &[]),
    ("signing", &[]),
    (
        "svg",
        &["tinker-pdf-css", "tinker-pdf-layout", "tinker-pdf-svg"],
    ),
    ("text", &["tinker-pdf-css", "tinker-pdf-layout"]),
    ("xps", &[]),
];

/// The feature that turns on every part.
const ALL: &str = "full";

/// Holds the facade's builds to [`PARTS`].
pub fn check(root: &Path) -> Result<(), Vec<String>> {
    let path = root.join("crates").join("tinker-pdf").join("Cargo.toml");
    let manifest = std::fs::read_to_string(&path)
        .map_err(|e| vec![format!("cannot read {}: {e}", path.display())])?;
    let problems = problems(PARTS, &turned_on_by(&manifest, ALL), |features| {
        crates_of(root, features)
    });
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems)
    }
}

/// What is wrong with a table of the parts, where the features `full` are those that turn all
/// of them on and `crates` says what crates a build of some features has.
fn problems(
    parts: &[(&str, &[&str])],
    full: &[String],
    crates: impl Fn(&str) -> Result<BTreeSet<String>, String>,
) -> Vec<String> {
    let mut out = Vec::new();
    for (part, _) in parts {
        if !full.iter().any(|name| name == part) {
            out.push(format!(
                "`{ALL}` does not turn on `{part}`, which is a part of the facade: the default \
                 build would be without it"
            ));
        }
    }
    for name in full {
        if !parts.iter().any(|(part, _)| part == name) {
            out.push(format!(
                "`{ALL}` turns on `{name}`, which has no row in xtask/src/parts.rs that says \
                 what crates it brings"
            ));
        }
    }

    let pdf = match crates("") {
        Ok(pdf) => pdf,
        Err(why) => return vec![why],
    };
    let mut brought = BTreeSet::new();
    for (part, brings) in parts {
        for name in *brings {
            brought.insert((*name).to_string());
            if pdf.contains(*name) {
                out.push(format!(
                    "the PDF build has {name}, which is `{part}`'s: a crate that a part brings \
                     is an optional dependency, and nothing of the PDF build turns it on"
                ));
            }
        }
    }
    let mut hold = |build: &str, features: &str, expected: BTreeSet<String>| match crates(features)
    {
        Ok(found) => {
            let found: BTreeSet<String> = found.difference(&pdf).cloned().collect();
            for name in found.difference(&expected) {
                out.push(format!(
                    "{build} brings {name}, which its row does not name"
                ));
            }
            for name in expected.difference(&found) {
                if !pdf.contains(name) {
                    out.push(format!(
                        "{build} does not bring {name}, which its row names"
                    ));
                }
            }
        }
        Err(why) => out.push(why),
    };
    for (part, brings) in parts {
        let brings = brings.iter().map(|name| (*name).to_string()).collect();
        hold(&format!("`{part}`"), part, brings);
    }
    hold(&format!("`{ALL}`"), ALL, brought);
    out
}

/// The features that `feature` turns on, out of a manifest's `[features]`.
fn turned_on_by(manifest: &str, feature: &str) -> Vec<String> {
    let start = format!("\n{feature} = [");
    let Some((_, list)) = manifest.split_once(&start) else {
        return Vec::new();
    };
    let list = list.split_once(']').map_or(list, |(list, _)| list);
    list.lines()
        .map(|line| line.split('#').next().unwrap_or_default())
        .flat_map(|line| line.split(','))
        .map(|name| name.trim().trim_matches('"').to_string())
        .filter(|name| !name.is_empty())
        .collect()
}

/// The crates of this workspace that the facade is built of with `features` on and its defaults
/// off, by the graph that cargo makes of it: itself, and what it links.
fn crates_of(root: &Path, features: &str) -> Result<BTreeSet<String>, String> {
    let mut command = Command::new("cargo");
    command
        .current_dir(root)
        .args(["tree", "--quiet", "--package", "tinker-pdf"])
        .args(["--no-default-features", "--features", features])
        .args(["--edges", "normal", "--prefix", "none"])
        .args(["--format", "{p}"]);
    let out = command
        .output()
        .map_err(|e| format!("could not run cargo tree over the facade: {e}"))?;
    if !out.status.success() {
        let said = String::from_utf8_lossy(&out.stderr);
        let why = said.lines().find(|line| line.starts_with("error"));
        return Err(format!(
            "cargo tree over the facade with the features `{features}`: {}",
            why.unwrap_or("it failed, and says nothing of why")
        ));
    }
    let tree = String::from_utf8_lossy(&out.stdout);
    Ok(tree
        .lines()
        .filter_map(|line| line.split_whitespace().next())
        .filter(|name| name.starts_with("tinker-pdf"))
        .map(str::to_string)
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repo_root;

    /// The facade is as the table has it.
    #[test]
    fn each_part_brings_its_own_crates_and_no_other() {
        assert_eq!(check(&repo_root()), Ok(()));
    }

    /// A table of two parts over a facade of one crate, and what is said of it when a build
    /// has other crates, or `full` other features.
    #[test]
    fn a_build_with_another_crate_is_named() {
        let parts: &[(&str, &[&str])] = &[("a", &["tinker-pdf-a"]), ("b", &["tinker-pdf-b"])];
        let of = |names: &[&str]| -> BTreeSet<String> {
            let own = ["tinker-pdf", "tinker-pdf-cos"].iter();
            own.chain(names).map(|name| name.to_string()).collect()
        };
        let full = ["a".to_string(), "b".to_string()];
        let build = |of_none: &[&str], of_b: &[&str]| {
            let (of_none, of_b) = (of(of_none), of(of_b));
            problems(parts, &full, move |features| {
                Ok(match features {
                    "" => of_none.clone(),
                    "a" => of(&["tinker-pdf-a"]),
                    "b" => of_b.clone(),
                    _ => of(&["tinker-pdf-a", "tinker-pdf-b"]),
                })
            })
        };
        assert_eq!(build(&[], &["tinker-pdf-b"]), [""; 0]);

        let said = build(&["tinker-pdf-a"], &["tinker-pdf-b"]);
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].starts_with("the PDF build has tinker-pdf-a, which is `a`'s"));
        assert_eq!(
            build(&[], &["tinker-pdf-b", "tinker-pdf-c"]),
            ["`b` brings tinker-pdf-c, which its row does not name"]
        );
        assert_eq!(
            build(&[], &[]),
            ["`b` does not bring tinker-pdf-b, which its row names"]
        );

        let full = ["a".to_string(), "c".to_string()];
        let said = problems(parts, &full, |features| {
            Ok(match features {
                "" => of(&[]),
                "a" => of(&["tinker-pdf-a"]),
                "b" => of(&["tinker-pdf-b"]),
                _ => of(&["tinker-pdf-a", "tinker-pdf-b"]),
            })
        });
        assert_eq!(said.len(), 2, "{said:?}");
        assert!(said[0].starts_with("`full` does not turn on `b`"));
        assert!(said[1].starts_with("`full` turns on `c`, which has no row"));

        let said = problems(parts, &full, |_| Err("no cargo".to_string()));
        assert_eq!(said, ["no cargo"]);
    }

    /// A list of features is read over as many lines as it takes, without its comments.
    #[test]
    fn the_features_a_feature_turns_on_are_read() {
        let manifest =
            "[features]\ndefault = [\"full\"]\nfull = [\n    \"a\", # one\n    \"b\",\n]\n\
                        one = [\"dep:x\"]\n";
        assert_eq!(turned_on_by(manifest, "full"), ["a", "b"]);
        assert_eq!(turned_on_by(manifest, "one"), ["dep:x"]);
        assert_eq!(turned_on_by(manifest, "none"), [""; 0]);
    }
}
