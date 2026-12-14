//! 選んだものを展開する。
//!
//! 1. [`plan`]：ツリーで選んだ項目と、その下にあるものすべてを、展開先からの相対パスに直す
//! 2. [`conflicts`]：展開先に同じ名前のファイルが既にあるかを調べる（上書きの確認のため）
//! 3. [`extract`]：パッケージを頭から読み直し、要るものだけを書き出す

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

use crate::error::{Error, Result};
use crate::reader::{self, Asset, Part, map_read_error, split_member};
use crate::tree::{Kind, Tree};

/// 展開するもの1つ
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// 展開先からの相対パスの部品
    pub rel: Vec<String>,
    pub kind: Kind,
    /// 元のアセットの番号（パッケージに項目の無い途中のフォルダは None）
    pub asset: Option<usize>,
}

impl Item {
    pub fn path_in(&self, dest: &Path) -> PathBuf {
        let mut p = dest.to_path_buf();
        p.extend(&self.rel);
        p
    }

    /// `.meta` の置き場（`Foo.png` なら `Foo.png.meta`）
    pub fn meta_path_in(&self, dest: &Path) -> PathBuf {
        let mut p = self.path_in(dest).into_os_string();
        p.push(".meta");
        PathBuf::from(p)
    }
}

/// `base` の下で選んだ項目（`selected`）とその中身を、`base` からの相対パスで並べる。
/// `base` の下に無い項目と、`base` そのものは無視する
pub fn plan(tree: &Tree, base: usize, selected: &[usize]) -> Vec<Item> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut stack: Vec<usize> = Vec::new();
    for &id in selected {
        if id == base || id >= tree.nodes.len() || !tree.is_within(id, base) {
            continue;
        }
        stack.push(id);
        while let Some(cur) = stack.pop() {
            if !seen.insert(cur) {
                continue;
            }
            let node = &tree.nodes[cur];
            out.push(Item {
                rel: tree.relative(cur, base),
                kind: node.kind,
                asset: node.asset,
            });
            stack.extend(node.children.iter().rev());
        }
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    /// `.meta` も書き出す
    pub include_meta: bool,
    /// 既にあるファイルを上書きする（false なら飛ばす）
    pub overwrite: bool,
}

/// 展開先に既にあるファイル（`.meta` を含む）。上書きの確認に使う
pub fn conflicts(
    items: &[Item],
    assets: &[Asset],
    dest: &Path,
    include_meta: bool,
) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for item in items {
        let has_meta = item.asset.is_some_and(|a| assets[a].has_meta);
        if item.kind == Kind::File {
            let p = item.path_in(dest);
            if p.exists() {
                out.push(p);
            }
        }
        if include_meta && has_meta {
            let p = item.meta_path_in(dest);
            if p.exists() {
                out.push(p);
            }
        }
    }
    out
}

/// 展開の進み具合
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Progress {
    /// パッケージを読んだバイト数
    pub read: u64,
    /// パッケージの大きさ
    pub total: u64,
    /// 書き出した（または飛ばした）ファイルの数
    pub done: u64,
    /// 書き出すファイルの数
    pub planned: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Summary {
    pub written: u64,
    /// 既にあったので飛ばした
    pub skipped: u64,
    /// パッケージの中に見つからなかった（壊れたパッケージなど）
    pub missing: u64,
}

/// `items` をパッケージ `package` から `dest` へ書き出す。
/// 要るものを書き終えたら、パッケージの残りは読まずに終わる
pub fn extract(
    package: &Path,
    assets: &[Asset],
    items: &[Item],
    dest: &Path,
    options: Options,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(Progress),
) -> Result<Summary> {
    // GUID と種類から、書き出す先を引けるようにする
    let mut wanted: HashMap<(String, Part), Vec<PathBuf>> = HashMap::new();
    for item in items {
        if item.kind == Kind::Dir {
            fs::create_dir_all(item.path_in(dest))?;
        }
        let Some(ai) = item.asset else { continue };
        let asset = &assets[ai];
        if item.kind == Kind::File {
            wanted
                .entry((asset.guid.clone(), Part::Asset))
                .or_default()
                .push(item.path_in(dest));
        }
        if options.include_meta && asset.has_meta {
            wanted
                .entry((asset.guid.clone(), Part::Meta))
                .or_default()
                .push(item.meta_path_in(dest));
        }
    }
    let planned: u64 = wanted.values().map(|v| v.len() as u64).sum();
    let mut summary = Summary::default();
    let mut progress = Progress {
        planned,
        ..Default::default()
    };
    if planned == 0 {
        on_progress(progress);
        return Ok(summary);
    }

    let reader::Opened {
        mut archive,
        total,
        read,
    } = reader::open(package)?;
    progress.total = total;
    let mut remaining = planned;
    let entries = archive.entries().map_err(map_read_error)?;
    for entry in entries {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        let mut entry = entry.map_err(map_read_error)?;
        progress.read = read.load(Ordering::Relaxed);
        on_progress(progress);
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let Some((guid, part)) = split_member(&entry.path_bytes()) else {
            continue;
        };
        let Some(targets) = wanted.remove(&(guid, part)) else {
            continue;
        };
        let mtime = entry.header().mtime().ok();
        // 同じ中身を複数の場所へ書くことは無い（plan が重複を除く）が、念のため最初を正にして写す
        let mut first: Option<PathBuf> = None;
        for target in targets {
            remaining -= 1;
            progress.done += 1;
            if target.exists() && !options.overwrite {
                summary.skipped += 1;
                continue;
            }
            match &first {
                None => write_entry(&mut entry, &target, mtime)?,
                Some(src) => {
                    fs::copy(src, &target)?;
                }
            }
            first.get_or_insert(target);
            summary.written += 1;
        }
        if remaining == 0 {
            break;
        }
    }
    summary.missing = remaining;
    progress.read = read.load(Ordering::Relaxed);
    on_progress(progress);
    Ok(summary)
}

/// 1つの項目を書き出す。途中で失敗したら、書きかけのファイルを消す
fn write_entry(entry: &mut impl io::Read, path: &Path, mtime: Option<u64>) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut file = File::create(path)?;
    // 読む側の中身の壊れは NotPackage、書く側（容量不足など）は読み書きの失敗
    let result = io::copy(entry, &mut file)
        .map_err(|e| match e.kind() {
            io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof => Error::NotPackage,
            _ => Error::Io(e),
        })
        .map(|_| {
            if let Some(secs) = mtime.filter(|&s| s > 0) {
                // 日時を揃えられなくても、中身は書けているので失敗にしない
                let _ = file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(secs));
            }
        });
    drop(file);
    if result.is_err() {
        let _ = fs::remove_file(path);
    }
    result
}
