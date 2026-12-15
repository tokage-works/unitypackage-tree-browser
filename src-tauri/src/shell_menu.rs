//! エクスプローラーの .unitypackage・.zip の右クリックメニューに「UnityPackage Tree Browser で開く」を出す。
//!
//! 自分のユーザーの範囲（HKCU）の `SystemFileAssociations\<拡張子>\shell` に動詞を足す。
//! 管理者権限は要らず、Unity や zip の関連付け（ダブルクリックで開くアプリ）は変えない。
//! どちらも、ユーザーが設定で選んだときだけ登録する（.zip はすべての zip のメニューに出るため、別に選ぶ）。
//! Windows 11 では、この形の項目は「その他のオプションを確認」（Shift+F10）の中に出る。
//! 登録の有無はレジストリそのものを正とする（設定ファイルには持たない）。

use std::path::Path;

use crate::win;

/// 登録する対象
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Target {
    Unitypackage,
    Zip,
}

impl Target {
    pub const ALL: [Target; 2] = [Target::Unitypackage, Target::Zip];

    fn key(self) -> &'static str {
        let check = cfg!(debug_assertions) && std::env::var_os("UPTB_PROFILE").is_some();
        match (self, check) {
            (Target::Unitypackage, false) => {
                r"Software\Classes\SystemFileAssociations\.unitypackage\shell\UnityPackageTreeBrowser"
            }
            (Target::Zip, false) => {
                r"Software\Classes\SystemFileAssociations\.zip\shell\UnityPackageTreeBrowser"
            }
            // 確認用（開発版で UPTB_PROFILE を指定したとき）の置き場。エクスプローラーは読まないので、
            // 確認のたびにこの PC の本物の右クリックのメニューを書き換えない
            (Target::Unitypackage, true) => {
                r"Software\unitypackage-tree-browser-check\shell\UnityPackageTreeBrowser"
            }
            (Target::Zip, true) => {
                r"Software\unitypackage-tree-browser-check\zip\shell\UnityPackageTreeBrowser"
            }
        }
    }
}
pub const LABEL: &str = "UnityPackage Tree Browser で開く";

/// 今の登録の状態
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    /// 登録されている exe（コマンドから読んだもの）。登録が無ければ None
    pub registered: Option<String>,
    /// このプロセスの exe
    pub this_exe: String,
}

impl Status {
    /// 登録が、このプロセスの exe を指している
    pub fn points_here(&self) -> bool {
        self.registered.as_deref().is_some_and(|r| {
            Path::new(r)
                .as_os_str()
                .eq_ignore_ascii_case(&self.this_exe)
        })
    }
}

fn this_exe() -> String {
    std::env::current_exe()
        .map(|p| p.display().to_string())
        .unwrap_or_default()
}

pub fn status(target: Target) -> Status {
    let registered = win::reg_get_string(&format!(r"{}\command", target.key()), None)
        .and_then(|command| exe_in_command(&command));
    Status {
        registered,
        this_exe: this_exe(),
    }
}

/// このプロセスの exe を登録する（前の登録は上書きする）
pub fn register(target: Target) -> Result<Status, String> {
    let exe = this_exe();
    if exe.is_empty() {
        return Err("この exe の場所が分かりませんでした".into());
    }
    let key = target.key();
    let ok = win::reg_set_string(key, None, LABEL)
        && win::reg_set_string(key, Some("Icon"), &format!("\"{exe}\",0"))
        && win::reg_set_string(&format!(r"{key}\command"), None, &command_line(&exe));
    win::notify_assoc_changed();
    if ok {
        Ok(status(target))
    } else {
        // 書きかけを残さない
        win::reg_delete_tree(key);
        Err("右クリックのメニューに登録できませんでした".into())
    }
}

/// 登録を消す（無ければ何もしない）
pub fn unregister(target: Target) -> Result<Status, String> {
    let ok = win::reg_delete_tree(target.key());
    win::notify_assoc_changed();
    if ok {
        Ok(status(target))
    } else {
        Err("右クリックのメニューから消せませんでした".into())
    }
}

/// アンインストールのときに呼ぶ。登録がこの exe を指していれば消す（別の場所の exe の登録は残す）
pub fn unregister_if_here() {
    for target in Target::ALL {
        if status(target).points_here() {
            let _ = unregister(target);
        }
    }
}

/// 右クリックで実行するコマンド。`%1` に選んだファイルのパスが入る
fn command_line(exe: &str) -> String {
    format!("\"{exe}\" \"%1\"")
}

/// コマンドから exe のパスを取り出す（`"C:\…\a.exe" "%1"` の形。引用符が無ければ最初の空白まで）
fn exe_in_command(command: &str) -> Option<String> {
    let command = command.trim();
    let exe = match command.strip_prefix('"') {
        Some(rest) => rest.split('"').next()?,
        None => command.split_whitespace().next()?,
    };
    (!exe.is_empty()).then(|| exe.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_round_trips_to_the_exe() {
        let exe = r"C:\Users\me\AppData\Local\UnityPackageTreeBrowser\current\unitypackage-tree-browser.exe";
        assert_eq!(exe_in_command(&command_line(exe)).as_deref(), Some(exe));
        assert_eq!(
            exe_in_command(r"C:\tools\a.exe %1").as_deref(),
            Some(r"C:\tools\a.exe")
        );
        assert_eq!(exe_in_command("  "), None);
        assert_eq!(exe_in_command(r#""" "%1""#), None);
    }

    #[test]
    fn points_here_ignores_case() {
        let s = Status {
            registered: Some(r"c:\tools\A.exe".into()),
            this_exe: r"C:\Tools\a.exe".into(),
        };
        assert!(s.points_here());
        let other = Status {
            registered: Some(r"D:\other\a.exe".into()),
            ..s.clone()
        };
        assert!(!other.points_here());
        let none = Status {
            registered: None,
            ..s
        };
        assert!(!none.points_here());
    }
}
