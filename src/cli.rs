//! Command line definition.

use std::ffi::OsString;

use clap::{Parser, ValueEnum};

const AFTER_HELP: &str = "\
Without --pretty, bobcat is cat: same bytes, same flags, same exit status.

With --pretty, each file is shown according to what it contains:
  source code and config   syntax colours, line numbers
  minified JSON            re-indented, then coloured
  CSV and TSV              an aligned table
  images                   drawn in the terminal (kitty, iTerm2, or colour blocks)
  other binary files       a hex dump of the first bytes

Pretty output is for people. When standard output is not a terminal, --pretty
steps aside and the bytes go through untouched, so `alias cat='bobcat --pretty'`
is safe in pipelines. The cat flags that rewrite the text (-A -b -e -E -s -t -T -v)
also switch a run back to plain cat output.";

#[derive(Parser, Debug)]
#[command(
    name = "bobcat",
    version,
    about = "cat that understands file types",
    after_help = AFTER_HELP
)]
pub struct Cli {
    /// Files to print, in order; "-" (or no file at all) reads standard input
    #[arg(value_name = "FILE")]
    pub files: Vec<OsString>,

    /// Show each file according to its type (colours, tables, images, hex)
    #[arg(short = 'p', long, help_heading = "Pretty output")]
    pub pretty: bool,

    /// Draw images as ASCII art; implies --pretty, and also works in a pipe
    #[arg(long, help_heading = "Pretty output")]
    pub ascii: bool,

    /// How to draw images; implies --pretty
    #[arg(long, value_enum, value_name = "MODE", help_heading = "Pretty output")]
    pub image: Option<ImageMode>,

    /// When to use colours and decorations
    #[arg(
        long,
        value_enum,
        value_name = "WHEN",
        default_value = "auto",
        help_heading = "Pretty output"
    )]
    pub color: ColorChoice,

    /// Syntax theme (see --list-themes) [env: BOBCAT_THEME] [default: ansi]
    #[arg(long, value_name = "NAME", help_heading = "Pretty output")]
    pub theme: Option<String>,

    /// Treat text as this language instead of guessing (see --list-languages)
    #[arg(short = 'l', long, value_name = "NAME", help_heading = "Pretty output")]
    pub language: Option<String>,

    /// Width to draw for, in columns [default: the terminal's, or 80]
    #[arg(long, value_name = "COLUMNS", help_heading = "Pretty output")]
    pub width: Option<usize>,

    /// Leave out the name-and-type line above each file
    #[arg(long, help_heading = "Pretty output")]
    pub no_header: bool,

    /// Leave out the line numbers
    #[arg(long, help_heading = "Pretty output")]
    pub no_numbers: bool,

    /// Dump binary files whole instead of their first 512 bytes
    #[arg(long, help_heading = "Pretty output")]
    pub full: bool,

    /// List the syntax themes and exit
    #[arg(long, help_heading = "Pretty output")]
    pub list_themes: bool,

    /// List the languages that can be coloured and exit
    #[arg(long, help_heading = "Pretty output")]
    pub list_languages: bool,

    /// Number all output lines
    #[arg(short = 'n', long, help_heading = "cat options")]
    pub number: bool,

    /// Number the non-blank output lines (overrides -n)
    #[arg(short = 'b', long = "number-nonblank", help_heading = "cat options")]
    pub number_nonblank: bool,

    /// Squeeze runs of blank lines into one
    #[arg(short = 's', long = "squeeze-blank", help_heading = "cat options")]
    pub squeeze_blank: bool,

    /// Show $ at the end of each line
    #[arg(short = 'E', long = "show-ends", help_heading = "cat options")]
    pub show_ends: bool,

    /// Show tabs as ^I
    #[arg(short = 'T', long = "show-tabs", help_heading = "cat options")]
    pub show_tabs: bool,

    /// Show control and non-ASCII bytes in ^ and M- notation
    #[arg(short = 'v', long = "show-nonprinting", help_heading = "cat options")]
    pub show_nonprinting: bool,

    /// Same as -vET
    #[arg(short = 'A', long = "show-all", help_heading = "cat options")]
    pub show_all: bool,

    /// Same as -vE
    #[arg(short = 'e', help_heading = "cat options")]
    pub e: bool,

    /// Same as -vT
    #[arg(short = 't', help_heading = "cat options")]
    pub t: bool,

    /// Accepted for compatibility; output is never held back
    #[arg(short = 'u', hide = true)]
    pub unbuffered: bool,
}

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorChoice {
    /// On a terminal, unless NO_COLOR is set
    Auto,
    /// Even in a pipe (for `less -R`)
    Always,
    /// Decorations without colour; images become ASCII
    Never,
}

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageMode {
    /// The best the terminal can do
    Auto,
    /// Kitty graphics protocol (kitty, Ghostty)
    Kitty,
    /// iTerm2 inline images (iTerm2, WezTerm)
    Iterm,
    /// Half-block characters in colour; works almost everywhere
    Blocks,
    /// Plain ASCII art
    Ascii,
}

impl Cli {
    /// True when the user asked for pretty output, directly or through a flag that implies it.
    pub fn wants_pretty(&self) -> bool {
        self.pretty || self.ascii || self.image.is_some()
    }

    /// True when images were explicitly asked for as ASCII art.
    pub fn wants_ascii(&self) -> bool {
        self.ascii || self.image == Some(ImageMode::Ascii)
    }
}
