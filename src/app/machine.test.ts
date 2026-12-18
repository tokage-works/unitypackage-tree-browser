import { describe, expect, it } from "vitest";
import { type Event, initialState, PREVIEW_DELAY, type State, transition } from "./machine";
import type { CodeScanDto, ExtractRequest, NodeDto, PackageDto, Settings } from "./types";
import { buildCode, formatSize, versionLabel, viewModel } from "./viewmodel";

function node(parent: number, name: string, dir: boolean, extra: Partial<NodeDto> = {}): NodeDto {
  return {
    parent,
    name,
    dir,
    size: dir ? 0 : 100,
    files: dir ? 0 : 1,
    guid: "",
    meta: true,
    preview: false,
    mtime: 0,
    package: false,
    loaded: false,
    encrypted: false,
    ...extra,
  };
}

/** pkg / Assets / Chara / {Tex/, body.fbx, mat.mat(preview)}, Assets/readme.txt */
const PKG: PackageDto = {
  id: 7,
  path: "C:\\p\\test.unitypackage",
  name: "test.unitypackage",
  size: 1000,
  nodes: [
    node(-1, "test.unitypackage", true),
    node(0, "Assets", true),
    node(1, "Chara", true),
    node(2, "Tex", true),
    node(2, "body.fbx", false),
    node(2, "mat.mat", false, { preview: true }),
    node(1, "readme.txt", false),
    node(3, "face10.png", false),
    node(3, "face9.png", false),
  ],
  issues: { unsafePaths: 0, duplicates: 0, noPathname: 0 },
  zip: false,
  notices: [],
  recent: [],
};

const SETTINGS: Settings = {
  dest: "C:\\out",
  includeMeta: false,
  packageFolder: false,
  treeWidth: 240,
  previewWidth: 320,
  sort: { key: "name", desc: false },
  checkUpdates: true,
  escQuits: false,
};

function run(state: State, ...events: Event[]) {
  let s = state;
  const effects = [];
  for (const e of events) {
    const r = transition(s, e);
    s = r.state;
    effects.push(...r.effects);
  }
  return { state: s, effects };
}

const context = (startupPath: string | null = null): Event => ({
  type: "contextLoaded",
  context: { version: "0.1.0", build: null, settings: SETTINGS, notices: [], startupPath, update: null, recent: [] },
});

function opened(): State {
  return run(initialState, context(), { type: "pathsDropped", paths: [PKG.path] }, { type: "packageOpened", pkg: PKG })
    .state;
}

describe("開く", () => {
  it("落としたパッケージを開き、中身が1つのフォルダーなら降りる", () => {
    const r1 = run(initialState, context(), { type: "pathsDropped", paths: ["C:\\a.txt", PKG.path] });
    expect(r1.state.phase).toBe("opening");
    expect(r1.effects).toContainEqual({ type: "open", path: PKG.path });
    const r2 = transition(r1.state, { type: "packageOpened", pkg: PKG });
    expect(r2.state.phase).toBe("ready");
    expect(r2.state.folder).toBe(1);
    expect(r2.state.expanded).toEqual(expect.arrayContaining([0]));
    expect(r2.effects[0]).toMatchObject({ type: "loadKinds" });
  });

  it("起動の引数のパッケージを開く", () => {
    const r = run(initialState, context(PKG.path));
    expect(r.effects).toContainEqual({ type: "open", path: PKG.path });
  });

  it("開いている最中に別のものが来たら、中止して切り替える", () => {
    const r1 = run(initialState, context(), { type: "pathsDropped", paths: ["C:\\a.unitypackage"] });
    const r2 = run(r1.state, { type: "pathsDropped", paths: ["C:\\b.unitypackage"] }, { type: "pathsDropped", paths: ["C:\\c.unitypackage"] });
    expect(r2.effects).toEqual([{ type: "cancel" }]);
    expect(r2.state.pendingOpen).toBe("C:\\c.unitypackage");
    const r3 = transition(r2.state, { type: "openFailed", message: "中止しました" });
    expect(r3.effects).toEqual([{ type: "open", path: "C:\\c.unitypackage" }]);
    expect(r3.state.notices).toEqual([]);
  });

  it("展開中は開かない", () => {
    const s = run(opened(), { type: "rowClicked", id: 6, ctrl: false, shift: false }, { type: "extractSelectedClicked" }).state;
    expect(s.phase).toBe("extracting");
    const r = transition(s, { type: "pathsDropped", paths: ["C:\\x.unitypackage"] });
    expect(r.effects).toEqual([]);
    expect(r.state.phase).toBe("extracting");
  });
});

describe("選ぶ", () => {
  it("Shift で範囲を選び、Ctrl で足し引きする", () => {
    let s = run(opened(), { type: "treeNodeClicked", id: 2 }).state;
    s = run(s, { type: "rowClicked", id: 3, ctrl: false, shift: false }, { type: "rowClicked", id: 5, ctrl: false, shift: true }).state;
    expect(s.selection).toEqual([3, 4, 5]);
    s = run(s, { type: "rowClicked", id: 4, ctrl: true, shift: false }).state;
    expect(s.selection).toEqual([3, 5]);
  });

  it("数字は数として並べる", () => {
    const s = run(opened(), { type: "treeNodeClicked", id: 3 }, { type: "listKey", key: "home", shift: false, page: 1 }).state;
    expect(s.focus).toBe(8); // face9 が face10 より先
  });

  it("ファイルを1つ選ぶと、少し待ってからプレビューを読む", () => {
    const r = run(opened(), { type: "treeNodeClicked", id: 2 }, { type: "rowClicked", id: 4, ctrl: false, shift: false });
    expect(r.effects).toContainEqual({ type: "previewTimer", id: 4, ms: PREVIEW_DELAY });
    expect(r.effects).not.toContainEqual(expect.objectContaining({ type: "loadPreview" }));
    const t = transition(r.state, { type: "previewTimerFired", id: 4 });
    expect(t.effects).toEqual([{ type: "loadPreview", packageId: 7, id: 4 }]);
    const content = { kind: "text" as const, text: "hello", truncated: false };
    const s = transition(t.state, { type: "previewLoaded", id: 4, content }).state;
    expect(s.preview).toEqual({ id: 4, status: "done", content });
    expect(viewModel(s).preview?.body).toEqual({ kind: "text", name: "body.fbx", text: "hello", note: null, findings: null, marks: [], findingsNote: null });
  });

  it("待っている間に選び直したら、前のものは読まない", () => {
    let s = run(opened(), { type: "treeNodeClicked", id: 2 }, { type: "rowClicked", id: 4, ctrl: false, shift: false }).state;
    s = run(s, { type: "listKey", key: "down", shift: false, page: 1 }).state;
    expect(s.preview?.id).toBe(5);
    expect(transition(s, { type: "previewTimerFired", id: 4 }).effects).toEqual([]);
    // 遅れて届いた前の結果も捨てる
    const late = transition(s, { type: "previewLoaded", id: 4, content: { kind: "message", text: "x" } }).state;
    expect(late.preview).toEqual({ id: 5, status: "waiting", content: null });
  });

  it("Prefab は構成を出し、テキストに切り替えられる（切り替えは次のファイルにも残る）", () => {
    let s = run(opened(), { type: "treeNodeClicked", id: 2 }, { type: "rowClicked", id: 4, ctrl: false, shift: false }).state;
    s = transition(s, { type: "previewTimerFired", id: 4 }).state;
    const content = {
      kind: "outline" as const,
      rows: [
        { depth: 0, name: "Root", components: ["MeshFilter", "Spinner"], active: true, prefab: false, source: null },
        { depth: 1, name: "", components: [], active: false, prefab: false, source: null },
        { depth: 1, name: "Chair", components: ["BoxCollider"], active: true, prefab: true, source: "Chair.prefab" },
        { depth: 1, name: "Lost", components: [], active: true, prefab: true, source: null },
      ],
      rowsTruncated: false,
      text: "%YAML 1.1",
      truncated: true,
      shapes: 0,
      scene: { status: "idle" as const },
    };
    s = transition(s, { type: "previewLoaded", id: 4, content }).state;
    const body = viewModel(s).preview?.body;
    expect(body).toMatchObject({ kind: "outline", mode: "outline", note: "4 個のオブジェクト" });
    if (body?.kind !== "outline") throw new Error("構成になっていない");
    // 形を持つものが無いので、3D には切り替えられない
    expect(body.modes.map((m) => m.mode)).toEqual(["outline", "text"]);
    expect(body.rows).toEqual([
      { depth: 0, name: "Root", detail: "MeshFilter · Spinner", inactive: false, prefab: false },
      { depth: 1, name: "（名前なし）", detail: "", inactive: true, prefab: false },
      { depth: 1, name: "Chair", detail: "Prefab：Chair.prefab · BoxCollider", inactive: false, prefab: true },
      { depth: 1, name: "Lost", detail: "Prefab：パッケージにありません", inactive: false, prefab: true },
    ]);
    s = transition(s, { type: "previewModeChanged", mode: "text" }).state;
    expect(viewModel(s).preview?.body).toMatchObject({ mode: "text", text: "%YAML 1.1", textNote: "先頭の 512 KB だけを表示しています" });
    s = run(s, { type: "listKey", key: "down", shift: false, page: 1 }).state;
    expect(s.previewMode).toBe("text");
  });

  it("Prefab ははじめから 3D で、組み立てを読む。構成で見ている間は、次の Prefab の組み立てを読まない", () => {
    let s = run(opened(), { type: "treeNodeClicked", id: 2 }, { type: "rowClicked", id: 4, ctrl: false, shift: false }).state;
    s = transition(s, { type: "previewTimerFired", id: 4 }).state;
    const outline = (shapes: number) => ({
      kind: "outline" as const,
      rows: [{ depth: 0, name: "Chair", components: ["MeshFilter"], active: true, prefab: false, source: null }],
      rowsTruncated: false,
      text: "%YAML 1.1",
      truncated: false,
      shapes,
      scene: { status: "idle" as const },
    });
    expect(s.previewMode).toBe("3d");
    let r = transition(s, { type: "previewLoaded", id: 4, content: outline(2) });
    expect(r.effects).toEqual([{ type: "loadScene", packageId: 7, id: 4 }]);
    const body = viewModel(r.state).preview?.body;
    if (body?.kind !== "outline") throw new Error("構成になっていない");
    expect(body.modes.map((m) => m.label)).toEqual(["3D", "構成", "テキスト"]);
    expect(body).toMatchObject({ mode: "3d", view3d: { kind: "loading" } });
    // 読んでいる間に切り替え直しても、読み直さない
    expect(transition(transition(r.state, { type: "previewModeChanged", mode: "outline" }).state, { type: "previewModeChanged", mode: "3d" }).effects).toEqual([]);
    const data = new ArrayBuffer(8);
    // 前のファイルの知らせは捨てる
    expect(transition(r.state, { type: "previewSceneLoaded", id: 3, data }).state).toBe(r.state);
    s = transition(r.state, { type: "previewSceneLoaded", id: 4, data }).state;
    expect(viewModel(s).preview?.body).toMatchObject({ view3d: { kind: "ready", id: 4, data, caption: "描いています…" } });
    const drawn = transition(s, { type: "previewModelReady", id: 4, stats: { meshes: 3, triangles: 36, missing: 1, missingTextures: 0 } }).state;
    expect(viewModel(drawn).preview?.body).toMatchObject({
      view3d: { caption: "メッシュ 3 個 · 三角形 36 · パッケージに無いなどで出せなかったもの 1 個" },
    });
    const broken = transition(s, { type: "previewModelFailed", id: 4 }).state;
    expect(viewModel(broken).preview?.body).toMatchObject({ view3d: { kind: "failed", text: expect.stringContaining("読み込めませんでした") } });

    // 3D のまま次の Prefab を選ぶと、構成と一緒に組み立ても読む。読めなければ理由を出す
    s = run(drawn, { type: "listKey", key: "down", shift: false, page: 1 }).state;
    const next = s.preview?.id ?? -1;
    s = transition(s, { type: "previewTimerFired", id: next }).state;
    r = transition(s, { type: "previewLoaded", id: next, content: outline(1) });
    expect(r.effects).toEqual([{ type: "loadScene", packageId: 7, id: next }]);
    s = transition(r.state, { type: "previewSceneFailed", id: next, message: "3D で表示できる形がありません" }).state;
    expect(viewModel(s).preview?.body).toMatchObject({ view3d: { kind: "failed", text: "3D で表示できる形がありません" } });

    // 形を持つものが無いものは、3D のままでも構成を見せ、読みに行かない
    r = transition({ ...s, preview: { id: next, status: "loading", content: null } }, { type: "previewLoaded", id: next, content: outline(0) });
    expect(r.effects).toEqual([]);
    expect(viewModel(r.state).preview?.body).toMatchObject({ mode: "outline" });

    // 構成に切り替えたあとは、次の Prefab の組み立てを読まない。3D に戻したときに読む
    s = transition(r.state, { type: "previewModeChanged", mode: "outline" }).state;
    r = transition({ ...s, preview: { id: next, status: "loading", content: null } }, { type: "previewLoaded", id: next, content: outline(2) });
    expect(r.effects).toEqual([]);
    expect(transition(r.state, { type: "previewModeChanged", mode: "3d" }).effects).toEqual([{ type: "loadScene", packageId: 7, id: next }]);
  });

  it("3D モデルは、描けたらメッシュと三角形の数を、描けなければ理由を出す", () => {
    let s = run(opened(), { type: "treeNodeClicked", id: 2 }, { type: "rowClicked", id: 4, ctrl: false, shift: false }).state;
    s = transition(s, { type: "previewTimerFired", id: 4 }).state;
    const data = new ArrayBuffer(8);
    s = transition(s, { type: "previewLoaded", id: 4, content: { kind: "model", format: "fbx", data, stats: null } }).state;
    expect(viewModel(s).preview?.body).toMatchObject({ kind: "model", id: 4, format: "fbx", data, caption: "描いています…" });
    // 前のファイルの知らせは捨てる
    expect(transition(s, { type: "previewModelReady", id: 3, stats: { meshes: 1, triangles: 1, missing: 0, missingTextures: 0 } }).state).toBe(s);
    const ready = transition(s, { type: "previewModelReady", id: 4, stats: { meshes: 2, triangles: 12345, missing: 0, missingTextures: 0 } }).state;
    expect(viewModel(ready).preview?.body).toMatchObject({ caption: "メッシュ 2 個 · 三角形 12,345" });
    const empty = transition(s, { type: "previewModelReady", id: 4, stats: { meshes: 0, triangles: 0, missing: 0, missingTextures: 0 } }).state;
    expect(viewModel(empty).preview?.body).toMatchObject({ caption: expect.stringContaining("形がありません") });
    const failed = transition(s, { type: "previewModelFailed", id: 4 }).state;
    expect(viewModel(failed).preview?.body).toMatchObject({ kind: "message", text: expect.stringContaining("読み込めませんでした") });
  });

  it("フォルダーや複数を選んだら、プレビューは案内だけ", () => {
    let s = run(opened(), { type: "rowClicked", id: 2, ctrl: false, shift: false }).state;
    expect(s.preview).toBeNull();
    expect(viewModel(s).preview?.body).toEqual({ kind: "hint", text: "フォルダーです" });
    s = run(s, { type: "rowClicked", id: 6, ctrl: true, shift: false }).state;
    expect(viewModel(s).preview?.body).toEqual({ kind: "hint", text: "2 個を選んでいます" });
  });

  it("フォルダーを Enter で開き、Backspace で戻る", () => {
    let s = run(opened(), { type: "rowClicked", id: 2, ctrl: false, shift: false }, { type: "listKey", key: "enter", shift: false, page: 1 }).state;
    expect(s.folder).toBe(2);
    s = transition(s, { type: "listKey", key: "back", shift: false, page: 1 }).state;
    expect(s.folder).toBe(1);
  });
});

describe("展開", () => {
  it("選んだものを、今のフォルダーから見た形で展開する", () => {
    const r = run(opened(), { type: "rowClicked", id: 6, ctrl: false, shift: false }, { type: "extractSelectedClicked" });
    expect(r.effects).toContainEqual({
      type: "extract",
      request: { packageId: 7, base: 1, ids: [6], dest: "C:\\out", includeMeta: false, packageFolder: false, onConflict: "ask" },
    });
  });

  it("同じ名前があれば確かめてから、選んだやり方で出し直す", () => {
    const s = run(opened(), { type: "extractAllClicked" }).state;
    const r1 = transition(s, { type: "extractFinished", outcome: { kind: "conflicts", count: 2, samples: ["a", "b"] } });
    expect(r1.state.modal).toMatchObject({ type: "conflict", count: 2 });
    expect(r1.state.phase).toBe("ready");
    const r2 = transition(r1.state, { type: "conflictChosen", choice: "skip" });
    expect(r2.effects).toEqual([
      { type: "extract", request: { packageId: 7, base: 0, ids: [1], dest: "C:\\out", includeMeta: false, packageFolder: false, onConflict: "skip" } },
    ]);
    const r3 = transition(r2.state, {
      type: "extractFinished",
      outcome: { kind: "done", written: 3, skipped: 2, missing: 0, dest: "C:\\out" },
    });
    expect(r3.state.phase).toBe("ready");
    expect(r3.state.notices.at(-1)).toMatchObject({ kind: "info", reveal: "C:\\out" });
  });

  it("展開先が無ければ選ばせる", () => {
    const s = { ...opened(), destDraft: "  " };
    const r = transition(s, { type: "extractAllClicked" });
    expect(r.effects).toEqual([{ type: "pickDest", current: "" }]);
    expect(r.state.phase).toBe("ready");
  });

  it("中止したら中止の知らせだけを出す", () => {
    const s = run(opened(), { type: "extractAllClicked" }, { type: "cancelClicked" }).state;
    const r = transition(s, { type: "extractFailed", message: "中止しました" });
    expect(r.state.phase).toBe("ready");
    expect(r.state.notices.at(-1)).toMatchObject({ kind: "info", text: "展開を中止しました" });
  });
});

describe("ドラッグ", () => {
  it("選んでいない行をつかんだら、その行だけをドラッグする", () => {
    const s = run(opened(), { type: "treeNodeClicked", id: 2 }, { type: "rowClicked", id: 4, ctrl: false, shift: false }).state;
    const r = transition(s, { type: "rowDragStarted", id: 3 });
    expect(r.state.phase).toBe("dragging");
    expect(r.state.selection).toEqual([3]);
    expect(r.effects).toContainEqual({ type: "drag", request: { packageId: 7, base: 2, ids: [3], includeMeta: false, packageFolder: false } });
  });

  it("ドラッグ中に自分の上へ落ちたものは開かない", () => {
    const s = run(opened(), { type: "rowDragStarted", id: 6 }).state;
    const r = transition(s, { type: "pathsDropped", paths: ["C:\\Temp\\readme.txt"] });
    expect(r.effects).toEqual([]);
    expect(r.state.phase).toBe("dragging");
    expect(transition(r.state, { type: "dragFinished", outcome: { dropped: true, released: false } }).state.phase).toBe("ready");
  });

  it("展開中はドラッグを始めない", () => {
    const s = run(opened(), { type: "extractAllClicked" }).state;
    expect(transition(s, { type: "rowDragStarted", id: 6 }).effects).toEqual([]);
  });

  it("ツリーのフォルダーは、親から下の形で中身ごとドラッグし、選択と今のフォルダーは変えない", () => {
    const s = run(opened(), { type: "rowClicked", id: 3, ctrl: false, shift: false }).state;
    const r = transition(s, { type: "treeDragStarted", id: 2 });
    expect(r.state.phase).toBe("dragging");
    expect(r.state.folder).toBe(s.folder);
    expect(r.state.selection).toEqual(s.selection);
    expect(r.effects).toEqual([{ type: "drag", request: { packageId: 7, base: 1, ids: [2], includeMeta: false, packageFolder: false } }]);
  });

  it("ツリーの一番上（パッケージ）は、中身を全部パッケージ名のフォルダーに入れてドラッグする", () => {
    const r = transition(opened(), { type: "treeDragStarted", id: 0 });
    expect(r.effects).toEqual([{ type: "drag", request: { packageId: 7, base: 0, ids: [1], includeMeta: false, packageFolder: true } }]);
  });

  it("処理中とファイルの番号では、ツリーからのドラッグを始めない", () => {
    const busy = run(opened(), { type: "extractAllClicked" }).state;
    expect(transition(busy, { type: "treeDragStarted", id: 2 }).effects).toEqual([]);
    expect(transition(opened(), { type: "treeDragStarted", id: 4 }).effects).toEqual([]);
  });
});

describe("展開先へ展開（Ctrl+E）とパッケージ名のフォルダー", () => {
  const extractOf = (effects: { type: string }[]) =>
    effects.find((e): e is { type: "extract"; request: ExtractRequest } => e.type === "extract")?.request;

  it("選んだものがあればそれだけ、無ければすべてを展開する", () => {
    const picked = run(opened(), { type: "rowClicked", id: 6, ctrl: false, shift: false }, { type: "extractShortcutPressed" });
    expect(extractOf(picked.effects)).toMatchObject({ base: 1, ids: [6] });
    const all = run(opened(), { type: "listBackgroundClicked" }, { type: "extractShortcutPressed" });
    expect(extractOf(all.effects)).toMatchObject({ base: 0, ids: [1] });
  });

  it("ダイアログを開いている間と処理中は何もしない", () => {
    const about = run(opened(), { type: "aboutClicked" }).state;
    expect(transition(about, { type: "extractShortcutPressed" }).effects).toEqual([]);
    // バージョン情報のリンクは、出している間だけ開く
    expect(transition(about, { type: "linkClicked", link: "booth" }).effects).toEqual([{ type: "openLink", link: "booth" }]);
    expect(transition(opened(), { type: "linkClicked", link: "x" }).effects).toEqual([]);
    const busy = run(opened(), { type: "extractAllClicked" }).state;
    expect(transition(busy, { type: "extractShortcutPressed" }).effects).toEqual([]);
  });

  it("チェックを入れると保存し、展開の依頼に載せる", () => {
    const r = run(opened(), { type: "packageFolderToggled" });
    expect(r.state.settings.packageFolder).toBe(true);
    expect(r.effects).toContainEqual({ type: "saveSettings", settings: r.state.settings });
    expect(extractOf(transition(r.state, { type: "extractAllClicked" }).effects)?.packageFolder).toBe(true);
  });
});

describe("設定（右クリックのメニュー）", () => {
  const hereItem = { registered: "C:\\a\\uptb.exe", pointsHere: true, thisExe: "C:\\a\\uptb.exe" };
  const noneItem = { registered: null, pointsHere: false, thisExe: "C:\\a\\uptb.exe" };
  const here = { unitypackage: hereItem, zip: noneItem };
  const none = { unitypackage: noneItem, zip: noneItem };
  const toggle = (target: "unitypackage" | "zip" = "unitypackage"): Event => ({ type: "shellMenuToggled", target });

  it("開くと状態を読み、切り替えは読み終わってから1回だけ頼む", () => {
    const opened1 = run(opened(), { type: "settingsClicked" });
    expect(opened1.effects).toEqual([{ type: "loadShellMenu" }]);
    // 読み込む前は切り替えられない
    expect(transition(opened1.state, toggle()).effects).toEqual([]);
    const loaded = transition(opened1.state, { type: "shellMenuLoaded", status: none }).state;
    const r = run(loaded, toggle(), toggle());
    expect(r.effects).toEqual([{ type: "setShellMenu", target: "unitypackage", enabled: true }]);
    const done = transition(r.state, { type: "shellMenuLoaded", status: here }).state;
    expect(transition(done, toggle()).effects).toEqual([{ type: "setShellMenu", target: "unitypackage", enabled: false }]);
    // .zip は別に切り替える（既定では入っていない）
    expect(transition(done, toggle("zip")).effects).toEqual([{ type: "setShellMenu", target: "zip", enabled: true }]);
    const items = viewModel(done).settings?.items ?? [];
    expect(items.map((i) => [i.target, i.checked])).toEqual([
      ["unitypackage", true],
      ["zip", false],
    ]);
  });

  it("別の場所の exe が登録されていたら、この exe に登録し直す", () => {
    const other = { registered: "D:\\old\\uptb.exe", pointsHere: false, thisExe: "C:\\a\\uptb.exe" };
    const status = { unitypackage: other, zip: noneItem };
    const s = run(opened(), { type: "settingsClicked" }, { type: "shellMenuLoaded", status }).state;
    expect(transition(s, toggle()).effects).toEqual([{ type: "setShellMenu", target: "unitypackage", enabled: true }]);
    expect(viewModel(s).settings?.items[0].otherExe).toBe("D:\\old\\uptb.exe");
  });

  it("失敗したら知らせて読み直す。Esc で閉じ、終了はしない", () => {
    const s = run(opened(), { type: "settingsClicked" }, { type: "shellMenuLoaded", status: none }, toggle()).state;
    const failed = transition(s, { type: "shellMenuFailed", message: "登録できませんでした" });
    expect(failed.state.notices.at(-1)?.kind).toBe("error");
    expect(failed.effects).toEqual([{ type: "loadShellMenu" }]);
    const esc = transition(failed.state, { type: "escapePressed" });
    expect(esc.state.modal.type).toBe("none");
    expect(esc.effects).toEqual([]);
  });
});

describe("ESC", () => {
  it("開いているものを順に閉じ、何も無ければ、設定でオンのときだけ終了する", () => {
    let r = run(opened(), { type: "menuClicked", menu: "file" }, { type: "escapePressed" });
    expect(r.state.menu).toBeNull();
    expect(r.effects).toEqual([]);
    r = run(r.state, { type: "aboutClicked" }, { type: "escapePressed" });
    expect(r.state.modal.type).toBe("none");
    expect(r.effects).toEqual([]);
    r = run(r.state, { type: "filterChanged", text: "abc" }, { type: "escapePressed" });
    expect(r.state.filter).toBe("");
    expect(r.effects).toEqual([]);
    // 既定では終了しない
    expect(transition(r.state, { type: "escapePressed" }).effects).toEqual([]);
    const on = run(r.state, { type: "settingsClicked" }, { type: "settingToggled", key: "escQuits" });
    expect(on.effects).toContainEqual({ type: "saveSettings", settings: { ...SETTINGS, escQuits: true } });
    const closed = run(on.state, { type: "escapePressed" }).state;
    expect(closed.modal.type).toBe("none");
    expect(transition(closed, { type: "escapePressed" }).effects).toEqual([{ type: "quit" }]);
    expect(viewModel(closed).menu.quitShortcut).toBe("Esc");
    expect(viewModel(r.state).menu.quitShortcut).toBeNull();
  });

  it("処理中は終了せずに中止する", () => {
    const s = run(opened(), { type: "extractAllClicked" }).state;
    expect(transition(s, { type: "escapePressed" }).effects).toEqual([{ type: "cancel" }]);
    expect(transition(s, { type: "quitClicked" }).effects).toEqual([]);
  });
});

describe("自動更新", () => {
  it("知らせを受けたらボタンを出し、押すと1回だけ頼む", () => {
    const s = run(opened(), { type: "updateReady", version: "0.2.0" }).state;
    expect(s.update).toBe("0.2.0");
    const r = run(s, { type: "updateClicked" }, { type: "updateClicked" });
    expect(r.effects).toEqual([{ type: "applyUpdate" }]);
    // 失敗したら知らせて、もう一度押せる
    const failed = transition(r.state, { type: "updateFailed", message: "更新を始められませんでした" }).state;
    expect(failed.notices.at(-1)?.kind).toBe("error");
    expect(transition(failed, { type: "updateClicked" }).effects).toEqual([{ type: "applyUpdate" }]);
  });

  it("処理中は更新を始めない", () => {
    const s = run(opened(), { type: "updateReady", version: "0.2.0" }, { type: "extractAllClicked" }).state;
    expect(transition(s, { type: "updateClicked" }).effects).toEqual([]);
  });

  it("新しい版が無ければ何もしない", () => {
    expect(transition(opened(), { type: "updateClicked" }).effects).toEqual([]);
  });
});

describe("表示", () => {
  it("大きさは KB で切り上げる", () => {
    expect(formatSize(0)).toBe("0 KB");
    expect(formatSize(1)).toBe("1 KB");
    expect(formatSize(1536 * 1024)).toBe("1,536 KB");
  });

  it("開発中のビルドはそう書く", () => {
    expect(versionLabel("0.1.0", null)).toBe("v0.1.0 · 開発中");
    expect(
      versionLabel("0.1.0", { version: "0.1.0", builtAt: Date.UTC(2026, 0, 1, 0, 36), commit: "abc1234", dirty: true }),
    ).toBe("v0.1.0 · ビルド 00010 · abc1234（未コミットの変更あり）");
  });

  it("ビルドの記号は時刻を出さず、文字の順に並べると古い順になる", () => {
    const times = [
      Date.UTC(2025, 5, 1),
      Date.UTC(2026, 0, 1, 0, 9),
      Date.UTC(2026, 0, 1, 0, 10),
      Date.UTC(2026, 11, 15, 3, 21),
      Date.UTC(2026, 11, 15, 3, 22),
      Date.UTC(2040, 0, 1),
      Date.UTC(2100, 0, 1),
    ];
    const codes = times.map(buildCode);
    for (const c of codes) expect(c).toMatch(/^[0-9A-Z]{5}$/);
    expect(codes[0]).toBe("00000");
    expect([...codes].sort()).toEqual(codes);
    expect(new Set(codes).size).toBe(codes.length);
  });
});

describe("ツリーのキー操作", () => {
  const key = (k: "up" | "down" | "left" | "right" | "home" | "end" | "pageUp" | "pageDown"): Event => ({
    type: "treeKey",
    key: k,
    page: 10,
  });

  it("上下で見えているフォルダーを移る", () => {
    // 開いた直後は Assets（1）で、Assets 自体は閉じている。見えているのは pkg・Assets
    let s = opened();
    expect(s.folder).toBe(1);
    s = transition(s, key("down")).state;
    expect(s.folder).toBe(1);
    s = run(s, { type: "treeToggleClicked", id: 1 }, key("down")).state;
    expect(s.folder).toBe(2);
    s = transition(s, key("down")).state;
    expect(s.folder).toBe(2); // Chara は閉じているので、その下へは行かない
    s = transition(s, key("home")).state;
    expect(s.folder).toBe(0);
    s = transition(s, key("end")).state;
    expect(s.folder).toBe(2);
    s = transition(s, key("pageUp")).state;
    expect(s.folder).toBe(0);
  });

  it("右で開き、もう一度右で最初の子へ。左で閉じ、もう一度左で親へ", () => {
    let s = run(opened(), key("right")).state;
    expect(s.expanded).toContain(1);
    expect(s.folder).toBe(1);
    s = run(s, key("right")).state;
    expect(s.folder).toBe(2);
    s = run(s, key("right"), key("right")).state;
    expect(s.folder).toBe(3);
    s = transition(s, key("left")).state;
    expect(s.folder).toBe(2); // Tex には子が無いので親へ
    s = transition(s, key("left")).state;
    expect(s.expanded).not.toContain(2);
    expect(s.folder).toBe(2);
    s = transition(s, key("left")).state;
    expect(s.folder).toBe(1);
  });

  it("子の無いフォルダーで右を押しても何も起きない", () => {
    const s = run(opened(), { type: "treeNodeClicked", id: 3 }).state;
    const r = transition(s, key("right"));
    expect(r.state).toBe(s);
  });

  it("今のフォルダーが閉じた中に隠れていたら、見えている祖先から動く", () => {
    let s = run(opened(), { type: "treeNodeClicked", id: 3 }, { type: "treeToggleClicked", id: 1 }).state;
    expect(s.folder).toBe(3);
    s = transition(s, key("up")).state;
    expect(s.folder).toBe(0);
  });
});

describe("zip", () => {
  /** set.zip / {README.txt, A.unitypackage, Sub/B.unitypackage(パスワード付き)} */
  const ZIP: PackageDto = {
    ...PKG,
    id: 9,
    path: "C:\\p\\set.zip",
    name: "set.zip",
    zip: true,
    nodes: [
      node(-1, "set.zip", true),
      node(0, "README.txt", false, { preview: true }),
      node(0, "A.unitypackage", true, { package: true, size: 500, files: 1 }),
      node(0, "Sub", true),
      node(3, "B.unitypackage", true, { package: true, size: 300, files: 1, encrypted: true }),
    ],
  };
  const INNER = {
    node: 2,
    start: 5,
    nodes: [node(2, "Assets", true), node(5, "Chara", true), node(6, "x.png", false)],
    issues: { unsafePaths: 0, duplicates: 0, noPathname: 0 },
  };
  const openZip = () =>
    run(initialState, context(), { type: "pathsDropped", paths: [ZIP.path] }, { type: "packageOpened", pkg: ZIP }).state;

  it("開いていない unitypackage を押すと開き、つないでから中へ移る", () => {
    const s = openZip();
    expect(s.folder).toBe(0);
    expect(viewModel(s).tree?.rows.find((r) => r.id === 2)?.hasChildren).toBe(true);
    const r = transition(s, { type: "treeNodeClicked", id: 2 });
    expect(r.state.phase).toBe("loadingInner");
    expect(r.effects).toEqual([{ type: "openInner", packageId: 9, id: 2 }]);
    expect(viewModel(r.state).progress?.label).toBe("unitypackage を開いています");
    // 読み込み中は、重ねて開かない
    expect(transition(r.state, { type: "treeNodeClicked", id: 2 }).effects).toEqual([]);

    const done = transition(r.state, { type: "innerLoaded", inner: INNER });
    expect(done.state.phase).toBe("ready");
    expect(done.state.pkg?.nodes[2].loaded).toBe(true);
    // 1つだけの子フォルダーはたどる
    expect(done.state.folder).toBe(6);
    // パスのコピーは、開いた unitypackage の中のパス
    const copy = run(done.state, { type: "contextMenuRequested", area: "list", id: 7, x: 0, y: 0 }, {
      type: "contextMenuChosen",
      action: "copyPath",
    });
    expect(copy.effects).toContainEqual({ type: "copyText", text: "Assets/Chara/x.png", what: "パス" });
    // 2回目は読み直さずに移る
    const again = transition(done.state, { type: "treeNodeClicked", id: 2 });
    expect(again.effects).toEqual([]);
    expect(again.state.folder).toBe(2);
  });

  it("行のダブルクリックと Enter でも開く", () => {
    const s = openZip();
    expect(transition(s, { type: "rowDoubleClicked", id: 2 }).effects).toEqual([{ type: "openInner", packageId: 9, id: 2 }]);
  });

  it("パスワード付きは開かずに知らせる", () => {
    const s = openZip();
    const r = transition(s, { type: "treeNodeClicked", id: 4 });
    expect(r.effects).toEqual([]);
    expect(r.state.phase).toBe("ready");
    expect(r.state.notices.at(-1)?.kind).toBe("error");
  });

  it("失敗したら知らせ、中止したときは知らせない", () => {
    const loading = transition(openZip(), { type: "treeNodeClicked", id: 2 }).state;
    const failed = transition(loading, { type: "innerFailed", message: "壊れています" }).state;
    expect(failed.phase).toBe("ready");
    expect(failed.notices.at(-1)?.text).toBe("壊れています");
    const cancelled = run(loading, { type: "cancelClicked" }, { type: "innerFailed", message: "中止しました" }).state;
    expect(cancelled.phase).toBe("ready");
    expect(cancelled.notices.length).toBe(loading.notices.length);
  });

  it("読み込み中に別のファイルが落とされたら、中止して開き直す", () => {
    const loading = transition(openZip(), { type: "treeNodeClicked", id: 2 }).state;
    const r = transition(loading, { type: "pathsDropped", paths: ["C:\\other.unitypackage"] });
    expect(r.effects).toEqual([{ type: "cancel" }]);
    const next = transition(r.state, { type: "innerFailed", message: "中止しました" });
    expect(next.state.phase).toBe("opening");
    expect(next.effects).toEqual([{ type: "open", path: "C:\\other.unitypackage" }]);
  });

  it("すべて展開：unitypackage の中にいればその中身、zip の階層なら zip の中身", () => {
    const top = run(openZip(), { type: "extractAllClicked" });
    expect(top.effects[0]).toMatchObject({ type: "extract", request: { base: 0, ids: [2, 3, 1] } });
    const inside = run(openZip(), { type: "treeNodeClicked", id: 2 }, { type: "innerLoaded", inner: INNER }, {
      type: "extractAllClicked",
    });
    expect(inside.effects.find((e) => e.type === "extract")).toMatchObject({ request: { base: 2, ids: [5] } });
  });

  it("unitypackage が1つだけで開いてあれば、はじめから中を出す", () => {
    const one: PackageDto = {
      ...ZIP,
      nodes: [
        node(-1, "one.zip", true),
        node(0, "A.unitypackage", true, { package: true, loaded: true }),
        node(1, "Assets", true),
        node(2, "x.png", false),
        node(0, "README.txt", false),
      ],
    };
    const s = run(initialState, context(), { type: "pathsDropped", paths: [one.path] }, { type: "packageOpened", pkg: one }).state;
    expect(s.folder).toBe(2);
  });

  it("落とされたものは .unitypackage、.zip の順に選ぶ", () => {
    const r = run(initialState, context(), { type: "pathsDropped", paths: ["C:\\a.txt", "C:\\b.zip", "C:\\c.unitypackage"] });
    expect(r.effects).toContainEqual({ type: "open", path: "C:\\c.unitypackage" });
    const z = run(initialState, context(), { type: "pathsDropped", paths: ["C:\\a.txt", "C:\\b.ZIP"] });
    expect(z.effects).toContainEqual({ type: "open", path: "C:\\b.ZIP" });
  });

  it("開いたときのお知らせを出す", () => {
    const notices = [{ kind: "info" as const, text: "この zip には unitypackage が入っていません" }];
    const s = run(initialState, context(), { type: "pathsDropped", paths: [ZIP.path] }, {
      type: "packageOpened",
      pkg: { ...ZIP, notices },
    }).state;
    expect(s.notices.at(-1)?.text).toBe("この zip には unitypackage が入っていません");
  });
});

describe("右クリックメニュー", () => {
  const menu = (s: State) => viewModel(s).contextMenu;
  const enabled = (s: State) => menu(s)?.items.filter((i) => i.enabled).map((i) => i.action);

  it("選んでいない行は先にその行だけを選び、名前をコピーする", () => {
    const r = run(opened(), { type: "contextMenuRequested", area: "list", id: 6, x: 10, y: 20 });
    expect(r.state.selection).toEqual([6]);
    expect(menu(r.state)).toMatchObject({ x: 10, y: 20 });
    // GUID の無いものは GUID をコピーできない
    expect(enabled(r.state)).toEqual(["open", "extract", "copyName", "copyPath"]);
    const c = transition(r.state, { type: "contextMenuChosen", action: "copyName" });
    expect(c.state.contextMenu).toBeNull();
    expect(c.effects).toEqual([{ type: "copyText", text: "readme.txt", what: "名前" }]);
    expect(transition(c.state, { type: "copied", what: "名前" }).state.notices.at(-1)?.text).toBe("名前をコピーしました");
  });

  it("選んだものの上なら選択を変えず、全部のパスをコピーする。2つ以上なら開けない", () => {
    const s = run(
      opened(),
      { type: "rowClicked", id: 2, ctrl: false, shift: false },
      { type: "rowClicked", id: 6, ctrl: true, shift: false },
      { type: "contextMenuRequested", area: "list", id: 6, x: 0, y: 0 },
    ).state;
    expect(s.selection).toEqual([2, 6]);
    expect(enabled(s)).not.toContain("open");
    expect(transition(s, { type: "contextMenuChosen", action: "copyPath" }).effects).toEqual([
      { type: "copyText", text: "Assets/Chara\r\nAssets/readme.txt", what: "パス" },
    ]);
  });

  it("GUID のあるものは GUID をコピーできる", () => {
    const pkg = { ...PKG, nodes: PKG.nodes.map((n, i) => (i === 6 ? { ...n, guid: "0123abcd" } : n)) };
    const s = run(initialState, context(), { type: "pathsDropped", paths: [PKG.path] }, { type: "packageOpened", pkg }, {
      type: "contextMenuRequested",
      area: "list",
      id: 6,
      x: 0,
      y: 0,
    }).state;
    expect(transition(s, { type: "contextMenuChosen", action: "copyGuid" }).effects).toEqual([
      { type: "copyText", text: "0123abcd", what: "GUID" },
    ]);
  });

  it("余白では選択を外し、すべて展開だけを出す", () => {
    const s = run(
      opened(),
      { type: "rowClicked", id: 6, ctrl: false, shift: false },
      { type: "contextMenuRequested", area: "list", id: null, x: 0, y: 0 },
    ).state;
    expect(s.selection).toEqual([]);
    expect(menu(s)?.items.map((i) => i.action)).toEqual(["extractAll"]);
    const r = transition(s, { type: "contextMenuChosen", action: "extractAll" });
    expect(r.effects[0]).toMatchObject({ type: "extract", request: { base: 0 } });
  });

  it("ツリーの行：開くとそのフォルダーへ、展開はそのフォルダーを中身ごと", () => {
    const s = run(opened(), { type: "contextMenuRequested", area: "tree", id: 2, x: 0, y: 0 }).state;
    expect(s.selection).toEqual([]);
    expect(transition(s, { type: "contextMenuChosen", action: "open" }).state.folder).toBe(2);
    expect(transition(s, { type: "contextMenuChosen", action: "extract" }).effects[0]).toMatchObject({
      type: "extract",
      request: { base: 1, ids: [2] },
    });
  });

  it("Esc で閉じる。処理中は開く・展開を押せない", () => {
    const s = run(opened(), { type: "contextMenuRequested", area: "list", id: 6, x: 0, y: 0 }).state;
    const esc = transition(s, { type: "escapePressed" });
    expect(esc.state.contextMenu).toBeNull();
    expect(esc.effects).toEqual([]);
    const busy = run(opened(), { type: "extractAllClicked" }, { type: "contextMenuRequested", area: "list", id: 6, x: 0, y: 0 });
    expect(enabled(busy.state)).toEqual(["copyName", "copyPath"]);
    expect(transition(busy.state, { type: "contextMenuChosen", action: "open" }).effects).toEqual([]);
  });
});

describe("Unity のプロジェクトへの展開", () => {
  const asked = () =>
    run(opened(), { type: "extractAllClicked" }, { type: "extractFinished", outcome: { kind: "unityProject", root: "C:\\Proj" } })
      .state;

  it("確かめのダイアログを出す", () => {
    const s = asked();
    expect(s.phase).toBe("ready");
    expect(s.modal).toMatchObject({ type: "unityMeta", root: "C:\\Proj" });
  });

  it(".meta も出すなら、設定もオンにして同じ依頼をやり直す", () => {
    const r = transition(asked(), { type: "unityMetaChosen", choice: "withMeta" });
    expect(r.state.phase).toBe("extracting");
    expect(r.state.settings.includeMeta).toBe(true);
    expect(r.effects).toEqual([
      { type: "extract", request: expect.objectContaining({ includeMeta: true, base: 0 }) },
      { type: "saveSettings", settings: { ...SETTINGS, includeMeta: true } },
    ]);
  });

  it(".meta なしなら確かめ済みとしてやり直し、やめる・Esc では何もしない", () => {
    const r = transition(asked(), { type: "unityMetaChosen", choice: "withoutMeta" });
    expect(r.effects).toEqual([{ type: "extract", request: expect.objectContaining({ includeMeta: false, unityChecked: true }) }]);
    expect(r.state.settings.includeMeta).toBe(false);
    for (const e of [{ type: "unityMetaChosen", choice: "cancel" } as const, { type: "escapePressed" } as const]) {
      const c = transition(asked(), e);
      expect(c.state.modal.type).toBe("none");
      expect(c.effects).toEqual([]);
    }
  });
});

describe("覚えておくもの", () => {
  it("起動時に幅・並べ方・最近のファイルを戻す", () => {
    const settings = { ...SETTINGS, treeWidth: 300, previewWidth: 400, sort: { key: "size" as const, desc: true } };
    const s = transition(initialState, {
      type: "contextLoaded",
      context: { version: "0.1.0", build: null, settings, notices: [], startupPath: null, update: null, recent: ["C:\\a.zip"] },
    }).state;
    expect([s.treeWidth, s.previewWidth]).toEqual([300, 400]);
    expect(s.sort).toEqual({ key: "size", desc: true });
    expect(viewModel(s).menu.recent).toEqual([{ path: "C:\\a.zip", label: "1 a.zip" }]);
  });

  it("幅は離したときだけ保存する", () => {
    const moved = run(opened(), { type: "treeResized", width: 280 }, { type: "previewResized", width: 360 });
    expect(moved.effects).toEqual([]);
    const r = transition(moved.state, { type: "resizeEnded" });
    expect(r.effects).toEqual([{ type: "saveSettings", settings: { ...SETTINGS, treeWidth: 280, previewWidth: 360 } }]);
    expect(transition(r.state, { type: "resizeEnded" }).effects).toEqual([]);
  });

  it("並べ方を変えたら保存する", () => {
    const r = run(opened(), { type: "sortClicked", key: "size" }, { type: "sortClicked", key: "size" });
    expect(r.effects.at(-1)).toEqual({ type: "saveSettings", settings: { ...SETTINGS, sort: { key: "size", desc: true } } });
  });

  it("最近のファイルから開き、開いたら一覧を差し替える", () => {
    const r = run(opened(), { type: "recentClicked", path: "C:\\b.unitypackage" });
    expect(r.state.phase).toBe("opening");
    expect(r.effects).toEqual([{ type: "open", path: "C:\\b.unitypackage" }]);
    const done = transition(r.state, { type: "packageOpened", pkg: { ...PKG, recent: ["C:\\b.unitypackage", PKG.path] } });
    expect(done.state.recent).toEqual(["C:\\b.unitypackage", PKG.path]);
  });

  it("新しい版を確かめるかを、設定のダイアログで切り替える", () => {
    const r = run(opened(), { type: "settingsClicked" }, { type: "settingToggled", key: "checkUpdates" });
    expect(r.effects).toContainEqual({ type: "saveSettings", settings: { ...SETTINGS, checkUpdates: false } });
    expect(viewModel(r.state).settings?.checkUpdates).toBe(false);
    // 設定のダイアログの外では変えない
    expect(transition(opened(), { type: "settingToggled", key: "checkUpdates" }).effects).toEqual([]);
  });
});
describe("スクリプト・DLL などの注意", () => {
  /** code.unitypackage / Assets / {Editor/{Tool.cs, lib.dll}, Tex/a.png, setup.bat, Scripts.cs/（フォルダー）} */
  const CODE: PackageDto = {
    ...PKG,
    nodes: [
      node(-1, "code.unitypackage", true),
      node(0, "Assets", true),
      node(1, "Editor", true),
      node(2, "Tool.cs", false),
      node(2, "lib.DLL", false),
      node(1, "Tex", true),
      node(5, "a.png", false),
      node(1, "setup.bat", false),
      node(1, "Scripts.cs", true),
    ],
  };
  const openCode = () =>
    run(initialState, context(), { type: "pathsDropped", paths: [CODE.path] }, { type: "packageOpened", pkg: CODE })
      .state;

  it("入っていなければ出さない", () => {
    expect(viewModel(opened()).status.codeWarning).toBeNull();
  });

  it("種類ごとに数える（大文字の拡張子も数え、フォルダーは数えない）", () => {
    const w = viewModel(openCode()).status.codeWarning;
    expect(w?.label).toBe("⚠ スクリプト 1・DLL 1・実行ファイル 1 が入っています · 調べています…");
    expect(w?.enabled).toBe(true);
    expect(w?.active).toBe(false);
  });

  it("押すと、全体からそれだけを場所つきで出し、Esc でふつうの一覧に戻る", () => {
    const s = openCode();
    const r = transition(s, { type: "codeWarningClicked" });
    const vm = viewModel(r.state);
    expect(vm.list?.rows.map((x) => x.name)).toEqual(["lib.DLL", "setup.bat", "Tool.cs"]);
    expect(vm.list?.showLocation).toBe(true);
    expect(vm.list?.rows.find((x) => x.name === "Tool.cs")?.location).toBe("Assets/Editor");
    expect(vm.status.codeWarning?.active).toBe(true);
    expect(vm.toolbar.canUp).toBe(true);
    const back = transition(r.state, { type: "escapePressed" }).state;
    expect(back.codeOnly).toBe(false);
    expect(viewModel(back).status.codeWarning?.active).toBe(false);
  });

  it("フォルダーを移ると、ふつうの一覧に戻る", () => {
    const r = run(openCode(), { type: "codeWarningClicked" }, { type: "treeNodeClicked", id: 5 });
    expect(r.state.codeOnly).toBe(false);
    expect(viewModel(r.state).list?.rows.map((x) => x.name)).toEqual(["a.png"]);
  });

  it("名前で探すと、その中から絞る", () => {
    const r = run(openCode(), { type: "codeWarningClicked" }, { type: "filterChanged", text: "tool" });
    expect(viewModel(r.state).list?.rows.map((x) => x.name)).toEqual(["Tool.cs"]);
  });

  it("処理中は押せない", () => {
    const s = transition(openCode(), { type: "extractAllClicked" }).state;
    expect(s.phase).toBe("extracting");
    expect(viewModel(s).status.codeWarning?.enabled).toBe(false);
    expect(transition(s, { type: "codeWarningClicked" }).state.codeOnly).toBe(false);
  });

  it("zip の中の unitypackage は、開くと数に入る", () => {
    const zip: PackageDto = {
      ...PKG,
      id: 9,
      path: "C:\\p\\set.zip",
      name: "set.zip",
      zip: true,
      nodes: [
        node(-1, "set.zip", true),
        node(0, "A.unitypackage", true, { package: true }),
        node(0, "B.unitypackage", true, { package: true }),
      ],
    };
    let s = run(initialState, context(), { type: "pathsDropped", paths: [zip.path] }, { type: "packageOpened", pkg: zip })
      .state;
    expect(viewModel(s).status.codeWarning).toBeNull();
    s = run(s, { type: "treeNodeClicked", id: 1 }, {
      type: "innerLoaded",
      inner: { node: 1, start: 3, nodes: [node(1, "Assets", true), node(3, "x.cs", false)], issues: PKG.issues },
    }).state;
    const w = viewModel(s).status.codeWarning;
    expect(w?.label).toBe("⚠ スクリプト 1 が入っています · 調べています…");
    expect(w?.title).toContain("まだ開いていない unitypackage");
  });
});

describe("スクリプトの注意する書き方を調べる", () => {
  /** code.unitypackage / Assets / {Editor/{Tool.cs(3), lib.dll(4)}, Plain.CS(5)} */
  const CS: PackageDto = {
    ...PKG,
    id: 11,
    nodes: [
      node(-1, "code.unitypackage", true),
      node(0, "Assets", true),
      node(1, "Editor", true),
      node(2, "Tool.cs", false),
      node(2, "lib.dll", false),
      node(1, "Plain.CS", false),
      node(1, "readme.txt", false),
    ],
  };
  const openCs = () =>
    run(initialState, context(), { type: "pathsDropped", paths: [CS.path] }, { type: "packageOpened", pkg: CS });
  const scanned = (result: CodeScanDto, packageId = 11): Event => ({ type: "codeScanned", packageId, result });
  const TOOL = {
    id: 3,
    hits: [
      { line: 2, rule: "process", text: "Process.Start(x);" },
      { line: 2, rule: "network", text: "Process.Start(x);" },
      { line: 4, rule: "zzz", text: "other();" },
    ],
    more: false,
    skipped: null,
  };
  const PLAIN = { id: 5, hits: [], more: false, skipped: null };

  it(".cs があれば開いたときに調べ、無ければ調べない", () => {
    const r = openCs();
    expect(r.effects).toContainEqual({ type: "scanCode", packageId: 11, root: 0 });
    expect(r.state.scan).toEqual({ packageId: 11, running: 1, failed: false, files: {} });
    const none = run(initialState, context(), { type: "pathsDropped", paths: [PKG.path] }, { type: "packageOpened", pkg: PKG });
    expect(none.effects.some((e) => e.type === "scanCode")).toBe(false);
    expect(none.state.scan).toEqual({ packageId: 7, running: 0, failed: false, files: {} });
  });

  it("結果を files に入れ、running を減らす。違う packageId は捨てる", () => {
    const s = openCs().state;
    const stale = transition(s, scanned({ files: [TOOL] }, 99));
    expect(stale.state).toBe(s);
    const r = transition(s, scanned({ files: [TOOL, PLAIN] }));
    expect(r.state.scan?.running).toBe(0);
    expect(Object.keys(r.state.scan?.files ?? {})).toEqual(["3", "5"]);
    expect(transition(s, { type: "codeScanFailed", packageId: 99, message: "x" }).state).toBe(s);
    const f = transition(s, { type: "codeScanFailed", packageId: 11, message: "x" }).state;
    expect(f.scan).toMatchObject({ running: 0, failed: true });
    expect(f.notices).toEqual([]);
  });

  it("zip の中の unitypackage を開いて .cs があれば、そのノードを root に調べる。既にある結果は残す", () => {
    const zip: PackageDto = {
      ...PKG,
      id: 9,
      zip: true,
      nodes: [node(-1, "set.zip", true), node(0, "A.unitypackage", true, { package: true }), node(0, "c.cs", false)],
    };
    let s = run(initialState, context(), { type: "pathsDropped", paths: ["C:\set.zip"] }, { type: "packageOpened", pkg: zip }).state;
    s = transition(s, { type: "codeScanned", packageId: 9, result: { files: [{ ...PLAIN, id: 2 }] } }).state;
    const r = run(s, { type: "treeNodeClicked", id: 1 }, {
      type: "innerLoaded",
      inner: { node: 1, start: 3, nodes: [node(1, "Assets", true), node(3, "x.cs", false)], issues: PKG.issues },
    });
    expect(r.effects).toContainEqual({ type: "scanCode", packageId: 9, root: 1 });
    expect(r.state.scan?.running).toBe(1);
    expect(r.state.scan?.files[2]).toBeDefined();
  });

  it("ステータスバーは、調べている間・N 箇所・0 件・失敗を出す", () => {
    const label = (s: State) => viewModel(s).status.codeWarning?.label ?? "";
    const s = openCs().state;
    expect(label(s)).toContain(" · 調べています…");
    expect(viewModel(s).status.codeWarning?.title).toContain("見つからなくても安全とは限りません");
    const found = transition(s, scanned({ files: [TOOL, PLAIN] })).state;
    expect(label(found)).toContain(" · 注意する書き方 3 箇所");
    expect(label(found)).not.toContain("以上");
    const more = transition(s, scanned({ files: [{ ...TOOL, more: true }] })).state;
    expect(label(more)).toContain("3 箇所以上");
    const zero = transition(s, scanned({ files: [{ ...TOOL, hits: [] }, PLAIN] })).state;
    expect(label(zero)).toContain(" · 決まった書き方は見つかりませんでした");
    const failed = transition(s, { type: "codeScanFailed", packageId: 11, message: "x" }).state;
    expect(label(failed)).toContain(" · 調べられませんでした");
    for (const st of [s, found, zero, failed]) expect(label(st)).not.toContain("安全です");
  });

  it("codeOnly のときだけ、一覧に注意の列を出す", () => {
    let s = transition(openCs().state, scanned({ files: [TOOL, PLAIN] })).state;
    expect(viewModel(s).list?.showCaution).toBe(false);
    s = transition(s, { type: "codeWarningClicked" }).state;
    const vm = viewModel(s);
    expect(vm.list?.showCaution).toBe(true);
    const c = (name: string) => vm.list?.rows.find((r) => r.name === name)?.caution;
    expect(c("Tool.cs")).toBe("3 · 起動・通信・その他");
    expect(c("Plain.CS")).toBe("");
    expect(c("lib.dll")).toBe("中は調べていません");
    const pending = viewModel(transition(openCs().state, { type: "codeWarningClicked" }).state);
    expect(pending.list?.rows.find((r) => r.name === "Tool.cs")?.caution).toBe("調べています…");
    const skipped = transition(openCs().state, scanned({ files: [{ ...PLAIN, id: 3, skipped: "大きすぎるため調べていません" }] })).state;
    const sk = viewModel(transition(skipped, { type: "codeWarningClicked" }).state);
    expect(sk.list?.rows.find((r) => r.name === "Tool.cs")?.caution).toBe("調べていません");
  });

  it(".cs のプレビューに findings・marks・findingsNote を出す", () => {
    const showTool = (events: Event[]) => {
      let s = run(openCs().state, ...events, { type: "treeNodeClicked", id: 2 }).state;
      s = run(s, { type: "rowClicked", id: 3, ctrl: false, shift: false }, { type: "previewTimerFired", id: 3 }).state;
      return s;
    };
    const text = { kind: "text" as const, text: "a\nb\nc\nd", truncated: false };
    // 調べている間
    let s = showTool([]);
    s = transition(s, { type: "previewLoaded", id: 3, content: text }).state;
    let body = viewModel(s).preview?.body;
    expect(body).toMatchObject({ kind: "text", findings: null, findingsNote: "注意する書き方を調べています…" });
    // 結果が来たあと
    s = transition(s, scanned({ files: [TOOL] })).state;
    body = viewModel(s).preview?.body;
    if (body?.kind !== "text") throw new Error("text ではありません");
    expect(body.marks).toEqual([2, 4]);
    expect(body.findings?.map((f) => [f.line, f.label])).toEqual([
      [2, "外部プログラムの起動"],
      [2, "通信"],
      [4, "その他"],
    ]);
    expect(body.findingsNote).toContain("注意する書き方 3 箇所");
    // 当たりなし
    const zero = transition(s, scanned({ files: [{ ...TOOL, hits: [] }] })).state;
    const zb = viewModel(zero).preview?.body;
    expect(zb).toMatchObject({ findings: [], marks: [], findingsNote: "決まった書き方は見つかりませんでした（安全という意味ではありません）" });
  });

  it(".cs でなければ findings は無い", () => {
    let s = run(openCs().state, { type: "treeNodeClicked", id: 1 }, { type: "rowClicked", id: 6, ctrl: false, shift: false }, { type: "previewTimerFired", id: 6 }).state;
    s = transition(s, { type: "previewLoaded", id: 6, content: { kind: "text", text: "x", truncated: false } }).state;
    expect(viewModel(s).preview?.body).toMatchObject({ kind: "text", findings: null, marks: [], findingsNote: null });
  });
});
