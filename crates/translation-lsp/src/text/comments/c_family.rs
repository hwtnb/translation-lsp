use std::{str, time::Instant};

use super::{Comment, Kind, LineKind};
use crate::language::Language;

#[derive(PartialEq, Eq)]
enum Directive {
    LineStart,
    Name,
    Header,
    Other,
}

/// Reads C and C++ comments while keeping offsets in the original source.
pub(super) fn parse(language: Language, text: &str, deadline: Instant) -> Option<Vec<Comment>> {
    let mut input = Input {
        bytes: text.as_bytes(),
        at: if text.starts_with('\u{feff}') { 3 } else { 0 },
        deadline,
        steps_until_check: 0,
        late: false,
    };
    let mut comments = Vec::new();
    let mut directive = Directive::LineStart;

    while let Some(byte) = input.peek() {
        let start = input.at;
        let tail = &input.bytes[start..];
        match byte {
            b'\n' => {
                input.advance(byte);
                directive = Directive::LineStart;
            }
            byte if is_horizontal_space(byte) => input.advance(byte),
            byte if !byte.is_ascii() && input.skip_unicode_space() => {}
            b'/' if tail.starts_with(b"//") => {
                input.at += 2;
                while let Some(byte) = input.peek().filter(|&byte| byte != b'\n') {
                    input.advance(byte);
                }
                let prefix = ["///<", "//!<", "///", "//!", "//"]
                    .into_iter()
                    .find(|prefix| tail.starts_with(prefix.as_bytes()))
                    .unwrap();
                comments.push(Comment {
                    range: start..input.at,
                    kind: Kind::Line(LineKind::CFamily(prefix)),
                });
            }
            b'/' if tail.starts_with(b"/*") => {
                input.at += 2;
                while let Some(byte) = input.peek() {
                    if input.bytes[input.at..].starts_with(b"*/") {
                        input.at += 2;
                        let opening = [b"/**<".as_slice(), b"/*!<", b"/**", b"/*!", b"/*"]
                            .into_iter()
                            .find(|prefix| tail.starts_with(prefix))
                            .unwrap()
                            .len() as u8;
                        comments.push(Comment {
                            range: start..input.at,
                            kind: Kind::Block {
                                opening,
                                closed: true,
                            },
                        });
                        break;
                    }
                    input.advance(byte);
                }
            }
            b'#' if directive == Directive::LineStart => {
                input.advance(byte);
                directive = Directive::Name;
            }
            b'%' if directive == Directive::LineStart && tail.starts_with(b"%:") => {
                input.at += 2;
                directive = Directive::Name;
            }
            b'<' if directive == Directive::Header => {
                input.advance(byte);
                input.skip_quoted(b'>', false);
                directive = Directive::Other;
            }
            b'"' | b'\'' => {
                input.advance(byte);
                input.skip_quoted(byte, true);
                directive = Directive::Other;
            }
            b'0'..=b'9' | b'.' => {
                input.advance(byte);
                if byte != b'.' || input.peek().is_some_and(|byte| byte.is_ascii_digit()) {
                    input.skip_number(byte);
                }
                directive = Directive::Other;
            }
            byte if is_identifier_start(byte) => {
                let mut name = [0; b"include_next".len()];
                let size = input.read_identifier(&mut name);
                let name = name.get(..size);
                if directive == Directive::Name
                    && matches!(name, Some(b"include" | b"include_next" | b"import"))
                {
                    directive = Directive::Header;
                } else {
                    if language == Language::Cpp
                        && matches!(name, Some(b"R" | b"u8R" | b"uR" | b"UR" | b"LR"))
                        && input.peek() == Some(b'"')
                    {
                        input.at += 1;
                        input.skip_raw_string();
                    }
                    directive = Directive::Other;
                }
            }
            _ => {
                input.advance(byte);
                directive = Directive::Other;
            }
        }
    }

    (!input.late && Instant::now() < deadline).then_some(comments)
}

/// A cursor over source bytes with line splices removed on demand.
struct Input<'a> {
    bytes: &'a [u8],
    at: usize,
    deadline: Instant,
    steps_until_check: usize,
    late: bool,
}

impl Input<'_> {
    /// Checks the deadline periodically, counting lookahead and rescans as work.
    fn check_deadline(&mut self) -> bool {
        if self.steps_until_check == 0 {
            self.late |= Instant::now() >= self.deadline;
            self.steps_until_check = 4096;
        }
        self.steps_until_check -= 1;
        !self.late
    }

    /// Returns the next logical byte at its physical offset.
    fn peek(&mut self) -> Option<u8> {
        while self.check_deadline() {
            match *self.bytes.get(self.at)? {
                b'\r' => return Some(b'\n'),
                b'\\' => {
                    let mut after = self.at + 1;
                    while self
                        .bytes
                        .get(after)
                        .copied()
                        .is_some_and(is_horizontal_space)
                    {
                        after += 1;
                        if !self.check_deadline() {
                            return None;
                        }
                    }
                    match self.bytes.get(after) {
                        Some(b'\r' | b'\n') => {
                            self.at = after + measure_newline(&self.bytes[after..])
                        }
                        _ => return Some(b'\\'),
                    }
                }
                byte => return Some(byte),
            }
        }
        None
    }

    /// Consumes a byte returned by peek, including both bytes of CRLF.
    fn advance(&mut self, byte: u8) {
        self.at += if byte == b'\n' {
            measure_newline(&self.bytes[self.at..])
        } else {
            1
        };
    }

    /// Skips a quoted token up to its closing marker or the next logical newline.
    fn skip_quoted(&mut self, close: u8, escapes: bool) {
        while let Some(byte) = self.peek().filter(|&byte| byte != b'\n') {
            self.advance(byte);
            if byte == close {
                break;
            }
            if escapes
                && byte == b'\\'
                && let Some(byte) = self.peek().filter(|&byte| byte != b'\n')
            {
                self.advance(byte);
            }
        }
    }

    /// Consumes a non-ASCII whitespace character recognized by Clang.
    fn skip_unicode_space(&mut self) -> bool {
        let width = measure_unicode_space(&self.bytes[self.at..]);
        self.at += width;
        width != 0
    }

    /// Consumes an identifier, retaining only enough bytes to recognize a keyword or prefix.
    fn read_identifier(&mut self, name: &mut [u8]) -> usize {
        let mut size = 0;
        while let Some(byte) = self.peek().filter(|&byte| is_identifier_continue(byte)) {
            if !byte.is_ascii() && measure_unicode_space(&self.bytes[self.at..]) != 0 {
                break;
            }
            if let Some(slot) = name.get_mut(size) {
                *slot = byte;
            }
            size += 1;
            self.advance(byte);
        }
        size
    }

    /// Consumes a preprocessing number, including digit separators and exponent signs.
    fn skip_number(&mut self, mut previous: u8) {
        while let Some(byte) = self.peek() {
            if byte == b'\'' {
                let quote = self.at;
                self.advance(byte);
                let Some(next) = self
                    .peek()
                    .filter(|next| next.is_ascii_alphanumeric() || *next == b'_')
                else {
                    self.at = quote;
                    return;
                };
                self.advance(next);
            } else if byte == b'.'
                || is_identifier_continue(byte)
                    && (byte.is_ascii() || measure_unicode_space(&self.bytes[self.at..]) == 0)
                || matches!(byte, b'+' | b'-') && matches!(previous, b'e' | b'E' | b'p' | b'P')
            {
                self.advance(byte);
            } else {
                break;
            }
            previous = byte;
        }
    }

    /// Skips a C++ raw string in physical bytes, including its delimiter.
    fn skip_raw_string(&mut self) {
        let delimiter = self.at;
        while let Some(&byte) = self.bytes.get(self.at) {
            if byte == b'(' {
                let delimiter = &self.bytes[delimiter..self.at];
                self.at += 1;
                while let Some(&byte) = self.bytes.get(self.at) {
                    if !self.check_deadline() {
                        return;
                    }
                    let tail = &self.bytes[self.at + 1..];
                    self.at += 1;
                    if byte == b')'
                        && tail.starts_with(delimiter)
                        && tail.get(delimiter.len()) == Some(&b'"')
                    {
                        self.at += delimiter.len() + 1;
                        return;
                    }
                }
                return;
            }
            if self.at - delimiter == 16 || !byte.is_ascii_graphic() || matches!(byte, b')' | b'\\')
            {
                break;
            }
            self.at += 1;
        }

        // A quote can be part of a valid delimiter. If it turns out not to be
        // one, recover from the first quote, including those in the candidate.
        self.at = delimiter;
        self.skip_invalid_raw_string();
    }

    /// Recovers from an invalid raw delimiter at the next physical quote.
    fn skip_invalid_raw_string(&mut self) {
        while let Some(&byte) = self.bytes.get(self.at) {
            if !self.check_deadline() {
                break;
            }
            self.at += 1;
            if byte == b'"' {
                break;
            }
        }
    }
}

/// The number of source bytes that make one newline.
fn measure_newline(bytes: &[u8]) -> usize {
    1 + usize::from(bytes.starts_with(b"\r\n"))
}

/// Whitespace permitted between a backslash and newline by Clang.
fn is_horizontal_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | 0x0b | 0x0c)
}

/// The UTF-8 width of a non-ASCII whitespace character in Clang's lexer.
fn measure_unicode_space(bytes: &[u8]) -> usize {
    let width = match bytes.first() {
        Some(0xc2) => 2,
        Some(0xe1..=0xe3) => 3,
        _ => return 0,
    };
    let character = bytes
        .get(..width)
        .and_then(|prefix| str::from_utf8(prefix).ok())
        .and_then(|prefix| prefix.chars().next());
    match character {
        Some(
            '\u{0085}'
            | '\u{00a0}'
            | '\u{1680}'
            | '\u{180e}'
            | '\u{2000}'..='\u{200a}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202f}'
            | '\u{205f}'
            | '\u{3000}',
        ) => width,
        _ => 0,
    }
}

/// Recognizes the start of an identifier, including UTF-8 and Clang's dollar extension.
fn is_identifier_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || matches!(byte, b'_' | b'$') || !byte.is_ascii()
}

/// Recognizes an identifier byte after its start.
fn is_identifier_continue(byte: u8) -> bool {
    is_identifier_start(byte) || byte.is_ascii_digit()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn failed_splice_rescan_checks_the_deadline() {
        let source = format!("\\{}x", " ".repeat(64 << 10));
        let mut input = Input {
            bytes: source.as_bytes(),
            at: 0,
            deadline: Instant::now() + Duration::from_secs(10),
            steps_until_check: 0,
            late: false,
        };

        assert_eq!(input.peek(), Some(b'\\'));
        input.advance(b'\\');
        assert_eq!(input.peek(), Some(b' '));
        input.deadline = Instant::now();
        while let Some(byte) = input.peek() {
            input.advance(byte);
        }
        assert!(input.late);
        assert!(input.at < 8192, "rescan advanced to byte {}", input.at);
    }
}
