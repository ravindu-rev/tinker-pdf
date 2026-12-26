//! Multimedia (ISO 32000-1 13.2 to 13.4, and the rich media of ISO 32000-2 13.7): what a
//! document has for its host to play. Every document here is written out in its test, and what is
//! expected of it is what the test wrote, or what a formula that the test writes out makes of
//! that.

use std::sync::Arc;

use tinker_pdf::form_actions::{MovieMode, MoviePlaying, MovieTime, NamedFile, RenditionOperation};
use tinker_pdf::media::{
    AnnotationEvent, Asked, Chosen, ClipData, Fit, MediaAnnotation, MediaContent, MediaFile,
    MediaOffset, MediaRendition, MediaSource, MinimumDepth, MinimumSize, Monitor, MovieAnnotation,
    MoviePoster, NonViable, Offscreen, PlayDuration, PlayWindow, Rendition, RenditionKind,
    Resizing, RichMedia, RichMediaBinding, RichMediaKind, Screen, Software, SoftwareIdentifier,
    Sound, SoundEncoding, SoundError, TemporaryFiles, TextOrStream, WindowAnchor, WindowPosition,
};
use tinker_pdf::three_d::{ActivatedBy, AnimationStyle, DeactivatedBy, WindowPlace, WindowSize};
use tinker_pdf::write::{ExternalFiles, ExternalRefusal};
use tinker_pdf::{Action, Document, ObjRef, Object, Permissions, ResourceName, ResourceProvider};

/// An object of a file.
fn object(text: &str) -> Vec<u8> {
    text.as_bytes().to_vec()
}

/// A stream whose dictionary has `entries` beside its length.
fn stream(entries: &str, data: &[u8]) -> Vec<u8> {
    let mut out = format!("<< {entries} /Length {} >>\nstream\n", data.len()).into_bytes();
    out.extend(data);
    out.extend(b"\nendstream");
    out
}

/// A document of one page that has `annots` for its `/Annots` and whose catalog has `entries`,
/// its other objects from the fifth on.
fn opened(entries: &str, annots: &str, objects: &[Vec<u8>]) -> Document {
    let mut out = format!(
        "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R {entries} >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 300] /Annots {annots} >>\nendobj\n"
    )
    .into_bytes();
    for (index, object) in objects.iter().enumerate() {
        out.extend(format!("{} 0 obj\n", index + 5).bytes());
        out.extend(object);
        out.extend(b"\nendobj\n");
    }
    let size = objects.len() + 5;
    out.extend(format!("trailer\n<< /Size {size} /Root 1 0 R >>\n%%EOF\n").bytes());
    Document::open(out).expect("opens")
}

fn named(num: u32) -> ObjRef {
    ObjRef { num, gen: 0 }
}

/// The rendition that object 5 is, among these.
#[track_caller]
fn rendition(objects: &[&str]) -> Rendition {
    let objects: Vec<_> = objects.iter().map(|text| object(text)).collect();
    let doc = opened("", "[]", &objects);
    doc.rendition(&Object::Ref(named(5))).expect("a rendition")
}

#[track_caller]
fn medium(rendition: &Rendition) -> &MediaRendition {
    let RenditionKind::Media(medium) = &rendition.kind else {
        panic!("{:?}", rendition.kind);
    };
    medium
}

#[track_caller]
fn data(medium: &MediaRendition) -> &ClipData {
    let clip = medium.clip.as_ref().expect("a clip");
    clip.data.as_ref().expect("its data")
}

#[track_caller]
fn screen(annotation: &MediaAnnotation) -> &Screen {
    let MediaContent::Screen(screen) = &annotation.content else {
        panic!("{:?}", annotation.content);
    };
    screen
}

/// What a page lists, as it is read by itself: without a place in the page's list.
fn alone(annotation: &MediaAnnotation) -> MediaAnnotation {
    let mut alone = annotation.clone();
    alone.place = None;
    alone
}

/// What has to be honoured, and what is as well as can be.
fn must<T>(value: T) -> Asked<T> {
    Asked { value, must: true }
}
fn best<T>(value: T) -> Asked<T> {
    Asked { value, must: false }
}

/// AN-12.1: a screen annotation, the action that plays a choice of media on it, and each entry of
/// each table of 13.2 that these have, all of them with another value than their tables' defaults;
/// and the file of a clip, byte for byte.
#[test]
fn renditions_and_clips_parse() {
    let film: Vec<u8> = (0..=255).rev().chain([0x0D, 0x0A, 0x00]).collect();
    let annotation = "<< /Type /Annot /Subtype /Screen /Rect [180 140 20 30] /T (Trailer) \
        /A 6 0 R /AA << /PI << /S /Rendition /OP 1 /AN 5 0 R >> \
        /E << /S /Rendition /OP 2 /AN 5 0 R /Next << /S /Rendition /OP 3 /AN 5 0 R >> >> >> >>";
    let choice = "<< /Type /Rendition /S /SR /N (Choice) /R [8 0 R 9 0 R] \
        /MH << /C << /Type /MediaCriteria /C true /R 1000000 /A false /P [/1.5 /1.7] \
            /V [<< /U (vnd.adobe.swname:ADBE_Acrobat) /L [6] /H [9 0 5] /LI false /HI false \
                /OS [(win32) (macos)] >>] >> >> \
        /BE << /C << /C false /O true /S false /L [(de) (fr-CA)] /New 1 \
            /D << /V 24 /M 3 >> /Z << /Type /MinScreenSize /V [800 600] /M 2 >> >> >> >>";
    let large = "<< /S /MR /N (Large) /C 10 0 R /P 11 0 R /SP 12 0 R >>";
    let small = "<< /S /MR /C << /S /MCD /D 17 0 R >> >>";
    let part = "<< /Type /MediaClip /S /MCS /N (A part) /Alt [(en) (A part of it) () (Etwas)] \
        /D 13 0 R /MH << /B << /Type /MediaOffset /S /T /T << /S /S /V 10.5 >> >> >> \
        /BE << /E << /S /M /M (Chapter two) >> >> >>";
    let play =
        "<< /Type /MediaPlayParams /PL << /NU [<< /PID << /U (vnd.adobe.swname:Bad) >> >>] >> \
        /MH << /V 80 /C true /D << /Type /MediaDuration /S /T /T << /S /S /V 42 >> >> >> \
        /BE << /V 10 /F 2 /A false /RC 2.5 >> >>";
    let place = "<< /Type /MediaScreenParams /MH << /W 0 /M 4 /F << /D [320 200] /RT 3 /P 8 >> >> \
        /BE << /B [0.25 0.5 1] /O 0.75 /F << /Type /FWParams /D [1 1] /O 2 /T false /UC false \
            /R 2 /TT [(en) (A film)] >> >> >>";
    let inner = "<< /S /MCS /D 14 0 R /BE << /B << /S /F /F 20 >> /E << /S /F /F 900 >> >> >>";
    let clip = "<< /S /MCD /N (Film) /CT (video/mp4) /D 15 0 R /Alt [(en) (A film)] \
        /P << /Type /MediaPermissions /TF (TEMPACCESS) >> \
        /PL << /Type /MediaPlayers \
            /MU [<< /Type /MediaPlayerInfo /PID << /U (vnd.adobe.swname:One) >> >>] \
            /A [<< /PID << /U (vnd.adobe.swname:Two) >> >> \
                << /PID << /U (vnd.adobe.swname:Three) /L [2] >> >>] \
            /NU [<< /PID << /U (vnd.adobe.swname:Four) >> >>] >> \
        /MH << /BU (http://media.example/films/) >> >>";
    let file = "<< /Type /Filespec /F (film.mp4) /UF (Film.mp4) /Desc (The film) \
        /EF << /F 16 0 R >> >>";
    let doc = opened(
        "/Names << /Renditions << /Names [(Choice) 7 0 R (Large) 8 0 R] >> >>",
        "[5 0 R << /Subtype /Text /Rect [0 0 9 9] >>]",
        &[
            object(annotation),
            object("<< /S /Rendition /OP 4 /AN 5 0 R /R 7 0 R /JS (stop\\(\\)) >>"),
            object(choice),
            object(large),
            object(small),
            object(part),
            object(play),
            object(place),
            object(inner),
            object(clip),
            object(file),
            stream("/Type /EmbeddedFile /Subtype /text#2Fplain", &film),
            stream(
                "/Type /XObject /Subtype /Form /BBox [0 0 1 1]",
                b"0 0 1 1 re f",
            ),
        ],
    );

    // The annotation, and what its events set off.
    let listed = doc.page(0).expect("a page").media();
    let [annotation] = &listed[..] else {
        panic!("{listed:?}");
    };
    assert_eq!(annotation.place, Some(0));
    assert_eq!(doc.media(named(5)), Some(alone(annotation)));
    assert_eq!(doc.media(named(7)), None);
    assert_eq!(annotation.annotation, Some(named(5)));
    assert_eq!(annotation.rect, (20.0, 30.0, 180.0, 140.0));
    assert!(!annotation.incomplete);
    let screen = screen(annotation);
    assert_eq!(screen.title.as_deref(), Some("Trailer"));
    let operations = screen.actions.iter().map(|set_off| {
        let operations = set_off.actions.iter().map(|action| {
            let Action::Rendition(action) = action else {
                panic!("{action:?}");
            };
            assert_eq!(action.annotation, Some(named(5)));
            action.operation
        });
        (set_off.event, operations.collect::<Vec<_>>())
    });
    assert_eq!(
        operations.collect::<Vec<_>>(),
        [
            (
                AnnotationEvent::Activated,
                vec![Some(RenditionOperation::PlayOrResume)]
            ),
            (
                AnnotationEvent::CursorEntered,
                vec![
                    Some(RenditionOperation::Pause),
                    Some(RenditionOperation::Resume)
                ]
            ),
            (
                AnnotationEvent::PageHidden,
                vec![Some(RenditionOperation::Stop)]
            ),
        ]
    );
    let Action::Rendition(action) = &screen.actions[0].actions[0] else {
        unreachable!("read above");
    };

    // The choice, and what it asks of its host.
    let named_ones = doc.renditions();
    let names = named_ones.iter().map(|one| &*one.name);
    assert_eq!(names.collect::<Vec<_>>(), ["Choice", "Large"]);
    let choice = doc.rendition(action.rendition.as_ref().expect("a rendition"));
    let choice = choice.expect("a rendition");
    assert_eq!(choice, named_ones[0].rendition);
    assert_eq!(
        (choice.reference, &choice.non_viable),
        (Some(named(7)), &None)
    );
    assert_eq!(choice.name.as_deref(), Some("Choice"));
    assert!(!choice.incomplete);
    let criteria = &choice.criteria;
    assert_eq!(criteria.captions, Some(true));
    assert_eq!(criteria.audio_descriptions, Some(false));
    assert_eq!(criteria.overdubs, Some(true));
    assert_eq!(criteria.subtitles, Some(false));
    assert_eq!(criteria.bandwidth, Some(1_000_000));
    assert_eq!(
        (criteria.version, criteria.last_version),
        (Some((1, 5)), Some((1, 7)))
    );
    let depth = criteria.depth.expect("a depth");
    assert_eq!((depth.bits, depth.monitor), (24, Monitor::Deepest));
    assert_eq!(MinimumDepth::new(24, Monitor::Deepest), depth);
    let size = criteria.size.expect("a size");
    assert_eq!((size.pixels, size.monitor), ([800, 600], Monitor::Primary));
    assert_eq!(MinimumSize::new([800, 600], Monitor::Primary), size);
    assert_eq!(criteria.languages, ["de", "fr-CA"]);
    let [reader] = &criteria.software[..] else {
        panic!("{:?}", criteria.software);
    };
    assert_eq!(reader.uri.as_deref(), Some("vnd.adobe.swname:ADBE_Acrobat"));
    assert_eq!(reader.name().as_deref(), Some("ADBE_Acrobat"));
    assert_eq!((&reader.first[..], reader.with_first), (&[6][..], false));
    assert_eq!(
        (&reader.last[..], reader.with_last),
        (&[9, 0, 5][..], false)
    );
    assert_eq!(reader.systems, ["win32", "macos"]);

    // The media it chooses between.
    let RenditionKind::Selector(media) = &choice.kind else {
        panic!("{:?}", choice.kind);
    };
    let [large, small] = &media[..] else {
        panic!("{media:?}");
    };
    assert_eq!(*large, named_ones[1].rendition);
    assert!(large.criteria.is_empty() && large.non_viable.is_none());
    let medium_of = medium(large);
    let clip = medium_of.clip.as_ref().expect("a clip");
    let [part, inner] = &clip.sections[..] else {
        panic!("{:?}", clip.sections);
    };
    assert_eq!(
        (part.reference, part.name.as_deref()),
        (Some(named(10)), Some("A part"))
    );
    let said = ["en-GB", "en", "de"].map(|language| part.alternate.text(language));
    assert_eq!(said, [Some("Etwas"), Some("A part of it"), Some("Etwas")]);
    assert_eq!(part.begin, Some(must(MediaOffset::Seconds(10.5))));
    let chapter = MediaOffset::Marker("Chapter two".to_owned());
    assert_eq!(part.end, Some(best(chapter)));
    // Where the outer section has to honour where it begins, so has the inner one.
    assert_eq!(inner.reference, Some(named(13)));
    assert_eq!(inner.begin, Some(must(MediaOffset::Frame(20))));
    assert_eq!(inner.end, Some(best(MediaOffset::Frame(900))));

    // The film itself.
    let film_of = data(medium_of);
    assert_eq!(film_of.reference, Some(named(14)));
    assert_eq!(film_of.name.as_deref(), Some("Film"));
    assert_eq!(film_of.content_type.as_deref(), Some("video/mp4"));
    assert_eq!(film_of.temporary_files, TemporaryFiles::Accessibility);
    assert_eq!(
        film_of.alternate.texts,
        [("en".to_owned(), "A film".to_owned())]
    );
    let base = "http://media.example/films/".to_owned();
    assert_eq!(film_of.base_url, Some(must(base)));
    let names = |list: &[SoftwareIdentifier]| -> Vec<Option<String>> {
        list.iter().map(SoftwareIdentifier::name).collect()
    };
    let players = &film_of.players;
    let one = |name: &str| Some(name.to_owned());
    assert_eq!(names(&players.required), [one("One")]);
    assert_eq!(names(&players.allowed), [one("Two"), one("Three")]);
    assert_eq!(names(&players.barred), [one("Four")]);
    let Some(MediaSource::File(file)) = &film_of.source else {
        panic!("{:?}", film_of.source);
    };
    assert_eq!(file.specification, Some(named(15)));
    assert_eq!(file.filename.as_deref(), Some("Film.mp4"));
    assert_eq!(file.description.as_deref(), Some("The film"));
    let Some(NamedFile::Path(path)) = &file.outside else {
        panic!("{:?}", file.outside);
    };
    assert_eq!(
        (path.absolute, &path.names[..]),
        (false, &["Film.mp4".to_owned()][..])
    );
    let embedded = file.stream.expect("it is embedded");
    let held = doc.embedded_file_data(embedded).expect("it decodes");
    assert_eq!(held.data, film);

    // How it is played.
    let play = &medium_of.play;
    assert_eq!(names(&play.players.barred), [one("Bad")]);
    assert_eq!((play.volume, play.controls), (must(80), must(true)));
    assert_eq!(play.fit, best(Fit::Fill));
    assert_eq!(play.duration, must(PlayDuration::Seconds(42.0)));
    assert_eq!((play.autoplay, play.repeat), (best(false), best(Some(2.5))));

    // And where.
    let place = &medium_of.screen;
    assert_eq!(place.window, must(PlayWindow::Floating));
    assert_eq!(place.monitor, must(Monitor::Largest));
    assert_eq!(place.background, Some(best([0.25, 0.5, 1.0])));
    assert_eq!(place.opacity, best(0.75));
    let window = place.floating.as_ref().expect("a window");
    assert_eq!(window.size, Some(must([320, 200])));
    assert_eq!(window.against, must(WindowAnchor::Monitor));
    assert_eq!(window.position, must(WindowPosition::LowerRight));
    assert_eq!(window.offscreen, best(Offscreen::NotViable));
    assert_eq!(
        (window.title_bar, window.closable),
        (best(false), best(false))
    );
    assert_eq!(window.resizing, best(Resizing::Free));
    let title = window.title.as_ref().expect("a title");
    assert_eq!(
        (title.value.text("en"), title.must),
        (Some("A film"), false)
    );

    // The other one is a drawing of the document's own.
    let drawn = data(medium(small));
    assert_eq!(drawn.source, Some(MediaSource::Form(named(17))));
    assert_eq!(small.non_viable, None);
}

/// Of what nothing is stated its table's default holds, as well as can be; and a window that floats
/// has all of Table 284's.
#[test]
fn what_is_not_stated_is_its_tables_default() {
    let clip = "/C << /S /MCD /D << /Type /Filespec /F (a.mp4) >> >>";
    for given in [
        String::new(),
        "/P << >> /SP << /MH << >> >>".to_owned(),
        "/P << /BE << /V null >> >> /SP << /BE << /W 3 >> >>".to_owned(),
    ] {
        let rendition = rendition(&[&format!("<< /S /MR {clip} {given} >>")]);
        assert_eq!((&rendition.name, &rendition.non_viable), (&None, &None));
        assert!(rendition.criteria.is_empty());
        let medium = medium(&rendition);
        assert!(medium
            .clip
            .as_ref()
            .is_some_and(|clip| clip.sections.is_empty()));
        let data = data(medium);
        assert_eq!(
            (&data.name, &data.content_type, &data.base_url),
            (&None, &None, &None)
        );
        assert_eq!(data.temporary_files, TemporaryFiles::Never);
        assert!(data.alternate.texts.is_empty());
        // One a host makes begins with the same.
        let mut own = ClipData::default();
        (own.reference, own.source) = (data.reference, data.source.clone());
        assert_eq!(*data, own);
        let mut own = MediaRendition::default();
        own.clip.clone_from(&medium.clip);
        assert_eq!(*medium, own);
        assert_eq!(
            Rendition::new(rendition.kind.clone()).choose(&mut |_| true),
            Some(&own)
        );
        let play = &medium.play;
        assert_eq!((play.volume, play.controls), (best(100), best(false)));
        assert_eq!((play.fit, play.autoplay), (best(Fit::Player), best(true)));
        assert_eq!(play.duration, best(PlayDuration::Intrinsic));
        assert_eq!(play.repeat, best(Some(1.0)));
        for players in [&play.players, &data.players] {
            let lists = [&players.required, &players.allowed, &players.barred];
            assert!(lists.iter().all(|list| list.is_empty()));
        }
        let place = &medium.screen;
        assert_eq!(place.window, best(PlayWindow::Annotation));
        assert_eq!((place.background, place.opacity), (None, best(1.0)));
        assert_eq!(
            (place.monitor, &place.floating),
            (best(Monitor::Document), &None)
        );
    }

    let place = "/SP << /BE << /W 0 >> >>";
    let rendition = rendition(&[&format!("<< /S /MR {clip} {place} >>")]);
    let window = medium(&rendition).screen.floating.as_ref();
    let window = window.expect("a window");
    assert_eq!((window.size, &window.title), (None, &None));
    assert_eq!(window.against, best(WindowAnchor::Document));
    assert_eq!(window.position, best(WindowPosition::Centre));
    assert_eq!(window.offscreen, best(Offscreen::Moved));
    assert_eq!(
        (window.title_bar, window.closable),
        (best(true), best(true))
    );
    assert_eq!(window.resizing, best(Resizing::None));
}

/// 13.2.2: what an `/MH` asks that no table has, or as no table does, keeps the rendition from being
/// played, and in a `/BE` it is passed over; the kinds that there are not, a clip that comes to
/// nothing and permissions that nobody knows do so wherever they are.
#[test]
fn what_has_to_be_honoured_has_to_be_known() {
    let of = |clip: &str, rest: &str| {
        let data = "/S /MCD /D << /Type /Filespec /F (a.mp4) >>";
        rendition(&[&format!("<< /S /MR /C << {data} {clip} >> {rest} >>")])
    };
    let requirement = |key: &str| Some(NonViable::Requirement(key.to_owned()));
    // Each of them, where it is stated, with the key that is named of it.
    let clips = [("/BU 1", "BU"), ("/New true", "New")];
    let plays = [
        ("/V -1", "V"),
        ("/V 1.5", "V"),
        ("/C 1", "C"),
        ("/F 6", "F"),
        ("/F -1", "F"),
        ("/D /I", "D"),
        ("/D << /S /X >>", "D"),
        ("/D << /S /T >>", "D"),
        ("/D << /S /T /T << /S /S /V -1 >> >>", "D"),
        ("/A 0", "A"),
        ("/RC -0.5", "RC"),
        ("/New 1", "New"),
    ];
    let places = [
        ("/W 4", "W"),
        ("/B [0 0]", "B"),
        ("/B [0 0 1.5]", "B"),
        ("/O 1.01", "O"),
        ("/M 7", "M"),
        ("/W 0 /F 1", "F"),
        ("/W 0 /F << /D [1 -1] >>", "D"),
        ("/W 0 /F << /D [1 1] /RT 4 >>", "RT"),
        ("/W 0 /F << /D [1 1] /P 9 >>", "P"),
        ("/W 0 /F << /D [1 1] /O 3 >>", "O"),
        ("/W 0 /F << /D [1 1] /T 1 >>", "T"),
        ("/W 0 /F << /D [1 1] /UC 1 >>", "UC"),
        ("/W 0 /F << /D [1 1] /R 3 >>", "R"),
        ("/W 0 /F << /D [1 1] /TT (x) >>", "TT"),
        ("/W 0 /F << /D [1 1] /New 3 >>", "New"),
    ];
    for (wanted, key) in clips {
        assert_eq!(
            of(&format!("/MH << {wanted} >>"), "").non_viable,
            requirement(key)
        );
        assert_eq!(of(&format!("/BE << {wanted} >>"), "").non_viable, None);
    }
    let plain = of("", "");
    for (at, wanted) in [("P", &plays[..]), ("SP", &places[..])] {
        for (wanted, key) in wanted {
            let says = of("", &format!("/{at} << /MH << {wanted} >> >>"));
            assert_eq!(says.non_viable, requirement(key), "{wanted}");
            let says = of("", &format!("/{at} << /BE << {wanted} >> >>"));
            assert_eq!(says.non_viable, None, "{wanted}");
            // The default is what is left of it.
            if !wanted.contains("/W 0") {
                assert_eq!(says, plain, "{wanted}");
            }
        }
    }
    let criteria = [
        ("/C 1", "C"),
        ("/R -1", "R"),
        ("/D << /V -1 >>", "D"),
        ("/D 24", "D"),
        ("/Z << /V [1] >>", "Z"),
        ("/V [1]", "V"),
        ("/P [/1.5 /1.6 /1.7]", "P"),
        ("/P [(1.5)]", "P"),
        ("/L [/de]", "L"),
        ("/New 1", "New"),
    ];
    for (wanted, key) in criteria {
        let says = of("", &format!("/MH << /C << {wanted} >> >>"));
        assert_eq!(says.non_viable, requirement(key), "{wanted}");
        let says = of("", &format!("/BE << /C << {wanted} >> >>"));
        assert_eq!(says, plain, "{wanted}");
    }
    // All of a dictionary in an `/MH` has to be honoured, and so has all of one in that.
    for (wanted, key) in [
        ("/D << /S /I /New 1 >>", "New"),
        ("/D << /S /T /T << /S /S /V 1 /Newer 1 >> >>", "Newer"),
    ] {
        let says = of("", &format!("/P << /MH << {wanted} >> >>"));
        assert_eq!(says.non_viable, requirement(key), "{wanted}");
        let says = of("", &format!("/P << /BE << {wanted} >> >>"));
        assert_eq!(says.non_viable, None, "{wanted}");
    }

    // Wherever they are.
    let kind = |kind: &str| Some(NonViable::Kind(kind.to_owned()));
    let section = |at: &str| {
        let next = "<< /S /MCD /D << /Type /Filespec /F (a) >> >>";
        let part = format!("<< /S /MCS /D {next} /BE << /B << {at} >> >> >>");
        rendition(&[&format!("<< /S /MR /C {part} >>")]).non_viable
    };
    assert_eq!(section("/S /T /T << /S /S /V 1 >>"), None);
    assert_eq!(section("/S /F /F -1"), None);
    assert_eq!(section("/S /Q"), kind("Q"));
    assert_eq!(section(""), kind(""));
    assert_eq!(section("/S /T /T << /S /Q >>"), kind("Q"));
    for (at, why) in [
        ("<< /S /ZR >>", kind("ZR")),
        ("<< >>", kind("")),
        ("<< /S /MR /C << /S /MCX >> >>", kind("MCX")),
        ("<< /S /MR >>", Some(NonViable::NoClip)),
        ("<< /S /MR /C << /S /MCD >> >>", Some(NonViable::NoData)),
        ("<< /S /MR /C << /S /MCS >> >>", Some(NonViable::NoData)),
        ("<< /S /MR /C << /S /MCD /D << /Type /Filespec >> >> >>", Some(NonViable::NoData)),
        ("<< /S /MR /C << /S /MCD /D (a.mp4) >> >>", Some(NonViable::Untyped)),
        ("<< /S /MR /C << /S /MCD /D << /F (a.mp4) >> >> >>", Some(NonViable::Untyped)),
        ("<< /S /MR /BE << /C << /D << /V 8 /M 9 >> >> >> /C << /S /MCD /D << /Type /Filespec /F (a) >> >> >>", Some(NonViable::Monitor)),
        ("<< /S /SR /R [] >>", None),
    ] {
        assert_eq!(rendition(&[at]).non_viable, why, "{at}");
    }
    for (permissions, files, is_known) in [
        ("/TF (TEMPNEVER)", TemporaryFiles::Never, true),
        ("/TF (TEMPEXTRACT)", TemporaryFiles::Extraction, true),
        ("/TF (TEMPALWAYS)", TemporaryFiles::Always, true),
        ("", TemporaryFiles::Never, true),
        ("/TF (TEMPSOMETIMES)", TemporaryFiles::Never, false),
        ("/TF /TEMPALWAYS", TemporaryFiles::Never, false),
        ("/TF (TEMPALWAYS) /Copies 3", TemporaryFiles::Always, false),
    ] {
        let read = of(&format!("/P << {permissions} >>"), "");
        assert_eq!(data(medium(&read)).temporary_files, files, "{permissions}");
        let why = (!is_known).then_some(NonViable::Permissions);
        assert_eq!(read.non_viable, why, "{permissions}");
    }

    // A player that needs nothing to play may be all there is.
    for (list, why) in [("MU", None), ("A", None), ("NU", Some(NonViable::NoClip))] {
        let player = "[<< /PID << /U (vnd.adobe.swname:Dice) >> >>]";
        let says = rendition(&[&format!("<< /S /MR /P << /PL << /{list} {player} >> >> >>")]);
        assert_eq!(says.non_viable, why, "{list}");
        assert!(medium(&says).clip.is_none());
    }
}

/// 13.2.3.3: the first medium that a host can play is the one, a choice searched before what comes
/// after it, and all of one that is not viable passed by.
#[test]
fn the_first_medium_that_can_be_played_is_chosen() {
    let of = |name: &str| {
        format!("<< /S /MR /N ({name}) /C << /S /MCD /D << /Type /Filespec /F ({name}) >> >> >>")
    };
    let [a, b, c, d] = ["a", "b", "c", "d"].map(of);
    let barred = format!("<< /S /SR /N (barred) /MH << /New 1 >> /R [{a}] >>");
    let inner = format!("<< /S /SR /N (inner) /R [{b} {c}] >>");
    let nothing = "<< /S /SR /N (nothing) /R [] >>";
    let all = rendition(&[&format!(
        "<< /S /SR /N (all) /R [{barred} {nothing} {inner} {d}] >>"
    )]);
    for (played, chosen, asked) in [
        ("abcd", Some("b"), "all nothing inner b"),
        ("acd", Some("c"), "all nothing inner b c"),
        ("ad", Some("d"), "all nothing inner b c d"),
        ("a", None, "all nothing inner b c d"),
    ] {
        let mut order = Vec::new();
        let medium = all.choose(&mut |rendition| {
            let name = rendition.name.clone().expect("a name");
            order.push(name.clone());
            name.len() > 1 || played.contains(&name)
        });
        let file = medium.map(|medium| match &data(medium).source {
            Some(MediaSource::File(file)) => file.filename.clone().expect("a name"),
            source => panic!("{source:?}"),
        });
        assert_eq!(file.as_deref(), chosen, "{played}");
        assert_eq!(order.join(" "), asked, "{played}");
    }
    // A choice whose own criteria do not hold is passed by whole.
    let medium = all.choose(&mut |rendition| rendition.name.as_deref() != Some("inner"));
    let Some(MediaSource::File(file)) = &data(medium.expect("a medium")).source else {
        panic!("a file");
    };
    assert_eq!(file.filename.as_deref(), Some("d"));
    assert_eq!(all.choose(&mut |_| false), None);
}

/// 13.2.7.2 and 13.2.7.4: which players may be used, by the algorithm of the two lists of players
/// that a medium may have, and what names a player with which versions on which systems.
#[test]
fn players_are_admitted_by_the_algorithm() {
    let player =
        |name: &str, rest: &str| format!("<< /PID << /U (vnd.adobe.swname:{name}) {rest} >> >>");
    let is_admitted = |of_clip: &str, of_play: &str, plays: Option<bool>| {
        let clip = format!("<< /S /MCD /PL << {of_clip} >> /D << /Type /Filespec /F (a) >> >>");
        let read = rendition(&[&format!(
            "<< /S /MR /C {clip} /P << /PL << {of_play} >> >> >>"
        )]);
        assert_eq!(read.non_viable, None);
        let player = Software {
            name: "One",
            version: &[5, 1],
            system: "linux",
        };
        medium(&read).admits(&player, plays)
    };
    let (one, two) = (player("One", ""), player("Two", ""));
    let list = |key: &str, players: &[&str]| format!("/{key} [{}]", players.join(" "));
    // a) What it is written in is known, and the player does not play that.
    assert!(is_admitted("", "", Some(true)));
    assert!(!is_admitted(&list("MU", &[&one]), "", Some(false)));
    // b) It is barred by either.
    assert!(!is_admitted(&list("NU", &[&two, &one]), "", Some(true)));
    let both = list("MU", &[&one]) + &list("NU", &[&one]);
    assert!(!is_admitted("", &both, Some(true)));
    // c) It is not in each list of those one of which has to be used.
    let (required, other) = (list("MU", &[&two, &one]), list("MU", &[&two]));
    for plays in [None, Some(true)] {
        assert!(is_admitted(&required, "", plays));
        assert!(is_admitted(&required, &required, plays));
        assert!(!is_admitted(&required, &other, plays));
        assert!(!is_admitted("", &other, plays));
        // And the others do not count then.
        let allowed = list("MU", &[&two]) + &list("A", &[&one]);
        assert!(!is_admitted(&allowed, "", plays));
    }
    // d) Nothing says what it is written in, and it is in neither list of those that may be.
    assert!(!is_admitted("", "", None));
    assert!(!is_admitted(&list("A", &[&two]), "", None));
    assert!(is_admitted(&list("A", &[&two]), &list("A", &[&one]), None));

    // One of which nothing is said is what a host makes to begin with.
    let read = rendition(&[
        "<< /S /MR /C << /S /MCD /PL << /MU [<< /PID << >> >>] >> /D << /Type /Filespec /F (a) >> >> >>",
    ]);
    let players = &data(medium(&read)).players;
    assert_eq!(players.required, [SoftwareIdentifier::default()]);

    // A player of which more is said than is known is barred, wherever it is.
    for unknown in ["/New 1", "/L 5", "/H [(5)]", "/LI 1", "/OS (linux)"] {
        let unsure = player("One", unknown);
        assert!(
            !is_admitted(&list("A", &[&unsure, &one]), "", None),
            "{unknown}"
        );
        assert!(
            !is_admitted(&list("MU", &[&unsure, &one]), "", None),
            "{unknown}"
        );
    }
    let info = "<< /PID << /U (vnd.adobe.swname:One) >> /MH << /New 1 >> >>";
    assert!(!is_admitted(&list("MU", &[info, &one]), "", None));
    let info = "<< /PID << /U (vnd.adobe.swname:One) >> /BE << /New 1 >> >>";
    assert!(is_admitted(&list("MU", &[info]), "", None));

    // The versions, by 13.2.7.4.3's comparison.
    for (of, holds) in [
        ("/L [5 1]", true),
        ("/L [5 1] /LI false", false),
        ("/L [5 1 0 0]", true),
        ("/L [5 1 0 0] /LI false", false),
        ("/L [5 1 0 1]", false),
        ("/L [5]", true),
        ("/L [6]", false),
        ("/L [0] /H []", true),
        ("/L []", false),
        ("/H [5 1]", true),
        ("/H [5 1] /HI false", false),
        ("/H [5 1 1]", true),
        ("/H [5]", false),
        ("/L [5 0 9] /H [5 2]", true),
        ("/L [-1]", false),
        ("/H [6 -1]", false),
        ("/OS []", true),
        ("/OS [(win32) (linux)]", true),
        ("/OS [(win32) (Linux)]", false),
    ] {
        let players = list("A", &[&player("One", of)]);
        assert_eq!(is_admitted(&players, "", None), holds, "{of}");
    }
    // The names: the scheme in capitals or not, the name as it is, and escaped once.
    for (uri, holds) in [
        ("VND.Adobe.SwName:One", true),
        ("vnd.adobe.swname:one", false),
        ("vnd.adobe.swname:O%6ee", true),
        ("vnd.adobe.swname:O%256ee", false),
        ("vnd.adobe.swname:One%", false),
        ("urn:One", false),
        ("One", false),
    ] {
        let players = format!("/A [<< /PID << /U ({uri}) >> >>]");
        assert_eq!(is_admitted(&players, "", None), holds, "{uri}");
    }
    let players = "/A [<< /PID << /L [1] >> >> 5 << /PID 5 >>]";
    assert!(!is_admitted(players, "", None));
}

/// Table 268's `/L`, 14.9.2.4 and Table 275: which languages are asked for, which text is in one,
/// and when a file may be written.
#[test]
fn languages_and_permissions_are_matched() {
    let clip = "/C << /S /MCD /D << /Type /Filespec /F (a) >> \
        /Alt [(EN-gb) (Lorry) (en-US) (Truck) (x) 5 (fr) (Camion) (fr-CA) (Truque) (de)] >>";
    let read = rendition(&[&format!(
        "<< /S /MR {clip} /MH << /C << /L [(en-US) (fr)] >> >> >>"
    )]);
    for (language, holds) in [
        ("en-US", true),
        ("EN-us", true),
        ("en-GB", false),
        ("en", true),
        ("fr", true),
        ("fr-CA", false),
        ("de", false),
        ("e", false),
        ("", false),
    ] {
        assert_eq!(read.criteria.admits_language(language), holds, "{language}");
    }
    let texts = &data(medium(&read)).alternate;
    assert_eq!(texts.texts.len(), 4);
    for (language, text) in [
        ("en-us", Some("Truck")),
        ("en", Some("Lorry")),
        ("en-AU", None),
        ("FR", Some("Camion")),
        ("fr-CA", Some("Truque")),
        ("f", None),
        ("", None),
    ] {
        assert_eq!(texts.text(language), text, "{language}");
    }
    let nobody = rendition(&["<< /S /SR /R [] >>"]);
    assert!(nobody.criteria.admits_language("de"));

    // Bits 5 and 10 of the permissions, counted from 1.
    let [neither, copy, access] = [0, 1 << 4, 1 << 9].map(Permissions::from_raw);
    for (files, may) in [
        (TemporaryFiles::Never, [false; 3]),
        (TemporaryFiles::Extraction, [false, true, false]),
        (TemporaryFiles::Accessibility, [false, true, true]),
        (TemporaryFiles::Always, [true; 3]),
    ] {
        let read = [neither, copy, access].map(|of| files.allowed(of));
        assert_eq!(read, may, "{files:?}");
    }
}

/// Table 194: `/A` stands before `/AA`'s `/U`, and each event that sets nothing off is not there; an
/// annotation that is written into `/Annots` itself is read all the same.
#[test]
fn a_screen_says_what_its_events_set_off() {
    let next = "<< /S /Rendition /OP 0 >>";
    let events = "/U << /S /Rendition /OP 1 >> /D 5 /X << >> /PO 5 0 R /PV [3 0 R /Fit] \
        /Fo << /S /Named >>";
    let with = format!("<< /Subtype /Screen /Rect [0 0 9 9] /A {next} /AA << {events} >> >>");
    let without = format!("<< /Subtype /Screen /Rect [0 0 9 9] /AA << {events} >> >>");
    let doc = opened("", &format!("[{with} {without} null 7]"), &[object(next)]);
    let listed = doc.page(0).expect("a page").media();
    let events = listed.iter().map(|annotation| {
        assert_eq!(annotation.annotation, None);
        let events = screen(annotation).actions.iter();
        events.map(|set_off| set_off.event).collect::<Vec<_>>()
    });
    assert_eq!(
        events.collect::<Vec<_>>(),
        [
            [AnnotationEvent::Activated, AnnotationEvent::PageOpened],
            [AnnotationEvent::ButtonReleased, AnnotationEvent::PageOpened],
        ]
    );
}

/// A button and a link that have something played are among what a page has to be played, by their
/// places on it: with all that is set off at them, what only a widget can be told of too. One that has
/// nothing played is not.
#[test]
fn a_button_that_plays_something_is_among_a_pages_media() {
    let sound = "<< /S /Sound /Sound 5 0 R >>";
    let next = "<< /S /Named /N /NextPage >>";
    let play = "<< /S /Rendition /OP 0 /AN 6 0 R >>";
    let button = format!(
        "<< /Subtype /Widget /Rect [10 10 40 30] /FT /Btn /A << /S /URI /URI (http://a.example) >> \
         /AA << /Bl {next} /Fo {sound} /U {sound} /E {play} /K {next} >> >>"
    );
    let link = |action: &str| format!("<< /Subtype /Link /Rect [0 0 9 9] /A {action} >>");
    let turning = "<< /S /Named /N /NextPage /Next << /S /Movie /T (Tide) /Operation /Stop >> >>";
    let focused = "<< /Subtype /Link /Rect [0 0 9 9] /AA << /Fo << /S /Sound >> >> >>";
    let told = "<< /S /RichMediaExecute /CMD << /C (play) >> >>";
    let annots = [
        &link(next),
        "6 0 R",
        &link(turning),
        focused,
        &link(told),
        "7",
    ]
    .join(" ");
    let doc = opened(
        "",
        &format!("[{annots}]"),
        &[stream("/R 8000", &[128]), object(&button)],
    );
    let media = doc.page(0).expect("a page").media();
    let read = media.iter().map(|annotation| {
        let MediaContent::Trigger(events) = &annotation.content else {
            panic!("{:?}", annotation.content);
        };
        assert!(!annotation.incomplete);
        let events = events.iter().map(|set_off| {
            let kinds = set_off.actions.iter().map(|action| action.subtype());
            (set_off.event, kinds.map(<[u8]>::to_vec).collect::<Vec<_>>())
        });
        (annotation.place, events.collect::<Vec<_>>())
    });
    let one = |event, kind: &[u8]| (event, vec![kind.to_vec()]);
    let clicked = AnnotationEvent::Activated;
    assert_eq!(
        read.collect::<Vec<_>>(),
        [
            (
                Some(1),
                vec![
                    one(clicked, b"URI"),
                    one(AnnotationEvent::CursorEntered, b"Rendition"),
                    one(AnnotationEvent::FocusGained, b"Sound"),
                    one(AnnotationEvent::FocusLost, b"Named"),
                ]
            ),
            (
                Some(2),
                vec![(clicked, vec![b"Named".to_vec(), b"Movie".to_vec()])]
            ),
            (Some(4), vec![one(clicked, b"RichMediaExecute")]),
        ]
    );
    assert_eq!(doc.media(named(6)), Some(alone(&media[0])));
}

/// A choice that is in itself has not itself among its renditions, and a clip that is a section of
/// itself has no data. What lies in more than 32 others is cut, and what a reading may copy is spent
/// once: what is short of either says so.
#[test]
fn what_leads_back_is_cut_and_what_is_copied_is_bounded() {
    let read = rendition(&[
        "<< /S /SR /R [5 0 R 6 0 R 5 0 R] >>",
        "<< /S /SR /R [5 0 R 7 0 R] >>",
        "<< /S /MR /C 8 0 R >>",
        "<< /S /MCS /D 9 0 R >>",
        "<< /S /MCS /D 8 0 R >>",
    ]);
    assert!(!read.incomplete);
    let RenditionKind::Selector(outer) = &read.kind else {
        panic!("{:?}", read.kind);
    };
    let [inner] = &outer[..] else {
        panic!("{outer:?}");
    };
    let RenditionKind::Selector(inner) = &inner.kind else {
        panic!("{:?}", inner.kind);
    };
    let [looped] = &inner[..] else {
        panic!("{inner:?}");
    };
    assert_eq!(looped.non_viable, Some(NonViable::NoData));
    let clip = medium(looped).clip.as_ref().expect("a clip");
    assert_eq!((clip.sections.len(), &clip.data), (2, &None));

    // As deep as is followed, and one deeper.
    let deep = |depth: usize| {
        let of = |n: usize| match n {
            0 => "<< /S /SR /R [] >>".to_owned(),
            _ => format!("<< /S /SR /R [{} 0 R] >>", 4 + n),
        };
        let objects: Vec<_> = (0..depth).map(|n| object(&of(n))).collect();
        let doc = opened("", "[]", &objects);
        let read = doc.rendition(&Object::Ref(named(4 + depth as u32)));
        let read = read.expect("a rendition");
        let mut count = 1;
        let mut at = &read;
        while let RenditionKind::Selector(within) = &at.kind {
            let Some(next) = within.first() else { break };
            at = next;
            count += 1;
        }
        (count, read.incomplete)
    };
    assert_eq!(deep(32), (32, false));
    assert_eq!(deep(33), (32, true));

    // A mebibyte of a name, and as many annotations as say it a hundred times.
    let name = "a".repeat(1 << 20);
    let screen = "<< /Subtype /Screen /Rect [0 0 9 9] /T 6 0 R >>";
    let annots = format!("[{}]", "5 0 R ".repeat(100));
    let doc = opened("", &annots, &[object(screen), object(&format!("({name})"))]);
    let listed = doc.page(0).expect("a page").media();
    let whole = listed
        .iter()
        .take_while(|annotation| !annotation.incomplete);
    let whole = whole.count();
    assert!((60..64).contains(&whole), "{whole}");
    for (at, annotation) in listed.iter().enumerate() {
        let is_whole = at < whole;
        assert_eq!(annotation.incomplete, !is_whole, "{at}");
        let title = self::screen(annotation).title.as_deref();
        assert_eq!(title, is_whole.then_some(name.as_str()), "{at}");
    }
    let choice = format!("<< /S /SR /R [{}] >>", "6 0 R ".repeat(100));
    let one = format!("<< /S /SR /R [] /N ({name}) >>");
    let read = rendition(&[&choice, &one]);
    let RenditionKind::Selector(renditions) = &read.kind else {
        panic!("a choice");
    };
    let whole = renditions.iter().filter(|rendition| !rendition.incomplete);
    assert!(read.incomplete && (60..64).contains(&whole.count()));
}

/// An array that any number of choices have between them is gone through for each only while that is
/// paid for, though there is no rendition in it.
#[test]
fn a_list_of_no_rendition_is_paid_for_by_each_choice() {
    let choice = format!("<< /S /SR /R [{}] >>", "6 0 R ".repeat(200));
    let numbers = format!("[{}]", "7 ".repeat(100_000));
    let read = rendition(&[&choice, "<< /S /SR /R 7 0 R >>", &numbers]);
    let RenditionKind::Selector(within) = &read.kind else {
        panic!("a choice");
    };
    let whole = within.iter().filter(|rendition| !rendition.incomplete);
    let whole = whole.count();
    assert!(read.incomplete && (1..50).contains(&whole), "{whole}");
    let kinds = within.iter().map(|rendition| &rendition.kind);
    assert!(kinds.eq(vec![&RenditionKind::Selector(vec![]); within.len()]));
}

/// A listing goes through every annotation of a page, however many there are, and every rendition
/// that has a name. Where it can pay for no more, the last of it is the one that it came to, which
/// says so.
#[test]
fn a_listing_says_where_it_ends() {
    // Dictionaries of so many entries that some hundreds of them are what may be copied.
    let entries: String = (0..10_000).map(|n| format!("/K{n} 0 ")).collect();
    let annotation = format!("<< /Subtype /Screen /Rect [0 0 9 9] /T (Wide) {entries} >>");
    let choice = format!("<< /S /SR /R [] /N (Wide) {entries} >>");
    let names: String = (100..900).map(|n| format!("({n}) 6 0 R ")).collect();
    let doc = opened(
        &format!("/Names << /Renditions << /Names [{names}] >> >>"),
        &format!("[{}]", "5 0 R ".repeat(800)),
        &[object(&annotation), object(&choice)],
    );
    let media = doc.page(0).expect("a page").media();
    let (last, whole) = media.split_last().expect("an annotation");
    assert!((100..799).contains(&whole.len()), "{}", whole.len());
    for annotation in whole {
        assert_eq!(screen(annotation).title.as_deref(), Some("Wide"));
        assert!(!annotation.incomplete);
    }
    assert_eq!(screen(last).title, None);
    let place = (last.annotation, last.rect, last.incomplete);
    assert_eq!(place, (Some(named(5)), (0.0, 0.0, 9.0, 9.0), true));

    let renditions = doc.renditions();
    let (last, whole) = renditions.split_last().expect("a rendition");
    assert!((100..799).contains(&whole.len()), "{}", whole.len());
    for (named, number) in whole.iter().zip(100..) {
        assert_eq!(named.name, number.to_string());
        assert_eq!(named.rendition.name.as_deref(), Some("Wide"));
        assert!(!named.rendition.incomplete);
    }
    assert_eq!(last.name, (100 + whole.len()).to_string());
    let place = (last.rendition.reference, last.rendition.incomplete);
    assert_eq!(place, (Some(named(6)), true));
    assert_eq!(last.rendition.kind, RenditionKind::Unknown);

    // Past as many annotations as a listing of them by themselves has at once.
    let annots = format!("[{} 5 0 R]", "null ".repeat(5_000));
    let sound = object("<< /Subtype /Sound /Rect [0 0 9 9] >>");
    let doc = opened("", &annots, &[sound]);
    let media = doc.page(0).expect("a page").media();
    let of = media.iter().map(|annotation| annotation.annotation);
    assert_eq!(of.collect::<Vec<_>>(), [Some(named(5))]);
}

/// The middles of the intervals that a law of G.711 cuts what it codes into, from nought up, where
/// it has so many of each width one after another. The first of all is nought itself where it is one
/// wide, as Table 2 has it.
fn middles(widths: &[(usize, i32)]) -> Vec<i32> {
    let widths = widths
        .iter()
        .flat_map(|(count, width)| vec![*width; *count]);
    let mut from = 0;
    let middles = widths.map(|width| {
        from += width;
        (2 * from - width) / 2
    });
    middles.collect()
}

/// What each of the 256 character signals of a law stands for, `scale` times. `of` says which one
/// the interval at a place has, where the sign is 128 above nought and 0 below it.
fn signals(middles: &[i32], scale: i32, of: impl Fn(u8, u8) -> u8) -> Vec<i32> {
    let mut values = vec![i32::MAX; 256];
    for (place, middle) in (0..).zip(middles) {
        values[usize::from(of(place, 128))] = middle * scale;
        values[usize::from(of(place, 0))] = -middle * scale;
    }
    values
}

/// `values` of `bits` bits each, the most significant first and none on a byte of its own.
fn packed(values: &[u32], bits: usize) -> Vec<u8> {
    let of = |value: &u32| {
        let value = *value;
        (0..bits).rev().map(move |at| (value >> at) & 1)
    };
    let all: Vec<u32> = values
        .iter()
        .flat_map(|value| of(value).collect::<Vec<_>>())
        .collect();
    let bytes = all.chunks(8).map(|byte| {
        let bits = byte.iter().chain(&[0; 7]).take(8);
        bits.fold(0, |byte, bit| byte << 1 | *bit as u8)
    });
    bytes.collect()
}

/// The sound that is object 5, whose dictionary has these entries.
#[track_caller]
fn sound(entries: &str, data: &[u8]) -> (Document, Sound) {
    let doc = opened("", "[]", &[stream(entries, data)]);
    let sound = doc.sound(named(5)).expect("a sound");
    (doc, sound)
}

/// AN-12.2: the samples of each encoding are what its formulas say they are, for every character
/// signal of the two laws of ITU-T G.711, whose decision values (Tables 1 and 2 of it) are written
/// out here, and for unsigned and signed numbers of every size in any number of channels.
#[test]
fn sounds_decode_by_the_codec_formulas() {
    // Table 2: the interval n above nought has the signal 255 - n, and below it 127 - n.
    let mu_law = middles(&[
        (1, 1),
        (15, 2),
        (16, 4),
        (16, 8),
        (16, 16),
        (16, 32),
        (16, 64),
        (16, 128),
        (16, 256),
    ]);
    assert_eq!((mu_law[0], mu_law[1], mu_law[127]), (0, 2, 8031));
    // Its values are of 14 bits.
    let mu_law = signals(&mu_law, 4, |n, sign| 127 + sign - n);
    // Table 1: 128 + n and n, and then every second bit is the other one. They are of 13.
    let a_law = middles(&[
        (32, 2),
        (16, 4),
        (16, 8),
        (16, 16),
        (16, 32),
        (16, 64),
        (16, 128),
    ]);
    assert_eq!((a_law[0], a_law[1], a_law[127]), (1, 3, 4032));
    let a_law = signals(&a_law, 8, |n, sign| (sign + n) ^ 0b0101_0101);
    let every: Vec<u8> = (0..=255).collect();
    for (name, values) in [("muLaw", mu_law), ("ALaw", a_law)] {
        // A signal is of eight bits, whatever the dictionary says.
        for size in ["", "/B 8", "/B 16"] {
            let (doc, sound) = sound(&format!("/R 8000 /E /{name} {size}"), &every);
            let samples = sound.samples(&doc).expect("samples");
            assert_eq!((samples.bits(), samples.len()), (16, 256));
            assert_eq!(samples.collect::<Vec<_>>(), values, "{name} {size}");
        }
    }

    // Numbers, from the least one to the greatest: as many bits of these as there are.
    for bits in 1..=32_usize {
        let mask = u32::MAX >> (32 - bits);
        let stored = [
            0,
            1,
            mask,
            mask >> 1,
            (mask >> 1) + 1,
            0x9E37_79B9,
            0x3C6E_F372,
        ];
        let stored = stored.map(|value: u32| value & mask);
        let half = 1_i64 << (bits - 1);
        let unsigned = stored.map(|value| (i64::from(value) - half) as i32);
        let signed = stored.map(|value| {
            let value = i64::from(value);
            (if value < half {
                value
            } else {
                value - 2 * half
            }) as i32
        });
        for (encoding, values) in [
            ("", unsigned),
            ("/E /Raw", unsigned),
            ("/E /Signed", signed),
        ] {
            for channels in 1..=9_usize {
                let entries = format!("/R 11025 /B {bits} /C {channels} {encoding}");
                let (doc, sound) = sound(&entries, &packed(&stored, bits));
                let samples = sound.samples(&doc).expect("samples");
                assert_eq!(samples.bits() as usize, bits);
                // What fills the last byte is more of them where it is as long as they are, and
                // what is not a sample of every channel is none.
                let whole = (7 * bits).div_ceil(8) * 8 / bits / channels * channels;
                assert_eq!(samples.len(), whole, "{entries}");
                let read: Vec<i32> = samples.collect();
                let written = whole.min(values.len());
                assert_eq!(read[..written], values[..written], "{entries}");
            }
        }
    }
}

/// The sound of an annotation and of an action, what its dictionary states and the defaults of
/// Table 294, and why there may be no samples.
#[test]
fn a_sound_is_what_its_dictionary_states() {
    let doc = opened(
        "",
        "[<< /Subtype /Sound /Rect [1 2 3 4] /Sound 5 0 R >> \
            << /Subtype /Sound /Rect [0 0 9 9] /Sound << /R 8000 >> >>]",
        &[
            stream(
                "/Type /Sound /R 22050.5 /C 2 /B 16 /E /Signed",
                b"\0\x01\xFF\xFE",
            ),
            stream("/R (fast) /C 2.5 /B /Eight /E (Signed)", b"\x80\x7F"),
            object("<< /R 8000 >>"),
            object("<< /S /Sound /Sound 6 0 R >>"),
        ],
    );
    let listed = doc.page(0).expect("a page").media();
    let sounds: Vec<_> = listed
        .iter()
        .map(|annotation| &annotation.content)
        .collect();
    let [MediaContent::Sound(Some(sound)), MediaContent::Sound(None)] = sounds[..] else {
        panic!("{sounds:?}");
    };
    assert_eq!((sound.stream, sound.rate), (named(5), Some(22050.5)));
    assert_eq!((sound.channels, sound.bits), (2, 16));
    assert_eq!(sound.encoding, SoundEncoding::Signed);
    assert_eq!((&sound.compression, &sound.file), (&None, &None));
    let samples = sound.samples(&doc).expect("samples");
    assert_eq!(samples.collect::<Vec<_>>(), [1, -2]);

    // The one that an action names, whose entries are not what their table has them be.
    let actions = doc.action_chain(&Object::Ref(named(8)));
    let [Action::Sound {
        sound: Some(sound), ..
    }] = &actions[..]
    else {
        panic!("{actions:?}");
    };
    let sound = doc.sound(*sound).expect("a sound");
    assert_eq!((sound.rate, sound.channels, sound.bits), (None, 1, 8));
    assert_eq!(Sound::new(sound.stream), sound, "one a host makes");
    assert_eq!(sound.encoding, SoundEncoding::Raw);
    let samples = sound.samples(&doc).expect("samples");
    assert_eq!(samples.collect::<Vec<_>>(), [0, -1]);
    assert_eq!(doc.sound(named(7)), None, "a dictionary is no sound");
    assert_eq!(doc.sound(named(70)), None);
}

/// Why there are no samples, or no file of them: the first thing of a sound that nothing says how to
/// read, or that a WAVE file has no room for.
#[test]
fn a_sound_without_samples_says_why() {
    let why = |entries: &str, data: &[u8]| {
        let (doc, sound) = sound(entries, data);
        let samples = sound
            .samples(&doc)
            .map(|samples| samples.collect::<Vec<_>>());
        (samples, sound.wave(&doc).map(|file| file.len()))
    };
    let both = |refusal: SoundError| (Err(refusal.clone()), Err(refusal));
    let four = [0x80, 0x81, 0x82, 0x83];
    assert_eq!(
        why("/R 8000 /CO /ADPCM", &four),
        both(SoundError::Compressed("ADPCM".to_owned()))
    );
    assert_eq!(
        why("/R 8000 /E /MP3", &four),
        both(SoundError::Encoding("MP3".to_owned()))
    );
    for bits in [0, -8, 33, i64::MAX] {
        let entries = format!("/R 8000 /B {bits}");
        assert_eq!(why(&entries, &four), both(SoundError::Bits(bits)));
    }
    for channels in [0, -1, i64::MIN] {
        let entries = format!("/R 8000 /C {channels}");
        assert_eq!(why(&entries, &four), both(SoundError::Channels(channels)));
    }
    assert_eq!(
        why(
            "/R 8000 /Filter /FlateDecode /DecodeParms << /Predictor 15 /Columns 0 >>",
            &four
        ),
        both(SoundError::Unreadable)
    );
    // Samples there are, and no file of them.
    let read = Ok(vec![0, 1, 2, 3]);
    for rate in ["", "/R 0", "/R -8000", "/R 0.4", "/R 5000000000"] {
        assert_eq!(why(rate, &four), (read.clone(), Err(SoundError::Rate)));
    }
    let many = 40_000;
    let entries = format!("/R 8000 /B 16 /C {many}");
    assert_eq!(
        why(&entries, &four),
        (Ok(vec![]), Err(SoundError::Channels(many)))
    );
    assert_eq!(
        SoundError::Bits(33).to_string(),
        "it says that a sample has 33 bits"
    );
}

/// The WAVE file of a sound: what its header says, and the samples as such a file has them, which
/// are unsigned in one byte and signed in more, the least byte first and as loud as they were.
#[test]
fn a_wave_file_has_the_samples() {
    let file = |entries: &str, data: &[u8]| {
        let (doc, sound) = sound(entries, data);
        sound.wave(&doc).expect("a file")
    };
    let short = |file: &[u8], at: usize| u32::from(file[at]) | u32::from(file[at + 1]) << 8;
    let long = |file: &[u8], at: usize| short(file, at) | short(file, at + 2) << 16;
    let check = |file: &[u8], [channels, rate, bytes]: [u32; 3], data: &[u8]| {
        assert_eq!((&file[..4], &file[8..16]), (&b"RIFF"[..], &b"WAVEfmt "[..]));
        assert_eq!(long(file, 4) as usize, file.len() - 8);
        assert_eq!((long(file, 16), short(file, 20)), (16, 1), "PCM");
        assert_eq!((short(file, 22), long(file, 24)), (channels, rate));
        assert_eq!(long(file, 28), channels * rate * bytes);
        assert_eq!(
            (short(file, 32), short(file, 34)),
            (channels * bytes, 8 * bytes)
        );
        assert_eq!(
            (&file[36..40], long(file, 40) as usize),
            (&b"data"[..], data.len())
        );
        assert_eq!(file[44..44 + data.len()], *data);
        // A chunk of an odd length has a byte more, that is none of it.
        assert_eq!(file.len(), 44 + data.len() + data.len() % 2);
        assert!(file[44 + data.len()..].iter().all(|byte| *byte == 0));
    };
    check(
        &file("/R 11025", &[0x00, 0x80, 0xFF]),
        [1, 11025, 1],
        &[0x00, 0x80, 0xFF],
    );
    check(
        &file("/R 22050 /C 2 /E /Signed", &[0x00, 0x80, 0x7F, 0xFF, 0x01]),
        [2, 22050, 1],
        &[0x80, 0x00, 0xFF, 0x7F],
    );
    check(
        &file(
            "/R 44099.6 /B 16 /C 2 /E /Signed",
            &[0x12, 0x34, 0xFE, 0xDC],
        ),
        [2, 44100, 2],
        &[0x34, 0x12, 0xDC, 0xFE],
    );
    check(
        &file("/R 8000 /B 16", &[0x80, 0x01, 0x00, 0x00]),
        [1, 8000, 2],
        &[0x01, 0x00, 0x00, 0x80],
    );
    // 0x123 and 0xFED, of twelve bits.
    check(
        &file("/R 8000 /B 12 /E /Signed", &[0x12, 0x3F, 0xED]),
        [1, 8000, 2],
        &[0x30, 0x12, 0xD0, 0xFE],
    );
    check(
        &file("/R 96000 /B 24 /E /Signed", &[0x12, 0x34, 0x56]),
        [1, 96000, 3],
        &[0x56, 0x34, 0x12],
    );
    // -8031, the farthest that the law goes, of fourteen bits.
    check(
        &file("/R 8000 /E /muLaw", &[0x00]),
        [1, 8000, 2],
        &(-8031_i16 * 4).to_le_bytes(),
    );
}

/// A sound in a file of its own is the file, as its host has it or as the document has it, and none
/// of its samples are read.
#[test]
fn a_sound_in_another_file_is_the_file() {
    struct Shelf;
    impl ResourceProvider for Shelf {
        fn resource(&self, name: &ResourceName) -> Option<Vec<u8>> {
            let ResourceName::Beside(path) = name else {
                return None;
            };
            match path.as_str() {
                "sounds/bell.wav" => Some(b"RIFF of a bell".to_vec()),
                "sounds/bell.hex" => Some(b"52 49 46 46>".to_vec()),
                "sounds/bell.zip" => Some(b"none of it".to_vec()),
                _ => None,
            }
        }
    }
    let files = ExternalFiles::new(Arc::new(Shelf));
    let had = |entries: &str| {
        let objects = [
            stream(entries, b"what a reader passes over"),
            stream("/Type /EmbeddedFile", b".snd of a bell"),
        ];
        let doc = opened("", "[]", &objects);
        let sound = doc.sound(named(5)).expect("a sound");
        let data = sound.file_data(&doc, &files);
        let file = sound.file.clone();
        let samples = sound.samples(&doc).map(drop);
        assert_eq!(samples, sound.wave(&doc).map(drop));
        (file, samples, data)
    };

    let (file, samples, data) = had("/F (sounds/bell.wav) /R 8000 /E /None");
    let file = file.expect("a file");
    assert_eq!(
        (file.filename.as_deref(), file.stream),
        (Some("sounds/bell.wav"), None)
    );
    assert_eq!(samples, Err(SoundError::External));
    assert_eq!(data.as_deref(), Ok(&b"RIFF of a bell"[..]));

    let (_, _, data) = had("/F (sounds/bell.hex) /FFilter /ASCIIHexDecode");
    assert_eq!(data.as_deref(), Ok(&b"RIFF"[..]));

    let (_, _, data) = had("/F (sounds/bell.zip) /FFilter /FlateDecode \
            /FDecodeParms << /Predictor 15 /Columns 0 >>");
    assert_eq!(data, Err(SoundError::Unreadable));

    let (file, samples, data) = had("/F << /F (bell.au) /EF << /F 6 0 R >> >>");
    assert_eq!(file.and_then(|file| file.stream), Some(named(6)));
    assert_eq!(samples, Err(SoundError::External));
    assert_eq!(data.as_deref(), Ok(&b".snd of a bell"[..]));

    let name = ResourceName::Beside("no.wav".to_owned());
    let (_, _, data) = had("/F (no.wav)");
    assert_eq!(
        data,
        Err(SoundError::File(ExternalRefusal::Missing { name }))
    );
    let (file, samples, data) = had("/F 7");
    assert_eq!(
        file.map(|file| (file.stream, file.outside)),
        Some((None, None))
    );
    assert_eq!(samples, Err(SoundError::External));
    assert_eq!(data, Err(SoundError::File(ExternalRefusal::Unnamed)));

    // One that is in the document is in no other file.
    let (file, samples, data) = had("/F null /R 8000");
    assert_eq!(
        (file, samples, data),
        (None, Ok(()), Err(SoundError::Internal))
    );
}

/// The bytes that the document has of `file`.
#[track_caller]
fn bytes_of(doc: &Document, file: &MediaFile) -> Vec<u8> {
    let stream = file.stream.expect("the document has it");
    doc.embedded_file_data(stream).expect("its bytes").data
}

/// AN-12.3: a movie annotation with every entry of its tables, and a rich media one whose files are
/// played in three configurations; each file byte for byte, and each entry as it was written.
#[test]
fn movies_and_rich_media_extract() {
    let bytes = |seed: u8| -> Vec<u8> {
        let bytes = (0..=255_u8).map(|byte| byte.wrapping_mul(seed) ^ seed);
        bytes.chain(*b"\r\n\0endstream").collect()
    };
    let embedded = |name: &str, stream: u32| {
        object(&format!(
            "<< /Type /Filespec /F ({name}) /UF ({name}) /EF << /F {stream} 0 R >> >>"
        ))
    };
    let movie = "<< /Type /Annot /Subtype /Movie /Rect [10 20 170 140] /T (Harbour) \
        /Movie << /F 10 0 R /Aspect [160 120.5] /Rotate -90 /Poster 11 0 R >> \
        /A << /Start [90 600] /Duration <0000000100000000> /Rate -1.5 /Volume 0.5 \
            /ShowControls true /Mode /Palindrome /Synchronous true /FWScale [3 2] \
            /FWPosition [0 1] >> >>";
    let rich = "<< /Type /Annot /Subtype /RichMedia /Rect [200 20 380 140] \
        /RichMediaContent 7 0 R /RichMediaSettings << /Type /RichMediaSettings \
            /Activation << /Type /RichMediaActivation /Condition /PV /Configuration 9 0 R \
                /View 20 0 R /Scripts [16 0 R] \
                /Animation << /Type /RichMediaAnimation /Subtype /Oscillating /PlayCount 3 \
                    /Speed 0.5 >> \
                /Presentation << /Type /RichMediaPresentation /Style /Windowed \
                    /Window << /Type /RichMediaWindow \
                        /Width << /Default 300 /Max 600 /Min 100 >> \
                        /Height << /Default 200 /Max 400 /Min 90 >> \
                        /Position << /Type /RichMediaPosition /HAlign /Center /VAlign /Far \
                            /HOffset 4.5 /VOffset -6 >> >> \
                    /Transparent true /NavigationPane true /Toolbar true \
                    /PassContextClick true >> >> \
            /Deactivation << /Type /RichMediaDeactivation /Condition /PI >> >> \
        /3DU << /TSm 1 /TSn 1000 /TU (mm) >> >>";
    let content = "<< /Type /RichMediaContent /Assets << /Kids [24 0 R 25 0 R] >> \
        /Configurations [8 0 R 9 0 R << /Subtype /Sound /Instances [<< /Subtype /Sound \
            /Asset 12 0 R >>] >>] /Views [20 0 R << /XN (Bow) >>] >>";
    let first = "<< /Limits [(bell.wav) (harbour.mp4)] \
        /Names [(bell.wav) 12 0 R (harbour.mp4) 14 0 R] >>";
    let second = "<< /Limits [(ship.u3d) (turn.js)] \
        /Names [(ship.u3d) 18 0 R (turn.js) 16 0 R] >>";
    let film = "<< /Type /RichMediaConfiguration /Subtype /Video /Name (Film) \
        /Instances [<< /Type /RichMediaInstance /Subtype /Video /Asset 14 0 R >>] >>";
    let ship = "<< /Type /RichMediaConfiguration /Subtype /3D /Name (Ship and bell) \
        /Instances [22 0 R << /Subtype /Sound /Asset 12 0 R >>] >>";
    let view = "<< /Type /3DView /XN (Stern) /IN (stern) /MS /M \
        /C2W [1 0 0 0 1 0 0 0 1 0 0 -9] /CO 9 /Snapshot 11 0 R \
        /Params [<< /Instance 22 0 R /Data (lamp=on) >> << /Instance 22 0 R /Data 21 0 R >>] >>";
    let doc = opened(
        "",
        "[5 0 R << /Subtype /Text /Rect [0 0 9 9] >> 6 0 R]",
        &[
            object(movie),
            object(rich),
            object(content),
            object(film),
            object(ship),
            embedded("harbour.mov", 13),
            stream("/Type /XObject /Subtype /Image /Width 1 /Height 1", b"\x80"),
            embedded("bell.wav", 15),
            stream("/Type /EmbeddedFile", &bytes(3)),
            embedded("harbour.mp4", 17),
            stream("/Type /EmbeddedFile", &bytes(5)),
            embedded("turn.js", 19),
            stream("/Type /EmbeddedFile", &bytes(7)),
            embedded("ship.u3d", 23),
            stream("/Type /EmbeddedFile", &bytes(9)),
            object(view),
            stream("", b"lamp=off"),
            object("<< /Type /RichMediaInstance /Subtype /3D /Asset 18 0 R >>"),
            stream("/Type /EmbeddedFile", &bytes(11)),
            object(first),
            object(second),
        ],
    );
    let listed = doc.page(0).expect("a page").media();
    let [movie, rich] = &listed[..] else {
        panic!("{listed:?}");
    };
    for (annotation, place, number) in [(movie, 0, 5), (rich, 2, 6)] {
        assert_eq!(annotation.place, Some(place));
        assert_eq!(annotation.annotation, Some(named(number)));
        assert_eq!(doc.media(named(number)), Some(alone(annotation)));
        assert!(!annotation.incomplete);
    }
    assert_eq!(doc.rich_media(named(5)), None);
    let own = doc.rich_media(named(6)).map(Box::new);
    assert_eq!(own.map(MediaContent::RichMedia), Some(rich.content.clone()));

    // The movie.
    let MediaContent::Movie(annotation) = &movie.content else {
        panic!("{:?}", movie.content);
    };
    assert_eq!(annotation.title.as_deref(), Some("Harbour"));
    let movie = annotation.movie.as_ref().expect("a movie");
    let file = movie.file.as_ref().expect("a file");
    assert_eq!(file.filename.as_deref(), Some("harbour.mov"));
    assert_eq!(bytes_of(&doc, file), bytes(3));
    assert_eq!((movie.size, movie.rotation), (Some((160.0, 120.5)), 270));
    assert_eq!(movie.poster, MoviePoster::Image(named(11)));
    let playing = annotation.playing.as_ref().expect("played on a click");
    let time = |units, scale| Some(MovieTime { units, scale });
    assert_eq!(playing.start, time(90, Some(600)));
    assert_eq!(playing.duration, time(1 << 32, None));
    assert_eq!((playing.rate, playing.volume), (Some(-1.5), Some(0.5)));
    assert_eq!(
        (playing.controls, playing.synchronous),
        (Some(true), Some(true))
    );
    assert_eq!(playing.mode, Some(MovieMode::Palindrome));
    assert_eq!(playing.window_scale, Some(1.5));
    assert_eq!(playing.window_place, Some([0.0, 1.0]));

    // The files of the rich media, by name.
    let MediaContent::RichMedia(rich) = &rich.content else {
        panic!("{:?}", rich.content);
    };
    assert_eq!(rich.content, Some(named(7)));
    let assets = rich.assets.iter().map(|asset| {
        assert_eq!(asset.file.filename.as_ref(), Some(&asset.name));
        (
            &*asset.name,
            asset.file.specification,
            bytes_of(&doc, &asset.file),
        )
    });
    assert_eq!(
        assets.collect::<Vec<_>>(),
        [
            ("bell.wav", Some(named(12)), bytes(5)),
            ("harbour.mp4", Some(named(14)), bytes(7)),
            ("ship.u3d", Some(named(18)), bytes(11)),
            ("turn.js", Some(named(16)), bytes(9)),
        ]
    );

    // How they are played together: each instance with the asset it is.
    let configurations = rich.configurations.iter().map(|configuration| {
        let instances = configuration.instances.iter().map(|instance| {
            assert_eq!(instance.parameters, None);
            let file = instance.asset.as_ref().expect("a file");
            let asset = rich.assets.iter().find(|asset| asset.file == *file);
            let name = &*asset.expect("one of the assets").name;
            (instance.reference, instance.kind.clone(), name)
        });
        let kind = configuration.kind.clone().expect("a kind");
        let name = configuration.name.as_deref();
        (
            configuration.reference,
            kind,
            name,
            instances.collect::<Vec<_>>(),
        )
    });
    let (artwork, sound) = (RichMediaKind::Artwork, RichMediaKind::Sound);
    let video = RichMediaKind::Video;
    let bell = (None, Some(sound.clone()), "bell.wav");
    assert_eq!(
        configurations.collect::<Vec<_>>(),
        [
            (
                Some(named(8)),
                video.clone(),
                Some("Film"),
                vec![(None, Some(video), "harbour.mp4")]
            ),
            (
                Some(named(9)),
                artwork.clone(),
                Some("Ship and bell"),
                vec![(Some(named(22)), Some(artwork), "ship.u3d"), bell.clone()]
            ),
            (None, sound, None, vec![bell]),
        ]
    );

    // The views, and how the ship stands in the first of them.
    let names = rich.views.iter().map(|view| view.view.name.as_deref());
    assert_eq!(names.collect::<Vec<_>>(), [Some("Stern"), Some("Bow")]);
    let stern = &rich.views[0];
    assert_eq!(stern.view.reference, Some(named(20)));
    assert_eq!(
        (stern.view.orbit, stern.snapshot),
        (Some(9.0), Some(named(11)))
    );
    let states = stern
        .states
        .iter()
        .map(|state| (state.instance, state.data.clone()));
    assert_eq!(
        states.collect::<Vec<_>>(),
        [
            (
                Some(named(22)),
                Some(TextOrStream::Text("lamp=on".to_owned()))
            ),
            (Some(named(22)), Some(TextOrStream::Stream(named(21)))),
        ]
    );
    let units = rich.units.as_ref().expect("units");
    assert_eq!(
        (units.t.name.as_deref(), units.t.scale),
        (Some("mm"), [1.0, 1000.0])
    );

    // When it is played, and how.
    let activation = &rich.activation;
    assert_eq!(activation.activated, ActivatedBy::PageSeen);
    assert_eq!(activation.configuration, Some(Chosen::Listed(1)));
    assert_eq!(rich.configuration(), rich.configurations.get(1));
    assert_eq!(activation.view, Some(Chosen::Listed(0)));
    assert_eq!(rich.view(), Some(stern));
    let AnimationStyle::Oscillating(played) = activation.animation else {
        panic!("{:?}", activation.animation);
    };
    assert_eq!((played.times, played.speed), (Some(3), 0.5));
    let window = activation.window.expect("a window");
    let size = |size: WindowSize| [size.first, size.most, size.least];
    assert_eq!(size(window.width), [300, 600, 100]);
    assert_eq!(size(window.height), [200, 400, 90]);
    assert_eq!(window.place, [WindowPlace::Centre, WindowPlace::Far]);
    assert_eq!(window.offset, [4.5, -6.0]);
    assert!(activation.transparent && activation.navigation);
    assert!(activation.toolbar && activation.passes_context_click);
    let [script] = &activation.scripts[..] else {
        panic!("{:?}", activation.scripts);
    };
    assert_eq!(*script, rich.assets[3].file);
    assert_eq!(rich.deactivated, DeactivatedBy::PageHidden);
}

/// The rich media of the one annotation of a document, which has these entries.
#[track_caller]
fn rich_media(entries: &str, objects: &[&str]) -> RichMedia {
    let annotation = format!("[<< /Subtype /RichMedia /Rect [0 0 9 9] {entries} >>]");
    let objects: Vec<_> = objects.iter().map(|text| object(text)).collect();
    let doc = opened("", &annotation, &objects);
    let listed = doc.page(0).expect("a page").media();
    let [MediaAnnotation {
        content: MediaContent::RichMedia(rich),
        ..
    }] = &listed[..]
    else {
        panic!("{listed:?}");
    };
    RichMedia::clone(rich)
}

/// What a movie, a rich media annotation and their dictionaries do not state is what their tables
/// have for it, and so is what is stated as nothing that the tables have.
#[test]
fn what_movies_and_rich_media_do_not_state_is_their_tables_default() {
    let movie = |entries: &str| {
        let annotation = format!("[<< /Subtype /Movie /Rect [0 0 9 9] {entries} >>]");
        let doc = opened("", &annotation, &[object("<< /F (a.mov) >>")]);
        let listed = doc.page(0).expect("a page").media();
        let [MediaAnnotation {
            content: MediaContent::Movie(movie),
            ..
        }] = &listed[..]
        else {
            panic!("{listed:?}");
        };
        MovieAnnotation::clone(movie)
    };
    let played = Some(MoviePlaying::default());
    let bare = movie("");
    assert_eq!(
        (&bare.title, &bare.movie, &bare.playing),
        (&None, &None, &played)
    );
    for (entry, playing) in [
        ("true", &played),
        ("false", &None),
        ("<< >>", &played),
        ("(no)", &played),
    ] {
        assert_eq!(movie(&format!("/A {entry}")).playing, *playing, "{entry}");
    }
    let stated = [
        "5 0 R",
        "<< /F (a.mov) /Rotate 45 /Aspect [0 5] /Poster false >>",
        "<< /F (a.mov) /Rotate (90) /Aspect [5] /Poster (yes) >>",
        "<< /F (a.mov) /Rotate 720 /Aspect 5 /Poster << >> >>",
    ];
    for stated in stated {
        let movie = movie(&format!("/Movie {stated}")).movie.expect("a movie");
        let file = movie.file.expect("a file");
        let NamedFile::Path(path) = file.outside.expect("a name") else {
            panic!("it is a path");
        };
        assert_eq!(
            (file.stream, &path.names[..]),
            (None, &["a.mov".to_owned()][..])
        );
        assert_eq!((movie.size, movie.rotation), (None, 0), "{stated}");
        assert_eq!(movie.poster, MoviePoster::None, "{stated}");
    }
    let shown = movie("/Movie << /Poster true /Rotate -270 >>").movie;
    let shown = shown.expect("a movie");
    assert_eq!((shown.file, shown.poster), (None, MoviePoster::Movie));
    assert_eq!(shown.rotation, 90);

    let nothing = "/RichMediaContent 5 /RichMediaSettings [] /3DU 7";
    let unknown = "/RichMediaContent << /Assets 5 /Configurations 5 /Views << >> >> \
        /RichMediaSettings << /Activation << /Condition /XX /Configuration 5 /View [] \
            /Animation << /Subtype /Waving /PlayCount 5 /Speed 2 >> \
            /Presentation << /Style /Framed /Window << >> /Toolbar /Yes >> /Scripts 5 >> \
        /Deactivation << /Condition /XX >> >>";
    for entries in ["", nothing, unknown] {
        let rich = rich_media(entries, &[]);
        assert_eq!((rich.content, rich.units.clone()), (None, None));
        assert!(rich.assets.is_empty() && rich.configurations.is_empty());
        assert!(rich.views.is_empty());
        assert_eq!((rich.configuration(), rich.view()), (None, None));
        assert_eq!(rich.deactivated, DeactivatedBy::Request);
        let activation = &rich.activation;
        assert_eq!(activation.activated, ActivatedBy::Request);
        assert_eq!(
            (&activation.configuration, &activation.view),
            (&None, &None)
        );
        assert_eq!(activation.animation, AnimationStyle::None);
        assert_eq!(activation.window, None);
        assert!(!activation.transparent && !activation.navigation);
        assert!(!activation.toolbar && !activation.passes_context_click);
        assert!(activation.scripts.is_empty());
    }

    // The first of a list is what is begun with; motions are played without end; and a window is of
    // the size and in the place that its tables have.
    let rich = rich_media(
        "/RichMediaContent << /Configurations [<< /Name (One) >> << /Name (Two) >>] \
            /Views [<< /XN (One) >> << /XN (Two) >>] >> \
        /RichMediaSettings << /Activation << /Animation << /Subtype /Linear >> \
            /Presentation << /Style /Windowed >> >> >>",
        &[],
    );
    let name = rich.configuration().and_then(|one| one.name.as_deref());
    assert_eq!(name, Some("One"));
    assert_eq!(rich.configurations[0].kind, None);
    assert_eq!(rich.view(), rich.views.first());
    let AnimationStyle::Linear(played) = rich.activation.animation else {
        panic!("{:?}", rich.activation.animation);
    };
    assert_eq!((played.times, played.speed), (None, 1.0));
    let window = rich.activation.window.expect("a window");
    assert_eq!(
        (window.width.first, window.width.most, window.width.least),
        (288, 576, 72)
    );
    assert_eq!(
        (window.height.first, window.height.most, window.height.least),
        (216, 432, 72)
    );
    assert_eq!(window.place, [WindowPlace::Far, WindowPlace::Near]);
    assert_eq!(window.offset, [18.0, 18.0]);
}

/// A configuration and a view that are named and in no list are read all the same, and so is what a
/// Flash movie is given, which PDF 2.0 has no longer.
#[test]
fn what_is_named_and_not_listed_is_read_all_the_same() {
    let rich = rich_media(
        "/RichMediaContent << /Configurations [<< /Name (Listed) >>] \
            /Views [<< /XN (Listed) >>] >> \
        /RichMediaSettings << /Activation << /Configuration 5 0 R \
            /View << /XN (Own) >> >> >>",
        &[
            "<< /Subtype /Flash /Name (Player) /Instances [<< /Subtype /Flash /Asset (player.swf) \
                /Params << /Type /RichMediaParams /FlashVars (source=harbour.mp4&autoPlay=true) \
                    /Binding /Material /BindingMaterial (Sail) /Settings 6 0 R \
                    /CuePoints [<< /Type /CuePoint /Subtype /Navigation /Name (Start) /Time 0 >> \
                        << /Subtype /Event /Name (Bell) /Time 1500.5 \
                            /A << /S /Named /N /NextPage >> >> 7] >> >> \
                << /Subtype /Hologram /Params << /Binding /Foreground >> >>] >>",
            "<< /Length 0 >>\nstream\n\nendstream",
        ],
    );
    let Some(Chosen::Unlisted(player)) = &rich.activation.configuration else {
        panic!("{:?}", rich.activation.configuration);
    };
    assert_eq!(rich.configuration(), Some(&**player));
    assert_eq!(player.reference, Some(named(5)));
    assert_eq!(player.kind, Some(RichMediaKind::Flash));
    let own = rich.view().and_then(|view| view.view.name.as_deref());
    assert_eq!(own, Some("Own"));
    let [flash, hologram] = &player.instances[..] else {
        panic!("{:?}", player.instances);
    };
    let given = flash.parameters.as_ref().expect("parameters");
    let variables = "source=harbour.mp4&autoPlay=true".to_owned();
    assert_eq!(given.variables, Some(TextOrStream::Text(variables)));
    assert_eq!(given.binding, RichMediaBinding::Material("Sail".to_owned()));
    assert_eq!(given.settings, Some(TextOrStream::Stream(named(6))));
    let points = given.cue_points.iter().map(|point| {
        let actions = point.actions.iter().map(Action::subtype);
        (
            point.navigation,
            point.name.as_deref(),
            point.time,
            actions.count(),
        )
    });
    assert_eq!(
        points.collect::<Vec<_>>(),
        [
            (Some(true), Some("Start"), Some(0.0), 0),
            (Some(false), Some("Bell"), Some(1500.5), 1),
        ]
    );
    let [Action::Named(_)] = &given.cue_points[1].actions[..] else {
        panic!("{:?}", given.cue_points[1].actions);
    };
    assert_eq!(
        hologram.kind,
        Some(RichMediaKind::Other("Hologram".to_owned()))
    );
    assert_eq!(hologram.asset, None);
    let given = hologram.parameters.as_ref().expect("parameters");
    assert_eq!((&given.variables, &given.settings), (&None, &None));
    assert_eq!(given.binding, RichMediaBinding::Foreground);
}

/// What rich media that many annotations have between them cost is paid for by each annotation: the
/// texts, the entries of a list whatever they are, and a tree of names that has none.
#[test]
fn what_rich_media_share_is_paid_for_each_time() {
    let listed = |content: &str, objects: &[&str]| {
        let rich =
            format!("<< /Subtype /RichMedia /Rect [0 0 9 9] /RichMediaContent << {content} >> >>");
        let objects: Vec<_> = [&*rich]
            .iter()
            .chain(objects)
            .map(|text| object(text))
            .collect();
        let doc = opened("", &format!("[{}]", "5 0 R ".repeat(200)), &objects);
        let media = doc.page(0).expect("a page").media();
        let whole = media.iter().filter(|annotation| !annotation.incomplete);
        let whole = whole.count();
        assert!(media[..whole]
            .iter()
            .all(|annotation| !annotation.incomplete));
        (whole, media.len())
    };
    // A mebibyte of a name in each configuration, and two of those.
    let name = format!("({})", "a".repeat(1 << 20));
    let two = "/Configurations [<< /Name 6 0 R >> << /Name 6 0 R >>]";
    let (whole, _) = listed(two, &[&name]);
    assert!((30..32).contains(&whole), "{whole}");

    // A hundred thousand numbers in the place of configurations, and as many kids without a name.
    let numbers = format!("[{}]", "7 ".repeat(100_000));
    let (whole, all) = listed("/Configurations 6 0 R", &[&numbers]);
    assert!((1..20).contains(&whole) && all < 200, "{whole} of {all}");
    let kids = format!("[{}]", "7 0 R ".repeat(100_000));
    let (whole, all) = listed("/Assets << /Kids 6 0 R >>", &[&kids, "<< >>"]);
    assert!((1..50).contains(&whole), "{whole}");
    assert_eq!(all, whole + 2, "nothing is left to pay with");
}
