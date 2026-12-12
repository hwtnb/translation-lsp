use std::{ops::Range as ByteRange, time::Duration};

use lsp_types::{Position, Range, TextDocumentContentChangeEvent, Uri};

use crate::{
    language::Language,
    providers::Source,
    text::{
        comments::{Comments, Failure},
        markdown::prose_ranges,
        term::{is_term, line},
    },
};

mod history;
mod indexed_text;

use history::{History, MAX_EDITS};
use indexed_text::IndexedText;

/// A comment group with words in it.
#[cfg(test)]
#[derive(Debug, PartialEq)]
struct Comment {
    range: Range,
    /// The length of its text in the document, in bytes, which the input
    /// limits apply to.
    length: usize,
    /// The body that a translation of it sends.
    body: String,
}

/// A comment group with words in it, before its body is built.
pub(crate) struct CommentSpan {
    /// The group's UTF-16 range.
    pub range: Range,
    /// The length of the group's source in bytes, for input limits.
    pub length: usize,
    /// Whether the group shares its first or last line with other text.
    pub inline: bool,
    /// The indices in this document's parsed comments.
    group: ByteRange<usize>,
}

/// Looks only as far as the nearest non-space or LSP line break, even
/// when a single line contains many comments.
fn is_inline_comment(text: &str, bytes: ByteRange<usize>) -> bool {
    let on_line = |c: &char| !matches!(c, '\r' | '\n');
    text[..bytes.start]
        .chars()
        .rev()
        .take_while(on_line)
        .any(|c| !c.is_whitespace())
        || text[bytes.end..]
            .chars()
            .take_while(on_line)
            .any(|c| !c.is_whitespace())
}

pub(crate) struct TranslationInput {
    pub source: Source,
    pub is_comment: bool,
}

enum Reading {
    Pending,
    Done(Comments),
    /// Kept across edits, so that a text that cannot be read in time is not
    /// read again at every change.
    Failed,
}

pub(crate) struct Document {
    pub version: i32,
    /// Versions can repeat after didClose/didOpen. This identifies an open lifetime.
    pub session: u64,
    /// `None` for a language ID that `extension.toml` does not register.
    pub language: Option<Language>,
    text: Option<IndexedText>,
    comments: Reading,
    /// CodeLens comment spans, computed on demand for this version.
    comment_ranges: Option<Vec<CommentSpan>>,
    unreported: Option<Failure>,
    markdown_prose: Option<Vec<ByteRange<usize>>>,
    /// The edits since an older version, so that a range of it can be found
    /// in the current text. Emptied when the text is replaced or lost.
    history: History,
}

impl Document {
    pub fn new(version: i32, session: u64, language_id: String, text: String) -> Self {
        Self {
            version,
            session,
            language: Language::of_document(&language_id),
            text: Some(IndexedText::new(text)),
            comments: Reading::Pending,
            comment_ranges: None,
            unreported: None,
            markdown_prose: None,
            history: History::default(),
        }
    }

    pub fn change(
        &mut self,
        version: i32,
        changes: Vec<TextDocumentContentChangeEvent>,
    ) -> Result<(), &'static str> {
        if !matches!(self.comments, Reading::Failed) {
            self.comments = Reading::Pending;
        }
        self.comment_ranges = None;
        self.markdown_prose = None;
        if version <= self.version {
            self.text = None;
            self.history.clear();
            return Err("Document versions must increase; reopen or send a newer full update");
        }
        let previous = self.version;
        self.version = version;
        let mut text = self.text.take();
        // `None` once the whole text is replaced, or once the update has more
        // edits than the history keeps: no older range is followed past that.
        let mut edits = Some(Vec::new());
        let applied: Result<(), &str> = changes.into_iter().try_for_each(|change| {
            if let Some(range) = change.range {
                let current = text.as_mut().ok_or("A full document update is required")?;
                let at = current.replace(range, &change.text)?;
                match &mut edits {
                    Some(list) if list.len() < MAX_EDITS => {
                        list.push(current.edit(range, at, change.text.len()));
                    }
                    Some(_) => edits = None,
                    None => (),
                }
            } else {
                text = Some(IndexedText::new(change.text));
                edits = None;
            }
            Ok(())
        });
        match (applied, edits) {
            (Ok(()), Some(edits)) => self.history.record(previous, edits),
            (applied, _) => {
                self.history.clear();
                applied?;
            }
        }
        self.text = text;
        Ok(())
    }

    /// Where `range` of `version` of the open lifetime `session` is in the
    /// current text: the same range in the current version, and in an older
    /// one if every update since is known and no edit touched the range.
    pub fn current_range(&self, session: u64, version: i32, range: Range) -> Option<Range> {
        if session != self.session || self.text.is_none() {
            return None;
        }
        if version == self.version {
            return Some(range);
        }
        self.history.map(version, range)
    }

    pub fn text(&self) -> Option<&str> {
        self.text.as_ref().map(IndexedText::as_str)
    }

    pub fn supports_document_preview(&self) -> bool {
        self.language.is_some_and(Language::is_prose)
    }

    pub fn full_range(&self) -> Option<Range> {
        let text = self.text.as_ref()?;
        Some(Range::new(
            Position::new(0, 0),
            text.position(text.as_str().len()).ok()?,
        ))
    }

    pub fn offset(&self, position: Position) -> Result<usize, &'static str> {
        self.text
            .as_ref()
            .ok_or("Document is not synchronized")?
            .offset(position)
    }

    pub fn selection(&self, range: Range) -> Result<&str, &'static str> {
        let indexed = self.text.as_ref().ok_or("Document is not synchronized")?;
        let text = indexed.as_str();
        let selected = &text[indexed.range(range)?];
        if selected.trim().is_empty() {
            return Err("Select a nonempty range of text");
        }
        Ok(selected)
    }

    pub fn markdown_selection_is_translatable(
        &mut self,
        range: Range,
    ) -> Result<bool, &'static str> {
        let indexed = self.text.as_ref().ok_or("Document is not synchronized")?;
        let text = indexed.as_str();
        let selected = indexed.range(range)?;
        if self.markdown_prose.is_none() {
            self.markdown_prose = Some(prose_ranges(text)?);
        }
        let prose = self.markdown_prose.as_ref().unwrap();
        let first = prose.partition_point(|span| span.end <= selected.start);
        let expected: Vec<_> = prose[first..]
            .iter()
            .take_while(|span| span.start < selected.end)
            .filter_map(|span| {
                let start = span.start.max(selected.start);
                let end = span.end.min(selected.end);
                let raw = &text[start..end];
                let trimmed = raw.trim();
                if trimmed.is_empty() {
                    return None;
                }
                let start = start + raw.len() - raw.trim_start().len() - selected.start;
                Some(start..start + trimmed.len())
            })
            .collect();
        // Avoid automatically translating fragments whose Markdown interpretation
        // differs from the document, such as the inside of an inline code span.
        Ok(!expected.is_empty() && prose_ranges(&text[selected])? == expected)
    }

    fn read_comments(&mut self, uri: &Uri, limit: Duration) {
        if !matches!(self.comments, Reading::Pending) {
            return;
        }
        let Some(text) = self.text.as_ref() else {
            return;
        };
        let Some(language) = self.language else {
            self.comments = Reading::Done(Comments::default());
            return;
        };
        let read = Comments::parse(language, uri, text.as_str(), limit);
        self.comments = match read {
            Ok(comments) => Reading::Done(comments),
            Err(failure) => {
                self.unreported = Some(failure);
                Reading::Failed
            }
        };
    }

    /// The range of the comment group with words in it that starts at
    /// `position`, if there is one. Only that group is read, not every
    /// comment of the document.
    pub fn comment_starting_at(
        &mut self,
        uri: &Uri,
        position: Position,
        limit: Duration,
    ) -> Option<Range> {
        self.read_comments(uri, limit);
        let indexed = self.text.as_ref()?;
        let Reading::Done(comments) = &self.comments else {
            return None;
        };
        let text = indexed.as_str();
        let offset = indexed.offset(position).ok()?;
        let group = comments.at(text, offset)?;
        let bytes = comments.range(group.clone());
        if bytes.start != offset || comments.body(text, group).trim().is_empty() {
            return None;
        }
        Some(Range::new(position, indexed.position(bytes.end).ok()?))
    }

    /// Whether the comments of this version have been read.
    #[cfg(test)]
    pub fn comments_read(&self) -> bool {
        !matches!(self.comments, Reading::Pending)
    }

    /// A failure to read this document's comments, the first time it is asked for.
    pub fn take_comment_failure(&mut self) -> Option<Failure> {
        self.unreported.take()
    }

    pub fn comment_range(&mut self, uri: &Uri, offset: usize, limit: Duration) -> Option<Range> {
        self.read_comments(uri, limit);
        let indexed = self.text.as_ref()?;
        let text = indexed.as_str();
        let Reading::Done(comments) = &self.comments else {
            return None;
        };
        let bytes = comments.range(comments.at(text, offset)?);
        Some(Range::new(
            indexed.position(bytes.start).ok()?,
            indexed.position(bytes.end).ok()?,
        ))
    }

    /// Reads the ranges of comment groups with words in them for this version.
    pub fn read_comment_ranges(&mut self, uri: &Uri, limit: Duration) {
        self.read_comments(uri, limit);
        self.comment_ranges.get_or_insert_with(|| {
            let (Some(indexed), Reading::Done(comments)) = (&self.text, &self.comments) else {
                return Vec::new();
            };
            let text = indexed.as_str();
            let mut positions = indexed.positions();
            comments
                .groups(text)
                .into_iter()
                .filter_map(|group| {
                    if !comments.has_body(text, group.clone()) {
                        return None;
                    }
                    let bytes = comments.range(group.clone());
                    let range = Range::new(
                        positions.position(bytes.start).ok()?,
                        positions.position(bytes.end).ok()?,
                    );
                    Some(CommentSpan {
                        range,
                        length: bytes.len(),
                        inline: is_inline_comment(text, bytes),
                        group,
                    })
                })
                .collect()
        });
    }

    /// The comment ranges read for this version, in source order.
    pub fn comment_ranges(&self) -> &[CommentSpan] {
        self.comment_ranges.as_deref().unwrap_or_default()
    }

    /// Whether a range, including a selection of part of a comment,
    /// lies entirely inside one inline comment group.
    pub fn inside_inline_comment(&self, range: Range) -> bool {
        let comments = self.comment_ranges();
        let index = comments.partition_point(|comment| comment.range.end <= range.start);
        comments.get(index).is_some_and(|comment| {
            comment.inline && comment.range.start <= range.start && range.end <= comment.range.end
        })
    }

    /// The body sent for a comment span from this version.
    pub fn comment_body(&self, span: &CommentSpan) -> Option<String> {
        let Reading::Done(comments) = &self.comments else {
            return None;
        };
        Some(comments.body(self.text()?, span.group.clone()))
    }

    /// The comment spans and their bodies, for tests of the document reader.
    #[cfg(test)]
    fn comments(&mut self, uri: &Uri, limit: Duration) -> Vec<Comment> {
        self.read_comment_ranges(uri, limit);
        self.comment_ranges()
            .iter()
            .map(|span| Comment {
                range: span.range,
                length: span.length,
                body: self.comment_body(span).unwrap(),
            })
            .collect()
    }

    /// The bodies of the comment groups with words in them, as a translation
    /// of each sends them.
    pub fn comment_bodies(&mut self, uri: &Uri, limit: Duration) -> Vec<String> {
        self.read_comments(uri, limit);
        let (Some(indexed), Reading::Done(comments)) = (self.text.as_ref(), &self.comments) else {
            return Vec::new();
        };
        let text = indexed.as_str();
        comments
            .groups(text)
            .into_iter()
            .map(|group| comments.body(text, group))
            .filter(|body| !body.trim().is_empty())
            .collect()
    }

    pub fn translation_input(
        &mut self,
        uri: &Uri,
        range: Range,
        limit: Duration,
    ) -> Result<TranslationInput, &'static str> {
        let indexed = self.text.as_ref().ok_or("Document is not synchronized")?;
        let bytes = indexed.range(range)?;
        self.read_comments(uri, limit);
        let text = self.text().ok_or("Document is not synchronized")?;
        if let Reading::Done(comments) = &self.comments
            && let Some(group) = comments.at(text, bytes.start)
            && comments.range(group.clone()) == bytes
        {
            return Ok(TranslationInput {
                source: Source::Passage(comments.body(text, group)),
                is_comment: true,
            });
        }
        // Exact comment groups use the same body for Hover and Code Action, so
        // coalescing cannot depend on which operation arrived first.
        let selection = &text[bytes.clone()];
        // The whole document is what `Translate document` sends; a selection
        // of all of it is the same target, so it is translated too.
        let whole = bytes == (0..text.len());
        let source = if !whole && is_term(selection) {
            let start = bytes.start + (selection.len() - selection.trim_start().len());
            let term = selection.trim();
            Source::Term {
                term: term.to_owned(),
                line: line(text, start..start + term.len()).to_owned(),
            }
        } else {
            Source::Passage(selection.to_owned())
        };
        Ok(TranslationInput {
            source,
            is_comment: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    const LIMIT: Duration = Duration::from_secs(60);

    #[test]
    fn comments_list_the_groups_with_words_in_order() {
        let uri: Uri = "untitled:sample".parse().unwrap();
        // A comment of only decorations has no words.
        let text = "// first\n// second\nfn f() {}\n//\n/**\n *\n */\n/* third */ /* open";
        let mut document = Document::new(1, 1, "rust".into(), text.into());
        assert_eq!(
            document.comments(&uri, LIMIT),
            [
                Comment {
                    range: Range::new(Position::new(0, 0), Position::new(1, 9)),
                    length: 18,
                    body: "first\nsecond".to_owned()
                },
                Comment {
                    range: Range::new(Position::new(7, 0), Position::new(7, 11)),
                    length: 11,
                    body: "third ".to_owned()
                },
            ]
        );
    }

    #[test]
    fn many_comments_on_one_line_are_listed_quickly() {
        let uri: Uri = "file:///sample.c".parse().unwrap();
        let piece = "/* note */ x; ";
        let count = 32_000;
        let mut document = Document::new(1, 1, "c".into(), piece.repeat(count));
        // Parsing has its own deadline and can be much slower on a loaded runner.
        document.read_comments(&uri, LIMIT);
        let started = Instant::now();
        let comments = document.comments(&uri, LIMIT);
        let elapsed = started.elapsed();
        eprintln!("Listed {count} comments in {elapsed:?}");
        assert_eq!(comments.len(), count);
        assert_eq!(
            comments.last().unwrap().range.end,
            Position::new(0, ((count - 1) * piece.len() + "/* note */".len()) as u32)
        );
        assert!(elapsed < Duration::from_secs(9), "{elapsed:?}");
    }

    #[test]
    fn many_php_line_comments_on_one_line_are_listed_quickly() {
        let uri: Uri = "file:///sample.php".parse().unwrap();
        let piece = "<?php // note ?> ";
        let count = 32_000;
        let mut document = Document::new(1, 1, "php".into(), piece.repeat(count));
        document.read_comments(&uri, LIMIT);
        let started = Instant::now();
        let comments = document.comments(&uri, LIMIT);
        let elapsed = started.elapsed();
        eprintln!("Listed {count} PHP comments in {elapsed:?}");
        assert_eq!(comments.len(), count);
        let last_start = ((count - 1) * piece.len() + "<?php ".len()) as u32;
        let last_end = last_start + "// note ".len() as u32;
        assert_eq!(
            comments.last().unwrap().range,
            Range::new(Position::new(0, last_start), Position::new(0, last_end))
        );
        assert!(elapsed < Duration::from_secs(9), "{elapsed:?}");
    }

    #[test]
    fn inline_comments_share_the_first_or_last_lsp_line_with_other_text() {
        for (language, source, expected) in [
            ("rust", "// alone", false),
            ("rust", " \t/* alone */\t \u{3000}", false),
            ("rust", "x(); // after", true),
            ("rust", "/* before */ x();", true),
            ("rust", "x(); /* between */ y();", true),
            ("rust", "x(); /* first\nlast */", true),
            ("rust", "/* first\nlast */ x();", true),
            ("rust", "x();\n\t/* first\nlast */  \ny();", false),
            ("html", "<p><!-- note -->", true),
            ("javascript", "x();\u{2028}// first\n// second", true),
            ("csharp", "x();\u{85}// first\n// second", true),
            ("php", "<?php\n// first\n// second ?>", true),
            ("php", "<?php\n// first\n// second\n?>", false),
        ] {
            for ending in ["\n", "\r\n", "\r"] {
                let text = source.replace('\n', ending);
                let uri = "untitled:sample".parse().unwrap();
                let mut document = Document::new(1, 1, language.into(), text.clone());
                document.read_comment_ranges(&uri, LIMIT);
                let [comment] = document.comment_ranges() else {
                    panic!("Expected one group in {text:?}");
                };
                assert_eq!(comment.inline, expected, "{text:?}");
            }
        }
    }

    #[test]
    fn comments_of_only_decorations_have_no_range_in_css() {
        let uri: Uri = "untitled:sample.css".parse().unwrap();
        let text = "/**\n *\n */\na {}\n/**\n * Theme colors.\n */";
        let mut document = Document::new(1, 1, "css".into(), text.into());
        assert_eq!(
            document.comments(&uri, LIMIT),
            [Comment {
                range: Range::new(Position::new(4, 0), Position::new(6, 3)),
                length: 24,
                body: "Theme colors.".to_owned()
            }]
        );
    }

    #[test]
    fn comment_cache_is_lazy_and_invalidated_by_edits_and_broken_sync() {
        let uri: Uri = "untitled:sample".parse().unwrap();
        let original = "🚀(); /* `id` */\r\n  // first\r\n  // second";
        let mut document = Document::new(1, 1, "rust".into(), original.into());
        assert!(matches!(document.comments, Reading::Pending));
        let group = document
            .comment_range(&uri, original.find("// second").unwrap(), LIMIT)
            .unwrap();
        assert_eq!(group, Range::new(Position::new(1, 2), Position::new(2, 11)));
        assert_eq!(
            document
                .translation_input(&uri, group, LIMIT)
                .unwrap()
                .source,
            Source::Passage("first\r\nsecond".into())
        );
        assert_eq!(document.text(), Some(original));
        assert!(matches!(document.comments, Reading::Done(_)));
        let block = document
            .comment_range(&uri, original.find("/*").unwrap(), LIMIT)
            .unwrap();
        assert_eq!(block.start, Position::new(0, 6));
        assert_eq!(
            document
                .translation_input(&uri, block, LIMIT)
                .unwrap()
                .source,
            Source::Passage("`id` ".into())
        );
        for character in 0..=8 {
            let point = Position::new(0, character);
            if let Ok(offset) = document.offset(point) {
                assert_eq!(
                    document.text.as_ref().unwrap().position(offset).unwrap(),
                    point
                );
            }
        }
        assert!(
            document
                .text
                .as_ref()
                .unwrap()
                .position(original.find('\n').unwrap())
                .is_err()
        );
        document
            .change(
                2,
                vec![TextDocumentContentChangeEvent {
                    range: None,
                    range_length: None,
                    text: "let x = \"// hidden\";\n// new".into(),
                }],
            )
            .unwrap();
        assert!(matches!(document.comments, Reading::Pending));
        assert!(document.comment_range(&uri, 9, LIMIT).is_none());
        let new_range = document
            .comment_range(
                &uri,
                document.text().unwrap().find("// new").unwrap(),
                LIMIT,
            )
            .unwrap();
        assert_eq!(
            document
                .translation_input(&uri, new_range, LIMIT)
                .unwrap()
                .source,
            Source::Passage("new".into())
        );
        assert!(document.change(2, Vec::new()).is_err());
        assert!(matches!(document.comments, Reading::Pending));
        assert!(document.comment_range(&uri, 0, LIMIT).is_none());
    }

    #[test]
    fn a_failed_reading_leaves_no_comments_until_the_document_is_reopened() {
        let uri: Uri = "file:///sample.py".parse().unwrap();
        let text = "# Read.\nvalue = 1\n";
        let comment = Range::new(Position::new(0, 0), Position::new(0, 7));
        let changed = |text: &str| {
            vec![TextDocumentContentChangeEvent {
                range: None,
                range_length: None,
                text: text.into(),
            }]
        };
        let mut document = Document::new(1, 1, "python".into(), text.into());
        assert!(document.comment_range(&uri, 0, Duration::ZERO).is_none());
        assert_eq!(document.take_comment_failure(), Some(Failure::TimedOut));
        assert_eq!(document.take_comment_failure(), None);
        // Neither a later request nor an edit reads the text again.
        assert!(document.comment_range(&uri, 0, LIMIT).is_none());
        document.change(2, changed(text)).unwrap();
        assert!(document.comment_range(&uri, 0, LIMIT).is_none());
        let input = document.translation_input(&uri, comment, LIMIT).unwrap();
        assert_eq!(input.source, Source::Passage("# Read.".into()));
        assert!(!input.is_comment);
        assert!(document.change(2, Vec::new()).is_err());
        document.change(3, changed(text)).unwrap();
        assert!(matches!(document.comments, Reading::Failed));
        assert_eq!(document.take_comment_failure(), None);

        let mut reopened = Document::new(1, 2, "python".into(), text.into());
        assert_eq!(reopened.comment_range(&uri, 0, LIMIT), Some(comment));
        let input = reopened.translation_input(&uri, comment, LIMIT).unwrap();
        assert_eq!(input.source, Source::Passage("Read.".into()));
        assert!(input.is_comment);
        assert_eq!(reopened.take_comment_failure(), None);
    }

    #[test]
    fn markdown_prose_cache_is_lazy_and_invalidated_by_edits_and_broken_sync() {
        for ending in ["\n", "\r\n", "\r"] {
            let text =
                format!("```rust{ending}let retry_count = 3;{ending}```{ending}Read 🚀 the guide.");
            let mut document = Document::new(1, 1, "markdown".into(), text.clone());
            let code = Range::new(Position::new(1, 4), Position::new(1, 15));
            assert!(document.markdown_prose.is_none());
            assert!(!document.markdown_selection_is_translatable(code).unwrap());
            let cached = document.markdown_prose.as_ref().unwrap().as_ptr();
            let prose = Range::new(Position::new(3, 5), Position::new(3, 11));
            assert!(document.markdown_selection_is_translatable(prose).unwrap());
            assert_eq!(document.markdown_prose.as_ref().unwrap().as_ptr(), cached);
            assert_eq!(document.selection(prose).unwrap(), "🚀 the");
            document
                .change(
                    2,
                    vec![
                        TextDocumentContentChangeEvent {
                            range: Some(Range::new(Position::new(2, 0), Position::new(2, 3))),
                            range_length: None,
                            text: "End.".into(),
                        },
                        TextDocumentContentChangeEvent {
                            range: Some(Range::new(Position::new(0, 0), Position::new(0, 7))),
                            range_length: None,
                            text: "Opening.".into(),
                        },
                    ],
                )
                .unwrap();
            assert!(document.markdown_prose.is_none());
            assert!(document.markdown_selection_is_translatable(code).unwrap());
            assert!(document.change(2, Vec::new()).is_err());
            assert!(document.markdown_prose.is_none());
            assert!(document.markdown_selection_is_translatable(code).is_err());
            document
                .change(
                    3,
                    vec![TextDocumentContentChangeEvent {
                        range: None,
                        range_length: None,
                        text,
                    }],
                )
                .unwrap();
            assert!(document.markdown_prose.is_none());
            assert!(!document.markdown_selection_is_translatable(code).unwrap());
        }
    }

    #[test]
    fn js_comment_ranges_preserve_utf16_positions_and_unicode_separators() {
        let uri = "file:///sample.jsx".parse().unwrap();
        for ending in ["\n", "\r\n", "\r", "\u{2028}", "\u{2029}"] {
            let text = format!("const s = '🚀';{ending}  // `id`{ending}  // keep 🚀");
            let mut document = Document::new(1, 1, "javascript".into(), text.clone());
            let range = document
                .comment_range(&uri, text.find("// keep").unwrap(), LIMIT)
                .unwrap();
            let start = if matches!(ending, "\u{2028}" | "\u{2029}") {
                Position::new(0, 18)
            } else {
                Position::new(1, 2)
            };
            assert_eq!(range.start, start);
            assert_eq!(
                &text[document.text.as_ref().unwrap().range(range).unwrap()],
                format!("// `id`{ending}  // keep 🚀")
            );
            assert_eq!(
                document
                    .translation_input(&uri, range, LIMIT)
                    .unwrap()
                    .source,
                Source::Passage(format!("`id`{ending}keep 🚀"))
            );
        }
    }

    #[test]
    fn a_comment_starting_at_a_position_is_a_whole_group_with_words() {
        let uri: Uri = "untitled:sample".parse().unwrap();
        let text = "// first\n// second\nfn f() {}\n//\n  /* 🚀 */";
        let mut document = Document::new(1, 1, "rust".into(), text.into());
        let group = Range::new(Position::new(0, 0), Position::new(1, 9));
        assert_eq!(
            document.comment_starting_at(&uri, group.start, LIMIT),
            Some(group)
        );
        // Inside a group, its second line, a comment of only its marks, and
        // code.
        for position in [(0, 3), (1, 0), (3, 0), (2, 0)] {
            let position = Position::new(position.0, position.1);
            assert_eq!(
                document.comment_starting_at(&uri, position, LIMIT),
                None,
                "{position:?}"
            );
        }
        assert_eq!(
            document.comment_starting_at(&uri, Position::new(4, 2), LIMIT),
            Some(Range::new(Position::new(4, 2), Position::new(4, 10)))
        );
        assert_eq!(
            document.comment_starting_at(&uri, Position::new(9, 0), LIMIT),
            None
        );
    }

    #[test]
    fn a_term_is_looked_up_unless_it_is_the_whole_document() {
        let uri = "file:///term.md".parse().unwrap();
        let text = "Welcome\n";
        let mut document = Document::new(1, 1, "markdown".into(), text.into());
        let whole = document.full_range().unwrap();
        assert_eq!(
            document
                .translation_input(&uri, whole, LIMIT)
                .unwrap()
                .source,
            Source::Passage(text.into())
        );
        let word = Range::new(Position::new(0, 0), Position::new(0, 7));
        assert_eq!(
            document
                .translation_input(&uri, word, LIMIT)
                .unwrap()
                .source,
            Source::Term {
                term: "Welcome".into(),
                line: "Welcome".into(),
            }
        );
    }

    #[test]
    fn dense_document_above_one_mebibyte_has_no_document_size_cap() {
        let text = "// line\n/// doc\n".repeat(70_000);
        assert!(text.len() > 1024 * 1024);
        let uri = "file:///dense.rs".parse().unwrap();
        let mut document = Document::new(1, 1, "rust".into(), text);
        let end = document.text().unwrap().len();
        let range = document
            .comment_range(&uri, end - "/// doc\n".len(), LIMIT)
            .unwrap();
        assert_eq!(
            range,
            Range::new(Position::new(139_999, 0), Position::new(139_999, 7))
        );
        assert_eq!(
            document
                .translation_input(&uri, range, LIMIT)
                .unwrap()
                .source,
            Source::Passage("doc".into())
        );
    }

    #[test]
    fn utf16_crlf_and_multiline_selection_preserve_bytes() {
        let text = "前🚀x\r\n\tsecond `name`\r\nlast";
        let indexed = IndexedText::new(text.into());
        let range = Range::new(Position::new(0, 1), Position::new(1, 14));
        assert_eq!(
            &text[indexed.range(range).unwrap()],
            "🚀x\r\n\tsecond `name`"
        );
        assert_eq!(indexed.offset(Position::new(0, 4)).unwrap(), 8);
        assert!(indexed.offset(Position::new(0, 2)).is_err());
        assert!(indexed.offset(Position::new(0, 5)).is_err());
        assert!(indexed.offset(Position::new(3, 0)).is_err());
    }

    #[test]
    fn line_endings_and_eof_are_valid_positions() {
        for ending in ["\n", "\r\n", "\r"] {
            let text = format!("a{ending}🚀{ending}");
            let indexed = IndexedText::new(text.clone());
            assert_eq!(
                indexed.offset(Position::new(1, 2)).unwrap(),
                1 + ending.len() + 4
            );
            assert_eq!(indexed.offset(Position::new(2, 0)).unwrap(), text.len());
        }
        assert_eq!(
            IndexedText::new(String::new())
                .offset(Position::new(0, 0))
                .unwrap(),
            0
        );
        assert!(
            IndexedText::new("abc".into())
                .range(Range::new(Position::new(0, 2), Position::new(0, 1)))
                .is_err()
        );
    }

    #[test]
    fn incremental_edits_use_each_previous_change() {
        let mut document = Document::new(1, 1, "markdown".into(), "前🚀\r\nold".into());
        document
            .change(
                2,
                vec![
                    TextDocumentContentChangeEvent {
                        range: Some(Range::new(Position::new(1, 0), Position::new(1, 3))),
                        range_length: None,
                        text: "new🚀".into(),
                    },
                    TextDocumentContentChangeEvent {
                        range: Some(Range::new(Position::new(1, 3), Position::new(1, 5))),
                        range_length: None,
                        text: "!".into(),
                    },
                ],
            )
            .unwrap();
        assert_eq!(document.text(), Some("前🚀\r\nnew!"));
        assert_eq!(document.version, 2);
    }

    #[test]
    fn invalid_change_discards_partial_edits_and_full_update_recovers_positions() {
        let mut document = Document::new(1, 1, "markdown".into(), "前🚀\r\nold".into());
        let changed = |range, text: &str| TextDocumentContentChangeEvent {
            range,
            range_length: None,
            text: text.into(),
        };
        assert!(
            document
                .change(
                    2,
                    vec![
                        changed(
                            Some(Range::new(Position::new(1, 0), Position::new(1, 3))),
                            "new"
                        ),
                        changed(
                            Some(Range::new(Position::new(0, 2), Position::new(0, 3))),
                            "bad"
                        ),
                    ],
                )
                .is_err()
        );
        assert!(document.text().is_none());
        assert!(document.offset(Position::new(0, 0)).is_err());
        assert!(
            document
                .change(3, vec![changed(Some(Range::default()), "bad")])
                .is_err()
        );
        document.change(4, vec![changed(None, "a\rX\nb")]).unwrap();
        document
            .change(
                5,
                vec![changed(
                    Some(Range::new(Position::new(1, 0), Position::new(1, 1))),
                    "",
                )],
            )
            .unwrap();
        assert_eq!(document.text(), Some("a\r\nb"));
        assert_eq!(document.offset(Position::new(1, 0)).unwrap(), 3);
        assert!(document.change(5, Vec::new()).is_err());
        assert!(document.text().is_none());
    }

    #[test]
    fn bad_edits_disable_selection_until_a_newer_full_update() {
        let mut document = Document::new(1, 1, "markdown".into(), "🚀".into());
        let range = Range::new(Position::new(0, 0), Position::new(0, 2));
        assert!(
            document
                .change(
                    2,
                    vec![TextDocumentContentChangeEvent {
                        range: Some(Range::new(Position::new(0, 1), Position::new(0, 2))),
                        range_length: None,
                        text: String::new(),
                    }]
                )
                .is_err()
        );
        assert!(document.selection(range).is_err());
        document
            .change(
                3,
                vec![TextDocumentContentChangeEvent {
                    range: None,
                    range_length: None,
                    text: "ok".into(),
                }],
            )
            .unwrap();
        assert_eq!(document.selection(range).unwrap(), "ok");
        assert!(document.change(3, Vec::new()).is_err());
        assert!(document.selection(range).is_err());
    }
}
