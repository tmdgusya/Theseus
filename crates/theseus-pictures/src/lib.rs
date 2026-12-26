//! A picture made ready to leave the machine.
//!
//! What a file is, its content says, not its name. Every picture is decoded and written anew, as
//! PNG or JPEG: those are the two forms every provider takes (Google's take no GIF, OpenAI's no
//! moving one), and nothing but the pixels gets into the new file. So where a photo was taken,
//! with what and by whom, and anything hidden behind the picture, stays here.
//!
//! One that is larger than models look at is scaled down. The limits leave text in a screenshot
//! readable: PNG keeps its edges sharp, and only what PNG cannot hold in [`BYTES`], which is
//! photographs, becomes JPEG.

use std::fmt;
use std::io::Cursor;

use image::codecs::gif::GifDecoder;
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::{CompressionType, FilterType, PngDecoder, PngEncoder};
use image::codecs::webp::WebPDecoder;
use image::metadata::Orientation;
use image::{
    AnimationDecoder, DynamicImage, GenericImageView, ImageDecoder, ImageFormat, ImageReader,
    ImageResult, Limits, Rgb, RgbImage, RgbaImage, imageops,
};
use theseus_lang::Lang;

/// Most bytes of a picture that is sent. Bedrock takes 3.75 MB, and 5 MB in base64.
pub const BYTES: usize = 3_000_000;
/// How many messages after its own a picture goes with. Each time it does, it is paid for.
pub const LATER: usize = 3;
/// Most pictures one request carries, and most bytes of them together, those of earlier messages
/// included. In base64 that stays under the 20 MB a whole request may have at Google and at
/// several hosts, and under the 20 pictures from which Anthropic takes only smaller ones.
pub const PER_REQUEST: usize = 8;
pub const BYTES_PER_REQUEST: usize = 12_000_000;
/// Most pixels sent: a little over what the models with the sharpest eyes look at
/// (4,784 patches of 28x28 at Anthropic, 2,500 of 32x32 at OpenAI).
const PIXELS: f64 = 4_000_000.0;
/// The longest side sent. Bedrock and Anthropic take 8,000, OpenAI looks at 6,000.
const SIDE: f64 = 6_000.0;

/// Larger files are not read, and larger pictures not decoded.
pub const FILE: u64 = 64 << 20;
const DECODED: u64 = 1 << 30;
const LARGEST: u32 = 30_000;

/// The longer side of a drawing that is sent, in pixels.
const DRAWN: f64 = 1600.0;
const DRAWING: &str = "image/svg+xml";

/// Below this part of its size, small text in a picture gets hard to read.
const LEGIBLE: f64 = 0.5;

/// A picture ready to be sent, and what it was made from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ready {
    /// `image/png` or `image/jpeg`.
    pub media_type: &'static str,
    pub width: u32,
    pub height: u32,
    pub bytes: Vec<u8>,
    /// The media type, width and height of the original.
    pub original_type: &'static str,
    pub original_width: u32,
    pub original_height: u32,
    /// It moves, and only its first picture is sent.
    pub moves: bool,
}

impl Ready {
    /// What a person should know that the picture itself does not show them.
    pub fn note(&self, lang: Lang) -> Option<String> {
        let (t, mut out) = (&lang.pic, Vec::new());
        if self.moves {
            out.push(t.moves.to_owned());
        }
        if self.original_type == DRAWING {
            out.push(t.drawing.to_owned());
        }
        if self.original_type != DRAWING
            && f64::from(self.width) < f64::from(self.original_width) * LEGIBLE
        {
            let from = format!("{}x{}", self.original_width, self.original_height);
            out.push(t.scaled(&from, &format!("{}x{}", self.width, self.height)));
        }
        (!out.is_empty()).then(|| out.join("; "))
    }
}

/// Why a file cannot be sent as a picture, to follow its name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// Not one of the kinds that are sent. What it is, where that is known.
    Kind(Option<Other>),
    TooLarge,
    Unreadable(String),
}

/// A kind of file that is not sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Other {
    Pdf,
    Bmp,
    Avif,
    /// Or a video: both begin alike.
    Heic,
    Svg,
}

impl Refused {
    pub fn said(&self, lang: Lang) -> String {
        let t = &lang.pic;
        match self {
            Refused::Kind(Some(kind)) => t.kind(match kind {
                Other::Pdf => &t.pdf,
                Other::Bmp => &t.bmp,
                Other::Avif => &t.avif,
                Other::Heic => &t.heic,
                Other::Svg => &t.svg,
            }),
            Refused::Kind(None) => t.no_kind.to_owned(),
            Refused::TooLarge => t.too_large.to_owned(),
            Refused::Unreadable(why) => t.not_read(why),
        }
    }
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.said(Lang::En))
    }
}

impl std::error::Error for Refused {}

/// What `bytes` are, by their first few.
fn kind(bytes: &[u8]) -> Result<(ImageFormat, &'static str), Refused> {
    let start = &bytes[..bytes.len().min(1024)];
    match image::guess_format(bytes) {
        Ok(ImageFormat::Png) => Ok((ImageFormat::Png, "image/png")),
        Ok(ImageFormat::Jpeg) => Ok((ImageFormat::Jpeg, "image/jpeg")),
        Ok(ImageFormat::Gif) => Ok((ImageFormat::Gif, "image/gif")),
        Ok(ImageFormat::WebP) => Ok((ImageFormat::WebP, "image/webp")),
        _ => Err(Refused::Kind(match start {
            [b'%', b'P', b'D', b'F', ..] => Some(Other::Pdf),
            [b'B', b'M', ..] => Some(Other::Bmp),
            [_, _, _, _, b'f', b't', b'y', b'p', b'a', b'v', ..] => Some(Other::Avif),
            [_, _, _, _, b'f', b't', b'y', b'p', ..] => Some(Other::Heic),
            _ if String::from_utf8_lossy(start).contains("<svg") => Some(Other::Svg),
            _ => None,
        })),
    }
}

/// Whether `bytes`, the start of a file, begin a picture that can be sent.
pub fn is_picture(bytes: &[u8]) -> bool {
    kind(bytes).is_ok()
}

/// The pixels a drawing (SVG) that says it is `width` by `height` is drawn in to be sent. It has
/// none of its own, so a small one is drawn as large as a big one.
pub fn drawn_size(width: u32, height: u32) -> (u32, u32) {
    let (w, h) = (f64::from(width.max(1)), f64::from(height.max(1)));
    let side = |n: f64| ((n * DRAWN / w.max(h)).round() as u32).max(1);
    (side(w), side(h))
}

/// Makes a drawing ready to be sent: `picture` is it, drawn, and it says it is `width` by
/// `height`. What can be seen through shows white, the page most drawings are made for.
pub fn drawing(picture: RgbaImage, width: u32, height: u32) -> Result<Ready, Refused> {
    let picture = DynamicImage::ImageRgb8(on_white(&picture));
    let (media_type, picture, bytes) =
        written(picture, ImageFormat::Png).map_err(|e| Refused::Unreadable(e.to_string()))?;
    Ok(Ready {
        media_type,
        width: picture.width(),
        height: picture.height(),
        bytes,
        original_type: DRAWING,
        original_width: width,
        original_height: height,
        moves: false,
    })
}

/// Makes the picture in `bytes` ready to be sent.
pub fn ready(bytes: &[u8]) -> Result<Ready, Refused> {
    if bytes.len() as u64 > FILE {
        return Err(Refused::TooLarge);
    }
    let (format, original_type) = kind(bytes)?;
    // a decoder that panics on a broken file loses that picture only
    std::panic::catch_unwind(|| read(bytes, format, original_type))
        .unwrap_or_else(|_| Err(Refused::Unreadable("it is damaged".into())))
}

fn read(bytes: &[u8], format: ImageFormat, original_type: &'static str) -> Result<Ready, Refused> {
    let unreadable = |e: image::ImageError| match e {
        image::ImageError::Limits(_) => Refused::TooLarge,
        e => Refused::Unreadable(e.to_string()),
    };
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = Limits::default();
    limits.max_alloc = Some(DECODED);
    limits.max_image_width = Some(LARGEST);
    limits.max_image_height = Some(LARGEST);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(unreadable)?;
    // how the camera was held is metadata too, so the pixels are turned before it goes
    let turn = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut picture = DynamicImage::from_decoder(decoder).map_err(unreadable)?;
    picture.apply_orientation(turn);
    let (original_width, original_height) = picture.dimensions();
    if original_width == 0 || original_height == 0 {
        return Err(Refused::Unreadable("it is empty".into()));
    }
    let picture = eight_bit(scaled(picture, fit(original_width, original_height)));
    let (media_type, picture, sent) = written(picture, format).map_err(unreadable)?;
    Ok(Ready {
        media_type,
        width: picture.width(),
        height: picture.height(),
        bytes: sent,
        original_type,
        original_width,
        original_height,
        moves: moves(bytes, format),
    })
}

/// More than one picture is in the file.
fn moves(bytes: &[u8], format: ImageFormat) -> bool {
    let file = Cursor::new(bytes);
    match format {
        ImageFormat::Gif => {
            GifDecoder::new(file).is_ok_and(|d| d.into_frames().take(2).count() > 1)
        }
        ImageFormat::WebP => WebPDecoder::new(file).is_ok_and(|d| d.has_animation()),
        ImageFormat::Png => PngDecoder::new(file).is_ok_and(|d| d.is_apng().unwrap_or_default()),
        _ => false,
    }
}

/// The size `width` by `height` is sent in. Its shape stays, and nothing is made larger.
fn fit(width: u32, height: u32) -> (u32, u32) {
    let (w, h) = (f64::from(width), f64::from(height));
    let by = (PIXELS / (w * h)).sqrt().min(SIDE / w.max(h));
    if by >= 1.0 {
        return (width, height);
    }
    let side = |n: f64| ((n * by).floor() as u32).max(1);
    (side(w), side(h))
}

fn scaled(picture: DynamicImage, (width, height): (u32, u32)) -> DynamicImage {
    if picture.dimensions() == (width, height) {
        return picture;
    }
    // of the filters there are, the one that keeps the strokes of small letters apart
    picture.resize_exact(width, height, imageops::FilterType::Lanczos3)
}

/// Eight bits a channel, and no transparency where nothing is transparent.
fn eight_bit(picture: DynamicImage) -> DynamicImage {
    let color = picture.color();
    match (color.has_color(), color.has_alpha()) {
        (false, false) => DynamicImage::ImageLuma8(picture.into_luma8()),
        (true, false) => DynamicImage::ImageRgb8(picture.into_rgb8()),
        (_, true) => {
            let picture = picture.into_rgba8();
            if picture.pixels().all(|p| p.0[3] == u8::MAX) {
                DynamicImage::ImageRgb8(DynamicImage::ImageRgba8(picture).into_rgb8())
            } else {
                DynamicImage::ImageRgba8(picture)
            }
        }
    }
}

/// `picture` as a file of at most [`BYTES`], and as it is in there.
fn written(
    mut picture: DynamicImage,
    from: ImageFormat,
) -> ImageResult<(&'static str, DynamicImage, Vec<u8>)> {
    if from != ImageFormat::Jpeg {
        let bytes = png(&picture)?;
        if bytes.len() <= BYTES {
            return Ok(("image/png", picture, bytes));
        }
    }
    loop {
        for quality in [92, 85] {
            let bytes = jpeg(&picture, quality)?;
            if bytes.len() <= BYTES {
                return Ok(("image/jpeg", picture, bytes));
            }
        }
        let side = |n: u32| (n * 4 / 5).max(1);
        let size = (side(picture.width()), side(picture.height()));
        picture = scaled(picture, size);
    }
}

fn png(picture: &DynamicImage) -> ImageResult<Vec<u8>> {
    let mut out = Vec::new();
    let to = PngEncoder::new_with_quality(&mut out, CompressionType::Default, FilterType::Adaptive);
    picture.write_with_encoder(to)?;
    Ok(out)
}

/// `picture` on paper: what shows through is white.
fn on_white(picture: &RgbaImage) -> RgbImage {
    let on_white = |c: u8, a: u8| {
        let (c, a) = (u32::from(c), u32::from(a));
        ((c * a + 255 * (255 - a) + 127) / 255) as u8
    };
    RgbImage::from_fn(picture.width(), picture.height(), |x, y| {
        let [r, g, b, a] = picture.get_pixel(x, y).0;
        Rgb([on_white(r, a), on_white(g, a), on_white(b, a)])
    })
}

/// JPEG has no transparency, so the picture goes on paper.
fn jpeg(picture: &DynamicImage, quality: u8) -> ImageResult<Vec<u8>> {
    let mut out = Vec::new();
    let to = JpegEncoder::new_with_quality(&mut out, quality);
    match picture {
        DynamicImage::ImageRgba8(p) => {
            let flat = on_white(p);
            flat.write_with_encoder(to)?;
        }
        other => other.write_with_encoder(to)?,
    }
    Ok(out)
}
