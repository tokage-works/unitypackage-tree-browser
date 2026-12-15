use std::io;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("読み書きに失敗しました: {0}")]
    Io(#[from] io::Error),
    /// gzip・tar として読めない、または unitypackage の形をしていない
    #[error("unitypackage として読めません")]
    NotPackage,
    /// zip として読めない（壊れている）
    #[error("zip として読めません")]
    BrokenZip,
    /// パスワード付きの zip の項目
    #[error("パスワード付きの項目です")]
    Encrypted,
    /// 対応していない圧縮方式の zip の項目
    #[error("対応していない圧縮方式です")]
    Unsupported,
    #[error("中止しました")]
    Cancelled,
}

impl Error {
    /// ログに書く短い名前（パスや本文を含めない）
    pub fn kind(&self) -> &'static str {
        match self {
            Error::Io(e) => match e.kind() {
                io::ErrorKind::NotFound => "not_found",
                io::ErrorKind::PermissionDenied => "permission_denied",
                io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof => "broken",
                io::ErrorKind::StorageFull => "storage_full",
                _ => "io",
            },
            Error::NotPackage => "not_package",
            Error::BrokenZip => "broken_zip",
            Error::Encrypted => "encrypted",
            Error::Unsupported => "unsupported",
            Error::Cancelled => "cancelled",
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;
