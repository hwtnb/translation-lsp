//! What a translation of a Hover that another extension shows is sent as. The
//! Markdown of the Hover is written again from how it reads, not cut from its
//! text, so that only what is written here on purpose can leave the editor:
//! text, code, headings, lists, block quotes, tables, emphasis, line breaks,
//! and links to web pages. Images, HTML, rules, the titles of links, and
//! link definitions are left out, and so is a URL of any other kind.

mod blocks;
mod inline;

use std::mem;

use pulldown_cmark::{Alignment, Event, LinkType, Options, Parser, Tag, TagEnd};

use super::{
    markdown::{OPTIONS, parsing_source},
    urls::is_web_page,
};
use blocks::{Blocks, Kind};
use inline::{Inline, Layout, Mark};

/// The Markdown to send for `markdown`, one content of a Hover, or `None` if
/// no text is left in it besides code and links, such as in a signature.
pub(crate) fn extract_description(markdown: &str) -> Option<String> {
    let source = parsing_source(markdown);
    let events: Vec<_> = description_parser(&source).collect();
    let mut extraction = Extraction::default();
    let mut index = 0;
    while index < events.len() {
        index = extraction.read(&events, index);
    }
    extraction.blocks.finish()
}

/// VS Code reads footnote syntax as ordinary paragraphs or link definitions.
fn description_parser(source: &str) -> Parser<'_> {
    Parser::new_ext(source, OPTIONS.difference(Options::ENABLE_FOOTNOTES))
}

#[derive(Default)]
struct Extraction {
    blocks: Blocks,
    inline: Inline,
    /// The rows of the table being read, the first of which is its head.
    table: Vec<Vec<String>>,
    table_alignment: Vec<Alignment>,
    /// Whether the table being read has text besides code and links.
    table_prose: bool,
}

impl Extraction {
    /// Reads the event at `index` and returns the index of the next one to
    /// read.
    fn read(&mut self, events: &[Event<'_>], index: usize) -> usize {
        match &events[index] {
            Event::Start(tag) => return self.start(tag, events, index),
            Event::End(tag) => self.end(*tag),
            Event::Text(text) => self.inline.push_text(text),
            Event::Code(code) => self.inline.push_code(code),
            Event::SoftBreak => self.inline.push_break(false),
            Event::HardBreak => self.inline.push_break(true),
            Event::TaskListMarker(done) => self.inline.push_task_marker(*done),
            // The words around a line break stay apart without its tag.
            Event::InlineHtml(html) if is_line_break(html) => self.inline.push_text(" "),
            Event::InlineHtml(_)
            | Event::Html(_)
            | Event::Rule
            | Event::FootnoteReference(_)
            | Event::InlineMath(_)
            | Event::DisplayMath(_) => (),
        }
        index + 1
    }

    fn start(&mut self, tag: &Tag<'_>, events: &[Event<'_>], index: usize) -> usize {
        match tag {
            Tag::Emphasis => self.inline.open(Mark::Emphasis),
            Tag::Strong => self.inline.open(Mark::Strong),
            Tag::Strikethrough => self.inline.open(Mark::Strikethrough),
            Tag::Link {
                link_type,
                dest_url,
                ..
            } => return self.start_link(*link_type, dest_url, events, index),
            Tag::Image { .. } => return end_of(events, index) + 1,
            Tag::HtmlBlock => {
                self.end_text(Kind::Text);
                return end_of(events, index) + 1;
            }
            Tag::CodeBlock(kind) => {
                self.end_text(Kind::Text);
                let end = end_of(events, index);
                self.blocks.push_code(kind, &events[index + 1..end]);
                return end + 1;
            }
            Tag::Paragraph => {
                self.end_text(Kind::Text);
                self.blocks.start_paragraph();
            }
            Tag::Heading { .. } => {
                self.end_text(Kind::Text);
                self.inline = Inline::new(Layout::Line);
            }
            Tag::BlockQuote(kind) => {
                self.end_text(Kind::Text);
                self.blocks.start_quote(*kind);
            }
            Tag::List(first) => {
                self.end_text(Kind::Text);
                self.blocks.start_list(*first);
            }
            Tag::Item => {
                self.end_text(Kind::Text);
                self.blocks.start_item();
            }
            Tag::Table(alignment) => {
                self.end_text(Kind::Text);
                self.table.clear();
                self.table_alignment.clone_from(alignment);
                self.table_prose = false;
            }
            Tag::TableHead | Tag::TableRow => self.table.push(Vec::new()),
            Tag::TableCell => self.inline = Inline::new(Layout::Cell),
            _ => self.end_text(Kind::Text),
        }
        index + 1
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Emphasis => self.inline.close(Mark::Emphasis),
            TagEnd::Strong => self.inline.close(Mark::Strong),
            TagEnd::Strikethrough => self.inline.close(Mark::Strikethrough),
            TagEnd::Link => self.inline.close_link(),
            TagEnd::Heading(level) => self.end_text(Kind::Heading(level as usize)),
            TagEnd::BlockQuote(_) => {
                self.end_text(Kind::Text);
                self.blocks.end_container();
            }
            TagEnd::List(_) => {
                self.end_text(Kind::Text);
                self.blocks.end_list();
            }
            TagEnd::Item => {
                self.end_text(Kind::Text);
                self.blocks.end_container();
            }
            TagEnd::TableCell => {
                let (cell, prose) = mem::take(&mut self.inline).finish();
                self.table_prose |= prose;
                if let Some(row) = self.table.last_mut() {
                    row.push(cell);
                }
            }
            TagEnd::Table => {
                self.blocks
                    .push_table(&self.table, &self.table_alignment, self.table_prose);
            }
            TagEnd::TableHead | TagEnd::TableRow => (),
            _ => self.end_text(Kind::Text),
        }
    }

    /// Ends the text read so far, if there is any, as a block of `kind`.
    fn end_text(&mut self, kind: Kind) {
        let (text, prose) = mem::take(&mut self.inline).finish();
        self.blocks.push_text(kind, text, prose);
    }

    /// Starts a link. One to a web page keeps its destination, and another
    /// only its text, unless that is a URL or a path itself.
    fn start_link(
        &mut self,
        link_type: LinkType,
        destination: &str,
        events: &[Event<'_>],
        index: usize,
    ) -> usize {
        let web = is_web_page(destination);
        if matches!(link_type, LinkType::Autolink | LinkType::Email) {
            if web && link_type == LinkType::Autolink {
                self.inline.push_autolink(destination);
            }
            return end_of(events, index) + 1;
        }
        if web {
            self.inline.open_link(Some(destination.to_owned()));
            return index + 1;
        }
        let end = end_of(events, index);
        if is_location(&label(&events[index + 1..end])) {
            return end + 1;
        }
        self.inline.open_link(None);
        index + 1
    }
}

/// The index of the event that ends what the event at `start` starts.
fn end_of(events: &[Event<'_>], start: usize) -> usize {
    let mut depth = 0usize;
    for (offset, event) in events[start..].iter().enumerate() {
        match event {
            Event::Start(_) => depth += 1,
            Event::End(_) => depth -= 1,
            _ => (),
        }
        if depth == 0 {
            return start + offset;
        }
    }
    events.len() - 1
}

/// The text that a link of `events` shows.
fn label(events: &[Event<'_>]) -> String {
    let mut label = String::new();
    let mut index = 0;
    while let Some(event) = events.get(index) {
        match event {
            Event::Start(Tag::Image { .. }) => index = end_of(events, index),
            Event::Text(text) | Event::Code(text) => label.push_str(text),
            Event::SoftBreak | Event::HardBreak => label.push(' '),
            Event::InlineHtml(html) if is_line_break(html) => label.push(' '),
            _ => (),
        }
        index += 1;
    }
    label
}

fn is_line_break(html: &str) -> bool {
    html.strip_prefix('<')
        .and_then(|tag| tag.strip_suffix('>'))
        .map(|tag| tag.trim_end_matches('/').trim())
        .is_some_and(|name| name.eq_ignore_ascii_case("br"))
}

/// Whether `label`, the text of a link, has the form of a URL or of an
/// absolute path.
fn is_location(label: &str) -> bool {
    let label = label.trim();
    let bytes = label.as_bytes();
    let home = label == "~" || label.starts_with("~/") || label.starts_with("~\\");
    let root = label.starts_with("\\\\")
        || label
            .strip_prefix('/')
            .is_some_and(|rest| !rest.is_empty() && !rest.starts_with(char::is_whitespace));
    let drive = bytes.len() > 2
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'/' | b'\\');
    home || root || drive || is_url(label)
}

/// Whether `label` has the form of a URL: a scheme and `://`, or, without
/// whitespace, a scheme and `:`, which `::` of a path in code is not.
fn is_url(label: &str) -> bool {
    let Some((scheme, rest)) = label.split_once(':') else {
        return false;
    };
    let named = scheme.len() > 1
        && scheme.starts_with(|first: char| first.is_ascii_alphabetic())
        && scheme
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.'));
    named
        && !rest.is_empty()
        && !rest.starts_with(':')
        && (rest.starts_with("//") || !label.contains(char::is_whitespace))
}

#[cfg(test)]
mod tests;
