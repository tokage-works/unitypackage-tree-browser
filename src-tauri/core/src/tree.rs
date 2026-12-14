//! アセットの `pathname` から、フォルダのツリーを組み立てる。

use std::collections::HashMap;

use crate::reader::Asset;
use crate::sanitize;

/// ツリーの根（パッケージそのもの）の番号
pub const ROOT: usize = 0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Dir,
    File,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub name: String,
    pub parent: Option<usize>,
    pub kind: Kind,
    /// 子の番号。フォルダが先、名前の順（大文字小文字を区別しない）
    pub children: Vec<usize>,
    /// 元のアセットの番号。パッケージに項目の無い途中のフォルダは None
    pub asset: Option<usize>,
    /// ファイルなら大きさ、フォルダなら中のファイルの合計
    pub size: u64,
    /// フォルダなら中のファイルの数（下の階層も含む）
    pub files: u64,
}

/// ツリーに入れられなかったものの数
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Issues {
    /// `..` などで展開先の外を指すため、入れなかった
    pub unsafe_paths: u64,
    /// 同じパス（大文字小文字の違いだけのものを含む）が既にあったため、入れなかった
    pub duplicates: u64,
    /// `pathname` が無かった
    pub no_pathname: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tree {
    pub nodes: Vec<Node>,
    pub issues: Issues,
}

impl Tree {
    /// `id` が `base` そのものか、その下にあるか
    pub fn is_within(&self, id: usize, base: usize) -> bool {
        let mut cur = Some(id);
        while let Some(i) = cur {
            if i == base {
                return true;
            }
            cur = self.nodes.get(i).and_then(|n| n.parent);
        }
        false
    }

    /// `base` から `id` までの名前（`base` 自身は含まない）
    pub fn relative(&self, id: usize, base: usize) -> Vec<String> {
        let mut names = Vec::new();
        let mut cur = id;
        while cur != base {
            let node = &self.nodes[cur];
            names.push(node.name.clone());
            match node.parent {
                Some(p) => cur = p,
                None => break,
            }
        }
        names.reverse();
        names
    }
}

fn key(name: &str) -> String {
    name.to_lowercase()
}

/// アセットの一覧からツリーを作る。根の名前は `root_name`（ふつうはパッケージのファイル名）
pub fn build(root_name: &str, assets: &[Asset]) -> Tree {
    let mut nodes = vec![Node {
        name: root_name.to_string(),
        parent: None,
        kind: Kind::Dir,
        children: Vec::new(),
        asset: None,
        size: 0,
        files: 0,
    }];
    let mut lookup: HashMap<(usize, String), usize> = HashMap::new();
    let mut issues = Issues::default();

    fn add(
        nodes: &mut Vec<Node>,
        lookup: &mut HashMap<(usize, String), usize>,
        parent: usize,
        name: &str,
        kind: Kind,
    ) -> usize {
        let id = nodes.len();
        nodes.push(Node {
            name: name.to_string(),
            parent: Some(parent),
            kind,
            children: Vec::new(),
            asset: None,
            size: 0,
            files: 0,
        });
        nodes[parent].children.push(id);
        lookup.insert((parent, key(name)), id);
        id
    }

    'assets: for (ai, asset) in assets.iter().enumerate() {
        let Some(pathname) = &asset.pathname else {
            issues.no_pathname += 1;
            continue;
        };
        let Some(parts) = sanitize::components(pathname) else {
            issues.unsafe_paths += 1;
            continue;
        };
        let (last, dirs) = parts.split_last().expect("components は空を返さない");
        let mut parent = ROOT;
        for name in dirs {
            parent = match lookup.get(&(parent, key(name))) {
                Some(&id) if nodes[id].kind == Kind::Dir => id,
                // 同じ名前のファイルがあって、フォルダとして使えない
                Some(_) => {
                    issues.duplicates += 1;
                    continue 'assets;
                }
                None => add(&mut nodes, &mut lookup, parent, name, Kind::Dir),
            };
        }
        let kind = if asset.is_dir() {
            Kind::Dir
        } else {
            Kind::File
        };
        match lookup.get(&(parent, key(last))) {
            // 先に中身のファイルが出てきて作った途中のフォルダに、フォルダの項目を結びつける
            Some(&id)
                if kind == Kind::Dir
                    && nodes[id].kind == Kind::Dir
                    && nodes[id].asset.is_none() =>
            {
                nodes[id].asset = Some(ai);
            }
            Some(_) => issues.duplicates += 1,
            None => {
                let id = add(&mut nodes, &mut lookup, parent, last, kind);
                nodes[id].asset = Some(ai);
                if kind == Kind::File {
                    nodes[id].size = asset.size.unwrap_or(0);
                    nodes[id].files = 1;
                }
            }
        }
    }

    // 子は親より後に作るので、後ろから足していけば合計になる
    for id in (1..nodes.len()).rev() {
        let (size, files) = (nodes[id].size, nodes[id].files);
        if let Some(p) = nodes[id].parent {
            nodes[p].size += size;
            nodes[p].files += files;
        }
    }
    for id in 0..nodes.len() {
        let mut children = std::mem::take(&mut nodes[id].children);
        children.sort_by(|&a, &b| {
            let (na, nb) = (&nodes[a], &nodes[b]);
            (na.kind == Kind::File)
                .cmp(&(nb.kind == Kind::File))
                .then_with(|| key(&na.name).cmp(&key(&nb.name)))
                .then_with(|| na.name.cmp(&nb.name))
        });
        nodes[id].children = children;
    }
    Tree { nodes, issues }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(guid: &str, path: &str, size: u64) -> Asset {
        Asset {
            guid: guid.into(),
            pathname: Some(path.into()),
            size: Some(size),
            ..Default::default()
        }
    }

    fn dir(guid: &str, path: &str) -> Asset {
        Asset {
            guid: guid.into(),
            pathname: Some(path.into()),
            ..Default::default()
        }
    }

    fn names(t: &Tree, id: usize) -> Vec<&str> {
        t.nodes[id]
            .children
            .iter()
            .map(|&c| t.nodes[c].name.as_str())
            .collect()
    }

    fn find(t: &Tree, path: &[&str]) -> usize {
        let mut cur = ROOT;
        for p in path {
            cur = *t.nodes[cur]
                .children
                .iter()
                .find(|&&c| t.nodes[c].name == *p)
                .unwrap_or_else(|| panic!("{p} が無い"));
        }
        cur
    }

    #[test]
    fn フォルダとファイルを組み立てる() {
        let assets = vec![
            file("1", "Assets/A/b.png", 10),
            dir("2", "Assets/A"),
            dir("3", "Assets"),
            file("4", "Assets/z.txt", 5),
            file("5", "Assets/A/C/d.mat", 7),
        ];
        let t = build("pkg", &assets);
        assert_eq!(names(&t, ROOT), ["Assets"]);
        assert_eq!(names(&t, find(&t, &["Assets"])), ["A", "z.txt"]);
        assert_eq!(names(&t, find(&t, &["Assets", "A"])), ["C", "b.png"]);
        // 後から来たフォルダの項目が、先に作った途中のフォルダに結びつく
        assert_eq!(t.nodes[find(&t, &["Assets", "A"])].asset, Some(1));
        assert_eq!(t.nodes[find(&t, &["Assets", "A", "C"])].asset, None);
        assert_eq!(t.nodes[ROOT].size, 22);
        assert_eq!(t.nodes[ROOT].files, 3);
        assert_eq!(t.nodes[find(&t, &["Assets", "A"])].size, 17);
        assert_eq!(t.issues, Issues::default());
    }

    #[test]
    fn 入れられないものを数える() {
        let assets = vec![
            file("1", "Assets/a.txt", 1),
            file("2", "Assets/A.TXT", 1),
            file("3", "../evil.txt", 1),
            Asset {
                guid: "4".into(),
                size: Some(1),
                ..Default::default()
            },
            file("5", "Assets/a.txt/x", 1),
        ];
        let t = build("pkg", &assets);
        assert_eq!(names(&t, find(&t, &["Assets"])), ["a.txt"]);
        assert_eq!(
            t.issues,
            Issues {
                unsafe_paths: 1,
                duplicates: 2,
                no_pathname: 1
            }
        );
    }

    #[test]
    fn 相対のパス() {
        let t = build("pkg", &[file("1", "Assets/A/B/c.txt", 1)]);
        let c = find(&t, &["Assets", "A", "B", "c.txt"]);
        let a = find(&t, &["Assets", "A"]);
        assert_eq!(t.relative(c, a), ["B", "c.txt"]);
        assert_eq!(t.relative(c, ROOT), ["Assets", "A", "B", "c.txt"]);
        assert!(t.is_within(c, a));
        assert!(!t.is_within(a, c));
    }
}
