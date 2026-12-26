//! What leaves the machine: the pixels, and nothing else.

use std::io::Cursor;

use image::codecs::gif::GifEncoder;
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::{DynamicImage, Frame, ImageEncoder, ImageFormat, Rgb, RgbImage, Rgba, RgbaImage};
use theseus_lang::Lang;
use theseus_pictures::{BYTES, Refused, drawing, drawn_size, is_picture, ready};

fn flat(w: u32, h: u32) -> DynamicImage {
    DynamicImage::ImageRgb8(RgbImage::from_pixel(w, h, Rgb([200, 30, 30])))
}

fn file(picture: &DynamicImage, format: ImageFormat) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    picture.write_to(&mut out, format).unwrap();
    out.into_inner()
}

/// Exif with an orientation and a GPS latitude reference, and words to look for.
fn exif(turn: u8) -> Vec<u8> {
    let mut out = b"II*\0\x08\0\0\0".to_vec();
    out.extend([2, 0]); // two entries
    out.extend([0x12, 0x01, 3, 0, 1, 0, 0, 0, turn, 0, 0, 0]);
    out.extend([0x0e, 0x01, 2, 0, 20, 0, 0, 0, 38, 0, 0, 0]); // description
    out.extend([0, 0, 0, 0]);
    out.extend(b"GPS 37.5665N 126.978");
    out
}

fn holds(bytes: &[u8], words: &[u8]) -> bool {
    bytes.windows(words.len()).any(|w| w == words)
}

/// A picture that neither PNG nor a low JPEG quality makes small.
fn noise(w: u32, h: u32) -> DynamicImage {
    let mut n = 7u32;
    DynamicImage::ImageRgb8(RgbImage::from_fn(w, h, |_, _| {
        n = n.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let [a, b, c, _] = n.to_be_bytes();
        Rgb([a, b, c])
    }))
}

#[test]
fn a_file_is_what_it_holds_and_not_what_it_is_called() {
    for (format, media_type, sent) in [
        (ImageFormat::Png, "image/png", "image/png"),
        (ImageFormat::Jpeg, "image/jpeg", "image/jpeg"),
        (ImageFormat::Gif, "image/gif", "image/png"),
        (ImageFormat::WebP, "image/webp", "image/png"),
    ] {
        let bytes = file(&flat(40, 20), format);
        assert!(is_picture(&bytes));
        let p = ready(&bytes).unwrap();
        assert_eq!((p.original_type, p.media_type), (media_type, sent));
        assert_eq!((p.width, p.height, p.moves), (40, 20, false));
        assert_eq!(p.note(Lang::En), None);
        assert!(is_picture(&p.bytes));
    }
    let refused = |bytes: &[u8]| ready(bytes).unwrap_err().to_string();
    for (bytes, says) in [
        (&b"fn main() {}"[..], "is not a picture I can send"),
        (b"", "is not a picture I can send"),
        (b"<?xml version=\"1.0\"?><svg/>", "is an SVG"),
        (b"%PDF-1.7", "is a PDF"),
        (b"\0\0\0\x18ftypheic", "is a HEIC"),
    ] {
        let said = refused(bytes);
        assert!(said.contains(says), "{said}");
    }
    // the start of a PNG and nothing after it
    let cut = &file(&flat(40, 20), ImageFormat::Png)[..40];
    assert!(matches!(ready(cut), Err(Refused::Unreadable(_))));
}

#[test]
fn metadata_stays_here_and_the_picture_stands_upright() {
    let mut bytes = Vec::new();
    let mut to = JpegEncoder::new_with_quality(&mut bytes, 95);
    to.set_exif_metadata(exif(6)).unwrap();
    flat(40, 20).write_with_encoder(to).unwrap();
    assert!(holds(&bytes, b"GPS 37.5665N"), "the test's own file has it");
    let p = ready(&bytes).unwrap();
    assert!(!holds(&p.bytes, b"GPS") && !holds(&p.bytes, b"Exif"));
    assert_eq!((p.width, p.height), (20, 40), "turned as the camera was");

    let mut bytes = Vec::new();
    let mut to = PngEncoder::new(&mut bytes);
    to.set_exif_metadata(exif(1)).unwrap();
    to.set_icc_profile(b"the monitor of Kim".to_vec()).unwrap();
    flat(40, 20).write_with_encoder(to).unwrap();
    bytes.extend(b"hidden behind the end");
    assert!(holds(&bytes, b"GPS 37.5665N"));
    let p = ready(&bytes).unwrap();
    for words in [&b"GPS"[..], b"eXIf", b"iCCP", b"hidden"] {
        assert!(!holds(&p.bytes, words));
    }
    assert_eq!(image::load_from_memory(&p.bytes).unwrap(), flat(40, 20));
}

#[test]
fn a_screenshot_stays_sharp_and_a_large_one_is_scaled() {
    // one-pixel strokes, as small letters have
    let strokes = |w, h| {
        DynamicImage::ImageRgb8(RgbImage::from_fn(w, h, |x, y| {
            Rgb([if (x / 2 + y / 9) % 3 == 0 { 20 } else { 240 }; 3])
        }))
    };
    let shot = strokes(1920, 1080);
    let p = ready(&file(&shot, ImageFormat::Png)).unwrap();
    assert_eq!(p.media_type, "image/png");
    assert_eq!(image::load_from_memory(&p.bytes).unwrap(), shot, "exactly");

    let p = ready(&file(&strokes(3840, 2160), ImageFormat::Png)).unwrap();
    assert_eq!((p.width, p.height), (2666, 1500));
    assert_eq!((p.original_width, p.original_height), (3840, 2160));
    assert_eq!(p.note(Lang::En), None);

    let p = ready(&file(&strokes(600, 20_000), ImageFormat::Png)).unwrap();
    assert_eq!(p.height, 6000);
    let note = p.note(Lang::En).unwrap();
    assert!(
        note.starts_with("scaled from 600x20000 to 180x6000"),
        "{note}"
    );
}

#[test]
fn no_picture_is_heavier_than_a_request_can_carry() {
    let p = ready(&file(&noise(2400, 1600), ImageFormat::Png)).unwrap();
    assert_eq!(p.media_type, "image/jpeg");
    assert!(p.bytes.len() <= BYTES, "{}", p.bytes.len());
    let p = ready(&file(&noise(2400, 1600), ImageFormat::Jpeg)).unwrap();
    assert!(p.bytes.len() <= BYTES, "{}", p.bytes.len());
}

#[test]
fn what_shows_through_is_white_and_a_moving_picture_says_so() {
    let mut see_through = noise(1400, 1200).into_rgba8();
    see_through.put_pixel(0, 0, Rgba([0, 0, 0, 0]));
    for x in 0..64 {
        for y in 0..64 {
            see_through.put_pixel(x, y, Rgba([0, 0, 0, 0]));
        }
    }
    let p = ready(&file(
        &DynamicImage::ImageRgba8(see_through),
        ImageFormat::Png,
    ))
    .unwrap();
    assert_eq!(p.media_type, "image/jpeg");
    let corner = image::load_from_memory(&p.bytes).unwrap().into_rgb8();
    assert!(corner.get_pixel(8, 8).0.iter().all(|c| *c > 245));

    let mut bytes = Vec::new();
    let mut to = GifEncoder::new(&mut bytes);
    for shade in [10, 200] {
        let frame = RgbaImage::from_pixel(8, 8, Rgba([shade, shade, shade, 255]));
        to.encode_frame(Frame::new(frame)).unwrap();
    }
    drop(to);
    let p = ready(&bytes).unwrap();
    assert!(p.moves);
    assert_eq!(
        p.note(Lang::En).unwrap(),
        "it moves, and only its first picture is sent"
    );
    let first = image::load_from_memory(&p.bytes).unwrap().into_rgb8();
    assert!(first.get_pixel(4, 4).0[0] < 40);
}

#[test]
fn a_picture_that_would_fill_the_memory_is_refused() {
    // a PNG whose header claims 60000 by 60000
    let mut bytes = file(&flat(4, 4), ImageFormat::Png);
    bytes[16..20].copy_from_slice(&60_000u32.to_be_bytes());
    bytes[20..24].copy_from_slice(&60_000u32.to_be_bytes());
    assert!(ready(&bytes).is_err());
}

/// A drawing has no pixels of its own: it is drawn large enough to be read, and goes on white.
#[test]
fn a_drawing_goes_as_a_picture_on_white() {
    assert_eq!(drawn_size(24, 24), (1600, 1600));
    assert_eq!(drawn_size(4000, 1000), (1600, 400));
    assert_eq!(drawn_size(1_000_000, 1), (1600, 1));
    let half = RgbaImage::from_fn(4, 2, |x, _| match x {
        0 | 1 => Rgba([0, 0, 0, 0]),
        _ => Rgba([255, 0, 0, 255]),
    });
    let ready = drawing(half, 24, 12).unwrap();
    assert_eq!(
        (ready.media_type, ready.original_type),
        ("image/png", "image/svg+xml")
    );
    assert_eq!((ready.original_width, ready.original_height), (24, 12));
    assert_eq!(
        ready.note(Lang::En).unwrap(),
        "it is a drawing, and a picture of it is sent"
    );
    let sent = image::load_from_memory(&ready.bytes).unwrap().into_rgb8();
    assert_eq!(
        (sent.get_pixel(0, 0).0, sent.get_pixel(3, 0).0),
        ([255; 3], [255, 0, 0])
    );
}
