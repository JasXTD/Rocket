//! Release notes as GitHub formats them, as text only: headings, lists, bold, italic,
//! strikethrough, code and links. Nothing is loaded or opened: images show their
//! words, HTML comments are left out and a link shows its words in the accent colour.
use super::*;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Block {
    Heading(u8, String),
    /// A list item: how deep it is nested and its number in a numbered list.
    Item { depth: u8, number: Option<u32>, text: String },
    Paragraph(String),
    Code(String),
    Rule,
}

/// The notes' blocks. Lines inside a paragraph keep their breaks, as GitHub shows
/// them; an item's indented lines continue the item.
pub(super) fn blocks(source: &str) -> Vec<Block> {
    let mut out = Vec::new();
    let mut code: Option<String> = None;
    let mut comment = false;
    // The last paragraph or item takes the next line.
    let mut open = false;
    for raw in source.lines() {
        let line = raw.trim_end();
        let trimmed = line.trim_start();
        if let Some(text) = &mut code {
            if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
                out.push(Block::Code(std::mem::take(text)));
                code = None;
            } else {
                if !text.is_empty() {
                    text.push('\n');
                }
                text.push_str(line);
            }
            continue;
        }
        if comment || trimmed.starts_with("<!--") {
            comment = !trimmed.contains("-->");
            open = false;
            continue;
        }
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            code = Some(String::new());
            open = false;
            continue;
        }
        if trimmed.is_empty() {
            open = false;
            continue;
        }
        if let Some((level, text)) = heading(trimmed) {
            out.push(Block::Heading(level, text.into()));
            open = false;
            continue;
        }
        if rule(trimmed) {
            out.push(Block::Rule);
            open = false;
            continue;
        }
        let indent = line[..line.len() - trimmed.len()].chars().map(|c| if c == '\t' { 4 } else { 1 }).sum::<usize>();
        if let Some((number, text)) = item(trimmed) {
            out.push(Block::Item { depth: (indent / 2).min(4) as u8, number, text: text.into() });
            open = true;
            continue;
        }
        if open {
            match out.last_mut() {
                Some(Block::Item { text, .. }) if indent > 0 => {
                    text.push(' ');
                    text.push_str(trimmed);
                    continue;
                }
                Some(Block::Paragraph(text)) => {
                    text.push('\n');
                    text.push_str(trimmed);
                    continue;
                }
                _ => {}
            }
        }
        out.push(Block::Paragraph(trimmed.into()));
        open = true;
    }
    if let Some(text) = code {
        out.push(Block::Code(text));
    }
    out
}

/// "## What's new" as (2, "What's new").
fn heading(line: &str) -> Option<(u8, &str)> {
    let level = line.bytes().take_while(|b| *b == b'#').count();
    let rest = &line[level..];
    if !(1..=6).contains(&level) || !(rest.is_empty() || rest.starts_with(' ')) {
        return None;
    }
    let text = rest.trim().trim_end_matches('#').trim_end();
    Some((level as u8, text))
}

/// "---", "***" or "___", spaces allowed.
fn rule(line: &str) -> bool {
    let marks: Vec<char> = line.chars().filter(|c| !c.is_whitespace()).collect();
    marks.len() >= 3 && ['-', '*', '_'].contains(&marks[0]) && marks.iter().all(|c| *c == marks[0])
}

/// "- text", "* text", "+ text" or "12. text" as (number, text).
fn item(line: &str) -> Option<(Option<u32>, &str)> {
    for mark in ["- ", "* ", "+ "] {
        if let Some(text) = line.strip_prefix(mark) {
            return Some((None, text.trim_start()));
        }
    }
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    let rest = &line[digits..];
    if (1..=9).contains(&digits) && (rest.starts_with(". ") || rest.starts_with(") ")) {
        return Some((line[..digits].parse().ok(), rest[2..].trim_start()));
    }
    None
}

/// One run of text and how it looks.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Span {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
    pub link: bool,
}

/// The spans of one line of Markdown. A link keeps only its words. Every search for a
/// closing mark is one look-up in a table made in a pass over the line, so a line costs
/// time in proportion to its length, also when it is full of unmatched marks.
pub(super) fn spans(text: &str) -> Vec<Span> {
    let chars: Vec<char> = text.chars().collect();
    let n = chars.len();
    // table[i]: the first position at or after i where `is` holds, else n.
    let table = |is: &dyn Fn(usize) -> bool| {
        let mut next = vec![n; n + 1];
        for i in (0..n).rev() {
            next[i] = if is(i) { i } else { next[i + 1] };
        }
        next
    };
    let one = |c: char| table(&|i| chars[i] == c);
    let two = |c: char| table(&|i| chars[i] == c && chars.get(i + 1) == Some(&c));
    let (tick, close, paren, angle, star) = (one('`'), one(']'), one(')'), one('>'), one('*'));
    let (stars, unders, tildes) = (two('*'), two('_'), two('~'));
    let at = |next: &[usize], from: usize| next.get(from).copied().filter(|&j| j < n);
    let starts = |i: usize, s: &str| s.chars().enumerate().all(|(k, c)| chars.get(i + k) == Some(&c));
    let mut out: Vec<Span> = Vec::new();
    let (mut bold, mut italic, mut strike) = (false, false, false);
    let mut plain = String::new();
    let flush = |out: &mut Vec<Span>, plain: &mut String, bold, italic, strike| {
        if !plain.is_empty() {
            out.push(Span { text: std::mem::take(plain), bold, italic, strike, code: false, link: false });
        }
    };
    let mut i = 0;
    while i < n {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        let before = i.checked_sub(1).map(|j| chars[j]);
        if c == '\\' && next.is_some_and(|n| n.is_ascii_punctuation()) {
            plain.push(next.unwrap_or_default());
            i += 2;
            continue;
        }
        if c == '`'
            && let Some(end) = at(&tick, i + 1)
        {
            flush(&mut out, &mut plain, bold, italic, strike);
            out.push(Span { text: chars[i + 1..end].iter().collect(), bold, italic, strike, code: true, link: false });
            i = end + 1;
            continue;
        }
        // Emphasis of "**" or "__". "__" opens only before a word and closes only after
        // one, so names like snake__case stay as written.
        let after = chars.get(i + 2).copied();
        let under = c == '_'
            && next == Some('_')
            && if bold { !after.is_some_and(char::is_alphanumeric) } else { !before.is_some_and(char::is_alphanumeric) };
        if (c == '*' && next == Some('*')) || under {
            let closes = if c == '*' { &stars } else { &unders };
            if bold || at(closes, i + 2).is_some() {
                flush(&mut out, &mut plain, bold, italic, strike);
                bold = !bold;
            } else {
                plain.push(c);
                plain.push(c);
            }
            i += 2;
            continue;
        }
        if c == '~' && next == Some('~') && (strike || at(&tildes, i + 2).is_some()) {
            flush(&mut out, &mut plain, bold, italic, strike);
            strike = !strike;
            i += 2;
            continue;
        }
        if c == '*' && (italic || (next.is_some_and(|n| !n.is_whitespace()) && at(&star, i + 1).is_some())) {
            flush(&mut out, &mut plain, bold, italic, strike);
            italic = !italic;
            i += 1;
            continue;
        }
        // [words](address) and ![words](address): the words only. The words end at the
        // first "]", and the address must follow it at once.
        let image = c == '!' && next == Some('[');
        let start = if image { i + 1 } else { i };
        if chars[start] == '['
            && let Some(end_words) = at(&close, start + 1)
            && chars.get(end_words + 1) == Some(&'(')
            && let Some(end) = at(&paren, end_words + 2)
        {
            flush(&mut out, &mut plain, bold, italic, strike);
            let words: String = chars[start + 1..end_words].iter().collect();
            out.push(Span { text: words, bold, italic, strike, code: false, link: !image });
            i = end + 1;
            continue;
        }
        // <https://…> and a bare address.
        if c == '<'
            && (starts(i, "<http://") || starts(i, "<https://"))
            && let Some(end) = at(&angle, i + 1)
        {
            flush(&mut out, &mut plain, bold, italic, strike);
            out.push(Span { text: chars[i + 1..end].iter().collect(), bold, italic, strike, code: false, link: true });
            i = end + 1;
            continue;
        }
        if (starts(i, "https://") || starts(i, "http://")) && !before.is_some_and(char::is_alphanumeric) {
            flush(&mut out, &mut plain, bold, italic, strike);
            let mut end = i;
            while end < n && !chars[end].is_whitespace() && chars[end] != '<' {
                end += 1;
            }
            // A sentence's last mark is not part of the address.
            while end > i && matches!(chars[end - 1], '.' | ',' | ')' | ';' | ':' | '!' | '?') {
                end -= 1;
            }
            out.push(Span { text: chars[i..end].iter().collect(), bold, italic, strike, code: false, link: true });
            i = end;
            continue;
        }
        plain.push(c);
        i += 1;
    }
    flush(&mut out, &mut plain, bold, italic, strike);
    out
}

/// A block as it is drawn: its text already split into spans.
enum Shown {
    Heading(u8, Vec<Span>),
    Item { depth: u8, number: Option<u32>, spans: Vec<Span> },
    Paragraph(Vec<Span>),
    Code(String),
    Rule,
}

/// Notes are parsed once while they show, not in every frame.
#[derive(Default)]
struct Parser;
impl cache::ComputerMut<&str, Arc<Vec<Shown>>> for Parser {
    fn compute(&mut self, source: &str) -> Arc<Vec<Shown>> {
        Arc::new(
            blocks(source)
                .into_iter()
                .map(|block| match block {
                    Block::Heading(level, text) => Shown::Heading(level, spans(&text)),
                    Block::Item { depth, number, text } => Shown::Item { depth, number, spans: spans(&text) },
                    Block::Paragraph(text) => Shown::Paragraph(spans(&text)),
                    Block::Code(text) => Shown::Code(text),
                    Block::Rule => Shown::Rule,
                })
                .collect(),
        )
    }
}
type Parsed = cache::FrameCache<Arc<Vec<Shown>>, Parser>;

/// Spans laid out at `size` points.
fn job(spans: &[Span], size: f32, color: Color32, strong: bool) -> text::LayoutJob {
    let mut job = text::LayoutJob::default();
    for span in spans {
        let font = if span.code {
            FontId::monospace(size - 1.0)
        } else if span.bold || strong {
            semibold(size)
        } else {
            FontId::proportional(size)
        };
        let mut format = TextFormat::simple(font, if span.link { ACCENT_TEXT() } else { color });
        format.italics = span.italic;
        if span.strike {
            format.strikethrough = Stroke::new(1.0, color);
        }
        if span.code {
            format.background = RAISED();
        }
        job.append(&span.text, 0.0, format);
    }
    job
}

/// The notes, formatted, at `size` points.
pub(super) fn show(ui: &mut Ui, source: &str, size: f32) {
    let shown = ui.ctx().memory_mut(|mem| mem.caches.cache::<Parsed>().get(source).clone());
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 5.0;
        for block in shown.iter() {
            match block {
                Shown::Heading(level, spans) => {
                    ui.add_space(3.0);
                    let grow = match level {
                        1 => 3.0,
                        2 => 1.5,
                        _ => 0.5,
                    };
                    ui.add(Label::new(job(spans, size + grow, TEXT(), true)).wrap());
                }
                Shown::Paragraph(spans) => {
                    ui.add(Label::new(job(spans, size, TEXT_SOFT(), false)).wrap());
                }
                Shown::Item { depth, number, spans } => {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 7.0;
                        ui.add_space(4.0 + f32::from(*depth) * 16.0);
                        match number {
                            Some(n) => ui.label(RichText::new(format!("{n}.")).size(size).color(HINT())),
                            None => ui.label(RichText::new("•").size(size).color(BLUE())),
                        };
                        ui.add(Label::new(job(spans, size, TEXT_SOFT(), false)).wrap());
                    });
                }
                Shown::Code(text) => {
                    Frame::new()
                        .fill(RAISED())
                        .corner_radius(6)
                        .inner_margin(Margin::symmetric(10, 8))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.add(Label::new(RichText::new(text).monospace().size(size - 1.0)).wrap());
                        });
                }
                Shown::Rule => {
                    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 9.0), Sense::hover());
                    ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(1.0, HAIRLINE()));
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn github_generated_notes_read_as_blocks() {
        let notes = "<!-- Release notes generated using configuration in .github/release.yml at main -->\n\n\
            ## What's Changed\n\
            * Add settings loader by @mchen in https://github.com/team/sample/pull/12\n\
            * Retry sign-in\n  after a timeout\n\n\
            1. First\n2) Second\n\n\
            ---\n\
            **Full Changelog**: https://github.com/team/sample/compare/v1.3.1...v1.4.0\n\
            Second line\n\n\
            ```\nlet a = 1;\n\n```\n\
            # Title #\n#NotAHeading";
        assert_eq!(
            blocks(notes),
            vec![
                Block::Heading(2, "What's Changed".into()),
                Block::Item { depth: 0, number: None, text: "Add settings loader by @mchen in https://github.com/team/sample/pull/12".into() },
                Block::Item { depth: 0, number: None, text: "Retry sign-in after a timeout".into() },
                Block::Item { depth: 0, number: Some(1), text: "First".into() },
                Block::Item { depth: 0, number: Some(2), text: "Second".into() },
                Block::Rule,
                Block::Paragraph("**Full Changelog**: https://github.com/team/sample/compare/v1.3.1...v1.4.0\nSecond line".into()),
                Block::Code("let a = 1;\n".into()),
                Block::Heading(1, "Title".into()),
                Block::Paragraph("#NotAHeading".into()),
            ]
        );
        // A comment over several lines, and a fence left open, still end.
        assert_eq!(blocks("<!-- a\nb -->\ntext\n```\ncode"), vec![Block::Paragraph("text".into()), Block::Code("code".into())]);
        assert_eq!(blocks("  - nested\n- top"), vec![
            Block::Item { depth: 1, number: None, text: "nested".into() },
            Block::Item { depth: 0, number: None, text: "top".into() },
        ]);
    }

    #[test]
    fn spans_keep_words_and_drop_addresses_of_links() {
        let shown = |text: &str| spans(text).into_iter().map(|s| {
            let marks = [(s.bold, "b"), (s.italic, "i"), (s.strike, "s"), (s.code, "c"), (s.link, "l")];
            format!("{}{}", marks.iter().filter(|(on, _)| *on).map(|(_, m)| *m).collect::<String>(), s.text)
        }).collect::<Vec<_>>();
        assert_eq!(shown("**Full Changelog**: v1...v2"), ["bFull Changelog", ": v1...v2"]);
        assert_eq!(shown("Use `cargo test` and *care*"), ["Use ", "ccargo test", " and ", "icare"]);
        assert_eq!(shown("See [the docs](https://example.invalid/x) now"), ["See ", "lthe docs", " now"]);
        assert_eq!(shown("![diagram](https://example.invalid/a.png)"), ["diagram"]);
        assert_eq!(shown("in https://github.com/team/sample/pull/12."), ["in ", "lhttps://github.com/team/sample/pull/12", "."]);
        assert_eq!(shown("<https://example.invalid>"), ["lhttps://example.invalid"]);
        assert_eq!(shown("~~old~~ new"), ["sold", " new"]);
        // Names with underscores and lone marks stay as written.
        assert_eq!(shown("snake__case_name and 2 * 3"), ["snake__case_name and 2 * 3"]);
        assert_eq!(shown("a \\*literal\\* star"), ["a *literal* star"]);
        assert_eq!(shown("**unclosed"), ["**unclosed"]);
        // A word in brackets before a link stays text: a link's words end at the first "]".
        assert_eq!(shown("[ui] Fix X ([#123](https://example.invalid/1))"), ["[ui] Fix X (", "l#123", ")"]);
        assert_eq!(shown("[a] (b) [c](d)"), ["[a] (b) ", "lc"]);
    }

    #[test]
    fn a_long_body_of_unmatched_marks_parses_in_proportion_to_its_length() {
        // GitHub accepts 125,000 characters of notes. Looking ahead from every mark for one
        // that closes it would take billions of steps here; each look-up is one step now.
        let marks = "[<!(".repeat(31_250);
        let started = std::time::Instant::now();
        let spans = spans(&marks);
        assert_eq!(spans.iter().map(|s| s.text.chars().count()).sum::<usize>(), marks.chars().count(), "every mark stays as text");
        let lines = "- [core] Fix a thing\n".repeat(6_000);
        assert_eq!(blocks(&lines).len(), 6_000);
        assert!(started.elapsed() < std::time::Duration::from_secs(5), "{:?}", started.elapsed());
    }
}
