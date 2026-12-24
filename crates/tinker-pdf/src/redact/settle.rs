//! Which stream each placement of a walk draws once a redaction is written, and the
//! writing of every one that changed.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

use tinker_pdf_cos::{Dict, DocumentEditor, DrawnItem, Name, ObjRef, Object, Resolve, StreamData};

use super::cells::resolve_tiling_cell;
use super::images::{Covered, Picture};
use super::marked::{quieted, telling, Fate, Quieted, Told};
use super::residue::{has_private_data, shed_form, Residue};
use super::shares::Shares;
use super::walk::{Drawn, Placement, StreamCut, Walk, PAGE};
use super::words::Words;
use super::{
    cut_stream, fonts_in, note, plain_stream_dict, resolve_mask_group, resolve_xobject,
    scrub_image, Named, RedactionReport, RedactionWarning, StreamPass, XObjectUse,
};
use crate::drawers::Way;

/// Which object a placement draws once the redaction is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Target {
    /// The stream's own object, as it was or rewritten.
    Original,
    /// A copy of it, cut as this placement asks.
    Copy(ObjRef),
}

/// What one placement needs its stream to be.
#[derive(PartialEq)]
struct Outcome {
    /// Which cut.
    cut: usize,
    /// Which of the things it draws are copies.
    copies: Vec<(usize, ObjRef)>,
    /// What is to be said of its marked content.
    told: Told,
    /// Whether its dictionary has something of what it draws as that was.
    is_told_of: bool,
}

/// What became of what each placement of a walk draws, and of what it draws that by.
pub(super) struct Fates {
    of: Vec<Fate>,
    /// Whether anything went of what something is painted with, or seen through.
    is_paint_lost: bool,
    /// The words of them all.
    pub(super) words: Words,
}

impl Fates {
    /// Whether anything went of what `node` draws.
    pub(super) fn has_lost(&self, node: usize) -> bool {
        self.of.get(node).is_some_and(|fate| fate.lost)
    }

    /// Whether anything went of what any of them draws.
    fn have_lost(&self) -> bool {
        self.of.iter().any(|fate| fate.lost)
    }

    /// Of the placements of `walk`, those of the streams `joined` cut together.
    fn read(editor: &DocumentEditor, walk: &Walk, joined: &BTreeMap<usize, Joined>) -> Fates {
        let cut_of = |node: &Placement| match joined.get(&node.stream) {
            Some(joined) => Some(&joined.cut),
            None => walk.streams[node.stream].cuts.get(node.cut),
        };
        let own = walk.nodes.iter().map(|node| {
            let cut = cut_of(node);
            let fate = cut.map(|cut| match walk.streams[node.stream].is_image {
                true => cut.covered.fate(),
                false => cut.marks.own,
            });
            fate.unwrap_or_default()
        });
        let mut words = Words::default();
        for cut in walk.nodes.iter().filter_map(cut_of) {
            words.join(&cut.words);
        }
        let of = own.collect();
        let mut fates = Fates {
            of,
            is_paint_lost: false,
            words,
        };
        // What draws each, and how.
        let mut drawers: Vec<Vec<(usize, Way)>> = vec![Vec::new(); walk.nodes.len()];
        for (at, node) in walk.nodes.iter().enumerate() {
            let uses = cut_of(node).map(|cut| cut.uses.as_slice());
            for (used, child) in uses.unwrap_or_default().iter().zip(&node.children) {
                match child {
                    Some(child) => drawers[*child].push((at, used.way)),
                    None => {
                        let fate = fates.of(editor, walk, &node.resources, used, None);
                        fates.of[at].join(fate);
                        fates.is_paint_lost |= is_paint(used.way) && fate.lost;
                    }
                }
            }
        }
        // Each comes to be more twice at most.
        let mut waiting: Vec<usize> = (0..walk.nodes.len()).collect();
        while let Some(at) = waiting.pop() {
            for &(by, way) in &drawers[at] {
                let fate = through(way, fates.of[at]);
                fates.is_paint_lost |= is_paint(way) && fate.lost;
                if fates.of[by].join(fate) {
                    waiting.push(by);
                }
            }
        }
        fates
    }

    /// What became of what `named` has a stream draw whose names stand in `resources`, which
    /// made the placement `child`.
    pub(super) fn of(
        &self,
        editor: &DocumentEditor,
        walk: &Walk,
        resources: &Dict,
        named: &Named,
        child: Option<usize>,
    ) -> Fate {
        let known = child.and_then(|child| self.of.get(child)).copied();
        let fate = known.unwrap_or_else(|| {
            match drawn_by(editor, resources, named) {
                // It draws nothing.
                None => Fate::default(),
                Some((image, _)) if walk.has_scrubbed(image) => Fate::LOST,
                // It is an image that stays, or a form that was not followed there.
                Some((other, _)) => Fate {
                    lost: walk.has_cut(other),
                    stays: true,
                },
            }
        });
        through(named.way, fate)
    }
}

/// What `fate`, of a stream that is drawn as `way` says, is to what draws it: what is painted
/// with a pattern or through a mask is drawn by that itself.
fn through(way: Way, fate: Fate) -> Fate {
    Fate {
        stays: fate.stays && !is_paint(way),
        ..fate
    }
}

/// Whether what is drawn as `way` says is what something else is painted with, or seen
/// through.
fn is_paint(way: Way) -> bool {
    matches!(way, Way::Masks | Way::Cell)
}

/// What a settling writes and needs to know, whatever stream it is at.
pub(super) struct Settling<'a> {
    pub(super) editor: &'a mut DocumentEditor,
    pub(super) walk: &'a Walk,
    pub(super) shares: &'a mut Shares,
    /// The page that is redacted.
    pub(super) page: ObjRef,
    pub(super) report: &'a mut RedactionReport,
    /// Every stream written.
    pub(super) written: Vec<ObjRef>,
    /// The image that is being written, as it was before any of it was; `None` where it is
    /// not read or cannot be.
    pub(super) picture: Option<(ObjRef, Option<Picture>)>,
    /// What elements of the structure tree may have of the streams that stay the objects
    /// they were and that something went of, and whether that was all of it.
    pub(super) items: BTreeMap<DrawnItem, bool>,
    /// What was said to be the text of something that went.
    pub(super) said: Vec<String>,
}

impl Settling<'_> {
    /// Decides which object each placement draws, and writes every stream
    /// that changed.
    ///
    /// **Each placement is cut exactly at its own rectangles.** A stream drawn at
    /// several placements that cut differently gets a copy per distinct outcome
    /// (8.10: a `Do` executes one stream, so two outcomes need two streams), and
    /// each name that draws it is pointed at the stream holding its placement's outcome.
    /// Which outcome keeps the stream's own object is chosen so that the object is never
    /// left holding anything nothing draws, and never loses anything something
    /// else draws:
    ///
    /// - an **uncut** outcome keeps it untouched, when some placement cut nothing
    ///   — so every other page that draws it draws it as it was;
    /// - when every placement cut something and **something other than this
    ///   page's walk draws it** — another page, a form, a pattern or an
    ///   annotation there, a Type 3 glyph's procedure anywhere ([`Shares::draws`]) —
    ///   it is left untouched too and every placement here draws a copy: what it holds is
    ///   what that other drawer shows, and none of it is under these rectangles
    ///   there;
    /// - otherwise the **first** placement's outcome is written into it, which
    ///   that placement then draws.
    ///
    /// So the stream's own object is drawn by this page or by something else, and
    /// never becomes an unreferenced stream still holding what a rectangle
    /// covered — which a copy for every placement, with nothing else drawing it,
    /// would have made it.
    ///
    /// What a stream draws is decided before the stream, because one whose name must
    /// point at a copy is itself a different outcome. One that cannot be ordered that
    /// way — it draws itself, directly or through another, or draws one that does — or
    /// has a placement past [`MAX_PLACEMENTS`](super::MAX_PLACEMENTS), or cuts that take more than
    /// [`MAX_FORM_COPY_BYTES`](super::MAX_FORM_COPY_BYTES), has its placements cut
    /// **together** ([`Settling::joined`]), and so has everything it draws: one stream
    /// that holds every placement's cut, and [`RedactionWarning::RepeatedForm`] naming it
    /// when that was wider than a placement asked for or when a placement went
    /// unmeasured. A copy per placement of a form that draws itself would be a copy per
    /// round of a recursion, and a placement past the cap was never measured, so no
    /// copy could say what it should hold. Everything such a form draws goes with it
    /// because its one stream has one name for each: a child given a copy per outcome
    /// would be drawn, through that stream, from an object some other placement left uncut.
    pub(super) fn settle(&mut self) -> (Vec<Target>, Fates) {
        let walk = self.walk;
        let kids = draws(walk);
        let mut together: Vec<bool> = walk
            .streams
            .iter()
            .map(|stream| stream.refused || stream.over_budget)
            .collect();
        close_downward(&mut together, &kids);
        let order = children_first(&kids, &together);
        // One the order never reached is in a cycle, or draws one: a form
        // that invokes itself links a placement to itself or to its own
        // descendant, so it never runs out of undecided children.
        let mut ordered = vec![false; together.len()];
        for &stream in &order {
            ordered[stream] = true;
        }
        for (together, ordered) in together.iter_mut().zip(&ordered) {
            *together |= !ordered;
        }
        close_downward(&mut together, &kids);

        let joined = self.joined(&together, &kids);
        let fates = Fates::read(self.editor, walk, &joined);
        if !self.leave().structure && fates.have_lost() {
            self.shares.read_holders(self.editor);
        }
        let mut targets = vec![Target::Original; walk.nodes.len()];
        for (&stream, joined) in &joined {
            for &node in &walk.streams[stream].nodes {
                targets[node] = joined.target;
            }
        }
        for stream in order {
            if !together[stream] {
                self.decide(stream, &mut targets, &fates);
            }
        }
        self.write_joined(joined, &fates);
        (targets, fates)
    }

    /// What is left of what the document says elsewhere.
    fn leave(&self) -> Residue {
        self.walk.frames[PAGE].options.leave
    }

    /// What is to be said of the marked content of `cut`, one of `entry` at the places
    /// `nodes`.
    fn telling(&self, entry: &Drawn, cut: &StreamCut, nodes: &[usize], fates: &Fates) -> Told {
        let walk = self.walk;
        let is_whole = nodes.iter().all(|&node| !fates.of[node].lost);
        let first = nodes
            .first()
            .filter(|_| !is_whole && !self.leave().structure);
        let Some(&first) = first else {
            return Told::default();
        };
        let of = |used: usize| {
            let mut fate = Fate::default();
            let named = cut.uses.get(used);
            for (node, named) in nodes.iter().zip(named.into_iter().cycle()) {
                let node = &walk.nodes[*node];
                let child = node.children.get(used).copied().flatten();
                fate.join(fates.of(self.editor, walk, &node.resources, named, child));
            }
            fate
        };
        let marks = (&cut.data[..], &cut.marks);
        let resources = &walk.nodes[first].resources;
        let is_held = |number| self.shares.holds((entry.reference.num, Some(number)));
        let became = (
            &cut.marks.fates(of, fates.is_paint_lost)[..],
            &is_held as &dyn Fn(i64) -> bool,
        );
        telling(self.editor, resources, marks, became)
    }

    /// Has what elements may have of `entry`, which stays the object it was, be what is left
    /// of it at the places `nodes`.
    fn leaves(&mut self, entry: &Drawn, nodes: &[usize], told: &Told, fates: &Fates) {
        let mut all = Fate::default();
        for node in nodes {
            all.join(fates.of[*node]);
        }
        let number = entry.reference.num;
        let whole = all.lost.then_some((None, !all.stays));
        let items = told
            .items
            .iter()
            .map(|(item, is_gone)| (Some(*item), *is_gone));
        self.items.extend(
            items
                .chain(whole)
                .map(|(item, is_gone)| ((number, item), is_gone)),
        );
    }

    /// Whether the dictionary of `entry` has something of what that draws as it was, of which
    /// something went at one of the places `nodes`.
    fn is_told_of(&self, entry: &Drawn, nodes: &[usize], fates: &Fates) -> bool {
        !self.leave().private_data
            && !entry.is_image
            && nodes.iter().any(|&node| fates.of[node].lost)
            && has_private_data(self.editor, &entry.dict)
    }

    /// Decides one exactly-cut stream's placements and writes its streams.
    fn decide(&mut self, stream: usize, targets: &mut [Target], fates: &Fates) {
        let walk = self.walk;
        let entry = &walk.streams[stream];
        let outcomes: Vec<Outcome> = entry
            .nodes
            .iter()
            .map(|&at| {
                let node = &walk.nodes[at];
                let children = node.children.iter().enumerate();
                let copies = children.filter_map(|(at, child)| match targets[(*child)?] {
                    Target::Copy(copy) => Some((at, copy)),
                    Target::Original => None,
                });
                let cut = entry.cuts.get(node.cut);
                Outcome {
                    cut: node.cut,
                    copies: copies.collect(),
                    told: cut.map_or(Told::default(), |cut| {
                        self.telling(entry, cut, &[at], fates)
                    }),
                    is_told_of: self.is_told_of(entry, &[at], fates),
                }
            })
            .collect();

        for outcome in &outcomes {
            self.said.extend(outcome.told.said.iter().cloned());
        }

        let unchanged = |outcome: &Outcome| {
            let is_cut = entry.cuts.get(outcome.cut).is_some_and(StreamCut::removed);
            let is_said = outcome.is_told_of || !outcome.told.is_nothing();
            !is_cut && !is_said && outcome.copies.is_empty()
        };
        // The outcome the stream's own object holds, or `None` when it is left as
        // it was for something else to draw and every placement here draws a
        // copy.
        let home: Option<&Outcome> = match outcomes.iter().find(|o| unchanged(o)) {
            Some(uncut) => Some(uncut),
            None => match self.draws(entry) {
                Some(true) => None,
                known => {
                    // The cut may reach a drawer that was not read. It is made all
                    // the same, or what it covers could stay in a stream nothing
                    // draws, and it is named.
                    if known.is_none() {
                        self.name_repeated(entry, entry.nodes.len());
                    }
                    outcomes.first()
                }
            },
        };

        // (object, the placement whose scope it is written in, its outcome)
        let mut writes: Vec<(ObjRef, usize, &Outcome)> = Vec::new();
        let mut copies: Vec<(&Outcome, ObjRef)> = Vec::new();
        let mut home_written = home.is_none_or(unchanged);
        for (&n, outcome) in entry.nodes.iter().zip(&outcomes) {
            if home == Some(outcome) {
                if !home_written {
                    writes.push((entry.reference, n, outcome));
                    home_written = true;
                }
                continue;
            }
            let copy = match copies.iter().find(|(made, _)| *made == outcome) {
                Some((_, copy)) => *copy,
                None => {
                    let copy = self.copy_of(entry.reference);
                    copies.push((outcome, copy));
                    writes.push((copy, n, outcome));
                    copy
                }
            };
            targets[n] = Target::Copy(copy);
        }

        for (at, n, outcome) in writes {
            let Some(cut) = entry.cuts.get(outcome.cut) else {
                continue;
            };
            let copied = outcome.copies.iter();
            let renames: Vec<Rename<'_>> = copied
                .filter_map(|(drawn, copy)| Some((cut.uses.get(*drawn)?, *copy)))
                .collect();
            let resources = &walk.nodes[n].resources;
            if at == entry.reference {
                self.leaves(entry, &[n], &outcome.told, fates);
            }
            self.write(at, entry, cut, resources, (&renames, &outcome.told));
            self.report.count(&cut.taken);
        }
        if let Some(tiles) = self.tiles_cut(entry) {
            self.name_repeated(entry, tiles);
        }
    }

    /// At how many tiles of a pattern at once something went of `entry`, its cell or what is
    /// drawn in it.
    fn tiles_cut(&self, entry: &Drawn) -> Option<usize> {
        let nodes = entry.nodes.iter().map(|&node| &self.walk.nodes[node]);
        // One that takes too much holds no cuts, and its caller knows.
        let is_cut = |node: &&Placement| entry.cuts.get(node.cut).is_none_or(StreamCut::removed);
        let cells = nodes.filter(is_cut).filter_map(|node| node.cell);
        cells.map(|cell| self.walk.streams[cell].tiles.len()).max()
    }

    /// Cuts every stream `together` marks for all its placements at once, in the order
    /// they were met, and decides which of them is written in a copy: one that changes
    /// and that something else draws ([`Shares::draws`]), as in [`Settling::decide`].
    ///
    /// What draws a copy names the copy, and so changes as well. Where one of those is
    /// itself cut together and has no resources of its own, but is drawn in two scopes that
    /// name things differently (8.10.1), there are no resources to give it a name in, and
    /// what it draws is cut in place whatever else draws that, and named.
    fn joined(&mut self, together: &[bool], kids: &[BTreeSet<usize>]) -> BTreeMap<usize, Joined> {
        let walk = self.walk;
        let marked = (0..together.len()).filter(|&stream| together[stream]);
        let mut joined: BTreeMap<usize, Joined> = marked
            .map(|stream| (stream, self.cut_together(stream)))
            .collect();
        let mut parents: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for &stream in joined.keys() {
            for &kid in &kids[stream] {
                parents.entry(kid).or_default().push(stream);
            }
        }
        let can_name = |stream: &usize| {
            let mut scopes = walk.streams[*stream].nodes.iter();
            let first = scopes.next().map(|&node| &walk.nodes[node].resources);
            scopes.all(|&node| Some(&walk.nodes[node].resources) == first)
        };
        let removed = joined.iter().filter(|(_, joined)| joined.removed());
        let mut waiting: VecDeque<usize> = removed.map(|(stream, _)| *stream).collect();
        let mut asked: BTreeSet<usize> = BTreeSet::new();
        while let Some(stream) = waiting.pop_front() {
            if !asked.insert(stream) {
                continue;
            }
            let Some(joined) = joined.get_mut(&stream) else {
                continue;
            };
            let entry = &walk.streams[stream];
            let known = self.draws(entry);
            let drawn_by = parents.get(&stream).map(Vec::as_slice).unwrap_or_default();
            if known == Some(true) && drawn_by.iter().all(can_name) {
                joined.target = Target::Copy(self.copy_of(entry.reference));
                waiting.extend(drawn_by);
            } else {
                joined.reaches_further = known != Some(false);
            }
        }
        joined
    }

    /// The one stream that holds every placement's cut of `stream`, one made after the
    /// other.
    fn cut_together(&mut self, stream: usize) -> Joined {
        let entry = &self.walk.streams[stream];
        let mut covered = Covered::nothing();
        for cut in &entry.cuts {
            covered.join(cut.covered.clone());
        }
        let mut joined = Joined {
            target: Target::Original,
            reaches_further: false,
            cut: StreamCut {
                data: entry.content.clone(),
                ..StreamCut::of_image(covered)
            },
        };
        if entry.is_image {
            return joined;
        }
        for &node in &entry.nodes {
            let Placement {
                begins,
                frame,
                resources,
                ..
            } = &self.walk.nodes[node];
            let fonts = fonts_in(self.editor, resources);
            // What could not be measured was said when it was walked.
            let mut said = Vec::new();
            let StreamPass {
                data,
                report: pass,
                uses,
                mut marks,
                words,
                ..
            } = cut_stream(
                self.editor,
                resources,
                &joined.cut.data,
                &self.walk.frames[*frame],
                &fonts,
                begins,
                &mut said,
            );
            marks.follows(&joined.cut.marks);
            joined.cut.marks = marks;
            joined.cut.words.follows(words);
            joined.cut.data = data;
            joined.cut.uses = uses.into_iter().map(|used| used.named).collect();
            joined.cut.taken.count(&pass);
        }
        joined
    }

    /// Writes every stream whose placements were cut together.
    ///
    /// In place where nothing else draws it, for the reason the page's content is: a
    /// freshly allocated object would leave the original text in the file, unreferenced
    /// and perfectly readable. A glyph removed because a rectangle covered it at one
    /// placement is gone at all of them, which is named, as is a placement that went
    /// unmeasured.
    fn write_joined(&mut self, joined: BTreeMap<usize, Joined>, fates: &Fates) {
        let walk = self.walk;
        let copies: HashMap<u32, ObjRef> = joined
            .iter()
            .filter_map(|(&stream, joined)| match joined.target {
                Target::Copy(copy) => Some((walk.streams[stream].reference.num, copy)),
                Target::Original => None,
            })
            .collect();
        // Sorted by object number, because a report that depends on the order a
        // page happened to invoke its forms in is one two equivalent files can
        // disagree about.
        let mut joined: Vec<(&Drawn, Joined)> = joined
            .into_iter()
            .map(|(stream, joined)| (&walk.streams[stream], joined))
            .collect();
        crate::sort::by_key(&mut joined, |(entry, _)| entry.reference.num);
        for (entry, joined) in joined {
            let Some(&first) = entry.nodes.first() else {
                continue;
            };
            let Joined {
                target,
                reaches_further,
                cut,
            } = joined;
            let resources = &walk.nodes[first].resources;
            let named = cut.uses.iter();
            let renames: Vec<Rename<'_>> = named
                .filter_map(|named| {
                    let (drawn, _) = drawn_by(self.editor, resources, named)?;
                    Some((named, *copies.get(&drawn.num)?))
                })
                .collect();
            let told = self.telling(entry, &cut, &entry.nodes, fates);
            self.said.extend(told.said.iter().cloned());
            let is_said = !told.is_nothing() || self.is_told_of(entry, &entry.nodes, fates);
            if cut.removed() || !renames.is_empty() || is_said {
                let at = match target {
                    Target::Original => {
                        self.leaves(entry, &entry.nodes, &told, fates);
                        entry.reference
                    }
                    Target::Copy(copy) => copy,
                };
                self.write(at, entry, &cut, resources, (&renames, &told));
                self.report.count(&cut.taken);
            }
            let placements = entry.nodes.len();
            // Only when there is a rectangle to fall under: with none nothing was cut
            // and nothing was widened.
            let unmeasured = entry.refused && !walk.frames[PAGE].is_empty();
            let widened = cut.removed() && placements >= 2;
            match self.tiles_cut(entry).filter(|_| cut.removed()) {
                Some(tiles) => self.name_repeated(entry, tiles),
                None if widened || reaches_further || unmeasured => {
                    self.name_repeated(entry, placements);
                }
                None => {}
            }
        }
    }

    /// Writes at `at` what `cut` leaves of `entry`, each name in `renames` naming a copy in
    /// it, and its marked content saying what `told` has.
    ///
    /// No element has content of a copy, whose marked content keeps its numbers.
    fn write(
        &mut self,
        at: ObjRef,
        entry: &Drawn,
        cut: &StreamCut,
        resources: &Dict,
        (renames, told): (&[Rename<'_>], &Told),
    ) {
        self.written.push(at);
        if entry.is_image {
            return self.write_image(at, entry, &cut.covered);
        }
        // The operators are plain, so the dictionary must stop saying
        // otherwise ([`plain_stream_dict`]).
        let mut dict = plain_stream_dict(self.editor, &entry.dict);
        if !self.leave().private_data {
            let gone = shed_form(self.editor, &mut dict);
            self.report.scrubbed.private_data += gone;
        }
        let marks = (&cut.data[..], &cut.marks);
        let mut told = told.clone();
        if at != entry.reference {
            told.emptied.clear();
        }
        let lists = quieted(self.editor, resources, marks, &told);
        self.report.scrubbed.marks += told.quiet.len();
        let data = cut.data.clone();
        let (data, scope) = with_names(self.editor, data, resources, renames, lists);
        if let Some(scope) = scope {
            dict.insert(Name::RESOURCES, Object::Dict(scope));
        }
        // Every number of it, and of the resources written into it, is one the
        // file states.
        self.editor.put_stream_stated(at, StreamData { dict, data });
    }

    /// Writes at `at` the image `entry` with what is `covered` of it blanked; whole, and
    /// named, where that cannot be done.
    ///
    /// It is read once, and before anything of it is written: the first may be where it was.
    fn write_image(&mut self, at: ObjRef, entry: &Drawn, covered: &Covered) {
        let is_in_part = |covered: &Covered| matches!(covered, Covered::Parts(_));
        if !matches!(&self.picture, Some((image, _)) if *image == entry.reference) {
            let mut cuts = entry.cuts.iter().filter(|cut| cut.removed());
            let is_asked = is_in_part(covered) || cuts.any(|cut| is_in_part(&cut.covered));
            let readers = self.walk.frames[PAGE].readers();
            let read = || Picture::read(self.editor, readers, (entry.reference, &entry.dict));
            self.picture = Some((entry.reference, is_asked.then(read).flatten()));
        }
        let picture = self
            .picture
            .as_ref()
            .and_then(|(_, picture)| picture.as_ref());
        let picture = picture.filter(|_| is_in_part(covered));
        if let Some(picture) = picture {
            picture.write(self.editor, at, covered);
            return;
        }
        scrub_image(self.editor, at, &entry.dict);
        if is_in_part(covered) {
            let image = entry.name.clone();
            let whole = RedactionWarning::WholeImage { image, images: 1 };
            note(&mut self.report.warnings, whole);
        }
    }

    /// Whether something else draws `entry` ([`Shares::draws`]).
    fn draws(&mut self, entry: &Drawn) -> Option<bool> {
        let (editor, page) = (&*self.editor, self.page);
        self.shares.draws(editor, entry.reference, entry.way, page)
    }

    /// An object for a copy of `source`.
    ///
    /// A copy carries the dictionary of what it copies, and what that says
    /// wrongly of itself: recorded, so a save's reader counts it
    /// as the source's ([`DocumentEditor::record_copy`]).
    fn copy_of(&mut self, source: ObjRef) -> ObjRef {
        let copy = self.editor.allocate();
        self.editor.record_copy(copy, source);
        copy
    }

    fn name_repeated(&mut self, entry: &Drawn, placements: usize) {
        note(
            &mut self.report.warnings,
            RedactionWarning::RepeatedForm {
                form: entry.name.clone(),
                placements,
            },
        );
    }
}

/// A stream whose placements are cut together.
struct Joined {
    target: Target,
    /// The cut in its own object may reach something else that draws it.
    reaches_further: bool,
    cut: StreamCut,
}

impl Joined {
    fn removed(&self) -> bool {
        self.cut.removed()
    }
}

/// The streams each stream of a walk draws.
fn draws(walk: &Walk) -> Vec<BTreeSet<usize>> {
    let mut kids: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); walk.streams.len()];
    for node in &walk.nodes {
        for &child in node.children.iter().flatten() {
            kids[node.stream].insert(walk.nodes[child].stream);
        }
    }
    kids
}

/// The streams `together` does not mark, each after everything it draws (Kahn's
/// algorithm): one that is in a cycle, or draws one that is, is not among them.
fn children_first(kids: &[BTreeSet<usize>], together: &[bool]) -> Vec<usize> {
    let mut parents: Vec<Vec<usize>> = vec![Vec::new(); kids.len()];
    for (stream, set) in kids.iter().enumerate() {
        for &kid in set {
            parents[kid].push(stream);
        }
    }
    let mut waiting: Vec<usize> = kids
        .iter()
        .map(|set| set.iter().filter(|&&kid| !together[kid]).count())
        .collect();
    let mut ready: VecDeque<usize> = (0..kids.len())
        .filter(|&stream| !together[stream] && waiting[stream] == 0)
        .collect();
    let mut order = Vec::new();
    while let Some(stream) = ready.pop_front() {
        order.push(stream);
        for &parent in &parents[stream] {
            if together[parent] {
                continue;
            }
            waiting[parent] = waiting[parent].saturating_sub(1);
            if waiting[parent] == 0 {
                ready.push_back(parent);
            }
        }
    }
    order
}

/// Marks everything a marked stream draws, at any depth.
fn close_downward(marked: &mut [bool], kids: &[BTreeSet<usize>]) {
    let mut stack: Vec<usize> = (0..marked.len()).filter(|&stream| marked[stream]).collect();
    while let Some(stream) = stack.pop() {
        for &kid in &kids[stream] {
            if !marked[kid] {
                marked[kid] = true;
                stack.push(kid);
            }
        }
    }
}

/// A name in a stream that is to name a copy, and the copy.
pub(super) type Rename<'a> = (&'a Named, ObjRef);

/// The names of one stream that must draw a copy, and the copy each draws.
pub(super) fn renames_of<'a>(
    children: &[Option<usize>],
    uses: &'a [XObjectUse],
    targets: &[Target],
) -> Vec<Rename<'a>> {
    children
        .iter()
        .zip(uses)
        .filter_map(|(child, used)| match targets.get((*child)?)? {
            Target::Copy(copy) => Some((&used.named, *copy)),
            Target::Original => None,
        })
        .collect()
}

/// What `named` has a stream draw that names things in `scope`, and its dictionary.
fn drawn_by(editor: &DocumentEditor, scope: &Dict, named: &Named) -> Option<(ObjRef, Dict)> {
    match named.way {
        Way::Masks => resolve_mask_group(editor, scope, &named.name),
        Way::Cell => resolve_tiling_cell(editor, scope, &named.name),
        _ => resolve_xobject(editor, scope, &named.name),
    }
}

/// Points names at copies: a fresh resource name for each copy, added to a
/// copy of the sub-dictionary of `scope` it is looked up in, and written over the old one
/// wherever the stream says it.
///
/// Returns the stream with the names replaced and the resources dictionary
/// that resolves them — everything in `scope` as it was, with each sub-dictionary a name
/// was added to a direct one holding the old names and the new.
///
/// The name is `Rd` and the copy's object number, which no two copies share,
/// lengthened while `scope` already uses it. A copy of a soft mask's group is named
/// through a copy of the graphics state that sets the mask (11.6.5.2), one for each
/// state that does.
///
/// The property lists `quiet` has stand in the same dictionary by their own names, and what
/// that writes anew of the stream is written with the names. `None` for the resources where
/// they are what they were.
pub(super) fn with_names(
    editor: &DocumentEditor,
    data: Vec<u8>,
    scope: &Dict,
    renames: &[Rename<'_>],
    quiet: Quieted,
) -> (Vec<u8>, Option<Dict>) {
    let Quieted { mut edits, lists } = quiet;
    let is_same = renames.is_empty() && lists.is_empty();
    if is_same && edits.is_empty() {
        return (data, None);
    }
    let mut resources = scope.clone();
    if !lists.is_empty() {
        let key = editor.intern(b"Properties");
        let table = Resolve::resolve_key(editor, &resources, key);
        let mut table = table.as_dict().cloned().unwrap_or_default();
        for (name, list) in lists {
            let name = editor.intern(&name);
            match list {
                Some(list) => {
                    table.insert(name, Object::Dict(list));
                }
                None => {
                    table = table
                        .iter()
                        .filter(|(held, _)| *held != name)
                        .cloned()
                        .collect()
                }
            }
        }
        resources.insert(key, Object::Dict(table));
    }
    // By what is named: the copy, and for a mask the state it is a copy for.
    let mut chosen: HashMap<(u32, Option<&[u8]>), Vec<u8>> = HashMap::new();
    for (named, copy) in renames {
        let state = (named.way == Way::Masks).then_some(named.name.as_slice());
        let name = chosen.entry((copy.num, state)).or_insert_with(|| {
            let key = editor.intern(match named.way {
                Way::Masks => b"ExtGState".as_slice(),
                Way::Cell => b"Pattern",
                _ => b"XObject",
            });
            let table = Resolve::resolve_key(editor, &resources, key);
            let mut table = table.as_dict().cloned().unwrap_or_default();
            let mut name = format!("Rd{}", copy.num).into_bytes();
            // Terminates: each round lengthens the name, and the table
            // has finitely many.
            while table.get(editor.intern(&name)).is_some() {
                name.push(b'x');
            }
            let entry = match state {
                Some(state) => masking(editor, table.get(editor.intern(state)), *copy),
                None => Object::Ref(*copy),
            };
            table.insert(editor.intern(&name), entry);
            resources.insert(key, Object::Dict(table));
            name
        });
        let written = [b"/", &name[..]].concat();
        edits.extend(named.at.iter().map(|at| (at.clone(), written.clone())));
    }

    // Every range is one that was recorded around a name, or a list, as it was written, so
    // it is inside the data and not empty; checked rather than trusted.
    crate::sort::by_key(&mut edits, |(range, _)| range.start);
    let mut out = Vec::with_capacity(data.len());
    let mut from = 0;
    for (range, with) in edits {
        let Some(before) = data.get(from..range.start).filter(|_| !range.is_empty()) else {
            continue;
        };
        out.extend_from_slice(before);
        out.extend_from_slice(&with);
        from = range.end;
    }
    out.extend_from_slice(data.get(from..).unwrap_or_default());
    (out, (!is_same).then_some(resources))
}

/// The graphics state `state` with `group` as the group of its soft mask.
fn masking(editor: &DocumentEditor, state: Option<&Object>, group: ObjRef) -> Object {
    let dict = |object: Option<&Object>| {
        let object = object.map(|object| Resolve::resolve(editor, object));
        object.and_then(|object| object.as_dict().cloned())
    };
    let key = editor.intern(b"SMask");
    let mut state = dict(state).unwrap_or_default();
    let mut mask = dict(state.get(key)).unwrap_or_default();
    mask.insert(editor.intern(b"G"), Object::Ref(group));
    state.insert(key, Object::Dict(mask));
    Object::Dict(state)
}
