//! What the annotations of a page answer, and which of them a page therefore does not
//! show by themselves (12.5.6.2, Table 170).
//!
//! A markup annotation that answers another names it in its `/IRT`: as a reply, or, where
//! its `/RT` is `Group`, as a subordinate of the group that the other is the primary of.
//! "Conforming readers shall not display replies to an annotation individually but
//! together in the form of threaded comments", which the standard says of a reply and not
//! of a subordinate.
//!
//! So what a page shows of its comments is what begins a thread there, and the
//! subordinates of groups. Which those are is read here alone, for whatever draws a page,
//! lists what is drawn on it or reads its comments: none of them then has a comment that
//! another has not.

use std::cell::OnceCell;
use std::collections::HashMap;

use crate::appearance::MARKUP;
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};
use crate::resolve::{behind, Resolve};

/// What an annotation of a page answers there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Answer {
    /// The place in the page's `/Annots` of what it answers: the first, where the page
    /// lists that more than once.
    pub to: usize,
    /// Whether it does as a subordinate of the group that one is the primary of, and not
    /// as a reply to it.
    pub in_group: bool,
}

/// What each of `entries`, the `/Annots` of a page, answers, in their order.
///
/// Only a markup annotation answers anything (Table 169), and only one is answered: a
/// link, a widget or a window begins no thread that a reply could be shown in. "Both
/// annotations shall be on the same page of the document": one whose `/IRT` names no
/// markup annotation of the page, or nothing at all, answers nothing, and is a comment of
/// its own. Of those that answer each other in a ring, which begins nowhere, the one that
/// is listed first answers nothing.
#[must_use]
pub fn answers<R: Resolve + ?Sized>(on: &R, entries: &[Object]) -> Vec<Option<Answer>> {
    let irt = on.intern(b"IRT");
    let answers_one = |entry: &Object| {
        behind(on, entry, |annotation| {
            annotation.as_dict().is_some_and(|it| it.contains_key(irt))
        })
    };
    if !entries.iter().any(answers_one) {
        return vec![None; entries.len()];
    }

    let own: Vec<Option<ObjRef>> = entries.iter().map(|entry| on.object_named(entry)).collect();
    let mut places: HashMap<ObjRef, usize> = HashMap::new();
    for (place, own) in own.iter().enumerate() {
        if let Some(own) = own {
            places.entry(*own).or_insert(place);
        }
    }
    let keys = Keys {
        irt,
        rt: on.intern(b"RT"),
        subtype: on.intern(b"Subtype"),
        group: on.intern(b"Group"),
        markup: MARKUP.map(|name| on.intern(name)),
    };
    let mut answers: Vec<Option<Answer>> = entries
        .iter()
        .map(|entry| {
            let answer = behind(on, entry, |annotation| {
                keys.answer(on, annotation.as_dict()?, &places)
            })?;
            let answered = behind(on, entries.get(answer.to)?, |annotation| {
                Some(keys.is_markup(on, annotation.as_dict()?))
            });
            answered?.then_some(answer)
        })
        .collect();
    begin_each_ring(&mut answers);

    // An annotation that is listed again is the one it was.
    for (place, own) in own.iter().enumerate() {
        let first = own.and_then(|own| places.get(&own).copied());
        let first = first.filter(|first| *first != place);
        let known = first.and_then(|first| answers.get(first).copied());
        if let (Some(known), Some(answer)) = (known, answers.get_mut(place)) {
            *answer = known;
        }
    }
    answers
}

/// The names an annotation says by what it answers.
struct Keys {
    irt: Name,
    rt: Name,
    subtype: Name,
    group: Name,
    markup: [Name; 18],
}

impl Keys {
    /// What `annotation` says that it answers, by its `/IRT`, on the page that has each
    /// object of `places` at that place.
    fn answer<R: Resolve + ?Sized>(
        &self,
        on: &R,
        annotation: &Dict,
        places: &HashMap<ObjRef, usize>,
    ) -> Option<Answer> {
        let named = on.object_named(annotation.get(self.irt)?)?;
        let to = *places.get(&named)?;
        let way = || {
            annotation
                .get(self.rt)
                .and_then(|way| behind(on, way, Object::as_name))
        };
        self.is_markup(on, annotation).then(|| Answer {
            to,
            in_group: way() == Some(self.group),
        })
    }

    fn is_markup<R: Resolve + ?Sized>(&self, on: &R, annotation: &Dict) -> bool {
        let subtype = annotation.get(self.subtype);
        let subtype = subtype.and_then(|subtype| behind(on, subtype, Object::as_name));
        subtype.is_some_and(|subtype| self.markup.contains(&subtype))
    }
}

/// Has the first of those of `answers` that answer each other in a ring answer nothing.
fn begin_each_ring(answers: &mut [Option<Answer>]) {
    let after = |answers: &[Option<Answer>], place: usize| {
        let answer = answers.get(place).copied().flatten();
        answer.map(|answer| answer.to)
    };
    // Which way each place was come to by, from one, and zero for one that none did yet.
    let mut ways = vec![0usize; answers.len()];
    for start in 0..answers.len() {
        let way = start.saturating_add(1);
        let mut place = start;
        // The place that this way came round to, where it did.
        let round = loop {
            match ways.get_mut(place) {
                Some(known) if *known == 0 => *known = way,
                Some(known) if *known == way => break Some(place),
                _ => break None,
            }
            match after(answers, place) {
                Some(next) => place = next,
                None => break None,
            }
        };
        let Some(met) = round else {
            continue;
        };
        let mut first = met;
        let mut next = after(answers, met);
        while let Some(place) = next.filter(|place| *place != met) {
            first = first.min(place);
            next = after(answers, place);
        }
        if let Some(answer) = answers.get_mut(first) {
            *answer = None;
        }
    }
}

/// Which annotations of a page are replies to others there: found out once, when one that
/// names another is asked about.
#[derive(Debug)]
pub struct Replies<'a> {
    entries: &'a [Object],
    answers: OnceCell<Vec<Option<Answer>>>,
}

impl<'a> Replies<'a> {
    /// Those among `entries`, the `/Annots` of a page.
    #[must_use]
    pub fn among(entries: &'a [Object]) -> Replies<'a> {
        Replies {
            entries,
            answers: OnceCell::new(),
        }
    }
}

/// An annotation where its page lists it.
#[derive(Clone, Copy, Debug)]
pub struct Listed<'a> {
    /// Its dictionary.
    pub dict: &'a Dict,
    /// Its place in the page's `/Annots`.
    pub place: usize,
    /// Which of the annotations that the page lists are replies.
    pub replies: &'a Replies<'a>,
}

impl Listed<'_> {
    /// Whether it is a reply to another annotation of the page, which is shown in the
    /// thread that one begins and nowhere by itself: not a subordinate of a group, and not
    /// what [`answers`] has answer nothing.
    #[must_use]
    pub fn is_reply<R: Resolve + ?Sized>(&self, on: &R) -> bool {
        if !self.dict.contains_key(on.intern(b"IRT")) {
            return false;
        }
        let Replies { entries, answers } = self.replies;
        let answers = answers.get_or_init(|| self::answers(on, entries));
        let answer = answers.get(self.place).copied().flatten();
        answer.is_some_and(|answer| !answer.in_group)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::CosDocument;

    /// What each annotation of a page answers, the page listing `annots` and the objects
    /// from 3 on being `objects`.
    fn read(annots: &str, objects: &[&str]) -> Vec<Option<(usize, bool)>> {
        let mut file = format!(
            "%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
             2 0 obj\n<< /Type /Pages /Kids [] /Count 0 /Annots [{annots}] >>\nendobj\n"
        );
        for (num, object) in (3..).zip(objects) {
            file.push_str(&format!("{num} 0 obj\n{object}\nendobj\n"));
        }
        file.push_str("trailer\n<< /Size 40 /Root 1 0 R >>\n%%EOF\n");
        let doc = CosDocument::open(file.into_bytes()).expect("it opens");
        let page = doc.get(ObjRef::new(2, 0)).expect("the page");
        let page = page.as_dict().expect("a dictionary");
        let list = doc.resolve_key(page, doc.intern(b"Annots"));
        let entries = list.as_array().expect("a list");
        let answers = answers(&doc, entries);
        // What is told of one annotation is what is told of them all.
        let replies = Replies::among(entries);
        for (place, answer) in answers.iter().enumerate() {
            let annotation = doc.resolve(&entries[place]);
            let Some(dict) = annotation.as_dict() else {
                assert_eq!(*answer, None, "{place}");
                continue;
            };
            let listed = Listed {
                dict,
                place,
                replies: &replies,
            };
            let is_reply = answer.is_some_and(|answer| !answer.in_group);
            assert_eq!(listed.is_reply(&doc), is_reply, "{place}");
        }
        let answers = answers.into_iter();
        answers
            .map(|answer| answer.map(|answer| (answer.to, answer.in_group)))
            .collect()
    }

    const NOTE: &str = "<< /Subtype /Text >>";

    /// Table 170: a reply by default and by `/RT /R`, a subordinate by `/RT /Group`, and
    /// what any of them names may stand behind further references.
    #[test]
    fn a_reply_and_a_subordinate_name_what_they_answer() {
        let answered = read(
            "3 0 R 4 0 R 5 0 R 6 0 R 7 0 R << /Subtype /Square /IRT 5 0 R >>",
            &[
                NOTE,
                "<< /Subtype /Text /IRT 3 0 R >>",
                "<< /Subtype /Highlight /IRT 3 0 R /RT /R >>",
                "<< /Subtype /Square /IRT 3 0 R /RT /Group >>",
                "<< /Subtype 9 0 R /IRT 8 0 R /RT 10 0 R >>",
                "4 0 R",
                "/Circle",
                "/Group",
            ],
        );
        let expected = [
            None,
            Some((0, false)),
            Some((0, false)),
            Some((0, true)),
            Some((1, true)),
            Some((2, false)),
        ];
        assert_eq!(answered, expected);
    }

    /// What is no markup annotation answers nothing, nor does one that names nothing, what
    /// is no annotation of the page, or something that is no reference.
    #[test]
    fn an_answer_to_nothing_on_the_page_is_none() {
        for annotation in [
            "<< /Subtype /Link /IRT 3 0 R >>",
            "<< /Subtype /Popup /IRT 3 0 R >>",
            "<< /IRT 3 0 R >>",
            "<< /Subtype /Text /IRT 30 0 R >>",
            "<< /Subtype /Text /IRT 5 0 R >>",
            "<< /Subtype /Text /IRT 1 0 R /RT /Group >>",
            "<< /Subtype /Text /IRT (the first) >>",
            "<< /Subtype /Text /IRT null >>",
            "<< /Subtype /Text /RT /R >>",
            "(no dictionary)",
        ] {
            let answered = read("3 0 R 4 0 R", &[NOTE, annotation, NOTE]);
            assert_eq!(answered, [None, None], "{annotation}");
        }
        // Nor one that names what is no markup annotation.
        for answered in ["/Link", "/Widget", "/Popup", "/Watermark", "/Unknown"] {
            let answered = format!("<< /Subtype {answered} >>");
            let answers = read(
                "3 0 R 4 0 R",
                &[&answered, "<< /Subtype /Text /IRT 3 0 R >>"],
            );
            assert_eq!(answers, [None, None], "{answered}");
        }
    }

    /// Of a ring the first that is listed begins the thread, whoever leads into it; and one
    /// that answers itself is a ring of one.
    #[test]
    fn a_ring_begins_where_the_page_lists_it_first() {
        let to = |num: u32| format!("<< /Subtype /Text /IRT {num} 0 R >>");
        let objects = [to(4), to(5), to(3), to(3), to(7)];
        let objects: Vec<&str> = objects.iter().map(String::as_str).collect();
        // 6 leads to the ring of 3, 4 and 5, and 7 answers itself.
        let answered = read("6 0 R 5 0 R 4 0 R 3 0 R 7 0 R", &objects);
        let expected = [
            Some((3, false)),
            None,
            Some((1, false)),
            Some((2, false)),
            None,
        ];
        assert_eq!(answered, expected);
    }

    /// One that is listed again is the same annotation, and what answers it answers the
    /// first.
    #[test]
    fn an_annotation_that_is_listed_twice_is_one() {
        let answer = "<< /Subtype /Text /IRT 3 0 R >>";
        let answered = read("3 0 R 4 0 R 3 0 R 4 0 R", &[NOTE, answer]);
        let expected = [None, Some((0, false)), None, Some((0, false))];
        assert_eq!(answered, expected);
        // And so where the two answer each other.
        let answered = read(
            "3 0 R 4 0 R 3 0 R",
            &["<< /Subtype /Text /IRT 4 0 R >>", answer],
        );
        assert_eq!(answered, [None, Some((0, false)), None]);
    }

    /// Any number of annotations is gone through once: a chain as long as a page's list,
    /// and one that leads into a ring.
    #[test]
    fn a_long_chain_is_followed_once() {
        const LONG: usize = 20_000;
        let mut answers: Vec<Option<Answer>> = (0..LONG)
            .map(|place| {
                let to = (place + 1).min(LONG - 1);
                Some(Answer {
                    to,
                    in_group: false,
                })
            })
            .collect();
        begin_each_ring(&mut answers);
        let none = answers.iter().filter(|answer| answer.is_none()).count();
        assert_eq!((none, answers[LONG - 1]), (1, None));
    }
}
