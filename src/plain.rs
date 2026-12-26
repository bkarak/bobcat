//! Plain cat: copy bytes, optionally with cat's line-level flags.

use std::io::{Read, Write};

use crate::cli::Cli;
use crate::input::{Fail, Input};

/// cat's flags after the shorthands (-A, -e, -t) are expanded.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CatOpts {
    pub number: bool,
    pub number_nonblank: bool,
    pub squeeze: bool,
    pub show_ends: bool,
    pub show_tabs: bool,
    pub show_nonprinting: bool,
}

impl CatOpts {
    pub fn from_cli(cli: &Cli) -> CatOpts {
        CatOpts {
            number: cli.number || cli.number_nonblank,
            number_nonblank: cli.number_nonblank,
            squeeze: cli.squeeze_blank,
            show_ends: cli.show_ends || cli.show_all || cli.e,
            show_tabs: cli.show_tabs || cli.show_all || cli.t,
            show_nonprinting: cli.show_nonprinting || cli.show_all || cli.e || cli.t,
        }
    }

    /// No flag set: the bytes can be copied as they are.
    pub fn is_raw(&self) -> bool {
        *self == CatOpts::default()
    }

    /// A flag that rewrites the text is set. `-n` alone does not count:
    /// pretty output numbers lines anyway.
    pub fn rewrites(&self) -> bool {
        self.number_nonblank
            || self.squeeze
            || self.show_ends
            || self.show_tabs
            || self.show_nonprinting
    }
}

/// The two cat families disagree on a few details. bobcat follows the cat of
/// the platform it runs on, so it can stand in for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flavor {
    /// macOS and the BSDs: numbering and squeezing start over with each file;
    /// `-b -e` pads the `$` of a blank line out to the text column.
    Bsd,
    /// GNU coreutils: state carries across files; `-E` shows CRLF as `^M$`.
    Gnu,
}

impl Flavor {
    pub fn native() -> Flavor {
        if cfg!(any(target_os = "linux", target_os = "android", windows)) {
            Flavor::Gnu
        } else {
            Flavor::Bsd
        }
    }
}

/// The state machine behind -n -b -s -E -T -v.
pub struct Cooker {
    opts: CatOpts,
    flavor: Flavor,
    line: u64,
    at_line_start: bool,
    squeezing: bool,
    /// GNU only: a carriage return held back until we know whether a newline follows.
    pending_cr: bool,
}

impl Cooker {
    pub fn new(opts: CatOpts, flavor: Flavor) -> Cooker {
        Cooker {
            opts,
            flavor,
            line: 0,
            at_line_start: true,
            squeezing: false,
            pending_cr: false,
        }
    }

    /// Call before each file.
    pub fn start_file(&mut self) {
        if self.flavor == Flavor::Bsd {
            self.line = 0;
            self.at_line_start = true;
            self.squeezing = false;
        }
    }

    /// Call after the last file.
    pub fn finish(&mut self, out: &mut Vec<u8>) {
        if self.pending_cr {
            self.pending_cr = false;
            out.push(b'\r');
        }
    }

    pub fn feed(&mut self, chunk: &[u8], out: &mut Vec<u8>) {
        let o = self.opts;
        for &b in chunk {
            if self.at_line_start {
                if o.squeeze {
                    if b == b'\n' {
                        if self.squeezing {
                            continue;
                        }
                        self.squeezing = true;
                    } else {
                        self.squeezing = false;
                    }
                }
                if o.number {
                    if !(o.number_nonblank && b == b'\n') {
                        self.line += 1;
                        let _ = write!(out, "{:6}\t", self.line);
                    } else if o.show_ends && self.flavor == Flavor::Bsd {
                        out.extend_from_slice(b"      \t");
                    }
                }
            }
            if self.pending_cr {
                self.pending_cr = false;
                out.extend_from_slice(if b == b'\n' { b"^M" } else { b"\r" });
            }
            match b {
                b'\n' => {
                    if o.show_ends {
                        out.push(b'$');
                    }
                    out.push(b'\n');
                    self.at_line_start = true;
                    continue;
                }
                b'\t' => {
                    if o.show_tabs {
                        out.extend_from_slice(b"^I");
                    } else {
                        out.push(b'\t');
                    }
                }
                b'\r' if o.show_ends && !o.show_nonprinting && self.flavor == Flavor::Gnu => {
                    self.pending_cr = true;
                }
                _ if o.show_nonprinting => {
                    let mut c = b;
                    if c >= 0x80 {
                        out.extend_from_slice(b"M-");
                        c -= 0x80;
                    }
                    if c < 0x20 {
                        out.push(b'^');
                        out.push(c | 0x40);
                    } else if c == 0x7f {
                        out.extend_from_slice(b"^?");
                    } else {
                        out.push(c);
                    }
                }
                _ => out.push(b),
            }
            self.at_line_start = false;
        }
    }
}

/// Copy one input to `out`, through the cooker when there is one.
pub fn copy(
    input: &mut Input,
    out: &mut dyn Write,
    mut cooker: Option<&mut Cooker>,
) -> Result<(), Fail> {
    let mut buf = vec![0u8; 64 * 1024];
    let mut cooked = Vec::new();
    if let Some(c) = cooker.as_deref_mut() {
        c.start_file();
    }
    loop {
        let n = match input.reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(Fail::In(e)),
        };
        match cooker.as_deref_mut() {
            Some(c) => {
                cooked.clear();
                c.feed(&buf[..n], &mut cooked);
                out.write_all(&cooked)?;
            }
            None => out.write_all(&buf[..n])?,
        }
        if input.interactive {
            // Someone may be typing, or tailing a pipe: show each piece as it arrives.
            out.flush()?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cook(opts: CatOpts, flavor: Flavor, files: &[&[u8]]) -> String {
        let mut c = Cooker::new(opts, flavor);
        let mut out = Vec::new();
        for f in files {
            c.start_file();
            c.feed(f, &mut out);
        }
        c.finish(&mut out);
        String::from_utf8(out).unwrap()
    }

    fn opts(f: impl Fn(&mut CatOpts)) -> CatOpts {
        let mut o = CatOpts::default();
        f(&mut o);
        o
    }

    #[test]
    fn numbers_all_lines() {
        let o = opts(|o| o.number = true);
        assert_eq!(
            cook(o, Flavor::Bsd, &[b"a\n\nb\n"]),
            "     1\ta\n     2\t\n     3\tb\n"
        );
    }

    #[test]
    fn numbers_nonblank_lines_only() {
        let o = opts(|o| {
            o.number = true;
            o.number_nonblank = true;
        });
        assert_eq!(
            cook(o, Flavor::Gnu, &[b"a\n\nb\n"]),
            "     1\ta\n\n     2\tb\n"
        );
    }

    #[test]
    fn numbering_restarts_per_file_on_bsd_only() {
        let o = opts(|o| o.number = true);
        assert_eq!(
            cook(o, Flavor::Bsd, &[b"a\n", b"b\n"]),
            "     1\ta\n     1\tb\n"
        );
        assert_eq!(
            cook(o, Flavor::Gnu, &[b"a\n", b"b\n"]),
            "     1\ta\n     2\tb\n"
        );
    }

    #[test]
    fn gnu_does_not_number_mid_line_across_files() {
        let o = opts(|o| o.number = true);
        assert_eq!(cook(o, Flavor::Gnu, &[b"a", b"b\n"]), "     1\tab\n");
        assert_eq!(
            cook(o, Flavor::Bsd, &[b"a", b"b\n"]),
            "     1\ta     1\tb\n"
        );
    }

    #[test]
    fn squeezes_blank_runs() {
        let o = opts(|o| o.squeeze = true);
        assert_eq!(cook(o, Flavor::Bsd, &[b"a\n\n\n\nb\n\n"]), "a\n\nb\n\n");
    }

    #[test]
    fn shows_ends_tabs_and_nonprinting() {
        let o = opts(|o| {
            o.show_ends = true;
            o.show_tabs = true;
            o.show_nonprinting = true;
        });
        assert_eq!(
            cook(o, Flavor::Bsd, &[b"a\tb\x01\x7f\x80\xff\xe9\n"]),
            "a^Ib^A^?M-^@M-^?M-i$\n"
        );
    }

    #[test]
    fn tab_stays_a_tab_under_v_alone() {
        let o = opts(|o| o.show_nonprinting = true);
        assert_eq!(cook(o, Flavor::Bsd, &[b"a\tb\r\n"]), "a\tb^M\n");
    }

    #[test]
    fn gnu_marks_crlf_under_show_ends() {
        let o = opts(|o| o.show_ends = true);
        assert_eq!(cook(o, Flavor::Gnu, &[b"a\r\nb\rc\n\r"]), "a^M$\nb\rc$\n\r");
        assert_eq!(cook(o, Flavor::Bsd, &[b"a\r\n"]), "a\r$\n");
    }

    #[test]
    fn bsd_pads_blank_lines_under_b_and_e() {
        let o = opts(|o| {
            o.number = true;
            o.number_nonblank = true;
            o.show_ends = true;
        });
        assert_eq!(cook(o, Flavor::Bsd, &[b"a\n\n"]), "     1\ta$\n      \t$\n");
        assert_eq!(cook(o, Flavor::Gnu, &[b"a\n\n"]), "     1\ta$\n$\n");
    }
}
