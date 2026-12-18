//! zip を読む（BOOTH などの配布形式）。
//!
//! - 名前：UTF-8 として正しければ UTF-8、そうでなければ Shift_JIS として読む（日本の zip の多くは Shift_JIS）
//! - 日時：拡張タイムスタンプ（UT）があればそれ、無ければ DOS の日時を `utc_offset` で UNIX 時刻に直す
//! - パスワード付きの項目は一覧に出すが、中は読まない（[`Error::Encrypted`]）

use std::fs::File;
use std::io::{self, BufReader, Read};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use zip::ZipArchive;
use zip::extra_fields::ExtraField;
use zip::result::ZipError;

use crate::error::{Error, Result};
use crate::reader::{self, Asset, CopyMode};

/// zip の1つの項目
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Entry {
    /// 名前（`/` 区切り。整えるのは [`crate::sanitize`]）
    pub name: String,
    pub dir: bool,
    /// 解いたあとの大きさ
    pub size: u64,
    /// zip の中での大きさ
    pub compressed: u64,
    /// 更新日時（UNIX 時刻の秒）
    pub mtime: Option<u64>,
    pub encrypted: bool,
}

impl Entry {
    /// unitypackage として中へ入れるもの
    pub fn is_package(&self) -> bool {
        !self.dir && self.name.to_ascii_lowercase().ends_with(".unitypackage")
    }
}

pub(crate) type Zip = ZipArchive<BufReader<File>>;

/// 先頭が zip の印（`PK\x03\x04`、空の zip は `PK\x05\x06`）か
pub fn is_zip(path: &Path) -> io::Result<bool> {
    let mut head = [0u8; 4];
    let mut f = File::open(path)?;
    let mut n = 0;
    while n < 4 {
        match f.read(&mut head[n..])? {
            0 => break,
            k => n += k,
        }
    }
    Ok(n == 4 && (head == *b"PK\x03\x04" || head == *b"PK\x05\x06"))
}

fn map_zip_error(e: ZipError) -> Error {
    match e {
        ZipError::Io(e) => reader::map_read_error(e),
        ZipError::UnsupportedArchive(m) if m.to_ascii_lowercase().contains("password") => {
            Error::Encrypted
        }
        ZipError::UnsupportedArchive(_) | ZipError::CompressionMethodNotSupported(_) => {
            Error::Unsupported
        }
        ZipError::InvalidPassword => Error::Encrypted,
        _ => Error::BrokenZip,
    }
}

/// 中身を読むときの失敗（zip の中の項目が壊れているなど）
fn map_entry_read_error(e: io::Error) -> Error {
    match e.kind() {
        io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof | io::ErrorKind::Other => {
            Error::BrokenZip
        }
        _ => Error::Io(e),
    }
}

/// 項目 `index` を読み始める。パスワード付きなら [`Error::Encrypted`]
fn entry(zip: &mut Zip, index: usize) -> Result<zip::read::ZipFile<'_, BufReader<File>>> {
    if zip.by_index_data(index).map_err(map_zip_error)?.encrypted() {
        return Err(Error::Encrypted);
    }
    zip.by_index(index).map_err(map_zip_error)
}

pub(crate) fn open(path: &Path) -> Result<Zip> {
    let file = File::open(path)?;
    ZipArchive::new(BufReader::with_capacity(256 * 1024, file)).map_err(map_zip_error)
}

/// zip の名前を文字にする
pub fn decode_name(raw: &[u8]) -> String {
    match std::str::from_utf8(raw) {
        Ok(s) => s.to_string(),
        Err(_) => encoding_rs::SHIFT_JIS
            .decode_without_bom_handling(raw)
            .0
            .into_owned(),
    }
}

/// 年月日時分秒（その地域の時刻）を、`utc_offset`（秒）を引いて UNIX 時刻にする
fn local_to_unix(y: i64, mo: i64, d: i64, h: i64, mi: i64, s: i64, utc_offset: i64) -> Option<u64> {
    // 1970-01-01 からの日数（Howard Hinnant の days_from_civil）
    let y = if mo <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (mo + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let t = days * 86_400 + h * 3600 + mi * 60 + s - utc_offset;
    u64::try_from(t).ok()
}

/// zip の項目の一覧。`utc_offset` はこの PC の UTC からのずれ（秒。日本なら 32400）
pub fn list(path: &Path, utc_offset: i64) -> Result<Vec<Entry>> {
    let mut zip = open(path)?;
    let mut out = Vec::with_capacity(zip.len());
    for i in 0..zip.len() {
        // 拡張フィールドは、中身を解かずに開いた項目から読む
        let e = zip.by_index_raw(i).map_err(map_zip_error)?;
        let stamp = e.extra_data_fields().find_map(|f| match f {
            ExtraField::ExtendedTimestamp(t) => t.mod_time(),
            _ => None,
        });
        let mtime = match stamp {
            Some(t) => Some(u64::from(t)),
            None => e.last_modified().filter(|d| d.is_valid()).and_then(|d| {
                local_to_unix(
                    d.year().into(),
                    d.month().into(),
                    d.day().into(),
                    d.hour().into(),
                    d.minute().into(),
                    d.second().into(),
                    utc_offset,
                )
            }),
        };
        out.push(Entry {
            name: decode_name(e.name_raw()),
            dir: e.is_dir(),
            size: e.size(),
            compressed: e.compressed_size(),
            mtime,
            encrypted: e.encrypted(),
        });
    }
    Ok(out)
}

/// 項目 `index` の先頭 `limit` バイトを読む。2つ目は、`limit` で切ったか
pub fn read(path: &Path, index: usize, limit: u64, cancel: &AtomicBool) -> Result<(Vec<u8>, bool)> {
    let mut zip = open(path)?;
    let entry = entry(&mut zip, index)?;
    let size = entry.size();
    let mut bytes = Vec::with_capacity(size.min(limit) as usize);
    let mut r = entry.take(limit);
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        match r.read(&mut buf).map_err(map_entry_read_error)? {
            0 => break,
            n => bytes.extend_from_slice(&buf[..n]),
        }
    }
    Ok((bytes, size > limit))
}

/// 項目 `indices` を、zip を1回だけ開いて読む。大きさが `limit` を超える項目と、
/// パスワード付き・壊れた項目は、結果に入れない（中止だけがエラー）。結果は `indices` の順
pub fn read_many(
    path: &Path,
    indices: &[usize],
    limit: u64,
    cancel: &AtomicBool,
) -> Result<Vec<(usize, Vec<u8>)>> {
    let mut zip = open(path)?;
    let mut out = Vec::with_capacity(indices.len());
    let mut buf = vec![0u8; 256 * 1024];
    'items: for &index in indices {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        let Ok(entry) = entry(&mut zip, index) else {
            continue;
        };
        if entry.size() > limit {
            continue;
        }
        let mut bytes = Vec::with_capacity(entry.size() as usize);
        let mut r = entry.take(limit + 1);
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(Error::Cancelled);
            }
            match r.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => bytes.extend_from_slice(&buf[..n]),
                Err(_) => continue 'items,
            }
        }
        if bytes.len() as u64 > limit {
            continue;
        }
        out.push((index, bytes));
    }
    Ok(out)
}

/// 開いた zip の項目 `index` を `out` へ書く。`on_read(読んだバイト数)` は読むたびに呼ぶ
pub(crate) fn copy_entry(
    zip: &mut Zip,
    index: usize,
    out: &mut dyn io::Write,
    cancel: &AtomicBool,
    on_read: &mut dyn FnMut(u64),
) -> Result<()> {
    let mut entry = entry(zip, index)?;
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        let n = entry.read(&mut buf).map_err(map_entry_read_error)?;
        if n == 0 {
            return Ok(());
        }
        out.write_all(&buf[..n])?;
        on_read(n as u64);
    }
}

/// zip の中の unitypackage（項目 `index`）を、解いた tar にして `tar_path` へ書きながら索引を作る。
/// `on_progress(読んだバイト数, unitypackage の大きさ)`
pub fn open_package(
    path: &Path,
    index: usize,
    tar_path: &Path,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(u64, u64),
) -> Result<Vec<Asset>> {
    let mut zip = open(path)?;
    let entry = entry(&mut zip, index)?;
    let total = entry.size();
    let (assets, _) = reader::scan_stream(
        entry,
        total,
        Some((tar_path, CopyMode::Required)),
        cancel,
        on_progress,
    )
    .map_err(|e| match e {
        // zip の側の壊れも、unitypackage の壊れとして知らせる
        Error::BrokenZip => Error::NotPackage,
        e => e,
    })?;
    Ok(assets)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 名前は_utf8_でなければ_shift_jis() {
        assert_eq!(decode_name("説明書.txt".as_bytes()), "説明書.txt");
        // 「説明書.txt」を Shift_JIS で
        let sjis = encoding_rs::SHIFT_JIS.encode("説明書.txt").0;
        assert!(std::str::from_utf8(&sjis).is_err());
        assert_eq!(decode_name(&sjis), "説明書.txt");
        assert_eq!(decode_name(b"Assets/a.png"), "Assets/a.png");
    }

    #[test]
    fn dos_の日時を_unix_時刻にする() {
        assert_eq!(local_to_unix(1970, 1, 1, 0, 0, 0, 0), Some(0));
        // 2024-02-29 12:34:56 JST = 03:34:56 UTC
        assert_eq!(
            local_to_unix(2024, 2, 29, 12, 34, 56, 9 * 3600),
            Some(1_709_177_696)
        );
        assert_eq!(local_to_unix(1970, 1, 1, 0, 0, 0, 9 * 3600), None);
    }
}
