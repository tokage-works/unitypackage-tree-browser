//! zip（BOOTH などの配布形式）と、解いた tar の書き写しを通して確かめる。
//! zip はテストの中で手で組む（Shift_JIS の名前やパスワード付きの印を、そのまま入れるため）。

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use flate2::Compression;
use flate2::write::{DeflateEncoder, GzEncoder};
use uptb_core::Error;
use uptb_core::extract::{self, Options};
use uptb_core::preview::{self, Content};
use uptb_core::session::{OpenOptions, Session};
use uptb_core::tree::{Kind, ROOT, Tree};
use uptb_core::{archive, reader};

/// zip に入れる1つの項目
struct Item<'a> {
    name: Vec<u8>,
    data: &'a [u8],
    deflate: bool,
    encrypted: bool,
}

fn item<'a>(name: &str, data: &'a [u8]) -> Item<'a> {
    Item {
        name: name.as_bytes().to_vec(),
        data,
        deflate: false,
        encrypted: false,
    }
}

/// 最小の zip を組む（DOS の日時は 2024-02-29 12:34:56）
fn zip_bytes(items: &[Item]) -> Vec<u8> {
    let (time, date) = (
        (12 << 11) | (34 << 5) | (56 / 2),
        ((2024 - 1980) << 9) | (2 << 5) | 29,
    );
    let mut out = Vec::new();
    let mut central = Vec::new();
    for it in items {
        let mut crc = flate2::Crc::new();
        crc.update(it.data);
        let body = if it.deflate {
            let mut e = DeflateEncoder::new(Vec::new(), Compression::fast());
            e.write_all(it.data).unwrap();
            e.finish().unwrap()
        } else {
            it.data.to_vec()
        };
        let method: u16 = if it.deflate { 8 } else { 0 };
        let flags: u16 = if it.encrypted { 1 } else { 0 };
        let offset = out.len() as u32;
        let head = |sig: u32, central: bool| {
            let mut h = Vec::new();
            h.extend_from_slice(&sig.to_le_bytes());
            if central {
                h.extend_from_slice(&20u16.to_le_bytes()); // made by
            }
            h.extend_from_slice(&20u16.to_le_bytes()); // needed
            h.extend_from_slice(&flags.to_le_bytes());
            h.extend_from_slice(&method.to_le_bytes());
            h.extend_from_slice(&(time as u16).to_le_bytes());
            h.extend_from_slice(&(date as u16).to_le_bytes());
            h.extend_from_slice(&crc.sum().to_le_bytes());
            h.extend_from_slice(&(body.len() as u32).to_le_bytes());
            h.extend_from_slice(&(it.data.len() as u32).to_le_bytes());
            h.extend_from_slice(&(it.name.len() as u16).to_le_bytes());
            h.extend_from_slice(&0u16.to_le_bytes()); // extra
            if central {
                h.extend_from_slice(&0u16.to_le_bytes()); // comment
                h.extend_from_slice(&0u16.to_le_bytes()); // disk
                h.extend_from_slice(&0u16.to_le_bytes()); // internal attr
                let attr: u32 = if it.name.ends_with(b"/") { 0x10 } else { 0 };
                h.extend_from_slice(&attr.to_le_bytes());
                h.extend_from_slice(&offset.to_le_bytes());
            }
            h.extend_from_slice(&it.name);
            h
        };
        out.extend(head(0x0403_4b50, false));
        out.extend_from_slice(&body);
        central.extend(head(0x0201_4b50, true));
    }
    let cd_offset = out.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&[0, 0, 0, 0]);
    out.extend_from_slice(&(items.len() as u16).to_le_bytes());
    out.extend_from_slice(&(items.len() as u16).to_le_bytes());
    out.extend_from_slice(&(central.len() as u32).to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

/// 小さな unitypackage（gzip）。`(guid, pathname, 中身)`。中身が None ならフォルダ
fn package(specs: &[(&str, &str, Option<&[u8]>)]) -> Vec<u8> {
    let mut b = tar::Builder::new(Vec::new());
    let mut add = |name: String, data: &[u8]| {
        let mut h = tar::Header::new_gnu();
        h.set_size(data.len() as u64);
        h.set_mode(0o644);
        h.set_mtime(1_700_000_000);
        h.set_cksum();
        b.append_data(&mut h, name, data).unwrap();
    };
    for (guid, path, body) in specs {
        if let Some(body) = body {
            add(format!("{guid}/asset"), body);
        }
        add(
            format!("{guid}/asset.meta"),
            format!("guid: {guid}\n").as_bytes(),
        );
        add(format!("{guid}/pathname"), path.as_bytes());
    }
    let mut gz = GzEncoder::new(Vec::new(), Compression::fast());
    gz.write_all(&b.into_inner().unwrap()).unwrap();
    gz.finish().unwrap()
}

struct Work {
    dir: PathBuf,
    n: usize,
}

impl Work {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("uptb-zip-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("tmp")).unwrap();
        Self { dir, n: 0 }
    }

    fn write(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let p = self.dir.join(name);
        fs::write(&p, bytes).unwrap();
        p
    }

    fn temps(&self) -> usize {
        fs::read_dir(self.dir.join("tmp")).unwrap().count()
    }

    /// 開く。`copy_at` 以上の unitypackage は書き写す
    fn open(&mut self, path: &Path, copy_at: Option<u64>) -> (Session, Option<Error>) {
        let tmp = self.dir.join("tmp");
        let n = &mut self.n;
        Session::open(
            path,
            &mut OpenOptions {
                copy_at,
                utc_offset: 9 * 3600,
                temp_file: &mut || {
                    *n += 1;
                    Ok(tmp.join(format!("{n}.tar")))
                },
            },
            &AtomicBool::new(false),
            &mut |_, _| {},
        )
        .unwrap()
    }

    fn load(&mut self, s: &Session, node: usize) -> Result<Session, Error> {
        let tmp = self.dir.join("tmp");
        let n = &mut self.n;
        s.load(
            node,
            &mut OpenOptions {
                copy_at: None,
                utc_offset: 0,
                temp_file: &mut || {
                    *n += 1;
                    Ok(tmp.join(format!("{n}.tar")))
                },
            },
            &AtomicBool::new(false),
            &mut |_, _| {},
        )
        .map(|(s, _, _)| s)
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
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

fn names(t: &Tree, id: usize) -> Vec<&str> {
    t.nodes[id]
        .children
        .iter()
        .map(|&c| t.nodes[c].name.as_str())
        .collect()
}

const AVATAR: &[(&str, &str, Option<&[u8]>)] = &[
    ("a001", "Assets/Avatar", None),
    ("a002", "Assets/Avatar/body.png", Some(b"PNG-body")),
    ("a003", "Assets/Avatar/readme.txt", Some(b"avatar")),
];
const QUEST: &[(&str, &str, Option<&[u8]>)] = &[("b001", "Assets/Quest/q.txt", Some(b"quest"))];

/// BOOTH の配布物のような zip
fn booth_zip(w: &Work, avatar: &[u8], quest: &[u8]) -> PathBuf {
    let sjis_readme = encoding_rs::SHIFT_JIS
        .encode("Item/説明書.txt")
        .0
        .into_owned();
    let sjis_body = encoding_rs::SHIFT_JIS
        .encode("ご購入ありがとうございます")
        .0
        .into_owned();
    w.write(
        "BoothItem.zip",
        &zip_bytes(&[
            item("Item/", b""),
            Item {
                name: sjis_readme,
                data: &sjis_body,
                deflate: true,
                encrypted: false,
            },
            Item {
                deflate: true,
                ..item("Item/Avatar.unitypackage", avatar)
            },
            item("Item/Quest.unitypackage", quest),
            item("../evil.txt", b"bad"),
        ]),
    )
}

#[test]
fn zip_を開いてツリーにする() {
    let mut w = Work::new("open");
    let (avatar, quest) = (package(AVATAR), package(QUEST));
    let path = booth_zip(&w, &avatar, &quest);
    assert!(archive::is_zip(&path).unwrap());
    let (s, failed) = w.open(&path, None);
    assert!(failed.is_none());
    let t = &s.tree;
    assert_eq!(t.nodes[ROOT].name, "BoothItem.zip");
    assert_eq!(
        names(t, find(t, &["Item"])),
        ["Avatar.unitypackage", "Quest.unitypackage", "説明書.txt"]
    );
    assert_eq!(t.issues.unsafe_paths, 1);
    // unitypackage が2つなので、まだ開かない
    assert!(s.packages.is_empty());
    assert_eq!(s.package_nodes().len(), 2);
    let entries = &s.zip.as_ref().unwrap().entries;
    // 2024-02-29 12:34:56 JST（DOS の日時は2秒きざみ）
    assert_eq!(entries[1].mtime, Some(1_709_177_696));

    // README は zip から読んでプレビューする（Shift_JIS の本文）
    let readme = find(t, &["Item", "説明書.txt"]);
    let (zip, index) = s.entry(readme).unwrap();
    let no = AtomicBool::new(false);
    let content = preview::load_plain(
        &mut |limit| archive::read(&zip.path, index, limit, &no).map(Some),
        "説明書.txt",
        t.nodes[readme].size,
    )
    .unwrap();
    assert_eq!(
        content,
        Content::Text {
            text: "ご購入ありがとうございます".into(),
            truncated: false
        }
    );
    // zip の中の Prefab・fbx は読み解かない
    assert_eq!(
        preview::load_plain(&mut |_| Ok(Some((b"x".to_vec(), false))), "a.fbx", 1).unwrap(),
        Content::Unsupported
    );
}

#[test]
fn 中の_unitypackage_を開いてつなぐ() {
    let mut w = Work::new("load");
    let (avatar, quest) = (package(AVATAR), package(QUEST));
    let path = booth_zip(&w, &avatar, &quest);
    let (s, _) = w.open(&path, None);
    let node = find(&s.tree, &["Item", "Avatar.unitypackage"]);
    let s2 = w.load(&s, node).unwrap();
    assert_eq!(s2.packages.len(), 1);
    assert_eq!(s2.package_of(node), Some(0));
    assert!(s2.packages[0].raw);
    assert_eq!(w.temps(), 1);
    let t = &s2.tree;
    let body = find(
        t,
        &[
            "Item",
            "Avatar.unitypackage",
            "Assets",
            "Avatar",
            "body.png",
        ],
    );
    assert_eq!(t.package_root(body), node);
    // 解いた tar の位置から読む
    let (p, asset) = s2.asset(body).unwrap();
    let no = AtomicBool::new(false);
    assert_eq!(
        preview::read_asset(p.source(), &asset.guid, 100, &no).unwrap(),
        Some((b"PNG-body".to_vec(), false))
    );
    assert_eq!(
        preview::read_asset(p.source(), &asset.guid, 3, &no).unwrap(),
        Some((b"PNG".to_vec(), true))
    );
    // 前の Session は変わらない。両方が無くなったら一時ファイルを消す
    assert!(s.packages.is_empty());
    drop(s2);
    assert_eq!(w.temps(), 0);
}

#[test]
fn zip_とパッケージを混ぜて展開する() {
    let mut w = Work::new("extract");
    let (avatar, quest) = (package(AVATAR), package(QUEST));
    let path = booth_zip(&w, &avatar, &quest);
    let (s, _) = w.open(&path, None);
    let node = find(&s.tree, &["Item", "Avatar.unitypackage"]);
    let s = w.load(&s, node).unwrap();
    let t = &s.tree;
    let options = Options {
        include_meta: true,
        overwrite: false,
    };
    let no = AtomicBool::new(false);

    // zip の階層で選ぶと、unitypackage はファイルのまま
    let item_dir = find(t, &["Item"]);
    let items = extract::plan(t, ROOT, &[item_dir]);
    assert!(items.iter().all(|i| i.kind != Kind::Package));
    let out = w.dir.join("out1");
    let sum = extract::extract(&s, &items, &out, options, &no, &mut |_| {}).unwrap();
    assert_eq!(sum.written, 3);
    assert_eq!(
        fs::read(out.join("Item/Avatar.unitypackage")).unwrap(),
        avatar
    );
    assert_eq!(
        fs::read(out.join("Item/Quest.unitypackage")).unwrap(),
        quest
    );
    assert_eq!(
        fs::read(out.join("Item/説明書.txt")).unwrap(),
        encoding_rs::SHIFT_JIS
            .encode("ご購入ありがとうございます")
            .0
            .as_ref()
    );
    assert!(!out.join("Item/Avatar.unitypackage.meta").exists());
    assert!(!w.dir.join("evil.txt").exists());

    // unitypackage の中では、中身を書き出す（.meta も）
    let items = extract::plan(t, node, &t.nodes[node].children);
    let out = w.dir.join("out2");
    let sum = extract::extract(&s, &items, &out, options, &no, &mut |_| {}).unwrap();
    assert_eq!((sum.written, sum.missing), (5, 0));
    assert_eq!(
        fs::read(out.join("Assets/Avatar/body.png")).unwrap(),
        b"PNG-body"
    );
    assert_eq!(
        fs::read_to_string(out.join("Assets/Avatar/readme.txt.meta")).unwrap(),
        "guid: a003\n"
    );
    assert!(out.join("Assets/Avatar.meta").exists());
    let modified = fs::metadata(out.join("Assets/Avatar/readme.txt"))
        .unwrap()
        .modified()
        .unwrap();
    assert_eq!(
        modified
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs(),
        1_700_000_000
    );

    // 混ぜる：zip の README と、中のアセット
    let readme = find(t, &["Item", "説明書.txt"]);
    let png = find(
        t,
        &[
            "Item",
            "Avatar.unitypackage",
            "Assets",
            "Avatar",
            "body.png",
        ],
    );
    let items = extract::plan(t, ROOT, &[readme, png]);
    let out = w.dir.join("out3");
    let sum = extract::extract(&s, &items, &out, options, &no, &mut |_| {}).unwrap();
    assert_eq!(sum.written, 3);
    assert!(out.join("Item/説明書.txt").exists());
    assert_eq!(
        fs::read(out.join("Item/Avatar.unitypackage/Assets/Avatar/body.png")).unwrap(),
        b"PNG-body"
    );
    assert_eq!(extract::conflicts(&items, &s, &out, true).len(), 3);
}

#[test]
fn unitypackage_が1つだけなら開いた時点で中を出す() {
    let mut w = Work::new("single");
    let avatar = package(AVATAR);
    let path = w.write(
        "one.zip",
        &zip_bytes(&[
            item("Avatar.unitypackage", &avatar),
            item("readme.txt", b"hi"),
        ]),
    );
    let (s, failed) = w.open(&path, None);
    assert!(failed.is_none());
    assert_eq!(s.packages.len(), 1);
    let node = find(&s.tree, &["Avatar.unitypackage"]);
    assert_eq!(s.packages[0].node, node);
    assert_eq!(names(&s.tree, node), ["Assets"]);
}

#[test]
fn パスワード付きは読まない() {
    let mut w = Work::new("encrypted");
    let avatar = package(AVATAR);
    let path = w.write(
        "locked.zip",
        &zip_bytes(&[
            Item {
                encrypted: true,
                ..item("Avatar.unitypackage", &avatar)
            },
            Item {
                encrypted: true,
                ..item("readme.txt", b"secret")
            },
        ]),
    );
    // zip は開けるが、中の unitypackage は開けない
    let (s, failed) = w.open(&path, None);
    assert!(matches!(failed, Some(Error::Encrypted)), "{failed:?}");
    assert!(s.packages.is_empty());
    assert_eq!(w.temps(), 0);
    assert!(s.zip.as_ref().unwrap().entries[1].encrypted);
    let no = AtomicBool::new(false);
    assert!(matches!(
        archive::read(&path, 1, 100, &no),
        Err(Error::Encrypted)
    ));
    let items = extract::plan(&s.tree, ROOT, &[find(&s.tree, &["readme.txt"])]);
    let out = w.dir.join("out");
    let r = extract::extract(
        &s,
        &items,
        &out,
        Options {
            include_meta: false,
            overwrite: false,
        },
        &no,
        &mut |_| {},
    );
    assert!(matches!(r, Err(Error::Encrypted)), "{r:?}");
    assert!(!out.join("readme.txt").exists());
}

#[test]
fn 大きい_unitypackage_は解いた_tar_を書き写す() {
    let mut w = Work::new("copy");
    let path = w.write("big.unitypackage", &package(AVATAR));
    assert!(!archive::is_zip(&path).unwrap());
    // しきい値 0 なら書き写す
    let (s, _) = w.open(&path, Some(0));
    assert!(s.packages[0].raw);
    assert_eq!(w.temps(), 1);
    let t = &s.tree;
    let items = extract::plan(t, ROOT, &t.nodes[ROOT].children);
    let out = w.dir.join("out");
    let options = Options {
        include_meta: true,
        overwrite: false,
    };
    let no = AtomicBool::new(false);
    let sum = extract::extract(&s, &items, &out, options, &no, &mut |_| {}).unwrap();
    assert_eq!((sum.written, sum.missing), (5, 0));
    assert_eq!(
        fs::read(out.join("Assets/Avatar/body.png")).unwrap(),
        b"PNG-body"
    );
    drop(s);
    assert_eq!(w.temps(), 0);

    // しきい値より小さければ書き写さない
    let (s, _) = w.open(&path, Some(1 << 40));
    assert!(!s.packages[0].raw);
    assert_eq!(s.packages[0].file, path);
}

#[test]
fn 書き写せなければ元のファイルから読む() {
    let w = Work::new("copyfail");
    let path = w.write("big.unitypackage", &package(AVATAR));
    let missing = w.dir.join("no-such-dir").join("x.tar");
    let (s, failed) = Session::open(
        &path,
        &mut OpenOptions {
            copy_at: Some(0),
            utc_offset: 0,
            temp_file: &mut || Ok(missing.clone()),
        },
        &AtomicBool::new(false),
        &mut |_, _| {},
    )
    .unwrap();
    assert!(failed.is_none());
    assert!(!s.packages[0].raw);
    assert_eq!(s.packages[0].file, path);

    // 解いた tar と元のファイルで、索引が同じになる
    let copied = w.dir.join("tmp").join("c.tar");
    let (a, done) = reader::scan_copy(
        &path,
        Some(&copied),
        &AtomicBool::new(false),
        &mut |_, _| {},
    )
    .unwrap();
    assert!(done);
    let (b, _) = reader::scan_copy(&copied, None, &AtomicBool::new(false), &mut |_, _| {}).unwrap();
    assert_eq!(a, b);
}

#[test]
fn read_many_は複数の項目を1回で読む() {
    let w = Work::new("read-many");
    let big = vec![b'x'; 50];
    let path = w.write(
        "many.zip",
        &zip_bytes(&[
            item("a.cs", b"File.Delete(a);"),
            Item {
                deflate: true,
                ..item("dir/b.cs", b"Process.Start(b);")
            },
            item("big.cs", &big),
            Item {
                encrypted: true,
                ..item("locked.cs", b"secret")
            },
        ]),
    );
    let no = AtomicBool::new(false);
    // 大きすぎるもの・パスワード付きは結果に入れない。並びは渡した順
    let got = archive::read_many(&path, &[1, 0, 2, 3], 20, &no).unwrap();
    assert_eq!(
        got,
        vec![
            (1, b"Process.Start(b);".to_vec()),
            (0, b"File.Delete(a);".to_vec())
        ]
    );
    assert!(archive::read_many(&path, &[], 20, &no).unwrap().is_empty());
    let cancelled = AtomicBool::new(true);
    assert!(matches!(
        archive::read_many(&path, &[0], 20, &cancelled),
        Err(Error::Cancelled)
    ));
}
