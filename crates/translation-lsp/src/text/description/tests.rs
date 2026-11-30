use std::time::{Duration, Instant};

use super::*;

fn extracted(markdown: &str) -> String {
    extract_description(markdown).unwrap_or_else(|| panic!("Nothing to send: {markdown}"))
}

/// What is sent for `markdown`, which is read again as what it was written
/// from.
fn stable(markdown: &str) -> String {
    let sent = extracted(markdown);
    assert_eq!(extracted(&sent), sent, "{markdown}");
    sent
}

#[test]
fn a_typescript_description_keeps_its_text_and_its_example() {
    let markdown = "Adds two numbers and returns the **sum**.\n\nUses `Number` arithmetic. See [the guide](https://example.com/add).\n\n*@param* `left` — The first number.  \n\n*@returns* — The sum of both.  \n\n*@example*  \n```ts\nadd(1, 2); // 3\n```  \n\n*@deprecated* — Use [plus](command:_typescript.openJsDocLink?%5B%7B%22file%22%3A%7B%22fsPath%22%3A%22%2Fhome%2Fme%2Fproject%2Fa.ts%22%7D%7D%5D \"Opens /home/me/project/a.ts\") instead.";
    assert_eq!(
        stable(markdown),
        "Adds two numbers and returns the **sum**.\n\nUses `Number` arithmetic. See [the guide](https://example.com/add).\n\n*@param* `left` — The first number.\n\n*@returns* — The sum of both.\n\n*@example*\n\n```ts\nadd(1, 2); // 3\n```\n\n*@deprecated* — Use plus instead."
    );
}

#[test]
fn a_library_description_keeps_the_link_to_its_page() {
    assert_eq!(
        stable(
            "The **`console.log()`** static method outputs a message to the console.\n\n[MDN Reference](https://developer.mozilla.org/docs/Web/API/console/log_static)"
        ),
        // A paragraph of only a link is left out.
        "The **`console.log()`** static method outputs a message to the console."
    );
}

#[test]
fn a_rust_description_comes_with_its_signature_and_examples() {
    let markdown = "\n```rust\ndemo\n```\n\n```rust\npub fn add(left: u32, right: u32) -> u32\n```\n\n---\n\nAdds two numbers and returns the **sum**.\n\nUses [`u32::wrapping_add`](`u32::wrapping_add`). See <https://example.com/add>.\n\n# Examples\n\n```rust\nassert_eq!(add(1, 2), 3);\n```\n\n# Panics\n\nNever panics.";
    assert_eq!(
        stable(markdown),
        "```rust\ndemo\n```\n\n```rust\npub fn add(left: u32, right: u32) -> u32\n```\n\nAdds two numbers and returns the **sum**.\n\nUses `u32::wrapping_add`. See <https://example.com/add>.\n\n# Examples\n\n```rust\nassert_eq!(add(1, 2), 3);\n```\n\n# Panics\n\nNever panics."
    );
}

#[test]
fn a_c_description_keeps_the_line_breaks_of_its_tags() {
    let markdown = "### function `add`  \n\n---\n→ `int`  \nParameters:  \n- `int left`\n- `int right`\n\nAdds two numbers and returns the sum.  \n@param left The first number.  \n@return The sum of both.  \n\n---\n```cpp\nint add(int left, int right)\n```";
    assert_eq!(
        stable(markdown),
        "### function `add`\n\n→ `int`  \nParameters:\n\nAdds two numbers and returns the sum.  \n@param left The first number.  \n@return The sum of both.\n\n```cpp\nint add(int left, int right)\n```"
    );
}

#[test]
fn a_swift_description_gets_fences_around_its_indented_code() {
    let markdown = "```swift\n@inlinable func map<T, E>(_ transform: (Int) throws(E) -> T) throws(E) -> [T] where E : Error\n```\n\nReturns an array containing the results of mapping the given closure\nover the sequence's elements.\n\n    let cast = [\"Vivien\", \"Marlon\"]\n    let letterCounts = cast.map { $0.count }\n\n    // 'letterCounts' == [6, 6]\n\n- Parameters:\n  - transform: A mapping closure. `transform` accepts an\n    element of this sequence.\n- Returns: An array.";
    assert_eq!(
        stable(markdown),
        "```swift\n@inlinable func map<T, E>(_ transform: (Int) throws(E) -> T) throws(E) -> [T] where E : Error\n```\n\nReturns an array containing the results of mapping the given closure\nover the sequence's elements.\n\n```\nlet cast = [\"Vivien\", \"Marlon\"]\nlet letterCounts = cast.map { $0.count }\n\n// 'letterCounts' == [6, 6]\n```\n\n- Parameters:\n  - transform: A mapping closure. `transform` accepts an\n    element of this sequence.\n- Returns: An array."
    );
}

#[test]
fn a_python_description_has_spaces_for_character_references() {
    let markdown = "```python\n(function) def add(\n    left: int,\n    right: int\n) -> int\n```\n---\nAdd two numbers.\n\n- first item\n- second item\n\nArgs:  \n&nbsp;&nbsp;&nbsp;&nbsp;left: The first number.  \n&nbsp;&nbsp;&nbsp;&nbsp;right: The second number.\n\nIf \\*sort\\_keys\\* is true, `None`.\n\nExample:\n```\n>>> add(1, 2)\n3\n```";
    let sent = stable(markdown);
    assert_eq!(
        sent,
        "```python\n(function) def add(\n    left: int,\n    right: int\n) -> int\n```\n\nAdd two numbers.\n\n- first item\n- second item\n\nArgs:  \n\u{a0}\u{a0}\u{a0}\u{a0}left: The first number.  \n\u{a0}\u{a0}\u{a0}\u{a0}right: The second number.\n\nIf \\*sort_keys\\* is true, `None`.\n\nExample:\n\n```\n>>> add(1, 2)\n3\n```"
    );
    assert!(!sent.contains("&nbsp;"));
}

#[test]
fn a_php_description_keeps_its_emphasis_and_web_link() {
    let markdown = "__add__\n\nAdd two numbers.\n\n```php\n<?php\nfunction add(int $left, int $right): int { }\n```\n\n_@param_ `int $left` The first number.\n\n_@see_ <https://example.com/add>";
    assert_eq!(
        stable(markdown),
        "**add**\n\nAdd two numbers.\n\n```php\n<?php\nfunction add(int $left, int $right): int { }\n```\n\n*@param* `int $left` The first number.\n\n*@see* <https://example.com/add>"
    );
}

#[test]
fn a_go_description_leaves_out_the_file_of_a_link_and_the_link_of_its_package() {
    let markdown = "```go\nfunc Add(left int, right int) int\n```\n\n---\n\nAdd returns the sum of left and right.\n\n  - first item\n  - second item\n\nExample:\n\n\ttotal := Add(1, 2)\n\nDeprecated: use [Sum](file:///home/me/project/demo.go#24,6) instead.\n\n\n---\n\n[`main.Add` on pkg.go.dev](https://pkg.go.dev/demo#Add)";
    assert_eq!(
        stable(markdown),
        "```go\nfunc Add(left int, right int) int\n```\n\nAdd returns the sum of left and right.\n\n- first item\n- second item\n\nExample:\n\n```\ntotal := Add(1, 2)\n```\n\nDeprecated: use Sum instead."
    );
}

#[test]
fn a_java_description_has_characters_for_escapes_and_no_file() {
    let markdown = "**Deprecated.** *use [sum(int)](file:///home/me/project/src/Demo.java#33) instead*\n\nAdds two numbers.\n\n* first item\n* second item\n\n\n     int total = add(1, 2);\n     \n* **Type Parameters:**\n  * **\\<E\\>** the `List`'s element type\n* **Throws:**\n  * NullPointerException - if the element is `null`\n* **Since:**\n  * 9";
    assert_eq!(
        stable(markdown),
        "**Deprecated.** *use sum(int) instead*\n\nAdds two numbers.\n\n- first item\n\n- second item\n\n  int total = add(1, 2);\n\n- **Type Parameters:**\n\n  - **\\<E>** the `List`'s element type\n\n- **Throws:**\n\n  - NullPointerException - if the element is `null`\n\n- **Since:**\n\n  - 9"
    );
    assert_eq!(
        stable("Source: *[java_b6d8cb2b](file:///home/me/project/src/Demo.java#28)*"),
        "Source: *java_b6d8cb2b*"
    );
}

#[test]
fn a_css_description_has_characters_for_escapes_and_no_image() {
    let markdown = "Determines the type of box or boxes that are generated for an element\\.\n\n![Baseline icon](data:image/svg+xml;base64,PHN2Zy8+) _Baseline since 2015_\n\nSyntax: \\[ &lt;display\\-outside&gt; || &lt;display\\-inside&gt; \\]";
    assert_eq!(
        stable(markdown),
        "Determines the type of box or boxes that are generated for an element.\n\n*Baseline since 2015*\n\nSyntax: [ \\<display-outside> || \\<display-inside> \\]"
    );
}

#[test]
fn a_kotlin_description_keeps_names_in_brackets() {
    assert_eq!(
        stable(
            "```kotlin\nfun add(left: Int, right: Int): Int\n```\n---\nAdds two numbers.\n\nLonger description with `code` and [Shape]."
        ),
        "```kotlin\nfun add(left: Int, right: Int): Int\n```\n\nAdds two numbers.\n\nLonger description with `code` and [Shape]."
    );
}

#[test]
fn a_fence_that_starts_inside_a_line_is_text() {
    let markdown = "```csharp\nint Demo.Add(int left, int right)\n```\n\nAdds two numbers, see ``Demo.Sum(System.Int32[])``.\n\nRemarks:  Longer description. ```csharp\nvar total = Demo.Add(1, 2);\n```";
    assert_eq!(
        stable(markdown),
        "```csharp\nint Demo.Add(int left, int right)\n```\n\nAdds two numbers, see `Demo.Sum(System.Int32[])`.\n\nRemarks:  Longer description. \\`\\`\\`csharp\nvar total = Demo.Add(1, 2);\n\n```\n```"
    );
}

#[test]
fn nothing_that_leads_elsewhere_than_the_web_is_sent() {
    for (markdown, sent) in [
        (
            "Use [plus](command:_typescript.openJsDocLink?%5B%22secret%22%5D) instead.",
            "Use plus instead.",
        ),
        (
            "Run <command:workbench.action.quit?secret> now.",
            "Run now.",
        ),
        ("See [it](file:///home/me/secret/a.ts).", "See it."),
        ("See <file:///home/me/secret/a.ts> here.", "See here."),
        ("Write to <me-secret@example.com> today.", "Write to today."),
        (
            "See [file:///home/me/secret/a.ts](file:///home/me/secret/a.ts) here.",
            "See here.",
        ),
        (
            "See [/home/me/secret/a.ts:12](file:///home/me/secret/a.ts#12) here.",
            "See here.",
        ),
        (
            "See [`/home/me/secret/a.ts`](command:secret) here.",
            "See here.",
        ),
        (
            "See [**C:\\secret\\a.ts**](file:///c%3A/secret/a.ts) here.",
            "See here.",
        ),
        (
            "See [\\\\\\\\server\\secret](file://server/secret) here.",
            "See here.",
        ),
        ("See [~/secret](command:a) here.", "See here."),
        ("See [vscode:secret/a](vscode:secret/a) here.", "See here."),
        (
            "See [file:///home/me/my secret/a.ts](command:a) here.",
            "See here.",
        ),
        (
            "An icon ![secret](data:image/svg+xml;base64,c2VjcmV0) here.",
            "An icon here.",
        ),
        (
            "An icon [![secret](data:image/png;base64,c2VjcmV0)](https://example.com/secret) here.",
            "An icon here.",
        ),
        (
            "An icon ![a ![secret](data:a) b](data:secret) here.",
            "An icon here.",
        ),
        (
            "See <a href=\"command:secret\">the guide</a> here.",
            "See the guide here.",
        ),
        (
            "A picture <img src=\"file:///secret.png\" alt=\"secret\"> here.",
            "A picture here.",
        ),
        ("Text <!--moduleHash:secret--> here.", "Text here."),
        (
            "Text.\n\n<div data-path=\"/home/me/secret\">\nsecret\n</div>\n\nMore.",
            "Text.\n\nMore.",
        ),
        (
            "Text.\n\n<!-- secret\n\nsecret -->\n\nMore.",
            "Text.\n\nMore.",
        ),
        (
            "See [the guide](https://example.com/guide \"secret\").",
            "See [the guide](https://example.com/guide).",
        ),
        (
            "See [it][x].\n\n[x]: file:///home/me/secret/a.ts \"secret\"\n[y]: command:secret",
            "See it.",
        ),
        (
            "See [it][x].\n\n[x]: https://example.com/it 'secret'",
            "See [it](https://example.com/it).",
        ),
        (
            "See [the page](https://file%2B.vscode-resource.vscode-cdn.net/home/me/secret/a.png).",
            "See the page.",
        ),
        (
            "See [the page](HTTPS://FILE+.VSCODE-RESOURCE.vscode-cdn.net/secret).",
            "See the page.",
        ),
        (
            "See [the page](https://file+.vscode%2Dresource.vscode-cdn.net/secret).",
            "See the page.",
        ),
        (
            "See <https://file+.vscode-resource.vscode-cdn.net/secret> here.",
            "See here.",
        ),
        ("See [a.ts](src/secret/a.ts) here.", "See a.ts here."),
        ("See [a.ts](#secret) here.", "See a.ts here."),
        (
            "One.\n\n---\n\nTwo.\n\n***\n\nThree.",
            "One.\n\nTwo.\n\nThree.",
        ),
        (
            "Text.\n\n```ts {file:///secret}\nf();\n```",
            "Text.\n\n```ts\nf();\n```",
        ),
        (
            "Text.\n\n```file:///secret\nf();\n```",
            "Text.\n\n```\nf();\n```",
        ),
        ("Text[^1].\n\n[^1]: A note.", "Text[^1].\n\n\\[^1]: A note."),
    ] {
        let extracted = stable(markdown);
        // What was left out of a sentence leaves the spaces around it.
        assert_eq!(extracted.replace("  ", " "), sent, "{markdown}");
        assert!(!extracted.contains("secret"), "{extracted}");
        assert!(!extracted.contains("---"), "{extracted}");
    }
}

#[test]
fn links_to_the_web_keep_their_destinations() {
    for (markdown, sent) in [
        (
            "See [a](https://example.com/a_(b)?c=1&copy=2#d).",
            "See [a](<https://example.com/a_(b)?c=1&copy=2#d>).",
        ),
        (
            "See [a](<https://example.com/a b>).",
            "See [a](<https://example.com/a b>).",
        ),
        (
            "See [a](https://example.com/?a&amp;copy;).",
            "See [a](https://example.com/?a\\&copy;).",
        ),
        (
            "See [a](http://example.com), **[b](https://example.com/b)**!",
            "See [a](http://example.com), **[b](https://example.com/b)**!",
        ),
        (
            "Look\\![a\\]b](https://example.com)",
            "Look\\![a\\]b](https://example.com)",
        ),
        (
            "| A | B |\n|---|---|\n| one | [a](https://example.com/?a\\|b) |",
            "| A | B |\n| --- | --- |\n| one | [a](https://example.com/?a\\|b) |",
        ),
    ] {
        assert_eq!(stable(markdown), sent, "{markdown}");
        let destinations = |markdown: &str| -> Vec<String> {
            description_parser(markdown)
                .filter_map(|event| match event {
                    Event::Start(Tag::Link { dest_url, .. }) => Some(dest_url.into_string()),
                    _ => None,
                })
                .collect()
        };
        assert_eq!(destinations(sent), destinations(markdown), "{markdown}");
    }
}

#[test]
fn contents_without_text_are_not_sent() {
    for markdown in [
        "",
        " \n\t\n",
        "&nbsp;",
        "---",
        "\n```typescript\nfunction plus(a: number, b: number): number\n```\n",
        "```kotlin\nnull\n```",
        "    indented();",
        "`code`",
        "→ `int`",
        "### `add`",
        "[`main.Add` on pkg.go.dev](https://pkg.go.dev/demo#Add)",
        "[Run](command:run?secret) | [Debug](command:debug?secret)",
        "<https://example.com> <https://example.org>",
        "[`a`](https://example.com) `b`",
        "```rust\nfn f()\n```\n\n[Go to Point](command:goto)",
        "- `int left`\n- `int right`",
        "- [x]\n- [ ] `a`",
        "![alt text](https://example.com/a.png)",
        "<div>\ntext in HTML\n</div>",
        "[x]: https://example.com \"title\"",
        "```\nnever closed",
        "|`a`|`b`|\n|---|---|\n|`c`|`d`|",
    ] {
        assert_eq!(extract_description(markdown), None, "{markdown:?}");
    }
}

#[test]
fn text_that_is_written_again_reads_as_the_same_text() {
    for text in [
        "# not a heading",
        "#tag and #1",
        "- not an item",
        "-1 is returned",
        "+ not an item",
        "1. not an item",
        "12) not an item",
        "1.5 times",
        "> not a quote",
        "= not = a heading",
        "====",
        "--- text",
        "| a | b |",
        "|---|---|",
        ":--- text",
        "[x]: https://example.com text",
        "[^1]: text",
        "[ ] text",
        "a * b * c",
        "*not emphasis*",
        "**not strong**",
        "_not emphasis_ but snake_case_name",
        "__init__ text",
        "`not code` text",
        "```not a fence text",
        "~~not struck~~ text",
        "~not struck~ text",
        "text<br>text",
        "a < b && c > d",
        "List<String> text",
        "<https://example.com> text",
        "&amp; &lt; &#65; &copy; text & more;",
        "a[0](b) and [a](b) and a[0][1]",
        "![a](b) text",
        "C:\\Users\\me and \\* and \\",
        "a\\",
        "text \\\\ text",
        "text!",
    ] {
        // Written so that each character is text.
        let escaped: String = text
            .chars()
            .flat_map(|c| {
                let escape = c.is_ascii_punctuation().then_some('\\');
                escape.into_iter().chain([c])
            })
            .collect();
        for (before, after) in [
            ("", ""),
            ("Before.\n\n", "\n\nAfter."),
            ("Before\n", "\nafter."),
            ("- ", ""),
            ("> ", ""),
            ("# ", ""),
            ("**Before ", " after**"),
        ] {
            // A paragraph without words is left out.
            let word = if text.contains(char::is_alphanumeric) {
                ""
            } else {
                " word"
            };
            let sent = stable(&format!("{before}{escaped}{word}{after}"));
            let read: String = description_parser(&sent)
                .map(|event| match event {
                    Event::Text(text) => text.into_string(),
                    Event::SoftBreak => "\n".into(),
                    _ => String::new(),
                })
                .collect();
            assert!(read.contains(text), "{text:?} as {sent:?} reads {read:?}");
        }
    }
}

#[test]
fn blocks_that_are_written_again_read_as_the_same_blocks() {
    for (markdown, sent) in [
        ("Title\n=====\n\nText.", "# Title\n\nText."),
        ("Two\nlines\n---\n\nText.", "## Two lines\n\nText."),
        ("# About C# #\n\nText \\#.", "# About C#\n\nText #."),
        ("# Text \\#\n\nMore.", "# Text \\#\n\nMore."),
        ("> quoted\n> text\n\nMore.", "> quoted\n> text\n\nMore."),
        (
            "> [!NOTE]\n> Read this.\n>\n> And this.",
            "> [!NOTE]\n> Read this.\n>\n> And this.",
        ),
        (
            "- one\n\n  more\n- two\n\n  ```c\n  f();\n\n  g();\n  ```",
            "- one\n\n  more\n\n- two\n\n  ```c\n  f();\n\n  g();\n  ```",
        ),
        (
            "- one\n  ```\n  f();\n  ```\n- > two",
            "- one\n  ```\n  f();\n  ```\n- > two",
        ),
        ("7. one\n8. `two`\n9. three", "7. one\n8. three"),
        (
            "- `name`\n  - The name.\n- `none`\n- `code`\n\n  Its text.",
            "- `name`\n\n  - The name.\n\n- `code`\n\n  Its text.",
        ),
        ("- [x] done\n- [ ] open", "- [x] done\n- [ ] open"),
        (
            "| Name | Text |\n|:--|--:|\n| `a\\|b` | One \\| two. |\n| c |",
            "| Name | Text |\n| :--- | ---: |\n| `a\\|b` | One \\| two. |\n| c |  |",
        ),
        ("~~Old.~~ New.", "~~Old.~~ New."),
        ("Text ``a`b`` and `` `c` ``.", "Text ``a`b`` and `` `c` ``."),
        ("~~~~\n```\n~~~~\n\nText.", "````\n```\n````\n\nText."),
        ("One<br>two<br/>three.", "One two three."),
        ("**Bold <!-- x -->** text.", "**Bold**  text."),
        ("*<!-- x -->* Text.", "Text."),
        (
            "Text.\r\n\r\n```\r\na\r\nb\r\n```\r\n",
            "Text.\n\n```\na\nb\n```",
        ),
        ("Text.\rMore.", "Text.\nMore."),
    ] {
        assert_eq!(stable(markdown), sent, "{markdown:?}");
    }
}

#[test]
fn broken_and_deeply_nested_contents_are_read_in_time_that_grows_with_their_length() {
    const LENGTH: usize = 32 * 1024;
    const MIN_SAMPLE: Duration = Duration::from_millis(20);
    for piece in [
        "```",
        "```\n",
        "text ```js\n",
        "`",
        "`a",
        "``` a `",
        "~~~\n",
        "[",
        "![",
        "[a](",
        "[a](b) ",
        "[/a](file:///b) ",
        "<",
        "<a ",
        "<!--",
        "&",
        "&amp;",
        "*",
        "**a ",
        "*a **b ",
        "a*",
        "_a ",
        "~~a ",
        "*[/a](file:a)*",
        "**[/a](c:d) ",
        "> ",
        ">",
        ">\n",
        "> a\nb\n",
        "- ",
        "- a\n",
        "-\n",
        "1. ",
        "  - a\n",
        "* `a`\n",
        "|",
        "|a",
        "a|b\n-|-\n",
        "|a|b|\n|-|-|\n",
        "# ",
        "#\n",
        "\\",
        "\\\n",
        "a  \n",
        " ",
        "\t",
        "\n",
        "\r",
        "&nbsp;",
        "\u{a0}",
        "[a]: b\n",
        "[^a]: b\n",
        "[^a]",
        "<br>",
        "<div>\n",
        "---\n",
        "===\n",
        "![](a)",
    ] {
        for wrap in [("", ""), ("Text.\n\n", "\n\nText."), ("> > > > ", "\ntext")] {
            let time = |length, runs| {
                let markdown =
                    format!("{}{}{}", wrap.0, piece.repeat(length / piece.len()), wrap.1);
                let started = Instant::now();
                for _ in 0..runs {
                    let written = extract_description(&markdown).map_or(0, |sent| sent.len());
                    assert!(written <= 40 * length, "{piece:?}: {written}");
                }
                started.elapsed()
            };
            let short = time(LENGTH, 1);
            let long = time(2 * LENGTH, 1);
            if long <= short.max(MIN_SAMPLE) * 3 {
                continue;
            }

            // Time equal amounts of text so both measurements span comparable
            // scheduling delays. One 256 KiB input costs about as much as four
            // 64 KiB inputs for linear work, and four times as much for quadratic work.
            let length = 2 * LENGTH;
            let mut small_batch = Duration::MAX;
            let mut large = Duration::MAX;
            for sample in 1..=5 {
                small_batch = small_batch.min(time(length, 4));
                large = large.min(time(4 * length, 1));
                if sample >= 3 && large <= small_batch * 3 {
                    break;
                }
            }
            assert!(
                small_batch < MIN_SAMPLE || large <= small_batch * 3,
                "{piece:?} with {wrap:?}: {small_batch:?} for 4 × 64 KiB, {large:?} for 256 KiB"
            );
        }
    }
    // Quotes of growing depth, with lines that continue the deepest.
    let quotes = ">".repeat(LENGTH / 4) + " a" + &"\nb".repeat(LENGTH / 4);
    assert!(extracted(&quotes).len() < 40 * LENGTH);
    let lists: String = (0..700)
        .map(|depth| " ".repeat(depth * 2) + "- a\n")
        .collect();
    assert!(extracted(&lists).len() < 40 * lists.len());
}

#[test]
fn a_link_definition_can_be_followed_by_visible_indented_code() {
    let markdown =
        "Some text[^note].\n\n[^note]: file:///example/private\n\n    More visible code.";
    let sent = extracted(markdown);
    assert!(!sent.contains("file:///example/private"), "{sent}");
    assert!(sent.contains("```\nMore visible code.\n```"), "{sent}");
}

#[test]
fn only_displayed_label_text_determines_whether_a_location_is_dropped() {
    let markdown = "See [![label](data:x)/home/me/project/a.ts](file:///ignored).";
    assert!(!extracted(markdown).contains("/home/me/project/a.ts"));
}

#[test]
fn code_block_contents_keep_their_final_blank_lines() {
    let markdown = "Explanation.\n\n```ts\n    \n```\n\n```\nline\n\n\n```";
    assert_eq!(stable(markdown), markdown);
}

#[test]
fn table_columns_keep_left_right_and_center_alignment() {
    let markdown = "| Left | Right | Center | Default |\n| :--- | ---: | :---: | --- |\n| one | two | three | four |";
    assert_eq!(stable(markdown), markdown);
}

#[test]
fn unparseable_web_addresses_remain_in_prose() {
    for text in [
        "Connects to http://host:port/path through the proxy.",
        "Defaults to http://localhost:PORT.",
        "Such as http://user:pass@host:port.",
        "Use https://%s/api as a template.",
    ] {
        assert_eq!(extracted(text), text);
    }
}

#[test]
fn rewritten_urls_do_not_join_neighboring_markdown() {
    use pulldown_cmark::{Event, Parser, Tag};

    for source in [
        r"a [r]http://h:p[(x)](command:z)",
        r"a [r]http://x.invalid:port[(file:/etc/passwd)](command:z)",
        r"a \[x\\http://a:b\](command:evil)",
        r"a \\http://a.vscode-resource.b\<b>z",
        r"a [r]http://a.vscode-resource.b[(file:/private)](command:z)",
    ] {
        let sent = extracted(source);
        assert!(
            !Parser::new(&sent).any(|event| matches!(
                event,
                Event::Html(_)
                    | Event::InlineHtml(_)
                    | Event::Start(Tag::Image { .. } | Tag::Link { .. })
            )),
            "{source} became {sent}"
        );
    }

    let text = r"See \\https://example.com/a_b here.";
    assert_eq!(extracted(text), r"See \\<https://example.com/a_b> here.");
}

#[test]
fn prose_footnotes_remain_visible_and_link_definitions_are_omitted() {
    assert_eq!(extract_description("[^1]: file:///x"), None);
    assert_eq!(
        extracted("[^1]: Prior to 1.27.0, Rust was different."),
        r"\[^1]: Prior to 1.27.0, Rust was different."
    );
}
