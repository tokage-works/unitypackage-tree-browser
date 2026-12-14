// リリースに使う値をまとめて求める（scripts/release-local.mjs と .github/workflows/release.yml で共通）。
// - 版は package.json（tauri.conf.json もここを読む）。src-tauri/Cargo.toml の version と違えば止める
// - GitHub のリポジトリは src-tauri/Cargo.toml の repository（アプリの更新の取得元も同じ値を使う）
// - CHANGELOG.md の「## <版>」の節を、Release の説明にする。節が無い・空なら止める
//
// 使い方（プロジェクトのルートで）:
//   node scripts/release-info.mjs [--tag v0.1.0] [--repository <URL>] [--notes <書き出す先>]
//   --tag を渡すと、タグと版が一致しなければ止める。
//   --repository を渡すと、Cargo.toml の repository と一致しなければ止める（ワークフローのリポジトリと比べる）。
//   GITHUB_OUTPUT があれば version と repository をそこへ書く（GitHub Actions のステップの出力）。
import { appendFileSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

export const root = join(dirname(fileURLToPath(import.meta.url)), "..");
// Velopack のパッケージ ID。インストール先は %LOCALAPPDATA%\<この名前>。
// identifier（設定・WebView2 のデータの置き場）や package.json の name（開発用のビルド先
// %LOCALAPPDATA%\unitypackage-tree-browser）と同じにしない。アンインストールでフォルダごと消されるため
export const PACK_ID = "UnityPackageTreeBrowser";
export const PACK_TITLE = "UnityPackage Tree Browser";
export const MAIN_EXE = "unitypackage-tree-browser.exe";

function fail(message) {
  console.error(message);
  process.exit(1);
}

const lf = (text) => text.replace(/\r\n?/g, "\n");

/** 版と GitHub のリポジトリの URL */
export function packageInfo() {
  const version = JSON.parse(readFileSync(join(root, "package.json"), "utf8")).version;
  const text = lf(readFileSync(join(root, "src-tauri", "Cargo.toml"), "utf8"));
  const start = text.indexOf("\n[package]");
  if (start === -1) fail("src-tauri/Cargo.toml に [package] がありません");
  const rest = text.slice(start + "\n[package]".length);
  const next = rest.search(/^\[/m);
  const section = next === -1 ? rest : rest.slice(0, next);
  const value = (key) => section.match(new RegExp(`^${key}\\s*=\\s*"([^"]*)"`, "m"))?.[1];
  const cargoVersion = value("version");
  const repository = value("repository");
  if (cargoVersion !== version) {
    fail(`package.json の版 ${version} と src-tauri/Cargo.toml の版 ${cargoVersion} が違います`);
  }
  if (!repository || !/^https:\/\/github\.com\/[\w.-]+\/[\w.-]+$/.test(repository)) {
    fail("src-tauri/Cargo.toml の repository が https://github.com/<所有者>/<名前> の形ではありません");
  }
  return { version, repository };
}

/** CHANGELOG.md の「## <版>」（「## 0.1.0 - 2026-12-14」など）の節の本文 */
export function releaseNotes(version) {
  const lines = lf(readFileSync(join(root, "CHANGELOG.md"), "utf8")).split("\n");
  const heading = (line) => line.startsWith("## ");
  const index = lines.findIndex((line) => heading(line) && (line === `## ${version}` || line.startsWith(`## ${version} `)));
  if (index === -1) fail(`CHANGELOG.md に「## ${version}」の節がありません`);
  const end = lines.findIndex((line, i) => i > index && heading(line));
  const body = lines
    .slice(index + 1, end === -1 ? lines.length : end)
    .join("\n")
    .trim();
  if (body === "") fail(`CHANGELOG.md の「## ${version}」の節が空です`);
  return `${body}\n`;
}

function main() {
  const args = process.argv.slice(2);
  const option = (name) => {
    const at = args.indexOf(name);
    if (at === -1) return undefined;
    const value = args[at + 1];
    if (value === undefined) fail(`${name} の値がありません`);
    return value;
  };
  const { version, repository } = packageInfo();
  const tag = option("--tag");
  if (tag !== undefined && tag !== `v${version}`) fail(`タグ ${tag} と版 ${version} が一致しません（タグは v${version} にする）`);
  const expected = option("--repository");
  if (expected !== undefined && expected !== repository) {
    fail(`src-tauri/Cargo.toml の repository（${repository}）が ${expected} と違います`);
  }
  const notes = releaseNotes(version);
  const notesPath = option("--notes");
  if (notesPath) writeFileSync(notesPath, notes, "utf8");
  if (process.env.GITHUB_OUTPUT) {
    appendFileSync(process.env.GITHUB_OUTPUT, `version=${version}\nrepository=${repository}\n`, "utf8");
  }
  console.log(`版 ${version}、リポジトリ ${repository}`);
}

// 直接実行したときだけ動かす（release-local.mjs から読み込んだときは関数だけを使う）
const self = fileURLToPath(import.meta.url).toLowerCase();
if (process.argv[1] && resolve(process.argv[1]).toLowerCase() === self) main();
