//! Opening the things named on the command line.

use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

/// A failure while showing one input. The two sides are kept apart because
/// they end differently: a file we cannot read is reported and skipped, while
/// output we cannot write ends the run.
#[derive(Debug)]
pub enum Fail {
    In(io::Error),
    Out(io::Error),
}

/// `?` on a write lands here; reads are mapped to `Fail::In` by hand.
impl From<io::Error> for Fail {
    fn from(e: io::Error) -> Fail {
        Fail::Out(e)
    }
}

pub struct Input {
    /// The name to show the user.
    pub name: String,
    /// The path, when the input is a file.
    pub path: Option<PathBuf>,
    /// Size in bytes, when known up front.
    pub len: Option<u64>,
    /// Typed or piped in, so output should follow it without delay.
    pub interactive: bool,
    pub reader: Box<dyn Read>,
}

pub fn open(arg: &OsStr) -> io::Result<Input> {
    if arg == "-" {
        return Ok(Input {
            name: "standard input".into(),
            path: None,
            len: None,
            interactive: true,
            reader: Box::new(io::stdin().lock()),
        });
    }
    let path = Path::new(arg);
    let file = File::open(path)?;
    let meta = file.metadata()?;
    if meta.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::IsADirectory,
            "Is a directory",
        ));
    }
    Ok(Input {
        name: path.display().to_string(),
        path: Some(path.to_path_buf()),
        len: meta.is_file().then_some(meta.len()),
        // FIFOs and devices trickle like a terminal does.
        interactive: !meta.is_file(),
        reader: Box::new(file),
    })
}

/// Read up to `limit` bytes, stopping early only at end of input.
pub fn read_head(reader: &mut dyn Read, limit: usize) -> io::Result<Vec<u8>> {
    let mut head = Vec::with_capacity(limit.min(64 * 1024));
    reader.take(limit as u64).read_to_end(&mut head)?;
    Ok(head)
}

/// The message for an I/O error the way cat words it, without Rust's
/// "(os error N)" suffix.
pub fn describe(e: &io::Error) -> String {
    let text = e.to_string();
    match text.find(" (os error") {
        Some(at) => text[..at].to_string(),
        None => text,
    }
}
