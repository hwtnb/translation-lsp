# Google Cloud Translation

[English](../../providers/google-translate.md)

`google_translate` プロバイダーを選ぶと、APIキーを使い、Google Cloud Translationを通じて翻訳します。APIキーは、コードアクションの `Google Cloud API key…` から保存します。

このプロバイダーは、APIキーを使えるBasic版のAPI（v2）を使います。Advanced版（v3）と、そのTranslation LLMのモデル、用語集、カスタムモデルは、別の認証情報が要るため対応していません。

Google Cloud Translationは翻訳サービスで、言語モデルではないため、指示文を受け付けません。そのため、[送信する内容](#送信する内容)のとおり、送る文章はサーバーが整えます。また、選択した単語は、意味を調べずに翻訳します。Geminiで翻訳する場合は、[OpenAI互換](openai-compatible.md)のプロバイダーを使ってください。

## 最小の設定

Zed（`settings.json`）:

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

VS Codeでは、`Provider: Name`（`translationLsp.provider.name`）で `Google Cloud Translation` を選び、必要に応じて `translationLsp.targetLanguage` を設定します。ほかの設定は[設定](../configuration.md)のとおりに働きます。APIキーは設定に含めません。[認証](#認証)のとおりに保存してください。

## 設定項目

| Zed（`initialization_options`） | VS Code | 既定値 | 規則 |
| --- | --- | --- | --- |
| `provider.name` | `translationLsp.provider.name` | なし | `"google_translate"` でこのプロバイダーを選びます。 |

このプロバイダーには、ほかの項目はありません。`model` や `document` など、知らない項目は設定エラーです。

このプロバイダーでは、`target_language` は `ja`、`pt`、`zh-CN` のような言語コードにする必要があります。`source_language` は `auto` か言語コードです。`Japanese` のような言語名は設定エラーです。コードは、`_` を `-` にしたうえで、書いたとおりに送ります。`auto` の場合は、APIが言語を判別します。

どのコードを受け付けるかはGoogleが決めます。受け付けないコードは、APIのメッセージを添えたエラーになります。コードの一覧は、Googleの[対応言語](https://docs.cloud.google.com/translate/docs/languages)のページにあります。

設定を変更したら、言語サーバーを再起動してください。

## 認証

キーは、Google Cloudコンソールの[認証情報のページ](https://console.cloud.google.com/apis/credentials)で、Cloud Translation APIを有効にしたプロジェクトに作ってください。Gemini APIのキーは別のアドレス用に保存され、このプロバイダーでは使いません。

キーは次の手順で保存します。

1. 対応する文書でコードアクションを開き（Zedはコマンドパレットから `editor: toggle code actions`、VS Codeはクイックフィックス）、`Google Cloud API key…` を選びます。
2. `Save Google Cloud API key` を実行します。OSの端末のウィンドウが開き、キーを尋ねます。
3. キーを貼り付けてEnterを押します。貼り付けた内容は端末に表示されません。キーを入れずにEnterを押すと、何も保存しません。
4. 保存した旨が表示されたら、Enterを押してエディターに戻ります。次の翻訳からそのキーを使い、言語サーバーの再起動は要りません。

使えるキーが保存されていない間、サーバーのコードアクションは `Google Cloud API key…` だけです。保存されている間、メニューは次の項目に変わります。

- `Replace Google Cloud API key` は、同じ端末を開き、保存済みのキーを別のキーに置き換えます。
- `Remove Google Cloud API key` は、確認のあと、お使いのコンピューターからキーのファイルを削除します。進行中の翻訳は取り消し、表示済みの訳文は破棄します。キーそのものは、Google Cloudコンソールで削除するまで有効です。

キーが保存されている間、メニューはMarkdownとPlain Textの文書に出ます。ほかの文書では、キーが拒否されたときなど、翻訳に失敗した範囲にだけ出ます。それ以外のときにキーを置き換えるか削除するには、MarkdownかPlain Textのファイルを開いてください。

端末の開き方は、Anthropic APIのキーと同じで、そのページの[端末のウィンドウが開かないとき](anthropic.md#端末のウィンドウが開かないとき)で説明します。`Save Google Cloud API key` と `Replace Google Cloud API key` のあとには通知が出ます。通知には、ウィンドウが開かないときに自分で実行するコマンドが入っています。言語サーバーのパスに `api-key https://translation.googleapis.com` を続けたものです。

キーは、サーバーの認証情報のディレクトリにあるファイル `api-key-https-translation.googleapis.com-443` に保存します。ディレクトリとファイルの検査は、[Anthropicのキーのファイル](anthropic.md#キーのファイル)と同じです。

| OS | キーのファイル |
| --- | --- |
| Windows | `%LOCALAPPDATA%\translation-lsp\api-key-https-translation.googleapis.com-443` |
| macOS | `~/Library/Application Support/translation-lsp/api-key-https-translation.googleapis.com-443` |
| Linux | `$XDG_CONFIG_HOME/translation-lsp/api-key-https-translation.googleapis.com-443`。未設定の場合は `~/.config/translation-lsp/api-key-https-translation.googleapis.com-443` |

キーは、端末からファイルへ渡ります。エディターの設定には書かず、環境変数も、エディターとサーバーの間のメッセージも通りません。

使えるキーがなくてもサーバーは起動し、翻訳を依頼すると、APIへ接続せずに設定エラーを返します。

## 費用と使用量

Googleは、翻訳した文章の文字数に応じて、キーのプロジェクトの請求先アカウントに課金します。料金と無料の利用枠は、GoogleのCloud Translationの料金のページにあります。タブに開く翻訳も、ほかの翻訳と同じように送り、課金されます。

コメントのホバー、VS Codeのシンボルのホバー、Markdownの選択による自動翻訳は、[使い方](../usage.md)のとおり、確認なしに要求を送ります。

`Google Cloud API key…` のメニューは、キーの保存、置き換え、削除を行います。使用量を開くコマンドはありません。使用量と割り当ては、Google Cloudコンソールで確認できます。

## 送信する内容

翻訳のために送る文章は、[送信する内容](../usage.md#送信する内容)で説明します。APIは指示文を受け付けないため、サーバーはその文章を区切って送り、APIはそれぞれを互いに独立して訳します。区切り方はDeepL APIと同じで、そのページの[送信する内容](deepl.md#送信する内容)で説明します。コードブロックは送らず、コードとURLには訳さないよう印を付けます。

要求は `https://translation.googleapis.com/language/translate/v2` に送ります。キーはアドレスに含めず、`X-goog-api-key` ヘッダーで送ります。1回の要求に入れるのは、区切った文章128件まで、合わせて48 KiBまでです。それより長い文章は、何回かの要求に分けて順に送り、すべての要求が成功したときにだけ表示します。

`source_language` が `auto` のとき、APIは区切りごとに検出した原文の言語を返します。コメントのホバー、シンボルのホバー、Markdownの自動の選択で何かを表示するかどうかは、これで決まります。[翻訳先の言語ですでに書かれた文章](../usage.md#翻訳先の言語ですでに書かれた文章)で説明します。APIは簡体字の中国語を `zh-CN` か `zh`、繁体字の中国語を `zh-TW` で受け付けます。そのため、`zh` と `zh-CN` は同じ言語として比べ、`zh-TW` は違う言語とします。

[`document_split`](../configuration.md#文書を分けて送る) を有効にすると、別タブに開く翻訳を部分に分けて、いくつかを同時に送ることがあります。各部分は、ここで説明したとおりに区切り、それぞれの要求で送ります。

## エラーと停止

| エラー | 起きること | すること |
| --- | --- | --- |
| キーのプロジェクトでの拒否（HTTP 403）、使い切った1日の割り当て、APIが受け付けない言語コード（HTTP 400） | 自動翻訳を停止します。エラーは、HTTPの状態コード、APIが示す理由、メッセージを報告します。 | プロジェクトか設定を直します。HTTP 403では、Cloud Translation APIと課金が有効か、キーがこのAPIを呼べるかを確かめてください。そのあと、選択範囲または文書の翻訳を明示的に実行してください。それが成功すると自動翻訳を再開します。 |
| 拒否されたキー | そのキーでの自動翻訳を停止し、同じように報告します。 | `Google Cloud API key…` から別のキーを保存すると、停止は終わります。 |
| レート制限、サーバーのエラー | [自動の再試行](../behavior.md#自動の再試行)のとおり一度だけ再試行します。 | — |
| APIが印を失った、重ねた、加えた | 訳文を表示せずにエラーとして報告します。再試行せず、自動翻訳も停止しません。 | — |

キーの保存、置き換え、削除に、言語サーバーの再起動は要りません。あるキーで得た訳文と失敗の記録は、別のキーでは表示しません。キーが替わったときに進行中だった翻訳は、完了しても破棄します。設定を変更した場合は、言語サーバーの再起動が必要です。

どのプロバイダーにも共通する規則は、[停止](../behavior.md#停止)と[自動の再試行](../behavior.md#自動の再試行)で説明します。

## 保存するデータ

キーは、[認証](#認証)で説明したファイル `api-key-https-translation.googleapis.com-443` に、平文で入ります。ChatGPTプロバイダーが認証情報を保存するのと同じディレクトリです。ファイルを書くのは、メニューが端末で動かす `api-key` コマンドです。ディレクトリがなければ、このコマンドが作ります。`Remove Google Cloud API key` は、このファイルだけを削除します。それ以外では、言語サーバーはファイルを読むだけです。

macOSで「ターミナル」を開くとき、サーバーは一時ディレクトリにスクリプトを書きます。スクリプトに入るのは言語サーバーのパスとアドレス `https://translation.googleapis.com` だけで、キーは入りません。「ターミナル」が実行すると、スクリプトは自分を削除します。

サーバーがキーをログ、エラー文、通知、ディスクのほかの場所に書くことはありません。
