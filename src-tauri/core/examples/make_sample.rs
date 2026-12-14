//! 時間を測るための、合成の unitypackage を作る（中身は乱数なので圧縮が効かない）。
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
    b.into_inner().unwrap().finish().unwrap().flush().unwrap();
    println!("作りました: {out}（{count} ファイル、1つ {per_file} バイト）");
}
