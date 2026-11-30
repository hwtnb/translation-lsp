//! The blocks of a description, written as Markdown one after another.

use std::mem;

use pulldown_cmark::{Alignment, BlockQuoteKind, CodeBlockKind, Event};

use super::inline::longest_run;

/// The deepest nesting of lists and block quotes that is written. What is
/// nested deeper is written at this depth, so that the length of what is
/// written grows with the length of what was read.
const MAX_DEPTH: usize = 16;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    /// A paragraph, or the text of a list item.
    Text,
    Heading(usize),
    Table,
    Code,
}

/// The blocks written so far and the lists and block quotes open around the
/// next one.
#[derive(Default)]
pub(super) struct Blocks {
    written: String,
    last: Last,
    containers: Vec<Container>,
    lists: Vec<List>,
    /// How many containers deeper than [`MAX_DEPTH`] are open.
    deeper: usize,
    /// Whether there is text besides code and links.
    prose: bool,
}

/// The block written last in a container.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Last {
    #[default]
    Nothing,
    Text,
    Other,
}

/// A list item or a block quote.
struct Container {
    /// What its first line starts with, until it is written. An item without
    /// text or code blocks is left out, so its marker waits for them.
    marker: Option<String>,
    /// What its other lines start with.
    prefix: String,
    /// The line that names what a block quote is, such as a note.
    label: Option<&'static str>,
    last: Last,
    /// The list of an item, by its index in [`Blocks::lists`].
    list: Option<usize>,
    /// The blocks of an item that came before any text or code block.
    held: Vec<(Kind, String)>,
}

struct List {
    /// The number of the next item, in an ordered list.
    number: Option<u64>,
    /// Whether blank lines separate its items.
    loose: bool,
    /// Whether an item was written.
    written: bool,
}

impl Blocks {
    pub fn start_paragraph(&mut self) {
        if let Some(list) = self.containers.last().and_then(|item| item.list) {
            self.lists[list].loose = true;
        }
    }

    pub fn start_quote(&mut self, kind: Option<BlockQuoteKind>) {
        self.start_container(Container {
            marker: Some("> ".into()),
            prefix: "> ".into(),
            label: kind.map(|kind| match kind {
                BlockQuoteKind::Note => "[!NOTE]",
                BlockQuoteKind::Tip => "[!TIP]",
                BlockQuoteKind::Important => "[!IMPORTANT]",
                BlockQuoteKind::Warning => "[!WARNING]",
                BlockQuoteKind::Caution => "[!CAUTION]",
            }),
            last: Last::Nothing,
            list: None,
            held: Vec::new(),
        });
    }

    pub fn start_list(&mut self, first: Option<u64>) {
        self.lists.push(List {
            number: first,
            loose: false,
            written: false,
        });
    }

    pub fn end_list(&mut self) {
        self.lists.pop();
    }

    pub fn start_item(&mut self) {
        // Its number is known once it is written, as items may be left out.
        self.start_container(Container {
            marker: Some(String::new()),
            prefix: String::new(),
            label: None,
            last: Last::Nothing,
            list: self.lists.len().checked_sub(1),
            held: Vec::new(),
        });
    }

    fn start_container(&mut self, container: Container) {
        if self.containers.len() < MAX_DEPTH {
            self.containers.push(container);
        } else {
            self.deeper += 1;
        }
    }

    pub fn end_container(&mut self) {
        if self.deeper > 0 {
            self.deeper -= 1;
        } else {
            self.containers.pop();
        }
    }

    /// Adds text. `prose`: it has text besides code and links.
    pub fn push_text(&mut self, kind: Kind, text: String, prose: bool) {
        if text.is_empty() {
            return;
        }
        let text = match kind {
            Kind::Heading(level) => format!("{} {text}", "#".repeat(level)),
            _ => text,
        };
        self.push(kind, text, prose);
    }

    /// Adds the code block of `events`, as a fenced one.
    pub fn push_code(&mut self, kind: &CodeBlockKind<'_>, events: &[Event<'_>]) {
        let mut code = String::new();
        for event in events {
            if let Event::Text(text) = event {
                code.push_str(text);
            }
        }
        let code = code.replace("\r\n", "\n").replace('\r', "\n");
        let fence = "`".repeat((longest_run(&code, '`') + 1).max(3));
        let language = match kind {
            CodeBlockKind::Fenced(info) => language(info),
            CodeBlockKind::Indented => "",
        };
        let break_before_close = if code.is_empty() || code.ends_with('\n') {
            ""
        } else {
            "\n"
        };
        self.push(
            Kind::Code,
            format!("{fence}{language}\n{code}{break_before_close}{fence}"),
            false,
        );
    }

    /// Adds a table, whose first row is its head. `prose`: as for text.
    pub fn push_table(&mut self, rows: &[Vec<String>], alignment: &[Alignment], prose: bool) {
        let Some(head) = rows.first() else {
            return;
        };
        let marks: Vec<_> = alignment
            .iter()
            .map(|alignment| match alignment {
                Alignment::None => "---",
                Alignment::Left => ":---",
                Alignment::Center => ":---:",
                Alignment::Right => "---:",
            })
            .collect();
        let mut lines = vec![row(head), format!("| {} |", marks.join(" | "))];
        lines.extend(rows[1..].iter().map(|cells| row(cells)));
        self.push(Kind::Table, lines.join("\n"), prose);
    }

    /// The Markdown, or `None` if there is no text besides code and links.
    pub fn finish(self) -> Option<String> {
        self.prose.then_some(self.written)
    }

    fn push(&mut self, kind: Kind, text: String, prose: bool) {
        self.prose |= prose;
        if !prose && kind != Kind::Code {
            match self.containers.last_mut() {
                Some(item) if item.list.is_some() && item.marker.is_some() => {
                    item.held.push((kind, text));
                    return;
                }
                _ if kind == Kind::Text => {
                    // The text of an item that stays is part of it.
                    if !self
                        .containers
                        .last()
                        .is_some_and(|item| item.list.is_some())
                    {
                        return;
                    }
                }
                _ => (),
            }
        }
        for depth in 1..=self.containers.len() {
            for (kind, held) in mem::take(&mut self.containers[depth - 1].held) {
                self.write(depth, kind, &held);
            }
        }
        self.write(self.containers.len(), kind, &text);
    }

    /// Writes a block inside the outermost `depth` containers.
    fn write(&mut self, depth: usize, kind: Kind, text: &str) {
        let opened = self.containers[..depth]
            .iter()
            .take_while(|container| container.marker.is_none())
            .count();
        self.separate(opened, depth, kind);

        let mut line = prefixes(&self.containers[..opened]);
        for index in opened..depth {
            self.open(index, &mut line);
        }
        let rest = prefixes(&self.containers[..depth]);
        for (number, content) in text.split('\n').enumerate() {
            if number > 0 {
                self.written.push('\n');
            }
            let prefix = if number == 0 { &line } else { &rest };
            if content.is_empty() {
                self.written.push_str(prefix.trim_end());
            } else {
                self.written.push_str(prefix);
                self.written.push_str(content);
            }
        }

        let last = match kind {
            Kind::Text => Last::Text,
            Kind::Heading(_) | Kind::Table | Kind::Code => Last::Other,
        };
        for container in &mut self.containers[..depth] {
            container.last = Last::Other;
        }
        self.last = Last::Other;
        if let Some(container) = self.containers[..depth].last_mut() {
            container.last = last;
        }
    }

    /// Ends the block before the next one, which is written inside `depth`
    /// containers, `opened` of which already have a block.
    fn separate(&mut self, opened: usize, depth: usize, kind: Kind) {
        let last = match opened.checked_sub(1) {
            Some(parent) => self.containers[parent].last,
            None => self.last,
        };
        if last == Last::Nothing {
            return;
        }
        self.written.push('\n');
        let tight = |list: Option<usize>| list.is_some_and(|list| !self.lists[list].loose);
        let parent = opened
            .checked_sub(1)
            .and_then(|parent| self.containers[parent].list);
        let first = (opened < depth)
            .then(|| self.containers[opened].list)
            .flatten();
        let next_item = first.is_some_and(|list| self.lists[list].written);
        let joined = if next_item {
            tight(first)
        } else {
            last == Last::Text && tight(parent) && (first.is_some() || kind == Kind::Code)
        };
        if !joined {
            let blank = prefixes(&self.containers[..opened]);
            self.written.push_str(blank.trim_end());
            self.written.push('\n');
        }
    }

    /// Adds the marker of a container that has no block yet to `line`.
    fn open(&mut self, index: usize, line: &mut String) {
        let container = &mut self.containers[index];
        let mut marker = container.marker.take().unwrap_or_default();
        if let Some(list) = container.list {
            let list = &mut self.lists[list];
            list.written = true;
            marker = match &mut list.number {
                Some(number) => {
                    let marker = format!("{number}. ");
                    *number = number.saturating_add(1);
                    marker
                }
                None => "- ".into(),
            };
            container.prefix = " ".repeat(marker.len());
        }
        line.push_str(&marker);
        if let Some(label) = container.label {
            self.written.push_str(line);
            self.written.push_str(label);
            self.written.push('\n');
            *line = prefixes(&self.containers[..=index]);
        }
    }
}

fn prefixes(containers: &[Container]) -> String {
    containers
        .iter()
        .map(|container| container.prefix.as_str())
        .collect()
}

fn row(cells: &[String]) -> String {
    format!("| {} |", cells.join(" | "))
}

/// The language that the info string of a fence names, if it has the form of
/// one.
fn language(info: &str) -> &str {
    let name = info.split_whitespace().next().unwrap_or_default();
    let named = name.bytes().all(|byte| {
        byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'_' | b'#' | b'.')
    });
    if named { name } else { "" }
}
