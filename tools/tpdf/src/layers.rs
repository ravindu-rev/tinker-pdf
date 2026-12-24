//! `tpdf layers`: a document's layers, which of them are shown, and the ways to show them
//! that it has.
//!
//! Wrappers over the facade (ruling 11). `layers list` prints [`Document::layers_in`],
//! [`Document::layer_tree`] and [`Document::layer_configurations`]. `layers add` is
//! [`DocumentEditor::add_layer`], with the annotations that its flags name put in the layer
//! ([`DocumentEditor::set_layer_of`]); `layers set` is
//! [`DocumentEditor::set_layer_visible_in`], and `layers choose`
//! [`DocumentEditor::choose_layer_configuration`]. Each saves as every writing command saves
//! (`writing`'s documentation).
//!
//! A layer is known by its number, as `layers list` counts them from 1, or by its name, which
//! is every layer that is called so. A configuration, one of the ways beside the one that the
//! document opens in, is known by its number.
//!
//! What `set` and `choose` say of a layer is read from the document they write, by the reader
//! that draws it, and before it is written: one that would not be as it was asked for, since
//! something else in the document keeps it otherwise, is an error, and no file is written.

use std::collections::{BTreeMap, BTreeSet};

use tinker_pdf::annotate;
use tinker_pdf::watermark::Occasion;
use tinker_pdf::write::{save, SaveOptions, Saved};
use tinker_pdf::{
    Document, DocumentEditor, LayerConfiguration, LayerNode, LayerUsage, ObjRef, OptionalGroup,
};

use crate::annots::{self, each, is_asked, is_given, named};
use crate::writing::{
    check, needs_out, only_input, open_input, plural, rewrite, save_options, save_to, takes,
    write_pages, write_saved,
};
use crate::Options;

/// The flags of this module's commands, as they were given.
#[derive(Clone, Debug, Default)]
pub(crate) struct Flags {
    /// `--show LAYERS` and `--hide LAYERS`, each as often as it was given, and whether what it
    /// names is to be shown.
    turned: Vec<(Which, bool)>,
    /// `--configuration N`, from 0 here.
    configuration: Option<usize>,
}

/// The layers that one `--show` or `--hide` names.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Which {
    /// Those of these numbers, from 0 here, as ranges with both of their ends.
    Numbers(Vec<(usize, usize)>),
    /// Every one that is called this.
    Named(String),
}

impl Flags {
    /// Reads `flag` if it is one of these, `value` being what gives the argument after it.
    /// Returns whether it is.
    pub(crate) fn take(
        &mut self,
        flag: &str,
        mut value: impl FnMut() -> Result<String, String>,
    ) -> Result<bool, String> {
        match flag {
            // Whether it was given is read from the flags there were.
            "--hidden" => {}
            "--show" | "--hide" => {
                let which = which(flag, &value()?)?;
                self.turned.push((which, flag == "--show"));
            }
            "--configuration" => {
                let raw = value()?;
                let number = raw.trim().parse::<usize>();
                let number = number.map_err(|_| format!("`{flag} {raw}` is not a number"))?;
                let index = number.checked_sub(1);
                self.configuration = Some(index.ok_or("configurations are numbered from 1")?);
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}

/// The layers that `raw` names for `flag`: `1-3,5` those of these numbers, and what is no list
/// of numbers every one that is called so.
fn which(flag: &str, raw: &str) -> Result<Which, String> {
    let number = |text: &str| {
        let text = text.trim();
        let is_one = !text.is_empty() && text.bytes().all(|digit| digit.is_ascii_digit());
        // One that is too large to be counted to is that of no layer.
        is_one.then(|| text.parse().unwrap_or(usize::MAX))
    };
    let ranges = raw.split(',').map(|item| {
        let (first, last) = item.split_once('-').unwrap_or((item, item));
        Some((item, number(first)?, number(last)?))
    });
    let Some(ranges) = ranges.collect::<Option<Vec<_>>>() else {
        return Ok(Which::Named(raw.to_string()));
    };
    let ranges = ranges.into_iter().map(|(item, first, last)| {
        if first > last {
            return Err(format!("`{flag} {raw}`: `{item}` runs backwards"));
        }
        let first = first.checked_sub(1).ok_or("layers are numbered from 1")?;
        Ok((first, last - 1))
    });
    Ok(Which::Numbers(ranges.collect::<Result<_, String>>()?))
}

/// `layer 3: "Notes"`, what a line says one is.
fn called(at: usize, layer: &OptionalGroup) -> String {
    format!("layer {}: {:?}", at + 1, layer.name)
}

fn counted(layers: usize) -> String {
    match layers {
        0 => "no layers".to_string(),
        layers => plural(layers, "layer", "layers"),
    }
}

/// What a line calls the configuration at `index` of `others`, those of the document at `path`.
fn configuration(
    path: &str,
    others: &[Option<LayerConfiguration>],
    index: usize,
) -> Result<String, String> {
    let number = index.saturating_add(1);
    let named = |one: &LayerConfiguration| match &one.name {
        Some(name) => format!("configuration {number}, {name:?}"),
        None => format!("configuration {number}"),
    };
    match others.get(index) {
        Some(Some(one)) => Ok(named(one)),
        Some(None) => Err(format!("{path}: configuration {number} is no dictionary")),
        None => {
            let has = match others.len() {
                0 => "no configuration".to_string(),
                others => plural(others, "configuration", "configurations"),
            };
            Err(format!(
                "{path} has {has} beside the one it opens in, so there is no configuration {number}"
            ))
        }
    }
}

/// A line for each of a document's configurations beside the one it opens in.
fn configurations(others: &[Option<LayerConfiguration>]) -> Vec<String> {
    let line = |(index, other): (usize, &Option<LayerConfiguration>)| {
        let mut line = format!("  configuration {}:", index + 1);
        let Some(other) = other else {
            return line + " no dictionary";
        };
        match &other.name {
            Some(name) => line.push_str(&format!(" {name:?}")),
            None => line.push_str(" of no name"),
        }
        let creator = other.creator.as_ref();
        line.extend(creator.map(|creator| format!(", by {creator:?}")));
        line
    };
    others.iter().enumerate().map(line).collect()
}

/// `tpdf layers list <file.pdf>... [--configuration N]`: a line for each layer, the order a
/// reader lists them in, and the configurations there are beside the one the document opens in.
pub(crate) fn list(options: &Options, path: &str, doc: &Document) -> Result<(), String> {
    for line in list_lines(options, path, doc)? {
        println!("{line}");
    }
    Ok(())
}

/// What `layers list` prints, built rather than printed so it can be asserted on.
fn list_lines(options: &Options, path: &str, doc: &Document) -> Result<Vec<String>, String> {
    let others = doc.layer_configurations();
    let index = options.layers.configuration;
    let within = match index {
        Some(index) => format!(", as {} has them", configuration(path, &others, index)?),
        None => String::new(),
    };
    let layers = doc.layers_in(index);
    let tree = doc.layer_tree(index);
    let mut order = Order {
        layers: &layers,
        met: BTreeSet::new(),
        lines: Vec::new(),
    };
    order.say(&tree.nodes, 2);

    let mut lines = vec![format!("{path}: {}{within}", counted(layers.len()))];
    for (at, layer) in layers.iter().enumerate() {
        let is = [
            (!layer.visible, "hidden"),
            (layer.locked, "locked"),
            (!order.met.contains(&layer.reference), "unlisted"),
        ];
        let is = is.iter().filter(|(is, _)| *is).map(|(_, is)| *is);
        let is: Vec<&str> = is.collect();
        let mut line = format!("  {} ({})", called(at, layer), layer.reference);
        if !is.is_empty() {
            line.push_str(&format!(" [{}]", is.join(", ")));
        }
        lines.push(line);
    }
    if !order.lines.is_empty() {
        lines.push("  listed as:".to_string());
        lines.append(&mut order.lines);
    }
    if tree.cut {
        lines.push("  and more that was not read".to_string());
    }
    lines.extend(configurations(&others));
    crate::sound()?;
    Ok(lines)
}

/// The order that a reader lists the layers in, and those that are in it.
struct Order<'a> {
    layers: &'a [OptionalGroup],
    met: BTreeSet<ObjRef>,
    lines: Vec<String>,
}

impl Order<'_> {
    /// A line for each of `nodes` and of what is beneath it, further in the deeper it is.
    fn say(&mut self, nodes: &[LayerNode], depth: usize) {
        for node in nodes {
            let (line, beneath) = match node {
                LayerNode::Group {
                    reference,
                    name,
                    children,
                    ..
                } => {
                    self.met.insert(*reference);
                    let is = |layer: &OptionalGroup| layer.reference == *reference;
                    let line = match self.layers.iter().position(is) {
                        Some(at) => format!("layer {}: {name:?}", at + 1),
                        None => format!("no layer of the document: {name:?} ({reference})"),
                    };
                    (line, children)
                }
                LayerNode::Label { text, children } => (format!("{text:?}"), children),
                LayerNode::Nested { children } => ("of no name".to_string(), children),
            };
            self.lines.push(format!("{}{line}", "  ".repeat(depth)));
            self.say(beneath, depth + 1);
        }
    }
}

/// `tpdf layers add <file.pdf> --name NAME [--hidden | --when always|view|print] [--page N |
/// --pages LIST] [--number LIST] [--subtype LIST] --out FILE`: a layer of that name after the
/// ones there are, and in it the annotations that the flags name, if any does.
pub(crate) fn add(options: &Options) -> Result<Vec<String>, String> {
    const COMMAND: &str = "layers add";
    let own = [&["--name", "--hidden", "--when"], &annots::PICKED[..]].concat();
    takes(options, COMMAND, &own)?;
    let out = needs_out(options, COMMAND, "FILE")?;
    let name = options.name.as_deref().filter(|name| !name.is_empty());
    let name = name.ok_or("layers add needs --name NAME, what the layer is called")?;
    let hidden = is_given(options, "--hidden");
    let (visible, usage) = match options.furniture.when.unwrap_or_default() {
        Occasion::Always => (!hidden, LayerUsage::default()),
        _ if hidden => {
            return Err(
                "--hidden is a layer that a reader's user turns on, and --when one that a \
                 reader turns on and off by itself: choose one of the two"
                    .to_string(),
            )
        }
        occasion => {
            let viewed = occasion == Occasion::Viewed;
            let usage = LayerUsage {
                view: Some(viewed),
                print: Some(!viewed),
                ..LayerUsage::default()
            };
            (viewed, usage)
        }
    };
    let path = only_input(options, COMMAND)?;
    let doc = open_input(path, options)?;
    let mut editor = doc.editor();
    let inputs = [(path, doc.is_encrypted())];
    check(&editor, &rewrite(), &inputs, "adding a layer to it")?;
    let picked = match annots::PICKED.iter().any(|flag| is_given(options, flag)) {
        true => {
            let of = write_pages(options, doc.page_count(), path)?;
            annotations(options, path, &editor, &of)?
        }
        false => Vec::new(),
    };

    let layer = editor.add_layer(name, visible, &usage);
    let how = match (visible, usage.print) {
        (true, None) => "shown",
        (false, None) => "hidden",
        (true, _) => "shown on a screen alone",
        (false, _) => "shown in a print alone",
    };
    let mut lines = vec![format!("  {path}: the layer {name:?}, {how}")];
    let mut within = 0usize;
    for (page, at, named) in picked {
        let annotation = annotate::reference_of(&mut editor, page, at);
        match annotation.is_some_and(|it| editor.set_layer_of(it, Some(layer))) {
            true => {
                within += 1;
                lines.push(format!("  in it {named}"));
            }
            false => lines.push(format!("  not in it, since it is not whole, {named}")),
        }
    }
    if within > 0 {
        let within = plural(within, "annotation", "annotations");
        lines[0].push_str(&format!(", with {within} in it"));
    }
    lines.extend(save_to(options, &mut editor, out, rewrite())?);
    Ok(lines)
}

/// The annotations of the pages `of` that the flags name, each by its page, its place there and
/// what a line calls it.
fn annotations(
    options: &Options,
    path: &str,
    editor: &DocumentEditor,
    of: &[u32],
) -> Result<Vec<(u32, usize, String)>, String> {
    annots::numbers_are_of_one(options, path, of, editor.page_count())?;
    let mut picked = Vec::new();
    let mut unseen = options.subtypes.clone().unwrap_or_default();
    for &page in of {
        let read = |first| {
            annotate::on_page_from(editor, page, first)
                .ok_or_else(|| format!("{path}: page {} could not be read", page + 1))
        };
        let listed = each(read, |at, annotation| {
            unseen.retain(|name| name != annotation.kind.as_name());
            if is_asked(options, at, annotation) {
                picked.push((page, at, named(page, at, annotation)));
            }
            Ok(())
        })?;
        annots::numbers_are_there(options, page, listed).map_err(|e| format!("{path}: {e}"))?;
    }
    annots::subtypes_are_known(path, &unseen)?;
    Ok(picked)
}

/// `tpdf layers set <file.pdf> [--show LAYERS]... [--hide LAYERS]... [--configuration N] --out
/// FILE`: which layers are shown where the document is opened, or in another configuration.
pub(crate) fn set(options: &Options) -> Result<Vec<String>, String> {
    const COMMAND: &str = "layers set";
    takes(options, COMMAND, &["--show", "--hide", "--configuration"])?;
    let out = needs_out(options, COMMAND, "FILE")?;
    if options.layers.turned.is_empty() {
        return Err(format!(
            "{COMMAND} needs which layers to turn: --show LAYERS, --hide LAYERS or both"
        ));
    }
    let path = only_input(options, COMMAND)?;
    let doc = open_input(path, options)?;
    let mut editor = doc.editor();
    let inputs = [(path, doc.is_encrypted())];
    check(&editor, &rewrite(), &inputs, "turning its layers")?;
    let index = options.layers.configuration;
    let within = match index {
        Some(index) => {
            let of = configuration(path, &doc.layer_configurations(), index)?;
            format!(" in {of}")
        }
        None => String::new(),
    };
    let layers = doc.layers_in(index);
    let asked = asked(options, path, &layers)?;

    // Those that are hidden first: one that is shown hides the others of a collection of which
    // one at most is shown, and hiding them again is nothing.
    let (show, hide): (Vec<_>, Vec<_>) = asked.iter().partition(|(_, shown)| **shown);
    for (at, shown) in hide.iter().chain(&show) {
        let layer = layers.get(**at).map(|layer| layer.reference);
        if !layer.is_some_and(|layer| editor.set_layer_visible_in(index, layer, **shown)) {
            return Err(format!("{path}: layer {} could not be turned", **at + 1));
        }
    }
    let counts = [(show.len(), "shown"), (hide.len(), "hidden")];
    let counts = counts.iter().filter(|(count, _)| *count > 0);
    let counts: Vec<String> = counts
        .map(|(count, how)| format!("{} {how}", counted(*count)))
        .collect();
    let first = format!("  {path}: {}{within}", counts.join(" and "));
    let turned = Turned {
        layers: &layers,
        asked: &asked,
        index,
    };
    let (saved, mut turned) = turned.save(options, &mut editor)?;
    let mut lines = vec![first];
    lines.append(&mut turned);
    lines.extend(saved.write(out)?);
    Ok(lines)
}

/// The layers that `--show` and `--hide` name, by their places among `layers`, and whether each
/// is to be shown.
fn asked(
    options: &Options,
    path: &str,
    layers: &[OptionalGroup],
) -> Result<BTreeMap<usize, bool>, String> {
    let mut asked = BTreeMap::new();
    for (which, shown) in &options.layers.turned {
        let places: Vec<usize> = match which {
            Which::Numbers(ranges) => {
                if let Some((_, last)) = ranges.iter().find(|(_, last)| *last >= layers.len()) {
                    let (has, number) = (counted(layers.len()), last.saturating_add(1));
                    return Err(format!("{path} has {has}, so there is no layer {number}"));
                }
                let ranges = ranges.iter();
                ranges.flat_map(|(first, last)| *first..=*last).collect()
            }
            Which::Named(name) => {
                let named = layers.iter().enumerate();
                let named = named.filter(|(_, layer)| layer.name == *name);
                named.map(|(at, _)| at).collect()
            }
        };
        if let (Which::Named(name), true) = (which, places.is_empty()) {
            return Err(format!("{path}: no layer is called {name:?}"));
        }
        for at in places {
            let before = asked.insert(at, *shown);
            if before.is_some_and(|before| before != *shown) {
                let both = "is asked to be shown and to be hidden";
                return Err(format!("layer {} {both}", at + 1));
            }
        }
    }
    Ok(asked)
}

/// `tpdf layers choose <file.pdf> --configuration N --out FILE`: the configuration that the
/// document opens in, made the one of that number.
pub(crate) fn choose(options: &Options) -> Result<Vec<String>, String> {
    const COMMAND: &str = "layers choose";
    takes(options, COMMAND, &["--configuration"])?;
    let out = needs_out(options, COMMAND, "FILE")?;
    let index = options.layers.configuration;
    let index = index.ok_or("layers choose needs --configuration N, which one it is to be")?;
    let path = only_input(options, COMMAND)?;
    let doc = open_input(path, options)?;
    let mut editor = doc.editor();
    let inputs = [(path, doc.is_encrypted())];
    check(&editor, &rewrite(), &inputs, "turning its layers")?;
    let chosen = configuration(path, &doc.layer_configurations(), index)?;
    if !editor.choose_layer_configuration(index) {
        return Err(format!(
            "{path}: {chosen}, is for something else than viewing, which the one that a \
             document opens in is always for"
        ));
    }
    let shown = doc.layers_in(Some(index)).into_iter().enumerate();
    let asked = shown.map(|(at, layer)| (at, layer.visible)).collect();
    let layers = doc.layers();
    let turned = Turned {
        layers: &layers,
        asked: &asked,
        index: None,
    };
    let (saved, mut turned) = turned.save(options, &mut editor)?;
    let mut lines = vec![format!("  {path}: opens in what was {chosen}")];
    lines.append(&mut turned);
    lines.extend(configurations(&saved.document.layer_configurations()));
    lines.extend(saved.write(out)?);
    Ok(lines)
}

/// Layers that a command turns on and off.
struct Turned<'a> {
    /// The document's layers, as they were.
    layers: &'a [OptionalGroup],
    /// Whether each is to be shown that the command was asked about, by its place.
    asked: &'a BTreeMap<usize, bool>,
    /// The configuration they are turned in, or `None` for the one the document opens in.
    index: Option<usize>,
}

/// A document as it is to be written.
struct Written {
    how: SaveOptions,
    saved: Saved,
    document: Document,
}

impl Written {
    /// Writes it as `out`, and returns what is to be said of that.
    fn write(&self, out: &str) -> Result<Vec<String>, String> {
        let pages = usize::try_from(self.document.page_count()).unwrap_or(usize::MAX);
        write_saved(&self.how, out, pages, &self.saved)
    }
}

impl Turned<'_> {
    /// Saves `editor` as every writing command does. Returns what that makes, in which each
    /// layer is as it was asked for, and a line for each layer that was not so before and for
    /// each that turned with those.
    fn save(
        &self,
        options: &Options,
        editor: &mut DocumentEditor,
    ) -> Result<(Written, Vec<String>), String> {
        let how = save_options(options, rewrite())?;
        let saved = save(editor, &how);
        let document = Document::open(&saved.bytes[..]).map_err(|e| e.to_string())?;
        let mut lines = Vec::new();
        let now = document.layers_in(self.index);
        for (at, (was, now)) in self.layers.iter().zip(&now).enumerate() {
            let asked = self.asked.get(&at);
            if asked.is_some_and(|shown| *shown != now.visible) {
                let layer = called(at, was);
                return Err(match now.visible {
                    true => format!(
                        "{layer} would be shown all the same: the configuration is for another \
                         intent than the layer is"
                    ),
                    false => format!(
                        "{layer} would be hidden all the same: of a collection that it is in one \
                         layer at most is shown at a time"
                    ),
                });
            }
            if was.visible != now.visible {
                let how = if now.visible { "shown" } else { "hidden" };
                let with = if asked.is_some() { "" } else { " with it" };
                lines.push(format!("  {how}{with} {}", called(at, now)));
            }
        }
        let written = Written {
            how,
            saved,
            document,
        };
        Ok((written, lines))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::writing::tests::{fixture, held, parse, reopen, scratch, write};
    use crate::written_support::authored;
    use std::path::Path;
    use tinker_pdf::{
        LayerBase, LayerEntry, LayerOptions, NewLayerConfiguration, RenderOptions, WriteOptions,
    };

    /// What `layers list` prints of the one file that `args` name.
    fn listed(args: &[&str]) -> Result<Vec<String>, String> {
        let options = parse(args);
        let path = options.files.first().expect("a file");
        list_lines(&options, path, &reopen(path, None))
    }

    /// The annotations of the committed fixture in three layers, as the facade puts them there:
    /// a draft, which is locked, and two languages of which one is shown at a time, with two
    /// more ways to show them beside the one that the document opens in.
    fn layered(dir: &str) -> String {
        let mut editor = reopen(&fixture("annotations.pdf"), None).editor();
        let usage = LayerUsage::default();
        let [draft, german, french] = [("Draft", true), ("Deutsch", true), ("Français", false)]
            .map(|(name, visible)| editor.add_layer(name, visible, &usage));
        for (at, layer) in [(1, draft), (5, german), (6, french)] {
            let annotation = annotate::reference_of(&mut editor, 0, at);
            assert!(editor.set_layer_of(annotation.expect("it is there"), Some(layer)));
        }
        let entry = |layer| LayerEntry::Layer(layer, Vec::new());
        let languages = vec![entry(german), entry(french)];
        let order = [LayerEntry::Label("Languages".to_string(), languages)];
        assert!(editor.set_layer_order(None, Some(&order)));
        assert!(editor.set_radio_layers(None, Some(&[vec![german, french]])));
        assert!(editor.set_layer_locked(None, draft, true));
        for configuration in [
            NewLayerConfiguration {
                creator: Some("The office".to_string()),
                off: vec![german],
                ..NewLayerConfiguration::new("Auf Französisch")
            },
            NewLayerConfiguration {
                base: LayerBase::Off,
                order: Some(vec![entry(draft)]),
                ..NewLayerConfiguration::new("Nothing")
            },
        ] {
            assert!(editor.add_layer_configuration(&configuration).is_some());
        }
        let bytes = editor.save(&WriteOptions::default());
        authored("the fixture in layers", &bytes[..]);
        write(dir, "layers.pdf", &bytes)
    }

    /// What the facade writes as a command does, once `edit` has changed the file at `path`.
    fn by_the_facade(path: &str, edit: impl FnOnce(&mut DocumentEditor)) -> Vec<u8> {
        let mut editor = reopen(path, None).editor();
        edit(&mut editor);
        let how = SaveOptions {
            write: rewrite(),
            ..SaveOptions::default()
        };
        save(&mut editor, &how).bytes
    }

    /// What a command says before it says what it wrote.
    fn before_written(lines: &[String]) -> &[String] {
        let wrote = lines.iter().position(|line| line.starts_with("wrote "));
        &lines[..wrote.expect("a file is written")]
    }

    /// Every layer is on a line as the facade has it, in the configuration that is asked for,
    /// with the order they are listed in and the configurations there are.
    #[test]
    fn list_prints_the_facades_layers() {
        let dir = scratch("layers-list");
        for name in ["annotations.pdf", "simple-text.pdf"] {
            let path = fixture(name);
            assert_eq!(listed(&[&path]), Ok(vec![format!("{path}: no layers")]));
        }
        let path = layered(&dir);
        let layers = reopen(&path, None).layers();
        let at: Vec<ObjRef> = layers.iter().map(|layer| layer.reference).collect();
        let others = [
            "  configuration 1: \"Auf Französisch\", by \"The office\"",
            "  configuration 2: \"Nothing\"",
        ];
        let says = |lines: &[String]| Ok([lines, &others.map(str::to_string)].concat());
        let languages = [
            "  listed as:".to_string(),
            "    \"Languages\"".to_string(),
            "      layer 2: \"Deutsch\"".to_string(),
            "      layer 3: \"Français\"".to_string(),
        ];
        let opened = [
            format!("{path}: 3 layers"),
            format!("  layer 1: \"Draft\" ({}) [locked, unlisted]", at[0]),
            format!("  layer 2: \"Deutsch\" ({})", at[1]),
            format!("  layer 3: \"Français\" ({}) [hidden]", at[2]),
        ];
        let opened = [&opened[..], &languages].concat();
        assert_eq!(listed(&[&path]), says(&opened));
        // What nobody is to turn or to know of as the file is opened is so in the others too.
        let french = [
            format!("{path}: 3 layers, as configuration 1, \"Auf Französisch\" has them"),
            format!("  layer 1: \"Draft\" ({}) [locked, unlisted]", at[0]),
            format!("  layer 2: \"Deutsch\" ({}) [hidden]", at[1]),
            format!("  layer 3: \"Français\" ({})", at[2]),
        ];
        let french = [&french[..], &languages].concat();
        assert_eq!(listed(&[&path, "--configuration", "1"]), says(&french));
        let nothing = [
            format!("{path}: 3 layers, as configuration 2, \"Nothing\" has them"),
            format!("  layer 1: \"Draft\" ({}) [hidden]", at[0]),
            format!("  layer 2: \"Deutsch\" ({}) [hidden, unlisted]", at[1]),
            format!("  layer 3: \"Français\" ({}) [hidden, unlisted]", at[2]),
            "  listed as:".to_string(),
            "    layer 1: \"Draft\"".to_string(),
        ];
        assert_eq!(listed(&[&path, "--configuration", "2"]), says(&nothing));
        let every = [
            (None, &opened[..]),
            (Some(0), &french[..]),
            (Some(1), &nothing[..]),
        ];
        for (configuration, layers) in every {
            let has = reopen(&path, None).layers_in(configuration);
            for (layer, line) in has.iter().zip(&layers[1..]) {
                assert_eq!(layer.visible, !line.contains("hidden"), "{line}");
                assert_eq!(layer.locked, line.contains("locked"), "{line}");
            }
        }
        assert_eq!(
            listed(&[&path, "--configuration", "3"]),
            Err(format!(
                "{path} has 2 configurations beside the one it opens in, so there is no \
                 configuration 3"
            ))
        );
    }

    /// A layer is added as the facade adds one, seen when it is asked to be, and in it are the
    /// annotations that the flags name: the output is the facade's own, byte for byte.
    #[test]
    fn add_writes_what_the_facade_does() {
        let dir = scratch("layers-add");
        let source = fixture("annotations.pdf");
        let when = |view: bool| LayerUsage {
            view: Some(view),
            print: Some(!view),
            ..LayerUsage::default()
        };
        let always = LayerUsage::default();
        let (none, every) = (Vec::new(), (0..10).map(|at| (0, at)).collect::<Vec<_>>());
        for (number, (flags, visible, usage, within, how)) in [
            (&[][..], true, always, none.clone(), "shown"),
            (
                &["--when", "always", "--hidden"],
                false,
                always,
                none.clone(),
                "hidden",
            ),
            (
                &["--when", "view"],
                true,
                when(true),
                none.clone(),
                "shown on a screen alone",
            ),
            (
                &["--when", "print"],
                false,
                when(false),
                none,
                "shown in a print alone",
            ),
            (
                &["--page", "1"],
                true,
                always,
                every,
                "shown, with 10 annotations in it",
            ),
            (
                &["--page", "1", "--number", "2,10"],
                true,
                always,
                vec![(0, 1), (0, 9)],
                "shown, with 2 annotations in it",
            ),
            (
                &["--subtype", "Line", "--hidden"],
                false,
                always,
                vec![(1, 0)],
                "hidden, with 1 annotation in it",
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let out = format!("{dir}/{number}.pdf");
            let args = [
                &[source.as_str(), "--name", "Notes — é", "--out", &out],
                flags,
            ]
            .concat();
            let lines = add(&parse(&args)).expect("it is added");
            assert_eq!(
                lines[0],
                format!("  {source}: the layer \"Notes — é\", {how}")
            );
            let said = &before_written(&lines)[1..];
            assert_eq!(said.len(), within.len(), "{lines:#?}");
            assert!(said
                .iter()
                .all(|line| line.starts_with("  in it annotation ")));
            let facades = by_the_facade(&source, |editor| {
                let layer = editor.add_layer("Notes — é", visible, &usage);
                for (page, at) in within {
                    let annotation = annotate::reference_of(editor, page, at);
                    assert!(editor.set_layer_of(annotation.expect("it is there"), Some(layer)));
                }
            });
            assert!(
                std::fs::read(&out).expect("the output") == facades,
                "{flags:?}"
            );
            held("the file with a layer", (&source, None), &out, None);
            let layers = reopen(&out, None).layers();
            assert_eq!(layers.len(), 1);
            assert_eq!(
                (layers[0].name.as_str(), layers[0].visible),
                ("Notes — é", visible)
            );
        }
    }

    /// The layers named are shown and hidden as the facade does it, in the configuration that is
    /// asked for, and what turned is said: also what turned with them.
    #[test]
    fn set_writes_what_the_facade_does() {
        let dir = scratch("layers-set");
        let source = layered(&dir);
        for (number, (flags, turned, said)) in [
            (
                &["--hide", "1"][..],
                (None, vec![(0, false)]),
                &["1 layer hidden", "hidden layer 1: \"Draft\""][..],
            ),
            (
                &["--show", "Français", "--hide", "Draft"],
                (None, vec![(0, false), (2, true)]),
                &[
                    "1 layer shown and 1 layer hidden",
                    "hidden layer 1: \"Draft\"",
                    "hidden with it layer 2: \"Deutsch\"",
                    "shown layer 3: \"Français\"",
                ],
            ),
            (
                &["--show", "1-2", "--configuration", "2"],
                (Some(1), vec![(0, true), (1, true)]),
                &[
                    "2 layers shown in configuration 2, \"Nothing\"",
                    "shown layer 1: \"Draft\"",
                    "shown layer 2: \"Deutsch\"",
                ],
            ),
            (
                &["--hide", "3", "--hide", "2,3"],
                (None, vec![(1, false), (2, false)]),
                &["2 layers hidden", "hidden layer 2: \"Deutsch\""],
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let out = format!("{dir}/{number}.pdf");
            let args = [&[source.as_str(), "--out", &out], flags].concat();
            let lines = set(&parse(&args)).expect("they are turned");
            let expected = said.iter().enumerate().map(|(at, line)| match at {
                0 => format!("  {source}: {line}"),
                _ => format!("  {line}"),
            });
            assert_eq!(before_written(&lines), expected.collect::<Vec<_>>());
            let layers = reopen(&source, None).layers();
            let (configuration, turned) = turned;
            let facades = by_the_facade(&source, |editor| {
                for (at, shown) in &turned {
                    let layer = layers[*at].reference;
                    assert!(editor.set_layer_visible_in(configuration, layer, *shown));
                }
            });
            assert!(
                std::fs::read(&out).expect("the output") == facades,
                "{flags:?}"
            );
            held(
                "the file with its layers turned",
                (&source, None),
                &out,
                None,
            );
            let now = reopen(&out, None).layers_in(configuration);
            assert!(turned.iter().all(|(at, shown)| now[*at].visible == *shown));
        }
    }

    /// The configuration chosen is the one that the output opens in, as the facade makes it, and
    /// the pages draw as they did in it before; the one it opened in is in its place.
    #[test]
    fn choose_writes_what_the_facade_does() {
        let dir = scratch("layers-choose");
        let source = layered(&dir);
        let draws = |path: &str, configuration| {
            let options = RenderOptions {
                layers: LayerOptions {
                    configuration,
                    ..LayerOptions::default()
                },
                ..RenderOptions::default()
            };
            reopen(path, None)
                .page(0)
                .expect("a page")
                .render(&options)
                .data
        };
        for (number, said) in [
            (
                "1",
                vec![
                    "opens in what was configuration 1, \"Auf Französisch\"",
                    "hidden layer 2: \"Deutsch\"",
                    "shown layer 3: \"Français\"",
                    "configuration 1: \"Default\"",
                    "configuration 2: \"Nothing\"",
                ],
            ),
            (
                "2",
                vec![
                    "opens in what was configuration 2, \"Nothing\"",
                    "hidden layer 1: \"Draft\"",
                    "hidden layer 2: \"Deutsch\"",
                    "configuration 1: \"Auf Französisch\", by \"The office\"",
                    "configuration 2: \"Default\"",
                ],
            ),
        ] {
            let out = format!("{dir}/{number}.pdf");
            let args = [&source, "--configuration", number, "--out", &out];
            let lines = choose(&parse(&args)).expect("it is chosen");
            let expected = said.iter().enumerate().map(|(at, line)| match at {
                0 => format!("  {source}: {line}"),
                _ => format!("  {line}"),
            });
            assert_eq!(before_written(&lines), expected.collect::<Vec<_>>());
            let index = number.parse::<usize>().expect("a number") - 1;
            let facades = by_the_facade(&source, |editor| {
                assert!(editor.choose_layer_configuration(index));
            });
            assert!(
                std::fs::read(&out).expect("the output") == facades,
                "{number}"
            );
            held(
                "the file in another configuration",
                (&source, None),
                &out,
                None,
            );
            assert!(draws(&out, None) == draws(&source, Some(index)), "{number}");
            assert!(draws(&out, Some(index)) == draws(&source, None), "{number}");
        }
        assert!(draws(&source, None) != draws(&source, Some(0)));
    }

    /// Nothing is turned, chosen or put in a layer on a guess, and nothing is written then.
    #[test]
    fn what_cannot_be_told_is_refused() {
        let dir = scratch("layers-refused");
        let (source, plain) = (layered(&dir), fixture("annotations.pdf"));
        let out = format!("{dir}/out.pdf");
        type Command = fn(&Options) -> Result<Vec<String>, String>;
        let commands: [(Command, &str, &[&str], String); 17] = [
            (
                add,
                &plain,
                &[],
                "layers add needs --name NAME, what the layer is called".into(),
            ),
            (
                add,
                &plain,
                &["--name", "Notes", "--number", "3"],
                format!(
                    "{plain} has 2 pages, and --number counts those of one: say which with --page"
                ),
            ),
            (
                add,
                &plain,
                &["--name", "Notes", "--page", "2", "--number", "1-3"],
                format!("{plain}: page 2 has 2 annotations, so there is no annotation 3"),
            ),
            (
                add,
                &plain,
                &["--name", "Notes", "--subtype", "highlight"],
                format!("{plain} has no highlight annotation, and ISO 32000 defines none"),
            ),
            (
                add,
                &plain,
                &["--name", "Notes", "--hidden", "--when", "view"],
                "--hidden is a layer that a reader's user turns on, and --when one that a \
                 reader turns on and off by itself: choose one of the two"
                    .into(),
            ),
            (
                add,
                &plain,
                &["--name", "Notes", "--show", "1"],
                "layers add takes no --show".into(),
            ),
            (
                set,
                &source,
                &[],
                "layers set needs which layers to turn: --show LAYERS, --hide LAYERS or both"
                    .into(),
            ),
            (
                set,
                &source,
                &["--show", "2-4"],
                format!("{source} has 3 layers, so there is no layer 4"),
            ),
            (
                set,
                &plain,
                &["--show", "1"],
                format!("{plain} has no layers, so there is no layer 1"),
            ),
            (
                set,
                &source,
                &["--hide", "Entwurf"],
                format!("{source}: no layer is called \"Entwurf\""),
            ),
            (
                set,
                &source,
                &["--hide", "1", "--show", "Draft"],
                "layer 1 is asked to be shown and to be hidden".into(),
            ),
            (
                set,
                &source,
                &["--show", "2,3"],
                "layer 2: \"Deutsch\" would be hidden all the same: of a collection that it is in \
                 one layer at most is shown at a time"
                    .into(),
            ),
            (
                set,
                &source,
                &["--show", "1", "--configuration", "7"],
                format!(
                    "{source} has 2 configurations beside the one it opens in, so there is no \
                     configuration 7"
                ),
            ),
            (
                choose,
                &source,
                &[],
                "layers choose needs --configuration N, which one it is to be".into(),
            ),
            (
                choose,
                &plain,
                &["--configuration", "1"],
                format!(
                    "{plain} has no configuration beside the one it opens in, so there is no \
                     configuration 1"
                ),
            ),
            (
                choose,
                &source,
                &["--configuration", "1", "--hide", "1"],
                "layers choose takes no --hide".into(),
            ),
            (
                choose,
                &source,
                &["--configuration", "1", "--fonts", "keep"],
                "layers choose takes no --fonts; it names faces to draw with, and what happens \
                 to the embedded programs is --font-policy subset|keep"
                    .into(),
            ),
        ];
        for (command, path, flags, why) in commands {
            let args = [&[path, "--out", &out], flags].concat();
            assert_eq!(command(&parse(&args)), Err(why), "{flags:?}");
        }
        assert!(!Path::new(&out).exists(), "nothing is written");

        for (flags, why) in [
            (["--show", "0"], "layers are numbered from 1"),
            (["--hide", "1,3-2"], "`--hide 1,3-2`: `3-2` runs backwards"),
            (
                ["--configuration", "0"],
                "configurations are numbered from 1",
            ),
            (
                ["--configuration", "x"],
                "`--configuration x` is not a number",
            ),
        ] {
            let args: Vec<String> = flags.iter().map(|flag| (*flag).to_string()).collect();
            assert_eq!(Options::parse(&args).err().as_deref(), Some(why));
        }
        // What only looks like a number is a name, and so is one with a comma in it.
        for raw in ["2nd floor", "1, 2 and 3", "", "-", "٣"] {
            assert_eq!(which("--show", raw), Ok(Which::Named(raw.to_string())));
        }
    }
}
