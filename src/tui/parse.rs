//! Making sense of what was typed, pasted, or dropped onto the window.

use std::path::{Path, PathBuf};

use zeroize::Zeroizing;

use crate::import;
use crate::otp::migration;
use crate::otp::uri::{after_scheme, decode_base32};

/// Splits a line into words the way a shell would, near enough: quotes keep
/// spaces, and so do the backslashes that terminals put into the names of
/// files dragged onto them.
pub fn split(line: &str) -> Vec<String> {
    split_with(line, cfg!(not(windows)))
}

fn split_with(line: &str, backslashes: bool) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut inside = None;
    // An apostrophe quotes only in a word that began with one, so that
    // O'Reilly stays in one piece.
    let mut apostrophes = false;
    let mut started = false;

    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' if backslashes && inside != Some('\'') => {
                word.extend(chars.next());
                started = true;
            }
            '"' if inside != Some('\'') => {
                inside = if inside.is_some() { None } else { Some('"') };
                started = true;
            }
            '\'' if inside != Some('"') && (apostrophes || !started) => {
                inside = if inside.is_some() { None } else { Some('\'') };
                apostrophes = true;
                started = true;
            }
            c if c.is_whitespace() && inside.is_none() => {
                if started {
                    words.push(std::mem::take(&mut word));
                }
                started = false;
                apostrophes = false;
            }
            c => {
                word.push(c);
                started = true;
            }
        }
    }
    if started {
        words.push(word);
    }
    words
}

/// Turns a word into a path, understanding `~` and `file://`, which a shell
/// or a file manager would otherwise have dealt with.
pub fn path(word: &str) -> PathBuf {
    if let Some(url) = word.strip_prefix("file://") {
        let start = url.find('/').unwrap_or(0);
        let path = decode_percent(&url[start..]);
        // `file:///C:/…` leaves a slash in front of the drive.
        let on_drive = path.strip_prefix('/').filter(|rest| has_drive(rest));
        return PathBuf::from(on_drive.unwrap_or(&path));
    }
    if word == "~" {
        return dirs::home_dir().unwrap_or_default();
    }
    let rest = word
        .strip_prefix("~/")
        .or_else(|| word.strip_prefix("~\\").filter(|_| cfg!(windows)));
    match (rest, dirs::home_dir()) {
        (Some(rest), Some(home)) => home.join(rest),
        _ => PathBuf::from(word),
    }
}

/// Whether a path begins with the letter of a Windows drive.
fn has_drive(path: &str) -> bool {
    matches!(path.as_bytes(), [letter, b':', ..] if letter.is_ascii_alphabetic())
}

fn decode_percent(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let code = (bytes[at] == b'%')
            .then(|| text.get(at + 1..at + 3))
            .flatten()
            .and_then(|digits| u8::from_str_radix(digits, 16).ok());
        match code {
            Some(byte) => {
                out.push(byte);
                at += 3;
            }
            None => {
                out.push(bytes[at]);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Something accounts can be read from.
#[derive(Debug, PartialEq, Eq)]
pub enum Source {
    Links(Links),
    Images(Vec<PathBuf>),
    Backup(PathBuf),
    /// A text file of links.
    List(PathBuf),
}

#[derive(Debug, PartialEq, Eq)]
pub struct Links {
    /// At least one.
    pub found: Vec<Zeroizing<String>>,
    /// Whether one of them had come apart, and was put back together.
    pub mended: bool,
}

impl Links {
    /// Whether there is a single account in it, as far as anyone can tell
    /// without reading it.
    pub fn is_for_one(&self) -> bool {
        let is_export = |link: &str| after_scheme(link, migration::SCHEME).is_some();
        matches!(self.found.as_slice(), [only] if !is_export(only))
    }

    /// All of them, for a field of a single line.
    pub fn in_one_line(&self) -> Zeroizing<String> {
        let words: Vec<&str> = self.found.iter().map(|link| link.as_str()).collect();
        Zeroizing::new(words.join(" "))
    }
}

/// Whether text is the beginning of a link that carries a secret.
pub fn is_link(text: &str) -> bool {
    text.trim_start()
        .get(..7)
        .is_some_and(|start| start.eq_ignore_ascii_case("otpauth"))
}

/// Whether text is most likely a key, the way sites print them.
pub fn is_key(text: &str) -> bool {
    /// 80 bits, the least that sites hand out.
    const SHORTEST: usize = 16;
    let signs = text.chars().filter(char::is_ascii_alphanumeric).count();
    signs >= SHORTEST && decode_base32(text).is_ok()
}

/// The lines of something pasted. Some terminals send only half of what ends a
/// line on Windows.
fn lines(text: &str) -> impl Iterator<Item = &str> {
    let lines = text.split(['\r', '\n']).map(str::trim);
    lines.filter(|line| !line.is_empty())
}

/// Finds the links in a text, whatever else there is around them.
pub fn links(text: &str) -> Option<Links> {
    // Each link with whatever follows it, line by line.
    let mut links: Vec<Vec<&str>> = Vec::new();
    let mut within = false;
    for line in lines(text) {
        if line.starts_with('#') {
            within = false;
            continue;
        }
        for piece in cut_before_links(line) {
            if is_link(piece) {
                links.push(vec![piece]);
                within = true;
            } else if let Some(link) = links.last_mut().filter(|_| within) {
                link.push(piece);
            }
        }
    }

    let (found, mended): (Vec<_>, Vec<_>) = links.iter().map(|lines| mend(lines)).unzip();
    (!found.is_empty()).then(|| Links {
        found,
        mended: mended.contains(&true),
    })
}

fn cut_before_links(line: &str) -> Vec<&str> {
    let mut cuts = vec![0];
    let mut after_gap = false;
    for (at, c) in line.char_indices() {
        let gap = c.is_whitespace();
        if after_gap && !gap && is_link(&line[at..]) {
            cuts.push(at);
        }
        after_gap = gap;
    }
    cuts.push(line.len());
    let pieces = cuts
        .windows(2)
        .map(|ends| line[ends[0]..ends[1]].trim_end());
    pieces.filter(|piece| !piece.is_empty()).collect()
}

/// Puts a link back together, and says whether there was any need to.
///
/// Text copied out of a terminal or an email often has line breaks where there
/// were none. Half a link can look like a whole one, only with the wrong key,
/// so everything that may belong to it is taken to.
fn mend(lines: &[&str]) -> (Zeroizing<String>, bool) {
    const LONGEST: usize = 16 * 1024;
    let is_whole = |link: &str| import::parse_any(link).is_ok();
    let is_prose = |line: &str| line.contains(char::is_whitespace);

    // Next to a link that needs nothing more, words are somebody's remark.
    let start = lines[0].split_whitespace().next().unwrap_or_default();
    if is_prose(lines[0]) && is_whole(start) {
        return (Zeroizing::new(start.to_string()), false);
    }
    let mut link = Zeroizing::new(String::with_capacity(LONGEST.max(lines[0].len())));
    let mut whole = None;
    for (index, line) in lines.iter().enumerate() {
        let too_long = index > 0 && link.len() + line.len() > LONGEST;
        if too_long || (whole.is_some() && is_prose(line)) {
            break;
        }
        link.push_str(line);
        if is_whole(&link) {
            whole = Some((link.len(), index > 0));
        }
    }
    let (length, mended) = whole.unwrap_or((link.len(), false));
    link.truncate(length);
    (link, mended)
}

/// Works out what a path or a link stands for. `None` if there is nothing by
/// that name.
pub fn source(text: &str) -> Option<Source> {
    if let Some(links) = links(text) {
        return Some(Source::Links(links));
    }
    let paths: Vec<PathBuf> = split(text).iter().map(|word| path(word)).collect();
    if paths.is_empty() || !paths.iter().all(|path| path.is_file()) {
        return None;
    }
    if paths.iter().all(|path| is_image(path)) {
        return Some(Source::Images(paths));
    }
    match <[PathBuf; 1]>::try_from(paths) {
        Ok([path]) if is_backup(&path) => Some(Source::Backup(path)),
        Ok([path]) => Some(Source::List(path)),
        Err(_) => None,
    }
}

/// Like [`source`], for text that may well be something else entirely: only
/// links and full paths count, so that searching for a word never opens a
/// file that happens to share its name.
pub fn dropped(text: &str) -> Option<Source> {
    let first = split(text).into_iter().next()?;
    let on_windows =
        (has_drive(&first) && first.contains('\\')) || (cfg!(windows) && first.starts_with(r"\\"));
    let looks_whole = first.starts_with('/')
        || first.starts_with("~/")
        || first.starts_with("file://")
        || on_windows;
    if looks_whole {
        source(text)
    } else {
        links(text).map(Source::Links)
    }
}

fn has_extension(path: &Path, wanted: &[&str]) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| wanted.iter().any(|w| extension.eq_ignore_ascii_case(w)))
}

/// Includes kinds that cannot be read, so that the complaint is about the
/// image rather than about a text file that makes no sense.
fn is_image(path: &Path) -> bool {
    const KINDS: &[&str] = &[
        "png", "jpg", "jpeg", "gif", "webp", "heic", "heif", "bmp", "tif", "tiff", "avif",
    ];
    has_extension(path, KINDS)
}

pub fn is_backup(path: &Path) -> bool {
    has_extension(path, &["nekobak"])
}

pub fn is_text(path: &Path) -> bool {
    has_extension(path, &["txt"])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unix(line: &str) -> Vec<String> {
        split_with(line, true)
    }

    #[test]
    fn a_key_is_told_from_a_name() {
        for key in [
            "JBSWY3DPEHPK3PXP",
            "jbsw y3dp ehpk 3pxp",
            "JBSW-Y3DP-EHPK-3PXP\n",
            "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ",
        ] {
            assert!(is_key(key), "{key}");
        }
        for name in ["github", "zoe@example.com", "GitHub zoe 2019", "JBSWY3DP"] {
            assert!(!is_key(name), "{name}");
        }
    }

    #[test]
    fn quotes_keep_words_together() {
        assert_eq!(unix("get github"), ["get", "github"]);
        assert_eq!(unix(r#"get "ACME Co (bob)""#), ["get", "ACME Co (bob)"]);
        assert_eq!(unix("   ls   "), ["ls"]);
        assert_eq!(unix(""), Vec::<String>::new());
        assert_eq!(unix(r#"rename "" x"#), ["rename", "", "x"]);
    }

    #[test]
    fn dragged_files_arrive_whole_whatever_the_terminal_does_to_them() {
        // Terminal.app and iTerm2, then GNOME Terminal, then its way with
        // apostrophes.
        assert_eq!(unix(r"/tmp/my\ qr.png "), ["/tmp/my qr.png"]);
        assert_eq!(unix("'/tmp/my qr.png'"), ["/tmp/my qr.png"]);
        assert_eq!(unix(r"'/tmp/zoe'\''s qr.png'"), ["/tmp/zoe's qr.png"]);
        assert_eq!(unix("show O'Reilly"), ["show", "O'Reilly"]);
        // Windows Terminal: a backslash is only a backslash.
        assert_eq!(
            split_with(r#""C:\Users\zoe\my qr.png""#, false),
            [r"C:\Users\zoe\my qr.png"]
        );
    }

    #[test]
    fn paths_are_expanded_as_a_shell_would_have() {
        let home = dirs::home_dir().unwrap();
        assert_eq!(path("~/qr.png"), home.join("qr.png"));
        assert_eq!(path("~"), home);
        assert_eq!(path("/tmp/~/x"), PathBuf::from("/tmp/~/x"));
        assert_eq!(
            path("file:///tmp/my%20qr%E5%9C%96.png"),
            PathBuf::from("/tmp/my qr圖.png")
        );
        assert_eq!(path("file://localhost/tmp/x"), PathBuf::from("/tmp/x"));
        assert_eq!(path("file:///C:/x.png"), PathBuf::from("C:/x.png"));
        // Not an escape, so left as it is.
        assert_eq!(path("file:///100%"), PathBuf::from("/100%"));
        // Not a drive, whatever it looks like in bytes.
        assert_eq!(path("file://é:"), PathBuf::from("é:"));
        assert_eq!(path("file:///1:/x"), PathBuf::from("/1:/x"));
    }

    #[test]
    fn links_are_recognised_whatever_surrounds_them() {
        assert!(is_link("otpauth://totp/x?secret=y"));
        assert!(is_link("  OTPAUTH-migration://offline?data=z"));
        assert!(!is_link("otp"));
        assert!(!is_link("公司公司公司"));
    }

    const LINK: &str = "otpauth://totp/A:one?secret=JBSWY3DPEHPK3PXP&digits=8&period=60";

    fn found(text: &str) -> (Vec<String>, bool) {
        let Some(Source::Links(links)) = dropped(text) else {
            panic!("no links in {text:?}");
        };
        let found = links.found.iter().map(|link| link.to_string());
        (found.collect(), links.mended)
    }

    #[test]
    fn links_are_found_among_other_things() {
        let other = "otpauth://totp/B:two?secret=JBSWY3DPEHPK3PXP";
        let both = vec![LINK.to_string(), other.to_string()];
        for between in [
            "\n",
            "\r",
            "\r\n\r\n",
            " ",
            "\n# a comment\n",
            " as agreed\n",
        ] {
            let text = format!("# every line is a secret\n{LINK}{between}{other}\n");
            assert_eq!(found(&text), (both.clone(), false), "{between:?}");
        }
        let pasted = links(&both.join("\r\n")).unwrap();
        assert_eq!(*pasted.in_one_line(), both.join(" "));
        assert_eq!(links("a\nb"), None);
    }

    #[test]
    fn a_link_that_came_apart_is_put_back_together() {
        let whole = (vec![LINK.to_string()], true);
        // Not within the first word, by which it is recognised as a link.
        for at in "otpauth".len()..LINK.len() {
            let (start, rest) = LINK.split_at(at);
            for line_break in ["\n", "\r", "\r\n  "] {
                let text = format!("{start}{line_break}{rest}");
                assert_eq!(found(&text), whole, "{text:?}");
            }
        }
        let pieces: Vec<&str> = [0, 20, 40, LINK.len()]
            .windows(2)
            .map(|ends| &LINK[ends[0]..ends[1]])
            .collect();
        assert_eq!(found(&pieces.join("\n")), whole);

        // The first alone looks whole, and the first two do not.
        let (start, rest) = (
            "otpauth://totp/x?secret=JBSWY3DP",
            ["EHPK3P", "XP&digits=8"],
        );
        let text = format!("{start}\n{}\n{}\nbye for now", rest[0], rest[1]);
        assert_eq!(
            found(&text),
            (vec![[start, rest[0], rest[1]].concat()], true)
        );
    }

    #[test]
    fn what_cannot_belong_to_a_link_is_left_out_of_it() {
        for remark in ["\nsee you tomorrow", "\nhttps://example.com/?", " thanks"] {
            let text = format!("{LINK}{remark}");
            assert_eq!(found(&text), (vec![LINK.to_string()], false), "{remark:?}");
        }
        // A name written with a space, which it should not have been.
        let spaced = "otpauth://totp/ACME Co:one?secret=JBSWY3DPEHPK3PXP";
        assert_eq!(found(spaced), (vec![spaced.to_string()], false));
    }

    #[test]
    fn files_are_told_apart() {
        let dir = tempfile::tempdir().unwrap();
        let file = |name: &str| {
            let path = dir.path().join(name);
            std::fs::write(&path, "").unwrap();
            path
        };
        let quoted = |path: &Path| format!("\"{}\"", path.display());
        let (one, two) = (file("one.PNG"), file("two.jpg"));
        let (backup, list) = (file("b.nekobak"), file("accounts.txt"));

        assert_eq!(
            source(&format!("{} {}", quoted(&one), quoted(&two))),
            Some(Source::Images(vec![one.clone(), two]))
        );
        assert_eq!(source(&quoted(&backup)), Some(Source::Backup(backup)));
        assert_eq!(source(&quoted(&list)), Some(Source::List(list.clone())));
        assert_eq!(source(&format!("{} {}", quoted(&one), quoted(&list))), None);
        assert_eq!(source(&quoted(&dir.path().join("missing.png"))), None);

        assert!(dropped(&quoted(&one)).is_some());
    }

    #[test]
    fn a_word_is_a_search_even_if_a_file_has_that_name() {
        // The tests run in the package directory, which has one.
        assert!(Path::new("Cargo.toml").is_file());
        assert!(source("Cargo.toml").is_some());
        assert_eq!(dropped("Cargo.toml"), None);
        assert_eq!(dropped("github"), None);
        assert_eq!(dropped(""), None);
    }
}
