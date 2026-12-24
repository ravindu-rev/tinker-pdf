//! Movies (ISO 32000-1 13.4): what a movie annotation has, and how it is to be played.

use tinker_pdf_cos::{Dict, ObjRef, Object, Resolve, Resolver};

use super::reader::Reader;
use super::MediaFile;
use crate::copies::value;
use crate::form_actions::MoviePlaying;
use crate::measure::numbers;

/// A movie annotation (12.5.6.17 Table 186).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct MovieAnnotation {
    /// `/T`: its title, by which an action may name it
    /// ([`MovieTarget::Title`](crate::form_actions::MovieTarget::Title)).
    pub title: Option<String>,
    /// `/Movie`: the movie, or `None` where there is no dictionary of one.
    pub movie: Option<Movie>,
    /// `/A`: how it is played when the annotation is activated, with `None` for what is as
    /// Table 296 has it where nothing is stated. `None` for all of it where the annotation says
    /// that it is not played then; an action may play it all the same.
    pub playing: Option<MoviePlaying>,
}

/// A movie (13.4 Table 295).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Movie {
    /// `/F`: the file it is in, which says itself what it holds. `None` where the dictionary
    /// names none.
    pub file: Option<MediaFile>,
    /// `/Aspect`: how wide and how high its box is, in pixels, or `None` where that is not said,
    /// as it need not be of a movie that is nothing but sound.
    pub size: Option<(f64, f64)>,
    /// `/Rotate`: by how many degrees it is turned clockwise on the page: 0, 90, 180 or 270.
    pub rotation: u16,
    /// `/Poster`: what is shown where it is not being played.
    pub poster: MoviePoster,
}

/// What stands for a movie while it is not being played (Table 295's `/Poster`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum MoviePoster {
    /// `false`: nothing.
    #[default]
    None,
    /// `true`: the picture that the movie's own file has for that.
    Movie,
    /// This image XObject.
    Image(ObjRef),
}

impl Reader<'_> {
    pub(super) fn movie_annotation(&mut self, dict: &Dict) -> MovieAnnotation {
        let doc = self.doc;
        let mut held = None;
        let movie = self.dict_at(dict, b"Movie", &mut held);
        let mut held = None;
        let activation = value(doc, dict, b"A", &mut held);
        MovieAnnotation {
            title: self.text(dict, b"T"),
            movie: movie.map(|movie| self.movie(movie)),
            playing: match activation {
                Some(Object::Bool(false)) => None,
                Some(Object::Dict(activation)) => {
                    let resolver = self.actions.get_or_insert_with(|| Resolver::new(doc));
                    Some(resolver.movie_playing(activation))
                }
                _ => Some(MoviePlaying::default()),
            },
        }
    }

    fn movie(&mut self, dict: &Dict) -> Movie {
        let doc = self.doc;
        let mut held = None;
        let turned = value(doc, dict, b"Rotate", &mut held).and_then(Object::as_int);
        let turned = turned.filter(|degrees| degrees % 90 == 0);
        let mut held = None;
        let is_shown = value(doc, dict, b"Poster", &mut held).and_then(Object::as_bool);
        let image = dict.get(doc.intern(b"Poster"));
        let image = image.and_then(|image| doc.stream_named(image));
        Movie {
            file: dict.get(doc.intern(b"F")).and_then(|file| self.file(file)),
            size: numbers(doc, dict, b"Aspect")
                .filter(|size: &[f64; 2]| size.iter().all(|side| *side > 0.0))
                .map(|[width, height]| (width, height)),
            rotation: turned.map_or(0, |degrees| degrees.rem_euclid(360) as u16),
            poster: match (image, is_shown) {
                (Some(image), _) => MoviePoster::Image(image),
                (None, Some(true)) => MoviePoster::Movie,
                (None, _) => MoviePoster::None,
            },
        }
    }
}
