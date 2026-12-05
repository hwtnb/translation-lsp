use std::time::Instant;

use icu_properties::{CodePointMapData, props::GeneralCategory};

use super::{Comment, Kind, LineKind};

/// Reads C# comments and keeps their offsets in the original source.
pub(super) fn parse(text: &str, deadline: Instant) -> Option<Vec<Comment>> {
    let mut reader = Reader::new(text, deadline);
    reader.read();
    if reader.recover() {
        reader.read();
    }
    (!reader.input.late && Instant::now() < deadline).then_some(reader.comments)
}

/// The state of a string and the number of braces its interpolation needs.
#[derive(Clone, Copy)]
struct Literal {
    mode: Mode,
    dollars: usize,
    boundary: Option<Boundary>,
}

/// How the current string quotes its contents and whether it can cross lines.
#[derive(Clone, Copy)]
enum Mode {
    Ordinary,
    Verbatim,
    Raw { quotes: usize, multiline: bool },
}

impl Mode {
    /// Whether a newline is part of the text of this string.
    fn is_multiline(self) -> bool {
        matches!(
            self,
            Self::Verbatim
                | Self::Raw {
                    multiline: true,
                    ..
                }
        )
    }
}

/// A conditional directive that might end an unfinished literal's branch.
#[derive(Clone, Copy)]
struct Boundary {
    at: usize,
    conditional_depth: usize,
    comments: usize,
}

/// The constructs nested inside interpolation strings.
#[derive(Clone, Copy)]
enum Frame {
    Literal(Literal),
    Hole(Groups),
    Format,
}

/// Delimiters that keep a colon or closing brace inside an interpolation expression.
#[derive(Clone, Copy, Default)]
struct Groups {
    braces: usize,
    parentheses: usize,
    brackets: usize,
}

impl Groups {
    /// Whether the next separator belongs to the interpolation itself.
    fn is_empty(self) -> bool {
        self.braces == 0 && self.parentheses == 0 && self.brackets == 0
    }

    /// Tracks one delimiter from code in the expression.
    fn read(&mut self, byte: u8) {
        match byte {
            b'{' => self.braces += 1,
            b'}' => self.braces = self.braces.saturating_sub(1),
            b'(' => self.parentheses += 1,
            b')' => self.parentheses = self.parentheses.saturating_sub(1),
            b'[' => self.brackets += 1,
            b']' => self.brackets = self.brackets.saturating_sub(1),
            _ => {}
        }
    }
}

/// The comment reader's output and open constructs.
struct Reader<'a> {
    input: Input<'a>,
    frames: Vec<Frame>,
    comments: Vec<Comment>,
    conditional_depth: usize,
    inactive: bool,
    can_recover: bool,
}

impl<'a> Reader<'a> {
    /// Starts reading at the first character after an optional BOM.
    fn new(text: &'a str, deadline: Instant) -> Self {
        let mut reader = Self {
            input: Input {
                text,
                at: if text.starts_with('\u{feff}') { 3 } else { 0 },
                line_start: true,
                end: text.len(),
                deadline,
                until_check: 0,
                late: false,
            },
            frames: Vec::new(),
            comments: Vec::new(),
            conditional_depth: 0,
            inactive: false,
            can_recover: true,
        };
        reader.input.check_deadline(0);
        reader
    }

    /// Reads the source, restarting code at the end of a known inactive branch.
    fn read(&mut self) {
        loop {
            self.read_until_limit();
            if !self.inactive || self.input.late {
                return;
            }
            self.inactive = false;
            self.frames.clear();
            if self.input.end == self.input.text.len() {
                return;
            }
            self.input.end = self.input.text.len();
            self.input.line_start = true;
        }
    }

    /// Reads tokens up to the cursor's current limit or deadline.
    fn read_until_limit(&mut self) {
        while let Some(byte) = self.input.peek() {
            match self.frames.last().copied() {
                Some(Frame::Literal(literal)) => self.read_string(literal, byte, false),
                Some(Frame::Format) => {
                    let Frame::Literal(literal) = self.frames[self.frames.len() - 2] else {
                        unreachable!("format belongs to an interpolated string");
                    };
                    self.read_string(literal, byte, true);
                }
                Some(Frame::Hole(groups)) => self.read_hole(groups, byte),
                None => self.read_code(byte),
            }
        }
    }

    /// Reads one piece of code in the file or an interpolation.
    fn read_code(&mut self, byte: u8) {
        let start = self.input.at;
        let tail = self.input.tail();
        match byte {
            b'/' if tail.starts_with(b"//") => self.read_line_comment(),
            b'/' if tail.starts_with(b"/*") => self.read_block_comment(),
            b'\'' => self.read_character(),
            b'#' if self.input.line_start && self.frames.is_empty() => {
                let start_of_file =
                    start == 0 || (start == 3 && self.input.text.starts_with('\u{feff}'));
                if tail.starts_with(b"#:") || (start_of_file && tail.starts_with(b"#!")) {
                    self.input.skip_line();
                } else {
                    self.read_directive();
                }
            }
            b'@' if tail.starts_with(b"@\"") => {
                self.input.take_token(2);
                self.open(Mode::Verbatim, 0);
            }
            b'@' if tail.starts_with(b"@$\"") => {
                self.input.take_token(3);
                self.open(Mode::Verbatim, 1);
            }
            b'$' => {
                let dollars = self.input.take_run(b'$', usize::MAX);
                if dollars == 1 && self.input.starts_with(b"@\"") {
                    self.input.take_token(2);
                    self.open(Mode::Verbatim, 1);
                } else if self.input.peek() == Some(b'"') {
                    self.read_string_opening(dollars);
                }
            }
            b'"' => self.read_string_opening(0),
            _ => {
                self.input.take_char();
            }
        }
    }

    /// Reads the quotes at a string's start, including an empty ordinary string.
    fn read_string_opening(&mut self, dollars: usize) {
        let quotes = self.input.take_run(b'"', usize::MAX);
        match quotes {
            0 | 2 => {}
            1 => self.open(Mode::Ordinary, usize::from(dollars == 1)),
            _ => {
                self.input.skip_horizontal_space();
                let multiline = self.input.is_at_newline();
                self.open(Mode::Raw { quotes, multiline }, dollars);
            }
        }
    }

    /// Starts reading literal text.
    fn open(&mut self, mode: Mode, dollars: usize) {
        self.frames.push(Frame::Literal(Literal {
            mode,
            dollars,
            boundary: None,
        }));
    }

    /// Reads literal or format text and switches to code at an interpolation.
    fn read_string(&mut self, literal: Literal, byte: u8, format: bool) {
        match byte {
            b'#' if self.input.line_start && literal.mode.is_multiline() => {
                self.remember_boundary(literal, format);
                self.input.take_token(1);
            }
            b'\\' if matches!(literal.mode, Mode::Ordinary) => {
                self.input.take_token(1);
                self.input.take_char();
            }
            b'"' => {
                let closes = match literal.mode {
                    Mode::Ordinary => {
                        self.input.take_token(1);
                        true
                    }
                    Mode::Verbatim => {
                        let escaped = self.input.starts_with(b"\"\"");
                        self.input.take_token(if escaped { 2 } else { 1 });
                        !escaped
                    }
                    Mode::Raw { quotes, .. } => self.input.take_run(b'"', usize::MAX) >= quotes,
                };
                if closes {
                    self.close_string(format);
                }
            }
            b'{' if !format && literal.dollars != 0 => {
                let braces = self.input.take_run(b'{', usize::MAX);
                let opens = if matches!(literal.mode, Mode::Raw { .. }) {
                    braces >= literal.dollars
                } else {
                    !braces.is_multiple_of(2)
                };
                if opens {
                    self.frames.push(Frame::Hole(Groups::default()));
                }
            }
            b'}' if format => {
                if self.input.take_run(b'}', literal.dollars) == literal.dollars {
                    self.frames.pop();
                }
            }
            _ if !literal.mode.is_multiline() && self.input.is_at_newline() => {
                self.close_string(format);
            }
            _ => {
                self.input.take_char();
            }
        }
    }

    /// Closes a string and any unfinished format on top of it.
    fn close_string(&mut self, format: bool) {
        self.frames.pop();
        if format {
            self.frames.pop();
        }
    }

    /// Reads an interpolation expression, which can contain strings of its own.
    fn read_hole(&mut self, groups: Groups, byte: u8) {
        let Frame::Literal(literal) = self.frames[self.frames.len() - 2] else {
            unreachable!("hole belongs to an interpolated string");
        };
        match byte {
            b'#' if self.input.line_start => {
                self.remember_boundary(literal, true);
                self.input.take_token(1);
            }
            b'}' if groups.braces == 0 => {
                if self.input.take_run(b'}', literal.dollars) == literal.dollars {
                    self.frames.pop();
                }
            }
            b':' if groups.is_empty() => {
                self.input.take_token(1);
                *self.frames.last_mut().unwrap() = Frame::Format;
            }
            b'{' | b'}' | b'(' | b')' | b'[' | b']' => {
                let Some(Frame::Hole(groups)) = self.frames.last_mut() else {
                    unreachable!("reading an interpolation expression");
                };
                groups.read(byte);
                self.input.take_token(1);
            }
            _ => self.read_code(byte),
        }
    }

    /// Reads a character literal and leaves its unescaped line break to code.
    fn read_character(&mut self) {
        self.input.take_token(1);
        while !self.input.is_at_newline() {
            match self.input.take_char() {
                Some('\\') => {
                    self.input.take_char();
                }
                Some('\'') | None => break,
                _ => {}
            }
        }
    }

    /// Records a line comment without its line ending.
    fn read_line_comment(&mut self) {
        let start = self.input.at;
        let opening = if self.input.starts_with(b"///") { 3 } else { 2 };
        self.input.take_token(opening as usize);
        self.input.skip_line();
        self.comments.push(Comment {
            range: start..self.input.at,
            kind: Kind::Line(LineKind::CSharp(opening)),
        });
    }

    /// Records a block comment only after the closing mark has been seen.
    fn read_block_comment(&mut self) {
        let start = self.input.at;
        let opening = if self.input.starts_with(b"/**") { 3 } else { 2 };
        self.input.take_token(2);
        while self.input.peek().is_some() {
            if self.input.starts_with(b"*/") {
                self.input.take_token(2);
                self.comments.push(Comment {
                    range: start..self.input.at,
                    kind: Kind::Block {
                        opening,
                        closed: true,
                    },
                });
                return;
            }
            self.input.take_char();
        }
        if !self.inactive {
            self.can_recover = false;
        }
    }

    /// Reads directive trivia and tracks branches whose condition is literally false.
    fn read_directive(&mut self) {
        self.input.take_token(1);
        self.input.skip_horizontal_space();
        let name = self.input.read_directive_name();
        match name {
            "if" if !self.inactive => self.conditional_depth += 1,
            "endif" if !self.inactive => {
                self.conditional_depth = self.conditional_depth.saturating_sub(1);
            }
            "endregion" | "region" | "error" | "warning" => {
                self.input.skip_horizontal_space();
                if self.input.starts_with(b"//") {
                    self.read_line_comment();
                } else {
                    self.input.skip_line();
                }
                return;
            }
            _ => {}
        }
        let inactive = !self.inactive
            && self.conditional_depth != 0
            && matches!(name, "if" | "elif")
            && self.has_literal_false_condition();
        self.read_directive_tail();
        if inactive {
            self.limit_inactive_branch();
        }
    }

    /// Checks for a single false token followed by line trivia.
    fn has_literal_false_condition(&mut self) -> bool {
        let at = self.input.at;
        self.input.skip_horizontal_space();
        let is_false = self.input.read_directive_name() == "false";
        self.input.skip_horizontal_space();
        let alone = self.input.is_at_newline()
            || self.input.peek().is_none()
            || self.input.starts_with(b"//");
        self.input.at = at;
        is_false && alone
    }

    /// Reads a directive's remaining tokens and its trailing comment.
    fn read_directive_tail(&mut self) {
        while !self.input.is_at_newline() {
            match self.input.peek() {
                Some(b'/') if self.input.starts_with(b"//") => {
                    self.read_line_comment();
                    return;
                }
                Some(b'"') => {
                    self.input.take_token(1);
                    while !self.input.is_at_newline() {
                        match self.input.take_char() {
                            Some('"') | None => break,
                            _ => {}
                        }
                    }
                }
                Some(_) => {
                    self.input.take_char();
                }
                None => return,
            }
        }
    }

    /// Sets the lexical limit using the physical lines of a disabled branch.
    fn limit_inactive_branch(&mut self) {
        let at = self.input.at;
        let line_start = self.input.line_start;
        let mut nested = 0;
        while self.input.peek().is_some() {
            if self.input.line_start {
                self.input.skip_horizontal_space();
                if self.input.peek() == Some(b'#') {
                    match (self.peek_directive_name(), nested) {
                        ("if", _) => nested += 1,
                        ("endif", 1..) => nested -= 1,
                        ("elif" | "else" | "endif", 0) => break,
                        _ => {}
                    }
                }
            }
            self.input.skip_line();
            self.input.take_char();
        }
        self.input.end = self.input.at;
        self.input.at = at;
        self.input.line_start = line_start;
        self.inactive = true;
    }

    /// Looks ahead from a line's hash without changing where reading continues.
    fn peek_directive_name(&mut self) -> &'a str {
        let at = self.input.at;
        self.input.take_token(1);
        self.input.skip_horizontal_space();
        let name = self.input.read_directive_name();
        self.input.at = at;
        self.input.line_start = true;
        name
    }

    /// Remembers the first possible directive in this multiline literal.
    fn remember_boundary(&mut self, literal: Literal, in_interpolation: bool) {
        if !self.can_recover
            || self.conditional_depth == 0
            || self.inactive
            || literal.boundary.is_some()
        {
            return;
        }
        let at = self.input.at;
        let is_conditional = matches!(self.peek_directive_name(), "if" | "elif" | "else" | "endif");
        if is_conditional {
            let index = self.frames.len() - if in_interpolation { 2 } else { 1 };
            let Frame::Literal(literal) = &mut self.frames[index] else {
                unreachable!("recording a boundary for a literal");
            };
            literal.boundary = Some(Boundary {
                at,
                conditional_depth: self.conditional_depth,
                comments: self.comments.len(),
            });
        }
    }

    /// Resumes at a conditional directive once if an unfinished literal hid it.
    fn recover(&mut self) -> bool {
        if !self.can_recover || self.input.late || Instant::now() >= self.input.deadline {
            return false;
        }
        let mut boundary: Option<Boundary> = None;
        for frame in &self.frames {
            self.input.check_deadline(1);
            if self.input.late {
                return false;
            }
            if let Frame::Literal(literal) = frame
                && let Some(candidate) = literal.boundary
                && boundary.is_none_or(|earliest| candidate.at < earliest.at)
            {
                boundary = Some(candidate);
            }
        }
        let Some(boundary) = boundary else {
            return false;
        };
        self.can_recover = false;
        self.input.at = boundary.at;
        self.input.line_start = true;
        self.conditional_depth = boundary.conditional_depth;
        self.comments.truncate(boundary.comments);
        self.frames.clear();
        true
    }
}

/// A UTF-8 cursor with a deadline budget shared by normal reading and rescans.
struct Input<'a> {
    text: &'a str,
    at: usize,
    line_start: bool,
    end: usize,
    deadline: Instant,
    until_check: usize,
    late: bool,
}

impl<'a> Input<'a> {
    /// Returns the bytes available before the current lexical limit.
    fn tail(&self) -> &'a [u8] {
        &self.text.as_bytes()[self.at..self.end]
    }

    /// Returns the byte at the current position before the lexical limit or deadline.
    fn peek(&self) -> Option<u8> {
        if self.late || self.at >= self.end {
            return None;
        }
        self.text.as_bytes().get(self.at).copied()
    }

    /// Whether the source has the given prefix at the current position.
    fn starts_with(&self, prefix: &[u8]) -> bool {
        !self.late && self.tail().starts_with(prefix)
    }

    /// Returns the current character, with a fast path for ASCII.
    fn peek_char(&self) -> Option<char> {
        let byte = self.peek()?;
        if byte.is_ascii() {
            Some(char::from(byte))
        } else {
            self.text[self.at..].chars().next()
        }
    }

    /// Advances over one character and tracks line starts inside literals too.
    fn take_char(&mut self) -> Option<char> {
        let character = self.peek_char()?;
        let len = character.len_utf8();
        self.at += len;
        if is_newline(character) {
            self.line_start = true;
        } else if !is_horizontal_space(character) {
            self.line_start = false;
        }
        self.check_deadline(len);
        Some(character)
    }

    /// Advances over fixed ASCII token bytes, none of which is a line break.
    fn take_token(&mut self, len: usize) {
        if !self.late {
            self.at += len;
            self.line_start = false;
            self.check_deadline(len);
        }
    }

    /// Consumes a run of the given ASCII byte without inspecting it again.
    fn take_run(&mut self, byte: u8, limit: usize) -> usize {
        let start = self.at;
        while self.at - start < limit && self.peek() == Some(byte) {
            self.take_token(1);
        }
        self.at - start
    }

    /// Advances to the next non-space or line ending.
    fn skip_horizontal_space(&mut self) {
        while self.peek_char().is_some_and(is_horizontal_space) {
            self.take_char();
        }
    }

    /// Advances over text up to a line ending.
    fn skip_line(&mut self) {
        while let Some(character) = self.peek_char().filter(|&c| !is_newline(c)) {
            if character.is_ascii() {
                self.take_token(1);
            } else {
                self.take_char();
            }
        }
    }

    /// Whether the cursor is at any of C#'s physical line endings.
    fn is_at_newline(&self) -> bool {
        self.peek_char().is_some_and(is_newline)
    }

    /// Reads a directive word from the source with an identifier boundary.
    fn read_directive_name(&mut self) -> &'a str {
        let start = self.at;
        while self.peek_char().is_some_and(is_directive_name_part)
            || self.starts_with(b"\\u")
            || self.starts_with(b"\\U")
        {
            self.take_char();
        }
        &self.text[start..self.at]
    }

    /// Checks the clock periodically using the amount actually read.
    fn check_deadline(&mut self, bytes: usize) {
        if bytes >= self.until_check {
            self.late |= Instant::now() >= self.deadline;
            self.until_check = 4096;
        } else {
            self.until_check -= bytes;
        }
    }
}

/// Whether this character terminates a C# source line.
fn is_newline(character: char) -> bool {
    matches!(character, '\n' | '\r' | '\u{85}' | '\u{2028}' | '\u{2029}')
}

/// Whether this character is C# horizontal whitespace, including Unicode spaces.
fn is_horizontal_space(character: char) -> bool {
    matches!(
        character,
        ' ' | '\t' | '\u{1a}' | '\u{feff}' | '\u{b}' | '\u{c}' | '\u{a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200a}' | '\u{202f}' | '\u{205f}' | '\u{3000}'
    )
}

/// Whether this character continues a C# directive identifier.
fn is_directive_name_part(character: char) -> bool {
    if character.is_ascii() {
        return character.is_ascii_alphanumeric() || character == '_';
    }
    // Roslyn classifies UTF-16 code units when reading these identifiers.
    character.len_utf16() == 1
        && matches!(
            CodePointMapData::<GeneralCategory>::new().get(character),
            GeneralCategory::UppercaseLetter
                | GeneralCategory::LowercaseLetter
                | GeneralCategory::TitlecaseLetter
                | GeneralCategory::ModifierLetter
                | GeneralCategory::OtherLetter
                | GeneralCategory::LetterNumber
                | GeneralCategory::NonspacingMark
                | GeneralCategory::SpacingMark
                | GeneralCategory::DecimalNumber
                | GeneralCategory::ConnectorPunctuation
                | GeneralCategory::Format
        )
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::{Frame, Reader};

    #[test]
    fn csharp_checks_the_deadline_during_literal_text_and_after_rewinding() {
        let filler = "abcdefghijklmnopqrstuvwxyz".repeat(8192);
        let source = format!("#if UNKNOWN\nvar s = @\"open\n#endif\n// Outside.\n{filler}");
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut reader = Reader::new(&source, deadline);
        reader.read();
        assert!(reader.recover());
        let boundary = reader.input.at;
        assert!(source[boundary..].starts_with("#endif"));
        reader.input.deadline = Instant::now();
        reader.read();
        assert!(reader.input.late);
        assert!(reader.input.at - boundary <= 4096);

        let mut reader = Reader::new(&source, deadline);
        while reader.input.at < 64 {
            let byte = reader.input.peek().unwrap();
            match reader.frames.last().copied() {
                Some(Frame::Literal(literal)) => reader.read_string(literal, byte, false),
                _ => reader.read_code(byte),
            }
        }
        reader.input.deadline = Instant::now();
        reader.read();
        assert!(reader.input.late);
        assert!(reader.input.at <= 4096);
        assert!(!reader.recover());

        let mut reader = Reader::new(&source, deadline);
        reader.input.deadline = Instant::now();
        reader.limit_inactive_branch();
        assert!(reader.input.late);
        assert_eq!(reader.input.at, 0);
        assert!(reader.input.end <= 4096);
    }
}
