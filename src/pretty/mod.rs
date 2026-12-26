//! `--pretty`: show each input according to what it contains.

mod hex;
mod images;
mod table;
pub mod text;

use std::io::{self, Read, Write};

use crate::cli::{Cli, ImageMode};
use crate::detect::{self, Kind};
use crate::input::{Fail, Input, read_head};
use crate::term::{Depth, Graphics, Term};
use text::Highlighter;

pub const RESET: &str = "\x1b[0m";
pub const BOLD: &str = "\x1b[1m";
pub const DIM: &str = "\x1b[2m";

/// How much of an input is read before deciding what it is.
const HEAD: usize = 64 * 1024;
/// How much of a binary file is dumped unless `--full` is given.
const HEX_PREVIEW: usize = 512;

pub struct Pretty<'a> {
    pub cli: &'a Cli,
    pub term: &'a Term,
    /// Escape sequences for colour may be written.
    pub color: bool,
    /// Headers, gutters and colours are wanted. When false (output is piped),
    /// the only thing done is turning images into ASCII art, if that was asked for.
    pub decorate: bool,
    theme: text::ThemeName,
    highlighter: Option<Highlighter>,
    shown: usize,
}

impl<'a> Pretty<'a> {
    pub fn new(
        cli: &'a Cli,
        term: &'a Term,
        color: bool,
        decorate: bool,
        theme: text::ThemeName,
    ) -> Pretty<'a> {
        Pretty {
            cli,
            term,
            color,
            decorate,
            theme,
            highlighter: None,
            shown: 0,
        }
    }

    pub fn show(&mut self, mut input: Input, out: &mut dyn Write) -> Result<(), Fail> {
        let mut head = read_head(&mut *input.reader, HEAD).map_err(Fail::In)?;
        let kind = detect::classify(&head);

        if !self.decorate {
            return self.ascii_or_plain(input, head, kind, out);
        }

        if self.shown > 0 {
            writeln!(out)?;
        }
        self.shown += 1;

        match kind {
            Kind::Empty => {
                // Say so: a silent nothing looks the same as a failure.
                self.header(out, &input.name, &["empty".into(), human_size(0)])?;
            }
            Kind::Image(format) => {
                input.reader.read_to_end(&mut head).map_err(Fail::In)?;
                match images::decode(&head, format) {
                    Ok(img) => {
                        let meta = [
                            detect::image_label(format).to_string(),
                            format!("{}×{}", img.width(), img.height()),
                            human_size(head.len() as u64),
                        ];
                        self.header(out, &input.name, &meta)?;
                        self.image(out, &img, &head, format, &input.name)?;
                    }
                    Err(why) => {
                        let what = format!(
                            "{}, could not be decoded ({why})",
                            detect::image_label(format)
                        );
                        let total = Some(head.len() as u64);
                        self.binary(out, &mut input, &head, what, total)?;
                    }
                }
            }
            Kind::Binary(what) => {
                let total = input
                    .len
                    .or((head.len() < HEAD).then_some(head.len() as u64));
                self.binary(out, &mut input, &head, what, total)?;
            }
            Kind::Text => {
                input.reader.read_to_end(&mut head).map_err(Fail::In)?;
                if self.highlighter.is_none() {
                    self.highlighter = Some(Highlighter::new(self.theme));
                }
                let hl = self.highlighter.as_ref().expect("just set");
                text::render(self, hl, out, &input, &head)?;
            }
        }
        Ok(())
    }

    /// Piped output with `--ascii`: images become ASCII art, the rest passes through.
    fn ascii_or_plain(
        &mut self,
        mut input: Input,
        mut head: Vec<u8>,
        kind: Kind,
        out: &mut dyn Write,
    ) -> Result<(), Fail> {
        if let Kind::Image(format) = kind {
            input.reader.read_to_end(&mut head).map_err(Fail::In)?;
            if let Ok(img) = images::decode(&head, format) {
                images::ascii(out, &img, self.term.cols, None)?;
                return Ok(());
            }
            out.write_all(&head)?;
            return Ok(());
        }
        out.write_all(&head)?;
        io::copy(&mut input.reader, out).map_err(split_copy_error)?;
        Ok(())
    }

    fn image(
        &self,
        out: &mut dyn Write,
        img: &image::DynamicImage,
        raw: &[u8],
        format: image::ImageFormat,
        name: &str,
    ) -> Result<(), Fail> {
        // Leave room for the header and the next prompt, so the picture is
        // whole on screen when the command returns.
        let rows = self
            .term
            .rows
            .filter(|_| self.term.tty)
            .map(|r| r.saturating_sub(4).max(4));
        let cols = self.term.cols;
        match self.image_mode() {
            ImageMode::Ascii => images::ascii(out, img, cols, rows)?,
            ImageMode::Blocks => images::blocks(out, img, cols, rows, self.term.depth)?,
            ImageMode::Kitty => images::kitty(out, img, raw, format, cols, rows, self.term.cell)?,
            ImageMode::Iterm => {
                images::iterm(out, img, raw, format, name, cols, rows, self.term.cell)?
            }
            ImageMode::Auto => unreachable!("image_mode resolves auto"),
        }
        Ok(())
    }

    fn image_mode(&self) -> ImageMode {
        if self.cli.wants_ascii() || !self.color {
            return ImageMode::Ascii;
        }
        match self.cli.image.unwrap_or(ImageMode::Auto) {
            ImageMode::Auto => match self.term.graphics {
                Graphics::Kitty => ImageMode::Kitty,
                Graphics::Iterm => ImageMode::Iterm,
                Graphics::None => ImageMode::Blocks,
            },
            chosen => chosen,
        }
    }

    fn binary(
        &self,
        out: &mut dyn Write,
        input: &mut Input,
        head: &[u8],
        what: String,
        total: Option<u64>,
    ) -> Result<(), Fail> {
        let mut meta = vec![what];
        if let Some(total) = total {
            meta.push(human_size(total));
        }
        self.header(out, &input.name, &meta)?;
        self.rule(out, None, '─')?;

        if self.cli.full {
            hex::dump(out, head, Some(&mut *input.reader), self.color)?;
            self.rule(out, None, '─')?;
            return Ok(());
        }

        let preview = &head[..head.len().min(HEX_PREVIEW)];
        hex::dump(out, preview, None, self.color)?;
        self.rule(out, None, '─')?;
        if head.len() > HEX_PREVIEW {
            // State the denominator. If the size is not known yet (a pipe),
            // read to the end to find out rather than say "some of it".
            let total = match total {
                Some(t) => t,
                None => {
                    let rest = io::copy(&mut input.reader, &mut io::sink()).map_err(Fail::In)?;
                    head.len() as u64 + rest
                }
            };
            writeln!(
                out,
                "{} first {} of {} shown · --full dumps all of it{}",
                self.sgr(DIM),
                human_size(HEX_PREVIEW as u64),
                human_size(total),
                self.sgr(RESET),
            )?;
        }
        Ok(())
    }

    /// `code` when colour is on, nothing otherwise.
    pub fn sgr(&self, code: &'static str) -> &'static str {
        if self.color { code } else { "" }
    }

    /// The line above each file: its name, then what bobcat took it for.
    pub fn header(&self, out: &mut dyn Write, name: &str, meta: &[String]) -> io::Result<()> {
        if self.cli.no_header {
            return Ok(());
        }
        writeln!(
            out,
            " {}{}{}  {}{}{}",
            self.sgr(BOLD),
            name,
            self.sgr(RESET),
            self.sgr(DIM),
            meta.join(" · "),
            self.sgr(RESET),
        )
    }

    /// A horizontal rule the width of the terminal, with an optional joint
    /// where the line-number gutter ends. Rules frame the header, so they go
    /// when the header goes.
    pub fn rule(
        &self,
        out: &mut dyn Write,
        joint_at: Option<usize>,
        joint: char,
    ) -> io::Result<()> {
        if self.cli.no_header {
            return Ok(());
        }
        let width = self.term.cols.max(8);
        let mut line = String::with_capacity(width * 3);
        for i in 0..width {
            line.push(if Some(i) == joint_at { joint } else { '─' });
        }
        writeln!(out, "{}{}{}", self.sgr(DIM), line, self.sgr(RESET))
    }
}

/// `io::copy` reports reads and writes through the same error; we only use it
/// where the source has already been read successfully once, so treat what is
/// left as a write failure unless it says otherwise.
fn split_copy_error(e: io::Error) -> Fail {
    match e.kind() {
        io::ErrorKind::BrokenPipe | io::ErrorKind::WriteZero | io::ErrorKind::StorageFull => {
            Fail::Out(e)
        }
        _ => Fail::In(e),
    }
}

/// A size the way eza prints it: decimal units, one decimal place.
pub fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["kB", "MB", "GB", "TB", "PB"];
    if bytes < 1000 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64 / 1000.0;
    let mut unit = 0;
    while value >= 999.95 && unit < UNITS.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

/// "1 line", "2 lines".
pub fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// The escape-sequence parameters that select `rgb` as a colour:
/// `38;…` for foreground when `base` is 38, `48;…` for background.
pub fn colour_params(base: u8, rgb: [u8; 3], depth: Depth) -> String {
    match depth {
        Depth::True => format!("{base};2;{};{};{}", rgb[0], rgb[1], rgb[2]),
        Depth::Ansi256 => format!("{base};5;{}", nearest_256(rgb)),
    }
}

/// The closest entry of the 256-colour palette: either the 6×6×6 cube or the
/// grey ramp, whichever is nearer.
pub fn nearest_256([r, g, b]: [u8; 3]) -> u8 {
    const LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];
    let level = |v: u8| -> usize {
        if v < 48 {
            0
        } else if v < 115 {
            1
        } else {
            ((v - 35) / 40) as usize
        }
    };
    let (cr, cg, cb) = (level(r), level(g), level(b));
    let cube = [LEVELS[cr], LEVELS[cg], LEVELS[cb]];

    let average = (r as u32 + g as u32 + b as u32) / 3;
    let step = if average > 238 {
        23
    } else {
        average.saturating_sub(3) / 10
    };
    let grey_value = (8 + 10 * step) as u8;
    let grey = [grey_value; 3];

    let distance = |c: [u8; 3]| -> u32 {
        let d = |a: u8, b: u8| (a as i32 - b as i32).pow(2) as u32;
        d(c[0], r) + d(c[1], g) + d(c[2], b)
    };
    if distance(grey) < distance(cube) {
        232 + step as u8
    } else {
        (16 + 36 * cr + 6 * cg + cb) as u8
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_use_decimal_units() {
        assert_eq!(human_size(0), "0 B");
        assert_eq!(human_size(999), "999 B");
        assert_eq!(human_size(1000), "1.0 kB");
        assert_eq!(human_size(3_456), "3.5 kB");
        assert_eq!(human_size(999_960), "1.0 MB");
        assert_eq!(human_size(12_300_000), "12.3 MB");
    }

    #[test]
    fn palette_corners() {
        assert_eq!(nearest_256([0, 0, 0]), 16);
        assert_eq!(nearest_256([255, 255, 255]), 231);
        assert_eq!(nearest_256([255, 0, 0]), 196);
        assert_eq!(nearest_256([128, 128, 128]), 244);
    }
}
