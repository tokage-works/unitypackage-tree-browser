//! 設定（展開先・.meta を出すか・パッケージ名のフォルダを作るか）。`%APPDATA%\<identifier>\settings.json` に置く。

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::Duration;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// 展開先のフォルダ（空なら未指定）
    #[serde(deserialize_with = "lenient")]
    pub dest: String,
    /// .meta も書き出す（既定は出さない）
    #[serde(deserialize_with = "lenient")]
    pub include_meta: bool,
    /// 展開先の下にパッケージ名のフォルダを作る（既定は作らない）
    #[serde(deserialize_with = "lenient")]
    pub package_folder: bool,
}

/// 型の違う値は、その項目だけ既定値に読み替える（ファイル全体を壊れた扱いにしない）
fn lenient<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned + Default,
{
    let value = serde_json::Value::deserialize(d)?;
    Ok(T::deserialize(value).unwrap_or_default())
}

impl Settings {
    /// 読んだ値・画面から来た値を、使える形に直す
    pub fn sanitized(mut self) -> Settings {
        if self.dest.chars().any(char::is_control) || !Path::new(&self.dest).is_absolute() {
            self.dest.clear();
        }
        self
    }
}

pub enum Loaded {
    /// ファイルがない
    Missing,
    Ok(Settings),
    /// 壊れていたので退避した（退避先）
    Broken(Option<PathBuf>),
    /// 読めなかった（ロック・権限）。中身は正しいかもしれないので、上書きしない
    Unreadable,
}

/// 設定を読む。先頭の BOM は外す（メモ帳で保存すると付く）
pub fn load(path: &Path, stamp: &str) -> Loaded {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Loaded::Missing,
        Err(_) => return Loaded::Unreadable,
    };
    let body = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
    match serde_json::from_slice::<Settings>(body) {
        Ok(value) => Loaded::Ok(value.sanitized()),
        Err(_) => Loaded::Broken(move_aside(path, stamp)),
    }
}

/// 壊れた設定を `<名前>.<日時>.bad.json` に退避する。名前が重なったら -2、-3
fn move_aside(path: &Path, stamp: &str) -> Option<PathBuf> {
    let stem = path.file_stem()?.to_string_lossy().into_owned();
    let dir = path.parent()?;
    let compact: String = stamp.chars().filter(char::is_ascii_digit).collect();
    for n in 1..100 {
        let suffix = if n == 1 {
            String::new()
        } else {
            format!("-{n}")
        };
        let target = dir.join(format!("{stem}.{compact}{suffix}.bad.json"));
        if target.exists() {
            continue;
        }
        return fs::rename(path, &target).ok().map(|_| target);
    }
    None
}

/// 一時ファイルに書いてから置き換える。Dropbox やウイルス対策が一瞬掴むことがあるので、少し待ってやり直す
pub fn save(path: &Path, value: &Settings) -> io::Result<()> {
    let bytes = serde_json::to_vec_pretty(value).map_err(io::Error::other)?;
    let dir = path.parent().ok_or_else(|| io::Error::other("no parent"))?;
    fs::create_dir_all(dir)?;
    let temp = dir.join(format!("settings.{}.tmp", std::process::id()));
    fs::write(&temp, &bytes)?;
    let mut last = None;
    for attempt in 0..20u64 {
        match fs::rename(&temp, path) {
            Ok(()) => return Ok(()),
            Err(e) => {
                last = Some(e);
                sleep(Duration::from_millis(20 + attempt * 10));
            }
        }
    }
    let _ = fs::remove_file(&temp);
    Err(last.unwrap_or_else(|| io::Error::other("rename")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "uptb-settings-{label}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn 保存して読み戻す() {
        let dir = temp_dir("roundtrip");
        let path = dir.join("settings.json");
        assert!(matches!(
            load(&path, "2026-12-14 10:00:00"),
            Loaded::Missing
        ));
        let s = Settings {
            dest: r"D:\展開先".into(),
            include_meta: true,
            package_folder: true,
        };
        save(&path, &s).unwrap();
        match load(&path, "2026-12-14 10:00:00") {
            Loaded::Ok(v) => assert_eq!(v, s),
            _ => panic!("読めない"),
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn 壊れていたら退避する() {
        let dir = temp_dir("broken");
        let path = dir.join("settings.json");
        fs::write(&path, b"{ not json").unwrap();
        match load(&path, "2026-12-14 10:00:00") {
            Loaded::Broken(Some(aside)) => {
                assert_eq!(
                    aside.file_name().unwrap().to_string_lossy(),
                    "settings.20261214100000.bad.json"
                );
                assert!(!path.exists());
            }
            _ => panic!("退避していない"),
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn おかしな値を直す() {
        let v: Settings =
            serde_json::from_str(r#"{"dest":"relative","includeMeta":"yes","x":1}"#).unwrap();
        let v = v.sanitized();
        assert_eq!(v.dest, "");
        assert!(!v.include_meta);
    }
}
