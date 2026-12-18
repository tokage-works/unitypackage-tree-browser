//! 時間を測るための、合成の unitypackage を作る（中身は乱数なので圧縮が効かない）。
//! プレビューの確認用に、最後のフォルダに readme.txt・Chair.prefab・Spinner.cs・Cube.obj・Cube.fbx・Wood.mat・Blue.mat・Checker.tga を入れる。
//!   cargo run --release -p uptb-core --example make_sample -- <出力先> <大きさ MB> [ファイル数]

use std::fs::File;
use std::io::{BufWriter, Write};

use flate2::Compression;
use flate2::write::GzEncoder;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(out), Some(mb)) = (
        args.first(),
        args.get(1).and_then(|s| s.parse::<u64>().ok()),
    ) else {
        eprintln!("使い方: make_sample <出力先> <大きさ MB> [ファイル数]");
        std::process::exit(2);
    };
    let count: u64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(2000);
    let per_file = mb * 1024 * 1024 / count;

    let file = BufWriter::new(File::create(out).expect("出力先を作れません"));
    let gz = GzEncoder::new(file, Compression::default());
    let mut b = tar::Builder::new(gz);
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let mut buf = vec![0u8; per_file as usize];
    let add = |b: &mut tar::Builder<_>, name: String, data: &[u8]| {
        let mut h = tar::Header::new_gnu();
        h.set_size(data.len() as u64);
        h.set_mode(0o644);
        h.set_mtime(1_700_000_000);
        h.set_cksum();
        b.append_data(&mut h, name, data).unwrap();
    };
    let folders = 20;
    for f in 0..folders {
        let guid = format!("{:032x}", f + 1);
        add(
            &mut b,
            format!("{guid}/asset.meta"),
            b"fileFormatVersion: 2\n",
        );
        add(
            &mut b,
            format!("{guid}/pathname"),
            format!("Assets/Sample/Folder{f:02}").as_bytes(),
        );
    }
    for i in 0..count {
        for chunk in buf.chunks_mut(8) {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let bytes = seed.to_le_bytes();
            chunk.copy_from_slice(&bytes[..chunk.len()]);
        }
        let guid = format!("{:032x}", 0x1000 + i);
        add(&mut b, format!("{guid}/asset"), &buf);
        add(
            &mut b,
            format!("{guid}/asset.meta"),
            b"fileFormatVersion: 2\n",
        );
        let path = format!(
            "Assets/Sample/Folder{:02}/Texture_{i:05}.png\n00",
            i % folders
        );
        add(&mut b, format!("{guid}/pathname"), path.as_bytes());
    }
    // プレビューの確認に使うテキスト（最後のフォルダに入れる）
    let guid = "0000000000000000000000000000beef";
    add(
        &mut b,
        format!("{guid}/asset"),
        "サンプルの説明です。\n日本語のテキスト。\n".as_bytes(),
    );
    add(
        &mut b,
        format!("{guid}/pathname"),
        format!("Assets/Sample/Folder{:02}/readme.txt", folders - 1).as_bytes(),
    );
    // 構成と 3D の確認に使う Prefab と、その中で使うスクリプト。
    // 座面は Unity の Cube（Wood.mat）、背もたれは Cube.fbx を置いたもの（fbx は cm 単位の 2 cm の立方体なので 50 倍にする。色は fbx の中の材質と同じ名前の Blue.mat）
    let script = "0000000000000000000000000000cafe";
    add(
        &mut b,
        format!("{script}/asset"),
        // 注意する書き方の確認用：4行目の通信は拾い、コメントの中の Process.Start は拾わない
        b"public class Spinner : UnityEngine.MonoBehaviour\n{\n    // Process.Start(\"x\") is a comment, not a call\n    void Start() { UnityEngine.Networking.UnityWebRequest.Get(\"https://example.com/\"); }\n}\n",
    );
    add(
        &mut b,
        format!("{script}/pathname"),
        format!("Assets/Sample/Folder{:02}/Spinner.cs", folders - 1).as_bytes(),
    );
    let fbx = "0000000000000000000000000000c0b2";
    let wood = "00000000000000000000000000000a01";
    let back: String = [
        ("919132149155446097", "m_Name", "Back"),
        ("-8679921383154817045", "m_LocalPosition.y", "1"),
        ("-8679921383154817045", "m_LocalPosition.z", "-0.45"),
        ("-8679921383154817045", "m_LocalScale.x", "50"),
        ("-8679921383154817045", "m_LocalScale.y", "50"),
        ("-8679921383154817045", "m_LocalScale.z", "5"),
    ]
    .iter()
    .map(|(target, path, value)| {
        format!(
            "    - target: {{fileID: {target}, guid: {fbx}, type: 3}}\n      propertyPath: {path}\n      value: {value}\n      objectReference: {{fileID: 0}}\n"
        )
    })
    .collect();
    let prefab = format!(
        "%YAML 1.1\n%TAG !u! tag:unity3d.com,2011:\n\
         --- !u!1 &1\nGameObject:\n  m_Component:\n  - component: {{fileID: 4}}\n  m_Name: Chair\n  m_IsActive: 1\n\
         --- !u!4 &4\nTransform:\n  m_GameObject: {{fileID: 1}}\n  m_Children:\n  - {{fileID: 5}}\n  - {{fileID: 7}}\n  m_Father: {{fileID: 0}}\n\
         --- !u!1 &2\nGameObject:\n  m_Component:\n  - component: {{fileID: 5}}\n  - component: {{fileID: 33}}\n  - component: {{fileID: 23}}\n  - component: {{fileID: 114}}\n  m_Name: \"\\u5EA7\\u9762\"\n  m_IsActive: 1\n\
         --- !u!4 &5\nTransform:\n  m_GameObject: {{fileID: 2}}\n  m_LocalRotation: {{x: 0, y: 0, z: 0, w: 1}}\n  m_LocalPosition: {{x: 0, y: 0.5, z: 0}}\n  m_LocalScale: {{x: 1, y: 0.1, z: 1}}\n  m_Children: []\n  m_Father: {{fileID: 4}}\n\
         --- !u!33 &33\nMeshFilter:\n  m_GameObject: {{fileID: 2}}\n  m_Mesh: {{fileID: 10202, guid: 0000000000000000e000000000000000, type: 0}}\n\
         --- !u!23 &23\nMeshRenderer:\n  m_GameObject: {{fileID: 2}}\n  m_Enabled: 1\n  m_Materials:\n  - {{fileID: 2100000, guid: {wood}, type: 2}}\n\
         --- !u!114 &114\nMonoBehaviour:\n  m_GameObject: {{fileID: 2}}\n  m_Script: {{fileID: 11500000, guid: {script}, type: 3}}\n\
         --- !u!1001 &100\nPrefabInstance:\n  m_Modification:\n    m_TransformParent: {{fileID: 4}}\n    m_Modifications:\n{back}    m_RemovedComponents: []\n  m_SourcePrefab: {{fileID: 100100000, guid: {fbx}, type: 3}}\n\
         --- !u!4 &7 stripped\nTransform:\n  m_CorrespondingSourceObject: {{fileID: -8679921383154817045, guid: {fbx},\n    type: 3}}\n  m_PrefabInstance: {{fileID: 100}}\n"
    );
    let guid = "0000000000000000000000000000c4a1";
    add(&mut b, format!("{guid}/asset"), prefab.as_bytes());
    add(
        &mut b,
        format!("{guid}/pathname"),
        format!("Assets/Sample/Folder{:02}/Chair.prefab", folders - 1).as_bytes(),
    );
    // 色の確認に使う材質とテクスチャ（橙と茶の市松模様の tga）
    let checker = "00000000000000000000000000000a03";
    let mut tga = vec![0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0, 2, 0, 24, 0];
    for bgr in [[40, 130, 240], [20, 70, 150], [20, 70, 150], [40, 130, 240]] {
        tga.extend_from_slice(&bgr);
    }
    let materials = [
        (
            wood,
            "Wood.mat",
            format!(
                "%YAML 1.1\n--- !u!21 &2100000\nMaterial:\n  m_Name: Wood\n  m_SavedProperties:\n    m_TexEnvs:\n    - _MainTex:\n        m_Texture: {{fileID: 2800000, guid: {checker}, type: 3}}\n        m_Scale: {{x: 2, y: 2}}\n        m_Offset: {{x: 0, y: 0}}\n    m_Colors:\n    - _Color: {{r: 1, g: 1, b: 1, a: 1}}\n"
            )
            .into_bytes(),
        ),
        (
            "00000000000000000000000000000a02",
            "Blue.mat",
            b"%YAML 1.1\n--- !u!21 &2100000\nMaterial:\n  m_Name: Blue\n  m_SavedProperties:\n    m_Colors:\n    - _Color: {r: 0.15, g: 0.35, b: 0.9, a: 1}\n".to_vec(),
        ),
        (checker, "Checker.tga", tga),
    ];
    for (guid, name, body) in materials {
        add(&mut b, format!("{guid}/asset"), &body);
        add(
            &mut b,
            format!("{guid}/pathname"),
            format!("Assets/Sample/Folder{:02}/{name}", folders - 1).as_bytes(),
        );
    }
    // 3D 表示の確認に使う立方体（obj と、テキスト形式の fbx。fbx は材質 Blue を持つ）
    for (guid, name, body) in [
        ("0000000000000000000000000000c0b1", "Cube.obj", CUBE_OBJ),
        ("0000000000000000000000000000c0b2", "Cube.fbx", CUBE_FBX),
    ] {
        add(&mut b, format!("{guid}/asset"), body.as_bytes());
        add(
            &mut b,
            format!("{guid}/pathname"),
            format!("Assets/Sample/Folder{:02}/{name}", folders - 1).as_bytes(),
        );
    }
    b.into_inner().unwrap().finish().unwrap().flush().unwrap();
    println!("作りました: {out}（{count} ファイル、1つ {per_file} バイト）");
}

const CUBE_OBJ: &str = "o Cube
v -1 -1 -1
v 1 -1 -1
v 1 1 -1
v -1 1 -1
v -1 -1 1
v 1 -1 1
v 1 1 1
v -1 1 1
f 1 4 3 2
f 5 6 7 8
f 1 2 6 5
f 2 3 7 6
f 3 4 8 7
f 4 1 5 8
";

const CUBE_FBX: &str = "; FBX 7.4.0 project file
FBXHeaderExtension:  {
\tFBXHeaderVersion: 1003
\tFBXVersion: 7400
}
GlobalSettings:  {
\tVersion: 1000
\tProperties70:  {
\t\tP: \"UpAxis\", \"int\", \"Integer\", \"\",1
\t\tP: \"UpAxisSign\", \"int\", \"Integer\", \"\",1
\t\tP: \"FrontAxis\", \"int\", \"Integer\", \"\",2
\t\tP: \"FrontAxisSign\", \"int\", \"Integer\", \"\",1
\t\tP: \"CoordAxis\", \"int\", \"Integer\", \"\",0
\t\tP: \"CoordAxisSign\", \"int\", \"Integer\", \"\",1
\t\tP: \"UnitScaleFactor\", \"double\", \"Number\", \"\",1
\t}
}
Objects:  {
\tGeometry: 1000, \"Geometry::Cube\", \"Mesh\" {
\t\tVertices: *24 {
\t\t\ta: -1,-1,-1,1,-1,-1,1,1,-1,-1,1,-1,-1,-1,1,1,-1,1,1,1,1,-1,1,1
\t\t}
\t\tPolygonVertexIndex: *24 {
\t\t\ta: 0,3,2,-2,4,5,6,-8,0,1,5,-5,1,2,6,-6,2,3,7,-7,3,0,4,-8
\t\t}
\t\tGeometryVersion: 124
\t}
\tModel: 2000, \"Model::Cube\", \"Mesh\" {
\t\tVersion: 232
\t\tProperties70:  {
\t\t}
\t}
\tMaterial: 3000, \"Material::Blue\", \"\" {
\t\tVersion: 102
\t\tShadingModel: \"phong\"
\t\tProperties70:  {
\t\t}
\t}
}
Connections:  {
\tC: \"OO\",1000,2000
\tC: \"OO\",3000,2000
\tC: \"OO\",2000,0
}
";
