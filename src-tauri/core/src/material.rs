//! 3D の表示に使う色を読む。Unity のマテリアル（.mat）の色・メインのテクスチャ・透け方と、
//! fbx・obj の中の材質の名前（同じ名前の .mat を探すため）。
//!
//! 陰影の付け方（シェーダー）は再現しない。lilToon・Poiyomi・Standard・URP の、よく使われるプロパティの名前だけを見る。

use std::collections::HashMap;

use crate::outline::guid;
use crate::scene::vector;

/// 描く面（Unity の `_Cull`。無ければ Standard と同じく表だけ）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Front,
    Back,
    Double,
}

/// 透け方
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Alpha {
    Opaque,
    /// 一定より薄いところを切り抜く
    Cutout,
    /// 半透明
    Blend,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Material {
    /// 色（sRGB、r g b a）
    pub color: [f32; 4],
    /// メインのテクスチャの GUID
    pub texture: Option<String>,
    /// テクスチャの繰り返し（x y）とずらし（x y）
    pub tiling: [f32; 4],
    pub alpha: Alpha,
    /// 切り抜くときの境目
    pub cutoff: f32,
    pub side: Side,
}

const COLOR_KEYS: [&str; 3] = ["_Color", "_BaseColor", "_MainColor"];
const TEXTURE_KEYS: [&str; 4] = ["_MainTex", "_BaseMap", "_BaseColorMap", "_MainTexture"];

/// .mat を読む。マテリアルでなければ None
pub fn parse(text: &str) -> Option<Material> {
    if !text.lines().any(|l| l.trim_end() == "Material:") {
        return None;
    }
    let mut colors: HashMap<&str, [f32; 4]> = HashMap::new();
    let mut textures: HashMap<&str, (Option<String>, [f32; 4])> = HashMap::new();
    let mut floats: HashMap<&str, f32> = HashMap::new();
    let mut queue: Option<i64> = None;
    let mut section = "";
    let mut current: Option<&str> = None;
    for l in text.lines() {
        let t = l.trim_start();
        if l.len() - t.len() <= 4 && !t.starts_with("- ") {
            section = t.split(':').next().unwrap_or("");
            current = None;
            if let Some(q) = t.strip_prefix("m_CustomRenderQueue:") {
                queue = q.trim().parse().ok();
            }
            continue;
        }
        // 新しい形は `- _Color: {r: 1, ...}`、古い形は `- first:` ＋ `name: _Color` ＋ `second: {r: 1, ...}`
        let (key, value) = if let Some(rest) = t.strip_prefix("- ") {
            match rest.split_once(':') {
                Some(("first", _)) => {
                    current = None;
                    continue;
                }
                Some((k, v)) => {
                    current = Some(k.trim());
                    (current, v.trim())
                }
                None => continue,
            }
        } else if let Some(name) = t.strip_prefix("name:") {
            current = Some(name.trim());
            continue;
        } else if let Some(v) = t.strip_prefix("second:") {
            (current, v.trim())
        } else {
            (current, t)
        };
        let Some(key) = key else {
            continue;
        };
        match section {
            "m_Colors" if !value.is_empty() => {
                colors.insert(key, vector(Some(value), ["r", "g", "b", "a"], [1.0; 4]));
            }
            "m_Floats" => {
                if let Ok(v) = value.parse::<f32>() {
                    floats.insert(key, v);
                }
            }
            "m_TexEnvs" => {
                let entry = textures.entry(key).or_insert((None, [1.0, 1.0, 0.0, 0.0]));
                if let Some(v) = value.strip_prefix("m_Texture:") {
                    entry.0 = guid(v)
                        .filter(|_| !v.contains("fileID: 0,") && !v.contains("fileID: 0}"))
                        .map(str::to_owned);
                } else if let Some(v) = value.strip_prefix("m_Scale:") {
                    let s = vector(Some(v.trim()), ["x", "y"], [1.0, 1.0]);
                    entry.1[0] = s[0];
                    entry.1[1] = s[1];
                } else if let Some(v) = value.strip_prefix("m_Offset:") {
                    let o = vector(Some(v.trim()), ["x", "y"], [0.0, 0.0]);
                    entry.1[2] = o[0];
                    entry.1[3] = o[1];
                }
            }
            _ => {}
        }
    }
    let color = COLOR_KEYS
        .iter()
        .find_map(|k| colors.get(k).copied())
        .unwrap_or([1.0; 4]);
    let (texture, tiling) = TEXTURE_KEYS
        .iter()
        .find_map(|k| textures.get(k).filter(|t| t.0.is_some()).cloned())
        .unwrap_or((None, [1.0, 1.0, 0.0, 0.0]));
    let alpha = if text.contains("_ALPHABLEND_ON") || text.contains("_ALPHAPREMULTIPLY_ON") {
        Alpha::Blend
    } else if text.contains("_ALPHATEST_ON") {
        Alpha::Cutout
    } else {
        match queue {
            Some(q) if q >= 3000 => Alpha::Blend,
            Some(q) if q >= 2450 => Alpha::Cutout,
            _ => Alpha::Opaque,
        }
    };
    Some(Material {
        color,
        texture,
        tiling,
        alpha,
        cutoff: floats
            .get("_Cutoff")
            .copied()
            .unwrap_or(0.5)
            .clamp(0.0, 1.0),
        // 0 は両面、1 は裏だけ、2 は表だけ（UnityEngine.Rendering.CullMode）
        side: match floats.get("_Cull").map(|v| v.round() as i32) {
            Some(0) => Side::Double,
            Some(1) => Side::Back,
            _ => Side::Front,
        },
    })
}

/// fbx・obj の中の材質の名前（出てきた順、重なりなし）
pub fn model_names(format: &str, bytes: &[u8]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut add = |name: String| {
        if !name.is_empty() && !out.contains(&name) {
            out.push(name);
        }
    };
    if format == "obj" {
        for l in String::from_utf8_lossy(bytes).lines() {
            if let Some(n) = l.trim_start().strip_prefix("usemtl ") {
                add(n.trim().to_owned());
            }
        }
    } else if bytes.starts_with(b"Kaydara FBX Binary") {
        // 名前は `S` ＋ 長さ（u32）＋ `名前\0\x01Material` の文字列
        const TAIL: &[u8] = b"\x00\x01Material";
        let mut from = 0;
        while let Some(p) = find(&bytes[from..], TAIL).map(|p| p + from) {
            from = p + TAIL.len();
            let end = p + TAIL.len();
            for q in p.saturating_sub(1024)..p.saturating_sub(4) {
                if bytes[q] != b'S' {
                    continue;
                }
                let len =
                    u32::from_le_bytes([bytes[q + 1], bytes[q + 2], bytes[q + 3], bytes[q + 4]])
                        as usize;
                if q + 5 + len == end {
                    add(String::from_utf8_lossy(&bytes[q + 5..p]).into_owned());
                    break;
                }
            }
        }
    } else {
        // テキストの fbx：`Material: 123, "Material::名前", "" {`
        let text = String::from_utf8_lossy(bytes);
        for part in text.split("\"Material::").skip(1) {
            if let Some((name, _)) = part.split_once('"') {
                add(name.to_owned());
            }
        }
    }
    out
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 新しい形の_mat() {
        let text = "%YAML 1.1\n--- !u!21 &2100000\nMaterial:\n  m_Name: Body\n  m_Shader: {fileID: 4800000, guid: 1111, type: 3}\n  m_ValidKeywords:\n  - _ALPHATEST_ON\n  m_CustomRenderQueue: -1\n  m_SavedProperties:\n    serializedVersion: 3\n    m_TexEnvs:\n    - _BumpMap:\n        m_Texture: {fileID: 0}\n        m_Scale: {x: 1, y: 1}\n        m_Offset: {x: 0, y: 0}\n    - _MainTex:\n        m_Texture: {fileID: 2800000, guid: abcd0000000000000000000000000001, type: 3}\n        m_Scale: {x: 2, y: 3}\n        m_Offset: {x: 0.5, y: 0}\n    m_Ints: []\n    m_Floats:\n    - _Cull: 0\n    - _Cutoff: 0.25\n    m_Colors:\n    - _Color: {r: 1, g: 0.5, b: 0.25, a: 1}\n    - _EmissionColor: {r: 0, g: 0, b: 0, a: 1}\n  m_BuildTextureStacks: []\n";
        let m = parse(text).unwrap();
        assert_eq!(m.color, [1.0, 0.5, 0.25, 1.0]);
        assert_eq!(
            m.texture.as_deref(),
            Some("abcd0000000000000000000000000001")
        );
        assert_eq!(m.tiling, [2.0, 3.0, 0.5, 0.0]);
        assert_eq!(m.alpha, Alpha::Cutout);
        assert_eq!(m.cutoff, 0.25);
        assert_eq!(m.side, Side::Double);
    }

    #[test]
    fn 古い形の_mat_と_urp() {
        let text = "--- !u!21 &2100000\nMaterial:\n  m_CustomRenderQueue: 3000\n  m_SavedProperties:\n    m_TexEnvs:\n    - first:\n        name: _BaseMap\n      second:\n        m_Texture: {fileID: 2800000, guid: beef, type: 3}\n        m_Scale: {x: 1, y: 1}\n        m_Offset: {x: 0, y: 0}\n    m_Colors:\n    - first:\n        name: _BaseColor\n      second: {r: 0, g: 1, b: 0, a: 0.5}\n";
        let m = parse(text).unwrap();
        assert_eq!(m.color, [0.0, 1.0, 0.0, 0.5]);
        assert_eq!(m.texture.as_deref(), Some("beef"));
        assert_eq!(m.alpha, Alpha::Blend);
        // テクスチャも色も無ければ白
        let plain = parse("--- !u!21 &2100000\nMaterial:\n  m_Name: A\n").unwrap();
        assert_eq!(
            (plain.color, plain.texture, plain.alpha, plain.side),
            ([1.0; 4], None, Alpha::Opaque, Side::Front)
        );
        assert!(parse("--- !u!1 &1\nGameObject:\n").is_none());
    }

    #[test]
    fn モデルの中の材質の名前() {
        let ascii = b"; FBX 7.4.0 project file\nObjects:  {\n\tMaterial: 1, \"Material::Skin\", \"\" {\n\t}\n\tMaterial: 2, \"Material::Cloth\", \"\" {\n\t}\n}\n";
        assert_eq!(model_names("fbx", ascii), ["Skin", "Cloth"]);
        let mut bin = b"Kaydara FBX Binary  \x00\x1a\x00".to_vec();
        let name = b"Hair\x00\x01Material";
        bin.extend_from_slice(b"xxS");
        bin.extend_from_slice(&(name.len() as u32).to_le_bytes());
        bin.extend_from_slice(name);
        bin.extend_from_slice(b"S\x08\x00\x00\x00Material");
        assert_eq!(model_names("fbx", &bin), ["Hair"]);
        assert_eq!(
            model_names(
                "obj",
                b"o A\nusemtl Red\nf 1 2 3\nusemtl Red\nusemtl Blue\n"
            ),
            ["Red", "Blue"]
        );
    }
}
