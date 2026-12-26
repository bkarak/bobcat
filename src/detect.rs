//! Working out what a file is from its first bytes.

use image::ImageFormat;
use infer::MatcherType;

/// What an input turned out to be.
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// No bytes at all.
    Empty,
    /// An image we can decode.
    Image(ImageFormat),
    /// Text, in an encoding we can read.
    Text,
    /// Anything else, with a description for people.
    Binary(String),
}

/// Classify an input from its head (the first 64 KiB is plenty).
pub fn classify(head: &[u8]) -> Kind {
    if head.is_empty() {
        return Kind::Empty;
    }
    if let Some(format) = image_format(head) {
        return Kind::Image(format);
    }
    if has_utf16_bom(head) {
        return Kind::Text;
    }
    if let Some(t) = infer::get(head)
        && t.matcher_type() != MatcherType::Text
    {
        return Kind::Binary(describe(t.mime_type(), t.matcher_type()));
    }
    if looks_binary(head) {
        return Kind::Binary("binary data".into());
    }
    Kind::Text
}

/// The image formats bobcat is built to decode, recognised by signature.
fn image_format(head: &[u8]) -> Option<ImageFormat> {
    let format = image::guess_format(head).ok()?;
    let supported = matches!(
        format,
        ImageFormat::Png
            | ImageFormat::Jpeg
            | ImageFormat::Gif
            | ImageFormat::WebP
            | ImageFormat::Bmp
            | ImageFormat::Ico
            | ImageFormat::Tiff
            | ImageFormat::Qoi
    );
    // The text flavours of PNM ("P1".."P3") are legitimately text; only the
    // binary ones are taken as images, and only with a plausible header.
    let binary_pnm = format == ImageFormat::Pnm
        && head.len() > 3
        && matches!(head[1], b'4'..=b'7')
        && head[2].is_ascii_whitespace();
    (supported || binary_pnm).then_some(format)
}

pub fn image_label(format: ImageFormat) -> &'static str {
    match format {
        ImageFormat::Png => "PNG image",
        ImageFormat::Jpeg => "JPEG image",
        ImageFormat::Gif => "GIF image",
        ImageFormat::WebP => "WebP image",
        ImageFormat::Bmp => "BMP image",
        ImageFormat::Ico => "Windows icon",
        ImageFormat::Tiff => "TIFF image",
        ImageFormat::Qoi => "QOI image",
        ImageFormat::Pnm => "PNM image",
        _ => "image",
    }
}

pub fn has_utf16_bom(head: &[u8]) -> bool {
    // FF FE 00 00 is the UTF-32 mark, which we do not read as text.
    (head.starts_with(&[0xFF, 0xFE]) && !head.starts_with(&[0xFF, 0xFE, 0, 0]))
        || head.starts_with(&[0xFE, 0xFF])
}

/// Text almost never holds a NUL, and holds few other control bytes.
fn looks_binary(head: &[u8]) -> bool {
    if head.contains(&0) {
        return true;
    }
    let odd = head
        .iter()
        .filter(|&&b| b < 0x20 && !matches!(b, b'\n' | b'\r' | b'\t' | 0x0c | 0x1b | 0x08))
        .count();
    odd * 10 > head.len()
}

fn describe(mime: &str, family: MatcherType) -> String {
    let known = match mime {
        "application/pdf" => "PDF document",
        "application/zip" => "Zip archive",
        "application/gzip" => "gzip archive",
        "application/x-tar" => "tar archive",
        "application/x-bzip2" => "bzip2 archive",
        "application/x-xz" => "xz archive",
        "application/zstd" => "Zstandard archive",
        "application/x-7z-compressed" => "7-Zip archive",
        "application/vnd.rar" => "RAR archive",
        "application/x-executable" => "ELF executable",
        "application/x-mach-binary" => "Mach-O executable",
        "application/vnd.microsoft.portable-executable" => "Windows executable",
        "application/wasm" => "WebAssembly module",
        "application/java" => "Java class file",
        "application/vnd.sqlite3" => "SQLite database",
        "application/msword" => "Word document",
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document" => {
            "Word document"
        }
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet" => "Excel workbook",
        "application/vnd.openxmlformats-officedocument.presentationml.presentation" => {
            "PowerPoint presentation"
        }
        "application/epub+zip" => "EPUB book",
        "image/heif" => "HEIF image",
        "image/avif" => "AVIF image",
        "image/jxl" => "JPEG XL image",
        "image/vnd.adobe.photoshop" => "Photoshop image",
        _ => "",
    };
    if !known.is_empty() {
        return known.to_string();
    }
    let family = match family {
        MatcherType::App => "executable",
        MatcherType::Archive => "archive",
        MatcherType::Audio => "audio",
        MatcherType::Book => "book",
        MatcherType::Doc => "document",
        MatcherType::Font => "font",
        MatcherType::Image => "image",
        MatcherType::Video => "video",
        _ => "binary data",
    };
    format!("{family} ({mime})")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_is_its_own_kind() {
        assert_eq!(classify(b""), Kind::Empty);
    }

    #[test]
    fn source_code_is_text() {
        assert_eq!(classify(b"fn main() {}\n"), Kind::Text);
        assert_eq!(classify("καλημέρα\n".as_bytes()), Kind::Text);
        assert_eq!(classify(b"#!/bin/sh\necho hi\n"), Kind::Text);
        assert_eq!(classify(b"<?xml version=\"1.0\"?><a/>"), Kind::Text);
    }

    #[test]
    fn utf16_with_a_mark_is_text() {
        assert_eq!(classify(&[0xFF, 0xFE, b'h', 0, b'i', 0]), Kind::Text);
    }

    #[test]
    fn png_signature_is_an_image() {
        let head = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";
        assert_eq!(classify(head), Kind::Image(ImageFormat::Png));
    }

    #[test]
    fn nul_bytes_mean_binary() {
        assert_eq!(classify(b"ab\0cd"), Kind::Binary("binary data".into()));
    }

    #[test]
    fn known_binaries_are_named() {
        assert_eq!(classify(b"%PDF-1.7\n"), Kind::Binary("PDF document".into()));
        assert_eq!(
            classify(&[0x1f, 0x8b, 0x08, 0, 0, 0, 0, 0]),
            Kind::Binary("gzip archive".into())
        );
    }

    #[test]
    fn ascii_pnm_stays_text() {
        assert_eq!(
            classify(b"P3\n2 2\n255\n0 0 0 1 1 1 2 2 2 3 3 3\n"),
            Kind::Text
        );
    }
}
