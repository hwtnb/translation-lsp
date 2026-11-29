# ChatGPT

[日本語](../ja/providers/chatgpt.md)

The ChatGPT provider uses your ChatGPT account with permission to use your plan.

## Minimal settings

In Zed (`settings.json`):

```json
{
  "lsp": {
    "translation-lsp": {
      "initialization_options": {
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

In VS Code, choose `ChatGPT` in `Provider: Name` (`translationLsp.provider.name`), and optionally set `translationLsp.provider.model` and `translationLsp.provider.effort`. The other settings work as described under [Configuration](../configuration.md).

## Settings

| Zed (`initialization_options`) | VS Code | Default | Rules |
| --- | --- | --- | --- |
| `provider.name` | `translationLsp.provider.name` | None | `"chatgpt"` selects this provider. |
| `provider.model` | `translationLsp.provider.model` | `gpt-6-luna` | Optional. Empty values, values with whitespace or control characters, and values longer than 256 bytes are settings errors. The value is sent as written, without substituting another model. |
| `provider.effort` | `translationLsp.provider.effort` | `low` | Optional. One of `none`, `minimal`, `low`, `medium`, `high`, `xhigh`, or `max`. Every request sends it as the reasoning effort. |
| `provider.speed` | `translationLsp.provider.speed` | None | Optional. One of `auto`, `default`, `flex`, `scale`, `priority`, `fast`, or `ultrafast`, sent as the request's `service_tier`. When omitted, no `service_tier` is sent. `null` and the Anthropic-only `standard` are settings errors. See [Speed](#speed). |
| `provider.document` | — | None | Optional (Zed object; in VS Code, set the `translationLsp.provider.document.*` settings below). Holds the model and options for tab translations. Values are not inherited from `provider.*`; omitted values take the defaults below. Unknown fields are settings errors. |
| `provider.document.model` | `translationLsp.provider.document.model` | None | Required when `provider.document` is used. The rules of `provider.model` apply. |
| `provider.document.effort` | `translationLsp.provider.document.effort` | `low` | Optional. The same values as `provider.effort`. |
| `provider.document.speed` | `translationLsp.provider.document.speed` | None | Optional. The same values as `provider.speed`. |

Models, effort values, or speeds that your account cannot use return an error. Unknown fields are rejected, including the former `reasoning_effort`. Restart the language server after changing these settings.

### Tab translations with another model

```json
"provider": {
  "name": "chatgpt",
  "model": "gpt-6-luna",
  "effort": "low",
  "document": { "model": "gpt-6.1-sol", "effort": "medium" }
}
```

In VS Code, set `translationLsp.provider.document.model` to `gpt-6.1-sol` and `translationLsp.provider.document.effort` to `medium`. An `effort` or `speed` written outside `provider.document` does not apply to tab translations. When `provider.document` omits them, tab requests send the effort `low` and no `service_tier`. The models and efforts above are examples.

What `provider.document` changes for every provider is described under [Tab translations with another model](../configuration.md#tab-translations-with-another-model).

### Speed

The value of `speed` is sent as `service_tier` as written, so the values are those of the OpenAI Responses API. `ultrafast` is available only to some accounts. Fast and Ultrafast use more of your plan's usage than the standard speed; see [ChatGPT pricing](https://learn.chatgpt.com/docs/pricing).

Responses through a ChatGPT account do not show whether a requested speed was applied. The server writes no speed to the log for this provider.

## Authentication

To connect your account:

1. In a supported document, open Code Actions (Zed: `editor: toggle code actions` from the Command Palette; VS Code: Quick Fix) and choose `ChatGPT account…`.
2. Run `Continue with ChatGPT / Choose account`, then add a registration or choose a saved one.
3. Complete sign-in and plan permission in the browser.

Loading settings, opening the account menu, and Hover do not start an OAuth sign-in flow.

When the account is ready, the connection item becomes `Change ChatGPT account` and the plan permission item is hidden. Sign-out appears only while signed in. While an account operation runs, Code Actions list only cancellations of translations in progress, not `ChatGPT account…`.

The account menu still opens from `Settings`, but an item chosen on it is refused with `An account operation is in progress`. If the connection state cannot be read, use `Check ChatGPT connection…` and follow its message.

While the account is ready, `ChatGPT account…` appears in Markdown and Plain Text documents, and in other documents only in a range whose translation failed. To change the account, open the usage page, or sign out at another time, open a Markdown or Plain Text file.

The account menu includes:

- `Enable ChatGPT plan use`: grant plan permission when signed in without it.
- `ChatGPT Usage`: open [ChatGPT's usage settings](https://chatgpt.com/settings/usage), where your limits and credits apply.
- `Sign out of ChatGPT`: attempt to end the current registration's session and clear its local credentials. Other registrations remain. If the remote session cannot be confirmed as ended, follow the message to disconnect the app in ChatGPT settings.

If token refresh returns an unusable grant such as `invalid_grant`, choose `ChatGPT account…`, then `Continue with ChatGPT / Choose account`, and pick the saved registration to reconnect.

Authentication follows [Sign in with ChatGPT](https://developers.openai.com/siwc/token-sharing-open-source/sign-in).

## Cost and usage

The ChatGPT provider does not accept an API key, and the extension never switches to another billing route automatically.

Check usage in ChatGPT settings. The `ChatGPT Usage` item under [Authentication](#authentication) opens them.

## What is sent

The text submitted for translation is described under [What is sent](../usage.md#what-is-sent).

With [`document_split`](../configuration.md#document-split) enabled, a translation opened in a tab can be sent as one request for each part, several at once. The instructions that a part adds are described under [What is sent](../usage.md#what-is-sent).

## Errors and pauses

Failures retain credentials unless token refresh confirms an unusable grant.

The rules shared by every provider are described under [Pauses](../behavior.md#pauses) and [Automatic retries](../behavior.md#automatic-retries).

## Stored data

Credentials are stored locally in this extension's OS-specific configuration directory:

| OS | Credential directory |
| --- | --- |
| Windows | `%LOCALAPPDATA%\translation-lsp\` |
| macOS | `~/Library/Application Support/translation-lsp/` |
| Linux | `$XDG_CONFIG_HOME/translation-lsp/`, or `~/.config/translation-lsp/` when unset |

Registrations use separate UUIDs even when they share an email address; reconnect through the original registration.

Authentication data is saved in `auth.json`. Each registration has an authorization ID: token refresh preserves it, while reconnecting replaces it. Refresh and temporary store locks preserve cached translations; the server checks authorization again before displaying them.
