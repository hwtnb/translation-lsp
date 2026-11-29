# ChatGPT

[English](../../providers/chatgpt.md)

ChatGPTを使う場合は、本人のChatGPTアカウントで接続し、ChatGPTプランの利用を許可します。

## 最小の設定

Zed（`settings.json`）:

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

VS Codeでは、`Provider: Name`（`translationLsp.provider.name`）で `ChatGPT` を選び、必要に応じて `translationLsp.provider.model` と `translationLsp.provider.effort` を設定します。ほかの設定は[設定](../configuration.md)で説明するとおりに使えます。

## 設定項目

| Zed（`initialization_options`） | VS Code | 既定値 | 規則 |
| --- | --- | --- | --- |
| `provider.name` | `translationLsp.provider.name` | なし | `"chatgpt"` でこのプロバイダーを選びます。 |
| `provider.model` | `translationLsp.provider.model` | `gpt-6-luna` | 省略できます。空の値、空白や制御文字を含む値、256バイトを超える値は設定エラーです。指定した値をそのまま送り、別のモデルへ置き換えません。 |
| `provider.effort` | `translationLsp.provider.effort` | `low` | 省略できます。`none`、`minimal`、`low`、`medium`、`high`、`xhigh`、`max` のいずれかです。すべての要求に推論強度として含めます。 |
| `provider.speed` | `translationLsp.provider.speed` | なし | 省略できます。`auto`、`default`、`flex`、`scale`、`priority`、`fast`、`ultrafast` のいずれかで、要求の `service_tier` として送ります。省略した場合は `service_tier` を送りません。`null` とAnthropic用の `standard` は設定エラーです。[速度](#速度)を参照してください。 |
| `provider.document` | — | なし | 省略できます（Zedのオブジェクト。VS Codeでは下の `translationLsp.provider.document.*` を設定）。タブに開く翻訳で使うモデルと設定です。中の値は `provider.*` を引き継がず、省略すると下の既定値になります。未知の項目は設定エラーです。 |
| `provider.document.model` | `translationLsp.provider.document.model` | なし | `provider.document` を使う場合は必須です。規則は `provider.model` と同じです。 |
| `provider.document.effort` | `translationLsp.provider.document.effort` | `low` | 省略できます。選べる値は `provider.effort` と同じです。 |
| `provider.document.speed` | `translationLsp.provider.document.speed` | なし | 省略できます。選べる値は `provider.speed` と同じです。 |

モデル・推論強度・速度がアカウントで使えない場合はエラーを返します。未知の項目は拒否します。以前の `reasoning_effort` も未知の項目です。設定を変更したら言語サーバーを再起動してください。

### タブ翻訳だけ別のモデルを使う

```json
"provider": {
  "name": "chatgpt",
  "model": "gpt-6-luna",
  "effort": "low",
  "document": { "model": "gpt-6.1-sol", "effort": "medium" }
}
```

VS Codeでは、`translationLsp.provider.document.model` に `gpt-6.1-sol`、`translationLsp.provider.document.effort` に `medium` を設定します。`provider.document` の外側に書いた `effort` と `speed` は、タブ翻訳には適用されません。`provider.document` の中で省略すると、タブ翻訳の要求は推論強度 `low` を送り、`service_tier` を送りません。上のモデルと推論強度は例です。

`provider.document` を設定したときにどのプロバイダーでも変わる点は、[タブ翻訳だけ別のモデルを使う](../configuration.md#タブ翻訳だけ別のモデルを使う)で説明します。

### 速度

`speed` の値は、書いたとおりに `service_tier` として送ります。そのため、選べる値はOpenAI Responses APIの値です。`ultrafast` を使えるアカウントは限られます。FastとUltrafastは、通常の速度よりプランの使用量を多く使います。[ChatGPTの料金](https://learn.chatgpt.com/docs/pricing)を参照してください。

ChatGPTアカウント経由の応答からは、指定した速度が適用されたかどうかは分かりません。このプロバイダーでは、サーバーは速度をログに書きません。

## 認証

アカウントは次の手順でつなぎます。

1. 対応する文書でコードアクションを開き（Zedはコマンドパレットから `editor: toggle code actions`、VS Codeはクイックフィックス）、`ChatGPT account…` を選びます。
2. `Continue with ChatGPT / Choose account` を実行し、アカウントの選択肢から新規追加または保存済みの登録を選びます。
3. ブラウザで認証と利用許可を完了してください。

設定の読み込み、アカウント管理メニューを開く操作、ホバーだけでは認証を開始しません。

利用可能になると接続項目は `Change ChatGPT account` に変わり、利用許可の項目は表示されません。サインアウトはサインイン中だけ表示されます。アカウントの操作中は、コードアクションには実行中の翻訳の取り消しだけが出て、`ChatGPT account…` は出ません。

`Settings` からはアカウントのメニューを開けますが、そこで選んだ項目は `An account operation is in progress` で断られます。接続状態を読み取れない場合は `Check ChatGPT connection…` を実行し、表示された案内を確認してください。

利用可能な間、`ChatGPT account…` はMarkdownとPlain Textの文書に出ます。ほかの文書では、翻訳に失敗した範囲にだけ出ます。それ以外のときにアカウントの変更、使用量の確認、サインアウトをするには、MarkdownかPlain Textのファイルを開いてください。

アカウントのメニューには、次の項目があります。

- `Enable ChatGPT plan use` は、サインイン済みでプラン利用が許可されていない場合に使います。
- `ChatGPT Usage` は、[ChatGPTの使用量設定](https://chatgpt.com/settings/usage)を開きます。利用枠やクレジットの許可はこの設定に従います。
- `Sign out of ChatGPT` は、現在の登録のセッション終了を試み、その登録の認証情報を削除します。別の登録は残ります。通信のため終了を確認できなかった場合は案内に従ってChatGPT設定からアプリを切断できます。

認証更新で `invalid_grant` などが返された場合は、`ChatGPT account…` から `Continue with ChatGPT / Choose account` を開き、保存済みの登録を選んで再接続してください。

接続方式は[公式のSign in with ChatGPT](https://developers.openai.com/siwc/token-sharing-open-source/sign-in)に基づきます。

## 費用と使用量

ChatGPTプロバイダーではAPIキーを使えません。拡張が別の課金経路へ自動で切り替えることもありません。

利用枠はChatGPTの使用量設定で確認してください。[認証](#認証)の `ChatGPT Usage` から、その設定を開けます。

## 送信する内容

翻訳のために送る文章は、[送信する内容](../usage.md#送信する内容)で説明します。

[`document_split`](../configuration.md#文書を分けて送る) を有効にすると、別タブに開く翻訳を部分ごとに1回の要求で、いくつかを同時に送ることがあります。部分の要求に加える指示は、[送信する内容](../usage.md#送信する内容)で説明します。

## エラーと停止

認証更新で無効な認可と判明した場合を除き、失敗しても認証情報を保持します。

どのプロバイダーにも共通する規則は、[停止](../behavior.md#停止)と[自動の再試行](../behavior.md#自動の再試行)で説明します。

## 保存するデータ

認証情報は、OSごとに次のローカル設定ディレクトリへ保存します。

| OS | 認証情報の保存先 |
| --- | --- |
| Windows | `%LOCALAPPDATA%\translation-lsp\` |
| macOS | `~/Library/Application Support/translation-lsp/` |
| Linux | `$XDG_CONFIG_HOME/translation-lsp/`。未設定の場合は `~/.config/translation-lsp/` |

同じメールアドレスでも登録ごとのUUIDで区別し、再認証には元の登録を使います。

認証データは `auth.json` に保存します。登録ごとに認可IDを持ち、トークン更新では保持、再認証では更新します。トークン更新や一時的なストアのロックでキャッシュ済みの訳は破棄せず、表示前に認可を再確認します。
