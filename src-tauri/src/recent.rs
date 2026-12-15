//! 最近開いたファイル（5件）。`%APPDATA%\<identifier>\recent.json` に置く。
//! settings.json と分けるのは、画面が設定を丸ごと書き戻すたびに、ほかのウィンドウが足した分を消さないため。
//! 足すときは毎回ファイルを読み直す。

use std::fs;
use std::path::Path;

use crate::settings::write_json;

pub const MAX: usize = 5;

/// 覚えているファイル。もう無いファイルは外す
pub fn load(path: &Path) -> Vec<String> {
    read(path)
        .into_iter()
        .filter(|p| Path::new(p).is_file())
        .collect()
}

fn read(path: &Path) -> Vec<String> {
    let Ok(bytes) = fs::read(path) else {
        return Vec::new();
    };
    let body = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
    serde_json::from_slice::<Vec<serde_json::Value>>(body)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .filter(|p| Path::new(p).is_absolute() && !p.chars().any(char::is_control))
        .collect()
}

/// `opened` を先頭に足して書き、足したあとの一覧を返す。同じパス（大文字と小文字は区別しない）は1つにまとめる
pub fn push(path: &Path, opened: &str) -> Vec<String> {
    let mut list = load(path);
    list.retain(|p| !p.eq_ignore_ascii_case(opened));
    list.insert(0, opened.to_owned());
    list.truncate(MAX);
    // 書けなくても開くことはできるので、失敗は知らせない
    let _ = write_json(path, &list);
    list
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "uptb-recent-{label}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn file(dir: &Path, name: &str) -> String {
        let p = dir.join(name);
        fs::write(&p, b"x").unwrap();
        p.display().to_string()
    }

    #[test]
    fn 先頭に足し_同じものはまとめ_5件まで() {
        let dir = temp_dir("push");
        let list = dir.join("recent.json");
        let files: Vec<String> = (0..7)
            .map(|i| file(&dir, &format!("{i}.unitypackage")))
            .collect();
        for f in &files {
            push(&list, f);
        }
        let got = push(&list, &files[4].to_uppercase());
        assert_eq!(got.len(), MAX);
        assert_eq!(got[0], files[4].to_uppercase());
        assert_eq!(
            &got[1..],
            &[
                files[6].clone(),
                files[5].clone(),
                files[3].clone(),
                files[2].clone()
            ]
        );
        assert_eq!(load(&list), got);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn 無くなったファイルとおかしな値は外す() {
        let dir = temp_dir("load");
        let list = dir.join("recent.json");
        let kept = file(&dir, "a.zip");
        let gone = dir.join("gone.zip").display().to_string();
        let json =
            serde_json::to_string(&serde_json::json!([kept, gone, "relative.zip", 3])).unwrap();
        fs::write(&list, json).unwrap();
        assert_eq!(load(&list), vec![kept]);
        fs::write(&list, b"{ broken").unwrap();
        assert!(load(&list).is_empty());
        let _ = fs::remove_dir_all(&dir);
    }
}
