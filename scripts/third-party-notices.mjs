// 配布物（exe）に入る依存のライセンス一覧 THIRD-PARTY-NOTICES.md を作る。
// 1. cargo-about で Rust の crate の一覧とライセンスの全文を作る（設定は config/about.toml、雛形は config/about.hbs）
// 2. 画面（exe に埋め込まれる JavaScript）に入る npm のパッケージを足す（`npm ls --omit=dev`）
// 3. exe に静的にリンクされる WebView2Loader のライセンスを足す（webview2-com-sys の crate に文が無いため）
//
// cargo-about は cargo metadata を読むだけでビルドはしないので、scripts/with-target.mjs は通さずに直接呼ぶ。
// 結果を毎回同じにするため --offline で動かす。crate が手元にないと失敗するので、そのときは先に
// `cargo fetch --manifest-path src-tauri/Cargo.toml` を実行する。
// 生成物にこの PC のホームのパス（ユーザー名を含む）を入れない。入っていたら失敗にする。
// 使い方（プロジェクトのルートで）: npm run notices
import { spawnSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join, relative } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const manifest = join(root, "src-tauri", "Cargo.toml");
const output = join(root, "THIRD-PARTY-NOTICES.md");

// 改行を LF にそろえる（ライセンスのファイルに CRLF のものがあるため）
const lf = (text) => text.replace(/\r\n?/g, "\n");

function run(command, args) {
  const result = spawnSync(command, args, {
    cwd: root,
    encoding: "utf8",
    maxBuffer: 1 << 28,
    stdio: ["ignore", "pipe", "inherit"],
    // npm は npm.cmd なのでシェルを通す（引数は決まった文字列だけ）
    shell: args.length === 0,
  });
  if (result.error) throw result.error;
  if (result.status !== 0) {
    console.error(`${command} が失敗しました（終了コード ${result.status}）`);
    process.exit(result.status ?? 1);
  }
  return result.stdout;
}

const block = (text) => ["````text", text, "````"].join("\n");

// 画面に入る npm のパッケージ（本番の依存とその依存）
function npmSection() {
  const dirs = run("npm ls --omit=dev --all --parseable", [])
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter((line) => line && relative(root, line).startsWith("node_modules"));
  const rows = [];
  const texts = [];
  for (const dir of dirs.sort()) {
    const pkg = JSON.parse(readFileSync(join(dir, "package.json"), "utf8"));
    // 「A OR B」のパッケージは LICENSE-MIT と LICENSE-APACHE-2.0 のように分かれていることがあるので、全部を載せる
    const files = readdirSync(dir)
      .filter((name) => /^(licen[cs]e|copying)([-._].*)?$/i.test(name))
      .sort();
    if (files.length === 0) {
      console.error(`${pkg.name} にライセンスのファイルがありません`);
      process.exit(1);
    }
    rows.push(`| ${pkg.name} | ${pkg.version} | ${pkg.license} |`);
    texts.push(`### ${pkg.name} ${pkg.version}（${pkg.license}）`, "");
    for (const file of files) texts.push(block(lf(readFileSync(join(dir, file), "utf8")).trim()), "");
  }
  return [
    "## 画面の npm のパッケージ",
    "",
    "画面（exe に埋め込まれる JavaScript）に入るパッケージです。",
    "",
    "| パッケージ | 版 | ライセンス |",
    "|---|---|---|",
    ...rows,
    "",
    ...texts,
  ].join("\n");
}

// WebView2LoaderStatic.lib のライセンス。webview2-com-sys の crate にはライセンスの文が入っていないので、
// Microsoft.Web.WebView2（WebView2 SDK）の NuGet パッケージの LICENSE.txt の文を写した
const WEBVIEW2_LICENSE = `Copyright (C) Microsoft Corporation. All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are
met:

   * Redistributions of source code must retain the above copyright
notice, this list of conditions and the following disclaimer.
   * Redistributions in binary form must reproduce the above
copyright notice, this list of conditions and the following disclaimer
in the documentation and/or other materials provided with the
distribution.
   * The name of Microsoft Corporation, or the names of its contributors
may not be used to endorse or promote products derived from this
software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
"AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT
OWNER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT
LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
(INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.`;

function webview2Section() {
  const metadata = JSON.parse(
    run("cargo", ["metadata", "--format-version", "1", "--offline", "--locked", "--manifest-path", manifest]),
  );
  const found = metadata.packages.filter((p) => p.name === "webview2-com-sys");
  if (found.length !== 1) {
    console.error(`webview2-com-sys が依存に1つだけあるはずが、${found.length} 個あります`);
    process.exit(1);
  }
  return [
    "## 静的にリンクされる Microsoft のライブラリ",
    "",
    `### WebView2Loader（webview2-com-sys ${found[0].version}）`,
    "",
    "webview2-com-sys に入っている Microsoft の WebView2LoaderStatic.lib が、exe に静的にリンクされます。",
    "",
    block(WEBVIEW2_LICENSE),
    "",
  ].join("\n");
}

if (!existsSync(join(root, "node_modules"))) {
  console.error("node_modules がありません。先に npm ci を実行してください。");
  process.exit(1);
}

const about = run("cargo", [
  "about",
  "generate",
  "--offline",
  "--locked",
  "--config",
  join(root, "config", "about.toml"),
  "--manifest-path",
  manifest,
  join(root, "config", "about.hbs"),
]);

let text = [lf(about).trimEnd(), "", npmSection(), webview2Section()].join("\n");

// ホームのパスを「~」に置き換え、それでもユーザーのフォルダのパスが残っていたら失敗にする
const home = homedir();
for (const prefix of [home, home.replace(/\\/g, "/")]) text = text.split(prefix).join("~");
if (/[A-Za-z]:[\\/]+Users[\\/]/i.test(text)) {
  console.error("生成物にユーザーのフォルダのパスが残っています");
  process.exit(1);
}

writeFileSync(output, text.endsWith("\n") ? text : `${text}\n`, "utf8");
console.log("THIRD-PARTY-NOTICES.md を作りました");
