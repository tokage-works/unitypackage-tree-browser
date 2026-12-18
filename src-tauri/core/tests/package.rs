//! テストの中で小さな unitypackage を作り、読み込みから展開までを通して確かめる。

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use flate2::Compression;
use flate2::write::GzEncoder;
use uptb_core::Error;
use uptb_core::extract::{self, Options};
use uptb_core::reader::{self, Asset, Source};
use uptb_core::session::{OpenOptions, Session};
use uptb_core::tree::{self, ROOT, Tree};

/// パッケージに入れる1つのアセット
struct Spec<'a> {
    guid: &'a str,
    pathname: &'a str,
    /// None ならフォルダ
    asset: Option<&'a [u8]>,
    meta: bool,
    preview: bool,
}

const fn f<'a>(guid: &'a str, pathname: &'a str, body: &'a [u8]) -> Spec<'a> {
    Spec {
        guid,
        pathname,
        asset: Some(body),
        meta: true,
        preview: false,
    }
}

const fn d<'a>(guid: &'a str, pathname: &'a str) -> Spec<'a> {
    Spec {
        guid,
        pathname,
        asset: None,
        meta: true,
        preview: false,
    }
}

fn tar_bytes(specs: &[Spec], dot_prefix: bool) -> Vec<u8> {
    let mut b = tar::Builder::new(Vec::new());
    let mut add = |name: String, data: &[u8]| {
        let mut h = tar::Header::new_gnu();
        h.set_size(data.len() as u64);
        h.set_mode(0o644);
        h.set_mtime(1_700_000_000);
        h.set_cksum();
        b.append_data(&mut h, name, data).unwrap();
    };
    let pre = if dot_prefix { "./" } else { "" };
    for s in specs {
        if let Some(body) = s.asset {
            add(format!("{pre}{}/asset", s.guid), body);
        }
        if s.meta {
            add(
                format!("{pre}{}/asset.meta", s.guid),
                format!("guid: {}\n", s.guid).as_bytes(),
            );
        }
        add(format!("{pre}{}/pathname", s.guid), s.pathname.as_bytes());
        if s.preview {
            add(format!("{pre}{}/preview.png", s.guid), b"\x89PNG fake");
        }
    }
    b.into_inner().unwrap()
}

struct Work {
    dir: PathBuf,
}

impl Work {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("uptb-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self { dir }
    }

    fn package(&self, specs: &[Spec]) -> PathBuf {
        let path = self.dir.join("test.unitypackage");
        let mut gz = GzEncoder::new(Vec::new(), Compression::fast());
        gz.write_all(&tar_bytes(specs, false)).unwrap();
        fs::write(&path, gz.finish().unwrap()).unwrap();
        path
    }

    fn out(&self) -> PathBuf {
        self.dir.join("out")
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn scan(path: &Path) -> Vec<Asset> {
    reader::scan(path, &AtomicBool::new(false), &mut |_, _| {}).unwrap()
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

/// 書き写さずに開く
fn plain(path: &Path) -> Session {
    let (s, failed) = Session::open(
        path,
        &mut OpenOptions {
            copy_at: None,
            utc_offset: 0,
            temp_file: &mut || unreachable!("書き写さない"),
        },
        &AtomicBool::new(false),
        &mut |_, _| {},
    )
    .unwrap();
    assert!(failed.is_none());
    s
}

fn src<'a>(pkg: &'a Path, assets: &'a [Asset]) -> Source<'a> {
    Source {
        file: pkg,
        raw: false,
        assets,
    }
}

fn run(
    session: &Session,
    items: &[extract::Item],
    dest: &Path,
    options: Options,
) -> extract::Summary {
    extract::extract(
        session,
        items,
        dest,
        options,
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .unwrap()
}

const NO_META: Options = Options {
    include_meta: false,
    overwrite: false,
};

fn sample() -> Vec<Spec<'static>> {
    vec![
        d("aaaa", "Assets"),
        d("bbbb", "Assets/Chara"),
        f("cccc", "Assets/Chara/body.fbx", b"FBX"),
        f("dddd", "Assets/Chara/Tex/face.png\n00", b"PNG-face"),
        f("eeee", "Assets/readme.txt", b"hello"),
        f("ffff", "../escape.txt", b"bad"),
        Spec {
            preview: true,
            ..f("gggg", "Assets/Chara/mat.mat", b"MAT")
        },
    ]
}

#[test]
fn 読み込んで索引を作る() {
    let w = Work::new("scan");
    let pkg = w.package(&sample());
    let assets = scan(&pkg);
    assert_eq!(assets.len(), 7);
    let face = assets.iter().find(|a| a.guid == "dddd").unwrap();
    assert_eq!(face.size, Some(8));
    assert_eq!(face.mtime, Some(1_700_000_000));
    assert!(face.has_meta);
    let chara = assets.iter().find(|a| a.guid == "bbbb").unwrap();
    assert!(chara.is_dir());
    let mat = assets.iter().find(|a| a.guid == "gggg").unwrap();
    assert!(mat.has_preview);
    assert_eq!(mat.preview.as_deref(), Some(&b"\x89PNG fake"[..]));

    let t = tree::build("test", &assets);
    assert_eq!(t.issues.unsafe_paths, 1);
    let chara = find(&t, &["Assets", "Chara"]);
    let names: Vec<_> = t.nodes[chara]
        .children
        .iter()
        .map(|&c| t.nodes[c].name.as_str())
        .collect();
    assert_eq!(names, ["Tex", "body.fbx", "mat.mat"]);
}

#[test]
fn すべてを展開する_meta_なし() {
    let w = Work::new("all");
    let pkg = w.package(&sample());
    let session = plain(&pkg);
    let t = &session.tree;
    let items = extract::plan(t, ROOT, &t.nodes[ROOT].children);
    let out = w.out();
    let s = run(&session, &items, &out, NO_META);
    assert_eq!(s.written, 4);
    assert_eq!(s.missing, 0);
    assert_eq!(
        fs::read(out.join("Assets/Chara/Tex/face.png")).unwrap(),
        b"PNG-face"
    );
    assert_eq!(fs::read(out.join("Assets/readme.txt")).unwrap(), b"hello");
    assert!(!out.join("Assets/readme.txt.meta").exists());
    assert!(!w.dir.join("escape.txt").exists());
    assert!(!out.join("escape.txt").exists());
    let modified = fs::metadata(out.join("Assets/readme.txt"))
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
}

#[test]
fn meta_も出す() {
    let w = Work::new("meta");
    let pkg = w.package(&sample());
    let session = plain(&pkg);
    let t = &session.tree;
    let items = extract::plan(t, ROOT, &[find(t, &["Assets"])]);
    let out = w.out();
    let options = Options {
        include_meta: true,
        overwrite: false,
    };
    run(&session, &items, &out, options);
    assert!(out.join("Assets.meta").exists());
    assert!(out.join("Assets/Chara.meta").exists());
    assert_eq!(
        fs::read_to_string(out.join("Assets/Chara/body.fbx.meta")).unwrap(),
        "guid: cccc\n"
    );
    // パッケージに項目の無い途中のフォルダ（Tex）には .meta を作らない
    assert!(!out.join("Assets/Chara/Tex.meta").exists());
}

#[test]
fn 選んだ所から下を相対で出す() {
    let w = Work::new("sub");
    let pkg = w.package(&sample());
    let session = plain(&pkg);
    let t = &session.tree;
    let base = find(t, &["Assets"]);
    let items = extract::plan(t, base, &[find(t, &["Assets", "Chara"])]);
    let out = w.out();
    let s = run(&session, &items, &out, NO_META);
    assert_eq!(s.written, 3);
    assert!(out.join("Chara/Tex/face.png").exists());
    assert!(out.join("Chara/body.fbx").exists());
    assert!(!out.join("readme.txt").exists());
    assert!(!out.join("Assets").exists());
}

#[test]
fn 下に無いものは選べない() {
    let w = Work::new("outside");
    let pkg = w.package(&sample());
    let t = tree::build("test", &scan(&pkg));
    let base = find(&t, &["Assets", "Chara"]);
    let items = extract::plan(&t, base, &[find(&t, &["Assets", "readme.txt"]), base]);
    assert!(items.is_empty());
}

#[test]
fn 既にあるものは確認して飛ばす() {
    let w = Work::new("conflict");
    let pkg = w.package(&sample());
    let session = plain(&pkg);
    let t = &session.tree;
    let base = find(t, &["Assets"]);
    let items = extract::plan(t, base, &[find(t, &["Assets", "readme.txt"])]);
    let out = w.out();
    fs::create_dir_all(&out).unwrap();
    fs::write(out.join("readme.txt"), "old").unwrap();
    assert_eq!(
        extract::conflicts(&items, &session, &out, false),
        [out.join("readme.txt")]
    );

    let s = run(&session, &items, &out, NO_META);
    assert_eq!((s.written, s.skipped), (0, 1));
    assert_eq!(fs::read_to_string(out.join("readme.txt")).unwrap(), "old");

    let overwrite = Options {
        include_meta: false,
        overwrite: true,
    };
    let s = run(&session, &items, &out, overwrite);
    assert_eq!((s.written, s.skipped), (1, 0));
    assert_eq!(fs::read_to_string(out.join("readme.txt")).unwrap(), "hello");
}

#[test]
fn 中止できる() {
    let w = Work::new("cancel");
    let pkg = w.package(&sample());
    let cancel = AtomicBool::new(true);
    assert!(matches!(
        reader::scan(&pkg, &cancel, &mut |_, _| {}),
        Err(Error::Cancelled)
    ));
}

#[test]
fn 素の_tar_と_dot_付きのパスも読める() {
    let w = Work::new("plain");
    let path = w.dir.join("plain.unitypackage");
    fs::write(&path, tar_bytes(&sample(), true)).unwrap();
    let assets = scan(&path);
    assert_eq!(assets.len(), 7);
}

#[test]
fn bzip2_で固めたものも読める() {
    let w = Work::new("bzip2");
    let path = w.dir.join("bz.unitypackage");
    let mut bz = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::fast());
    bz.write_all(&tar_bytes(&sample(), false)).unwrap();
    fs::write(&path, bz.finish().unwrap()).unwrap();
    let assets = scan(&path);
    assert_eq!(assets.len(), 7);
    let session = plain(&path);
    let t = &session.tree;
    let items = extract::plan(t, ROOT, &t.nodes[ROOT].children);
    let out = w.out();
    let s = run(&session, &items, &out, NO_META);
    assert_eq!(s.written, 4);
    assert_eq!(fs::read(out.join("Assets/readme.txt")).unwrap(), b"hello");
}

#[test]
fn パッケージでないものは断る() {
    let w = Work::new("notpkg");
    let path = w.dir.join("x.unitypackage");
    fs::write(
        &path,
        b"this is not a package at all, just some text bytes.....",
    )
    .unwrap();
    let r = reader::scan(&path, &AtomicBool::new(false), &mut |_, _| {});
    assert!(matches!(r, Err(Error::NotPackage)), "{r:?}");

    let mut gz = GzEncoder::new(Vec::new(), Compression::fast());
    gz.write_all(b"gzip but not tar").unwrap();
    fs::write(&path, gz.finish().unwrap()).unwrap();
    let r = reader::scan(&path, &AtomicBool::new(false), &mut |_, _| {});
    assert!(matches!(r, Err(Error::NotPackage)), "{r:?}");
}

#[test]
fn プレビューのために1つだけ読む() {
    use uptb_core::preview::{self, Content};
    let w = Work::new("preview");
    let pkg = w.package(&sample());
    let assets = scan(&pkg);
    let pkg = src(&pkg, &assets);
    let no = AtomicBool::new(false);
    assert_eq!(
        preview::load(pkg, "eeee", "readme.txt", 5, &no, &|_| None).unwrap(),
        Content::Text {
            text: "hello".into(),
            truncated: false
        }
    );
    // 画像はそのまま（幅と高さは、読めなければ None）
    assert_eq!(
        preview::load(pkg, "dddd", "face.png", 8, &no, &|_| None).unwrap(),
        Content::Image {
            mime: "image/png",
            bytes: b"PNG-face".to_vec(),
            size: None
        }
    );
    // 3D モデルは、ここでは読まない（画面が描くときに read_model で読む）
    assert_eq!(
        preview::load(pkg, "cccc", "body.fbx", 3, &no, &|_| None).unwrap(),
        Content::Model { format: "fbx" }
    );
    assert_eq!(
        preview::read_model(pkg, "cccc", &no).unwrap(),
        Some(b"FBX".to_vec())
    );
    assert_eq!(preview::read_model(pkg, "zzzz", &no).unwrap(), None);
    assert_eq!(
        preview::load(
            pkg,
            "cccc",
            "body.fbx",
            preview::MODEL_LIMIT + 1,
            &no,
            &|_| None
        )
        .unwrap(),
        Content::TooLarge {
            limit: preview::MODEL_LIMIT
        }
    );
    assert_eq!(
        preview::load(pkg, "zzzz", "none.txt", 1, &no, &|_| None).unwrap(),
        Content::Missing
    );
    assert!(matches!(
        preview::load(
            pkg,
            "eeee",
            "readme.txt",
            5,
            &AtomicBool::new(true),
            &|_| None
        ),
        Err(Error::Cancelled)
    ));

    // Prefab は構成とテキストを返す。スクリプトの名前は name_of で引く
    let prefab = "%YAML 1.1\n--- !u!1 &1\nGameObject:\n  m_Component:\n  - component: {fileID: 4}\n  - component: {fileID: 114}\n  m_Name: Chair\n  m_IsActive: 1\n--- !u!4 &4\nTransform:\n  m_GameObject: {fileID: 1}\n  m_Father: {fileID: 0}\n--- !u!114 &114\nMonoBehaviour:\n  m_GameObject: {fileID: 1}\n  m_Script: {fileID: 11500000, guid: 5555, type: 3}\n";
    let chair = w.package(&[f("pppp", "Assets/Chair.prefab", prefab.as_bytes())]);
    let chair_assets = scan(&chair);
    let pkg = src(&chair, &chair_assets);
    let name_of = |g: &str| (g == "5555").then(|| "Spin.cs".to_owned());
    let size = prefab.len() as u64;
    let Content::Outline {
        outline,
        text,
        truncated,
        shapes,
    } = preview::load(pkg, "pppp", "Chair.prefab", size, &no, &name_of).unwrap()
    else {
        panic!("構成になっていない");
    };
    assert_eq!(text, prefab);
    assert!(!truncated && !outline.truncated);
    assert_eq!(outline.rows.len(), 1);
    assert_eq!(outline.rows[0].name, "Chair");
    assert_eq!(outline.rows[0].components, ["Spin"]);
    // 形を持つものが無いので、3D では見せない
    assert_eq!(shapes, 0);
}

#[test]
fn prefab_を_3d_用に組み立てる() {
    use uptb_core::preview::{self, Content};
    use uptb_core::scene::{self, OutShape};
    // Unity の Cube を持つ GameObject と、body.fbx を置いたもの（根元を y 2 へ）
    let prefab = "--- !u!1 &1\nGameObject:\n  m_Component:\n  - component: {fileID: 4}\n  - component: {fileID: 33}\n  - component: {fileID: 23}\n  m_Name: Box\n  m_IsActive: 1\n--- !u!4 &4\nTransform:\n  m_GameObject: {fileID: 1}\n  m_LocalPosition: {x: 1, y: 0, z: 0}\n  m_Father: {fileID: 0}\n--- !u!33 &33\nMeshFilter:\n  m_GameObject: {fileID: 1}\n  m_Mesh: {fileID: 10202, guid: 0000000000000000e000000000000000, type: 0}\n--- !u!23 &23\nMeshRenderer:\n  m_GameObject: {fileID: 1}\n  m_Enabled: 1\n  m_Materials:\n  - {fileID: 2100000, guid: abab, type: 2}\n--- !u!1001 &9\nPrefabInstance:\n  m_Modification:\n    m_TransformParent: {fileID: 4}\n    m_Modifications:\n    - target: {fileID: -8679921383154817045, guid: cccc, type: 3}\n      propertyPath: m_LocalPosition.y\n      value: 2\n      objectReference: {fileID: 0}\n    m_RemovedComponents: []\n  m_SourcePrefab: {fileID: 100100000, guid: cccc, type: 3}\n";
    let w = Work::new("scene");
    let mut specs = sample();
    // 赤い材質（テクスチャは face.png）
    let red = "--- !u!21 &2100000\nMaterial:\n  m_SavedProperties:\n    m_TexEnvs:\n    - _MainTex:\n        m_Texture: {fileID: 2800000, guid: dddd, type: 3}\n        m_Scale: {x: 1, y: 1}\n        m_Offset: {x: 0, y: 0}\n    m_Colors:\n    - _Color: {r: 1, g: 0, b: 0, a: 1}\n";
    specs.push(f("pppp", "Assets/Box.prefab", prefab.as_bytes()));
    specs.push(f("abab", "Assets/Red.mat", red.as_bytes()));
    let pkg = w.package(&specs);
    let assets = scan(&pkg);
    let pkg = src(&pkg, &assets);
    struct Files(usize, usize);
    impl scene::Index for Files {
        fn file(&self, g: &str) -> Option<(String, u64)> {
            Some(match g {
                "cccc" => ("body.fbx".to_owned(), 3),
                "dddd" => ("face.png".to_owned(), 8),
                "pppp" => ("Box.prefab".to_owned(), self.0 as u64),
                "abab" => ("Red.mat".to_owned(), self.1 as u64),
                _ => return None,
            })
        }
        fn material_named(&self, _: &str, _: &str) -> Option<String> {
            None
        }
    }
    let index = Files(prefab.len(), red.len());
    let no = AtomicBool::new(false);
    let s = scene::assemble(pkg, "pppp", &index, &no).unwrap().unwrap();
    assert_eq!(s.nodes.len(), 2);
    assert_eq!(
        s.nodes[0].shape,
        Some(OutShape::Builtin {
            name: "cube",
            materials: vec![Some(0)]
        })
    );
    assert_eq!(s.materials.len(), 1);
    assert_eq!(s.materials[0].color, [1.0, 0.0, 0.0, 1.0]);
    assert_eq!(s.materials[0].texture, Some(0));
    assert_eq!(s.textures[0].mime, "image/png");
    assert_eq!(s.textures[0].bytes, b"PNG-face");
    // fbx を1つ置いたもの
    let m = scene::assemble_model(pkg, "cccc", &index, &no).unwrap();
    assert_eq!(m.nodes.len(), 1);
    assert_eq!(m.assets[0].bytes, b"FBX");
    assert_eq!(s.nodes[0].local.position, [1.0, 0.0, 0.0]);
    assert_eq!(s.nodes[1].parent, Some(0));
    assert_eq!(s.nodes[1].local.position, [0.0, 2.0, 0.0]);
    assert!(matches!(
        s.nodes[1].shape,
        Some(OutShape::Model { asset: 0, .. })
    ));
    assert_eq!(s.assets[0].bytes, b"FBX");
    assert_eq!(s.assets[0].format, "fbx");
    // 構成のプレビューは、形の数を返す（3D の切り替えを出すため）
    let Content::Outline { shapes, .. } =
        preview::load(pkg, "pppp", "Box.prefab", prefab.len() as u64, &no, &|_| {
            None
        })
        .unwrap()
    else {
        panic!("構成になっていない");
    };
    assert_eq!(shapes, 2);
    // 中止できる
    assert!(matches!(
        scene::assemble(pkg, "pppp", &index, &AtomicBool::new(true)),
        Err(Error::Cancelled)
    ));
}

#[test]
fn cs_を読んで注意する書き方を探す() {
    use uptb_core::codescan::{self, Rule};
    let w = Work::new("codescan");
    let pkg = w.package(&[
        d("aaaa", "Assets"),
        f(
            "cccc",
            "Assets/Evil.cs",
            b"// File.Delete(a);\nusing System.Diagnostics;\nclass E {\n  void Run() { Process.Start(\"cmd.exe\"); }\n}\n",
        ),
        f("dddd", "Assets/Clean.cs", b"class C {}\n"),
        f("eeee", "Assets/readme.txt", b"File.Delete(a);"),
    ]);
    let assets = scan(&pkg);
    let no = AtomicBool::new(false);
    let wants = std::collections::HashMap::from([
        ("cccc".to_string(), codescan::SCAN_LIMIT),
        ("dddd".to_string(), codescan::SCAN_LIMIT),
    ]);
    let parts = uptb_core::preview::read_parts(src(&pkg, &assets), &wants, &no).unwrap();
    assert_eq!(parts.len(), 2);
    let evil = codescan::scan_bytes(parts["cccc"].asset.as_deref().unwrap()).unwrap();
    assert!(!evil.more);
    assert_eq!(evil.hits.len(), 1);
    assert_eq!(evil.hits[0].line, 4);
    assert_eq!(evil.hits[0].rule, Rule::Process);
    assert_eq!(
        evil.hits[0].text,
        "void Run() { Process.Start(\"cmd.exe\"); }"
    );
    let clean = codescan::scan_bytes(parts["dddd"].asset.as_deref().unwrap()).unwrap();
    assert!(clean.hits.is_empty());
}
