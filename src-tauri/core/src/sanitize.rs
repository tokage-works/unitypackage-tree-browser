//! `pathname` の中身を、Windows で安全に書き出せるパスの部品に直す。
//!
//! unitypackage は誰でも作れるので、`..` や絶対パスで展開先の外を指すことがある。
//! そうしたものは弾き、Windows で使えない文字や名前は置き換える。

/// `pathname` から読んだ1つのパスを、部品（フォルダ名・ファイル名）の並びにする。
///
/// - 1行目だけを使う（古い形式では2行目に `00` などが続く）
/// - `\` も区切りとして扱い、空の部品と `.` は捨てる
/// - `..`・ドライブ名・`\\server` のような絶対パスは `None`（展開しない）
/// - Windows で使えない文字は `_` に、予約された名前（`CON` など）には先頭に `_` を付ける
pub fn components(pathname: &str) -> Option<Vec<String>> {
    let line = pathname
        .lines()
        .next()
        .unwrap_or("")
        .trim_end_matches(['\r', '\0']);
    if line.starts_with(['/', '\\']) {
        return None;
    }
    let mut parts = Vec::new();
    for part in line.split(['/', '\\']) {
        match part {
            "" | "." => continue,
            ".." => return None,
            _ => {}
        }
        // 先頭が `C:` のようなドライブの指定なら絶対パス。途中の `:` は clean_part が `_` にする
        if parts.is_empty()
            && part.len() >= 2
            && part.as_bytes()[1] == b':'
            && part.as_bytes()[0].is_ascii_alphabetic()
        {
            return None;
        }
        parts.push(clean_part(part));
    }
    if parts.is_empty() { None } else { Some(parts) }
}

/// 1つの部品を Windows で使える名前にする
fn clean_part(part: &str) -> String {
    let mut s: String = part
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '|' | '?' | '*' => '_',
            c if (c as u32) < 0x20 => '_',
            c => c,
        })
        .collect();
    // 末尾の `.` と空白は Windows が黙って消すので、別の名前とぶつかる
    let kept = s.trim_end_matches(['.', ' ']).len();
    if kept < s.len() {
        let n = s.len() - kept;
        s.truncate(kept);
        s.extend(std::iter::repeat_n('_', n));
    }
    if is_reserved(&s) {
        s.insert(0, '_');
    }
    s
}

/// `CON`・`NUL`・`COM1` など、拡張子を付けても使えない名前か
fn is_reserved(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || ((stem.starts_with("COM") || stem.starts_with("LPT"))
        && stem.len() == 4
        && matches!(stem.as_bytes()[3], b'1'..=b'9'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(s: &str) -> Option<Vec<String>> {
        components(s)
    }

    fn v(parts: &[&str]) -> Option<Vec<String>> {
        Some(parts.iter().map(|s| s.to_string()).collect())
    }

    #[test]
    fn ふつうのパス() {
        assert_eq!(c("Assets/Foo/Bar.png"), v(&["Assets", "Foo", "Bar.png"]));
    }

    #[test]
    fn 二行目と改行は使わない() {
        assert_eq!(c("Assets/a.txt\n00"), v(&["Assets", "a.txt"]));
        assert_eq!(c("Assets/a.txt\r\n00\r\n"), v(&["Assets", "a.txt"]));
    }

    #[test]
    fn 区切りの揺れをそろえる() {
        assert_eq!(
            c("Assets\\Foo//./Bar.png"),
            v(&["Assets", "Foo", "Bar.png"])
        );
    }

    #[test]
    fn 外を指すものは弾く() {
        for s in [
            "../x",
            "Assets/../../x",
            "/etc/passwd",
            "\\\\server\\share\\x",
            "C:/Windows/x",
            "c:x",
            "",
        ] {
            assert_eq!(c(s), None, "{s}");
        }
    }

    #[test]
    fn 使えない文字と名前を置き換える() {
        assert_eq!(c("Assets/a:b?.txt"), v(&["Assets", "a_b_.txt"]));
        assert_eq!(c("Assets/C:x"), v(&["Assets", "C_x"]));
        assert_eq!(c("Assets/CON.txt"), v(&["Assets", "_CON.txt"]));
        assert_eq!(c("Assets/com1"), v(&["Assets", "_com1"]));
        assert_eq!(c("Assets/COM10"), v(&["Assets", "COM10"]));
        assert_eq!(c("Assets/dot."), v(&["Assets", "dot_"]));
        assert_eq!(c("Assets/sp "), v(&["Assets", "sp_"]));
        assert_eq!(c("Assets/tab\there"), v(&["Assets", "tab_here"]));
    }

    #[test]
    fn 日本語はそのまま() {
        assert_eq!(
            c("Assets/衣装/テクスチャ.png"),
            v(&["Assets", "衣装", "テクスチャ.png"])
        );
    }
}
