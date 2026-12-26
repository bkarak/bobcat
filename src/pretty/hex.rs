//! Hex dumps for binary files, in the layout of `hexdump -C`.

use std::io::{self, Read, Write};

use super::{DIM, RESET};
use crate::input::Fail;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Class {
    Nul,
    Printable,
    Space,
    Control,
    High,
}

impl Class {
    fn of(b: u8) -> Class {
        match b {
            0 => Class::Nul,
            b' ' | b'\t' | b'\n' | b'\r' => Class::Space,
            0x21..=0x7e => Class::Printable,
            0x80..=0xff => Class::High,
            _ => Class::Control,
        }
    }

    fn sgr(self) -> &'static str {
        match self {
            Class::Nul => "\x1b[2m",
            Class::Printable => "\x1b[36m",
            Class::Space => "\x1b[32m",
            Class::Control => "\x1b[35m",
            Class::High => "\x1b[33m",
        }
    }
}

/// Dump `head`, then whatever `rest` still holds. Runs of identical lines are
/// folded into a single `*`, as hexdump does.
pub fn dump(
    out: &mut dyn Write,
    head: &[u8],
    rest: Option<&mut dyn Read>,
    color: bool,
) -> Result<(), Fail> {
    let mut state = State {
        offset: 0,
        previous: None,
        folding: false,
        color,
    };
    state.lines(out, head)?;
    if let Some(rest) = rest {
        // Whole 16-byte lines only, so offsets stay aligned across reads.
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let n = read_full(rest, &mut buf).map_err(Fail::In)?;
            if n == 0 {
                break;
            }
            state.lines(out, &buf[..n])?;
            if n < buf.len() {
                break;
            }
        }
    }
    if state.folding {
        // A dump that ends inside a fold would not say where it ends.
        let (dim, reset) = if color { (DIM, RESET) } else { ("", "") };
        writeln!(out, "{dim}{:08x}{reset}", state.offset)?;
    }
    Ok(())
}

fn read_full(reader: &mut dyn Read, buf: &mut [u8]) -> io::Result<usize> {
    let mut filled = 0;
    while filled < buf.len() {
        match reader.read(&mut buf[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(filled)
}

struct State {
    offset: u64,
    previous: Option<[u8; 16]>,
    folding: bool,
    color: bool,
}

impl State {
    fn lines(&mut self, out: &mut dyn Write, bytes: &[u8]) -> io::Result<()> {
        for line in bytes.chunks(16) {
            if line.len() == 16 && self.previous.as_ref().is_some_and(|p| p == line) {
                if !self.folding {
                    self.folding = true;
                    writeln!(out, "*")?;
                }
            } else {
                self.folding = false;
                self.line(out, line)?;
                self.previous = <[u8; 16]>::try_from(line).ok();
            }
            self.offset += line.len() as u64;
        }
        Ok(())
    }

    fn line(&self, out: &mut dyn Write, bytes: &[u8]) -> io::Result<()> {
        let (dim, reset) = if self.color { (DIM, RESET) } else { ("", "") };
        let mut text = String::with_capacity(256);
        text.push_str(&format!("{dim}{:08x}{reset}  ", self.offset));

        let mut current: Option<Class> = None;
        let mut paint = |text: &mut String, class: Option<Class>| {
            if self.color && class != current {
                if current.is_some() {
                    text.push_str(RESET);
                }
                if let Some(c) = class {
                    text.push_str(c.sgr());
                }
                current = class;
            }
        };

        for i in 0..16 {
            match bytes.get(i) {
                Some(&b) => {
                    paint(&mut text, Some(Class::of(b)));
                    text.push_str(&format!("{b:02x}"));
                }
                None => {
                    paint(&mut text, None);
                    text.push_str("  ");
                }
            }
            if i != 15 {
                text.push(' ');
                if i == 7 {
                    text.push(' ');
                }
            }
        }
        paint(&mut text, None);
        text.push_str(&format!("  {dim}│{reset}"));
        for &b in bytes {
            paint(&mut text, Some(Class::of(b)));
            text.push(if (0x20..=0x7e).contains(&b) {
                b as char
            } else {
                '.'
            });
        }
        paint(&mut text, None);
        // Close the box only on full lines; a ragged last line needs no padding.
        if bytes.len() == 16 {
            text.push_str(&format!("{dim}│{reset}"));
        }
        writeln!(out, "{text}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(bytes: &[u8]) -> String {
        let mut out = Vec::new();
        dump(&mut out, bytes, None, false).ok().unwrap();
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn lays_out_like_hexdump() {
        let text = plain(b"Hello, bobcat!\n\0\xff");
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(
            lines[0],
            "00000000  48 65 6c 6c 6f 2c 20 62  6f 62 63 61 74 21 0a 00  │Hello, bobcat!..│"
        );
        assert!(lines[1].starts_with("00000010  ff  "));
        assert!(lines[1].ends_with("│."));
        // The text column starts in the same place on a short last line.
        assert_eq!(lines[0].find('│'), lines[1].find('│'));
    }

    #[test]
    fn folds_repeated_lines() {
        let mut bytes = vec![0u8; 64];
        bytes.push(1);
        let text = plain(&bytes);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 3);
        assert!(lines[0].starts_with("00000000  00 00"));
        assert_eq!(lines[1], "*");
        assert!(lines[2].starts_with("00000040  01"));
    }

    #[test]
    fn a_dump_ending_in_a_fold_states_its_end() {
        let text = plain(&[0u8; 48]);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[1..], ["*", "00000030"]);
    }

    #[test]
    fn continues_into_the_rest_of_the_input() {
        let head = [b'a'; 16];
        let mut rest: &[u8] = &[b'b'; 20];
        let mut out = Vec::new();
        dump(&mut out, &head, Some(&mut rest), false).ok().unwrap();
        let text = String::from_utf8(out).unwrap();
        let offsets: Vec<&str> = text.lines().map(|l| &l[..8]).collect();
        assert_eq!(offsets, ["00000000", "00000010", "00000020"]);
    }
}
