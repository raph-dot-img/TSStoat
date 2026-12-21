//! QR code of the safety number (SPEC section 7.7).
use image::{GrayImage, ImageReader, Limits, imageops};
use qrcode::{Color, EcLevel, QrCode};
use std::io::Cursor;
use tss_ipc::QrMatrix;

/// Largest side of an image, in pixels.
const MAX_SIDE: u32 = 10_000;
/// Memory that the decoder of images can use. It holds a photo of 48 megapixels.
const MAX_MEMORY: u64 = 160 * 1024 * 1024;
/// Reduced size for the first try. It is faster, and hides the noise of a photo.
const SMALL_SIDE: u32 = 1_200;
/// A photo has very few codes. A drawing made to be slow can have thousands.
const MAX_CODES: usize = 8;

/// Draws bytes. `None` if they are too long for a QR code.
#[must_use]
pub fn encode(content: &[u8]) -> Option<QrMatrix> {
    let code = QrCode::with_error_correction_level(content, EcLevel::M).ok()?;
    Some(QrMatrix {
        width: u32::try_from(code.width()).ok()?,
        cells: code
            .into_colors()
            .into_iter()
            .map(|colour| colour == Color::Dark)
            .collect(),
    })
}

/// Reads the QR code of a PNG, JPEG or WebP image.
///
/// `None` if there is no readable code, or if two codes say different things:
/// nobody could tell which one was compared. This takes processor time, so do
/// not call it on an asynchronous thread.
#[must_use]
pub fn decode(file: &[u8]) -> Option<Vec<u8>> {
    let mut reader = ImageReader::new(Cursor::new(file))
        .with_guessed_format()
        .ok()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(MAX_MEMORY);
    reader.limits(limits);
    // Transparent pixels would become black.
    let image = on_white(&reader.decode().ok()?);
    let (width, height) = image.dimensions();
    let largest = width.max(height);
    if largest > SMALL_SIDE {
        let reduce = |side: u32| {
            let side = u64::from(side) * u64::from(SMALL_SIDE) / u64::from(largest);
            u32::try_from(side).unwrap_or(SMALL_SIDE).max(1)
        };
        let small = imageops::thumbnail(&image, reduce(width), reduce(height));
        if let Some(found) = find(&small) {
            return found;
        }
    }
    find(&image)?
}

/// `Some(None)`: there are codes, and they disagree.
fn find(image: &GrayImage) -> Option<Option<Vec<u8>>> {
    let (width, height) = (image.width() as usize, image.height() as usize);
    let pixels = image.as_raw();
    let mut prepared = rqrr::PreparedImage::prepare_from_greyscale(width, height, |x, y| {
        pixels.get(y * width + x).copied().unwrap_or(u8::MAX)
    });
    let mut found: Option<Vec<u8>> = None;
    for grid in prepared.detect_grids().iter().take(MAX_CODES) {
        let mut content = Vec::new();
        if grid.decode_to(&mut content).is_err() {
            continue;
        }
        if found.as_ref().is_some_and(|other| *other != content) {
            return Some(None);
        }
        found = Some(content);
    }
    found.map(Some)
}

fn on_white(image: &image::DynamicImage) -> GrayImage {
    if !image.color().has_alpha() {
        return image.to_luma8();
    }
    let source = image.to_luma_alpha8();
    GrayImage::from_fn(source.width(), source.height(), |x, y| {
        let [light, alpha] = source.get_pixel(x, y).0;
        let (light, alpha) = (u16::from(light), u16::from(alpha));
        let mixed = (light * alpha + 255 * (255 - alpha)) / 255;
        image::Luma([u8::try_from(mixed).unwrap_or(u8::MAX)])
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{DynamicImage, ImageFormat, Luma, LumaA};
    use proptest::prelude::*;

    /// Not text, as in the fingerprint of libsignal.
    fn number() -> Vec<u8> {
        (0..=90u8).map(|n| n.wrapping_mul(37)).collect()
    }

    fn draw(content: &[u8], scale: u32) -> GrayImage {
        let matrix = encode(content).unwrap();
        let side = (matrix.width + 8) * scale;
        GrayImage::from_fn(side, side, |x, y| {
            let (x, y) = (x / scale, y / scale);
            let inside = |v: u32| (4..matrix.width + 4).contains(&v);
            let dark =
                inside(x) && inside(y) && matrix.cells[((y - 4) * matrix.width + x - 4) as usize];
            Luma([if dark { 0 } else { 255 }])
        })
    }

    fn save(image: impl Into<DynamicImage>, format: ImageFormat) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        image.into().write_to(&mut out, format).unwrap();
        out.into_inner()
    }

    #[test]
    fn a_code_survives_each_format() {
        let image = draw(&number(), 6);
        for format in [ImageFormat::Png, ImageFormat::Jpeg, ImageFormat::WebP] {
            assert_eq!(
                decode(&save(image.clone(), format)),
                Some(number()),
                "{format:?}"
            );
        }
    }

    #[test]
    fn a_code_is_found_in_a_big_turned_photo() {
        let code = imageops::rotate90(&draw(&number(), 12));
        let mut photo = GrayImage::from_fn(4_000, 3_000, |x, y| {
            Luma([180 + ((x / 40 + y / 30) % 5) as u8 * 10])
        });
        imageops::overlay(&mut photo, &code, 1_500, 900);
        assert_eq!(decode(&save(photo, ImageFormat::Jpeg)), Some(number()));
    }

    #[test]
    fn a_transparent_background_is_white() {
        let code = draw(&number(), 6);
        let image = image::GrayAlphaImage::from_fn(code.width(), code.height(), |x, y| {
            let dark = code.get_pixel(x, y).0[0] == 0;
            LumaA([0, if dark { 255 } else { 0 }])
        });
        assert_eq!(decode(&save(image, ImageFormat::Png)), Some(number()));
    }

    #[test]
    fn two_codes_that_disagree_give_nothing() {
        let (one, two) = (draw(b"one", 6), draw(b"two", 6));
        let pair = |right: &GrayImage| {
            let mut both = GrayImage::from_pixel(600, 300, Luma([255]));
            imageops::overlay(&mut both, &one, 10, 10);
            imageops::overlay(&mut both, right, 300, 10);
            decode(&save(both, ImageFormat::Png))
        };
        assert_eq!(pair(&two), None);
        assert_eq!(pair(&one), Some(b"one".to_vec()));
    }

    #[test]
    fn other_files_give_nothing() {
        for file in [&b""[..], b"hello", b"GIF89a", b"\x89PNG\r\n\x1A\n"] {
            assert_eq!(decode(file), None);
        }
        let empty = GrayImage::from_pixel(50, 50, Luma([255]));
        assert_eq!(decode(&save(empty, ImageFormat::Png)), None);
        assert!(encode(&[0; 4_000]).is_none());
    }

    #[test]
    fn a_small_file_with_a_huge_image_is_refused() {
        // The header says 60,000 pixels by 60,000. The rest does not matter.
        let mut file = save(draw(b"x", 2), ImageFormat::Png);
        file[16..24].copy_from_slice(&[0, 0, 0xEA, 0x60, 0, 0, 0xEA, 0x60]);
        // The sum must be right, or the test would prove nothing.
        let sum = crc(&file[12..29]);
        file[29..33].copy_from_slice(&sum.to_be_bytes());
        let error = |file: &[u8]| {
            let mut reader = ImageReader::new(Cursor::new(file.to_vec()))
                .with_guessed_format()
                .unwrap();
            let mut limits = Limits::default();
            limits.max_image_width = Some(MAX_SIDE);
            reader.limits(limits);
            reader.decode().unwrap_err()
        };
        assert!(matches!(error(&file), image::ImageError::Limits(_)));
        assert_eq!(decode(&file), None);
    }

    fn crc(data: &[u8]) -> u32 {
        !data.iter().fold(u32::MAX, |sum, byte| {
            (0..8).fold(sum ^ u32::from(*byte), |v, _| {
                (v >> 1) ^ (0xEDB8_8320 * (v & 1))
            })
        })
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(400))]

        #[test]
        fn hostile_drawings_do_not_stop_the_program(
            spots in prop::collection::vec((0..400u32, 0..400u32, 1..60u32, any::<u8>()), 0..30),
        ) {
            let mut image = draw(&number(), 6);
            for (x, y, size, light) in spots {
                let spot = GrayImage::from_pixel(size, size, Luma([light]));
                imageops::overlay(&mut image, &spot, x.into(), y.into());
            }
            // Damage gives the right content or nothing.
            if let Some(content) = find(&image).flatten() {
                prop_assert_eq!(content, number());
            }
        }

        #[test]
        fn noise_does_not_stop_the_program(
            width in 1..80usize,
            pixels in prop::collection::vec(any::<bool>(), 80..2_000),
        ) {
            let height = pixels.len() / width;
            let raw = pixels.iter().take(width * height).map(|p| u8::from(*p) * 255).collect();
            let image = GrayImage::from_raw(width as u32, height as u32, raw).unwrap();
            find(&image);
        }
    }
}
