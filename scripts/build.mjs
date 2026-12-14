// 配布用の exe を作る：画面のビルド → Rust の release ビルド → exe にユーザー名が残っていないかの検査。
//   npm run build
// 画面に出す版とビルド（日時・コミット・未コミットの変更の有無）は、環境変数 UPTB_BUILD_INFO で exe に埋め込む
import { spawnSync } from "node:child_process";
import { copyFileSync, mkdirSync, readFileSync } from "node:fs";
import { homedir } from "node:os";
import { basename, join } from "node:path";

const fail = (message) => {
  console.error(`ビルドに失敗しました: ${message}`);
  process.exit(1);
};

const run = (command, args) => {
  const result = spawnSync(command, args, { stdio: "inherit" });
  if (result.status !== 0) fail(`${command} ${args.join(" ")} が失敗しました`);
};

const git = (...args) => {
  const result = spawnSync("git", args, { encoding: "utf8" });
  return result.status === 0 ? result.stdout.trim() : null;
};

const pkg = JSON.parse(readFileSync("package.json", "utf8"));
// まだ1つもコミットが無いときは「コミット前」と出す
const commit = git("rev-parse", "--short=7", "HEAD");
process.env.UPTB_BUILD_INFO = JSON.stringify({
  version: pkg.version,
  builtAt: Date.now(),
  commit: commit ?? "コミット前",
  dirty: commit !== null && git("status", "--porcelain") !== "",
});
console.log(`ビルドの情報：${process.env.UPTB_BUILD_INFO}`);

// C のコードを含む依存（Velopack の通信が使う aws-lc-sys）は、ソースのパスを __FILE__ として exe に残す。
// その場所は cargo のレジストリ（%USERPROFILE%\.cargo\…）なので、ユーザー名が入る。
// --remap-path-prefix は C には効かないため、MSVC の /d1trimfile でレジストリまでを削る。
// 長い名前と短い名前（8.3 形式。aws-lc-sys の一部のファイルはこちらで渡る）の両方を渡す
const registry = join(process.env.CARGO_HOME ?? join(homedir(), ".cargo"), "registry", "src");
// cmd の引用符の扱いに合わせ、引数を Node に包ませずにそのまま渡す
const shortName = spawnSync("cmd", ["/d", "/s", "/c", `"for %I in ("${registry}") do @echo %~sI"`], {
  encoding: "utf8",
  windowsVerbatimArguments: true,
});
const prefixes = [registry, shortName.status === 0 ? shortName.stdout.trim() : ""].filter(
  (p, i, all) => p && !/\s/.test(p) && all.indexOf(p) === i,
);
process.env.CFLAGS_x86_64_pc_windows_msvc = prefixes.map((p) => `/d1trimfile:${p}\\`).join(" ");

run("node", ["node_modules/vite/bin/vite.js", "build"]);
run("node", [
  "scripts/with-target.mjs",
  "cargo",
  "build",
  "--release",
  "--manifest-path",
  "src-tauri/Cargo.toml",
  "-p",
  "unitypackage-tree-browser",
]);

// with-target.mjs と同じ決め方で、出力先を求める
const targetDir =
  process.env.CARGO_TARGET_DIR ?? join(process.env.LOCALAPPDATA ?? join(homedir(), ".cache"), pkg.name, "target");
const exe = join(targetDir, "release", "unitypackage-tree-browser.exe");

// 配布物に Windows のユーザー名（ビルドした PC のパス）が入っていないか
const user = basename(homedir());
const text = readFileSync(exe).toString("latin1");
const needle = `Users\\${user}`;
const count = text.split(needle).length - 1;
if (count > 0) fail(`${exe} に ${needle} が ${count} 件含まれています`);

// 試しに使うための写しを out/ に置く（git の管理外）
mkdirSync("out", { recursive: true });
copyFileSync(exe, join("out", "unitypackage-tree-browser.exe"));
console.log(`できました: ${exe}（写し: out\\unitypackage-tree-browser.exe）`);
