//! Measuring, trimming, wrapping, and cleaning text for a terminal.

use std::borrow::Cow;

use ratatui::buffer::CellWidth;
use unicode_segmentation::UnicodeSegmentation;

/// How many cells `text` occupies, by the same rules as it is drawn by.
pub fn width(text: &str) -> usize {
    text.graphemes(true)
        .filter(|g| !g.contains(char::is_control))
        .map(|g| usize::from(g.cell_width()))
        .sum()
}

/// Drops whatever a terminal would act on rather than display.
///
/// Issuer and account names arrive in QR codes and URIs that somebody else
/// wrote. Printed as they come, an escape sequence in one would be obeyed by
/// the terminal, and something invisible could make one name look like another.
pub fn clean(text: &str) -> Cow<'_, str> {
    if !text.chars().any(is_unprintable) {
        return Cow::Borrowed(text);
    }
    Cow::Owned(
        text.chars()
            .filter_map(|c| match c {
                '\t' | '\n' | '\r' => Some(' '),
                c if is_unprintable(c) => None,
                c => Some(c),
            })
            .collect(),
    )
}

/// Joiners are left alone, since Persian and many emoji come apart without.
fn is_unprintable(c: char) -> bool {
    c.is_control()
        || matches!(c,
            // Changes of direction, and separators.
            '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{2028}'..='\u{202E}'
            | '\u{2066}'..='\u{2069}'
            // Things without any width.
            | '\u{00AD}' | '\u{034F}' | '\u{180E}' | '\u{200B}' | '\u{2060}'..='\u{2065}'
            | '\u{206A}'..='\u{206F}' | '\u{FEFF}' | '\u{FFF9}'..='\u{FFFB}'
            | '\u{1D173}'..='\u{1D17A}' | '\u{E0000}'..='\u{E0FFF}'
            // Letters that are blank.
            | '\u{115F}' | '\u{1160}' | '\u{3164}' | '\u{FFA0}')
}

/// Shortens `text` to `max` cells, ending in an ellipsis if anything was cut.
pub fn fit(text: &str, max: usize) -> Cow<'_, str> {
    if width(text) <= max {
        return Cow::Borrowed(text);
    }
    if max == 0 {
        return Cow::Borrowed("");
    }
    let mut out = String::new();
    let mut used = 0;
    for grapheme in text.graphemes(true) {
        let cells = width(grapheme);
        if used + cells > max - 1 {
            break;
        }
        out.push_str(grapheme);
        used += cells;
    }
    out.truncate(out.trim_end().len());
    out.push('…');
    Cow::Owned(out)
}

/// Like [`fit`], but keeps the end.
pub fn fit_end(text: &str, max: usize) -> Cow<'_, str> {
    let mut left = width(text);
    if left <= max {
        return Cow::Borrowed(text);
    }
    if max == 0 {
        return Cow::Borrowed("");
    }
    let mut graphemes = text.graphemes(true);
    while left > max - 1 {
        left -= graphemes.next().map_or(left, width);
    }
    Cow::Owned(format!("…{}", graphemes.as_str().trim_start()))
}

/// Like [`fit`], but cuts wherever that leaves the bytes from `from` to `to`
/// in view.
pub fn fit_around(text: &str, from: usize, to: usize, max: usize) -> Cow<'_, str> {
    if width(text) <= max || width(&text[..to]) < max {
        return fit(text, max);
    }
    let rest = &text[from..];
    if width(rest) < max {
        return fit_end(text, max);
    }
    Cow::Owned(format!("…{}", fit(rest, max.saturating_sub(1))))
}

/// Starts a message the way a sentence starts. Names, paths, and things to be
/// typed stay as they are.
pub fn sentence(message: &str) -> Cow<'_, str> {
    let word = message.split_whitespace().next().unwrap_or_default();
    let word = word.trim_end_matches([',', ':', '.']);
    let is_ordinary = |b: u8| b.is_ascii_lowercase() || b == b'\'';
    if !message.starts_with(word) || word.is_empty() || !word.bytes().all(is_ordinary) {
        return Cow::Borrowed(message);
    }
    let (first, rest) = message.split_at(1);
    Cow::Owned(first.to_ascii_uppercase() + rest)
}

/// Four characters at a time, which is how sites print keys and how people
/// copy them out by hand.
pub fn in_fours(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 5 / 4 + 1);
    for (index, c) in text.chars().enumerate() {
        if index > 0 && index % 4 == 0 {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

/// Breaks `text` into lines of at most `max` cells.
///
/// Latin text breaks at spaces, and Japanese where one phrase ends and the
/// next begins. Chinese may break between any two characters, except where
/// that would strand punctuation at the wrong end of a line; but it does not
/// say where its words end, so it rather breaks after a mark that is close.
///
/// An item of a list stays behind the mark, or the space, that it begins with.
pub fn wrap(text: &str, max: usize) -> Vec<String> {
    let max = max.max(2);
    let rewrap = |paragraph| {
        let (lead, words) = match split_lead(paragraph) {
            (lead, words) if width(lead) + 2 <= max => (lead, words),
            _ => ("", paragraph),
        };
        let indent = width(lead);
        let max = max - indent;
        let pieces = pieces(words).into_iter();
        let pieces: Vec<&str> = pieces.flat_map(|piece| cut(piece, max)).collect();
        let (full, gentle) = (fill(&pieces, max, false), fill(&pieces, max, true));
        let mut lines = if gentle.len() == full.len() {
            gentle
        } else {
            full
        };
        lines[0].insert_str(0, lead);
        for line in &mut lines[1..] {
            line.insert_str(0, &" ".repeat(indent));
        }
        lines
    };
    text.split('\n').flat_map(rewrap).collect()
}

/// Takes apart what an item of a list begins with and what it says.
fn split_lead(paragraph: &str) -> (&str, &str) {
    let words = paragraph.trim_start_matches(' ');
    let words = words.strip_prefix("· ").unwrap_or(words);
    if words.is_empty() {
        return ("", paragraph);
    }
    paragraph.split_at(paragraph.len() - words.len())
}

/// Something longer than a whole line — a command, or a path — is best cut
/// after a space, then after a slash, and wherever the line ends if that is not
/// enough.
fn cut(piece: &str, max: usize) -> Vec<&str> {
    let words = piece.trim_end();
    if width(words) <= max {
        return vec![piece];
    }
    let marks: &[char] = if words.contains(' ') {
        &[' ']
    } else {
        &['/', '\\']
    };
    let parts: Vec<&str> = piece.split_inclusive(marks).collect();
    match parts.len() {
        1 => piece.graphemes(true).collect(),
        _ => parts.into_iter().flat_map(|part| cut(part, max)).collect(),
    }
}

/// Puts as much on every line as goes there. If `gentle`, a line that would
/// end in the middle of a word ends earlier, unless that is much earlier.
fn fill(pieces: &[&str], max: usize, gentle: bool) -> Vec<String> {
    let mut lines = Vec::new();
    let mut start = 0;
    while start < pieces.len() {
        let mut end = start + 1;
        let mut used = width(pieces[start]);
        while end < pieces.len() && used + width(pieces[end].trim_end()) <= max {
            used += width(pieces[end]);
            end += 1;
        }
        let may_divide = |at: usize| {
            let (before, after) = (pieces[at - 1], pieces[at]);
            before.ends_with(is_chinese) && after.starts_with(is_chinese)
        };
        if gentle && end < pieces.len() && may_divide(end) {
            let mut left = 0;
            let is_close = |at: &usize| {
                left += width(pieces[*at]);
                left * 4 <= max
            };
            let after_mark = |at: &usize| pieces[at - 1].ends_with(MARKS);
            let mut earlier = (start + 1..end).rev().take_while(is_close);
            end = earlier.find(after_mark).unwrap_or(end);
        }
        lines.push(pieces[start..end].concat().trim_end().to_string());
        start = end;
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

/// Like [`wrap`], but in slightly narrower lines where that keeps a paragraph
/// from ending in a line with next to nothing on it.
pub fn wrap_prose(text: &str, max: usize) -> Vec<String> {
    let has_orphan = |lines: &[String]| match lines {
        [_, .., last] => width(last) * 4 < max,
        _ => false,
    };
    let rewrap = |paragraph: &str| {
        let lines = wrap(paragraph, max);
        if !has_orphan(&lines) {
            return lines;
        }
        (widest_piece(paragraph).max(max * 2 / 3)..max)
            .rev()
            .map(|narrower| wrap(paragraph, narrower))
            .take_while(|narrower| narrower.len() == lines.len())
            .find(|narrower| !has_orphan(narrower))
            .unwrap_or(lines)
    };
    text.split('\n').flat_map(rewrap).collect()
}

/// Like [`wrap`], but in lines of about the same length, for centring.
pub fn wrap_balanced(text: &str, max: usize) -> Vec<String> {
    let lines = wrap(text, max);
    let widest = text.split('\n').map(widest_piece).max().unwrap_or(0);
    (widest.max(max / 3)..max)
        .map(|narrower| wrap(text, narrower))
        .find(|narrower| narrower.len() == lines.len())
        .unwrap_or(lines)
}

/// Lines any narrower than this would cut something that could stay whole.
fn widest_piece(paragraph: &str) -> usize {
    let (lead, words) = split_lead(paragraph);
    let pieces = pieces(words).into_iter();
    let widest = pieces.map(|p| width(p.trim_end())).max();
    width(lead) + widest.unwrap_or(0)
}

/// Splits a paragraph at every point where a line may end. What is quoted, a
/// command mostly, stays in one piece.
fn pieces(paragraph: &str) -> Vec<&str> {
    let graphemes: Vec<(usize, &str)> = paragraph.grapheme_indices(true).collect();
    let is_japanese = paragraph.contains(is_hiragana);
    let mut out = Vec::new();
    let mut start = 0;
    let mut quoted = false;
    let mut quotes_left = paragraph.matches(QUOTE).count();

    for pair in graphemes.windows(2) {
        let ((_, before), (at, after)) = (pair[0], pair[1]);
        if before == QUOTE {
            quotes_left -= 1;
            // One without a partner quotes nothing.
            quoted = !quoted && quotes_left > 0;
        }
        let holds_on = quoted || after == " " || leans(after);
        let breakable = if holds_on || (is_japanese && !ends_phrase(before, after)) {
            false
        } else if before == " " {
            true
        } else {
            (width(before) == 2 || width(after) == 2) && !closes(after) && !opens(before)
        };
        if breakable {
            out.push(&paragraph[start..at]);
            start = at;
        }
    }
    if start < paragraph.len() {
        out.push(&paragraph[start..]);
    }
    out
}

const QUOTE: &str = "`";

/// Marks that may not begin a line.
fn closes(grapheme: &str) -> bool {
    "，。、；：！？）」』】》〉〕…—～・,.;:!?)]}>%".contains(grapheme)
}

/// Letters that may not either, being no more than a change to the one before.
fn leans(grapheme: &str) -> bool {
    "ーぁぃぅぇぉっゃゅょゎァィゥェォッャュョヮヶ々".contains(grapheme)
}

/// Marks that may not end one.
fn opens(grapheme: &str) -> bool {
    "（「『【《〈〔([{<`".contains(grapheme)
}

/// Whether a phrase of Japanese ends between the two. It is written without
/// spaces, but what holds a sentence together — particles, endings — is in
/// hiragana, and comes last in its phrase.
fn ends_phrase(before: &str, after: &str) -> bool {
    if after.starts_with(is_hiragana) {
        return closes(before);
    }
    before == " " || before.starts_with(is_hiragana) || closes(before) || opens(after)
}

/// What the parts of a Chinese sentence end with.
const MARKS: [char; 7] = ['，', '。', '、', '；', '：', '！', '？'];

fn is_chinese(c: char) -> bool {
    matches!(c, '㐀'..='鿿')
}

fn is_hiragana(c: char) -> bool {
    matches!(c, 'ぁ'..='ゖ')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_matters_is_not_cut_off() {
        let name = "very.long.address.for.zoe@subdomain.example.com";
        for word in ["very", "for", "zoe", "subdomain", "com"] {
            let from = name.find(word).unwrap();
            for max in [14, 20, 30, 60] {
                let shown = fit_around(name, from, from + word.len(), max);
                assert!(shown.contains(word), "{word} in {max}: {shown}");
                assert!(width(&shown) <= max, "{word} in {max}: {shown}");
            }
        }
        assert_eq!(fit_around(name, 0, 4, 12), fit(name, 12));
    }

    #[test]
    fn a_sentence_starts_like_one() {
        for (message, expected) in [
            ("nothing is ticked", "Nothing is ticked"),
            ("usage: /config <value>", "Usage: /config <value>"),
            ("couldn't be read", "Couldn't be read"),
            // Not words.
            ("neko-auth was here", "neko-auth was here"),
            ("otpauth://totp/x is odd", "otpauth://totp/x is odd"),
            ("zoe@example.com", "zoe@example.com"),
            ("~/list.txt is empty", "~/list.txt is empty"),
            ("`github` is taken", "`github` is taken"),
            ("已複製", "已複製"),
            ("", ""),
        ] {
            assert_eq!(sentence(message), expected);
        }
    }

    #[test]
    fn wide_characters_take_two_cells() {
        assert_eq!(width("abc"), 3);
        assert_eq!(width("公司"), 4);
        assert_eq!(width("楽天市場"), 8);
        assert_eq!(width("cafe\u{301}"), 4);
        // Half-width voicing marks have a cell of their own.
        assert_eq!(width("ﾊﾟｽﾜｰﾄﾞ"), 7);
    }

    #[test]
    fn a_line_of_chinese_ends_after_a_mark_if_one_is_close() {
        let text = "兩者都不會存在任何地方，也無法重設。忘了其中一個，保險庫就永遠打不開。";
        assert_eq!(
            wrap(text, 58),
            [
                "兩者都不會存在任何地方，也無法重設。忘了其中一個，",
                "保險庫就永遠打不開。"
            ]
        );
        // Not if it is far off, and not at the cost of another line.
        assert_eq!(
            wrap("好，這一行很長而且沒有任何標點", 20)[0],
            "好，這一行很長而且沒"
        );
        assert_eq!(wrap("一二三四，五六七八九十甲乙丙丁戊己庚", 20).len(), 2);
        for max in 2..70 {
            let whole: String = wrap(text, max).concat();
            assert_eq!(whole, text, "{max}");
        }
    }

    #[test]
    fn a_hostile_name_cannot_reach_the_terminal_intact() {
        assert_eq!(clean("GitHub"), "GitHub");
        // Clears the screen, sets the title, rings the bell.
        assert_eq!(clean("Git\x1b[2JHub\x07"), "Git[2JHub");
        assert_eq!(clean("a\u{9b}31mb"), "a31mb");
        // Reverses the rest of the line.
        assert_eq!(clean("Bank\u{202E}moc.live"), "Bankmoc.live");
        assert_eq!(clean("two\nlines"), "two lines");
        // Looks exactly like GitHub, and is not.
        assert_eq!(clean("Git\u{200B}H\u{2060}ub\u{E0041}"), "GitHub");
        assert_eq!(clean("👩\u{200D}💻"), "👩\u{200D}💻");
    }

    #[test]
    fn trimming_counts_cells_not_characters() {
        assert_eq!(fit("GitHub", 6), "GitHub");
        assert_eq!(fit("GitHub", 5), "GitH…");
        assert_eq!(fit("公司內部系統", 7), "公司內…");
        // Half of a wide character is never drawn.
        assert_eq!(fit("公司內部系統", 6), "公司…");
        assert_eq!(fit("ab cd", 4), "ab…");
        assert_eq!(fit("anything", 0), "");

        assert_eq!(fit_end("GitHub", 6), "GitHub");
        assert_eq!(fit_end("GitHub", 5), "…tHub");
        assert_eq!(fit_end("公司內部系統", 6), "…系統");
        assert_eq!(fit_end("ab cd", 4), "…cd");
        assert_eq!(fit_end("anything", 0), "");
    }

    #[test]
    fn keys_are_spaced_for_reading() {
        assert_eq!(in_fours("GEZDGNBVGY"), "GEZD GNBV GY");
        assert_eq!(in_fours("GEZD"), "GEZD");
        assert_eq!(in_fours(""), "");
        // And still mean the same thing when typed back in.
        let spaced = in_fours("GEZDGNBVGY3TQOJQ");
        assert!(crate::otp::uri::decode_base32(&spaced).is_ok());
    }

    #[test]
    fn latin_text_wraps_at_spaces() {
        assert_eq!(wrap("the quick brown fox", 10), ["the quick", "brown fox"]);
        assert_eq!(wrap("a\nb", 10), ["a", "b"]);
        assert_eq!(wrap("", 10), [""]);
    }

    #[test]
    fn an_item_of_a_list_stays_behind_its_mark() {
        assert_eq!(wrap("· the quick brown", 11), ["· the quick", "  brown"]);
        assert_eq!(wrap("  AWS (root)", 9), ["  AWS", "  (root)"]);
        assert_eq!(wrap("· 一二三四五", 8), ["· 一二三", "  四五"]);
        // Only the first line of a paragraph is an item.
        assert_eq!(wrap("a:\n  b\nc", 10), ["a:", "  b", "c"]);
        // Never at the cost of having no room for what it says.
        assert_eq!(wrap("    ab", 4), ["    ", "ab"].map(str::trim_end));
        assert_eq!(wrap("   ", 10), [""]);
        for max in 2..30 {
            for line in wrap("  · neko-auth@example.com 很長的名字", max) {
                assert!(width(&line) <= max, "{max}: `{line}`");
            }
        }
    }

    #[test]
    fn chinese_wraps_anywhere_but_before_punctuation() {
        assert_eq!(wrap("一二三四五六", 6), ["一二三", "四五六"]);
        // Breaking after 三 would start the next line with a comma.
        assert_eq!(wrap("一二三，四五", 6), ["一二", "三，四", "五"]);
        assert_eq!(wrap("一二（三四）", 6), ["一二", "（三", "四）"]);
    }

    #[test]
    fn japanese_wraps_between_phrases() {
        assert_eq!(
            wrap("古い複製に差し替えられた可能性があります。", 24),
            ["古い複製に差し替えられた", "可能性があります。"]
        );
        // A particle stays with what it belongs to.
        assert_eq!(
            wrap("`neko-auth doctor` を実行してください", 24),
            ["`neko-auth doctor` を", "実行してください"]
        );
        assert_eq!(wrap("画面・ログを見る", 8), ["画面・", "ログを", "見る"]);
        // What is longer than the line has to be cut all the same.
        assert_eq!(wrap("ダウンロードを", 8), ["ダウンロ", "ードを"]);
    }

    #[test]
    fn a_line_does_not_begin_with_half_a_sound() {
        assert_eq!(wrap("サーバー", 6), ["サー", "バー"]);
        assert_eq!(wrap("キャッシュ", 8), ["キャッ", "シュ"]);
    }

    #[test]
    fn a_paragraph_does_not_end_in_a_scrap() {
        assert_eq!(wrap("一二三四五六七八九", 16), ["一二三四五六七八", "九"]);
        assert_eq!(
            wrap_prose("一二三四五六七八九", 16),
            ["一二三四五六七", "八九"]
        );
        assert_eq!(wrap_prose("a\nb", 16), ["a", "b"]);
        assert_eq!(
            wrap_balanced("一二三四五六七八九", 16),
            ["一二三四五", "六七八九"]
        );
        assert_eq!(wrap_balanced("short", 16), ["short"]);
    }

    #[test]
    fn a_command_is_not_taken_apart_without_need() {
        let text = "use `neko-auth get <帳號>` for that";
        assert_eq!(wrap(text, 26), ["use `neko-auth get <帳號>`", "for that"]);
        assert_eq!(
            wrap(text, 22),
            ["use", "`neko-auth get <帳號>`", "for that"]
        );
        assert_eq!(wrap(text, 14)[..2], ["use `neko-auth", "get <帳號>`"]);
        // A mark on its own does not hold the rest together.
        assert_eq!(wrap("it`s one two", 8), ["it`s one", "two"]);
    }

    #[test]
    fn something_longer_than_a_line_is_cut() {
        assert_eq!(wrap("abcdefgh", 6), ["abcdef", "gh"]);
        assert_eq!(wrap("/a/very/long/path", 9), ["/a/very/", "long/path"]);
        assert_eq!(
            wrap("in /a/verylongname", 8),
            ["in /a/ve", "rylongna", "me"]
        );
    }

    #[test]
    fn evening_lines_out_does_not_cut_a_path() {
        // Ending in a scrap is the lesser evil here.
        assert_eq!(
            wrap_prose("/data/vault.db 沒有", 17),
            ["/data/vault.db 沒", "有"]
        );
        assert_eq!(
            wrap_prose("/data/vault.db 沒", 14),
            ["/data/vault.db", "沒"]
        );
        assert_eq!(
            wrap_balanced("/data/vault.db a", 15),
            ["/data/vault.db", "a"]
        );
    }

    #[test]
    fn no_wrapped_line_is_ever_too_wide() {
        let text = "把 otpauth:// 連結貼上，或輸入網站給你的 Base32 金鑰（不會顯示）。The quick brown fox.";
        for max in 2..60 {
            for line in wrap(text, max) {
                assert!(width(&line) <= max, "{max}: `{line}` is {}", width(&line));
            }
        }
    }
}
