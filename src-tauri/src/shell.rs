//! WebView をブラウザとして振る舞わせない設定（キー操作・ホイールなどは画面側の browser.ts でも止める）

use tauri::webview::NewWindowResponse;
use tauri::{Runtime, Url, WebviewWindow, WebviewWindowBuilder};

/// 同梱の画面の URL か。Windows の Tauri は同梱の画面を http://tauri.localhost から配る
pub fn is_app_url(url: &Url) -> bool {
    if url.as_str() == "about:blank" {
        return true;
    }
    matches!(url.scheme(), "http" | "https")
        && url.host_str() == Some("tauri.localhost")
        && url.port().is_none()
}

/// 自分の画面以外への移動・新しいウィンドウ・ダウンロードをすべて断る。
/// バージョン情報のリンクは、画面から種類だけを受け取り、Rust が既定のブラウザで開く（commands.rs の open_link）
pub fn restrict<'a, R: Runtime, M: tauri::Manager<R>>(
    builder: WebviewWindowBuilder<'a, R, M>,
) -> WebviewWindowBuilder<'a, R, M> {
    builder
        .on_navigation(is_app_url)
        .on_new_window(|_, _| NewWindowResponse::Deny)
        .on_download(|_, _| false)
}

/// WebView2 の設定：既定の右クリックメニューとリンクの URL 表示を消す（画面に文字の入力欄は無い）。
/// release ではブラウザのキー操作（F5・Ctrl+P・Ctrl+F など）も止める
pub fn harden<R: Runtime>(window: &WebviewWindow<R>) {
    let _ = window.with_webview(|webview| unsafe {
        use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Settings3;
        use windows_core::Interface;

        let Ok(core) = webview.controller().CoreWebView2() else {
            return;
        };
        let Ok(settings) = core.Settings() else {
            return;
        };
        let _ = settings.SetIsStatusBarEnabled(false);
        if !cfg!(debug_assertions) {
            let _ = settings.SetAreDefaultContextMenusEnabled(false);
            if let Ok(s3) = settings.cast::<ICoreWebView2Settings3>() {
                let _ = s3.SetAreBrowserAcceleratorKeysEnabled(false);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    #[test]
    fn 同梱の画面だけを通す() {
        assert!(is_app_url(&url("http://tauri.localhost/")));
        assert!(is_app_url(&url("http://tauri.localhost/index.html#x")));
        assert!(is_app_url(&url("https://tauri.localhost/")));
        assert!(is_app_url(&url("about:blank")));
    }

    #[test]
    fn 外部やよく似た名前は通さない() {
        for s in [
            "http://tauri.localhost.example.com/",
            "http://tauri.localhost:8080/",
            "https://example.com/",
            "file:///C:/Windows/win.ini",
            "http://evil.example/tauri.localhost",
            "ms-settings:privacy",
        ] {
            assert!(!is_app_url(&url(s)), "{s}");
        }
    }
}
