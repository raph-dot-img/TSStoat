use super::*;
use image::metadata::Orientation;
use image::{AnimationDecoder as _, ImageDecoder, ImageReader};
use proptest::prelude::*;
use std::io::Cursor;

/// Written in each fixture, in every block that can hold text.
const SECRET: &[u8] = b"SECRET-PLACE";

macro_rules! pictures {
    ($($name:literal),* $(,)?) => {
        [$(($name, include_bytes!(concat!("../../fixtures/pictures/", $name)).as_slice())),*]
    };
}

const PICTURES: [(&str, &[u8]); 9] = pictures![
    "turned.jpg",
    "progressive.jpg",
    "cmyk.jpg",
    "turned.png",
    "animated.png",
    "turned.webp",
    "simple.webp",
    "animated.webp",
    "animated.gif",
];

fn picture(name: &str) -> &'static [u8] {
    PICTURES.iter().find(|(n, _)| *n == name).unwrap().1
}

fn clean(file: &[u8]) -> Vec<u8> {
    match strip(file) {
        Stripped::Clean(out) => out,
        other => panic!("{other:?}"),
    }
}

fn contains(file: &[u8], words: &[u8]) -> bool {
    file.windows(words.len()).any(|window| window == words)
}

/// What a browser shows: pixels, colour profile and orientation.
fn shown(file: &[u8]) -> (Vec<u8>, Option<Vec<u8>>, Orientation) {
    let reader = ImageReader::new(Cursor::new(file))
        .with_guessed_format()
        .unwrap();
    let mut decoder = reader.into_decoder().unwrap();
    let profile = decoder.icc_profile().unwrap();
    let orientation = decoder.orientation().unwrap();
    let mut pixels = vec![0; decoder.total_bytes() as usize];
    decoder.read_image(&mut pixels).unwrap();
    (pixels, profile, orientation)
}

#[test]
fn the_picture_stays_and_the_place_goes() {
    for (name, file) in PICTURES {
        if name != "simple.webp" {
            assert!(contains(file, SECRET), "{name}: the fixture proves nothing");
        }
        let out = clean(file);
        assert!(!contains(&out, SECRET), "{name}");
        assert_eq!(shown(&out), shown(file), "{name}");
        // Nothing is left to remove.
        assert_eq!(clean(&out), out, "{name}");
    }
}

#[test]
fn orientation_and_colour_profile_stay() {
    for (name, expected) in [
        ("turned.jpg", Orientation::Rotate90),
        ("turned.png", Orientation::Rotate270),
        ("turned.webp", Orientation::Rotate180),
    ] {
        let (_, profile, orientation) = shown(&clean(picture(name)));
        assert_eq!(orientation, expected, "{name}");
        assert!(profile.is_some(), "{name}");
    }
}

#[test]
fn animations_keep_their_frames() {
    let delays = |frames: image::Frames<'_>| {
        let frames = frames.collect_frames().unwrap();
        let show = |f: image::Frame| (f.delay().numer_denom_ms(), f.into_buffer().into_raw());
        frames.into_iter().map(show).collect::<Vec<_>>()
    };
    let gif = |file: &[u8]| {
        let decoder = image::codecs::gif::GifDecoder::new(Cursor::new(file.to_vec())).unwrap();
        delays(decoder.into_frames())
    };
    let webp = |file: &[u8]| {
        let decoder = image::codecs::webp::WebPDecoder::new(Cursor::new(file.to_vec())).unwrap();
        delays(decoder.into_frames())
    };
    let png = |file: &[u8]| {
        let decoder = image::codecs::png::PngDecoder::new(Cursor::new(file.to_vec())).unwrap();
        delays(decoder.apng().unwrap().into_frames())
    };
    let file = picture("animated.gif");
    assert_eq!(gif(file).len(), 2);
    assert_eq!(gif(&clean(file)), gif(file));
    // The animation still repeats.
    assert!(contains(&clean(file), b"NETSCAPE2.0"));
    let file = picture("animated.webp");
    assert_eq!(webp(file).len(), 2);
    assert_eq!(webp(&clean(file)), webp(file));
    let file = picture("animated.png");
    assert_eq!(png(file).len(), 2);
    assert_eq!(png(&clean(file)), png(file));
}

#[test]
fn a_thumbnail_does_not_show_the_picture_before_a_crop() {
    let mut file = b"\xFF\xD8\xFF\xE0\0\x13JFIF\0\x01\x02\x01\0\x48\0\x48\x01\x01abc".to_vec();
    let simple = picture("progressive.jpg");
    // Skips the start and the first block of the real file.
    let length = usize::from(u16::from_be_bytes([simple[4], simple[5]]));
    file.extend_from_slice(&simple[4 + length..]);
    let out = clean(&file);
    assert!(out.starts_with(b"\xFF\xD8\xFF\xE0\0\x10JFIF\0\x01\x02\x01\0\x48\0\x48\0\0\xFF"));
    assert_eq!(shown(&out).0, shown(simple).0);
}

#[test]
fn unknown_and_damaged_files_have_distinct_answers() {
    for text in [
        &b""[..],
        b"hello",
        b"%PDF-1.7",
        b"PK\x03\x04",
        b"RIFF\0\0\0\0WAVE",
    ] {
        assert_eq!(strip(text), Stripped::NotAnImage, "{text:?}");
    }
    for start in [
        &b"\0\0\0\x18ftypheic\0\0\0\0"[..],
        b"\0\0\0\x18ftypavif\0\0\0\0",
        b"\0\0\0\x18ftypisom\0\0\0\0",
        b"\0\0\0\x14ftypqt  \0\0\0\0",
        b"II*\0\x08\0\0\0",
        b"MM\0*\0\0\0\x08",
        b"<?xml version='1.0'?><!-- x --><SVG xmlns=''>",
        b"BM....",
    ] {
        assert_eq!(strip(start), Stripped::Unsupported, "{start:?}");
    }
    // A cut file is not clean: nobody knows what the missing part changed.
    for name in ["turned.jpg", "turned.png", "turned.webp"] {
        let file = picture(name);
        let half = &file[..file.len() / 2];
        assert_eq!(strip(half), Stripped::Unsupported, "{name}");
    }
}

#[test]
fn a_gif_without_an_end_mark_is_accepted() {
    let file = clean(picture("animated.gif"));
    assert_eq!(clean(&file[..file.len() - 1]), file);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(3000))]

    /// No panic, and an answer that is stable, for any damage to a real file.
    #[test]
    fn hostile_files_do_not_stop_the_program(
        index in 0..PICTURES.len(),
        changes in prop::collection::vec((any::<prop::sample::Index>(), any::<u8>()), 1..12),
        cut in any::<prop::sample::Index>(),
        cuts in any::<bool>(),
    ) {
        let mut file = PICTURES[index].1.to_vec();
        for (at, value) in changes {
            let at = at.index(file.len());
            file[at] = value;
        }
        if cuts {
            file.truncate(cut.index(file.len()));
        }
        if let Stripped::Clean(out) = strip(&file) {
            prop_assert!(out.len() <= file.len() + 64);
            prop_assert_eq!(strip(&out), Stripped::Clean(out.clone()));
        }
    }

    #[test]
    fn random_blocks_do_not_stop_the_program(
        start in prop::sample::select(vec![
            &b"\xFF\xD8"[..], PNG_SIGNATURE, b"RIFF\xFF\xFF\0\0WEBP", b"GIF89a",
        ]),
        rest in prop::collection::vec(any::<u8>(), 0..300),
    ) {
        strip(&[start, &rest].concat());
    }

    #[test]
    fn orientation_never_stops_the_program(tiff in prop::collection::vec(any::<u8>(), 0..80)) {
        orientation(&tiff);
        orientation(&[b"II*\0", tiff.as_slice()].concat());
        orientation(&[b"MM\0*", tiff.as_slice()].concat());
    }
}
