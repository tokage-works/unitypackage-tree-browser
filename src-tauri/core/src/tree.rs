//! アセットの `pathname`（または zip の項目の名前）から、フォルダのツリーを組み立てる。
//!
//! zip を開いたときは、zip の中のフォルダとファイルをツリーにし、`.unitypackage` は
//! [`Kind::Package`] のノードにする。中を開いたら、その下にアセットのツリーをつなぐ（[`Tree::graft`]）。

use std::collections::HashMap;

use crate::archive::Entry;
use crate::reader::Asset;
use crate::sanitize;

/// ツリーの根（開いたファイルそのもの）の番号
pub const ROOT: usize = 0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Dir,
    File,
    /// zip の中の unitypackage。展開・ドラッグでは1つのファイル、ツリーではフォルダのように中へ入れる
    Package,
}

/// ノードの出どころ
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// 項目の無い途中のフォルダ（と根）
    None,
    /// unitypackage のアセット。`pkg` は開いたパッケージの番号、`index` はその中のアセットの番号
    Asset { pkg: usize, index: usize },
    /// zip の項目の番号
    Entry(usize),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub name: String,
    pub parent: Option<usize>,
    pub kind: Kind,
    /// 子の番号。フォルダが先、名前の順（大文字小文字を区別しない）
    pub children: Vec<usize>,
    pub origin: Origin,
    /// ファイル（と Package）なら大きさ、フォルダなら中のファイルの合計
    pub size: u64,
    /// フォルダなら中のファイルの数（下の階層も含む）。Package は 1
    pub files: u64,
}

impl Node {
    /// unitypackage のアセットなら、パッケージの番号とアセットの番号
    pub fn asset(&self) -> Option<(usize, usize)> {
        match self.origin {
            Origin::Asset { pkg, index } => Some((pkg, index)),
            _ => None,
        }
    }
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

impl Issues {
    pub fn add(&mut self, other: &Issues) {
        self.unsafe_paths += other.unsafe_paths;
        self.duplicates += other.duplicates;
        self.no_pathname += other.no_pathname;
    }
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

    /// `id` を含む、いちばん近いパッケージの根（Package のノード。無ければ根）
    pub fn package_root(&self, id: usize) -> usize {
        let mut cur = Some(id);
        while let Some(i) = cur {
            if self.nodes.get(i).is_some_and(|n| n.kind == Kind::Package) {
                return i;
            }
            cur = self.nodes.get(i).and_then(|n| n.parent);
        }
        ROOT
    }

    /// Package のノード `at` の下に、パッケージ `pkg` のアセットのツリーをつなぐ。
    /// 足したノードは今の最後の番号の続きになる。入れられなかったものの数を返す
    pub fn graft(&mut self, at: usize, pkg: usize, assets: &[Asset]) -> Issues {
        let start = self.nodes.len();
        let mut b = Builder {
            nodes: &mut self.nodes,
            lookup: HashMap::new(),
            issues: Issues::default(),
        };
        b.add_assets(at, pkg, assets);
        let issues = b.issues;
        // 中の合計は Package のノードの中だけで足す（Package 自身は1つのファイルとして数える）
        sum_and_sort(&mut self.nodes, start, Some(at));
        self.issues.add(&issues);
        issues
    }
}

fn key(name: &str) -> String {
    name.to_lowercase()
}

struct Builder<'a> {
    nodes: &'a mut Vec<Node>,
    /// （親の番号, 小文字にした名前）→ ノードの番号
    lookup: HashMap<(usize, String), usize>,
    issues: Issues,
}

impl Builder<'_> {
    fn add(&mut self, parent: usize, name: &str, kind: Kind) -> usize {
        let id = self.nodes.len();
        self.nodes.push(Node {
            name: name.to_string(),
            parent: Some(parent),
            kind,
            children: Vec::new(),
            origin: Origin::None,
            size: 0,
            files: 0,
        });
        self.nodes[parent].children.push(id);
        self.lookup.insert((parent, key(name)), id);
        id
    }

    /// `base` の下の `parts` に、`kind` の項目を置く
    fn insert(&mut self, base: usize, parts: &[String], kind: Kind, origin: Origin, size: u64) {
        let (last, dirs) = parts.split_last().expect("components は空を返さない");
        let mut parent = base;
        for name in dirs {
            parent = match self.lookup.get(&(parent, key(name))) {
                Some(&id) if self.nodes[id].kind == Kind::Dir => id,
                // 同じ名前のファイルがあって、フォルダとして使えない
                Some(_) => {
                    self.issues.duplicates += 1;
                    return;
                }
                None => self.add(parent, name, Kind::Dir),
            };
        }
        match self.lookup.get(&(parent, key(last))) {
            // 先に中身のファイルが出てきて作った途中のフォルダに、フォルダの項目を結びつける
            Some(&id)
                if kind == Kind::Dir
                    && self.nodes[id].kind == Kind::Dir
                    && self.nodes[id].origin == Origin::None =>
            {
                self.nodes[id].origin = origin;
            }
            Some(_) => self.issues.duplicates += 1,
            None => {
                let id = self.add(parent, last, kind);
                self.nodes[id].origin = origin;
                if kind != Kind::Dir {
                    self.nodes[id].size = size;
                    self.nodes[id].files = 1;
                }
            }
        }
    }

    fn add_assets(&mut self, base: usize, pkg: usize, assets: &[Asset]) {
        for (index, asset) in assets.iter().enumerate() {
            let Some(pathname) = &asset.pathname else {
                self.issues.no_pathname += 1;
                continue;
            };
            let Some(parts) = sanitize::components(pathname) else {
                self.issues.unsafe_paths += 1;
                continue;
            };
            let kind = if asset.is_dir() {
                Kind::Dir
            } else {
                Kind::File
            };
            self.insert(
                base,
                &parts,
                kind,
                Origin::Asset { pkg, index },
                asset.size.unwrap_or(0),
            );
        }
    }
}

fn root(name: &str) -> Vec<Node> {
    vec![Node {
        name: name.to_string(),
        parent: None,
        kind: Kind::Dir,
        children: Vec::new(),
        origin: Origin::None,
        size: 0,
        files: 0,
    }]
}

/// `start` 以降のノードの大きさと数を親へ足し（`stop` には足さない）、子を並べる
fn sum_and_sort(nodes: &mut [Node], start: usize, stop: Option<usize>) {
    // 子は親より後に作るので、後ろから足していけば合計になる
    for id in (start.max(1)..nodes.len()).rev() {
        let (size, files) = (nodes[id].size, nodes[id].files);
        if let Some(p) = nodes[id].parent
            && Some(p) != stop
            && nodes[p].kind == Kind::Dir
        {
            nodes[p].size += size;
            nodes[p].files += files;
        }
    }
    let mut touched: Vec<usize> = (start..nodes.len()).collect();
    if let Some(s) = stop {
        touched.push(s);
    }
    if start == 0 {
        touched.push(ROOT);
    }
    for id in touched {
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
}

/// アセットの一覧からツリーを作る（パッケージの番号は 0）。根の名前は `root_name`（ふつうはパッケージのファイル名）
pub fn build(root_name: &str, assets: &[Asset]) -> Tree {
    let mut nodes = root(root_name);
    let mut b = Builder {
        nodes: &mut nodes,
        lookup: HashMap::new(),
        issues: Issues::default(),
    };
    b.add_assets(ROOT, 0, assets);
    let issues = b.issues;
    sum_and_sort(&mut nodes, 0, None);
    Tree { nodes, issues }
}

/// zip の項目の一覧からツリーを作る。`.unitypackage` は [`Kind::Package`] にする（中はまだ空）
pub fn build_zip(root_name: &str, entries: &[Entry]) -> Tree {
    let mut nodes = root(root_name);
    let mut b = Builder {
        nodes: &mut nodes,
        lookup: HashMap::new(),
        issues: Issues::default(),
    };
    for (i, e) in entries.iter().enumerate() {
        let Some(parts) = sanitize::components(&e.name) else {
            b.issues.unsafe_paths += 1;
            continue;
        };
        let kind = if e.dir {
            Kind::Dir
        } else if e.is_package() {
            Kind::Package
        } else {
            Kind::File
        };
        b.insert(ROOT, &parts, kind, Origin::Entry(i), e.size);
    }
    let issues = b.issues;
    sum_and_sort(&mut nodes, 0, None);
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

    fn entry(name: &str, size: u64) -> Entry {
        Entry {
            name: name.into(),
            dir: name.ends_with('/'),
            size,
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
        assert_eq!(t.nodes[find(&t, &["Assets", "A"])].asset(), Some((0, 1)));
        assert_eq!(
            t.nodes[find(&t, &["Assets", "A", "C"])].origin,
            Origin::None
        );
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
        assert_eq!(t.package_root(c), ROOT);
    }

    #[test]
    fn zip_の中をツリーにして_unitypackage_をつなぐ() {
        let entries = vec![
            entry("Item/", 0),
            entry("Item/README.txt", 3),
            entry("Item/Avatar.unitypackage", 100),
            entry("Item\\sub\\x.png", 4),
            entry("../evil.txt", 1),
            entry("/abs.txt", 1),
            entry("item/readme.TXT", 1),
        ];
        let mut t = build_zip("BoothItem.zip", &entries);
        assert_eq!(names(&t, ROOT), ["Item"]);
        // Package はフォルダの側に並ぶ
        assert_eq!(
            names(&t, find(&t, &["Item"])),
            ["Avatar.unitypackage", "sub", "README.txt"]
        );
        let pkg = find(&t, &["Item", "Avatar.unitypackage"]);
        assert_eq!(t.nodes[pkg].kind, Kind::Package);
        assert_eq!(t.nodes[pkg].origin, Origin::Entry(2));
        assert_eq!(t.nodes[find(&t, &["Item"])].origin, Origin::Entry(0));
        assert_eq!(t.nodes[ROOT].size, 107);
        assert_eq!(t.nodes[ROOT].files, 3);
        assert_eq!(t.issues.unsafe_paths, 2);
        assert_eq!(t.issues.duplicates, 1);

        let before = t.nodes.len();
        let issues = t.graft(
            pkg,
            1,
            &[
                file("a", "Assets/A/b.png", 10),
                file("b", "Assets/c.txt", 5),
                file("c", "../bad", 1),
            ],
        );
        assert_eq!(issues.unsafe_paths, 1);
        assert_eq!(t.issues.unsafe_paths, 3);
        assert!(t.nodes.len() > before);
        assert_eq!(names(&t, pkg), ["Assets"]);
        let png = find(&t, &["Item", "Avatar.unitypackage", "Assets", "A", "b.png"]);
        assert_eq!(t.nodes[png].asset(), Some((1, 0)));
        assert_eq!(t.package_root(png), pkg);
        assert_eq!(t.relative(png, pkg), ["Assets", "A", "b.png"]);
        // 中の合計は中だけ。Package と zip の側の合計は変えない
        assert_eq!(
            t.nodes[find(&t, &["Item", "Avatar.unitypackage", "Assets"])].size,
            15
        );
        assert_eq!(t.nodes[pkg].size, 100);
        assert_eq!(t.nodes[pkg].files, 1);
        assert_eq!(t.nodes[ROOT].size, 107);
    }
}
