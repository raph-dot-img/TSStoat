//! Removal of the metadata of images (SPEC section 7.6).
//!
//! The pixels are not decoded and not changed. Each container is read block by
//! block, and only the blocks of a closed list are copied: a block that we do
//! not know is a block that could hold a place or a name. Two things are kept
//! because the picture looks wrong without them: the colour profile, and the
//! orientation, written again alone.
//!
//! Limits: a colour profile can name the maker of a screen or of a camera. What
//! the picture shows is not metadata. A hidden mark in the pixels stays.

/// What [`strip`] did with a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stripped {
    /// The same picture without its metadata.
    Clean(Vec<u8>),
    /// A picture or a video that this module cannot clean, or a damaged file.
    /// The user must know it before the file leaves.
    Unsupported,
    /// Not a picture and not a video.
    NotAnImage,
}

pub fn strip(file: &[u8]) -> Stripped {
    let cleaned = if file.starts_with(b"\xFF\xD8") {
        jpeg(file)
    } else if file.starts_with(PNG_SIGNATURE) {
        png(file)
    } else if file.starts_with(b"RIFF") && file.get(8..12) == Some(b"WEBP") {
        webp(file)
    } else if file.starts_with(b"GIF87a") || file.starts_with(b"GIF89a") {
        gif(file)
    } else if is_other_picture(file) {
        None
    } else {
        return Stripped::NotAnImage;
    };
    cleaned.map_or(Stripped::Unsupported, Stripped::Clean)
}

/// Formats that can hold a place and that we do not clean.
fn is_other_picture(file: &[u8]) -> bool {
    const STARTS: [&[u8]; 11] = [
        b"II*\0",            // TIFF and most raw formats
        b"MM\0*",            // TIFF, big-endian
        b"II+\0",            // BigTIFF
        b"MM\0+",            // BigTIFF, big-endian
        b"BM",               // BMP
        b"8BPS",             // Photoshop
        b"\xFF\x0A",         // JPEG XL
        b"\0\0\0\x0CJXL ",   // JPEG XL in a container
        b"\0\0\0\x0CjP  ",   // JPEG 2000
        b"\x1A\x45\xDF\xA3", // Matroska and WebM
        b"FUJIFILM",         // Raw
    ];
    // HEIC, AVIF, MP4, MOV and CR3 share one container.
    let iso_media = matches!(file.get(4..8), Some(b"ftyp" | b"moov" | b"mdat" | b"wide"));
    let avi = file.starts_with(b"RIFF") && file.get(8..12) == Some(b"AVI ");
    let start = file.get(..file.len().min(1024)).unwrap_or_default();
    let svg = start
        .windows(4)
        .any(|window| window.eq_ignore_ascii_case(b"<svg"));
    iso_media || avi || svg || STARTS.iter().any(|known| file.starts_with(known))
}

/// Reads forward. Every read checks its bounds.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(count)?;
        self.0 = rest;
        Some(taken)
    }

    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)?.try_into().ok()
    }

    fn byte(&mut self) -> Option<u8> {
        self.array().map(|[byte]| byte)
    }
}

// Orientation.

/// Value of the orientation tag, from 2 to 8. 1 is the default, so it is absent.
fn orientation(tiff: &[u8]) -> Option<u8> {
    const TAG: u16 = 0x0112;
    const SHORT: u16 = 3;
    let little = match tiff.get(..4)? {
        b"II*\0" => true,
        b"MM\0*" => false,
        _ => return None,
    };
    let short = |bytes: [u8; 2]| {
        if little {
            u16::from_le_bytes(bytes)
        } else {
            u16::from_be_bytes(bytes)
        }
    };
    let offset: [u8; 4] = tiff.get(4..8)?.try_into().ok()?;
    let offset = if little {
        u32::from_le_bytes(offset)
    } else {
        u32::from_be_bytes(offset)
    };
    let mut directory = Reader(tiff.get(usize::try_from(offset).ok()?..)?);
    for _ in 0..short(directory.array()?) {
        let mut entry = Reader(directory.take(12)?);
        let (tag, kind) = (short(entry.array()?), short(entry.array()?));
        entry.take(4)?;
        if tag == TAG && kind == SHORT {
            let value = u8::try_from(short(entry.array()?)).ok()?;
            return (2..=8).contains(&value).then_some(value);
        }
    }
    None
}

/// An EXIF block that holds the orientation and nothing else.
fn exif_with(orientation: u8) -> [u8; 26] {
    let mut tiff = *b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\0\0\0\0\0\0\0\0";
    tiff[18] = orientation;
    tiff
}

/// JPEG, and some WebP files, put this before the block.
const EXIF_PREFIX: &[u8] = b"Exif\0\0";

// JPEG.

fn jpeg(file: &[u8]) -> Option<Vec<u8>> {
    const ICC: &[u8] = b"ICC_PROFILE\0";
    let mut reader = Reader(file);
    reader.take(2)?;
    let mut turned = None;
    let mut head = Vec::new();
    let mut body = Vec::with_capacity(file.len());
    let (mut has_frame, mut has_scan) = (false, false);
    loop {
        if reader.byte()? != 0xFF {
            return None;
        }
        let mut marker = reader.byte()?;
        while marker == 0xFF {
            marker = reader.byte()?;
        }
        if marker == 0xD9 {
            // Phones hide a video or a second picture after the end.
            break;
        }
        let length = usize::from(u16::from_be_bytes(reader.array()?));
        let content = reader.take(length.checked_sub(2)?)?;
        match marker {
            0xE0 if content.starts_with(b"JFIF\0") => {
                // Version, unit and density. The rest is a thumbnail, which can
                // show the picture before a crop.
                let fixed = content.get(..12)?;
                jpeg_segment(&mut head, 0xE0, &[fixed, &[0, 0]])?;
            }
            0xE1 => {
                if let Some(tiff) = content.strip_prefix(EXIF_PREFIX) {
                    turned = turned.or(orientation(tiff));
                }
            }
            0xE2 if content.starts_with(ICC) => jpeg_segment(&mut body, marker, &[content])?,
            // It tells how the colours are coded.
            0xEE if content.starts_with(b"Adobe") => {
                jpeg_segment(&mut body, marker, &[content.get(..12)?])?;
            }
            0xE0..=0xEF | 0xFE => {}
            // Frames, tables, and the number of lines.
            0xC0..=0xCF | 0xDB..=0xDD if marker != 0xC8 => {
                has_frame |= !matches!(marker, 0xC4 | 0xCC | 0xDB..=0xDD);
                jpeg_segment(&mut body, marker, &[content])?;
            }
            0xDA => {
                has_scan = true;
                jpeg_segment(&mut body, marker, &[content])?;
                let end = scan_end(reader.0)?;
                body.extend_from_slice(reader.take(end)?);
            }
            _ => return None,
        }
    }
    if !has_frame || !has_scan {
        return None;
    }
    let mut out = Vec::with_capacity(head.len() + body.len() + 64);
    out.extend_from_slice(b"\xFF\xD8");
    out.append(&mut head);
    if let Some(turned) = turned {
        jpeg_segment(&mut out, 0xE1, &[EXIF_PREFIX, &exif_with(turned)])?;
    }
    out.append(&mut body);
    out.extend_from_slice(b"\xFF\xD9");
    Some(out)
}

fn jpeg_segment(out: &mut Vec<u8>, marker: u8, parts: &[&[u8]]) -> Option<()> {
    let length = parts.iter().map(|part| part.len()).sum::<usize>() + 2;
    out.extend_from_slice(&[0xFF, marker]);
    out.extend_from_slice(&u16::try_from(length).ok()?.to_be_bytes());
    for part in parts {
        out.extend_from_slice(part);
    }
    Some(())
}

/// Length of the coded pixels, up to the next real marker.
fn scan_end(data: &[u8]) -> Option<usize> {
    let mut at = 0;
    loop {
        at += data.get(at..)?.iter().position(|byte| *byte == 0xFF)?;
        match data.get(at + 1)? {
            // An escaped byte, or a restart mark.
            0x00 | 0xD0..=0xD7 => at += 2,
            0xFF => at += 1,
            _ => return Some(at),
        }
    }
}

// PNG.

const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1A\n";

fn png(file: &[u8]) -> Option<Vec<u8>> {
    let mut reader = Reader(file.strip_prefix(PNG_SIGNATURE)?);
    let (kind, header) = png_chunk(&mut reader)?;
    if &kind != b"IHDR" || header.len() != 13 {
        return None;
    }
    let mut turned = None;
    let mut body = Vec::with_capacity(file.len());
    let mut has_pixels = false;
    loop {
        // What follows IEND is not a part of the picture.
        let (kind, content) = png_chunk(&mut reader)?;
        match &kind {
            b"eXIf" => turned = turned.or(orientation(content)),
            b"PLTE" | b"IDAT" | b"IEND" | b"tRNS" | b"gAMA" | b"cHRM" | b"sRGB" | b"iCCP"
            | b"sBIT" | b"cICP" | b"mDCV" | b"cLLI" | b"bKGD" | b"pHYs" | b"acTL" | b"fcTL"
            | b"fdAT" => {
                has_pixels |= &kind == b"IDAT";
                write_png_chunk(&mut body, &kind, content)?;
            }
            // Unknown and necessary to read the picture.
            [first, ..] if first.is_ascii_uppercase() => return None,
            _ => {}
        }
        if &kind == b"IEND" {
            break;
        }
    }
    if !has_pixels {
        return None;
    }
    let mut out = Vec::with_capacity(body.len() + 80);
    out.extend_from_slice(PNG_SIGNATURE);
    write_png_chunk(&mut out, b"IHDR", header)?;
    if let Some(turned) = turned {
        write_png_chunk(&mut out, b"eXIf", &exif_with(turned))?;
    }
    out.append(&mut body);
    Some(out)
}

fn png_chunk<'a>(reader: &mut Reader<'a>) -> Option<([u8; 4], &'a [u8])> {
    let length = u32::from_be_bytes(reader.array()?);
    let kind = reader.array()?;
    let content = reader.take(usize::try_from(length).ok()?)?;
    reader.take(4)?;
    Some((kind, content))
}

fn write_png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], content: &[u8]) -> Option<()> {
    out.extend_from_slice(&u32::try_from(content.len()).ok()?.to_be_bytes());
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(content);
    let sum = crc32(out.get(start..)?);
    out.extend_from_slice(&sum.to_be_bytes());
    Some(())
}

fn crc32(data: &[u8]) -> u32 {
    const TABLE: [u32; 256] = {
        let mut table = [0; 256];
        let mut index = 0;
        while index < 256 {
            let mut value = index as u32;
            let mut bit = 0;
            while bit < 8 {
                value = (value >> 1) ^ (0xEDB8_8320 * (value & 1));
                bit += 1;
            }
            table[index] = value;
            index += 1;
        }
        table
    };
    !data.iter().fold(u32::MAX, |sum, byte| {
        (sum >> 8) ^ TABLE[usize::from(sum.to_le_bytes()[0] ^ byte)]
    })
}

// WebP.

fn webp(file: &[u8]) -> Option<Vec<u8>> {
    const HAS_EXIF: u8 = 0x08;
    const HAS_XMP: u8 = 0x04;
    let mut reader = Reader(file);
    reader.take(4)?;
    let size = usize::try_from(u32::from_le_bytes(reader.array()?)).ok()?;
    let mut reader = Reader(reader.take(size)?);
    reader.take(4)?;

    let mut out = Vec::with_capacity(file.len() + 40);
    out.extend_from_slice(b"RIFF\0\0\0\0WEBP");
    // Place of the flags of the extended header.
    let mut flags_at = None;
    let mut turned = None;
    let mut has_pixels = false;
    while !reader.0.is_empty() {
        let (kind, content) = webp_chunk(&mut reader)?;
        match &kind {
            b"VP8X" if flags_at.is_none() && out.len() == 12 && content.len() == 10 => {
                flags_at = Some(out.len() + 8);
                write_webp_chunk(&mut out, &kind, content)?;
            }
            b"VP8 " | b"VP8L" | b"ALPH" | b"ANIM" | b"ICCP" => {
                has_pixels |= kind.starts_with(b"VP8");
                write_webp_chunk(&mut out, &kind, content)?;
            }
            b"ANMF" => {
                has_pixels = true;
                write_webp_chunk(&mut out, &kind, &webp_frame(content)?)?;
            }
            b"EXIF" => {
                let tiff = content.strip_prefix(EXIF_PREFIX).unwrap_or(content);
                turned = turned.or(orientation(tiff));
            }
            b"VP8X" => return None,
            _ => {}
        }
    }
    if !has_pixels {
        return None;
    }
    if let Some(at) = flags_at {
        let flags = out.get_mut(at)?;
        *flags &= !(HAS_EXIF | HAS_XMP);
        if let Some(turned) = turned {
            *flags |= HAS_EXIF;
            write_webp_chunk(&mut out, b"EXIF", &exif_with(turned))?;
        }
    }
    let size = u32::try_from(out.len() - 8).ok()?;
    out.get_mut(4..8)?.copy_from_slice(&size.to_le_bytes());
    Some(out)
}

/// A frame has its own chunks after a header of 16 bytes.
fn webp_frame(content: &[u8]) -> Option<Vec<u8>> {
    let mut reader = Reader(content);
    let mut out = Vec::with_capacity(content.len());
    out.extend_from_slice(reader.take(16)?);
    while !reader.0.is_empty() {
        let (kind, content) = webp_chunk(&mut reader)?;
        if matches!(&kind, b"ALPH" | b"VP8 " | b"VP8L") {
            write_webp_chunk(&mut out, &kind, content)?;
        }
    }
    Some(out)
}

fn webp_chunk<'a>(reader: &mut Reader<'a>) -> Option<([u8; 4], &'a [u8])> {
    let kind = reader.array()?;
    let length = usize::try_from(u32::from_le_bytes(reader.array()?)).ok()?;
    let content = reader.take(length)?;
    // Some programs forget the padding of the last chunk.
    if length % 2 == 1 && !reader.0.is_empty() {
        reader.take(1)?;
    }
    Some((kind, content))
}

fn write_webp_chunk(out: &mut Vec<u8>, kind: &[u8; 4], content: &[u8]) -> Option<()> {
    out.extend_from_slice(kind);
    out.extend_from_slice(&u32::try_from(content.len()).ok()?.to_le_bytes());
    out.extend_from_slice(content);
    if content.len() % 2 == 1 {
        out.push(0);
    }
    Some(())
}

// GIF.

fn gif(file: &[u8]) -> Option<Vec<u8>> {
    let mut reader = Reader(file);
    let mut out = Vec::with_capacity(file.len());
    let header = reader.take(13)?;
    out.extend_from_slice(header);
    out.extend_from_slice(reader.take(gif_colours(*header.get(10)?))?);
    let mut has_pixels = false;
    loop {
        match reader.byte() {
            Some(0x21) => {
                let label = reader.byte()?;
                let blocks = gif_blocks(&mut reader)?;
                // Time and transparency, number of loops, colour profile.
                let keep = match label {
                    0xF9 => true,
                    0xFF => [b"\x0BNETSCAPE2.0", b"\x0BANIMEXTS1.0", b"\x0BICCRGBG1012"]
                        .iter()
                        .any(|name| blocks.starts_with(*name)),
                    _ => false,
                };
                if keep {
                    out.extend_from_slice(&[0x21, label]);
                    out.extend_from_slice(blocks);
                }
            }
            Some(0x2C) => {
                has_pixels = true;
                let place = reader.take(9)?;
                out.push(0x2C);
                out.extend_from_slice(place);
                out.extend_from_slice(reader.take(gif_colours(*place.get(8)?))?);
                out.push(reader.byte()?);
                out.extend_from_slice(gif_blocks(&mut reader)?);
            }
            // Many files forget the end mark, and browsers accept them.
            Some(0x3B) | None if has_pixels => break,
            _ => return None,
        }
    }
    out.push(0x3B);
    Some(out)
}

/// Size of the colour table that these flags announce.
fn gif_colours(flags: u8) -> usize {
    if flags & 0x80 == 0 {
        0
    } else {
        3 << ((flags & 7) + 1)
    }
}

/// A list of blocks, with its end mark.
fn gif_blocks<'a>(reader: &mut Reader<'a>) -> Option<&'a [u8]> {
    let start = reader.0;
    loop {
        let length = usize::from(reader.byte()?);
        if length == 0 {
            return start.get(..start.len() - reader.0.len());
        }
        reader.take(length)?;
    }
}

#[cfg(test)]
mod tests;
