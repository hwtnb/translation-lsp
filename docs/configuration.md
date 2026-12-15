# Configuration

[日本語](ja/configuration.md)

This page describes the settings of Translation LSP in Zed and VS Code. Provider-specific fields are listed on the [ChatGPT](providers/chatgpt.md), [Anthropic API](providers/anthropic.md), [OpenAI API](providers/openai-api.md), and [OpenAI-compatible API](providers/openai-compatible.md) pages. The other providers are on the [DeepL API](providers/deepl.md), [Google Cloud Translation](providers/google-translate.md), and [PLaMo Translate](providers/plamo-translate.md) pages.

## Where settings live

The server takes the same settings in both editors. Zed reads them from `settings.json`, while VS Code lists them in its Settings editor and also accepts them in `settings.json`.

### Zed

The extension ID, language server settings key, and native executable name are `translation-lsp`. Add an entry under `lsp.translation-lsp.initialization_options` in your `settings.json`. Choose a model available to the account you will connect; the model and reasoning effort below are examples.

```json
{
  "lsp": {
    "translation-lsp": {
      "initialization_options": {
        "target_language": "ja",
        "source_language": "auto",
        "hover_timeout_ms": 20000,
        "selection_timeout_ms": 30000,
        "document_timeout_ms": 180000,
        "selection_debounce_ms": 450,
        "comment_parse_timeout_ms": 1000,
        "features": {
          "comment_hover": true,
          "automatic_selection": true,
          "selection_action": true,
          "document_action": true,
          "comment_lens": true,
          "inline_comment_lens": false
        },
        "hover": {
          "header": false,
          "format": "markdown"
        },
        "translation_limits": {
          "input_kib": {
            "hover": 16,
            "document": 1024
          },
          "output_kib": 4096
        },
        "document_split": {
          "enabled": false,
          "parallel": 4,
          "chunk_kib": 8
        },
        "disk_cache": {
          "enabled": false,
          "days": 30
        },
        "provider": {
          "name": "chatgpt",
          "model": "gpt-6-luna",
          "effort": "low"
        }
      }
    }
  }
}
```

### VS Code

In VS Code, each setting on this page is a setting under `translationLsp`, listed under Translation LSP in the Settings editor. Only `translationLsp.features.languages` is edited in `settings.json`, as an object using the server's snake_case names inside it.

A setting left empty is not sent, so the server uses its default. Of the provider settings, only those that the chosen provider takes are sent, and those of `provider.document` only when `translationLsp.provider.document.model` is set. A thinking setting left at `auto` is not sent either.

The following `settings.json` selects ChatGPT and turns comment Hover off in YAML. The model and effort are examples.

```json
{
  "translationLsp.targetLanguage": "ja",
  "translationLsp.provider.name": "chatgpt",
  "translationLsp.provider.model": "gpt-6-luna",
  "translationLsp.provider.effort": "low",
  "translationLsp.features.languages": { "yaml": { "comment_hover": false } }
}
```

The server serves the whole window, so VS Code reads user and workspace settings, not workspace folder or language-specific settings. A settings error names the server setting, such as `target_language`.

## Translation languages

| Zed (`initialization_options`) | VS Code | Default | Effect |
| --- | --- | --- | --- |
| `target_language` | `translationLsp.targetLanguage` | `"ja"` | The language translations are written in. |
| `source_language` | `translationLsp.sourceLanguage` | `"auto"` | The language of the original text. With `auto`, the same translation request identifies it. |

The server's UI labels are in English regardless of `target_language`. In VS Code, the extension's own buttons, settings, and messages follow the VS Code display language in English or Japanese.

A value that is an ISO 639 language code, alone or with subtags such as `zh-Hans` or `pt-BR`, is shown with the English name of its language, as `Japanese (ja)`, in Code Action titles and instructions sent to the provider. Any other value, such as `Japanese`, is used as written.

The DeepL API, Google Cloud Translation, and PLaMo Translate take no instructions and only language codes; see Settings on the [DeepL API](providers/deepl.md#settings), [Google Cloud Translation](providers/google-translate.md#settings), and [PLaMo Translate](providers/plamo-translate.md#settings) pages.

## Features

`features` turns each way of starting a translation, and the CodeLens line on comments, on or off, for every language or for one language. Each switch takes `true` or `false`. Only `inline_comment_lens` defaults to `false`. All other switches default to `true`.

| Zed (`initialization_options`) | VS Code | What it turns on or off | Language IDs |
| --- | --- | --- | --- |
| `features.comment_hover` | `translationLsp.features.commentHover` | Starting a translation by Hover over a comment. | All language IDs below except `markdown` and `plaintext` |
| `features.symbol_hover` | `translationLsp.features.symbolHover` | In VS Code, starting a translation by [Hover over a name](usage.md#symbol-hover). It changes nothing in Zed. | All language IDs below except `markdown` and `plaintext` |
| `features.automatic_selection` | `translationLsp.features.automaticSelection` | Starting a translation after a stable Markdown selection. | `markdown` |
| `features.selection_action` | `translationLsp.features.selectionAction` | The `Translate selection to …` Code Action. | Every language ID in the table below |
| `features.document_action` | `translationLsp.features.documentAction` | The `Translate selection to … and open in tab` and `Translate document to … and open in tab` Code Actions. | `markdown`, `plaintext` |
| `features.comment_lens` | `translationLsp.features.commentLens` | The [CodeLens](usage.md#codelens) line on a comment with no translation, failure, or translation in progress. | All language IDs below except `markdown` and `plaintext` |
| `features.inline_comment_lens` | `translationLsp.features.inlineCommentLens` | [CodeLenses](usage.md#codelens) on comments that share a line with code, including translations, failures, and work in progress. | All language IDs below except `markdown` and `plaintext` |
| `features.languages` | `translationLsp.features.languages` | Per-language overrides keyed by language ID, using the snake_case feature names inside. | — |

`features`, each setting inside it, `languages`, each language inside `languages`, and each setting of a language can be omitted. For a feature in a language, the value under `languages.<language ID>` applies. If omitted, the top-level switch applies. If both are omitted, the feature uses its default.

The following example turns tab translations off in every language, and comment Hover off in YAML and TOML (in VS Code, write only the `languages` object under `translationLsp.features.languages` and set `translationLsp.features.documentAction` to `false`):

```json
"features": {
  "comment_hover": true,
  "automatic_selection": true,
  "selection_action": true,
  "document_action": false,
  "languages": {
    "yaml": { "comment_hover": false },
    "toml": { "comment_hover": false }
  }
}
```

Where `comment_hover` is off, Hover over a comment starts no translation, though a translation started by `Translate selection to …` still appears on Hover. Where `selection_action` or `document_action` is off, its Code Actions are not listed; cancel, retry, and account menu Code Actions are not affected. Where `comment_lens` is off, the server menu moves above the first line of the file.

The keys of `languages` are the following language IDs, in lowercase:

| Language | Language ID |
| --- | --- |
| Rust | `rust` |
| JavaScript, including `.jsx` files | `javascript` |
| TypeScript | `typescript` |
| TSX (`.tsx` files) | `typescriptreact` |
| C# | `csharp` |
| C | `c` |
| C++ | `cpp` |
| Python | `python` |
| Go | `go` |
| Java | `java` |
| Kotlin | `kotlin` |
| Swift | `swift` |
| Ruby | `ruby` |
| PHP | `php` |
| HTML | `html` |
| Vue.js | `vue` |
| Svelte | `svelte` |
| Astro | `astro` |
| XML | `xml` |
| CSS | `css` |
| SCSS | `scss` |
| SQL | `sql` |
| Lua | `lua` |
| Zig | `zig` |
| Protocol Buffers | `proto` |
| GraphQL | `graphql` |
| Clojure | `clojure` |
| Haskell | `haskell` |
| OCaml | `ocaml` |
| OCaml Interface | `ocaml.interface` |
| Scala | `scala` |
| Dart | `dart` |
| Elixir | `elixir` |
| Terraform | `terraform` |
| Terraform Vars | `terraform-vars` |
| HCL | `hcl` |
| Nix | `nix` |
| Prisma | `prisma` |
| Gleam | `gleam` |
| Erlang | `erlang` |
| CMake | `cmake` |
| GLSL | `glsl` |
| F# | `fsharp` |
| Lean 4 | `lean4` |
| JSON | `json` |
| JSONC | `jsonc` |
| YAML | `yaml` |
| TOML | `toml` |
| Shell Script | `shellscript` |
| PowerShell | `powershell` |
| Dockerfile | `dockerfile` |
| Docker Compose | `dockercompose` |
| Make | `makefile` |
| Markdown | `markdown` |
| Plain Text | `plaintext` |

Any other key of `languages`, such as `javascriptreact`, is a settings error. So is a feature written for a language outside its language IDs, such as `languages.rust.document_action`.

In VS Code, settings under `javascript`, `kotlin`, `proto`, and `hcl` also apply to the related language IDs that VS Code or language extensions assign, such as `javascriptreact`, `kotlinscript`, and `proto3`; see [Language support in VS Code](languages.md#language-support-in-vs-code).

## Hover

`hover` sets how Hover shows a translation. `hover` and each setting inside it can be omitted.

| Zed (`initialization_options`) | VS Code | Default | Allowed values | Effect |
| --- | --- | --- | --- | --- |
| `hover.header` | `translationLsp.hover.header` | `false` | `true`, `false` | With `true`, Hover shows the title `Translation LSP`, any provider note, and a rule above the translation. Failures always have a heading. |
| `hover.format` | `translationLsp.hover.format` | `"markdown"` | `"markdown"`, `"text"` | `"markdown"` shows a translation with the formatting it writes and other characters as written. `"text"` shows it in a code block as written. A dictionary entry shows formatted with both. See [How Hover shows a translation](usage.md#how-hover-shows-a-translation). |

Any other setting inside `hover`, or any other value, is a settings error.

## Document split

`document_split` sends a translation opened in a tab in parts, several at once, and opens the translation when every part is done. `document_split` and each setting inside it can be omitted. Without `enabled` set to `true`, a translation opened in a tab sends its text as one whole.

```json
"document_split": {
  "enabled": true,
  "parallel": 4,
  "chunk_kib": 8
}
```

| Zed (`initialization_options`) | VS Code | Default | Allowed values | Effect |
| --- | --- | --- | --- | --- |
| `document_split.enabled` | `translationLsp.documentSplit.enabled` | `false` | `true`, `false` | With `true`, `Translate document to … and open in tab` and `Translate selection to … and open in tab` send a text of more than one and a half times `chunk_kib` in parts. With `false`, the other settings do nothing, though their values are still checked. |
| `document_split.parallel` | `translationLsp.documentSplit.parallel` | `4` | Integer `1`–`8`, inclusive | The requests that one translation in a tab sends at once. |
| `document_split.chunk_kib` | `translationLsp.documentSplit.chunkKib` | `8` | Integer `1`–`16384`, inclusive | The size, in KiB, that a part aims at. |

Any other setting inside `document_split`, or any other value, is a settings error.

A text is divided as follows:

- Markdown is divided before a heading where it can be, so that a part holds whole sections up to about `chunk_kib`. Only a section of more than twice `chunk_kib` is divided between its own paragraphs, lists, tables, and code blocks.
- A heading stays with the block after it, and a list, quote, table, code block, or HTML block is never divided, so a part can exceed `chunk_kib`.
- Plain Text is divided between paragraphs, at blank lines.
- A part without a letter or a digit, such as a thematic break alone, is not sent and stays as written.

The translations of the parts are joined in the order of the document, with the line breaks between the parts as written.

- `document_timeout_ms` covers all the parts together.
- `translation_limits.output_kib` applies to the joined translation: once the parts that completed exceed it, the translation fails and no more parts are sent.
- If any part fails, or its translation comes back blank, nothing opens, and the requests still in progress stop.

With `document_split` enabled, a tab translation and a range translation are separate operations, as with `provider.document`; see [Admission and execution slots](behavior.md#admission-and-execution-slots). What each request holds is described under [What is sent](usage.md#what-is-sent).

Limitations:

- The parts are translated separately, so one term can be translated in different words in different parts.
- If the model returns a part untranslated, the server does not detect it.

## Disk cache

`disk_cache` keeps completed translations on disk as well as in memory, so that they are used again after the language server restarts. `disk_cache` and each setting inside it can be omitted.

```json
"disk_cache": {
  "enabled": true,
  "days": 30
}
```

| Zed (`initialization_options`) | VS Code | Default | Allowed values | Effect |
| --- | --- | --- | --- | --- |
| `disk_cache.enabled` | `translationLsp.diskCache.enabled` | `false` | `true`, `false` | With `true`, each completed translation is also written to disk, and a translation found there is shown without sending the text again, after a restart too. With `false`, translations are kept in memory only, and `days` does nothing, though its value is still checked. |
| `disk_cache.days` | `translationLsp.diskCache.days` | `30` | Integer `1`–`365`, inclusive | A translation on disk that has not been used for this many days is removed. |

Any other setting inside `disk_cache`, or any other value, is a settings error.

If a CodeLens search finds no file for a comment, it can skip checking that file again for up to five minutes. After that, the next search triggered by an edit or by reopening the document can find a translation written by another server sharing the cache.

The translations are kept in the folder `translation-lsp/translations` inside the cache folder of the OS, apart from the folder of API keys:

| OS | Folder |
| --- | --- |
| macOS | `~/Library/Caches/translation-lsp/translations` |
| Linux | `$XDG_CACHE_HOME/translation-lsp/translations`, or `~/.cache/translation-lsp/translations` when `XDG_CACHE_HOME` is unset |
| Windows | `%LOCALAPPDATA%\translation-lsp\translations` |

Each file holds one translation, one part of a translation sent in parts, one dictionary entry with its CodeLens line, or the result that an automatic request found the text already in the target language. Its name is a SHA-256 hash of what was sent and the settings that change the translation.

- The text that was sent and the lines around it are not written. A dictionary entry holds its word and example sentence, and a translation holds what was left untranslated, such as code and identifiers.
- The files are not encrypted. On macOS and Linux, the folder and each file are open to their owner alone.
- Failed, incomplete, canceled, and timed-out results are not written.
- When the folder cannot be used, translations are kept in memory only, and the server writes one line to its log for each kind of failure, without the text or the translation.

The server cleans the folder after it starts and then every six hours, apart from translation requests. It removes translations not used for longer than `days`, then the least recently used ones while the rest take more than 64 MiB; the 64 MiB limit is fixed. A translation is used when a request finds it, in memory or on disk. Files of other names in the folder stay.

Turning `disk_cache` off leaves the files in place. Even after restarting with it off, you can open `Settings` on a code comment and choose `Delete all cached translations`. Confirm with `Delete` to remove every saved translation, including those of other providers and models. You can also remove the folder yourself.

With `disk_cache` on, the other deletion commands also remove the files of what they delete. With it off, the files stay. A comment and a symbol Hover that send the same text share a file, so deleting translations of a document can remove a file used by symbol Hover. See [Deleting cached translations](usage.md#deleting-cached-translations).

## Timing

Translation timing options are optional:

| Zed (`initialization_options`) | VS Code | Default | Allowed values | Effect |
| --- | --- | --- | --- | --- |
| `hover_timeout_ms` | `translationLsp.hoverTimeoutMs` | `20000` | Integer `1000`–`120000`, inclusive | Response deadline from receipt, including queue time, for each Hover request. |
| `selection_timeout_ms` | `translationLsp.selectionTimeoutMs` | `30000` | Integer `1000`–`120000`, inclusive | Execution budget from dispatch for retained manual selections and Markdown background translations. |
| `document_timeout_ms` | `translationLsp.documentTimeoutMs` | `180000` | Integer `1000`–`600000`, inclusive | Execution budget from dispatch for full-document or selection translations opened in a tab; queue time is additional. |
| `selection_debounce_ms` | `translationLsp.selectionDebounceMs` | `450` | Integer `100`–`2000`, inclusive | Native server's wait after observing a new selection. The editor's own observation delay is additional. |
| `comment_parse_timeout_ms` | `translationLsp.commentParseTimeoutMs` | `1000` | Integer `100`–`60000`, inclusive | Limit on reading the comments of a C, C++, C#, or Python document, from the start of the reading. See [Documents whose comments cannot be read](languages.md#documents-whose-comments-cannot-be-read). |

## Size limits

Translation size limits belong to `translation_limits` (`translationLsp.translationLimits.*` in VS Code). Values are positive integers in KiB (1 KiB = 1024 UTF-8 bytes), not character or token counts. Omitted objects and fields use their own defaults.

| Zed (`initialization_options`) | VS Code | Default | Applies to |
| --- | --- | --- | --- |
| `translation_limits.input_kib.hover` | `translationLsp.translationLimits.inputKib.hover` | `16` | New comment Hover requests, each content of symbol Hover, Markdown background translation, and manual selection translations shown in Hover. |
| `translation_limits.input_kib.document` | `translationLsp.translationLimits.inputKib.document` | `1024` | Whole documents and selections translated into a separate tab. |
| `translation_limits.output_kib` | `translationLsp.translationLimits.outputKib` | `4096` | Completed translations, regardless of display destination. |

For example, in Zed `"translation_limits": {"input_kib": {"document": 2048}}` changes only the document input limit to 2 MiB. Zero, negative, fractional, null, unknown, and nonnumeric values are rejected, as are sizes that cannot be represented on the server platform. Restart the language server after editing these settings.

Explicit requests over the input limit report the size, limit, and setting name; oversized automatic selections are skipped. Existing cached translations can still be read without another translation request.

## Work and cache limits

Work and cache limits are optional objects inside `translation_limits`:

```json
"translation_limits": {
  "work": { "admitted": 8, "concurrent": 2, "documents": 1, "automatic": 3, "hover_waiters": 16 },
  "cache": { "entries": 64, "capacity_kib": 16384 }
}
```

Each count is a positive integer:

| Zed (`initialization_options`) | VS Code | Default | Meaning |
| --- | --- | --- | --- |
| `translation_limits.work.admitted` | `translationLsp.translationLimits.work.admitted` | `8` | Running and queued translations, including canceled ones until their workers end. |
| `translation_limits.work.concurrent` | `translationLsp.translationLimits.work.concurrent` | `2` | Translations running at once. |
| `translation_limits.work.documents` | `translationLsp.translationLimits.work.documents` | `1` | Pieces of work started as tab translations at once. |
| `translation_limits.work.automatic` | `translationLsp.translationLimits.work.automatic` | `3` | Translations kept by comment Hover, symbol Hover, or automatic selection without a manual or tab request. |
| `translation_limits.work.hover_waiters` | `translationLsp.translationLimits.work.hoverWaiters` | `16` | Hover responses waiting at once. |
| `translation_limits.cache.entries` | `translationLsp.translationLimits.cache.entries` | `64` | Combined successful, failed, and tab cache entries across all documents. |
| `translation_limits.cache.capacity_kib` | `translationLsp.translationLimits.cache.capacityKib` | `16384` | Stored text of cache entries, in KiB, not total process memory. |

The work counts must satisfy `documents <= concurrent <= admitted` and `automatic < admitted`. This leaves room to accept explicit requests, but does not keep a worker idle. Increasing concurrency can increase simultaneous provider usage.

The effective cache capacity is the greater of `cache.capacity_kib` and `output_kib`, so one maximum-size result can fit. The translations kept in memory by what was sent, described under [Cache](behavior.md#cache), take the same two limits of their own, and those of symbol Hover take them once more.

Metadata, source documents, in-flight input, and temporary tab files are outside this text budget. Defaults are a starting point for sequential reading, not measured provider or hardware limits. Omitted nested fields retain their defaults; restart the language server after changing them.

## Maximum values

The following are **maximum configurable values**, separate from the defaults above. Larger values fail initialization rather than being silently clamped.

| Zed (`initialization_options`) | VS Code | Maximum |
| --- | --- | --- |
| `translation_limits.input_kib.hover` | `translationLsp.translationLimits.inputKib.hover` | `1024` (1 MiB) |
| `translation_limits.input_kib.document` | `translationLsp.translationLimits.inputKib.document` | `16384` (16 MiB) |
| `translation_limits.output_kib` | `translationLsp.translationLimits.outputKib` | `16384` (16 MiB) |
| `translation_limits.work.admitted` | `translationLsp.translationLimits.work.admitted` | `64` |
| `translation_limits.work.concurrent` | `translationLsp.translationLimits.work.concurrent` | `8` |
| `translation_limits.work.documents` | `translationLsp.translationLimits.work.documents` | `8` |
| `translation_limits.work.automatic` | `translationLsp.translationLimits.work.automatic` | `63`, also less than `admitted` |
| `translation_limits.work.hover_waiters` | `translationLsp.translationLimits.work.hoverWaiters` | `256` |
| `translation_limits.cache.entries` | `translationLsp.translationLimits.cache.entries` | `4096` |
| `translation_limits.cache.capacity_kib` | `translationLsp.translationLimits.cache.capacityKib` | `262144` (256 MiB) |
| `document_split.parallel` | `translationLsp.documentSplit.parallel` | `8` |
| `document_split.chunk_kib` | `translationLsp.documentSplit.chunkKib` | `16384` (16 MiB) |
| `disk_cache.days` | `translationLsp.diskCache.days` | `365` |

Two combinations are also limited. They are checked for the configured worst case, even when the queue is empty:

- `max(input_kib.hover, input_kib.document) × work.admitted` must not exceed `262144` KiB (256 MiB). For example, 16 MiB document input with 64 accepted jobs is rejected; use at most 16 accepted jobs at that input limit.
- `output_kib × work.concurrent` must not exceed `65536` KiB (64 MiB). A 16 MiB output limit permits at most four simultaneous translations.

These ceilings are a local resource policy, not measured hardware limits or provider guarantees. Source documents, parser state, allocator overhead, transport buffers, and temporary translation files are additional costs, so these figures are **not a process-memory guarantee**.

A limit beyond these ceilings needs a change in the server; editor settings cannot raise them. The reasons for the ceilings are described under [Size limit ceilings](development/README.md#size-limit-ceilings).

Increasing a local limit does not increase the model's context or output capacity or extend the request deadline. A translation opened in a tab sends its text as one whole unless [`document_split`](#document-split) is enabled. Failed, incomplete, and oversized results are not displayed or saved as completed translations.

## Settings errors and restart

Unknown fields, wrong value types, and out-of-range values prevent the language server from starting and return an English settings error. Omitting a field uses its default. Without `provider`, the language server translates nothing and asks you to choose a provider, as described under [Set up a provider](../README.md#set-up-a-provider).

Settings changes do not apply to a running server; restart the language server after changing them:

- **Zed:** In a document using this extension, run `editor: restart language server` from the Command Palette. See [Zed's language server settings](https://zed.dev/docs/configuring-languages#configuring-language-servers).
- **VS Code:** Choose `Restart` in the notification that appears after changing a setting, or run `Translation LSP: Restart Language Server` from the Command Palette at any time. Until you restart, the running server keeps its settings and its work.

## Changing the translation model

1. Open the settings (Zed: run `zed: open settings file` from the Command Palette; VS Code: open the Settings editor and search for `Translation LSP`).
2. Set `provider.model` (`translationLsp.provider.model` in VS Code) to the model slug you want to use.
3. Set the provider's other fields if needed, from the [ChatGPT](providers/chatgpt.md#settings), [Anthropic API](providers/anthropic.md#settings), [OpenAI API](providers/openai-api.md#settings), [OpenAI-compatible API](providers/openai-compatible.md#settings), or [PLaMo Translate](providers/plamo-translate.md#settings) page. The DeepL API and Google Cloud Translation have no models to choose.
4. Save the settings and restart the language server.

The extension sends the configured model slug to the translation API without substituting another model. The API determines whether that model, effort, and speed are available to your account.

Translation requests use ordinary text output. Choose a model available to your ChatGPT account, your API key, or the service; the extension does not switch to another model when a request fails.

### Tab translations with another model

To use a different model only for translations opened in a tab, set `provider.document` (`translationLsp.provider.document.*` in VS Code). `Translate selection to … and open in tab` and `Translate document to … and open in tab` then send the model and options written there. Comment Hover, automatic selection, manual selection translation, and retries keep using the surrounding `provider` values.

`provider.document.model` (`translationLsp.provider.document.model` in VS Code) is required. The other values inside `provider.document` are optional and are not inherited from the surrounding settings: an omitted value takes its own default, whatever is written outside.

`provider.document` cannot select another provider. Setting it also keeps tab translations separate from range translations, as described under [Admission and execution slots](behavior.md#admission-and-execution-slots).

The values that `provider.document` accepts, and an example, are on each provider's page: [ChatGPT](providers/chatgpt.md#tab-translations-with-another-model), [Anthropic API](providers/anthropic.md#tab-translations-with-another-model), [OpenAI API](providers/openai-api.md#tab-translations-with-another-model), and [OpenAI-compatible API](providers/openai-compatible.md#tab-translations-with-another-model).

## Server path

You can point either editor to a `translation-lsp` executable that you built or downloaded yourself:

- **Zed:** Set `lsp.translation-lsp.binary.path` in `settings.json`.
- **VS Code:** Set `translationLsp.server.path` (`Server: Path` in the Settings editor).

### Automatic download and cache in Zed

Zed starts the first server it finds, in this order:

1. The executable that `lsp.translation-lsp.binary.path` names.
2. `translation-lsp` on the worktree's PATH.
3. The server the extension downloaded.

`binary.arguments` and `binary.env` apply to the server from any of the three. A server on PATH comes before the downloaded one, so updating the extension does not replace it.

When the first two give no server, the extension downloads one from this repository's [GitHub Releases](https://github.com/hwtnb/translation-lsp/releases) and keeps it in its work directory. It downloads the server of its own version, which is not always the latest release. Later starts use the kept server and need no network access. After the extension is updated, it downloads the server of its new version and removes the servers of other versions.

A download that does not complete is discarded, and the next start tries again. The extension never starts a partly downloaded server. The download goes through Zed's HTTPS downloader; the extension does not compare the archive with the release's `SHA256SUMS`.

### Bundled server in VS Code

The packages of the VS Code extension on the [Visual Studio Marketplace](https://marketplace.visualstudio.com/items?itemName=hwtnb.translation-lsp) and [Open VSX](https://open-vsx.org/extension/hwtnb/translation-lsp) hold the server for your system. When `translationLsp.server.path` is empty, the extension starts its bundled server and downloads nothing.

When `translationLsp.server.path` is set, the extension starts that executable in place of its bundled server. When the path names no server that can start, the extension reports the problem and starts none. VS Code reads this setting only from user settings, not from a workspace.

### Manual installation

Set the server path when you want to use a server you built, when no prebuilt server is published for your system, or when Zed cannot reach GitHub. Get the server in one of two ways:

- Build it as described under [Build the server from source](../README.md#build-the-server-from-source).
- Download the archive for your system from the [release](https://github.com/hwtnb/translation-lsp/releases) of the extension's version and extract it. Keep the license files that the archive contains next to the executable.

To check a downloaded archive, compare its SHA-256 with its line in the release's `SHA256SUMS`: use `sha256sum` on Linux, `shasum -a 256` on macOS, or `Get-FileHash -Algorithm SHA256` in PowerShell.

The path is an absolute path for the OS where the server runs, including `.exe` on Windows. For example:

| OS | Example path |
| --- | --- |
| Windows | `C:/Users/you/src/translation-lsp/target/release/translation-lsp.exe` |
| macOS | `/Users/you/src/translation-lsp/target/release/translation-lsp` |
| Linux | `/home/you/src/translation-lsp/target/release/translation-lsp` |

Windows paths can use forward slashes in JSON. If you use backslashes, escape each one as `\\`. Do not include extra shell quotes inside the path value, even when the path contains spaces.

## Language server lists in Zed

In Zed, if you explicitly configure a language's `language_servers`, add `"translation-lsp"` to the existing array. The settings of each language are listed under [Language server settings in Zed](languages.md#language-server-settings-in-zed).

To turn this extension off for one language in Zed, put `"!translation-lsp"` in that language's `language_servers`, followed by `"..."` to keep the other servers:

```json
{
  "languages": {
    "YAML": {
      "language_servers": ["!translation-lsp", "..."]
    }
  }
}
```

In that language, neither Hover translation nor the Code Actions appear. To turn off only some features in a language, use [`features`](#features).
