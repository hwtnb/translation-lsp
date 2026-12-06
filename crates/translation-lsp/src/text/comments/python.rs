use std::{ops::Range, time::Instant};

use icu_properties::{
    CodePointSetData,
    props::{XidContinue, XidStart},
};

use super::{Comment, Kind, LineKind};

mod strings;

use strings::Literal;

/// Reads comments and docstrings in source order, within the reading deadline.
pub(super) fn parse(text: &str, deadline: Instant) -> Option<Vec<Comment>> {
    let mut reader = Reader::new(text, deadline);
    reader.read();
    (Instant::now() < deadline && !reader.input.late).then_some(reader.comments)
}

/// The two indentation columns used to detect inconsistent tabs and spaces.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Indent {
    column: usize,
    alternate: usize,
}

impl Indent {
    /// Counts an indentation character, with tab widths of eight and one.
    fn count(&mut self, byte: u8) {
        match byte {
            b' ' => {
                self.column += 1;
                self.alternate += 1;
            }
            b'\t' => {
                self.column = (self.column | 7) + 1;
                self.alternate += 1;
            }
            _ => *self = Self::default(),
        }
    }
}

/// A block on the indentation stack, possibly expecting its first statement.
struct Suite {
    indent: Indent,
    first: bool,
}

/// The parts of a class or function header visible at grouping depth zero.
#[derive(Clone, Copy)]
enum Header {
    Start,
    Async,
    Name { class: bool },
    Signature { class: bool, type_parameters: bool },
    Body { function: bool },
    Annotation { lambdas: usize },
    Other,
}

impl Header {
    /// Advances the header and returns whether this token starts the suite.
    fn read(&mut self, token: Token<'_>) -> bool {
        use Header::*;
        use Token::{Mark, Word};

        *self = match (*self, token) {
            (Start, Word("async")) => Async,
            (Start | Async, Word("def")) => Name { class: false },
            (Start, Word("class")) => Name { class: true },
            (Name { class }, Word(_)) => Signature {
                class,
                type_parameters: false,
            },
            (
                Signature {
                    class,
                    type_parameters: false,
                },
                Mark(b'['),
            ) => Signature {
                class,
                type_parameters: true,
            },
            (Signature { class, .. }, Mark(b'(')) => Body { function: !class },
            (Body { function: true }, Token::Arrow) => Annotation { lambdas: 0 },
            (Annotation { lambdas }, Word("lambda")) => Annotation {
                lambdas: lambdas + 1,
            },
            (
                Annotation {
                    lambdas: lambdas @ 1..,
                },
                Mark(b':'),
            ) => Annotation {
                lambdas: lambdas - 1,
            },
            (Annotation { .. }, _) if !matches!(token, Mark(b':')) => *self,
            (Signature { class: true, .. } | Body { .. } | Annotation { .. }, Mark(b':')) => {
                *self = Other;
                return true;
            }
            _ => Other,
        };
        false
    }
}

/// Tokens needed to recognize a suite header or a docstring expression.
#[derive(Clone, Copy)]
enum Token<'a> {
    Word(&'a str),
    Mark(u8),
    Arrow,
    Other,
}

/// A candidate of the form `(…( text-literal+ )…)`, with optional parentheses.
#[derive(Default)]
struct Docstring {
    start: usize,
    end: usize,
    parentheses: usize,
    closing: bool,
    contents: Vec<Range<usize>>,
    comments: Vec<Comment>,
}

impl Docstring {
    /// Keeps the candidate only while its punctuation can enclose a literal.
    fn read(&mut self, token: Token<'_>, end: usize) -> bool {
        match token {
            Token::Mark(b'(') if self.contents.is_empty() => self.parentheses += 1,
            Token::Mark(b')') if self.parentheses != 0 && !self.contents.is_empty() => {
                self.parentheses -= 1;
                self.closing = true;
            }
            _ => return false,
        }
        self.end = end;
        true
    }
}

/// The lexical cursor and the current logical statement and block.
struct Reader<'a> {
    input: Input<'a>,
    comments: Vec<Comment>,
    groups: Vec<u8>,
    suites: Vec<Suite>,
    header: Header,
    suite_pending: bool,
    line_start: bool,
    docstring: Option<Docstring>,
}

impl<'a> Reader<'a> {
    /// Starts at the module's first statement.
    fn new(text: &'a str, deadline: Instant) -> Self {
        Self {
            input: Input::new(text, deadline),
            comments: Vec::new(),
            groups: Vec::new(),
            suites: vec![Suite {
                indent: Indent::default(),
                first: true,
            }],
            header: Header::Start,
            suite_pending: false,
            line_start: true,
            docstring: None,
        }
    }

    /// Reads physical lines, preserving logical statements across continuations.
    fn read(&mut self) {
        while let Some(byte) = self.input.peek() {
            if self.line_start {
                self.line_start = false;
                self.read_indent();
                continue;
            }
            match byte {
                b' ' | b'\t' | 0x0c => self.input.advance(1),
                b'\n' | b'\r' => {
                    let width = self.input.newline(self.input.at);
                    self.input.advance(width);
                    self.line_start = true;
                    if self.groups.is_empty() {
                        self.finish_docstring(true);
                        self.header = Header::Start;
                    }
                }
                b'\\' if self.input.newline(self.input.at + 1) != 0 => {
                    let width = self.input.newline(self.input.at + 1);
                    self.input.advance(1 + width);
                    self.line_start = !self.groups.is_empty();
                }
                b'#' => self.read_comment(),
                b';' if self.groups.is_empty() => {
                    self.start_statement(self.input.at);
                    self.finish_docstring(true);
                    self.header = Header::Other;
                    self.input.advance(1);
                }
                _ if !self.read_token(byte) => {
                    self.finish_docstring(false);
                    return;
                }
                _ => {}
            }
        }
        self.finish_docstring(self.groups.is_empty());
    }

    /// Applies indentation at a statement or a definition after an unclosed group.
    fn read_indent(&mut self) {
        let grouped = !self.groups.is_empty();
        let indent = self.input.scan_indent(!grouped);
        if self.input.late || matches!(self.input.peek(), None | Some(b'#' | b'\r' | b'\n')) {
            return;
        }
        if grouped {
            if !self.input.starts_definition() {
                return;
            }
            self.groups.clear();
            self.finish_docstring(false);
            self.header = Header::Start;
            self.suite_pending = false;
        }
        let expected = self.suite_pending;
        self.suite_pending = false;
        let mut top = self.suites.last().unwrap().indent;
        if indent.column > top.column {
            self.suites.push(Suite {
                indent,
                first: expected && indent.alternate > top.alternate,
            });
            return;
        }
        while indent.column < top.column {
            self.suites.pop();
            self.input.charge(1);
            if self.input.late {
                return;
            }
            top = self.suites.last().unwrap().indent;
        }
        if indent != top || expected {
            self.suites.last_mut().unwrap().first = false;
        }
    }

    /// Reads a word, literal, or delimiter that affects the current statement.
    fn read_token(&mut self, byte: u8) -> bool {
        let start = self.input.at;
        self.start_statement(start);
        let token = if matches!(byte, b'\'' | b'"') {
            return self.read_literal(Literal::plain());
        } else if byte.is_ascii_alphanumeric() || byte == b'_' || byte >= 0x80 {
            let word = self.input.read_word();
            if let Some(literal) = Literal::from_prefix(word)
                && matches!(self.input.peek(), Some(b'\'' | b'"'))
            {
                return self.read_literal(literal);
            }
            word.chars()
                .next()
                .filter(|&character| is_identifier_start(character))
                .map_or(Token::Other, |_| Token::Word(word))
        } else if self.input.starts_with(b"->") {
            self.input.advance(2);
            Token::Arrow
        } else {
            self.input.advance(1);
            Token::Mark(byte)
        };

        if self.groups.is_empty() {
            self.suite_pending = self.header.read(token);
        }
        if let Some(closing) = match_closing_delimiter(byte) {
            self.groups.push(closing);
        } else if matches!(byte, b')' | b']' | b'}') {
            if self.groups.last() == Some(&byte) {
                self.groups.pop();
            } else {
                self.groups.clear();
                self.finish_docstring(false);
            }
        }
        if let Some(candidate) = &mut self.docstring
            && !candidate.read(token, self.input.at)
        {
            self.finish_docstring(false);
        }
        true
    }

    /// Uses the first statement of an indented or same-line suite only once.
    fn start_statement(&mut self, start: usize) {
        if self.groups.is_empty()
            && (std::mem::take(&mut self.suite_pending)
                || std::mem::take(&mut self.suites.last_mut().unwrap().first))
        {
            self.docstring = Some(Docstring {
                start,
                ..Docstring::default()
            });
        }
    }

    /// Reads one literal and marks its content if it can be part of a docstring.
    fn read_literal(&mut self, literal: Literal) -> bool {
        if self.groups.is_empty() {
            self.header.read(Token::Other);
        }
        if !literal.is_docstring()
            || self
                .docstring
                .as_ref()
                .is_some_and(|candidate| candidate.closing)
        {
            self.finish_docstring(false);
        }
        let Some(content) = strings::read(&mut self.input, literal, &mut self.comments) else {
            return false;
        };
        if let Some(candidate) = &mut self.docstring {
            candidate.contents.push(content);
            candidate.end = self.input.at;
        }
        true
    }

    /// Holds comments inside a potential docstring until the expression ends.
    fn read_comment(&mut self) {
        if let Some(comment) = self.input.read_comment() {
            if let Some(candidate) = &mut self.docstring {
                candidate.comments.push(comment);
            } else {
                self.comments.push(comment);
            }
        }
    }

    /// Publishes a complete expression or releases its comments as line comments.
    fn finish_docstring(&mut self, complete: bool) {
        let Some(candidate) = self.docstring.take() else {
            return;
        };
        let accepted = complete && candidate.parentheses == 0 && !candidate.contents.is_empty();
        if accepted {
            self.comments.push(Comment {
                range: candidate.start..candidate.end,
                kind: Kind::Contents(candidate.contents),
            });
        }
        for comment in candidate.comments {
            self.input.charge(1);
            if self.input.late {
                break;
            }
            if !accepted || comment.range.end > candidate.end {
                self.comments.push(comment);
            }
        }
    }
}

/// The original UTF-8 bytes, with a deadline shared by reading and lookahead.
struct Input<'a> {
    text: &'a str,
    at: usize,
    deadline: Instant,
    until_check: usize,
    late: bool,
}

impl<'a> Input<'a> {
    const CHECK_INTERVAL: usize = 4096;

    /// Starts a cursor, checking for a deadline that has already elapsed.
    fn new(text: &'a str, deadline: Instant) -> Self {
        Self {
            text,
            at: if text.starts_with('\u{feff}') {
                '\u{feff}'.len_utf8()
            } else {
                0
            },
            deadline,
            until_check: Self::CHECK_INTERVAL,
            late: Instant::now() >= deadline,
        }
    }

    /// Returns the current physical byte if reading may continue.
    fn peek(&self) -> Option<u8> {
        (!self.late).then(|| self.byte(self.at)).flatten()
    }

    /// Returns a byte at a physical position, without decoding the source.
    fn byte(&self, position: usize) -> Option<u8> {
        self.text.as_bytes().get(position).copied()
    }

    /// Tests a short delimiter at the current cursor.
    fn starts_with(&self, bytes: &[u8]) -> bool {
        self.text.as_bytes()[self.at..].starts_with(bytes)
    }

    /// Returns the byte width of a physical newline, or zero.
    fn newline(&self, position: usize) -> usize {
        match self.byte(position) {
            Some(b'\r') => 1 + usize::from(self.byte(position + 1) == Some(b'\n')),
            Some(b'\n') => 1,
            _ => 0,
        }
    }

    /// Consumes physical bytes and counts the work against the deadline.
    fn advance(&mut self, bytes: usize) {
        self.at += bytes;
        self.charge(bytes);
    }

    /// Checks the clock periodically, including work that does not move the cursor.
    fn charge(&mut self, work: usize) {
        if work >= self.until_check {
            self.late |= Instant::now() >= self.deadline;
            self.until_check = Self::CHECK_INTERVAL;
        } else {
            self.until_check -= work;
        }
    }

    /// Scans indentation, joining explicit continuations at a logical line start.
    fn scan_indent(&mut self, join_lines: bool) -> Indent {
        let mut position = self.at;
        let mut indent = Indent::default();
        let mut continued = None;
        while !self.late {
            match self.byte(position) {
                Some(byte @ (b' ' | b'\t' | 0x0c)) => {
                    indent.count(byte);
                    position += 1;
                    self.charge(1);
                }
                Some(b'\\') if join_lines && self.newline(position + 1) != 0 => {
                    if indent.column != 0 {
                        continued.get_or_insert(Indent {
                            column: indent.column,
                            alternate: indent.column,
                        });
                    }
                    let width = 1 + self.newline(position + 1);
                    position += width;
                    self.charge(width);
                    indent = Indent::default();
                }
                _ => {
                    self.at = position;
                    break;
                }
            }
        }
        continued.unwrap_or(indent)
    }

    /// Tests for a definition at the first token of this physical line.
    fn starts_definition(&mut self) -> bool {
        if self.starts_keyword_at(self.at, "def") || self.starts_keyword_at(self.at, "class") {
            return true;
        }
        if !self.starts_keyword_at(self.at, "async") {
            return false;
        }
        let mut position = self.at + "async".len();
        while !self.late && matches!(self.byte(position), Some(b' ' | b'\t' | 0x0c)) {
            position += 1;
            self.charge(1);
        }
        !self.late && self.starts_keyword_at(position, "def")
    }

    /// Tests for a whole keyword, including its Unicode identifier boundary.
    fn starts_keyword_at(&self, position: usize, keyword: &str) -> bool {
        self.text[position..]
            .strip_prefix(keyword)
            .is_some_and(|tail| !tail.starts_with(is_identifier_continue))
    }

    /// Reads a word as a whole, including any non-ASCII identifier characters.
    fn read_word(&mut self) -> &'a str {
        let start = self.at;
        while let Some(byte) = self.peek() {
            if byte.is_ascii_alphanumeric() || byte == b'_' {
                self.advance(1);
            } else if byte >= 0x80 {
                let character = self.text[self.at..].chars().next().unwrap();
                if self.at != start && !is_identifier_continue(character) {
                    break;
                }
                self.advance(character.len_utf8());
                if self.at == start + character.len_utf8() && !is_identifier_start(character) {
                    break;
                }
            } else {
                break;
            }
        }
        &self.text[start..self.at]
    }

    /// Reads a line comment, leaving the line ending for the caller.
    fn read_comment(&mut self) -> Option<Comment> {
        let start = self.at;
        let shebang = start == 0 && self.starts_with(b"#!");
        while self
            .peek()
            .is_some_and(|byte| !matches!(byte, b'\r' | b'\n'))
        {
            self.advance(1);
        }
        (!shebang && !self.late).then_some(Comment {
            range: start..self.at,
            kind: Kind::Line(LineKind::Python),
        })
    }
}

/// Tests the first character of a Python identifier.
fn is_identifier_start(character: char) -> bool {
    character == '_'
        || character.is_ascii_alphabetic()
        || (!character.is_ascii() && CodePointSetData::new::<XidStart>().contains(character))
}

/// Tests whether a character can continue a Python identifier.
fn is_identifier_continue(character: char) -> bool {
    character == '_'
        || character.is_ascii_alphanumeric()
        || (!character.is_ascii() && CodePointSetData::new::<XidContinue>().contains(character))
}

/// Returns the closing byte of an opening delimiter.
fn match_closing_delimiter(byte: u8) -> Option<u8> {
    match byte {
        b'(' => Some(b')'),
        b'[' => Some(b']'),
        b'{' => Some(b'}'),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
