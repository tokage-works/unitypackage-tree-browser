//! ウィンドウの位置と大きさを覚える。`%APPDATA%\<identifier>\window.json` に置く。
//! 閉じるときに書き、次の起動でウィンドウを表示する前に戻す。画面の外になる位置は、Windows が見える所へ寄せる
//! （`win::set_window_placement`）。

use std::fs;
use std::path::Path;

use crate::settings::write_json;
use crate::win::Placement;

/// これより小さい・大きいものは覚え違いとみなす（物理ピクセル）
const MIN: i32 = 200;
const MAX: i32 = 20_000;
/// ほかのウィンドウが開いているとき、重ならないようにずらす量（物理ピクセル）
const CASCADE: i32 = 32;

pub fn load(path: &Path) -> Option<Placement> {
    let bytes = fs::read(path).ok()?;
    let p: Placement = serde_json::from_slice(&bytes).ok()?;
    valid(&p).then_some(p)
}

pub fn save(path: &Path, p: &Placement) {
    if valid(p) {
        let _ = write_json(path, p);
    }
}

fn valid(p: &Placement) -> bool {
    let (w, h) = (p.right - p.left, p.bottom - p.top);
    (MIN..=MAX).contains(&w)
        && (MIN..=MAX).contains(&h)
        && p.left.abs() <= MAX
        && p.top.abs() <= MAX
}

/// ほかに `others` 個のウィンドウが開いているとき、そのぶん右下へずらす（8個ごとに元へ戻る）
pub fn cascade(p: Placement, others: usize) -> Placement {
    let n = (others % 8) as i32 * CASCADE;
    Placement {
        left: p.left + n,
        top: p.top + n,
        right: p.right + n,
        bottom: p.bottom + n,
        ..p
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const P: Placement = Placement {
        left: 100,
        top: 50,
        right: 1100,
        bottom: 730,
        maximized: false,
    };

    #[test]
    fn 保存して読み戻す_おかしな値は読まない() {
        let dir = std::env::temp_dir().join(format!("uptb-window-{}", std::process::id()));
        let path = dir.join("window.json");
        save(&path, &P);
        assert_eq!(load(&path), Some(P));
        fs::write(
            &path,
            br#"{"left":0,"top":0,"right":10,"bottom":10,"maximized":false}"#,
        )
        .unwrap();
        assert_eq!(load(&path), None);
        fs::write(&path, b"broken").unwrap();
        assert_eq!(load(&path), None);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ほかのウィンドウがあればずらす() {
        assert_eq!(cascade(P, 0), P);
        let moved = cascade(P, 2);
        assert_eq!(
            (moved.left, moved.top, moved.right, moved.bottom),
            (164, 114, 1164, 794)
        );
        assert_eq!(cascade(P, 8), P);
    }
}
