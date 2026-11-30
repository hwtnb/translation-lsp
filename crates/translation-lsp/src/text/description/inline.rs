//! The text of one block, written as Markdown that reads as the same text.

use std::mem;

use crate::text::urls::{WebAddress, written_url_ranges};

/// Where the text of a block is written, which decides what its line breaks
/// become and what ends it.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Layout {
    /// Lines of their own.
    #[default]
    Lines,
    /// One line, for a heading.
    Line,
    /// A cell of a table.
    Cell,
}

#[derive(Clone, Copy)]
pub(super) enum Mark {
    Emphasis,
    Strong,
    Strikethrough,
}

impl Mark {
    fn written(self) -> &'static str {
        match self {
            Self::Emphasis => "*",
            Self::Strong => "**",
            Self::Strikethrough => "~~",
        }
    }
}

/// The text of a block. Nothing is written twice or taken back, so the time
/// grows with the length of the text: whitespace waits for what follows it,
/// and an opening mark for what is inside it.
#[derive(Default)]
pub(super) struct Inline {
    layout: Layout,
    written: String,
    /// Text not written yet, which the text after it may follow directly.
    text: String,
    /// Whitespace and line breaks, written once text follows them, so that a
    /// closing mark comes before them.
    space: String,
    /// The marks and link opened with nothing written inside yet.
    opened: Vec<Opened>,
    /// The destination of the link being written, or `None` inside for a link
    /// that keeps only its text.
    link: Option<Option<String>>,
    /// Whether there is text besides code and links.
    prose: bool,
}

enum Opened {
    Mark(Mark),
    Link,
}

impl Inline {
    pub fn new(layout: Layout) -> Self {
        Self {
            layout,
            ..Self::default()
        }
    }

    pub fn push_text(&mut self, text: &str) {
        self.text.push_str(text);
    }

    pub fn push_code(&mut self, code: &str) {
        self.write_text();
        self.write_before();
        let code = &code.replace(['\r', '\n'], " ");
        let fence = "`".repeat(longest_run(code, '`') + 1);
        let padded = code.starts_with('`')
            || code.ends_with('`')
            || (code.starts_with(' ') && code.ends_with(' ') && !code.trim().is_empty());
        let padding = if padded { " " } else { "" };
        for part in [&fence, padding, code, padding, &fence] {
            self.written.push_str(part);
        }
    }

    /// Writes the link `<url>`.
    pub fn push_autolink(&mut self, url: &str) {
        if url.contains(|c: char| c.is_whitespace() || matches!(c, '<' | '>')) {
            return;
        }
        self.write_text();
        self.write_autolink(url);
    }

    fn write_autolink(&mut self, url: &str) {
        self.write_before();
        for part in ["<", url, ">"] {
            self.written.push_str(part);
        }
    }

    pub fn push_task_marker(&mut self, done: bool) {
        self.written.push_str(if done { "[x]" } else { "[ ]" });
        self.space.push(' ');
    }

    pub fn push_break(&mut self, hard: bool) {
        if self.layout != Layout::Lines {
            self.text.push(' ');
            return;
        }
        self.write_text();
        while self.space.ends_with(' ') {
            self.space.pop();
        }
        if !self.at_edge() {
            self.space.push_str(if hard { "  \n" } else { "\n" });
        }
    }

    pub fn open(&mut self, mark: Mark) {
        self.write_text();
        self.opened.push(Opened::Mark(mark));
    }

    pub fn close(&mut self, mark: Mark) {
        self.write_text();
        // Nothing was written inside.
        if self.opened.pop().is_none() {
            self.written.push_str(mark.written());
        }
    }

    /// Opens a link to `destination`, or one that keeps only its text. Links
    /// hold no links.
    pub fn open_link(&mut self, destination: Option<String>) {
        self.write_text();
        if destination.is_some() {
            self.opened.push(Opened::Link);
        }
        self.link = Some(destination);
    }

    pub fn close_link(&mut self) {
        self.write_text();
        if let Some(Some(destination)) = self.link.take()
            && self.opened.pop().is_none()
        {
            self.written.push_str("](");
            self.write_destination(&destination);
            self.written.push(')');
        }
    }

    /// The text written, and whether there is any besides code and links.
    pub fn finish(mut self) -> (String, bool) {
        self.write_text();
        let mut written = self.written;
        match self.layout {
            Layout::Lines => (),
            Layout::Line => {
                // `#` after a space would be read as the closing marks.
                let text = written.trim_end_matches('#').len();
                if text < written.len() && written[..text].ends_with(' ') {
                    written.insert(text, '\\');
                }
            }
            Layout::Cell => written = written.replace('|', "\\|"),
        }
        (written, self.prose)
    }

    /// Whether whitespace would start a line, or the block.
    fn at_edge(&self) -> bool {
        if self.space.is_empty() {
            self.written.is_empty() || self.written.ends_with('\n')
        } else {
            self.space.ends_with('\n')
        }
    }

    /// Writes the whitespace and the marks that come before what is written
    /// next.
    fn write_before(&mut self) {
        self.written.push_str(&self.space);
        self.space.clear();
        for opened in mem::take(&mut self.opened) {
            match opened {
                Opened::Mark(mark) => self.written.push_str(mark.written()),
                Opened::Link => {
                    // `![` would be an image.
                    if self.written.ends_with('!') {
                        self.written.pop();
                        self.written.push_str("\\!");
                    }
                    self.written.push('[');
                }
            }
        }
    }

    /// Writes the text read so far, with escapes where it would be read as
    /// Markdown.
    fn write_text(&mut self) {
        let text = mem::take(&mut self.text);
        if self.link.is_some() || !text.contains("://") {
            self.write_escaped(&text);
            return;
        }

        let mut from = 0;
        let mut prose = String::new();
        for (start, end) in written_url_ranges(&text) {
            let url = &text[start..end];
            let Some(address) = WebAddress::parse(url) else {
                continue;
            };
            prose.push_str(&text[from..start]);
            if address == WebAddress::Page {
                self.write_escaped(&prose);
                prose.clear();
                self.write_autolink(url);
            }
            from = end;
        }
        prose.push_str(&text[from..]);
        self.write_escaped(&prose);
    }

    fn write_escaped(&mut self, mut rest: &str) {
        while !rest.is_empty() {
            let character = rest.chars().next().unwrap();
            rest = &rest[character.len_utf8()..];
            if character.is_whitespace() {
                self.push_space(character);
                continue;
            }
            let before = match (self.space.is_empty(), self.opened.is_empty()) {
                (false, _) => Some(' '),
                (true, false) => Some('*'),
                (true, true) => self.written.chars().next_back(),
            };
            let marked = !self.opened.is_empty();
            self.write_before();
            let starts_line = !marked && (self.written.is_empty() || self.written.ends_with('\n'));
            self.prose |= self.link.is_none() && character.is_alphanumeric();
            if self.needs_escape(character, before, rest, starts_line) {
                self.written.push('\\');
            }
            self.written.push(character);
        }
    }

    /// Keeps whitespace of text, where a line break from a character
    /// reference is a space, and spaces at the edge of a line do not show.
    fn push_space(&mut self, character: char) {
        let plain = character.is_ascii() || matches!(character, '\u{85}' | '\u{2028}' | '\u{2029}');
        if !plain {
            self.space.push(character);
        } else if !self.at_edge() {
            self.space.push(' ');
        }
    }

    fn needs_escape(
        &self,
        character: char,
        before: Option<char>,
        rest: &str,
        starts_line: bool,
    ) -> bool {
        let next = rest.chars().next();
        let ends = next.is_none_or(char::is_whitespace);
        match character {
            '\\' => next.is_none_or(|next| next.is_ascii_punctuation()),
            '`' | '~' => true,
            '*' => {
                starts_line
                    || !(before.is_some_and(char::is_whitespace)
                        && next.is_some_and(char::is_whitespace))
            }
            '_' => {
                !(before.is_some_and(char::is_alphanumeric)
                    && next.is_some_and(char::is_alphanumeric))
            }
            '<' => next.is_none_or(|next| next.is_alphabetic() || matches!(next, '/' | '!' | '?')),
            '[' => starts_line || self.link.is_some(),
            ']' => next.is_none_or(|next| matches!(next, '(' | '[')) || self.link.is_some(),
            '&' => starts_reference(rest),
            '#' => starts_line && (ends || next == Some('#')),
            '>' | '|' => starts_line,
            '+' | '-' => starts_line && !next.is_some_and(char::is_alphanumeric),
            '=' => starts_line && (ends || next == Some('=')),
            ':' => starts_line && next == Some('-'),
            '.' | ')' => ends && self.follows_number(),
            _ => false,
        }
    }

    /// Whether the line holds only a number so far, which `.` or `)` would
    /// make the marker of a list item.
    fn follows_number(&self) -> bool {
        const MAX_DIGITS: usize = 9;
        let bytes = self.written.as_bytes();
        let digits = bytes
            .iter()
            .rev()
            .take(MAX_DIGITS)
            .take_while(|byte| byte.is_ascii_digit())
            .count();
        digits > 0 && matches!(bytes[..bytes.len() - digits].last(), None | Some(b'\n'))
    }

    /// Writes the destination of a link, in `<>` where it could be read
    /// otherwise.
    fn write_destination(&mut self, destination: &str) {
        let bare = destination.bytes().all(|byte| {
            byte.is_ascii_graphic() && !matches!(byte, b'(' | b')' | b'<' | b'>' | b'\\' | b'`')
        });
        if !bare {
            self.written.push('<');
        }
        for (index, character) in destination.char_indices() {
            let rest = &destination[index + character.len_utf8()..];
            let escaped = matches!(character, '<' | '>' | '\\' | '`')
                || (character == '&' && starts_reference(rest));
            if escaped {
                self.written.push('\\');
            }
            self.written.push(character);
        }
        if !bare {
            self.written.push('>');
        }
    }
}

/// Whether `rest`, which follows a `&`, makes it a character reference.
fn starts_reference(rest: &str) -> bool {
    /// The longest name of a character, with room to spare.
    const MAX_NAME: usize = 40;
    let name = rest
        .bytes()
        .take(MAX_NAME)
        .take_while(|byte| byte.is_ascii_alphanumeric() || *byte == b'#')
        .count();
    name > 0 && rest.as_bytes().get(name) == Some(&b';')
}

/// The length of the longest run of `wanted` in `text`.
pub(super) fn longest_run(text: &str, wanted: char) -> usize {
    let (mut longest, mut run) = (0, 0);
    for character in text.chars() {
        run = if character == wanted { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    longest
}
