//! 選んだものを展開する。
//!
//! 1. [`plan`]：ツリーで選んだ項目と、その下にあるものすべてを、展開先からの相対パスに直す
//! 2. [`conflicts`]：展開先に同じ名前のファイルが既にあるかを調べる（上書きの確認のため）
//! 3. [`extract`]：出どころごとに読み、要るものだけを書き出す
//!    - zip の項目は zip から（`.unitypackage` もファイルのまま）
//!    - アセットはパッケージごとに1回通す。解いた tar なら、覚えた位置へ直接移って読む

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

use crate::archive;
use crate::error::{Error, Result};
use crate::reader::{self, Part, Source, map_read_error, split_member};
use crate::session::Session;
use crate::tree::{Kind, Origin, Tree};

/// 展開するもの1つ
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// 展開先からの相対パスの部品
    pub rel: Vec<String>,
    /// Dir か File（zip の中の unitypackage は File）
    pub kind: Kind,
    pub origin: Origin,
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
/// `base` の下に無い項目と、`base` そのものは無視する。
/// zip の中の unitypackage（Package）は、`base` でなければ1つのファイルとして出し、中へは下りない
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
            let kind = if node.kind == Kind::Package {
                Kind::File
            } else {
                node.kind
            };
            out.push(Item {
                rel: tree.relative(cur, base),
                kind,
                origin: node.origin,
            });
            if node.kind == Kind::Dir {
                stack.extend(node.children.iter().rev());
            }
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

/// アセットに .meta があるか
fn has_meta(session: &Session, origin: Origin) -> bool {
    match origin {
        Origin::Asset { pkg, index } => session
            .packages
            .get(pkg)
            .and_then(|p| p.assets.get(index))
            .is_some_and(|a| a.has_meta),
        _ => false,
    }
}

/// 展開先に既にあるファイル（`.meta` を含む）。上書きの確認に使う
pub fn conflicts(
    items: &[Item],
    session: &Session,
    dest: &Path,
    include_meta: bool,
) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for item in items {
        if item.kind == Kind::File {
            let p = item.path_in(dest);
            if p.exists() {
                out.push(p);
            }
        }
        if include_meta && has_meta(session, item.origin) {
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
    /// 読んだバイト数
    pub read: u64,
    /// 読む見込みのバイト数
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

/// （GUID, 種類）→ 書き出す先
type Wanted = HashMap<(String, Part), Vec<PathBuf>>;

/// `items` を `session` から `dest` へ書き出す
pub fn extract(
    session: &Session,
    items: &[Item],
    dest: &Path,
    options: Options,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(Progress),
) -> Result<Summary> {
    // 出どころごとに分ける
    let mut entries: Vec<(usize, PathBuf, Option<u64>)> = Vec::new();
    let mut per_package: Vec<Wanted> = vec![HashMap::new(); session.packages.len()];
    for item in items {
        if item.kind == Kind::Dir {
            fs::create_dir_all(item.path_in(dest))?;
        }
        match item.origin {
            Origin::Entry(i) if item.kind == Kind::File => {
                let mtime = session
                    .zip
                    .as_deref()
                    .and_then(|z| z.entries.get(i))
                    .and_then(|e| e.mtime);
                entries.push((i, item.path_in(dest), mtime));
            }
            Origin::Asset { pkg, index } => {
                let Some(asset) = session.packages.get(pkg).and_then(|p| p.assets.get(index))
                else {
                    continue;
                };
                let wanted = &mut per_package[pkg];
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
            _ => {}
        }
    }
    let planned = entries.len() as u64
        + per_package
            .iter()
            .flat_map(|w| w.values())
            .map(|v| v.len() as u64)
            .sum::<u64>();

    // 読む見込みの量
    let zip_total: u64 = match session.zip.as_deref() {
        Some(z) => entries
            .iter()
            .filter_map(|(i, _, _)| z.entries.get(*i))
            .map(|e| e.size)
            .sum(),
        None => 0,
    };
    let mut total = zip_total;
    for (pkg, wanted) in per_package.iter().enumerate() {
        if wanted.is_empty() {
            continue;
        }
        let src = session.packages[pkg].source();
        total += if src.raw {
            wanted
                .keys()
                .filter_map(|(g, part)| src.position(g, *part))
                .map(|(_, size)| size)
                .sum()
        } else {
            fs::metadata(src.file)?.len()
        };
    }

    let mut summary = Summary::default();
    let mut progress = Progress {
        planned,
        total,
        ..Default::default()
    };
    on_progress(progress);
    if planned == 0 {
        return Ok(summary);
    }

    if !entries.is_empty() {
        let zip = session.zip.as_deref().ok_or(Error::BrokenZip)?;
        extract_entries(
            &zip.path,
            &entries,
            options,
            cancel,
            &mut progress,
            &mut summary,
            on_progress,
        )?;
    }
    for (pkg, wanted) in per_package.into_iter().enumerate() {
        if wanted.is_empty() {
            continue;
        }
        let src = session.packages[pkg].source();
        let base = progress.read;
        if src.raw {
            extract_raw(
                src,
                wanted,
                options,
                cancel,
                &mut progress,
                &mut summary,
                on_progress,
            )?;
        } else {
            extract_stream(
                src,
                wanted,
                options,
                cancel,
                &mut progress,
                &mut summary,
                &mut |p| {
                    on_progress(Progress {
                        read: base + p.read,
                        ..p
                    })
                },
            )?;
        }
    }
    on_progress(progress);
    Ok(summary)
}

/// 既にあって上書きしないなら true（飛ばす）
fn skip_existing(target: &Path, options: Options, summary: &mut Summary) -> bool {
    if target.exists() && !options.overwrite {
        summary.skipped += 1;
        true
    } else {
        false
    }
}

/// zip の項目を書き出す
fn extract_entries(
    zip_path: &Path,
    entries: &[(usize, PathBuf, Option<u64>)],
    options: Options,
    cancel: &AtomicBool,
    progress: &mut Progress,
    summary: &mut Summary,
    on_progress: &mut dyn FnMut(Progress),
) -> Result<()> {
    let mut zip = archive::open(zip_path)?;
    for (index, target, mtime) in entries {
        progress.done += 1;
        if skip_existing(target, options, summary) {
            continue;
        }
        write_file(target, *mtime, &mut |out| {
            archive::copy_entry(&mut zip, *index, out, cancel, &mut |n| {
                progress.read += n;
                on_progress(*progress);
            })
        })?;
        summary.written += 1;
    }
    Ok(())
}

/// 解いた tar から、覚えた位置へ移って書き出す
fn extract_raw(
    src: Source,
    wanted: Wanted,
    options: Options,
    cancel: &AtomicBool,
    progress: &mut Progress,
    summary: &mut Summary,
    on_progress: &mut dyn FnMut(Progress),
) -> Result<()> {
    let mut file = File::open(src.file)?;
    // ファイルの中の順に読む
    /// 中身の位置と大きさ、日時、書き出す先
    type Job = ((u64, u64), Option<u64>, Vec<PathBuf>);
    let mut jobs: Vec<Job> = Vec::new();
    for ((guid, part), targets) in wanted {
        match src.position(&guid, part) {
            Some(pos) => {
                let mtime = (part == Part::Asset)
                    .then(|| src.assets.iter().find(|a| a.guid == guid))
                    .flatten()
                    .and_then(|a| a.mtime);
                jobs.push((pos, mtime, targets));
            }
            None => {
                progress.done += targets.len() as u64;
                summary.missing += targets.len() as u64;
            }
        }
    }
    jobs.sort_by_key(|j| j.0.0);
    for ((at, size), mtime, targets) in jobs {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        let mut first: Option<PathBuf> = None;
        for target in targets {
            progress.done += 1;
            if skip_existing(&target, options, summary) {
                continue;
            }
            match &first {
                None => {
                    file.seek(SeekFrom::Start(at))?;
                    let mut part = (&mut file).take(size);
                    write_file(&target, mtime, &mut |out| {
                        let n = io::copy(&mut part, out)?;
                        if n < size {
                            return Err(Error::NotPackage);
                        }
                        Ok(())
                    })?;
                }
                Some(src) => {
                    fs::copy(src, &target)?;
                }
            }
            first.get_or_insert(target);
            summary.written += 1;
        }
        progress.read += size;
        on_progress(*progress);
    }
    Ok(())
}

/// パッケージを頭から読み、要るものを書き出す。要るものを書き終えたら、残りは読まずに終わる
fn extract_stream(
    src: Source,
    mut wanted: Wanted,
    options: Options,
    cancel: &AtomicBool,
    progress: &mut Progress,
    summary: &mut Summary,
    on_progress: &mut dyn FnMut(Progress),
) -> Result<()> {
    let mut remaining: u64 = wanted.values().map(|v| v.len() as u64).sum();
    let reader::Opened {
        mut archive, read, ..
    } = reader::open(src.file)?;
    let entries = archive.entries().map_err(map_read_error)?;
    for entry in entries {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        let mut entry = entry.map_err(map_read_error)?;
        on_progress(Progress {
            read: read.load(Ordering::Relaxed),
            ..*progress
        });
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
            if skip_existing(&target, options, summary) {
                continue;
            }
            match &first {
                None => write_file(&target, mtime, &mut |out| {
                    io::copy(&mut entry, out)
                        .map(|_| ())
                        .map_err(|e| match e.kind() {
                            io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof => {
                                Error::NotPackage
                            }
                            _ => Error::Io(e),
                        })
                })?,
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
    summary.missing += remaining;
    progress.done += remaining;
    progress.read += read.load(Ordering::Relaxed);
    Ok(())
}

/// 1つのファイルを書き出す。途中で失敗したら、書きかけのファイルを消す
fn write_file(
    path: &Path,
    mtime: Option<u64>,
    fill: &mut dyn FnMut(&mut dyn io::Write) -> Result<()>,
) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut file = File::create(path)?;
    let result = fill(&mut file).map(|()| {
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
