# OpenAI API

[日本語](../ja/providers/openai-api.md)

Select the `openai_api` provider to translate through the OpenAI API with an API key, and save the key from the `OpenAI API key…` Code Action. To use a ChatGPT plan instead, select the [ChatGPT](chatgpt.md) provider.

## Minimal settings

In Zed (`settings.json`):

```json
{
  "lsp": {
    "translation-lsp": {
      "initialization_options": {
        "provider": {
          "name": "openai_api",
          "model": "gpt-6-luna",
          "effort": "low"
        }
      }
    }
  }
}
```

In VS Code, choose `OpenAI API` in `Provider: Name` (`translationLsp.provider.name`), and optionally set `translationLsp.provider.model` and `translationLsp.provider.effort`. The other settings work as described under [Configuration](../configuration.md). The API key is not part of the settings; save it as described under [Authentication](#authentication).

## Settings

| Zed (`initialization_options`) | VS Code | Default | Rules |
| --- | --- | --- | --- |
| `provider.name` | `translationLsp.provider.name` | None | `"openai_api"` selects this provider. |
| `provider.model` | `translationLsp.provider.model` | `gpt-6-luna` | Optional. Empty values, values with whitespace or control characters, and values longer than 256 bytes are settings errors. The value is sent as written, without substituting another model. |
| `provider.effort` | `translationLsp.provider.effort` | `low` | Optional. One of `none`, `minimal`, `low`, `medium`, `high`, `xhigh`, or `max`. Every request sends it as the reasoning effort. |
| `provider.speed` | `translationLsp.provider.speed` | None | Optional. One of `auto`, `default`, `flex`, `scale`, `priority`, `fast`, or `ultrafast`, sent as the request's `service_tier`. When omitted, no `service_tier` is sent. `null` and the Anthropic-only `standard` are settings errors. |
| `provider.document` | — | None | Optional (Zed object; in VS Code, set the `translationLsp.provider.document.*` settings below). Holds the model and options for tab translations. Values are not inherited from `provider.*`; omitted values take the defaults below. Unknown fields are settings errors. |
| `provider.document.model` | `translationLsp.provider.document.model` | None | Required when `provider.document` is used. The rules of `provider.model` apply. |
| `provider.document.effort` | `translationLsp.provider.document.effort` | `low` | Optional. The same values as `provider.effort`. |
| `provider.document.speed` | `translationLsp.provider.document.speed` | None | Optional. The same values as `provider.speed`. |

The settings take the same values as those of the ChatGPT provider. Each model accepts only some of the effort values; according to the OpenAI documentation, some models reject `none` or `minimal`. Models, effort values, or speeds that your organization cannot use return an error.

Unknown fields are rejected: there is no setting for the API key or the API endpoint. To send requests elsewhere, use the [OpenAI-compatible](openai-compatible.md) provider. Restart the language server after changing these settings.

### Tab translations with another model

```json
"provider": {
  "name": "openai_api",
  "model": "gpt-6-luna",
  "effort": "low",
  "document": { "model": "gpt-6.1-sol", "effort": "medium" }
}
```

In VS Code, set `translationLsp.provider.document.model` to `gpt-6.1-sol` and `translationLsp.provider.document.effort` to `medium`. The values that `provider.document` accepts, and the defaults they take when omitted, are in the table above. The models and efforts above are examples.

What `provider.document` changes for every provider is described under [Tab translations with another model](../configuration.md#tab-translations-with-another-model).

## Authentication

Create the key on the [API keys page](https://platform.openai.com/api-keys) of the OpenAI Platform.

To save the key:

1. In a supported document, open Code Actions (Zed: `editor: toggle code actions` from the Command Palette; VS Code: Quick Fix) and choose `OpenAI API key…`.
2. Run `Save OpenAI API key`. A terminal window of the OS opens and asks for the key.
3. Paste the key and press Enter. The terminal does not show what you paste. Pressing Enter without a key saves nothing.
4. When the terminal reports that the key was saved, press Enter and return to your editor. The next translation uses the key, without a language server restart.

While no usable key is saved, `OpenAI API key…` is the only Code Action of the server. While one is saved, the menu has these items instead:

- `Replace OpenAI API key`: open the same terminal to save another key in place of the saved one.
- `Remove OpenAI API key`: after you confirm, delete the key file from your computer, cancel the translations in progress, and discard the translations already shown. The key stays valid until you delete it in the OpenAI Platform.

While a key is saved, the menu appears in Markdown and Plain Text documents, and in other documents only in a range whose translation failed, such as with a rejected key. To replace or remove the key at another time, open a Markdown or Plain Text file.

The terminal opens as for the Anthropic API key, described under [When no terminal window opens](anthropic.md#when-no-terminal-window-opens) of that page. The notice that follows `Save OpenAI API key` or `Replace OpenAI API key` shows the command to run by hand when no window appears. The command is the path of the language server, then `api-key https://api.openai.com`.

The key is saved in the file `api-key-https-api.openai.com-443` in the server's credential directory, with the same checks of the directory and the file as the [Anthropic key file](anthropic.md#key-file). The [OpenAI-compatible](openai-compatible.md) provider uses the same file when its `base_url` is on `https://api.openai.com`.

| OS | Key file |
| --- | --- |
| Windows | `%LOCALAPPDATA%\translation-lsp\api-key-https-api.openai.com-443` |
| macOS | `~/Library/Application Support/translation-lsp/api-key-https-api.openai.com-443` |
| Linux | `$XDG_CONFIG_HOME/translation-lsp/api-key-https-api.openai.com-443`, or `~/.config/translation-lsp/api-key-https-api.openai.com-443` when unset |

The key reaches the file from the terminal. It is not written in editor settings and does not pass through an environment variable or through the messages between the editor and the server. The server does not read `OPENAI_API_KEY`.

Without a usable key the server still starts, and a translation request returns a settings error without contacting the API.

## Cost and usage

API usage is billed to the OpenAI Platform organization that owns the key. It is separate from the usage included in a ChatGPT plan. With `provider.document`, tab translations are billed at the rates of the model named there.

Comment Hover, symbol Hover in VS Code, and automatic Markdown selection send requests without a confirmation, as described under [Usage](../usage.md).

The `OpenAI API key…` menu saves, replaces, and removes the key. It has no usage command; usage is shown in the OpenAI Platform.

## What is sent

The text submitted for translation is described under [What is sent](../usage.md#what-is-sent).

Each request goes to `https://api.openai.com/v1/responses` with `store` set to `false`. It holds the translation instructions and, as a single user input, the text to translate. To look up a word, the request holds the dictionary instructions, the term, and its line instead. Conversation history is not sent.

The output of each request is limited, and a translation that reaches its limit is reported as an error instead of being shown incomplete:

- A translation read in Hover asks for at most 16,384 output tokens plus 4 tokens per byte of the source, or of the line of a term. It asks for fewer when the number of bytes in `translation_limits.output_kib` (1,024 per KiB) is smaller. This keeps text in a comment from making the model write at length. Reasoning counts toward this limit.
- A translation opened in a tab sends no token limit and is bounded by `translation_limits.output_kib`.

With [`document_split`](../configuration.md#document-split) enabled, a translation opened in a tab can be sent as one request for each part, several at once. The instructions that a part adds are described under [What is sent](../usage.md#what-is-sent). Each is a request of the form described here, with the limits of a translation opened in a tab.

## Errors and pauses

| Error | What happens | What to do |
| --- | --- | --- |
| An exhausted quota, an unknown model, a value the model does not accept for `effort` or `speed`, or a permission error | Automatic translation stops. The error reports the HTTP status, the error code, and the request ID. | Correct billing in the OpenAI Platform or the settings. Then run a selection or document translation explicitly; automatic translation resumes when it succeeds. |
| A rejected key | Automatic translation stops for that key, with the same report. | Save another key from `OpenAI API key…`; the stop ends. |
| A rate limit or a server error | The request is retried once, as described under [Automatic retries](../behavior.md#automatic-retries). | — |
| The content filter stops the response | The request fails with that category. It is not retried and does not pause automatic translation. | — |

Saving, replacing, or removing the key needs no language server restart. Translations and failures kept for one key are not shown for another, and a translation that is in progress when the key changes is discarded when it completes. Changing a setting requires a language server restart.

The rules shared by every provider are described under [Pauses](../behavior.md#pauses) and [Automatic retries](../behavior.md#automatic-retries).

## Stored data

The key is stored as plain text in the file `api-key-https-api.openai.com-443` described under [Authentication](#authentication), in the directory where the ChatGPT provider stores its credentials. The `api-key` command, which the menu runs in a terminal, writes the file, and creates the directory when it is missing. `Remove OpenAI API key` deletes the file and nothing else. Otherwise the language server only reads the file.

To open Terminal on macOS, the server writes a script to the temporary directory. The script holds the path of the language server and the address `https://api.openai.com`, and no key, and deletes itself when Terminal runs it.

The server does not write the key to logs, error messages, notices, or anywhere else on disk.
