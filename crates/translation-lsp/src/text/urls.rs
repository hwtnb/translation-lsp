//! Finds URLs in prose without the surrounding punctuation.

use std::collections::HashMap;

use reqwest::Url;

/// The greatest length of a URL that can become a link.
pub(crate) const MAX_URL: usize = 2048;

/// The start of the scheme of each `://` of `text` that can start a URL, by
/// its `:`. A `://` without a scheme of 2 to 32 characters is left out, and
/// so is every `://` of a stretch of ASCII without whitespace that has more
/// than one, which keeps the matching linear.
pub(crate) fn scheme_starts(text: &str) -> HashMap<usize, usize> {
    ordered_scheme_starts(text).into_iter().collect()
}

/// The same offsets in reading order, for rewriting a passage in one pass.
fn ordered_scheme_starts(text: &str) -> Vec<(usize, usize)> {
    let bytes = text.as_bytes();
    let colons: Vec<usize> = text.match_indices("://").map(|(colon, _)| colon).collect();
    let mut starts = Vec::new();
    let mut index = 0;
    while let Some(&colon) = colons.get(index) {
        let end = colon
            + bytes[colon..]
                .iter()
                .take_while(|b| b.is_ascii_graphic())
                .count();
        let shared = colons[index + 1..]
            .iter()
            .take_while(|&&next| next < end)
            .count();
        if shared == 0 {
            let start = bytes[..colon]
                .iter()
                .rposition(|b| !is_scheme_byte(*b))
                .map_or(0, |before| before + 1);
            if (2..=32).contains(&(colon - start)) && bytes[start].is_ascii_alphabetic() {
                starts.push((colon, start));
            }
        }
        index += shared + 1;
    }
    starts
}

fn is_scheme_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.')
}

/// The byte ranges of written URLs, excluding the punctuation of the
/// sentence. The ranges are indexed by their start in the text.
pub(crate) fn written_url_ranges(text: &str) -> impl Iterator<Item = (usize, usize)> {
    let bytes = text.as_bytes();
    ordered_scheme_starts(text)
        .into_iter()
        .filter_map(move |(colon, start)| {
            let end = colon
                + 3
                + bytes[colon + 3..]
                    .iter()
                    .take(MAX_URL)
                    .take_while(|b| is_url_byte(**b))
                    .count();
            let url = without_sentence_punctuation(&text[start..end]);
            (url.len() > colon - start + 3 && url.len() <= MAX_URL)
                .then_some((start, start + url.len()))
        })
}

/// Whether a URL can have `byte` as written, without percent-encoding.
fn is_url_byte(byte: u8) -> bool {
    byte.is_ascii_graphic()
        && !matches!(
            byte,
            b'<' | b'>' | b'"' | b'`' | b'\\' | b'^' | b'{' | b'}' | b'|' | b'[' | b']'
        )
}

/// `url` without the punctuation at its end that ends a sentence or a
/// parenthesis around it. A `)` stays when it closes a `(` of the URL.
fn without_sentence_punctuation(url: &str) -> &str {
    let bytes = url.as_bytes();
    let opening = bytes.iter().filter(|b| **b == b'(').count();
    let mut closing = bytes.iter().filter(|b| **b == b')').count();
    let mut end = bytes.len();
    while let Some(&last) = bytes[..end].last() {
        match last {
            b'.' | b',' | b':' | b';' | b'!' | b'?' | b'\'' | b'*' | b'_' | b'~' => end -= 1,
            b')' if closing > opening => {
                closing -= 1;
                end -= 1;
            }
            _ => break,
        }
    }
    &url[..end]
}

/// Whether `destination` is a page of the web: `http:` or `https:`, and not
/// on a host that VS Code serves the files of the machine from.
pub(crate) fn is_web_page(destination: &str) -> bool {
    WebAddress::parse(destination) == Some(WebAddress::Page)
}

/// The destinations recognized in an HTTP(S) address.
#[derive(PartialEq, Eq)]
pub(crate) enum WebAddress {
    Page,
    EditorResource,
}

impl WebAddress {
    pub fn parse(destination: &str) -> Option<Self> {
        let url = Url::parse(destination).ok()?;
        if !matches!(url.scheme(), "http" | "https") {
            return None;
        }
        let host = url.host_str()?;
        Some(if host.to_ascii_lowercase().contains("vscode-resource") {
            Self::EditorResource
        } else {
            Self::Page
        })
    }
}
