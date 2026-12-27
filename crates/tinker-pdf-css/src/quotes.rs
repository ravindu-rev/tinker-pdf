//! The quotation marks that `quotes: auto` has in each language.
//!
//! `css-content-3` §2.4.1: *"a typographically appropriate quotation mark system is
//! automatically chosen by the UA based on the content language of the parent"*, and the note
//! there names the Unicode Common Locale Data Repository as where such systems are kept. So
//! these are CLDR's (`data/quotes/quotes.txt`, `THIRDPARTY.md`): of each locale the marks of a
//! quotation and those of one in it, its `delimiters` (UTS #35).
//!
//! The file has a line for each system, its four marks and then the tags of the locales that
//! have it, in lower case. A tag that has the marks of the one it is cut down from
//! ([`pairs_of`]) is not there, and neither is one that has the root locale's and is cut down
//! from nothing, which is most: a language that is not there has those.

use std::collections::BTreeMap;
use std::sync::OnceLock;

/// The marks that open and close a quotation, and those of a quotation in that, which the
/// levels below it have too.
pub type Pairs = [(&'static str, &'static str); 2];

/// CLDR's root locale: what is not said of a language.
const ROOT: Pairs = [("\u{201c}", "\u{201d}"), ("\u{2018}", "\u{2019}")];

const TABLE: &str = include_str!("../data/quotes/quotes.txt");

/// Each line of a table as its marks and its tags; a line of any other shape is none.
fn systems(table: &'static str) -> impl Iterator<Item = (Pairs, std::str::Split<'static, char>)> {
    table.lines().filter_map(|line| {
        let mut words = line.split(' ');
        let mut mark = || words.next();
        let pairs = [(mark()?, mark()?), (mark()?, mark()?)];
        Some((pairs, words))
    })
}

/// The marks of a language, which is a BCP 47 tag or nothing where it is not known: those of
/// the longest part of the tag that has any, which is what RFC 4647 §3.4's lookup finds by
/// leaving off one subtag after another.
#[must_use]
pub fn pairs_of(language: Option<&str>) -> Pairs {
    static SYSTEMS: OnceLock<BTreeMap<&str, Pairs>> = OnceLock::new();
    let table = SYSTEMS.get_or_init(|| {
        let tags = |(pairs, tags): (Pairs, std::str::Split<'static, char>)| {
            tags.map(move |tag| (tag, pairs))
        };
        systems(TABLE).flat_map(tags).collect()
    });
    let tag = language.unwrap_or_default().to_ascii_lowercase();
    let mut tag = tag.as_str();
    loop {
        if let Some(pairs) = table.get(tag) {
            return *pairs;
        }
        match tag.rsplit_once('-') {
            Some((shorter, _)) => tag = shorter,
            None => return ROOT,
        }
    }
}
