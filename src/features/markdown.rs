// Markdown preview (View > Markdown Preview, Ctrl+Shift+M): the pure part.
//
// `render` turns the text of a tab into what the preview control shows: the
// text without its Markdown marks, plus the formatting to apply to it
// (character runs, paragraph kinds, links), every position in RichEdit
// units (UTF-16 code units, one unit per paragraph end). The window side
// (`ui::editor::markdown_preview`) applies it to a read-only RichEdit laid
// over the editor; the tab's own text is never touched.
//
// The subset (no dependency, deliberately small, see SPEC §11.3a):
//   * ATX headings `#` to `######` and setext `===` / `---` (the rules of
//     `features::outline`, which Go to Heading uses);
//   * `**bold**` / `__bold__`, `*italic*` / `_italic_` (an `_` inside a word
//     is a letter: `file_name` stays as it is), `` `code` ``;
//   * fenced code blocks (```), verbatim; an unclosed fence runs to the end;
//   * `>` quotes (nested `>>`), `-` / `*` / `+` / `•` bullets and `1.` /
//     `1)` numbered items (2 spaces of indentation per level), `[ ]` / `[x]`
//     checkboxes;
//   * links `[text](http...)`, `<http...>` and bare `http://` / `https://`
//     URLs; a link to anything other than http(s) stays as plain text;
//   * horizontal rules (`---`, `***`, `___`, spaced or not).
// Everything else is shown as it is written. One line of the tab is one
// paragraph of the preview (lines are not joined: notes are line-based);
// a form feed ends a line, as RichEdit shows it (`features::text_lines`).
//
// Bounded work: the text is refused above `MAX_SOURCE_BYTES`, the result
// above `MAX_RUNS` formatting runs or `MAX_LINKS` links, and the inline scan
// never searches twice
// for a closing mark it already failed to find (linear on hostile input).
// The output holds note text: it is wiped when dropped.

use zeroize::Zeroize;

/// Largest text the preview renders, in UTF-8 bytes.
pub const MAX_SOURCE_BYTES: usize = 512 * 1024;
/// Most formatting runs (character spans + paragraphs) the preview applies.
pub const MAX_RUNS: usize = 50_000;
/// Most links: each is marked clickable by its own RichEdit call (about
/// 0.35 ms each on a large preview, measured), the rest of the formatting
/// in one RTF load.
pub const MAX_LINKS: usize = 1000;
/// Paragraph end in the rendered text (RichEdit's own, one position).
pub const PARAGRAPH_END: char = '\r';
/// Shown for a bullet item.
pub const BULLET: &str = "\u{2022} ";
/// Shown for an unchecked / checked checkbox.
pub const BOX_EMPTY: &str = "\u{2610} ";
pub const BOX_CHECKED: &str = "\u{2611} ";
/// A horizontal rule: this character, `RULE_WIDTH` times.
pub const RULE_CHAR: char = '\u{2500}';
pub const RULE_WIDTH: usize = 32;
/// Deepest nesting of emphasis, list or quote levels that is interpreted.
pub const MAX_DEPTH: usize = 8;

/// Character formatting of a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Style {
    Bold,
    Italic,
    /// Inline code and code blocks: monospace on a tinted background.
    Code,
    /// A clickable link (underlined, accent colour).
    Link,
    /// Heading text, level 1 to 6.
    Heading(u8),
    /// Secondary text: quotes, rules, list marks.
    Muted,
}

/// A character run: `start..end` in RichEdit positions of `Rendered::text`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
    pub style: Style,
}

/// What a paragraph is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Block {
    Text,
    Heading(u8),
    /// Quote nesting depth, 1 for `>`.
    Quote(u8),
    /// List nesting depth, 0 for an item without indentation.
    ListItem(u8),
    Code,
    Rule,
}

/// A paragraph: `start..end` (its end mark excluded) and its kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Para {
    pub start: usize,
    pub end: usize,
    pub block: Block,
}

/// A link: the shown text `start..end` and where it leads (http or https).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub start: usize,
    pub end: usize,
    pub url: String,
}

/// What the preview shows.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Rendered {
    /// Text without the Markdown marks, paragraphs ended by `PARAGRAPH_END`
    /// (none after the last one). No control character but the tab.
    pub text: String,
    pub spans: Vec<Span>,
    pub paras: Vec<Para>,
    pub links: Vec<Link>,
}

impl Drop for Link {
    fn drop(&mut self) {
        // A URL of the note.
        self.url.zeroize();
    }
}

impl Drop for Rendered {
    fn drop(&mut self) {
        self.text.zeroize();
    }
}

/// The URL of the link of `links` holding RichEdit position `pos`, if any
/// (a click in the preview).
pub fn link_at(links: &[Link], pos: usize) -> Option<&str> {
    links.iter().find(|l| l.start <= pos && pos < l.end).map(|l| l.url.as_str())
}

impl Rendered {
    /// Formatting runs the window applies (character spans + paragraphs).
    pub fn runs(&self) -> usize {
        self.spans.len() + self.paras.len()
    }
}

/// Why a text is not rendered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenderError {
    /// Longer than `MAX_SOURCE_BYTES`.
    TooLarge { bytes: usize },
    /// Would need more than `MAX_RUNS` formatting runs.
    TooManyRuns { runs: usize },
    /// Holds more than `MAX_LINKS` links.
    TooManyLinks { links: usize },
}

/// The preview of `source` (a tab's text, as the editor shows it).
pub fn render(source: &str) -> Result<Rendered, RenderError> {
    if source.len() > MAX_SOURCE_BYTES {
        return Err(RenderError::TooLarge { bytes: source.len() });
    }
    let lines: Vec<&str> =
        super::text_lines::line_ranges(source).into_iter().map(|(s, e)| &source[s..e]).collect();
    let mut out = Out::with_capacity(source.len());
    let mut in_fence = false;
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        i += 1;
        // A fence opens or closes a code block and shows nothing itself.
        if super::outline::is_fence(line) {
            in_fence = !in_fence;
            continue;
        }
        let start = out.begin_para();
        let block = if in_fence {
            out.push_str(line);
            out.span(start, Style::Code);
            Block::Code
        } else if let Some((level, title)) = super::outline::atx(line) {
            // A copy of the note's heading: wiped when dropped.
            let title = zeroize::Zeroizing::new(title);
            inline(&mut out, &title, 0);
            out.span(start, Style::Heading(level));
            Block::Heading(level)
        } else if let Some(level) = setext_heading(line, lines.get(i).copied()) {
            // The underline belongs to this heading.
            i += 1;
            inline(&mut out, line.trim(), 0);
            out.span(start, Style::Heading(level));
            Block::Heading(level)
        } else if is_rule(line) {
            out.push_str(&std::iter::repeat(RULE_CHAR).take(RULE_WIDTH).collect::<String>());
            out.span(start, Style::Muted);
            Block::Rule
        } else if let Some((depth, content)) = quote(line) {
            inline(&mut out, content, 0);
            out.span(start, Style::Muted);
            Block::Quote(depth)
        } else if let Some(item) = list_item(line) {
            out.push_str(&item.mark);
            inline(&mut out, item.content, 0);
            Block::ListItem(item.depth)
        } else {
            inline(&mut out, line, 0);
            Block::Text
        };
        out.end_para(start, block);
        let runs = out.spans.len() + out.paras.len();
        if runs > MAX_RUNS {
            return Err(RenderError::TooManyRuns { runs });
        }
        if out.links.len() > MAX_LINKS {
            return Err(RenderError::TooManyLinks { links: out.links.len() });
        }
    }
    if out.paras.is_empty() {
        // Only fences: one empty paragraph, as an empty tab.
        let start = out.begin_para();
        out.end_para(start, Block::Text);
    }
    Ok(out.finish())
}

// ---------------------------------------------------------------------
// Output
// ---------------------------------------------------------------------

/// The rendered text being built, with its length in RichEdit positions.
struct Out {
    text: String,
    units: usize,
    spans: Vec<Span>,
    paras: Vec<Para>,
    links: Vec<Link>,
}

impl Drop for Out {
    fn drop(&mut self) {
        // What a refused render built is wiped too (the links wipe
        // themselves).
        self.text.zeroize();
    }
}

impl Out {
    fn with_capacity(bytes: usize) -> Self {
        // Room for the marks that are added (bullets, rules): fewer
        // reallocations, fewer stray copies of the note.
        Out {
            text: String::with_capacity(bytes + bytes / 4 + 64),
            units: 0,
            spans: Vec::new(),
            paras: Vec::new(),
            links: Vec::new(),
        }
    }

    /// A character as shown: a control character other than tab would be
    /// a line break, a cut (NUL ends WM_SETTEXT) or an invisible mark.
    fn push_char(&mut self, c: char) {
        let c = if c != '\t' && c.is_control() { '\u{FFFD}' } else { c };
        self.text.push(c);
        self.units += c.len_utf16();
    }

    fn push_str(&mut self, s: &str) {
        for c in s.chars() {
            self.push_char(c);
        }
    }

    /// A run of `style` from `start` to here; nothing when empty.
    fn span(&mut self, start: usize, style: Style) {
        if start < self.units {
            self.spans.push(Span { start, end: self.units, style });
        }
    }

    /// The paragraph end before a new paragraph (not before the first);
    /// the position where it starts.
    fn begin_para(&mut self) -> usize {
        if !self.paras.is_empty() {
            self.text.push(PARAGRAPH_END);
            self.units += 1;
        }
        self.units
    }

    fn end_para(&mut self, start: usize, block: Block) {
        self.paras.push(Para { start, end: self.units, block });
    }

    fn finish(mut self) -> Rendered {
        Rendered {
            text: std::mem::take(&mut self.text),
            spans: std::mem::take(&mut self.spans),
            paras: std::mem::take(&mut self.paras),
            links: std::mem::take(&mut self.links),
        }
    }
}

// ---------------------------------------------------------------------
// Blocks
// ---------------------------------------------------------------------

/// Number of leading spaces.
fn indent_of(line: &str) -> usize {
    line.len() - line.trim_start_matches(' ').len()
}

/// The level of a setext heading whose text is `line` and underline `next`.
/// Only a plain line can be one (not a list item, quote, rule or fence).
fn setext_heading(line: &str, next: Option<&str>) -> Option<u8> {
    let level = super::outline::setext_level(next?)?;
    let plain = !line.trim().is_empty()
        && super::outline::setext_level(line).is_none()
        && !is_rule(line)
        && quote(line).is_none()
        && list_item(line).is_none()
        && !super::outline::is_fence(line);
    plain.then_some(level)
}

/// `---`, `***` or `___` (3 marks or more, spaces allowed between them).
fn is_rule(line: &str) -> bool {
    let Some(l) = super::outline::unindented(line) else { return false };
    let Some(mark) = l.chars().find(|c| !c.is_whitespace()) else { return false };
    if !matches!(mark, '-' | '*' | '_') {
        return false;
    }
    let mut count = 0;
    for c in l.chars() {
        if c == mark {
            count += 1;
        } else if c != ' ' && c != '\t' {
            return false;
        }
    }
    count >= 3
}

/// `>` quote: its depth (capped at `MAX_DEPTH`) and its text.
fn quote(line: &str) -> Option<(u8, &str)> {
    let mut rest = super::outline::unindented(line)?;
    if !rest.starts_with('>') {
        return None;
    }
    let mut depth = 0usize;
    while let Some(r) = rest.strip_prefix('>') {
        depth += 1;
        rest = r.strip_prefix(' ').unwrap_or(r);
    }
    Some((depth.min(MAX_DEPTH) as u8, rest))
}

struct ListItem<'a> {
    depth: u8,
    /// What replaces the list mark: a bullet, "N. " or a checkbox.
    mark: String,
    content: &'a str,
}

/// A list item: `- `, `* `, `+ `, `• `, `N. ` or `N) `, then an optional
/// `[ ] ` / `[x] ` checkbox; or a checkbox alone (Ctrl+Enter writes one).
/// Two spaces of indentation per level.
fn list_item(line: &str) -> Option<ListItem<'_>> {
    let spaces = indent_of(line);
    let depth = (spaces / 2).min(MAX_DEPTH) as u8;
    let rest = &line[spaces..];
    let (mark, after) = if let Some(r) = ["- ", "* ", "+ ", BULLET].iter().find_map(|m| rest.strip_prefix(m)) {
        (BULLET.to_string(), r)
    } else if let Some((number, r)) = numbered(rest) {
        (format!("{number}. "), r)
    } else if checkbox(rest).is_some() {
        (String::new(), rest)
    } else {
        return None;
    };
    match checkbox(after) {
        Some((checked, content)) => {
            let mark = if checked { BOX_CHECKED } else { BOX_EMPTY };
            Some(ListItem { depth, mark: mark.to_string(), content })
        }
        None => Some(ListItem { depth, mark, content: after }),
    }
}

/// `N. ` or `N) ` with 1 to 9 digits: the number and the rest.
fn numbered(rest: &str) -> Option<(&str, &str)> {
    let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    if !(1..=9).contains(&digits) {
        return None;
    }
    let after = &rest[digits..];
    let after = after.strip_prefix(". ").or_else(|| after.strip_prefix(") "))?;
    Some((&rest[..digits], after))
}

/// `[ ] `, `[x] ` or `[X] `: (checked, the rest).
fn checkbox(rest: &str) -> Option<(bool, &str)> {
    [("[ ] ", false), ("[x] ", true), ("[X] ", true)]
        .iter()
        .find_map(|(m, checked)| rest.strip_prefix(m).map(|r| (*checked, r)))
}

// ---------------------------------------------------------------------
// Inline marks
// ---------------------------------------------------------------------

/// Closing marks searched by the inline scan. Whether a mark closes does
/// not depend on where the opening one is, so a search answers every later
/// search up to the mark it found (or to the end when it found none): one
/// pass per kind of mark, whatever the input.
#[derive(Clone, Copy)]
enum Mark {
    /// A run of n backticks (1 to `MAX_CODE_RUN`).
    Code(usize),
    Star1,
    Star2,
    Under1,
    Under2,
    /// `](` between a link's text and its target.
    LinkMid,
    /// `)` after a link's target.
    Paren,
    /// `>` closing an autolink.
    Gt,
}

/// Longest backtick run that opens a code span (a longer one is text).
const MAX_CODE_RUN: usize = 16;
const MARKS: usize = MAX_CODE_RUN + 7;

impl Mark {
    fn slot(self) -> usize {
        match self {
            Mark::Code(n) => n - 1,
            Mark::Star1 => MAX_CODE_RUN,
            Mark::Star2 => MAX_CODE_RUN + 1,
            Mark::Under1 => MAX_CODE_RUN + 2,
            Mark::Under2 => MAX_CODE_RUN + 3,
            Mark::LinkMid => MAX_CODE_RUN + 4,
            Mark::Paren => MAX_CODE_RUN + 5,
            Mark::Gt => MAX_CODE_RUN + 6,
        }
    }
}

/// The last answer per kind of mark: (searched from, found at).
struct Finder<'a> {
    s: &'a str,
    cache: [Option<(usize, Option<usize>)>; MARKS],
}

impl<'a> Finder<'a> {
    fn new(s: &'a str) -> Self {
        Finder { s, cache: [None; MARKS] }
    }

    /// First byte index at or after `from` where `needle` (ASCII) closes
    /// `mark`. An `_` closes only before a non-letter (`a_b` is a word).
    fn find(&mut self, mark: Mark, needle: &str, from: usize) -> Option<usize> {
        if let Some((searched, found)) = self.cache[mark.slot()] {
            if from >= searched && found.map_or(true, |at| at >= from) {
                return found;
            }
        }
        let underscore = matches!(mark, Mark::Under1 | Mark::Under2);
        let mut p = from;
        let found = loop {
            let Some(rest) = self.s.get(p..) else { break None };
            let Some(off) = rest.find(needle) else { break None };
            let at = p + off;
            let after = self.s[at + needle.len()..].chars().next();
            if !underscore || !after.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                break Some(at);
            }
            // `needle` is ASCII: the next byte is a character boundary.
            p = at + 1;
        };
        self.cache[mark.slot()] = Some((from, found));
        found
    }
}

/// Emphasis text: not empty, no space just inside the marks.
fn emphasis_ok(content: &str) -> bool {
    match (content.chars().next(), content.chars().next_back()) {
        (Some(first), Some(last)) => !first.is_whitespace() && !last.is_whitespace(),
        _ => false,
    }
}

/// A link target the preview opens: http or https, as the editor's links.
fn is_web(url: &str) -> bool {
    (url.starts_with("http://") && url.len() > 7) || (url.starts_with("https://") && url.len() > 8)
}

/// `[text](target)` starting at `open` (the `[`): (text, target without
/// its title, end of the construct). The text holds no other bracket.
fn link_parts<'a>(s: &'a str, open: usize, f: &mut Finder<'_>) -> Option<(&'a str, &'a str, usize)> {
    let mid = f.find(Mark::LinkMid, "](", open + 1)?;
    let label = &s[open + 1..mid];
    if label.is_empty() || label.contains(['[', ']']) {
        return None;
    }
    let close = f.find(Mark::Paren, ")", mid + 2)?;
    let target = s[mid + 2..close].trim();
    let url = target.split(char::is_whitespace).next().unwrap_or("");
    Some((label, url, close + 1))
}

/// The end of a bare URL starting at `start`: up to a space or a quote
/// mark, without the punctuation that usually follows a URL in a sentence.
fn bare_url_end(s: &str, start: usize) -> usize {
    let rest = &s[start..];
    let stop = rest
        .find(|c: char| c.is_whitespace() || c.is_control() || matches!(c, '<' | '>' | '"' | '`'))
        .unwrap_or(rest.len());
    let mut end = start + stop;
    while let Some(last) = s[start..end].chars().next_back() {
        let unbalanced_paren = last == ')' && !s[start..end].contains('(');
        if matches!(last, '.' | ',' | ';' | ':' | '!' | '?' | '\'' | ']' | '*' | '_') || unbalanced_paren {
            end -= last.len_utf8();
        } else {
            break;
        }
    }
    end
}

/// A clickable link: `shown` underlined, leading to `url`.
fn push_link(out: &mut Out, shown: &str, url: &str) {
    let start = out.units;
    out.push_str(shown);
    out.span(start, Style::Link);
    out.links.push(Link { start, end: out.units, url: url.to_string() });
}

/// Show `s` with its inline marks interpreted (see the module comment).
fn inline(out: &mut Out, s: &str, depth: usize) {
    if depth >= MAX_DEPTH {
        out.push_str(s);
        return;
    }
    let b = s.as_bytes();
    let mut f = Finder::new(s);
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'\\' if b.get(i + 1).is_some_and(|c| c.is_ascii_punctuation()) => {
                out.push_char(b[i + 1] as char);
                i += 2;
                continue;
            }
            b'`' => {
                let n = s[i..].len() - s[i..].trim_start_matches('`').len();
                let needle = &s[i..i + n];
                let close = if n <= MAX_CODE_RUN { f.find(Mark::Code(n), needle, i + n) } else { None };
                match close {
                    Some(close) if close > i + n => {
                        let mut content = &s[i + n..close];
                        if content.len() >= 2 && content.starts_with(' ') && content.ends_with(' ') && !content.trim().is_empty() {
                            content = &content[1..content.len() - 1];
                        }
                        let start = out.units;
                        out.push_str(content);
                        out.span(start, Style::Code);
                        i = close + n;
                    }
                    _ => {
                        out.push_str(needle);
                        i += n;
                    }
                }
                continue;
            }
            c @ (b'*' | b'_') => {
                let n = if b.get(i + 1) == Some(&c) { 2 } else { 1 };
                let needle = &s[i..i + n];
                let mark = match (c, n) {
                    (b'*', 1) => Mark::Star1,
                    (b'*', _) => Mark::Star2,
                    (_, 1) => Mark::Under1,
                    _ => Mark::Under2,
                };
                // An `_` after a letter is part of the word.
                let opens = c == b'*' || !s[..i].chars().next_back().is_some_and(|p| p.is_alphanumeric() || p == '_');
                if opens {
                    if let Some(close) = f.find(mark, needle, i + n) {
                        let content = &s[i + n..close];
                        if emphasis_ok(content) {
                            let start = out.units;
                            inline(out, content, depth + 1);
                            out.span(start, if n == 2 { Style::Bold } else { Style::Italic });
                            i = close + n;
                            continue;
                        }
                    }
                }
                out.push_str(needle);
                i += n;
                continue;
            }
            b'!' if b.get(i + 1) == Some(&b'[') => {
                // An image: shown as written, its target included.
                if let Some((_, _, end)) = link_parts(s, i + 1, &mut f) {
                    out.push_str(&s[i..end]);
                    i = end;
                    continue;
                }
            }
            b'[' => {
                if let Some((label, url, end)) = link_parts(s, i, &mut f) {
                    if is_web(url) {
                        push_link(out, label, url);
                    } else {
                        // Any other target stays as written (never clickable).
                        out.push_str(&s[i..end]);
                    }
                    i = end;
                    continue;
                }
            }
            b'<' if s[i + 1..].starts_with("http://") || s[i + 1..].starts_with("https://") => {
                if let Some(close) = f.find(Mark::Gt, ">", i + 1) {
                    let url = &s[i + 1..close];
                    if is_web(url) && !url.contains(|c: char| c.is_whitespace() || c == '<') {
                        push_link(out, url, url);
                        i = close + 1;
                        continue;
                    }
                }
            }
            b'h' if (s[i..].starts_with("http://") || s[i..].starts_with("https://"))
                && !s[..i].chars().next_back().is_some_and(|p| p.is_alphanumeric()) =>
            {
                let end = bare_url_end(s, i);
                let url = &s[i..end];
                if is_web(url) {
                    push_link(out, url, url);
                    i = end;
                    continue;
                }
            }
            _ => {}
        }
        // Any other character, as it is.
        match s[i..].chars().next() {
            Some(ch) => {
                out.push_char(ch);
                i += ch.len_utf8();
            }
            None => break,
        }
    }
}

// ---------------------------------------------------------------------
// RTF
// ---------------------------------------------------------------------

/// Colours (COLORREF, 0x00BBGGRR) and body size of the RTF of a preview.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RtfLook {
    /// Body text size in half-points (RTF `\fs`).
    pub body_half_points: i32,
    pub text: u32,
    pub muted: u32,
    pub accent: u32,
    pub code_back: u32,
}

/// Body text face and code face of the preview.
pub const BODY_FACE: &str = "Segoe UI";
pub const CODE_FACE: &str = "Consolas";
/// Heading sizes in percent of the body size, levels 1 to 6.
pub const HEADING_PERCENT: [i32; 6] = [200, 160, 135, 120, 110, 100];
/// One indentation level (quotes, lists), in twips.
pub const INDENT_TWIPS: i32 = 360;

/// Styles in force over a stretch of text.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Active {
    bold: u32,
    italic: u32,
    code: u32,
    link: u32,
    muted: u32,
    heading: u32,
    level: u8,
}

impl Active {
    fn apply(&mut self, style: Style, open: bool) {
        let count = match style {
            Style::Bold => &mut self.bold,
            Style::Italic => &mut self.italic,
            Style::Code => &mut self.code,
            Style::Link => &mut self.link,
            Style::Muted => &mut self.muted,
            Style::Heading(level) => {
                if open {
                    self.level = level;
                }
                &mut self.heading
            }
        };
        // Spans are balanced (each end follows its start): never below 0.
        *count = if open { *count + 1 } else { count.saturating_sub(1) };
    }

    /// The RTF control words of this state (empty: the body format).
    fn words(&self, look: &RtfLook) -> String {
        let mut w = String::new();
        if self.heading > 0 {
            let percent = HEADING_PERCENT[usize::from(self.level.clamp(1, 6)) - 1];
            w.push_str(&format!("\\b\\fs{}", look.body_half_points * percent / 100));
        }
        if self.bold > 0 {
            w.push_str("\\b");
        }
        if self.italic > 0 {
            w.push_str("\\i");
        }
        if self.code > 0 {
            w.push_str("\\f1\\highlight4");
        }
        if self.link > 0 {
            w.push_str("\\ul\\cf3");
        } else if self.muted > 0 {
            w.push_str("\\cf2");
        }
        w
    }
}

fn rtf_colour(c: u32) -> String {
    format!("\\red{}\\green{}\\blue{};", c & 0xFF, (c >> 8) & 0xFF, (c >> 16) & 0xFF)
}

/// The paragraph control words of a block (after `\pard`).
fn para_words(block: Block, first: bool) -> String {
    match block {
        Block::Text | Block::Rule => String::new(),
        Block::Heading(_) => format!("\\sb{}\\sa60", if first { 0 } else { 180 }),
        Block::Quote(depth) => format!("\\li{}", INDENT_TWIPS * i32::from(depth)),
        Block::ListItem(depth) => format!("\\li{}", INDENT_TWIPS * (i32::from(depth) + 1) / 2),
        Block::Code => format!("\\li{}", INDENT_TWIPS / 2),
    }
}

/// One character in RTF: ASCII as is (`\`, `{`, `}` escaped, tab as
/// `\tab`), anything else as `\uN?`, one per UTF-16 unit, so that every
/// character is one RichEdit position as in `Rendered::text`.
fn push_rtf_char(out: &mut String, c: char) {
    match c {
        '\\' => out.push_str("\\\\"),
        '{' => out.push_str("\\{"),
        '}' => out.push_str("\\}"),
        '\t' => out.push_str("\\tab "),
        ' '..='~' => out.push(c),
        _ => {
            let mut units = [0u16; 2];
            for unit in c.encode_utf16(&mut units) {
                out.push_str(&format!("\\u{}?", *unit as i16));
            }
        }
    }
}

/// The preview as one RTF document (pure ASCII): RichEdit reads it in one
/// pass (`EM_SETTEXTEX`), where one `EM_SETCHARFORMAT` per run grows
/// faster than the number of runs (18 s for 49000 runs, measured). The
/// text it shows is `r.text`, position for position. Links are underlined
/// in the accent colour; the window marks them clickable (`CFE_LINK`).
///
/// The document is built in a `Zeroizing` string. The short-lived pieces
/// pushed into it (one `\uN?` escape per non-ASCII UTF-16 unit, the
/// control words of a style change) hold at most one code unit of the
/// note, never a run of its text, so they are not wiped one by one.
pub fn to_rtf(r: &Rendered, look: &RtfLook) -> zeroize::Zeroizing<String> {
    let mut out = zeroize::Zeroizing::new(String::with_capacity(r.text.len() * 2 + 512));
    out.push_str("{\\rtf1\\ansi\\deff0\\uc1");
    out.push_str(&format!("{{\\fonttbl{{\\f0\\fnil {BODY_FACE};}}{{\\f1\\fmodern {CODE_FACE};}}}}"));
    out.push_str("{\\colortbl ;");
    for c in [look.text, look.muted, look.accent, look.code_back] {
        out.push_str(&rtf_colour(c));
    }
    out.push('}');
    out.push_str(&format!("\\f0\\fs{}\\cf1\\pard{} ", look.body_half_points, para_words(first_block(r), true)));

    // Style changes by position: (position, opens, style), ends first.
    let mut events: Vec<(usize, bool, Style)> = Vec::with_capacity(r.spans.len() * 2);
    for s in &r.spans {
        events.push((s.start, true, s.style));
        events.push((s.end, false, s.style));
    }
    events.sort_by_key(|&(pos, opens, _)| (pos, opens));
    let mut next_event = 0;
    let mut active = Active::default();
    let mut group_open = false;
    let mut para = 0;
    let mut pos = 0;
    for c in r.text.chars() {
        // Styles that start or end here close the current group.
        if next_event < events.len() && events[next_event].0 == pos {
            if group_open {
                out.push('}');
                group_open = false;
            }
            while next_event < events.len() && events[next_event].0 == pos {
                let (_, opens, style) = events[next_event];
                active.apply(style, opens);
                next_event += 1;
            }
        }
        if c == PARAGRAPH_END {
            if group_open {
                out.push('}');
                group_open = false;
            }
            para += 1;
            let block = r.paras.get(para).map_or(Block::Text, |p| p.block);
            out.push_str(&format!("\\par\\pard{} ", para_words(block, false)));
        } else {
            if !group_open {
                let words = active.words(look);
                if !words.is_empty() {
                    out.push('{');
                    out.push_str(&words);
                    out.push(' ');
                    group_open = true;
                }
            }
            push_rtf_char(&mut out, c);
        }
        pos += c.len_utf16();
    }
    if group_open {
        out.push('}');
    }
    out.push('}');
    out
}

fn first_block(r: &Rendered) -> Block {
    r.paras.first().map_or(Block::Text, |p| p.block)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(src: &str) -> Rendered {
        render(src).expect("rendered")
    }

    fn u16len(s: &str) -> usize {
        s.encode_utf16().count()
    }

    /// The text of a span.
    fn text_of(rd: &Rendered, start: usize, end: usize) -> String {
        let units: Vec<u16> = rd.text.encode_utf16().collect();
        String::from_utf16(&units[start..end]).expect("span on char boundaries")
    }

    fn styled(rd: &Rendered, style: Style) -> Vec<String> {
        rd.spans.iter().filter(|s| s.style == style).map(|s| text_of(rd, s.start, s.end)).collect()
    }

    fn blocks(rd: &Rendered) -> Vec<Block> {
        rd.paras.iter().map(|p| p.block).collect()
    }

    /// Every position is inside the text, on a character boundary, and the
    /// text holds no line feed nor control character other than tab and
    /// the paragraph end.
    fn assert_well_formed(rd: &Rendered) {
        let len = u16len(&rd.text);
        let units: Vec<u16> = rd.text.encode_utf16().collect();
        let boundary = |p: usize| p == len || !(0xDC00..0xE000).contains(&units[p]);
        for s in &rd.spans {
            assert!(s.start < s.end && s.end <= len, "{s:?} len={len}");
            assert!(boundary(s.start) && boundary(s.end), "{s:?}");
        }
        for p in &rd.paras {
            assert!(p.start <= p.end && p.end <= len, "{p:?} len={len}");
        }
        for l in &rd.links {
            assert!(l.start < l.end && l.end <= len, "{l:?}");
            assert!(l.url.starts_with("http://") || l.url.starts_with("https://"), "{l:?}");
        }
        assert!(rd.text.chars().all(|c| c == '\t' || c == PARAGRAPH_END || !c.is_control()), "{:?}", rd.text);
        // One paragraph per paragraph end, plus the last one.
        assert_eq!(rd.paras.len(), rd.text.matches(PARAGRAPH_END).count() + 1, "{:?}", rd.text);
    }

    #[test]
    fn atx_headings_lose_their_marks_and_keep_their_level() {
        let rd = r("# One\n## Two\n### Three\n#### Four\n##### Five\n###### Six ##");
        assert_eq!(rd.text, "One\rTwo\rThree\rFour\rFive\rSix");
        assert_eq!(
            blocks(&rd),
            [1, 2, 3, 4, 5, 6].map(Block::Heading).to_vec()
        );
        assert_eq!(styled(&rd, Style::Heading(1)), ["One"]);
        assert_eq!(styled(&rd, Style::Heading(6)), ["Six"]);
        assert_well_formed(&rd);
    }

    #[test]
    fn seven_hashes_or_no_space_is_plain_text() {
        let rd = r("####### x\n#tag");
        assert_eq!(rd.text, "####### x\r#tag");
        assert_eq!(blocks(&rd), [Block::Text, Block::Text]);
        assert!(rd.spans.is_empty());
    }

    #[test]
    fn setext_headings_drop_their_underline() {
        let rd = r("Title\n=====\nSub\n---\nend");
        assert_eq!(rd.text, "Title\rSub\rend");
        assert_eq!(blocks(&rd), [Block::Heading(1), Block::Heading(2), Block::Text]);
    }

    #[test]
    fn rules_are_drawn_as_a_line() {
        let rule: String = std::iter::repeat(RULE_CHAR).take(RULE_WIDTH).collect();
        let rd = r("a\n\n---\n***\n_ _ _");
        assert_eq!(rd.text, format!("a\r\r{rule}\r{rule}\r{rule}"));
        assert_eq!(blocks(&rd), [Block::Text, Block::Text, Block::Rule, Block::Rule, Block::Rule]);
        assert_eq!(styled(&rd, Style::Muted).len(), 3);
    }

    #[test]
    fn bold_italic_and_code_spans() {
        let rd = r("a **b** *c* `d` __e__ _f_");
        assert_eq!(rd.text, "a b c d e f");
        assert_eq!(styled(&rd, Style::Bold), ["b", "e"]);
        assert_eq!(styled(&rd, Style::Italic), ["c", "f"]);
        assert_eq!(styled(&rd, Style::Code), ["d"]);
        assert_well_formed(&rd);
    }

    #[test]
    fn emphasis_nests() {
        let rd = r("**bold *both* bold**");
        assert_eq!(rd.text, "bold both bold");
        assert_eq!(styled(&rd, Style::Bold), ["bold both bold"]);
        assert_eq!(styled(&rd, Style::Italic), ["both"]);
    }

    #[test]
    fn code_spans_are_verbatim() {
        let rd = r("`**not bold**` and ``a ` b``");
        assert_eq!(rd.text, "**not bold** and a ` b");
        assert_eq!(styled(&rd, Style::Code), ["**not bold**", "a ` b"]);
        assert!(styled(&rd, Style::Bold).is_empty());
    }

    #[test]
    fn underscores_inside_words_stay_letters() {
        let rd = r("file_name_here and snake_case_x");
        assert_eq!(rd.text, "file_name_here and snake_case_x");
        assert!(rd.spans.is_empty());
    }

    #[test]
    fn unmatched_marks_stay_as_written() {
        let rd = r("2 * 3 = 6, a ** b, `open, [x, <y, ** **");
        assert_eq!(rd.text, "2 * 3 = 6, a ** b, `open, [x, <y, ** **");
        assert!(rd.spans.is_empty(), "{:?}", rd.spans);
    }

    #[test]
    fn backslash_escapes_a_mark() {
        let rd = r(r"\*not\* \# \\ \a");
        assert_eq!(rd.text, r"*not* # \ \a");
        assert!(rd.spans.is_empty());
    }

    #[test]
    fn fenced_code_is_verbatim_and_unclosed_runs_to_the_end() {
        let rd = r("x\n```rust\n# not a heading\n**no**\n```\ny\n```\nlast *line*");
        assert_eq!(rd.text, "x\r# not a heading\r**no**\ry\rlast *line*");
        assert_eq!(blocks(&rd), [Block::Text, Block::Code, Block::Code, Block::Text, Block::Code]);
        assert_eq!(styled(&rd, Style::Code), ["# not a heading", "**no**", "last *line*"]);
        assert!(styled(&rd, Style::Bold).is_empty());
    }

    #[test]
    fn quotes_nest() {
        let rd = r("> one\n>> two *it*\n>three");
        assert_eq!(rd.text, "one\rtwo it\rthree");
        assert_eq!(blocks(&rd), [Block::Quote(1), Block::Quote(2), Block::Quote(1)]);
        assert_eq!(styled(&rd, Style::Italic), ["it"]);
    }

    #[test]
    fn bullets_numbers_and_levels() {
        let rd = r("- a\n* b\n+ c\n\u{2022} d\n  - e\n    - f\n1. g\n12) h\n-not");
        assert_eq!(
            rd.text,
            "\u{2022} a\r\u{2022} b\r\u{2022} c\r\u{2022} d\r\u{2022} e\r\u{2022} f\r1. g\r12. h\r-not"
        );
        assert_eq!(
            blocks(&rd),
            [
                Block::ListItem(0),
                Block::ListItem(0),
                Block::ListItem(0),
                Block::ListItem(0),
                Block::ListItem(1),
                Block::ListItem(2),
                Block::ListItem(0),
                Block::ListItem(0),
                Block::Text,
            ]
        );
    }

    #[test]
    fn checkboxes_with_or_without_a_bullet() {
        let rd = r("- [ ] buy\n[x] done\n  [X] also\n- [y] no");
        assert_eq!(
            rd.text,
            format!("{BOX_EMPTY}buy\r{BOX_CHECKED}done\r{BOX_CHECKED}also\r{BULLET}[y] no")
        );
        assert_eq!(blocks(&rd), [Block::ListItem(0), Block::ListItem(0), Block::ListItem(1), Block::ListItem(0)]);
    }

    #[test]
    fn http_links_are_clickable() {
        let rd = r("see [site](https://example.com/a?b=1) and <http://x.y/z> or https://a.b/c.");
        assert_eq!(rd.text, "see site and http://x.y/z or https://a.b/c.");
        let links: Vec<(String, &str)> = rd.links.iter().map(|l| (text_of(&rd, l.start, l.end), l.url.as_str())).collect();
        assert_eq!(
            links,
            [
                ("site".to_string(), "https://example.com/a?b=1"),
                ("http://x.y/z".to_string(), "http://x.y/z"),
                ("https://a.b/c".to_string(), "https://a.b/c"),
            ]
        );
        assert_eq!(styled(&rd, Style::Link), ["site", "http://x.y/z", "https://a.b/c"]);
        assert_well_formed(&rd);
    }

    #[test]
    fn a_link_title_is_dropped() {
        let rd = r("[t](https://e.com \"Title\")");
        assert_eq!(rd.text, "t");
        assert_eq!(rd.links[0].url, "https://e.com");
    }

    #[test]
    fn other_link_targets_and_images_stay_as_written() {
        let src = "[run](javascript:alert(1)) [f](file:///c:/x) [m](mailto:a@b.c) ![img](https://e.com/i.png)";
        let rd = r(src);
        assert_eq!(rd.text, src);
        assert!(rd.links.is_empty(), "{:?}", rd.links);
    }

    #[test]
    fn link_at_finds_the_link_under_a_position() {
        let rd = r("ab [cd](https://e.com) ef");
        // "ab cd ef": the link is 3..5.
        assert_eq!(link_at(&rd.links, 2), None);
        assert_eq!(link_at(&rd.links, 3), Some("https://e.com"));
        assert_eq!(link_at(&rd.links, 4), Some("https://e.com"));
        assert_eq!(link_at(&rd.links, 5), None);
    }

    #[test]
    fn emoji_positions_are_utf16_units() {
        let rd = r("\u{1F600} **\u{1F600}x** [\u{1F431}](https://e.com)");
        assert_eq!(rd.text, "\u{1F600} \u{1F600}x \u{1F431}");
        let bold = rd.spans.iter().find(|s| s.style == Style::Bold).expect("bold");
        assert_eq!((bold.start, bold.end), (3, 6));
        assert_eq!((rd.links[0].start, rd.links[0].end), (7, 9));
        assert_well_formed(&rd);
    }

    #[test]
    fn line_breaks_and_form_feed_end_paragraphs() {
        let rd = r("a\r\nb\rc\nd\u{c}e\n");
        assert_eq!(rd.text, "a\rb\rc\rd\re\r");
        assert_eq!(rd.paras.len(), 6);
        assert_well_formed(&rd);
    }

    #[test]
    fn control_characters_are_shown_as_replacement() {
        let rd = r("\0a\u{1}b\tc");
        assert_eq!(rd.text, "\u{FFFD}a\u{FFFD}b\tc");
    }

    #[test]
    fn empty_text_is_one_empty_paragraph() {
        let rd = r("");
        assert_eq!(rd.text, "");
        assert_eq!(rd.paras, [Para { start: 0, end: 0, block: Block::Text }]);
    }

    #[test]
    fn a_text_over_the_limit_is_refused() {
        let big = "x".repeat(MAX_SOURCE_BYTES + 1);
        assert_eq!(render(&big), Err(RenderError::TooLarge { bytes: MAX_SOURCE_BYTES + 1 }));
        assert!(render(&"x".repeat(MAX_SOURCE_BYTES)).is_ok());
    }

    #[test]
    fn too_many_runs_are_refused() {
        // One bold span per 5 bytes, one paragraph per line.
        let line = "**a** ".repeat(100);
        let src = vec![line; (MAX_RUNS / 100) + 1].join("\n");
        assert!(src.len() <= MAX_SOURCE_BYTES);
        assert!(matches!(render(&src), Err(RenderError::TooManyRuns { runs }) if runs > MAX_RUNS));
    }

    #[test]
    fn too_many_links_are_refused() {
        let src = "[a](https://e.com) ".repeat(MAX_LINKS + 1);
        assert_eq!(render(&src), Err(RenderError::TooManyLinks { links: MAX_LINKS + 1 }));
        assert!(render(&"[a](https://e.com) ".repeat(MAX_LINKS)).is_ok());
    }

    const LOOK: RtfLook = RtfLook { body_half_points: 22, text: 0x0011_2233, muted: 0x0044_5566, accent: 0x0077_8899, code_back: 0x00AA_BBCC };

    #[test]
    fn rtf_escapes_marks_tabs_and_non_ascii_per_utf16_unit() {
        let rd = r("a{b}\\c\t\u{e9}\u{1F600}");
        let rtf = to_rtf(&rd, &LOOK);
        assert!(rtf.is_ascii(), "{}", rtf.as_str());
        assert!(rtf.contains("a\\{b\\}\\\\c\\tab \\u233?\\u-10179?\\u-8704?"), "{}", rtf.as_str());
    }

    #[test]
    fn rtf_carries_the_theme_and_the_body_size() {
        let rtf = to_rtf(&r("x"), &LOOK);
        assert!(rtf.starts_with("{\\rtf1\\ansi"), "{}", rtf.as_str());
        assert!(rtf.contains("{\\colortbl ;\\red51\\green34\\blue17;\\red102\\green85\\blue68;\\red153\\green136\\blue119;\\red204\\green187\\blue170;}"), "{}", rtf.as_str());
        assert!(rtf.contains("\\f0\\fs22\\cf1"), "{}", rtf.as_str());
        assert!(rtf.contains(BODY_FACE) && rtf.contains(CODE_FACE));
    }

    #[test]
    fn rtf_groups_follow_the_spans_and_paragraphs() {
        let rd = r("# T\n> q **b**\n- [x] `c` [l](https://e.com)");
        let rtf = to_rtf(&rd, &LOOK);
        let body = &rtf[rtf.find("\\pard").expect("paragraphs")..];
        assert_eq!(
            body,
            "\\pard\\sb0\\sa60 {\\b\\fs44 T}\\par\\pard\\li360 {\\cf2 q }{\\b\\cf2 b}\\par\\pard\\li180 \\u9745? {\\f1\\highlight4 c} {\\ul\\cf3 l}}"
        );
    }

    /// Whatever the input, the RTF has balanced groups, is ASCII, and has
    /// one paragraph mark per paragraph end.
    #[test]
    fn rtf_of_random_mixes_is_balanced() {
        const TOKENS: &[&str] = &["*", "**", "_", "`", "[a](https://e.com)", "{", "}", "\\", "\n", "# ", "> ", "- ", "\u{1F600}", "x", "\t", "```\n"];
        let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
        for _ in 0..300 {
            let mut src = String::new();
            for _ in 0..40 {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                src.push_str(TOKENS[(seed % TOKENS.len() as u64) as usize]);
            }
            let rd = r(&src);
            let rtf = to_rtf(&rd, &LOOK);
            assert!(rtf.is_ascii());
            let (mut depth, mut prev_backslash) = (0i32, false);
            for c in rtf.chars() {
                if !prev_backslash {
                    match c {
                        '{' => depth += 1,
                        '}' => {
                            depth -= 1;
                            assert!(depth >= 0, "{src:?}");
                        }
                        _ => {}
                    }
                }
                prev_backslash = c == '\\' && !prev_backslash;
            }
            assert_eq!(depth, 0, "{src:?}");
            assert_eq!(rtf.matches("\\par\\pard").count(), rd.text.matches(PARAGRAPH_END).count(), "{src:?}");
        }
    }

    /// Unmatched opening marks on one long line: each closing mark is
    /// searched for once, not once per opening mark.
    #[test]
    fn hostile_unmatched_marks_render_in_linear_time() {
        let src = "[a <http *b _d ".repeat(MAX_SOURCE_BYTES / 20);
        let start = std::time::Instant::now();
        let rd = r(&src);
        assert!(start.elapsed() < std::time::Duration::from_secs(5), "{:?}", start.elapsed());
        assert_eq!(rd.text.len(), src.len());
        assert!(rd.spans.is_empty() && rd.links.is_empty());
        assert_well_formed(&rd);
        // Many openers, one closer far away: found once, not once each.
        let far = format!("{}x_ {}", "_a ".repeat(MAX_SOURCE_BYTES / 8), "`".repeat(MAX_CODE_RUN + 1).repeat(1000));
        let start = std::time::Instant::now();
        let rd = r(&far);
        assert!(start.elapsed() < std::time::Duration::from_secs(5), "{:?}", start.elapsed());
        assert_well_formed(&rd);
    }

    #[test]
    fn deep_nesting_does_not_overflow() {
        let src = format!("{}x{}", "**_".repeat(5000), "_**".repeat(5000));
        let rd = r(&src);
        assert_well_formed(&rd);
        let quotes = format!("{}q", ">".repeat(10_000));
        let rd = r(&quotes);
        assert_eq!(rd.paras[0].block, Block::Quote(MAX_DEPTH as u8));
        assert_well_formed(&rd);
        let list = format!("{}- x", " ".repeat(10_000));
        let rd = r(&list);
        assert_eq!(rd.paras[0].block, Block::ListItem(MAX_DEPTH as u8));
    }

    /// Pseudo-random mixes of marks, emoji and breaks: never a panic, always
    /// well-formed positions.
    #[test]
    fn random_mixes_are_well_formed() {
        const TOKENS: &[&str] = &[
            "*", "**", "_", "__", "`", "``", "[", "]", "(", ")", "](", "<", ">", "#", "# ", "- ", "1. ", "[ ] ",
            "[x] ", "```", "---", "\\", "\n", "\r\n", "\r", "\u{c}", " ", "a", "word", "\u{1F600}", "\u{e9}",
            "https://e.com/", "http://", "\t", "\0", "\u{2022} ", "=", "===",
        ];
        let mut seed: u64 = 0x2545_F491_4F6C_DD1D;
        for _ in 0..400 {
            let mut src = String::new();
            for _ in 0..60 {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                src.push_str(TOKENS[(seed % TOKENS.len() as u64) as usize]);
            }
            let rd = render(&src).unwrap_or_else(|e| panic!("{e:?} for {src:?}"));
            assert_well_formed(&rd);
        }
    }
}
