mod javascript;
mod rust;
#[cfg(test)]
use javascript::source_type;
use std::{
    cell::Cell,
    ops::Range,
    panic::{self, AssertUnwindSafe},
    sync::Once,
    thread,
    time::{Duration, Instant},
};

use lsp_types::Uri;
use rust_lexer::DocStyle;

use crate::language::Language;
use component::Dialect;

mod c_family;
mod clojure;
mod cmake;
mod component;
mod csharp;
mod css;
mod dart;
mod data;
mod dockerfile;
mod elixir;
mod erlang;
mod fsharp;
mod gleam;
mod glsl;
mod go;
mod graphql;
mod haskell;
mod hcl;
mod html;
mod java;
mod kotlin;
mod lean;
mod lua;
mod make;
mod nix;
mod ocaml;
mod php;
mod powershell;
mod prisma;
mod proto;
mod python;
mod ruby;
mod scala;
mod shell;
mod sql;
mod swift;
mod syntax;
mod xml;
mod zig;

#[derive(Clone, Copy, PartialEq, Eq)]
enum LineKind {
    Rust(Option<DocStyle>),
    JavaScript(u8),
    CSharp(u8),
    CFamily(&'static str),
    Python,
    /// A comment after an opening of this many bytes.
    Plain(u8),
    /// A Haddock comment `-- |` or `-- ^`, after an opening of four bytes.
    /// The `--` lines right after it, which are `Plain(2)`, belong to it.
    Haddock,
}

enum Kind {
    Line(LineKind),
    Block {
        opening: u8,
        closed: bool,
    },
    /// The text of a comment or a docstring lies in these ranges, without the
    /// marks around and between them.
    Contents(Vec<Range<usize>>),
}

struct Comment {
    range: Range<usize>,
    kind: Kind,
}

impl Comment {
    fn line(range: Range<usize>, opening: u8) -> Self {
        Self {
            range,
            kind: Kind::Line(LineKind::Plain(opening)),
        }
    }

    /// The source slices between this comment's delimiters.
    fn contents<'a>(&'a self, text: &'a str) -> impl Iterator<Item = &'a str> {
        let (single, ranges) = match &self.kind {
            Kind::Contents(ranges) => (None, ranges.as_slice()),
            _ => (Some(self.delimited_content(text)), &[][..]),
        };
        single
            .into_iter()
            .chain(ranges.iter().map(|range| &text[range.clone()]))
    }

    /// The content of a comment with opening and closing marks or a line prefix.
    fn delimited_content<'a>(&self, text: &'a str) -> &'a str {
        let opening = match self.kind {
            Kind::Line(LineKind::Rust(style)) => {
                if style.is_some() {
                    3
                } else {
                    2
                }
            }
            Kind::Line(LineKind::Python) => 1,
            Kind::Line(LineKind::Haddock) => 4,
            Kind::Line(LineKind::CFamily(prefix)) => prefix.len() as u8,
            Kind::Line(
                LineKind::JavaScript(opening)
                | LineKind::CSharp(opening)
                | LineKind::Plain(opening),
            )
            | Kind::Block { opening, .. } => opening,
            Kind::Contents(_) => unreachable!("contents are already delimited"),
        } as usize;
        let end = if matches!(self.kind, Kind::Block { .. }) {
            // A GLSL block can end with a line splice between '*' and '/'.
            let source = &text[self.range.clone()];
            let body = source
                .strip_suffix('/')
                .and_then(|prefix| prefix.strip_suffix(['\r', '\n']))
                .and_then(|prefix| {
                    prefix
                        .trim_end_matches(['\\', '\r', '\n'])
                        .strip_suffix('*')
                });
            self.range.start + body.map_or(source.len() - 2, str::len)
        } else {
            self.range.end
        };
        let content = &text[(self.range.start + opening).min(end)..end];
        content.strip_prefix(' ').unwrap_or(content)
    }
}

/// Store only source byte spans and syntax kinds. Bodies and LSP coordinates are
/// produced for the requested group, rather than for every comment in a document.
#[derive(Default)]
pub(crate) struct Comments(Vec<Comment>);

/// Why reading a document gave no comments.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    TimedOut,
    /// Where the panic was raised, as `file:line`.
    Panicked(Option<String>),
}

thread_local! {
    static READING: Cell<bool> = const { Cell::new(false) };
    static PANICKED_AT: Cell<Option<String>> = const { Cell::new(None) };
}

/// The stack of the thread that reads comments. Oxc parses nested code by
/// recursion, with no limit of its own on the depth, so a deeply nested
/// script would overflow the stack of the thread that handles requests,
/// which is 1 MiB on Windows. Only the part of the stack in use takes memory.
const READING_STACK: usize = 256 << 20;

/// A panic message can quote the text being read. While a thread reads
/// comments, keep only the place of its panic; report every other panic as before.
fn keep_reading_panics_quiet() {
    static HOOK: Once = Once::new();
    HOOK.call_once(|| {
        let report = panic::take_hook();
        panic::set_hook(Box::new(move |panic| {
            if READING.get() {
                PANICKED_AT.set(
                    panic
                        .location()
                        .map(|place| format!("{}:{}", place.file(), place.line())),
                );
            } else {
                report(panic);
            }
        }));
    });
}

impl Comments {
    /// The limit starts here. It stops the Tree-sitter languages; no other
    /// reader can be stopped part way.
    pub fn parse(
        language: Language,
        uri: &Uri,
        text: &str,
        limit: Duration,
    ) -> Result<Self, Failure> {
        let deadline = Instant::now() + limit;
        keep_reading_panics_quiet();
        // Reads, and gives the place of a panic if the reading raised one.
        let read = move || {
            READING.set(true);
            let read = panic::catch_unwind(AssertUnwindSafe(|| {
                Self::read(language, uri, text, deadline)
            }));
            READING.set(false);
            read.map_err(|_| PANICKED_AT.take())
        };
        let read = thread::scope(|scope| {
            thread::Builder::new()
                .name("comments".into())
                .stack_size(READING_STACK)
                .spawn_scoped(scope, read)
                .map(|reader| reader.join().unwrap_or(Err(None)))
        })
        // Where no such thread can start, read with the stack there is.
        .unwrap_or_else(|_| read());
        match read {
            Ok(Some(comments)) => Ok(Self(comments)),
            Ok(None) => Err(Failure::TimedOut),
            Err(place) => Err(Failure::Panicked(place)),
        }
    }

    fn read(language: Language, uri: &Uri, text: &str, deadline: Instant) -> Option<Vec<Comment>> {
        match language {
            Language::Python => python::parse(text, deadline),
            Language::C | Language::Cpp => c_family::parse(language, text, deadline),
            Language::CSharp => csharp::parse(text, deadline),
            Language::Rust => Some(rust::parse(text)),
            Language::Go => Some(go::parse(text)),
            Language::Java => Some(java::parse(text)),
            Language::Kotlin => Some(kotlin::parse(text)),
            Language::Swift => Some(swift::parse(text)),
            Language::Html => Some(html::parse(text)),
            Language::Vue => Some(component::parse(Dialect::Vue, text)),
            Language::Svelte => Some(component::parse(Dialect::Svelte, text)),
            Language::Astro => Some(component::parse(Dialect::Astro, text)),
            Language::Css => Some(css::parse(text)),
            Language::Scss => Some(css::parse_with_line_comments(text)),
            Language::Php => Some(php::parse(text)),
            Language::Sql => Some(sql::parse(text)),
            Language::Lua => Some(lua::parse(text)),
            Language::Zig => Some(zig::parse(text)),
            Language::Proto => Some(proto::parse(text)),
            Language::GraphQl => Some(graphql::parse(text)),
            Language::Clojure => Some(clojure::parse(text)),
            Language::Haskell => Some(haskell::parse(text)),
            Language::OCaml | Language::OCamlInterface => Some(ocaml::parse(text)),
            Language::Scala => Some(scala::parse(text)),
            Language::Dart => Some(dart::parse(text)),
            Language::Elixir => Some(elixir::parse(text)),
            Language::Terraform | Language::TerraformVars | Language::Hcl => Some(hcl::parse(text)),
            Language::Nix => Some(nix::parse(text)),
            Language::Prisma => Some(prisma::parse(text)),
            Language::Gleam => Some(gleam::parse(text)),
            Language::Erlang => Some(erlang::parse(text)),
            Language::CMake => Some(cmake::parse(text)),
            Language::Glsl => Some(glsl::parse(text)),
            Language::FSharp => Some(fsharp::parse(text)),
            Language::Lean => Some(lean::parse(text)),
            Language::Xml => Some(xml::parse(text)),
            Language::Make => Some(make::parse(text)),
            Language::Ruby => Some(ruby::parse(text)),
            Language::Json
            | Language::Jsonc
            | Language::Yaml
            | Language::Toml
            | Language::DockerCompose => Some(data::parse(language, text)),
            Language::ShellScript | Language::PowerShell | Language::Dockerfile => {
                // Read these as if a byte order mark were not there.
                let mark = if text.starts_with('\u{feff}') { 3 } else { 0 };
                let text = &text[mark..];
                let mut comments = match language {
                    Language::ShellScript => shell::parse(text),
                    Language::PowerShell => powershell::parse(text),
                    _ => dockerfile::parse(text),
                };
                for comment in &mut comments {
                    comment.range = comment.range.start + mark..comment.range.end + mark;
                }
                Some(comments)
            }
            Language::JavaScript | Language::TypeScript | Language::TypeScriptReact => {
                Some(javascript::parse(language, uri, text))
            }
            Language::Markdown | Language::PlainText => Some(Vec::new()),
        }
    }

    /// A group is a range of comment indices, not a copy of the source or body.
    pub fn at(&self, text: &str, offset: usize) -> Option<Range<usize>> {
        let index = self
            .0
            .partition_point(|comment| comment.range.start <= offset)
            .checked_sub(1)?;
        let comment = &self.0[index];
        let line_end = matches!(comment.kind, Kind::Line(kind)
            if offset == comment.range.end
                && text[offset..].chars().next().is_none_or(|character| line_break(character, kind)));
        if offset > comment.range.end
            || (offset == comment.range.end && !line_end)
            || matches!(comment.kind, Kind::Block { closed: false, .. })
        {
            return None;
        }
        let mut group = index..index + 1;
        while group.start > 0 && self.adjacent(text, group.start - 1, group.start) {
            group.start -= 1;
        }
        while group.end < self.0.len() && self.adjacent(text, group.end - 1, group.end) {
            group.end += 1;
        }
        Some(group)
    }

    /// Every group in order, as [`Comments::at`] finds them, which leaves out
    /// unclosed blocks.
    pub fn groups(&self, text: &str) -> Vec<Range<usize>> {
        let mut groups = Vec::new();
        let mut index = 0;
        while index < self.0.len() {
            match self.at(text, self.0[index].range.start) {
                Some(group) if group.start == index => {
                    index = group.end;
                    groups.push(group);
                }
                _ => index += 1,
            }
        }
        groups
    }

    pub fn range(&self, group: Range<usize>) -> Range<usize> {
        self.0[group.start].range.start..self.0[group.end - 1].range.end
    }

    /// Whether the translated body contains anything after whitespace and its
    /// margin are removed, without building the body.
    pub fn has_body(&self, text: &str, group: Range<usize>) -> bool {
        let first = &self.0[group.start];
        if matches!(first.kind, Kind::Block { .. }) && text[first.range.start..].starts_with("/*") {
            let body = first.delimited_content(text);
            let Some((opening, rest)) = body.split_once(['\r', '\n']) else {
                return !body.trim().is_empty();
            };
            if !opening.trim().is_empty() && !decorative_opening(opening) {
                return true;
            }
            let mut lines = rest.split(['\r', '\n']);
            if lines
                .clone()
                .all(|line| blank_margin(line) || after_star(line).is_some())
            {
                return lines
                    .filter_map(after_star)
                    .any(|line| !line.trim().is_empty());
            }
            return lines.any(|line| !line.trim().is_empty());
        }
        self.0[group]
            .iter()
            .flat_map(|comment| comment.contents(text))
            .any(|part| !part.trim().is_empty())
    }

    /// The text of a group, as it is sent to be translated. The body of a
    /// block comment or a docstring of more than one line leaves out its
    /// margin, as [`without_margin`] does.
    pub fn body(&self, text: &str, group: Range<usize>) -> String {
        let body = self.contents(text, group.clone());
        let comment = &self.0[group.start];
        match comment.kind {
            // Only line comments make groups of more than one.
            Kind::Block { .. } => {
                without_margin(&body, text[comment.range.start..].starts_with("/*"))
            }
            Kind::Contents(_) => without_margin(&body, false),
            _ => body,
        }
    }

    /// The text between the marks of a group, as written.
    fn contents(&self, text: &str, group: Range<usize>) -> String {
        let mut body = String::new();
        for index in group.clone() {
            let comment = &self.0[index];
            if index > group.start {
                let gap = &text[self.0[index - 1].range.end..comment.range.start];
                // Adjacent groups contain exactly one physical newline, followed
                // by the next comment's indent. Keep that original newline.
                body.push_str(&gap[..newline_len(gap).unwrap()]);
            }
            body.extend(comment.contents(text));
        }
        body
    }

    fn adjacent(&self, text: &str, left: usize, right: usize) -> bool {
        let (Kind::Line(left_kind), Kind::Line(right_kind)) =
            (&self.0[left].kind, &self.0[right].kind)
        else {
            return false;
        };
        let joined = match (left_kind, right_kind) {
            (LineKind::Haddock, LineKind::Plain(2)) => true,
            (LineKind::Haddock, _) | (_, LineKind::Haddock) => false,
            _ => left_kind == right_kind,
        };
        if !joined {
            return false;
        }
        // A PHP close tag can end a line comment before the physical newline.
        let gap = &text[self.0[left].range.end..self.0[right].range.start];
        let Some(newline) = newline_len(gap) else {
            return false;
        };
        let indent = |comment: &Comment| {
            let prefix = &text[..comment.range.start];
            let line_start = prefix
                .rfind(|character| line_break(character, *left_kind))
                .map_or(0, |offset| {
                    offset + text[offset..].chars().next().unwrap().len_utf8()
                });
            &text[line_start..comment.range.start]
        };
        let left_indent = indent(&self.0[left]);
        let right_indent = indent(&self.0[right]);
        left_indent == right_indent
            && left_indent.chars().all(char::is_whitespace)
            && &gap[newline..] == right_indent
    }
}

/// Whether this line is empty apart from whitespace used in a comment margin.
fn blank_margin(line: &str) -> bool {
    line.trim_start_matches([' ', '\t']).is_empty()
}

/// Whether the first line of a multiline `/*` comment is part of its opening.
fn decorative_opening(line: &str) -> bool {
    line.trim_matches([' ', '\t'])
        .bytes()
        .all(|byte| matches!(byte, b'*' | b'!'))
}

/// The line after its decorative star, if it starts with one.
fn after_star(line: &str) -> Option<&str> {
    let after = line.trim_start_matches([' ', '\t']).strip_prefix('*')?;
    match after.as_bytes().first() {
        None => Some(after),
        Some(b' ' | b'\t') => Some(&after[1..]),
        Some(_) => None,
    }
}

fn line_break(character: char, kind: LineKind) -> bool {
    matches!(character, '\r' | '\n')
        || matches!(kind, LineKind::JavaScript(_) | LineKind::CSharp(_))
            && matches!(character, '\u{2028}' | '\u{2029}')
        || matches!(kind, LineKind::CSharp(_)) && character == '\u{85}'
}

/// `body` without the margin that the lines of a comment share, if it has more
/// than one line:
///
/// - `stars`, for a comment that opens with `/*`: a first line of only `*`
///   and `!`, the rest of an opening such as `/**` or `/*!`, is blank; and when
///   every line after the first that is not blank starts with whitespace, `*`,
///   and whitespace or its end, that start goes, with at most one whitespace
///   character after the `*`;
/// - the whitespace that the lines after the first that are not blank start
///   with in common goes from each of them, and all whitespace from the start
///   of the first line;
/// - blank lines at the start and the end go, and so does whitespace at the
///   end of the last line.
///
/// Lines end at CR LF, LF, and CR, and keep their endings. Whitespace is
/// spaces and tabs.
fn without_margin(body: &str, stars: bool) -> String {
    let mut lines: Vec<(&str, &str)> = Vec::new();
    let mut rest = body;
    while let Some(end) = rest.find(['\n', '\r']) {
        let ending = if rest[end..].starts_with("\r\n") {
            2
        } else {
            1
        };
        lines.push((&rest[..end], &rest[end..end + ending]));
        rest = &rest[end + ending..];
    }
    if lines.is_empty() {
        return body.to_owned();
    }
    lines.push((rest, ""));
    if stars && decorative_opening(lines[0].0) {
        lines[0].0 = "";
    }
    if stars
        && lines[1..]
            .iter()
            .all(|(line, _)| blank_margin(line) || after_star(line).is_some())
    {
        for (line, _) in &mut lines[1..] {
            *line = after_star(line).unwrap_or(line);
        }
    }
    let indent = lines[1..]
        .iter()
        .filter(|(line, _)| !blank_margin(line))
        .map(|(line, _)| &line[..line.len() - line.trim_start_matches([' ', '\t']).len()])
        .reduce(|common, indent| {
            let shared = common
                .bytes()
                .zip(indent.bytes())
                .take_while(|(left, right)| left == right)
                .count();
            &common[..shared]
        })
        .unwrap_or("");
    lines[0].0 = lines[0].0.trim_start_matches([' ', '\t']);
    for (line, _) in &mut lines[1..] {
        *line = line
            .strip_prefix(indent)
            .unwrap_or(if blank_margin(line) { "" } else { line });
    }
    let first = lines.iter().position(|(line, _)| !blank_margin(line));
    let last = lines.iter().rposition(|(line, _)| !blank_margin(line));
    let (Some(first), Some(last)) = (first, last) else {
        return String::new();
    };
    let mut shaped = String::with_capacity(body.len());
    for (number, (line, ending)) in lines[first..=last].iter().enumerate() {
        if number + first == last {
            shaped.push_str(line.trim_end_matches([' ', '\t']));
        } else {
            shaped.push_str(line);
            shaped.push_str(ending);
        }
    }
    shaped
}

fn newline_len(text: &str) -> Option<usize> {
    if text.starts_with("\r\n") {
        Some(2)
    } else {
        text.chars()
            .next()
            .filter(|&character| {
                matches!(character, '\r' | '\n' | '\u{85}' | '\u{2028}' | '\u{2029}')
            })
            .map(char::len_utf8)
    }
}

#[cfg(test)]
mod tests;
