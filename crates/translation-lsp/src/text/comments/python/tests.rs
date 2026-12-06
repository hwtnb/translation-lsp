use std::time::{Duration, Instant};

use super::{Indent, Input, Kind, Reader, Suite, parse};

#[test]
fn formatted_fields_read_comments_but_text_and_format_specifiers_do_not() {
    for prefix in ["f", "rf", "T", "Tr"] {
        let text = format!(
            "{prefix}'{{\n  row['name'] # Field note.\n!r:{{width}}#06x}} {{{{# Text.}}}}' # Tail note.\n"
        );
        let comments = parse(&text, Instant::now() + Duration::from_secs(1)).unwrap();
        let comments: Vec<_> = comments
            .iter()
            .map(|comment| &text[comment.range.clone()])
            .collect();
        assert_eq!(comments, ["# Field note.", "# Tail note."], "{prefix}");
    }
}

#[test]
fn an_identifier_suffix_cannot_start_an_interpolated_string() {
    let text = "名rf'{# Text.' # Tail note.\n";
    let comments = parse(text, Instant::now() + Duration::from_secs(1)).unwrap();
    assert_eq!(comments.len(), 1);
    assert_eq!(&text[comments[0].range.clone()], "# Tail note.");
}

#[test]
fn docstrings_use_suite_position_and_preserve_disjoint_content_ranges() {
    let text = concat!(
        "if ready:\n",
        "\t@decorator\n",
        "\tasync def f() -> lambda a=lambda: 0: a(): (r'First ' # Covered.\n",
        "\t 'doc.') # Tail.\n",
        "\tclass C:\n",
        "\t    \x0c\t\t'Doc with tab.'; pass\n",
        "\t    \x0c\t\t'Not a docstring.'\n",
        "\tdef other(): ('No.' # Visible.\n",
        "\t    + ' docstring.')\n",
    );
    let comments = parse(text, Instant::now() + Duration::from_secs(1)).unwrap();
    let ranges: Vec<_> = comments
        .iter()
        .map(|comment| &text[comment.range.clone()])
        .collect();
    assert_eq!(
        ranges,
        [
            "(r'First ' # Covered.\n\t 'doc.')",
            "# Tail.",
            "'Doc with tab.'",
            "# Visible.",
        ]
    );
    let Kind::Contents(contents) = &comments[0].kind else {
        panic!("Expected docstring contents");
    };
    let bodies: Vec<_> = contents
        .iter()
        .map(|content| &text[content.clone()])
        .collect();
    assert_eq!(bodies, ["First ", "doc."]);
}

#[test]
fn unclosed_short_strings_hide_remaining_comments() {
    for newline in ["\n", "\r\n", "\r"] {
        for continuation in ["", "\\"] {
            let text = format!(
                "# Before.{newline}value = 'Open{continuation}{newline}# Hidden.{newline}# After."
            );
            let comments = parse(&text, Instant::now() + Duration::from_secs(1)).unwrap();
            assert_eq!(comments.len(), 1, "{newline:?} {continuation:?}");
            assert_eq!(&text[comments[0].range.clone()], "# Before.");
        }
    }
}

#[test]
fn the_deadline_stops_literal_scanning_and_indent_lookahead() {
    let quiet = Instant::now() + Duration::from_secs(10);
    let text = format!("# Before.\n'''{}'''", "text".repeat(8192));
    let mut reader = Reader::new(&text, quiet);
    reader.read_comment();
    let start = reader.input.at;
    reader.input.deadline = Instant::now();
    reader.read();
    assert!(reader.input.late);
    assert!(reader.input.at <= start + Input::CHECK_INTERVAL);
    assert_eq!(reader.comments.len(), 1);
    assert!(parse(&text, Instant::now()).is_none());

    let text = format!("{}value", " ".repeat(Input::CHECK_INTERVAL * 2));
    let mut input = Input::new(&text, quiet);
    input.deadline = Instant::now();
    let indent = input.scan_indent(true);
    assert!(input.late);
    assert_eq!(input.at, 0);
    assert_eq!(indent.column, Input::CHECK_INTERVAL);
}

#[test]
fn the_deadline_stops_after_the_first_dedent() {
    let quiet = Instant::now() + Duration::from_secs(10);
    let mut reader = Reader::new("value", quiet);
    reader.suites.extend([4, 8].map(|column| Suite {
        indent: Indent {
            column,
            alternate: column,
        },
        first: false,
    }));
    reader.input.until_check = 1;
    reader.input.deadline = Instant::now();

    reader.read_indent();

    assert!(reader.input.late);
    assert_eq!(reader.suites.len(), 2);
}

#[test]
fn the_deadline_stops_lookahead_between_async_and_def() {
    let text = format!("async{}def next():", " ".repeat(8192));
    let quiet = Instant::now() + Duration::from_secs(10);
    let mut input = Input::new(&text, quiet);
    assert!(input.starts_definition());
    input.deadline = Instant::now();

    assert!(!input.starts_definition());
    assert!(input.late);
    assert_eq!(input.at, 0);
}

#[test]
fn continued_tab_indentation_uses_the_first_nonzero_column() {
    let text = "if True:\n    def f():\n\t\\\n'Doc.'\n        pass\n# Tail.\n";
    assert_eq!(read_ranges(text), ["'Doc.'", "# Tail."]);
}

#[test]
fn an_ordinary_tab_cannot_indent_a_space_indented_suite() {
    let text = "if True:\n    def f():\n\t'Doc.'\n# Tail.\n";
    assert_eq!(read_ranges(text), ["# Tail."]);
}

#[test]
fn a_form_feed_resets_module_indentation() {
    assert_eq!(read_ranges("    \x0c'Module.'\n"), ["'Module.'"]);
}

#[test]
fn a_leading_bom_preserves_docstring_and_body_offsets() {
    for text in [
        "\u{feff}r'''Module docs.'''\n# Tail.\n",
        "\u{feff}class C: r'''Module docs.'''\n# Tail.\n",
        "\u{feff}def f(): r'''Module docs.'''\n# Tail.\n",
    ] {
        let comments = parse(text, Instant::now() + Duration::from_secs(1)).unwrap();
        let start = text.find("r'''").unwrap();
        assert_eq!(comments.len(), 2);
        assert_eq!(
            comments[0].range,
            start..start + "r'''Module docs.'''".len()
        );
        let Kind::Contents(contents) = &comments[0].kind else {
            panic!("Expected docstring contents");
        };
        assert_eq!(contents.len(), 1);
        assert_eq!(contents[0], start + 4..start + 16);
        assert_eq!(&text[contents[0].clone()], "Module docs.");
        assert_eq!(&text[comments[1].range.clone()], "# Tail.");
    }
    assert_eq!(read_ranges("\u{feff}#!shebang\n"), ["#!shebang"]);
    assert!(read_ranges("#!shebang\n").is_empty());
}

#[test]
fn definitions_after_unclosed_groups_restart_at_their_indentation() {
    for (opening, definition) in [
        ("value = (\n", "def f():"),
        ("value = [\n", "class C:"),
        ("value = {\\\n", "async \tdef f():"),
    ] {
        let text = format!("if True:\n    {opening}    {definition}\n        'Doc.'\n# Tail.\n");
        assert_eq!(read_ranges(&text), ["'Doc.'", "# Tail."], "{definition}");
    }
    let text = "('Open' # Kept.\ndef f(): 'Recovered.'\n";
    assert_eq!(read_ranges(text), ["# Kept.", "'Recovered.'"]);

    let text = concat!(
        "class C:\n",
        "    def a(self):\n",
        "        x = (\n",
        "    def b(self):\n",
        "        'Method.'\n",
        "# Tail.\n",
    );
    assert_eq!(read_ranges(text), ["'Method.'", "# Tail."]);
}

#[test]
fn definitions_are_not_inferred_from_words_in_valid_continuations() {
    let text = concat!(
        "async def outer():\n",
        "    def f(values=(\n",
        "        [item\n",
        "         async for item in items],\n",
        "        def名,\n",
        "        classify(items),\n",
        "    )):\n",
        "        'Doc.'\n",
        "    value = ('''\n",
        "def hidden(): 'Not a docstring.'\n",
        "''')\n",
    );
    assert_eq!(read_ranges(text), ["'Doc.'"]);
}

#[test]
fn a_short_literal_can_close_on_the_escaped_next_line() {
    for newline in ["\n", "\r\n", "\r"] {
        let text = format!("value = 'Open\\{newline}# inside' # Tail.{newline}# After.");
        assert_eq!(read_ranges(&text), ["# Tail.", "# After."], "{newline:?}");
    }
}

/// Returns the exact source slice for each extracted comment or docstring.
fn read_ranges(text: &str) -> Vec<&str> {
    parse(text, Instant::now() + Duration::from_secs(1))
        .unwrap()
        .into_iter()
        .map(|comment| &text[comment.range])
        .collect()
}
