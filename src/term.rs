//! What the terminal on the other end can do: size, colour depth, image protocol.

use std::env;
use std::io::{self, IsTerminal};

/// How many colours we may use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Depth {
    /// The 256-colour palette.
    Ansi256,
    /// 24-bit colour.
    True,
}

/// A protocol for sending real pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Graphics {
    Kitty,
    Iterm,
    None,
}

#[derive(Clone, Debug)]
pub struct Term {
    /// Standard output is a terminal.
    pub tty: bool,
    /// Width in columns.
    pub cols: usize,
    /// Height in rows, when a terminal told us.
    pub rows: Option<usize>,
    /// Size of one character cell in pixels, when the terminal reports it.
    pub cell: Option<(u32, u32)>,
    pub depth: Depth,
    pub graphics: Graphics,
}

fn var(name: &str) -> String {
    env::var(name).unwrap_or_default()
}

fn set(name: &str) -> bool {
    env::var_os(name).is_some_and(|v| !v.is_empty())
}

impl Term {
    pub fn detect(width: Option<usize>) -> Term {
        let tty = io::stdout().is_terminal();
        let size = window_size();
        let cols = width
            .filter(|w| *w > 0)
            .or(size.map(|s| s.cols))
            .or_else(|| var("COLUMNS").parse().ok().filter(|c| *c > 0))
            .unwrap_or(80);
        let cell = size.and_then(|s| {
            (s.xpixel > 0 && s.ypixel > 0 && s.cols > 0 && s.rows > 0).then(|| {
                (
                    (s.xpixel / s.cols as u32).max(1),
                    (s.ypixel / s.rows as u32).max(1),
                )
            })
        });
        Term {
            tty,
            cols,
            rows: size.map(|s| s.rows),
            cell,
            depth: detect_depth(),
            graphics: if tty {
                detect_graphics()
            } else {
                Graphics::None
            },
        }
    }

    /// True when colour should be used under `--color=auto`.
    pub fn colour_by_default(&self) -> bool {
        self.tty && !set("NO_COLOR") && var("TERM") != "dumb"
    }
}

fn detect_depth() -> Depth {
    let colorterm = var("COLORTERM");
    let term = var("TERM");
    let program = var("TERM_PROGRAM");
    let truecolor = colorterm == "truecolor"
        || colorterm == "24bit"
        || term.contains("direct")
        || term.contains("kitty")
        || term.contains("ghostty")
        || matches!(
            program.as_str(),
            "iTerm.app" | "WezTerm" | "ghostty" | "vscode"
        );
    if truecolor {
        Depth::True
    } else {
        Depth::Ansi256
    }
}

fn detect_graphics() -> Graphics {
    // A multiplexer sits between us and the real terminal and swallows
    // graphics sequences unless specially configured; blocks are the safe choice.
    if set("TMUX") || set("STY") {
        return Graphics::None;
    }
    let term = var("TERM");
    let program = var("TERM_PROGRAM");
    if set("KITTY_WINDOW_ID")
        || term.contains("kitty")
        || term.contains("ghostty")
        || program == "ghostty"
    {
        return Graphics::Kitty;
    }
    if matches!(program.as_str(), "iTerm.app" | "WezTerm")
        || var("LC_TERMINAL") == "iTerm2"
        || set("ITERM_SESSION_ID")
    {
        return Graphics::Iterm;
    }
    Graphics::None
}

#[derive(Clone, Copy)]
struct WindowSize {
    cols: usize,
    rows: usize,
    xpixel: u32,
    ypixel: u32,
}

/// Ask the terminal for its size. Standard output first; if that is a pipe
/// (`--color=always | less -R`), standard error or input may still be the terminal.
#[cfg(unix)]
fn window_size() -> Option<WindowSize> {
    for fd in [libc::STDOUT_FILENO, libc::STDERR_FILENO, libc::STDIN_FILENO] {
        // SAFETY: `ws` is a plain struct that TIOCGWINSZ fills in; the call
        // fails cleanly (returns -1) when `fd` is not a terminal.
        let ws = unsafe {
            let mut ws: libc::winsize = std::mem::zeroed();
            if libc::ioctl(fd, libc::TIOCGWINSZ, &mut ws) != 0 {
                continue;
            }
            ws
        };
        if ws.ws_col > 0 && ws.ws_row > 0 {
            return Some(WindowSize {
                cols: ws.ws_col as usize,
                rows: ws.ws_row as usize,
                xpixel: ws.ws_xpixel as u32,
                ypixel: ws.ws_ypixel as u32,
            });
        }
    }
    None
}

#[cfg(not(unix))]
fn window_size() -> Option<WindowSize> {
    None
}
