// 配布物を out/release/ に作る。アップロードはしない（GitHub の Releases へは .github/workflows/release.yml が上げる）。
//   - Velopack：Setup、ポータブル版の zip、更新用の nupkg、releases.win.json
//   - exe 単体：unitypackage-tree-browser.exe（置くだけで使う人向け。自動更新はしない）
//
// 1. npm run build で配布用の exe を作る（--no-build なら、out/ にある exe をそのまま使う）
// 2. exe、LICENSE、THIRD-PARTY-NOTICES.md を out/release-pack/ に集めて vpk pack
//    （リリースの説明は CHANGELOG.md の「## <版>」の節）
//
// vpk は .config/dotnet-tools.json で版を固定したもの（`dotnet tool restore` で入れる）。版は Cargo.toml の velopack にそろえる。
// 前の版から差分の更新を作るときは、先に out/release/ へ前の版を取っておく（release.yml の `vpk download github`）。
// 使い方（プロジェクトのルートで）: npm run release:local [-- --no-build]
import { spawnSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readdirSync, rmSync, statSync, writeFileSync } from "node:fs";
import { join } from "node:path";

import { MAIN_EXE, PACK_ID, PACK_TITLE, packageInfo, releaseNotes, root } from "./release-info.mjs";

const out = join(root, "out");
const outputDir = join(out, "release");
const packDir = join(out, "release-pack");
const notesPath = join(out, "release-notes.md");

function run(command, args, options = {}) {
  // シェルを通さずに渡す（表示名の空白を1つの引数のままにする）
  const result = spawnSync(command, args, { cwd: root, stdio: "inherit", ...options });
  if (result.error) {
    console.error(`${command} を起動できませんでした（${result.error.code ?? result.error.message}）`);
    process.exit(1);
  }
  if (result.status !== 0) process.exit(result.status ?? 1);
}

const { version } = packageInfo();
const notes = releaseNotes(version);

// vpk pack は、出力先に同じ版があると止まる。ビルドの前に知らせる
const fullPackage = `${PACK_ID}-${version}-full.nupkg`;
if (existsSync(join(outputDir, fullPackage))) {
  console.error(`out/release に ${version} が既にあります（${fullPackage}）。作り直すなら、out/release を消してから実行してください。`);
  process.exit(1);
}

if (!process.argv.includes("--no-build")) run("npm run build", [], { shell: true });

const exe = join(out, MAIN_EXE);
if (!existsSync(exe)) {
  console.error(`${exe} がありません。先に npm run build を実行してください。`);
  process.exit(1);
}
for (const name of ["LICENSE", "THIRD-PARTY-NOTICES.md"]) {
  if (!existsSync(join(root, name))) {
    console.error(`${name} がありません（配布物に同梱するため）`);
    process.exit(1);
  }
}
rmSync(packDir, { recursive: true, force: true });
mkdirSync(packDir, { recursive: true });
copyFileSync(exe, join(packDir, MAIN_EXE));
copyFileSync(join(root, "LICENSE"), join(packDir, "LICENSE"));
copyFileSync(join(root, "THIRD-PARTY-NOTICES.md"), join(packDir, "THIRD-PARTY-NOTICES.md"));
writeFileSync(notesPath, notes, "utf8");
mkdirSync(outputDir, { recursive: true });

run("dotnet", [
  "vpk",
  "pack",
  "--packId", PACK_ID,
  "--packVersion", version,
  "--packDir", packDir,
  "--mainExe", MAIN_EXE,
  "--packTitle", PACK_TITLE,
  // 指定しないと x86 として作られる（exe は x64）
  "--runtime", "win-x64",
  // WebView2 のランタイムが無い PC では、Setup がインストールしてから本体を入れる
  "--framework", "webview2",
  "--icon", join(root, "src-tauri", "icons", "icon.ico"),
  "--releaseNotes", notesPath,
  "--outputDir", outputDir,
]);

// exe 単体も同じ場所に置く（release.yml が Release に足す）
copyFileSync(exe, join(outputDir, MAIN_EXE));

console.log(`out/release に ${version} を作りました。`);
for (const name of readdirSync(outputDir).sort()) {
  const megabytes = (statSync(join(outputDir, name)).size / 1024 / 1024).toFixed(1);
  console.log(`  ${name}（${megabytes} MB）`);
}
