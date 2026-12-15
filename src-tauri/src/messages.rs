//! 失敗を、画面に出す日本語の文にする。

use std::io;

use uptb_core::Error;

/// OS のエラーを短い文にする
pub fn describe_io(e: &io::Error) -> String {
    match e.raw_os_error() {
        Some(2 | 3) => "見つかりません".into(),
        Some(5) => "アクセスが拒否されました".into(),
        Some(32 | 33) => "ほかのプログラムが使用中です".into(),
        Some(53 | 64 | 67 | 1231) => "ネットワークの場所に繋がりません".into(),
        Some(112) => "空き容量が足りません".into(),
        Some(206) => "パスが長すぎます".into(),
        Some(code) => format!("エラー {code}"),
        None => match e.kind() {
            io::ErrorKind::NotFound => "見つかりません".into(),
            io::ErrorKind::PermissionDenied => "アクセスが拒否されました".into(),
            io::ErrorKind::StorageFull => "空き容量が足りません".into(),
            _ => "原因不明".into(),
        },
    }
}

/// zip の側の失敗（開く・中を開く・展開に共通）
fn zip_message(e: &Error) -> Option<String> {
    Some(match e {
        Error::BrokenZip => {
            "zip として読めませんでした。壊れているか、別の形式のファイルです".into()
        }
        Error::Encrypted => "パスワード付きの zip には対応していません".into(),
        Error::Unsupported => "この zip の圧縮方式には対応していません".into(),
        _ => return None,
    })
}

/// 開くときの失敗
pub fn open_message(e: &Error) -> String {
    if let Some(m) = zip_message(e) {
        return m;
    }
    match e {
        Error::Io(io) => format!("パッケージを読めませんでした（{}）", describe_io(io)),
        Error::Cancelled => "中止しました".into(),
        _ => "unitypackage として読めませんでした。壊れているか、別の形式のファイルです".into(),
    }
}

/// zip の中の unitypackage を開くときの失敗
pub fn inner_message(e: &Error) -> String {
    if let Some(m) = zip_message(e) {
        return format!("unitypackage を開けませんでした。{m}");
    }
    match e {
        Error::Io(io) => format!(
            "unitypackage を一時フォルダへ取り出せませんでした（{}）",
            describe_io(io)
        ),
        Error::Cancelled => "中止しました".into(),
        _ => "zip の中の unitypackage を読めませんでした。壊れているか、別の形式のファイルです"
            .into(),
    }
}

/// 展開するときの失敗
pub fn extract_message(e: &Error) -> String {
    if let Some(m) = zip_message(e) {
        return format!("展開できませんでした。{m}");
    }
    match e {
        Error::Io(io) => format!("展開できませんでした（{}）", describe_io(io)),
        Error::Cancelled => "中止しました".into(),
        _ => "パッケージの途中が壊れていて、最後まで展開できませんでした".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn すべての失敗に日本語の文がある() {
        let all = || {
            [
                Error::Io(io::Error::from_raw_os_error(112)),
                Error::Io(io::Error::other("x")),
                Error::NotPackage,
                Error::BrokenZip,
                Error::Encrypted,
                Error::Unsupported,
                Error::Cancelled,
            ]
        };
        for e in all() {
            for m in [open_message(&e), extract_message(&e), inner_message(&e)] {
                assert!(
                    m.chars().any(|c| ('\u{3040}'..='\u{30ff}').contains(&c)),
                    "{e:?}: {m}"
                );
            }
        }
        assert_eq!(
            extract_message(&Error::Io(io::Error::from_raw_os_error(112))),
            "展開できませんでした（空き容量が足りません）"
        );
    }
}
