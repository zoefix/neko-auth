//! Tables for output that something other than a person is going to read.

use crate::text;

/// Renders rows under headers, padding each column to its widest cell.
pub fn table<H: AsRef<str>>(headers: &[H], rows: &[Vec<String>]) -> String {
    if rows.is_empty() {
        return String::new();
    }
    let headers: Vec<String> = headers.iter().map(|h| h.as_ref().to_string()).collect();
    let mut out = String::new();
    for line in columns(std::iter::once(&headers).chain(rows)) {
        out.push_str(&line);
        out.push('\n');
    }
    out
}

/// Lines the cells of each row up with those of the others.
pub fn columns<'a>(rows: impl Iterator<Item = &'a Vec<String>> + Clone) -> Vec<String> {
    let mut widths: Vec<usize> = Vec::new();
    for row in rows.clone() {
        widths.resize(widths.len().max(row.len()), 0);
        for (width, cell) in widths.iter_mut().zip(row) {
            *width = (*width).max(text::width(cell));
        }
    }
    rows.map(|row| {
        let cells: Vec<String> = row.iter().zip(&widths).map(|(c, w)| pad(c, *w)).collect();
        cells.join("  ").trim_end().to_string()
    })
    .collect()
}

fn pad(cell: &str, width: usize) -> String {
    let missing = width.saturating_sub(text::width(cell));
    format!("{cell}{}", " ".repeat(missing))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_line_up_regardless_of_cell_width() {
        let out = table(
            &["Issuer", "Account"],
            &[
                vec!["GitHub".into(), "zoe@example.com".into()],
                vec!["公司".into(), "b".into()],
            ],
        );
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0], "Issuer  Account");
        assert_eq!(lines[1], "GitHub  zoe@example.com");
        assert_eq!(lines[2], "公司    b");
    }

    #[test]
    fn a_table_of_nothing_is_nothing() {
        assert_eq!(table(&["Issuer"], &[]), "");
    }
}
