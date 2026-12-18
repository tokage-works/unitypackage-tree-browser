//! unitypackage を読み、フォルダのツリーに組み直し、選んだものを展開する。Tauri に依存しない。
//!
//! unitypackage は gzip で固めた tar で、アセットごとに `<GUID>/` の下へ次を持つ。
//! - `pathname`：Unity のプロジェクトの中のパス（例 `Assets/Foo/Bar.png`）
//! - `asset`：ファイルの中身（フォルダには無い）
//! - `asset.meta`：Unity の .meta
//! - `preview.png`：Unity が作ったプレビュー（無いこともある）
//!
//! gzip は途中から読めないので、開くとき（[`reader::scan`]）は1回通して索引だけを作る。
//! 展開（[`extract::extract`]）やプレビュー（[`preview::load`]）のたびに、頭から読み直して要るものだけを取り出す。
//! 大きいものと zip の中のものは、開くときに解いた tar を一時ファイルへ書き写し、以後はそこから位置を指定して読む
//! （[`session::Session`]）。zip は [`archive`] で読む。

pub mod archive;
pub mod codescan;
pub mod error;
pub mod extract;
pub mod material;
pub mod outline;
pub mod preview;
pub mod reader;
pub mod sanitize;
pub mod scene;
pub mod session;
pub mod tree;
pub mod unity;

pub use error::Error;
