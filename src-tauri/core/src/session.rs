//! 開いたもの（unitypackage か zip）を1つにまとめる。
//!
//! - unitypackage：パッケージ1つ（番号 0）。大きいものは、開くときに解いた tar を一時ファイルへ書き写す
//! - zip：zip の中をツリーにし、`.unitypackage` は中を開いたときにパッケージとして足す（[`Session::load`]）。
//!   中の unitypackage は、必ず解いた tar を一時ファイルへ書き、以後はそこから読む
//!
//! 一時ファイルは、それを使うパッケージ（[`Loaded`]）が無くなったときに消す。

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use crate::archive::{self, Entry};
use crate::error::{Error, Result};
use crate::reader::{self, Asset, Source};
use crate::tree::{self, Issues, Kind, Origin, Tree};

/// 開いたパッケージ1つ
#[derive(Debug)]
pub struct Loaded {
    /// 読み直す元（unitypackage そのものか、書き写した解いた tar）
    pub file: PathBuf,
    /// `file` は解いた tar
    pub raw: bool,
    pub assets: Vec<Asset>,
    /// ツリーの中の根（unitypackage を直接開いたときは [`tree::ROOT`]、zip の中なら Package のノード）
    pub node: usize,
    /// `file` は一時ファイル（無くなったら消す）
    temp: bool,
}

impl Loaded {
    pub fn source(&self) -> Source<'_> {
        Source {
            file: &self.file,
            raw: self.raw,
            assets: &self.assets,
        }
    }
}

impl Drop for Loaded {
    fn drop(&mut self) {
        if self.temp {
            let _ = fs::remove_file(&self.file);
        }
    }
}

/// 開いた zip
#[derive(Debug, Clone)]
pub struct Zip {
    pub path: PathBuf,
    pub entries: Vec<Entry>,
}

#[derive(Debug, Clone)]
pub struct Session {
    pub tree: Tree,
    pub zip: Option<Arc<Zip>>,
    /// 開いたパッケージ（[`Origin::Asset`] の `pkg` の番号の順）
    pub packages: Vec<Arc<Loaded>>,
}

/// 開き方
pub struct OpenOptions<'a> {
    /// unitypackage がこの大きさ以上なら、解いた tar を一時ファイルへ書き写す（None なら書き写さない）
    pub copy_at: Option<u64>,
    /// この PC の UTC からのずれ（秒）。zip の DOS の日時に使う
    pub utc_offset: i64,
    /// 解いた tar を書く一時ファイルのパスを1つ作る
    pub temp_file: &'a mut dyn FnMut() -> Result<PathBuf>,
}

/// 書き写すときの目安：これ以上の unitypackage は解いた tar を一時ファイルへ書く
pub const COPY_AT: u64 = 256 * 1024 * 1024;

impl Session {
    /// `path` を開く（zip か unitypackage かは中身で決める）。
    /// zip の中の unitypackage が1つだけなら、それも開く。2つ目は、それを開けなかった理由
    /// （zip は開けたので、失敗にはしない）
    pub fn open(
        path: &Path,
        options: &mut OpenOptions,
        cancel: &AtomicBool,
        on_progress: &mut dyn FnMut(u64, u64),
    ) -> Result<(Session, Option<Error>)> {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if archive::is_zip(path)? {
            let entries = archive::list(path, options.utc_offset)?;
            let tree = tree::build_zip(&name, &entries);
            let mut session = Session {
                tree,
                zip: Some(Arc::new(Zip {
                    path: path.to_path_buf(),
                    entries,
                })),
                packages: Vec::new(),
            };
            let packages = session.package_nodes();
            let mut failed = None;
            if let [only] = packages[..] {
                match session.load(only, options, cancel, on_progress) {
                    Ok((next, _, _)) => session = next,
                    Err(Error::Cancelled) => return Err(Error::Cancelled),
                    Err(e) => failed = Some(e),
                }
            }
            return Ok((session, failed));
        }
        let size = fs::metadata(path)?.len();
        let copy_to = match options.copy_at {
            Some(at) if size >= at => Some((options.temp_file)()?),
            _ => None,
        };
        let (assets, copied) = reader::scan_copy(path, copy_to.as_deref(), cancel, on_progress)?;
        let tree = tree::build(&name, &assets);
        let loaded = match copy_to {
            Some(file) if copied => Loaded {
                file,
                raw: true,
                assets,
                node: tree::ROOT,
                temp: true,
            },
            _ => Loaded {
                file: path.to_path_buf(),
                raw: false,
                assets,
                node: tree::ROOT,
                temp: false,
            },
        };
        Ok((
            Session {
                tree,
                zip: None,
                packages: vec![Arc::new(loaded)],
            },
            None,
        ))
    }

    /// zip の中の unitypackage のノード（ツリーの番号の順）
    pub fn package_nodes(&self) -> Vec<usize> {
        (0..self.tree.nodes.len())
            .filter(|&i| self.tree.nodes[i].kind == Kind::Package)
            .collect()
    }

    /// Package のノードが開いてあれば、そのパッケージの番号
    pub fn package_of(&self, node: usize) -> Option<usize> {
        self.packages.iter().position(|p| p.node == node)
    }

    /// zip の中の unitypackage（ノード `node`）を開き、つないだ新しい Session を返す。
    /// 2つ目は、足したノードの始まりの番号と、入れられなかったものの数
    pub fn load(
        &self,
        node: usize,
        options: &mut OpenOptions,
        cancel: &AtomicBool,
        on_progress: &mut dyn FnMut(u64, u64),
    ) -> Result<(Session, usize, Issues)> {
        let n = self.tree.nodes.get(node).ok_or(Error::NotPackage)?;
        let (Kind::Package, Origin::Entry(index), Some(zip)) = (n.kind, n.origin, &self.zip) else {
            return Err(Error::NotPackage);
        };
        if self.package_of(node).is_some() {
            return Ok((self.clone(), self.tree.nodes.len(), Issues::default()));
        }
        let file = (options.temp_file)()?;
        let assets = match archive::open_package(&zip.path, index, &file, cancel, on_progress) {
            Ok(a) => a,
            Err(e) => {
                let _ = fs::remove_file(&file);
                return Err(e);
            }
        };
        let loaded = Arc::new(Loaded {
            file,
            raw: true,
            assets,
            node,
            temp: true,
        });
        let mut next = self.clone();
        let start = next.tree.nodes.len();
        let pkg = next.packages.len();
        let issues = next.tree.graft(node, pkg, &loaded.assets);
        next.packages.push(loaded);
        Ok((next, start, issues))
    }

    /// アセットのノードの、パッケージとアセット
    pub fn asset(&self, node: usize) -> Option<(&Loaded, &Asset)> {
        let (pkg, index) = self.tree.nodes.get(node)?.asset()?;
        let p = self.packages.get(pkg)?;
        Some((p, p.assets.get(index)?))
    }

    /// zip の項目のノードの、zip と項目の番号
    pub fn entry(&self, node: usize) -> Option<(&Zip, usize)> {
        match self.tree.nodes.get(node)?.origin {
            Origin::Entry(i) => Some((self.zip.as_deref()?, i)),
            _ => None,
        }
    }
}
