# 開発

[English](../../development/README.md)

このページは、拡張と言語サーバーを開発する人のためのものです。実行する検証、モックのプロバイダーとサンプル、CIとリリース、依存関係の方針などを説明します。サーバーがコメントをどう読むかは、[コメントの読み取り](comment-readers.md)で説明します。

## 検証

各クレートはRust Edition 2024です。仮想ワークスペースには依存関係リゾルバーのバージョン3を使います。

- ネイティブ言語サーバーと `xtask` にはRust 1.100以降が必要です。古い最低対応Rustの維持より依存更新を優先し、必要に応じて対象クレートの要件を引き上げます。
- WASM拡張は `rust-version` を宣言しません。Cargoは、ワークスペースのメンバーのうち最も低い `rust-version` に合う依存のバージョンを、ワークスペース全体に選びます。そのため、Zedの登録先が使う古いコンパイラーを拡張に宣言すると、ネイティブ言語サーバーの依存まで古いバージョンになります。拡張がそのコンパイラーでビルドできることは、CIで確かめます。

`Cargo.lock` をバージョン管理し、検証とリリースビルドは `--locked` で実行してください。

```sh
cargo fmt --all --check
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
```

リリースビルドはシンボルを除き、thin LTOを使います（`Cargo.toml`）。

## モックのプロバイダー

設定で `"provider": { "name": "mock" }` にすると、サーバーはモックのプロバイダーを使います。文章を外部へ送らず、同梱サンプルの決まった日本語訳を返すため、アカウントやAPIキーなしでZedとVS Codeでの流れを確かめられます。

モックのプロバイダーは、下のコメントのサンプルと「モック」と書いたサンプル、その改行の違い、語 `retry_count` だけに対応します。ほかの本文や日本語以外の訳先ではエラーを返します。`hover.header` を有効にすると、ホバーの見出しに `Mock translation (fixed sample)` と表示します。

### コメントのサンプル

次のサンプルのコメントにマウスポインターを重ねてください。

| 言語 | サンプル |
| --- | --- |
| Rust | [samples/comment.rs](../../../samples/comment.rs)。コメントの `Settings` のメニューを開いたままでも、コメントにホバーすると訳文が出ます。 |
| C# | [samples/comment.cs](../../../samples/comment.cs)。通常コメントとXMLドキュメントコメント、無効な分岐、補間式の例 |
| C、C++ | [samples/comment.c](../../../samples/comment.c)、[samples/comment.cpp](../../../samples/comment.cpp)。Doxygenコメント、行の継ぎ足し、桁区切り、C++の生文字列を含む |
| JavaScript、JSX | [samples/comment.js](../../../samples/comment.js)、[samples/comment.jsx](../../../samples/comment.jsx) |
| TypeScript、TSX | [samples/comment.ts](../../../samples/comment.ts)、[samples/comment.tsx](../../../samples/comment.tsx) |
| Python | [samples/comment.py](../../../samples/comment.py)。コメントとドキュメンテーション文字列 |
| Go、Java、Kotlin | [samples/comment.go](../../../samples/comment.go)、[samples/comment.java](../../../samples/comment.java)、[samples/comment.kt](../../../samples/comment.kt) |
| Swift、Ruby | [samples/comment.swift](../../../samples/comment.swift)、[samples/comment.rb](../../../samples/comment.rb) |
| PHP、SQL | [samples/comment.php](../../../samples/comment.php)、[samples/comment.sql](../../../samples/comment.sql) |
| HTML | [samples/comment.html](../../../samples/comment.html)。HTMLのコメントと、スクリプトとスタイルシートの中のコメント |
| CSS、SCSS | [samples/comment.css](../../../samples/comment.css)、[samples/comment.scss](../../../samples/comment.scss) |
| Vue.js、Svelte、Astro | [samples/comment.vue](../../../samples/comment.vue)、[samples/comment.svelte](../../../samples/comment.svelte)、[samples/comment.astro](../../../samples/comment.astro) |
| XML、Lua、Zig | [samples/comment.xml](../../../samples/comment.xml)、[samples/comment.lua](../../../samples/comment.lua)、[samples/comment.zig](../../../samples/comment.zig) |
| Protocol Buffers、GraphQL、メイクファイル | [samples/comment.proto](../../../samples/comment.proto)、[samples/comment.graphql](../../../samples/comment.graphql)、[samples/Makefile](../../../samples/Makefile) |
| Clojure、Haskell | [samples/comment.clj](../../../samples/comment.clj)、[samples/comment.hs](../../../samples/comment.hs) |
| OCaml | [samples/comment.ml](../../../samples/comment.ml)、[samples/comment.mli](../../../samples/comment.mli) |
| Scala、Dart | [samples/comment.scala](../../../samples/comment.scala)、[samples/comment.dart](../../../samples/comment.dart) |
| Elixir | [samples/comment.ex](../../../samples/comment.ex)。コメントとドキュメント |
| Terraform、Terraform Vars、HCL | [samples/comment.tf](../../../samples/comment.tf)、[samples/comment.tfvars](../../../samples/comment.tfvars)、[samples/comment.hcl](../../../samples/comment.hcl) |
| Nix | [samples/comment.nix](../../../samples/comment.nix) |
| Prisma | [samples/comment.prisma](../../../samples/comment.prisma) |
| Gleam | [samples/comment.gleam](../../../samples/comment.gleam) |
| Erlang | [samples/comment.erl](../../../samples/comment.erl) |
| CMake | [samples/comment.cmake](../../../samples/comment.cmake) |
| GLSL | [samples/comment.frag](../../../samples/comment.frag) |
| F# | [samples/comment.fsx](../../../samples/comment.fsx) |
| Lean | [samples/comment.lean](../../../samples/comment.lean) |
| JSON、JSONC | [samples/comment.json](../../../samples/comment.json)、[samples/comment.jsonc](../../../samples/comment.jsonc)。`comment.json` のコメントは、ZedのJSONの言語サーバーが問題として報告しますが、ホバーは同じように翻訳します。 |
| YAML、TOML | [samples/comment.yaml](../../../samples/comment.yaml)、[samples/comment.toml](../../../samples/comment.toml) |
| シェルスクリプト、PowerShell | [samples/comment.sh](../../../samples/comment.sh)、[samples/comment.ps1](../../../samples/comment.ps1) |
| Dockerfile、Docker Compose | [samples/Dockerfile](../../../samples/Dockerfile)、[samples/compose.yaml](../../../samples/compose.yaml) |

### ほかのサンプル

| サンプル | プロバイダー | 確かめること |
| --- | --- | --- |
| [samples/hover.rs](../../../samples/hover.rs)、[samples/hover.java](../../../samples/hover.java)、[samples/hover.py](../../../samples/hover.py) | モック | 訳文の見出し、リスト、表、コード、URLをホバーがどう表示するか。`hover.java` にはJavadocのコメントが、`hover.py` には節のあるドキュメンテーション文字列があります。`hover.rs` の `report` のコメントには `--`、引用符、`...` があり、CodeLensのカードでも書いたとおりに表示されます。 |
| [samples/paragraph.md](../../../samples/paragraph.md) | モック | 段落を選択し、コードアクションの `Translate selection to Japanese (ja)` を実行してから、選択範囲にマウスポインターを重ねます。単語の説明を見るには、`retry_count` だけを選択して、同じ操作を実行します。モックのプロバイダーでは、Markdownは手動実行が必要です。 |
| [samples/document.txt](../../../samples/document.txt) | モックと実際 | プレーンテキストのサンプルです。最初の段落は `paragraph.md` の段落と同じで、モックのプロバイダーで選択の翻訳と単語の説明を試せます。その後の2つの段落は、実際のプロバイダーでタブでの翻訳を試すためのものです。 |
| [samples/document.md](../../../samples/document.md) | 実際 | タブで開いた翻訳がMarkdownを保つことと、コードだけやリンク先だけを選択しても自動の翻訳が始まらないこと。サンプルには、見出し、リスト、表、コードブロック、行の中のコード、強調と、3種類のリンクがあります。`https` のURL、文書の中の見出し、同じフォルダーのファイルへのリンクです。 |
| [samples/languages.rs](../../../samples/languages.rs) | 実際 | 翻訳先の言語だとしてホバーが訳さないのがどのコメントか。[翻訳先の言語ですでに書かれた文章](#翻訳先の言語ですでに書かれた文章)を参照してください。 |
| [samples/languages.md](../../../samples/languages.md) | 実際 | `features.automatic_selection` を `true`、`target_language` を `ja` にして段落を選択すると、日本語の2つの段落にはホバーが出ず、英語の段落には出ること。 |
| [samples/long-document.md](../../../samples/long-document.md) | モック | 部分に分けて送る翻訳。[部分に分けて送る翻訳](#部分に分けて送る翻訳)を参照してください。 |
| [samples/context-limit.md](../../../samples/context-limit.md) | 実際 | お使いのコンピューターのモデルのコンテキストを確かめるための長い文書。コンテキストはコンピューターによって違い、変えることもできます。`plamo_translate` で、コンテキストがこの文書より小さいときに `Translate document to Japanese (ja) and open in tab` を実行すると、コンテキストの上限のエラーになります。`document_split` を有効にすると、各部分が収まれば訳が開きます。[長い文章](../providers/plamo-translate.md#長い文章)を参照してください。 |
| [samples/repeated.rs](../../../samples/repeated.rs) | モックと実際 | 依頼を送らずに表示する訳文。[繰り返しの翻訳](#繰り返しの翻訳)を参照してください。 |
| [samples/comment.rs](../../../samples/comment.rs) | モック | VS Codeでは、コメントの後ろの `Settings` で、ウィンドウの上部にメニューの一覧が開きます。題名は `Automatic translation: On (comment Hover, symbol Hover, and automatic selection translation)` です。`Turn off automatic translation` を選ぶと、次のメニューは `Off` になります。翻訳のあと、`Delete all cached translations` はモーダルのダイアログで先に確かめ、「キャンセル」で残します。 |
| [samples/comment.rs](../../../samples/comment.rs) | Anthropic API | `anthropic_api` では、コードアクションの `Anthropic API key…` で、題名が `Anthropic API key` のメニューが開きます。`Save Anthropic API key` は、キーを尋ねる端末を開きます。キーを保存したあとの `Remove Anthropic API key` は、モーダルのダイアログで先に確かめます。どちらもAPIを呼びません。 |
| [samples/icons.rs](../../../samples/icons.rs) | モックと実際 | VS Codeで、訳文の中の `$(sync)` と `$(file)` が、ホバー、CodeLensの行、その行から開いた文で、コードの中でも書いたとおりに見えること。モックの訳文は `$(sync)` で始まります。 |
| [samples/symbol-hover.ts](../../../samples/symbol-hover.ts) | モックと実際 | VS Codeで、組み込みのTypeScriptの拡張機能を使います。`const limit` の行の `retryLimit` にホバーすると、説明の訳文が、太字、リンク、例のコードとともに出ます。`Waiting` と `url` には1文ずつ出ます。`withoutDescription` には訳文が出ず、翻訳も始まりません。`limit` の上のコメントにホバーすると、コメントの訳文だけが出ます。 |
| [samples/symbol-hover.ts](../../../samples/symbol-hover.ts) | モックと実際 | 同じ名前にもう一度ホバーすると、説明をプロバイダーに送り直さずに保存した訳文を表示します。`translationLsp.features.symbolHover` をオフにすると、名前には訳文が出なくなり、コメントには出ます。モックのプロバイダーが訳すのは、これらの説明だけです。 |

モックのプロバイダーは、「実際」とだけ書いたサンプルを訳しません。

### 翻訳先の言語ですでに書かれた文章

[samples/languages.rs](../../../samples/languages.rs)には、次のコメントがあります。

- 英語、日本語、コードとURLを含む日本語
- 英語と日本語が半分ずつのもの
- 漢字だけのもの、中国語（簡体字）
- 日本語の中に英語が1文だけある6文
- キリル文字のセルビア語。`target_language` を `sr-Latn` にすると、ホバーはセルビア語だとして隠さず、ラテン文字の訳文を表示します。

### 部分に分けて送る翻訳

`document_split` を `{"enabled": true, "chunk_kib": 1}` にします。すると、`Translate document to Japanese (ja) and open in tab` は[samples/long-document.md](../../../samples/long-document.md)を4つの部分に分けて送ります。そのうち1つは節 `Closing connections` の途中から始まり、この節のコードブロックには `#` で始まる行があります。

モックのプロバイダーは、このサンプルを部分に分けて送ったときだけ訳します。`document_split` がないときや、`chunk_kib` が大きくて分かれないときは、1つのまま送ります。そのときは、同梱のサンプルしか扱えないという誤りを返します。

### 繰り返しの翻訳

[samples/repeated.rs](../../../samples/repeated.rs)には、`comment.rs` のコメントを2つと、実際のプロバイダー用のドキュメントコメントを2つ入れています。片方にホバーしてからもう片方にホバーすると、2つ目は依頼を送らずに表示します。[キャッシュ](../behavior.md#キャッシュ)で説明するとおりです。[`disk_cache`](../configuration.md#ディスクキャッシュ) を有効にすると、言語サーバーを起動し直したあとも依頼を送らずに表示します。

モックのプロバイダーで `disk_cache` を有効にすると、そのフォルダーのファイルの数を前後で数えて、タブが新しく送った部分の数を確かめられます。例えば、次のようにします。

1. `document_split` を `long-document.md` のときと同じにして、そのサンプルをタブに翻訳します。
2. リストの項目を1つ消してから、もう一度翻訳します。
3. 変わった部分の1つ分だけファイルが増えます。モックのプロバイダーは、短くなった部分も訳します。

ほかの場合には、ファイルの数は依頼の数になりません。やり直しはファイルを置き換え、DeepL APIやGoogle Cloud Translationは1つの翻訳に複数の依頼を送ることがあります。

### stdioのテストの引数

stdioのテストは、実行ファイルを `--mock-delay-ms <ミリ秒>`、`--mock-fail`、`--mock-timeout-ms <ミリ秒>`、`--mock-same-language`、`--mock-log-requests` 付きで起動します。それぞれ、モックの翻訳を遅らせる、失敗させる、期限を指定の値にする、自動の翻訳で文章をすでに翻訳先の言語だとする、翻訳する文章ごとに標準エラーへ1行書く、の働きをします。これらの引数はモックのプロバイダーにだけ効きます。

## VS Codeの拡張

`vscode-extension` には、TypeScriptで書いたVS Codeの拡張があります。設定に書いた場所のサーバーを、書いていなければ自分の `server` フォルダーのサーバーを起動し、サーバーが送るものをVS Codeの部品で見せます。Node.js 22.18以降で、そのディレクトリで次のコマンドを実行します。

```sh
npm ci
npm run check
npm run lint
npm run format:check
npm test
npm run package
```

`check` は型を検査します。`lint` はOxlintを実行し、待たないPromiseを禁じる規則のような、型を使う規則も見ます。警告が1つでもあれば失敗します。`format:check` は `src`、`test`、`scripts` がOxfmtの整形のとおりであることを確かめます。整形は `npm run format` で行います。

`test` はVitestを使い、VS Codeを起動せずに、拡張が送る設定、翻訳した文言、訳文のコメント欄の書き手名、サーバーの見つけ方と起動と停止、下で説明するライセンスの表示を確かめます。`package` はRolldownで拡張をビルドし、ライセンスの表示を書き、`translation-lsp.vsix` を作ります。これは開発用のパッケージで、サーバーを含みません。リリースのパッケージは[リリースのパッケージ](#リリースのパッケージ)で説明します。

拡張の設定は `package.json` に、プロバイダーごとに使う設定は `src/providers.json` にあります。サーバーのテストは両方を読みます。各サーバー設定に対応するVS Codeの設定がちょうど1つあることと、その既定値を確かめます。言語別設定の既定値は空のオブジェクトです。プロバイダー設定では、空文字列か `auto` でサーバーの既定値を使います。

各プロバイダーが自分の行にある設定を受け付け、ほかを断ることも検査します。`activationEvents` が `zed-extension/extension.toml` のすべての言語と下の読み替え対象のVS Codeの言語IDだけに一致することも確かめます。

VS Codeで拡張を確かめるときは、専用のユーザーデータのディレクトリと拡張のディレクトリを指定してVS Codeを起動します。ふだんの設定と拡張とは分けておけます。

```sh
code --user-data-dir <ディレクトリ> --extensions-dir <ディレクトリ> --install-extension translation-lsp.vsix
```

同じ2つのオプションとサンプルのフォルダーを付けてもう一度起動し、`settings.json` で `translationLsp.server.path` をビルドしたサーバーに、`translationLsp.provider.name` を `mock` にします。設定エディターには `mock` は出ません。

開発用のパッケージをふだんのVS Codeで使うときは、コマンドパレットで `Extensions: Install from VSIX…` を実行し、`translation-lsp.vsix` を選びます。続けて、設定エディターで `Server: Path` に、ビルドしたサーバーの絶対パスを書きます。

### 拡張のライセンスの表示

`out/extension.js` には、Rolldownが足す補助のコードに続いて、`vscode-languageclient` と、それが使うnpmのパッケージのコードが入っています。ビルドはソースマップも書きます。ソースマップはパッケージには入りません。それらのnpmのパッケージのファイルは載りますが、Rolldownの補助のコードは載りません。`vsce` がビルドのあとに実行する `npm run notices` は、これを読み、それぞれのパッケージとRolldownのライセンスのファイルと表示を `THIRD_PARTY_LICENSES.txt` に書きます。このファイルは生成するもので、リポジトリには置きません。

`notices` は、ライセンスのファイルを持たないパッケージ、`scripts/notices.mts` の `ACCEPTED` にないライセンスを掲げるパッケージ、`node_modules`、`src`、`package.json` のどれでもないソースマップのファイルで失敗します。そのライセンスを読んで確かめてから、そこに足してください。CIのジョブは `npm run package` の中で `notices` を実行します。

### リリースのパッケージ

リリースには、配布対象ごとに拡張のパッケージがあります。名前は `vscode-translation-lsp-v<バージョン>-<対象>.vsix` で、対象は `darwin-arm64` のような `vsce` の対象の名前です。配布対象ごとのその名前は、`xtask/src/source.rs` の `vscode_target` が決めます。各パッケージは `server/` に、その配布対象のリリースのアーカイブのサーバーと、アーカイブの `LICENSE` と `THIRD_PARTY_LICENSES.txt` を持ちます。

`package-vscode` は、サーバーをビルドし直さずに、`dist` のアーカイブからパッケージを作ります。先に `vscode-extension` で `npm ci` を実行しておきます。`--target` で対象を絞れます。繰り返して複数の対象を指定できます。

```sh
cargo run -p xtask --locked -- package-vscode --target aarch64-apple-darwin
```

対象ごとに、アーカイブを一時的なフォルダーに取り出し、サーバーと2つのライセンスのファイルを `vscode-extension/server` に写し、`vsce package --target` を実行し、そのフォルダーを消します。`.vscodeignore` は `server/` を除き、`package-vscode` が `vsce` に渡すときだけ足します。そのため、途中で止まった実行が残したフォルダーは、開発用のパッケージには入りません。2つの `package-vscode` を同時に実行しないでください。同じフォルダーを使います。

続けてパッケージを検査します。パッケージのファイル、アーカイブと比べたサーバーとライセンスのファイル、macOSとLinuxのサーバーの実行の許可を見ます。マニフェストが発行者、名前、バージョン、対象を示し、プレリリースの印を持たないことも確かめます。実行しているマシン用のパッケージは、アーカイブと同じようにサーバーを起動して確かめます。検査を通ったパッケージだけが、同じ名前のものを置き換えます。

パッケージはmacOSかLinuxで作ってください。Windowsでは、macOSとLinuxのサーバーが実行の許可を失い、そのパッケージは検査で失敗します。

`checksums` は、6つのパッケージもアーカイブと照らして検査し、`SHA256SUMS` に載せます。

### 読み替えるVS Codeの言語ID

`crates/translation-lsp/src/language.rs` の `Language::of_document` は、次のVS Codeの言語IDを、コメントの読み取りと `features.languages` の設定を使う登録済みの言語へ読み替えます。設定のキーにはこれらのIDを使えません。

| VS Codeの言語ID | 読み替え先の言語 |
| --- | --- |
| `javascriptreact` | `javascript` |
| `kotlinscript` | `kotlin` |
| `proto3` | `proto` |
| `terraform-stack` | `hcl` |
| `terraform-deploy` | `hcl` |
| `terraform-test` | `hcl` |
| `terraform-mock` | `hcl` |
| `terraform-search` | `hcl` |
| `terraform-policy` | `hcl` |
| `terraform-policytest` | `hcl` |

### VS Codeの拡張のメッセージ

拡張は、`initialize` 要求の `capabilities.experimental.translationLsp` に、受け取るメッセージを名乗ります。サーバーは、値が `true` のものだけを使います。Zedのように何も名乗らないクライアントには、Zed向けの要求と文言を送ります。

| 名前 | 変わること |
| --- | --- |
| `showTranslation` | `translation-lsp.show-translation` は、カードの代わりに通知 `translation-lsp/showTranslation` を送ります。拡張は訳文と失敗理由のどちらも、コメント欄の書き手名を `Translation LSP: <言語名>` にします。言語名は `targetLanguage` をVS Codeの表示言語で引き、名前が分からなければ元の値を使います。 |
| `openSettings` | 設定を開くとき、Zedの設定ファイルを開く代わりに、要求 `translation-lsp/openSettings` を引数 `null` で送ります。成功の応答は、設定が開いたことを表します。Zedの設定を指す文言は、設定を指す文言になります。 |
| `choose` | ユーザーが開くメニュー（`Settings` や、プロバイダーのアカウントのメニュー）と、キャッシュした訳文をすべて削除する前と保存したキーを削除する前の確認は、ボタン付きのメッセージの代わりに、要求 `translation-lsp/choose` を送ります。プロバイダーが未設定のときにサーバーが自分で出す案内は、メッセージのままです。 |
| `themeIcons` | `hover.header` を有効にすると、ホバーの見出しは `$(globe) Translation LSP` になります。ホバーと `showTranslation` では、`(` の前の `$` の後ろに単語結合子を入れ、`$(` を含むURLと `#節` はリンクにしません。VS Codeが訳文からアイコンを描かないようにするためです。CodeLensの行では、アイコン名の前にバックスラッシュを入れます。 |

標準の `general.markdown.parser` が `marked` のクライアント（VS Codeがそうです）には、サーバーはMarkdownの文書の訳文を、Zedの読み方と、pulldown-cmarkをmarkedの拡張（表、取り消し線、タスクリスト）だけで読む読み方の両方で検査します。後者はmarkedに近づけた読み方です。markedには、脚注や見出しの属性など、Zedのほかの拡張がありません。

脚注は文字として表示し、markedがリンクに変えるのを防ぎます。文書の外を指すリンクについては、どちらの読み方でも宛先を原文と照合します。確認できない宛先があれば、訳文全体をコードブロックで表示します。メタデータや見出しの属性の中など、markedだけがリンクとして読む箇所にも同じ規則が適用されます。原文の別の箇所に同じ宛先のリンクがあれば、そこから宛先を確認できます。

たとえば、原文にある `https://example.com` がどちらの読み方でも訳文の本文に現れれば、そのURLはクリックできます。本文中のそれ以外の `://` や、`www.`、メールアドレスには単語結合子を入れ、markedがリンクを作るのを防ぎます。

`translation-lsp/showTranslation` の欄は次のとおりです。

| 欄 | 値 |
| --- | --- |
| `uri`、`range` | 訳文のいまの位置。 |
| `version` | 訳文が属する文書の版。拡張は、ほかの版の訳文を見せません。 |
| `failed` | 翻訳が失敗した理由を見せるとき `true`。 |
| `markdown` | 見せるMarkdown。訳文ではホバーの本文（見出しなし）、失敗では理由。 |
| `text` | コピーする文。届いたままの訳文、辞書の項目ではそのMarkdown、失敗では理由。 |
| `actions` | ボタン。`id`（`retry` または `delete`）、`title` と、クライアントが `workspace/executeCommand` で返す `command` と `arguments`。 |
| `targetLanguage` | 設定の `target_language` の書いたままの値。`ja` や `Japanese` など。拡張は、文の上の行に言語の名前を出します。 |

`translation-lsp/choose` の欄は次のとおりです。クライアントは、選ばれた選択肢の `id` を `{"id": "1"}` の形で返し、選ばずに閉じたときは `null` を返します。

| 欄 | 値 |
| --- | --- |
| `kind` | `menu` はユーザーが開いたメニューで、拡張はクイックピックで見せます。`confirm` はユーザーの操作を進める前の同意で、選択肢は同意の1つです。拡張はモーダルの警告で見せます。 |
| `message` | 1行の文。メニューの題名か、問い。 |
| `choices` | 選択肢。この要求の中で選択肢を見分ける `id` と、`title`。サーバーは `id` だけを読むので、題名が同じ選択肢があってもかまいません。 |

サーバーは応答の `id` だけを読みます。選択肢の `title` など、ほかの項目があっても結果は変わりません。どの選択肢も指さない `id`、`id` の無い応答、`null` は、何も選ばなかったものとして扱います。

拡張は、開く前に取り消された要求には、何も見せずに `null` を返します。サーバーが要求を取り消したときと、接続が終わったとき（拡張がサーバーを止めたときや再起動したとき、接続が切れたとき）は、クイックピックを閉じて `null` を返します。モーダルのダイアログは拡張から閉じられないので、ユーザーが閉じるまで残ります。そのときの答えは何も起こさず、同意が選ばれていれば、何も行わなかったことを1度知らせます。

サーバーも、`initialize` の結果の `capabilities.experimental.translationLsp.translateHover` を `true` として名乗ります。これを受け取ったクライアントは、次の2つの要求を使って、ほかの拡張機能がホバーに出す内容の翻訳をサーバーへ求められます。

| 要求 | パラメーター | 結果 |
| --- | --- | --- |
| `translation-lsp/prepareHover` | `textDocument`（`uri` と `version`）と `position`。 | 版が一致し、その言語で `features.symbol_hover` が有効で、プロバイダーが自動翻訳を受け付けられ、`position` に認識したコメントがなければ `{"proceed": true}`。それ以外は `{"proceed": false}`。 |
| `translation-lsp/translateHover` | `textDocument`（`uri` と `version`）、`position`、`contents`（空でないMarkdown文字列を16個まで、合計256 KiBまで）。 | 範囲なしのMarkdownを持つLSPの `Hover`。表示できるものがなければ `null`。 |

VS Codeの拡張は、ホバーが始まってから150 ms待ち、`prepareHover` で確かめてから、最大2秒かけてほかの拡張機能のホバーを集め、`translateHover` を送ります。内容は1つずつ翻訳し、表示できるものがなければ `null` を返します。

## CIとリリース前の確認

[CIワークフロー](../../../.github/workflows/ci.yml)には3つのジョブがあります。

- **Verify** は、Windows、macOS、Linuxそれぞれで動きます。fmt、ワークスペース全体のテスト、Clippy、ネイティブとWASMのリリースビルドを実行します。テストは1つずつ実行します（`RUST_TEST_THREADS` が `1`）。時間を測るテストが、ほかのテストとランナーのCPUを取り合わないようにするためです。
- **Distribution contracts and registry compiler** は、Linuxで動きます。Zedの登録先のコンパイラー（現在はRust 1.90）でWASM拡張をビルドし、下で説明する `xtask` の検査を実行します。
- **VS Code extension** は、Linuxで動きます。VS Codeの拡張の型を検査し、リンターと整形の検査を実行し、テストを実行し、`.vsix` を作ります。

拡張の依存が登録先より新しいコンパイラーを必要とするようになったら、登録先との互換性をどう保つかを改めて決めてください。

[配布物を用意するワークフロー](../../../.github/workflows/release-assets.yml)は、配布対象ごとに梱包用のコマンドを実行し、続けて `package-vscode` でアーカイブからVS Codeのパッケージを作ります。`draft-release` を有効にして起動すると、6本のアーカイブ、6つのVS Codeのパッケージ、`SHA256SUMS` を付けた下書きのリリースを作ります。拡張は、自分と同じバージョンのGitHubリリースからサーバーを取得します。そのため、そのリリースを公開してから、そのバージョンをZedに登録してください。

[公開のワークフロー](../../../.github/workflows/publish-vscode.yml)は、公開済みのリリースのVS Codeのパッケージを、Visual Studio MarketplaceとOpen VSXに公開します。下書きを公開してから、`v1.2.3` のようなリリースのタグを指定して手で起動します。下書きのままなら失敗します。

1つ目の作業は公開できず、リリースからアーカイブ、パッケージ、`SHA256SUMS` を取得します。タグをチェックアウトし、`check-release` で、それぞれが `SHA256SUMS` と合うことを確かめ、`checksums` と同じ検査をします。検査するのは、公開するタグのソースの `xtask` です。

残りの2つの作業だけが、公開先ごとにトークンを求められます。この作業はタグのコードを実行しません。どちらも、起動したときのチェックアウトで、インストールのスクリプトを動かさずにnpmのパッケージを入れ、検査を通った6つのパッケージをチェックアウトの外のフォルダーに受け取り、それに `vsce publish --oidc` か `ovsx publish --trusted-publishing` を実行します。一方が失敗しても、もう一方は止まりません。2つ目の実行は、1つ目が終わるまで待ちます。

公開のワークフローは秘密の値を使いません。MarketplaceはTrusted Publishingでこのワークフローを受け入れます。最初に起動する前に、発行者 `hwtnb` の[発行者の管理ページ](https://marketplace.visualstudio.com/manage)で、Trusted Publishingのポリシーを1度作ってください。リポジトリの持ち主に `hwtnb`、リポジトリに `translation-lsp`、ワークフローに `publish-vscode.yml` を入れ、環境は空にします。リポジトリかワークフローのファイルの名前を変えたら、ポリシーを作り直す必要があります。

Open VSXも、Trusted Publishingでこのワークフローを受け入れます。Open VSXの[Trusted Publishers](https://open-vsx.org/user-settings/trusted-publishers)のページで、拡張 `hwtnb.translation-lsp` に、同じ持ち主、リポジトリ、ワークフローを登録し、環境は空にします。リポジトリかワークフローのファイルの名前を変えたら、こちらも登録し直す必要があります。

途中で失敗したら、もう一度起動してください。`--skip-duplicate` により、`vsce` と `ovsx` は、公開先がその対象でそのバージョンを持っているパッケージを飛ばし、残りを公開します。

1 OSでの成功だけを他OSの成功とは扱いません。リリース前には、3 OSのCI結果を確かめてください。さらに各OSのZedとVS Codeで、拡張を入れる、ネイティブの言語サーバーを見つけるか起動する、接続する、コメントを翻訳する、文書の翻訳を開いて保存する、を確かめてください。

### xtask

開発専用の `xtask` クレートは、ネイティブ言語サーバーとVS Codeの拡張を梱包し、リリースの元になる情報を検査し、ネイティブサーバーを計測します。CIは次の2つのコマンドを実行します。

```sh
cargo run -p xtask --locked -- check-source
cargo run -p xtask --locked -- check-notices
```

`check-source` は、`vscode-extension` のバージョン、発行者、名前も含めて、バージョン、ライセンス、配布対象が互いに合っていることと、`zed-extension/extension.toml` のダウンロードの許可がそのリポジトリのリリースを許すことを検査します。`check-notices` は、[依存ライブラリのライセンス表示](#依存ライブラリのライセンス表示)で説明する文書を生成します。梱包用のコマンドは `cargo run -p xtask --locked -- --help` で一覧できます。

#### ネイティブサーバーの計測

リポジトリのルートで、リリース版のビルドと計測を実行します。

```sh
cargo build -p translation-lsp --release --locked
cargo run -p xtask --locked -- bench
```

既定では、`CARGO_TARGET_DIR` または `target` の `release` にある `translation-lsp`（Windowsでは `translation-lsp.exe`）を計測します。2つのリリース版を比べるには、両方の実行ファイルのパスを指定します。対象トリプル名のディレクトリなど、別の場所にビルドした実行ファイルにも `--server` を使います。

```sh
cargo run -p xtask --locked -- bench \
  --server /path/to/before/translation-lsp \
  --server /path/to/after/translation-lsp \
  --input typescript --runs 5
```

既定では実行ファイルと入力の組み合わせごとに4回測ります。回数は `--runs` で変えられます。入力はTypeScript、JavaScript、C、Python、Rustのソースを生成します。入力を絞るには `--input` を使います。複数の入力を選ぶときは繰り返し指定します。計測前に実行ファイルごとに空の文書で1回動かし、計測では各回で先に動かす実行ファイルを入れ替えます。

時間の表には、起動から `initialize` の応答まで、`initialize` 要求自体、文書を開いた直後、編集なし、1文字編集後、閉じた後の各CodeLens要求の中央値と範囲を表示します。各要求は書き込みが終わってから応答本文の最後のバイトを受け取るまでを測ります。JSONの読み取りとCodeLensの検査は計時後に行います。既定では、モックのプロバイダーと専用の一時ホームを使い、ディスクキャッシュを無効にします。

macOSとLinuxでは、`cargo run -p xtask --locked -- bench --disk-cache` で、空のディスクキャッシュを繰り返し検索する費用を測れます。入力はTypeScriptで、1回の計測につき1文字の編集を50回行います。各CodeLensの応答から次の編集や文書を閉じるまで150 ms以上待ちます。裏で動く検索が次の編集に間に合わないと、CPU時間に含まれる検索の回数は編集の回数より少なくなることがあります。

編集後の応答時間は全50回を集計し、CPU時間は計測1回ごとのuserとsystemを表示します。macOSは `/usr/bin/time -p` でサーバーが終了するまでを測り、起動に使うシェルのCPU時間もわずかに含みます。Linuxは終了要求前に `/proc/<pid>/stat` を読み、`getconf CLK_TCK` で秒に換算します。

メモリの表には、起動からのピークをMiBで表示します。ピークは、閉じた文書へのCodeLensの応答を受け取った直後に取得します。`--settle SECONDS` を指定すると、その応答から指定秒数が経過した時点の現在値も表示します。macOSではメモリを解放してからphysical footprintが下がるまで数秒かかることがあります。macOSで現在値を比べるときは10秒ほど（`--settle 10`）待ちます。

macOSでは `/usr/bin/footprint` でphysical footprintを取得します。Linuxでは `/proc/<pid>/status` でピークRSS（`VmHWM`）と現在のRSS（`VmRSS`）を取得します。RSSはphysical footprintとは異なる指標です。Windowsではメモリを取得できないと表示し、`--settle` を指定しても待ちません。値を取得できなかった回は理由を表示し、該当する集計から除きます。

### テストが触れるもの

テストは実際のAPIを呼ばず、利用者の認証情報のディレクトリも読みません。HTTP/OIDCのテスト用環境は合成の認証情報を使うため、ChatGPTアカウントもAPIキーも不要です。

- 言語サーバーをプロセスとして起動するテストは、モックのプロバイダー、プロバイダーなし、ループバック上の偽のサービスのいずれかで動きます。認証情報が必要な場合は合成の値を使います。サーバーにはテスト用のホームディレクトリを渡します。macOSとLinuxでは、[`disk_cache`](../configuration.md#ディスクキャッシュ) のフォルダーはその中にあります。
- Windowsは `disk_cache` のフォルダーを環境変数ではなくOSから得ます。そこでは、これらのテストは実行する利用者のキャッシュのフォルダーを使うことになります。このため、`disk_cache` を有効にするテストと `Delete all cached translations` を確定するテストはmacOSとLinuxでだけ動きます。全削除を確定すると、`disk_cache` が無効でも保存済みの訳文が消えます。同意するサーバーの単体テストは、サーバーにテスト用のディレクトリを渡すか、何も渡しません。
- 認証情報を読むプロバイダーのテストは、テスト用のディレクトリを使います。残した訳文のテストは、サーバーにテスト用のディレクトリを渡します。

同じ実行ファイルを `anthropic-key` か `deepl-key`、またはサービスのアドレスを添えた `api-key` 付きで実行すると、エディターとは通信しません。端末でAPIキーを尋ねて保存します。これらのテストはmacOSとLinuxでだけ動き、専用のホームディレクトリを使います。キー入力には擬似端末を使います。端末がない場合や引数が不正な場合のエラーも確かめます。Windowsは、認証情報のディレクトリを環境変数ではなくOSから得るためです。

`unsafe` なコードは、ワークスペースのlint `unsafe_code` がすべてのクレートで拒否します。例外はキーコマンドのテストだけです。擬似端末の操作と、制御端末を持たない子プロセスの起動に使い、必要な関数ごとに理由を記しています。

## プロバイダーの限界

PLaMo 3 Translateのチャットテンプレートは、`<|plamo:tag|>dataset<|plamo:msg|>translation` で始まる文章をそのままモデルに渡し、システムメッセージを無視します。このため、そのような文章は、`plamo_translate` が送る設定なしに訳されます。このように始まるのは、モデルのプロンプトの書式を説明する文書くらいなので、サーバーはこのままにしています。

## 残した訳文

残した訳文は鍵で引きます。鍵は、次の値から作るSHA-256です。

- `src/store/key.rs` の `FORMAT_VERSION`
- プロバイダーの `TranslationProvider::identity` がその表示先について返すもの
- `target_language` と `source_language`
- 結果の種類
- 送った文章

送る内容を、返る訳文が変わる形で直したときは、`FORMAT_VERSION` を上げます。`providers/prompt.rs` や `providers/dictionary.rs` の指示文、`providers/segments.rs` の区切り方、`providers/plamo_translate.rs` のシステムメッセージを直す場合です。直す前に残した訳文は見つからなくなり、`disk_cache` は使われないまま期限を過ぎたものを消します。

新しいプロバイダーは `identity` を実装し、設定でのプロバイダーの名前と、送る設定のうち訳文を左右するものをすべて入れます。`speed` のように応答の速さだけを変えるものと、キーのように翻訳に使うものは入れません。

ディスクのファイルは、自分の形式の版 `src/store/disk.rs` の `FILE_VERSION` も持ち、版の違うファイルは読みません。

## サイズの上限の基準

[サイズの上限](../configuration.md#サイズの上限)にある `translation_limits` の基準は、設定上の最大負荷が使うメモリを抑えるためのものです。

- 入力の合計容量で受付済みの原文を制限します。入力の個別上限は、大きな文書を許容しつつ、ホバーと選択範囲の入力を小さく保ちます。
- 出力の上限は入力より小さくしています。訳文を受け取る間は、エスケープされたSSEイベントと、訳文の複数のスナップショットも保持するためです。
- 件数とキャッシュ項目数の上限は、小さな文章が大量にある場合のスケジューラーとキャッシュの走査も制限します。
- 通信側の制限は、JSONのエスケープ・訳文の重複送信・SSEイベントの付加情報を考慮して `output_kib` に連動します。訳文のサイズとは別に通信処理量を制限し、最大量のメモリを先に確保することはありません。

## 依存関係

依存関係のバージョンは `major.minor` のCargo互換範囲で指定します。特定のバージョンに固定する場合は、互換性上の理由を記録してください。Oxcの関連クレートは同じリリース系列に揃えます。

更新時は `cargo update` によるロックファイルの差分を確認し、上記の検証とネイティブ・WASM両方のリリースビルドを実行してください。`zed_extension_api` の更新時は、対象ZedのAPI対応も確認してください。

Rustの字句解析器は、使うUnicodeのクレートを固定した版で取り込み、Rustの `char` のUnicodeの版がそれと同じでないとコンパイルできません。このため、新しいUnicodeの版に上がる字句解析器の更新には新しいRustが要ります。そのときは、上に書いた最低のRustの版も一緒に上げてください。

## 依存ライブラリのライセンス表示

サーバーの各リリースアーカイブには `THIRD_PARTY_LICENSES.txt` が入っています。内容は、その配布対象でサーバーが依存するライブラリのライセンスと、それぞれのソースの取得先です。`xtask` は梱包のときにこのファイルを生成し、リポジトリには置きません。生成には、[cargo-about](https://github.com/EmbarkStudios/cargo-about) 0.9.3を、`about.toml` とテンプレート `xtask/notices.hbs` で実行します。このバージョンは次のコマンドで導入します。

```sh
cargo install --locked --features cli cargo-about@0.9.3
```

`about.toml` には、受け入れるライセンスを列挙しています。そのどれも選べない依存があると、`check-notices` と梱包が失敗します。ライセンスを確認してから、一覧に追加してください。

`THIRD_PARTY_LICENSES.txt` には、各ライセンスを、クレートの作者が書いた文面で、著作権表示とともに載せます。cargo-aboutがクレートのライセンスファイルを自分で見つけられない場合は、`about.toml` にそのファイルを書いています。SHA-256チェックサムも書いています。

ライセンスファイルを同梱していないクレートについては、`about.toml` にGitHub上のそのクレートのリポジトリにあるファイルを指定しています。cargo-aboutは、生成のたびに、クレートが公開された時点のコミットからそのファイルを取得します。そのため、生成にはネットワーク接続が必要です。

チェックサムが合わないときと取得に失敗したとき、cargo-aboutは著作権者の名前がない標準の文面を使い、成功として終了します。この場合、`xtask` は該当するクレートの名前を挙げて失敗します。取得に失敗したときは、その前にcargo-aboutを合計3回まで実行し直します。標準の文面のままにしてよいクレートは、理由とともに `xtask/src/notices.rs` の `STANDARD_TEXT` に列挙しています。`THIRD_PARTY_LICENSES.txt` では、その文面の前にその旨を書きます。

cargo-aboutは、`about.toml` にライセンスを書いたクレートについて、クレートが宣言するライセンスの代わりにその記述を使います。チェックサムが確かめるのは、そこに指定したファイルだけです。そのため `xtask` は、クレートの宣言が `about.toml` の記述と異なるときにも失敗します。意図して宣言と異なる記述にしているクレートは、`xtask/src/notices.rs` の `DECLARED` に列挙しています。その記述を書いたときの宣言も添えています。

依存を更新したあとに `check-notices` が失敗したら、名前が挙がったクレートのライセンスファイルを読んでください。`about.toml` を変えるのは、そのあとです。次のようにします。

- ファイルが変わっていた場合は、変更の内容を確認してから、チェックサムを新しいファイルのSHA-256チェックサムに更新します。
- `about.toml` にそのクレートがない場合は、ライセンスファイルを指定する項目を追加します。
- クレートの宣言が変わっていた場合は、クレートに追加されたライセンスファイルがないかも確認してから、`about.toml` の項目を更新します。意図して宣言と異なる記述にしている項目では、`DECLARED` も更新します。

クレートのファイルは、Cargoのレジストリのソースディレクトリにあります。リポジトリのファイルは `https://raw.githubusercontent.com/<owner>/<repository>/<commit>/<path>` にあります。コミットは、クレートの `.cargo_vcs_info.json` に記録されています。`ra-ap-rustc_lexer` はそこにコミットを記録していません。クレートの説明文に書かれたコミットを `override-git-commit` に写してください。

cargo-aboutのバージョンを変えるときは、`xtask/src/notices.rs` と2つのワークフローの両方を変えてください。
