# bobcat

`cat` that understands file types.

Run it plain and it is `cat`: the same bytes, the same flags, the same exit
status. Add `--pretty` and each file is shown according to what it contains.
The idea is what [eza](https://github.com/eza-community/eza) does for `ls`.

```
$ bobcat --pretty src/input.rs people.csv logo.png

 src/input.rs  Rust · 80 lines · 2.3 kB
────┬──────────────────────────────────────────────────
  1 │ //! Opening the things named on the command line.
  2 │
  3 │ use std::ffi::OsStr;
  …

 people.csv  CSV · 3 rows × 3 columns · 84 B
───────────────────────────────────────────────────────
 name    │ age │ city
─────────┼─────┼──────────────────
 alice   │  30 │ Athens
 bob     │   5 │ Thessaloniki, GR
 γιώργος │  41 │ Πάτρα
───────────────────────────────────────────────────────

 logo.png  PNG image · 256×256 · 27.7 kB
 (the picture, drawn in the terminal)
```

## What `--pretty` does

| The file is | You get |
| --- | --- |
| Source code, config, markup | Syntax colours and line numbers, for about 190 languages. The language comes from the file name, the extension, or the `#!` line. |
| Minified JSON | Re-indented first, then coloured. Only the whitespace changes: strings, numbers and key order are kept as written. |
| CSV, TSV | An aligned table with a header row, numbers right-aligned. A table too wide for the terminal is shown as coloured lines instead. |
| An image (PNG, JPEG, GIF, WebP, BMP, TIFF, ICO, QOI, PNM) | The picture itself. See below. |
| Any other binary file | What it is (PDF, Zip, Mach-O executable, …) and a hex dump of its first 512 bytes. `--full` dumps all of it. |
| Empty | A line saying so. |

Every file gets a header with its name, what bobcat took it for, and its size.

### Images

`--image` picks how pictures are drawn. The default, `auto`, uses the best the
terminal offers:

| Mode | Works in | How |
| --- | --- | --- |
| `kitty` | kitty, Ghostty | The kitty graphics protocol: real pixels. |
| `iterm` | iTerm2, WezTerm | iTerm2 inline images: real pixels, animated GIFs included. |
| `blocks` | Almost anywhere | Half-block characters (`▀`), two pixels per cell, in 24-bit or 256 colours. |
| `ascii` | Anywhere | ASCII art. Also what you get with `--ascii`, or when colour is off. |

Pictures are scaled down to fit the window and never scaled up. Inside tmux or
screen, `auto` settles for `blocks`.

`--ascii` also works in a pipe, so this makes a text file:

```
bobcat --ascii --width 64 logo.png > logo.txt
```

## Safe as an alias

Pretty output is for a person at a terminal. When standard output is a pipe or
a file, `--pretty` steps aside and the bytes go through untouched, so this is
safe to put in your shell profile:

```
alias cat='bobcat --pretty'
```

Scripts and pipelines keep working, because they never see anything but the
original bytes. The `cat` flags that rewrite the text (`-A -b -e -E -s -t -T -v`)
also switch a run back to plain output; `cat -A file` under the alias does what
it always did.

To page coloured output, force it: `bobcat -p --color=always file | less -R`.

## Install

You need a [Rust toolchain](https://rustup.rs).

```
cargo install --git https://github.com/bkarak/bobcat
```

Or from a checkout:

```
cargo install --path .
```

## Options

```
Usage: bobcat [OPTIONS] [FILE]...

  FILE                  Files to print, in order; "-" (or no file) reads standard input

Pretty output:
  -p, --pretty          Show each file according to its type
      --ascii           Draw images as ASCII art; implies --pretty, works in a pipe
      --image <MODE>    auto, kitty, iterm, blocks, ascii; implies --pretty
      --color <WHEN>    auto, always, never
      --theme <NAME>    Syntax theme; also BOBCAT_THEME. Default: ansi
  -l, --language <NAME> Treat text as this language instead of guessing
      --width <COLUMNS> Width to draw for. Default: the terminal's, or 80
      --no-header       Leave out the name-and-type line above each file
      --no-numbers      Leave out the line numbers
      --full            Dump binary files whole instead of their first 512 bytes
      --list-themes     List the syntax themes
      --list-languages  List the languages that can be coloured

cat options:
  -n  number all lines              -E  show $ at the end of each line
  -b  number non-blank lines        -T  show tabs as ^I
  -s  squeeze runs of blank lines   -v  show control and non-ASCII bytes
  -A  same as -vET                  -e  same as -vE       -t  same as -vT
```

The default theme, `ansi`, uses the terminal's own sixteen colours, so it reads
well on light and dark backgrounds alike. The others (`Dracula`, `Nord`,
`GitHub`, `Solarized (dark)`, `gruvbox-dark`, …) bring their own colours and
suit one or the other. `NO_COLOR` is honoured.

## How close to `cat`

The test suite runs bobcat and the system's `cat` on the same files with every
flag combination and compares the output byte for byte.

The two `cat` families disagree on a few details, and bobcat follows the one of
the platform it runs on. On macOS and the BSDs, `-n` starts again at 1 for each
file; on Linux, numbering carries on across files and `-E` shows a Windows line
ending as `^M$`.

Two deliberate differences:

- `-v` always works on bytes. macOS `cat -v` passes printable UTF-8 through in
  a UTF-8 locale; bobcat shows it in `M-` notation, as GNU `cat` does.
- BSD `cat -nv` mistakes the byte `0x8A` for a newline and numbers the middle
  of the line. bobcat does not.

## Building and testing

```
cargo build --release
cargo test
```

Syntax definitions and themes come from [syntect](https://github.com/trishume/syntect)
and [two-face](https://codeberg.org/CosmicHarper/two-face), which packages the
set curated by [bat](https://github.com/sharkdp/bat). Image decoding is the
[image](https://github.com/image-rs/image) crate.

## License

MIT. See [LICENSE](LICENSE).
