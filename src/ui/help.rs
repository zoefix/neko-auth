//! Pages of help.

use std::io;

use super::table::columns;
use super::{labelled, printer, put, put_aside};
use crate::i18n;
use crate::tui::form::Tone;
use crate::tui::print::Printer;

/// Everything there is to say about one command.
pub struct Page {
    pub title: String,
    pub about: String,
    pub usage: String,
    pub sections: Vec<Section>,
}

/// Things that can be typed, and what each of them is for.
pub struct Section {
    pub heading: String,
    pub entries: Vec<(String, String)>,
}

/// Help that was asked for.
pub fn help(page: &Page) {
    put(&render(page, printer(&io::stdout())));
}

/// Help that is needed, going by what was typed.
pub fn usage(page: &Page) {
    put_aside(&render(page, printer(&io::stderr())));
}

fn render(page: &Page, printer: Option<Printer>) -> String {
    match printer {
        Some(printer) => dressed(page, &printer),
        None => plain(page),
    }
}

fn dressed(page: &Page, printer: &Printer) -> String {
    let usage = [(page.usage.clone(), String::new())];
    let mut out = format!(
        "\n{}\n{}\n{}",
        printer.headline(&page.title),
        printer.remark("", Tone::Plain, &page.about),
        printer.list(&i18n::help_usage(), &usage)
    );
    for section in &page.sections {
        out.push('\n');
        out.push_str(&printer.list(&section.heading, &section.entries));
    }
    out.push('\n');
    out
}

fn plain(page: &Page) -> String {
    let usage = labelled(&i18n::help_usage(), &page.usage);
    let mut out = format!("{}\n\n{usage}\n", page.about);
    for section in &page.sections {
        let rows: Vec<Vec<String>> = section
            .entries
            .iter()
            .map(|(term, about)| vec![format!("  {term}"), about.clone()])
            .collect();
        out.push_str(&format!("\n{}\n", section.heading));
        for line in columns(rows.iter()) {
            out.push_str(&line);
            out.push('\n');
        }
    }
    out
}
