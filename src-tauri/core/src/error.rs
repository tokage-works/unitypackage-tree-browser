use std::io;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("読み書きに失敗しました: {0}")]
    Io(#[from] io::Error),
    /// gzip・tar として読めない、または unitypackage の形をしていない
    #[error("unitypackage として読めません")]
    NotPackage,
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
            Error::Cancelled => "cancelled",
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;
