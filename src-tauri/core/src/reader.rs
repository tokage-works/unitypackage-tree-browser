//! unitypackage を1回通して読み、アセットごとの索引を作る。

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read};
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
}

impl Asset {
    pub fn is_dir(&self) -> bool {
        self.size.is_none()
    }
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
    inner: R,
    count: Arc<AtomicU64>,
}

impl<R: Read> Read for Counting<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.count.fetch_add(n as u64, Ordering::Relaxed);
        Ok(n)
    }
}

/// 開いた tar と、元のファイルの大きさ・読んだ量
pub(crate) struct Opened {
    pub archive: tar::Archive<Box<dyn Read>>,
    pub total: u64,
    pub read: Arc<AtomicU64>,
}

/// unitypackage を開く。ふつうは gzip だが、bzip2 で固めたものもある。どちらでもなければ素の tar として読む
pub(crate) fn open(path: &Path) -> Result<Opened> {
    let file = File::open(path)?;
    let total = file.metadata()?.len();
    let read = Arc::new(AtomicU64::new(0));
    let mut buf = BufReader::with_capacity(
        256 * 1024,
        Counting {
            inner: file,
            count: read.clone(),
        },
    );
    let head = buf.fill_buf()?;
    let inner: Box<dyn Read> = if head.starts_with(&[0x1f, 0x8b]) {
        Box::new(BufReader::with_capacity(256 * 1024, GzDecoder::new(buf)))
    } else if head.starts_with(b"BZh") {
        Box::new(BufReader::with_capacity(
            256 * 1024,
            MultiBzDecoder::new(buf),
        ))
    } else {
        Box::new(buf)
    };
    Ok(Opened {
        archive: tar::Archive::new(inner),
        total,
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

/// 1回通して読み、GUID ごとの索引を作る。並びは tar の中で最初に出てきた順。
/// `on_progress(読んだバイト数, ファイルの大きさ)` は tar の項目ごとに呼ぶ
pub fn scan(
    path: &Path,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(u64, u64),
) -> Result<Vec<Asset>> {
    let Opened {
        mut archive,
        total,
        read,
    } = open(path)?;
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
            }
            Part::Meta => asset.has_meta = true,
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
