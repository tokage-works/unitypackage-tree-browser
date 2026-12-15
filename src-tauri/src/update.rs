//! 配布（Velopack）の更新。
//!
//! Velopack でインストールしたもの（Setup とポータブル版の zip）だけが更新を確かめる。
//! 開発版や、exe だけを置いたものは `UpdateManager::new` が失敗するので何もしない。
//! 新しい版は裏で確かめてダウンロードまで済ませ、画面に知らせる（`update-ready`）。
//! 入れるのは、画面のボタン（`apply_after_exit` のあとアプリを終える）か、次の起動（`apply_pending_on_startup`）。
//! Velopack の起動時の自動適用は使わない（2つ目の起動でも適用が始まり、1つ目のプロセスを止めてしまうため）。
//!
//! 設定の「新しい版を自動で確かめる」（`check_updates`）を外すと、確かめに行かない。
//! 失敗は画面に出さず、ログに種類の名前だけを残す（URL やエラーの本文は書かない）。

use std::sync::Mutex;
use std::time::Duration;

use tauri::{AppHandle, Emitter, Manager};
use velopack::sources::GithubSource;
use velopack::{Error, UpdateCheck, UpdateInfo, UpdateManager, VelopackApp};

use crate::commands::AppState;
use crate::log;

/// 更新の取得元（GitHub のリポジトリの Releases）。Cargo.toml の repository の値
const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");
/// ダウンロードが済んだことを画面へ知らせるイベント。値は新しい版の文字列
pub const EVENT_UPDATE_READY: &str = "update-ready";
/// 起動から最初の確認まで（起動の邪魔をしない）
const FIRST_CHECK_DELAY: Duration = Duration::from_secs(5);
/// 確認の間隔（ダウンロードまで済むまで繰り返す）
const CHECK_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);
/// 設定で確認を止めているとき、設定が変わったかを見る間隔
const DISABLED_POLL: Duration = Duration::from_secs(60);

/// Velopack の起動時の処理。main の最初に呼ぶ。
/// インストールやアンインストールのときに Velopack から呼ばれたら、ここで終了する
pub fn handle_startup() {
    VelopackApp::build()
        .set_auto_apply_on_startup(false)
        // アンインストールでは、右クリックのメニューの登録も消す（この exe を指しているときだけ）
        .on_before_uninstall_fast_callback(|_| crate::shell_menu::unregister_if_here())
        .run();
}

pub struct Updater {
    /// Velopack でインストールしていなければ None
    manager: Option<UpdateManager>,
    /// ダウンロードまで済んだ新しい版
    ready: Mutex<Option<UpdateInfo>>,
}

impl Updater {
    pub fn new() -> Self {
        let manager =
            UpdateManager::new(GithubSource::new(REPOSITORY, None, false), None, None).ok();
        if manager.is_none() {
            log::event("update.not_installed");
        }
        Self {
            manager,
            ready: Mutex::new(None),
        }
    }

    /// ダウンロードが済んだ新しい版の文字列
    pub fn ready_version(&self) -> Option<String> {
        lock(&self.ready)
            .as_ref()
            .map(|info| info.TargetFullRelease.Version.clone())
    }

    /// 前回ダウンロードしたまま入れていない版があれば、入れて起動し直す（成功したら戻らない）。
    /// 単一起動の判定を通ったあと、ウィンドウを作る前に呼ぶ。戻ったら今の版で起動を続ける
    pub fn apply_pending_on_startup(&self) {
        let Some(manager) = &self.manager else { return };
        let Some(asset) = manager.get_update_pending_restart() else {
            return;
        };
        log::event("update.apply_pending");
        if let Err(err) = manager.apply_updates_and_restart(&asset) {
            log::failure("update.apply_pending", error_kind(&err));
        }
    }

    /// 裏で確かめ続け、ダウンロードが済んだら画面に知らせる。インストールしていなければ何もしない
    pub fn spawn_checks(app: AppHandle, updater: std::sync::Arc<Updater>) {
        if updater.manager.is_none() {
            return;
        }
        std::thread::spawn(move || {
            std::thread::sleep(FIRST_CHECK_DELAY);
            loop {
                if !enabled(&app) {
                    std::thread::sleep(DISABLED_POLL);
                    continue;
                }
                if let Some(version) = updater.check_and_download() {
                    let _ = app.emit(EVENT_UPDATE_READY, version);
                    return;
                }
                std::thread::sleep(CHECK_INTERVAL);
            }
        });
    }

    /// 新しい版を探してダウンロードする。済んだら新しい版の文字列
    fn check_and_download(&self) -> Option<String> {
        let manager = self.manager.as_ref()?;
        let info = match manager.check_for_updates() {
            Ok(UpdateCheck::UpdateAvailable(info)) => *info,
            Ok(UpdateCheck::NoUpdateAvailable | UpdateCheck::RemoteIsEmpty) => {
                log::event("update.none");
                return None;
            }
            Err(err) => {
                log::failure("update.check", error_kind(&err));
                return None;
            }
        };
        if let Err(err) = manager.download_updates(&info, None) {
            log::failure("update.download", error_kind(&err));
            return None;
        }
        log::event("update.downloaded");
        let version = info.TargetFullRelease.Version.clone();
        *lock(&self.ready) = Some(info);
        Some(version)
    }

    /// ダウンロードした版を、このプロセスが終わったあとに入れて起動し直すよう Velopack に頼む。
    /// 頼めたら Ok（呼んだ側でアプリを終える）。失敗したら画面向けの文
    pub fn apply_after_exit(&self) -> Result<(), String> {
        let (Some(manager), Some(info)) = (self.manager.as_ref(), lock(&self.ready).clone()) else {
            return Err("更新の準備ができていません".into());
        };
        match manager.wait_exit_then_apply_updates(&info, false, true, Vec::<String>::new()) {
            Ok(()) => {
                log::event("update.apply");
                Ok(())
            }
            Err(err) => {
                log::failure("update.apply", error_kind(&err));
                Err("更新を始められませんでした".into())
            }
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// ログに書く失敗の種類。エラーの本文には URL やパスが入るので書かない
fn error_kind(err: &Error) -> &'static str {
    match err {
        Error::FileNotFound(_) => "FileNotFound",
        Error::Io(_) => "Io",
        Error::ChecksumInvalid(..) => "ChecksumInvalid",
        Error::SizeInvalid(..) => "SizeInvalid",
        Error::Zip(_) => "Zip",
        Error::Network(_) => "Network",
        Error::Json(_) => "Json",
        Error::Semver(_) => "Semver",
        Error::InvalidPackage(_) => "InvalidPackage",
        Error::NotInstalled(_) => "NotInstalled",
        Error::NotSupported(_) => "NotSupported",
        Error::Other(_) => "Other",
        Error::Win32(_) => "Win32",
    }
}

/// 設定で、新しい版を自動で確かめることになっているか
fn enabled(app: &AppHandle) -> bool {
    app.try_state::<AppState>().is_none_or(|state| {
        state
            .settings
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .check_updates
    })
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outside_velopack_install_nothing_happens() {
        // テストの exe は Velopack でインストールしていない
        let updater = Updater::new();
        assert!(updater.manager.is_none());
        assert_eq!(updater.ready_version(), None);
        assert_eq!(updater.check_and_download(), None);
        assert!(updater.apply_after_exit().is_err());
        updater.apply_pending_on_startup();
    }
}
