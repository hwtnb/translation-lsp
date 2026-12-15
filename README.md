# Translation LSP

[日本語](README.ja.md)

Translation LSP translates code comments and Markdown in Zed and VS Code, and shows the translation in Hover; the source stays unchanged. It reads comments in more than 50 languages and file formats, including Rust, TypeScript, Python, Go, and shell scripts. The full list is under [Languages](docs/languages.md).

You can translate with ChatGPT using your plan, the Anthropic API, the OpenAI API, or an OpenAI-compatible service such as Ollama. Two translation services, the DeepL API and Google Cloud Translation, also work, as does the translation model PLaMo 3 Translate when you run it yourself. Until you select a provider, the extension sends no text to an external service.

- **Hover:** Hover over a comment to read its translation.

  ![A translated doc comment in Zed's Hover, shown as Markdown with its code example](docs/images/hover.png)

- **Symbol Hover (VS Code):** Hover over a name, such as that of a function or a type, to read a translation of what other extensions show in Hover there.

- **Markdown selection:** Select Markdown prose to translate it in the background, then hover over it to read the translation.

- **CodeLens:** Click the first line of a translation above a comment to read it in full. By default, comments that share a line with code have no CodeLens.

  ![A CodeLens line above a comment with the first line of the translation, and the whole translation in a card](docs/images/codelens.png)

- **Word lookup:** Select a word to ask the model for its meanings and an example.

  ![The meanings and an example of the selected word "argument" in Hover](docs/images/dictionary.png)

## Installation

Translation LSP works in Zed and VS Code through the same language server. Prebuilt servers are provided for these systems:

| OS | Versions | CPU |
| --- | --- | --- |
| macOS | macOS 12 or later | Apple silicon and Intel |
| Linux | Ubuntu 22.04 or later, Debian 12 or later, and other distributions with glibc 2.35 or later | ARM64 and x86-64 |
| Windows | Windows 10 or later on x86-64, Windows 11 on ARM64 | ARM64 and x86-64 |

The servers are not signed with Authenticode and not notarized by Apple. If your system does not start the prebuilt server, or no server is published for it, build the server from source.

### Zed

Install Translation LSP as a development extension: Zed builds the extension from a checkout, and the extension downloads the language server.

1. Install Zed and [Rust through rustup](https://www.rust-lang.org/tools/install). Zed builds development extensions with Rust.
2. Clone this repository and check out the tag of a [published release](https://github.com/hwtnb/translation-lsp/releases).
3. In Zed's Extensions view, choose `Install Dev Extension` and select **`zed-extension`** in the checkout; in tags up to v0.9.0, it is `crates/zed-extension`. See [Zed's development extension instructions](https://zed.dev/docs/extensions/developing-extensions).

When the language server first starts, the extension downloads the server of its own version from that release and keeps it for later starts. A checkout whose version has no release has no server to download.

If your Zed settings list the language servers of a language, add `"translation-lsp"` to that list; see [Language server settings in Zed](docs/languages.md#language-server-settings-in-zed).

### VS Code

Install the Translation LSP extension from the [Visual Studio Marketplace](https://marketplace.visualstudio.com/items?itemName=hwtnb.translation-lsp) in VS Code 1.123 or later. An editor built from VS Code 1.123 or later that installs extensions from [Open VSX](https://open-vsx.org/extension/hwtnb/translation-lsp) installs the same extension from there. The extension holds the server for your system and downloads nothing.

1. In VS Code's Extensions view, search for `Translation LSP` and install the extension of the publisher `hwtnb`.
2. Open the Settings editor, search for `Translation LSP`, and choose a provider in `Provider: Name`. Then connect it as described under [Set up a provider](#set-up-a-provider).

In a remote window, such as over SSH, in a container, or in WSL, the extension and its server run on the remote machine by default, and VS Code installs the package for that machine's system.

There is no package for Alpine Linux or other Linux distributions with musl, nor for 32-bit ARM. Building the extension yourself is described under [VS Code extension](docs/development/README.md#vs-code-extension).

### Build the server from source

Install [Rust through rustup](https://www.rust-lang.org/tools/install) (Rust 1.100 or later) and a C/C++ toolchain, which the native dependencies need:

| OS | Build prerequisites | Native executable |
| --- | --- | --- |
| Windows | MSVC Rust toolchain, Visual Studio Build Tools with Desktop development with C++ and a Windows SDK; NASM on x86-64, clang-cl on ARM64. Use a Visual Studio developer PowerShell or command prompt. | `target/release/translation-lsp.exe` |
| macOS | Xcode Command Line Tools (`xcode-select --install`). | `target/release/translation-lsp` |
| Linux | GCC or Clang with C/C++ development tools; on Debian/Ubuntu, install `build-essential` and `ca-certificates`. | `target/release/translation-lsp` |

The TLS provider compiles native code. See the TLS provider's [Windows](https://aws.github.io/aws-lc-rs/requirements/windows.html) and [Linux](https://aws.github.io/aws-lc-rs/requirements/linux.html) build requirements for other toolchain configurations.

Run the following command from the checkout root. It works in PowerShell, Command Prompt, Bash, and Zsh:

```sh
cargo build -p translation-lsp --release --locked
```

Point the extension to the absolute path of the executable you built, as described under [Server path](docs/configuration.md#server-path):

- **Zed:** Set `lsp.translation-lsp.binary.path`. The extension starts that executable and downloads nothing.
- **VS Code:** Set `translationLsp.server.path` (`Server: Path` in the Settings editor). The extension starts it in place of its bundled server.

## Set up a provider

Without a provider, the language server translates nothing. When it starts, it asks you to choose one, with buttons that open the settings and this guide. Later, `Set up Translation LSP…` in the Code Actions of a supported document offers the same buttons.

To set up a provider:

1. Select a provider in the settings, and optionally set `target_language` (`translationLsp.targetLanguage` in VS Code).
2. Restart the language server so the new settings apply.
3. In a supported document, open Code Actions and choose the item in the table below. Saving a key opens a terminal window; paste the key there and press Enter. Where no window opens, as in a remote window, run the command shown in the notification; see [When no terminal window opens](docs/providers/anthropic.md#when-no-terminal-window-opens).

The editor-specific steps are:

- **Zed:** Add an entry like the example below to `lsp` in your `settings.json`, then run `editor: restart language server` from the Command Palette. Open Code Actions with `editor: toggle code actions`.
- **VS Code:** Open the Settings editor, search for `Translation LSP`, and choose a provider in `Provider: Name` (`translationLsp.provider.name`). Choose `Restart` in the notification that follows, or run `Translation LSP: Restart Language Server` from the Command Palette. Open Code Actions from Quick Fix.

The following Zed example selects ChatGPT; change `name` to select another provider from the table below. Every setting is described under [Configuration](docs/configuration.md).

```json
{
  "lsp": {
    "translation-lsp": {
      "initialization_options": {
        "target_language": "ja",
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

| Provider | `name` | How to connect | Details |
| --- | --- | --- | --- |
| ChatGPT | `chatgpt` | Choose `ChatGPT account…`, run `Continue with ChatGPT / Choose account`, and complete sign-in and plan permission in the browser. | [ChatGPT](docs/providers/chatgpt.md) |
| Anthropic API | `anthropic_api` | Choose `Anthropic API key…`, then run `Save Anthropic API key`. | [Anthropic API](docs/providers/anthropic.md) |
| OpenAI API | `openai_api` | Choose `OpenAI API key…`, then run `Save OpenAI API key`. | [OpenAI API](docs/providers/openai-api.md) |
| OpenAI-compatible API | `openai_compatible` | For a service that needs a key, choose `OpenAI-compatible API key…`, then run `Save OpenAI-compatible API key`. | [OpenAI-compatible API](docs/providers/openai-compatible.md) |
| DeepL API | `deepl` | Choose `DeepL API key…`, then run `Save DeepL API key`. | [DeepL API](docs/providers/deepl.md) |
| Google Cloud Translation | `google_translate` | Choose `Google Cloud API key…`, then run `Save Google Cloud API key`. | [Google Cloud Translation](docs/providers/google-translate.md) |
| PLaMo Translate | `plamo_translate` | Nothing for a tool that asks for no key, as Ollama by default. Otherwise, as for the OpenAI-compatible API. | [PLaMo Translate](docs/providers/plamo-translate.md) |

The providers differ in a few ways:

- For ChatGPT, the Anthropic API, and the OpenAI API, `model` and `effort` are optional. Each provider's page lists the values it takes, so change or remove them when you change `name`.
- The OpenAI-compatible provider needs `base_url`, the address of the service, and `model`, one of its model names. A service that needs no key, such as [Ollama on your computer](docs/providers/openai-compatible.md#ollama-on-your-computer), works without one.
- PLaMo Translate also needs `base_url` and `model`: the address of the service that runs PLaMo 3 Translate, such as Ollama, and the model's name there.
- The DeepL API and Google Cloud Translation take no fields other than `name`.
- With the DeepL API, Google Cloud Translation, and PLaMo Translate, `target_language` must be a language code, and a selected word is translated instead of looked up.

Each provider's page also describes creating the key and cost.

### Other common settings

In Zed, these settings sit next to `provider` in `initialization_options`. In VS Code, they appear under Translation LSP in the Settings editor. Each can be omitted. Restart the language server after changing them.

| Zed (`initialization_options`) | VS Code | Default | What it sets |
| --- | --- | --- | --- |
| `target_language` | `translationLsp.targetLanguage` | `ja` | The language translations are written in: a language code such as `en`, `ja`, or `zh-Hans`, or a language name. The DeepL API, Google Cloud Translation, and PLaMo Translate take language codes only. |
| `source_language` | `translationLsp.sourceLanguage` | `auto` | The language of the original text. With `auto`, the model identifies it. |
| `features.comment_hover` | `translationLsp.features.commentHover` | `true` | Whether Hover over a comment starts a translation. |
| `features.automatic_selection` | `translationLsp.features.automaticSelection` | `true` | Whether a stable Markdown selection starts a translation in the background. |
| `features.inline_comment_lens` | `translationLsp.features.inlineCommentLens` | `false` | Whether to show CodeLenses on comments that share a line with code. |
| `hover.header` | `translationLsp.hover.header` | `false` | Whether Hover shows the title `Translation LSP` above a translation. |
| `hover.format` | `translationLsp.hover.format` | `markdown` | How Hover shows a translation: `markdown` keeps the formatting the translation writes and shows other characters as written; `text` shows it in a code block. |

`features` can also turn each way of translating on or off for one language. See [Translation languages](docs/configuration.md#translation-languages), [Features](docs/configuration.md#features), and [Hover](docs/configuration.md#hover).

## Basic usage

| Operation | How |
| --- | --- |
| Comment Hover | Hover over a supported code comment, or place the cursor in it and open Hover (Zed: `editor: hover`; VS Code: `Show or Focus Hover`). |
| Symbol Hover (VS Code) | Hover over a name, such as that of a function or a type, to read a translation of what other extensions show in Hover there. |
| Markdown selection | With automatic selection on, select Markdown prose and keep the selection stable. Translation starts in the background; Hover over that range to read it. |
| `Translate selection to …` | This Code Action translates the selection immediately, also after a background failure. When it is done, Hover over the selection to read it. |
| Word lookup | Select up to three words or one identifier on one line. Hover shows a dictionary entry that the model writes. The DeepL API, Google Cloud Translation, and PLaMo Translate translate it instead. |
| `… and open in tab` | In Markdown or Plain Text, this Code Action opens the translation of the selection in a separate document, or of the whole document when nothing is selected. |
| CodeLens | By default, comments that share a line with code have no CodeLens. Other comments get `Translate \| Settings`, and translated ranges show the first line of the translation. Click it to read all of it: Zed opens a card, and VS Code opens the text under that line. In Zed, enable CodeLens with `"code_lens": "on"`; in VS Code, it is on by default. |
| Cancel | Place the cursor in a range and choose `Cancel translation of lines …` from Code Actions, or choose `Cancel all translations`. |
| Delete | Use the delete button on a translation (Zed: `Delete translation` on the card; VS Code: `Delete` above the opened text), the `Settings` menu of a comment's CodeLens, or Code Actions in Markdown and Plain Text. |

A text already translated with the same provider and settings is shown again without being sent, even at another place or in another document. With [`disk_cache`](docs/configuration.md#disk-cache) enabled, these translations also last across restarts.

The rules of these operations are described under [Usage](docs/usage.md), and the cache under [Cache](docs/behavior.md#cache).

## Before you send text

- Merely passing over a comment can consume provider usage once the editor sends a Hover request.
- Showing Hover in VS Code can also send the provider the text that other extensions show in it; see [Symbol Hover](docs/usage.md#symbol-hover).
- If a comment contains a credential, the credential is sent with it.
- With automatic selection on (`features.automatic_selection` / `translationLsp.features.automaticSelection`), selecting Markdown prose just to copy it can also send it for translation.
- Looking up a word also sends the line it is on.
- With [`disk_cache`](docs/configuration.md#disk-cache) enabled, completed translations are written to files on this computer, without encryption. The text that was sent is not written; a dictionary entry holds its word and example sentence, and a translation holds what was left untranslated, such as code and identifiers.

What each request contains is described under [What is sent](docs/usage.md#what-is-sent). Cost is described on each provider's page.

## Documentation

- [Configuration](docs/configuration.md): where settings live in Zed and VS Code, every setting, settings errors, the server path, and the disk cache.
- [Usage](docs/usage.md): each way of translating, canceling and deleting translations, and what is sent.
- [Behavior](docs/behavior.md): when translation work starts, waits, and stops, automatic pauses, and how translations are cached.
- [Languages](docs/languages.md): supported languages, what to do when a comment is not translated, and editor language setup.
- [Development](docs/development/README.md): checks, the mock provider and its samples, CI, and the dependency policy.
- [ChatGPT](docs/providers/chatgpt.md): settings and connecting your account.
- [Anthropic API](docs/providers/anthropic.md): settings and the API key.
- [OpenAI API](docs/providers/openai-api.md): settings and the API key.
- [OpenAI-compatible API](docs/providers/openai-compatible.md): settings, the addresses of some services, and API keys.
- [DeepL API](docs/providers/deepl.md): settings, how the text is sent, and the API key.
- [Google Cloud Translation](docs/providers/google-translate.md): settings and the API key.
- [PLaMo Translate](docs/providers/plamo-translate.md): running the model with Ollama, settings, and what is sent.

## License

[MIT](LICENSE). Each release archive of the server contains the licenses of the server's dependencies and where to download their sources.
