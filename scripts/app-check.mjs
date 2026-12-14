// アプリを動かして確かめる。人の作業を邪魔しないよう、別のデスクトップで起動し、CDP で操作する。
//   npm run check
// 合成の unitypackage を一時フォルダに作って使う。設定・ログ・WebView のデータも一時フォルダに向ける。
// 結果の画面写真は out/check/ に書く。ドラッグはボタンを押したままの操作が要るので、ここでは確かめない。
import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readdirSync, rmSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { connectPage } from "./cdp.mjs";
import { closeWindow, SW_SHOWNOACTIVATE, startHidden, windowTitle } from "./hidden-desktop.mjs";

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const failures = [];
const check = (ok, label) => {
  console.log(`${ok ? "OK  " : "NG  "} ${label}`);
  if (!ok) failures.push(label);
};

const base = process.env.LOCALAPPDATA ?? join(homedir(), ".cache");
const target = process.env.CARGO_TARGET_DIR ?? join(base, "unitypackage-tree-browser", "target");
const work = mkdtempSync(join(tmpdir(), "uptb-check-"));
const pkg = join(work, "sample.unitypackage");
const made = spawnSync(join(target, "release", "examples", "make_sample.exe"), [pkg, "4", "60"], { encoding: "utf8" });
if (made.status !== 0) {
  console.error("合成のパッケージを作れませんでした。先に npm run check を通してください", made.stderr);
  process.exit(2);
}
const out = join(work, "out");
const outDir = resolve("out/check");
mkdirSync(outDir, { recursive: true });

const exe = join(target, "debug", "unitypackage-tree-browser.exe");
const port = 9334;
const pid = startHidden(exe, {
  show: SW_SHOWNOACTIVATE,
  env: {
    WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}`,
    UPTB_PROFILE: join(work, "profile"),
  },
});

let page;
try {
  page = await connectPage(port, {
    ready: "typeof window.__uptbState === 'function' && window.__uptbState().phase !== 'starting'",
  });
  await page.size(1100, 680);
  const state = () => page.run("JSON.stringify(window.__uptbState())").then(JSON.parse);
  const dispatch = (e) => page.run(`window.__uptbDispatch(${JSON.stringify(e)})`);
  const until = async (cond, seconds = 60) => {
    for (const end = Date.now() + seconds * 1000; Date.now() < end; await sleep(150)) {
      const s = await state();
      if (cond(s)) return s;
    }
    throw new Error("待ちきれませんでした");
  };
  const text = (sel) => page.run(`document.querySelector(${JSON.stringify(sel)})?.textContent ?? ""`);

  check(windowTitle(pid) === "UnityPackage Tree Browser", "ウィンドウのタイトル");
  const version = await text(".status__version");
  check(/^v\d+\.\d+\.\d+ · /.test(version), `ステータスバーに版とビルド（${version}）`);
  await page.shot(join(outDir, "1-empty.png"));

  // ドロップと同じ経路で開く。中身が1つのフォルダだけなら、その中まで降りる
  await dispatch({ type: "pathsDropped", paths: [pkg] });
  let s = await until((s) => s.phase === "ready");
  const name = (id) => s.pkg.nodes[id].name;
  check(name(s.folder) === "Sample", `Assets/Sample まで降りる（${name(s.folder)}）`);
  check(s.pkg.children[s.folder].length === 20, "フォルダが20個並ぶ");
  check(windowTitle(pid) === "sample.unitypackage - UnityPackage Tree Browser", "タイトルにパッケージ名");
  s = await until((s) => s.kinds[".png"] && s.kinds[""]);
  check(!!s.kinds[".png"].icon && s.kinds[".png"].typeName !== "", `アイコンと種類名（${s.kinds[".png"].typeName}）`);
  await page.shot(join(outDir, "2-opened.png"));

  // Folder00 に入り、2つ選んで展開
  const folder0 = s.pkg.children[s.folder][0];
  await dispatch({ type: "rowDoubleClicked", id: folder0 });
  s = await state();
  const files = s.pkg.children[s.folder];
  await dispatch({ type: "rowClicked", id: files[0], ctrl: false, shift: false });
  await dispatch({ type: "rowClicked", id: files[1], ctrl: false, shift: true });
  await dispatch({ type: "destChanged", text: out });
  await dispatch({ type: "destCommitted" });
  for (let i = 0; i < 3; i++) await dispatch({ type: "extractSelectedClicked" });
  s = await until((s) => s.phase === "ready");
  check(readdirSync(out).length === 2, `選んだ2つだけを展開（連打しても1回）: ${readdirSync(out).join(", ")}`);
  check(!readdirSync(out).some((n) => n.endsWith(".meta")), ".meta は出さない");
  await page.shot(join(outDir, "3-extracted.png"));

  // もう一度：同じ名前がある → 確認 → 飛ばす
  await dispatch({ type: "extractSelectedClicked" });
  s = await until((s) => s.phase === "ready" && s.modal.type === "conflict");
  check(s.modal.count === 2, "同じ名前の確認が出る");
  await page.shot(join(outDir, "4-conflict.png"));
  await dispatch({ type: "conflictChosen", choice: "skip" });
  s = await until((s) => s.phase === "ready" && s.modal.type === "none");
  check(/飛ばしました/.test(s.notices.at(-1)?.text ?? ""), `飛ばした知らせ（${s.notices.at(-1)?.text}）`);

  // .meta も出す設定で、すべて展開（Assets/ から下の形で出るので、さっきの2つとはぶつからない）
  await dispatch({ type: "includeMetaToggled" });
  await dispatch({ type: "extractAllClicked" });
  s = await until((s) => s.phase === "ready" && s.extracting === null);
  check(s.modal.type === "none", "すべて展開はぶつからない");
  check(/^140 個/.test(s.notices.at(-1)?.text ?? ""), `ファイル60＋.meta 60＋フォルダの .meta 20（${s.notices.at(-1)?.text}）`);
  // もう一度すべて展開 → 確認 → 上書き
  await dispatch({ type: "extractAllClicked" });
  s = await until((s) => s.phase === "ready" && s.modal.type === "conflict");
  check(s.modal.count === 140, `上書きの確認（${s.modal.count}）`);
  await dispatch({ type: "conflictChosen", choice: "overwrite" });
  s = await until((s) => s.phase === "ready" && s.modal.type === "none" && s.extracting === null);
  check(s.notices.filter((n) => n.kind === "info").length === 1, "完了の知らせは最新の1つだけ");
  const sample = join(out, "Assets", "Sample");
  check(existsSync(join(out, "Assets.meta")) === false, "パッケージに無い途中のフォルダには .meta を作らない");
  check(existsSync(join(sample, "Folder00.meta")), "フォルダの .meta");
  check(readdirSync(join(sample, "Folder00")).filter((n) => n.endsWith(".meta")).length === 3, "ファイルの .meta");
  check(readdirSync(sample).filter((n) => !n.endsWith(".meta")).length === 20, "すべてのフォルダを展開");

  // 検索
  await dispatch({ type: "treeNodeClicked", id: s.pkg.nodes[folder0].parent });
  await dispatch({ type: "filterChanged", text: "texture_00010" });
  await sleep(200);
  const rows = await page.run("document.querySelectorAll('.list__row').length");
  check(rows === 1, `検索で1件（${rows}）`);
  await page.shot(join(outDir, "5-search.png"));

  // バージョン情報
  await dispatch({ type: "filterChanged", text: "" });
  await dispatch({ type: "aboutClicked" });
  await sleep(150);
  check(/v\d+\.\d+\.\d+/.test(await text(".dialog__version")), "バージョン情報に版");
  await page.shot(join(outDir, "6-about.png"));
  await dispatch({ type: "escapePressed" });

  // 自動更新のボタン（インストールしていない版なので、押すと失敗を知らせる）
  await dispatch({ type: "updateReady", version: "9.9.9" });
  await sleep(100);
  check((await text(".status__update")).includes("v9.9.9"), "更新のボタンが出る");
  await page.run("document.querySelector('.status__update').click()");
  await sleep(500);
  check(
    (await page.run("[...document.querySelectorAll('.notice')].map((n) => n.textContent).join()")).includes(
      "更新の準備ができていません",
    ),
    "インストールしていない版では更新できないと知らせる",
  );

  // 壊れたファイル
  await dispatch({ type: "pathsDropped", paths: [join(work, "profile", "config", "nothing.unitypackage")] });
  s = await until((s) => s.phase === "ready");
  check(s.notices.some((n) => n.kind === "error"), "開けないファイルは知らせる（前のパッケージはそのまま）");
  check(s.pkg !== null, "前のパッケージを残す");

  check(page.errors.length === 0, `画面のエラーなし ${page.errors.join(" / ")}`);

  // 閉じるものが何も無ければ、Esc で終了する
  await dispatch({ type: "escapePressed" }).catch(() => {});
  let alive = true;
  for (let i = 0; i < 30 && alive; i++) {
    await sleep(100);
    try {
      process.kill(pid, 0);
    } catch {
      alive = false;
    }
  }
  check(!alive, "Esc で終了する");
} catch (e) {
  failures.push(String(e));
  console.error(e);
} finally {
  if (page) {
    await page.shot(join(outDir, "last.png")).catch(() => {});
    page.close();
  }
  try {
    closeWindow(pid);
  } catch {
    // Esc で終わっていれば、閉じるウィンドウは無い
  }
  await sleep(1500);
  rmSync(work, { recursive: true, force: true, maxRetries: 5, retryDelay: 300 });
}
console.log(failures.length === 0 ? "すべて OK" : `NG が ${failures.length} 件`);
process.exit(failures.length === 0 ? 0 : 1);
