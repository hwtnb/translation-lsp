# Repository guidance

These instructions apply to the entire repository. Paths and commands below are
relative to the repository root.

## Project layout

- `zed-extension`: Zed's WASM extension bridge and `extension.toml` manifest.
  Select this directory when using **Install Dev Extension**.
- `vscode-extension`: the VS Code extension (TypeScript, npm), a client of the
  same server. `src/symbolHover.ts` collects what the other extensions show in
  Hover for symbol Hover. Its settings table and the languages it starts the
  server for are checked by the server's tests. Each release package of it holds the
  server of one release target; `xtask` makes the packages from the release
  archives, and `.github/workflows/publish-vscode.yml` publishes them.
- `crates/translation-lsp`: native language server. `src/config.rs` owns settings;
  `src/lsp/` owns requests, scheduling, previews, and activity;
  `src/providers/` owns translation providers and authentication;
  `src/text/` owns comment extraction, Markdown input eligibility, and what is
  sent of the Hovers of other extensions (`text/description.rs`);
  `src/store.rs` owns the translations kept by what was sent, in memory and
  with `disk_cache` on disk;
  `src/language.rs` names the languages that `extension.toml` registers and maps
  editor language IDs that differ from them. Run with
  `anthropic-key` or `deepl-key`, or with `api-key` and the address of a service,
  the same executable asks for an API key in a terminal and saves it instead of
  serving an editor.
- `crates/translation-lsp/tests/stdio.rs`: integration tests for the LSP protocol.
- `crates/translation-lsp/tests/key_command.rs`: integration tests for the
  `anthropic-key`, `deepl-key`, and `api-key` commands on a pseudo-terminal, for
  macOS and Linux.
- `xtask`: development-only packaging of the server and the VS Code extension,
  license collection, artifact checks, and native server benchmarks (`bench`).
- `README.md` and `docs/`: canonical English usage and development documentation.
  `README.md` is the entry point; `docs/` holds the details. `README.ja.md` and
  `docs/ja/` provide the Japanese version under the same file names. Consult the
  relevant page for settings, installation, supported behavior, or dependency
  compatibility.

## Engineering conventions

- Use Rust Edition 2024 and workspace resolver 3. Prioritize dependency updates
  over preserving an older minimum Rust version. Raise the affected manifest
  requirements and update the affected pages in both languages when dependencies
  require newer Rust; verify the resulting build compatibility.
- The WASM bridge also needs to build with the Zed registry's compiler (currently
  Rust 1.90). Keep that check in CI; reconsider registry compatibility explicitly
  when a bridge dependency requires a newer compiler. Do not declare
  `rust-version` for the bridge: Cargo would then select dependency versions
  that suit that compiler for the whole workspace, the native server included.
- Use named module files with matching subdirectories, such as `providers.rs`
  and `providers/chatgpt.rs`. Do not introduce `mod.rs` files.
- Do not write `unsafe` code. The workspace lint `unsafe_code` denies it in
  every crate. Where a task cannot be done without it, report that before
  writing it. An accepted exception is allowed at the item that needs it, with
  `#[allow(unsafe_code, reason = "…")]`, and each `unsafe` block states what it
  relies on. The only exception is the terminal setup and control in
  `crates/translation-lsp/tests/key_command.rs`.
- Keep providers replaceable through `TranslationProvider` and generic static
  dispatch. Put provider-specific behavior under `src/providers/`.
- Target Windows, macOS, and Linux. Document OS-specific prerequisites and paths;
  use OS-neutral editor action names in shared instructions. Keep all three
  platforms in CI, and distinguish build checks from actual editor verification
  in Zed and VS Code.
- Write a comment that says what an item is or does, such as a function, type,
  field, variant, or constant, as a doc comment (`///`, or `//!` for a module).
  Keep `//` for reasons about particular lines and for a comment that covers
  several items, such as the `cfg` variants of one item.
- Follow `.editorconfig` and rustfmt. Keep the server's menus, CodeLenses, and
  messages in English regardless of the translation target language. Localize
  the VS Code extension's own UI in English and Japanese using the VS Code
  display language. Update the affected pages in both languages for user-facing
  changes. In Japanese prose, put no space between ordinary English words and
  Japanese text, put one ASCII space between inline code (including linked
  inline code) and adjacent Japanese characters (none next to Japanese
  punctuation or brackets), and write a katakana long vowel (`ー`) on words
  ending in `-er`, `-or`, or `-ar`, and none on words ending in `-y` except
  established forms such as `ポリシー` (e.g., `エディター`, `ブラウザー`,
  `コンパイラー`; `メモリ`, `ディレクトリ`, `ライブラリ`, `クエリ`).
- Use `major.minor` Cargo compatibility ranges and track `Cargo.lock`. Any exact
  pin needs a documented compatibility reason. Keep Oxc crates on the same release
  line; consult the Unicode compatibility note in `docs/development/README.md`
  before lexer updates.
- When updating `zed_extension_api`, verify the intended Zed host supports that
  API version as well as checking the WASM build.

## Behavior to preserve

- Translation previews leave the source document unchanged. Send the selected
  text or comment body as prose and display the completed translation directly.
  A block comment or docstring of more than one line is sent without shared
  indentation or surrounding blank lines. Multiline comments that start with
  `/*` also lose their decorative leading `*` (`text/comments.rs`).

  Symbol Hover, in VS Code only, translates what other extensions show in
  Hover (`lsp/server/symbol_hover.rs`). Each content is sent alone, as the
  Markdown that `text/description.rs` writes again from how the content reads:
  never HTML, images, link titles, link definitions, or a link other than to a
  web page. Read footnotes as ordinary CommonMark. Code blocks stay. A content
  without text besides code and links is not sent. It is never looked up or sent
  in parts. A comment that the server recognizes at the Hover position takes
  precedence. The translation shows as Markdown without a range.
  A Hover with nothing to show returns `null`.

  Except for dictionary entries and `hover.format: "text"`, Hover shows the
  translation through `lsp/preview/markdown.rs`:
  the formatting the translation means
  stays and every other character shows as written, and the translation of a
  Markdown document keeps its Markdown. Links in Hover, except in dictionary
  entries, open only URLs of the original. Prompt a model that takes
  instructions to preserve code, identifiers, URLs, and meaning.

  Do not require JSON translation segments or enforce Markdown structure or
  byte equality on the generated translation.
  Markdown parsing determines input eligibility and the formatting Hover keeps;
  it never rejects a translation. DeepL and
  Google Cloud Translation, which take no prompt, are sent the segments of
  `providers/segments.rs`, with code spans and URLs marked to stay
  untranslated; a translation that loses a mark is an error, never a partial
  result.
- A selection of up to three words and 64 characters on one line that ends no
  sentence, other than the whole document, is looked up instead
  (`text/term.rs`): the term is sent with its line, the model replies
  with the JSON fields in `providers/dictionary.rs`, and the server renders them
  as Markdown with every text escaped. Comment Hover never looks a term up, and
  neither does a provider without entries, such as DeepL or Google Cloud
  Translation.
- The server never guesses a language. Automatic translations (comment Hover,
  symbol Hover, and automatic selection) with `source_language` set to `auto` and a
  `target_language` code other than Chinese that names no script ask the model
  to start its reply with a line of the language code of each sentence and to
  write the translation after it. The server decides from the codes alone and
  shows nothing when every code is the target language, whatever follows the
  line; `claude-sonnet-5-5` and `claude-opus-5-5` of the Anthropic API are
  asked to write only the mark in `providers/prompt.rs` and stop then. DeepL
  and Google Cloud Translation give the language they detected in each segment
  (`providers/segments.rs`), which decides without their translation, so a
  lost mark does not matter there; a Chinese target or one that names a script
  must be detected in full. Such text shows nothing, and the result is kept
  like a translation but used only by automatic requests; it never removes or
  keeps out a translation. Explicit requests, dictionary lookups, a set
  `source_language`, and a target language name, Chinese code, or code that
  names a script send the prompt unchanged, and explicit requests always
  translate: one that joined an automatic request already sent sends the text
  again as an explicit request, once.

  PLaMo Translate (`providers/plamo_translate.rs`) is asked for no language
  and gives none: an automatic translation with `source_language` set to
  `auto` whose reply is the text sent, apart from surrounding whitespace,
  shows nothing, whatever the target language.
- With `document_split` enabled, a tab translation of a long text is sent in
  parts (`text/split.rs`, `lsp/server/parts.rs`), up to `parallel` requests at
  once inside its one execution slot, and opens only when every part has
  succeeded; a failed part ends it, and no part is sent after cancellation,
  expiry, or a stop. Such tab work never shares work or results by position
  with ranges.
- Never publish partial, canceled, timed-out, or stale translations, and never
  store partial, canceled, or timed-out ones. Changes to documents or
  authentication context must invalidate affected results of the cache by
  position (`lsp/preview/cache.rs`). Translations kept by what was sent
  (`store.rs`) stay across both: the key of each holds the text, the
  provider's identity, and the languages, never the document, the position,
  or the account. A retry sends and replaces the stored result. CodeLenses
  of comments that nothing overlaps look up their stored translations away
  from the request loop (`lsp/server/stored_lenses.rs`) and put them into the
  cache by position, without a request or a slot, only while the document
  is synchronized and it, the stored translations, and the authentication
  context are as the lookup started from, where nothing took their range,
  and without dropping another result.
  Only this lookup remembers missing disk files for five minutes, including
  across edits and reopening a document. It forgets them when stored
  translations change, including those of symbol Hover.
  The CodeLens commands `Show` and `LensRetry` of an older version, which Zed
  sends from a line it kept, act on their range where it is now if no edit
  since touched it (`lsp/document/history.rs`), and in code only on a whole
  comment; `LensTranslate` in code follows only the start of its range and
  translates the whole comment that starts there now. `LensOpenTab`
  translates the whole current document of the same open lifetime. Code
  Action commands keep their version check.
  Hover waiters retain independent cancellation and deadlines, including queue
  waiting time. Accepted comment Hover work survives its response cancellation or
  expiry, shares the automatic admission limit with symbol Hover and selection
  automation, and retains completed results and failure state for revisits. Accepted distinct
  ranges and explicit selection/tab translations
  survive selection changes and request cancellation. Only the immediately preceding
  overlapping automatic selection may be superseded by a stable adjustment; other
  owners keep shared work alive. Execution deadlines start at dispatch and never restart
  on joins; promotion uses the original start. Bound admission and preserve FIFO,
  except that range work may bypass a tab waiting for the tab concurrency limit.
  Release execution slots only on worker termination. Ship retained work together
  with range cancellation and per-range failure state.

  The work of symbol Hover is a passage, found by its store key and context
  (`lsp/server/scheduler/descriptions.rs`), and never joins the work of a
  range. It stays out of the cache by position, CodeLenses, Code Actions, and
  progress, so it needs no cancellation or failure state by range:
  `Cancel all translations` and turning automatic translation off end it, and
  a failed translation pauses its text for five minutes in memory. A request
  refused before sending does not pause the text.
  Keep the most recent 256 failures and prefer any stored translation. Each
  waiter keeps its completed parts and accepts the rest in arrival order as
  space opens, until its response deadline. Execute admitted work in admission
  order. A failed part ends that waiter. If a part has a remembered failure,
  finish checking for its translation on disk before sending any new passage
  needed only by that waiter.
  A passage is dropped without waiters until it is sent, and then goes on past
  cancellation and edits. An edit refuses only its waiters. It leaves one place
  of the automatic limit to the other automatic work, and its translations are
  kept in a memory of their own in `store.rs`, which deleting the translations
  of a document leaves as it is. The disk files use the same keys as comments.
- Keep blocking network work off the LSP request loop. Preserve bounded
  concurrency and credential-store locking and revision checks.
- Keep stdout exclusively for LSP messages. Do not log credentials, document
  contents, or what other extensions show in Hover, in errors and traces
  either. Hover translations stay in memory unless `disk_cache` is enabled,
  which also writes completed translations to files named by their key
  (`store/disk.rs`). Never write the text sent or the lines around it; a
  dictionary entry holds its word and example sentence, and a translation
  holds what was left untranslated, such as code and identifiers. Explicit
  document previews may write completed translations to temporary files for
  standard editor viewing; remove those files on server exit and preserve
  user-created Save As copies.
  Deleting cached results leaves open translation tabs and accepted work in place.
- HTTP/OIDC tests use local fixtures and synthetic credentials. Generate test
  signing keys in memory rather than committing real or fixed private keys.

## Verification

For Rust changes, run from the repository root:

```sh
cargo fmt --all --check
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
```

Use `--workspace`: the default workspace member is only the WASM extension, so
plain `cargo test` does not cover the language server.

Build the affected deliverable; build both after dependency updates:

```sh
cargo build -p translation-lsp --release --locked
cargo build -p translation-lsp-extension --target wasm32-wasip2 --release --locked
```

The WASM build requires the `wasm32-wasip2` Rust target. For changes under
`vscode-extension`, run from `vscode-extension`:

```sh
npm run check
npm run lint
npm run format:check
npm run test
npm run package
```

For documentation-only changes, check referenced paths and commands and run
`git diff --check`.

Verify changed behavior with focused tests. For UI changes, inspect the actual
Zed and VS Code interactions when available. Report unit tests, stdio tests,
WASM builds, VS Code checks, Zed and VS Code UI checks, and live-provider
checks separately; do not claim one proves the others. State checks that could
not be run.

## Repository hygiene

- Preserve unrelated working-tree and staged changes.
- Do not add temporary plans, handoffs, investigation logs, credentials, or
  machine-specific configuration to the repository. Keep shared instructions
  usable from a checkout without private paths or untracked documents.
- Before committing, review the complete staged diff for secrets, local paths,
  generated artifacts, and unintended changes. Report and resolve questionable
  content with the user rather than assuming it is safe.
- Use Conventional Commits with a concrete description, following existing Git
  history. Group a coherent change and its fixes into one commit rather than
  splitting incidental corrections into separate commits.
