# Google Cloud Translation

[日本語](../ja/providers/google-translate.md)

Select the `google_translate` provider to translate through Google Cloud Translation with an API key, and save the key from the `Google Cloud API key…` Code Action.

The provider uses the Basic edition of the API (v2), which takes API keys. The Advanced edition (v3), its Translation LLM model, glossaries, and custom models need other credentials and are not supported.

Google Cloud Translation is a translation service, not a language model: it takes no instructions. The server therefore prepares the text itself, as described under [What is sent](#what-is-sent), and a selected word is translated instead of being looked up in a dictionary entry. To translate with Gemini instead, use the [OpenAI-compatible](openai-compatible.md) provider.

## Minimal settings

In Zed (`settings.json`):

```json
{
  "lsp": {
    "translation-lsp": {
      "initialization_options": {
        "target_language": "ja",
        "provider": {
          "name": "google_translate"
        }
      }
    }
  }
}
```

In VS Code, choose `Google Cloud Translation` in `Provider: Name` (`translationLsp.provider.name`), and set `translationLsp.targetLanguage` if needed. The other settings work as described under [Configuration](../configuration.md). The API key is not part of the settings; save it as described under [Authentication](#authentication).

## Settings

| Zed (`initialization_options`) | VS Code | Default | Rules |
| --- | --- | --- | --- |
| `provider.name` | `translationLsp.provider.name` | None | `"google_translate"` selects this provider. |

The provider has no other fields. Unknown fields, such as `model` or `document`, are settings errors.

With this provider, `target_language` must be a language code, such as `ja`, `pt`, or `zh-CN`, and `source_language` must be `auto` or a language code. A language name such as `Japanese` is a settings error. The code is sent as written, with `_` written as `-`. With `auto`, the API identifies the language.

Google decides which codes the API takes. A code it does not take is reported as an error with the API's message. Google lists them on its [language support](https://docs.cloud.google.com/translate/docs/languages) page.

Restart the language server after changing these settings.

## Authentication

Create the key on the [Credentials page](https://console.cloud.google.com/apis/credentials) of the Google Cloud console, in a project where the Cloud Translation API is enabled. A key for the Gemini API is saved for another address and is not used by this provider.

To save the key:

1. In a supported document, open Code Actions (Zed: `editor: toggle code actions` from the Command Palette; VS Code: Quick Fix) and choose `Google Cloud API key…`.
2. Run `Save Google Cloud API key`. A terminal window of the OS opens and asks for the key.
3. Paste the key and press Enter. The terminal does not show what you paste. Pressing Enter without a key saves nothing.
4. When the terminal reports that the key was saved, press Enter and return to your editor. The next translation uses the key, without a language server restart.

While no usable key is saved, `Google Cloud API key…` is the only Code Action of the server. While one is saved, the menu has these items instead:

- `Replace Google Cloud API key`: open the same terminal to save another key in place of the saved one.
- `Remove Google Cloud API key`: after you confirm, delete the key file from your computer, cancel the translations in progress, and discard the translations already shown. The key stays valid until you delete it in the Google Cloud console.

While a key is saved, the menu appears in Markdown and Plain Text documents, and in other documents only in a range whose translation failed, such as with a rejected key. To replace or remove the key at another time, open a Markdown or Plain Text file.

The terminal opens as for the Anthropic API key, described under [When no terminal window opens](anthropic.md#when-no-terminal-window-opens) of that page. The notice that follows `Save Google Cloud API key` or `Replace Google Cloud API key` shows the command to run by hand when no window appears. The command is the path of the language server, then `api-key https://translation.googleapis.com`.

The key is saved in the file `api-key-https-translation.googleapis.com-443` in the server's credential directory, with the same checks of the directory and the file as the [Anthropic key file](anthropic.md#key-file).

| OS | Key file |
| --- | --- |
| Windows | `%LOCALAPPDATA%\translation-lsp\api-key-https-translation.googleapis.com-443` |
| macOS | `~/Library/Application Support/translation-lsp/api-key-https-translation.googleapis.com-443` |
| Linux | `$XDG_CONFIG_HOME/translation-lsp/api-key-https-translation.googleapis.com-443`, or `~/.config/translation-lsp/api-key-https-translation.googleapis.com-443` when unset |

The key reaches the file from the terminal. It is not written in editor settings and does not pass through an environment variable or through the messages between the editor and the server.

Without a usable key the server still starts, and a translation request returns a settings error without contacting the API.

## Cost and usage

Google charges the characters of the text it translates to the billing account of the key's project. The prices and the free usage are on Google's pricing page for Cloud Translation. Translations opened in a tab are sent and charged like any other.

Comment Hover, symbol Hover in VS Code, and automatic Markdown selection send requests without a confirmation, as described under [Usage](../usage.md).

The `Google Cloud API key…` menu saves, replaces, and removes the key. It has no usage command; usage and quotas are shown in the Google Cloud console.

## What is sent

The text submitted for translation is described under [What is sent](../usage.md#what-is-sent). Because the API takes no instructions, the server sends that text in segments, which the API translates independently of each other. The segments are made as for the DeepL API, described under [What is sent](deepl.md#what-is-sent) of that page: code blocks are not sent, and code spans and URLs are marked to stay untranslated.

Each request goes to `https://translation.googleapis.com/language/translate/v2` and carries the key in the `X-goog-api-key` header, not in the address. One request holds at most 128 segments and 48 KiB of them. A longer text is sent in several requests, one after another, and is shown only when every request has succeeded.

With `source_language` set to `auto`, the API reports the language it detected in each segment, which decides whether comment Hover, symbol Hover, and automatic Markdown selection show anything, as described under [Text already in the target language](../usage.md#text-already-in-the-target-language). The API takes `zh-CN` or `zh` for Chinese (Simplified) and `zh-TW` for Chinese (Traditional), so `zh` and `zh-CN` are compared as the same language, and `zh-TW` is not.

With [`document_split`](../configuration.md#document-split) enabled, a translation opened in a tab can be sent in parts, several at once, and each part is sent in segments as described here, in requests of its own.

## Errors and pauses

| Error | What happens | What to do |
| --- | --- | --- |
| A refusal for the project of the key (HTTP 403), an exhausted daily quota, or a language code that the API does not take (HTTP 400) | Automatic translation stops. The error reports the HTTP status, the reason the API gives, and its message. | Correct the project or the settings. For HTTP 403, check that the Cloud Translation API and billing are enabled and that the key may call the API. Then run a selection or document translation explicitly; automatic translation resumes when it succeeds. |
| A rejected key | Automatic translation stops for that key, with the same report. | Save another key from `Google Cloud API key…`; the stop ends. |
| A rate limit or a server error | The request is retried once, as described under [Automatic retries](../behavior.md#automatic-retries). | — |
| The API lost, repeated, or added a mark | The translation is reported as an error instead of being shown. It is not retried and does not pause automatic translation. | — |

Saving, replacing, or removing the key needs no language server restart. Translations and failures kept for one key are not shown for another, and a translation that is in progress when the key changes is discarded when it completes. Changing a setting requires a language server restart.

The rules shared by every provider are described under [Pauses](../behavior.md#pauses) and [Automatic retries](../behavior.md#automatic-retries).

## Stored data

The key is stored as plain text in the file `api-key-https-translation.googleapis.com-443` described under [Authentication](#authentication), in the directory where the ChatGPT provider stores its credentials. The `api-key` command, which the menu runs in a terminal, writes the file, and creates the directory when it is missing. `Remove Google Cloud API key` deletes the file and nothing else. Otherwise the language server only reads the file.

To open Terminal on macOS, the server writes a script to the temporary directory. The script holds the path of the language server and the address `https://translation.googleapis.com`, and no key, and deletes itself when Terminal runs it.

The server does not write the key to logs, error messages, notices, or anywhere else on disk.
