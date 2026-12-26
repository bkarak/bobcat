//! bobcat: cat that understands file types.
//!
//! Without `--pretty` it is cat. With it, each file is shown according to what
//! it contains: coloured source, tables, images, hex dumps.

mod cli;
mod detect;
mod input;
mod plain;
mod pretty;
mod term;

use std::ffi::OsString;
use std::io::{self, BufWriter, Write};
use std::process::ExitCode;

use clap::Parser;

use cli::{Cli, ColorChoice};
use input::Fail;
use plain::{CatOpts, Cooker, Flavor};
use pretty::Pretty;
use pretty::text::{self, Highlighter};
use term::Term;

fn main() -> ExitCode {
    restore_sigpipe();
    let cli = Cli::parse();
    match run(&cli) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("bobcat: write error: {}", input::describe(&e));
            ExitCode::FAILURE
        }
    }
}

/// Rust ignores SIGPIPE by default, which turns `bobcat big | head` into a
/// write error. Put the default back so the process ends quietly, like cat.
fn restore_sigpipe() {
    #[cfg(unix)]
    // SAFETY: called once at startup, before any other thread exists.
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
}

/// Returns whether every input could be shown. An `Err` is a failure to write.
fn run(cli: &Cli) -> io::Result<bool> {
    let stdout = io::stdout();
    let mut out = BufWriter::with_capacity(64 * 1024, stdout.lock());

    if cli.list_themes {
        for name in text::theme_names() {
            let default = if name == text::DEFAULT_THEME.as_name() {
                "  (default)"
            } else {
                ""
            };
            writeln!(out, "{name}{default}")?;
        }
        out.flush()?;
        return Ok(true);
    }
    if cli.list_languages {
        let hl = Highlighter::new(text::DEFAULT_THEME);
        let mut syntaxes: Vec<_> = hl
            .syntaxes()
            .syntaxes()
            .iter()
            .filter(|s| !s.hidden)
            .collect();
        syntaxes.sort_by_key(|s| s.name.to_lowercase());
        for s in syntaxes {
            writeln!(out, "{:<28} {}", s.name, s.file_extensions.join(", "))?;
        }
        out.flush()?;
        return Ok(true);
    }

    let term = Term::detect(cli.width);
    let cat_opts = CatOpts::from_cli(cli);
    let color = match cli.color {
        ColorChoice::Always => true,
        ColorChoice::Never => false,
        ColorChoice::Auto => term.colour_by_default(),
    };
    // Pretty output is for a person at a terminal. In a pipe, or when a cat
    // flag asks for the text to be rewritten, the bytes go through as cat
    // would send them.
    let to_a_person = term.tty || cli.color == ColorChoice::Always;
    let decorate = cli.wants_pretty() && to_a_person && !cat_opts.rewrites();
    let ascii_in_pipe = !decorate && cli.wants_ascii() && cat_opts.is_raw();

    let theme = match resolve_theme(cli) {
        Ok(theme) => theme,
        Err(message) => return usage_error(&message),
    };
    if decorate
        && let Some(name) = &cli.language
        && Highlighter::new(theme).by_name(name).is_none()
    {
        return usage_error(&format!(
            "unknown language '{name}'; --list-languages shows the ones available"
        ));
    }

    let mut pretty =
        (decorate || ascii_in_pipe).then(|| Pretty::new(cli, &term, color, decorate, theme));
    let mut cooker = (!cat_opts.is_raw()).then(|| Cooker::new(cat_opts, Flavor::native()));

    let stdin_only = [OsString::from("-")];
    let files: &[OsString] = if cli.files.is_empty() {
        &stdin_only
    } else {
        &cli.files
    };

    let mut all_ok = true;
    for arg in files {
        let shown = match input::open(arg) {
            Err(e) => Err(Fail::In(e)),
            Ok(mut input) => match pretty.as_mut() {
                Some(p) => p.show(input, &mut out),
                None => plain::copy(&mut input, &mut out, cooker.as_mut()),
            },
        };
        match shown {
            Ok(()) => {}
            Err(Fail::Out(e)) => return Err(e),
            Err(Fail::In(e)) => {
                // Let what was already shown reach the screen before the complaint.
                out.flush()?;
                let name = if arg == "-" {
                    "stdin".into()
                } else {
                    arg.to_string_lossy()
                };
                eprintln!("bobcat: {name}: {}", input::describe(&e));
                all_ok = false;
            }
        }
        out.flush()?;
    }

    if let Some(c) = cooker.as_mut() {
        let mut tail = Vec::new();
        c.finish(&mut tail);
        out.write_all(&tail)?;
    }
    out.flush()?;
    Ok(all_ok)
}

fn resolve_theme(cli: &Cli) -> Result<text::ThemeName, String> {
    let from_env = std::env::var("BOBCAT_THEME").ok().filter(|v| !v.is_empty());
    let Some(name) = cli.theme.clone().or(from_env) else {
        return Ok(text::DEFAULT_THEME);
    };
    text::theme_by_name(&name)
        .ok_or_else(|| format!("unknown theme '{name}'; --list-themes shows the ones available"))
}

/// A mistake on the command line: say what and how to fix it, show nothing.
fn usage_error(message: &str) -> io::Result<bool> {
    eprintln!("bobcat: {message}");
    Ok(false)
}
