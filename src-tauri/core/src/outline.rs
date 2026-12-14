//! Unity のシーン・Prefab（テキスト形式の YAML）から、GameObject の親子とコンポーネントの一覧を作る。
//!
//! YAML を丸ごと解釈せず、Unity が書く決まった形の行だけを読む。
//! - `--- !u!<クラス番号> &<fileID>` で区切られた1つずつを「文書」とし、次の行の `GameObject:` などを型の名前とする
//! - 親子は Transform（RectTransform）の `m_Father` と `m_Children`、並びは `m_Children` の順
//! - 入れ子の Prefab（`PrefabInstance`、古い形式では `Prefab`）は、中を開かずに1行で出す。
//!   中の Transform を親にして足した GameObject や、足したコンポーネントは、その行の下・その行に付ける

use std::collections::{HashMap, HashSet};

/// 出す行の上限（これより先は出さない）
pub const MAX_ROWS: usize = 5000;

/// 1行（1つの GameObject か、入れ子の Prefab）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// 字下げの深さ（いちばん上が 0）
    pub depth: u32,
    pub name: String,
    /// コンポーネントの名前（Transform は除く。スクリプトはファイル名）
    pub components: Vec<String>,
    /// `m_IsActive` が 0 でない
    pub active: bool,
    /// 入れ子の Prefab の行
    pub prefab: bool,
    /// 入れ子の Prefab の元のファイル名。パッケージに無ければ None
    pub source: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outline {
    pub rows: Vec<Row>,
    /// [`MAX_ROWS`] で切った
    pub truncated: bool,
}

/// 1つの文書（`--- !u!` から次の `---` の前まで）
pub(crate) struct Doc<'a> {
    pub(crate) id: i64,
    pub(crate) stripped: bool,
    pub(crate) type_name: &'a str,
    pub(crate) lines: Vec<&'a str>,
}

impl<'a> Doc<'a> {
    /// いちばん上の段（字下げ2つ）の `key:` の行の番号と、`:` より後ろ
    pub(crate) fn find(&self, key: &str) -> Option<(usize, &'a str)> {
        self.lines.iter().enumerate().find_map(|(i, l)| {
            let v = l.strip_prefix("  ")?.strip_prefix(key)?.strip_prefix(':')?;
            Some((i, v.trim()))
        })
    }

    pub(crate) fn field(&self, key: &str) -> Option<&'a str> {
        self.find(key).map(|(_, v)| v)
    }

    /// 文字列の値（引用符を外し、複数行にまたがるものもつなぐ）
    pub(crate) fn string(&self, key: &str) -> Option<String> {
        let (i, v) = self.find(key)?;
        Some(scalar(&self.lines, i, v))
    }

    /// `key:` の下に並ぶ `- ...` の中身
    pub(crate) fn list(&self, key: &str) -> Vec<&'a str> {
        let Some((i, _)) = self.find(key) else {
            return Vec::new();
        };
        let mut items = Vec::new();
        for l in &self.lines[i + 1..] {
            if let Some(item) = l.strip_prefix("  - ") {
                items.push(item);
            } else if !l.starts_with("    ") {
                break;
            }
        }
        items
    }

    /// どの段かを問わず、最初の `key:` の値（`m_Modification` の下の `m_TransformParent` など）
    pub(crate) fn deep(&self, key: &str) -> Option<&'a str> {
        self.lines.iter().find_map(|l| {
            l.trim_start()
                .strip_prefix(key)?
                .strip_prefix(':')
                .map(str::trim)
        })
    }

    pub(crate) fn file_id(&self, key: &str) -> Option<i64> {
        self.field(key).and_then(file_id).filter(|&id| id != 0)
    }

    /// `{...}` の値。Unity が次の行へ折り返したものもつなぐ（`{fileID: 1, guid: ...,` ＋ `type: 3}`）
    pub(crate) fn flow(&self, key: &str) -> Option<String> {
        let (i, v) = self.find(key)?;
        let mut out = v.to_owned();
        for l in &self.lines[i + 1..] {
            if !out.starts_with('{') || out.contains('}') {
                break;
            }
            out.push(' ');
            out.push_str(l.trim());
        }
        Some(out)
    }
}

/// `--- !u!` の区切りで文書に分ける
pub(crate) fn documents(text: &str) -> Vec<Doc<'_>> {
    let mut docs = Vec::new();
    let mut current: Option<Doc> = None;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("--- !u!") {
            docs.extend(current.take());
            let mut parts = rest.split_whitespace();
            let _class = parts.next();
            current = parts
                .next()
                .and_then(|p| p.strip_prefix('&')?.parse().ok())
                .map(|id| Doc {
                    id,
                    stripped: parts.any(|p| p == "stripped"),
                    type_name: "",
                    lines: Vec::new(),
                });
            continue;
        }
        if let Some(doc) = current.as_mut() {
            if doc.type_name.is_empty() {
                doc.type_name = line.trim().trim_end_matches(':');
            } else {
                doc.lines.push(line);
            }
        }
    }
    docs.extend(current);
    docs
}

/// `{fileID: 123, guid: ..., type: 3}` の fileID
pub(crate) fn file_id(s: &str) -> Option<i64> {
    let rest = s.split_once("fileID:")?.1.trim_start();
    let end = rest
        .find(|c: char| !(c.is_ascii_digit() || c == '-'))
        .unwrap_or(rest.len());
    rest[..end].parse().ok()
}

/// `{fileID: 123, guid: abc, type: 3}` の guid
pub(crate) fn guid(s: &str) -> Option<&str> {
    let rest = s.split_once("guid:")?.1.trim_start();
    let end = rest
        .find(|c: char| !c.is_ascii_hexdigit())
        .unwrap_or(rest.len());
    (end > 0).then(|| &rest[..end])
}

/// `lines[i]` から始まる値 `first` を文字列にする。引用符の中が次の行に続いていれば、つなぐ
pub(crate) fn scalar(lines: &[&str], i: usize, first: &str) -> String {
    let mut raw = first.to_owned();
    if raw.starts_with('"') || raw.starts_with('\'') {
        for l in &lines[i + 1..] {
            if closed(&raw) {
                break;
            }
            // 折り返しは空白1つに。行末の `\` は、空白を入れずにつなぐ
            if raw.ends_with('\\') && raw.starts_with('"') {
                raw.pop();
            } else {
                raw.push(' ');
            }
            raw.push_str(l.trim());
        }
    }
    unquote(&raw)
}

/// 引用符が閉じているか
fn closed(raw: &str) -> bool {
    let mut chars = raw.chars();
    match chars.next() {
        Some('"') => {
            while let Some(c) = chars.next() {
                match c {
                    '\\' => {
                        chars.next();
                    }
                    '"' => return true,
                    _ => {}
                }
            }
            false
        }
        Some('\'') => {
            let mut chars = chars.peekable();
            while let Some(c) = chars.next() {
                if c == '\'' {
                    if chars.peek() == Some(&'\'') {
                        chars.next();
                    } else {
                        return true;
                    }
                }
            }
            false
        }
        _ => true,
    }
}

/// 引用符を外す。`"..."` の中の `キ` などを文字に戻す（Unity は日本語の名前をこの形で書く）
fn unquote(raw: &str) -> String {
    let raw = raw.trim();
    if let Some(s) = raw.strip_prefix('\'') {
        let s = s.strip_suffix('\'').unwrap_or(s);
        return s.replace("''", "'");
    }
    let Some(s) = raw.strip_prefix('"') else {
        return raw.to_owned();
    };
    let mut out = String::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => break,
            '\\' => match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some('0') => out.push('\0'),
                Some('x') => out.extend(hex(&mut chars, 2).and_then(char::from_u32)),
                Some('U') => out.extend(hex(&mut chars, 8).and_then(char::from_u32)),
                Some('u') => {
                    let Some(hi) = hex(&mut chars, 4) else {
                        continue;
                    };
                    if (0xD800..0xDC00).contains(&hi) {
                        // サロゲートの組（絵文字など）
                        let mut look = chars.clone();
                        if look.next() == Some('\\')
                            && look.next() == Some('u')
                            && let Some(lo) =
                                hex(&mut look, 4).filter(|lo| (0xDC00..0xE000).contains(lo))
                        {
                            chars = look;
                            out.extend(char::from_u32(
                                0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00),
                            ));
                            continue;
                        }
                        out.push('\u{FFFD}');
                    } else {
                        out.extend(char::from_u32(hi));
                    }
                }
                Some(other) => out.push(other),
                None => {}
            },
            c => out.push(c),
        }
    }
    out
}

fn hex(chars: &mut std::str::Chars<'_>, n: usize) -> Option<u32> {
    let s: String = chars.by_ref().take(n).collect();
    (s.len() == n)
        .then(|| u32::from_str_radix(&s, 16).ok())
        .flatten()
}

/// ファイル名から拡張子を除く
fn stem(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |(s, _)| s)
}

/// まとめる前の1つ
struct Node {
    name: String,
    components: Vec<String>,
    active: bool,
    prefab: bool,
    source: Option<String>,
    /// 親の Transform の fileID
    father: Option<i64>,
    /// 自分の Transform の fileID（入れ子の Prefab には無い）
    transform: Option<i64>,
}

/// シーン・Prefab の YAML から構成を作る。GameObject も入れ子の Prefab も無ければ None。
/// `name_of` は、GUID からパッケージの中のファイル名を引く（スクリプトや元の Prefab の名前に使う）
pub fn outline(text: &str, name_of: &dyn Fn(&str) -> Option<String>) -> Option<Outline> {
    let docs = documents(text);
    let by_id: HashMap<i64, &Doc> = docs.iter().map(|d| (d.id, d)).collect();
    let is_transform = |d: &Doc| matches!(d.type_name, "Transform" | "RectTransform");

    let mut nodes: Vec<Node> = Vec::new();
    // 文書の fileID → 行の番号（GameObject と、入れ子の Prefab）
    let mut node_of: HashMap<i64, usize> = HashMap::new();
    for doc in &docs {
        if doc.stripped {
            continue;
        }
        let node = match doc.type_name {
            "GameObject" => {
                let mut components = Vec::new();
                let mut transform = None;
                for item in doc.list("m_Component") {
                    let Some(c) = file_id(item).and_then(|id| by_id.get(&id)) else {
                        continue;
                    };
                    if is_transform(c) {
                        transform = Some(c.id);
                    }
                    components.extend(component_name(c, name_of));
                }
                Node {
                    name: doc.string("m_Name").unwrap_or_default(),
                    components,
                    active: doc.field("m_IsActive") != Some("0"),
                    prefab: false,
                    source: None,
                    father: transform
                        .and_then(|t| by_id.get(&t))
                        .and_then(|t| t.file_id("m_Father")),
                    transform,
                }
            }
            // 古い形式（2018.2 まで）の `Prefab` は、Prefab のファイルそのものを表すこともある
            "PrefabInstance" | "Prefab"
                if doc.field("m_IsPrefabParent") != Some("1")
                    && doc.field("m_IsPrefabAsset") != Some("1") =>
            {
                let source = doc
                    .field("m_SourcePrefab")
                    .or_else(|| doc.field("m_ParentPrefab"))
                    .and_then(guid)
                    .and_then(name_of);
                let (name, active) = modifications(doc);
                Node {
                    name: name
                        .or_else(|| source.as_deref().map(|s| stem(s).to_owned()))
                        .unwrap_or_else(|| "Prefab".to_owned()),
                    components: Vec::new(),
                    active,
                    prefab: true,
                    source,
                    father: doc
                        .deep("m_TransformParent")
                        .and_then(file_id)
                        .filter(|&id| id != 0),
                    transform: None,
                }
            }
            _ => continue,
        };
        node_of.insert(doc.id, nodes.len());
        nodes.push(node);
    }
    if nodes.is_empty() {
        return None;
    }

    // Transform の fileID → 行。入れ子の Prefab の中の Transform（stripped）は、その Prefab の行
    let instance_of = |d: &Doc| {
        d.file_id("m_PrefabInstance")
            .or_else(|| d.file_id("m_PrefabInternal"))
            .and_then(|id| node_of.get(&id).copied())
            .filter(|&n| nodes[n].prefab)
    };
    let mut by_transform: HashMap<i64, usize> = HashMap::new();
    for (i, n) in nodes.iter().enumerate() {
        if let Some(t) = n.transform {
            by_transform.insert(t, i);
        }
    }
    for doc in docs.iter().filter(|d| d.stripped && is_transform(d)) {
        if let Some(n) = instance_of(doc) {
            by_transform.insert(doc.id, n);
        }
    }
    let mut added: Vec<(usize, String)> = Vec::new();
    // 入れ子の Prefab の中の GameObject（stripped）に足したコンポーネントは、その Prefab の行に付ける
    let stripped_objects: HashMap<i64, usize> = docs
        .iter()
        .filter(|d| d.stripped && d.type_name == "GameObject")
        .filter_map(|d| Some((d.id, instance_of(d)?)))
        .collect();
    for doc in docs.iter().filter(|d| !d.stripped && !is_transform(d)) {
        if let Some(&n) = doc
            .file_id("m_GameObject")
            .and_then(|go| stripped_objects.get(&go))
        {
            added.extend(component_name(doc, name_of).map(|c| (n, c)));
        }
    }
    for (n, c) in added {
        nodes[n].components.push(c);
    }

    // 親子と並び
    let parent: Vec<Option<usize>> = nodes
        .iter()
        .enumerate()
        .map(|(i, n)| {
            n.father
                .and_then(|f| by_transform.get(&f).copied())
                .filter(|&p| p != i)
        })
        .collect();
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); nodes.len()];
    let mut roots = Vec::new();
    for (i, p) in parent.iter().enumerate() {
        match p {
            Some(p) => children[*p].push(i),
            None => roots.push(i),
        }
    }
    for (p, kids) in children.iter_mut().enumerate() {
        let order: Vec<i64> = nodes[p]
            .transform
            .and_then(|t| by_id.get(&t))
            .map(|t| {
                t.list("m_Children")
                    .into_iter()
                    .filter_map(file_id)
                    .collect()
            })
            .unwrap_or_default();
        kids.sort_by_key(|&k| {
            order
                .iter()
                .position(|id| by_transform.get(id) == Some(&k))
                .unwrap_or(usize::MAX)
        });
    }
    // いちばん上の並び：新しい形式は SceneRoots、古い形式は m_RootOrder
    let scene_roots: Vec<i64> = docs
        .iter()
        .find(|d| d.type_name == "SceneRoots")
        .map(|d| d.list("m_Roots").into_iter().filter_map(file_id).collect())
        .unwrap_or_default();
    roots.sort_by_key(|&r| {
        let listed = scene_roots
            .iter()
            .position(|id| by_transform.get(id) == Some(&r))
            .unwrap_or(usize::MAX);
        let order = nodes[r]
            .transform
            .and_then(|t| by_id.get(&t))
            .and_then(|t| t.field("m_RootOrder"))
            .and_then(|v| v.parse::<i64>().ok())
            .unwrap_or(i64::MAX);
        (listed, order)
    });

    // 上から順に行にする。親子が輪になっていて上からたどれないものは、あとで上の段に出す
    let mut rows = Vec::new();
    let mut seen = HashSet::new();
    let mut truncated = false;
    'all: for start in roots.iter().copied().chain(0..nodes.len()) {
        let mut stack = vec![(start, 0u32)];
        while let Some((i, depth)) = stack.pop() {
            if !seen.insert(i) {
                continue;
            }
            if rows.len() >= MAX_ROWS {
                truncated = true;
                break 'all;
            }
            let n = &nodes[i];
            rows.push(Row {
                depth,
                name: n.name.clone(),
                components: n.components.clone(),
                active: n.active,
                prefab: n.prefab,
                source: n.source.clone(),
            });
            stack.extend(children[i].iter().rev().map(|&c| (c, depth + 1)));
        }
    }
    Some(Outline { rows, truncated })
}

/// コンポーネントの名前。Transform は出さない。スクリプトは、パッケージにあればファイル名にする
fn component_name(doc: &Doc, name_of: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    match doc.type_name {
        "Transform" | "" => None,
        "MonoBehaviour" => Some(
            doc.field("m_Script")
                .and_then(guid)
                .and_then(name_of)
                .filter(|n| n.ends_with(".cs") || n.ends_with(".js"))
                .map_or_else(|| "MonoBehaviour".to_owned(), |n| stem(&n).to_owned()),
        ),
        other => Some(other.to_owned()),
    }
}

/// 入れ子の Prefab の上書きから、名前（`m_Name`）と、表示するか（`m_IsActive`）を読む。
/// どの GameObject への上書きかは元の Prefab を見ないと分からないので、最初のものを使う
fn modifications(doc: &Doc) -> (Option<String>, bool) {
    let mut name = None;
    let mut active = true;
    let mut active_seen = false;
    for (i, l) in doc.lines.iter().enumerate() {
        let Some(path) = l.trim_start().strip_prefix("propertyPath:") else {
            continue;
        };
        let path = path.trim();
        let wanted = match path {
            "m_Name" => name.is_none(),
            "m_IsActive" => !active_seen,
            _ => false,
        };
        if !wanted {
            continue;
        }
        let value = doc.lines[i + 1..]
            .iter()
            .enumerate()
            .take_while(|(_, l)| !l.trim_start().starts_with("- "))
            .find_map(|(j, l)| {
                let v = l.trim_start().strip_prefix("value:")?;
                Some(scalar(&doc.lines, i + 1 + j, v.trim()))
            });
        let Some(value) = value else {
            continue;
        };
        if path == "m_Name" {
            name = Some(value);
        } else {
            active_seen = true;
            active = value != "0";
        }
    }
    (name, active)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(guid: &str) -> Option<String> {
        match guid {
            "aaaa0000000000000000000000000001" => Some("Spinner.cs".into()),
            "bbbb0000000000000000000000000002" => Some("Chair.prefab".into()),
            "cccc0000000000000000000000000003" => Some("Plugin.dll".into()),
            _ => None,
        }
    }

    fn row(o: &Outline, name: &str) -> Row {
        o.rows.iter().find(|r| r.name == name).cloned().unwrap()
    }

    const PREFAB: &str = r#"%YAML 1.1
%TAG !u! tag:unity3d.com,2011:
--- !u!1 &100
GameObject:
  m_ObjectHideFlags: 0
  serializedVersion: 6
  m_Component:
  - component: {fileID: 400}
  - component: {fileID: 3300}
  - component: {fileID: 11400}
  m_Layer: 0
  m_Name: Root
  m_IsActive: 1
--- !u!4 &400
Transform:
  m_GameObject: {fileID: 100}
  m_Children:
  - {fileID: 402}
  - {fileID: 401}
  - {fileID: 900}
  m_Father: {fileID: 0}
--- !u!33 &3300
MeshFilter:
  m_GameObject: {fileID: 100}
--- !u!114 &11400
MonoBehaviour:
  m_GameObject: {fileID: 100}
  m_Enabled: 1
  m_Script: {fileID: 11500000, guid: aaaa0000000000000000000000000001, type: 3}
--- !u!1 &101
GameObject:
  m_Component:
  - component: {fileID: 401}
  - component: {fileID: 11401}
  m_Name: "キューブ"
  m_IsActive: 0
--- !u!4 &401
Transform:
  m_GameObject: {fileID: 101}
  m_Children: []
  m_Father: {fileID: 400}
--- !u!114 &11401
MonoBehaviour:
  m_GameObject: {fileID: 101}
  m_Script: {fileID: 1234, guid: cccc0000000000000000000000000003, type: 3}
--- !u!1 &102
GameObject:
  m_Component:
  - component: {fileID: 402}
  m_Name: 'It''s first'
  m_IsActive: 1
--- !u!224 &402
RectTransform:
  m_GameObject: {fileID: 102}
  m_Children: []
  m_Father: {fileID: 400}
--- !u!1001 &800
PrefabInstance:
  m_ObjectHideFlags: 0
  serializedVersion: 2
  m_Modification:
    serializedVersion: 3
    m_TransformParent: {fileID: 400}
    m_Modifications:
    - target: {fileID: 5, guid: bbbb0000000000000000000000000002, type: 3}
      propertyPath: m_LocalPosition.x
      value: 1
      objectReference: {fileID: 0}
    - target: {fileID: 6, guid: bbbb0000000000000000000000000002, type: 3}
      propertyPath: m_Name
      value: Chair (1)
      objectReference: {fileID: 0}
  m_SourcePrefab: {fileID: 100100000, guid: bbbb0000000000000000000000000002, type: 3}
--- !u!4 &900 stripped
Transform:
  m_CorrespondingSourceObject: {fileID: 5, guid: bbbb0000000000000000000000000002, type: 3}
  m_PrefabInstance: {fileID: 800}
  m_PrefabAsset: {fileID: 0}
--- !u!1 &901 stripped
GameObject:
  m_CorrespondingSourceObject: {fileID: 6, guid: bbbb0000000000000000000000000002, type: 3}
  m_PrefabInstance: {fileID: 800}
  m_PrefabAsset: {fileID: 0}
--- !u!65 &6500
BoxCollider:
  m_GameObject: {fileID: 901}
--- !u!1 &103
GameObject:
  m_Component:
  - component: {fileID: 403}
  m_Name: Cushion
  m_IsActive: 1
--- !u!4 &403
Transform:
  m_GameObject: {fileID: 103}
  m_Children: []
  m_Father: {fileID: 900}
"#;

    #[test]
    fn 親子とコンポーネントを読む() {
        let o = outline(PREFAB, &names).unwrap();
        let list: Vec<(u32, &str)> = o.rows.iter().map(|r| (r.depth, r.name.as_str())).collect();
        // m_Children の順（It's first → キューブ → 入れ子の Prefab）。Prefab の中に足したものはその下
        assert_eq!(
            list,
            [
                (0, "Root"),
                (1, "It's first"),
                (1, "キューブ"),
                (1, "Chair (1)"),
                (2, "Cushion")
            ]
        );
        assert!(!o.truncated);
        let root = row(&o, "Root");
        assert_eq!(root.components, ["MeshFilter", "Spinner"]);
        assert!(root.active && !root.prefab);
        // DLL の中のスクリプトは名前が分からない
        let cube = row(&o, "キューブ");
        assert_eq!(cube.components, ["MonoBehaviour"]);
        assert!(!cube.active);
        assert_eq!(row(&o, "It's first").components, ["RectTransform"]);
        let chair = row(&o, "Chair (1)");
        assert!(chair.prefab && chair.active);
        assert_eq!(chair.source.as_deref(), Some("Chair.prefab"));
        assert_eq!(chair.components, ["BoxCollider"]);
    }

    #[test]
    fn 古い形式とシーンの並び() {
        // 2018.2 までの形（コンポーネントは `- 4: {fileID}`、Prefab の文書はファイルそのもの）と m_RootOrder
        let text = r#"%YAML 1.1
--- !u!1 &1
GameObject:
  m_Component:
  - 4: {fileID: 4}
  - 23: {fileID: 23}
  m_Name: Second
  m_IsActive: 1
--- !u!4 &4
Transform:
  m_GameObject: {fileID: 1}
  m_Children: []
  m_Father: {fileID: 0}
  m_RootOrder: 1
--- !u!23 &23
MeshRenderer:
  m_GameObject: {fileID: 1}
--- !u!1 &2
GameObject:
  m_Component:
  - 4: {fileID: 5}
  m_Name: "First — a very long name that Unity\
    \ folds onto the next line"
--- !u!4 &5
Transform:
  m_GameObject: {fileID: 2}
  m_Father: {fileID: 0}
  m_RootOrder: 0
--- !u!1001 &100100000
Prefab:
  m_IsPrefabParent: 1
  m_RootGameObject: {fileID: 1}
"#;
        let o = outline(text, &names).unwrap();
        let list: Vec<&str> = o.rows.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(
            list,
            [
                "First — a very long name that Unity folds onto the next line",
                "Second"
            ]
        );
        assert_eq!(o.rows[1].components, ["MeshRenderer"]);
    }

    #[test]
    fn パッケージに無い_prefab_の_variant() {
        let text = "--- !u!1001 &1\nPrefabInstance:\n  m_Modification:\n    m_TransformParent: {fileID: 0}\n    m_Modifications: []\n  m_SourcePrefab: {fileID: 100100000, guid: dddd0000000000000000000000000004, type: 3}\n";
        let o = outline(text, &names).unwrap();
        assert_eq!(o.rows.len(), 1);
        assert_eq!(o.rows[0].name, "Prefab");
        assert!(o.rows[0].prefab && o.rows[0].source.is_none());
    }

    #[test]
    fn unity_の形でなければ作らない() {
        assert!(outline("hello\nworld\n", &names).is_none());
        // マテリアルなど、GameObject の無いもの
        assert!(outline("--- !u!21 &2100000\nMaterial:\n  m_Name: Mat\n", &names).is_none());
    }

    #[test]
    fn 輪になった親子でも止まる() {
        let text = "--- !u!1 &1\nGameObject:\n  m_Component:\n  - component: {fileID: 4}\n  m_Name: A\n--- !u!4 &4\nTransform:\n  m_GameObject: {fileID: 1}\n  m_Father: {fileID: 5}\n--- !u!1 &2\nGameObject:\n  m_Component:\n  - component: {fileID: 5}\n  m_Name: B\n--- !u!4 &5\nTransform:\n  m_GameObject: {fileID: 2}\n  m_Father: {fileID: 4}\n";
        // どちらも親がいるので、いちばん上が無い。たどれないものも1度ずつ出す
        let o = outline(text, &names).unwrap();
        let list: Vec<(u32, &str)> = o.rows.iter().map(|r| (r.depth, r.name.as_str())).collect();
        assert_eq!(list, [(0, "A"), (1, "B")]);
    }

    #[test]
    fn 文字列を戻す() {
        assert_eq!(unquote("plain"), "plain");
        assert_eq!(unquote("'a''b'"), "a'b");
        assert_eq!(unquote(r#""a\"b\\c""#), "a\"b\\c");
        assert_eq!(unquote(r#""😀""#), "😀");
        assert!(closed("'it''s'"));
        assert!(!closed("'it''s"));
        assert!(!closed(r#""a\""#));
    }
}
