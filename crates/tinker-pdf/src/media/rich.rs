//! Rich media (ISO 32000-2 13.7): the files that a document has for an annotation to play, how
//! they go together, and when they are played.

use std::mem::size_of;

use tinker_pdf_cos::{limits, trees, Action, Dict, ObjRef, Object, Resolve, Resolver};

use super::reader::Reader;
use super::MediaFile;
use crate::copies::{followed, value};
use crate::measure::{name_of, number, one_of};
use crate::three_d::{self, ActivatedBy, AnimationStyle, DeactivatedBy, Units, View, Window};

/// What a rich media annotation has (Table 333).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct RichMedia {
    /// `/RichMediaContent`, where it is an object of its own: several annotations may have one
    /// content between them.
    pub content: Option<ObjRef>,
    /// `/Assets`: the files that are here to be played, and those that these ask for by name, in
    /// the order of their names.
    pub assets: Vec<RichMediaAsset>,
    /// `/Configurations`: the ways in which files are played together. The annotation is in one
    /// of them at a time.
    pub configurations: Vec<RichMediaConfiguration>,
    /// `/Views`: where the 3D artworks among them are seen from.
    pub views: Vec<RichMediaView>,
    /// `/Activation` of the settings.
    pub activation: RichMediaActivation,
    /// `/Condition` of the settings' `/Deactivation`: what ends it.
    pub deactivated: DeactivatedBy,
    /// `/3DU`: the units that its 3D artworks are in.
    pub units: Option<Units>,
}

impl RichMedia {
    /// The configuration that the annotation is in when it is activated.
    #[must_use]
    pub fn configuration(&self) -> Option<&RichMediaConfiguration> {
        self.activation
            .configuration
            .as_ref()?
            .of(&self.configurations)
    }

    /// The view its 3D artwork is shown from then; `None` where there is none, and what a view
    /// has that states nothing holds.
    #[must_use]
    pub fn view(&self) -> Option<&RichMediaView> {
        self.activation.view.as_ref()?.of(&self.views)
    }
}

/// A file that rich media have (Table 341's `/Assets`).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct RichMediaAsset {
    /// The name by which another of the files may ask for it.
    pub name: String,
    /// The file.
    pub file: MediaFile,
}

/// Files that are played together (Table 342).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct RichMediaConfiguration {
    /// The configuration, where it is an object of its own.
    pub reference: Option<ObjRef>,
    /// `/Subtype`: what most of it is, or `None` where it is what its instances are.
    pub kind: Option<RichMediaKind>,
    /// `/Name`: what a person chooses it by.
    pub name: Option<String>,
    /// `/Instances`: the files.
    pub instances: Vec<RichMediaInstance>,
}

/// A file as it is played in a configuration (Table 343).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct RichMediaInstance {
    /// The instance, where it is an object of its own, by which
    /// [`Action::RichMediaExecute`] names it.
    pub reference: Option<ObjRef>,
    /// `/Subtype`: what it is.
    pub kind: Option<RichMediaKind>,
    /// `/Asset`: the file. It is one of [`RichMedia::assets`] where both have the same
    /// [`MediaFile::specification`], and it need not be.
    pub asset: Option<MediaFile>,
    /// `/Params`, which PDF 2.0 has no longer: what a Flash movie is given.
    pub parameters: Option<RichMediaParameters>,
}

/// What rich media are (Tables 342 and 343's `/Subtype`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum RichMediaKind {
    /// `/3D`: a 3D artwork.
    Artwork,
    /// `/Sound`.
    Sound,
    /// `/Video`.
    Video,
    /// `/Flash`: a Flash movie, which PDF 2.0 has no longer. It is often the player of a video
    /// that its [`RichMediaParameters::variables`] name.
    Flash,
    /// Any other name.
    Other(String),
}

/// What a Flash movie is given (Adobe's supplement to ISO 32000-1, extension level 3).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct RichMediaParameters {
    /// `/FlashVars`: names with their values.
    pub variables: Option<TextOrStream>,
    /// `/Binding`: where it is seen beside a 3D artwork.
    pub binding: RichMediaBinding,
    /// `/CuePoints`: what happens at times of a video.
    pub cue_points: Vec<CuePoint>,
    /// `/Settings`: how it was set up where the document was made.
    pub settings: Option<TextOrStream>,
}

/// Where a Flash movie is seen beside a 3D artwork (`/Binding`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum RichMediaBinding {
    /// `/None`: it is not beside one.
    #[default]
    None,
    /// `/Foreground`: before it.
    Foreground,
    /// `/Background`: behind it.
    Background,
    /// `/Material`: on the material of it that `/BindingMaterial` names.
    Material(String),
}

/// Something that happens at a time of a video (`/CuePoints`).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct CuePoint {
    /// `/Subtype`: whether it is there to be gone to (`/Navigation`), or to set something off
    /// (`/Event`), or `None` where that is not said.
    pub navigation: Option<bool>,
    /// `/Name`.
    pub name: Option<String>,
    /// `/Time`, as the file has it.
    pub time: Option<f64>,
    /// `/A`: what it sets off, as [`Document::actions_of`](crate::Document::actions_of) has it.
    pub actions: Vec<Action>,
}

/// A text, or the stream that has it.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TextOrStream {
    /// The text.
    Text(String),
    /// The stream, which is not decoded.
    Stream(ObjRef),
}

/// A view of a 3D artwork among rich media (13.6.4 and Table 344).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct RichMediaView {
    /// What any view has.
    pub view: View,
    /// `/Snapshot`: an image XObject of what is seen from it.
    pub snapshot: Option<ObjRef>,
    /// `/Params`: how instances stand in it (Table 345).
    pub states: Vec<InstanceState>,
}

/// How an instance stands in a view (Table 345).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct InstanceState {
    /// `/Instance`: the [`RichMediaInstance::reference`] of the instance.
    pub instance: Option<ObjRef>,
    /// `/Data`: its state, in words of its own.
    pub data: Option<TextOrStream>,
}

/// When rich media are played, and how (Table 335).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct RichMediaActivation {
    /// `/Condition`: what begins it.
    pub activated: ActivatedBy,
    /// `/Configuration`: the one it begins with, the first where none is stated, and `None` where
    /// there is none ([`RichMedia::configuration`]).
    pub configuration: Option<Chosen<RichMediaConfiguration>>,
    /// `/View`: the view it begins with, the first where none is stated, and `None` where there
    /// is none ([`RichMedia::view`]).
    pub view: Option<Chosen<RichMediaView>>,
    /// `/Animation`: how the motions of a 3D artwork are played.
    pub animation: AnimationStyle,
    /// `/Style` and `/Window` of `/Presentation`: the window it is shown in, apart from the page,
    /// or `None` where it is shown in its place on it.
    pub window: Option<Window>,
    /// `/Transparent` of `/Presentation`: whether the page is seen behind it.
    pub transparent: bool,
    /// `/NavigationPane`: whether the tree of a 3D artwork's models and views is shown.
    pub navigation: bool,
    /// `/Toolbar`: whether a toolbar is shown.
    pub toolbar: bool,
    /// `/PassContextClick`: whether a click of the other button is its own, and not the reader's.
    pub passes_context_click: bool,
    /// `/Scripts`: the files of the scripts that are run when a 3D artwork among it is brought to
    /// life. Nothing here runs them.
    pub scripts: Vec<MediaFile>,
}

/// One of a list that is named for a purpose.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Chosen<T> {
    /// The one at this place of the list.
    Listed(usize),
    /// One that is not in the list, as it should be.
    Unlisted(Box<T>),
}

impl<T> Chosen<T> {
    fn of<'t>(&'t self, list: &'t [T]) -> Option<&'t T> {
        match self {
            Chosen::Listed(at) => list.get(*at),
            Chosen::Unlisted(own) => Some(own),
        }
    }
}

impl Reader<'_> {
    pub(super) fn rich_media(&mut self, annotation: &Dict) -> RichMedia {
        let doc = self.doc;
        let none = Dict::default();
        let content = annotation.get(doc.intern(b"RichMediaContent"));
        let mut held = None;
        let entries = self.dict_at(annotation, b"RichMediaContent", &mut held);
        let shared = content.filter(|_| entries.is_some());
        let entries = entries.unwrap_or(&none);
        let mut held = None;
        let settings = self.dict_at(annotation, b"RichMediaSettings", &mut held);
        let settings = settings.unwrap_or(&none);
        let mut held = None;
        let deactivation = self.dict_at(settings, b"Deactivation", &mut held);
        let conditions = [
            (DeactivatedBy::PageClosed, &b"PC"[..]),
            (DeactivatedBy::PageHidden, b"PI"),
        ];
        let deactivated =
            deactivation.and_then(|dict| one_of(doc, dict, b"Condition", &conditions));
        let assets = self.assets(entries);
        let configurations = self.listed(entries, b"Configurations", Reader::configuration);
        let views = self.listed(entries, b"Views", Reader::rich_view);
        let mut held = None;
        let activation = self.dict_at(settings, b"Activation", &mut held);
        RichMedia {
            content: shared.and_then(Object::as_objref),
            activation: self.activation(activation.unwrap_or(&none), &configurations, &views),
            assets,
            configurations,
            views,
            deactivated: deactivated.unwrap_or(DeactivatedBy::Request),
            units: self.artworks().units(annotation),
        }
    }

    /// The reader of the dictionaries that these have of a 3D artwork's.
    fn artworks(&mut self) -> three_d::Reader<'_> {
        three_d::Reader::new(self.doc, &mut self.copies)
    }

    fn assets(&mut self, content: &Dict) -> Vec<RichMediaAsset> {
        let mut assets = Vec::new();
        let Some(tree) = content.get(self.doc.intern(b"Assets")) else {
            return assets;
        };
        // Any number of annotations may have the one tree.
        let (named, steps) = trees::name_tree_walked(self.doc, tree);
        if !self.copies.spend(steps.saturating_mul(size_of::<Object>())) {
            return assets;
        }
        for (name, entry) in named {
            if let (Some(name), Some(file)) = (self.decoded(&name), self.file(&entry)) {
                assets.push(RichMediaAsset { name, file });
            }
        }
        assets
    }

    /// What `read` makes of each dictionary of the array at `key`.
    fn listed<T>(
        &mut self,
        dict: &Dict,
        key: &[u8],
        read: impl Fn(&mut Self, Option<ObjRef>, &Dict) -> T,
    ) -> Vec<T> {
        let doc = self.doc;
        let mut held = None;
        let array = value(doc, dict, key, &mut held).and_then(Object::as_array);
        let mut list = Vec::new();
        for entry in array.into_iter().flatten().take(limits::MAX_ARRAY_LEN) {
            // Each is paid for whatever it is, since the array may be that of any number.
            if !self.copies.charge(size_of::<T>()) {
                break;
            }
            let mut held = None;
            let dict = followed(doc, entry, &mut held).as_dict();
            if let Some(dict) = dict.filter(|dict| self.pays(dict, 0)) {
                list.push(read(self, doc.object_named(entry), dict));
            }
        }
        list
    }

    fn configuration(&mut self, reference: Option<ObjRef>, dict: &Dict) -> RichMediaConfiguration {
        RichMediaConfiguration {
            reference,
            kind: self.kind(dict),
            name: self.text(dict, b"Name"),
            instances: self.listed(dict, b"Instances", Reader::instance),
        }
    }

    fn instance(&mut self, reference: Option<ObjRef>, dict: &Dict) -> RichMediaInstance {
        let mut held = None;
        let parameters = self.dict_at(dict, b"Params", &mut held);
        let asset = dict.get(self.doc.intern(b"Asset"));
        RichMediaInstance {
            reference,
            kind: self.kind(dict),
            asset: asset.and_then(|asset| self.file(asset)),
            parameters: parameters.map(|dict| self.parameters(dict)),
        }
    }

    fn kind(&mut self, dict: &Dict) -> Option<RichMediaKind> {
        let name = self.copies.name(self.doc, dict, b"Subtype")?;
        Some(match name.as_str() {
            "3D" => RichMediaKind::Artwork,
            "Sound" => RichMediaKind::Sound,
            "Video" => RichMediaKind::Video,
            "Flash" => RichMediaKind::Flash,
            _ => RichMediaKind::Other(name),
        })
    }

    fn parameters(&mut self, dict: &Dict) -> RichMediaParameters {
        RichMediaParameters {
            variables: self.text_or_stream(dict, b"FlashVars"),
            binding: match name_of(self.doc, dict, b"Binding").as_deref() {
                Some(b"Foreground") => RichMediaBinding::Foreground,
                Some(b"Background") => RichMediaBinding::Background,
                Some(b"Material") => {
                    let material = self.text(dict, b"BindingMaterial");
                    RichMediaBinding::Material(material.unwrap_or_default())
                }
                _ => RichMediaBinding::None,
            },
            cue_points: self.listed(dict, b"CuePoints", Reader::cue_point),
            settings: self.text_or_stream(dict, b"Settings"),
        }
    }

    fn cue_point(&mut self, _: Option<ObjRef>, dict: &Dict) -> CuePoint {
        let doc = self.doc;
        let kinds = [(true, &b"Navigation"[..]), (false, b"Event")];
        let resolver = self.actions.get_or_insert_with(|| Resolver::new(doc));
        CuePoint {
            navigation: one_of(doc, dict, b"Subtype", &kinds),
            time: number(doc, dict, b"Time"),
            actions: resolver.actions_of(dict),
            name: self.text(dict, b"Name"),
        }
    }

    fn text_or_stream(&mut self, dict: &Dict, key: &[u8]) -> Option<TextOrStream> {
        let entry = dict.get(self.doc.intern(key))?;
        let stream = self.doc.stream_named(entry).map(TextOrStream::Stream);
        stream.or_else(|| self.text(dict, key).map(TextOrStream::Text))
    }

    fn rich_view(&mut self, reference: Option<ObjRef>, dict: &Dict) -> RichMediaView {
        let doc = self.doc;
        let snapshot = dict.get(doc.intern(b"Snapshot"));
        RichMediaView {
            view: self.artworks().view(reference, dict),
            snapshot: snapshot.and_then(|image| doc.stream_named(image)),
            states: self.listed(dict, b"Params", |reader, _, dict| {
                let instance = dict.get(doc.intern(b"Instance"));
                InstanceState {
                    instance: instance.and_then(|instance| doc.object_named(instance)),
                    data: reader.text_or_stream(dict, b"Data"),
                }
            }),
        }
    }

    fn activation(
        &mut self,
        dict: &Dict,
        configurations: &[RichMediaConfiguration],
        views: &[RichMediaView],
    ) -> RichMediaActivation {
        let doc = self.doc;
        let conditions = [
            (ActivatedBy::PageOpened, &b"PO"[..]),
            (ActivatedBy::PageSeen, b"PV"),
        ];
        let none = Dict::default();
        let mut held = None;
        let shown = self.dict_at(dict, b"Presentation", &mut held);
        let shown = shown.unwrap_or(&none);
        let is = |key: &[u8]| {
            let mut held = None;
            value(doc, shown, key, &mut held).and_then(Object::as_bool) == Some(true)
        };
        let is_windowed = name_of(doc, shown, b"Style").as_deref() == Some(b"Windowed");
        let mut held = None;
        let scripts = value(doc, dict, b"Scripts", &mut held).and_then(Object::as_array);
        let scripts = scripts.into_iter().flatten().take(limits::MAX_ARRAY_LEN);
        RichMediaActivation {
            activated: one_of(doc, dict, b"Condition", &conditions).unwrap_or(ActivatedBy::Request),
            configuration: self.chosen(
                dict,
                b"Configuration",
                |reference| {
                    let named = |one: &RichMediaConfiguration| one.reference == Some(reference);
                    configurations.iter().position(named)
                },
                !configurations.is_empty(),
                Reader::configuration,
            ),
            view: self.chosen(
                dict,
                b"View",
                |reference| {
                    let named = |one: &RichMediaView| one.view.reference == Some(reference);
                    views.iter().position(named)
                },
                !views.is_empty(),
                Reader::rich_view,
            ),
            animation: self
                .artworks()
                .motions(dict, b"Animation", [b"PlayCount", b"Speed"], -1),
            window: is_windowed.then(|| self.artworks().window(shown)),
            transparent: is(b"Transparent"),
            navigation: is(b"NavigationPane"),
            toolbar: is(b"Toolbar"),
            passes_context_click: is(b"PassContextClick"),
            scripts: scripts.filter_map(|script| self.file(script)).collect(),
        }
    }

    /// The one that `key` names, by its place where `listed` finds it; the first of those there
    /// are where it names none.
    fn chosen<T>(
        &mut self,
        dict: &Dict,
        key: &[u8],
        listed: impl Fn(ObjRef) -> Option<usize>,
        is_any: bool,
        read: impl Fn(&mut Self, Option<ObjRef>, &Dict) -> T,
    ) -> Option<Chosen<T>> {
        let entry = dict.get(self.doc.intern(key));
        let reference = entry.and_then(|entry| self.doc.object_named(entry));
        if let Some(at) = reference.and_then(listed) {
            return Some(Chosen::Listed(at));
        }
        let mut held = None;
        let own = self.dict_at(dict, key, &mut held);
        let own = own.filter(|_| self.copies.charge(size_of::<T>()));
        match own {
            Some(own) => Some(Chosen::Unlisted(Box::new(read(self, reference, own)))),
            None => is_any.then_some(Chosen::Listed(0)),
        }
    }
}
