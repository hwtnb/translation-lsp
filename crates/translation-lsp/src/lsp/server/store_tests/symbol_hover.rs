//! Symbol Hover: the translation of what other extensions show in Hover.

use super::*;
use crate::store::{Content, Sent};

const PLACE: Position = Position {
    line: 1,
    character: 3,
};

impl Editor {
    /// Asks for the translation of `contents` over the name of a function.
    fn ask(&mut self, uri: &Uri, contents: &[&str]) -> (RequestId, Option<Value>) {
        self.ask_at(uri, contents, Instant::now())
    }

    fn ask_at(
        &mut self,
        uri: &Uri,
        contents: &[&str],
        received: Instant,
    ) -> (RequestId, Option<Value>) {
        let id = self.id();
        let version = self.server.documents[uri].version;
        let params = parse(json!({
            "textDocument": {"uri": uri, "version": version},
            "position": PLACE,
            "contents": contents
        }))
        .unwrap();
        let answer = self
            .server
            .translate_hover(id.clone(), params, received)
            .unwrap();
        (id, answer)
    }

    /// The replies already sent, including simultaneous Hovers in either order.
    fn replies(&self) -> HashMap<RequestId, Value> {
        self.client
            .receiver
            .try_iter()
            .filter_map(|message| match message {
                Message::Response(response) => {
                    Some((response.id, response.response_result.unwrap()))
                }
                _ => None,
            })
            .collect()
    }

    /// The Hover of `contents` once its translations complete.
    fn symbol(&mut self, uri: &Uri, contents: &[&str]) -> Value {
        let (id, answer) = self.ask(uri, contents);
        if let Some(answer) = answer {
            return answer;
        }
        while self.server.scheduler.has_symbol_waiter(&id) {
            self.finish_next();
        }
        self.reply(&id)
    }

    fn proceeds(&mut self, uri: &Uri) -> bool {
        let params = parse(json!({
            "textDocument": {"uri": uri, "version": self.server.documents[uri].version},
            "position": PLACE
        }))
        .unwrap();
        let prepared = self.server.prepare_hover(&params).unwrap();
        to_value(prepared).unwrap()["proceed"] == true
    }
}

fn editor(settings: Value) -> (Counter, Editor, Uri) {
    let provider = Counter::default();
    let mut editor = Editor::new(provider.clone(), settings, None);
    let uri = editor.open("symbol.rs", "rust", CODE);
    (provider, editor, uri)
}

fn value(hover: &Value) -> &str {
    hover["contents"]["value"].as_str().unwrap()
}

#[test]
fn a_text_that_failed_is_sent_again_once_its_pause_is_over() {
    let (provider, mut editor, uri) = editor(json!({}));
    provider.record().fail = Some("Alpha".into());
    assert!(editor.symbol(&uri, &["Alpha text."]).is_null());
    assert!(editor.symbol(&uri, &["Alpha text."]).is_null());
    assert_eq!(provider.sent().len(), 1);

    // Another account starts afresh, and comes back to the pause.
    provider.record().account = 1;
    assert!(editor.symbol(&uri, &["Alpha text."]).is_null());
    assert_eq!(provider.sent().len(), 2);

    editor.server.failures.set_pause(Duration::ZERO);
    editor.server.failures.clear();
    assert!(editor.symbol(&uri, &["Alpha text."]).is_null());
    provider.record().fail = None;
    let hover = editor.symbol(&uri, &["Alpha text."]);
    assert!(value(&hover).ends_with("訳: Alpha text."));
    assert_eq!(provider.sent().len(), 4);
}

#[test]
fn a_translation_longer_than_the_limit_pauses_its_text() {
    let (provider, mut editor, uri) = editor(json!({"translation_limits": {"output_kib": 1}}));
    provider.record().suffix = "a".repeat(1024);
    for _ in 0..2 {
        assert!(editor.symbol(&uri, &["Alpha text."]).is_null());
    }
    assert_eq!(provider.sent().len(), 1);
}

#[test]
fn a_content_in_the_target_language_is_left_out_and_the_others_shown() {
    let (provider, mut editor, uri) = editor(json!({}));
    provider.record().same_language = true;
    assert!(editor.symbol(&uri, &["日本語の説明。"]).is_null());
    provider.record().same_language = false;
    let hover = editor.symbol(&uri, &["Alpha text.", "日本語の説明。", "Beta text."]);
    assert!(value(&hover).ends_with("訳: Alpha text.\n\n訳: Beta text."));
    assert!(!value(&hover).contains("日本語"));
    assert_eq!(provider.sent().len(), 3);
}

#[test]
fn symbol_hover_stops_while_automatic_requests_are_paused_or_without_a_key() {
    let (provider, mut editor, uri) = editor(json!({}));
    assert!(editor.proceeds(&uri));
    let pause = |set: fn(&mut Record, bool), editor: &mut Editor| {
        set(&mut provider.record(), true);
        assert!(!editor.proceeds(&uri));
        assert!(editor.symbol(&uri, &["Alpha text."]).is_null());
        set(&mut provider.record(), false);
        assert!(editor.proceeds(&uri));
    };
    pause(|record, on| record.paused = on, &mut editor);
    pause(|record, on| record.unavailable = on, &mut editor);
    assert!(provider.sent().is_empty());
}

#[test]
fn a_translation_for_another_account_is_shown_to_no_one() {
    let (provider, mut editor, uri) = editor(json!({}));
    provider.record().delay = Duration::from_millis(200);
    let (first, answer) = editor.ask(&uri, &["Alpha text."]);
    assert!(answer.is_none());
    provider.record().account = 1;
    // The same text with the other account is work of its own.
    let (second, answer) = editor.ask(&uri, &["Alpha text."]);
    assert!(answer.is_none());
    for _ in 0..2 {
        editor.finish_next();
    }
    assert!(editor.reply(&first).is_null());
    assert!(value(&editor.reply(&second)).contains("訳: Alpha text."));
}

#[test]
fn a_completed_comment_does_not_supply_a_symbol_translation_of_the_same_text() {
    let (provider, mut editor, uri) = editor(json!({}));
    assert!(!editor.hover(&uri, FIRST).is_null());
    provider.record().suffix = " (symbol)".into();
    let symbol = editor.symbol(&uri, &["Alpha comment."]);
    assert!(value(&symbol).ends_with("訳: Alpha comment. (symbol)"));
    assert_eq!(provider.sent(), ["Alpha comment."; 2]);
}

#[test]
fn work_on_a_comment_is_not_joined_by_a_description_of_the_same_text() {
    let (provider, mut editor, uri) = editor(json!({}));
    provider.record().barrier = Some(Arc::new(Barrier::new(2)));
    let comment_id = editor.id();
    let params = parse(json!({"textDocument": {"uri": uri}, "position": FIRST})).unwrap();
    assert!(
        editor
            .server
            .hover(comment_id.clone(), params)
            .unwrap()
            .is_none()
    );
    let (symbol_id, answer) = editor.ask(&uri, &["Alpha comment."]);
    assert!(answer.is_none());
    editor.finish_next();
    editor.finish_next();
    let replies = editor.replies();
    let comment = &replies[&comment_id];
    let symbol = &replies[&symbol_id];
    assert!(value(comment).ends_with("訳\\: Alpha comment\\."));
    assert!(value(symbol).ends_with("訳: Alpha comment."));
    assert!(symbol.get("range").is_none());
    assert_eq!(provider.sent(), ["Alpha comment."; 2]);
    // Nothing of it is found by position.
    assert!(editor.hover(&uri, PLACE).is_null());
}

#[test]
fn a_text_that_is_one_word_is_translated_and_not_looked_up() {
    let (provider, mut editor, uri) = editor(json!({}));
    let hover = editor.symbol(&uri, &["Deprecated"]);
    assert!(value(&hover).ends_with("訳: Deprecated"));
    assert_eq!(provider.sent(), ["Deprecated"]);
}

#[test]
fn links_of_a_translation_open_only_what_the_description_links_to() {
    let (provider, mut editor, uri) = editor(json!({"hover": {"header": false}}));
    let linked = "See [the guide](https://example.com/guide).";
    let hover = editor.symbol(&uri, &[linked]);
    assert_eq!(value(&hover), format!("訳: {linked}"));

    provider.record().suffix = "\n\n[x]: https://evil.example/".into();
    let hover = editor.symbol(&uri, &["See [x] here."]);
    // The translation shows as written, in a code block.
    assert!(value(&hover).starts_with("```"), "{hover}");
    // A link that only the translations together make does not open either.
    provider.record().suffix = String::new();
    editor.symbol(&uri, &["Alone, see [x] there."]);
    let hover = editor.symbol(&uri, &["See [x] here.", "Alone, see [x] there."]);
    assert!(value(&hover).starts_with("```"), "{hover}");
}

#[test]
fn a_duplicate_request_id_is_an_error() {
    let (provider, mut editor, uri) = editor(json!({}));
    provider.record().delay = Duration::from_secs(5);
    let (id, answer) = editor.ask(&uri, &["Alpha text."]);
    assert!(answer.is_none());
    let hover = Request::new(
        id.clone(),
        HoverRequest::METHOD.into(),
        json!({"textDocument": {"uri": uri}, "position": PLACE}),
    );
    editor.server.request(&editor.connection, hover).unwrap();
    let Message::Response(response) = editor.client.receiver.recv_timeout(WAIT).unwrap() else {
        panic!("Expected a response");
    };
    assert_eq!(response.id, id);
    assert_eq!(
        response.response_result.unwrap_err().code,
        ErrorCode::InvalidRequest as i32
    );
    assert!(!editor.server.scheduler.has_symbol_waiter(&id));
}

/// The server may end without `shutdown`, such as when the client is gone.
#[test]
fn the_end_of_the_server_stops_what_was_sent() {
    let (provider, mut editor, uri) = editor(json!({}));
    provider.record().delay = Duration::from_secs(20);
    let (_, answer) = editor.ask(&uri, &["Alpha text."]);
    assert!(answer.is_none());
    let event = editor.events.recv_timeout(WAIT).unwrap();
    assert!(matches!(event, WorkerEvent::Started(_)));
    let started = Instant::now();
    drop(editor);
    assert!(started.elapsed() < Duration::from_secs(10));
}

#[test]
fn prose_web_urls_keep_their_full_destinations_in_symbol_hover() {
    use pulldown_cmark::{Event, Parser, Tag};

    let wikipedia = "https://en.wikipedia.org/wiki/Set_(abstract_data_type)";
    let homepage = "https://example.com/~user/";
    let resource = "https://vscode-resource.example.invalid/private";
    let (provider, mut editor, uri) = editor(json!({"hover": {"header": false}}));
    let markdown = format!("See ({wikipedia}), or {homepage}. Also {resource}.");
    let hover = editor.symbol(&uri, &[&markdown]);
    for url in [wikipedia, homepage] {
        let autolink = format!("<{url}>");
        assert!(provider.sent()[0].contains(&autolink));
    }
    let destinations: Vec<_> = Parser::new(value(&hover))
        .filter_map(|event| match event {
            Event::Start(Tag::Link { dest_url, .. }) => Some(dest_url.into_string()),
            _ => None,
        })
        .collect();
    assert_eq!(destinations, [wikipedia, homepage]);
    assert!(!provider.sent()[0].contains(resource));
    assert!(!value(&hover).contains(resource));
}

#[test]
fn joining_rewritten_fragments_cannot_make_a_non_web_link() {
    use pulldown_cmark::{Event, Options, Parser, Tag};

    let (provider, mut editor, uri) = editor(json!({"hover": {"header": false}}));
    let mut violations = Vec::new();
    for markdown in [
        r"See [x][(file:///example/private)](command:z).",
        r"See \[x]**![i](data:x)**(command:example).",
        r"See \[x\]~~![i](data:x)~~(file:///example/path).",
        r"See [x][(relative/path)](file:///example/other).",
    ] {
        let hover = editor.symbol(&uri, &[markdown]);
        for written in [provider.sent().last().unwrap().as_str(), value(&hover)] {
            if Parser::new_ext(written, Options::ENABLE_STRIKETHROUGH)
                .any(|event| matches!(event, Event::Start(Tag::Link { .. })))
            {
                violations.push((markdown, written.to_owned()));
            }
        }
    }
    assert!(violations.is_empty(), "{violations:#?}");
}

#[test]
fn a_first_failure_drops_the_queued_passage_before_dispatch() {
    let options = json!({"translation_limits": {"work": {"concurrent": 1}}});
    let (provider, mut editor, uri) = editor(options);
    provider.record().fail = Some("Alpha".into());
    assert!(
        editor
            .symbol(&uri, &["Alpha text.", "Beta text."])
            .is_null()
    );
    assert_eq!(editor.server.scheduler.admitted(), 0);
    assert_eq!(provider.sent(), ["Alpha text."]);
}

#[test]
fn a_full_symbol_waiter_limit_allows_only_memory_hits() {
    let options = json!({"translation_limits": {"work": {"hover_waiters": 2}}});
    let (provider, mut editor, uri) = editor(options);
    let cached = editor.symbol(&uri, &["Saved text."]);
    provider.record().delay = Duration::from_millis(300);
    let (active, response) = editor.ask(&uri, &["Active text."]);
    assert!(response.is_none());
    assert_eq!(editor.ask(&uri, &["Saved text."]).1, Some(cached));
    assert_eq!(editor.ask(&uri, &["Refused text."]).1, Some(Value::Null));
    assert_eq!(editor.server.scheduler.admitted(), 1);
    editor.finish_next();
    assert!(!editor.reply(&active).is_null());
    assert_eq!(provider.sent(), ["Saved text.", "Active text."]);
}

#[test]
fn clearing_previews_releases_a_failed_symbol_passage() {
    let (provider, mut editor, uri) = editor(json!({}));
    provider.record().fail = Some("Alpha".into());
    assert!(editor.symbol(&uri, &["Alpha text."]).is_null());
    editor.server.clear_previews();
    provider.record().fail = None;
    assert!(!editor.symbol(&uri, &["Alpha text."]).is_null());
    assert_eq!(provider.sent(), ["Alpha text."; 2]);
}

#[test]
fn symbol_failures_outlive_eviction_of_the_translation_cache() {
    let options = json!({"translation_limits": {"cache": {"entries": 1}}});
    let (provider, mut editor, uri) = editor(options);
    for text in ["Alpha text.", "Beta text."] {
        provider.record().fail = Some(text.into());
        assert!(editor.symbol(&uri, &[text]).is_null());
    }
    provider.record().fail = None;
    for text in [
        "First success.",
        "First success.",
        "Second success.",
        "First success.",
    ] {
        assert!(!editor.symbol(&uri, &[text]).is_null());
    }
    assert!(editor.symbol(&uri, &["Alpha text."]).is_null());
    assert_eq!(
        provider.sent(),
        [
            "Alpha text.",
            "Beta text.",
            "First success.",
            "Second success.",
            "First success."
        ]
    );
}

#[test]
fn a_stored_symbol_translation_takes_precedence_over_a_failure() {
    let (provider, mut editor, uri) = editor(json!({}));
    let input = "Alpha text.";
    provider.record().fail = Some(input.into());
    assert!(editor.symbol(&uri, &[input]).is_null());
    let store = &editor.server.descriptions;
    let key = store.key(Output::Range, "ja", Sent::Passage(input));
    store.put(key, Content::Translation("保存済みの訳文。".into()));
    let shown = editor.symbol(&uri, &[input]);
    assert!(value(&shown).ends_with("保存済みの訳文。"));
    assert_eq!(provider.sent(), [input]);
}

#[test]
fn a_queued_description_rejected_after_a_stop_does_not_pause_its_text() {
    let settings = json!({"translation_limits": {"work": {"concurrent": 1}}});
    let (provider, mut editor, uri) = editor(settings);
    assert!(editor.ask(&uri, &["First text."]).1.is_none());
    let (queued, answer) = editor.ask(&uri, &["Second text."]);
    assert!(answer.is_none());
    let first = loop {
        if let WorkerEvent::Finished(completion) = editor.events.recv_timeout(WAIT).unwrap() {
            break completion;
        }
    };
    provider.record().paused = true;
    editor.server.finish(&editor.connection, first).unwrap();
    editor.finish_next();
    assert!(editor.reply(&queued).is_null());
    assert_eq!(provider.sent(), ["First text."]);

    provider.record().paused = false;
    assert!(!editor.symbol(&uri, &["Second text."]).is_null());
    assert_eq!(provider.sent(), ["First text.", "Second text."]);
}

#[test]
fn a_symbol_request_that_overran_its_deadline_neither_answers_from_cache_nor_sends() {
    let (provider, mut editor, uri) = editor(json!({"hover_timeout_ms": 1000}));
    assert!(!editor.symbol(&uri, &["Saved text."]).is_null());

    let received = Instant::now() - Duration::from_millis(1000);
    for text in ["Saved text.", "Unsent text."] {
        assert_eq!(editor.ask_at(&uri, &[text], received).1, Some(Value::Null));
        assert_eq!(editor.server.scheduler.admitted(), 0);
    }
    assert_eq!(provider.sent(), ["Saved text."]);
}

#[test]
fn a_cached_disk_translation_takes_precedence_over_a_failure() {
    let scratch = Scratch::new();
    let provider = Counter::default();
    let settings =
        json!({"disk_cache": {"enabled": true}, "translation_limits": {"cache": {"entries": 1}}});
    let mut editor = Editor::new(provider.clone(), settings, Some(scratch.translations()));
    let uri = editor.open("symbol.rs", "rust", CODE);
    let input = "Alpha text.";
    provider.record().fail = Some(input.into());
    assert!(editor.symbol(&uri, &[input]).is_null());
    // A lookup of a failed key on an empty disk cannot send or extend the failure.
    assert!(editor.symbol(&uri, &[input]).is_null());

    // A comment translation can write the same key to disk without putting it
    // in the memory used for symbol Hover.
    let key = editor
        .server
        .store
        .key(Output::Range, "ja", Sent::Passage(input));
    editor
        .server
        .store
        .put(key, Content::Translation("ディスクの訳文。".into()));
    assert!(editor.server.descriptions.peek(key).is_none());
    let shown = editor.symbol(&uri, &[input]);
    assert!(value(&shown).ends_with("ディスクの訳文。"));
    assert_eq!(provider.sent(), [input]);
}

#[test]
fn deferred_symbol_passages_take_admission_in_arrival_order() {
    let settings = json!({"translation_limits": {"work": {"automatic": 2}}});
    let (provider, mut editor, uri) = editor(settings);
    let (first, answer) = editor.ask(&uri, &["First text.", "Second text.", "Third text."]);
    assert!(answer.is_none());
    let (later, answer) = editor.ask(&uri, &["Later text."]);
    assert!(answer.is_none());
    for _ in 0..4 {
        editor.finish_next();
    }
    assert!(!editor.reply(&first).is_null());
    assert!(!editor.reply(&later).is_null());
    assert_eq!(
        provider.sent(),
        ["First text.", "Second text.", "Third text.", "Later text."]
    );
}

#[test]
fn an_explicit_translation_starts_ahead_of_unadmitted_passages() {
    let (provider, mut editor, uri) = editor(json!({}));
    let parts = ["One.", "Two.", "Three.", "Four.", "Five.", "Six."];
    let (_, answer) = editor.ask(&uri, &parts);
    assert!(answer.is_none());
    let id = editor.id();
    let target = editor.target(&uri, line(0, 17));
    editor
        .server
        .queue(id, target, PendingReply::Command { notice: false })
        .unwrap();
    for _ in 0..=parts.len() {
        editor.finish_next();
    }
    let mut sent = provider.sent();
    // The two workers can reach the provider in either order.
    sent[..2].sort();
    sent[3..].sort();
    assert_eq!(
        sent,
        [
            "One.",
            "Two.",
            "Alpha comment.",
            "Five.",
            "Four.",
            "Six.",
            "Three."
        ]
    );
}

#[test]
fn an_admitted_comment_runs_before_deferred_passages() {
    let options = json!({"translation_limits": {"work": {"automatic": 2, "concurrent": 1}}});
    let (provider, mut editor, uri) = editor(options);
    assert!(editor.ask(&uri, &["Alpha.", "Beta.", "Gamma."]).1.is_none());
    let id = editor.id();
    let params =
        parse(json!({"textDocument": {"uri": uri}, "position": Position::new(0, 6)})).unwrap();
    assert!(editor.server.hover(id, params).unwrap().is_none());
    for _ in 0..4 {
        editor.finish_next();
    }
    assert_eq!(
        provider.sent(),
        ["Alpha.", "Alpha comment.", "Beta.", "Gamma."]
    );
}

#[test]
fn a_symbol_translation_cannot_add_a_section_link() {
    use pulldown_cmark::{Event, Parser, Tag};

    let (provider, mut editor, uri) = editor(json!({"hover": {"header": false}}));
    provider.record().suffix = " [See details](#details)".into();
    let hover = editor.symbol(&uri, &["Plain explanation."]);
    assert!(value(&hover).contains("See details"));
    assert!(
        !Parser::new(value(&hover)).any(|event| matches!(event, Event::Start(Tag::Link { .. })))
    );
}

#[test]
fn a_failed_disk_lookup_precedes_new_siblings_in_either_order() {
    let scratch = Scratch::new();
    let provider = Counter::default();
    let settings = json!({"disk_cache": {"enabled": true}});
    let mut editor = Editor::new(provider.clone(), settings, Some(scratch.translations()));
    let uri = editor.open("symbol.rs", "rust", CODE);
    let failed = "Failed.";
    provider.record().fail = Some(failed.into());
    assert!(editor.symbol(&uri, &[failed]).is_null());
    provider.record().fail = None;
    for contents in [["First.", failed], [failed, "Last."]] {
        assert!(editor.symbol(&uri, &contents).is_null());
        assert_eq!(provider.sent(), [failed]);
    }

    let key = editor
        .server
        .store
        .key(Output::Range, "ja", Sent::Passage(failed));
    editor
        .server
        .store
        .put(key, Content::Translation("保存済み。".into()));
    let shown = editor.symbol(&uri, &["First.", failed]);
    assert!(value(&shown).ends_with("訳: First.\n\n保存済み。"));
    assert_eq!(provider.sent(), [failed, "First."]);
}

#[test]
fn a_disk_miss_does_not_renew_a_passages_failure() {
    let scratch = Scratch::new();
    let provider = Counter::default();
    let settings = json!({"disk_cache": {"enabled": true}});
    let mut editor = Editor::new(provider.clone(), settings, Some(scratch.translations()));
    let uri = editor.open("symbol.rs", "rust", CODE);
    let failed = "Failed.";
    provider.record().fail = Some(failed.into());
    assert!(editor.symbol(&uri, &[failed]).is_null());
    // A new failure would now expire immediately.
    editor.server.failures.set_pause(Duration::ZERO);
    provider.record().fail = None;
    assert!(editor.symbol(&uri, &[failed]).is_null());
    assert!(editor.symbol(&uri, &[failed]).is_null());
    assert_eq!(provider.sent(), [failed]);
}

#[test]
fn a_second_hover_joins_a_deferred_passage() {
    let options =
        json!({"hover": {"header": false}, "translation_limits": {"work": {"automatic": 2}}});
    let (provider, mut editor, uri) = editor(options);
    let (first, answer) = editor.ask(&uri, &["First.", "Shared."]);
    assert!(answer.is_none());
    let ticket = editor.server.next_ticket;
    let (second, answer) = editor.ask(&uri, &["Shared."]);
    assert!(answer.is_none());
    assert_eq!(editor.server.next_ticket, ticket);
    for _ in 0..2 {
        editor.finish_next();
    }
    assert!(!editor.server.scheduler.has_symbol_waiter(&first));
    assert!(!editor.server.scheduler.has_symbol_waiter(&second));
    let replies = editor.replies();
    assert_eq!(value(&replies[&first]), "訳: First.\n\n訳: Shared.");
    assert_eq!(value(&replies[&second]), "訳: Shared.");
    assert_eq!(provider.sent(), ["First.", "Shared."]);
}

#[test]
fn cancellation_removes_a_deferred_passage_without_other_waiters() {
    let options = json!({"translation_limits": {"work": {"automatic": 2}}});
    let (provider, mut editor, uri) = editor(options);
    let (id, answer) = editor.ask(&uri, &["First.", "Deferred."]);
    assert!(answer.is_none());
    let key = editor
        .server
        .descriptions
        .key(Output::Range, "ja", Sent::Passage("Deferred."));
    assert!(editor.server.scheduler.passage(key, &0).is_some());
    editor
        .server
        .cancel(&editor.connection, &id, ErrorCode::RequestCanceled)
        .unwrap();
    assert!(editor.server.scheduler.passage(key, &0).is_none());
    editor.finish_next();
    assert_eq!(provider.sent(), ["First."]);
}

#[test]
fn a_temporary_pause_does_not_mark_an_unsent_passage_as_failed() {
    use std::thread;

    let options = json!({"translation_limits": {"work": {"concurrent": 1}}});
    let (provider, mut editor, uri) = editor(options);
    provider.record().remote_failure = Some(RemoteKind::Temporary);
    let (first, answer) = editor.ask(&uri, &["First."]);
    assert!(answer.is_none());
    let (second, answer) = editor.ask(&uri, &["Second."]);
    assert!(answer.is_none());
    editor.finish_next();
    assert!(editor.reply(&first).is_null());
    editor.finish_next();
    assert!(editor.reply(&second).is_null());
    assert_eq!(provider.sent(), ["First."]);

    thread::sleep(Duration::from_secs(2));
    provider.record().remote_failure = None;
    assert!(!editor.symbol(&uri, &["Second."]).is_null());
    assert_eq!(provider.sent(), ["First.", "Second."]);
}

#[test]
fn simultaneous_usage_limit_errors_pause_both_sent_passages() {
    let (provider, mut editor, uri) = editor(json!({}));
    provider.record().remote_failure = Some(RemoteKind::UsageLimit);
    provider.record().barrier = Some(Arc::new(Barrier::new(2)));
    let texts = ["First.", "Second."];
    for text in texts {
        assert!(editor.ask(&uri, &[text]).1.is_none());
    }
    editor.finish_next();
    editor.finish_next();
    assert_eq!(provider.sent().len(), 2);

    provider.record().barrier = None;
    provider.record().remote_failure = None;
    editor.translate(&uri, line(0, 17), PendingReply::Command { notice: false });
    assert!(editor.proceeds(&uri));
    for text in texts {
        assert!(editor.symbol(&uri, &[text]).is_null(), "{text}");
    }
    assert_eq!(provider.sent().len(), 3);
}

#[test]
fn a_shared_passage_waits_for_disk_only_if_all_its_waiters_need_the_check() {
    for cancel in [false, true] {
        let scratch = Scratch::new();
        let provider = Counter::default();
        let settings = json!({
            "disk_cache": {"enabled": true},
            "translation_limits": {"work": {"automatic": 2, "concurrent": 1}}
        });
        let mut editor = Editor::new(provider.clone(), settings, Some(scratch.translations()));
        let uri = editor.open("symbol.rs", "rust", CODE);
        provider.record().fail = Some("Failed.".into());
        assert!(editor.symbol(&uri, &["Failed."]).is_null());
        provider.record().fail = None;

        // Hold the execution slot so the shared passage is admitted but unsent.
        let id = editor.id();
        let target = editor.target(&uri, line(0, 17));
        editor
            .server
            .queue(id, target, PendingReply::Command { notice: false })
            .unwrap();
        let (independent, answer) = editor.ask(&uri, &["Shared."]);
        assert!(answer.is_none());
        let (blocked, answer) = editor.ask(&uri, &["Shared.", "Failed."]);
        assert!(answer.is_none());
        if cancel {
            editor
                .server
                .cancel(&editor.connection, &independent, ErrorCode::RequestCanceled)
                .unwrap();
        }

        editor.finish_next();
        if !cancel {
            editor.finish_next();
            assert!(value(&editor.reply(&independent)).contains("Shared."));
        }
        editor.finish_next();
        assert!(editor.reply(&blocked).is_null());
        let sent = provider.sent();
        assert_eq!(
            sent.iter().filter(|text| *text == "Shared.").count(),
            usize::from(!cancel)
        );
    }
}
