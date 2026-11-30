# Anthropic API

[日本語](../ja/providers/anthropic.md)

Select the `anthropic_api` provider to translate with Claude through the Anthropic API, and save an API key from the `Anthropic API key…` Code Action.

## Minimal settings

In Zed (`settings.json`):

```json
{
  "lsp": {
    "translation-lsp": {
      "initialization_options": {
        "provider": {
          "name": "anthropic_api",
          "model": "claude-haiku-5-5",
          "effort": "low"
        }
      }
    }
  }
}
```

In VS Code, choose `Anthropic API` in `Provider: Name` (`translationLsp.provider.name`), and optionally set `translationLsp.provider.model` and `translationLsp.provider.effort`. The other settings work as described under [Configuration](../configuration.md). The API key is not part of the settings; save it as described under [Authentication](#authentication).

## Settings

| Zed (`initialization_options`) | VS Code | Default | Rules |
| --- | --- | --- | --- |
| `provider.name` | `translationLsp.provider.name` | None | `"anthropic_api"` selects this provider. In Zed, `"anthropic"` (its name up to v0.2.0) also selects it. |
| `provider.model` | `translationLsp.provider.model` | `claude-haiku-5-5` | Optional. Empty values, values with whitespace or control characters, and values longer than 256 bytes are settings errors. The value is sent as written, without substituting another model. |
| `provider.effort` | `translationLsp.provider.effort` | `low` | Optional. One of `low`, `medium`, `high`, `xhigh`, or `max`. The ChatGPT-only values `none` and `minimal` are settings errors. |
| `provider.thinking` | `translationLsp.provider.thinking` | Depends on `model` and `effort` | Optional (`true`/`false` in Zed; `"auto"`, `"on"`, or `"off"` in VS Code). When omitted or `"auto"`, it is `false` if `model` is `claude-haiku-5-5` and `effort` is `low`, `medium`, or `high`, and `true` otherwise. Disabling thinking with `effort` `xhigh` or `max` is a settings error, because the API rejects that combination. |
| `provider.speed` | `translationLsp.provider.speed` | None | Optional. `standard` or `fast`, sent as the request's `speed` together with `anthropic-beta: fast-mode-2026-02-01`, also for `standard`. When omitted, neither is sent. `null` and ChatGPT-only values such as `priority` are settings errors. |
| `provider.document` | — | None | Optional (Zed object; in VS Code, set the `translationLsp.provider.document.*` settings below). Holds the model and options for tab translations. Values are not inherited from `provider.*`; omitted values take the defaults below. Unknown fields are settings errors. |
| `provider.document.model` | `translationLsp.provider.document.model` | None | Required when `provider.document` is used. The rules of `provider.model` apply. |
| `provider.document.effort` | `translationLsp.provider.document.effort` | `low` | Optional. The same values as `provider.effort`. |
| `provider.document.thinking` | `translationLsp.provider.document.thinking` | Depends on `provider.document.model` and `provider.document.effort` | Optional. The rule of `provider.thinking` applies to the values inside `provider.document`. |
| `provider.document.speed` | `translationLsp.provider.document.speed` | None | Optional. The same values as `provider.speed`. |

`effort` sets how much work the model spends on a response; `low` is the lightest and cheapest. Every request sends `effort`, so `model` must support it; according to the API documentation, older models such as Claude Haiku 4.5 do not.

With `thinking` disabled, the model answers without a reasoning step. With it enabled, the model decides when to reason before answering. Reasoning is never displayed, and its tokens count toward the cost and the output token limit.

Some models do not accept requests without thinking. If you use another model and disable `thinking` explicitly, the API can return HTTP 400; omit `thinking` (`auto` in VS Code) or enable it. The omitted value is `false` only for a `model` that is exactly `claude-haiku-5-5`.

`speed` set to `fast` runs the model with faster output at a higher price. According to [Fast mode](https://platform.claude.com/docs/en/build-with-claude/fast-mode):

- It is a research preview on the Claude API only, for Claude Opus 5.5, Claude Opus 5, and Claude Opus 4.8.
- Access is requested from your account manager or through the waitlist.
- With another model, the API returns an error for `fast` or processes the request at the standard speed.

Exceeding the Fast mode rate limits returns HTTP 429 or 529, which is handled like any rate limit or overload.

When a translation with `speed` completes, the server writes the requested value and the `usage.speed` the response reports to the language server log, for example `translation-lsp: Anthropic speed requested fast, served fast` (or `(not reported)` when absent). In Zed, run `dev: open language server logs`; in VS Code, open the `Translation LSP` channel in the Output panel. The source text, the translation, and the key are not written.

Unknown fields are rejected: there is no setting for the API key or the API endpoint. Restart the language server after changing these settings.

### Tab translations with another model

> [!NOTE]
> `claude-haiku-5-5` can return a paragraph in its original language instead of translating it, and the server does not detect this. Tab translations can use another model, such as `claude-sonnet-5-5`:

```json
"provider": {
  "name": "anthropic_api",
  "model": "claude-haiku-5-5",
  "effort": "low",
  "document": { "model": "claude-sonnet-5-5" }
}
```

In VS Code, set `translationLsp.provider.document.model` to `claude-sonnet-5-5`. The values that `provider.document` accepts, and the defaults they take when omitted, are in the table above.

What `provider.document` changes for every provider is described under [Tab translations with another model](../configuration.md#tab-translations-with-another-model).

## Authentication

Create the key in the [Claude Console](https://platform.claude.com/settings/keys) for a single workspace. The server sends no workspace ID, so the API refuses every request made with a key that is not scoped to one workspace. You can give the key an expiration; a request with an expired key fails as a rejected key.

To save the key:

1. In a supported document, open Code Actions (Zed: `editor: toggle code actions` from the Command Palette; VS Code: Quick Fix) and choose `Anthropic API key…`.
2. Run `Save Anthropic API key`. A terminal window of the OS opens and asks for the key.
3. Paste the key and press Enter. The terminal does not show what you paste. Pressing Enter without a key saves nothing.
4. When the terminal reports that the key was saved, press Enter and return to your editor. The next translation uses the key, without a language server restart.

While no usable key is saved, `Anthropic API key…` is the only Code Action of the server. While one is saved, the menu has these items instead:

- `Replace Anthropic API key`: open the same terminal to save another key in place of the saved one.
- `Remove Anthropic API key`: after you confirm, delete the key file from your computer, cancel the translations in progress, and discard the translations already shown. The key stays valid until you delete it in the Claude Console.

While a key is saved, the menu appears in Markdown and Plain Text documents, and in other documents only in a range whose translation failed, such as with a rejected key. To replace or remove the key at another time, open a Markdown or Plain Text file.

### When no terminal window opens

The server opens Terminal on macOS and a new console window on Windows. On Linux it uses the first of these that starts:

- `xdg-terminal-exec` and `x-terminal-emulator`, which open the terminal chosen on the system
- `gnome-terminal`, `ptyxis`, `konsole`, and `xfce4-terminal`
- `kitty`, `alacritty`, `foot`, `wezterm`, and `xterm`

The notice that follows `Save Anthropic API key` or `Replace Anthropic API key` shows a command: the path of the language server, then `anthropic-key`. When no window appears, run that command in a terminal yourself:

- On Linux, when none of the terminals above starts.
- In remote development, where the server runs on the remote machine and opens no window on yours. Run the command in a terminal on the remote machine.

In PowerShell, put `&` before a path in quotation marks. The command asks for the key in the terminal it runs in and fails where there is none; it does not read the key from a pipe.

### Key file

The key is saved in the file `anthropic-api-key` in the server's credential directory. The file holds the key alone; whitespace and line breaks around the key are ignored. A file that you create or edit yourself is read the same way. The server checks the directory and the file each time it needs the key, and reads the file again when it has changed.

| OS | Key file |
| --- | --- |
| Windows | `%LOCALAPPDATA%\translation-lsp\anthropic-api-key` |
| macOS | `~/Library/Application Support/translation-lsp/anthropic-api-key` |
| Linux | `$XDG_CONFIG_HOME/translation-lsp/anthropic-api-key`, or `~/.config/translation-lsp/anthropic-api-key` when unset |

On macOS and Linux, the directory must have mode `0700` and the file mode `0600`, exactly, and neither may be a symbolic link. On Windows, neither may be a symbolic link; the server does not check who can access them.

The command creates the directory and the file that way. It does not change a directory that exists with other permissions: it saves nothing and reports what the directory must be.

The key reaches the file from the terminal. It is not written in editor settings and does not pass through an environment variable or through the messages between the editor and the server. The server also ignores `ANTHROPIC_API_KEY`: Claude Code prefers that variable over a subscription login, so exporting it for your whole shell would move your ordinary Claude Code usage to API billing.

Without a usable key the server still starts, and a translation request returns a settings error without contacting the API. The error says whether no key is saved, the file or its directory is not private, or the file is empty or holds something besides the key.

## Cost and usage

API usage is billed to the Claude Console organization that owns the key. It is separate from the usage included in a Claude subscription. With `provider.document`, tab translations are billed at the rates of the model named there.

Comment Hover, symbol Hover in VS Code, and automatic Markdown selection send requests without a confirmation, as described under [Usage](../usage.md).

The `Anthropic API key…` menu saves, replaces, and removes the key. It has no usage command; usage is shown in the Claude Console.

## What is sent

The text submitted for translation is described under [What is sent](../usage.md#what-is-sent).

Each request goes to `https://api.anthropic.com/v1/messages`. It holds the translation instructions as the system prompt and the text to translate as a single user message. To look up a word, the request holds the dictionary instructions, the term, and its line instead. Conversation history is not sent.

The output of each request is limited, and a translation that reaches its limit is reported as an error instead of being shown incomplete:

- A request asks for at most 64,000 output tokens, or fewer when the number of bytes in `translation_limits.output_kib` (1,024 per KiB) is smaller.
- A translation read in Hover also asks for at most 16,384 tokens plus 4 tokens per byte of the source, or of the line of a term. This keeps text in a comment from making the model write at length. Thinking counts toward this limit.

With [`document_split`](../configuration.md#document-split) enabled, a translation opened in a tab can be sent as one request for each part, several at once. The instructions that a part adds are described under [What is sent](../usage.md#what-is-sent). Each is a request of the form described here, with the limits of a translation opened in a tab.

## Errors and pauses

| Error | What happens | What to do |
| --- | --- | --- |
| A billing error, an unknown model, or a permission error | Automatic translation stops. The error reports the HTTP status, the API's error type, and the request ID. | Fix billing in the Claude Console, or correct `provider.model` or `provider.document.model`. Then run a selection or document translation explicitly; automatic translation resumes when it succeeds. |
| A rejected key, or a key that is not scoped to one workspace | Automatic translation stops for that key, with the same report. | Save another key from `Anthropic API key…`; the stop ends. |
| A rate limit or an overload | The request is retried once, as described under [Automatic retries](../behavior.md#automatic-retries). | — |
| The model declines a text | The request fails with the reported category. It is not retried and does not pause automatic translation. | — |

Saving, replacing, or removing the key needs no language server restart. Translations and failures kept for one key are not shown for another, and a translation that is in progress when the key changes is discarded when it completes. Changing a setting requires a language server restart.

The rules shared by every provider are described under [Pauses](../behavior.md#pauses) and [Automatic retries](../behavior.md#automatic-retries).

## Stored data

The key is stored as plain text in the file `anthropic-api-key` described under [Key file](#key-file), in the directory where the ChatGPT provider stores its credentials. The `anthropic-key` command, which the menu runs in a terminal, writes the file, and creates the directory when it is missing. `Remove Anthropic API key` deletes the file and nothing else. Otherwise the language server only reads the file.

To open Terminal on macOS, the server writes a script to the temporary directory. The script holds the path of the language server and no key, and deletes itself when Terminal runs it.

The server does not write the key to logs, error messages, notices, or anywhere else on disk.
