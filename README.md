# UnityPackage Tree Browser

unitypackage（zip に入ったものも）の中身をエクスプローラー風に表示して取り出す、Windows 用のツール。

Unity を起動しないまま、中のファイルを見て、要るものだけを取り出せます。

![架空の家具キットの unitypackage を開いた UnityPackage Tree Browser。左はフォルダーのツリー、中央は Prefab の一覧、右は選んだ椅子の Prefab を木目と布の色付きで 3D 表示したプレビュー](docs/images/screenshot.png)

## できること

- unitypackage を展開せずに開き、左のフォルダーのツリーと右の一覧で中を見る
- 選んだものを、エクスプローラーへのドラッグか、展開先のフォルダーへの展開で取り出す
- 画像・テキスト・Prefab とシーンの構成・3D（fbx・obj・Prefab）をプレビューで見る
- zip も開き、中の unitypackage をそのまま開く

## 入れ方

Windows 11 で動きます。[Releases](https://github.com/tokage-works/unitypackage-tree-browser/releases/latest) から、どれか1つを取ります。

| ファイル | 使い方 |
|---|---|
| `UnityPackageTreeBrowser-win-Setup.exe`（おすすめ） | 実行すると入って起動します。新しい版が出ると自動で更新します |
| `unitypackage-tree-browser.exe` | 好きな場所に置いて起動します。自動では更新しません |
| `UnityPackageTreeBrowser-win-Portable.zip` | 展開して、中の `UnityPackage Tree Browser.exe` を起動します |

## 使い方

### 開く

- unitypackage か zip をウィンドウにドロップするか、「ファイル」→「開く」（Ctrl+O）で選びます
- 最近開いたファイルは「ファイル」メニューに5つまで出ます
- exe にファイルをドロップするか、`unitypackage-tree-browser.exe <パス>` で起動しても開けます
- 起動するたびに新しいウィンドウが開くので、複数のパッケージを並べて見られます

### 中を見る

- 左のツリーをクリックするか、一覧のフォルダーをダブルクリックして移ります。Backspace か「上へ」で1つ上に戻ります
- ツリーはキーでも動けます（↑↓・←→・Home・End・PageUp・PageDown）
- 右上の検索欄は、今のフォルダーの下を名前で探します
- ファイルをダブルクリックすると、関連付けられたアプリで開きます
- 右クリック（アプリケーションキー・Shift+F10）で、開く・展開先へ展開・名前／パス／GUID のコピーができます
- スクリプト（cs・js）・DLL・実行ファイル（exe・bat など）が入っていると、ステータスバーに数が出ます。押すと、それらだけを一覧に出します（Esc で戻ります）。スクリプトと DLL は Unity にインポートすると動くので、作者を信頼できるものだけを使ってください

### スクリプトの注意する書き方

開くと、cs の中から次の書き方を探し、見つかった箇所の数をステータスバーに出します。

- 外部プログラムの起動、通信、ファイルの削除、レジストリ、Windows の機能の直接呼び出し、コードの読み込み、Base64 の復元
- Unity にインポートしただけで動く処理（`InitializeOnLoad` など）

見つかった箇所は2か所で確かめられます。

- 一覧：ステータスバーを押すと、スクリプトなどだけの一覧になり、「注意」の列に種類と数が出ます
- プレビュー：cs を選ぶと、本文の上に行番号と種類が出て、本文の該当する行に印が付きます

決まった書き方を探すだけで、悪いものかどうかは判定しません。見つからなくても、安全とは限りません。DLL の中は調べません。

### 取り出す

- **ドラッグ：** 一覧の項目か、ツリーのフォルダーをエクスプローラーへドラッグします。ツリーの一番上をドラッグすると、パッケージ名のフォルダーにまとめて出します
- **展開先へ展開：** 上の「展開先」にフォルダーを入れ、「選んだものを展開」か「すべて展開」を押します
  - 「選んだものを展開」は今のフォルダーから下の形で、「すべて展開」は `Assets/` から下の形で書き出します
  - Ctrl+E は、選んだものがあればそれだけを、無ければすべてを展開します
  - 「パッケージ名のフォルダーを作る」をオンにすると、展開先の下にパッケージ名のフォルダーを作ってその中へ出します
- .meta は出しません。要るときはツールバーの「.meta も出す」をオンにします
- 展開先が Unity のプロジェクトの中で、.meta を出さない設定のときは、展開の前に .meta も出すかを聞きます。.meta が無いと Unity が GUID を振り直し、Prefab とマテリアルなどのつながりが切れるためです
- 展開先に同じ名前のファイルがあるときは、上書きするか飛ばすかを聞きます

### プレビュー

ファイルを1つ選ぶと、右の欄に中身が出ます。

| 種類 | 出し方 |
|---|---|
| 画像（png・jpg・gif・bmp・webp・svg・tga） | 絵 |
| テキスト（cs・shader・json など）、テキスト形式のアセット（mat・asset など） | 文字（UTF-8・UTF-16・Shift_JIS） |
| Prefab・シーン | 3D（形があるとき）・構成（GameObject の親子とコンポーネント）・テキストを切り替え |
| fbx・obj | 3D |
| そのほか（音声など） | Unity が付けたプレビュー画像（あれば） |

- 3D は、ドラッグで回す・ホイールで寄る・右ドラッグで動かす・ダブルクリックで元に戻す、で動かせます
- 3D の色は、パッケージの中の .mat から、色・メインのテクスチャ・透け方だけを取ります。シェーダーは再現しないので、Unity での見た目とは違います
- Prefab・シーンの 3D には、パッケージに入っている fbx・obj・入れ子の Prefab だけを置きます

### zip

- 中のフォルダーとファイルを1つのツリーに出します。中の unitypackage はフォルダーのように開けます。unitypackage が1つだけなら、はじめから中を出します
- unitypackage 以外のファイルは、プレビュー（画像・テキスト）と取り出しまでです。unitypackage そのものを取り出すと、.unitypackage のファイルのまま出します
- パスワード付きの zip は、中を読めません

## 制限

- プレビューの上限：テキストは先頭の 512 KB、画像は 32 MB（tga は 64 MB）、構成は 32 MB、fbx・obj は 64 MB、Prefab・シーンの 3D はモデルを合わせて 256 MB
- FBX 6 以前の古い fbx と、psd のテクスチャは出せません
- 入れ子の Prefab への上書きのうち、fbx の中の骨などへのものは、Unity 2019.1 以降のファイルでは当てられないことがあります
- `..` などで展開先の外を指すパスの項目は、表示も展開もしません
- スクリプトの注意する書き方は、4 MB までの cs だけを調べます。まだ開いていない zip の中の unitypackage は、開いたときに調べます

## 設定

ツールバーと展開先の欄の値、欄の幅、一覧の並べ方、ウィンドウの位置と大きさは、次に起動したときも覚えています。「ファイル」→「設定…」では次を選べます。

- **エクスプローラーの右クリックメニュー：** .unitypackage（と、別にチェックすれば .zip）の右クリックに「UnityPackage Tree Browser で開く」を出します
  - Windows 11 では「その他のオプションを確認」（Shift+F10）の中に出ます
  - 今のユーザーだけに登録し、管理者の権限は要りません。ダブルクリックで Unity が開く関連付けは変えません
  - 登録するのは、設定を開いた exe の場所です。exe を移したら、もう一度チェックを入れます
- **新しい版を自動で確かめる：** Setup で入れた版は、起動の数秒後と6時間ごとに確かめます。ダウンロードが済むと、ステータスバーに「再起動して v… に更新」が出ます。押さずに終了したときは、次の起動で入ります。ほかのウィンドウを開いている間は入れません
- **Esc で終了する：** Esc はふだん、メニュー・ダイアログを閉じる、処理を中止する、検索を消す、に使います。オンにすると、閉じるものが何も無いときにアプリを終了します

### ファイルの置き場

| 中身 | 場所 |
|---|---|
| 設定（settings.json）・ウィンドウの位置（window.json）・最近開いたファイル（recent.json） | `%APPDATA%\io.github.tokage-works.unitypackage-tree-browser\` |
| ログ | `%LOCALAPPDATA%\io.github.tokage-works.unitypackage-tree-browser\logs\app.log` |
| 一時ファイル | `%TEMP%\unitypackage-tree-browser\`（次に起動したときに消します） |

一時ファイルには、ドラッグや「開く」で書き出したファイルのほか、zip の中の unitypackage と 256 MB 以上の unitypackage を解いた中身も置きます（プレビューと展開を速くするため。256 MB 以上のものは、ディスクの空きが十分なときだけ）。

## ソースからビルドする

Node.js（npm）、Rust（版は `rust-toolchain.toml`）、Microsoft C++ Build Tools が要ります。

```powershell
npm install
npm run app             # 開発版をビルドして起動する
npm run build           # 配布用の exe を作る（out\unitypackage-tree-browser.exe）
npm run release:local   # Setup・Portable.zip・exe 単体を out\release\ に作る
npm test                # 画面の状態機械のテスト
npm run test:rust       # unitypackage・zip の読み込みと展開のテスト
npm run clippy
npm run check           # 別のデスクトップでアプリを起動し、操作を確かめる
npm run probe -- <unitypackage か zip> [--copy] [展開先]   # 読み込みと展開の時間を測る
npm run notices         # THIRD-PARTY-NOTICES.md を作り直す（cargo-about）
```

ビルドの出力先は `%LOCALAPPDATA%\unitypackage-tree-browser\target\` です（Dropbox の中に置かないため）。

## 作った人

tokage works（[サイト](https://tokage-lab.com/)・[X](https://x.com/vrctokage)・[BOOTH](https://tokageworks.booth.pm/)）。アプリの「ヘルプ」→「バージョン情報」からも開けます。

## ライセンス

MIT License（[LICENSE](LICENSE)）。配布物に含まれる第三者のソフトウェアのライセンスは [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md) にあります。
