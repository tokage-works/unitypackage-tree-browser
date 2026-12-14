//! 調べるためのログ（ログのフォルダの `app.log` に 1 行ずつ書き足す）。
//!
//! 形式は `2026-12-10 16:43:10 0.1.0 [info] 名前 種類`（ローカル時刻と版が行頭）。
//! 書けるのは決めた名前と失敗の種類だけ（`event`・`failure`）。パスやファイル名は書かない。
//! 1MB を超えたら `app.log.1` に付け替える（1 世代だけ）。書けなくてもアプリは止めない。

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

const MAX_BYTES: u64 = 1024 * 1024;

static PATH: OnceLock<PathBuf> = OnceLock::new();
/// 別々のスレッドからの書き込みが混ざらないようにする
static WRITING: Mutex<()> = Mutex::new(());

/// 置き場を決める（setup で1回だけ呼ぶ）
pub fn setup(dir: &Path) {
    if fs::create_dir_all(dir).is_ok() {
        let _ = PATH.set(dir.join("app.log"));
    }
}

/// 決まった名前の出来事を書く
pub fn event(name: &str) {
    write("info", name);
}

/// 失敗を書く。種類は `Error::kind` などの短い名前だけを渡す
pub fn failure(name: &str, kind: &str) {
    write("warn", &format!("{name} {kind}"));
}

fn write(level: &str, msg: &str) {
    let Some(path) = PATH.get() else {
        return;
    };
    let _guard = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    append(path, &line(&now_stamp(), level, msg));
}

/// 1件を必ず1行にする
fn line(stamp: &str, level: &str, msg: &str) -> String {
    let one = msg.replace(['\r', '\n'], " ");
    format!("{stamp} {} [{level}] {one}\r\n", env!("CARGO_PKG_VERSION"))
}

fn append(path: &Path, text: &str) {
    if fs::metadata(path).is_ok_and(|m| m.len() > MAX_BYTES) {
        let mut old = path.as_os_str().to_os_string();
        old.push(".1");
        let _ = fs::remove_file(&old);
        let _ = fs::rename(path, &old);
    }
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = file.write_all(text.as_bytes());
    }
}

/// 今の日時（PC の時計の現地時刻）を `YYYY-MM-DD HH:MM:SS` で
pub fn now_stamp() -> String {
    // SAFETY: 引数のない取得のみ
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 一件を一行にする() {
        let l = line("2026-12-10 16:43:10", "info", "a\nb\rc");
        assert_eq!(
            l,
            format!(
                "2026-12-10 16:43:10 {} [info] a b c\r\n",
                env!("CARGO_PKG_VERSION")
            )
        );
    }

    #[test]
    fn 大きくなったら付け替える() {
        let dir = std::env::temp_dir().join(format!("uptb-log-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("app.log");
        fs::write(&path, vec![b'x'; MAX_BYTES as usize + 1]).unwrap();
        append(&path, "new\r\n");
        assert_eq!(fs::read_to_string(&path).unwrap(), "new\r\n");
        assert_eq!(
            fs::metadata(dir.join("app.log.1")).unwrap().len(),
            MAX_BYTES + 1
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
