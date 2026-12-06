use std::ops::Range;

use super::{Comment, Input, match_closing_delimiter};

/// Which string prefixes allow docstrings or create replacement fields.
#[derive(Clone, Copy)]
pub(super) enum Literal {
    Text,
    Bytes,
    Formatted { raw: bool },
}

impl Literal {
    /// An unprefixed string is ordinary text.
    pub(super) fn plain() -> Self {
        Self::Text
    }

    /// Recognizes a complete prefix, without folding a word that cannot fit.
    pub(super) fn from_prefix(word: &str) -> Option<Self> {
        match *word.as_bytes() {
            [b'r' | b'R' | b'u' | b'U'] => Some(Self::Text),
            [b'b' | b'B'] | [b'b' | b'B', b'r' | b'R'] | [b'r' | b'R', b'b' | b'B'] => {
                Some(Self::Bytes)
            }
            [b'f' | b'F' | b't' | b'T'] => Some(Self::Formatted { raw: false }),
            [b'r' | b'R', b'f' | b'F' | b't' | b'T'] | [b'f' | b'F' | b't' | b'T', b'r' | b'R'] => {
                Some(Self::Formatted { raw: true })
            }
            _ => None,
        }
    }

    /// Only ordinary, raw, and Unicode text can form a docstring.
    pub(super) fn is_docstring(self) -> bool {
        matches!(self, Self::Text)
    }
}

/// The delimiter and escape behavior of the surrounding string.
#[derive(Clone, Copy)]
struct Quote {
    byte: u8,
    width: usize,
    literal: Literal,
}

impl Quote {
    /// Reads the opening single or triple quote.
    fn open(input: &mut Input<'_>, literal: Literal) -> Option<Self> {
        let byte = input.peek()?;
        let width = if input.starts_with(&[byte; 3]) { 3 } else { 1 };
        input.advance(width);
        Some(Self {
            byte,
            width,
            literal,
        })
    }

    /// Tests for a closing delimiter of the same width.
    fn closes(self, input: &Input<'_>, byte: u8) -> bool {
        self.byte == byte && (self.width == 1 || input.starts_with(&[byte; 3]))
    }
}

/// A quoted literal, an expression or format specifier, or a group in an expression.
#[derive(Clone, Copy)]
enum Frame {
    Text(Quote),
    Field(Quote),
    Format(Quote),
    Group(u8),
}

/// Reads a string in one pass and returns the range inside its outer quotes.
pub(super) fn read(
    input: &mut Input<'_>,
    literal: Literal,
    comments: &mut Vec<Comment>,
) -> Option<Range<usize>> {
    let opening = Quote::open(input, literal)?;
    let start = input.at;
    if !matches!(literal, Literal::Formatted { .. }) {
        let end = read_plain(input, opening)?;
        return Some(start..end);
    }

    let mut frames = vec![Frame::Text(opening)];
    while let Some(byte) = input.peek() {
        match *frames.last()? {
            Frame::Text(quote) if quote.closes(input, byte) => {
                let end = input.at;
                input.advance(quote.width);
                frames.pop();
                if frames.is_empty() {
                    return Some(start..end);
                }
            }
            Frame::Text(quote) => match byte {
                b'\\' => read_escape(input, quote)?,
                b'\r' | b'\n' if quote.width == 1 => return None,
                b'{' | b'}' if input.starts_with(&[byte; 2]) => input.advance(2),
                b'{' => {
                    input.advance(1);
                    frames.push(Frame::Field(quote));
                }
                b'}' => return None,
                _ => input.advance(1),
            },
            Frame::Format(quote) => match byte {
                b'\\' => read_escape(input, quote)?,
                b'\r' | b'\n' if quote.width == 1 => return None,
                b'{' => {
                    input.advance(1);
                    frames.push(Frame::Field(quote));
                }
                b'}' => {
                    input.advance(1);
                    frames.pop();
                }
                _ if quote.closes(input, byte) => return None,
                _ => input.advance(1),
            },
            Frame::Field(quote) => match byte {
                b':' => {
                    input.advance(1);
                    *frames.last_mut()? = Frame::Format(quote);
                }
                b'}' => {
                    input.advance(1);
                    frames.pop();
                }
                _ => read_expression(input, byte, &mut frames, comments)?,
            },
            Frame::Group(closing) if byte == closing => {
                input.advance(1);
                frames.pop();
            }
            Frame::Group(_) => read_expression(input, byte, &mut frames, comments)?,
        }
    }
    None
}

/// Reads an ordinary quoted literal, including raw text and bytes.
fn read_plain(input: &mut Input<'_>, quote: Quote) -> Option<usize> {
    while let Some(byte) = input.peek() {
        if quote.closes(input, byte) {
            let end = input.at;
            input.advance(quote.width);
            return Some(end);
        }
        match byte {
            b'\\' => read_escape(input, quote)?,
            b'\r' | b'\n' if quote.width == 1 => return None,
            _ => input.advance(1),
        }
    }
    None
}

/// Reads one lexical item in a replacement expression, at any grouping depth.
fn read_expression(
    input: &mut Input<'_>,
    byte: u8,
    frames: &mut Vec<Frame>,
    comments: &mut Vec<Comment>,
) -> Option<()> {
    match byte {
        b'#' => comments.extend(input.read_comment()),
        b')' | b']' | b'}' => return None,
        b'(' | b'[' | b'{' => {
            frames.push(Frame::Group(match_closing_delimiter(byte)?));
            input.advance(1);
        }
        b'\'' | b'"' => {
            let quote = Quote::open(input, Literal::plain())?;
            read_plain(input, quote)?;
        }
        _ if byte.is_ascii_alphanumeric() || byte == b'_' || byte >= 0x80 => {
            let word = input.read_word();
            if let Some(literal) = Literal::from_prefix(word)
                && matches!(input.peek(), Some(b'\'' | b'"'))
            {
                let quote = Quote::open(input, literal)?;
                if matches!(literal, Literal::Formatted { .. }) {
                    frames.push(Frame::Text(quote));
                } else {
                    read_plain(input, quote)?;
                }
            }
        }
        _ => input.advance(1),
    }
    Some(())
}

/// Skips an escaped byte or newline while preserving braces that open fields.
fn read_escape(input: &mut Input<'_>, quote: Quote) -> Option<()> {
    input.advance(1);
    let byte = input.peek()?;
    if let Literal::Formatted { raw } = quote.literal {
        match byte {
            b'{' | b'}' => return Some(()),
            b'N' if !raw && input.starts_with(b"N{") => {
                input.advance(2);
                while let Some(byte) = input.peek() {
                    if byte == b'}' {
                        input.advance(1);
                        return Some(());
                    }
                    if quote.closes(input, byte) || matches!(byte, b'\n' | b'\r') {
                        return None;
                    }
                    input.advance(1);
                }
                return None;
            }
            _ => {}
        }
    }
    let newline = input.newline(input.at);
    input.advance(newline.max(1));
    Some(())
}
