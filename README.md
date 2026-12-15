# UnityPackage Tree Browser

unitypackage（zip に入ったものも）の中身をエクスプローラー風に表示して取り出す、Windows 用のツール。

展開しないまま、左のフォルダーのツリーと右の一覧で中を見られます。選んだものを展開先のフォルダーへ展開するか、エクスプローラーへドラッグして取り出します。

## 必要なもの

- Windows 11（WebView2 ランタイムを使います）

ソースからビルドするときは、さらに次が要ります。

- Node.js（npm）
- Rust（版は `rust-toolchain.toml`）と Microsoft C++ Build Tools

## ビルドと起動

```powershell
npm install
npm run app      # 開発版をビルドして起動する
npm run build    # 配布用の exe を作る
```

ビルドの出力先は `%LOCALAPPDATA%\unitypackage-tree-browser\target\` です（Dropbox の中に置かないため）。配布用の exe は `target\release\unitypackage-tree-browser.exe` にでき、同じものを `out\unitypackage-tree-browser.exe` にも写します。

## 使い方

1. unitypackage か、unitypackage の入った zip をウィンドウにドロップします。「ファイル」→「開く」（Ctrl+O）でも開けます。コマンドラインで `unitypackage-tree-browser.exe <unitypackage のパス>` のように渡すか、exe にファイルをドロップして起動すると、そのパッケージを開いた状態で始まります。起動するたびに新しいウィンドウが開くので、複数のパッケージを並べて見られます。
2. 左のツリーか一覧のダブルクリックでフォルダーを移ります。Backspace か「上へ」で1つ上に戻ります。ツリーではキーでも動けます（↑↓で隣のフォルダー、→で開く・最初の子へ、←で閉じる・親へ、Home・End・PageUp・PageDown）。
3. 取り出し方は2つあります。
   - 一覧の項目か、左のツリーのフォルダーをエクスプローラーへドラッグする。選んだ項目（ツリーならそのフォルダー）と、その中身が落とした場所にできます。ツリーの一番上をドラッグすると、パッケージ名のフォルダー（`package-xxx.unitypackage` なら `package-xxx`）の中に全部を入れて取り出します。
   - 「展開先」にフォルダーを入れ、「選んだものを展開」か「すべて展開」を押す。「選んだものを展開」は今のフォルダーから下の形で、「すべて展開」は `Assets/` から下の形で書き出します。「ファイル」→「展開先へ展開」（Ctrl+E）は、選んだものがあればそれだけを、無ければすべてを展開します。「パッケージ名のフォルダーを作る」にチェックを入れると、展開先の下にパッケージ名のフォルダーを作り、その中へ展開します。

そのほかの操作：

- 一覧とツリーで右クリック（またはアプリケーションキー・Shift+F10）すると、開く・展開先へ展開・名前／パス／GUID のコピーができます。一覧の余白では「すべて展開」が出ます。
- 「ファイル」メニューに、最近開いたファイルが5つまで出ます。
- 展開先が Unity のプロジェクトの中（`Assets` と `ProjectSettings` のあるフォルダーの下）で、「.meta も出す」がオフのときは、展開の前に .meta も出すかを聞きます。.meta が無いと、Unity が GUID を振り直し、Prefab とマテリアルなどのつながりが切れるためです。

- ファイルをダブルクリックすると、一時フォルダーに書き出して、関連付けられたアプリで開きます。
- 右上の検索欄は、今のフォルダーの下にあるものを名前で探します。
- ファイルを1つ選ぶと、右のプレビューに中身が出ます。画像（png・jpg・gif・bmp・webp・svg・tga）は絵で、テキスト（cs・shader・json など。UTF-8・UTF-16・Shift_JIS）とテキスト形式の Unity のアセット（mat・asset など）は文字で出します。テキストは先頭の 512 KB まで、画像は 32 MB（tga は 64 MB）までです。中を出せない種類（音声・バイナリのアセットなど）は、Unity のプレビュー（preview.png）があればそれを出します。プレビューの欄の幅は、境目をつかんで変えられます。
- Prefab とシーン（.unity）は、GameObject の親子とコンポーネントを「構成」に出します（32 MB まで。非表示のものは薄く、入れ子の Prefab は青）。スクリプトは、パッケージにあればファイル名で出します。「テキスト」に切り替えると YAML を出します。
- 形を持つ Prefab とシーンは、はじめは組み立てた形を 3D で出します（「構成」「テキスト」に切り替えられます）。使っている fbx・obj・Unity の基本の形（Cube など）と、入れ子の Prefab のうち、パッケージにあるものを置きます（モデルは合わせて 256 MB まで）。入れ子の Prefab への位置・大きさ・表示の上書きは当てますが、fbx の中の骨などへの上書きは、Unity 2019.1 以降のファイルでは当てられないことがあります。
- fbx・obj は 3D で出します（64 MB まで）。ドラッグで回す、ホイールで寄る、右ドラッグで動かす、ダブルクリックで元の向きに戻す、ができます。FBX 6 以前の古い形式は出せません。
- 3D の色は、パッケージの中の .mat から取ります。色・メインのテクスチャ（png・jpg・tga など。psd は出せません）・透け方・描く面だけを使い、陰影の付け方（シェーダー）は再現しません。Prefab・シーンが指す .mat のほか、fbx・obj の中の材質は、.meta の差し替えか同じ名前の .mat を使います。分からないものは灰色です。
- 展開先に同じ名前のファイルがあるときは、上書きするか、飛ばすかを聞きます。
- `..` などで展開先の外を指すパスを持つ項目は、表示も展開もしません。
- gzip で固めたものに加えて、bzip2 で固めた unitypackage も開けます。
- zip を開くと、中のフォルダーとファイルを1つのツリーに出します。中の unitypackage はフォルダーのように扱い、ツリーのクリックか一覧のダブルクリックで開きます。unitypackage が1つだけの zip は、開いたときに中を出します。
- zip の中の unitypackage 以外のファイルは、プレビュー（画像・テキスト）と取り出しまでです。unitypackage そのものをドラッグ・展開すると、.unitypackage のファイルのまま出します。開いた unitypackage の中で「すべて展開」すると、その unitypackage の中身をすべて展開します。
- zip の中の名前は UTF-8 か Shift_JIS として読みます。パスワード付きの zip は、一覧には出しますが、中は読めません。
- Esc はメニュー・ダイアログを閉じる、処理を中止する、検索を消す、の順に働きます。設定で「閉じるものが何も無いとき、Esc で終了する」をオンにすると、どれにも当たらないときにアプリを終了します。

## 右クリックメニュー

「ファイル」→「設定…」で、エクスプローラーの .unitypackage の右クリックメニューに「UnityPackage Tree Browser で開く」を出せます。

- 今のユーザーだけに登録します（`HKEY_CURRENT_USER\Software\Classes\SystemFileAssociations\.unitypackage\shell`）。管理者の権限は要りません。
- ダブルクリックで Unity が開く関連付けは変えません。
- Windows 11 では、右クリックの最初のメニューではなく「その他のオプションを確認」（Shift+F10）の中に出ます。
- .zip の右クリックメニューにも出せます（既定では出しません。設定で別にチェックを入れます）。
- 登録するのは、設定を開いた exe の場所です。exe を移したら、設定でもう一度チェックを入れます。Setup で入れた版は、アンインストールのときに登録も消します。

## 更新

Setup（Velopack）でインストールした版は、起動の数秒後と、その後6時間ごとに GitHub の Releases で新しい版を確かめます。ダウンロードが済むと、ステータスバーに「再起動して v… に更新」が出ます。ほかのウィンドウを開いているときは、それを閉じてから押します。押さずに終了したときは、次にウィンドウが1つだけの状態で起動したときに入ります。exe だけを置いて使う版は更新しません。「設定…」の「新しい版を自動で確かめる」を外すと、確かめに行きません。

## 設定

設定は `%APPDATA%\io.github.tokage-works.unitypackage-tree-browser\settings.json` に保存されます。画面で変えるもので、手で書き換える必要はありません。

| 項目 | 内容 | 既定 |
|---|---|---|
| `dest` | 展開先のフォルダー | 空 |
| `includeMeta` | `.meta` も書き出すか（ツールバーの「.meta も出す」） | `false` |
| `packageFolder` | 展開先の下にパッケージ名のフォルダーを作るか（展開先のバーの「パッケージ名のフォルダーを作る」） | `false` |
| `treeWidth`・`previewWidth` | 左のツリーと右のプレビューの幅（境目をつかんで変える） | `240`・`320` |
| `sort` | 一覧の並べ方（見出しを押して変える） | 名前の順 |
| `checkUpdates` | 新しい版を自動で確かめるか（「設定…」） | `true` |
| `escQuits` | 閉じるものが何も無いとき、Esc で終了するか（「設定…」） | `false` |

同じフォルダーに、ウィンドウの位置と大きさ（`window.json`）と、最近開いたファイル（`recent.json`）も置きます。

ログは `%LOCALAPPDATA%\io.github.tokage-works.unitypackage-tree-browser\logs\app.log` に書きます。ドラッグや「開く」のための一時ファイルは `%TEMP%\unitypackage-tree-browser\` に置き、次に起動したときに消します。zip の中の unitypackage と、256 MB 以上の unitypackage は、開くときに解いた中身（tar）もここに置いて、プレビューと展開を速くします（256 MB 以上のものは、ディスクの空きが十分なときだけ）。

## 開発

```powershell
npm test            # 画面の状態機械のテスト
npm run test:rust   # unitypackage の読み込み・展開のテスト
npm run clippy
npm run check       # 合成のパッケージで、アプリを別のデスクトップに起動して操作を確かめる
npm run probe -- <unitypackage か zip> [--copy] [展開先]   # 読み込みと展開の時間を測る（--copy は解いた tar を一時フォルダーに置く）
npm run notices     # THIRD-PARTY-NOTICES.md を作り直す（cargo-about を使う）
npm run release:local   # 配布物（Velopack の Setup・Portable.zip・exe 単体）を out\release\ に作る
```

## 作った人

tokage works（[サイト](https://tokage-lab.com/)・[X](https://x.com/vrctokage)・[BOOTH](https://tokageworks.booth.pm/)）。アプリの「ヘルプ」→「バージョン情報」からも開けます。

## ライセンス

MIT License（[LICENSE](LICENSE)）。配布物に含まれる第三者のソフトウェアのライセンスは [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md) にあります。
