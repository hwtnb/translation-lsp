# 設定

[English](../configuration.md)

このページでは、ZedとVS CodeでのTranslation LSPの設定を説明します。プロバイダーごとの項目は、[ChatGPT](providers/chatgpt.md)、[Anthropic API](providers/anthropic.md)、[OpenAI API](providers/openai-api.md)、[OpenAI互換API](providers/openai-compatible.md)のページにあります。そのほかのプロバイダーは、[DeepL API](providers/deepl.md)、[Google Cloud Translation](providers/google-translate.md)、[PLaMo Translate](providers/plamo-translate.md)のページにあります。

## 設定を書く場所

サーバーが受け取る設定は、どちらのエディターでも同じです。Zedでは `settings.json` に書き、VS Codeでは設定エディターで選ぶほか、`settings.json` に書くこともできます。

### Zed

拡張ID・言語サーバーの設定キー・ネイティブ実行ファイル名は `translation-lsp` です。既存のZed設定の `lsp.translation-lsp.initialization_options` に次の項目を追加します。モデルは接続するアカウントで使えるものを指定してください。下記のモデルと推論強度は設定例です。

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

VS Codeでは、このページの設定はそれぞれ `translationLsp` の下の1つの設定になり、設定エディターではTranslation LSPの下に並びます。`translationLsp.features.languages` だけは `settings.json` に書き、中身にはサーバーのスネークケースの名前を使います。

空のままの設定は送らないので、サーバーの既定値になります。プロバイダーの設定は、選んだプロバイダーが使うものだけを送ります。`provider.document` の設定は、`translationLsp.provider.document.model` があるときだけ送ります。thinkingの設定が `auto` のときも送りません。

次の `settings.json` はChatGPTを選び、YAMLのコメントのホバーを切ります。モデルと推論の強さは例です。

```json
{
  "translationLsp.targetLanguage": "ja",
  "translationLsp.provider.name": "chatgpt",
  "translationLsp.provider.model": "gpt-6-luna",
  "translationLsp.provider.effort": "low",
  "translationLsp.features.languages": { "yaml": { "comment_hover": false } }
}
```

サーバーはウィンドウ全体を受け持つため、VS Codeはユーザー設定とワークスペース設定を読み、ワークスペースフォルダーや言語ごとの設定は使いません。設定エラーは、`target_language` のようにサーバーの設定名を示します。

## 翻訳する言語

| Zed（`initialization_options`） | VS Code | 既定値 | 動作 |
| --- | --- | --- | --- |
| `target_language` | `translationLsp.targetLanguage` | `"ja"` | 訳文の言語です。 |
| `source_language` | `translationLsp.sourceLanguage` | `"auto"` | 原文の言語です。`auto` では、翻訳する同じ要求の中で原語を判定します。 |

サーバーが出す画面上の表示は、`target_language` にかかわらず英語です。VS Codeでは、拡張機能自身のボタン、設定、メッセージが、VS Codeの表示言語に合わせて英語か日本語になります。

ISO 639の言語コードの値は、単独でも `zh-Hans` や `pt-BR` のように続きがあっても、`Japanese (ja)` のように英語の言語名を付けて、コードアクションの表示とプロバイダーへの指示の両方で使います。`Japanese` のようなそれ以外の値は、書いたとおりに使います。

DeepL API、Google Cloud Translation、PLaMo Translateは指示文を受け付けず、言語コードだけを使えます。[DeepL API](providers/deepl.md#設定項目)、[Google Cloud Translation](providers/google-translate.md#設定項目)、[PLaMo Translate](providers/plamo-translate.md#設定項目)の各ページの設定項目を参照してください。

## 機能の切り替え

`features` は、翻訳を始める機能とコメントのCodeLensの行を、すべての言語または言語ごとに切り替えます。各設定には `true` か `false` を指定します。既定値は `inline_comment_lens` だけが `false` で、ほかはすべて `true` です。

| Zed（`initialization_options`） | VS Code | 切り替える機能 | 言語ID |
| --- | --- | --- | --- |
| `features.comment_hover` | `translationLsp.features.commentHover` | コメントのホバーで翻訳を始める。 | 下の表の `markdown` と `plaintext` を除くすべての言語ID |
| `features.symbol_hover` | `translationLsp.features.symbolHover` | VS Codeで、[名前へのホバー](usage.md#シンボルのホバー)で翻訳を始める。Zedでは何も変わらない。 | 下の表の `markdown` と `plaintext` を除くすべての言語ID |
| `features.automatic_selection` | `translationLsp.features.automaticSelection` | 安定したMarkdownの選択から翻訳を始める。 | `markdown` |
| `features.selection_action` | `translationLsp.features.selectionAction` | コードアクションの `Translate selection to …`。 | 下の表のすべての言語ID |
| `features.document_action` | `translationLsp.features.documentAction` | コードアクションの `Translate selection to … and open in tab` と `Translate document to … and open in tab`。 | `markdown`、`plaintext` |
| `features.comment_lens` | `translationLsp.features.commentLens` | 訳文、失敗、翻訳中のどれもないコメントの[CodeLens](usage.md#codelens)の行。 | 下の表の `markdown` と `plaintext` を除くすべての言語ID |
| `features.inline_comment_lens` | `translationLsp.features.inlineCommentLens` | コードと同じ行にあるコメントの[CodeLens](usage.md#codelens)。翻訳済み、失敗、翻訳中の表示も含む。 | 下の表の `markdown` と `plaintext` を除くすべての言語ID |
| `features.languages` | `translationLsp.features.languages` | 言語IDごとの上書き設定。中身にはスネークケースの機能名を書く。 | — |

`features`、その中の各設定、`languages`、`languages` の中の各言語、言語の中の各設定は、どれも省略できます。ある言語の機能には、`languages.<言語ID>` の値を使います。その値がなければ上位の機能設定の値を使い、それもなければその機能の既定値を使います。

次の例は、タブに開く翻訳をすべての言語で止め、コメントのホバーをYAMLとTOMLで止めます（VS Codeでは `translationLsp.features.languages` に `languages` の中身だけを書き、`translationLsp.features.documentAction` を `false` にします）。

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

`comment_hover` を止めた言語では、コメントにホバーしても翻訳を始めませんが、`Translate selection to …` で始めた翻訳はホバーに表示します。`selection_action` または `document_action` を止めた言語では、そのコードアクションを一覧に出しません。取り消し、再試行、アカウントメニューのコードアクションは変わりません。`comment_lens` を止めた言語では、サーバーのメニューをファイルの1行目の上に表示します。

`languages` のキーは次の言語IDで、小文字で書きます。

| 言語 | 言語ID |
| --- | --- |
| Rust | `rust` |
| JavaScript（`.jsx` のファイルを含む） | `javascript` |
| TypeScript | `typescript` |
| TSX（`.tsx` のファイル） | `typescriptreact` |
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
| プレーンテキスト | `plaintext` |

`javascriptreact` など、これ以外のキーは設定エラーです。`languages.rust.document_action` のように、機能をその言語IDにない言語へ書いた場合も設定エラーです。

VS Codeでは、`javascript`、`kotlin`、`proto`、`hcl` の設定は、VS Codeや言語の拡張機能が付ける関連する言語ID（`javascriptreact`、`kotlinscript`、`proto3` など）にも効きます。[VS Codeでの言語対応](languages.md#vs-codeでの言語対応)を参照してください。

## ホバーの表示

`hover` は、ホバーでの訳文の表示を設定します。`hover` も、その中の各設定も省略できます。

| Zed（`initialization_options`） | VS Code | 既定値 | 指定できる値 | 動作 |
| --- | --- | --- | --- | --- |
| `hover.header` | `translationLsp.hover.header` | `false` | `true`、`false` | `true` にすると、訳文の上に見出しの `Translation LSP`、プロバイダーの注記があればその注記、区切り線を表示します。翻訳の失敗には常に見出しを付けます。 |
| `hover.format` | `translationLsp.hover.format` | `"markdown"` | `"markdown"`、`"text"` | `"markdown"` は、訳文が書いた書式を生かし、ほかの文字を書かれたとおりに表示します。`"text"` は、訳文をコードブロックの中に書かれたとおりに表示します。単語の説明は、どちらでも書式を付けて表示します。[ホバーでの訳文の表示](usage.md#ホバーでの訳文の表示)を参照してください。 |

`hover` の中のほかの設定や、ほかの値は、設定エラーになります。

## 文書を分けて送る

`document_split` は、別タブに開く翻訳を部分に分けて、いくつかを同時に送り、すべての部分が終わってから訳文を開きます。`document_split` も、その中の各設定も省略できます。`enabled` を `true` にしない限り、別タブに開く翻訳は文章を1つのまま送ります。

```json
"document_split": {
  "enabled": true,
  "parallel": 4,
  "chunk_kib": 8
}
```

| Zed（`initialization_options`） | VS Code | 既定値 | 指定できる値 | 動作 |
| --- | --- | --- | --- | --- |
| `document_split.enabled` | `translationLsp.documentSplit.enabled` | `false` | `true`、`false` | `true` にすると、`Translate document to … and open in tab` と `Translate selection to … and open in tab` は、`chunk_kib` の1.5倍より大きい文章を部分に分けて送ります。`false` のとき、ほかの設定は働きません。値の検査はします。 |
| `document_split.parallel` | `translationLsp.documentSplit.parallel` | `4` | 整数 `1`〜`8`、両端を含む | 1つの別タブの翻訳が同時に送る要求の数。 |
| `document_split.chunk_kib` | `translationLsp.documentSplit.chunkKib` | `8` | 整数 `1`〜`16384`、両端を含む | 1つの部分の大きさの目安。単位はKiB。 |

`document_split` の中のほかの設定や、ほかの値は、設定エラーになります。

文章は次のように分けます。

- Markdownは、できるところでは見出しの前で分け、1つの部分に `chunk_kib` 程度まで節をまとめます。`chunk_kib` の2倍より大きい節だけを、その中の段落、リスト、表、コードブロックの間で分けます。
- 見出しは次のブロックと一緒にし、リスト、引用、表、コードブロック、HTMLブロックは中で分けません。このため、部分が `chunk_kib` を超えることがあります。
- プレーンテキストは、空行で区切られた段落の間で分けます。
- 区切り線だけの部分のように、文字も数字もない部分は送らず、そのまま残します。

部分の訳文は文書の順につなぎ、部分の間の改行は元のまま残します。

- `document_timeout_ms` は、すべての部分を合わせた期限です。
- `translation_limits.output_kib` は、つないだ訳文に適用します。終わった部分の訳文が上限を超えた時点で翻訳を失敗にして、残りの部分を送りません。
- 1つの部分でも失敗するか、訳文が空で返ると、何も開かず、まだ終わっていない要求をやめます。

`document_split` を有効にすると、`provider.document` と同じく、タブ翻訳と範囲翻訳を別の処理として扱います。[受付と実行枠](behavior.md#受付と実行枠)を参照してください。それぞれの要求に含める内容は[送信する内容](usage.md#送信する内容)で説明します。

制限:

- 部分は別々に訳すため、同じ用語が部分によって違う言葉に訳されることがあります。
- モデルが部分を訳さずに返しても、サーバーはそれを検出しません。

## ディスクキャッシュ

`disk_cache` は、完了した訳文をメモリに加えてディスクにも置き、言語サーバーを起動し直したあとも使えるようにします。`disk_cache` も、その中の各設定も省略できます。

```json
"disk_cache": {
  "enabled": true,
  "days": 30
}
```

| Zed（`initialization_options`） | VS Code | 既定値 | 指定できる値 | 動作 |
| --- | --- | --- | --- | --- |
| `disk_cache.enabled` | `translationLsp.diskCache.enabled` | `false` | `true`、`false` | `true` にすると、完了した訳文をディスクにも書き、そこにある訳文は、起動し直したあとも含め、文章を送り直さずに表示します。`false` では訳文をメモリにだけ置き、`days` は何もしません。値の検査はします。 |
| `disk_cache.days` | `translationLsp.diskCache.days` | `30` | 整数 `1`〜`365`、両端を含む | ディスクの訳文のうち、この日数のあいだ使われなかったものを消します。 |

`disk_cache` の中のほかの設定や、ほかの値は、設定エラーになります。

CodeLensがコメントの訳文を探してファイルが見つからなかったときは、最大5分間、そのファイルの再確認を省くことがあります。期限後に編集するか文書を開き直すと、そのときの検索で、同じキャッシュを使う別のサーバーが保存した訳文を見つけられます。

訳文は、OSのキャッシュ用のフォルダーの中の `translation-lsp/translations` に置きます。APIキーのフォルダーとは別です。

| OS | フォルダー |
| --- | --- |
| macOS | `~/Library/Caches/translation-lsp/translations` |
| Linux | `$XDG_CACHE_HOME/translation-lsp/translations`。`XDG_CACHE_HOME` が未設定なら `~/.cache/translation-lsp/translations` |
| Windows | `%LOCALAPPDATA%\translation-lsp\translations` |

1つのファイルには、訳文1つ、部分に分けて送った訳文の部分1つ、単語の説明1つとそのCodeLensの行、または自動の依頼が文章をすでに翻訳先の言語だと判断した結果を入れます。ファイル名は、送った内容と訳文を左右する設定から作ったSHA-256のハッシュです。

- 送った文章と、その前後の行は書きません。単語の説明には、その単語と例文が入ります。訳文には、コードや識別子など、訳さずに残したものが入ります。
- ファイルは暗号化しません。macOSとLinuxでは、フォルダーと各ファイルを所有者だけが読み書きできるようにします。
- 失敗、未完了、取り消し、期限切れの結果は書きません。
- フォルダーを使えないときは訳文をメモリにだけ置き、失敗の種類ごとに1行をログに書きます。文章や訳文は書きません。

サーバーは、起動したあとと、その後6時間ごとに、翻訳の処理とは別にフォルダーを掃除します。`days` を超えて使われていない訳文を消し、残りが64 MiBを超える間は、使われていない期間の長いものから消します。64 MiBの上限は変えられません。依頼が訳文をメモリかディスクで見つけると、その訳文を使ったことになります。フォルダーの中のほかの名前のファイルはそのままにします。

`disk_cache` をオフにしても、ファイルは残ります。オフのまま再起動した直後でも、コードのコメントの `Settings` から `Delete all cached translations` を選べます。確認画面で `Delete` を選ぶと、ほかのプロバイダーやモデルの分も含め、保存した訳文をすべて削除します。フォルダーを手動で削除することもできます。

ほかの削除コマンドは、`disk_cache` がオンのときに削除する結果のファイルも消します。オフの間はファイルが残ります。コメントとシンボルのホバーが同じ文章を送る場合はファイルを共有するため、文書の訳文を削除すると、シンボルのホバーで使うファイルも消えることがあります。[キャッシュされた訳文の削除](usage.md#キャッシュされた訳文の削除)を参照してください。

## タイミング

翻訳のタイミング設定は省略できます。

| Zed（`initialization_options`） | VS Code | 既定値 | 指定できる値 | 動作 |
| --- | --- | --- | --- | --- |
| `hover_timeout_ms` | `translationLsp.hoverTimeoutMs` | `20000` | 整数 `1000`〜`120000`、両端を含む | ホバー要求ごとの受信時からの応答期限。キュー待ちを含む。 |
| `selection_timeout_ms` | `translationLsp.selectionTimeoutMs` | `30000` | 整数 `1000`〜`120000`、両端を含む | 保持した手動選択・Markdownバックグラウンド翻訳の実行期限。ワーカー（翻訳処理を実行するタスク）へ渡した時点から計る。 |
| `document_timeout_ms` | `translationLsp.documentTimeoutMs` | `180000` | 整数 `1000`〜`600000`、両端を含む | 別タブに開く文書・選択範囲の実行期限。ワーカーへ渡した時点から計り、キュー待ちは別。 |
| `selection_debounce_ms` | `translationLsp.selectionDebounceMs` | `450` | 整数 `100`〜`2000`、両端を含む | ネイティブサーバーが新しい選択を観測してから待つ時間。エディター側の観測待ちは別に加わる。 |
| `comment_parse_timeout_ms` | `translationLsp.commentParseTimeoutMs` | `1000` | 整数 `100`〜`60000`、両端を含む | C、C++、C#、Pythonの文書からコメントを読み取る時間の上限。読み取りを始めた時点から計る。[コメントを読み取れなかった文書](languages.md#コメントを読み取れなかった文書)を参照。 |

## サイズの上限

翻訳量の上限は `translation_limits`（VS Codeでは `translationLsp.translationLimits.*`）にまとめます。値は正の整数で、単位はKiB（1 KiB = UTF-8の1024バイト）です。文字数やトークン数ではありません。各階層のオブジェクトや項目を省略すると、その項目の既定値を補います。

| Zed（`initialization_options`） | VS Code | 既定値 | 対象 |
| --- | --- | --- | --- |
| `translation_limits.input_kib.hover` | `translationLsp.translationLimits.inputKib.hover` | `16` | 新たに開始するコメントのホバー、シンボルのホバーの1つずつの内容、Markdownバックグラウンド翻訳、ホバーに表示する手動選択の翻訳。 |
| `translation_limits.input_kib.document` | `translationLsp.translationLimits.inputKib.document` | `1024` | 別タブに開く全文・選択範囲の翻訳。 |
| `translation_limits.output_kib` | `translationLsp.translationLimits.outputKib` | `4096` | 表示先によらず、完成した訳文。 |

例えばZedで `"translation_limits": {"input_kib": {"document": 2048}}` とすると、文書入力の上限だけを2 MiBに変更します。ゼロ・負数・小数・null・未知の項目・数値以外は設定エラーになります。サーバーの実行環境で表現できない大きさも拒否します。変更後は言語サーバーを再起動してください。

明示実行で入力上限を超えると、実際のサイズ・上限・設定名を表示します。上限を超える自動選択は翻訳を開始しません。既に翻訳済みのキャッシュは、新しい翻訳要求を送らずに閲覧できます。

## 受付とキャッシュの上限

受付とキャッシュの上限も `translation_limits` の中で調整できます。

```json
"translation_limits": {
  "work": { "admitted": 8, "concurrent": 2, "documents": 1, "automatic": 3, "hover_waiters": 16 },
  "cache": { "entries": 64, "capacity_kib": 16384 }
}
```

件数はどれも正の整数です。

| Zed（`initialization_options`） | VS Code | 既定値 | 意味 |
| --- | --- | --- | --- |
| `translation_limits.work.admitted` | `translationLsp.translationLimits.work.admitted` | `8` | 実行中と待機中の翻訳の合計（取り消しを指示したものも、ワーカーが終わるまで数える）。 |
| `translation_limits.work.concurrent` | `translationLsp.translationLimits.work.concurrent` | `2` | 同時に実行する翻訳の数。 |
| `translation_limits.work.documents` | `translationLsp.translationLimits.work.documents` | `1` | タブ翻訳として同時に始める処理の数。 |
| `translation_limits.work.automatic` | `translationLsp.translationLimits.work.automatic` | `3` | 手動・タブ翻訳の依頼がなく、コメントのホバー、シンボルのホバー、自動選択によって保持する翻訳の数。 |
| `translation_limits.work.hover_waiters` | `translationLsp.translationLimits.work.hoverWaiters` | `16` | 同時に待つホバー応答の数。 |
| `translation_limits.cache.entries` | `translationLsp.translationLimits.cache.entries` | `64` | 成功・失敗・タブ用を合わせたすべての文書の項目数。 |
| `translation_limits.cache.capacity_kib` | `translationLsp.translationLimits.cache.capacityKib` | `16384` | 保存する文章の合計容量（KiB）。プロセス全体のメモリ上限ではない。 |

処理の件数は `documents <= concurrent <= admitted` と `automatic < admitted` を満たす必要があります。明示依頼の受付余地を残す制約であり、実行枠を常に空けておくものではありません。同時実行数を増やすと翻訳プロバイダーへの同時要求も増えます。

1件の最大結果を格納できるよう、キャッシュの実効容量は `cache.capacity_kib` と `output_kib` の大きい方になります。[キャッシュ](behavior.md#キャッシュ)で説明する、送った内容で引く訳文のメモリにも、これとは別に同じ2つの上限を当てはめます。シンボルのホバーの訳文には、さらに別に当てはめます。

メタデータ、原文、処理中の入力、一時ファイルはこの文章容量に含めません。既定値は連続して読む用途の出発点であり、翻訳プロバイダーや機器の測定上限ではありません。省略した入れ子の項目は既定値を使い、変更後は言語サーバーを再起動してください。

## 設定できる最大値

次の値が**設定できる最大値**です。上記の既定値とは別であり、超過する設定は黙って切り下げず、起動時に拒否します。

| Zed（`initialization_options`） | VS Code | 最大値 |
| --- | --- | --- |
| `translation_limits.input_kib.hover` | `translationLsp.translationLimits.inputKib.hover` | `1024`（1 MiB） |
| `translation_limits.input_kib.document` | `translationLsp.translationLimits.inputKib.document` | `16384`（16 MiB） |
| `translation_limits.output_kib` | `translationLsp.translationLimits.outputKib` | `16384`（16 MiB） |
| `translation_limits.work.admitted` | `translationLsp.translationLimits.work.admitted` | `64` |
| `translation_limits.work.concurrent` | `translationLsp.translationLimits.work.concurrent` | `8` |
| `translation_limits.work.documents` | `translationLsp.translationLimits.work.documents` | `8` |
| `translation_limits.work.automatic` | `translationLsp.translationLimits.work.automatic` | `63`、かつ `admitted` 未満 |
| `translation_limits.work.hover_waiters` | `translationLsp.translationLimits.work.hoverWaiters` | `256` |
| `translation_limits.cache.entries` | `translationLsp.translationLimits.cache.entries` | `4096` |
| `translation_limits.cache.capacity_kib` | `translationLsp.translationLimits.cache.capacityKib` | `262144`（256 MiB） |
| `document_split.parallel` | `translationLsp.documentSplit.parallel` | `8` |
| `document_split.chunk_kib` | `translationLsp.documentSplit.chunkKib` | `16384`（16 MiB） |
| `disk_cache.days` | `translationLsp.diskCache.days` | `365` |

組み合わせにも制限があります。現在キューが空でも、設定上の最大負荷で検証します。

- `max(input_kib.hover, input_kib.document) × work.admitted` は `262144` KiB（256 MiB）以下にします。例えば文書入力16 MiB・受付64件は拒否され、この入力上限では受付16件までです。
- `output_kib × work.concurrent` は `65536` KiB（64 MiB）以下にします。出力16 MiBなら同時実行は4件までです。

これらはサーバー側の資源保護の基準であり、機器の実測限界や翻訳プロバイダーが処理できる量を表すものではありません。開いている原文、パーサー、メモリ管理、通信バッファー、一時ファイルなどの費用もあるため、**プロセス全体のメモリ保証値ではありません**。

これを超える上限にはサーバーの変更が必要で、エディターの設定では引き上げられません。基準を決めた理由は[サイズの上限の基準](development/README.md#サイズの上限の基準)で説明します。

設定値を増やしても、モデルの入力・出力上限や翻訳期限は増えません。別タブに開く翻訳は、[`document_split`](#文書を分けて送る) を有効にしない限り、文章を1つのまま送ります。失敗・未完了・上限超過の結果を完成訳として表示・保存しません。

## 設定エラーと再起動

未知の項目、型の違う値、範囲外の数値は、英語の設定エラーを返して言語サーバーの起動を止めます。項目を省略すると既定値を使います。`provider` がないと、言語サーバーは何も翻訳せず、[プロバイダーの設定](../../README.ja.md#プロバイダーの設定)のとおりプロバイダーを選ぶよう求めます。

設定変更は実行中のサーバーには反映されません。変更後は言語サーバーを再起動してください。

- **Zed:** この拡張を使う文書で、コマンドパレットから `editor: restart language server` を実行します。[Zedの言語サーバー設定](https://zed.dev/docs/configuring-languages#configuring-language-servers)に従います。
- **VS Code:** 設定変更後の通知で「再起動」を押すか、コマンドパレットから `Translation LSP: 言語サーバーを再起動` をいつでも実行できます。再起動するまで、動いているサーバーは元の設定のまま作業を続けます。

## 翻訳モデルを変更する

1. 設定を開きます（Zedはコマンドパレットで `zed: open settings file` を実行、VS Codeは設定エディターで `Translation LSP` を検索）。
2. `provider.model`（VS Codeでは `translationLsp.provider.model`）を、使いたいモデルの識別名に変更します。
3. 必要に応じて、プロバイダーのほかの項目を[ChatGPT](providers/chatgpt.md#設定項目)、[Anthropic API](providers/anthropic.md#設定項目)、[OpenAI API](providers/openai-api.md#設定項目)、[OpenAI互換API](providers/openai-compatible.md#設定項目)、[PLaMo Translate](providers/plamo-translate.md#設定項目)のページに従って指定します。DeepL APIとGoogle Cloud Translationには、選べるモデルはありません。
4. 設定を保存し、言語サーバーを再起動します。

拡張は設定したモデルの識別名をそのまま翻訳APIへ送り、別のモデルへ自動で切り替えません。そのモデル・推論強度・速度をアカウントで使えるかどうかは、APIが判断します。

翻訳には通常のテキスト出力を使います。ChatGPTアカウント、APIキー、またはサービスで利用可能なモデルを選んでください。要求が失敗しても、拡張が別モデルへ切り替えることはありません。

### タブ翻訳だけ別のモデルを使う

タブに開く翻訳だけ別のモデルを使うには、`provider.document`（VS Codeでは `translationLsp.provider.document.*`）を設定します。`Translate selection to … and open in tab` と `Translate document to … and open in tab` は、そこに書いたモデルと設定で送ります。コメントのホバー、自動選択、手動の選択翻訳、再試行は、外側の `provider` の値を使い続けます。

`provider.document.model`（VS Codeでは `translationLsp.provider.document.model`）は必須です。`provider.document` のほかの値は省略でき、外側の設定を引き継ぎません。省略した値は、外側に何を書いていても、その項目の既定値になります。

`provider.document` で別のプロバイダーを選ぶことはできません。`provider.document` を設定すると、[受付と実行枠](behavior.md#受付と実行枠)のとおり、タブ翻訳と範囲翻訳を別の処理として扱います。

`provider.document` の中に書ける値と設定例は、各プロバイダーのページにあります。[ChatGPT](providers/chatgpt.md#タブ翻訳だけ別のモデルを使う)、[Anthropic API](providers/anthropic.md#タブ翻訳だけ別のモデルを使う)、[OpenAI API](providers/openai-api.md#タブ翻訳だけ別のモデルを使う)、[OpenAI互換API](providers/openai-compatible.md#タブ翻訳だけ別のモデルを使う)を参照してください。

## サーバーのパス

どちらのエディターでも、自分でビルドまたは取得した `translation-lsp` の実行ファイルを指定できます。

- **Zed:** `settings.json` の `lsp.translation-lsp.binary.path` を設定します。
- **VS Code:** `translationLsp.server.path`（設定エディターの `Server: Path`）を設定します。

### Zedの自動取得とキャッシュ

Zedは、次の順で最初に見つかったサーバーを起動します。

1. `lsp.translation-lsp.binary.path` に指定した実行ファイル。
2. 作業ツリーのPATHにある `translation-lsp`。
3. 拡張が取得したサーバー。

`binary.arguments` と `binary.env` は、どの方法で見つかったサーバーにも適用します。PATHにあるサーバーは、取得したサーバーより先に使われるため、拡張を更新しても置き換わりません。

1と2で見つからない場合、拡張はこのリポジトリの[GitHub Releases](https://github.com/hwtnb/translation-lsp/releases)からサーバーを取得し、拡張の作業ディレクトリに保存します。取得するのは拡張と同じバージョンのサーバーで、最新のリリースとは限りません。2回目以降の起動では保存済みのサーバーを使い、ネットワーク接続は要りません。拡張を更新すると、新しいバージョンのサーバーを取得し、ほかのバージョンのサーバーを削除します。

完了しなかった取得は破棄し、次の起動でもう一度取得します。取得の途中のサーバーを起動することはありません。取得にはZedのHTTPSダウンローダーを使います。拡張は、アーカイブをリリースの `SHA256SUMS` と照合しません。

### VS Codeの同梱サーバー

[Visual Studio Marketplace](https://marketplace.visualstudio.com/items?itemName=hwtnb.translation-lsp)と[Open VSX](https://open-vsx.org/extension/hwtnb/translation-lsp)のVS Code拡張パッケージには、利用者のシステム用のサーバーが入っています。`translationLsp.server.path` が空のままなら、拡張は同梱のサーバーを起動し、何もダウンロードしません。

`translationLsp.server.path` を書くと、拡張は同梱のサーバーの代わりにその実行ファイルを起動します。書いた場所からサーバーを起動できないときは、そのことを知らせ、どのサーバーも起動しません。VS Codeはこの値をユーザー設定からだけ読み、ワークスペースの設定からは読みません。

### 手動での導入

自分でビルドしたサーバーを使う場合、お使いの環境向けのサーバーが配布されていない場合、またはZedからGitHubに接続できない場合は、サーバーのパスを指定します。サーバーは次のどちらかで用意します。

- [サーバーをソースからビルドする](../../README.ja.md#サーバーをソースからビルドする)の手順でビルドする。
- 拡張と同じバージョンの[リリース](https://github.com/hwtnb/translation-lsp/releases)から、お使いの環境向けのアーカイブを取得して展開する。アーカイブに入っているライセンスファイルは、実行ファイルと同じ場所に残してください。

取得したアーカイブを確かめるには、そのSHA-256を、リリースの `SHA256SUMS` にある同じアーカイブの行と比べます。Linuxでは `sha256sum`、macOSでは `shasum -a 256`、PowerShellでは `Get-FileHash -Algorithm SHA256` を使います。

パスは、言語サーバーを動かすOSの絶対パスにします。Windowsでは `.exe` まで指定してください。

| OS | パスの例 |
| --- | --- |
| Windows | `C:/Users/you/src/translation-lsp/target/release/translation-lsp.exe` |
| macOS | `/Users/you/src/translation-lsp/target/release/translation-lsp` |
| Linux | `/home/you/src/translation-lsp/target/release/translation-lsp` |

WindowsのパスもJSON内では `/` で区切れます。バックスラッシュを使う場合は1文字ごとに `\\` と記述してください。空白を含むパスでも、値の中にシェル用の引用符を追加しません。

## Zedの言語サーバーの一覧

Zedで対応言語の `language_servers` を明示している場合は、既存の配列へ `"translation-lsp"` を追加してください。言語ごとの設定は[Zedの言語サーバー設定](languages.md#zedの言語サーバー設定)にあります。

Zedで特定の言語でこの拡張を止めるには、その言語の `language_servers` に `"!translation-lsp"` を書き、続けて `"..."` を書いてほかのサーバーを残します。

```json
{
  "languages": {
    "YAML": {
      "language_servers": ["!translation-lsp", "..."]
    }
  }
}
```

その言語では、ホバーの翻訳もコードアクションも出なくなります。一部の機能だけを止める場合は、[`features`](#機能の切り替え) を使います。
