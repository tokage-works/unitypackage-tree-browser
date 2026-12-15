//! unitypackage を1回通して読み、アセットごとの索引を作る。
//!
//! 読みながら、解いた tar を一時ファイルへ書き写すこともできる（[`scan_copy`]・[`scan_stream`]）。
//! 書き写した tar は、覚えた位置（[`Asset::at`]）から直接読める（[`Source::raw`]）。

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use bzip2::read::MultiBzDecoder;
use flate2::read::GzDecoder;

use crate::error::{Error, Result};

/// pathname として読む上限。これより長いものは壊れているとみなす
const MAX_PATHNAME: u64 = 64 * 1024;
/// プレビュー1枚の上限
const MAX_PREVIEW: u64 = 1024 * 1024;
/// 覚えておくプレビューの合計の上限
const MAX_PREVIEW_TOTAL: usize = 64 * 1024 * 1024;

/// 1つの GUID のフォルダから読んだもの
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Asset {
    pub guid: String,
    /// `pathname` の中身（そのまま。整えるのは [`crate::sanitize`]）。無ければ None
    pub pathname: Option<String>,
    /// `asset` の大きさ。None ならフォルダ
    pub size: Option<u64>,
    /// `asset` の更新日時（UNIX 時刻の秒）
    pub mtime: Option<u64>,
    pub has_meta: bool,
    /// `preview.png` の中身（上限を超えたものは持たない）
    pub preview: Option<Vec<u8>>,
    pub has_preview: bool,
    /// 解いた tar の中での `asset` の中身の位置
    pub at: Option<u64>,
    /// 解いた tar の中での `asset.meta` の中身の位置と大きさ
    pub meta_at: Option<(u64, u64)>,
}

impl Asset {
    pub fn is_dir(&self) -> bool {
        self.size.is_none()
    }
}

/// 中身を読み直す元
#[derive(Debug, Clone, Copy)]
pub struct Source<'a> {
    /// unitypackage のファイル、または書き写した解いた tar
    pub file: &'a Path,
    /// `file` は解いた tar で、[`Asset::at`] の位置から直接読める
    pub raw: bool,
    pub assets: &'a [Asset],
}

impl Source<'_> {
    /// `guid` の `part`（中身か .meta）の位置と大きさ。解いた tar でなければ None
    pub(crate) fn position(&self, guid: &str, part: Part) -> Option<(u64, u64)> {
        if !self.raw {
            return None;
        }
        let a = self.assets.iter().find(|a| a.guid == guid)?;
        match part {
            Part::Asset => Some((a.at?, a.size?)),
            Part::Meta => a.meta_at,
            _ => None,
        }
    }
}

/// 解いた tar の `at` から `size` バイト（`limit` まで）を読む
pub(crate) fn read_at(file: &Path, at: u64, size: u64, limit: u64) -> Result<Vec<u8>> {
    let mut f = File::open(file)?;
    f.seek(SeekFrom::Start(at))?;
    let n = size.min(limit);
    let mut bytes = Vec::with_capacity(n as usize);
    f.take(n).read_to_end(&mut bytes)?;
    if (bytes.len() as u64) < n {
        return Err(Error::NotPackage);
    }
    Ok(bytes)
}

/// tar の中の1つのファイルが、どの GUID の何か
#[derive(Debug, PartialEq, Eq, Clone, Copy, Hash)]
pub(crate) enum Part {
    Pathname,
    Asset,
    Meta,
    Preview,
}

/// `./<guid>/asset` のような tar の中のパスを、GUID と種類に分ける。関係ないものは None
pub(crate) fn split_member(raw: &[u8]) -> Option<(String, Part)> {
    let s = String::from_utf8_lossy(raw);
    let s = s.trim_start_matches("./");
    let (guid, rest) = s.split_once('/')?;
    if guid.is_empty() || guid.contains(['\\', ':']) || guid == ".." {
        return None;
    }
    let part = match rest {
        "pathname" => Part::Pathname,
        "asset" => Part::Asset,
        "asset.meta" => Part::Meta,
        "preview.png" => Part::Preview,
        _ => return None,
    };
    Some((guid.to_string(), part))
}

/// 読んだ量を数える（進み具合の表示のため）
pub(crate) struct Counting<R> {
    pub inner: R,
    pub count: Arc<AtomicU64>,
}

impl<R: Read> Read for Counting<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.count.fetch_add(n as u64, Ordering::Relaxed);
        Ok(n)
    }
}

/// 開いた tar と、元のファイルを読んだ量
pub(crate) struct Opened {
    pub archive: tar::Archive<Box<dyn Read>>,
    pub read: Arc<AtomicU64>,
}

/// 固めたものを解く。ふつうは gzip だが、bzip2 で固めたものもある。どちらでもなければ素の tar として読む
fn decompress<'a>(input: impl Read + 'a) -> io::Result<Box<dyn Read + 'a>> {
    let mut buf = BufReader::with_capacity(256 * 1024, input);
    let head = buf.fill_buf()?;
    Ok(if head.starts_with(&[0x1f, 0x8b]) {
        Box::new(BufReader::with_capacity(256 * 1024, GzDecoder::new(buf)))
    } else if head.starts_with(b"BZh") {
        Box::new(BufReader::with_capacity(
            256 * 1024,
            MultiBzDecoder::new(buf),
        ))
    } else {
        Box::new(buf)
    })
}

/// unitypackage（または解いた tar）を開く
pub(crate) fn open(path: &Path) -> Result<Opened> {
    let file = File::open(path)?;
    let read = Arc::new(AtomicU64::new(0));
    let inner = decompress(Counting {
        inner: file,
        count: read.clone(),
    })?;
    Ok(Opened {
        archive: tar::Archive::new(inner),
        read,
    })
}

/// 読み込みの失敗の扱い：中身が壊れているなら NotPackage、ほかは読み書きの失敗
pub(crate) fn map_read_error(e: io::Error) -> Error {
    match e.kind() {
        io::ErrorKind::InvalidData
        | io::ErrorKind::InvalidInput
        | io::ErrorKind::UnexpectedEof
        | io::ErrorKind::Other => Error::NotPackage,
        _ => Error::Io(e),
    }
}

/// 読んだものを、そのまま別のファイルにも書く。書けなくなったら書くのをやめ、失敗を覚える
struct Tee<R> {
    inner: R,
    out: Option<BufWriter<File>>,
    failed: Option<io::Error>,
}

impl<R: Read> Read for Tee<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        if let Some(out) = self.out.as_mut()
            && let Err(e) = out.write_all(&buf[..n])
        {
            self.out = None;
            self.failed = Some(e);
        }
        Ok(n)
    }
}

/// 解いた tar の書き写し方
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyMode {
    /// 書き写さない
    None,
    /// 書き写す。書けなければ、書き写しをやめて読み続ける（元のファイルから読み直せるとき）
    IfPossible,
    /// 書き写す。書けなければ失敗にする（zip の中のもの）
    Required,
}

/// 1回通して読み、GUID ごとの索引を作る。並びは tar の中で最初に出てきた順。
/// `on_progress(読んだバイト数, ファイルの大きさ)` は tar の項目ごとに呼ぶ
pub fn scan(
    path: &Path,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(u64, u64),
) -> Result<Vec<Asset>> {
    scan_copy(path, None, cancel, on_progress).map(|(assets, _)| assets)
}

/// [`scan`] と同じく読み、`copy_to` があれば解いた tar をそこへ書き写す（書けなければ、やめて読み続ける）。
/// 2つ目は、書き写しを終えたか
pub fn scan_copy(
    path: &Path,
    copy_to: Option<&Path>,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(u64, u64),
) -> Result<(Vec<Asset>, bool)> {
    let file = File::open(path)?;
    let total = file.metadata()?.len();
    let copy = copy_to.map(|p| (p, CopyMode::IfPossible));
    scan_stream(file, total, copy, cancel, on_progress)
}

/// 固めた unitypackage の流れ（`input`、大きさ `total`）を1回通して読む。
/// `copy` があれば、解いた tar をそのファイルへ書き写す。2つ目は、書き写しを終えたか
pub fn scan_stream(
    input: impl Read,
    total: u64,
    copy: Option<(&Path, CopyMode)>,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(u64, u64),
) -> Result<(Vec<Asset>, bool)> {
    let read = Arc::new(AtomicU64::new(0));
    let inner = decompress(Counting {
        inner: input,
        count: read.clone(),
    })
    .map_err(map_read_error)?;
    let (out, mode) = match copy {
        Some((path, mode)) if mode != CopyMode::None => match File::create(path) {
            Ok(f) => (Some(BufWriter::with_capacity(1024 * 1024, f)), mode),
            Err(e) if mode == CopyMode::Required => return Err(Error::Io(e)),
            Err(_) => (None, CopyMode::None),
        },
        _ => (None, CopyMode::None),
    };
    let copying = out.is_some();
    let mut archive = tar::Archive::new(Tee {
        inner,
        out,
        failed: None,
    });
    let result = scan_archive(&mut archive, &read, total, cancel, on_progress);
    let mut tee = archive.into_inner();
    let copied = match (result.is_ok(), tee.out.take()) {
        (true, Some(mut out)) => match out.flush() {
            Ok(()) => true,
            Err(e) => {
                tee.failed = Some(e);
                false
            }
        },
        _ => false,
    };
    if copying && !copied {
        if let Some((path, _)) = copy {
            let _ = fs::remove_file(path);
        }
        if let (Ok(_), Some(e), CopyMode::Required) = (&result, tee.failed, mode) {
            return Err(Error::Io(e));
        }
    }
    result.map(|assets| (assets, copied))
}

fn scan_archive<R: Read>(
    archive: &mut tar::Archive<R>,
    read: &AtomicU64,
    total: u64,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(u64, u64),
) -> Result<Vec<Asset>> {
    let mut assets: Vec<Asset> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    let mut preview_total = 0usize;

    let entries = archive.entries().map_err(map_read_error)?;
    for entry in entries {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        let mut entry = entry.map_err(map_read_error)?;
        on_progress(read.load(Ordering::Relaxed), total);
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let Some((guid, part)) = split_member(&entry.path_bytes()) else {
            continue;
        };
        let i = *index.entry(guid.clone()).or_insert_with(|| {
            assets.push(Asset {
                guid,
                ..Default::default()
            });
            assets.len() - 1
        });
        let size = entry.size();
        let at = entry.raw_file_position();
        let asset = &mut assets[i];
        match part {
            Part::Pathname => {
                if size > MAX_PATHNAME {
                    continue;
                }
                let mut bytes = Vec::with_capacity(size as usize);
                entry.read_to_end(&mut bytes).map_err(map_read_error)?;
                asset.pathname = Some(String::from_utf8_lossy(&bytes).into_owned());
            }
            Part::Asset => {
                asset.size = Some(size);
                asset.mtime = entry.header().mtime().ok();
                asset.at = Some(at);
            }
            Part::Meta => {
                asset.has_meta = true;
                asset.meta_at = Some((at, size));
            }
            Part::Preview => {
                asset.has_preview = true;
                if size <= MAX_PREVIEW && preview_total + size as usize <= MAX_PREVIEW_TOTAL {
                    let mut bytes = Vec::with_capacity(size as usize);
                    entry.read_to_end(&mut bytes).map_err(map_read_error)?;
                    preview_total += bytes.len();
                    asset.preview = Some(bytes);
                }
            }
        }
    }
    on_progress(read.load(Ordering::Relaxed), total);
    if !assets.iter().any(|a| a.pathname.is_some()) {
        return Err(Error::NotPackage);
    }
    Ok(assets)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tar_の中のパスを分ける() {
        assert_eq!(
            split_member(b"0123abcd/pathname"),
            Some(("0123abcd".into(), Part::Pathname))
        );
        assert_eq!(
            split_member(b"./0123abcd/asset"),
            Some(("0123abcd".into(), Part::Asset))
        );
        assert_eq!(
            split_member(b"0123abcd/asset.meta"),
            Some(("0123abcd".into(), Part::Meta))
        );
        assert_eq!(
            split_member(b"0123abcd/preview.png"),
            Some(("0123abcd".into(), Part::Preview))
        );
        assert_eq!(split_member(b"0123abcd/"), None);
        assert_eq!(split_member(b"0123abcd/other"), None);
        assert_eq!(split_member(b"pathname"), None);
        assert_eq!(split_member(b"../x/asset"), None);
    }
}
