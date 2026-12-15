//! 実際の unitypackage・zip で、読み込み・プレビュー・展開の時間を測る。
//!   npm run probe -- <unitypackage か zip> [--copy] [展開先のフォルダ]
//! - `--copy`：大きさによらず、解いた tar を一時ファイルへ書き写して開く（zip の中のものは常に書き写す）
//! - 展開先を渡すと、そこへすべてを展開する（.meta なし）
//!
//! プレビューの待ちの目安として、いちばん後ろにあるファイルを1つ読む時間も出す。

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use uptb_core::extract::{self, Options};
use uptb_core::preview;
use uptb_core::session::{OpenOptions, Session};
use uptb_core::tree;

fn main() {
    let mut copy = false;
    let mut paths = Vec::new();
    for a in std::env::args_os().skip(1) {
        if a == "--copy" {
            copy = true;
        } else {
            paths.push(PathBuf::from(a));
        }
    }
    let mut paths = paths.into_iter();
    let Some(pkg) = paths.next() else {
        eprintln!("使い方: probe <unitypackage か zip> [--copy] [展開先]");
        std::process::exit(2);
    };
    let dest = paths.next();
    let cancel = AtomicBool::new(false);
    let size = std::fs::metadata(&pkg).map(|m| m.len()).unwrap_or(0);
    let tmp = std::env::temp_dir().join(format!("uptb-probe-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&tmp);
    let mut n = 0;
    let mut temp_file = || {
        n += 1;
        Ok(tmp.join(format!("{n}.tar")))
    };
    let mut options = OpenOptions {
        copy_at: copy.then_some(0),
        utc_offset: 0,
        temp_file: &mut temp_file,
    };

    let t0 = Instant::now();
    let mut session = match Session::open(&pkg, &mut options, &cancel, &mut |_, _| {}) {
        Ok((s, failed)) => {
            if let Some(e) = failed {
                eprintln!("中の unitypackage を開けませんでした: {e}");
            }
            s
        }
        Err(e) => {
            eprintln!("読めませんでした: {e}");
            std::process::exit(1);
        }
    };
    println!(
        "大きさ {:.1}MB / 開く {:.2}s",
        size as f64 / 1048576.0,
        t0.elapsed().as_secs_f64()
    );
    // zip なら、中の unitypackage をすべて開く
    for node in session.package_nodes() {
        if session.package_of(node).is_some() {
            continue;
        }
        let t = Instant::now();
        match session.load(node, &mut options, &cancel, &mut |_, _| {}) {
            Ok((next, _, _)) => {
                session = next;
                println!(
                    "  {} を開く {:.2}s",
                    session.tree.nodes[node].name,
                    t.elapsed().as_secs_f64()
                );
            }
            Err(e) => eprintln!(
                "  {} を開けませんでした: {e}",
                session.tree.nodes[node].name
            ),
        }
    }
    let t = &session.tree;
    for p in &session.packages {
        let previews: usize = p
            .assets
            .iter()
            .filter_map(|a| a.preview.as_ref())
            .map(Vec::len)
            .sum();
        let tar = if p.raw {
            std::fs::metadata(&p.file).map(|m| m.len()).unwrap_or(0) as f64 / 1048576.0
        } else {
            0.0
        };
        println!(
            "  {}：アセット {} / 書き写し {} {:.1}MB / プレビュー {} 枚 {:.1}MB",
            t.nodes[p.node].name,
            p.assets.len(),
            if p.raw { "あり" } else { "なし" },
            tar,
            p.assets.iter().filter(|a| a.has_preview).count(),
            previews as f64 / 1048576.0,
        );
        // いちばん後ろにあるファイルを読む時間（プレビューの待ちのいちばん長い場合）
        if let Some(last) = p.assets.iter().rev().find(|a| a.size.is_some()) {
            let t1 = Instant::now();
            let r = preview::read_asset(p.source(), &last.guid, 64 * 1024, &cancel);
            println!(
                "    後ろのファイルを読む {:.3}s（{}）",
                t1.elapsed().as_secs_f64(),
                if matches!(r, Ok(Some(_))) {
                    "読めた"
                } else {
                    "読めない"
                }
            );
        }
    }
    println!(
        "ノード {} / ファイル {} / 中身の合計 {:.1}MB / 問題 {:?}",
        t.nodes.len(),
        t.nodes[tree::ROOT].files,
        t.nodes[tree::ROOT].size as f64 / 1048576.0,
        t.issues,
    );

    if let Some(dest) = dest {
        let items = extract::plan(t, tree::ROOT, &t.nodes[tree::ROOT].children);
        let options = Options {
            include_meta: false,
            overwrite: true,
        };
        let t1 = Instant::now();
        match extract::extract(&session, &items, &dest, options, &cancel, &mut |_| {}) {
            Ok(s) => println!("展開 {:.2}s / {s:?}", t1.elapsed().as_secs_f64()),
            Err(e) => eprintln!("展開できませんでした: {e}"),
        }
    }
    drop(session);
    let _ = std::fs::remove_dir_all(&tmp);
}
