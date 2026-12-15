//! Prefab・シーンを 3D で見せるために、形を持つものの位置と、形の元（fbx・obj・Unity の基本の形）と、色を集める。
//!
//! 構成（[`crate::outline`]）と同じく、Unity が書く決まった形の行だけを読む。
//! - 位置・向き・大きさは Transform の `m_LocalPosition`・`m_LocalRotation`・`m_LocalScale`（Unity の座標のまま返す）
//! - 形は、有効な MeshRenderer と組の MeshFilter、有効な SkinnedMeshRenderer の `m_Mesh`。色はレンダラーの `m_Materials`
//! - 入れ子の Prefab は、パッケージにあれば中を開く。上書き（`m_Modifications`）のうち、位置・向き・大きさ・表示・材質を当てる
//! - fbx・obj を置いたもの（モデルの Prefab）は、そのファイル全体を1つの形にする。
//!   材質は .meta の `externalObjects` と、モデルの中の材質と同じ名前の .mat で決める
//! - モデルの中のオブジェクトは、.meta の名前の表で分かるときだけ名前で指す。
//!   Unity 2019.1 からは表を書かないことが多く、そのときは根元への上書きだけを当てる
//! - 入れ子の中のオブジェクトの番号は `(入れ子の番号 ^ 元の番号) & i64::MAX`（Unity の決まり）

use std::collections::{HashMap, HashSet};
use std::sync::atomic::AtomicBool;

use crate::error::Result;
use crate::material::{self, Alpha, Side};
use crate::outline::{Doc, documents, file_id, guid, scalar};
use crate::preview::{self, DECODE_LIMIT, IMAGE_LIMIT, MODEL_LIMIT, OUTLINE_LIMIT, Plan};
use crate::reader::Source as Package;

/// 1つのシーン・Prefab のために読むモデルの合計の上限
pub const SCENE_LIMIT: u64 = 256 * 1024 * 1024;
/// 1つのシーン・Prefab のために読むテクスチャの合計の上限
pub const TEXTURE_LIMIT: u64 = 256 * 1024 * 1024;
/// 出すオブジェクトの数の上限（これより先は出さない）
pub const MAX_NODES: usize = 20_000;
/// 入れ子の Prefab を読みに行く回数の上限（1回でパッケージを頭から読む）
const MAX_ROUNDS: usize = 6;
/// 入れ子の深さの上限
const MAX_DEPTH: usize = 8;
/// 1つのレンダラーの材質の数の上限
const MAX_SLOTS: usize = 64;
/// 読む .mat の大きさの上限
const MAT_LIMIT: u64 = 4 * 1024 * 1024;
/// Unity の基本の形（Cube など）の GUID
const BUILTIN_GUID: &str = "0000000000000000e000000000000000";
/// モデルの根元の名前（.meta の表）
const ROOT_NODE: &str = "//RootNode";
/// モデルの根元の GameObject と Transform の番号（2019.1 から。古い形式は 100000 と 400000）
const ROOT_OBJECTS: [i64; 2] = [919_132_149_155_446_097, 100_000];
const ROOT_TRANSFORMS: [i64; 2] = [-8_679_921_383_154_817_045, 400_000];
/// .meta の表のクラスの番号
const CLASS_OBJECT: i64 = 1;
const CLASS_TRANSFORM: i64 = 4;
const CLASS_MATERIAL: i64 = 21;
const CLASS_RENDERERS: [i64; 2] = [23, 137];
const CLASS_MESH: i64 = 43;

/// Unity の座標での、位置・向き（四元数 x y z w）・大きさ
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transform {
    pub position: [f32; 3],
    pub rotation: [f32; 4],
    pub scale: [f32; 3],
}

impl Default for Transform {
    fn default() -> Self {
        Self {
            position: [0.0; 3],
            rotation: [0.0, 0.0, 0.0, 1.0],
            scale: [1.0; 3],
        }
    }
}

impl Transform {
    /// `m_LocalPosition.x` などの上書きを当てる。位置・向き・大きさでなければ false
    fn set(&mut self, path: &str, value: f32) -> bool {
        let Some((field, axis)) = path.split_once('.') else {
            return false;
        };
        let Some(i) = ["x", "y", "z", "w"].iter().position(|a| *a == axis) else {
            return false;
        };
        if !value.is_finite() {
            return false;
        }
        match field {
            "m_LocalPosition" if i < 3 => self.position[i] = value,
            "m_LocalRotation" => self.rotation[i] = value,
            "m_LocalScale" if i < 3 => self.scale[i] = value,
            _ => return false,
        }
        true
    }

    fn from_doc(t: &Doc) -> Self {
        let d = Self::default();
        Self {
            position: vector(t.field("m_LocalPosition"), ["x", "y", "z"], d.position),
            rotation: vector(t.field("m_LocalRotation"), ["x", "y", "z", "w"], d.rotation),
            scale: vector(t.field("m_LocalScale"), ["x", "y", "z"], d.scale),
        }
    }
}

/// `{x: 1, y: 2, z: 3}` を読む。無いものは `default` のまま
pub(crate) fn vector<const N: usize>(
    value: Option<&str>,
    keys: [&str; N],
    default: [f32; N],
) -> [f32; N] {
    let mut out = default;
    let Some(v) = value else {
        return out;
    };
    for part in v
        .trim()
        .trim_start_matches('{')
        .trim_end_matches('}')
        .split(',')
    {
        if let Some((k, x)) = part.split_once(':')
            && let Some(i) = keys.iter().position(|key| *key == k.trim())
            && let Ok(x) = x.trim().parse::<f32>()
            && x.is_finite()
        {
            out[i] = x;
        }
    }
    out
}

/// 材質への参照（`{fileID: 2100000, guid: ..., type: 2}`）
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct MatRef {
    file_id: i64,
    guid: String,
}

fn mat_ref(value: &str) -> Option<MatRef> {
    Some(MatRef {
        file_id: file_id(value).filter(|&id| id != 0)?,
        guid: guid(value)?.to_owned(),
    })
}

/// `m_Materials.Array.data[2]` の 2
fn material_slot(path: &str) -> Option<usize> {
    path.strip_prefix("m_Materials.Array.data[")?
        .strip_suffix(']')?
        .parse()
        .ok()
        .filter(|&i| i < MAX_SLOTS)
}

fn set_slot(slots: &mut Vec<Option<MatRef>>, i: usize, r: Option<MatRef>) {
    if slots.len() <= i {
        slots.resize(i + 1, None);
    }
    slots[i] = r;
}

/// 形の元（読んだファイルの中）
#[derive(Debug, Clone, PartialEq)]
enum Shape {
    /// Unity の基本の形（"cube" など）
    Builtin(&'static str),
    /// モデルの中の1つのメッシュ。`hint` は GameObject の名前（メッシュの名前と同じことが多い）
    Mesh {
        guid: String,
        file_id: i64,
        hint: String,
    },
}

fn builtin(file_id: i64) -> Option<&'static str> {
    Some(match file_id {
        10202 => "cube",
        10206 => "cylinder",
        10207 => "sphere",
        10208 => "capsule",
        10209 => "plane",
        10210 => "quad",
        _ => return None,
    })
}

/// `{fileID: 4300000, guid: ..., type: 3}` を形にする
fn mesh_ref(value: &str, hint: &str) -> Option<Shape> {
    let id = file_id(value).filter(|&id| id != 0)?;
    let g = guid(value)?;
    if g == BUILTIN_GUID {
        return builtin(id).map(Shape::Builtin);
    }
    Some(Shape::Mesh {
        guid: g.to_owned(),
        file_id: id,
        hint: hint.to_owned(),
    })
}

/// 入れ子の Prefab への上書き1つ
#[derive(Debug, Clone, PartialEq)]
struct Mod {
    target: i64,
    path: String,
    value: String,
    /// `objectReference`（材質の差し替えなど）
    reference: Option<MatRef>,
}

impl Mod {
    fn number(&self) -> Option<f32> {
        self.value
            .trim()
            .parse()
            .ok()
            .filter(|v: &f32| v.is_finite())
    }
}

fn modifications(doc: &Doc) -> Vec<Mod> {
    let mut mods = Vec::new();
    let mut cur: Option<Mod> = None;
    let mut inside = false;
    for (i, l) in doc.lines.iter().enumerate() {
        let t = l.trim_start();
        if t.starts_with("m_Modifications:") {
            inside = true;
            continue;
        }
        if !inside {
            continue;
        }
        if l.len() - t.len() <= 4 && !t.starts_with("- ") {
            break;
        }
        if let Some(rest) = t.strip_prefix("- target:") {
            mods.extend(cur.take());
            cur = file_id(rest).map(|target| Mod {
                target,
                path: String::new(),
                value: String::new(),
                reference: None,
            });
        } else if let Some(c) = cur.as_mut() {
            if let Some(p) = t.strip_prefix("propertyPath:") {
                c.path = p.trim().to_owned();
            } else if let Some(v) = t.strip_prefix("value:") {
                c.value = scalar(&doc.lines, i, v.trim());
            } else if let Some(v) = t.strip_prefix("objectReference:") {
                c.reference = mat_ref(v);
            }
        }
    }
    mods.extend(cur);
    mods
}

/// ファイルの中の番号が指すもの
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ref {
    Node(usize),
    /// 入れ子の Prefab（`node`）の中のもの。`source` は元のファイルでの番号
    Inner {
        node: usize,
        source: i64,
    },
}

#[derive(Debug)]
enum Kind {
    Plain(Option<Shape>),
    Instance { guid: String, mods: Vec<Mod> },
}

#[derive(Debug)]
struct Node {
    /// 親（読んだファイルの中の番号から引いたもの）
    parent: Option<Ref>,
    local: Transform,
    active: bool,
    kind: Kind,
    /// レンダラーの材質（スロットの順）
    materials: Vec<Option<MatRef>>,
    /// 文書の番号（入れ子の Prefab では、中のものの番号を求めるのに使う）
    id: i64,
}

/// 読んだ1つのシーン・Prefab
#[derive(Debug)]
struct Parsed {
    nodes: Vec<Node>,
    /// GameObject・Transform・レンダラー・入れ子の中のもの（stripped）の番号
    ids: HashMap<i64, Ref>,
}

impl Parsed {
    /// 読みに行くファイル（モデル・入れ子の Prefab）の GUID
    fn references(&self) -> impl Iterator<Item = &str> {
        self.nodes.iter().filter_map(|n| match &n.kind {
            Kind::Plain(Some(Shape::Mesh { guid, .. })) | Kind::Instance { guid, .. } => {
                Some(guid.as_str())
            }
            _ => None,
        })
    }

    /// 使っている材質（レンダラーと、上書きでの差し替え）
    fn material_refs(&self) -> impl Iterator<Item = &MatRef> {
        self.nodes.iter().flat_map(|n| {
            let mods = match &n.kind {
                Kind::Instance { mods, .. } => mods.as_slice(),
                Kind::Plain(_) => &[],
            };
            n.materials
                .iter()
                .flatten()
                .chain(mods.iter().filter_map(|m| m.reference.as_ref()))
        })
    }
}

fn parse(text: &str) -> Option<Parsed> {
    let docs = documents(text);
    let by_id: HashMap<i64, &Doc> = docs.iter().map(|d| (d.id, d)).collect();
    let mut nodes = Vec::new();
    let mut ids = HashMap::new();
    let mut fathers: Vec<Option<i64>> = Vec::new();
    for doc in docs.iter().filter(|d| !d.stripped) {
        match doc.type_name {
            "GameObject" => {
                let i = nodes.len();
                let name = doc.string("m_Name").unwrap_or_default();
                let mut transform = None;
                let mut mesh = None;
                let mut renderer: Option<&Doc> = None;
                let mut skinned: Option<&Doc> = None;
                for item in doc.list("m_Component") {
                    let Some(c) = file_id(item).and_then(|id| by_id.get(&id)) else {
                        continue;
                    };
                    let enabled = c.field("m_Enabled") != Some("0");
                    match c.type_name {
                        "Transform" | "RectTransform" => transform = Some(*c),
                        "MeshFilter" => mesh = c.flow("m_Mesh"),
                        "MeshRenderer" if enabled => renderer = Some(*c),
                        "SkinnedMeshRenderer" if enabled => skinned = Some(*c),
                        _ => {}
                    }
                }
                let (shape, materials) = match (skinned, renderer) {
                    (Some(r), _) => (r.flow("m_Mesh"), Some(r)),
                    (None, Some(r)) => (mesh, Some(r)),
                    (None, None) => (None, None),
                };
                let shape = shape.and_then(|m| mesh_ref(&m, &name));
                let materials = materials.map_or_else(Vec::new, |r| {
                    ids.insert(r.id, Ref::Node(i));
                    r.list("m_Materials")
                        .into_iter()
                        .take(MAX_SLOTS)
                        .map(mat_ref)
                        .collect()
                });
                ids.insert(doc.id, Ref::Node(i));
                if let Some(t) = transform {
                    ids.insert(t.id, Ref::Node(i));
                }
                fathers.push(transform.and_then(|t| t.file_id("m_Father")));
                nodes.push(Node {
                    parent: None,
                    local: transform.map(Transform::from_doc).unwrap_or_default(),
                    active: doc.field("m_IsActive") != Some("0"),
                    kind: Kind::Plain(shape),
                    materials,
                    id: doc.id,
                });
            }
            // 古い形式（2018.2 まで）の `Prefab` は、Prefab のファイルそのものを表すこともある
            "PrefabInstance" | "Prefab"
                if doc.field("m_IsPrefabParent") != Some("1")
                    && doc.field("m_IsPrefabAsset") != Some("1") =>
            {
                let Some(g) = doc
                    .field("m_SourcePrefab")
                    .or_else(|| doc.field("m_ParentPrefab"))
                    .and_then(guid)
                else {
                    continue;
                };
                ids.insert(doc.id, Ref::Node(nodes.len()));
                fathers.push(
                    doc.deep("m_TransformParent")
                        .and_then(file_id)
                        .filter(|&id| id != 0),
                );
                nodes.push(Node {
                    parent: None,
                    local: Transform::default(),
                    active: true,
                    kind: Kind::Instance {
                        guid: g.to_owned(),
                        mods: modifications(doc),
                    },
                    materials: Vec::new(),
                    id: doc.id,
                });
            }
            _ => {}
        }
    }
    if nodes.is_empty() {
        return None;
    }
    // 入れ子の中のもの（stripped）。足した GameObject の親になる
    for doc in docs.iter().filter(|d| d.stripped) {
        let Some(Ref::Node(n)) = doc
            .file_id("m_PrefabInstance")
            .or_else(|| doc.file_id("m_PrefabInternal"))
            .and_then(|id| ids.get(&id).copied())
        else {
            continue;
        };
        if !matches!(nodes[n].kind, Kind::Instance { .. }) {
            continue;
        }
        let Some(source) = doc
            .field("m_CorrespondingSourceObject")
            .or_else(|| doc.field("m_PrefabParentObject"))
            .and_then(file_id)
        else {
            continue;
        };
        ids.insert(doc.id, Ref::Inner { node: n, source });
    }
    for (i, f) in fathers.into_iter().enumerate() {
        nodes[i].parent = f
            .and_then(|f| ids.get(&f).copied())
            .filter(|r| !matches!(r, Ref::Node(p) if *p == i));
    }
    Some(Parsed { nodes, ids })
}

/// 形を持つもの（形のある GameObject と、入れ子の Prefab）の数。0 なら 3D では見せない
pub fn shapes(text: &str) -> usize {
    parse(text).map_or(0, |p| {
        p.nodes
            .iter()
            .filter(|n| matches!(n.kind, Kind::Plain(Some(_)) | Kind::Instance { .. }))
            .count()
    })
}

/// モデルの .meta から読むもの
#[derive(Debug, Clone, PartialEq)]
struct ModelMeta {
    /// 番号 → （クラスの番号、名前）。古い形式の `fileIDToRecycleName` と、`internalIDToNameTable`
    names: HashMap<i64, (i64, String)>,
    /// 材質の差し替え（モデルの中の材質の名前 → .mat の GUID）
    external: Vec<(String, String)>,
    /// fbx の単位（cm など）を m に直す
    use_file_scale: bool,
    global_scale: f32,
}

impl Default for ModelMeta {
    fn default() -> Self {
        Self {
            names: HashMap::new(),
            external: Vec::new(),
            use_file_scale: true,
            global_scale: 1.0,
        }
    }
}

fn model_meta(text: &str) -> ModelMeta {
    let mut m = ModelMeta::default();
    let lines: Vec<&str> = text.lines().collect();
    let mut section = "";
    let mut pending: Option<(i64, i64)> = None;
    // externalObjects の1つ（種類が Material か、名前）
    let mut ext_material = false;
    let mut ext_name: Option<String> = None;
    let (mut scale_seen, mut file_scale_seen) = (false, false);
    for (i, l) in lines.iter().enumerate() {
        let t = l.trim_start();
        if l.len() - t.len() <= 2 && !t.starts_with("- ") {
            section = if t.starts_with("fileIDToRecycleName:") {
                "old"
            } else if t.starts_with("internalIDToNameTable:") {
                "new"
            } else if t.starts_with("externalObjects:") {
                "external"
            } else {
                ""
            };
            if !section.is_empty() {
                continue;
            }
        }
        match section {
            // `    100000: //RootNode`。クラスの番号は 100000 で割ったもの
            "old" => {
                if let Some((id, name)) = t.split_once(':')
                    && let Ok(id) = id.trim().parse::<i64>()
                {
                    m.names
                        .insert(id, (id / 100_000, scalar(&lines, i, name.trim())));
                }
            }
            // `  - first:` / `      1: 919132149155446097` / `    second: //RootNode`
            "new" => {
                if t.starts_with("- first:") {
                    pending = None;
                } else if let Some(name) = t.strip_prefix("second:") {
                    if let Some((class, id)) = pending.take() {
                        m.names.insert(id, (class, scalar(&lines, i, name.trim())));
                    }
                } else if let Some((c, id)) = t.split_once(':')
                    && let (Ok(c), Ok(id)) = (c.trim().parse::<i64>(), id.trim().parse::<i64>())
                {
                    pending = Some((c, id));
                }
            }
            // `  - first:` / `type: UnityEngine:Material` / `name: Body` / `second: {fileID: 2100000, guid: ...}`
            "external" => {
                if t.starts_with("- first:") {
                    ext_material = false;
                    ext_name = None;
                } else if let Some(v) = t.strip_prefix("type:") {
                    ext_material = v.trim().ends_with(":Material");
                } else if let Some(v) = t.strip_prefix("name:") {
                    ext_name = Some(scalar(&lines, i, v.trim()));
                } else if let Some(v) = t.strip_prefix("second:")
                    && ext_material
                    && let (Some(name), Some(r)) = (ext_name.take(), mat_ref(v))
                {
                    m.external.push((name, r.guid));
                }
            }
            _ => {}
        }
        if !scale_seen && let Some(v) = t.strip_prefix("globalScale:") {
            scale_seen = true;
            if let Ok(v) = v.trim().parse::<f32>()
                && v.is_finite()
                && v > 0.0
            {
                m.global_scale = v;
            }
        }
        if !file_scale_seen && let Some(v) = t.strip_prefix("useFileScale:") {
            file_scale_seen = true;
            m.use_file_scale = v.trim() != "0";
        }
    }
    m
}

/// 組み立てたシーンの1つのオブジェクト。親は必ず先に並ぶ
#[derive(Debug, Clone, PartialEq)]
pub struct OutNode {
    pub parent: Option<usize>,
    /// 親のモデルの中の、この名前のオブジェクトの下に付ける
    pub bone: Option<String>,
    /// Unity の座標での、親から見た位置・向き・大きさ
    pub local: Transform,
    pub shape: Option<OutShape>,
}

/// 材質（[`Scene::materials`] の番号）をスロットの順に。None は分からないもの
pub type Slots = Vec<Option<usize>>;

#[derive(Debug, Clone, PartialEq)]
pub enum OutShape {
    /// Unity の基本の形（"cube"・"sphere"・"cylinder"・"capsule"・"plane"・"quad"）
    Builtin {
        name: &'static str,
        materials: Slots,
    },
    /// モデル（`asset`）の中の1つのメッシュ。名前の候補を順に探す
    Mesh {
        asset: usize,
        names: Vec<String>,
        materials: Slots,
    },
    /// モデル全体
    Model {
        asset: usize,
        /// 隠すオブジェクトの名前
        hidden: Vec<String>,
        /// 中のオブジェクトへの上書き（名前、`m_LocalScale.x` など、値）
        overrides: Vec<(String, String, f32)>,
        /// 中のレンダラー（名前）ごとの材質の差し替え
        renderers: Vec<(String, Slots)>,
        /// どのレンダラーへのものか分からない差し替え（モデルのメッシュが1つのときだけ当てる）
        single: Slots,
    },
}

/// 形の元のファイル（fbx・obj）
#[derive(Debug, Clone, PartialEq)]
pub struct OutAsset {
    /// "fbx"・"obj"
    pub format: &'static str,
    pub bytes: Vec<u8>,
    pub use_file_scale: bool,
    pub global_scale: f32,
    /// モデルの中の材質の名前 → 材質
    pub materials: Vec<(String, usize)>,
}

/// 材質（.mat から読んだ色）
#[derive(Debug, Clone, PartialEq)]
pub struct OutMaterial {
    pub color: [f32; 4],
    /// [`Scene::textures`] の番号
    pub texture: Option<usize>,
    /// テクスチャの繰り返し（x y）とずらし（x y）
    pub tiling: [f32; 4],
    pub alpha: Alpha,
    pub cutoff: f32,
    pub side: Side,
}

/// テクスチャ（画面がそのまま読める画像。tga は png に直したもの）
#[derive(Debug, Clone, PartialEq)]
pub struct OutTexture {
    pub mime: &'static str,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Scene {
    pub nodes: Vec<OutNode>,
    pub assets: Vec<OutAsset>,
    pub materials: Vec<OutMaterial>,
    pub textures: Vec<OutTexture>,
    /// パッケージに無いなどで、出せなかった形の数
    pub missing: u32,
    /// パッケージに無い・読めない形式（psd など）で、出せなかったテクスチャの数
    pub missing_textures: u32,
}

/// パッケージの中を引く
pub trait Index {
    /// GUID → ファイル名と大きさ
    fn file(&self, guid: &str) -> Option<(String, u64)>;
    /// ファイル名（拡張子を除く）が `name` の .mat の GUID。いくつもあれば、`near`（GUID）のファイルに近いもの
    fn material_named(&self, name: &str, near: &str) -> Option<String>;
}

/// 要るアセット（GUID → 中身を読む上限）を、.meta とまとめて読む
pub type Fetch<'a> = &'a mut dyn FnMut(&HashMap<String, u64>) -> Result<HashMap<String, Parts>>;

/// 読んだアセット1つ（中身と .meta）
#[derive(Debug, Default)]
pub struct Parts {
    pub asset: Option<Vec<u8>>,
    pub meta: Option<Vec<u8>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    Prefab,
    Model(&'static str),
}

fn source(name: &str) -> Option<Source> {
    match preview::plan(name) {
        Plan::Outline if name.to_ascii_lowercase().ends_with(".prefab") => Some(Source::Prefab),
        Plan::Model(format) => Some(Source::Model(format)),
        _ => None,
    }
}

fn is_mat(index: &dyn Index, guid: &str) -> bool {
    index.file(guid).is_some_and(|(name, size)| {
        name.to_ascii_lowercase().ends_with(".mat") && size <= MAT_LIMIT
    })
}

/// パッケージの中のシーン・Prefab（`guid`）を、3D で見せるために組み立てる。
/// 形を持つものが無ければ None
pub fn assemble(
    package: Package,
    guid: &str,
    index: &dyn Index,
    cancel: &AtomicBool,
) -> Result<Option<Scene>> {
    let Some((bytes, false)) = preview::read_asset(package, guid, OUTLINE_LIMIT, cancel)? else {
        return Ok(None);
    };
    let Some(text) = preview::decode_text(&bytes, false) else {
        return Ok(None);
    };
    build(&text, index, &mut |wants| {
        preview::read_parts(package, wants, cancel)
    })
}

/// パッケージの中の fbx・obj（`guid`）を1つ置いたシーンを組み立てる（材質を .mat から探すため）
pub fn assemble_model(
    package: Package,
    guid: &str,
    index: &dyn Index,
    cancel: &AtomicBool,
) -> Result<Scene> {
    build_model(guid, index, &mut |wants| {
        preview::read_parts(package, wants, cancel)
    })
}

/// テキストから組み立てる
pub fn build(text: &str, index: &dyn Index, fetch: Fetch) -> Result<Option<Scene>> {
    let Some(root) = parse(text) else {
        return Ok(None);
    };
    build_from(root, index, fetch).map(Some)
}

/// fbx・obj を1つ置いたものを組み立てる
pub fn build_model(guid: &str, index: &dyn Index, fetch: Fetch) -> Result<Scene> {
    let root = Parsed {
        nodes: vec![Node {
            parent: None,
            local: Transform::default(),
            active: true,
            kind: Kind::Instance {
                guid: guid.to_owned(),
                mods: Vec::new(),
            },
            materials: Vec::new(),
            id: 0,
        }],
        ids: HashMap::new(),
    };
    build_from(root, index, fetch)
}

fn build_from(root: Parsed, index: &dyn Index, fetch: Fetch) -> Result<Scene> {
    let mut prefabs: HashMap<String, Parsed> = HashMap::new();
    let mut models: HashMap<String, Model> = HashMap::new();
    let mut assets = Vec::new();
    let mut asked: HashSet<String> = HashSet::new();
    let mut budget = SCENE_LIMIT;
    // 入れ子の Prefab とモデル。見つけた入れ子の中がさらに指すものを、次の回で読む
    for _ in 0..MAX_ROUNDS {
        let mut wants = HashMap::new();
        for g in std::iter::once(&root)
            .chain(prefabs.values())
            .flat_map(Parsed::references)
        {
            if !asked.insert(g.to_owned()) {
                continue;
            }
            match index
                .file(g)
                .and_then(|(name, size)| Some((source(&name)?, size)))
            {
                Some((Source::Prefab, size)) if size <= OUTLINE_LIMIT => {
                    wants.insert(g.to_owned(), OUTLINE_LIMIT);
                }
                Some((Source::Model(_), size)) if size <= MODEL_LIMIT && size <= budget => {
                    budget -= size;
                    wants.insert(g.to_owned(), MODEL_LIMIT);
                }
                _ => {}
            }
        }
        if wants.is_empty() {
            break;
        }
        for (g, parts) in fetch(&wants)? {
            let (Some(bytes), Some(kind)) = (
                parts.asset,
                index.file(&g).and_then(|(name, _)| source(&name)),
            ) else {
                continue;
            };
            match kind {
                Source::Prefab => {
                    if let Some(p) = preview::decode_text(&bytes, false)
                        .as_deref()
                        .and_then(parse)
                    {
                        prefabs.insert(g, p);
                    }
                }
                Source::Model(format) => {
                    let meta = parts
                        .meta
                        .and_then(|m| preview::decode_text(&m, false))
                        .map(|t| model_meta(&t))
                        .unwrap_or_default();
                    // モデルの中の材質：.meta の差し替え、無ければ同じ名前の .mat
                    let mut names: Vec<String> = material::model_names(format, &bytes);
                    for (class, n) in meta.names.values() {
                        if *class == CLASS_MATERIAL && !names.contains(n) {
                            names.push(n.clone());
                        }
                    }
                    let mut by_name: Vec<(String, String)> = meta.external.clone();
                    for n in names {
                        if by_name.iter().any(|(e, _)| *e == n) {
                            continue;
                        }
                        if let Some(m) = index.material_named(&n, &g) {
                            by_name.push((n, m));
                        }
                    }
                    assets.push(OutAsset {
                        format,
                        bytes,
                        use_file_scale: meta.use_file_scale,
                        global_scale: meta.global_scale,
                        materials: Vec::new(),
                    });
                    models.insert(
                        g,
                        Model {
                            asset: assets.len() - 1,
                            meta,
                            by_name,
                        },
                    );
                }
            }
        }
    }

    // 材質（.mat）
    let mut mat_guids: HashSet<String> = HashSet::new();
    for r in std::iter::once(&root)
        .chain(prefabs.values())
        .flat_map(Parsed::material_refs)
    {
        mat_guids.insert(r.guid.clone());
    }
    for m in models.values() {
        mat_guids.extend(m.by_name.iter().map(|(_, g)| g.clone()));
    }
    let wants: HashMap<String, u64> = mat_guids
        .into_iter()
        .filter(|g| is_mat(index, g))
        .map(|g| (g, MAT_LIMIT))
        .collect();
    let mut parsed_mats: Vec<(String, material::Material)> = Vec::new();
    if !wants.is_empty() {
        for (g, parts) in fetch(&wants)? {
            if let Some(m) = parts
                .asset
                .and_then(|b| preview::decode_text(&b, false))
                .and_then(|t| material::parse(&t))
            {
                parsed_mats.push((g, m));
            }
        }
    }

    // テクスチャ
    let mut wants: HashMap<String, u64> = HashMap::new();
    let mut texture_budget = TEXTURE_LIMIT;
    for (_, m) in &parsed_mats {
        let Some(t) = &m.texture else {
            continue;
        };
        if wants.contains_key(t) {
            continue;
        }
        let limit = match index
            .file(t)
            .map(|(name, size)| (preview::plan(&name), size))
        {
            Some((Plan::Image(_), size)) if size <= IMAGE_LIMIT => IMAGE_LIMIT,
            Some((Plan::Decode, size)) if size <= DECODE_LIMIT => DECODE_LIMIT,
            _ => continue,
        };
        let size = index.file(t).map_or(0, |(_, s)| s);
        if size > texture_budget {
            continue;
        }
        texture_budget -= size;
        wants.insert(t.clone(), limit);
    }
    let mut textures = Vec::new();
    let mut texture_of: HashMap<String, usize> = HashMap::new();
    if !wants.is_empty() {
        for (g, parts) in fetch(&wants)? {
            let (Some(bytes), Some((name, _))) = (parts.asset, index.file(&g)) else {
                continue;
            };
            let texture = match preview::plan(&name) {
                Plan::Image(mime) => Some(OutTexture { mime, bytes }),
                Plan::Decode => preview::tga_to_png(&bytes).map(|(png, _, _)| OutTexture {
                    mime: "image/png",
                    bytes: png,
                }),
                _ => None,
            };
            if let Some(t) = texture {
                texture_of.insert(g, textures.len());
                textures.push(t);
            }
        }
    }
    let mut materials = Vec::new();
    let mut material_of: HashMap<String, usize> = HashMap::new();
    let mut missing_textures = 0;
    for (g, m) in parsed_mats {
        let texture = m.texture.as_ref().and_then(|t| texture_of.get(t).copied());
        if m.texture.is_some() && texture.is_none() {
            missing_textures += 1;
        }
        material_of.insert(g, materials.len());
        materials.push(OutMaterial {
            color: m.color,
            texture,
            tiling: m.tiling,
            alpha: m.alpha,
            cutoff: m.cutoff,
            side: m.side,
        });
    }
    for m in models.values() {
        assets[m.asset].materials = m
            .by_name
            .iter()
            .filter_map(|(n, g)| Some((n.clone(), *material_of.get(g)?)))
            .collect();
    }

    let mut b = Builder {
        prefabs: &prefabs,
        models: &models,
        material_of: &material_of,
        nodes: Vec::new(),
        missing: 0,
        stack: Vec::new(),
        addresses: HashMap::new(),
    };
    b.emit(&root, None, &[]);
    Ok(Scene {
        nodes: b.nodes,
        missing: b.missing,
        assets,
        materials,
        textures,
        missing_textures,
    })
}

struct Model {
    asset: usize,
    meta: ModelMeta,
    /// モデルの中の材質の名前 → .mat の GUID
    by_name: Vec<(String, String)>,
}

impl Model {
    fn is_root_transform(&self, id: i64) -> bool {
        ROOT_TRANSFORMS.contains(&id)
            || self
                .meta
                .names
                .get(&id)
                .is_some_and(|(c, n)| *c == CLASS_TRANSFORM && n == ROOT_NODE)
    }

    fn is_root_object(&self, id: i64) -> bool {
        ROOT_OBJECTS.contains(&id)
            || self
                .meta
                .names
                .get(&id)
                .is_some_and(|(c, n)| *c == CLASS_OBJECT && n == ROOT_NODE)
    }
}

/// 出したものの場所（子を付ける先）
#[derive(Debug, Clone, PartialEq)]
enum At {
    Node(usize),
    /// モデルを出した `0` の中の、この名前のオブジェクト
    Bone(usize, String),
}

/// 入れ子の中のものの、外のファイルから見た番号
fn outer_id(instance: i64, inner: i64) -> i64 {
    (instance ^ inner) & i64::MAX
}

struct Builder<'a> {
    prefabs: &'a HashMap<String, Parsed>,
    models: &'a HashMap<String, Model>,
    /// .mat の GUID → 材質の番号
    material_of: &'a HashMap<String, usize>,
    nodes: Vec<OutNode>,
    missing: u32,
    /// 開いている入れ子の Prefab（輪になっていたら止める）
    stack: Vec<&'a str>,
    /// GUID → そのファイルから指せる番号（入れ子の中のものも含む）
    addresses: HashMap<&'a str, HashSet<i64>>,
}

impl<'a> Builder<'a> {
    fn push(&mut self, at: Option<&At>, local: Transform, shape: Option<OutShape>) -> Option<At> {
        if self.nodes.len() >= MAX_NODES {
            return None;
        }
        let (parent, bone) = match at {
            None => (None, None),
            Some(At::Node(p)) => (Some(*p), None),
            Some(At::Bone(p, name)) => (Some(*p), Some(name.clone())),
        };
        self.nodes.push(OutNode {
            parent,
            bone,
            local,
            shape,
        });
        Some(At::Node(self.nodes.len() - 1))
    }

    /// 材質への参照を、材質の番号にする。モデルの中の材質は、名前で差し替えたものを使う
    fn material(&self, r: &MatRef) -> Option<usize> {
        if let Some(&i) = self.material_of.get(&r.guid) {
            return Some(i);
        }
        let m = self.models.get(&r.guid)?;
        let (class, name) = m.meta.names.get(&r.file_id)?;
        if *class != CLASS_MATERIAL {
            return None;
        }
        let (_, g) = m.by_name.iter().find(|(n, _)| n == name)?;
        self.material_of.get(g).copied()
    }

    fn slots(&self, refs: &[Option<MatRef>]) -> Slots {
        refs.iter()
            .map(|r| r.as_ref().and_then(|r| self.material(r)))
            .collect()
    }

    /// `guid` のファイルから指せる番号
    fn addresses(&mut self, guid: &'a str, depth: usize) -> HashSet<i64> {
        if let Some(a) = self.addresses.get(guid) {
            return a.clone();
        }
        let mut out = HashSet::new();
        if let Some(p) = self.prefabs.get(guid) {
            out.extend(p.ids.keys());
            if depth < MAX_DEPTH {
                for n in &p.nodes {
                    if let Kind::Instance { guid: g, .. } = &n.kind {
                        let inner = self.addresses(g, depth + 1);
                        out.extend(inner.into_iter().map(|x| outer_id(n.id, x)));
                    }
                }
            }
        } else if let Some(m) = self.models.get(guid) {
            out.extend(ROOT_OBJECTS.iter().chain(&ROOT_TRANSFORMS));
            out.extend(m.meta.names.keys());
        }
        self.addresses.insert(guid, out.clone());
        out
    }

    /// `p` の中身を `at` の下に出す。`mods` は外から当てる上書き。
    /// 返すのは、`p` の中の番号 → 出した場所（入れ子の中のものも含む）と、いちばん上の場所
    fn emit(
        &mut self,
        p: &'a Parsed,
        at: Option<At>,
        mods: &[Mod],
    ) -> (HashMap<i64, At>, Option<At>) {
        let n = p.nodes.len();
        let mut local: Vec<Transform> = p.nodes.iter().map(|x| x.local).collect();
        let mut active: Vec<bool> = p.nodes.iter().map(|x| x.active).collect();
        let mut mats: Vec<Vec<Option<MatRef>>> =
            p.nodes.iter().map(|x| x.materials.clone()).collect();
        let mut inner: Vec<Vec<Mod>> = p
            .nodes
            .iter()
            .map(|x| match &x.kind {
                Kind::Instance { mods, .. } => mods.clone(),
                Kind::Plain(_) => Vec::new(),
            })
            .collect();
        let instances: Vec<usize> = (0..n)
            .filter(|&i| matches!(p.nodes[i].kind, Kind::Instance { .. }))
            .collect();
        for m in mods {
            match p.ids.get(&m.target) {
                Some(Ref::Node(i)) => {
                    if m.path == "m_IsActive" {
                        active[*i] = m.value.trim() != "0";
                    } else if let Some(slot) = material_slot(&m.path) {
                        set_slot(&mut mats[*i], slot, m.reference.clone());
                    } else if let Some(v) = m.number() {
                        local[*i].set(&m.path, v);
                    }
                }
                Some(Ref::Inner { node, source }) => inner[*node].push(Mod {
                    target: *source,
                    ..m.clone()
                }),
                // 入れ子のさらに中のもの。番号から、どの入れ子のものかを探す（上の1ビットは消えているので両方を試す）
                None => {
                    for &j in &instances {
                        let Kind::Instance { guid, .. } = &p.nodes[j].kind else {
                            continue;
                        };
                        let known = self.addresses(guid, 0);
                        let x = outer_id(m.target, p.nodes[j].id);
                        if let Some(x) = [x, x | i64::MIN].into_iter().find(|x| known.contains(x)) {
                            inner[j].push(Mod {
                                target: x,
                                ..m.clone()
                            });
                            break;
                        }
                    }
                }
            }
        }

        let mut children = vec![Vec::new(); n];
        let mut roots = Vec::new();
        for (i, node) in p.nodes.iter().enumerate() {
            match node.parent {
                Some(Ref::Node(q) | Ref::Inner { node: q, .. }) => children[q].push(i),
                None => roots.push(i),
            }
        }
        let mut placed: Vec<Option<At>> = vec![None; n];
        let mut maps: Vec<Option<HashMap<i64, At>>> = vec![None; n];
        let mut seen = vec![false; n];
        let mut first = None;
        // 親から順に出す。親を出さなかったもの（表示しないもの）の子は出さない
        let mut stack: Vec<usize> = roots.into_iter().rev().collect();
        while let Some(i) = stack.pop() {
            if std::mem::replace(&mut seen[i], true) {
                continue;
            }
            let parent_at = match p.nodes[i].parent {
                None => at.clone(),
                Some(Ref::Node(q)) => match &placed[q] {
                    Some(a) => Some(a.clone()),
                    None => continue,
                },
                Some(Ref::Inner { node: q, source }) => match &placed[q] {
                    Some(a) => Some(
                        maps[q]
                            .as_ref()
                            .and_then(|m| m.get(&source))
                            .cloned()
                            .unwrap_or_else(|| a.clone()),
                    ),
                    None => continue,
                },
            };
            if !active[i] {
                continue;
            }
            let here = match &p.nodes[i].kind {
                Kind::Plain(shape) => {
                    let shape = shape.as_ref().and_then(|s| self.shape(s, &mats[i]));
                    self.push(parent_at.as_ref(), local[i], shape)
                }
                Kind::Instance { guid, .. } => {
                    let (map, top) = self.instance(guid, parent_at, &inner[i]);
                    maps[i] = Some(map);
                    top
                }
            };
            let Some(here) = here else {
                continue;
            };
            if first.is_none() && p.nodes[i].parent.is_none() {
                first = Some(here.clone());
            }
            placed[i] = Some(here);
            stack.extend(children[i].iter().rev());
        }

        let mut map = HashMap::new();
        for (&id, r) in &p.ids {
            let a = match *r {
                Ref::Node(i) => placed[i].clone(),
                Ref::Inner { node, source } => {
                    maps[node].as_ref().and_then(|m| m.get(&source)).cloned()
                }
            };
            if let Some(a) = a {
                map.insert(id, a);
            }
        }
        for &j in &instances {
            if let Some(m) = &maps[j] {
                for (&x, a) in m {
                    map.entry(outer_id(p.nodes[j].id, x))
                        .or_insert_with(|| a.clone());
                }
            }
        }
        (map, first)
    }

    fn shape(&mut self, s: &Shape, refs: &[Option<MatRef>]) -> Option<OutShape> {
        let materials = self.slots(refs);
        match s {
            Shape::Builtin(name) => Some(OutShape::Builtin { name, materials }),
            Shape::Mesh {
                guid,
                file_id,
                hint,
            } => {
                let Some(m) = self.models.get(guid.as_str()) else {
                    self.missing += 1;
                    return None;
                };
                let mut names = Vec::new();
                if let Some((CLASS_MESH, name)) = m.meta.names.get(file_id) {
                    names.push(name.clone());
                }
                if !hint.is_empty() && !names.contains(hint) {
                    names.push(hint.clone());
                }
                Some(OutShape::Mesh {
                    asset: m.asset,
                    names,
                    materials,
                })
            }
        }
    }

    /// 入れ子の Prefab・モデルを出す
    fn instance(
        &mut self,
        guid: &'a str,
        at: Option<At>,
        mods: &[Mod],
    ) -> (HashMap<i64, At>, Option<At>) {
        if let Some(p) = self.prefabs.get(guid) {
            if self.stack.len() < MAX_DEPTH && !self.stack.contains(&guid) {
                self.stack.push(guid);
                let r = self.emit(p, at, mods);
                self.stack.pop();
                return r;
            }
        } else if let Some(m) = self.models.get(guid) {
            return self.model(m, at, mods);
        } else {
            self.missing += 1;
        }
        // 中を開けないもの：根元への上書きらしいもの（最初に位置を変えているもの）だけを当てた、空の場所
        let mut local = Transform::default();
        if let Some(root) = mods
            .iter()
            .find(|m| m.path == "m_LocalPosition.x")
            .map(|m| m.target)
        {
            for m in mods.iter().filter(|m| m.target == root) {
                if let Some(v) = m.number() {
                    local.set(&m.path, v);
                }
            }
        }
        let top = self.push(at.as_ref(), local, None);
        (HashMap::new(), top)
    }

    fn model(&mut self, m: &Model, at: Option<At>, mods: &[Mod]) -> (HashMap<i64, At>, Option<At>) {
        let mut local = Transform::default();
        let mut hidden = Vec::new();
        let mut overrides = Vec::new();
        let mut renderers: Vec<(String, Vec<Option<MatRef>>)> = Vec::new();
        let mut single: Vec<Option<MatRef>> = Vec::new();
        for x in mods {
            let value = x.number();
            let named = m.meta.names.get(&x.target);
            if let Some(slot) = material_slot(&x.path) {
                match named {
                    Some((class, name)) if CLASS_RENDERERS.contains(class) => {
                        let i = match renderers.iter().position(|(n, _)| n == name) {
                            Some(i) => i,
                            None => {
                                renderers.push((name.clone(), Vec::new()));
                                renderers.len() - 1
                            }
                        };
                        set_slot(&mut renderers[i].1, slot, x.reference.clone());
                    }
                    _ => set_slot(&mut single, slot, x.reference.clone()),
                }
            } else if m.is_root_transform(x.target) {
                if let Some(v) = value {
                    local.set(&x.path, v);
                }
            } else if m.is_root_object(x.target) {
                if x.path == "m_IsActive" && value == Some(0.0) {
                    return (HashMap::new(), None);
                }
            } else if let (Some((class, name)), Some(v)) = (named, value) {
                if *class == CLASS_OBJECT && x.path == "m_IsActive" && v == 0.0 {
                    hidden.push(name.clone());
                } else if *class == CLASS_TRANSFORM && Transform::default().set(&x.path, v) {
                    overrides.push((name.clone(), x.path.clone(), v));
                }
            }
        }
        let shape = OutShape::Model {
            asset: m.asset,
            hidden,
            overrides,
            renderers: renderers
                .into_iter()
                .map(|(n, refs)| (n, self.slots(&refs)))
                .collect(),
            single: self.slots(&single),
        };
        let Some(At::Node(i)) = self.push(at.as_ref(), local, Some(shape)) else {
            return (HashMap::new(), None);
        };
        let mut map = HashMap::new();
        for id in ROOT_OBJECTS.iter().chain(&ROOT_TRANSFORMS) {
            map.insert(*id, At::Node(i));
        }
        for (&id, (class, name)) in &m.meta.names {
            if *class == CLASS_OBJECT || *class == CLASS_TRANSFORM {
                map.insert(
                    id,
                    if name == ROOT_NODE {
                        At::Node(i)
                    } else {
                        At::Bone(i, name.clone())
                    },
                );
            }
        }
        (map, Some(At::Node(i)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FBX: &str = "ffff0000000000000000000000000001";
    const NESTED: &str = "eeee0000000000000000000000000002";
    const RED: &str = "aaaa0000000000000000000000000021";
    const SKIN: &str = "aaaa0000000000000000000000000022";
    const TEX: &str = "aaaa0000000000000000000000000023";
    const PSD_MAT: &str = "aaaa0000000000000000000000000024";
    const PSD: &str = "aaaa0000000000000000000000000025";

    /// テスト用のパッケージの中
    struct Files(Vec<(&'static str, &'static str)>);

    impl Index for Files {
        fn file(&self, guid: &str) -> Option<(String, u64)> {
            self.0
                .iter()
                .find(|(g, _)| *g == guid)
                .map(|(_, n)| ((*n).to_owned(), 10))
        }

        fn material_named(&self, name: &str, _near: &str) -> Option<String> {
            self.0
                .iter()
                .find(|(_, n)| n.strip_suffix(".mat") == Some(name))
                .map(|(g, _)| (*g).to_owned())
        }
    }

    fn files() -> Files {
        Files(vec![
            (FBX, "Body.fbx"),
            (NESTED, "Hat.prefab"),
            (RED, "Red.mat"),
            (SKIN, "Skin.mat"),
            (TEX, "skin.png"),
            (PSD_MAT, "Paint.mat"),
            (PSD, "paint.psd"),
        ])
    }

    const META: &str = "fileFormatVersion: 2\nguid: ffff\nModelImporter:\n  serializedVersion: 19\n  fileIDToRecycleName:\n    100000: //RootNode\n    100002: Head\n    400000: //RootNode\n    400002: Head\n    2100000: Skin\n    2300000: Head\n    4300000: Body\n  externalObjects: {}\n  materials:\n    importMaterials: 1\n  meshes:\n    globalScale: 2\n    useFileScale: 0\n";

    const HAT: &str = "--- !u!1 &1\nGameObject:\n  m_Component:\n  - component: {fileID: 4}\n  - component: {fileID: 33}\n  - component: {fileID: 23}\n  m_Name: Hat\n  m_IsActive: 1\n--- !u!4 &4\nTransform:\n  m_GameObject: {fileID: 1}\n  m_LocalRotation: {x: 0, y: 0, z: 0, w: 1}\n  m_LocalPosition: {x: 0, y: 5, z: 0}\n  m_LocalScale: {x: 1, y: 1, z: 1}\n  m_Father: {fileID: 0}\n--- !u!33 &33\nMeshFilter:\n  m_GameObject: {fileID: 1}\n  m_Mesh: {fileID: 10207, guid: 0000000000000000e000000000000000, type: 0}\n--- !u!23 &23\nMeshRenderer:\n  m_GameObject: {fileID: 1}\n  m_Enabled: 1\n  m_Materials:\n  - {fileID: 2100000, guid: aaaa0000000000000000000000000021, type: 2}\n";

    fn mat(color: &str, texture: Option<&str>) -> Vec<u8> {
        let tex = texture.map_or("{fileID: 0}".to_owned(), |t| {
            format!("{{fileID: 2800000, guid: {t}, type: 3}}")
        });
        format!("--- !u!21 &2100000\nMaterial:\n  m_SavedProperties:\n    m_TexEnvs:\n    - _MainTex:\n        m_Texture: {tex}\n        m_Scale: {{x: 1, y: 1}}\n        m_Offset: {{x: 0, y: 0}}\n    m_Colors:\n    - _Color: {color}\n")
            .into_bytes()
    }

    fn fetch(wants: &HashMap<String, u64>) -> Result<HashMap<String, Parts>> {
        let mut out = HashMap::new();
        for g in wants.keys() {
            let asset = match g.as_str() {
                FBX => b"; FBX 7.4.0 project file\n\tMaterial: 1, \"Material::Skin\", \"\" {\n"
                    .to_vec(),
                NESTED => HAT.as_bytes().to_vec(),
                RED => mat("{r: 1, g: 0, b: 0, a: 1}", None),
                SKIN => mat("{r: 1, g: 1, b: 1, a: 1}", Some(TEX)),
                PSD_MAT => mat("{r: 1, g: 1, b: 1, a: 1}", Some(PSD)),
                TEX => b"PNG".to_vec(),
                _ => continue,
            };
            let meta = (g == FBX).then(|| META.as_bytes().to_vec());
            out.insert(
                g.clone(),
                Parts {
                    asset: Some(asset),
                    meta,
                },
            );
        }
        Ok(out)
    }

    fn scene(text: &str) -> Scene {
        build(text, &files(), &mut fetch).unwrap().unwrap()
    }

    fn material_index(s: &Scene, color: [f32; 4]) -> usize {
        s.materials.iter().position(|m| m.color == color).unwrap()
    }

    #[test]
    fn 位置と基本の形とモデルのメッシュと材質() {
        // 親（位置 1,2,3）の下に、Unity の Cube（赤）と、fbx の中のメッシュ（fbx の中の材質 Skin）。
        // 表示しないものと、その子は出さない
        let text = format!(
            "--- !u!1 &1\nGameObject:\n  m_Component:\n  - component: {{fileID: 4}}\n  m_Name: Root\n  m_IsActive: 1\n\
             --- !u!4 &4\nTransform:\n  m_GameObject: {{fileID: 1}}\n  m_LocalRotation: {{x: 0, y: 0.7071068, z: 0, w: 0.7071068}}\n  m_LocalPosition: {{x: 1, y: 2, z: 3}}\n  m_LocalScale: {{x: 2, y: 2, z: 2}}\n  m_Father: {{fileID: 0}}\n\
             --- !u!1 &2\nGameObject:\n  m_Component:\n  - component: {{fileID: 5}}\n  - component: {{fileID: 33}}\n  - component: {{fileID: 23}}\n  m_Name: Box\n  m_IsActive: 1\n\
             --- !u!4 &5\nTransform:\n  m_GameObject: {{fileID: 2}}\n  m_Father: {{fileID: 4}}\n\
             --- !u!33 &33\nMeshFilter:\n  m_GameObject: {{fileID: 2}}\n  m_Mesh: {{fileID: 10202, guid: 0000000000000000e000000000000000, type: 0}}\n\
             --- !u!23 &23\nMeshRenderer:\n  m_GameObject: {{fileID: 2}}\n  m_Enabled: 1\n  m_Materials:\n  - {{fileID: 2100000, guid: {RED}, type: 2}}\n\
             --- !u!1 &3\nGameObject:\n  m_Component:\n  - component: {{fileID: 6}}\n  - component: {{fileID: 137}}\n  m_Name: Skin\n  m_IsActive: 1\n\
             --- !u!4 &6\nTransform:\n  m_GameObject: {{fileID: 3}}\n  m_Father: {{fileID: 4}}\n\
             --- !u!137 &137\nSkinnedMeshRenderer:\n  m_GameObject: {{fileID: 3}}\n  m_Enabled: 1\n  m_Materials:\n  - {{fileID: 2100000, guid: {FBX}, type: 3}}\n  - {{fileID: 0}}\n  m_Mesh: {{fileID: 4300000, guid: {FBX},\n    type: 3}}\n\
             --- !u!1 &7\nGameObject:\n  m_Component:\n  - component: {{fileID: 8}}\n  m_Name: Off\n  m_IsActive: 0\n\
             --- !u!4 &8\nTransform:\n  m_GameObject: {{fileID: 7}}\n  m_Father: {{fileID: 4}}\n\
             --- !u!1 &9\nGameObject:\n  m_Component:\n  - component: {{fileID: 10}}\n  - component: {{fileID: 34}}\n  m_Name: UnderOff\n  m_IsActive: 1\n\
             --- !u!4 &10\nTransform:\n  m_GameObject: {{fileID: 9}}\n  m_Father: {{fileID: 8}}\n\
             --- !u!33 &34\nMeshFilter:\n  m_GameObject: {{fileID: 9}}\n  m_Mesh: {{fileID: 10202, guid: 0000000000000000e000000000000000, type: 0}}\n"
        );
        assert_eq!(shapes(&text), 2);
        let s = scene(&text);
        assert_eq!(s.nodes.len(), 3);
        let root = &s.nodes[0];
        assert_eq!(root.parent, None);
        assert_eq!(root.local.position, [1.0, 2.0, 3.0]);
        assert_eq!(root.local.scale, [2.0; 3]);
        assert_eq!(s.nodes[1].parent, Some(0));
        let red = material_index(&s, [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(
            s.nodes[1].shape,
            Some(OutShape::Builtin {
                name: "cube",
                materials: vec![Some(red)]
            })
        );
        // メッシュの名前は .meta の表から。GameObject の名前も候補にする。
        // fbx の中の材質（Skin）は、同じ名前の .mat（Skin.mat）に差し替わる
        let skin = material_index(&s, [1.0; 4]);
        assert_eq!(
            s.nodes[2].shape,
            Some(OutShape::Mesh {
                asset: 0,
                names: vec!["Body".into(), "Skin".into()],
                materials: vec![Some(skin), None]
            })
        );
        assert_eq!(s.assets.len(), 1);
        assert!(!s.assets[0].use_file_scale);
        assert_eq!(s.assets[0].global_scale, 2.0);
        assert_eq!(s.assets[0].materials, [("Skin".to_owned(), skin)]);
        // テクスチャは png をそのまま
        assert_eq!(s.materials[skin].texture, Some(0));
        assert_eq!(
            s.textures,
            [OutTexture {
                mime: "image/png",
                bytes: b"PNG".to_vec()
            }]
        );
        assert_eq!((s.missing, s.missing_textures), (0, 0));
    }

    #[test]
    fn モデルの_prefab_と入れ子の_prefab() {
        // モデル（fbx）を置き、根元の位置と、中の Head の大きさと材質を変える。どのレンダラーか分からない差し替えもある。
        // Head の下に入れ子の Prefab（Hat.prefab）を足し、その位置を上書きする。パッケージに無い Prefab も1つ
        let text = format!(
            "--- !u!1001 &100\nPrefabInstance:\n  m_Modification:\n    m_TransformParent: {{fileID: 0}}\n    m_Modifications:\n\
             \x20   - target: {{fileID: 400000, guid: {FBX}, type: 3}}\n      propertyPath: m_LocalPosition.y\n      value: 1.5\n      objectReference: {{fileID: 0}}\n\
             \x20   - target: {{fileID: 400002, guid: {FBX}, type: 3}}\n      propertyPath: m_LocalScale.x\n      value: 3\n      objectReference: {{fileID: 0}}\n\
             \x20   - target: {{fileID: 999, guid: {FBX}, type: 3}}\n      propertyPath: m_LocalScale.x\n      value: 3\n      objectReference: {{fileID: 0}}\n\
             \x20   - target: {{fileID: 2300000, guid: {FBX}, type: 3}}\n      propertyPath: m_Materials.Array.data[1]\n      value: \n      objectReference: {{fileID: 2100000, guid: {RED},\n        type: 2}}\n\
             \x20   - target: {{fileID: -12345, guid: {FBX}, type: 3}}\n      propertyPath: m_Materials.Array.data[0]\n      value: \n      objectReference: {{fileID: 2100000, guid: {PSD_MAT}, type: 2}}\n\
             \x20   m_RemovedComponents: []\n  m_SourcePrefab: {{fileID: 100100000, guid: {FBX}, type: 3}}\n\
             --- !u!4 &200 stripped\nTransform:\n  m_CorrespondingSourceObject: {{fileID: 400002, guid: {FBX},\n    type: 3}}\n  m_PrefabInstance: {{fileID: 100}}\n\
             --- !u!1001 &300\nPrefabInstance:\n  m_Modification:\n    m_TransformParent: {{fileID: 200}}\n    m_Modifications:\n\
             \x20   - target: {{fileID: 4, guid: {NESTED}, type: 3}}\n      propertyPath: m_LocalPosition.x\n      value: 7\n      objectReference: {{fileID: 0}}\n\
             \x20   m_RemovedComponents: []\n  m_SourcePrefab: {{fileID: 100100000, guid: {NESTED}, type: 3}}\n\
             --- !u!1001 &400\nPrefabInstance:\n  m_Modification:\n    m_TransformParent: {{fileID: 0}}\n    m_Modifications: []\n  m_SourcePrefab: {{fileID: 100100000, guid: dddd0000000000000000000000000009, type: 3}}\n"
        );
        let s = scene(&text);
        let red = material_index(&s, [1.0, 0.0, 0.0, 1.0]);
        let paint = s
            .materials
            .iter()
            .position(|m| m.texture.is_none() && m.color == [1.0; 4])
            .unwrap();
        let model = &s.nodes[0];
        assert_eq!(model.local.position, [0.0, 1.5, 0.0]);
        assert_eq!(
            model.shape,
            Some(OutShape::Model {
                asset: 0,
                hidden: vec![],
                overrides: vec![("Head".into(), "m_LocalScale.x".into(), 3.0)],
                renderers: vec![("Head".into(), vec![None, Some(red)])],
                single: vec![Some(paint)],
            })
        );
        // 入れ子の Prefab は、モデルの Head の下。元の位置（y 5）に、上書き（x 7）を当てる
        let hat = s
            .nodes
            .iter()
            .find(|n| matches!(&n.shape, Some(OutShape::Builtin { name: "sphere", .. })))
            .unwrap();
        assert_eq!(hat.parent, Some(0));
        assert_eq!(hat.bone.as_deref(), Some("Head"));
        assert_eq!(hat.local.position, [7.0, 5.0, 0.0]);
        // パッケージに無いものは、空の場所として出し、数える。psd のテクスチャは読めない
        assert_eq!(s.missing, 1);
        assert_eq!(s.missing_textures, 1);
        assert_eq!(s.nodes.len(), 3);
    }

    #[test]
    fn モデルだけを置く() {
        let s = build_model(FBX, &files(), &mut fetch).unwrap();
        assert_eq!(s.nodes.len(), 1);
        assert!(matches!(
            s.nodes[0].shape,
            Some(OutShape::Model { asset: 0, .. })
        ));
        assert_eq!(s.assets[0].materials.len(), 1);
    }

    #[test]
    fn 入れ子の中の番号を組み合わせて上書きする() {
        // A.prefab の中に Hat.prefab の入れ子（番号 50）。外から Hat の中の Transform（4）を、組み合わせた番号で上書きする
        let a = format!(
            "--- !u!1001 &50\nPrefabInstance:\n  m_Modification:\n    m_TransformParent: {{fileID: 0}}\n    m_Modifications: []\n  m_SourcePrefab: {{fileID: 100100000, guid: {NESTED}, type: 3}}\n"
        );
        let outer = format!(
            "--- !u!1001 &900\nPrefabInstance:\n  m_Modification:\n    m_TransformParent: {{fileID: 0}}\n    m_Modifications:\n\
             \x20   - target: {{fileID: {}, guid: aaaa0000000000000000000000000003, type: 3}}\n      propertyPath: m_LocalScale.y\n      value: 4\n      objectReference: {{fileID: 0}}\n\
             \x20   - target: {{fileID: {}, guid: aaaa0000000000000000000000000003, type: 3}}\n      propertyPath: m_IsActive\n      value: 1\n      objectReference: {{fileID: 0}}\n\
             \x20   m_RemovedComponents: []\n  m_SourcePrefab: {{fileID: 100100000, guid: aaaa0000000000000000000000000003, type: 3}}\n",
            outer_id(50, 4),
            outer_id(50, 1)
        );
        let mut index = files();
        index
            .0
            .push(("aaaa0000000000000000000000000003", "A.prefab"));
        let mut fetch = |wants: &HashMap<String, u64>| -> Result<HashMap<String, Parts>> {
            let mut out = fetch(wants)?;
            if wants.contains_key("aaaa0000000000000000000000000003") {
                out.insert(
                    "aaaa0000000000000000000000000003".into(),
                    Parts {
                        asset: Some(a.clone().into_bytes()),
                        meta: None,
                    },
                );
            }
            Ok(out)
        };
        let s = build(&outer, &index, &mut fetch).unwrap().unwrap();
        assert_eq!(s.nodes.len(), 1);
        assert_eq!(s.nodes[0].local.scale, [1.0, 4.0, 1.0]);
        assert_eq!(s.nodes[0].local.position, [0.0, 5.0, 0.0]);
    }

    #[test]
    fn 輪になった入れ子でも止まる() {
        let text = format!(
            "--- !u!1001 &1\nPrefabInstance:\n  m_Modification:\n    m_TransformParent: {{fileID: 0}}\n    m_Modifications: []\n  m_SourcePrefab: {{fileID: 100100000, guid: {NESTED}, type: 3}}\n"
        );
        let index = Files(vec![(NESTED, "Loop.prefab")]);
        let body = text.clone();
        let mut fetch = |wants: &HashMap<String, u64>| -> Result<HashMap<String, Parts>> {
            Ok(wants
                .keys()
                .map(|g| {
                    (
                        g.clone(),
                        Parts {
                            asset: Some(body.clone().into_bytes()),
                            meta: None,
                        },
                    )
                })
                .collect())
        };
        let s = build(&text, &index, &mut fetch).unwrap().unwrap();
        assert!(s.nodes.len() <= MAX_DEPTH + 1);
    }

    #[test]
    fn 新しい形式の_meta_を読む() {
        let meta = "ModelImporter:\n  internalIDToNameTable:\n  - first:\n      1: 919132149155446097\n    second: //RootNode\n  - first:\n      43: -5495902117074765545\n    second: 'Body ''A'''\n  externalObjects:\n  - first:\n      type: UnityEngine:Material\n      assembly: UnityEngine.CoreModule\n      name: Cloth\n    second: {fileID: 2100000, guid: 1234abcd, type: 2}\n  - first:\n      type: UnityEngine:Texture2D\n      assembly: UnityEngine.CoreModule\n      name: Tex\n    second: {fileID: 2800000, guid: 9999, type: 3}\n  meshes:\n    globalScale: 1\n";
        let m = model_meta(meta);
        assert_eq!(
            m.names.get(&-5_495_902_117_074_765_545),
            Some(&(43, "Body 'A'".to_owned()))
        );
        assert_eq!(m.names.get(&919_132_149_155_446_097).map(|n| n.0), Some(1));
        assert_eq!(m.external, [("Cloth".to_owned(), "1234abcd".to_owned())]);
        assert!(m.use_file_scale);
        assert_eq!(
            model_meta("ModelImporter:\n  internalIDToNameTable: []\n")
                .names
                .len(),
            0
        );
    }

    #[test]
    fn 形が無ければ_0() {
        assert_eq!(shapes("hello"), 0);
        let only_script = "--- !u!1 &1\nGameObject:\n  m_Component:\n  - component: {fileID: 4}\n  m_Name: A\n--- !u!4 &4\nTransform:\n  m_GameObject: {fileID: 1}\n  m_Father: {fileID: 0}\n";
        assert_eq!(shapes(only_script), 0);
    }
}
