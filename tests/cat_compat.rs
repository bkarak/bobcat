//! bobcat without `--pretty` must be indistinguishable from the system's cat:
//! same bytes on standard output, same exit status. These tests run both on
//! the same inputs and compare.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const BOBCAT: &str = env!("CARGO_BIN_EXE_bobcat");

fn system_cat() -> Option<&'static str> {
    ["/bin/cat", "/usr/bin/cat"]
        .into_iter()
        .find(|p| Path::new(p).exists())
}

/// A scratch directory with a spread of awkward files.
fn fixtures(test: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("bobcat-{}-{test}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let write = |name: &str, bytes: &[u8]| fs::write(dir.join(name), bytes).unwrap();
    write("plain.txt", b"one\ntwo\nthree\n");
    write("blanks.txt", b"a\n\n\n\nb\n\n\nc\n\n");
    write("tabs.txt", b"a\tb\n\tindented\n");
    write("no-newline.txt", b"first\nlast without newline");
    write("crlf.txt", b"dos\r\nline\r\n");
    write("empty.txt", b"");
    write("only-newlines.txt", b"\n\n\n");
    write("unicode.txt", "καλημέρα κόσμε\n日本語\n".as_bytes());
    // Every byte value but one. BSD cat has a bug with 0x8A under -v: it prints
    // it as M-^J and then mistakes it for the newline (^J) it resembles, so
    // -n and -b number the middle of a line. bobcat does not copy that.
    let all_bytes: Vec<u8> = (0..=255u8).filter(|b| *b != 0x8a).collect();
    write("bytes.bin", &all_bytes);
    dir
}

fn run(program: &str, dir: &Path, args: &[&str], stdin: Option<&[u8]>) -> Output {
    let mut child = Command::new(program)
        .args(args)
        .current_dir(dir)
        // Byte semantics for -v, whatever the locale of the machine running the tests.
        .env("LC_ALL", "C")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut pipe = child.stdin.take().unwrap();
    if let Some(bytes) = stdin {
        pipe.write_all(bytes).unwrap();
    }
    drop(pipe);
    child.wait_with_output().unwrap()
}

fn assert_same(dir: &Path, args: &[&str], stdin: Option<&[u8]>) {
    let Some(cat) = system_cat() else { return };
    let theirs = run(cat, dir, args, stdin);
    let ours = run(BOBCAT, dir, args, stdin);
    assert_eq!(
        String::from_utf8_lossy(&ours.stdout),
        String::from_utf8_lossy(&theirs.stdout),
        "standard output differs for {args:?}"
    );
    assert_eq!(ours.stdout, theirs.stdout, "bytes differ for {args:?}");
    assert_eq!(
        ours.status.code(),
        theirs.status.code(),
        "exit status differs for {args:?}"
    );
}

const FILES: [&str; 9] = [
    "plain.txt",
    "blanks.txt",
    "tabs.txt",
    "no-newline.txt",
    "crlf.txt",
    "empty.txt",
    "only-newlines.txt",
    "unicode.txt",
    "bytes.bin",
];

#[test]
fn copies_files_byte_for_byte() {
    let dir = fixtures("copy");
    for file in FILES {
        assert_same(&dir, &[file], None);
    }
    assert_same(&dir, &FILES, None);
}

#[test]
fn every_flag_matches_on_every_file() {
    let dir = fixtures("flags");
    let flags = [
        "-n", "-b", "-s", "-e", "-t", "-v", "-u", "-nb", "-ns", "-bs", "-be", "-ne", "-nt", "-ve",
        "-vt", "-et", "-bet", "-nset", "-bsev",
    ];
    for flag in flags {
        for file in FILES {
            assert_same(&dir, &[flag, file], None);
        }
        // Several files at once: numbering and squeezing across file boundaries.
        assert_same(
            &dir,
            &[flag, "no-newline.txt", "blanks.txt", "plain.txt"],
            None,
        );
        assert_same(
            &dir,
            &[flag, "blanks.txt", "only-newlines.txt", "blanks.txt"],
            None,
        );
    }
}

#[test]
fn reads_standard_input() {
    let dir = fixtures("stdin");
    let text: &[u8] = b"from\n\n\nstdin\n";
    assert_same(&dir, &[], Some(text));
    assert_same(&dir, &["-"], Some(text));
    assert_same(&dir, &["-n"], Some(text));
    assert_same(&dir, &["plain.txt", "-", "tabs.txt"], Some(text));
    assert_same(&dir, &["-bs", "plain.txt", "-", "tabs.txt"], Some(text));
}

#[test]
fn keeps_going_past_a_missing_file() {
    let dir = fixtures("missing");
    assert_same(&dir, &["plain.txt", "no-such-file", "tabs.txt"], None);
    assert_same(&dir, &["no-such-file"], None);

    let ours = run(
        BOBCAT,
        &dir,
        &["plain.txt", "no-such-file", "tabs.txt"],
        None,
    );
    assert_eq!(
        String::from_utf8_lossy(&ours.stderr),
        "bobcat: no-such-file: No such file or directory\n"
    );
}

#[test]
fn refuses_a_directory_and_says_so() {
    let dir = fixtures("directory");
    assert_same(&dir, &[".", "plain.txt"], None);
    let ours = run(BOBCAT, &dir, &["."], None);
    assert_eq!(
        String::from_utf8_lossy(&ours.stderr),
        "bobcat: .: Is a directory\n"
    );
}

/// In a pipe, `--pretty` steps aside completely, so the alias is safe in scripts.
#[test]
fn pretty_in_a_pipe_is_plain() {
    let dir = fixtures("pretty-pipe");
    for file in FILES {
        let plain = run(BOBCAT, &dir, &[file], None);
        let pretty = run(BOBCAT, &dir, &["--pretty", file], None);
        assert_eq!(pretty.stdout, plain.stdout, "--pretty changed piped {file}");
    }
}

#[test]
fn pretty_with_colour_forced_decorates() {
    let dir = fixtures("pretty-forced");
    fs::write(
        dir.join("hello.rs"),
        "fn main() {\n    println!(\"hi\");\n}\n",
    )
    .unwrap();
    let out = run(
        BOBCAT,
        &dir,
        &["--pretty", "--color=always", "hello.rs"],
        None,
    );
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains("hello.rs"), "no header in {text:?}");
    assert!(text.contains("Rust · 3 lines"), "no type line in {text:?}");
    assert!(text.contains("\x1b["), "no colour in {text:?}");
    assert!(text.contains("  1 │"), "no line numbers in {text:?}");

    // --color=never keeps the layout and drops every escape sequence.
    let out = run(
        BOBCAT,
        &dir,
        &["--pretty", "--color=never", "hello.rs"],
        None,
    );
    assert_eq!(
        out.stdout,
        fs::read(dir.join("hello.rs")).unwrap(),
        "piped and uncoloured is plain"
    );
}

/// A cat flag that rewrites the text wins over `--pretty`.
#[test]
fn cat_flags_override_pretty() {
    let dir = fixtures("override");
    let plain = run(BOBCAT, &dir, &["-A", "tabs.txt"], None);
    let pretty = run(
        BOBCAT,
        &dir,
        &["--pretty", "--color=always", "-A", "tabs.txt"],
        None,
    );
    assert_eq!(pretty.stdout, plain.stdout);
    assert_eq!(
        String::from_utf8_lossy(&plain.stdout),
        "a^Ib$\n^Iindented$\n"
    );
}

#[test]
fn unknown_theme_is_an_error_with_a_way_out() {
    let dir = fixtures("theme");
    let out = run(
        BOBCAT,
        &dir,
        &["--pretty", "--theme", "nope", "plain.txt"],
        None,
    );
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
    assert!(String::from_utf8_lossy(&out.stderr).contains("--list-themes"));
}
