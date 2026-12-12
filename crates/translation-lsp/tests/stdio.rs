use std::{
    collections::HashMap,
    env, fs,
    io::{BufReader, Read},
    path::PathBuf,
    process::{Child, ChildStdin, Command, Stdio},
    str,
    sync::{
        Arc,
        mpsc::{self, Receiver},
    },
    thread,
    time::{Duration, Instant},
};

use lsp_server::{ErrorCode, Message, Notification, Request, RequestId, Response, ResponseError};
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use reqwest::Url;
use serde_json::{Value, json};
use uuid::Uuid;

#[cfg(not(windows))]
#[path = "../src/providers/http_fixture.rs"]
mod http_fixture;

// A checkout may give the sample files CRLF line endings. The tests find text
// in them by LF, so each sample is read with LF whatever the checkout wrote.
macro_rules! sample {
    ($name:literal) => {{
        const SOURCE: &str = include_str!(concat!("../../../samples/", $name));
        const COPY: ([u8; SOURCE.len()], usize) = with_line_feeds(SOURCE);
        const BYTES: &[u8] = COPY.0.split_at(COPY.1).0;
        match str::from_utf8(BYTES) {
            Ok(text) => text,
            Err(_) => panic!("A sample is not UTF-8 after its carriage returns are removed"),
        }
    }};
}

const fn with_line_feeds<const N: usize>(text: &str) -> ([u8; N], usize) {
    let source = text.as_bytes();
    let mut copy = [0; N];
    let (mut read, mut written) = (0, 0);
    while read < source.len() {
        let before_line_feed = read + 1 < source.len() && source[read + 1] == b'\n';
        if !(source[read] == b'\r' && before_line_feed) {
            copy[written] = source[read];
            written += 1;
        }
        read += 1;
    }
    (copy, written)
}

const COMMENT_DOCUMENT: &str = sample!("comment.rs");
const MARKDOWN_DOCUMENT: &str = sample!("paragraph.md");
const COMMENT: &str = "// Retry only if the remote service\n    // reports a temporary failure.";
const PARAGRAPH: &str =
    "The `retry_count` value is preserved.\nRetry only after a temporary failure. 🚀";
const COMMENT_JA: &str = "リモートサービスが一時的な障害を報告した場合に限り、再試行する。";
const PARAGRAPH_JA: &str =
    "`retry_count` の値を維持する。\n一時的な障害が発生した場合に限り再試行する。🚀";
const LONG_DOCUMENT: &str = sample!("long-document.md");
/// The mock translation of `long-document.md`, sent in parts.
const LONG_DOCUMENT_JA: &str = concat!(
    "# 接続プール\n",
    "\n",
    "このサンプルは、`document_split.enabled` が `true` で `document_split.chunk_kib` が `1` のとき、部分に分けて送られる長さがある。各部分は別々に訳され、すべての部分が終わってからタブが開く。\n",
    "\n",
    "## 接続を開く\n",
    "\n",
    "プールは、要求が接続を必要とし、空いている接続がないときに接続を開く。`max_connections` が許す数より多くは開かないので、要求はほかの要求が終わるのを待つことがある。\n",
    "\n",
    "新しい接続は、サーバーの応答を最大 5 秒待つ。サーバーが時間内に応答しないと要求は失敗し、次の要求がもう一度接続を開こうとする。\n",
    "\n",
    "## 接続を閉じる\n",
    "\n",
    "この節は部分の大きさの 2 倍より長いので、段落、リスト、表、コードブロックの間で分けられ、それらの中では分けられない。\n",
    "\n",
    "プールは、`idle_timeout` が決める時間だれも使っていない接続を閉じる。次の要求が新しい接続を待たずに済むよう、使われていなくても `min_connections` が決める数の接続は残す。\n",
    "\n",
    "接続は次の場合にも閉じる。\n",
    "\n",
    "- サーバーが接続の自分の側を閉じた。\n",
    "- 接続上の要求がネットワークのエラーで失敗した。\n",
    "- 接続が `max_lifetime` の許す時間より長く開いている。\n",
    "\n",
    "プールは接続を閉じる前に、その接続上の要求が終わるのを待つ。プールが終了する途中でも、要求が応答の途中で接続を失うことはない。\n",
    "\n",
    "サーバーが閉じた接続は、空いているように見えても使い直さない。プールがそれに気づくのは次の要求を送ったときなので、その要求は新しい接続でもう 1 回だけ送り、新しい接続でも失敗したときだけ失敗にする。\n",
    "\n",
    "下の関数は、プールがもう必要としない空いた接続を閉じる。コードブロックの中の `#` で始まる行は見出しではなくコメントなので、文書はそこでは分けられない。\n",
    "\n",
    "```python\n",
    "def close_idle(pool, now):\n",
    "    # 最小の数の接続は開いたままにする。\n",
    "    for connection in pool.idle()[pool.min_connections:]:\n",
    "        if now - connection.last_used > pool.idle_timeout:\n",
    "            connection.close()\n",
    "```\n",
    "\n",
    "この表は、既定の設定で接続がどれだけ開いたままになるかを示す。\n",
    "\n",
    "| 設定 | 既定 | 効果 |\n",
    "| --- | --- | --- |\n",
    "| `idle_timeout` | 10 分 | だれも使わない接続を閉じる |\n",
    "| `max_lifetime` | 30 分 | どれだけ忙しくても接続を閉じる |\n",
    "| `min_connections` | 0 | この数の接続を開いたままにする |\n",
    "\n",
    "`max_lifetime` のために接続が閉じたとき、接続の数が `min_connections` を下回るなら、プールはすぐに新しい接続を開く。接続を待っている要求は、着いた順に新しい接続を取る。\n",
    "\n",
    "## 監視\n",
    "\n",
    "プールは、開いている接続、空いている接続、待っている要求の数を毎分報告する。待っている要求の数が増え続けるなら負荷に対して `max_connections` が小さすぎ、空いている接続の数が多いままなら `min_connections` が負荷に必要な数より大きい。\n",
);
const TIMEOUT: Duration = Duration::from_secs(8);
const READY: &str = "Translation ready. Hover over the selected text to view it.";

type Reply = Result<Value, ResponseError>;

/// A directory that a server takes as the user's home and cache, so that its
/// stored translations are never the user's. It is removed when the last
/// client that uses it ends. On Windows, where the cache is found apart from
/// the environment, the server uses the cache of the user who runs the tests.
struct Home(PathBuf);

impl Home {
    fn new() -> Arc<Self> {
        let path = env::temp_dir().join(format!("translation-lsp-stdio-{}", Uuid::new_v4()));
        fs::create_dir(&path).unwrap();
        Arc::new(Self(path))
    }

    /// Where a server in this home keeps translations with `disk_cache`.
    #[cfg(not(windows))]
    fn translations(&self) -> PathBuf {
        let cache = if cfg!(target_os = "macos") {
            self.0.join("Library").join("Caches")
        } else {
            self.0.join("cache")
        };
        cache.join("translation-lsp").join("translations")
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Framing is read and written by the same published SDK used by the server.
/// Server requests are held until each test supplies the client's response.
struct Client {
    child: Child,
    stdin: ChildStdin,
    messages: Receiver<Result<Message, String>>,
    reader: Option<thread::JoinHandle<()>>,
    stderr: Option<thread::JoinHandle<String>>,
    replies: HashMap<RequestId, Reply>,
    notifications: Vec<Value>,
    next_id: i32,
    activity_capabilities: (bool, bool),
    creates: Vec<Request>,
    documents: Vec<Request>,
    prompts: Vec<Request>,
    lens_refreshes: Vec<Request>,
    progress: Vec<Value>,
    statuses: Vec<Value>,
    /// What the client names under `capabilities.experimental.translationLsp`,
    /// which decides the messages of this server that it takes.
    named: Value,
    /// The `translation-lsp/showTranslation` notifications.
    translations: Vec<Value>,
    /// The `translation-lsp/openSettings` requests.
    settings_requests: Vec<Request>,
    /// The `translation-lsp/choose` requests.
    choices: Vec<Request>,
    _home: Arc<Home>,
}

impl Client {
    fn new(args: &[&str]) -> Self {
        Self::with_activity(args, false, false)
    }

    fn with_activity(args: &[&str], progress: bool, status: bool) -> Self {
        Self::configured(args, progress, status, Value::Null)
    }

    fn spawn(args: &[&str], progress: bool, status: bool) -> Self {
        Self::spawn_in(args, progress, status, Home::new())
    }

    fn spawn_in(args: &[&str], progress: bool, status: bool, home: Arc<Home>) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_translation-lsp"))
            .args(args)
            .env_remove("DYLD_FALLBACK_LIBRARY_PATH")
            .env("HOME", &home.0)
            .env("XDG_CACHE_HOME", home.0.join("cache"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take().unwrap();
        let mut stdout = BufReader::new(child.stdout.take().unwrap());
        let mut stderr = child.stderr.take().unwrap();
        let (sender, messages) = mpsc::channel();
        let reader = thread::spawn(move || {
            loop {
                match Message::read(&mut stdout) {
                    Ok(Some(message)) => {
                        if sender.send(Ok(message)).is_err() {
                            break;
                        }
                    }
                    Ok(None) => break,
                    Err(error) => {
                        let _ = sender.send(Err(error.to_string()));
                        break;
                    }
                }
            }
        });
        let stderr = thread::spawn(move || {
            let mut text = String::new();
            stderr.read_to_string(&mut text).unwrap();
            text
        });
        Self {
            child,
            stdin,
            messages,
            reader: Some(reader),
            stderr: Some(stderr),
            replies: HashMap::new(),
            notifications: Vec::new(),
            next_id: 0,
            activity_capabilities: (progress, status),
            creates: Vec::new(),
            documents: Vec::new(),
            prompts: Vec::new(),
            lens_refreshes: Vec::new(),
            progress: Vec::new(),
            statuses: Vec::new(),
            named: Value::Null,
            translations: Vec::new(),
            settings_requests: Vec::new(),
            choices: Vec::new(),
            _home: home,
        }
    }

    fn configured(args: &[&str], progress: bool, status: bool, options: Value) -> Self {
        Self::configured_documents(args, progress, status, options, false)
    }

    fn configured_documents(
        args: &[&str],
        progress: bool,
        status: bool,
        options: Value,
        documents: bool,
    ) -> Self {
        Self::configured_in(args, progress, status, options, documents, Home::new())
    }

    fn configured_in(
        args: &[&str],
        progress: bool,
        status: bool,
        options: Value,
        documents: bool,
        home: Arc<Home>,
    ) -> Self {
        // Without a provider the server only shows how to choose one.
        let options = match options {
            Value::Null => json!({"provider": {"name": "mock"}}),
            Value::Object(mut options) => {
                options.entry("provider").or_insert(json!({"name": "mock"}));
                Value::Object(options)
            }
            options => options,
        };
        let mut client = Self::spawn_in(args, progress, status, home);
        let initialized = client
            .call(
                "initialize",
                json!({
                    "initializationOptions": options,
                    "processId": null,
                    "rootUri": null,
                    "capabilities": {
                        "general": { "positionEncodings": ["utf-16"] },
                        "window": {"workDoneProgress": progress, "showDocument": {"support": documents}},
                        "experimental": {"serverStatusNotification": status},
                        "textDocument": {
                            "hover": { "contentFormat": ["markdown"] },
                            "codeAction": { "codeActionLiteralSupport": {
                                "codeActionKind": { "valueSet": ["translation"] }
                            }}
                        }
                    }
                }),
            )
            .unwrap();
        assert_eq!(initialized["capabilities"]["positionEncoding"], "utf-16");
        assert_eq!(initialized["capabilities"]["textDocumentSync"]["change"], 2);
        assert_eq!(
            initialized["capabilities"]["executeCommandProvider"]["commands"],
            json!([
                "translation-lsp.translate-selection",
                "translation-lsp.retry",
                "translation-lsp.translate-lens",
                "translation-lsp.retry-lens",
                "translation-lsp.lens",
                "translation-lsp.show-translation",
                "translation-lsp.menu",
                "translation-lsp.turn-off-automatic-translation",
                "translation-lsp.turn-on-automatic-translation",
                "translation-lsp.open-zed-settings",
                "translation-lsp.open-translation",
                "translation-lsp.open-translation-lens",
                "translation-lsp.cancel-range",
                "translation-lsp.cancel-all",
                "translation-lsp.delete-translation",
                "translation-lsp.delete-document-translations",
                "translation-lsp.delete-all-translations"
            ])
        );
        client.notify("initialized", json!({}));
        client
    }

    fn send(&mut self, message: Message) {
        message.write(&mut self.stdin).unwrap();
    }

    fn notify(&mut self, method: &str, params: Value) {
        self.send(Notification::new(method.into(), params).into());
    }

    fn request(&mut self, method: &str, params: Value) -> RequestId {
        self.next_id += 1;
        let id = RequestId::from(self.next_id);
        self.request_with_id(id.clone(), method, params);
        id
    }

    fn request_with_id(&mut self, id: RequestId, method: &str, params: Value) {
        self.send(Request::new(id, method.into(), params).into());
    }

    fn receive(&mut self, id: RequestId, timeout: Duration) -> Reply {
        let start = Instant::now();
        loop {
            if let Some(reply) = self.replies.remove(&id) {
                return reply;
            }
            let remaining = timeout
                .checked_sub(start.elapsed())
                .expect("LSP response timed out");
            let message = self
                .messages
                .recv_timeout(remaining)
                .expect("LSP response timed out or process exited")
                .expect("Invalid stdout framing");
            self.record(message);
        }
    }

    fn record(&mut self, message: Message) {
        match message {
            Message::Response(response) => {
                // A server started here may run only the mock provider, or
                // none. The others read the credentials of whoever runs the
                // tests, and send what a test translates to the real API.
                if let Ok(result) = &response.response_result
                    && let Some(name) = result.pointer("/serverInfo/name")
                {
                    assert!(
                        name == "Translation LSP (Mock)" || name == "Translation LSP",
                        "A test started a real provider"
                    );
                }
                assert!(
                    self.replies
                        .insert(response.id, response.response_result)
                        .is_none(),
                    "Duplicate response"
                );
            }
            Message::Request(request) if request.method == "window/showDocument" => {
                self.documents.push(request);
            }
            Message::Request(request) if request.method == "window/showMessageRequest" => {
                self.prompts.push(request);
            }
            Message::Request(request) if request.method == "workspace/codeLens/refresh" => {
                self.lens_refreshes.push(request);
            }
            Message::Request(request)
                if self.activity_capabilities.0
                    && request.method == "window/workDoneProgress/create" =>
            {
                self.creates.push(request);
            }
            Message::Notification(notification)
                if self.activity_capabilities.0 && notification.method == "$/progress" =>
            {
                self.progress.push(notification.params);
            }
            Message::Notification(notification)
                if self.activity_capabilities.1
                    && notification.method == "experimental/serverStatus" =>
            {
                self.statuses.push(notification.params);
            }
            Message::Notification(notification)
                if self.named["showTranslation"] == true
                    && notification.method == "translation-lsp/showTranslation" =>
            {
                self.translations.push(notification.params);
            }
            Message::Request(request)
                if self.named["openSettings"] == true
                    && request.method == "translation-lsp/openSettings" =>
            {
                self.settings_requests.push(request);
            }
            Message::Request(request)
                if self.named["choose"] == true && request.method == "translation-lsp/choose" =>
            {
                self.choices.push(request);
            }
            Message::Notification(notification) if notification.method == "window/showMessage" => {
                assert!(matches!(notification.params["type"].as_u64(), Some(1..=3)));
                assert!(notification.params["message"].is_string());
                assert_eq!(notification.params.as_object().unwrap().len(), 2);
                self.notifications.push(notification.params);
            }
            other => panic!("Unexpected server message: {other:?}"),
        }
    }

    fn pump(&mut self) {
        let message = self.messages.recv_timeout(TIMEOUT).unwrap().unwrap();
        self.record(message);
    }

    fn notice(&mut self) -> Value {
        while self.notifications.is_empty() {
            self.pump();
        }
        self.notifications.remove(0)
    }

    fn prompt(&mut self) -> Request {
        while self.prompts.is_empty() {
            self.pump();
        }
        self.prompts.remove(0)
    }

    fn choice(&mut self) -> Request {
        while self.choices.is_empty() {
            self.pump();
        }
        self.choices.remove(0)
    }

    fn translation(&mut self) -> Value {
        while self.translations.is_empty() {
            self.pump();
        }
        self.translations.remove(0)
    }

    fn settings_request(&mut self) -> Request {
        while self.settings_requests.is_empty() {
            self.pump();
        }
        self.settings_requests.remove(0)
    }

    fn document(&mut self) -> Request {
        while self.documents.is_empty() {
            self.pump();
        }
        self.documents.remove(0)
    }

    fn create_progress(&mut self) -> Request {
        while self.creates.is_empty() {
            self.pump();
        }
        self.creates.remove(0)
    }

    fn progress_kind(&mut self, kind: &str) -> Value {
        loop {
            if let Some(index) = self
                .progress
                .iter()
                .position(|params| params["value"]["kind"] == kind)
            {
                return self.progress.remove(index);
            }
            self.pump();
        }
    }

    fn status(&mut self) -> Value {
        while self.statuses.is_empty() {
            self.pump();
        }
        self.statuses.remove(0)
    }

    fn call(&mut self, method: &str, params: Value) -> Reply {
        let id = self.request(method, params);
        self.receive(id, TIMEOUT)
    }

    fn open(&mut self, uri: &str, language: &str, text: &str, version: i32) {
        self.notify(
            "textDocument/didOpen",
            json!({ "textDocument": {
                "uri": uri, "languageId": language, "version": version, "text": text
            }}),
        );
    }

    fn change(&mut self, uri: &str, version: i32, changes: Value) {
        self.notify(
            "textDocument/didChange",
            json!({
                "textDocument": { "uri": uri, "version": version }, "contentChanges": changes
            }),
        );
    }

    fn close(&mut self, uri: &str) {
        self.notify(
            "textDocument/didClose",
            json!({ "textDocument": { "uri": uri }}),
        );
    }

    fn actions(&mut self, uri: &str, range: Value) -> Value {
        self.call(
            "textDocument/codeAction",
            json!({
                "textDocument": { "uri": uri }, "range": range, "context": { "diagnostics": [] }
            }),
        )
        .unwrap()
    }

    fn action(&mut self, uri: &str, range: Value) -> Value {
        let actions = self.actions(uri, range);
        let action = actions
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["command"]["command"] == "translation-lsp.translate-selection")
            .unwrap();
        assert!(action.get("edit").is_none());
        assert_eq!(action["title"], "Translate selection to Japanese (ja)");
        assert_eq!(action["command"]["title"], action["title"]);
        action["command"].clone()
    }

    fn hover(&mut self, uri: &str, position: Value) -> Value {
        self.call(
            "textDocument/hover",
            json!({
                "textDocument": { "uri": uri }, "position": position
            }),
        )
        .unwrap()
    }

    fn request_hover(&mut self, uri: &str, position: Value) -> RequestId {
        self.request(
            "textDocument/hover",
            json!({
                "textDocument": { "uri": uri }, "position": position
            }),
        )
    }

    fn execute(&mut self, action: Value) -> RequestId {
        self.request("workspace/executeCommand", action)
    }

    fn finish(&mut self, expect_clean_stderr: bool) -> String {
        assert!(self.call("shutdown", Value::Null).unwrap().is_null());
        self.finish_exit(expect_clean_stderr)
    }

    fn finish_exit(&mut self, expect_clean_stderr: bool) -> String {
        self.notify("exit", Value::Null);
        let start = Instant::now();
        let status = loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                break status;
            }
            assert!(
                start.elapsed() < Duration::from_secs(2),
                "Shutdown failed to exit promptly"
            );
            thread::sleep(Duration::from_millis(5));
        };
        assert!(status.success());
        self.reader.take().unwrap().join().unwrap();
        assert!(
            self.messages.try_iter().next().is_none(),
            "Unconsumed or invalid protocol output"
        );
        assert!(self.replies.is_empty(), "Unconsumed responses");
        assert!(self.documents.is_empty(), "Unexpected document opening");
        assert!(self.prompts.is_empty(), "Unanswered prompt");
        assert!(self.choices.is_empty(), "Unanswered choice");
        let stderr = self.stderr.take().unwrap().join().unwrap();
        if expect_clean_stderr {
            assert!(stderr.is_empty(), "Unexpected stderr: {stderr}");
        }
        stderr
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
        if let Some(stderr) = self.stderr.take() {
            let _ = stderr.join();
        }
    }
}

fn position(text: &str) -> Value {
    json!({
        "line": text.bytes().filter(|&byte| byte == b'\n').count(),
        "character": text.rsplit('\n').next().unwrap().encode_utf16().count()
    })
}

fn range_for(document: &str, selected: &str) -> Value {
    let start = document.find(selected).unwrap();
    json!({ "start": position(&document[..start]), "end": position(&document[..start + selected.len()]) })
}

const MOCK_HEADER: &str = "> **Translation LSP**\n>\n> Mock translation (fixed sample)\n\n---\n\n";

/// The text that Markdown shows, with a line break for each break and the end
/// of each block, and the tags that are not inline formatting. A soft break
/// counts as a line break too: the translation of a Markdown document is its
/// Markdown, while other translations show their line breaks as hard breaks.
fn shown(markdown: &str) -> (String, Vec<String>) {
    let mut text = String::new();
    let mut tags = Vec::new();
    // The options of Zed's Markdown parser.
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_SMART_PUNCTUATION
        | Options::ENABLE_HEADING_ATTRIBUTES
        | Options::ENABLE_PLUSES_DELIMITED_METADATA_BLOCKS
        | Options::ENABLE_OLD_FOOTNOTES
        | Options::ENABLE_GFM
        | Options::ENABLE_SUPERSCRIPT
        | Options::ENABLE_SUBSCRIPT;
    for event in Parser::new_ext(markdown, options) {
        match event {
            Event::Text(part) | Event::Code(part) => text.push_str(&part),
            Event::SoftBreak
            | Event::HardBreak
            | Event::End(TagEnd::Paragraph | TagEnd::CodeBlock) => {
                text.push('\n');
            }
            Event::Start(Tag::Paragraph) | Event::End(_) => (),
            Event::Start(tag) => tags.push(format!("{tag:?}")),
            event => tags.push(format!("{event:?}")),
        }
    }
    (text, tags)
}

fn assert_preview(hover: &Value, original: &str, translation: &str, range: &Value) {
    assert_eq!(hover["range"], *range);
    assert_eq!(hover["contents"]["kind"], "markdown");
    let text = hover["contents"]["value"].as_str().unwrap();
    assert!(!text.contains("**Original**"));
    assert!(
        !text.contains(original),
        "Original must stay in the editor: {text}"
    );
    let (body, tags) = shown(text);
    // The samples write no formatting but code spans.
    assert_eq!(body.trim_end(), translation.replace('`', ""), "{text}");
    assert!(tags.is_empty(), "{tags:?} in {text}");
}

fn assert_error(reply: Reply, code: i32) {
    assert_eq!(reply.unwrap_err().code, code);
}

/// The editor starts the server with `--stdio` or with no argument at all.
/// A client that takes CodeLens refresh requests, with `uri` open, and that
/// opens files if `documents`.
fn lens_client(args: &[&str], uri: &str, documents: bool) -> Client {
    lens_client_with(args, uri, documents, json!({}))
}

/// A [`lens_client`] whose settings have `features`.
fn lens_client_with(args: &[&str], uri: &str, documents: bool, features: Value) -> Client {
    let mut client = Client::spawn(args, false, false);
    client
        .call(
            "initialize",
            json!({
                "initializationOptions": {"provider": {"name": "mock"}, "features": features},
                "processId": null,
                "rootUri": null,
                "capabilities": {
                    "general": { "positionEncodings": ["utf-16"] },
                    "workspace": {"codeLens": {"refreshSupport": true}},
                    "window": {"showDocument": {"support": documents}},
                }
            }),
        )
        .unwrap();
    client.notify("initialized", json!({}));
    client.open(uri, "rust", COMMENT_DOCUMENT, 1);
    client
}

fn lenses(client: &mut Client, uri: &str) -> Vec<Value> {
    let lenses = client
        .call(
            "textDocument/codeLens",
            json!({"textDocument": {"uri": uri}}),
        )
        .unwrap();
    lenses.as_array().unwrap().clone()
}

/// The titles of `lenses`, which Zed shows on one line when they share it.
fn lens_titles(lenses: &[Value]) -> Vec<&str> {
    lenses
        .iter()
        .map(|lens| lens["command"]["title"].as_str().unwrap())
        .collect()
}

/// The CodeLenses of `uri` once the comment's translation is in progress.
fn running_lenses(client: &mut Client, uri: &str) -> Vec<Value> {
    lenses_until(client, uri, "a translation in progress", |titles| {
        titles.contains(&"Translating…")
    })
}

/// The CodeLenses of `uri` once no translation of it is in progress.
fn finished_lenses(client: &mut Client, uri: &str) -> Vec<Value> {
    lenses_until(client, uri, "no translation in progress", |titles| {
        !titles.contains(&"Translating…")
    })
}

/// The CodeLenses of `uri` once their titles are `wanted`, which fails after
/// [`TIMEOUT`].
fn lenses_until(
    client: &mut Client,
    uri: &str,
    wanted: &str,
    done: impl Fn(&[&str]) -> bool,
) -> Vec<Value> {
    let started = Instant::now();
    loop {
        let found = lenses(client, uri);
        if done(&lens_titles(&found)) {
            break found;
        }
        assert!(
            started.elapsed() < TIMEOUT,
            "No CodeLenses with {wanted} in {TIMEOUT:?}: {:?}",
            lens_titles(&found)
        );
    }
}

/// Answers the card that `client` shows next, which has a button that
/// retries or deletes its translation, with `button`, or as closed. Gives the card's type and
/// its message between the rules around it.
fn answer_card(client: &mut Client, button: Option<&str>) -> (u64, String) {
    let card = client.prompt();
    assert_eq!(
        card.params["actions"],
        json!([
            {"title": "Retry translating this text"},
            {"title": "Delete translation"}
        ])
    );
    let answer = button.map_or(Value::Null, |title| json!({"title": title}));
    client.send(Response::new_ok(card.id, answer).into());
    let message = card.params["message"].as_str().unwrap();
    (
        card.params["type"].as_u64().unwrap(),
        message
            .strip_prefix("---\n\n")
            .and_then(|message| message.strip_suffix("\n\n---"))
            .unwrap()
            .to_owned(),
    )
}

/// With `disk_cache`, a server started again answers Hover over a comment it
/// translated before from disk, without a request: the second server fails
/// every request it sends. Without it, the comment is sent again.
#[cfg(not(windows))]
#[test]
fn disk_cache_answers_hover_after_a_restart_without_a_request() {
    let uri = "file:///restart.rs";
    let range = range_for(COMMENT_DOCUMENT, COMMENT);
    let hover = json!({"textDocument": {"uri": uri}, "position": range["start"]});
    for enabled in [true, false] {
        let home = Home::new();
        let options = json!({"disk_cache": {"enabled": enabled}});
        let mut client =
            Client::configured_in(&[], false, false, options.clone(), false, home.clone());
        client.open(uri, "rust", COMMENT_DOCUMENT, 1);
        let shown = client.call("textDocument/hover", hover.clone()).unwrap();
        assert_preview(&shown, COMMENT, COMMENT_JA, &range);
        client.finish(true);
        drop(client);
        assert_eq!(home.translations().exists(), enabled);

        let mut client =
            Client::configured_in(&["--mock-fail"], false, false, options, false, home);
        client.open(uri, "rust", COMMENT_DOCUMENT, 1);
        let reply = client.call("textDocument/hover", hover.clone());
        if enabled {
            assert_preview(&reply.unwrap(), COMMENT, COMMENT_JA, &range);
        } else {
            assert_eq!(
                reply.unwrap_err().message,
                "Simulated mock translation failure"
            );
        }
        client.finish(true);
    }
}

/// Deleting a document after a restart forgets its whole-text translation
/// and same-language result. Another document can still use its stored result.
#[cfg(not(windows))]
#[tokio::test(flavor = "current_thread")]
async fn disk_cache_document_deletion_forgets_whole_text_same_language_and_translation() {
    use http_fixture::{HttpFixture, Reply};

    let fixture = HttpFixture::new().await;
    tokio::task::spawn_blocking(move || {
        let uri = "file:///whole.md";
        let text = "確認用の文章です。";
        let other_uri = "file:///other.txt";
        let other_text = "The unrelated document.";
        let range = range_for(text, text);
        let home = Home::new();
        let options = json!({
            "provider": {
                "name": "openai_compatible", "base_url": fixture.base, "model": "synthetic-range",
                "document": {"model": "synthetic-document"}
            },
            "disk_cache": {"enabled": true},
        });
        let start = || {
            let mut client = Client::spawn_in(&[], false, false, home.clone());
            // The usual initialization check only allows Mock. This provider
            // instead has the endpoint of our loopback fixture and no key.
            let id = client.request(
                "initialize",
                json!({
                    "initializationOptions": options,
                    "capabilities": {"textDocument": {
                        "codeAction": {"codeActionLiteralSupport": {
                            "codeActionKind": {"valueSet": ["translation"]}
                        }}
                    }},
                }),
            );
            let initialized = client.messages.recv_timeout(TIMEOUT).unwrap().unwrap();
            let Message::Response(response) = initialized else {
                panic!("Expected an initialize response: {initialized:?}");
            };
            assert_eq!(response.id, id);
            assert_eq!(
                response.response_result.unwrap()["serverInfo"]["name"],
                "Translation LSP (OpenAI-compatible)"
            );
            client.notify("initialized", json!({}));
            client
        };
        let reply = |content: &str| {
            let delta = json!({"choices": [{
                "index": 0, "delta": {"content": content}, "finish_reason": null
            }]});
            let stop = json!({"choices": [{
                "index": 0, "delta": {}, "finish_reason": "stop"
            }]});
            fixture.reply(Reply::stream(format!(
                "data: {delta}\n\ndata: {stop}\n\ndata: [DONE]\n\n"
            )));
        };
        let same_language = "<languages>ja</languages>\n<same_language/>";
        let cache = home.translations();
        let wait_for_records = |expected| {
            let deadline = Instant::now() + TIMEOUT;
            while !fs::read_dir(&cache).is_ok_and(|files| {
                files
                    .map(Result::unwrap)
                    .filter(|file| !file.file_name().to_string_lossy().starts_with('.'))
                    .count()
                    == expected
            }) {
                assert!(
                    Instant::now() < deadline,
                    "Expected {expected} saved results"
                );
                thread::sleep(Duration::from_millis(5));
            }
        };

        let mut client = start();
        client.open(uri, "markdown", text, 1);
        reply(same_language);
        client.actions(uri, range.clone());
        wait_for_records(1);
        assert!(client.hover(uri, range["start"].clone()).is_null());

        reply("明示的に頼んだ訳文です。");
        let action = client.action(uri, range.clone());
        ready(&mut client, action);
        reply("別の文書の訳文です。");
        client.open(other_uri, "plaintext", other_text, 1);
        let action = client.action(other_uri, range_for(other_text, other_text));
        ready(&mut client, action);
        client.finish(true);
        assert_eq!(fs::read_dir(&cache).unwrap().count(), 3);
        assert_eq!(fixture.records().len(), 3);

        let mut client = start();
        client.open(uri, "markdown", text, 1);
        client
            .call(
                "workspace/executeCommand",
                json!({
                    "command": "translation-lsp.delete-document-translations", "arguments": [uri]
                }),
            )
            .unwrap();
        client.finish(true);
        assert!(fixture.records().is_empty());
        assert_eq!(
            fs::read_dir(&cache).unwrap().count(),
            1,
            "Both whole-text results must be deleted"
        );

        let mut client = start();
        client.open(uri, "markdown", text, 1);
        reply(same_language);
        client.actions(uri, range);
        wait_for_records(2);
        client.open(other_uri, "plaintext", other_text, 1);
        let action = client.action(other_uri, range_for(other_text, other_text));
        ready(&mut client, action);
        client.finish(true);
        let records = fixture.records();
        assert_eq!(records.len(), 1);
        let request = &records[0];
        assert_eq!(request.path, "/chat/completions");
        assert!(request.headers.get("authorization").is_none());
        assert_eq!(request.body["model"], "synthetic-range");
        assert!(
            request.body["messages"][1]["content"]
                .as_str()
                .unwrap()
                .contains(text)
        );
    })
    .await
    .unwrap();
}

#[cfg(not(windows))]
#[test]
fn settings_can_clear_saved_translations_after_disk_cache_is_turned_off() {
    const ON: &str =
        "Automatic translation: On  \n(comment Hover and automatic selection translation)";
    const DELETE_ALL: &str = "Delete all cached translations";
    let uri = "file:///restart.rs";
    let home = Home::new();
    let options = json!({"disk_cache": {"enabled": true}});
    let mut client = Client::configured_in(&[], false, false, options, false, home.clone());
    client.open(uri, "rust", COMMENT_DOCUMENT, 1);
    let range = range_for(COMMENT_DOCUMENT, COMMENT);
    assert_preview(
        &client.hover(uri, range["start"].clone()),
        COMMENT,
        COMMENT_JA,
        &range,
    );
    client.finish(true);
    let saved = fs::read_dir(home.translations())
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();

    for answer in [Value::Null, json!({"title": "Delete"})] {
        let mut client = Client::configured_in(
            &["--mock-log-requests"],
            false,
            false,
            json!({"disk_cache": {"enabled": false}}),
            false,
            home.clone(),
        );
        client.open(uri, "rust", COMMENT_DOCUMENT, 1);
        let settings = lenses(&mut client, uri)[1]["command"].clone();
        choose_in_menu(
            &mut client,
            &settings,
            ON,
            ["Turn off automatic translation", DELETE_ALL],
            DELETE_ALL,
        );
        let confirm = client.prompt();
        assert_eq!(confirm.params["actions"], json!([{"title": "Delete"}]));
        let canceled = answer.is_null();
        client.send(Response::new_ok(confirm.id, answer).into());
        client.finish(true);
        assert_eq!(saved.is_file(), canceled);
    }
}

/// With `disk_cache`, a server started again shows the translation of a
/// comment it translated before in the comment's CodeLens before Hover asks,
/// without a request: the second server fails every request it sends.
#[cfg(not(windows))]
#[test]
fn disk_cache_shows_a_stored_translation_in_a_code_lens_after_a_restart() {
    let uri = "file:///restart-lens.rs";
    let range = range_for(COMMENT_DOCUMENT, COMMENT);
    let hover = json!({"textDocument": {"uri": uri}, "position": range["start"]});
    let home = Home::new();
    let options = json!({"disk_cache": {"enabled": true}});
    let mut client = Client::configured_in(&[], false, false, options, false, home.clone());
    client.open(uri, "rust", COMMENT_DOCUMENT, 1);
    let shown = client.call("textDocument/hover", hover.clone()).unwrap();
    assert_preview(&shown, COMMENT, COMMENT_JA, &range);
    client.finish(true);
    drop(client);

    // The editor asks for CodeLenses again when the server asks it to.
    let mut client = Client::spawn_in(&["--mock-fail"], false, false, home);
    client
        .call(
            "initialize",
            json!({
                "initializationOptions": {"provider": {"name": "mock"}, "disk_cache": {"enabled": true}},
                "processId": null,
                "rootUri": null,
                "capabilities": {
                    "general": { "positionEncodings": ["utf-16"] },
                    "workspace": {"codeLens": {"refreshSupport": true}},
                }
            }),
        )
        .unwrap();
    client.notify("initialized", json!({}));
    client.open(uri, "rust", COMMENT_DOCUMENT, 1);
    assert_eq!(
        lens_titles(&lenses(&mut client, uri)),
        ["Translate", "Settings"]
    );
    while client.lens_refreshes.is_empty() {
        client.pump();
    }
    let found = lenses(&mut client, uri);
    assert_eq!(
        lens_titles(&found),
        [COMMENT_JA.lines().next().unwrap(), "Settings"]
    );
    assert!(found.iter().all(|lens| lens["range"] == range));
    let shown = client.call("textDocument/hover", hover).unwrap();
    assert_preview(&shown, COMMENT, COMMENT_JA, &range);
    client.finish(true);
}

/// A lookup cut short by the entry limit leaves later comments eligible
/// for disk lookup once a cached translation is deleted.
#[cfg(not(windows))]
#[test]
fn disk_cache_code_lenses_resume_after_a_cached_translation_is_deleted() {
    let uri = "file:///limited-lenses.rs";
    let first = format!("// {WAITING}");
    let second = format!("// {ADDRESS}");
    let text = format!("{first}\nfn first() {{}}\n{second}\nfn second() {{}}\n");
    let home = Home::new();
    let options =
        json!({"disk_cache": {"enabled": true}, "translation_limits": {"cache": {"entries": 1}}});
    let mut client = Client::configured_in(&[], false, false, options.clone(), false, home.clone());
    client.open(uri, "rust", &text, 1);
    for (comment, translation) in [(&first, WAITING_JA), (&second, ADDRESS_JA)] {
        let range = range_for(&text, comment);
        let shown = client.hover(uri, range["start"].clone());
        assert_preview(&shown, comment, translation, &range);
    }
    client.finish(true);

    let args = ["--mock-fail", "--mock-log-requests"];
    let mut client = Client::configured_in(&args, false, false, options, false, home);
    client.open(uri, "rust", &text, 1);
    let first_shown = lenses_until(&mut client, uri, WAITING_JA, |titles| {
        titles.contains(&WAITING_JA)
    });
    let first_lens = first_shown
        .iter()
        .find(|lens| lens["command"]["title"] == WAITING_JA)
        .unwrap();
    assert_eq!(first_lens["range"], range_for(&text, &first));
    assert!(!lens_titles(&first_shown).contains(&ADDRESS_JA));
    let show = client.execute(first_lens["command"].clone());
    assert!(client.receive(show, TIMEOUT).unwrap().is_null());
    assert_eq!(
        answer_card(&mut client, Some("Delete translation")),
        (3, WAITING_JA.to_owned())
    );
    let second_shown = lenses_until(&mut client, uri, ADDRESS_JA, |titles| {
        titles.contains(&ADDRESS_JA)
    });
    let second_lens = second_shown
        .iter()
        .find(|lens| lens["command"]["title"] == ADDRESS_JA)
        .unwrap();
    assert_eq!(second_lens["range"], range_for(&text, &second));
    assert!(!lens_titles(&second_shown).contains(&WAITING_JA));
    assert_eq!(client.finish_counting(), 0);
}

#[test]
fn deleting_a_cached_comment_refreshes_its_lens_and_next_hover_translates_again() {
    let uri = "file:///delete-lens.rs";
    let mut client = lens_client(&[], uri, false);
    let range = range_for(COMMENT_DOCUMENT, COMMENT);
    let start = range["start"].clone();
    assert_preview(
        &client.hover(uri, start.clone()),
        COMMENT,
        COMMENT_JA,
        &range,
    );
    let found = lenses(&mut client, uri);
    let arguments = found[0]["command"]["arguments"].clone();
    assert_eq!(
        found[0]["command"]["command"],
        "translation-lsp.show-translation"
    );

    let mut wrong_language = arguments.clone();
    wrong_language[0]["targetLanguage"] = json!("fr");
    assert_error(
        client.call(
            "workspace/executeCommand",
            json!({"command": "translation-lsp.delete-translation", "arguments": wrong_language}),
        ),
        ErrorCode::InvalidParams as i32,
    );
    assert_eq!(client.notice()["type"], 1);
    assert_preview(
        &client.hover(uri, start.clone()),
        COMMENT,
        COMMENT_JA,
        &range,
    );

    client.lens_refreshes.clear();
    assert!(
        client
            .call(
                "workspace/executeCommand",
                json!({
                    "command": "translation-lsp.delete-translation", "arguments": arguments
                })
            )
            .unwrap()
            .is_null()
    );
    assert_eq!(client.lens_refreshes.len(), 1);
    assert_eq!(
        lens_titles(&lenses(&mut client, uri)),
        ["Translate", "Settings"]
    );
    assert!(client.notifications.is_empty());

    client.lens_refreshes.clear();
    assert_preview(&client.hover(uri, start), COMMENT, COMMENT_JA, &range);
    assert!(!client.lens_refreshes.is_empty());
    assert_eq!(
        lens_titles(&lenses(&mut client, uri)),
        [COMMENT_JA.lines().next().unwrap(), "Settings"]
    );
    client.finish(true);
}

#[test]
fn a_translated_range_gets_a_code_lens_that_shows_the_whole_translation() {
    let uri = "file:///lens.rs";
    let mut client = lens_client(&[], uri, false);
    let range = range_for(COMMENT_DOCUMENT, COMMENT);
    assert_preview(
        &client.hover(uri, range["start"].clone()),
        COMMENT,
        COMMENT_JA,
        &range,
    );
    assert!(!client.lens_refreshes.is_empty());
    let found = lenses(&mut client, uri);
    assert_eq!(
        lens_titles(&found),
        [COMMENT_JA.lines().next().unwrap(), "Settings"]
    );
    assert!(found.iter().all(|lens| lens["range"] == range));
    assert_eq!(found[1]["command"]["command"], "translation-lsp.menu");
    let show = found[0]["command"].clone();
    assert_eq!(show["command"], "translation-lsp.show-translation");
    client
        .call("workspace/executeCommand", show.clone())
        .unwrap();
    assert_eq!(
        answer_card(&mut client, Some("Retry translating this text")),
        (3, COMMENT_JA.to_owned())
    );
    // Retry translates the range again, and its CodeLens shows the
    // translation, so no message says that it is ready. The server reads the
    // answer before the CodeLens request, so the CodeLenses show the retry
    // until it ends.
    assert_eq!(
        lens_titles(&finished_lenses(&mut client, uri)),
        [COMMENT_JA.lines().next().unwrap(), "Settings"]
    );
    assert!(
        client.notifications.is_empty(),
        "{:?}",
        client.notifications
    );

    // An edit of the comment leaves the line of the translation nothing to
    // show.
    client.change(
        uri,
        2,
        json!([{"range": {"start": {"line": 1, "character": 7},
                          "end": {"line": 1, "character": 7}}, "text": "x"}]),
    );
    assert_eq!(
        lens_titles(&lenses(&mut client, uri)),
        ["Translate", "Settings"]
    );
    let error = client.call("workspace/executeCommand", show).unwrap_err();
    assert_eq!(error.code, ErrorCode::ContentModified as i32);
    assert!(client.prompts.is_empty());
    client.finish(true);
}

#[test]
fn a_failed_range_gets_code_lenses_that_show_the_reason_and_retry() {
    let uri = "file:///failed-lens.rs";
    let mut client = lens_client(&["--mock-fail"], uri, false);
    let range = range_for(COMMENT_DOCUMENT, COMMENT);
    client
        .call(
            "textDocument/hover",
            json!({"textDocument": {"uri": uri}, "position": range["start"]}),
        )
        .unwrap_err();
    let found = lenses(&mut client, uri);
    assert_eq!(
        lens_titles(&found),
        ["Translation failed", "Retry", "Settings"]
    );
    assert!(found.iter().all(|lens| lens["range"] == range));
    assert_eq!(found[1]["command"]["command"], "translation-lsp.retry-lens");
    client
        .call("workspace/executeCommand", found[0]["command"].clone())
        .unwrap();
    let (kind, message) = answer_card(&mut client, None);
    assert_eq!(kind, 1);
    assert!(
        message.contains("Simulated mock translation failure"),
        "{message}"
    );
    // The card's Retry translates the range again, which fails again and
    // says so.
    client
        .call("workspace/executeCommand", found[0]["command"].clone())
        .unwrap();
    answer_card(&mut client, Some("Retry translating this text"));
    let failed = client.notice();
    assert_eq!(failed["type"], 1);
    assert!(
        failed["message"]
            .as_str()
            .unwrap()
            .contains("Simulated mock translation failure"),
        "{failed}"
    );
    finished_lenses(&mut client, uri);
    assert!(
        client.notifications.is_empty(),
        "{:?}",
        client.notifications
    );
    // A retry from the CodeLens that fails again says so, as before.
    assert!(
        client
            .call("workspace/executeCommand", found[1]["command"].clone())
            .unwrap()
            .is_null()
    );
    finished_lenses(&mut client, uri);
    let failed = client.notice();
    assert_eq!(failed["type"], 1);
    assert!(
        failed["message"]
            .as_str()
            .unwrap()
            .contains("Simulated mock translation failure"),
        "{failed}"
    );
    assert!(
        client.notifications.is_empty(),
        "{:?}",
        client.notifications
    );
    client.finish(true);
}

#[test]
fn a_range_in_translation_gets_a_code_lens_that_cancels_it() {
    let uri = "file:///running-lens.rs";
    let mut client = lens_client(&["--mock-delay-ms", "2000"], uri, false);
    let range = range_for(COMMENT_DOCUMENT, COMMENT);
    let hover = client.request_hover(uri, range["start"].clone());
    let found = running_lenses(&mut client, uri);
    assert_eq!(lens_titles(&found), ["Translating…", "Cancel", "Settings"]);
    assert!(found.iter().all(|lens| lens["range"] == range));
    assert!(!client.lens_refreshes.is_empty());
    client
        .call("workspace/executeCommand", found[1]["command"].clone())
        .unwrap();
    let error = client.receive(hover, TIMEOUT).unwrap_err();
    assert_eq!(error.code, ErrorCode::RequestCanceled as i32);
    assert_eq!(
        lens_titles(&lenses(&mut client, uri)),
        ["Translate", "Settings"]
    );
    client.finish(true);
}

#[test]
fn comment_code_lens_response_keeps_its_json_shape_across_edits_and_reopens() {
    let uri = "file:///lens-json.rs";
    let mut client = lens_client(&[], uri, false);
    let expected = |range: Value, version, session| {
        json!([
            {
                "range": range,
                "command": {
                    "title": "Translate",
                    "command": "translation-lsp.translate-lens",
                    "arguments": [{
                        "uri": uri,
                        "version": version,
                        "session": session,
                        "range": range,
                        "targetLanguage": "ja"
                    }]
                }
            },
            {
                "range": range,
                "command": {
                    "title": "Settings",
                    "command": "translation-lsp.menu",
                    "arguments": [uri]
                }
            }
        ])
    };
    let result = |client: &mut Client| {
        client
            .call(
                "textDocument/codeLens",
                json!({"textDocument": {"uri": uri}}),
            )
            .unwrap()
    };
    let first = expected(range_for(COMMENT_DOCUMENT, COMMENT), 1, 1);
    assert_eq!(result(&mut client), first);
    assert_eq!(result(&mut client), first);

    let changed = "fn f() {} /* 🚀 */";
    client.change(uri, 2, json!([{"text": changed}]));
    assert_eq!(result(&mut client), json!([]));
    // Leave the comment in the same position, with just indentation before it.
    client.change(uri, 3, json!([{"text": "          /* 🚀 */"}]));
    let range = json!({"start": {"line": 0, "character": 10}, "end": {"line": 0, "character": 18}});
    assert_eq!(result(&mut client), expected(range, 3, 1));

    client.close(uri);
    assert_eq!(result(&mut client), json!([]));
    client.open(uri, "rust", COMMENT_DOCUMENT, 1);
    assert_eq!(
        result(&mut client),
        expected(range_for(COMMENT_DOCUMENT, COMMENT), 1, 2)
    );
    client.finish(true);
}

#[test]
fn a_comment_gets_a_code_lens_that_translates_it() {
    let uri = "file:///translate-lens.rs";
    let mut client = lens_client(&[], uri, false);
    let range = range_for(COMMENT_DOCUMENT, COMMENT);
    let found = lenses(&mut client, uri);
    assert_eq!(lens_titles(&found), ["Translate", "Settings"]);
    assert!(found.iter().all(|lens| lens["range"] == range));
    let translate = found[0]["command"].clone();
    assert_eq!(translate["command"], "translation-lsp.translate-lens");
    assert!(
        client
            .call("workspace/executeCommand", translate.clone())
            .unwrap()
            .is_null()
    );
    // The CodeLens shows the translation, so no message says it is ready.
    assert_eq!(
        lens_titles(&finished_lenses(&mut client, uri)),
        [COMMENT_JA.lines().next().unwrap(), "Settings"]
    );
    assert!(
        client.notifications.is_empty(),
        "{:?}",
        client.notifications
    );
    // Nor after the Retry of a CodeLens, which a failed range shows; the
    // Code Action that retries says it is ready.
    for (command, notice) in [
        ("translation-lsp.retry-lens", false),
        ("translation-lsp.retry", true),
    ] {
        let retry = json!({"command": command, "arguments": translate["arguments"]});
        assert!(
            client
                .call("workspace/executeCommand", retry)
                .unwrap()
                .is_null()
        );
        finished_lenses(&mut client, uri);
        if notice {
            assert_eq!(
                client.notice()["message"],
                format!("translate-lens.rs:2-3: {READY}")
            );
        }
        assert!(
            client.notifications.is_empty(),
            "{:?}",
            client.notifications
        );
    }
    client.finish(true);
}

/// Zed keeps a CodeLens line that shows the same text after an edit, and
/// sends its command with the version and range of the document it was made
/// for, as a log of it shows: a document opened, Hover, two line breaks added
/// at its start, and then commands of the first version. A command whose range
/// no edit touched works where that range is now.
#[test]
fn code_lens_commands_of_an_older_version_work_where_their_range_is_now() {
    let uri = "file:///stale-translate.rs";
    let mut client = lens_client(&[], uri, false);
    let range = range_for(COMMENT_DOCUMENT, COMMENT);
    let mut moved = range.clone();
    for end in ["start", "end"] {
        moved[end]["line"] = json!(range[end]["line"].as_u64().unwrap() + 2);
    }
    let add_lines = |client: &mut Client, uri: &str| {
        for version in [2, 3] {
            client.change(
                uri,
                version,
                json!([{"range": {"start": {"line": 0, "character": 0},
                                  "end": {"line": 0, "character": 0}}, "text": "\n"}]),
            );
        }
    };

    let translate = lenses(&mut client, uri)[0]["command"].clone();
    assert_eq!(translate["command"], "translation-lsp.translate-lens");
    add_lines(&mut client, uri);
    assert!(
        client
            .call("workspace/executeCommand", translate)
            .unwrap()
            .is_null()
    );
    let found = finished_lenses(&mut client, uri);
    assert_eq!(
        lens_titles(&found),
        [COMMENT_JA.lines().next().unwrap(), "Settings"]
    );
    assert!(found.iter().all(|lens| lens["range"] == moved));

    let uri = "file:///stale-show.rs";
    client.open(uri, "rust", COMMENT_DOCUMENT, 1);
    assert_preview(
        &client.hover(uri, range["start"].clone()),
        COMMENT,
        COMMENT_JA,
        &range,
    );
    let show = lenses(&mut client, uri)[0]["command"].clone();
    assert_eq!(show["command"], "translation-lsp.show-translation");
    add_lines(&mut client, uri);
    // The CodeLenses of the new version show the stored translation, which
    // gives the line the same text.
    let found = lenses_until(&mut client, uri, "the stored translation", |titles| {
        titles[0] == COMMENT_JA.lines().next().unwrap()
    });
    assert!(found.iter().all(|lens| lens["range"] == moved));
    assert!(
        client
            .call("workspace/executeCommand", show)
            .unwrap()
            .is_null()
    );
    assert_eq!(
        answer_card(&mut client, Some("Delete translation")),
        (3, COMMENT_JA.to_owned())
    );
    let found = lenses(&mut client, uri);
    assert_eq!(lens_titles(&found), ["Translate", "Settings"]);
    assert!(found.iter().all(|lens| lens["range"] == moved));
    client.finish(true);
}

/// Zed keeps the `Translate in tab` line after an edit too. Its command
/// translates the whole document as it is now, while the Code Action of the
/// same version is refused.
#[test]
fn translate_in_tab_from_before_an_edit_translates_the_document_as_it_is_now() {
    let mut client = lens_client(&[], "file:///stale-tab.rs", true);
    let uri = "file:///stale-tab.md";
    client.open(uri, "markdown", PARAGRAPH, 1);
    let tab = lenses(&mut client, uri)[0]["command"].clone();
    assert_eq!(tab["command"], "translation-lsp.open-translation-lens");
    let actions = client.actions(uri, range_for(PARAGRAPH, PARAGRAPH));
    let action = actions
        .as_array()
        .unwrap()
        .iter()
        .find(|action| action["command"]["command"] == "translation-lsp.open-translation")
        .unwrap()["command"]
        .clone();
    for version in [2, 3] {
        client.change(
            uri,
            version,
            json!([{"range": {"start": {"line": 0, "character": 0},
                              "end": {"line": 0, "character": 0}}, "text": "\n"}]),
        );
    }
    let refused = client.execute(action);
    assert_error(
        client.receive(refused, TIMEOUT),
        ErrorCode::ContentModified as i32,
    );
    opened(&mut client, tab);
    assert!(
        client.notifications.is_empty(),
        "{:?}",
        client.notifications
    );
    client.finish(true);
}

#[test]
fn a_comment_in_the_target_language_shows_nothing_until_translate() {
    let uri = "file:///same-language.rs";
    // The delay keeps a translation that Hover sends running until the
    // CodeLens request after it, which the server reads next.
    let mut client = lens_client(
        &["--mock-same-language", "--mock-delay-ms", "1000"],
        uri,
        false,
    );
    let range = range_for(COMMENT_DOCUMENT, COMMENT);
    assert_eq!(client.hover(uri, range["start"].clone()), Value::Null);
    let untranslated = ["Translate", "Settings"];
    assert_eq!(lens_titles(&lenses(&mut client, uri)), untranslated);
    // Hover again is answered without sending the comment.
    let hover = client.request_hover(uri, range["start"].clone());
    assert_eq!(lens_titles(&lenses(&mut client, uri)), untranslated);
    assert_eq!(client.receive(hover, TIMEOUT).unwrap(), Value::Null);
    // Translate sends it as an explicit request, and Hover shows that.
    let translate = lenses(&mut client, uri)[0]["command"].clone();
    client.call("workspace/executeCommand", translate).unwrap();
    assert_eq!(
        lens_titles(&finished_lenses(&mut client, uri)),
        [COMMENT_JA.lines().next().unwrap(), "Settings"]
    );
    assert_preview(
        &client.hover(uri, range["start"].clone()),
        COMMENT,
        COMMENT_JA,
        &range,
    );
    // An edit discards both from the cache by position, but the translation
    // kept for the comment's text answers Hover without the mock delay.
    client.change(
        uri,
        2,
        json!([{"range": {"start": {"line": 0, "character": 0},
                          "end": {"line": 0, "character": 0}}, "text": "\n"}]),
    );
    let moved = range_for(&format!("\n{COMMENT_DOCUMENT}"), COMMENT);
    let started = Instant::now();
    assert_preview(
        &client.hover(uri, moved["start"].clone()),
        COMMENT,
        COMMENT_JA,
        &moved,
    );
    assert!(started.elapsed() < Duration::from_millis(990));
    assert!(
        client.notifications.is_empty(),
        "{:?}",
        client.notifications
    );
    client.finish(true);
}

#[test]
fn markdown_gets_the_menu_as_code_lenses_above_its_first_line() {
    let uri = "file:///lens.rs";
    let mut client = lens_client(&[], uri, true);
    let markdown = "file:///menu.md";
    client.open(markdown, "markdown", MARKDOWN_DOCUMENT, 1);
    let found = lenses(&mut client, markdown);
    assert_eq!(
        lens_titles(&found),
        [
            "Translation LSP: Translate in tab",
            "Auto-translate: On",
            "Zed settings"
        ]
    );
    let top = json!({"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 0}});
    assert!(found.iter().all(|lens| lens["range"] == top));
    let tab = &found[0]["command"];
    assert_eq!(tab["command"], "translation-lsp.open-translation-lens");
    assert_eq!(
        tab["arguments"][0]["range"],
        json!({"start": {"line": 0, "character": 0}, "end": position(MARKDOWN_DOCUMENT)})
    );
    assert_eq!(
        found[2]["command"]["command"],
        "translation-lsp.open-zed-settings"
    );
    assert!(
        client
            .call("workspace/executeCommand", found[1]["command"].clone())
            .unwrap()
            .is_null()
    );
    assert_eq!(
        lens_titles(&lenses(&mut client, markdown))[1],
        "Auto-translate: Off"
    );
    // Code keeps its menu in Settings.
    assert_eq!(
        lens_titles(&lenses(&mut client, uri)),
        ["Translate", "Settings"]
    );
    client.finish(true);
}

#[test]
fn comment_lens_off_leaves_lines_only_on_translated_comments_and_the_menu_on_top() {
    let uri = "file:///quiet-lens.rs";
    let mut client = lens_client_with(&[], uri, true, json!({"comment_lens": false}));
    let top = json!({"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 0}});
    let found = lenses(&mut client, uri);
    assert_eq!(
        lens_titles(&found),
        ["Translation LSP: Auto-translate: On", "Zed settings"]
    );
    assert!(found.iter().all(|lens| lens["range"] == top));

    // A comment that Hover translated gets its line back.
    let range = range_for(COMMENT_DOCUMENT, COMMENT);
    assert_preview(
        &client.hover(uri, range["start"].clone()),
        COMMENT,
        COMMENT_JA,
        &range,
    );
    let found = lenses(&mut client, uri);
    assert_eq!(
        lens_titles(&found),
        [
            "Translation LSP: Auto-translate: On",
            "Zed settings",
            COMMENT_JA.lines().next().unwrap(),
            "Settings"
        ]
    );
    assert!(found[2..].iter().all(|lens| lens["range"] == range));
    client.finish(true);

    // The setting for one language leaves the others with their comment lines.
    let mut client = lens_client_with(
        &[],
        uri,
        true,
        json!({"languages": {"python": {"comment_lens": false}}}),
    );
    assert_eq!(
        lens_titles(&lenses(&mut client, uri)),
        ["Translate", "Settings"]
    );
    client.finish(true);
}

#[test]
fn comment_and_inline_lens_switches_control_empty_and_translated_ranges() {
    let uri = "file:///switches.rs";
    let source =
        "// A request that waits to be sent.\nx(); // The address that the request is sent to.";
    let ordinary = range_for(source, "// A request that waits to be sent.");
    let inline = range_for(source, "// The address that the request is sent to.");
    let top = json!({"line": 0, "character": 0});
    let menu = json!({"start": top, "end": top});
    let first = &["送られるのを待つ要求。", "Settings"][..];
    let second = &["要求を送る先のアドレス。", "Settings"][..];
    for (comment_lens, inline_lens) in [(true, false), (true, true), (false, false), (false, true)]
    {
        let features = json!({"comment_lens": comment_lens, "inline_comment_lens": inline_lens});
        let mut client =
            Client::configured_documents(&[], false, false, json!({"features": features}), true);
        client.open(uri, "rust", source, 1);
        for translated in [false, true] {
            if translated {
                for range in [&ordinary, &inline] {
                    let hover = client.hover(uri, range["start"].clone());
                    assert_eq!(hover["range"], *range);
                }
            }
            let found = lenses(&mut client, uri);
            let titles = |range: &Value| {
                found
                    .iter()
                    .filter(|lens| lens["range"] == *range)
                    .map(|lens| lens["command"]["title"].as_str().unwrap())
                    .collect::<Vec<_>>()
            };
            let empty = &[][..];
            let menu_titles = &["Translation LSP: Auto-translate: On", "Zed settings"][..];
            let untranslated = &["Translate", "Settings"][..];
            let (normal, shared) = match (comment_lens, inline_lens, translated) {
                (true, false, false) => (untranslated, empty),
                (true, true, false) => (untranslated, untranslated),
                (false, _, false) => (empty, empty),
                (_, false, true) => (first, empty),
                (_, true, true) => (first, second),
            };
            let above = if comment_lens { empty } else { menu_titles };
            assert_eq!(titles(&menu), above);
            assert_eq!(titles(&ordinary), normal);
            assert_eq!(titles(&inline), shared);
            assert_eq!(found.len(), above.len() + normal.len() + shared.len());
        }
        client.finish(true);
    }
}

#[test]
fn inline_comment_lenses_use_the_language_override_and_the_whole_group() {
    let mut client = Client::configured(
        &[],
        false,
        false,
        json!({"features":{"languages":{"rust":{"inline_comment_lens":true}}}}),
    );
    for (uri, language, source, visible) in [
        ("file:///a.rs", "rust", "x(); // note", Some("// note")),
        ("file:///a.py", "python", "x() # note", None),
        (
            "file:///a.js",
            "javascript",
            "x();\u{2028}// first\n// second",
            None,
        ),
        (
            "file:///a.php",
            "php",
            "<?php\n// first\n// second ?>",
            None,
        ),
        (
            "file:///b.php",
            "php",
            "<?php\n// first\n// second\n?>",
            Some("// first\n// second"),
        ),
    ] {
        client.open(uri, language, source, 1);
        let found = lenses(&mut client, uri);
        if let Some(comment) = visible {
            assert_eq!(lens_titles(&found), ["Translate", "Settings"]);
            let range = range_for(source, comment);
            assert!(found.iter().all(|lens| lens["range"] == range));
        } else {
            assert!(found.is_empty(), "{found:?}");
        }
    }
    client.finish(true);
}

#[test]
fn the_first_inline_translation_in_progress_leaves_only_the_top_menu_with_both_switches_off() {
    let uri = "file:///first.rs";
    let source = "x(); // A request that waits to be sent.";
    let range = range_for(source, "// A request that waits to be sent.");
    let mut client = Client::configured_documents(
        &["--mock-delay-ms", "1000"],
        false,
        false,
        json!({"features": {"comment_lens": false, "inline_comment_lens": false}}),
        true,
    );
    client.open(uri, "rust", source, 1);
    let id = client.request_hover(uri, range["start"].clone());
    let found = lenses(&mut client, uri);
    assert_eq!(
        lens_titles(&found),
        ["Translation LSP: Auto-translate: On", "Zed settings"]
    );
    let top = json!({"line": 0, "character": 0});
    assert!(
        found
            .iter()
            .all(|lens| lens["range"] == json!({"start": top, "end": top}))
    );
    let actions = client.actions(uri, range.clone());
    assert!(
        actions
            .as_array()
            .unwrap()
            .iter()
            .any(|action| action["command"]["command"] == "translation-lsp.cancel-range")
    );
    assert_eq!(client.receive(id, TIMEOUT).unwrap()["range"], range);
    client.finish(true);
}

#[test]
fn hidden_inline_work_keeps_hover_cancel_retry_and_the_failure_heading() {
    let uri = "file:///hidden.rs";
    let source = "x(); // A request that waits to be sent.";
    let range = range_for(source, "// A request that waits to be sent.");
    let cursor = json!({"start":range["start"], "end":range["start"]});
    for hover in [json!({}), json!({"header": true})] {
        let mut client = Client::configured(
            &["--mock-delay-ms", "500", "--mock-fail"],
            false,
            false,
            json!({"hover": hover}),
        );
        client.open(uri, "rust", source, 1);
        let id = client.request_hover(uri, range["start"].clone());
        assert!(lenses(&mut client, uri).is_empty());
        let actions = client.actions(uri, cursor.clone());
        assert!(
            actions
                .as_array()
                .unwrap()
                .iter()
                .any(|a| a["command"]["command"] == "translation-lsp.cancel-range")
        );
        assert_error(client.receive(id, TIMEOUT), -32803);
        assert!(lenses(&mut client, uri).is_empty());
        let failure = client.hover(uri, range["start"].clone());
        assert!(
            failure["contents"]["value"]
                .as_str()
                .unwrap()
                .starts_with("> **Translation LSP: translation failed**")
        );
        let actions = client.actions(uri, cursor.clone());
        assert!(
            actions
                .as_array()
                .unwrap()
                .iter()
                .any(|a| a["command"]["command"] == "translation-lsp.retry")
        );
        client.finish(true);
    }
}

#[test]
fn inline_lenses_hide_only_selections_fully_inside_the_comment() {
    let uri = "file:///selection.rs";
    let source = "x(); // Note: A request that waits to be sent.";
    let mut client = Client::new(&[]);
    client.open(uri, "rust", source, 1);
    let part = range_for(source, "A request that waits to be sent.");
    let action = client.action(uri, part.clone());
    ready(&mut client, action);
    assert!(lenses(&mut client, uri).is_empty());
    assert_eq!(client.hover(uri, part["start"].clone())["range"], part);

    // The mock rejects this selection. Its failure and Retry must be visible.
    let across = range_for(source, "x(); // Note:");
    let action = client.action(uri, across.clone());
    let id = client.execute(action);
    assert!(client.receive(id, TIMEOUT).unwrap().is_null());
    assert_eq!(client.notice()["type"], 1);
    let found = lenses(&mut client, uri);
    assert_eq!(
        lens_titles(&found),
        ["Translation failed", "Retry", "Settings"]
    );
    assert!(found.iter().all(|lens| lens["range"] == across));
    client.finish(true);
}

#[cfg(not(windows))]
#[test]
fn a_lens_lookup_restores_a_hidden_inline_translation_from_disk_before_hover() {
    use std::time::SystemTime;

    let uri = "file:///stored.rs";
    let source =
        "x(); // A request that waits to be sent.\n// The address that the request is sent to.";
    let start = range_for(source, "// A request that waits to be sent.")["start"].clone();
    let home = Home::new();
    let mut options = json!({"disk_cache": {"enabled": true}});
    let mut client = Client::configured_in(&[], false, false, options.clone(), false, home.clone());
    client.open(uri, "rust", source, 1);
    let hover = client.hover(uri, start.clone());
    assert!(!hover.is_null());
    client.finish(true);
    let path = fs::read_dir(home.translations())
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    // A successful read marks a translation older than an hour as used.
    let old = SystemTime::now() - Duration::from_secs(7200);
    fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(old)
        .unwrap();
    let modified = || fs::metadata(&path).unwrap().modified().unwrap();
    let before = modified();

    let mut client = Client::configured_in(&[], false, false, options.clone(), false, home.clone());
    client.open(uri, "rust", source, 1);
    let other = range_for(source, "// The address that the request is sent to.");
    assert!(!client.hover(uri, other["start"].clone()).is_null());
    client.finish(true);

    options["features"] = json!({"comment_hover": false});
    let mut client = Client::configured_in(&["--mock-fail"], false, false, options, false, home);
    client.open(uri, "rust", source, 1);
    assert!(client.hover(uri, start.clone()).is_null());
    assert_eq!(
        lens_titles(&lenses(&mut client, uri)),
        ["Translate", "Settings"]
    );
    // The other comment follows the inline one in the same lookup.
    let found = lenses_until(&mut client, uri, "the stored translation", |titles| {
        titles.contains(&"要求を送る先のアドレス。")
    });
    assert_eq!(
        lens_titles(&found),
        ["要求を送る先のアドレス。", "Settings"]
    );
    assert!(found.iter().all(|lens| lens["range"] == other));
    assert!(modified() > before);
    assert_eq!(client.hover(uri, start), hover);
    assert_eq!(
        lens_titles(&lenses(&mut client, uri)),
        ["要求を送る先のアドレス。", "Settings"]
    );
    client.finish(true);
}

/// Opens the server menu with `settings`, checks its message and titles, and
/// that the command that opened it is answered before anything is chosen,
/// and picks `choice`.
fn choose_in_menu<const N: usize>(
    client: &mut Client,
    settings: &Value,
    message: &str,
    titles: [&str; N],
    choice: &str,
) {
    let id = client.execute(settings.clone());
    let menu = client.prompt();
    // Every field, so that a client that names nothing gets what it got
    // before clients could name `choose`.
    assert_eq!(
        menu.params,
        json!({
            "type": 3,
            "message": message,
            "actions": titles.map(|title| json!({"title": title})).as_slice(),
        })
    );
    assert!(client.receive(id, TIMEOUT).unwrap().is_null());
    client.send(Response::new_ok(menu.id, json!({"title": choice})).into());
}

/// Opens the server menu of a client that names `choose`, checks it as
/// `choose_in_menu` does, and picks the choice with `id`.
fn choose_by_id<const N: usize>(
    client: &mut Client,
    settings: &Value,
    message: &str,
    titles: [&str; N],
    id: &str,
) {
    let request = client.execute(settings.clone());
    let menu = client.choice();
    let choices: Vec<_> = titles
        .iter()
        .enumerate()
        .map(|(index, title)| json!({"id": index.to_string(), "title": title}))
        .collect();
    assert_eq!(
        menu.params,
        json!({"kind": "menu", "message": message, "choices": choices})
    );
    assert!(client.receive(request, TIMEOUT).unwrap().is_null());
    client.send(Response::new_ok(menu.id, json!({"id": id})).into());
}

#[test]
fn the_settings_code_lens_turns_automatic_translation_off_and_on_and_opens_zed_settings() {
    const ON: &str =
        "Automatic translation: On  \n(comment Hover and automatic selection translation)";
    const OFF: &str = "Automatic translation: Off until the language server restarts";
    let uri = "file:///settings-lens.rs";
    let mut client = lens_client(&["--mock-delay-ms", "1000"], uri, true);
    let start = range_for(COMMENT_DOCUMENT, COMMENT)["start"].clone();
    let hover = client.request_hover(uri, start.clone());
    let found = running_lenses(&mut client, uri);
    let settings = found[2]["command"].clone();
    assert_eq!(settings["title"], "Settings");

    // Turning automatic translation off cancels the comment Hover in progress
    // and starts no other, but leaves the comment's Translate.
    choose_in_menu(
        &mut client,
        &settings,
        ON,
        [
            "Turn off automatic translation",
            "Open Zed settings file",
            "Delete all cached translations",
        ],
        "Turn off automatic translation",
    );
    let error = client.receive(hover, TIMEOUT).unwrap_err();
    assert_eq!(error.code, ErrorCode::RequestCanceled as i32);
    assert!(client.hover(uri, start.clone()).is_null());
    assert_eq!(
        lens_titles(&lenses(&mut client, uri)),
        ["Translate", "Settings"]
    );

    choose_in_menu(
        &mut client,
        &settings,
        OFF,
        [
            "Turn on automatic translation",
            "Open Zed settings file",
            "Delete all cached translations",
        ],
        "Turn on automatic translation",
    );
    let range = range_for(COMMENT_DOCUMENT, COMMENT);
    assert_preview(&client.hover(uri, start), COMMENT, COMMENT_JA, &range);

    choose_in_menu(
        &mut client,
        &settings,
        ON,
        [
            "Turn off automatic translation",
            "Open Zed settings file",
            "Delete translations of this document",
            "Delete all cached translations",
        ],
        "Open Zed settings file",
    );
    let document = client.document();
    assert_eq!(document.params["external"], false);
    let path = document.params["uri"].as_str().unwrap().to_lowercase();
    assert!(
        path.starts_with("file:///") && path.ends_with("/zed/settings.json"),
        "{path}"
    );
    client.send(Response::new_ok(document.id, json!({"success": true})).into());
    client.finish(true);
}

#[test]
fn hover_translates_while_the_settings_menu_is_open() {
    const OFF: &str = "Automatic translation: Off until the language server restarts";
    let uri = "file:///open-menu.rs";
    let mut client = lens_client(&[], uri, true);
    let found = lenses(&mut client, uri);
    assert_eq!(lens_titles(&found), ["Translate", "Settings"]);
    let id = client.execute(found[1]["command"].clone());
    let menu = client.prompt();
    assert!(client.receive(id, TIMEOUT).unwrap().is_null());

    let start = range_for(COMMENT_DOCUMENT, COMMENT)["start"].clone();
    let range = range_for(COMMENT_DOCUMENT, COMMENT);
    assert_preview(&client.hover(uri, start), COMMENT, COMMENT_JA, &range);

    client
        .send(Response::new_ok(menu.id, json!({"title": "Turn off automatic translation"})).into());
    let id = client.execute(found[1]["command"].clone());
    let menu = client.prompt();
    assert!(client.receive(id, TIMEOUT).unwrap().is_null());
    assert_eq!(menu.params["message"], OFF);
    client.send(Response::new_ok(menu.id, Value::Null).into());
    client.finish(true);
}

#[test]
fn server_starts_with_or_without_the_stdio_argument() {
    for arguments in [&[][..], &["--stdio"], &["--stdio", "--mock-delay-ms", "1"]] {
        let mut client = Client::new(arguments);
        client.open("file:///started.md", "markdown", MARKDOWN_DOCUMENT, 1);
        let hover = client.call(
            "textDocument/hover",
            json!({
                "textDocument": {"uri": "file:///started.md"},
                "position": {"line": 0, "character": 0}
            }),
        );
        assert!(hover.unwrap().is_null());
        client.finish(true);
    }
}

#[test]
fn initialization_rejects_invalid_public_settings_before_mock_override() {
    for options in [
        json!({"hover_timeout_ms":999}),
        json!({"selection_timeout_ms":120001}),
        json!({"document_timeout_ms":600001}),
        json!({"selection_debounce_ms":99}),
        json!({"features":{"automatic_selection":"false"}}),
        json!({"markdown_auto_translate":false}),
        json!({"hover_timeout_ms":1.5}),
        json!({"unknown_setting":true}),
        json!({"translation_limits":{"input_kib":{"document":16385}}}),
        json!({"translation_limits":{"work":{"admitted":65}}}),
        json!({"translation_limits":{"output_kib":16384,"work":{"concurrent":8}}}),
    ] {
        let mut client = Client::spawn(&["--mock-timeout-ms", "80"], false, false);
        let error = client
            .call(
                "initialize",
                json!({
                    "capabilities":{}, "initializationOptions":options
                }),
            )
            .unwrap_err();
        assert_eq!(error.code, -32602);
        assert!(error.message.is_ascii());
        client.notify("exit", Value::Null);
        assert!(!client.child.wait().unwrap().success());
        client.reader.take().unwrap().join().unwrap();
        assert!(client.messages.try_iter().next().is_none());
        assert!(
            client
                .stderr
                .take()
                .unwrap()
                .join()
                .unwrap()
                .contains("translation")
        );
    }
}

#[test]
fn anthropic_settings_errors_name_the_setting_at_initialization() {
    for (provider, message) in [
        (
            json!({"name": "anthropic_api", "effort": "minimal"}),
            "provider.effort must be one of low, medium, high, xhigh, max",
        ),
        (
            json!({"name": "anthropic_api", "effort": "max", "thinking": false}),
            "provider.thinking must not be false when provider.effort is max",
        ),
        (
            json!({"name": "anthropic_api", "model": " "}),
            "provider.model must be nonempty",
        ),
        (
            json!({"name": "anthropic_api", "document": {"effort": "high"}}),
            "provider.document.model is required",
        ),
    ] {
        let mut client = Client::spawn(&[], false, false);
        let error = client
            .call(
                "initialize",
                json!({"capabilities": {}, "initializationOptions": {"provider": provider}}),
            )
            .unwrap_err();
        assert_eq!(error.code, -32602);
        assert!(error.message.starts_with(message), "{}", error.message);
        client.notify("exit", Value::Null);
        assert!(!client.child.wait().unwrap().success());
    }
}

#[test]
fn plamo_translate_settings_errors_name_the_setting_at_initialization() {
    let service = json!({
        "name": "plamo_translate",
        "base_url": "http://127.0.0.1:9/v1",
        "model": "synthetic/plamo",
    });
    let with = |field: &str, value: Value| {
        let mut options = json!({ "provider": service });
        options["provider"][field] = value;
        options
    };
    for (options, message) in [
        (
            json!({"provider": {"name": "plamo_translate", "model": "synthetic/plamo"}}),
            "provider.base_url is required",
        ),
        (
            with("model", json!("a b")),
            "provider.model must not contain whitespace",
        ),
        (
            with("effort", json!("low")),
            "Invalid translation settings: check field names and value types",
        ),
        (
            json!({"provider": service, "target_language": "Japanese"}),
            "target_language must be a language code, such as ja or pt-BR, with provider plamo_translate",
        ),
    ] {
        let mut client = Client::spawn(&[], false, false);
        let error = client
            .call(
                "initialize",
                json!({"capabilities": {}, "initializationOptions": options}),
            )
            .unwrap_err();
        assert_eq!(error.code, -32602);
        assert!(error.message.starts_with(message), "{}", error.message);
        client.notify("exit", Value::Null);
        assert!(!client.child.wait().unwrap().success());
    }
}

#[test]
fn settings_written_as_arrays_are_rejected_at_initialization() {
    for options in [
        json!([]),
        json!({"translation_limits": {"work": []}}),
        json!({"provider": ["anthropic_api"]}),
        json!({"provider": {"name": "chatgpt", "model": "m", "document": ["synthetic-tab", "low"]}}),
    ] {
        let mut client = Client::spawn(&[], false, false);
        let error = client
            .call(
                "initialize",
                json!({"capabilities": {}, "initializationOptions": options}),
            )
            .unwrap_err();
        assert_eq!(error.code, -32602);
        assert_eq!(
            error.message,
            "Invalid translation settings: check field names and value types"
        );
        client.notify("exit", Value::Null);
        assert!(!client.child.wait().unwrap().success());
    }
}

#[test]
fn public_deadlines_separate_hover_waiting_from_retained_execution() {
    let mut client = Client::configured(
        &["--mock-delay-ms", "1400"],
        false,
        false,
        json!({"hover_timeout_ms":1000,"selection_timeout_ms":1800,"features":{"automatic_selection":false}}),
    );
    let uri = "file:///configured-deadline.rs";
    client.open(uri, "rust", COMMENT_DOCUMENT, 1);
    let range = range_for(COMMENT_DOCUMENT, COMMENT);
    let action = client.action(uri, range.clone());
    let hover = client.request_hover(uri, range["start"].clone());
    let command = client.execute(action);
    assert!(client.receive(command, TIMEOUT).unwrap().is_null());
    assert_error(client.receive(hover, TIMEOUT), -32803);
    let notice = client.notice();
    assert_eq!(notice["type"], 3);
    assert_preview(
        &client.hover(uri, range["start"].clone()),
        COMMENT,
        COMMENT_JA,
        &range,
    );
    client.finish(true);
    let mut client = Client::configured(
        &["--mock-delay-ms", "400", "--mock-timeout-ms", "80"],
        false,
        false,
        json!({"hover_timeout_ms":1000,"selection_timeout_ms":1800}),
    );
    client.open(uri, "rust", COMMENT_DOCUMENT, 1);
    let action = client.action(uri, range.clone());
    let command = client.execute(action);
    assert!(client.receive(command, TIMEOUT).unwrap().is_null());
    assert_eq!(client.notice()["type"], 1);
    let failed = client.hover(uri, range["start"].clone());
    assert!(
        failed["contents"]["value"]
            .as_str()
            .unwrap()
            .contains("translation failed")
    );
    client.finish(true);
}

#[test]
fn progress_registration_does_not_block_hover_or_coalesced_waiter_cancellation() {
    let mut client = Client::with_activity(&["--mock-delay-ms", "700"], true, true);
    let uri = "file:///progress.rs";
    client.open(uri, "rust", COMMENT_DOCUMENT, 1);
    let position = range_for(COMMENT_DOCUMENT, COMMENT)["start"].clone();
    let first = client.request_hover(uri, position.clone());
    let create = client.create_progress();
    assert!(client.progress.is_empty());
    let sync = Instant::now();
    assert!(client.hover(uri, json!({"line":0,"character":0})).is_null());
    assert!(sync.elapsed() < Duration::from_millis(400));
    let second = client.request_hover(uri, position);
    client.notify("$/cancelRequest", json!({"id":first}));
    assert_error(client.receive(first, TIMEOUT), -32800);
    client.send(Response::new_ok(create.id, Value::Null).into());
    let begin = client.progress_kind("begin");
    assert_eq!(begin["token"], create.params["token"]);
    assert_eq!(begin["value"]["title"], "Translation LSP");
    assert_eq!(begin["value"]["cancellable"], true);
    // The worker reports that it started the job on its own thread, so the
    // progress may begin before the job counts as running.
    let running = "Translating: 1, queued: 0";
    if begin["value"]["message"] != running {
        assert_eq!(begin["value"]["message"], "Queued: 1");
        assert_eq!(client.progress_kind("report")["value"]["message"], running);
    }
    assert_preview(
        &client.receive(second, TIMEOUT).unwrap(),
        COMMENT,
        COMMENT_JA,
        &range_for(COMMENT_DOCUMENT, COMMENT),
    );
    assert_eq!(client.progress_kind("end")["token"], create.params["token"]);
    assert!(
        client.creates.is_empty(),
        "Coalesced owners count as one job"
    );
    assert!(client.statuses.is_empty());
    assert!(
        client.notifications.is_empty(),
        "Automatic Hover does not add INFO"
    );
    client.finish(true);
}

#[test]
fn delayed_progress_ack_and_old_cancel_do_not_revive_edited_or_closed_work() {
    let mut client = Client::with_activity(&["--mock-delay-ms", "1500"], true, true);
    let uri = "file:///progress-edited.rs";
    client.open(uri, "rust", COMMENT_DOCUMENT, 1);
    let position = range_for(COMMENT_DOCUMENT, COMMENT)["start"].clone();
    let old_hover = client.request_hover(uri, position.clone());
    let old_create = client.create_progress();
    client.change(uri, 2, json!([{"text":COMMENT_DOCUMENT}]));
    assert_error(client.receive(old_hover, TIMEOUT), -32801);
    let current_hover = client.request_hover(uri, position);
    assert!(client.hover(uri, json!({"line":0,"character":0})).is_null());
    assert!(
        client.creates.is_empty(),
        "One outstanding registration only"
    );
    client.send(Response::new_ok(old_create.id.clone(), Value::Null).into());
    let old_begin = client.progress_kind("begin");
    assert_eq!(old_begin["token"], old_create.params["token"]);
    assert!(old_begin["value"].get("message").is_none());
    assert_eq!(
        client.progress_kind("end")["token"],
        old_create.params["token"]
    );
    let current_create = client.create_progress();
    assert_ne!(current_create.params["token"], old_create.params["token"]);
    client.notify(
        "window/workDoneProgress/cancel",
        json!({"token":old_create.params["token"]}),
    );
    client.send(Response::new_ok(old_create.id, Value::Null).into());
    client.send(Response::new_ok(current_create.id, Value::Null).into());
    assert_eq!(
        client.progress_kind("begin")["token"],
        current_create.params["token"]
    );
    client.close(uri);
    assert_error(client.receive(current_hover, TIMEOUT), -32801);
    assert_eq!(
        client.progress_kind("end")["token"],
        current_create.params["token"]
    );
    assert!(client.statuses.is_empty());
    assert!(client.notifications.is_empty());
    client.finish(true);
}

#[test]
fn progress_cancel_retires_running_and_queued_jobs_and_shutdown_flushes_end() {
    let mut client = Client::with_activity(&["--mock-delay-ms", "1500"], true, false);
    let position = range_for(COMMENT_DOCUMENT, COMMENT)["start"].clone();
    let mut owners = Vec::new();
    for index in 0..3 {
        let uri = format!("file:///progress-queue-{index}.rs");
        client.open(&uri, "rust", COMMENT_DOCUMENT, 1);
        owners.push(client.request_hover(&uri, position.clone()));
    }
    let create = client.create_progress();
    assert!(
        client
            .hover(
                "file:///progress-queue-0.rs",
                json!({"line":0,"character":0})
            )
            .is_null()
    );
    client.send(Response::new_ok(create.id, Value::Null).into());
    let mut progress = client.progress_kind("begin");
    while progress["value"]["message"] != "Translating: 2, queued: 1" {
        assert!(matches!(
            progress["value"]["message"].as_str(),
            Some("Queued: 3" | "Translating: 1, queued: 2")
        ));
        progress = client.progress_kind("report");
    }
    client.notify(
        "window/workDoneProgress/cancel",
        json!({"token":create.params["token"]}),
    );
    for id in owners {
        assert_error(client.receive(id, TIMEOUT), -32800);
    }
    assert_eq!(client.progress_kind("end")["token"], create.params["token"]);
    let pending = client.request_hover("file:///progress-queue-0.rs", position);
    let create = client.create_progress();
    client.send(Response::new_ok(create.id, Value::Null).into());
    client.progress_kind("begin");
    let shutdown = client.request("shutdown", Value::Null);
    assert_error(client.receive(pending, TIMEOUT), -32800);
    assert!(client.receive(shutdown, TIMEOUT).unwrap().is_null());
    assert_eq!(client.progress_kind("end")["token"], create.params["token"]);
    client.notify("exit", Value::Null);
    assert!(client.child.wait().unwrap().success());
    client.reader.take().unwrap().join().unwrap();
    assert!(client.messages.try_iter().next().is_none());
    assert!(client.stderr.take().unwrap().join().unwrap().is_empty());
}

#[test]
fn translation_problems_clear_on_edit_and_fallback_channels_remain_independent() {
    for (args, expected) in [
        (vec!["--mock-fail"], "Simulated mock translation failure"),
        (
            vec!["--mock-delay-ms", "1000", "--mock-timeout-ms", "80"],
            "Translation timed out. Try a shorter selection or adjust the timeout in the settings.",
        ),
    ] {
        let mut client = Client::with_activity(&args, false, true);
        let uri = "file:///problem.rs";
        client.open(uri, "rust", COMMENT_DOCUMENT, 1);
        let position = range_for(COMMENT_DOCUMENT, COMMENT)["start"].clone();
        let failed = client.request_hover(uri, position);
        assert_error(client.receive(failed, TIMEOUT), -32803);
        assert_eq!(
            client.status(),
            json!({
                "health":"warning", "quiescent":true, "message":expected
            })
        );
        client.change(uri, 2, json!([{"text":COMMENT_DOCUMENT}]));
        assert_eq!(client.status(), json!({"health":"ok","quiescent":true}));
        assert!(client.creates.is_empty());
        assert!(client.progress.is_empty());
        assert!(client.notifications.is_empty());
        client.finish(true);
    }
    let mut client = Client::with_activity(&["--mock-delay-ms", "60"], true, false);
    let uri = "file:///declined.rs";
    client.open(uri, "rust", COMMENT_DOCUMENT, 1);
    let hover = client.request_hover(uri, range_for(COMMENT_DOCUMENT, COMMENT)["start"].clone());
    let create = client.create_progress();
    client.send(Response::new_err(create.id, -32601, "unsupported".into()).into());
    assert!(
        client.receive(hover, TIMEOUT).unwrap()["contents"]["value"]
            .as_str()
            .unwrap()
            .contains(COMMENT_JA)
    );
    assert!(client.progress.is_empty());
    client.finish(true);
}

#[test]
fn a_failed_ticket_reports_its_problem_while_another_ticket_remains_busy() {
    let mut client = Client::with_activity(
        &["--mock-delay-ms", "10000", "--mock-timeout-ms", "2000"],
        false,
        true,
    );
    let position = range_for(COMMENT_DOCUMENT, COMMENT)["start"].clone();
    client.open("file:///problem-first.rs", "rust", COMMENT_DOCUMENT, 1);
    let first = client.request_hover("file:///problem-first.rs", position.clone());
    assert!(
        client
            .hover("file:///problem-first.rs", json!({"line":0,"character":0}))
            .is_null()
    );
    thread::sleep(Duration::from_millis(50));
    client.open("file:///problem-second.rs", "rust", COMMENT_DOCUMENT, 1);
    let second = client.request_hover("file:///problem-second.rs", position);
    assert_error(client.receive(first, TIMEOUT), -32803);
    assert_eq!(
        client.status(),
        json!({
            "health":"warning", "quiescent":false, "message":"Translation timed out. Try a shorter selection or adjust the timeout in the settings."
        })
    );
    assert_error(client.receive(second, TIMEOUT), -32803);
    assert_eq!(
        client.status(),
        json!({
            "health":"warning", "quiescent":true, "message":"Translation timed out. Try a shorter selection or adjust the timeout in the settings."
        })
    );
    assert!(client.notifications.is_empty());
    client.finish(true);
}

#[test]
fn comment_and_markdown_selection_preview_leave_source_unchanged() {
    for (uri, language, document, selected, translated) in [
        (
            "file:///comment.rs",
            "rust",
            COMMENT_DOCUMENT,
            COMMENT,
            COMMENT_JA,
        ),
        (
            "file:///paragraph.md",
            "markdown",
            MARKDOWN_DOCUMENT,
            PARAGRAPH,
            PARAGRAPH_JA,
        ),
        (
            "file:///document.txt",
            "plaintext",
            sample!("document.txt"),
            PARAGRAPH,
            PARAGRAPH_JA,
        ),
    ] {
        // A server of its own, which keeps no translation of the same text.
        let mut client = Client::new(&["--mock-delay-ms", "40"]);
        client.open(uri, language, document, 1);
        let range = range_for(document, selected);
        let action = client.action(uri, range.clone());
        // Allow enough time for an incorrectly started mock job to finish.
        thread::sleep(Duration::from_millis(100));
        if language != "rust" {
            assert!(client.hover(uri, range["start"].clone()).is_null());
        }
        let started = Instant::now();
        let execution = client.execute(action.clone());
        assert!(client.receive(execution, TIMEOUT).unwrap().is_null());
        let notice = client.notice();
        assert_eq!(notice["type"], 3);
        assert!(notice["message"].as_str().unwrap().ends_with(READY));
        client.notifications.clear();
        assert!(
            started.elapsed() >= Duration::from_millis(35),
            "Listing candidates must not start or cache a translation"
        );
        let hover = client.hover(uri, range["start"].clone());
        assert_preview(&hover, selected, translated, &range);
        if language == "markdown" {
            let markdown = hover["contents"]["value"].as_str().unwrap();
            let code: Vec<_> = Parser::new(markdown)
                .filter_map(|event| match event {
                    Event::Code(code) => Some(code.into_string()),
                    _ => None,
                })
                .collect();
            assert_eq!(code, ["retry_count"]);
        }
        // Hover has no selection payload: the preview survives clearing the selection.
        assert_preview(
            &client.hover(uri, range["end"].clone()),
            selected,
            translated,
            &range,
        );
        // The paragraph starts the Plain Text sample, so the blank line after
        // it stands outside the range there.
        let outside = if range["start"]["line"] == 0 {
            json!({"line": range["end"]["line"].as_u64().unwrap() + 1, "character": 0})
        } else {
            json!({"line": 0, "character": 0})
        };
        assert!(client.hover(uri, outside).is_null());
        assert_eq!(client.action(uri, range.clone()), action);
        let cached = client.execute(action);
        assert!(client.receive(cached, TIMEOUT).unwrap().is_null());
        let notice = client.notice();
        assert_eq!(notice["type"], 3);
        assert!(notice["message"].as_str().unwrap().ends_with(READY));
        client.notifications.clear();
        client.finish(true);
    }
}

#[test]
fn a_notice_names_the_file_as_it_is_written_and_not_as_its_uri_encodes_it() {
    let mut client = Client::new(&[]);
    let uri = "file:///work/%E7%BF%BB%E8%A8%B3%20notes.md";
    client.open(uri, "markdown", MARKDOWN_DOCUMENT, 1);
    let action = client.action(uri, range_for(MARKDOWN_DOCUMENT, PARAGRAPH));
    let execution = client.execute(action);
    assert!(client.receive(execution, TIMEOUT).unwrap().is_null());
    assert_eq!(
        client.notice(),
        json!({"type": 3, "message": format!("翻訳 notes.md:3-4: {READY}")})
    );
    client.finish(true);
}

#[test]
fn a_selected_term_is_shown_as_a_dictionary_entry() {
    let mut client = Client::new(&[]);
    for (uri, language, document) in [
        ("file:///paragraph.md", "markdown", MARKDOWN_DOCUMENT),
        ("file:///document.txt", "plaintext", sample!("document.txt")),
    ] {
        client.open(uri, language, document, 1);
        let range = range_for(document, "retry_count");
        let action = client.action(uri, range.clone());
        let execution = client.execute(action);
        assert!(client.receive(execution, TIMEOUT).unwrap().is_null());
        client.notice();
        let hover = client.hover(uri, range["start"].clone());
        assert_eq!(hover["range"], range);
        assert_eq!(
            hover["contents"]["value"],
            concat!(
                "**retry\\_count** — 識別子\n\n1. 再試行の回数\n\n",
                "retry (再試行) + count (回数) → 再試行した回数\n\n",
                "*Example:* The retry\\_count value is preserved. — retry\\_count の値は保持される。\n"
            )
        );
        // The CodeLens line is plain text, which shows no Markdown.
        let found = lenses(&mut client, uri);
        let titles: Vec<_> = found
            .iter()
            .filter(|lens| lens["range"] == range)
            .map(|lens| lens["command"]["title"].as_str().unwrap())
            .collect();
        assert_eq!(titles, ["retry_count — 再試行の回数"], "{found:?}");
    }
    client.finish(true);
}

#[test]
fn whole_line_selections_with_whitespace_keep_their_hover_ranges() {
    let mut client = Client::new(&[]);
    let uri = "file:///two-selections.md";
    let comment = format!("    {}\r\n", COMMENT.replace('\n', "\r\n"));
    let paragraph = format!("{}\r\n", PARAGRAPH.replace('\n', "\r\n"));
    let document = format!("前🚀\r\n{comment}separator\r\n{paragraph}Tail");
    client.open(uri, "markdown", &document, 1);
    let first_range = range_for(&document, &comment);
    let action = client.action(uri, first_range.clone());
    let execution = client.execute(action);
    client.receive(execution, TIMEOUT).unwrap();
    assert_preview(
        &client.hover(uri, first_range["end"].clone()),
        &comment,
        COMMENT_JA,
        &first_range,
    );

    let last_range = range_for(&document, &paragraph);
    let action = client.action(uri, last_range.clone());
    assert_preview(
        &client.hover(uri, first_range["start"].clone()),
        &comment,
        COMMENT_JA,
        &first_range,
    );
    let execution = client.execute(action);
    client.receive(execution, TIMEOUT).unwrap();
    assert_preview(
        &client.hover(uri, first_range["end"].clone()),
        &comment,
        COMMENT_JA,
        &first_range,
    );
    assert_preview(
        &client.hover(uri, last_range["end"].clone()),
        &paragraph,
        PARAGRAPH_JA,
        &last_range,
    );
    let mut beyond = last_range["end"].clone();
    beyond["character"] = json!(beyond["character"].as_u64().unwrap() + 1);
    assert!(client.hover(uri, beyond).is_null());
    client.finish(true);
}

#[test]
fn unsaved_utf16_crlf_and_incremental_updates_select_the_current_source() {
    let mut client = Client::new(&[]);
    let uri = "file:///unsaved.md";
    client.open(uri, "markdown", "Disk text", 1);
    let original = PARAGRAPH.replace('\n', "\r\n");
    let final_document = format!("前🚀 {original}\r\nTail");
    let initial_document = final_document.replace("temporary", "permanent");
    client.change(uri, 2, json!([{ "text": initial_document }]));
    client.change(
        uri,
        3,
        json!([{
            "range": { "start": {"line": 1, "character": 19}, "end": {"line": 1, "character": 28} },
            "text": "temporary"
        }]),
    );
    let range = range_for(&final_document, &original);
    assert_eq!(range["start"], json!({"line": 0, "character": 4}));
    let action = client.action(uri, range.clone());
    assert_eq!(action["arguments"][0]["version"], 3);
    let execution = client.execute(action.clone());
    client.receive(execution, TIMEOUT).unwrap();
    assert_preview(
        &client.hover(uri, range["end"].clone()),
        &original,
        PARAGRAPH_JA,
        &range,
    );

    client.change(
        uri,
        4,
        json!([{
            "range": { "start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 0} },
            "text": "extra "
        }]),
    );
    assert!(client.hover(uri, range["start"].clone()).is_null());
    let stale = client.execute(action);
    assert_error(client.receive(stale, TIMEOUT), -32801);
    let new_document = format!("extra {final_document}");
    let range = range_for(&new_document, &original);
    let action = client.action(uri, range.clone());
    let execution = client.execute(action);
    client.receive(execution, TIMEOUT).unwrap();
    assert_preview(
        &client.hover(uri, range["start"].clone()),
        &original,
        PARAGRAPH_JA,
        &range,
    );
    client.finish(true);
}

#[test]
fn five_second_first_hover_returns_translation_without_blocking_sync() {
    let mut client = Client::new(&["--mock-delay-ms", "5000"]);
    let slow_uri = "file:///slow.rs";
    let other_uri = "file:///other.md";
    client.open(slow_uri, "rust", COMMENT_DOCUMENT, 1);
    client.open(other_uri, "markdown", MARKDOWN_DOCUMENT, 1);
    let range = range_for(COMMENT_DOCUMENT, COMMENT);
    let started = Instant::now();
    let hover = client.request(
        "textDocument/hover",
        json!({
            "textDocument": { "uri": slow_uri }, "position": range["start"]
        }),
    );
    let outside_started = Instant::now();
    assert!(
        client
            .hover(slow_uri, json!({"line": 0, "character": 0}))
            .is_null()
    );
    let outside_hover = outside_started.elapsed();
    let other_started = Instant::now();
    assert!(
        client
            .hover(other_uri, json!({"line": 0, "character": 0}))
            .is_null()
    );
    let other_hover = other_started.elapsed();
    let change_started = Instant::now();
    let updated = format!("heading\n{MARKDOWN_DOCUMENT}");
    client.change(other_uri, 2, json!([{ "text": updated }]));
    let action = client.action(other_uri, range_for(&updated, PARAGRAPH));
    assert_eq!(action["arguments"][0]["version"], 2);
    let sync_round_trip = change_started.elapsed();
    assert!(outside_hover < Duration::from_millis(500));
    assert!(other_hover < Duration::from_millis(500));
    assert!(sync_round_trip < Duration::from_millis(500));
    assert!(started.elapsed() < Duration::from_secs(2));
    assert!(
        !client.replies.contains_key(&hover),
        "First Hover replied before its work completed"
    );
    assert_preview(
        &client.receive(hover, TIMEOUT).unwrap(),
        COMMENT,
        COMMENT_JA,
        &range,
    );
    let translation_time = started.elapsed();
    assert!(translation_time >= Duration::from_millis(4900));
    let mut durations = Vec::new();
    for _ in 0..100 {
        let started = Instant::now();
        assert_preview(
            &client.hover(slow_uri, range["end"].clone()),
            COMMENT,
            COMMENT_JA,
            &range,
        );
        durations.push(started.elapsed());
    }
    durations.sort();
    let p95 = durations[94];
    assert!(
        p95 < Duration::from_millis(250),
        "Cached stdio hover P95: {p95:?}"
    );
    eprintln!(
        "stdio (5000ms first Hover): outside={outside_hover:?}, other={other_hover:?}, sync={sync_round_trip:?}, first={translation_time:?}, cached P95={p95:?} (n=100)"
    );
    client.finish(true);
}

#[test]
fn edits_and_close_cancel_retained_work_and_reopen_rejects_old_actions() {
    let mut client = Client::new(&["--mock-delay-ms", "300"]);
    let uri = "file:///changing.md";
    client.open(uri, "markdown", MARKDOWN_DOCUMENT, 1);
    let range = range_for(MARKDOWN_DOCUMENT, PARAGRAPH);
    let old = client.action(uri, range.clone());
    let command = client.execute(old.clone());
    assert!(client.receive(command, TIMEOUT).unwrap().is_null());
    client.change(uri, 2, json!([{"text":MARKDOWN_DOCUMENT}]));
    assert!(client.hover(uri, range["start"].clone()).is_null());
    let command = client.execute(old);
    assert_error(client.receive(command, TIMEOUT), -32801);
    let action = client.action(uri, range.clone());
    let command = client.execute(action.clone());
    assert!(client.receive(command, TIMEOUT).unwrap().is_null());
    client.close(uri);
    client.open(uri, "markdown", MARKDOWN_DOCUMENT, 2);
    let command = client.execute(action);
    assert_error(client.receive(command, TIMEOUT), -32801);
    thread::sleep(Duration::from_millis(350));
    assert!(client.hover(uri, range["start"].clone()).is_null());
    assert!(client.notifications.is_empty());
    let action = client.action(uri, range.clone());
    let command = client.execute(action);
    assert!(client.receive(command, TIMEOUT).unwrap().is_null());
    assert_preview(
        &client.hover(uri, range["start"].clone()),
        PARAGRAPH,
        PARAGRAPH_JA,
        &range,
    );
    client.close(uri);
    assert!(client.hover(uri, range["start"].clone()).is_null());
    client.finish(true);
}

#[test]
fn command_request_cancellation_preserves_work_and_range_action_cancels_it() {
    let mut client = Client::new(&["--mock-delay-ms", "300"]);
    let uri = "file:///cancel.md";
    client.open(uri, "markdown", MARKDOWN_DOCUMENT, 1);
    let range = range_for(MARKDOWN_DOCUMENT, PARAGRAPH);
    let action = client.action(uri, range.clone());
    let id = RequestId::from("retained-command".to_owned());
    client.request_with_id(id.clone(), "workspace/executeCommand", action.clone());
    assert!(client.receive(id.clone(), TIMEOUT).unwrap().is_null());
    client.notify("$/cancelRequest", json!({"id":"retained-command"}));
    let actions = client.actions(uri, range.clone());
    let cancel = actions
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["command"]["command"] == "translation-lsp.cancel-range")
        .unwrap()["command"]
        .clone();
    let request = client.execute(cancel.clone());
    assert!(client.receive(request, TIMEOUT).unwrap().is_null());
    thread::sleep(Duration::from_millis(350));
    assert!(client.hover(uri, range["start"].clone()).is_null());
    client.request_with_id(id.clone(), "workspace/executeCommand", action);
    assert!(client.receive(id, TIMEOUT).unwrap().is_null());
    // Reusing an old cancellation action cannot cancel the new ticket.
    let stale = client.execute(cancel);
    assert!(client.receive(stale, TIMEOUT).unwrap().is_null());
    assert_preview(
        &client.hover(uri, range["start"].clone()),
        PARAGRAPH,
        PARAGRAPH_JA,
        &range,
    );
    client.finish(true);
}

#[test]
fn simulated_failures_are_visible_per_range_and_edits_clear_them() {
    for (args, text, selected) in [
        (vec!["--mock-fail"], MARKDOWN_DOCUMENT, PARAGRAPH),
        (vec![], "Arbitrary text", "Arbitrary text"),
    ] {
        let mut client = Client::new(&args);
        let uri = "file:///failure.md";
        client.open(uri, "markdown", text, 1);
        let range = range_for(text, selected);
        let action = client.action(uri, range.clone());
        let command = client.execute(action);
        assert!(client.receive(command, TIMEOUT).unwrap().is_null());
        let notice = client.notice();
        assert_eq!(notice["type"], 1);
        let hover = client.hover(uri, range["start"].clone());
        assert!(
            hover["contents"]["value"]
                .as_str()
                .unwrap()
                .contains("translation failed")
        );
        assert!(
            hover["contents"]["value"]
                .as_str()
                .unwrap()
                .contains("retry")
        );
        client.change(uri, 2, json!([{"text":MARKDOWN_DOCUMENT}]));
        assert!(client.hover(uri, json!({"line":0,"character":0})).is_null());
        client.finish(true);
    }
}

#[test]
fn invalid_ranges_empty_selections_and_command_arguments_are_rejected() {
    let mut client = Client::new(&[]);
    let uri = "file:///invalid.md";
    client.open(uri, "markdown", &format!("🚀 {PARAGRAPH}"), 1);
    for range in [
        json!({"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 0}}),
        json!({"start": {"line": 0, "character": 2}, "end": {"line": 0, "character": 3}}),
        json!({"start": {"line": 0, "character": 1}, "end": {"line": 0, "character": 3}}),
        json!({"start": {"line": 0, "character": 9}, "end": {"line": 0, "character": 5}}),
        json!({"start": {"line": 0, "character": 0}, "end": {"line": 99, "character": 0}}),
        json!({"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 999}}),
    ] {
        assert_eq!(client.actions(uri, range), json!([]));
    }
    let document = format!("🚀 {PARAGRAPH}");
    let mut action = client.action(uri, range_for(&document, PARAGRAPH));
    action["arguments"][0]["range"]["start"]["character"] = json!(1);
    let execution = client.execute(action);
    let error = client.receive(execution, TIMEOUT).unwrap_err();
    assert_eq!(error.code, -32602);
    assert_eq!(
        client.notifications,
        vec![json!({"type":1,"message":error.message})]
    );
    client.notifications.clear();
    let mut action = client.action(uri, range_for(&document, PARAGRAPH));
    action["arguments"][0]["targetLanguage"] = json!("en");
    let execution = client.execute(action);
    assert_error(client.receive(execution, TIMEOUT), -32602);
    let oversized = "a".repeat(16 * 1024 + 1);
    client.change(uri, 2, json!([{ "text": oversized }]));
    assert_eq!(
        client.actions(uri, range_for(&oversized, &oversized)),
        json!([])
    );
    assert_error(
        client.call(
            "workspace/executeCommand",
            json!({ "command": "other", "arguments": [] }),
        ),
        -32602,
    );
    assert_error(
        client.call("textDocument/hover", json!({ "bad": "parameters" })),
        -32602,
    );
    assert_error(client.call("unknown/request", json!({})), -32601);
    assert_eq!(
        client.notifications.len(),
        2,
        "Only explicit command failures notify"
    );
    client.finish(true);
}

#[test]
fn configurable_queue_accepts_multiple_ranges_and_shutdown_retires_retained_work() {
    let mut client = Client::configured(
        &["--mock-delay-ms", "5000"],
        false,
        false,
        json!({"translation_limits":{"work":{"admitted":4,"automatic":2,"concurrent":1}}}),
    );
    let uri = "file:///queue.md";
    let text = format!("{PARAGRAPH}\n\n{COMMENT}\n\n{PARAGRAPH}");
    client.open(uri, "markdown", &text, 1);
    let first = range_for(&text, PARAGRAPH);
    let second = range_for(&text, COMMENT);
    for range in [first.clone(), second] {
        let action = client.action(uri, range);
        let request = client.execute(action);
        assert!(client.receive(request, TIMEOUT).unwrap().is_null());
    }
    // An exact duplicate shares a job, rather than consuming another admission.
    let action = client.action(uri, first);
    let request = client.execute(action);
    assert!(client.receive(request, TIMEOUT).unwrap().is_null());
    for i in 0..2 {
        let uri = format!("file:///queued-{i}.md");
        client.open(&uri, "markdown", MARKDOWN_DOCUMENT, 1);
        let action = client.action(&uri, range_for(MARKDOWN_DOCUMENT, PARAGRAPH));
        let request = client.execute(action);
        assert!(client.receive(request, TIMEOUT).unwrap().is_null());
    }
    let uri = "file:///nested/overflow.md";
    client.open(uri, "markdown", MARKDOWN_DOCUMENT, 1);
    let action = client.action(uri, range_for(MARKDOWN_DOCUMENT, PARAGRAPH));
    let request = client.execute(action);
    let error = client.receive(request, TIMEOUT).unwrap_err();
    assert_eq!(error.code, -32803);
    assert_eq!(
        error.message,
        "overflow.md:3-4: Translation queue is full; this range was not accepted"
    );
    assert_eq!(
        client.notifications.last().unwrap(),
        &json!({"type":1,"message":error.message})
    );
    client.finish(true);
}

#[test]
fn newline_join_split_and_sequential_edits_keep_current_translation_ranges() {
    let mut client = Client::new(&[]);
    for language in ["rust", "markdown"] {
        let (sample, translation, start_character) = if language == "rust" {
            (format!("    {COMMENT}"), COMMENT_JA, 4)
        } else {
            (PARAGRAPH.into(), PARAGRAPH_JA, 0)
        };
        let uri = if language == "rust" {
            "file:///joined.rs"
        } else {
            "file:///joined.md"
        };
        let end_character = sample.lines().last().unwrap().encode_utf16().count();
        let range = |line| {
            json!({
                "start": {"line":line,"character":start_character},
                "end": {"line":line + 1,"character":end_character}
            })
        };
        let mut version = 1;
        client.open(uri, language, &format!("前🚀\rX\n{sample}"), version);
        let show = |client: &mut Client, line| {
            let range = range(line);
            let action = client.action(uri, range.clone());
            let request = client.execute(action);
            client.receive(request, TIMEOUT).unwrap();
            assert_preview(
                &client.hover(uri, range["start"].clone()),
                &sample,
                translation,
                &range,
            );
        };
        show(&mut client, 2);
        version += 1;
        client.change(
            uri,
            version,
            json!([{
                "range":{"start":{"line":1,"character":0},"end":{"line":1,"character":1}},
                "text":""
            }]),
        );
        show(&mut client, 1);
        version += 1;
        client.change(
            uri,
            version,
            json!([{
                "range":{"start":{"line":0,"character":3},"end":{"line":1,"character":0}},
                "text":"\rX\n"
            }, {
                "range":{"start":{"line":0,"character":0},"end":{"line":0,"character":3}},
                "text":"🚀前"
            }]),
        );
        show(&mut client, 2);
        version += 1;
        client.change(
            uri,
            version,
            json!([{
                "range":{"start":{"line":0,"character":3},"end":{"line":2,"character":0}},
                "text":"\n"
            }]),
        );
        show(&mut client, 1);
        client.close(uri);
    }
    client.finish(true);
}

#[test]
fn invalid_incremental_sync_discards_cache_and_recovers_with_full_text() {
    let mut client = Client::new(&[]);
    let uri = "file:///bad-update.md";
    client.open(uri, "markdown", MARKDOWN_DOCUMENT, 1);
    let range = range_for(MARKDOWN_DOCUMENT, PARAGRAPH);
    let action = client.action(uri, range.clone());
    let execution = client.execute(action);
    client.receive(execution, TIMEOUT).unwrap();
    // The translation is stored before the update.
    assert!(
        client.notice()["message"]
            .as_str()
            .unwrap()
            .ends_with(READY)
    );
    client.change(
        uri,
        2,
        json!([{
            "range": { "start": {"line": 3, "character": 38}, "end": {"line": 3, "character": 39} },
            "text": "bad surrogate edit"
        }]),
    );
    assert!(client.hover(uri, range["start"].clone()).is_null());
    // Without its text, the document has no translation to delete of its
    // own, while the stored one may still be deleted with the others.
    let actions = client.actions(uri, range.clone());
    let titles: Vec<_> = actions
        .as_array()
        .unwrap()
        .iter()
        .map(|action| action["title"].as_str().unwrap())
        .collect();
    assert_eq!(titles, ["Delete all cached translations"]);
    client.change(uri, 3, json!([{ "text": MARKDOWN_DOCUMENT }]));
    let action = client.action(uri, range.clone());
    let execution = client.execute(action);
    client.receive(execution, TIMEOUT).unwrap();
    assert_preview(
        &client.hover(uri, range["start"].clone()),
        PARAGRAPH,
        PARAGRAPH_JA,
        &range,
    );
    client.finish(false);
}

#[test]
fn automatic_hover_recognizes_comments_and_returns_only_known_translations() {
    let mut client = Client::new(&[]);
    let uri = "file:///fixture.rs";
    let range = range_for(COMMENT_DOCUMENT, COMMENT);
    for ending in ["\n", "\r\n", "\r"] {
        client.open(uri, "rust", &COMMENT_DOCUMENT.replace('\n', ending), 1);
        assert_preview(
            &client.hover(uri, range["start"].clone()),
            COMMENT,
            COMMENT_JA,
            &range,
        );
        assert_preview(
            &client.hover(uri, range["end"].clone()),
            COMMENT,
            COMMENT_JA,
            &range,
        );
        assert!(
            client
                .hover(uri, json!({"line": 3, "character": 10}))
                .is_null()
        );
        client.close(uri);
    }
    client.open(uri, "markdown", COMMENT_DOCUMENT, 1);
    assert!(client.hover(uri, range["start"].clone()).is_null());
    client.open(uri, "rust", &format!("let text = r#\"{COMMENT}\"#;"), 1);
    assert!(
        client
            .hover(uri, json!({"line": 1, "character": 10}))
            .is_null()
    );
    client.open(uri, "rust", "// Arbitrary comment", 1);
    assert_error(
        client.call(
            "textDocument/hover",
            json!({
                "textDocument": {"uri": uri}, "position": {"line": 0, "character": 5}
            }),
        ),
        -32803,
    );
    assert!(
        client.notifications.is_empty(),
        "Automatic Hover should be silent"
    );
    client.finish(true);
}

#[test]
fn general_comment_hovers_use_zed_language_ids_uri_dialects_and_new_versions() {
    let mut client = Client::new(&[]);
    for (uri, language, lead) in [
        ("file:///general.rs", "rust", "let s = r#\"// string\"#;"),
        (
            "file:///general.js",
            "javascript",
            "const t = `// template`; const view = <div>// jsx text</div>;",
        ),
        (
            "file:///general.jsx",
            "javascript",
            "const view = <div>// jsx text</div>;",
        ),
        ("file:///general.ts", "typescript", "const n: number = 1;"),
        ("file:///general.go", "go", "var s = \"// string\""),
        (
            "file:///general.java",
            "java",
            "String s = \"// string\" + '/';",
        ),
        (
            "file:///general.kt",
            "kotlin",
            "val s = \"// string ${\"/* string */\"}\"",
        ),
        ("file:///general.swift", "swift", "let s = #\"// string\"#"),
        (
            "file:///general.sql",
            "sql",
            "SELECT '-- string', E'\\'' AS s;",
        ),
        (
            "file:///general.lua",
            "lua",
            "local s = \"-- string\" .. [==[-- long]==]",
        ),
        ("file:///general.zig", "zig", "const s = \"// string\";"),
        (
            "file:///general.proto",
            "proto",
            "option s = \"// string\";",
        ),
        (
            "file:///general.graphql",
            "graphql",
            "type Q { s: String @d(a: \"# string\") }",
        ),
        ("file:///Makefile", "makefile", "s = $(info # not)"),
        ("file:///general.scss", "scss", "$s: \"// string\";"),
        ("file:///general.clj", "clojure", "(def s \"; string\")"),
        ("file:///general.hs", "haskell", "s = \"-- string\""),
        (
            "file:///general.scala",
            "scala",
            "val s = \"// string\" + s\"// ${\"/* string */\"}\"",
        ),
        (
            "file:///general.dart",
            "dart",
            "var s = r'// string' + '${\"/* string */\"}';",
        ),
        (
            "file:///general.ex",
            "elixir",
            "s = \"# string #{\"# string\"}\" <> ~S(# string) <> ?#",
        ),
        ("file:///general.tf", "terraform", "s = \"# string\""),
        (
            "file:///general.tfvars",
            "terraform-vars",
            "s = \"# string\"",
        ),
        ("file:///general.hcl", "hcl", "s = \"# string\""),
        ("file:///general.nix", "nix", "\"# string\""),
        ("file:///general.prisma", "prisma", "s = \"// string\""),
        ("file:///general.gleam", "gleam", "let s = \"// string\""),
        ("file:///general.erl", "erlang", "text() -> \"% string\"."),
        ("file:///general.cmake", "cmake", "set(s \"# string\")"),
        ("file:///general.frag", "glsl", "#define S \"// string\""),
        ("file:///general.fsx", "fsharp", "let s = \"// string\""),
        ("file:///general.lean", "lean4", "def s := \"-- string\""),
        ("file:///general.rb", "ruby", "s = \"# string\""),
        ("file:///general.php", "php", "<?php $s = \"// string\";"),
        ("file:///general.cs", "csharp", "var s = @\"// string\";"),
        (
            "untitled:general.tsx",
            "typescriptreact",
            "const view: Element = <div>// jsx text</div>;",
        ),
        ("file:///general.json", "json", "\"// string\""),
        ("file:///general.jsonc", "jsonc", "{\"s\": \"// string\"}"),
        ("file:///general.yaml", "yaml", "s: \"# string\""),
        ("file:///general.toml", "toml", "s = \"# string\""),
        ("file:///general.sh", "shellscript", "s=\"# string\""),
        ("file:///general.ps1", "powershell", "$s = \"# string\""),
        ("file:///Dockerfile", "dockerfile", "ENV s=\"# string\""),
        ("file:///compose.yaml", "dockercompose", "s: \"# string\""),
    ] {
        let marker = match language {
            "ruby" | "yaml" | "toml" | "shellscript" | "powershell" | "dockerfile"
            | "dockercompose" | "graphql" | "makefile" | "elixir" | "terraform"
            | "terraform-vars" | "hcl" | "nix" | "cmake" => "#",
            "sql" | "lua" | "haskell" | "lean4" => "--",
            "clojure" => ";",
            "erlang" => "%",
            _ => "//",
        };
        let comment = COMMENT.replace("//", marker);
        let source = format!("{lead}\n    {comment}\n");
        let range = range_for(&source, &comment);
        client.open(uri, language, &source, 1);
        for point in [
            json!({"line": 1, "character": 0}),
            json!({"line": 2, "character": 2}),
        ] {
            assert!(client.hover(uri, point).is_null());
        }
        assert_preview(
            &client.hover(uri, range["start"].clone()),
            &comment,
            COMMENT_JA,
            &range,
        );
        assert_preview(
            &client.hover(uri, range["end"].clone()),
            &comment,
            COMMENT_JA,
            &range,
        );
        let literal = match language {
            "rust" => format!("let t = r#\"{comment}\"#;"),
            "csharp" => format!("var t = @\"{comment}\";"),
            "go" => format!("var t = `{comment}`"),
            "java" => format!("String t = \"\"\"\n{comment}\"\"\";"),
            "kotlin" => format!("val t = \"\"\"{comment}\"\"\""),
            "swift" => format!("let t = \"\"\"\n{comment}\n\"\"\""),
            "sql" => format!("SELECT '{comment}';"),
            "lua" => format!("local t = [[{comment}]]"),
            // Each line of a multiline string starts with `\\`.
            "zig" => format!(
                "const t =\n{}\n;",
                comment
                    .lines()
                    .map(|line| format!("    \\\\{}", line.trim_start()))
                    .collect::<Vec<_>>()
                    .join("\n")
            ),
            // Protocol Buffers strings cannot span lines.
            "proto" => format!("option t =\n\"{}\";", comment.replace('\n', " ")),
            "graphql" => format!("\"\"\"\n{comment}\n\"\"\"\ntype T {{ a: Int }}"),
            // SCSS, Haskell, and Prisma strings cannot span lines.
            "scss" => format!("$t: \"{}\";", comment.replace('\n', " ")),
            "haskell" => format!("t = \"{}\"", comment.replace('\n', " ")),
            "prisma" => format!("s =\n\"{}\"", comment.replace('\n', " ")),
            "clojure" => format!("(def t \"{comment}\")"),
            "scala" => format!("val t = \"\"\"{comment}\"\"\""),
            "dart" => format!("var t = \"\"\"{comment}\"\"\";"),
            "elixir" => format!("t = \"{comment}\""),
            "erlang" => format!("text() -> \"{comment}\"."),
            "cmake" => format!("set(s [[{comment}]])"),
            "glsl" => format!("#define S \\\n\"{}\"", comment.replace('\n', " ")),
            "fsharp" => format!("let s = \"\"\"{comment}\"\"\""),
            "lean4" => format!("def s := \"{comment}\""),
            "terraform" | "terraform-vars" | "hcl" => format!("t = <<EOF\n{comment}\nEOF\n"),
            "nix" => format!("''\n{comment}\n''"),
            "gleam" => format!("let s = \"{comment}\""),
            // The body of `define` is a value.
            "makefile" => format!("define T\n{comment}\nendef"),
            "ruby" => format!("t = \"{comment}\""),
            "php" => format!("<?php $t = \"{comment}\";"),
            // JSON strings cannot span lines.
            "json" | "jsonc" => format!("[\n\"{}\"]", comment.replace('\n', " ")),
            "yaml" | "dockercompose" => format!("t: \"{comment}\""),
            "toml" => format!("t = \"\"\"{comment}\"\"\""),
            "shellscript" => format!("t=\"{comment}\""),
            "powershell" => format!("$t = \"{comment}\""),
            // The lines of a here-document belong to its instruction.
            "dockerfile" => format!("RUN <<EOF\n{comment}\nEOF"),
            _ => format!("const t = `{comment}`;"),
        };
        client.change(uri, 2, json!([{"text": literal}]));
        assert!(
            client
                .hover(uri, json!({"line": 1, "character": 8}))
                .is_null()
        );
        client.change(uri, 3, json!([{"text": source}]));
        assert_preview(
            &client.hover(uri, range["start"].clone()),
            &comment,
            COMMENT_JA,
            &range,
        );
        // The auxiliary selection path remains available in every registered language.
        let action = client.action(uri, range.clone());
        let execution = client.execute(action);
        client.receive(execution, TIMEOUT).unwrap();
        client.close(uri);
    }
    client.finish(true);
}

#[test]
fn adjacent_block_start_and_unclosed_blocks_do_not_reuse_previous_preview() {
    let mut client = Client::new(&[]);
    for (uri, language, opening, closing) in [
        ("file:///blocks.rs", "rust", "/*", "*/"),
        ("file:///blocks.js", "javascript", "/*", "*/"),
        ("file:///blocks.go", "go", "/*", "*/"),
        ("file:///blocks.java", "java", "/*", "*/"),
        ("file:///blocks.kt", "kotlin", "/*", "*/"),
        ("file:///blocks.swift", "swift", "/*", "*/"),
        ("file:///blocks.sql", "sql", "/*", "*/"),
        ("file:///blocks.proto", "proto", "/*", "*/"),
        ("file:///blocks.lua", "lua", "--[[", "]]"),
        ("file:///blocks.xml", "xml", "<!--", "-->"),
        ("file:///blocks.vue", "vue", "<!--", "-->"),
        ("file:///blocks.svelte", "svelte", "<!--", "-->"),
        ("file:///blocks.astro", "astro", "<!--", "-->"),
        ("file:///blocks.css", "css", "/*", "*/"),
        ("file:///blocks.html", "html", "<!--", "-->"),
        ("file:///blocks.scss", "scss", "/*", "*/"),
        ("file:///blocks.hs", "haskell", "{-", "-}"),
        ("file:///blocks.ml", "ocaml", "(*", "*)"),
        ("file:///blocks.mli", "ocaml.interface", "(*", "*)"),
        ("file:///blocks.scala", "scala", "/*", "*/"),
        ("file:///blocks.dart", "dart", "/*", "*/"),
    ] {
        let first = format!(
            "{opening} Retry only if the remote service\nreports a temporary failure. {closing}"
        );
        let first = first.as_str();
        let source = format!("{first}{opening} unknown {closing}");
        let range = range_for(&source, first);
        client.open(uri, language, &source, 1);
        assert_preview(
            &client.hover(uri, range["start"].clone()),
            first,
            COMMENT_JA,
            &range,
        );
        assert_error(
            client.call(
                "textDocument/hover",
                json!({"textDocument": {"uri": uri}, "position": range["end"]}),
            ),
            -32803,
        );
        client.change(
            uri,
            2,
            json!([{"text": format!("{opening} Retry only if the remote service\nreports a temporary failure.")}]),
        );
        assert!(
            client
                .hover(uri, json!({"line": 0, "character": 3}))
                .is_null()
        );
        client.change(uri, 3, json!([{"text": first}]));
        assert_preview(
            &client.hover(uri, range["start"].clone()),
            first,
            COMMENT_JA,
            &range,
        );
        // With no next token, the existing preview's keyboard end remains readable.
        assert_preview(
            &client.hover(uri, range["end"].clone()),
            first,
            COMMENT_JA,
            &range,
        );
        client.close(uri);
    }
    client.finish(true);
}

#[test]
fn cold_line_end_caret_translates_at_eof_and_original_line_endings() {
    let mut client = Client::new(&["--mock-delay-ms", "20"]);
    let range = json!({"start": {"line": 0, "character": 4}, "end": {"line": 1, "character": 35}});
    for (uri, language) in [
        ("file:///cold.rs", "rust"),
        ("file:///cold.js", "javascript"),
        ("file:///cold.ts", "typescript"),
    ] {
        for ending in ["\n", "\r\n", "\r"] {
            for suffix in ["", ending] {
                let source = format!("    {}{suffix}", COMMENT.replace('\n', ending));
                client.open(uri, language, &source, 1);
                let retained = client.request_hover(uri, range["end"].clone());
                assert!(
                    client
                        .hover(uri, json!({"line": 0, "character": 1}))
                        .is_null()
                );
                assert_preview(
                    &client.receive(retained, TIMEOUT).unwrap(),
                    COMMENT,
                    COMMENT_JA,
                    &range,
                );
                client.close(uri);
            }
        }
    }
    client.finish(true);
}

#[test]
fn cached_comment_end_does_not_cover_an_unclosed_block_and_raw_selection_end_is_kept() {
    let mut client = Client::new(&[]);
    let left = "/* Retry only if the remote service\nreports a temporary failure. */";
    for (uri, language) in [
        ("file:///boundary.rs", "rust"),
        ("file:///boundary.js", "javascript"),
    ] {
        for explicit in [false, true] {
            let source = format!("{left}/* unfinished");
            let range = range_for(&source, left);
            client.open(uri, language, &source, 1);
            assert!(client.hover(uri, range["end"].clone()).is_null());
            if explicit {
                let action = client.action(uri, range.clone());
                let execution = client.execute(action);
                client.receive(execution, TIMEOUT).unwrap();
            }
            assert_preview(
                &client.hover(uri, range["start"].clone()),
                left,
                COMMENT_JA,
                &range,
            );
            assert!(client.hover(uri, range["end"].clone()).is_null());
            assert_preview(
                &client.hover(uri, range["start"].clone()),
                left,
                COMMENT_JA,
                &range,
            );
            client.close(uri);
        }
        let literal = if language == "rust" {
            format!("let text = r#\"{COMMENT}/* unfinished\"#;")
        } else {
            format!("const text = `{COMMENT}/* unfinished`;")
        };
        let range = range_for(&literal, COMMENT);
        client.open(uri, language, &literal, 1);
        let action = client.action(uri, range.clone());
        let execution = client.execute(action);
        client.receive(execution, TIMEOUT).unwrap();
        assert_preview(
            &client.hover(uri, range["end"].clone()),
            COMMENT,
            COMMENT_JA,
            &range,
        );
        client.close(uri);
    }
    client.finish(true);
}

#[test]
fn oxc_fatal_tail_keeps_selection_preview_available() {
    let mut client = Client::new(&[]);
    let uri = "file:///unfinished.ts";
    let source = format!("const s = 'unclosed\n{COMMENT}");
    let range = range_for(&source, COMMENT);
    client.open(uri, "typescript", &source, 1);
    assert!(client.hover(uri, range["start"].clone()).is_null());
    let action = client.action(uri, range.clone());
    assert!(client.hover(uri, range["start"].clone()).is_null());
    let execution = client.execute(action);
    client.receive(execution, TIMEOUT).unwrap();
    assert_preview(
        &client.hover(uri, range["start"].clone()),
        COMMENT,
        COMMENT_JA,
        &range,
    );
    client.finish(true);
}

#[test]
fn coalesced_hovers_complete_once_and_one_cancellation_keeps_the_other_requests() {
    let mut client = Client::new(&["--mock-delay-ms", "1000"]);
    let uri = "file:///coalesced.rs";
    client.open(uri, "rust", COMMENT_DOCUMENT, 1);
    let range = range_for(COMMENT_DOCUMENT, COMMENT);
    let started = Instant::now();
    let canceled = client.request_hover(uri, range["start"].clone());
    let remaining = client.request_hover(uri, range["end"].clone());
    let action = client.action(uri, range.clone());
    let command = client.execute(action.clone());
    let second_command = client.execute(action);
    client.notify(
        "$/cancelRequest",
        json!({"id": serde_json::to_value(canceled.clone()).unwrap()}),
    );
    assert_error(client.receive(canceled, TIMEOUT), -32800);
    assert!(client.notifications.is_empty());
    assert!(!client.replies.contains_key(&remaining));
    assert_preview(
        &client.receive(remaining, TIMEOUT).unwrap(),
        COMMENT,
        COMMENT_JA,
        &range,
    );
    assert!(client.receive(command, TIMEOUT).unwrap().is_null());
    assert!(client.receive(second_command, TIMEOUT).unwrap().is_null());
    let notice = client.notice();
    assert_eq!(notice["type"], 3);
    assert!(notice["message"].as_str().unwrap().ends_with(READY));
    assert!(started.elapsed() >= Duration::from_millis(990));
    assert!(
        started.elapsed() < Duration::from_millis(1900),
        "Shared work ran multiple translations"
    );
    client.finish(true);
}

#[test]
fn coalesced_commands_acknowledge_once_and_report_one_failure_for_the_range() {
    for args in [
        vec!["--mock-delay-ms", "400", "--mock-fail"],
        vec!["--mock-delay-ms", "400", "--mock-timeout-ms", "100"],
    ] {
        let mut client = Client::new(&args);
        let uri = "file:///shared-failure.rs";
        client.open(uri, "rust", COMMENT_DOCUMENT, 1);
        let range = range_for(COMMENT_DOCUMENT, COMMENT);
        let action = client.action(uri, range.clone());
        let hover = client.request_hover(uri, range["start"].clone());
        let first = client.execute(action.clone());
        let second = client.execute(action);
        assert!(client.receive(first, TIMEOUT).unwrap().is_null());
        assert!(client.receive(second, TIMEOUT).unwrap().is_null());
        assert_error(client.receive(hover, TIMEOUT), -32803);
        // The Hover deadline counts from receipt and the translation's from
        // its start, so a Hover with the same limit can time out first.
        let notice = client.notice();
        assert_eq!(notice["type"], 1);
        assert!(!notice.to_string().contains(COMMENT));
        let failed = client.hover(uri, range["start"].clone());
        assert!(
            failed["contents"]["value"]
                .as_str()
                .unwrap()
                .contains("translation failed")
        );
        assert!(client.notifications.is_empty());
        client.change(uri, 2, json!([{"text":"fn main() {}"}]));
        assert!(client.hover(uri, range["start"].clone()).is_null());
        client.finish(true);
    }
}

#[test]
fn canceled_hover_id_can_be_reused_to_join_retained_work() {
    let mut client = Client::new(&["--mock-delay-ms", "500"]);
    let uri = "file:///reuse.rs";
    client.open(uri, "rust", COMMENT_DOCUMENT, 1);
    let range = range_for(COMMENT_DOCUMENT, COMMENT);
    let id = RequestId::from("hover-reuse".to_owned());
    let params = json!({"textDocument":{"uri":uri}, "position":range["start"]});
    client.request_with_id(id.clone(), "textDocument/hover", params.clone());
    assert!(client.hover(uri, json!({"line":0,"character":0})).is_null());
    client.notify("$/cancelRequest", json!({"id":"hover-reuse"}));
    assert_error(client.receive(id.clone(), TIMEOUT), -32800);
    client.request_with_id(id.clone(), "textDocument/hover", params);
    assert_preview(
        &client.receive(id, TIMEOUT).unwrap(),
        COMMENT,
        COMMENT_JA,
        &range,
    );
    client.finish(true);
}

#[test]
fn pending_hovers_are_invalidated_by_edit_close_reopen_and_broken_sync() {
    for operation in ["edit", "reopen", "broken-sync"] {
        let mut client = Client::new(&["--mock-delay-ms", "500"]);
        let uri = "file:///invalidate.rs";
        client.open(uri, "rust", COMMENT_DOCUMENT, 1);
        let range = range_for(COMMENT_DOCUMENT, COMMENT);
        let first = client.request_hover(uri, range["start"].clone());
        let second = client.request_hover(uri, range["end"].clone());
        assert!(client.hover(uri, json!({"line":0,"character":0})).is_null());
        match operation {
            "edit" => client.change(uri, 2, json!([{"text": "// changed"}])),
            "reopen" => {
                client.close(uri);
                client.open(uri, "rust", COMMENT_DOCUMENT, 1);
            }
            _ => client.change(
                uri,
                2,
                json!([{
                    "range":{"start":{"line":99,"character":0},"end":{"line":99,"character":1}},
                    "text":"bad"
                }]),
            ),
        }
        assert_error(client.receive(first, TIMEOUT), -32801);
        assert_error(client.receive(second, TIMEOUT), -32801);
        if operation != "reopen" {
            assert!(client.hover(uri, range["start"].clone()).is_null());
            client.change(uri, 3, json!([{"text":COMMENT_DOCUMENT}]));
        }
        let restarted = Instant::now();
        assert_preview(
            &client.hover(uri, range["start"].clone()),
            COMMENT,
            COMMENT_JA,
            &range,
        );
        assert!(
            restarted.elapsed() >= Duration::from_millis(490),
            "Old work populated the reopened/edited cache"
        );
        client.finish(operation != "broken-sync");
    }
}

#[test]
fn automatic_hover_failure_and_deadline_preserve_failure_without_blocking_other_requests() {
    for args in [
        vec!["--mock-fail", "--mock-delay-ms", "100"],
        vec!["--mock-delay-ms", "5000", "--mock-timeout-ms", "100"],
    ] {
        let mut client = Client::new(&args);
        let uri = "file:///failure.rs";
        client.open(uri, "rust", COMMENT_DOCUMENT, 1);
        let range = range_for(COMMENT_DOCUMENT, COMMENT);
        let first = client.request_hover(uri, range["start"].clone());
        let second = client.request_hover(uri, range["end"].clone());
        let outside = Instant::now();
        assert!(client.hover(uri, json!({"line":0,"character":0})).is_null());
        assert!(outside.elapsed() < Duration::from_millis(500));
        for id in [first, second] {
            let error = client.receive(id, Duration::from_secs(1)).unwrap_err();
            assert_eq!(error.code, -32803);
            assert!(error.message.contains(if args.contains(&"--mock-fail") {
                "failure"
            } else {
                "timed out"
            }));
        }
        let cached = client.hover(uri, range["start"].clone());
        assert!(
            cached["contents"]["value"]
                .as_str()
                .unwrap()
                .contains("translation failed")
        );
        assert!(
            client.notifications.is_empty(),
            "Automatic Hover failures should be silent"
        );
        client.finish(true);
    }
}

#[test]
fn queued_hover_deadline_includes_time_waiting_for_the_worker() {
    let mut client = Client::new(&["--mock-delay-ms", "1000", "--mock-timeout-ms", "1500"]);
    let first_uri = "file:///deadline-first.rs";
    let second_uri = "file:///deadline-second.rs";
    let queued_uri = "file:///deadline-queued.rs";
    let range = range_for(COMMENT_DOCUMENT, COMMENT);
    // A comment of another text, whose translation the first two do not
    // keep for it.
    let comment = COMMENT.replace("failure.", "failure again.");
    let queued_document = COMMENT_DOCUMENT.replace(COMMENT, &comment);
    client.open(first_uri, "rust", COMMENT_DOCUMENT, 1);
    client.open(second_uri, "rust", COMMENT_DOCUMENT, 1);
    client.open(queued_uri, "rust", &queued_document, 1);
    let started = Instant::now();
    let first = client.request_hover(first_uri, range["start"].clone());
    let second = client.request_hover(second_uri, range["start"].clone());
    let queued = client.request_hover(
        queued_uri,
        range_for(&queued_document, &comment)["end"].clone(),
    );
    assert_preview(
        &client.receive(first, TIMEOUT).unwrap(),
        COMMENT,
        COMMENT_JA,
        &range,
    );
    assert_preview(
        &client.receive(second, TIMEOUT).unwrap(),
        COMMENT,
        COMMENT_JA,
        &range,
    );
    let error = client.receive(queued, TIMEOUT).unwrap_err();
    assert_eq!(error.code, -32803);
    assert!(error.message.contains("timed out"));
    assert!(started.elapsed() < Duration::from_secs(3));
    client.finish(true);
}

#[test]
fn coalesced_hover_waiters_are_bounded_and_shutdown_cancels_them() {
    let mut client = Client::new(&["--mock-delay-ms", "5000"]);
    let uri = "file:///bounded.rs";
    client.open(uri, "rust", COMMENT_DOCUMENT, 1);
    let range = range_for(COMMENT_DOCUMENT, COMMENT);
    let mut pending = Vec::new();
    for _ in 0..16 {
        pending.push(client.request_hover(uri, range["start"].clone()));
    }
    let rejected = client.request_hover(uri, range["end"].clone());
    assert_error(client.receive(rejected, TIMEOUT), -32803);
    let shutdown = client.request("shutdown", Value::Null);
    assert!(client.receive(shutdown, TIMEOUT).unwrap().is_null());
    for id in pending {
        assert_error(client.receive(id, TIMEOUT), -32800);
    }
    client.notify("exit", Value::Null);
    let started = Instant::now();
    while client.child.try_wait().unwrap().is_none() {
        assert!(started.elapsed() < Duration::from_secs(2));
        thread::sleep(Duration::from_millis(5));
    }
    client.reader.take().unwrap().join().unwrap();
    assert!(client.messages.try_iter().next().is_none());
    assert!(client.replies.is_empty());
    assert!(client.stderr.take().unwrap().join().unwrap().is_empty());
}

#[test]
fn duplicate_live_hover_id_is_retired_once_and_can_later_be_reused() {
    let mut client = Client::new(&["--mock-delay-ms", "500"]);
    let uri = "file:///duplicate-id.rs";
    client.open(uri, "rust", COMMENT_DOCUMENT, 1);
    let range = range_for(COMMENT_DOCUMENT, COMMENT);
    let id = RequestId::from("duplicate-live".to_owned());
    let params = json!({"textDocument":{"uri":uri},"position":range["start"]});
    client.request_with_id(id.clone(), "textDocument/hover", params.clone());
    client.request_with_id(id.clone(), "textDocument/hover", params.clone());
    assert_error(client.receive(id.clone(), TIMEOUT), -32600);
    client.request_with_id(id.clone(), "textDocument/hover", params);
    assert_preview(
        &client.receive(id, TIMEOUT).unwrap(),
        COMMENT,
        COMMENT_JA,
        &range,
    );
    client.finish(true);
}

fn document_action(client: &mut Client, uri: &str, range: Value) -> Value {
    client
        .actions(uri, range)
        .as_array()
        .unwrap()
        .iter()
        .find(|action| action["command"]["command"] == "translation-lsp.open-translation")
        .unwrap()["command"]
        .clone()
}

#[test]
fn document_translation_acknowledges_admission_before_slow_work_finishes() {
    let mut client = Client::configured_documents(
        &["--mock-delay-ms", "1200"],
        false,
        false,
        Value::Null,
        true,
    );
    let uri = "file:///slow.md";
    client.open(uri, "markdown", PARAGRAPH, 1);
    let action = document_action(
        &mut client,
        uri,
        json!({"start":{"line":0,"character":0},"end":{"line":0,"character":0}}),
    );
    let id = client.execute(action);
    assert!(
        client
            .receive(id, Duration::from_millis(500))
            .unwrap()
            .is_null()
    );
    assert!(client.documents.is_empty());
    assert!(client.notifications.is_empty());
    while client.documents.is_empty() {
        client.pump();
    }
    let open = client.documents.remove(0);
    client.send(Response::new_ok(open.id, json!({"success": true})).into());
    client.finish(true);
}

#[test]
fn document_preview_opens_complete_translation_and_keeps_saved_copy() {
    for (language, extension) in [("markdown", "md"), ("plaintext", "txt")] {
        let mut client = Client::configured_documents(&[], false, false, Value::Null, true);
        let uri = format!("file:///source.{extension}");
        client.open(&uri, language, PARAGRAPH, 1);
        let action = document_action(
            &mut client,
            &uri,
            json!({"start":{"line":0,"character":0},"end":{"line":0,"character":0}}),
        );
        assert_eq!(
            action["title"],
            "Translate document to Japanese (ja) and open in tab"
        );
        let request = client.execute(action.clone());
        while client.documents.is_empty() {
            client.pump();
        }
        let open = client.documents.remove(0);
        assert_eq!(open.params["external"], false);
        assert_eq!(open.params["takeFocus"], true);
        let path = Url::parse(open.params["uri"].as_str().unwrap())
            .unwrap()
            .to_file_path()
            .unwrap();
        assert_eq!(path.extension().unwrap(), extension);
        assert_eq!(path.file_stem().unwrap(), "Translation");
        assert_eq!(fs::read_to_string(&path).unwrap(), PARAGRAPH_JA);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        client.send(Response::new_ok(open.id, json!({"success":true})).into());
        assert!(client.receive(request, TIMEOUT).unwrap().is_null());
        assert!(client.notifications.is_empty());
        let saved = path.with_extension("saved");
        fs::copy(&path, &saved).unwrap();
        let cached = client.execute(action);
        while client.documents.is_empty() {
            client.pump();
        }
        let open = client.documents.remove(0);
        let cached_path = Url::parse(open.params["uri"].as_str().unwrap())
            .unwrap()
            .to_file_path()
            .unwrap();
        assert_eq!(
            cached_path, path,
            "Cached tab must reuse the same preview file"
        );
        assert_eq!(fs::read_to_string(&cached_path).unwrap(), PARAGRAPH_JA);
        client.send(Response::new_ok(open.id, json!({"success":true})).into());
        assert!(client.receive(cached, TIMEOUT).unwrap().is_null());
        assert!(client.call("shutdown", Value::Null).unwrap().is_null());
        assert!(!path.exists());
        assert!(!cached_path.exists());
        assert_eq!(fs::read_to_string(&saved).unwrap(), PARAGRAPH_JA);
        client.finish_exit(true);
        fs::remove_file(saved).unwrap();
    }
}

#[test]
fn document_preview_reports_editor_refusal_and_does_not_claim_hover_success() {
    let mut client = Client::configured_documents(&[], false, false, Value::Null, true);
    client.open("file:///source.md", "markdown", PARAGRAPH, 1);
    let action = document_action(
        &mut client,
        "file:///source.md",
        json!({"start":{"line":0,"character":0},"end":{"line":1,"character":40}}),
    );
    let request = client.execute(action);
    while client.documents.is_empty() {
        client.pump();
    }
    let open = client.documents.remove(0);
    client.send(Response::new_ok(open.id, json!({"success":false})).into());
    assert!(client.receive(request, TIMEOUT).unwrap().is_null());
    // A following request is a barrier after the editor's refusal.
    client.hover("file:///source.md", json!({"line":0,"character":4}));
    assert_eq!(client.notifications.len(), 1);
    assert_eq!(client.notifications[0]["type"], 1);
    client.finish(true);
}

#[test]
fn document_preview_never_opens_canceled_stale_expired_or_failed_translation() {
    for mode in ["cancel", "change", "close", "timeout", "fail", "shutdown"] {
        let args: &[&str] = match mode {
            "timeout" => &["--mock-delay-ms", "500", "--mock-timeout-ms", "25"],
            "fail" => &["--mock-fail"],
            _ => &["--mock-delay-ms", "500"],
        };
        let mut client =
            Client::configured_documents(args, mode == "cancel", false, Value::Null, true);
        let uri = "file:///source.md";
        client.open(uri, "markdown", PARAGRAPH, 1);
        let action = document_action(
            &mut client,
            uri,
            json!({"start":{"line":0,"character":0},"end":{"line":0,"character":0}}),
        );
        let id = client.execute(action);
        assert!(client.receive(id, TIMEOUT).unwrap().is_null());
        match mode {
            "cancel" => {
                let create = client.create_progress();
                client.send(Response::new_ok(create.id, Value::Null).into());
                let begin = client.progress_kind("begin");
                client.notify(
                    "window/workDoneProgress/cancel",
                    json!({"token":begin["token"]}),
                );
            }
            "change" => client.change(uri, 2, json!([{"text": "Changed text"}])),
            "close" => client.close(uri),
            "shutdown" => {
                client.finish(true);
                continue;
            }
            _ => (),
        }
        thread::sleep(Duration::from_millis(530));
        assert!(client.hover(uri, json!({"line":0,"character":4})).is_null());
        assert!(client.documents.is_empty(), "{mode}");
        assert_eq!(
            client.notifications.len(),
            usize::from(matches!(mode, "timeout" | "fail"))
        );
        client.finish(true);
    }
}

#[test]
fn a_document_split_into_parts_opens_the_translations_joined_in_order() {
    // The mock provider translates `long-document.md` only in parts, and
    // with `chunk_kib` set to 1 it is divided into several.
    for (args, split) in [
        (&[][..], true),
        (&[][..], false),
        (&["--mock-fail"][..], true),
    ] {
        let options = if split {
            json!({"document_split": {"enabled": true, "chunk_kib": 1, "parallel": 2}})
        } else {
            Value::Null
        };
        let mut client = Client::configured_documents(args, false, false, options, true);
        let uri = "file:///long-document.md";
        client.open(uri, "markdown", LONG_DOCUMENT, 1);
        let action = document_action(
            &mut client,
            uri,
            json!({"start":{"line":0,"character":0},"end":{"line":0,"character":0}}),
        );
        let request = client.execute(action);
        assert!(client.receive(request, TIMEOUT).unwrap().is_null());
        if split && args.is_empty() {
            let open = client.document();
            let path = Url::parse(open.params["uri"].as_str().unwrap())
                .unwrap()
                .to_file_path()
                .unwrap();
            assert_eq!(path.extension().unwrap(), "md");
            assert_eq!(fs::read_to_string(&path).unwrap(), LONG_DOCUMENT_JA);
            client.send(Response::new_ok(open.id, json!({"success": true})).into());
            assert!(client.notifications.is_empty());
        } else {
            let failed = client.notice();
            assert_eq!(failed["type"], 1);
            let expected = if split {
                "Simulated mock translation failure"
            } else {
                "Mock translation only supports the bundled sample text"
            };
            assert!(
                failed["message"].as_str().unwrap().ends_with(expected),
                "{failed}"
            );
            assert!(client.documents.is_empty());
        }
        client.finish(true);
    }
}

#[test]
fn document_preview_preserves_selection_scope_and_rejects_oversized_input() {
    let mut client = Client::configured_documents(&[], false, false, Value::Null, true);
    let uri = "file:///selected.md";
    client.open(
        uri,
        "markdown",
        &format!("Not selected\n{PARAGRAPH}\nAlso not selected"),
        1,
    );
    let range = json!({"start":{"line":1,"character":0},"end":{"line":2,"character":40}});
    let action = document_action(&mut client, uri, range);
    assert_eq!(
        action["title"],
        "Translate selection to Japanese (ja) and open in tab"
    );
    let id = client.execute(action);
    while client.documents.is_empty() {
        client.pump();
    }
    let open = client.documents.remove(0);
    let path = Url::parse(open.params["uri"].as_str().unwrap())
        .unwrap()
        .to_file_path()
        .unwrap();
    assert_eq!(fs::read_to_string(path).unwrap(), PARAGRAPH_JA);
    client.send(Response::new_ok(open.id, json!({"success":true})).into());
    client.receive(id, TIMEOUT).unwrap();
    client.change(uri, 2, json!([{"text": "a".repeat(1024 * 1024 + 1)}]));
    let action = document_action(
        &mut client,
        uri,
        json!({"start":{"line":0,"character":0},"end":{"line":0,"character":0}}),
    );
    let id = client.execute(action);
    assert_eq!(
        client.receive(id, TIMEOUT).unwrap_err().message,
        "Translation size 1048577 bytes exceeds 1024 KiB; adjust translation_limits.input_kib.document"
    );
    assert!(client.documents.is_empty());
    client.finish(true);
}

#[test]
fn document_limits_accept_large_input_and_partial_settings_override_the_default() {
    for (options, size) in [
        (Value::Null, 1024 * 1024),
        (
            json!({"translation_limits":{"input_kib":{"document":2}}}),
            2 * 1024,
        ),
        (
            json!({"translation_limits":{"input_kib":{"document":2048}}}),
            2 * 1024 * 1024,
        ),
    ] {
        let mut client = Client::configured_documents(&[], false, false, options, true);
        let uri = "file:///large.txt";
        let source = format!("{}{}", " ".repeat(size - PARAGRAPH.len()), PARAGRAPH);
        client.open(uri, "plaintext", &source, 1);
        let range = json!({"start":{"line":0,"character":0},"end":{"line":0,"character":0}});
        let action = document_action(&mut client, uri, range.clone());
        let id = client.execute(action);
        client.receive(id, TIMEOUT).unwrap();
        while client.documents.is_empty() {
            client.pump();
        }
        let open = client.documents.remove(0);
        let path = Url::parse(open.params["uri"].as_str().unwrap())
            .unwrap()
            .to_file_path()
            .unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), PARAGRAPH_JA);
        client.send(Response::new_ok(open.id, json!({"success":true})).into());
        client.change(uri, 2, json!([{"text":format!(" {source}")}]));
        let action = document_action(&mut client, uri, range);
        let id = client.execute(action);
        let message = client.receive(id, TIMEOUT).unwrap_err().message;
        assert!(message.contains("translation_limits.input_kib.document"));
        assert!(message.contains(&(size + 1).to_string()));
        assert!(client.documents.is_empty());
        client.finish(true);
        assert!(!path.exists());
    }
}

#[test]
fn document_execution_deadline_starts_after_queue_waiting() {
    let mut client = Client::configured_documents(
        &["--mock-delay-ms", "1500"],
        false,
        false,
        json!({"selection_timeout_ms":3000,"document_timeout_ms":1000,"features":{"automatic_selection":false}}),
        true,
    );
    let mut blockers = Vec::new();
    for uri in ["file:///first.md", "file:///second.md"] {
        client.open(uri, "markdown", PARAGRAPH, 1);
        let actions = client.actions(
            uri,
            json!({"start":{"line":0,"character":0},"end":{"line":1,"character":40}}),
        );
        let command = actions
            .as_array()
            .unwrap()
            .iter()
            .find(|action| action["command"]["command"] == "translation-lsp.translate-selection")
            .unwrap()["command"]
            .clone();
        blockers.push(client.execute(command));
    }
    let uri = "file:///queued.md";
    // A text of its own, whose translation the blockers do not keep for it.
    client.open(uri, "markdown", "Another paragraph.", 1);
    let action = document_action(
        &mut client,
        uri,
        json!({"start":{"line":0,"character":0},"end":{"line":0,"character":0}}),
    );
    let admitted = Instant::now();
    let request = client.execute(action);
    assert!(client.receive(request, TIMEOUT).unwrap().is_null());
    for id in blockers {
        assert!(client.receive(id, TIMEOUT).unwrap().is_null());
    }
    let failure = loop {
        let notice = client.notice();
        if notice["type"] == 1 {
            break notice;
        }
    };
    assert!(
        failure["message"]
            .as_str()
            .unwrap()
            .contains("Translation timed out")
    );
    assert!(
        admitted.elapsed() >= Duration::from_millis(2300),
        "Queue time must not consume the execution budget"
    );
    assert!(client.hover(uri, json!({"line":0,"character":4})).is_null());
    assert!(client.documents.is_empty());
    client.finish(true);
}

#[test]
fn csharp_xml_hover_preserves_tags_utf16_ranges_and_manual_selection() {
    let mut client = Client::new(&[]);
    let xml = "/// <summary>\n    /// Retry only if the remote service\n    /// reports a temporary failure.\n    /// </summary>";
    let translated = format!("<summary>\n{COMMENT_JA}\n</summary>");
    for ending in ["\n", "\r\n"] {
        let source = sample!("comment.cs").replace('\n', ending);
        let original = xml.replace('\n', ending);
        let range = range_for(&source, &original);
        let uri = "file:///Example.cs";
        client.open(uri, "csharp", &source, 1);
        assert_preview(
            &client.hover(uri, range["start"].clone()),
            &original,
            &translated,
            &range,
        );
        let action = client.action(uri, range.clone());
        let id = client.execute(action);
        assert!(client.receive(id, TIMEOUT).unwrap().is_null());
        assert_preview(
            &client.hover(uri, range["end"].clone()),
            &original,
            &translated,
            &range,
        );
        client.close(uri);
    }
    let source = format!("var emoji = \"🚀\"; /* {PARAGRAPH} */");
    let selected = format!("/* {PARAGRAPH} */");
    let range = range_for(&source, &selected);
    client.open("untitled:Example", "csharp", &source, 1);
    assert_preview(
        &client.hover("untitled:Example", range["start"].clone()),
        &selected,
        PARAGRAPH_JA,
        &range,
    );
    client.finish(true);
}

#[test]
fn csharp_pending_hover_obeys_cancel_edit_and_close() {
    for mode in ["cancel", "edit", "close"] {
        let mut client = Client::new(&["--mock-delay-ms", "150"]);
        let uri = "file:///Pending.cs";
        let source = format!("class A {{\n    {COMMENT}\n}}");
        let range = range_for(&source, COMMENT);
        client.open(uri, "csharp", &source, 1);
        let id = client.request_hover(uri, range["start"].clone());
        match mode {
            "cancel" => client.notify("$/cancelRequest", json!({"id":id})),
            "edit" => client.change(uri, 2, json!([{"text":"class A {}"}])),
            "close" => client.close(uri),
            _ => unreachable!(),
        }
        assert_error(
            client.receive(id, TIMEOUT),
            if mode == "cancel" { -32800 } else { -32801 },
        );
        client.close(uri);
        client.open(uri, "csharp", "var s = @\"// Not a comment.\";", 1);
        thread::sleep(Duration::from_millis(180));
        assert!(
            client
                .hover(uri, json!({"line":0,"character":12}))
                .is_null()
        );
        assert!(client.notifications.is_empty());
        client.finish(true);
    }
}

#[test]
fn c_family_doxygen_hover_and_selection_share_the_comment_body() {
    let mut client = Client::new(&[]);
    for (language, extension) in [("c", "c"), ("cpp", "cpp")] {
        let uri = format!("file:///retry.{extension}");
        for ending in ["\n", "\r\n", "\r"] {
            let source = sample!("comment.c").replace('\n', ending);
            let original =
                "/// @brief Retry only if the remote service\n/// reports a temporary failure."
                    .replace('\n', ending);
            let range = json!({"start":{"line":0,"character":0},"end":{"line":1,"character":32}});
            client.open(&uri, language, &source, 1);
            assert_preview(
                &client.hover(&uri, range["start"].clone()),
                &original,
                &format!("@brief {COMMENT_JA}"),
                &range,
            );
            let action = client.action(&uri, range.clone());
            let id = client.execute(action);
            assert!(client.receive(id, TIMEOUT).unwrap().is_null());
            client.change(
                &uri,
                2,
                json!([{"text":"const char *s = \"// Not a comment\";"}]),
            );
            assert!(
                client
                    .hover(&uri, json!({"line":0,"character":20}))
                    .is_null()
            );
            client.close(&uri);
        }
    }
    client.finish(true);
}

#[test]
fn hover_settings_choose_the_header_and_the_format() {
    let uri = "file:///retry.c";
    let source = sample!("comment.c");
    let range = json!({"start":{"line":0,"character":0},"end":{"line":1,"character":32}});
    let translation = format!("@brief {COMMENT_JA}");
    for (hover, body) in [
        (json!({}), format!("\\@brief {COMMENT_JA}")),
        (
            json!({"header": true, "format": "markdown"}),
            format!("{MOCK_HEADER}\\@brief {COMMENT_JA}"),
        ),
        (
            json!({"header": true, "format": "text"}),
            format!("{MOCK_HEADER}```text\n{translation}\n```"),
        ),
        (
            json!({"header": false, "format": "text"}),
            format!("```text\n{translation}\n```"),
        ),
    ] {
        let mut client = Client::configured(&[], false, false, json!({"hover": hover}));
        client.open(uri, "c", source, 1);
        let shown = client.hover(uri, range["start"].clone());
        assert_eq!(shown["range"], range);
        assert_eq!(shown["contents"]["kind"], "markdown");
        assert_eq!(shown["contents"]["value"], body, "{hover}");
        client.finish(true);
    }
}

#[test]
fn python_docstring_and_comment_hover_use_canonical_bodies() {
    let mut client = Client::new(&[]);
    let uri = "file:///retry.py";
    for ending in ["\n", "\r\n", "\r"] {
        let source = sample!("comment.py").replace('\n', ending);
        let original =
            "\"\"\"Retry only if the remote service\n    reports a temporary failure.\n    \"\"\""
                .replace('\n', ending);
        let range = json!({"start":{"line":1,"character":4},"end":{"line":3,"character":7}});
        client.open(uri, "python", &source, 1);
        assert_preview(
            &client.hover(uri, range["start"].clone()),
            &original,
            COMMENT_JA,
            &range,
        );
        let action = client.action(uri, range.clone());
        let id = client.execute(action);
        assert!(client.receive(id, TIMEOUT).unwrap().is_null());
        assert_preview(
            &client.hover(uri, range["end"].clone()),
            &original,
            COMMENT_JA,
            &range,
        );
        let original = "# Retry only if the remote service\n    # reports a temporary failure."
            .replace('\n', ending);
        let range = json!({"start":{"line":4,"character":4},"end":{"line":5,"character":34}});
        assert_preview(
            &client.hover(uri, range["start"].clone()),
            &original,
            COMMENT_JA,
            &range,
        );
        client.close(uri);
    }
    client.finish(true);
}

#[test]
fn language_samples_expose_their_comment_groups() {
    let mut client = Client::configured(
        &[],
        false,
        false,
        json!({"features": {"inline_comment_lens": true}}),
    );
    for (uri, language, source) in [
        ("file:///comment.js", "javascript", sample!("comment.js")),
        ("file:///comment.jsx", "javascript", sample!("comment.jsx")),
        ("file:///comment.ts", "typescript", sample!("comment.ts")),
        (
            "file:///comment.tsx",
            "typescriptreact",
            sample!("comment.tsx"),
        ),
        ("file:///comment.json", "json", sample!("comment.json")),
        ("file:///comment.jsonc", "jsonc", sample!("comment.jsonc")),
        ("file:///comment.yaml", "yaml", sample!("comment.yaml")),
        ("file:///comment.toml", "toml", sample!("comment.toml")),
        ("file:///comment.go", "go", sample!("comment.go")),
        ("file:///comment.java", "java", sample!("comment.java")),
        ("file:///comment.kt", "kotlin", sample!("comment.kt")),
        ("file:///comment.swift", "swift", sample!("comment.swift")),
        ("file:///comment.sql", "sql", sample!("comment.sql")),
        ("file:///comment.lua", "lua", sample!("comment.lua")),
        ("file:///comment.zig", "zig", sample!("comment.zig")),
        ("file:///comment.proto", "proto", sample!("comment.proto")),
        (
            "file:///comment.graphql",
            "graphql",
            sample!("comment.graphql"),
        ),
        ("file:///Makefile", "makefile", sample!("Makefile")),
        ("file:///comment.rb", "ruby", sample!("comment.rb")),
        ("file:///comment.php", "php", sample!("comment.php")),
        ("file:///comment.sh", "shellscript", sample!("comment.sh")),
        ("file:///comment.ps1", "powershell", sample!("comment.ps1")),
        ("file:///Dockerfile", "dockerfile", sample!("Dockerfile")),
        (
            "file:///compose.yaml",
            "dockercompose",
            sample!("compose.yaml"),
        ),
        ("file:///comment.scss", "scss", sample!("comment.scss")),
        ("file:///comment.clj", "clojure", sample!("comment.clj")),
        ("file:///comment.hs", "haskell", sample!("comment.hs")),
        ("file:///comment.ml", "ocaml", sample!("comment.ml")),
        (
            "file:///comment.mli",
            "ocaml.interface",
            sample!("comment.mli"),
        ),
        ("file:///comment.scala", "scala", sample!("comment.scala")),
        ("file:///comment.dart", "dart", sample!("comment.dart")),
        ("file:///comment.ex", "elixir", sample!("comment.ex")),
        ("file:///comment.tf", "terraform", sample!("comment.tf")),
        (
            "file:///comment.tfvars",
            "terraform-vars",
            sample!("comment.tfvars"),
        ),
        ("file:///comment.hcl", "hcl", sample!("comment.hcl")),
        ("file:///comment.nix", "nix", sample!("comment.nix")),
        (
            "file:///comment.prisma",
            "prisma",
            sample!("comment.prisma"),
        ),
        ("file:///comment.gleam", "gleam", sample!("comment.gleam")),
        ("file:///comment.erl", "erlang", sample!("comment.erl")),
        ("file:///comment.cmake", "cmake", sample!("comment.cmake")),
        ("file:///comment.frag", "glsl", sample!("comment.frag")),
        ("file:///comment.fsx", "fsharp", sample!("comment.fsx")),
        ("file:///comment.lean", "lean4", sample!("comment.lean")),
    ] {
        // Zig, Make, Haskell, HCL, Erlang, CMake, and Lean need LF in line endings.
        // Elixir heredocs do too.
        let endings: &[&str] = if matches!(
            language,
            "zig"
                | "makefile"
                | "haskell"
                | "elixir"
                | "terraform"
                | "terraform-vars"
                | "hcl"
                | "erlang"
                | "cmake"
                | "lean4"
        ) {
            &["\n", "\r\n"]
        } else {
            &["\n", "\r\n", "\r"]
        };
        let comment_starts: &[&str] = match language {
            "yaml" | "toml" | "graphql" | "makefile" | "shellscript" | "dockerfile" => {
                &["# Retry", "# Wait this long"]
            }
            "powershell" => &["# Retry", "<#"],
            "lua" => &["-- Retry", "--[[", "--- Returns"],
            "zig" => &["// Retry", "/// Returns"],
            "terraform" => &[
                "# Retry",
                "// Keep",
                "/*\n   * Show",
                "# The shell script ends",
            ],
            "terraform-vars" => &["# Retry"],
            "cmake" => &["# Retry", "# Use", "#[[", "#[==["],
            "glsl" => &["// Retry", "// Use", "/*", "// Keep", "// Include"],
            "fsharp" => &[
                "// Retry",
                "// Use",
                "/// Compute",
                "(*\n  Keep",
                "(* Format",
            ],
            "lean4" => &[
                "-- Retry",
                "-- Use",
                "/--",
                "/-! The manual",
                "/-\n  Keep",
                "/- Format",
            ],
            "hcl" => &["# Retry", "/* Keep"],
            "nix" => &["# Retry", "/*\n   * Keep", "/** The shell script"],
            "prisma" => &[
                "// Retry",
                "/// A job",
                "/// The number",
                "// Use a stable",
                "// Send updates here.",
                "/*\n * The status",
            ],
            "gleam" => &[
                "//// Retry",
                "/// Builds",
                "// Keep",
                "// Use the default",
                "// Include",
            ],
            _ => &[],
        };
        for ending in endings {
            let source = source.replace('\n', ending);
            // The Erlang sample has module comments and a doc before the retry comments.
            let (start, closing) = match language {
                "clojure" => (source.find(';'), "failure."),
                "ocaml" | "ocaml.interface" => (source.find('('), "failure. *)"),
                "erlang" => (source.find("%% Retry"), "failure."),
                "glsl" => (source.find("// Retry"), "failure."),
                _ => (source.find(['/', '#', '-']), "failure."),
            };
            let start = start.unwrap();
            let end = start + source[start..].find(closing).unwrap() + closing.len();
            let original = &source[start..end];
            let range = range_for(
                &source.replace(ending, "\n"),
                &original.replace(ending, "\n"),
            );
            client.open(uri, language, &source, 1);
            if !comment_starts.is_empty() {
                let expected: Vec<_> = comment_starts
                    .iter()
                    .map(|marker| {
                        let marker = marker.replace('\n', ending);
                        let start = source.find(&marker).unwrap();
                        position(&source[..start].replace(ending, "\n"))
                    })
                    .collect();
                let found: Vec<_> = lenses(&mut client, uri)
                    .into_iter()
                    .filter(|lens| lens["command"]["command"] == "translation-lsp.translate-lens")
                    .map(|lens| lens["range"]["start"].clone())
                    .collect();
                assert_eq!(found, expected, "{language} with {ending:?}");
            }
            for point in ["start", "end"] {
                assert_preview(
                    &client.hover(uri, range[point].clone()),
                    original,
                    COMMENT_JA,
                    &range,
                );
            }
            let key = source.find("retry_count").unwrap();
            assert!(
                client
                    .hover(uri, position(&source[..key].replace(ending, "\n")))
                    .is_null()
            );
            for marker in match language {
                "terraform" => &["# and //", "# This line is part"][..],
                "terraform-vars" => &["# sign"],
                "hcl" => &["// sign"],
                "nix" => &["# status", "# This line is part", "#retry"],
                "prisma" => &["// queued", "//example.com"],
                "gleam" => &["//example.com", "//retry"],
                "cmake" => &["# literal", "# bracket text", "#escaped"],
                "fsharp" => &[
                    "// literal",
                    "(* verbatim *)",
                    "// in string",
                    "// name",
                    "(*)",
                ],
                "lean4" => &[
                    "-- literal",
                    "/- raw -/",
                    "'\"'",
                    "-- count",
                    "-- in string",
                ],
                _ => &[],
            } {
                let start = source.find(marker).unwrap();
                let at = position(&source[..start].replace(ending, "\n"));
                assert!(client.hover(uri, at).is_null(), "{marker}");
            }
            client.close(uri);
        }
    }
    client.finish(true);
}

#[test]
fn html_and_css_samples_translate_their_comments_and_those_of_scripts_and_styles() {
    let mut client = Client::new(&[]);
    let html = sample!("comment.html");
    let css = sample!("comment.css");
    let xml = sample!("comment.xml");
    let block = "/*\nRetry only if the remote service\nreports a temporary failure.\n*/";
    for (uri, language, source, comments) in [
        (
            "file:///comment.html",
            "html",
            html,
            &[
                "<!--\nRetry only if the remote service\nreports a temporary failure.\n-->",
                "// Retry only if the remote service\n  // reports a temporary failure.",
                block,
            ][..],
        ),
        ("file:///comment.css", "css", css, &[block]),
        (
            "file:///comment.xml",
            "xml",
            xml,
            &["<!--\nRetry only if the remote service\nreports a temporary failure.\n-->"],
        ),
        (
            "file:///comment.vue",
            "vue",
            sample!("comment.vue"),
            &[
                "<!--\nRetry only if the remote service\nreports a temporary failure.\n-->",
                "// Retry only if the remote service\n// reports a temporary failure.",
                block,
            ][..],
        ),
        (
            "file:///comment.svelte",
            "svelte",
            sample!("comment.svelte"),
            &[
                "<!--\nRetry only if the remote service\nreports a temporary failure.\n-->",
                "// Retry only if the remote service\n  // reports a temporary failure.",
                block,
            ],
        ),
        (
            "file:///comment.astro",
            "astro",
            sample!("comment.astro"),
            &[
                "<!--\nRetry only if the remote service\nreports a temporary failure.\n-->",
                "// Retry only if the remote service\n// reports a temporary failure.",
                block,
            ],
        ),
    ] {
        client.open(uri, language, source, 1);
        for comment in comments {
            let range = range_for(source, comment);
            assert_preview(
                &client.hover(uri, range["start"].clone()),
                comment,
                COMMENT_JA,
                &range,
            );
        }
        let key = source.find("retry_count").unwrap();
        assert!(client.hover(uri, position(&source[..key])).is_null());
        client.close(uri);
    }
    client.finish(true);
}

#[test]
fn scss_clojure_haskell_and_ocaml_samples_translate_their_comments() {
    let mut client = Client::new(&[]);
    let ocaml = "(* Retry only if the remote service\n   reports a temporary failure. *)";
    for (uri, language, source, comment, others, literals) in [
        (
            "file:///comment.scss",
            "scss",
            sample!("comment.scss"),
            "// Retry only if the remote service\n// reports a temporary failure.",
            &["/// The delay", "/* The icon", "// A URL"][..],
            &["//example.com", "// not a comment"][..],
        ),
        (
            "file:///comment.clj",
            "clojure",
            sample!("comment.clj"),
            ";; Retry only if the remote service\n;; reports a temporary failure.",
            &[";; The delay", "; The first", "; A character"],
            &["The docstring", "; not a comment", "\\;)"],
        ),
        (
            "file:///comment.hs",
            "haskell",
            sample!("comment.hs"),
            "-- Retry only if the remote service\n-- reports a temporary failure.",
            &["-- | The delay", "{- The service", "-- 503"],
            &["-- not a comment", "a --> b"],
        ),
        (
            "file:///comment.ml",
            "ocaml",
            sample!("comment.ml"),
            ocaml,
            &["(** The delay", "(* A comment"],
            &["(* not a comment *)", "(* not a comment either"],
        ),
        (
            "file:///comment.mli",
            "ocaml.interface",
            sample!("comment.mli"),
            ocaml,
            &["(** The delay"],
            &[],
        ),
    ] {
        client.open(uri, language, source, 1);
        let range = range_for(source, comment);
        for point in ["start", "end"] {
            assert_preview(
                &client.hover(uri, range[point].clone()),
                comment,
                COMMENT_JA,
                &range,
            );
        }
        // The mock refuses every other text, so a refusal shows that Hover
        // took the text for a comment.
        for text in others {
            let at = position(&source[..source.find(text).unwrap() + 3]);
            let hover = client.request_hover(uri, at);
            assert_error(client.receive(hover, TIMEOUT), -32803);
        }
        for text in literals {
            let at = position(&source[..source.find(text).unwrap() + 3]);
            assert!(client.hover(uri, at).is_null(), "{language} {text}");
        }
        client.close(uri);
    }
    client.finish(true);
}

#[test]
fn javascript_and_typescript_samples_translate_their_comments() {
    let mut client = Client::new(&[]);
    let comment = "// Retry only if the remote service\n// reports a temporary failure.";
    for (uri, language, source, others, literals) in [
        (
            "file:///comment.js",
            "javascript",
            sample!("comment.js"),
            &["Returns the wait", "// Never", "/* The largest"][..],
            &["// not a comment\"", "/[/*]+/g", "// not a comment either"][..],
        ),
        (
            "file:///comment.jsx",
            "javascript",
            sample!("comment.jsx"),
            &["/* Shown"],
            &["//example.com"],
        ),
        (
            "file:///comment.ts",
            "typescript",
            sample!("comment.ts"),
            &["Returns the wait", "// Never"],
            &[],
        ),
        (
            "file:///comment.tsx",
            "typescriptreact",
            sample!("comment.tsx"),
            &["/* Shown"],
            &["//example.com"],
        ),
    ] {
        client.open(uri, language, source, 1);
        let range = range_for(source, comment);
        for point in ["start", "end"] {
            assert_preview(
                &client.hover(uri, range[point].clone()),
                comment,
                COMMENT_JA,
                &range,
            );
        }
        // The mock refuses every other text, so a refusal shows that Hover
        // took the text for a comment.
        for text in others {
            let at = position(&source[..source.find(text).unwrap() + 3]);
            let hover = client.request_hover(uri, at);
            assert_error(client.receive(hover, TIMEOUT), -32803);
        }
        for text in literals {
            let at = position(&source[..source.find(text).unwrap() + 3]);
            assert!(client.hover(uri, at).is_null(), "{language} {text}");
        }
        client.close(uri);
    }
    client.finish(true);
}

#[test]
fn scala_and_dart_samples_translate_their_comments() {
    let mut client = Client::new(&[]);
    let comment = "// Retry only if the remote service\n// reports a temporary failure.";
    for (uri, language, source, others, literals) in [
        (
            "file:///comment.scala",
            "scala",
            sample!("comment.scala"),
            &["/** The delay", "/* A comment", "// 503", "/* The delay of"][..],
            &[
                "// not a comment\"",
                "/* not a comment either",
                "// not a comment:",
            ][..],
        ),
        (
            "file:///comment.dart",
            "dart",
            sample!("comment.dart"),
            &["/// The delay", "/* A comment", "// 503", "/* The delay of"],
            &[
                "// not a comment'",
                "/* not a comment either",
                "// not a comment in",
                "// not a comment:",
            ],
        ),
    ] {
        client.open(uri, language, source, 1);
        let range = range_for(source, comment);
        for point in ["start", "end"] {
            assert_preview(
                &client.hover(uri, range[point].clone()),
                comment,
                COMMENT_JA,
                &range,
            );
        }
        // The mock refuses every other text, so a refusal shows that Hover
        // took the text for a comment.
        for text in others {
            let at = position(&source[..source.find(text).unwrap() + 3]);
            let hover = client.request_hover(uri, at);
            assert_error(client.receive(hover, TIMEOUT), -32803);
        }
        for text in literals {
            let at = position(&source[..source.find(text).unwrap() + 3]);
            assert!(client.hover(uri, at).is_null(), "{language} {text}");
        }
        client.close(uri);
    }
    client.finish(true);
}

#[test]
fn elixir_sample_translates_its_comments_and_docs() {
    let mut client = Client::new(&[]);
    let uri = "file:///comment.ex";
    let source = sample!("comment.ex");
    let comment = "# Retry only if the remote service\n# reports a temporary failure.";
    client.open(uri, "elixir", source, 1);
    let range = range_for(source, comment);
    for point in ["start", "end"] {
        assert_preview(
            &client.hover(uri, range[point].clone()),
            comment,
            COMMENT_JA,
            &range,
        );
    }
    // The mock refuses every other text, so a refusal shows that Hover took
    // the text for a comment or a doc.
    for text in [
        "Sends requests",
        "Returns the delay",
        "Tells whether",
        "A status code",
        "# 503",
        "# The delay of",
    ] {
        let at = position(&source[..source.find(text).unwrap() + 3]);
        let hover = client.request_hover(uri, at);
        assert_error(client.receive(hover, TIMEOUT), -32803);
    }
    for text in [
        "\"1.0.0\"",
        "# not a comment\"",
        "# not a comment either",
        "~r/#\\d",
        "<<?#>>",
    ] {
        let at = position(&source[..source.find(text).unwrap() + 3]);
        assert!(client.hover(uri, at).is_null(), "{text}");
    }
    client.close(uri);
    client.finish(true);
}

#[test]
fn erlang_sample_translates_its_comments_and_docs() {
    let mut client = Client::configured(
        &[],
        false,
        false,
        json!({"features": {"inline_comment_lens": true}}),
    );
    let uri = "file:///comment.erl";
    let source = sample!("comment.erl");
    let doc = concat!(
        "\"\"\"\n",
        "    Retry only if the remote service\n",
        "    reports a temporary failure.\n",
        "    \"\"\""
    );
    let comment = "%% Retry only if the remote service\n%% reports a temporary failure.";
    let expected: Vec<_> = [
        "%%% A service",
        doc,
        comment,
        "\"\"\"\n    Returns the number",
        "% Keep this limit",
        "\"Returns three ways",
    ]
    .into_iter()
    .map(|marker| position(&source[..source.find(marker).unwrap()]))
    .collect();

    for ending in ["\n", "\r\n"] {
        client.open(uri, "erlang", &source.replace('\n', ending), 1);
        let found: Vec<_> = lenses(&mut client, uri)
            .into_iter()
            .filter(|lens| lens["command"]["command"] == "translation-lsp.translate-lens")
            .map(|lens| lens["range"]["start"].clone())
            .collect();
        assert_eq!(found, expected, "{ending:?}");

        let doc_range = range_for(source, doc);
        assert_preview(
            &client.hover(uri, doc_range["start"].clone()),
            doc,
            COMMENT_JA,
            &doc_range,
        );
        let comment_range = range_for(source, comment);
        for point in ["start", "end"] {
            assert_preview(
                &client.hover(uri, comment_range[point].clone()),
                comment,
                COMMENT_JA,
                &comment_range,
            );
        }

        // The mock refuses text outside its fixtures with a translation error.
        for marker in [
            "Returns the number",
            "Returns three ways",
            "Keep this limit",
        ] {
            let at = position(&source[..source.find(marker).unwrap()]);
            let hover = client.request_hover(uri, at);
            assert_error(client.receive(hover, TIMEOUT), -32803);
        }
        for marker in ["% inside a string", "$%", "%atom", "false.", "\"1.0\""] {
            let at = position(&source[..source.find(marker).unwrap() + 1]);
            assert!(client.hover(uri, at).is_null(), "{marker}");
        }
        client.close(uri);
    }
    client.finish(true);
}

#[test]
fn shell_hover_ranges_count_utf16_units_after_japanese_and_emoji() {
    let mut client = Client::new(&[]);
    let uri = "file:///utf16.sh";
    let inline = "# 日本語のコメント😀";
    let comment = COMMENT.replace("//", "#");
    let source = format!(
        "greeting=\"日本語😀\"; answer=$(echo \"é😀\") {inline}\n    {comment}\necho \"$greeting\"\n"
    );
    client.open(uri, "shellscript", &source, 1);
    let range = range_for(&source, &comment);
    for point in ["start", "end"] {
        assert_preview(
            &client.hover(uri, range[point].clone()),
            &comment,
            COMMENT_JA,
            &range,
        );
    }
    // The mock translates the sample text only. The range of the comment it
    // refuses comes back as the retry target.
    let range = range_for(&source, inline);
    // 50 bytes and 37 characters come before the comment.
    assert_eq!(range["start"]["character"], 39);
    assert_eq!(range["end"]["character"], 51);
    let hover = client.request_hover(uri, range["end"].clone());
    assert_error(client.receive(hover, TIMEOUT), -32803);
    let actions = client.actions(uri, json!({"start": range["start"], "end": range["start"]}));
    let retry = actions
        .as_array()
        .unwrap()
        .iter()
        .find(|action| action["command"]["command"] == "translation-lsp.retry")
        .unwrap();
    assert_eq!(retry["command"]["arguments"][0]["range"], range);
    client.finish(true);
}

#[test]
fn python_pending_docstring_obeys_cancel_edit_and_close() {
    for mode in ["cancel", "edit", "close"] {
        let mut client = Client::new(&["--mock-delay-ms", "150"]);
        let uri = "file:///Pending.py";
        client.open(uri, "python", sample!("comment.py"), 1);
        let id = client.request_hover(uri, json!({"line":1,"character":10}));
        match mode {
            "cancel" => client.notify("$/cancelRequest", json!({"id":id})),
            "edit" => client.change(uri, 2, json!([{"text":"pass"}])),
            "close" => client.close(uri),
            _ => unreachable!(),
        }
        assert_error(
            client.receive(id, TIMEOUT),
            if mode == "cancel" { -32800 } else { -32801 },
        );
        client.close(uri);
        client.open(uri, "python", "value = '''Not a docstring.'''", 1);
        thread::sleep(Duration::from_millis(180));
        assert!(
            client
                .hover(uri, json!({"line":0,"character":15}))
                .is_null()
        );
        assert!(client.notifications.is_empty());
        client.finish(true);
    }
}

#[test]
fn comment_hover_response_cancellation_preserves_work_until_explicit_cancel_or_completion() {
    let mut client = Client::new(&["--mock-delay-ms", "300"]);
    let uri = "file:///retained-comments.rs";
    let range = range_for(COMMENT_DOCUMENT, COMMENT);
    client.open(uri, "rust", COMMENT_DOCUMENT, 1);
    let hover = client.request_hover(uri, range["start"].clone());
    client.notify("$/cancelRequest", json!({"id":hover}));
    assert_error(client.receive(hover, TIMEOUT), -32800);
    let actions = client.actions(uri, range.clone());
    assert!(
        actions
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["command"]["command"] == "translation-lsp.cancel-range")
    );
    let deadline = Instant::now() + Duration::from_secs(3);
    while client
        .actions(uri, range.clone())
        .as_array()
        .unwrap()
        .iter()
        .any(|a| a["command"]["command"] == "translation-lsp.cancel-range")
    {
        assert!(Instant::now() < deadline, "Retained comment did not finish");
        thread::sleep(Duration::from_millis(10));
    }
    let revisit = client.request_hover(uri, range["start"].clone());
    assert_preview(
        &client.receive(revisit, Duration::from_millis(200)).unwrap(),
        COMMENT,
        COMMENT_JA,
        &range,
    );
    assert!(client.notifications.is_empty());
    for (version, command) in [
        (2, "translation-lsp.cancel-range"),
        (3, "translation-lsp.cancel-all"),
    ] {
        // A comment of another text, whose translation is not kept, so that
        // Hover sends it again.
        let comment = COMMENT.replace("failure.", &format!("failure {version}."));
        let document = COMMENT_DOCUMENT.replace(COMMENT, &comment);
        let range = range_for(&document, &comment);
        client.change(uri, version, json!([{"text": document}]));
        let hover = client.request_hover(uri, range["start"].clone());
        client.notify("$/cancelRequest", json!({"id":hover}));
        assert_error(client.receive(hover, TIMEOUT), -32800);
        let actions = client.actions(uri, range.clone());
        let cancel = actions
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["command"]["command"] == command)
            .unwrap()["command"]
            .clone();
        let cancel = client.execute(cancel);
        assert!(client.receive(cancel, TIMEOUT).unwrap().is_null());
        assert!(
            !client
                .actions(uri, range.clone())
                .as_array()
                .unwrap()
                .iter()
                .any(|a| a["command"]["command"] == "translation-lsp.cancel-range")
        );
    }
    client.finish(true);
}

#[test]
fn failed_ranges_offer_cursor_retry_and_reject_stale_retry_actions() {
    for (language, source, original) in [
        ("rust", COMMENT_DOCUMENT, COMMENT),
        ("markdown", MARKDOWN_DOCUMENT, PARAGRAPH),
    ] {
        let mut client = Client::new(&["--mock-fail"]);
        let uri = "file:///retry.txt";
        client.open(uri, language, source, 1);
        let range = range_for(source, original);
        if language == "rust" {
            let id = client.request_hover(uri, range["start"].clone());
            assert_error(client.receive(id, TIMEOUT), -32803);
        } else {
            let action = client.action(uri, range.clone());
            let id = client.execute(action);
            assert!(client.receive(id, TIMEOUT).unwrap().is_null());
            assert_eq!(client.notice()["type"], 1);
        }
        let cursor = json!({"start":range["start"],"end":range["start"]});
        let actions = client.actions(uri, cursor.clone());
        let retry = actions
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["command"]["command"] == "translation-lsp.retry")
            .unwrap()["command"]
            .clone();
        assert_eq!(retry["arguments"][0]["range"], range);
        let id = client.execute(retry.clone());
        assert!(client.receive(id, TIMEOUT).unwrap().is_null());
        assert_eq!(client.notice()["type"], 1);
        assert!(
            client.hover(uri, range["start"].clone())["contents"]["value"]
                .as_str()
                .unwrap()
                .contains("Retry translation of lines")
        );
        client.change(uri, 2, json!([{"text":source}]));
        let id = client.execute(retry);
        assert_error(client.receive(id, TIMEOUT), -32801);
        assert!(
            !client
                .actions(uri, cursor)
                .as_array()
                .unwrap()
                .iter()
                .any(|a| a["command"]["command"] == "translation-lsp.retry")
        );
        client.finish(true);
    }
}

#[test]
fn features_errors_name_the_language_or_the_feature_at_initialization() {
    let generic = "Invalid translation settings: check field names and value types";
    for (options, message) in [
        (json!({"features": {"unknown": true}}), generic),
        (json!({"features": {"comment_hover": "false"}}), generic),
        (json!({"features": {"languages": []}}), generic),
        (json!({"markdown_auto_translate": false}), generic),
        (
            json!({"features": {"languages": {"javascriptreact": {"comment_hover": false}}}}),
            "features.languages keys must be one of rust, javascript, typescript, \
             typescriptreact, csharp, c, cpp, python, go, java, kotlin, swift, ruby, php, html, \
             vue, svelte, astro, xml, css, scss, sql, lua, zig, proto, graphql, clojure, haskell, \
             ocaml, ocaml.interface, scala, dart, elixir, terraform, terraform-vars, hcl, nix, \
             prisma, gleam, erlang, cmake, glsl, fsharp, lean4, json, jsonc, yaml, toml, shellscript, \
             powershell, dockerfile, dockercompose, makefile, markdown, plaintext",
        ),
        (
            json!({"features": {"languages": {"rust": {"document_action": false}}}}),
            "features.languages.rust.document_action is not available; document_action applies \
             to markdown, plaintext",
        ),
    ] {
        let mut client = Client::spawn(&[], false, false);
        let error = client
            .call(
                "initialize",
                json!({"capabilities": {}, "initializationOptions": options}),
            )
            .unwrap_err();
        assert_eq!(error.code, -32602);
        assert_eq!(error.message, message);
        client.notify("exit", Value::Null);
        assert!(!client.child.wait().unwrap().success());
    }
}

#[test]
fn without_a_provider_the_server_translates_nothing_and_shows_how_to_choose_one() {
    let mut client = Client::spawn(&[], false, false);
    let initialized = client
        .call(
            "initialize",
            json!({
                "capabilities": {
                    "window": {"showDocument": {"support": true}},
                    "textDocument": {"hover": {"contentFormat": ["markdown"]}}
                }
            }),
        )
        .unwrap();
    assert_eq!(initialized["serverInfo"]["name"], "Translation LSP");
    let registered = initialized["capabilities"]["executeCommandProvider"]["commands"]
        .as_array()
        .unwrap();
    for command in [
        "translation-lsp.open-settings",
        "translation-lsp.open-setup-guide",
        "translation-lsp.settings",
    ] {
        assert!(registered.contains(&json!(command)), "{command}");
    }
    client.notify("initialized", json!({}));

    let prompt = client.prompt();
    assert_eq!(
        prompt.params["message"],
        "Translation LSP has no provider and translates nothing. Choose one in Zed's settings."
    );
    assert_eq!(
        prompt.params["actions"],
        json!([{"title": "Open Zed settings file"}, {"title": "Open setup guide"}])
    );
    client.send(Response::new_ok(prompt.id, json!({"title": "Open setup guide"})).into());
    let guide = client.document();
    assert_eq!(guide.params["external"], true);
    assert_eq!(
        guide.params["uri"],
        format!(
            "https://github.com/hwtnb/translation-lsp/blob/v{}/README.md#set-up-a-provider",
            env!("CARGO_PKG_VERSION")
        )
    );
    client.send(Response::new_ok(guide.id, json!({"success": true})).into());
    let next = client.notice();
    assert_eq!(next["type"], 3);
    assert!(
        next["message"]
            .as_str()
            .unwrap()
            .starts_with("Add lsp.translation-lsp.initialization_options.provider"),
        "{next}"
    );

    let uri = "file:///work/comment.rs";
    client.open(uri, "rust", COMMENT_DOCUMENT, 1);
    let hover = client.hover(uri, json!({"line": 1, "character": 8}));
    assert_eq!(
        hover["contents"]["value"],
        "> **Translation LSP is not set up**\n\nTo choose a provider, run Set up Translation LSP… from Code Actions."
    );
    let line = json!({"start": {"line": 1, "character": 8}, "end": {"line": 1, "character": 8}});
    let actions = client.actions(uri, line);
    assert_eq!(commands(&actions), ["translation-lsp.settings"]);
    assert_eq!(actions[0]["title"], "Set up Translation LSP…");

    let id = client.execute(actions[0]["command"].clone());
    let menu = client.prompt();
    assert!(client.receive(id, TIMEOUT).unwrap().is_null());
    client.send(Response::new_ok(menu.id, json!({"title": "Open Zed settings file"})).into());
    let settings = client.document();
    assert_eq!(settings.params["external"], false);
    let path = settings.params["uri"].as_str().unwrap().to_lowercase();
    assert!(
        path.starts_with("file:///") && path.ends_with("/zed/settings.json"),
        "{path}"
    );
    client.send(Response::new_ok(settings.id, json!({"success": false})).into());
    let message = "Could not open Zed's settings file. Run zed: open settings file from the \
        Command Palette";
    assert_eq!(client.notice()["message"], message);
    assert!(client.notifications.is_empty());
    client.finish(true);
}

fn commands(actions: &Value) -> Vec<&str> {
    actions
        .as_array()
        .unwrap()
        .iter()
        .map(|action| action["command"]["command"].as_str().unwrap())
        .collect()
}

fn refuse(client: &mut Client, command: Value, feature: &str) {
    let refused = client.execute(command);
    let error = client.receive(refused, TIMEOUT).unwrap_err();
    assert_eq!(error.code, -32602);
    assert_eq!(
        error.message,
        format!("The features setting turns off {feature} for this language")
    );
    assert_eq!(
        client.notifications,
        vec![json!({"type": 1, "message": error.message})]
    );
    client.notifications.clear();
}

fn ready(client: &mut Client, command: Value) {
    let accepted = client.execute(command);
    assert!(client.receive(accepted, TIMEOUT).unwrap().is_null());
    let notice = client.notice();
    assert_eq!(notice["type"], 3);
    assert!(notice["message"].as_str().unwrap().ends_with(READY));
}

fn opened(client: &mut Client, command: Value) {
    let accepted = client.execute(command);
    while client.documents.is_empty() {
        client.pump();
    }
    let open = client.documents.remove(0);
    client.send(Response::new_ok(open.id, json!({"success": true})).into());
    assert!(client.receive(accepted, TIMEOUT).unwrap().is_null());
}

#[test]
fn comment_hover_switch_stops_new_hover_work_and_keeps_manual_results() {
    for features in [
        json!({"languages": {"yaml": {"comment_hover": false}}}),
        json!({"comment_hover": false, "languages": {"toml": {"comment_hover": true}}}),
    ] {
        let mut client = Client::configured(
            &["--mock-delay-ms", "150"],
            false,
            false,
            json!({"features": features}),
        );
        let comment = |source: &'static str| {
            let comment = &source[..source.find("failure.").unwrap() + "failure.".len()];
            (comment, range_for(source, comment))
        };
        let uri = "file:///switch.yaml";
        let source = sample!("comment.yaml");
        let (original, range) = comment(source);
        client.open(uri, "yaml", source, 1);
        assert!(client.hover(uri, range["start"].clone()).is_null());
        // Work started by that Hover would still be running, and offer its cancellation.
        let actions = client.actions(uri, range.clone());
        assert_eq!(commands(&actions), ["translation-lsp.translate-selection"]);
        // A Hover during the manual translation joins it, and later ones read its result.
        let command = client.execute(actions[0]["command"].clone());
        let joined = client.request_hover(uri, range["start"].clone());
        assert!(client.receive(command, TIMEOUT).unwrap().is_null());
        assert_preview(
            &client.receive(joined, TIMEOUT).unwrap(),
            original,
            COMMENT_JA,
            &range,
        );
        assert!(
            client.notice()["message"]
                .as_str()
                .unwrap()
                .ends_with(READY)
        );
        assert_preview(
            &client.hover(uri, range["end"].clone()),
            original,
            COMMENT_JA,
            &range,
        );
        client.change(uri, 2, json!([{ "text": source }]));
        assert!(client.hover(uri, range["start"].clone()).is_null());

        let uri = "file:///switch.toml";
        let source = sample!("comment.toml");
        let (original, range) = comment(source);
        client.open(uri, "toml", source, 1);
        assert_preview(
            &client.hover(uri, range["start"].clone()),
            original,
            COMMENT_JA,
            &range,
        );
        client.finish(true);
    }
}

#[test]
fn comment_hover_switch_still_tells_a_translation_end_from_a_comment_start() {
    let mut client = Client::configured(
        &[],
        false,
        false,
        json!({"features": {"languages": {"rust": {"comment_hover": false}}}}),
    );
    let uri = "file:///switch.rs";
    let first = "/* Retry only if the remote service\nreports a temporary failure. */";
    let source = format!("{first}/* unknown */");
    let range = range_for(&source, first);
    client.open(uri, "rust", &source, 1);
    let action = client.action(uri, range.clone());
    let command = client.execute(action);
    assert!(client.receive(command, TIMEOUT).unwrap().is_null());
    assert!(
        client.notice()["message"]
            .as_str()
            .unwrap()
            .ends_with(READY)
    );
    assert_preview(
        &client.hover(uri, range["start"].clone()),
        first,
        COMMENT_JA,
        &range,
    );
    // Where the translation ends, the next comment starts.
    assert!(client.hover(uri, range["end"].clone()).is_null());
    client.finish(true);
}

#[test]
fn selection_action_switch_hides_the_action_and_refuses_its_command() {
    for features in [
        json!({"languages": {"markdown": {"selection_action": false}}}),
        json!({
            "selection_action": false,
            "languages": {
                "plaintext": {"selection_action": true},
                "rust": {"selection_action": true}
            }
        }),
    ] {
        let mut client =
            Client::configured_documents(&[], false, false, json!({"features": features}), true);
        let range = range_for(PARAGRAPH, PARAGRAPH);
        let uri = "file:///switch.md";
        client.open(uri, "markdown", PARAGRAPH, 1);
        let actions = client.actions(uri, range.clone());
        assert_eq!(commands(&actions), ["translation-lsp.open-translation"]);
        // The tab action carries the target that the hidden action would.
        let mut command = actions[0]["command"].clone();
        command["command"] = json!("translation-lsp.translate-selection");
        refuse(&mut client, command.clone(), "selection_action");
        assert!(client.hover(uri, range["start"].clone()).is_null());
        // The tab action and the retry command of the same language are unchanged.
        opened(&mut client, actions[0]["command"].clone());
        assert!(client.hover(uri, range["start"].clone()).is_null());
        command["command"] = json!("translation-lsp.retry");
        ready(&mut client, command);
        assert_preview(
            &client.hover(uri, range["start"].clone()),
            PARAGRAPH,
            PARAGRAPH_JA,
            &range,
        );

        let uri = "file:///switch.txt";
        client.open(uri, "plaintext", PARAGRAPH, 1);
        let actions = client.actions(uri, range.clone());
        assert_eq!(
            commands(&actions),
            [
                "translation-lsp.translate-selection",
                "translation-lsp.open-translation",
                "translation-lsp.delete-document-translations",
                "translation-lsp.delete-all-translations"
            ]
        );
        ready(&mut client, actions[0]["command"].clone());
        assert_preview(
            &client.hover(uri, range["start"].clone()),
            PARAGRAPH,
            PARAGRAPH_JA,
            &range,
        );

        let uri = "file:///switch.rs";
        let range = range_for(COMMENT_DOCUMENT, COMMENT);
        client.open(uri, "rust", COMMENT_DOCUMENT, 1);
        client.action(uri, range.clone());
        assert_preview(
            &client.hover(uri, range["start"].clone()),
            COMMENT,
            COMMENT_JA,
            &range,
        );
        client.finish(true);
    }
}

#[test]
fn document_action_switch_hides_both_tab_actions_and_refuses_their_command() {
    for features in [
        json!({"languages": {"markdown": {"document_action": false}}}),
        json!({"document_action": false, "languages": {"plaintext": {"document_action": true}}}),
    ] {
        let mut client =
            Client::configured_documents(&[], false, false, json!({"features": features}), true);
        let cursor = json!({"start":{"line":0,"character":0},"end":{"line":0,"character":0}});
        let range = range_for(PARAGRAPH, PARAGRAPH);
        let uri = "file:///switch.md";
        client.open(uri, "markdown", PARAGRAPH, 1);
        assert_eq!(client.actions(uri, cursor.clone()), json!([]));
        let actions = client.actions(uri, range.clone());
        assert_eq!(commands(&actions), ["translation-lsp.translate-selection"]);
        // The selection action carries the target that the hidden action would.
        let mut command = actions[0]["command"].clone();
        command["command"] = json!("translation-lsp.open-translation");
        refuse(&mut client, command, "document_action");
        assert!(client.documents.is_empty());
        // The selection action of the same language is unchanged.
        ready(&mut client, actions[0]["command"].clone());
        assert_preview(
            &client.hover(uri, range["start"].clone()),
            PARAGRAPH,
            PARAGRAPH_JA,
            &range,
        );

        let uri = "file:///switch.txt";
        client.open(uri, "plaintext", PARAGRAPH, 1);
        let titles = |actions: Value| -> Vec<String> {
            actions
                .as_array()
                .unwrap()
                .iter()
                .map(|action| action["title"].as_str().unwrap().to_owned())
                .collect()
        };
        assert_eq!(
            titles(client.actions(uri, range.clone())),
            [
                "Translate selection to Japanese (ja)",
                "Translate selection to Japanese (ja) and open in tab",
                "Delete translations of this document",
                "Delete all cached translations"
            ]
        );
        let actions = client.actions(uri, cursor);
        assert_eq!(
            titles(actions.clone()),
            [
                "Translate document to Japanese (ja) and open in tab",
                "Delete translations of this document",
                "Delete all cached translations"
            ]
        );
        opened(&mut client, actions[0]["command"].clone());
        client.finish(true);
    }
}

const NOT_RECOGNIZED: &str = "Comments in this file are not recognized until you reopen it.";

fn timed_hover(client: &mut Client, uri: &str, position: Value) -> (Value, Duration) {
    let started = Instant::now();
    let hover = client.hover(uri, position);
    (hover, started.elapsed())
}

#[test]
fn comment_parse_timeout_errors_take_the_form_of_the_other_timing_settings() {
    for (value, message) in [
        (
            json!(99),
            "comment_parse_timeout_ms must be between 100 and 60000; received 99",
        ),
        (
            json!(60001),
            "comment_parse_timeout_ms must be between 100 and 60000; received 60001",
        ),
        (
            json!("1000"),
            "Invalid translation settings: check field names and value types",
        ),
        (
            json!(1000.5),
            "Invalid translation settings: check field names and value types",
        ),
    ] {
        let mut client = Client::spawn(&[], false, false);
        let error = client
            .call(
                "initialize",
                json!({"capabilities": {}, "initializationOptions": {"comment_parse_timeout_ms": value}}),
            )
            .unwrap_err();
        assert_eq!(error.code, -32602);
        assert_eq!(error.message, message);
        client.notify("exit", Value::Null);
        assert!(!client.child.wait().unwrap().success());
    }
    for value in [100, 60000] {
        let mut client = Client::configured(
            &[],
            false,
            false,
            json!({"comment_parse_timeout_ms": value}),
        );
        client.finish(true);
    }
}

#[test]
fn a_reading_past_its_limit_leaves_the_document_without_comments_until_it_is_reopened() {
    let limit = Duration::from_millis(100);
    let comment = "# Retry only if the remote service\n# reports a temporary failure.";
    let range = range_for(comment, comment);
    // Reading this much text takes seconds in a debug build.
    let slow = format!("{comment}\n{}", "value = 1\n".repeat(400_000));
    let uri = "file:///work/slow%20%E8%AA%AD.py";
    // Reading it would take the whole limit each time, so one quick answer
    // shows that the text was not read.
    let quick = |client: &mut Client| {
        (0..3).any(|_| {
            let (hover, elapsed) = timed_hover(client, uri, range["start"].clone());
            assert!(hover.is_null());
            elapsed < limit
        })
    };
    let mut client =
        Client::configured(&[], false, false, json!({"comment_parse_timeout_ms": 100}));
    client.open(uri, "python", &slow, 1);
    let (hover, elapsed) = timed_hover(&mut client, uri, range["start"].clone());
    assert!(hover.is_null());
    assert!(elapsed >= limit, "{elapsed:?}");
    assert_eq!(
        client.notice(),
        json!({"type": 2, "message": format!(
            "Reading comments in slow 読.py timed out. {NOT_RECOGNIZED} To allow more time, adjust comment_parse_timeout_ms in the settings."
        )})
    );

    // Neither a later request nor an edit reads the text again.
    assert!(quick(&mut client));
    let start = json!({"line": 2, "character": 0});
    client.change(
        uri,
        2,
        json!([{"range": {"start": start, "end": start}, "text": "value = 1\n"}]),
    );
    assert!(quick(&mut client));

    // Other documents are read as before, and so is this one once reopened.
    let other = "file:///work/other.py";
    client.open(other, "python", comment, 1);
    client.close(uri);
    client.open(uri, "python", &format!("{comment}\nvalue = 1\n"), 1);
    for uri in [other, uri] {
        assert_preview(
            &client.hover(uri, range["start"].clone()),
            comment,
            COMMENT_JA,
            &range,
        );
    }
    assert!(client.notifications.is_empty());
    assert_eq!(
        client.finish(false),
        "translation-lsp: reading comments timed out (language \"python\")\n"
    );

    // With comment Hover off, Hover starts no translation and reads nothing.
    let mut client = Client::configured(
        &[],
        false,
        false,
        json!({"comment_parse_timeout_ms": 100, "features": {"comment_hover": false}}),
    );
    client.open(uri, "python", &slow, 1);
    assert!(quick(&mut client));
    assert!(client.notifications.is_empty());
    client.finish(true);
}

#[test]
fn a_panic_while_reading_comments_keeps_the_server_running_and_the_text_out_of_the_log() {
    let mut client = Client::new(&[]);
    // ra-ap-rustc_lexer 0.183 panics on an opening of more than 65,535 dashes.
    let block = "/* Retry only if the remote service\nreports a temporary failure. */";
    let sound = format!("{COMMENT_DOCUMENT}{block}\n");
    let broken = format!("{}\n{sound}", "-".repeat(65_536));
    let uri = "file:///work/dashes.rs";
    client.open(uri, "rust", &broken, 1);

    // The first translation reads the comments. Its selection is translated
    // as it is written, which the mock knows for this comment.
    let range = range_for(&broken, COMMENT);
    let action = client.action(uri, range.clone());
    let execution = client.execute(action);
    assert!(client.receive(execution, TIMEOUT).unwrap().is_null());
    assert_eq!(
        client.notice(),
        json!({"type": 2, "message": format!("Reading comments in dashes.rs failed. {NOT_RECOGNIZED}")})
    );
    assert!(
        client.notice()["message"]
            .as_str()
            .unwrap()
            .ends_with(READY)
    );
    assert_preview(
        &client.hover(uri, range["start"].clone()),
        COMMENT,
        COMMENT_JA,
        &range,
    );
    let block_start = range_for(&broken, block)["start"].clone();
    assert!(client.hover(uri, block_start).is_null());

    // A document that can be read is read as before.
    let other = "file:///work/other.rs";
    client.open(other, "rust", &sound, 1);
    let range = range_for(&sound, COMMENT);
    assert_preview(
        &client.hover(other, range["start"].clone()),
        COMMENT,
        COMMENT_JA,
        &range,
    );

    // The mock knows the block comment without its marks only: its body is
    // translated where the comment is recognized, and nothing where it is not.
    for (uri, text, recognized) in [(other, &sound, true), (uri, &broken, false)] {
        let action = client.action(uri, range_for(text, block));
        let execution = client.execute(action);
        assert!(client.receive(execution, TIMEOUT).unwrap().is_null());
        assert_eq!(client.notice()["type"], if recognized { 3 } else { 1 });
    }
    assert!(client.notifications.is_empty());

    let stderr = client.finish(false);
    let place = stderr
        .strip_prefix("translation-lsp: reading comments panicked (language \"rust\", at ")
        .and_then(|rest| rest.strip_suffix(")\n"))
        .unwrap_or_else(|| panic!("Unexpected stderr: {stderr}"));
    assert!(!place.contains('\n') && !place.contains("--"), "{place}");
    assert!(
        place.rsplit_once(':').unwrap().1.parse::<u32>().is_ok(),
        "{place}"
    );
}

#[test]
fn a_large_c_file_is_read_within_the_default_limit() {
    let mut client = Client::new(&[]);
    let unit = format!(
        "/**\n{} */\nint add_values(int left, int right);\n\n",
        " * Adds two values and returns their sum to the caller.\n".repeat(10)
    );
    let comment = "// Retry only if the remote service\n// reports a temporary failure.";
    // A debug build on a slow machine reads this in a fraction of the limit.
    let text = format!("{}{comment}\n", unit.repeat(256 * 1024 / unit.len()));
    assert!(text.len() > 250_000);
    let uri = "file:///work/large.c";
    client.open(uri, "c", &text, 1);
    let range = range_for(&text, comment);
    assert_preview(
        &client.hover(uri, range["start"].clone()),
        comment,
        COMMENT_JA,
        &range,
    );
    client.finish(true);
}

/// Everything a client can name under `capabilities.experimental.translationLsp`.
fn every_name() -> Value {
    json!({"showTranslation": true, "openSettings": true, "choose": true, "themeIcons": true})
}

/// A client that names `names` under `capabilities.experimental.translationLsp`,
/// reads Markdown with marked as VS Code does, takes CodeLens refresh
/// requests, and opens files if `documents`, with `options` as its settings.
fn named_client(args: &[&str], names: Value, documents: bool, options: Value) -> Client {
    let mut client = Client::spawn(args, false, false);
    client.named = names.clone();
    client
        .call(
            "initialize",
            json!({
                "initializationOptions": options,
                "processId": null,
                "rootUri": null,
                "capabilities": {
                    "general": {
                        "positionEncodings": ["utf-16"],
                        "markdown": {"parser": "marked", "version": "1.1.0"}
                    },
                    "workspace": {"codeLens": {"refreshSupport": true}},
                    "window": {"showDocument": {"support": documents}},
                    "experimental": {"translationLsp": names},
                }
            }),
        )
        .unwrap();
    client.notify("initialized", json!({}));
    client
}

/// The command of one of the buttons that a `showTranslation` notification
/// gives, as the client sends it back.
fn button(shown: &Value, index: usize) -> Value {
    let action = &shown["actions"][index];
    json!({"command": action["command"], "arguments": action["arguments"]})
}

#[test]
fn a_client_that_names_show_translation_gets_the_translation_without_a_card() {
    let uri = "file:///named.rs";
    let mock = json!({"provider": {"name": "mock"}, "hover": {"header": true}});
    let mut client = named_client(&[], every_name(), false, mock);
    client.open(uri, "rust", COMMENT_DOCUMENT, 1);
    let range = range_for(COMMENT_DOCUMENT, COMMENT);
    let hover = client.hover(uri, range["start"].clone());
    let body = hover["contents"]["value"]
        .as_str()
        .unwrap()
        .strip_prefix("$(globe) Translation LSP\n\nMock translation (fixed sample)\n\n---\n\n")
        .unwrap_or_else(|| panic!("{hover}"))
        .to_owned();
    assert_eq!(shown(&body).0.trim_end(), COMMENT_JA);
    let found = lenses(&mut client, uri);
    let first_line = COMMENT_JA.lines().next().unwrap();
    assert_eq!(lens_titles(&found), [first_line, "Settings"]);
    let show = found[0]["command"].clone();
    assert!(
        client
            .call("workspace/executeCommand", show.clone())
            .unwrap()
            .is_null()
    );
    let shown = client.translation();
    assert_eq!(shown["uri"], uri);
    assert_eq!(shown["range"], range);
    assert_eq!(shown["failed"], false);
    assert_eq!(shown["markdown"], body);
    assert_eq!(shown["text"], COMMENT_JA);
    assert_eq!(shown["targetLanguage"], "ja");
    let actions = shown["actions"].as_array().unwrap();
    assert_eq!(
        actions
            .iter()
            .map(|action| (
                action["id"].as_str().unwrap(),
                action["title"].as_str().unwrap(),
                action["command"].as_str().unwrap()
            ))
            .collect::<Vec<_>>(),
        [
            ("retry", "Retry", "translation-lsp.retry-lens"),
            ("delete", "Delete", "translation-lsp.delete-translation")
        ]
    );
    assert!(
        actions
            .iter()
            .all(|action| action["arguments"][0]["range"] == range)
    );
    assert!(client.prompts.is_empty());

    // Retry translates the range again, and its CodeLens shows the result.
    assert!(
        client
            .call("workspace/executeCommand", button(&shown, 0))
            .unwrap()
            .is_null()
    );
    assert_eq!(
        lens_titles(&finished_lenses(&mut client, uri)),
        [first_line, "Settings"]
    );
    // Delete removes the translation, whose line then offers a translation.
    assert!(
        client
            .call("workspace/executeCommand", button(&shown, 1))
            .unwrap()
            .is_null()
    );
    assert_eq!(
        lens_titles(&lenses(&mut client, uri)),
        ["Translate", "Settings"]
    );
    let error = client.call("workspace/executeCommand", show).unwrap_err();
    assert_eq!(error.code, ErrorCode::ContentModified as i32);
    assert!(client.translations.is_empty() && client.prompts.is_empty());
    assert!(
        client.notifications.is_empty(),
        "{:?}",
        client.notifications
    );
    client.finish(true);
}

#[test]
fn a_failure_reaches_a_client_that_names_show_translation_with_its_reason() {
    let uri = "file:///named-failure.rs";
    let mock = json!({"provider": {"name": "mock"}});
    let mut client = named_client(&["--mock-fail"], every_name(), false, mock);
    client.open(uri, "rust", COMMENT_DOCUMENT, 1);
    let range = range_for(COMMENT_DOCUMENT, COMMENT);
    client
        .call(
            "textDocument/hover",
            json!({"textDocument": {"uri": uri}, "position": range["start"]}),
        )
        .unwrap_err();
    let hover = client.hover(uri, range["start"].clone());
    let value = hover["contents"]["value"].as_str().unwrap();
    assert!(
        value.starts_with("$(globe) Translation LSP: translation failed\n\n```text\n"),
        "{value}"
    );
    let found = lenses(&mut client, uri);
    assert_eq!(
        lens_titles(&found),
        ["Translation failed", "Retry", "Settings"]
    );
    client
        .call("workspace/executeCommand", found[0]["command"].clone())
        .unwrap();
    let shown = client.translation();
    assert_eq!(shown["failed"], true);
    let reason = shown["text"].as_str().unwrap();
    assert!(
        reason.contains("Simulated mock translation failure"),
        "{reason}"
    );
    assert_eq!(
        self::shown(shown["markdown"].as_str().unwrap())
            .0
            .trim_end(),
        reason
    );
    assert!(client.prompts.is_empty());
    // Its Retry fails again and says so.
    assert!(
        client
            .call("workspace/executeCommand", button(&shown, 0))
            .unwrap()
            .is_null()
    );
    let failed = client.notice();
    assert_eq!(failed["type"], 1);
    client.finish(true);
}

#[test]
fn a_client_that_names_open_settings_opens_its_own_settings_and_reads_no_zed() {
    let uri = "file:///named-settings.rs";
    let markdown = "file:///named-settings.md";
    let mock = json!({"provider": {"name": "mock"}});
    let mut client = named_client(&[], every_name(), false, mock);
    client.open(uri, "rust", COMMENT_DOCUMENT, 1);
    client.open(markdown, "markdown", MARKDOWN_DOCUMENT, 1);
    let found = lenses(&mut client, markdown);
    assert_eq!(
        lens_titles(&found),
        ["Translation LSP: Auto-translate: On", "Settings"]
    );
    let settings = found[1]["command"].clone();
    assert_eq!(settings["command"], "translation-lsp.open-zed-settings");

    // A success opens them, and an error tells that they did not open.
    let id = client.execute(settings.clone());
    let request = client.settings_request();
    assert_eq!(request.params, Value::Null);
    client.send(Response::new_ok(request.id, Value::Null).into());
    assert!(client.receive(id, TIMEOUT).unwrap().is_null());
    let id = client.execute(settings);
    let request = client.settings_request();
    client.send(
        Response::new_err(
            request.id,
            ErrorCode::RequestFailed as i32,
            "Synthetic failure".into(),
        )
        .into(),
    );
    let error = client.receive(id, TIMEOUT).unwrap_err();
    assert_eq!(error.message, "Could not open the settings");
    assert_eq!(
        client.notice(),
        json!({"type": 1, "message": "Could not open the settings"})
    );

    // The menu of code offers them by the same name.
    let menu = lenses(&mut client, uri)[1]["command"].clone();
    choose_by_id(
        &mut client,
        &menu,
        "Automatic translation: On (comment Hover, symbol Hover, and automatic selection translation)",
        [
            "Turn off automatic translation",
            "Open settings",
            "Delete all cached translations",
        ],
        "1",
    );
    let request = client.settings_request();
    client.send(Response::new_ok(request.id, Value::Null).into());
    assert!(client.documents.is_empty());
    client.finish(true);
}

#[test]
fn without_a_provider_a_named_client_is_shown_its_own_settings() {
    let mut client = named_client(&[], every_name(), false, json!({}));
    // The server opens this prompt itself, so it stays a message with buttons.
    let prompt = client.prompt();
    assert_eq!(
        prompt.params["message"],
        "Translation LSP has no provider and translates nothing. Choose one in the settings."
    );
    assert_eq!(
        prompt.params["actions"],
        json!([{"title": "Open settings"}, {"title": "Open setup guide"}])
    );
    client.send(Response::new_ok(prompt.id, json!({"title": "Open settings"})).into());
    let request = client.settings_request();
    client.send(Response::new_ok(request.id, Value::Null).into());
    assert_eq!(
        client.notice(),
        json!({
            "type": 3,
            "message": "Choose a provider in the settings, then restart the language server."
        })
    );

    let uri = "file:///work/named-unset.rs";
    client.open(uri, "rust", COMMENT_DOCUMENT, 1);
    let hover = client.hover(uri, json!({"line": 1, "character": 8}));
    assert_eq!(
        hover["contents"]["value"],
        "$(globe) Translation LSP is not set up\n\nTo choose a provider, run Set up Translation LSP… from Code Actions."
    );
    let line = json!({"start": {"line": 1, "character": 8}, "end": {"line": 1, "character": 8}});
    let actions = client.actions(uri, line);
    // The menu that the user opens is a menu of the client, titled with
    // what it is for.
    let id = client.execute(actions[0]["command"].clone());
    let menu = client.choice();
    assert_eq!(
        menu.params,
        json!({
            "kind": "menu",
            "message": "Set up Translation LSP",
            "choices": [
                {"id": "0", "title": "Open settings"},
                {"id": "1", "title": "Open setup guide"}
            ]
        })
    );
    assert!(client.receive(id, TIMEOUT).unwrap().is_null());
    client.send(Response::new_ok(menu.id, json!({"id": "0"})).into());
    let request = client.settings_request();
    client.send(
        Response::new_err(
            request.id,
            ErrorCode::RequestFailed as i32,
            "Synthetic failure".into(),
        )
        .into(),
    );
    assert_eq!(client.notice()["message"], "Could not open the settings");
    assert!(client.notifications.is_empty() && client.documents.is_empty());
    client.finish(true);
}

#[test]
fn a_client_that_names_choose_gets_menus_and_confirmations_that_act_by_id() {
    const ON: &str = "Automatic translation: On (comment Hover, symbol Hover, and automatic selection translation)";
    const OFF: &str = "Automatic translation: Off until the language server restarts";
    const QUESTION: &str = "Delete all cached translations? Comments and selections are translated again when you ask for them.";
    let uri = "file:///named-choose.rs";
    let mock = json!({"provider": {"name": "mock"}});
    let mut client = named_client(&[], every_name(), false, mock);
    client.open(uri, "rust", COMMENT_DOCUMENT, 1);
    let range = range_for(COMMENT_DOCUMENT, COMMENT);
    let hover = client.hover(uri, range["start"].clone());
    assert_eq!(hover["range"], range);
    let settings = lenses(&mut client, uri)[1]["command"].clone();

    // Closing the menu, an ID that names no choice, and an answer by title
    // do nothing: the menu still offers to turn automatic translation off.
    for answer in [
        Value::Null,
        json!({"id": "4"}),
        json!({"title": "Turn off automatic translation"}),
    ] {
        let id = client.execute(settings.clone());
        let menu = client.choice();
        assert_eq!(menu.params["message"], ON);
        assert!(client.receive(id, TIMEOUT).unwrap().is_null());
        client.send(Response::new_ok(menu.id, answer).into());
    }
    let rest = [
        "Open settings",
        "Delete translations of this document",
        "Delete all cached translations",
    ];
    choose_by_id(
        &mut client,
        &settings,
        ON,
        ["Turn off automatic translation", rest[0], rest[1], rest[2]],
        "0",
    );
    choose_by_id(
        &mut client,
        &settings,
        OFF,
        ["Turn on automatic translation", rest[0], rest[1], rest[2]],
        "3",
    );

    // Deleting every translation asks first, as a confirmation. Declining
    // deletes nothing. The test never agrees: on Windows, the server would
    // delete the stored translations of whoever runs it, whose folder the
    // test cannot move. A unit test with a folder of its own agrees.
    let confirmation = client.choice();
    assert_eq!(
        confirmation.params,
        json!({
            "kind": "confirm",
            "message": QUESTION,
            "choices": [{"id": "0", "title": "Delete"}]
        })
    );
    client.send(Response::new_ok(confirmation.id, Value::Null).into());
    assert_eq!(
        lens_titles(&lenses(&mut client, uri)),
        [COMMENT_JA.lines().next().unwrap(), "Settings"]
    );
    assert!(client.prompts.is_empty());
    client.finish(true);
}

/// A client that stops while a choice is open answers it after `shutdown`.
/// The server drops that answer while it waits for `exit`, and ends cleanly.
#[test]
fn an_answer_to_a_choice_after_shutdown_is_dropped_while_the_server_waits_for_exit() {
    let uri = "file:///named-stop.rs";
    let mock = json!({"provider": {"name": "mock"}});
    let mut client = named_client(&[], every_name(), false, mock);
    client.open(uri, "rust", COMMENT_DOCUMENT, 1);
    let settings = lenses(&mut client, uri)[1]["command"].clone();
    let id = client.execute(settings);
    let menu = client.choice();
    assert!(client.receive(id, TIMEOUT).unwrap().is_null());

    assert!(client.call("shutdown", Value::Null).unwrap().is_null());
    client.send(Response::new_ok(menu.id, Value::Null).into());
    client.finish_exit(true);
}

/// A request after `shutdown` is an error of the protocol, as before.
#[test]
fn a_request_after_shutdown_ends_the_server_with_an_error() {
    let mut client = Client::new(&[]);
    assert!(client.call("shutdown", Value::Null).unwrap().is_null());
    client.request(
        "workspace/executeCommand",
        json!({"command": "translation-lsp.cancel-all"}),
    );
    // The reader of the standard input stops at `exit`.
    client.notify("exit", Value::Null);
    assert!(!client.child.wait().unwrap().success());
    client.reader.take().unwrap().join().unwrap();
    let stderr = client.stderr.take().unwrap().join().unwrap();
    assert!(
        stderr.contains("unexpected message during shutdown"),
        "{stderr}"
    );
}

#[test]
fn names_other_than_true_leave_the_client_as_one_that_names_nothing() {
    for names in [
        json!(true),
        json!([]),
        json!({"showTranslation": "true", "openSettings": 1, "themeIcons": null}),
        json!({"showTranslation": false, "unknown": true}),
        json!({"choose": "true", "openSettings": null}),
    ] {
        let uri = "file:///unnamed.rs";
        let mock = json!({"provider": {"name": "mock"}});
        let mut client = named_client(&[], names.clone(), true, mock);
        client.open(uri, "rust", COMMENT_DOCUMENT, 1);
        let range = range_for(COMMENT_DOCUMENT, COMMENT);
        assert_preview(
            &client.hover(uri, range["start"].clone()),
            COMMENT,
            COMMENT_JA,
            &range,
        );
        let found = lenses(&mut client, uri);
        client
            .call("workspace/executeCommand", found[0]["command"].clone())
            .unwrap();
        assert_eq!(answer_card(&mut client, None), (3, COMMENT_JA.to_owned()));
        choose_in_menu(
            &mut client,
            &found[1]["command"],
            "Automatic translation: On  \n(comment Hover and automatic selection translation)",
            [
                "Turn off automatic translation",
                "Open Zed settings file",
                "Delete translations of this document",
                "Delete all cached translations",
            ],
            "Turn off automatic translation",
        );
        client.finish(true);
    }
}

#[test]
fn a_jsx_file_that_vs_code_sends_as_javascriptreact_follows_the_javascript_settings() {
    let uri = "file:///comment.jsx";
    let document = sample!("comment.jsx");
    let comment = "// Retry only if the remote service\n// reports a temporary failure.";
    let range = range_for(document, comment);
    let mut client = Client::new(&[]);
    client.open(uri, "javascriptreact", document, 1);
    assert_preview(
        &client.hover(uri, range["start"].clone()),
        comment,
        COMMENT_JA,
        &range,
    );
    client.finish(true);
    let features = json!({"features": {"languages": {"javascript": {"comment_hover": false}}}});
    let mut client = Client::configured(&[], false, false, features);
    client.open(uri, "javascriptreact", document, 1);
    assert!(client.hover(uri, range["start"].clone()).is_null());
    client.finish(true);
}

#[test]
fn a_proto_file_that_vs_code_sends_as_proto3_translates_its_comments_and_follows_proto_settings() {
    let uri = "file:///comment.proto";
    let document = sample!("comment.proto");
    let comment = "// Retry only if the remote service\n  // reports a temporary failure.";
    let range = range_for(document, comment);
    let mut client = Client::new(&[]);
    client.open(uri, "proto3", document, 1);
    assert_preview(
        &client.hover(uri, range["start"].clone()),
        comment,
        COMMENT_JA,
        &range,
    );
    client.finish(true);
    let features = json!({"features": {"languages": {"proto": {"comment_hover": false}}}});
    let mut client = Client::configured(&[], false, false, features);
    client.open(uri, "proto3", document, 1);
    assert!(client.hover(uri, range["start"].clone()).is_null());
    client.finish(true);
}

#[test]
fn icon_names_of_a_translation_show_as_written_only_where_the_client_draws_icons() {
    let uri = "file:///icons.rs";
    let document = sample!("icons.rs");
    let comment =
        "/// Press $(sync) to refresh the view.\n/// The `$(file)` button opens the file.";
    let translation =
        "$(sync) を押すと、ビューを更新する。\n`$(file)` のボタンは、そのファイルを開く。";
    let range = range_for(document, comment);
    let first_line = translation.lines().next().unwrap();

    let mock = json!({"provider": {"name": "mock"}, "hover": {"header": true}});
    let mut client = named_client(&[], every_name(), false, mock);
    client.open(uri, "rust", document, 1);
    let hover = client.hover(uri, range["start"].clone());
    let body = hover["contents"]["value"]
        .as_str()
        .unwrap()
        .strip_prefix("$(globe) Translation LSP\n\nMock translation (fixed sample)\n\n---\n\n")
        .unwrap_or_else(|| panic!("{hover}"))
        .to_owned();
    assert!(!body.contains("$(") && !body.contains("$\\("), "{body:?}");
    // The code span keeps its text, which shows without the backticks.
    assert_eq!(
        shown(&body.replace('\u{2060}', "")).0.trim_end(),
        translation.replace('`', "")
    );
    let found = lenses(&mut client, uri);
    assert_eq!(
        lens_titles(&found),
        ["\\$(sync) を押すと、ビューを更新する。", "Settings"]
    );
    client
        .call("workspace/executeCommand", found[0]["command"].clone())
        .unwrap();
    let handed = client.translation();
    assert_eq!(handed["markdown"], body);
    assert_eq!(handed["text"], translation);
    assert_eq!(handed["version"], 1);
    client.finish(true);

    // A client that draws no icons gets the translation as before.
    let mut client = lens_client(&[], "file:///lens.rs", false);
    client.open(uri, "rust", document, 1);
    let hover = client.hover(uri, range["start"].clone());
    let value = hover["contents"]["value"].as_str().unwrap();
    assert!(
        !value.contains('\u{2060}') && shown(value).0.trim_end() == translation.replace('`', ""),
        "{value}"
    );
    assert_eq!(lens_titles(&lenses(&mut client, uri))[0], first_line);
    client.finish(true);
}

const SYMBOL_DOCUMENT: &str = sample!("symbol-hover.ts");
/// What VS Code shows for `retryLimit` of `symbol-hover.ts`: its signature
/// and its description, whose link to a name runs a command.
const SIGNATURE: &str = "\n```typescript\nfunction retryLimit(failures: number): number\n```\n";
const DESCRIPTION: &str = "Returns how often a **request** is sent again.\n\nSee [the guide](https://example.com/retry), or use [withoutDescription](command:_typescript.openJsDocLink?%5B%7B%22file%22%3A%22%2Fhome%2Fme%2Fproject%2Fa.ts%22%7D%5D) instead.\n\n*@param* `failures` — The failures so far.  \n\n*@example*  \n```ts\nretryLimit(2); // 3\n```";
const DESCRIPTION_JA: &str = "**要求** を送り直す回数を返す。\n\n[ガイド](https://example.com/retry)を参照するか、代わりに withoutDescription を使う。\n\n*@param* `failures` — これまでの失敗の回数。\n\n*@example*\n\n```ts\nretryLimit(2); // 3\n```";
const WAITING: &str = "A request that waits to be sent.";
const WAITING_JA: &str = "送られるのを待つ要求。";
const ADDRESS: &str = "The address that the request is sent to.";
const ADDRESS_JA: &str = "要求を送る先のアドレス。";
const SYMBOL_URI: &str = "file:///symbol-hover.ts";
/// The name of `retryLimit` in its call, and where nothing is named.
const NAME: (u32, u32) = (2, 16);
const OTHER_NAME: (u32, u32) = (2, 18);

/// The place that symbol Hover asks about.
fn symbol_place(version: i32, (line, character): (u32, u32)) -> Value {
    json!({
        "textDocument": {"uri": SYMBOL_URI, "version": version},
        "position": {"line": line, "character": character}
    })
}

fn symbol_request(version: i32, place: (u32, u32), contents: &[&str]) -> Value {
    let mut params = symbol_place(version, place);
    params["contents"] = json!(contents);
    params
}

/// A client of VS Code with `symbol-hover.ts` open, whose server tells each
/// request that it sends.
fn symbol_client(args: &[&str], mut options: Value) -> Client {
    options["provider"] = json!({"name": "mock"});
    let args: Vec<_> = ["--mock-log-requests"]
        .iter()
        .chain(args)
        .copied()
        .collect();
    let mut client = named_client(&args, every_name(), false, options);
    client.open(SYMBOL_URI, "typescript", SYMBOL_DOCUMENT, 1);
    client
}

impl Client {
    /// Asks for the translation of `contents` at `place`, without waiting.
    fn request_symbol(&mut self, place: (u32, u32), contents: &[&str]) -> RequestId {
        self.request(
            "translation-lsp/translateHover",
            symbol_request(1, place, contents),
        )
    }

    fn symbol(&mut self, place: (u32, u32), contents: &[&str]) -> Value {
        let id = self.request_symbol(place, contents);
        self.receive(id, TIMEOUT).unwrap()
    }

    fn proceeds(&mut self, version: i32, place: (u32, u32)) -> bool {
        let prepared = self
            .call("translation-lsp/prepareHover", symbol_place(version, place))
            .unwrap();
        assert_eq!(prepared.as_object().unwrap().len(), 1);
        prepared["proceed"].as_bool().unwrap()
    }

    /// Waits until the server has taken what was sent before.
    fn settle(&mut self) {
        self.call(
            "textDocument/codeLens",
            json!({"textDocument": {"uri": "file:///none"}}),
        )
        .unwrap();
    }

    /// Ends the server, and gives how many texts it sent.
    fn finish_counting(mut self) -> usize {
        let stderr = self.finish(false);
        let lines: Vec<_> = stderr.lines().collect();
        assert!(
            lines
                .iter()
                .all(|line| *line == "translation-lsp: mock request"),
            "{stderr}"
        );
        lines.len()
    }
}

/// The Hover of `translations`, as VS Code shows it.
fn symbol_hover(translations: &[&str]) -> Value {
    json!({
        "contents": {
            "kind": "markdown",
            "value": translations.join("\n\n")
        }
    })
}

#[test]
fn the_server_tells_that_it_translates_hovers_and_tells_zed_nothing_else_new() {
    for names in [json!({}), every_name()] {
        let mut client = Client::spawn(&[], false, false);
        client.named = names.clone();
        let initialized = client
            .call(
                "initialize",
                json!({
                    "initializationOptions": {
                        "provider": {"name": "mock"},
                        "features": {"symbol_hover": false}
                    },
                    "capabilities": {"experimental": {"translationLsp": names}}
                }),
            )
            .unwrap();
        client.notify("initialized", json!({}));
        let capabilities = initialized["capabilities"].as_object().unwrap();
        assert_eq!(
            capabilities["experimental"],
            json!({"translationLsp": {"translateHover": true}})
        );
        let mut keys: Vec<_> = capabilities.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            [
                "codeActionProvider",
                "codeLensProvider",
                "executeCommandProvider",
                "experimental",
                "hoverProvider",
                "positionEncoding",
                "textDocumentSync"
            ]
        );
        client.finish(true);
    }
}

#[test]
fn a_description_is_sent_once_and_shown_as_markdown_without_a_range() {
    let mut client = symbol_client(&[], json!({}));
    assert!(client.proceeds(1, NAME));
    let shown = client.symbol(NAME, &[SIGNATURE, DESCRIPTION, ""]);
    assert_eq!(shown, symbol_hover(&[DESCRIPTION_JA]));
    // The name elsewhere, and the same name again, are answered without a
    // request.
    for place in [OTHER_NAME, NAME] {
        assert_eq!(client.symbol(place, &[DESCRIPTION]), shown);
    }
    // A content without text is not sent.
    assert!(client.symbol(NAME, &[SIGNATURE, ""]).is_null());
    assert!(client.symbol(NAME, &[]).is_null());
    assert_eq!(client.finish_counting(), 1);
}

#[test]
fn symbol_hover_shows_one_header_for_two_translations() {
    let mut client = symbol_client(&[], json!({"hover": {"header": true}}));
    let shown = client.symbol(NAME, &[WAITING, ADDRESS]);
    assert_eq!(
        shown["contents"]["value"],
        format!(
            "$(globe) Translation LSP\n\nMock translation (fixed sample)\n\n---\n\n{WAITING_JA}\n\n{ADDRESS_JA}"
        )
    );
    assert_eq!(client.finish_counting(), 2);
}

#[test]
fn symbol_hover_settings_choose_the_header_and_the_format() {
    let options = json!({"hover": {"header": false, "format": "text"}});
    let mut client = symbol_client(&[], options);
    let shown = client.symbol(NAME, &[WAITING]);
    let text = shown["contents"]["value"].as_str().unwrap();
    assert!(text.starts_with("```"), "{text}");
    assert!(text.contains(WAITING_JA), "{text}");
    assert_eq!(client.finish_counting(), 1);
}

#[test]
fn a_description_in_progress_is_joined_from_another_place() {
    let mut client = symbol_client(&["--mock-delay-ms", "300"], json!({}));
    let first = client.request_symbol(NAME, &[DESCRIPTION]);
    let second = client.request_symbol(OTHER_NAME, &[SIGNATURE, DESCRIPTION]);
    // Either answers alone.
    client.notify("$/cancelRequest", json!({"id": first}));
    assert!(client.receive(first, TIMEOUT).unwrap().is_null());
    assert_eq!(
        client.receive(second, TIMEOUT).unwrap(),
        symbol_hover(&[DESCRIPTION_JA])
    );
    assert_eq!(client.finish_counting(), 1);
}

#[test]
fn contents_are_translated_alone_and_shown_in_the_order_they_came() {
    let mut client = symbol_client(&[], json!({}));
    assert_eq!(
        client.symbol(NAME, &[WAITING, ADDRESS]),
        symbol_hover(&[WAITING_JA, ADDRESS_JA])
    );
    // In another order, nothing is sent.
    assert_eq!(
        client.symbol(NAME, &[ADDRESS, SIGNATURE, WAITING]),
        symbol_hover(&[ADDRESS_JA, WAITING_JA])
    );
    assert_eq!(client.finish_counting(), 2);
}

#[test]
fn a_content_that_failed_shows_nothing_and_is_not_sent_again_at_once() {
    let mut client = symbol_client(&[], json!({}));
    let unknown = "A text that the mock provider fails on.";
    for _ in 0..3 {
        assert!(client.symbol(NAME, &[WAITING, unknown]).is_null());
    }
    // The failure shows nowhere, and the content that succeeded is kept.
    assert!(client.notifications.is_empty());
    assert_eq!(client.symbol(NAME, &[WAITING]), symbol_hover(&[WAITING_JA]));
    assert_eq!(client.finish_counting(), 2);
}

#[test]
fn contents_in_the_target_language_show_nothing() {
    let mut client = symbol_client(&["--mock-same-language"], json!({}));
    for _ in 0..2 {
        assert!(client.symbol(NAME, &[WAITING, ADDRESS]).is_null());
    }
    assert_eq!(client.finish_counting(), 2);
}

#[test]
fn a_canceled_request_ends_only_what_was_not_sent() {
    let options = json!({"translation_limits": {"work": {"concurrent": 1}}});
    let mut client = symbol_client(&["--mock-delay-ms", "300"], options);
    let sent = client.request_symbol(NAME, &[WAITING]);
    let queued = client.request_symbol(NAME, &[ADDRESS]);
    for id in [queued, sent] {
        client.notify("$/cancelRequest", json!({"id": id}));
        assert!(client.receive(id, TIMEOUT).unwrap().is_null());
    }
    // What was sent goes on, and is kept.
    for _ in 0..2 {
        assert_eq!(client.symbol(NAME, &[WAITING]), symbol_hover(&[WAITING_JA]));
    }
    assert_eq!(client.finish_counting(), 1);
}

#[test]
fn an_edit_refuses_who_waits_and_keeps_what_was_sent() {
    let mut client = symbol_client(&["--mock-delay-ms", "300"], json!({}));
    let waiting = client.request_symbol(NAME, &[WAITING]);
    let text = format!("// New.\n{SYMBOL_DOCUMENT}");
    client.change(SYMBOL_URI, 2, json!([{"text": text}]));
    assert!(client.receive(waiting, TIMEOUT).unwrap().is_null());
    assert!(
        client.symbol(NAME, &[WAITING]).is_null(),
        "An older version"
    );
    let shown = client
        .call(
            "translation-lsp/translateHover",
            symbol_request(2, (3, 16), &[WAITING]),
        )
        .unwrap();
    assert_eq!(shown, symbol_hover(&[WAITING_JA]));
    let closed = client.request(
        "translation-lsp/translateHover",
        symbol_request(2, (3, 16), &[ADDRESS]),
    );
    client.close(SYMBOL_URI);
    assert!(client.receive(closed, TIMEOUT).unwrap().is_null());
    assert!(!client.proceeds(2, NAME));
    client.open(SYMBOL_URI, "typescript", SYMBOL_DOCUMENT, 1);
    assert_eq!(client.symbol(NAME, &[ADDRESS]), symbol_hover(&[ADDRESS_JA]));
    assert_eq!(client.finish_counting(), 2);
}

/// Who waits is answered at the edit, long before the translation ends.
#[test]
fn an_edit_or_a_close_answers_who_waits_at_once() {
    let mut client = symbol_client(&["--mock-delay-ms", "20000"], json!({}));
    let waiting = client.request_symbol(NAME, &[WAITING]);
    let text = format!("{SYMBOL_DOCUMENT}\n");
    client.change(SYMBOL_URI, 2, json!([{"text": text}]));
    assert!(client.receive(waiting, TIMEOUT).unwrap().is_null());
    let waiting = client.request(
        "translation-lsp/translateHover",
        symbol_request(2, NAME, &[WAITING]),
    );
    client.close(SYMBOL_URI);
    assert!(client.receive(waiting, TIMEOUT).unwrap().is_null());
    // The second joined what the first sent, which went on.
    assert_eq!(client.finish_counting(), 1);
}

#[test]
fn a_hover_past_its_deadline_shows_nothing_and_its_text_pauses() {
    let args = ["--mock-delay-ms", "5000", "--mock-timeout-ms", "200"];
    let mut client = symbol_client(&args, json!({}));
    for _ in 0..3 {
        assert!(client.symbol(NAME, &[WAITING]).is_null());
    }
    assert_eq!(client.finish_counting(), 1);
}

/// Asserts that neither request lets a Hover at the place go on.
fn assert_refused(client: &mut Client, uri: &str, version: i32, place: (u32, u32)) {
    let mut params = symbol_request(version, place, &[WAITING]);
    params["textDocument"]["uri"] = json!(uri);
    let prepared = client
        .call("translation-lsp/prepareHover", params.clone())
        .unwrap();
    assert_eq!(prepared, json!({"proceed": false}));
    let translated = client
        .call("translation-lsp/translateHover", params)
        .unwrap();
    assert!(translated.is_null(), "{translated}");
}

#[test]
fn hovers_that_may_not_be_translated_are_told_so_and_show_nothing() {
    for features in [
        json!({"symbol_hover": false}),
        json!({"languages": {"typescript": {"symbol_hover": false}}}),
        json!({"symbol_hover": false, "languages": {"rust": {"symbol_hover": true}}}),
    ] {
        let mut client = symbol_client(&[], json!({"features": features}));
        assert_refused(&mut client, SYMBOL_URI, 1, NAME);
        assert_eq!(client.finish_counting(), 0);
    }
    for features in [
        json!({"comment_hover": false}),
        json!({"symbol_hover": false, "languages": {"typescript": {"symbol_hover": true}}}),
    ] {
        let mut client = symbol_client(&[], json!({"features": features}));
        assert!(client.proceeds(1, NAME));
        // A comment is up to comment Hover, whether or not that is on.
        assert_refused(&mut client, SYMBOL_URI, 1, (0, 5));
        assert_refused(&mut client, SYMBOL_URI, 1, (7, 12));
        assert_eq!(client.finish_counting(), 0);
    }

    let mut client = symbol_client(&[], json!({}));
    assert_refused(&mut client, SYMBOL_URI, 2, NAME);
    assert_refused(&mut client, SYMBOL_URI, 0, NAME);
    assert_refused(&mut client, SYMBOL_URI, 1, (1000, 0));
    assert_refused(&mut client, "file:///unknown.ts", 1, NAME);
    for (uri, language) in [
        ("file:///symbol.md", "markdown"),
        ("file:///symbol.txt", "plaintext"),
        ("file:///symbol.other", "unregistered"),
    ] {
        client.open(uri, language, SYMBOL_DOCUMENT, 1);
        assert_refused(&mut client, uri, 1, NAME);
    }
    for automatic in ["off", "on"] {
        let command = format!("translation-lsp.turn-{automatic}-automatic-translation");
        client
            .call("workspace/executeCommand", json!({"command": command}))
            .unwrap();
        if automatic == "off" {
            assert_refused(&mut client, SYMBOL_URI, 1, NAME);
        }
    }
    assert!(client.proceeds(1, NAME));
    assert_eq!(client.finish_counting(), 0);

    let mut client = named_client(&[], every_name(), false, json!({}));
    let prompt = client.prompt();
    client.send(Response::new_ok(prompt.id, Value::Null).into());
    client.open(SYMBOL_URI, "typescript", SYMBOL_DOCUMENT, 1);
    assert_refused(&mut client, SYMBOL_URI, 1, NAME);
    client.finish(true);
}

#[test]
fn only_requests_of_another_shape_are_errors() {
    let mut client = symbol_client(&[], json!({}));
    for (method, params) in [
        ("translation-lsp/prepareHover", Value::Null),
        (
            "translation-lsp/prepareHover",
            json!({"position": {"line": 0, "character": 0}}),
        ),
        ("translation-lsp/translateHover", symbol_place(1, NAME)),
        (
            "translation-lsp/translateHover",
            json!({
                "textDocument": {"uri": SYMBOL_URI, "version": 1},
                "position": {"line": 2, "character": 16},
                "contents": "secret contents"
            }),
        ),
    ] {
        let error = client.call(method, params).unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidParams as i32);
        assert_eq!(error.message, "Invalid request parameters");
    }
    // More than one Hover translates.
    let long = format!("{WAITING} {}", "a".repeat(256 * 1024));
    assert!(client.symbol(NAME, &[&long]).is_null());
    assert!(client.symbol(NAME, &[WAITING; 17]).is_null());
    let over_input = "word ".repeat(4 * 1024);
    assert!(client.symbol(NAME, &[WAITING, &over_input]).is_null());
    assert_eq!(client.finish_counting(), 0);
}

#[test]
fn concurrent_symbol_and_comment_hover_requests_all_receive_their_translations() {
    let options = json!({"translation_limits": {"work": {"concurrent": 1}}});
    let mut client = symbol_client(&["--mock-delay-ms", "300"], options);
    let first = client.request_symbol(NAME, &[WAITING]);
    let second = client.request_symbol(NAME, &[ADDRESS]);
    let third = client.request_symbol(NAME, &[DESCRIPTION]);
    let comment = client.hover(SYMBOL_URI, json!({"line": 0, "character": 5}));
    assert_eq!(
        comment["range"],
        range_for(SYMBOL_DOCUMENT, COMMENT.replace("\n    ", "\n").as_str())
    );
    for (id, shown) in [
        (first, WAITING_JA),
        (second, ADDRESS_JA),
        (third, DESCRIPTION_JA),
    ] {
        assert_eq!(client.receive(id, TIMEOUT).unwrap(), symbol_hover(&[shown]));
    }
    assert_eq!(client.finish_counting(), 4);
}

#[test]
fn a_hover_with_more_contents_than_places_shows_them_on_the_first_request() {
    for options in [
        json!({}),
        json!({"translation_limits": {"work": {"automatic": 2}, "cache": {"entries": 1}}}),
    ] {
        let mut client = symbol_client(&[], options);
        let contents = [WAITING, ADDRESS, DESCRIPTION];
        assert_eq!(
            client.symbol(NAME, &contents),
            symbol_hover(&[WAITING_JA, ADDRESS_JA, DESCRIPTION_JA])
        );
        assert_eq!(client.finish_counting(), 3);
    }
}

#[test]
fn a_comment_can_start_while_a_symbol_waits_for_its_remaining_passages() {
    let options = json!({"translation_limits": {"work": {"automatic": 2, "concurrent": 2}}});
    let mut client = symbol_client(&["--mock-delay-ms", "300"], options);
    let symbol = client.request_symbol(NAME, &[WAITING, ADDRESS, DESCRIPTION]);
    let comment = client.hover(SYMBOL_URI, json!({"line": 0, "character": 5}));
    assert!(comment.get("range").is_some());
    assert!(!client.replies.contains_key(&symbol));
    let shown = client.receive(symbol, TIMEOUT).unwrap();
    assert_eq!(
        shown,
        symbol_hover(&[WAITING_JA, ADDRESS_JA, DESCRIPTION_JA])
    );
    assert_eq!(client.finish_counting(), 4);
}

#[test]
fn a_failure_of_the_first_of_three_symbol_passages_sends_nothing_else() {
    let options = json!({"translation_limits": {"work": {"concurrent": 1, "automatic": 2}}});
    let mut client = symbol_client(&[], options);
    assert!(
        client
            .symbol(NAME, &["Unknown description.", WAITING, ADDRESS])
            .is_null()
    );
    assert_eq!(client.finish_counting(), 1);
}

#[test]
fn symbol_hover_work_shows_nowhere_and_ends_with_every_other() {
    let args = ["--mock-log-requests", "--mock-delay-ms", "20000"];
    let mut client = Client::with_activity(&args, true, true);
    client.open(SYMBOL_URI, "typescript", SYMBOL_DOCUMENT, 1);
    client.settle();
    client.statuses.clear();
    let cancel_all = json!({"command": "translation-lsp.cancel-all", "arguments": []});
    let turn_off = json!({"command": "translation-lsp.turn-off-automatic-translation"});
    for stop in [cancel_all, turn_off] {
        let symbol = client.request_symbol(NAME, &[WAITING]);
        let titles: Vec<_> = lenses(&mut client, SYMBOL_URI)
            .iter()
            .map(|lens| lens["command"]["title"].as_str().unwrap().to_owned())
            .collect();
        assert!(
            titles
                .iter()
                .all(|title| title == "Translate" || title == "Settings")
        );
        let place = json!({"line": NAME.0, "character": NAME.1});
        let empty = json!({"start": place, "end": place});
        assert_eq!(client.actions(SYMBOL_URI, empty), json!([]));
        assert!(client.hover(SYMBOL_URI, place).is_null());
        assert!(client.creates.is_empty() && client.progress.is_empty());
        assert!(client.statuses.is_empty(), "{:?}", client.statuses);
        assert!(!client.replies.contains_key(&symbol));

        let id = client.execute(stop);
        assert!(client.receive(symbol, TIMEOUT).unwrap().is_null());
        assert!(client.receive(id, TIMEOUT).unwrap().is_null());
    }
    assert_refused(&mut client, SYMBOL_URI, 1, NAME);
    let stderr = client.finish(false);
    assert_eq!(stderr, "translation-lsp: mock request\n".repeat(2));
}

#[test]
fn a_symbol_hover_in_progress_ends_with_the_server() {
    let mut client = symbol_client(&["--mock-delay-ms", "20000"], json!({}));
    let symbol = client.request_symbol(NAME, &[WAITING]);
    client.settle();
    assert!(client.call("shutdown", Value::Null).unwrap().is_null());
    assert!(client.receive(symbol, TIMEOUT).unwrap().is_null());
    client.finish_exit(false);
}

#[cfg(not(windows))]
#[test]
fn deleting_every_translation_forgets_descriptions_and_deleting_those_of_a_document_does_not() {
    let mut client = symbol_client(&[], json!({}));
    let shown = symbol_hover(&[WAITING_JA]);
    assert_eq!(client.symbol(NAME, &[WAITING]), shown);
    client
        .call(
            "workspace/executeCommand",
            json!({
                "command": "translation-lsp.delete-document-translations",
                "arguments": [SYMBOL_URI]
            }),
        )
        .unwrap();
    assert_eq!(client.symbol(NAME, &[WAITING]), shown);

    // The menu offers to delete what only symbol Hover kept, and nothing of
    // the document.
    let menu = lenses(&mut client, SYMBOL_URI)
        .iter()
        .map(|lens| lens["command"].clone())
        .find(|command| command["title"] == "Settings")
        .unwrap();
    let id = client.execute(menu);
    let choices = client.choice();
    assert!(client.receive(id, TIMEOUT).unwrap().is_null());
    let titles: Vec<_> = choices.params["choices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|choice| choice["title"].as_str().unwrap())
        .collect();
    assert_eq!(
        titles,
        [
            "Turn off automatic translation",
            "Open settings",
            "Delete all cached translations"
        ]
    );
    client.send(Response::new_ok(choices.id, json!({"id": "2"})).into());
    let confirm = client.choice();
    client.send(Response::new_ok(confirm.id, json!({"id": "0"})).into());
    assert_eq!(client.symbol(NAME, &[WAITING]), shown);
    assert_eq!(client.finish_counting(), 2);
}

#[test]
fn descriptions_and_comments_do_not_drop_each_other() {
    let options = json!({"translation_limits": {"cache": {"entries": 1}}});
    let mut client = symbol_client(&[], options);
    let comment = json!({"line": 0, "character": 5});
    let translated = client.hover(SYMBOL_URI, comment.clone());
    assert!(!translated.is_null());
    for (text, shown) in [(WAITING, WAITING_JA), (ADDRESS, ADDRESS_JA)] {
        assert_eq!(client.symbol(NAME, &[text]), symbol_hover(&[shown]));
    }
    // After an edit, only what was sent finds the translation of the comment.
    let text = format!("{SYMBOL_DOCUMENT}\n");
    client.change(SYMBOL_URI, 2, json!([{"text": text}]));
    assert_eq!(client.hover(SYMBOL_URI, comment), translated);
    assert_eq!(client.finish_counting(), 3);
}

/// With `disk_cache`, a server started again shows a description it
/// translated before without a request.
#[cfg(not(windows))]
#[test]
fn disk_cache_answers_symbol_hover_after_a_restart_without_a_request() {
    let home = Home::new();
    let options = json!({"disk_cache": {"enabled": true}});
    let mut shown = Vec::new();
    for count in [1, 0] {
        let mut client = Client::configured_in(
            &["--mock-log-requests"],
            false,
            false,
            options.clone(),
            false,
            home.clone(),
        );
        client.open(SYMBOL_URI, "typescript", SYMBOL_DOCUMENT, 1);
        shown.push(client.symbol(NAME, &[WAITING]));
        assert_eq!(client.finish_counting(), count);
    }
    assert!(!shown[0].is_null());
    assert_eq!(shown[0], shown[1]);
}

/// A request after `shutdown` ends the server with an error that names the
/// request, without what it holds.
#[test]
fn a_hover_after_shutdown_leaves_no_contents_in_the_error() {
    let mut client = symbol_client(&[], json!({}));
    assert!(client.call("shutdown", Value::Null).unwrap().is_null());
    client.request_symbol(NAME, &["Secret contents."]);
    // The reader of the standard input stops at `exit`.
    client.notify("exit", Value::Null);
    assert!(!client.child.wait().unwrap().success());
    client.reader.take().unwrap().join().unwrap();
    let stderr = client.stderr.take().unwrap().join().unwrap();
    assert!(
        stderr
            .contains("unexpected message during shutdown: request translation-lsp/translateHover"),
        "{stderr}"
    );
    assert!(
        !stderr.contains("Secret") && !stderr.contains("symbol-hover.ts"),
        "{stderr}"
    );
}

#[test]
fn a_request_before_initialize_leaves_no_contents_in_the_response() {
    let mut client = Client::spawn(&[], false, false);
    let id = client.request_symbol(NAME, &["Synthetic private hover contents."]);
    let error = client.receive(id.clone(), TIMEOUT).unwrap_err();
    assert_eq!(error.code, ErrorCode::ServerNotInitialized as i32);
    assert!(error.message.contains("translation-lsp/translateHover"));
    assert!(error.message.contains(&id.to_string()));
    assert!(!error.message.contains("Synthetic private"));
    assert!(!error.message.contains("symbol-hover.ts"));
    client
        .call(
            "initialize",
            json!({"capabilities": {}, "initializationOptions": {"provider": {"name": "mock"}}}),
        )
        .unwrap();
    client.notify("initialized", json!({}));
    client.finish(true);
}

#[test]
fn a_request_before_initialized_leaves_no_contents_in_stderr() {
    let mut client = Client::spawn(&[], false, false);
    client
        .call(
            "initialize",
            json!({"capabilities": {}, "initializationOptions": {"provider": {"name": "mock"}}}),
        )
        .unwrap();
    let id = client.request_symbol(NAME, &["Synthetic private hover contents."]);
    client.notify("exit", Value::Null);
    assert!(!client.child.wait().unwrap().success());
    client.reader.take().unwrap().join().unwrap();
    let stderr = client.stderr.take().unwrap().join().unwrap();
    assert!(stderr.contains("translation-lsp/translateHover"));
    assert!(stderr.contains(&id.to_string()));
    assert!(!stderr.contains("Synthetic private"));
    assert!(!stderr.contains("symbol-hover.ts"));
}
