//! CSV and TSV as an aligned table.

use std::io::{self, Write};

use unicode_width::UnicodeWidthStr;

use super::{BOLD, DIM, RESET};

/// One colour per column, cycling, so the eye can follow a column down.
const COLUMN_COLOURS: [&str; 5] = ["\x1b[36m", "\x1b[32m", "\x1b[33m", "\x1b[35m", "\x1b[34m"];

pub struct Table {
    /// The first row is taken as the header.
    pub rows: Vec<Vec<String>>,
    pub columns: usize,
    widths: Vec<usize>,
    numeric: Vec<bool>,
}

impl Table {
    /// Parse delimited text. Returns `None` when the text is not really a
    /// table: fewer than two columns, or rows that disagree about how many.
    pub fn parse(text: &str, delimiter: char) -> Option<Table> {
        let mut rows = records(text, delimiter);
        let columns = rows.first()?.len();
        if columns < 2 {
            return None;
        }
        let ragged = rows.iter().filter(|r| r.len() != columns).count();
        if ragged * 5 > rows.len() {
            return None;
        }
        let columns = rows.iter().map(Vec::len).max().unwrap_or(columns);
        for row in &mut rows {
            row.resize(columns, String::new());
            for cell in row.iter_mut() {
                if cell.contains(['\n', '\r', '\t']) {
                    *cell = cell
                        .replace("\r\n", "⏎")
                        .replace(['\n', '\r'], "⏎")
                        .replace('\t', " ");
                }
            }
        }

        let mut widths = vec![0; columns];
        let mut numeric = vec![true; columns];
        let mut seen = vec![false; columns];
        for (r, row) in rows.iter().enumerate() {
            for (c, cell) in row.iter().enumerate() {
                widths[c] = widths[c].max(cell.width());
                if r > 0 && !cell.trim().is_empty() {
                    seen[c] = true;
                    numeric[c] &= cell.trim().parse::<f64>().is_ok();
                }
            }
        }
        for c in 0..columns {
            numeric[c] &= seen[c];
        }
        Some(Table {
            rows,
            columns,
            widths,
            numeric,
        })
    }

    /// Columns the table needs on screen.
    pub fn width(&self) -> usize {
        1 + self.widths.iter().sum::<usize>() + 3 * (self.columns - 1)
    }

    pub fn render(&self, out: &mut dyn Write, color: bool) -> io::Result<()> {
        let (bold, dim, reset) = if color {
            (BOLD, DIM, RESET)
        } else {
            ("", "", "")
        };
        for (r, row) in self.rows.iter().enumerate() {
            let mut line = String::from(" ");
            for (c, cell) in row.iter().enumerate() {
                let pad = " ".repeat(self.widths[c] - cell.width());
                let last = c + 1 == self.columns;
                if color {
                    if r == 0 {
                        line.push_str(bold);
                    }
                    line.push_str(COLUMN_COLOURS[c % COLUMN_COLOURS.len()]);
                }
                if self.numeric[c] {
                    line.push_str(&pad);
                    line.push_str(cell);
                } else {
                    line.push_str(cell);
                    if !last {
                        line.push_str(&pad);
                    }
                }
                line.push_str(reset);
                if !last {
                    line.push_str(&format!(" {dim}│{reset} "));
                }
            }
            writeln!(out, "{}", line.trim_end())?;
            if r == 0 {
                let mut rule = String::new();
                for (c, w) in self.widths.iter().enumerate() {
                    // One cell of margin on each side of every column.
                    rule.push_str(&"─".repeat(w + 2));
                    if c + 1 != self.columns {
                        rule.push('┼');
                    }
                }
                writeln!(out, "{dim}{rule}{reset}")?;
            }
        }
        Ok(())
    }
}

/// Split delimited text into records, honouring double-quoted fields with
/// embedded delimiters, newlines and doubled quotes.
fn records(text: &str, delimiter: char) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();

    while let Some(ch) = chars.next() {
        if quoted {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    quoted = false;
                }
            } else {
                field.push(ch);
            }
        } else if ch == '"' && field.is_empty() {
            quoted = true;
        } else if ch == delimiter {
            row.push(std::mem::take(&mut field));
        } else if ch == '\n' || ch == '\r' {
            if ch == '\r' && chars.peek() == Some(&'\n') {
                chars.next();
            }
            row.push(std::mem::take(&mut field));
            rows.push(std::mem::take(&mut row));
        } else {
            field.push(ch);
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    // Blank lines are not records.
    rows.retain(|r| !(r.len() == 1 && r[0].is_empty()));
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drawn(text: &str, delimiter: char) -> String {
        let table = Table::parse(text, delimiter).unwrap();
        let mut out = Vec::new();
        table.render(&mut out, false).unwrap();
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn aligns_columns_and_right_aligns_numbers() {
        assert_eq!(
            drawn("name,age,city\nalice,30,Athens\nbob,5,Thessaloniki\n", ','),
            " name  │ age │ city\n\
             ───────┼─────┼──────────────\n \
             alice │  30 │ Athens\n \
             bob   │   5 │ Thessaloniki\n"
        );
    }

    #[test]
    fn reads_quoted_fields() {
        let rows = records(
            "a,\"b, with \"\"quotes\"\"\",c\r\n1,\"two\nlines\",3\n",
            ',',
        );
        assert_eq!(rows[0], ["a", "b, with \"quotes\"", "c"]);
        assert_eq!(rows[1], ["1", "two\nlines", "3"]);
    }

    #[test]
    fn measures_wide_characters() {
        let table = Table::parse("k,v\n日本,1\n", ',').unwrap();
        assert_eq!(table.width(), 1 + 4 + 1 + 3);
    }

    #[test]
    fn rejects_what_is_not_a_table() {
        assert!(Table::parse("just one column\nof text\n", ',').is_none());
        assert!(Table::parse("a,b\n1\n2\n3,4,5\n6\n", ',').is_none());
        assert!(Table::parse("", ',').is_none());
    }

    #[test]
    fn tabs_work_as_a_delimiter() {
        let table = Table::parse("a\tb\n1\t2\n", '\t').unwrap();
        assert_eq!(table.columns, 2);
        assert_eq!(table.rows.len(), 2);
    }
}
