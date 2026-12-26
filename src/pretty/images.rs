//! Images, four ways: kitty graphics, iTerm2 inline images, coloured
//! half-blocks, and ASCII art.

use std::io::{self, Cursor, Write};

use image::imageops::FilterType;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader};

use super::{RESET, colour_params};
use crate::term::Depth;

/// Darkest to brightest, for a dark terminal background.
const RAMP: &[u8] = b" .:-=+*#%@";

/// Cell size assumed when the terminal does not report one.
const DEFAULT_CELL: (u32, u32) = (10, 20);

/// Decode an image, upright: cameras store the rotation as metadata.
pub fn decode(bytes: &[u8], format: ImageFormat) -> Result<DynamicImage, String> {
    let short = |e: image::ImageError| {
        let text = e.to_string();
        text.lines().next().unwrap_or("unreadable").to_string()
    };
    let mut decoder = ImageReader::with_format(Cursor::new(bytes), format)
        .into_decoder()
        .map_err(short)?;
    let orientation = decoder.orientation().ok();
    let mut img = DynamicImage::from_decoder(decoder).map_err(short)?;
    if let Some(orientation) = orientation {
        img.apply_orientation(orientation);
    }
    if img.width() == 0 || img.height() == 0 {
        return Err("no pixels".into());
    }
    Ok(img)
}

/// Scale `(w, h)` down, never up, to fit inside `(max_w, max_h)` while keeping
/// its proportions.
fn fit(w: u32, h: u32, max_w: u32, max_h: Option<u32>) -> (u32, u32) {
    let mut scale = (max_w.max(1) as f64 / w as f64).min(1.0);
    if let Some(max_h) = max_h {
        scale = scale.min(max_h.max(1) as f64 / h as f64);
    }
    (
        ((w as f64 * scale).round() as u32).max(1),
        ((h as f64 * scale).round() as u32).max(1),
    )
}

/// ASCII art. A character cell is about twice as tall as it is wide, so the
/// picture is sampled at half its height.
pub fn ascii(
    out: &mut dyn Write,
    img: &DynamicImage,
    cols: usize,
    rows: Option<usize>,
) -> io::Result<()> {
    let (w, h2) = fit(
        img.width(),
        img.height(),
        cols as u32,
        rows.map(|r| r as u32 * 2),
    );
    let h = h2.div_ceil(2);
    let small = img
        .resize_exact(w, h, FilterType::Triangle)
        .to_luma_alpha8();
    let mut line = String::with_capacity(w as usize);
    for y in 0..h {
        line.clear();
        for x in 0..w {
            let [luma, alpha] = small.get_pixel(x, y).0;
            let level = luma as usize * alpha as usize / 255;
            line.push(RAMP[level * (RAMP.len() - 1) / 255] as char);
        }
        writeln!(out, "{}", line.trim_end())?;
    }
    Ok(())
}

/// Two pixels per character cell: the upper half block `▀` takes the top
/// pixel as its foreground and the bottom pixel as its background.
pub fn blocks(
    out: &mut dyn Write,
    img: &DynamicImage,
    cols: usize,
    rows: Option<usize>,
    depth: Depth,
) -> io::Result<()> {
    let (w, h) = fit(
        img.width(),
        img.height(),
        cols as u32,
        rows.map(|r| r as u32 * 2),
    );
    let small = img.resize_exact(w, h, FilterType::Triangle).to_rgba8();
    let pixel = |x: u32, y: u32| -> Option<[u8; 3]> {
        if y >= h {
            return None;
        }
        let [r, g, b, a] = small.get_pixel(x, y).0;
        (a >= 128).then_some([r, g, b])
    };

    let mut line = String::new();
    for y in (0..h).step_by(2) {
        line.clear();
        let mut fg: Option<[u8; 3]> = None;
        let mut bg: Option<[u8; 3]> = None;
        let mut set_fg = |line: &mut String, c: [u8; 3]| {
            if fg != Some(c) {
                line.push_str(&format!("\x1b[{}m", colour_params(38, c, depth)));
                fg = Some(c);
            }
        };
        let mut set_bg = |line: &mut String, c: Option<[u8; 3]>| {
            if bg != c {
                match c {
                    Some(c) => line.push_str(&format!("\x1b[{}m", colour_params(48, c, depth))),
                    None => line.push_str("\x1b[49m"),
                }
                bg = c;
            }
        };
        for x in 0..w {
            // Transparent pixels show the terminal's own background.
            match (pixel(x, y), pixel(x, y + 1)) {
                (None, None) => {
                    set_bg(&mut line, None);
                    line.push(' ');
                }
                (Some(top), None) => {
                    set_bg(&mut line, None);
                    set_fg(&mut line, top);
                    line.push('▀');
                }
                (None, Some(bottom)) => {
                    set_bg(&mut line, None);
                    set_fg(&mut line, bottom);
                    line.push('▄');
                }
                (Some(top), Some(bottom)) => {
                    set_bg(&mut line, Some(bottom));
                    set_fg(&mut line, top);
                    line.push('▀');
                }
            }
        }
        line.push_str(RESET);
        writeln!(out, "{line}")?;
    }
    Ok(())
}

/// The size, in character cells, to ask the terminal for; `None` when the
/// picture already fits and should be shown pixel for pixel.
fn cells(
    img: &DynamicImage,
    cols: usize,
    rows: Option<usize>,
    cell: Option<(u32, u32)>,
) -> Option<(u32, u32)> {
    let (cw, ch) = cell.unwrap_or(DEFAULT_CELL);
    let max_w = cols as u32 * cw;
    let max_h = rows.map(|r| r as u32 * ch);
    let (w, h) = fit(img.width(), img.height(), max_w, max_h);
    if (w, h) == (img.width(), img.height()) {
        return None;
    }
    Some((w.div_ceil(cw).max(1), h.div_ceil(ch).max(1)))
}

fn as_png(img: &DynamicImage) -> io::Result<Vec<u8>> {
    let mut png = Cursor::new(Vec::new());
    img.write_to(&mut png, ImageFormat::Png)
        .map_err(io::Error::other)?;
    Ok(png.into_inner())
}

/// Kitty graphics protocol: PNG data, base64, in chunks of at most 4096 bytes.
pub fn kitty(
    out: &mut dyn Write,
    img: &DynamicImage,
    raw: &[u8],
    format: ImageFormat,
    cols: usize,
    rows: Option<usize>,
    cell: Option<(u32, u32)>,
) -> io::Result<()> {
    // The original bytes can go as they are only if they are a PNG that needed
    // no rotation; everything else is re-encoded from the decoded picture.
    let reencoded;
    let png: &[u8] = if format == ImageFormat::Png {
        raw
    } else {
        reencoded = as_png(img)?;
        &reencoded
    };
    let mut control = String::from("a=T,f=100,q=2");
    if let Some((c, r)) = cells(img, cols, rows, cell) {
        control.push_str(&format!(",c={c},r={r}"));
    }
    let encoded = base64(png);
    let mut chunks = encoded.as_bytes().chunks(4096).peekable();
    let mut first = true;
    while let Some(chunk) = chunks.next() {
        let more = if chunks.peek().is_some() { 1 } else { 0 };
        if first {
            write!(out, "\x1b_G{control},m={more};")?;
            first = false;
        } else {
            write!(out, "\x1b_Gm={more};")?;
        }
        out.write_all(chunk)?;
        out.write_all(b"\x1b\\")?;
    }
    writeln!(out)
}

/// iTerm2 inline image protocol.
#[allow(clippy::too_many_arguments)]
pub fn iterm(
    out: &mut dyn Write,
    img: &DynamicImage,
    raw: &[u8],
    format: ImageFormat,
    name: &str,
    cols: usize,
    rows: Option<usize>,
    cell: Option<(u32, u32)>,
) -> io::Result<()> {
    // iTerm2 decodes these itself (and animates GIFs); the rest go as PNG.
    let native = matches!(
        format,
        ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::Gif
    );
    let reencoded;
    let data: &[u8] = if native {
        raw
    } else {
        reencoded = as_png(img)?;
        &reencoded
    };
    let size = match cells(img, cols, rows, cell) {
        Some((c, r)) => format!("width={c};height={r}"),
        None => "width=auto;height=auto".to_string(),
    };
    write!(
        out,
        "\x1b]1337;File=name={};size={};{size};preserveAspectRatio=1;inline=1:",
        base64(name.as_bytes()),
        data.len(),
    )?;
    out.write_all(base64(data).as_bytes())?;
    out.write_all(b"\x07")?;
    writeln!(out)
}

/// Standard base64 with padding.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (chunk[0] as u32) << 16
            | (*chunk.get(1).unwrap_or(&0) as u32) << 8
            | *chunk.get(2).unwrap_or(&0) as u32;
        out.push(ALPHABET[(n >> 18) as usize & 63] as char);
        out.push(ALPHABET[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            ALPHABET[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHABET[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, RgbaImage};

    fn two_by_two() -> DynamicImage {
        let mut img = RgbaImage::new(2, 2);
        img.put_pixel(0, 0, Rgba([255, 0, 0, 255]));
        img.put_pixel(1, 0, Rgba([0, 255, 0, 255]));
        img.put_pixel(0, 1, Rgba([0, 0, 255, 255]));
        img.put_pixel(1, 1, Rgba([0, 0, 0, 0]));
        DynamicImage::ImageRgba8(img)
    }

    #[test]
    fn base64_matches_the_rfc_vectors() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn fit_only_shrinks() {
        assert_eq!(fit(10, 10, 80, None), (10, 10));
        assert_eq!(fit(1600, 800, 80, None), (80, 40));
        assert_eq!(fit(800, 1600, 80, Some(40)), (20, 40));
        assert_eq!(fit(4000, 1, 80, None), (80, 1));
    }

    #[test]
    fn blocks_pair_pixels_into_cells() {
        let mut out = Vec::new();
        blocks(&mut out, &two_by_two(), 80, None, Depth::True).unwrap();
        let text = String::from_utf8(out).unwrap();
        // Cell 1: red over blue. Cell 2: green over nothing.
        assert_eq!(
            text,
            "\x1b[48;2;0;0;255m\x1b[38;2;255;0;0m▀\x1b[49m\x1b[38;2;0;255;0m▀\x1b[0m\n"
        );
    }

    #[test]
    fn ascii_maps_brightness_to_density() {
        let mut img = RgbaImage::new(4, 2);
        for y in 0..2 {
            img.put_pixel(0, y, Rgba([0, 0, 0, 255]));
            img.put_pixel(1, y, Rgba([255, 255, 255, 255]));
            img.put_pixel(2, y, Rgba([255, 255, 255, 0]));
            img.put_pixel(3, y, Rgba([128, 128, 128, 255]));
        }
        let mut out = Vec::new();
        ascii(&mut out, &DynamicImage::ImageRgba8(img), 80, None).unwrap();
        assert_eq!(String::from_utf8(out).unwrap(), " @ =\n");
    }

    #[test]
    fn kitty_sends_one_escape_per_chunk() {
        let img = two_by_two();
        let png = as_png(&img).unwrap();
        let mut out = Vec::new();
        kitty(&mut out, &img, &png, ImageFormat::Png, 80, Some(24), None).unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(text.starts_with("\x1b_Ga=T,f=100,q=2,m=0;iVBOR"));
        assert!(text.ends_with("\x1b\\\n"));
    }

    #[test]
    fn large_pictures_are_bounded_in_cells() {
        let img = DynamicImage::new_rgb8(4000, 2000);
        assert_eq!(cells(&img, 80, Some(20), Some((10, 20))), Some((80, 20)));
        assert_eq!(cells(&two_by_two(), 80, Some(20), Some((10, 20))), None);
    }
}
