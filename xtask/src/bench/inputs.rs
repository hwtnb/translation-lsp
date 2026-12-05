//! Deterministic source documents and the comment ranges they should expose.

use clap::ValueEnum;
use serde::{Deserialize, Serialize};

/// A language and source shape supported by the benchmark.
#[derive(Clone, Copy, Debug, ValueEnum)]
pub(super) enum Name {
    #[value(name = "typescript")]
    TypeScript,
    #[value(name = "javascript")]
    JavaScript,
    C,
    Python,
    Rust,
}

impl Name {
    /// The fixture name is also its LSP language identifier.
    pub(super) fn language(self) -> &'static str {
        match self {
            Self::TypeScript => "typescript",
            Self::JavaScript => "javascript",
            Self::C => "c",
            Self::Python => "python",
            Self::Rust => "rust",
        }
    }
}

/// A position in UTF-16 code units. The fixtures contain only ASCII.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub(super) struct Position {
    pub line: u32,
    pub character: u32,
}

/// The full range of a single comment or docstring.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub(super) struct Range {
    pub start: Position,
    pub end: Position,
}

/// A generated document, its expected comment ranges, and the place to edit it.
pub(super) struct Input {
    pub name: Name,
    pub uri: &'static str,
    pub text: String,
    pub comments: Vec<Range>,
    pub edit: Position,
}

/// An independently specified comment line in a repeated block.
struct Comment {
    line: u32,
    indent: u32,
}

/// A source block and the number of copies to use in a document.
struct Fixture {
    uri: &'static str,
    block: &'static str,
    copies: u32,
    comment: Option<Comment>,
}

const TYPESCRIPT: &str = r#"/** Returns the current value for entry NUMBER. Call `reset` to discard it, or use the previous value to retry the request. */
declare function item_NUMBER(value: string): string;

"#;

const JAVASCRIPT: &str = r#"// Convert the value before passing it to the next handler.
export function item_NUMBER(value, options = {}) {
    const details = { value, label: "entry_NUMBER", active: value !== null };
    if (!details.active) {
        return { label: details.label, text: "", active: false };
    }
    const text = String(details.value).trim();
    const label = options.uppercase ? details.label.toUpperCase() : details.label;
    return { label, text: text.replace(/ +/g, " "), active: text.length > 0 };
}

"#;

const C: &str = r#"/** Return the next value if the caller supplied a nonnegative input. */
static int item_NUMBER(int value) {
    if (value < 0) {
        return 0;
    }
    const int adjusted = value + 1;
    return adjusted * 2;
}

"#;

const PYTHON: &str = r#"def item_NUMBER(value):
    """Return the next value if the argument is valid."""
    if value is None:
        return 0
    adjusted = int(value) + 1
    return adjusted * 2

"#;

const RUST: &str = r#"fn item_NUMBER(value: i64) -> i64 {
    let adjusted = value.saturating_add(1);
    adjusted.saturating_mul(2)
}

"#;

const RUST_COMMENT: &str = "// Compute the next value without overflowing.";

impl Name {
    /// Returns the repeated source block and its comment location.
    fn fixture(self) -> Fixture {
        let top = || Some(Comment { line: 0, indent: 0 });
        match self {
            Self::TypeScript => Fixture {
                uri: "file:///x1-bench/large.d.ts",
                block: TYPESCRIPT,
                copies: 12_000,
                comment: top(),
            },
            Self::JavaScript => Fixture {
                uri: "file:///x1-bench/large.js",
                block: JAVASCRIPT,
                copies: 2_800,
                comment: top(),
            },
            Self::C => Fixture {
                uri: "file:///x1-bench/large.c",
                block: C,
                copies: 1_300,
                comment: top(),
            },
            Self::Python => Fixture {
                uri: "file:///x1-bench/large.py",
                block: PYTHON,
                copies: 1_150,
                comment: Some(Comment { line: 1, indent: 4 }),
            },
            Self::Rust => Fixture {
                uri: "file:///x1-bench/large.rs",
                block: RUST,
                copies: 2_300,
                comment: None,
            },
        }
    }
}

impl Range {
    /// Spans a comment on one line, through the end of the line.
    fn on_line(line: u32, indent: u32, length: usize) -> Self {
        Self {
            start: Position {
                line,
                character: indent,
            },
            end: Position {
                line,
                character: length as u32,
            },
        }
    }
}

/// Builds the same source and expected ranges for every candidate server.
pub(super) fn generate(name: Name) -> Input {
    let fixture = name.fixture();
    let mut text = String::with_capacity(fixture.block.len() * fixture.copies as usize);
    let mut comments = Vec::new();
    let block_lines = fixture.block.lines().count() as u32;
    let mut line = 0;
    for number in 0..fixture.copies {
        let block = fixture.block.replace("NUMBER", &format!("{number:05}"));
        if let Some(comment) = &fixture.comment {
            let length = block.lines().nth(comment.line as usize).unwrap().len();
            comments.push(Range::on_line(line + comment.line, comment.indent, length));
        }
        if matches!(name, Name::Rust) && number % 100 == 0 {
            comments.push(Range::on_line(line, 0, RUST_COMMENT.len()));
            text.push_str(RUST_COMMENT);
            text.push('\n');
            line += 1;
        }
        text.push_str(&block);
        line += block_lines;
    }

    let source = text.trim_end_matches('\n');
    let edit = Position {
        line: source.lines().count() as u32 - 1,
        character: source.lines().next_back().unwrap().len() as u32,
    };
    Input {
        name,
        uri: fixture.uri,
        text,
        comments,
        edit,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inputs_have_the_expected_sizes_and_comment_positions() {
        for (name, size, comments, start, stride, prefix) in [
            (Name::TypeScript, 2_148_000, 12_000, (0, 0), 3, "/** "),
            (Name::JavaScript, 1_394_400, 2_800, (0, 0), 11, "// "),
            (Name::C, 282_100, 1_300, (0, 0), 9, "/** "),
            (Name::Python, 201_250, 1_150, (1, 4), 7, "\"\"\""),
            (Name::Rust, 260_981, 23, (0, 0), 501, "// "),
        ] {
            let input = generate(name);
            assert!(input.text.is_ascii());
            assert_eq!(input.text, generate(name).text);
            assert_eq!(input.text.len(), size, "{name:?}");
            assert_eq!(input.comments.len(), comments, "{name:?}");
            let lines: Vec<_> = input.text.lines().collect();
            for (index, range) in input.comments.iter().enumerate() {
                let line = start.0 + index * stride;
                assert_eq!(range.start.line as usize, line, "{name:?}");
                assert_eq!(range.end.line as usize, line, "{name:?}");
                assert_eq!(range.start.character, start.1, "{name:?}");
                assert_eq!(range.end.character as usize, lines[line].len(), "{name:?}");
                assert!(lines[line][start.1 as usize..].starts_with(prefix));
            }

            let row = input.edit.line as usize;
            let column = input.edit.character as usize;
            assert_eq!(input.text.trim_end_matches('\n').lines().count(), row + 1);
            assert_eq!(lines[row].len(), column);
            assert!(input.comments.last().unwrap().end.line < input.edit.line);
        }
    }
}
