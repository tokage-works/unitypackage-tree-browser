# unitypackage-tree-browser

## やりたいこと

unitypackageを展開するツール。

Explzhのように、そのままエクスプローラー風で表示、DnDでフォルダに展開、など出来て欲しい。

## 使うスキル

- Rust と Tauri の設定は `tauri-app`、WebView の中は `webview2-app` スキルに従う。作業を始める前に両方を読み込む
- 公開の作業は `github-publish` スキル（公開先は Organization `tokage-works`）

## 決めたこと

- Tauri v2（対象は Windows 11 だけ）。配布は Velopack の Setup とポータブル版の zip の2つ。exe 単体は Releases に出さない（Setup.exe と並んで紛らわしく、インストールしない使い方はポータブル版で足りるため。2026-12 に決めた）
- 公開先は GitHub の `tokage-works/unitypackage-tree-browser`。公開への切り替えはユーザーが行う
- identifier は `io.github.tokage-works.unitypackage-tree-browser`（変えない）。Velopack の packId はこれと別の名前にする
- .meta は既定では出さない（ツールバーの「.meta も出す」で切り替え、設定に残す）
- unitypackage の読み書きは `src-tauri/core`（Tauri に依存しない。`npm run test:rust` で試す）。gzip は途中から読めないので、開くときは索引だけを作り、展開のたびに頭から読み直す（1GB で読み込み 0.6 秒、全展開 6 秒）
- プレビューは、展開などの処理（Job）とは別に動く。選んでから 150ms 待って読み（待ちは状態機械の previewTimer）、次の依頼が来たら読みかけを中止する。読み方は拡張子で決める（`core/src/preview.rs`）。Prefab・シーンの構成は、YAML を丸ごと解釈せず Unity が書く決まった形の行だけを読む（`core/src/outline.rs`）。fbx・obj は three.js で描く（`src/ui/ModelView.tsx`。選んだときにだけ読み込む）。Prefab・シーンの 3D は、Rust が形の置き場所を集め（`core/src/scene.rs`）、使う fbx・obj と入れ子の Prefab を .meta とまとめて読み、preview_scene で1つのバイト列（見出しの JSON ＋中身）にして渡す。画面が組み立てる（`src/ui/scene3d.ts`。Unity の座標は x を反転して当てる）。入れ子の中の番号は `(入れ子の番号 ^ 元の番号) & i64::MAX`。fbx・obj を1つ見せるときも、preview_model がそれ1つを置いたシーンとして渡す。fbx の中のオブジェクトは .meta の名前の表で引くが、Unity 2019.1 以降は表が空のことが多く、根元（`-8679921383154817045` など決まった番号）しか引けない
- 3D の色は .mat の色・メインのテクスチャ・透け方・`_Cull` だけを読む（`core/src/material.rs`。シェーダーは再現しない）。fbx・obj の中の材質は、.meta の `externalObjects`、無ければ同じ名前の .mat（モデルに近いフォルダのもの）。テクスチャは png・jpg などはそのまま、tga は png に直してシーンのバイト列に入れ、画面が `createImageBitmap` で読む（CSP に blob: を足さないため）。fbx が指すテクスチャのファイルは読みに行かない。Quad・Plane だけは裏から見ても消えないよう両面を描く
- zip も開く（BOOTH の配布に多いため）。zip の中のフォルダーとファイルを1つのツリーに出し、中の unitypackage は `Kind::Package` のノード（画面では `dir: true` ＋ `package`）にする。開くと `open_inner` が中身のノードを続きの番号で足し（`Tree::graft`）、画面は `pkg.ts` の `graft` でつなぐ。ノードの出どころは `Origin::{None, Asset{pkg,index}, Entry}`。GUID はパッケージごとに別なので、プレビューの参照（`SceneIndex`・`file_index`）は同じ `pkg` の中だけで引く。unitypackage が1つだけの zip は、開いたときに中まで開く
  - zip の中の unitypackage 以外は、プレビュー（画像・テキスト）と取り出しまで。Prefab の構成・3D は出さない。unitypackage のノードを取り出すと `.unitypackage` のファイルのまま出す（基準のノードのときだけ中身を出す）
  - 名前は UTF-8 として正しければ UTF-8、違えば Shift_JIS。zip かどうかは先頭のバイトで決める。パスワード付きは読まない。zip の crate は C のコードを入れない機能だけ（deflate・deflate64・bzip2）
  - 解いた tar を一時フォルダー（`<プロセス番号>\packages\`）に書き、中身の位置を覚えて、プレビューと展開はそこから読む。zip の中の unitypackage は必ず（gzip を頭から読み直すと zip も読み直すため）、直接開いた unitypackage は 256 MiB 以上で空きが大きさ×4＋1GB あるときだけ（書けなければ今の方式に戻る）。パッケージを閉じたら消す（`session::Loaded` の Drop）
  - 右クリックメニューは `.unitypackage` と `.zip` を別に切り替える。`.zip` は既定では登録しない
- 一般の利用者向けの決まり
  - Esc で終了するのは、設定 `escQuits` がオンのときだけ（既定はオフ。誤って閉じないため）
  - 展開先が Unity のプロジェクトの中（`core/src/unity.rs`）で .meta を出さない設定なら、`extract` が `unityProject` を返し、画面が .meta も出すかを聞く。ドラッグは落とす先が分からないので聞かない
  - 最近開いたファイルは `recent.json`（Rust だけが書く）。settings.json に入れないのは、画面が設定を丸ごと書き戻すたびに、ほかのウィンドウが足した分を消さないため
  - ウィンドウの位置と大きさは `window.json` に自分で書く（`window_state.rs`。`GetWindowPlacement`・`SetWindowPlacement`）。tauri-plugin-window-state は置き場が固定で、確認用の起動（`UPTB_PROFILE`）がユーザーの値を書き換えるため使わない
  - 右クリックメニューのコピーは Rust の `copy_text`（`win::set_clipboard_text`）
  - スクリプト・DLL・実行ファイルが入っていれば、ステータスバーに数を出す（拡張子だけで数える。`pkg.ts` の `codeKind`）。中身の良し悪しは判定しない。何も出ないときに「安全」と誤解させないため、安全とは書かない
  - .cs は、開いたときに決まった書き方（外部プログラムの起動・通信・削除・`InitializeOnLoad` など）を行ごとに探し、箇所を出す（`core/src/codescan.rs`、コマンド `scan_code`）。コメントは除き、文字列の中は見る。Job とは別に動き、別のパッケージを開いたら中止する（`scan_jobs`）。AI には送らない。見つからないときも「安全とは限らない」と添える。DLL の中は調べない
  - 版の表記は、ビルドした時刻をそのまま出さない（作者の作業の時刻が見えるため）。2026-01-01 UTC からの分を 36 進の大文字5桁にした記号を出す（`viewmodel.ts` の `buildCode`。文字の順に並べると古い順）
- `pathname` の `..`・絶対パスは展開しない。Windows で使えない文字・名前は置き換える（`core/src/sanitize.rs`）
- エクスプローラーへのドラッグは、選んだものを `%TEMP%\unitypackage-tree-browser\<プロセス番号>\drag\` に書き出してから、`SHCreateDataObject` ＋ `SHDoDragDrop` で始める。書き出している間にボタンが離されたら始めない。一時フォルダは次の起動時に消す
- 画面は Root（`src/app/`）の状態機械が唯一の仲介役。View は props を描き、操作を親へ上げるだけ
- unsafe は `src-tauri/src/win.rs`・`shell.rs`・`lib.rs`（fatal）だけに置く
- cargo は直接動かさず、npm scripts（`scripts/with-target.mjs` 経由）で動かす。target は `%LOCALAPPDATA%\unitypackage-tree-browser\target`
- Velopack の packId は `UnityPackageTreeBrowser`（`scripts/release-info.mjs`）。更新の取得元は `src-tauri/Cargo.toml` の `repository`。vpk の版は crate と同じにする（`.config/dotnet-tools.json`）
- Velopack の通信が使う aws-lc-sys（C のコード）は、レジストリのパス（ユーザー名入り）を exe に残す。`scripts/build.mjs` が MSVC の `/d1trimfile` で削り、ビルドのあとに exe を検査する
- 配布は GitHub Actions（`v*` のタグで `release.yml`）。手元でビルドした exe は配らない。release.yml は検査を繰り返さず、同じコミットの main の CI（ci.yml）が成功しているのを確かめてからビルドする（main に push して CI が通ってからタグを打つ）。Rust のキャッシュは使わない（release のビルドは CI のキャッシュと重ならず、タグどうしでは読めない）
- 複数起動できる（単一起動にしない）。一時フォルダは、動いているプロセスの番号のぶんを残して消す。更新は、ほかのウィンドウがあるときは入れない（Velopack の入れ替えで、そのプロセスが止められるため）。同じ exe のプロセスは `win::instance_pids` で数える
