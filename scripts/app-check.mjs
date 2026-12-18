// アプリを動かして確かめる。人の作業を邪魔しないよう、別のデスクトップで起動し、CDP で操作する。
//   npm run check
// 合成の unitypackage を一時フォルダに作って使う。設定・ログ・WebView のデータも一時フォルダに向ける。
// 結果の画面写真は out/check/ に書く。エクスプローラーへ落とすところはボタンを押したままの操作が要るので、ここでは確かめない
// （ドラッグの前の書き出しまでを確かめる）。
import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { crc32 } from "node:zlib";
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
const small = join(work, "small.unitypackage");
spawnSync(join(target, "release", "examples", "make_sample.exe"), [small, "1", "10"], { encoding: "utf8" });

/** 無圧縮の zip を組む。name はバイト列も受ける（UTF-8 の印を付けず、Shift_JIS の名前を試す） */
function writeZip(path, entries) {
  const locals = [];
  const centrals = [];
  let offset = 0;
  // 2024-02-29 12:34:56（DOS の日時）
  const time = (12 << 11) | (34 << 5) | (56 >> 1);
  const date = ((2024 - 1980) << 9) | (2 << 5) | 29;
  for (const { name, data } of entries) {
    const raw = typeof name === "string" ? Buffer.from(name, "utf8") : name;
    const utf8 = typeof name === "string" && /[^\x00-\x7f]/.test(name);
    const crc = crc32(data);
    const head = Buffer.alloc(30);
    head.writeUInt32LE(0x04034b50, 0);
    head.writeUInt16LE(20, 4);
    head.writeUInt16LE(utf8 ? 0x800 : 0, 6);
    head.writeUInt16LE(0, 8);
    head.writeUInt16LE(time, 10);
    head.writeUInt16LE(date, 12);
    head.writeUInt32LE(crc, 14);
    head.writeUInt32LE(data.length, 18);
    head.writeUInt32LE(data.length, 22);
    head.writeUInt16LE(raw.length, 26);
    locals.push(head, raw, data);
    const dir = Buffer.alloc(46);
    dir.writeUInt32LE(0x02014b50, 0);
    dir.writeUInt16LE(20, 4);
    dir.writeUInt16LE(20, 6);
    dir.writeUInt16LE(utf8 ? 0x800 : 0, 8);
    dir.writeUInt16LE(0, 10);
    dir.writeUInt16LE(time, 12);
    dir.writeUInt16LE(date, 14);
    dir.writeUInt32LE(crc, 16);
    dir.writeUInt32LE(data.length, 20);
    dir.writeUInt32LE(data.length, 24);
    dir.writeUInt16LE(raw.length, 28);
    dir.writeUInt32LE(offset, 42);
    centrals.push(dir, raw);
    offset += 30 + raw.length + data.length;
  }
  const central = Buffer.concat(centrals);
  const end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50, 0);
  end.writeUInt16LE(entries.length, 8);
  end.writeUInt16LE(entries.length, 10);
  end.writeUInt32LE(central.length, 12);
  end.writeUInt32LE(offset, 16);
  writeFileSync(path, Buffer.concat([...locals, central, end]));
}
const PNG = Buffer.from(
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==",
  "base64",
);
// 「説明.txt」を Shift_JIS で（日本の zip に多い形）
const SJIS_README = Buffer.concat([Buffer.from([0x90, 0xe0, 0x96, 0xbe]), Buffer.from(".txt")]);
const setZip = join(work, "set.zip");
writeZip(setZip, [
  { name: SJIS_README, data: Buffer.from("zip に入ったサンプルの説明です", "utf8") },
  { name: "image.png", data: PNG },
  { name: "Sample/sample.unitypackage", data: readFileSync(pkg) },
  { name: "Sample/small.unitypackage", data: readFileSync(small) },
]);
const oneZip = join(work, "one.zip");
writeZip(oneZip, [{ name: "small/small.unitypackage", data: readFileSync(small) }]);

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
let third = 0;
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
  // 3D の canvas に、橙（座面のテクスチャ）・青（Blue.mat）の点がいくつあるか。
  // WebGL の canvas は読み出せないので、画面写真を page の中で画像にして数える
  const colors = async () => {
    const png = await page.capture();
    if (!png) return { orange: 0, blue: 0 };
    return page.run(`(async () => {
      const r = document.querySelector('.model canvas')?.getBoundingClientRect();
      if (!r) return { orange: 0, blue: 0 };
      const img = new Image();
      img.src = 'data:image/png;base64,${png}';
      await img.decode();
      const c = document.createElement('canvas');
      c.width = img.width;
      c.height = img.height;
      const g = c.getContext('2d');
      g.drawImage(img, 0, 0);
      const d = g.getImageData(Math.round(r.left), Math.round(r.top), Math.round(r.width), Math.round(r.height)).data;
      let orange = 0, blue = 0;
      for (let i = 0; i < d.length; i += 4) {
        const [R, G, B] = [d[i], d[i + 1], d[i + 2]];
        if (R > G + 30 && G > B + 20) orange++;
        else if (B > R + 60 && B > G + 20) blue++;
      }
      return { orange, blue };
    })()`);
  };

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
  check(/^148 個/.test(s.notices.at(-1)?.text ?? ""), `ファイル68（readme・prefab・cs・obj・fbx・mat 2・tga を含む）＋.meta 60＋フォルダの .meta 20（${s.notices.at(-1)?.text}）`);
  // もう一度すべて展開 → 確認 → 上書き
  await dispatch({ type: "extractAllClicked" });
  s = await until((s) => s.phase === "ready" && s.modal.type === "conflict");
  check(s.modal.count === 148, `上書きの確認（${s.modal.count}）`);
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

  // ツリーからのドラッグ。ボタンを押していないので、書き出したあと「離された」として始めない。
  // 書き出した中身（フォルダーごと）は一時フォルダで確かめる
  await dispatch({ type: "filterChanged", text: "" });
  s = await state();
  const dragged = s.pkg.children[s.folder].find((id) => s.pkg.nodes[id].dir);
  const before = { folder: s.folder, selection: s.selection };
  await dispatch({ type: "treeDragStarted", id: dragged });
  s = await until((s) => s.phase === "ready");
  check(s.notices.some((n) => n.text.includes("ボタンが離された")), "ツリーからのドラッグ（ボタンを離していたので取りやめ）");
  check(s.folder === before.folder && JSON.stringify(s.selection) === JSON.stringify(before.selection), "ツリーからのドラッグで今のフォルダーと選択は変わらない");
  const dragRoot = join(work, "profile", "temp", String(pid), "drag");
  const written = existsSync(dragRoot)
    ? readdirSync(dragRoot).flatMap((n) => {
        const dir = join(dragRoot, n, s.pkg.nodes[dragged].name);
        return existsSync(dir) ? readdirSync(dir).filter((f) => !f.endsWith(".meta")) : [];
      })
    : [];
  check(written.length === s.pkg.children[dragged].length, `ツリーのフォルダーを中身ごと書き出す（${written.length} 個）`);

  // プレビュー：テキストは中身を、png はそのまま画像で出す
  await dispatch({ type: "filterChanged", text: "" });
  s = await state();
  const sampleId = s.pkg.nodes.findIndex((n) => n.name === "Sample");
  const lastFolder = s.pkg.children[sampleId].at(-1);
  await dispatch({ type: "treeNodeClicked", id: lastFolder });
  s = await state();
  const readme = s.pkg.children[lastFolder].find((i) => s.pkg.nodes[i].name === "readme.txt");
  await dispatch({ type: "rowClicked", id: readme, ctrl: false, shift: false });
  s = await until((s) => s.preview?.status === "done");
  check(s.preview.content.kind === "text" && s.preview.content.text.includes("日本語のテキスト"), "プレビュー：テキストの中身");
  await sleep(100);
  check((await text(".preview__text")).includes("サンプルの説明です"), "プレビュー：テキストを欄に出す");
  await page.shot(join(outDir, "8-preview.png"));
  // スクリプトの注意する書き方：ステータスバーの件数、.cs のプレビューの一覧と印
  s = await until((s) => s.scan && s.scan.running === 0);
  const status = await text(".status__warning");
  check(status.includes("注意する書き方 1 箇所"), `スクリプトの注意：ステータスバーに件数（${status}）`);
  const spinner = s.pkg.children[lastFolder].find((i) => s.pkg.nodes[i].name === "Spinner.cs");
  const spinnerHits = s.scan.files[spinner]?.hits ?? [];
  check(
    spinnerHits.length === 1 && spinnerHits[0].line === 4 && spinnerHits[0].rule === "network",
    `スクリプトの注意：通信を拾い、コメントは拾わない（${JSON.stringify(spinnerHits)}）`,
  );
  await dispatch({ type: "rowClicked", id: spinner, ctrl: false, shift: false });
  s = await until((s) => s.preview?.id === spinner && s.preview.status === "done");
  await sleep(100);
  check((await text(".findings__row")).includes("通信"), "スクリプトの注意：プレビューに種類を出す");
  check((await text(".preview__findings-note")).includes("安全とは限りません"), "スクリプトの注意：安全とは限らないと添える");
  check(
    (await page.run("document.querySelector('.preview__hit')?.dataset.line")) === "4",
    "スクリプトの注意：本文の行に印を付ける",
  );
  await page.run("document.querySelector('.findings__row').click()");
  await page.shot(join(outDir, "8b-script-findings.png"));
  // 一覧の「注意」の列（スクリプトなどだけの一覧のとき）
  await dispatch({ type: "codeWarningClicked" });
  await sleep(150);
  const cautions = await page.run("[...document.querySelectorAll('.list__row')].map((r) => r.textContent).join('|')");
  check(cautions.includes("1 · 通信"), `スクリプトの注意：一覧の「注意」の列（${cautions.slice(0, 120)}）`);
  await page.shot(join(outDir, "8c-code-only.png"));
  await dispatch({ type: "escapePressed" });
  await dispatch({ type: "treeNodeClicked", id: lastFolder });
  s = await state();
  const png = s.pkg.children[lastFolder].find((i) => s.pkg.nodes[i].name.endsWith(".png"));
  await dispatch({ type: "rowClicked", id: png, ctrl: false, shift: false });
  s = await until((s) => s.preview?.id === png && s.preview.status === "done");
  check(s.preview.content.kind === "image" && s.preview.content.url.startsWith("data:image/png;base64,"), "プレビュー：png は画像で出す");
  // Prefab は構成を出す（日本語の名前、スクリプトの名前）。テキストと 3D にも切り替えられる
  const chair = s.pkg.children[lastFolder].find((i) => s.pkg.nodes[i].name === "Chair.prefab");
  await dispatch({ type: "rowClicked", id: chair, ctrl: false, shift: false });
  s = await until((s) => s.preview?.id === chair && s.preview.status === "done");
  const outlineRows = s.preview.content.rows ?? [];
  check(
    s.preview.content.kind === "outline" && outlineRows.map((r) => `${r.depth}:${r.name}`).join(",") === "0:Chair,1:座面,1:Back",
    `プレビュー：Prefab の構成（${outlineRows.map((r) => r.name).join(",")}）`,
  );
  check(
    JSON.stringify(outlineRows[1]?.components) === '["MeshFilter","MeshRenderer","Spinner"]',
    `プレビュー：スクリプトの名前（${JSON.stringify(outlineRows[1]?.components)}）`,
  );
  // はじめは 3D で出す
  check(s.preview.content.scene.status !== "idle", `プレビュー：Prefab ははじめから 3D（${s.preview.content.scene.status}）`);
  check(await page.run("document.querySelector('.preview__mode.is-on')?.textContent === '3D'"), "プレビュー：3D のボタンが選ばれている");
  await page.run("[...document.querySelectorAll('.preview__mode')].find((b) => b.textContent === '構成').click()");
  await sleep(100);
  check((await text(".outline")).includes("座面"), "プレビュー：構成を欄に出す");
  await page.shot(join(outDir, "9-outline.png"));
  await page.run("[...document.querySelectorAll('.preview__mode')].find((b) => b.textContent === 'テキスト').click()");
  await sleep(100);
  check((await text(".preview__text")).includes("m_Component"), "プレビュー：テキストに切り替える");
  // 3D に戻す：座面（Unity の Cube）と背もたれ（Cube.fbx を置いたもの）を組み立てて描く
  await page.run("[...document.querySelectorAll('.preview__mode')].find((b) => b.textContent === '3D').click()");
  s = await until((s) => {
    const scene = s.preview?.content?.scene;
    return scene?.status === "failed" || (scene?.status === "ready" && scene.stats);
  });
  const scene = s.preview.content.scene;
  check(
    scene.status === "ready" && scene.stats.meshes === 2 && scene.stats.triangles === 24 && scene.stats.missing === 0,
    `プレビュー：Prefab を 3D で組み立てる（${scene.status === "ready" ? JSON.stringify(scene.stats) : scene.text}）`,
  );
  check(await page.run("!!document.querySelector('.model canvas')"), "プレビュー：Prefab の canvas");
  // 色：座面は Wood.mat（橙のテクスチャ、tga）、背もたれは Cube.fbx の中の材質と同じ名前の Blue.mat
  await sleep(600);
  const painted = await colors();
  check(painted.orange > 500 && painted.blue > 500, `プレビュー：Prefab に .mat の色とテクスチャを付ける（${JSON.stringify(painted)}）`);
  await page.shot(join(outDir, "11-prefab-3d.png"));
  await dispatch({ type: "previewModeChanged", mode: "outline" });

  // 3D モデル：obj と fbx（テキスト形式）の立方体を描く。三角形は 6 面 × 2
  for (const file of ["Cube.obj", "Cube.fbx"]) {
    const model = s.pkg.children[lastFolder].find((i) => s.pkg.nodes[i].name === file);
    await dispatch({ type: "rowClicked", id: model, ctrl: false, shift: false });
    s = await until((s) => s.preview?.id === model && (s.preview.content?.kind === "message" || s.preview.content?.stats));
    const c = s.preview.content;
    check(c.kind === "model" && c.stats.meshes === 1 && c.stats.triangles === 12, `プレビュー：${file} を 3D で描く（${c.kind === "model" ? JSON.stringify(c.stats) : c.text}）`);
    check(await page.run("!!document.querySelector('.model canvas')"), `プレビュー：${file} の canvas`);
    if (file === "Cube.fbx") {
      await sleep(200);
      const c = await colors();
      check(c.blue > 500, `プレビュー：Cube.fbx の中の材質と同じ名前の .mat で色を付ける（${JSON.stringify(c)}）`);
    }
  }
  await sleep(200);
  await page.shot(join(outDir, "10-model.png"));

  // ツリーのキー操作：上で前のフォルダー、左で親へ、右で開いて最初の子へ
  await page.run("document.querySelector('.tree').focus()");
  const treeKey = (key) =>
    page.run(`document.querySelector('.tree').dispatchEvent(new KeyboardEvent('keydown', { key: '${key}', bubbles: true }))`);
  await treeKey("ArrowUp");
  s = await state();
  check(s.folder === s.pkg.children[sampleId].at(-2), `ツリー：上で前のフォルダーへ（${name(s.folder)}）`);
  await treeKey("ArrowLeft");
  s = await state();
  check(s.folder === sampleId, `ツリー：左で親へ（${name(s.folder)}）`);
  await treeKey("ArrowLeft");
  s = await state();
  check(!s.expanded.includes(sampleId), "ツリー：もう一度左で閉じる");
  await treeKey("ArrowRight");
  await treeKey("ArrowRight");
  s = await state();
  check(s.folder === s.pkg.children[sampleId][0], `ツリー：右で開いて最初の子へ（${name(s.folder)}）`);

  // 右クリックメニュー：一覧の行に出し、GUID をコピーする（確かめたあと、元のクリップボードの文字を戻す）
  s = await state();
  const guidRow = s.pkg.children[s.folder].find((i) => !s.pkg.nodes[i].dir && s.pkg.nodes[i].guid);
  await dispatch({ type: "contextMenuRequested", area: "list", id: guidRow, x: 300, y: 200 });
  await sleep(150);
  const menuItems = await page.run("[...document.querySelectorAll('.context-menu button')].map((b) => b.textContent).join(',')");
  check(menuItems === "開く,展開先へ展開,名前をコピー,パスをコピー,GUID をコピー", `右クリックメニューの項目（${menuItems}）`);
  await page.shot(join(outDir, "15-context-menu.png"));
  const saved = join(work, "clipboard.txt");
  const ps = (command) => spawnSync("powershell", ["-NoProfile", "-Command", command], { encoding: "utf8" });
  ps(`Get-Clipboard -Raw | Set-Content -NoNewline -Encoding utf8 -LiteralPath '${saved}'`);
  await page.run("[...document.querySelectorAll('.context-menu button')].find((b) => b.textContent === 'GUID をコピー').click()");
  s = await until((s) => s.notices.some((n) => n.text === "GUID をコピーしました"));
  const copiedGuid = ps("Get-Clipboard -Raw").stdout.trim();
  check(copiedGuid === s.pkg.nodes[guidRow].guid, `右クリックメニュー：GUID をクリップボードに入れる（${copiedGuid}）`);
  if (existsSync(saved) && statSync(saved).size > 0) {
    ps(`Get-Content -Raw -Encoding utf8 -LiteralPath '${saved}' | Set-Clipboard`);
  }
  check(s.contextMenu === null && !(await page.run("!!document.querySelector('.context-menu')")), "右クリックメニュー：選んだら閉じる");

  // Unity のプロジェクトへ .meta なしで展開しようとすると、確かめる
  const project = join(work, "UnityProj");
  mkdirSync(join(project, "Assets"), { recursive: true });
  mkdirSync(join(project, "ProjectSettings"), { recursive: true });
  const unityDest = join(project, "Assets", "Imported");
  if (s.settings.includeMeta) await dispatch({ type: "includeMetaToggled" });
  await dispatch({ type: "destChanged", text: unityDest });
  await dispatch({ type: "destCommitted" });
  await dispatch({ type: "rowClicked", id: guidRow, ctrl: false, shift: false });
  await dispatch({ type: "extractSelectedClicked" });
  s = await until((s) => s.phase === "ready" && s.modal.type === "unityMeta");
  check((await text("[role=dialog]")).includes("GUID を振り直し"), "Unity のプロジェクト：.meta も出すか聞く");
  await page.shot(join(outDir, "16-unity.png"));
  await page.run("[...document.querySelectorAll('[role=dialog] button')].find((b) => b.textContent === '.meta なしで展開').click()");
  s = await until((s) => s.phase === "ready" && s.extracting === null && s.modal.type === "none");
  const unityFiles = existsSync(unityDest) ? readdirSync(unityDest) : [];
  check(unityFiles.length === 1 && !s.settings.includeMeta, `Unity のプロジェクト：.meta なしで展開を選ぶと、そのまま出す（${unityFiles.join(",")}）`);

  // バージョン情報
  await dispatch({ type: "filterChanged", text: "" });
  await dispatch({ type: "aboutClicked" });
  await sleep(150);
  check(/v\d+\.\d+\.\d+/.test(await text(".dialog__version")), "バージョン情報に版");
  // 制作者とリンク（押すとブラウザが開くので、ここでは押さない）
  check((await text(".dialog__credit")) === "制作：tokage works", "バージョン情報に制作者");
  const links = await page.run("[...document.querySelectorAll('.dialog .link')].map((b) => b.textContent).join(',')");
  check(links === "tokage works,このツールのページ（GitHub）,X（@vrctokage）,BOOTH", `バージョン情報にリンク（${links}）`);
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

  // 設定：右クリックのメニューへの登録（確認用の起動なので、エクスプローラーが読まない別のキーに書く）
  const checkKey = "HKCU\\Software\\unitypackage-tree-browser-check";
  const regCommand = () => {
    const r = spawnSync("reg", ["query", `${checkKey}\\shell\\UnityPackageTreeBrowser\\command`, "/ve"], { encoding: "utf8" });
    return r.status === 0 ? r.stdout : "";
  };
  spawnSync("reg", ["delete", checkKey, "/f"], { encoding: "utf8" });
  await dispatch({ type: "menuClicked", menu: "file" });
  await page.run("[...document.querySelectorAll('.menubar__item')].find((b) => b.textContent.startsWith('設定')).click()");
  s = await until((s) => s.modal.type === "settings" && s.modal.shellMenu !== null);
  check(!s.modal.shellMenu.unitypackage.pointsHere && !s.modal.shellMenu.zip.pointsHere, "設定：はじめは登録なし");
  const boxes = await page.run("document.querySelectorAll('[aria-label=設定] input[type=checkbox]').length");
  // 右クリックメニューの .unitypackage・.zip と、動作の「新しい版を確かめる」「Esc で終了する」
  check(boxes === 4, `設定：チェックが4つ（${boxes}）`);
  await page.run("document.querySelector('[aria-label=設定] input[type=checkbox]').click()");
  s = await until((s) => s.modal.type === "settings" && !s.modal.busy && s.modal.shellMenu?.unitypackage.pointsHere);
  check(!s.modal.shellMenu.zip.pointsHere, "設定：.unitypackage を入れても .zip は入らない");
  const command = regCommand();
  check(command.includes("unitypackage-tree-browser.exe") && command.includes('"%1"'), "設定：登録すると、この exe と %1 のコマンドが入る");
  await page.shot(join(outDir, "7-settings.png"));
  await page.run("document.querySelector('[aria-label=設定] input[type=checkbox]').click()");
  s = await until((s) => s.modal.type === "settings" && !s.modal.busy && !s.modal.shellMenu?.unitypackage.pointsHere);
  check(regCommand() === "", "設定：外すとコマンドが消える");
  const zipCommand = () => {
    const r = spawnSync("reg", ["query", `${checkKey}\\zip\\shell\\UnityPackageTreeBrowser\\command`, "/ve"], { encoding: "utf8" });
    return r.status === 0 ? r.stdout : "";
  };
  await page.run("document.querySelectorAll('[aria-label=設定] input[type=checkbox]')[1].click()");
  s = await until((s) => s.modal.type === "settings" && !s.modal.busy && s.modal.shellMenu?.zip.pointsHere);
  check(zipCommand().includes("unitypackage-tree-browser.exe"), "設定：.zip にも登録できる");
  await page.run("document.querySelectorAll('[aria-label=設定] input[type=checkbox]')[1].click()");
  s = await until((s) => s.modal.type === "settings" && !s.modal.busy && !s.modal.shellMenu?.zip.pointsHere);
  check(zipCommand() === "", "設定：.zip も外せる");
  await dispatch({ type: "escapePressed" });
  spawnSync("reg", ["delete", checkKey, "/f"], { encoding: "utf8" });

  // ツリーの一番上（パッケージ）のドラッグは、パッケージ名のフォルダーに入れて書き出す
  await dispatch({ type: "treeDragStarted", id: 0 });
  s = await until((s) => s.phase === "ready");
  const dragDirs = existsSync(dragRoot) ? readdirSync(dragRoot) : [];
  check(
    dragDirs.some((n) => existsSync(join(dragRoot, n, "sample", "Assets"))),
    "ツリーの一番上はパッケージ名のフォルダーに入れる（sample\\Assets）",
  );

  // パッケージ名のフォルダーを作って、Ctrl+E（選んだものが無いのですべて）
  const out2 = join(work, "out2");
  await dispatch({ type: "destChanged", text: out2 });
  await dispatch({ type: "destCommitted" });
  await dispatch({ type: "listBackgroundClicked" });
  await page.run("document.querySelector('.destbar .check input').click()");
  s = await until((s) => s.settings.packageFolder);
  await page.run("window.dispatchEvent(new KeyboardEvent('keydown', { key: 'e', ctrlKey: true, bubbles: true }))");
  s = await until((s) => s.phase === "ready" && existsSync(join(out2, "sample", "Assets")));
  check(true, "Ctrl+E でパッケージ名のフォルダーの下に全部展開（sample\\Assets）");
  await page.run("document.querySelector('.destbar .check input').click()");
  s = await until((s) => !s.settings.packageFolder);

  // 複数起動：引数でパッケージを渡すと、新しいウィンドウで開く。前のウィンドウの一時フォルダーは残す
  const second = startHidden(exe, {
    show: SW_SHOWNOACTIVATE,
    args: [pkg],
    // WebView2 のデータを共有するウィンドウどうしは、起動の引数をそろえる（違うと WebView2 を作れない）
    env: { WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}`, UPTB_PROFILE: join(work, "profile") },
  });
  let secondTitle = "";
  for (let i = 0; i < 100 && !secondTitle.startsWith("sample.unitypackage"); i++) {
    await sleep(200);
    secondTitle = windowTitle(second);
  }
  check(secondTitle === "sample.unitypackage - UnityPackage Tree Browser", `2つ目のウィンドウが引数のパッケージを開く（${secondTitle}）`);
  check(existsSync(dragRoot), "2つ目を起動しても、1つ目の一時フォルダーは消さない");
  closeWindow(second);
  await sleep(1000);

  // zip：中のファイルと unitypackage を1つのツリーに出す
  await dispatch({ type: "pathsDropped", paths: [setZip] });
  s = await until((s) => s.phase === "ready" && s.pkg?.zip);
  const zipNames = s.pkg.children[0].map((i) => s.pkg.nodes[i].name);
  check(JSON.stringify(zipNames) === JSON.stringify(["Sample", "image.png", "説明.txt"]), `zip：一覧（Shift_JIS の名前を読む）（${zipNames.join(",")}）`);
  check(windowTitle(pid) === "set.zip - UnityPackage Tree Browser", "zip：タイトル");
  const zipId = (n) => s.pkg.nodes.findIndex((x) => x.name === n);
  check(s.pkg.nodes[zipId("説明.txt")].mtime === Math.floor(new Date(2024, 1, 29, 12, 34, 56).getTime() / 1000), "zip：日時");
  await dispatch({ type: "rowClicked", id: zipId("説明.txt"), ctrl: false, shift: false });
  s = await until((s) => s.preview?.status === "done");
  check(s.preview.content.kind === "text" && s.preview.content.text.includes("サンプルの説明"), "zip：テキストのプレビュー");
  await dispatch({ type: "rowClicked", id: zipId("image.png"), ctrl: false, shift: false });
  s = await until((s) => s.preview?.status === "done" && s.preview.id === zipId("image.png"));
  check(s.preview.content.kind === "image", "zip：画像のプレビュー");
  await dispatch({ type: "treeNodeClicked", id: zipId("Sample") });
  s = await state();
  const inner = zipId("sample.unitypackage");
  check(s.pkg.nodes[inner].package && !s.pkg.nodes[inner].loaded, "zip：中の unitypackage は、はじめは開いていない");
  await dispatch({ type: "rowClicked", id: inner, ctrl: false, shift: false });
  await sleep(100);
  check((await text(".preview")).includes("ダブルクリックで中を開きます"), "zip：unitypackage を選ぶと開き方を案内する");
  await page.shot(join(outDir, "12-zip.png"));

  // 中の unitypackage を開く：解いた tar を一時フォルダーに書き、中へ移る
  await dispatch({ type: "rowDoubleClicked", id: inner });
  s = await until((s) => s.phase === "ready" && s.pkg.nodes[inner].loaded);
  check(s.pkg.nodes[s.folder].name === "Sample" && s.folder !== zipId("Sample"), `zip：開いて Assets/Sample へ移る（${s.pkg.nodes[s.folder].name}）`);
  const tempRoot = join(work, "profile", "temp", String(pid), "packages");
  const tars = existsSync(tempRoot) ? readdirSync(tempRoot, { recursive: true }).filter((n) => String(n).endsWith(".tar")) : [];
  check(tars.length === 1, `zip：解いた tar を一時フォルダーに置く（${tars.length}）`);
  const innerSample = s.folder;
  const innerLast = s.pkg.children[innerSample].at(-1);
  await dispatch({ type: "treeNodeClicked", id: innerLast });
  s = await state();
  const innerReadme = s.pkg.children[innerLast].find((i) => s.pkg.nodes[i].name === "readme.txt");
  await dispatch({ type: "rowClicked", id: innerReadme, ctrl: false, shift: false });
  s = await until((s) => s.preview?.status === "done" && s.preview.id === innerReadme);
  check(s.preview.content.kind === "text" && s.preview.content.text.includes("日本語のテキスト"), "zip：中の unitypackage のプレビュー");
  await page.shot(join(outDir, "13-zip-inner.png"));

  // 中の unitypackage の中で「すべて展開」：その unitypackage の中身だけ
  const out3 = join(work, "out3");
  await dispatch({ type: "destChanged", text: out3 });
  await dispatch({ type: "destCommitted" });
  await dispatch({ type: "extractAllClicked" });
  s = await until((s) => s.phase === "ready" && s.extracting === null && s.modal.type === "none");
  check(
    existsSync(join(out3, "Assets", "Sample", "Folder00")) && !existsSync(join(out3, "image.png")),
    "zip：unitypackage の中のすべて展開は、その中身だけ",
  );

  // zip の階層で選んで展開：ファイルと、unitypackage はファイルのまま
  const out4 = join(work, "out4");
  await dispatch({ type: "destChanged", text: out4 });
  await dispatch({ type: "destCommitted" });
  await dispatch({ type: "treeNodeClicked", id: 0 });
  s = await state();
  const top = s.pkg.children[0];
  await dispatch({ type: "rowClicked", id: top[0], ctrl: false, shift: false });
  await dispatch({ type: "rowClicked", id: top.at(-1), ctrl: false, shift: true });
  await dispatch({ type: "extractSelectedClicked" });
  s = await until((s) => s.phase === "ready" && s.extracting === null && s.modal.type === "none");
  const copied = join(out4, "Sample", "sample.unitypackage");
  check(
    existsSync(join(out4, "説明.txt")) && existsSync(join(out4, "image.png")) && existsSync(join(out4, "Sample", "small.unitypackage")),
    `zip：選んだものを展開（${existsSync(out4) ? readdirSync(out4).join(",") : "なし"}）`,
  );
  check(existsSync(copied) && statSync(copied).size === statSync(pkg).size, "zip：unitypackage はファイルのまま出す");
  check(readFileSync(join(out4, "説明.txt"), "utf8").includes("サンプルの説明"), "zip：中身");

  // ツリーからのドラッグ：unitypackage の入ったフォルダーは、ファイルのまま書き出す
  await dispatch({ type: "treeDragStarted", id: zipId("Sample") });
  s = await until((s) => s.phase === "ready");
  const zipDragged = readdirSync(dragRoot).some((n) => existsSync(join(dragRoot, n, "Sample", "sample.unitypackage")));
  check(zipDragged, "zip：ドラッグの書き出しも unitypackage はファイルのまま");

  // unitypackage が1つだけの zip は、開いた時点で中を出す
  await dispatch({ type: "pathsDropped", paths: [oneZip] });
  s = await until((s) => s.phase === "ready" && s.pkg?.name === "one.zip");
  const onePkg = s.pkg.nodes.findIndex((n) => n.package);
  check(s.pkg.nodes[onePkg].loaded && s.pkg.nodes[s.folder].name === "Sample", `zip：1つだけなら、はじめから中を出す（${s.pkg.nodes[s.folder].name}）`);
  await page.shot(join(outDir, "14-zip-one.png"));

  // 壊れたファイル
  await dispatch({ type: "pathsDropped", paths: [join(work, "profile", "config", "nothing.unitypackage")] });
  s = await until((s) => s.phase === "ready");
  check(s.notices.some((n) => n.kind === "error"), "開けないファイルは知らせる（前のパッケージはそのまま）");
  check(s.pkg !== null, "前のパッケージを残す");

  check(page.errors.length === 0, `画面のエラーなし ${page.errors.join(" / ")}`);

  const exited = async (p, seconds = 3) => {
    for (let i = 0; i < seconds * 10; i++) {
      await sleep(100);
      try {
        process.kill(p, 0);
      } catch {
        return true;
      }
    }
    return false;
  };
  // 閉じるものが何も無くても、既定では Esc で終了しない
  await dispatch({ type: "escapePressed" });
  check(!(await exited(pid, 1)), "既定では Esc で終了しない");
  // 設定でオンにすると、Esc で終了する
  await dispatch({ type: "settingsClicked" });
  await dispatch({ type: "settingToggled", key: "escQuits" });
  await dispatch({ type: "escapePressed" });
  s = await until((s) => s.modal.type === "none" && s.settings.escQuits);
  await dispatch({ type: "escapePressed" }).catch(() => {});
  check(await exited(pid), "設定でオンにすると Esc で終了する");

  // 次の起動：ウィンドウの位置と大きさ、最近のファイルを戻す。
  // 覚えた位置を書き換えて起動し、終了したときに同じ値を書き戻せば、戻せている
  const windowJson = join(work, "profile", "config", "window.json");
  check(existsSync(windowJson), "終了するとウィンドウの位置と大きさを書く");
  const placed = { left: 60, top: 60, right: 960, bottom: 700, maximized: false };
  writeFileSync(windowJson, JSON.stringify(placed));
  third = startHidden(exe, {
    show: SW_SHOWNOACTIVATE,
    env: { WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}`, UPTB_PROFILE: join(work, "profile") },
  });
  page.close();
  page = await connectPage(port, {
    ready: "typeof window.__uptbState === 'function' && window.__uptbState().phase !== 'starting'",
  });
  s = await state();
  check(
    s.recent[0]?.endsWith("one.zip") && s.recent.some((p) => p.endsWith("set.zip")) && s.recent.length <= 5,
    `最近開いたファイルを戻す（${s.recent.map((p) => p.split("\\").at(-1)).join(",")}）`,
  );
  check(s.settings.escQuits, "設定を戻す（Esc で終了する）");
  await dispatch({ type: "menuClicked", menu: "file" });
  await sleep(150);
  const recentItems = await page.run("[...document.querySelectorAll('.menubar__item')].map((b) => b.textContent)");
  check(recentItems.some((t) => t.startsWith("1 one.zip")), "ファイルのメニューに最近のファイル");
  await page.shot(join(outDir, "17-recent.png"));
  await dispatch({ type: "quitClicked" });
  check(await exited(third), "メニューの「終了」で終了する");
  const again = existsSync(windowJson) ? JSON.parse(readFileSync(windowJson, "utf8")) : null;
  check(JSON.stringify(again) === JSON.stringify(placed), `ウィンドウの位置と大きさを戻す（${JSON.stringify(again)}）`);
} catch (e) {
  failures.push(String(e));
  console.error(e);
} finally {
  if (page) {
    await page.shot(join(outDir, "last.png")).catch(() => {});
    page.close();
  }
  for (const p of [pid, third]) {
    try {
      if (p) closeWindow(p);
    } catch {
      // 終わっていれば、閉じるウィンドウは無い
    }
  }
  await sleep(1500);
  rmSync(work, { recursive: true, force: true, maxRetries: 5, retryDelay: 300 });
}
console.log(failures.length === 0 ? "すべて OK" : `NG が ${failures.length} 件`);
process.exit(failures.length === 0 ? 0 : 1);
