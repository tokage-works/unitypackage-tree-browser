//! 選んだファイルの中身を、プレビュー向けに読む。
//!
//! 拡張子で読み方を決め（[`plan`]）、パッケージを頭から読んでそのファイルだけを取り出す（[`load`]）。
//! - 画像：png・jpg などはそのまま返す。tga は png に直す（大きければ縮める）
//! - シーン・Prefab：全体を読み、GameObject の親子とコンポーネントの一覧を作る（[`crate::outline`]）。テキストも返す
//! - それ以外：先頭を読み、テキストなら文字にして返す（UTF-8・UTF-16・Shift_JIS）。バイナリなら返さない
//! - 3D モデル（fbx・obj）：ここでは読まず、画面が描くときに [`read_model`] で中身を渡す
//! - 音声・動画など、テキストでないと分かっているものは読まない

use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::error::{Error, Result};
use crate::outline::{self, Outline};
use crate::reader::{self, Part, Source, map_read_error, split_member};
use crate::scene::{self, Parts};

/// そのまま見せる画像の大きさの上限
pub const IMAGE_LIMIT: u64 = 32 * 1024 * 1024;
/// 変換して見せる画像（tga）の大きさの上限
pub const DECODE_LIMIT: u64 = 64 * 1024 * 1024;
/// テキストとして読む量の上限（これより先は切る）
pub const TEXT_LIMIT: u64 = 512 * 1024;
/// 構成を読むシーン・Prefab の大きさの上限（超えたらテキストの先頭だけを見せる）
pub const OUTLINE_LIMIT: u64 = 32 * 1024 * 1024;
/// 画面で描く 3D モデルの大きさの上限
pub const MODEL_LIMIT: u64 = 64 * 1024 * 1024;
/// まとめて読むときの .meta の大きさの上限
const META_LIMIT: u64 = 4 * 1024 * 1024;
/// 変換した画像の長い辺の上限（超えたら縮める）
const MAX_SIDE: u32 = 2048;

/// 読み方
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Plan {
    /// WebView がそのまま描ける画像（MIME の型）
    Image(&'static str),
    /// png に直してから見せる画像（tga）
    Decode,
    /// 画面で描く 3D モデル（"fbx"・"obj"）
    Model(&'static str),
    /// シーン・Prefab。全体を読んで構成を作る
    Outline,
    /// 先頭を読んで、テキストかどうかを見る
    Sniff,
    /// 中を読まない
    Skip,
}

/// テキストではないと分かっている拡張子
const SKIP: &[&str] = &[
    // 3D モデル（まだ描けないもの）
    "blend",
    "max",
    "ma",
    "mb",
    "3ds",
    "c4d",
    "vrm",
    "glb", // 音声
    "wav",
    "mp3",
    "ogg",
    "aif",
    "aiff",
    "flac",
    "m4a",
    "mod",
    "it",
    "s3m",
    "xm", // 動画
    "mp4",
    "mov",
    "webm",
    "avi",
    "wmv",
    "m4v", // 画像（まだ変換できないもの）
    "psd",
    "psb",
    "exr",
    "hdr",
    "tif",
    "tiff",
    "dds",
    "ktx",
    "ktx2",
    "astc",
    "pvr", // プログラム
    "dll",
    "so",
    "dylib",
    "a",
    "lib",
    "pdb",
    "exe",
    "jar",
    "aar",
    "bundle", // 固めたもの
    "zip",
    "7z",
    "rar",
    "gz",
    "unitypackage", // フォント・そのほか
    "ttf",
    "otf",
    "ttc",
    "woff",
    "woff2",
    "bytes",
    "pdf",
];

pub fn plan(name: &str) -> Plan {
    let ext = name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "png" => Plan::Image("image/png"),
        "jpg" | "jpeg" => Plan::Image("image/jpeg"),
        "gif" => Plan::Image("image/gif"),
        "bmp" => Plan::Image("image/bmp"),
        "webp" => Plan::Image("image/webp"),
        "ico" => Plan::Image("image/x-icon"),
        "svg" => Plan::Image("image/svg+xml"),
        "tga" => Plan::Decode,
        "prefab" | "unity" => Plan::Outline,
        "fbx" => Plan::Model("fbx"),
        "obj" => Plan::Model("obj"),
        e if SKIP.contains(&e) => Plan::Skip,
        _ => Plan::Sniff,
    }
}

/// 読んだ結果
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Content {
    Image {
        mime: &'static str,
        bytes: Vec<u8>,
        /// 元の画像の幅と高さ（分からなければ None）
        size: Option<(u32, u32)>,
    },
    Text {
        text: String,
        /// 先頭だけを読んだ
        truncated: bool,
    },
    /// シーン・Prefab の構成と、テキスト（先頭の [`TEXT_LIMIT`] まで）
    Outline {
        outline: Outline,
        text: String,
        /// テキストを先頭で切った
        truncated: bool,
        /// 3D で見せる形を持つものの数（[`scene::shapes`]）。0 なら 3D では見せない
        shapes: usize,
    },
    /// 画面で描く 3D モデル。中身は [`read_model`] で読む
    Model { format: &'static str },
    /// テキストではなかった
    Binary,
    /// 上限より大きいので読んでいない
    TooLarge { limit: u64 },
    /// 中を読まない種類
    Unsupported,
    /// 画像として読めなかった
    Broken,
    /// パッケージの中に見つからなかった
    Missing,
}

/// `guid` のファイル（`asset`）の先頭 `limit` バイトを読む。見つからなければ None。
/// 2つ目は、`limit` で切ったか
pub fn read_asset(
    src: Source,
    guid: &str,
    limit: u64,
    cancel: &AtomicBool,
) -> Result<Option<(Vec<u8>, bool)>> {
    if src.raw {
        return match src.position(guid, Part::Asset) {
            Some((at, size)) => Ok(Some((
                reader::read_at(src.file, at, size, limit)?,
                size > limit,
            ))),
            None => Ok(None),
        };
    }
    let reader::Opened { mut archive, .. } = reader::open(src.file)?;
    let entries = archive.entries().map_err(map_read_error)?;
    for entry in entries {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        let entry = entry.map_err(map_read_error)?;
        if !entry.header().entry_type().is_file() {
            continue;
        }
        match split_member(&entry.path_bytes()) {
            Some((g, Part::Asset)) if g == guid => {}
            _ => continue,
        }
        let size = entry.size();
        let mut bytes = Vec::with_capacity(size.min(limit) as usize);
        entry
            .take(limit)
            .read_to_end(&mut bytes)
            .map_err(map_read_error)?;
        return Ok(Some((bytes, size > limit)));
    }
    Ok(None)
}

/// `wants`（GUID → 中身を読む上限）のファイルと .meta を、1回通して読む。上限を超えるものは読まない
pub fn read_parts(
    src: Source,
    wants: &HashMap<String, u64>,
    cancel: &AtomicBool,
) -> Result<HashMap<String, Parts>> {
    let mut out: HashMap<String, Parts> = HashMap::new();
    if wants.is_empty() {
        return Ok(out);
    }
    if src.raw {
        for (g, &limit) in wants {
            if cancel.load(Ordering::Relaxed) {
                return Err(Error::Cancelled);
            }
            for (part, limit) in [(Part::Asset, limit), (Part::Meta, META_LIMIT)] {
                let Some((at, size)) = src.position(g, part) else {
                    continue;
                };
                if size > limit {
                    continue;
                }
                let bytes = reader::read_at(src.file, at, size, limit)?;
                let p = out.entry(g.clone()).or_default();
                if part == Part::Asset {
                    p.asset = Some(bytes);
                } else {
                    p.meta = Some(bytes);
                }
            }
        }
        return Ok(out);
    }
    let reader::Opened { mut archive, .. } = reader::open(src.file)?;
    for entry in archive.entries().map_err(map_read_error)? {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        let entry = entry.map_err(map_read_error)?;
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let Some((g, part)) = split_member(&entry.path_bytes()) else {
            continue;
        };
        let Some(&limit) = wants.get(&g) else {
            continue;
        };
        let limit = match part {
            Part::Asset => limit,
            Part::Meta => META_LIMIT,
            _ => continue,
        };
        if entry.size() > limit {
            continue;
        }
        let mut bytes = Vec::with_capacity(entry.size() as usize);
        entry
            .take(limit)
            .read_to_end(&mut bytes)
            .map_err(map_read_error)?;
        let p = out.entry(g).or_default();
        if part == Part::Asset {
            p.asset = Some(bytes);
        } else {
            p.meta = Some(bytes);
        }
    }
    Ok(out)
}

/// 先頭を読む方法：上限を受け、先頭のバイト列と「上限で切ったか」を返す。見つからなければ None
pub type ReadHead<'a> = &'a mut dyn FnMut(u64) -> Result<Option<(Vec<u8>, bool)>>;

/// パッケージ `src` の中の `guid` のファイル（名前 `name`、大きさ `size`）を、プレビュー向けに読む。
/// `name_of` は、GUID からパッケージの中のファイル名を引く（シーン・Prefab の中のスクリプトの名前に使う）
pub fn load(
    src: Source,
    guid: &str,
    name: &str,
    size: u64,
    cancel: &AtomicBool,
    name_of: &dyn Fn(&str) -> Option<String>,
) -> Result<Content> {
    load_with(
        &mut |limit| read_asset(src, guid, limit, cancel),
        name,
        size,
        Some(name_of),
    )
}

/// zip の項目など、パッケージの外のファイルをプレビュー向けに読む。
/// 画像とテキストだけを読み、シーン・Prefab の構成や 3D モデルは扱わない
pub fn load_plain(read: ReadHead, name: &str, size: u64) -> Result<Content> {
    load_with(read, name, size, None)
}

/// GUID からパッケージの中のパスを引く
type NameOf<'a> = &'a dyn Fn(&str) -> Option<String>;

/// `name_of` が None なら、構成と 3D を扱わない（テキストとして読む）
fn load_with(read: ReadHead, name: &str, size: u64, name_of: Option<NameOf>) -> Result<Content> {
    let sniff = |read: ReadHead| -> Result<Content> {
        let Some((bytes, truncated)) = read(TEXT_LIMIT)? else {
            return Ok(Content::Missing);
        };
        Ok(decode_text(&bytes, truncated)
            .map_or(Content::Binary, |text| Content::Text { text, truncated }))
    };
    match (plan(name), name_of) {
        (Plan::Outline, Some(name_of)) if size <= OUTLINE_LIMIT => {
            let Some((bytes, _)) = read(OUTLINE_LIMIT)? else {
                return Ok(Content::Missing);
            };
            let Some(text) = decode_text(&bytes, false) else {
                return Ok(Content::Binary);
            };
            drop(bytes);
            let outline = outline::outline(&text, name_of);
            let shapes = scene::shapes(&text);
            let (text, truncated) = head(text, TEXT_LIMIT as usize);
            Ok(match outline {
                Some(outline) => Content::Outline {
                    outline,
                    text,
                    truncated,
                    shapes,
                },
                None => Content::Text { text, truncated },
            })
        }
        (Plan::Outline, _) => sniff(read),
        (Plan::Model(_), None) => Ok(Content::Unsupported),
        (Plan::Model(_), Some(_)) if size > MODEL_LIMIT => {
            Ok(Content::TooLarge { limit: MODEL_LIMIT })
        }
        (Plan::Model(format), Some(_)) => Ok(Content::Model { format }),
        (Plan::Skip, _) => Ok(Content::Unsupported),
        (Plan::Image(mime), _) => {
            if size > IMAGE_LIMIT {
                return Ok(Content::TooLarge { limit: IMAGE_LIMIT });
            }
            let Some((bytes, _)) = read(IMAGE_LIMIT)? else {
                return Ok(Content::Missing);
            };
            let size = imagesize::blob_size(&bytes)
                .ok()
                .and_then(|s| Some((u32::try_from(s.width).ok()?, u32::try_from(s.height).ok()?)));
            Ok(Content::Image { mime, bytes, size })
        }
        (Plan::Decode, _) => {
            if size > DECODE_LIMIT {
                return Ok(Content::TooLarge {
                    limit: DECODE_LIMIT,
                });
            }
            let Some((bytes, _)) = read(DECODE_LIMIT)? else {
                return Ok(Content::Missing);
            };
            Ok(
                tga_to_png(&bytes).map_or(Content::Broken, |(png, w, h)| Content::Image {
                    mime: "image/png",
                    bytes: png,
                    size: Some((w, h)),
                }),
            )
        }
        (Plan::Sniff, _) => sniff(read),
    }
}

/// 3D モデルの中身を読む（[`MODEL_LIMIT`] まで）。見つからなければ None
pub fn read_model(src: Source, guid: &str, cancel: &AtomicBool) -> Result<Option<Vec<u8>>> {
    Ok(read_asset(src, guid, MODEL_LIMIT, cancel)?.map(|(bytes, _)| bytes))
}
/// 先頭の `limit` バイトまでにする（文字の途中では切らない）。2つ目は、切ったか
fn head(mut text: String, limit: usize) -> (String, bool) {
    if text.len() <= limit {
        return (text, false);
    }
    let mut end = limit;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text.truncate(end);
    (text, true)
}

/// tga を png に直す。長い辺が [`MAX_SIDE`] を超えたら縮める。元の幅と高さも返す
pub(crate) fn tga_to_png(bytes: &[u8]) -> Option<(Vec<u8>, u32, u32)> {
    let mut reader = image::ImageReader::with_format(Cursor::new(bytes), image::ImageFormat::Tga);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    limits.max_alloc = Some(512 * 1024 * 1024);
    reader.limits(limits);
    let img = reader.decode().ok()?;
    let (w, h) = (img.width(), img.height());
    let img = if w > MAX_SIDE || h > MAX_SIDE {
        img.thumbnail(MAX_SIDE, MAX_SIDE)
    } else {
        img
    };
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some((out.into_inner(), w, h))
}

/// テキストなら文字に直す。バイナリらしければ None。
/// `truncated` なら、末尾で文字の途中が切れていてもよい
pub fn decode_text(bytes: &[u8], truncated: bool) -> Option<String> {
    let text = if let Some((enc, bom)) = encoding_rs::Encoding::for_bom(bytes) {
        // BOM 付き（UTF-8・UTF-16）
        let (text, errors) = enc.decode_without_bom_handling(&bytes[bom..]);
        if errors && !truncated {
            return None;
        }
        text.trim_end_matches('\u{FFFD}').to_owned()
    } else {
        if bytes[..bytes.len().min(8192)].contains(&0) {
            return None;
        }
        match std::str::from_utf8(bytes) {
            Ok(s) => s.to_owned(),
            Err(e) if truncated && e.error_len().is_none() => {
                String::from_utf8_lossy(&bytes[..e.valid_up_to()]).into_owned()
            }
            // UTF-8 でなければ Shift_JIS（日本の作者の readme など）。末尾の1バイトが切れていることがある
            Err(_) => shift_jis(bytes).or_else(|| {
                truncated
                    .then(|| shift_jis(&bytes[..bytes.len() - 1]))
                    .flatten()
            })?,
        }
    };
    // 制御文字が多ければ、文字として読めてもバイナリとみなす
    let controls = text
        .chars()
        .filter(|&c| c.is_control() && !matches!(c, '\t' | '\n' | '\r' | '\u{0c}' | '\u{1b}'))
        .count();
    if controls * 100 > text.chars().count().max(1) {
        return None;
    }
    Some(text)
}

fn shift_jis(bytes: &[u8]) -> Option<String> {
    encoding_rs::SHIFT_JIS
        .decode_without_bom_handling_and_without_replacement(bytes)
        .map(|s| s.into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 拡張子で読み方を決める() {
        assert_eq!(plan("Face.PNG"), Plan::Image("image/png"));
        assert_eq!(plan("a.jpeg"), Plan::Image("image/jpeg"));
        assert_eq!(plan("tex.tga"), Plan::Decode);
        assert_eq!(plan("body.FBX"), Plan::Model("fbx"));
        assert_eq!(plan("prop.obj"), Plan::Model("obj"));
        assert_eq!(plan("scene.blend"), Plan::Skip);
        assert_eq!(plan("voice.wav"), Plan::Skip);
        assert_eq!(plan("Script.cs"), Plan::Sniff);
        assert_eq!(plan("Material.mat"), Plan::Sniff);
        assert_eq!(plan("Chair.prefab"), Plan::Outline);
        assert_eq!(plan("Main.unity"), Plan::Outline);
        assert_eq!(plan("LICENSE"), Plan::Sniff);
    }

    #[test]
    fn テキストを読む() {
        assert_eq!(decode_text(b"hello\n", false).as_deref(), Some("hello\n"));
        // BOM 付き UTF-8
        assert_eq!(
            decode_text(b"\xEF\xBB\xBFabc", false).as_deref(),
            Some("abc")
        );
        // UTF-16LE（BOM 付き）
        assert_eq!(decode_text(b"\xFF\xFEa\0b\0", false).as_deref(), Some("ab"));
        // Shift_JIS の「日本」
        assert_eq!(
            decode_text(b"\x93\xfa\x96\x7b", false).as_deref(),
            Some("日本")
        );
    }

    #[test]
    fn 切った末尾の文字の欠けは捨てる() {
        // 「あ」は E3 81 82。最後の1バイトが切れている
        assert_eq!(decode_text(b"ab\xE3\x81", true).as_deref(), Some("ab"));
    }

    #[test]
    fn 文字の途中では切らない() {
        assert_eq!(head("あい".into(), 4), ("あ".to_owned(), true));
        assert_eq!(head("あい".into(), 6), ("あい".to_owned(), false));
    }

    #[test]
    fn バイナリはテキストにしない() {
        assert_eq!(decode_text(b"Kaydara FBX Binary  \0\x1a\0", false), None);
        assert_eq!(decode_text(b"\x01\x02\x03\x04\x05abc", false), None);
    }

    #[test]
    fn tga_を_png_に直す() {
        // 2x1 の 24bit 非圧縮 tga（青・赤）
        let mut tga = vec![0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0, 1, 0, 24, 0];
        tga.extend_from_slice(&[255, 0, 0, 0, 0, 255]);
        let (png, w, h) = tga_to_png(&tga).unwrap();
        assert_eq!((w, h), (2, 1));
        assert!(png.starts_with(b"\x89PNG"));
        assert!(tga_to_png(b"not a tga").is_none());
    }
}
