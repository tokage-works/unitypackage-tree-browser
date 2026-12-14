//! 実際の unitypackage で、読み込みと展開の時間を測る（M0 の確認用）。
//!   npm run probe -- <unitypackage> [展開先のフォルダ]
//! 展開先を渡すと、そこへすべてを展開する（.meta なし）。

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use uptb_core::extract::{self, Options};
use uptb_core::{reader, tree};

fn main() {
    let mut args = std::env::args_os().skip(1);
    let Some(pkg) = args.next().map(PathBuf::from) else {
        eprintln!("使い方: probe <unitypackage> [展開先]");
        std::process::exit(2);
    };
    let dest = args.next().map(PathBuf::from);
    let cancel = AtomicBool::new(false);
    let size = std::fs::metadata(&pkg).map(|m| m.len()).unwrap_or(0);

    let t0 = Instant::now();
    let assets = match reader::scan(&pkg, &cancel, &mut |_, _| {}) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("読めませんでした: {e}");
            std::process::exit(1);
        }
    };
    let scan_time = t0.elapsed();
    let t = tree::build("pkg", &assets);
    let previews: usize = assets
        .iter()
        .filter_map(|a| a.preview.as_ref())
        .map(Vec::len)
        .sum();
    println!(
        "大きさ {:.1}MB / 読み込み {:.2}s / アセット {} / ノード {} / ファイル {} / 中身の合計 {:.1}MB / プレビュー {} 枚 {:.1}MB / 問題 {:?}",
        size as f64 / 1048576.0,
        scan_time.as_secs_f64(),
        assets.len(),
        t.nodes.len(),
        t.nodes[tree::ROOT].files,
        t.nodes[tree::ROOT].size as f64 / 1048576.0,
        assets.iter().filter(|a| a.has_preview).count(),
        previews as f64 / 1048576.0,
        t.issues,
    );

    if let Some(dest) = dest {
        let items = extract::plan(&t, tree::ROOT, &t.nodes[tree::ROOT].children);
        let options = Options {
            include_meta: false,
            overwrite: true,
        };
        let t1 = Instant::now();
        match extract::extract(&pkg, &assets, &items, &dest, options, &cancel, &mut |_| {}) {
            Ok(s) => println!("展開 {:.2}s / {s:?}", t1.elapsed().as_secs_f64()),
            Err(e) => eprintln!("展開できませんでした: {e}"),
        }
    }
}
