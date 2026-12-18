// Root の状態機械。画面のすべての状態の移り変わりをここだけで決める（唯一の仲介役）。
//
// - View とホスト（Rust・ファイルのドロップ）からの出来事を `Event` として受け、
//   `transition(state, event)` が次の状態と、Presenter に頼む副作用（`Effect`）を返す
// - 時間のかかる処理（開く・展開・ドラッグ前の書き出し・ファイルを開く）は同時に1つだけ。
//   その間に来た操作は捨てる。開いている最中に別のパッケージが来たら、今のものを中止して切り替える
// - 純粋な関数なので、vitest でそのまま試せる

import { listIds, type Sort, type SortKey } from "./listing";
import {
  ancestry,
  folderChildren,
  graft,
  innerPath,
  isCsFile,
  isUnloaded,
  kindKeys,
  packageRoot,
  type Pkg,
  ROOT,
  toPkg,
  visibleTree,
} from "./pkg";
import type {
  BuildInfo,
  CodeFileDto,
  CodeScanDto,
  Context,
  DragOutcome,
  DragRequest,
  ExtractOutcome,
  ExtractRequest,
  FileKind,
  InnerDto,
  Link,
  ModelStats,
  PackageDto,
  PreviewContent,
  Progress,
  Settings,
  ShellMenu,
  ShellMenuTarget,
} from "./types";

export type Phase =
  /** 起動の情報を待っている */
  | "starting"
  /** パッケージを開いていない */
  | "empty"
  | "opening"
  /** zip の中の unitypackage を開いている */
  | "loadingInner"
  | "ready"
  | "extracting"
  /** ドラッグのために書き出している、またはドラッグ中 */
  | "dragging"
  /** ファイルを書き出して、関連付けで開いている */
  | "launching";

export type Menu = "file" | "help";

export type Modal =
  | { type: "none" }
  | { type: "about" }
  | { type: "conflict"; request: ExtractRequest; count: number; samples: string[] }
  | { type: "pickingPackage" }
  | { type: "pickingDest" }
  /** 展開先が Unity のプロジェクトの中で、.meta を出さない設定のときの確認 */
  | { type: "unityMeta"; request: ExtractRequest; root: string }
  /** 設定。shellMenu は読み込むまで null、busy は登録・削除の最中 */
  | { type: "settings"; shellMenu: ShellMenu | null; busy: boolean };

export interface Notice {
  id: number;
  kind: "info" | "error";
  text: string;
  /** 「フォルダを開く」で開く場所 */
  reveal: string | null;
}

/** 右クリックのメニュー。list は一覧（id が null なら余白）、tree は左のツリー */
export interface ContextMenu {
  area: "list" | "tree";
  id: number | null;
  x: number;
  y: number;
}

export type ContextAction = "open" | "extract" | "extractAll" | "copyName" | "copyPath" | "copyGuid";

export type UnityMetaChoice = "withMeta" | "withoutMeta" | "cancel";

export interface State {
  phase: Phase;
  modal: Modal;
  menu: Menu | null;
  contextMenu: ContextMenu | null;
  /** 最近開いたファイル（新しい順） */
  recent: string[];
  pkg: Pkg | null;
  /** 右の一覧に出しているフォルダ */
  folder: number;
  /** 左のツリーで開いているフォルダ */
  expanded: number[];
  selection: number[];
  /** Shift で範囲を選ぶときの起点 */
  anchor: number | null;
  /** キー操作の位置 */
  focus: number | null;
  sort: Sort;
  /** 名前で探す文字列（空なら今のフォルダの中身） */
  filter: string;
  /** 今のフォルダの下の、動くコード（スクリプト・DLL など）だけを一覧に出す */
  codeOnly: boolean;
  settings: Settings;
  /** 展開先の入力欄の中身（確定すると settings.dest に入る） */
  destDraft: string;
  progress: Progress | null;
  cancelling: boolean;
  /** 開いている最中に来た、次に開くパッケージ */
  pendingOpen: string | null;
  /** 開いている、zip の中の unitypackage のノード */
  inner: number | null;
  notices: Notice[];
  nextNoticeId: number;
  kinds: Record<string, FileKind>;
  /**
   * 選んだ1つのファイルのプレビュー。
   * waiting：選び直しが続く間は読まずに待つ（PREVIEW_DELAY）、loading：読んでいる、done：読んだ
   */
  preview: { id: number; status: "waiting" | "loading" | "done"; content: PreviewContent | null } | null;
  /** .cs の注意する書き方を調べた結果（パッケージを開くたびに作り直す） */
  scan: CodeScan | null;
  /** プレビューの欄の幅 */
  previewWidth: number;
  /** シーン・Prefab を、3D・構成・テキストのどれで見せるか */
  previewMode: PreviewMode;
  /** ファイルがウィンドウの上にドラッグされている */
  dragOver: boolean;
  treeWidth: number;
  version: string;
  build: BuildInfo | null;
  /** 今の展開の依頼（上書きの確認でそのまま出し直すため） */
  extracting: ExtractRequest | null;
  /** ダウンロードまで済んだ新しい版（自動更新） */
  update: string | null;
  /** 更新を頼んで、終了を待っている */
  updating: boolean;
}

/** running は調べている最中の依頼の数、files は調べた .cs（ノードの番号が key） */
export interface CodeScan {
  packageId: number;
  running: number;
  failed: boolean;
  files: Record<number, CodeFileDto>;
}

/** シーン・Prefab を、3D・構成・テキストのどれで見せるか */
export type PreviewMode = "3d" | "outline" | "text";

/** 左のツリーのキー操作 */
export type TreeKey = "up" | "down" | "left" | "right" | "home" | "end" | "pageUp" | "pageDown";

export type ListKey = "up" | "down" | "home" | "end" | "pageUp" | "pageDown" | "enter" | "back" | "selectAll";

export type ConflictChoice = "overwrite" | "skip" | "cancel";

export type Event =
  // ホストから
  | { type: "contextLoaded"; context: Context }
  | { type: "contextFailed"; message: string }
  | { type: "dragEntered" }
  | { type: "dragLeft" }
  | { type: "pathsDropped"; paths: string[] }
  | { type: "progress"; progress: Progress }
  | { type: "packageOpened"; pkg: PackageDto }
  | { type: "openFailed"; message: string }
  /** zip の中の unitypackage を開いた */
  | { type: "innerLoaded"; inner: InnerDto }
  | { type: "codeScanned"; packageId: number; result: CodeScanDto }
  | { type: "codeScanFailed"; packageId: number; message: string }
  | { type: "innerFailed"; message: string }
  | { type: "extractFinished"; outcome: ExtractOutcome }
  | { type: "extractFailed"; message: string }
  | { type: "dragFinished"; outcome: DragOutcome }
  | { type: "dragFailed"; message: string }
  | { type: "itemOpened" }
  | { type: "itemOpenFailed"; message: string }
  | { type: "kindsLoaded"; kinds: FileKind[] }
  | { type: "previewTimerFired"; id: number }
  | { type: "previewLoaded"; id: number; content: PreviewContent }
  | { type: "previewFailed"; id: number; message: string }
  /** シーン・Prefab の 3D の組み立てを読んだ */
  | { type: "previewSceneLoaded"; id: number; data: ArrayBuffer }
  | { type: "previewSceneFailed"; id: number; message: string }
  | { type: "packagePicked"; path: string | null }
  | { type: "destPicked"; path: string | null }
  | { type: "commandFailed"; message: string }
  | { type: "updateReady"; version: string }
  | { type: "shellMenuLoaded"; status: ShellMenu }
  | { type: "shellMenuFailed"; message: string }
  | { type: "updateFailed"; message: string }
  // 画面の操作から
  | { type: "menuClicked"; menu: Menu }
  | { type: "menuClosed" }
  | { type: "escapePressed" }
  | { type: "quitClicked" }
  | { type: "updateClicked" }
  | { type: "settingsClicked" }
  | { type: "shellMenuToggled"; target: ShellMenuTarget }
  /** 設定のダイアログのチェック */
  | { type: "settingToggled"; key: "checkUpdates" | "escQuits" }
  | { type: "recentClicked"; path: string }
  | { type: "contextMenuRequested"; area: ContextMenu["area"]; id: number | null; x: number; y: number }
  | { type: "contextMenuClosed" }
  | { type: "contextMenuChosen"; action: ContextAction }
  | { type: "copied"; what: string }
  | { type: "unityMetaChosen"; choice: UnityMetaChoice }
  /** 欄の境目を離した（幅を保存する） */
  | { type: "resizeEnded" }
  | { type: "openClicked" }
  | { type: "aboutClicked" }
  /** バージョン情報のリンク（行き先は Rust が決める） */
  | { type: "linkClicked"; link: Link }
  | { type: "modalClosed" }
  | { type: "extractSelectedClicked" }
  | { type: "extractAllClicked" }
  | { type: "cancelClicked" }
  | { type: "upClicked" }
  | { type: "treeNodeClicked"; id: number }
  | { type: "treeToggleClicked"; id: number }
  | { type: "treeResized"; width: number }
  | { type: "treeKey"; key: TreeKey; page: number }
  | { type: "previewResized"; width: number }
  | { type: "previewModeChanged"; mode: PreviewMode }
  /** 3D モデル・シーンを描き終えた */
  | { type: "previewModelReady"; id: number; stats: ModelStats }
  /** 3D モデル・シーンを描けなかった（読み込めない形式など） */
  | { type: "previewModelFailed"; id: number }
  | { type: "rowClicked"; id: number; ctrl: boolean; shift: boolean }
  | { type: "rowDoubleClicked"; id: number }
  | { type: "rowDragStarted"; id: number }
  /** 左のツリーのフォルダーをつかんで動かした */
  | { type: "treeDragStarted"; id: number }
  | { type: "listBackgroundClicked" }
  | { type: "listKey"; key: ListKey; shift: boolean; page: number }
  | { type: "sortClicked"; key: SortKey }
  | { type: "filterChanged"; text: string }
  /** ステータスバーの、スクリプト・DLL などの注意を押した */
  | { type: "codeWarningClicked" }
  | { type: "destChanged"; text: string }
  | { type: "destCommitted" }
  | { type: "pickDestClicked" }
  | { type: "revealDestClicked" }
  | { type: "includeMetaToggled" }
  | { type: "packageFolderToggled" }
  /** Ctrl+E・メニューの「展開先へ展開」。選んだものがあればそれだけ、無ければすべて */
  | { type: "extractShortcutPressed" }
  | { type: "conflictChosen"; choice: ConflictChoice }
  | { type: "noticeDismissed"; id: number }
  | { type: "noticeRevealClicked"; id: number };

export type Effect =
  | { type: "open"; path: string }
  /** zip の中の unitypackage を開く */
  | { type: "openInner"; packageId: number; id: number }
  | { type: "cancel" }
  | { type: "extract"; request: ExtractRequest }
  | { type: "drag"; request: DragRequest }
  | { type: "openItem"; packageId: number; id: number }
  | { type: "reveal"; path: string }
  /** 既定のブラウザでリンクを開く */
  | { type: "openLink"; link: Link }
  | { type: "loadKinds"; keys: string[] }
  /** ms ミリ秒後に previewTimerFired を返す */
  | { type: "previewTimer"; id: number; ms: number }
  | { type: "loadPreview"; packageId: number; id: number }
  /** root の下の .cs の注意する書き方を調べる */
  | { type: "scanCode"; packageId: number; root: number }
  /** シーン・Prefab の 3D の組み立てを読む */
  | { type: "loadScene"; packageId: number; id: number }
  | { type: "pickPackage" }
  | { type: "pickDest"; current: string }
  | { type: "saveSettings"; settings: Settings }
  | { type: "quit" }
  | { type: "applyUpdate" }
  | { type: "loadShellMenu" }
  | { type: "setShellMenu"; target: ShellMenuTarget; enabled: boolean }
  /** クリップボードに入れる。what はお知らせに出す名前 */
  | { type: "copyText"; text: string; what: string };

export interface Result {
  state: State;
  effects: Effect[];
}

export const initialState: State = {
  phase: "starting",
  modal: { type: "none" },
  menu: null,
  contextMenu: null,
  recent: [],
  pkg: null,
  folder: ROOT,
  expanded: [],
  selection: [],
  anchor: null,
  focus: null,
  sort: { key: "name", desc: false },
  filter: "",
  codeOnly: false,
  settings: {
    dest: "",
    includeMeta: false,
    packageFolder: false,
    treeWidth: 240,
    previewWidth: 320,
    sort: { key: "name", desc: false },
    checkUpdates: true,
    escQuits: false,
  },
  destDraft: "",
  progress: null,
  cancelling: false,
  pendingOpen: null,
  inner: null,
  notices: [],
  nextNoticeId: 1,
  kinds: {},
  preview: null,
  scan: null,
  previewWidth: 320,
  previewMode: "3d",
  dragOver: false,
  treeWidth: 240,
  version: "",
  build: null,
  extracting: null,
  update: null,
  updating: false,
};

/** 選んでから読み始めるまでの待ち時間（キーで選び直し続ける間は読まない） */
export const PREVIEW_DELAY = 150;

const BUSY: Phase[] = ["opening", "loadingInner", "extracting", "dragging", "launching"];

export function isBusy(state: State): boolean {
  return BUSY.includes(state.phase);
}

const same = (state: State): Result => ({ state, effects: [] });

function withNotice(state: State, kind: Notice["kind"], text: string, reveal: string | null = null): State {
  // 同じお知らせを重ねない。知らせ（info）は最新の1つだけ。古いものから消して 3 件まで
  const notices = [
    ...state.notices.filter((n) => n.text !== text && (kind === "error" || n.kind === "error")),
    { id: state.nextNoticeId, kind, text, reveal },
  ].slice(-3);
  return { ...state, notices, nextNoticeId: state.nextNoticeId + 1 };
}

/** 入れなかった項目があれば知らせる */
function withSkipped(state: State, issues: { unsafePaths: number; duplicates: number }): State {
  const skipped = issues.unsafePaths + issues.duplicates;
  if (skipped === 0) return state;
  return withNotice(
    state,
    "info",
    `${skipped} 個の項目は、展開先の外を指すパスか、同じパスが重なっていたため表示していません`,
  );
}

/** 処理が終わったときの戻り先 */
function idle(state: State): State {
  return {
    ...state,
    phase: state.pkg ? "ready" : "empty",
    progress: null,
    cancelling: false,
  };
}

/** パッケージを開く。開いている最中なら、今のものを中止して後で開く */
function requestOpen(state: State, path: string): Result {
  const closed: State = { ...state, menu: null, dragOver: false };
  switch (state.phase) {
    case "starting":
      return same({ ...closed, pendingOpen: path });
    case "empty":
    case "ready":
      return {
        state: {
          ...closed,
          modal: { type: "none" },
          phase: "opening",
          progress: null,
          cancelling: false,
          pendingOpen: null,
        },
        effects: [{ type: "open", path }],
      };
    case "opening":
    case "loadingInner":
      return {
        state: { ...closed, pendingOpen: path, cancelling: true },
        effects: state.cancelling ? [] : [{ type: "cancel" }],
      };
    default:
      return same(withNotice(closed, "info", "処理が終わってから開いてください"));
  }
}

/** 中身が1つのフォルダだけなら、その中まで降りる（`Assets/作者名/...` を開いてすぐ見せるため） */
function initialFolder(pkg: Pkg, from = ROOT): number {
  let cur = from;
  for (;;) {
    const kids = pkg.children[cur];
    // 開いていない unitypackage の中へは、勝手に下りない
    if (kids.length !== 1 || !pkg.nodes[kids[0]].dir || isUnloaded(pkg, kids[0])) return cur;
    cur = kids[0];
  }
}

/** フォルダを移る。選択とプレビューを外し、ツリーでそこまで開く */
function navigate(state: State, id: number): State {
  const pkg = state.pkg;
  if (!pkg || id < 0 || id >= pkg.nodes.length || !pkg.nodes[id].dir) return state;
  const path = ancestry(pkg, id).slice(0, -1);
  const expanded = [...new Set([...state.expanded, ...path])];
  return {
    ...state,
    folder: id,
    expanded,
    selection: [],
    anchor: null,
    focus: null,
    filter: "",
    codeOnly: false,
    preview: null,
  };
}

/** 名前で探した結果・動くコードだけの一覧をやめて、今のフォルダの中身に戻す */
function clearSearch(state: State): State {
  return { ...state, filter: "", codeOnly: false, selection: [], anchor: null, focus: null, preview: null };
}

/** 選択を変える。ファイルを1つだけ選んだら、少し待ってからプレビューを読む */
function select(state: State, selection: number[], anchor: number | null, focus: number | null): Result {
  const next: State = { ...state, selection, anchor, focus };
  const pkg = state.pkg;
  const one = selection.length === 1 ? selection[0] : null;
  const target = pkg && one !== null && pkg.nodes[one] && !pkg.nodes[one].dir ? one : null;
  if (target === (state.preview?.id ?? null)) return same(next);
  if (target === null) return same({ ...next, preview: null });
  return {
    state: { ...next, preview: { id: target, status: "waiting", content: null } },
    effects: [{ type: "previewTimer", id: target, ms: PREVIEW_DELAY }],
  };
}

/** 3D で見せるときに、シーン・Prefab の組み立てをまだ読んでいなければ読み始める */
function loadSceneIfShown(state: State): Result {
  const p = state.preview;
  const c = p?.content;
  if (!state.pkg || !p || state.previewMode !== "3d" || c?.kind !== "outline") return same(state);
  if (c.shapes === 0 || c.scene.status !== "idle") return same(state);
  return {
    state: { ...state, preview: { ...p, content: { ...c, scene: { status: "loading" } } } },
    effects: [{ type: "loadScene", packageId: state.pkg.id, id: p.id }],
  };
}

const MODEL_FAILED = "モデルを読み込めませんでした（古い形式の FBX か、壊れている可能性があります）";

function range(ids: number[], from: number, to: number): number[] {
  const a = ids.indexOf(from);
  const b = ids.indexOf(to);
  if (a < 0 || b < 0) return [to];
  return ids.slice(Math.min(a, b), Math.max(a, b) + 1);
}

function startExtract(state: State, base: number, ids: number[]): Result {
  const pkg = state.pkg;
  if (state.phase !== "ready" || !pkg) return same(state);
  if (ids.length === 0) return same(withNotice(state, "info", "展開するものを選んでください"));
  const dest = state.destDraft.trim();
  if (dest === "") {
    return {
      state: { ...withNotice(state, "info", "展開先のフォルダを選んでください"), modal: { type: "pickingDest" } },
      effects: [{ type: "pickDest", current: "" }],
    };
  }
  const settings = { ...state.settings, dest };
  const request: ExtractRequest = {
    packageId: pkg.id,
    base,
    ids,
    dest,
    includeMeta: settings.includeMeta,
    packageFolder: settings.packageFolder,
    onConflict: "ask",
  };
  const effects: Effect[] = [{ type: "extract", request }];
  if (settings.dest !== state.settings.dest) effects.push({ type: "saveSettings", settings });
  return {
    state: {
      ...state,
      menu: null,
      settings,
      destDraft: dest,
      phase: "extracting",
      progress: null,
      cancelling: false,
      extracting: request,
    },
    effects,
  };
}

function canDrag(state: State): boolean {
  return state.phase === "ready" && state.pkg !== null && state.modal.type === "none";
}

/** ドラッグのために書き出し始める。base から下の形で ids を書き出す（packageFolder ならパッケージ名のフォルダに入れる） */
function startDrag(prev: Result, base: number, ids: number[], packageFolder = false): Result {
  const { state } = prev;
  if (!state.pkg || ids.length === 0) return prev;
  const request: DragRequest = {
    packageId: state.pkg.id,
    base,
    ids,
    includeMeta: state.settings.includeMeta,
    packageFolder,
  };
  return {
    state: { ...state, menu: null, phase: "dragging", progress: null, cancelling: false },
    effects: [...prev.effects, { type: "drag", request }],
  };
}

/**
 * フォルダへ入る。開いていない zip の中の unitypackage なら、移らずに開き始める
 * （開けたら innerLoaded で中へ移る）
 */
function enter(state: State, id: number): Result {
  const pkg = state.pkg;
  if (!pkg || !isUnloaded(pkg, id)) return same(navigate(state, id));
  if (state.phase !== "ready" || state.modal.type !== "none") return same(state);
  if (pkg.nodes[id].encrypted) {
    return same(withNotice({ ...state, menu: null }, "error", "パスワード付きのため、この unitypackage は開けません"));
  }
  return {
    state: { ...state, menu: null, phase: "loadingInner", progress: null, cancelling: false, inner: id },
    effects: [{ type: "openInner", packageId: pkg.id, id }],
  };
}

function openItem(state: State, id: number): Result {
  const pkg = state.pkg;
  if (state.phase !== "ready" || !pkg) return same(state);
  const node = pkg.nodes[id];
  if (!node) return same(state);
  if (node.dir) return enter(state, id);
  return {
    state: { ...state, phase: "launching", progress: null, cancelling: false },
    effects: [{ type: "openItem", packageId: pkg.id, id }],
  };
}

/** ツリーのキー操作。上下で隣のフォルダーへ、右で開く（開いていれば最初の子へ）、左で閉じる（閉じていれば親へ） */
function onTreeKey(state: State, key: TreeKey, page: number): Result {
  const pkg = state.pkg;
  if (!pkg) return same(state);
  const rows = visibleTree(pkg, state.expanded).map((r) => r.id);
  // 今のフォルダーが閉じたフォルダーの中に隠れていたら、見えている一番近い祖先から動く
  const shown = new Set(rows);
  const cur = [...ancestry(pkg, state.folder)].reverse().find((i) => shown.has(i)) ?? ROOT;
  const at = rows.indexOf(cur);
  const go = (id: number) => (id === state.folder ? same(state) : same(navigate(state, id)));
  const step = Math.max(1, page);
  switch (key) {
    case "up":
      return go(rows[Math.max(0, at - 1)]);
    case "down":
      return go(rows[Math.min(rows.length - 1, at + 1)]);
    case "home":
      return go(rows[0]);
    case "end":
      return go(rows[rows.length - 1]);
    case "pageUp":
      return go(rows[Math.max(0, at - step)]);
    case "pageDown":
      return go(rows[Math.min(rows.length - 1, at + step)]);
    case "right": {
      if (isUnloaded(pkg, cur)) return enter(state, cur);
      const kids = folderChildren(pkg, cur);
      if (kids.length === 0) return go(cur);
      if (!state.expanded.includes(cur)) return same({ ...state, expanded: [...state.expanded, cur] });
      return go(kids[0]);
    }
    case "left": {
      if (state.expanded.includes(cur) && folderChildren(pkg, cur).length > 0) {
        return same({ ...state, expanded: state.expanded.filter((i) => i !== cur) });
      }
      const parent = pkg.nodes[cur].parent;
      return go(parent >= 0 ? parent : cur);
    }
  }
}

function onListKey(state: State, key: ListKey, shift: boolean, page: number): Result {
  if (!state.pkg) return same(state);
  if (key === "back") return transition(state, { type: "upClicked" });
  const ids = listIds(state);
  if (key === "selectAll") return select(state, ids, state.anchor, state.focus);
  if (key === "enter") {
    if (state.focus !== null) return openItem(state, state.focus);
    // 開いていない unitypackage の中にいる（キーで移ってきた）なら、開く
    return isUnloaded(state.pkg, state.folder) ? enter(state, state.folder) : same(state);
  }
  if (ids.length === 0) return same(state);
  const at = state.focus === null ? -1 : ids.indexOf(state.focus);
  const step = Math.max(1, page);
  const to = {
    up: Math.max(0, at - 1),
    down: Math.min(ids.length - 1, at + 1),
    home: 0,
    end: ids.length - 1,
    pageUp: Math.max(0, at - step),
    pageDown: Math.min(ids.length - 1, at < 0 ? step - 1 : at + step),
  }[key];
  const target = ids[to];
  if (shift && state.anchor !== null) return select(state, range(ids, state.anchor, target), state.anchor, target);
  return select(state, [target], target, target);
}

/** 右クリックのメニューを出す。一覧で選んでいない行なら、先にその行だけを選ぶ（エクスプローラーと同じ） */
function openContextMenu(state: State, area: ContextMenu["area"], id: number | null, x: number, y: number): Result {
  const pkg = state.pkg;
  if (!pkg || state.modal.type !== "none" || state.phase === "starting") return same(state);
  if (id !== null && !pkg.nodes[id]) return same(state);
  if (area === "tree" && id === null) return same(state);
  const contextMenu: ContextMenu = { area, id, x, y };
  const base: State = { ...state, menu: null };
  let r: Result = same(base);
  if (area === "list" && id === null) r = select(base, [], null, null);
  else if (area === "list" && id !== null && !state.selection.includes(id)) r = select(base, [id], id, id);
  return { state: { ...r.state, contextMenu }, effects: r.effects };
}

/** 右クリックのメニューで押せる項目の対象（一覧は選んだもの、ツリーはその行） */
export function contextTargets(state: State): number[] {
  const m = state.contextMenu;
  if (!m || m.id === null) return [];
  return m.area === "list" ? state.selection : [m.id];
}

const COPY_WHAT: Record<"copyName" | "copyPath" | "copyGuid", string> = {
  copyName: "名前",
  copyPath: "パス",
  copyGuid: "GUID",
};

function onContextAction(state: State, action: ContextAction): Result {
  const menu = state.contextMenu;
  const pkg = state.pkg;
  const next: State = { ...state, contextMenu: null };
  if (!menu || !pkg) return same(next);
  const targets = contextTargets(state);
  switch (action) {
    case "open":
      if (targets.length !== 1) return same(next);
      return menu.area === "list" ? openItem(next, targets[0]) : enter(next, targets[0]);
    case "extract":
      if (menu.area === "list") return startExtract(next, state.folder, state.selection);
      if (menu.id === ROOT) return startExtract(next, ROOT, pkg.children[ROOT]);
      return menu.id === null ? same(next) : startExtract(next, pkg.nodes[menu.id].parent, [menu.id]);
    case "extractAll":
      return transition(next, { type: "extractAllClicked" });
    case "copyName":
    case "copyPath":
    case "copyGuid": {
      const pick = {
        copyName: (i: number) => pkg.nodes[i].name,
        copyPath: (i: number) => innerPath(pkg, i),
        copyGuid: (i: number) => pkg.nodes[i].guid,
      }[action];
      const lines = targets.map(pick).filter((s) => s !== "");
      if (lines.length === 0) return same(next);
      return { state: next, effects: [{ type: "copyText", text: lines.join("\r\n"), what: COPY_WHAT[action] }] };
    }
  }
}

export function transition(state: State, event: Event): Result {
  switch (event.type) {
    case "contextLoaded": {
      const { context } = event;
      let next: State = {
        ...state,
        phase: "empty",
        settings: context.settings,
        destDraft: context.settings.dest,
        treeWidth: context.settings.treeWidth,
        previewWidth: context.settings.previewWidth,
        sort: context.settings.sort,
        recent: context.recent,
        version: context.version,
        build: context.build,
        update: context.update ?? state.update,
      };
      for (const n of context.notices) next = withNotice(next, "error", n);
      const path = state.pendingOpen ?? context.startupPath;
      return path ? requestOpen({ ...next, pendingOpen: null }, path) : same(next);
    }
    case "contextFailed":
      return same(withNotice({ ...state, phase: "empty" }, "error", event.message));

    case "dragEntered":
      return same(state.phase === "dragging" ? state : { ...state, dragOver: true });
    case "dragLeft":
      return same({ ...state, dragOver: false });
    case "pathsDropped": {
      // 自分のドラッグを自分の上に落としたものは無視する
      if (state.phase === "dragging") return same({ ...state, dragOver: false });
      const lower = (p: string) => p.toLowerCase();
      const path =
        event.paths.find((p) => lower(p).endsWith(".unitypackage")) ??
        event.paths.find((p) => lower(p).endsWith(".zip")) ??
        event.paths[0];
      return path ? requestOpen(state, path) : same({ ...state, dragOver: false });
    }
    case "progress":
      return same(isBusy(state) ? { ...state, progress: event.progress } : state);

    case "packageOpened": {
      if (state.pendingOpen) {
        // 中止が間に合わずに開けたが、次に開くものがある
        return requestOpen({ ...idle(state), pendingOpen: null }, state.pendingOpen);
      }
      const pkg = toPkg(event.pkg);
      let next: State = {
        ...idle({ ...state, pkg, inner: null }),
        recent: event.pkg.recent,
        contextMenu: null,
        folder: ROOT,
        expanded: [ROOT],
        selection: [],
        anchor: null,
        focus: null,
        filter: "",
        preview: null,
        scan: { packageId: pkg.id, running: 0, failed: false, files: {} },
        notices: state.notices.filter((n) => n.kind !== "error"),
      };
      // zip の中の unitypackage が1つだけで、開いてあれば、その中から見せる
      const packages = pkg.nodes.flatMap((n, i) => (n.package ? [i] : []));
      const from = packages.length === 1 && pkg.nodes[packages[0]].loaded ? packages[0] : ROOT;
      next = navigate(next, initialFolder(pkg, from));
      next = withSkipped(next, pkg.issues);
      for (const n of event.pkg.notices) next = withNotice(next, n.kind, n.text);
      const keys = kindKeys(pkg).filter((k) => !(k in state.kinds));
      const effects: Effect[] = keys.length ? [{ type: "loadKinds", keys }] : [];
      if (pkg.nodes.some(isCsFile)) {
        next = { ...next, scan: { packageId: pkg.id, running: 1, failed: false, files: {} } };
        effects.push({ type: "scanCode", packageId: pkg.id, root: ROOT });
      }
      return { state: next, effects };
    }
    case "innerLoaded": {
      const node = event.inner.node;
      if (state.phase !== "loadingInner" || !state.pkg || state.inner !== node) return same(state);
      if (state.pendingOpen) {
        return requestOpen({ ...idle({ ...state, inner: null }), pendingOpen: null }, state.pendingOpen);
      }
      const pkg = graft(state.pkg, event.inner);
      if (!pkg) return same(withNotice(idle({ ...state, inner: null }), "error", "パッケージを開き直してください"));
      let next = navigate(idle({ ...state, pkg, inner: null }), initialFolder(pkg, node));
      next = withSkipped(next, event.inner.issues);
      const keys = kindKeys(event.inner).filter((k) => !(k in state.kinds));
      const effects: Effect[] = keys.length ? [{ type: "loadKinds", keys }] : [];
      if (event.inner.nodes.some(isCsFile)) {
        const scan = state.scan ?? { packageId: pkg.id, running: 0, failed: false, files: {} };
        next = { ...next, scan: { ...scan, running: scan.running + 1 } };
        effects.push({ type: "scanCode", packageId: pkg.id, root: node });
      }
      return { state: next, effects };
    }
    case "codeScanned": {
      const scan = state.scan;
      if (!scan || state.pkg?.id !== event.packageId || scan.packageId !== event.packageId) return same(state);
      const files = { ...scan.files };
      for (const f of event.result.files) files[f.id] = f;
      return same({ ...state, scan: { ...scan, running: Math.max(0, scan.running - 1), files } });
    }
    case "codeScanFailed": {
      const scan = state.scan;
      if (!scan || state.pkg?.id !== event.packageId || scan.packageId !== event.packageId) return same(state);
      return same({ ...state, scan: { ...scan, running: Math.max(0, scan.running - 1), failed: true } });
    }
    case "innerFailed": {
      if (state.phase !== "loadingInner") return same(state);
      const pending = state.pendingOpen;
      const next = idle({ ...state, inner: null, pendingOpen: null });
      if (pending) return requestOpen(next, pending);
      return same(state.cancelling ? next : withNotice(next, "error", event.message));
    }
    case "openFailed": {
      const pending = state.pendingOpen;
      const next = idle({ ...state, pendingOpen: null });
      if (pending) return requestOpen(next, pending);
      return same(state.cancelling ? next : withNotice(next, "error", event.message));
    }

    case "extractFinished": {
      if (state.phase !== "extracting") return same(state);
      const o = event.outcome;
      if (o.kind === "unityProject") {
        if (!state.extracting) return same(idle(state));
        return same({ ...idle(state), extracting: null, modal: { type: "unityMeta", request: state.extracting, root: o.root } });
      }
      if (o.kind === "conflicts") {
        if (!state.extracting) return same(idle(state));
        return same({
          ...idle(state),
          extracting: null,
          modal: { type: "conflict", request: state.extracting, count: o.count, samples: o.samples },
        });
      }
      const parts = [`${o.written} 個のファイルを展開しました`];
      if (o.skipped > 0) parts.push(`既にあった ${o.skipped} 個は飛ばしました`);
      if (o.missing > 0) parts.push(`${o.missing} 個はパッケージの中に見つかりませんでした`);
      return same(withNotice(idle({ ...state, extracting: null }), "info", parts.join("。"), o.dest));
    }
    case "extractFailed": {
      const next = idle({ ...state, extracting: null });
      return same(
        state.cancelling
          ? withNotice(next, "info", "展開を中止しました")
          : withNotice(next, "error", event.message),
      );
    }

    case "dragFinished": {
      const next = idle(state);
      if (event.outcome.released) {
        return same(withNotice(next, "info", "書き出している間にボタンが離されたため、ドラッグを取りやめました"));
      }
      return same(next);
    }
    case "dragFailed":
      return same(state.cancelling ? idle(state) : withNotice(idle(state), "error", event.message));

    case "itemOpened":
      return same(idle(state));
    case "itemOpenFailed":
      return same(state.cancelling ? idle(state) : withNotice(idle(state), "error", event.message));

    case "kindsLoaded": {
      const kinds = { ...state.kinds };
      for (const k of event.kinds) kinds[k.ext] = k;
      return same({ ...state, kinds });
    }
    case "previewTimerFired": {
      const pkg = state.pkg;
      if (!pkg || state.preview?.id !== event.id || state.preview.status !== "waiting") return same(state);
      return {
        state: { ...state, preview: { ...state.preview, status: "loading" } },
        effects: [{ type: "loadPreview", packageId: pkg.id, id: event.id }],
      };
    }
    case "previewLoaded":
      if (state.preview?.id !== event.id) return same(state);
      return loadSceneIfShown({ ...state, preview: { id: event.id, status: "done", content: event.content } });
    case "previewFailed":
      // 選び直して中止されたものは、もう見ていない（id が違う）ので捨てる
      if (state.preview?.id !== event.id) return same(state);
      return same({ ...state, preview: { id: event.id, status: "done", content: { kind: "message", text: event.message } } });

    case "packagePicked":
      if (state.modal.type !== "pickingPackage") return same(state);
      return event.path
        ? requestOpen({ ...state, modal: { type: "none" } }, event.path)
        : same({ ...state, modal: { type: "none" } });
    case "destPicked": {
      if (state.modal.type !== "pickingDest") return same(state);
      const next: State = { ...state, modal: { type: "none" } };
      if (!event.path) return same(next);
      const settings = { ...state.settings, dest: event.path };
      return { state: { ...next, settings, destDraft: event.path }, effects: [{ type: "saveSettings", settings }] };
    }
    case "commandFailed":
      return same(withNotice(state, "error", event.message));

    case "menuClicked":
      return same({ ...state, menu: state.menu === event.menu ? null : event.menu });
    case "menuClosed":
      return same({ ...state, menu: null });
    case "escapePressed":
      if (state.contextMenu) return same({ ...state, contextMenu: null });
      if (state.menu) return same({ ...state, menu: null });
      if (state.modal.type === "unityMeta") return transition(state, { type: "unityMetaChosen", choice: "cancel" });
      if (state.modal.type === "about" || state.modal.type === "settings") return same({ ...state, modal: { type: "none" } });
      if (state.modal.type === "conflict") return transition(state, { type: "conflictChosen", choice: "cancel" });
      if (isBusy(state)) return transition(state, { type: "cancelClicked" });
      if (state.filter || state.codeOnly) return same(clearSearch(state));
      // 閉じるもの・止めるものが何も無ければ、設定でオンのときだけ終了する（ファイルの選択ダイアログの間は来ない）
      return state.settings.escQuits ? transition(state, { type: "quitClicked" }) : same(state);
    case "quitClicked":
      if (isBusy(state) || state.modal.type !== "none" || state.phase === "starting") return same({ ...state, menu: null });
      return { state: { ...state, menu: null }, effects: [{ type: "quit" }] };
    case "updateReady":
      return same({ ...state, update: event.version });
    case "updateClicked":
      if (!state.update || state.updating || isBusy(state) || state.modal.type !== "none" || state.phase === "starting")
        return same(state);
      return { state: { ...state, menu: null, updating: true }, effects: [{ type: "applyUpdate" }] };
    case "updateFailed":
      return same(withNotice({ ...state, updating: false }, "error", event.message));
    case "openClicked":
      if (state.phase !== "empty" && state.phase !== "ready") return same({ ...state, menu: null });
      if (state.modal.type !== "none") return same({ ...state, menu: null });
      return { state: { ...state, menu: null, modal: { type: "pickingPackage" } }, effects: [{ type: "pickPackage" }] };
    case "settingsClicked":
      if (state.modal.type !== "none" || state.phase === "starting") return same({ ...state, menu: null });
      return {
        state: { ...state, menu: null, modal: { type: "settings", shellMenu: null, busy: false } },
        effects: [{ type: "loadShellMenu" }],
      };
    case "shellMenuLoaded":
      if (state.modal.type !== "settings") return same(state);
      return same({ ...state, modal: { type: "settings", shellMenu: event.status, busy: false } });
    case "shellMenuToggled": {
      const modal = state.modal;
      if (modal.type !== "settings" || modal.busy || !modal.shellMenu) return same(state);
      // 別の場所の exe が登録されていたら、この exe に登録し直す
      return {
        state: { ...state, modal: { ...modal, busy: true } },
        effects: [{ type: "setShellMenu", target: event.target, enabled: !modal.shellMenu[event.target].pointsHere }],
      };
    }
    case "settingToggled": {
      if (state.modal.type !== "settings") return same(state);
      const settings = { ...state.settings, [event.key]: !state.settings[event.key] };
      return { state: { ...state, settings }, effects: [{ type: "saveSettings", settings }] };
    }
    case "recentClicked":
      if (state.phase !== "empty" && state.phase !== "ready") return same({ ...state, menu: null });
      if (state.modal.type !== "none") return same({ ...state, menu: null });
      return requestOpen({ ...state, menu: null }, event.path);
    case "contextMenuRequested":
      return openContextMenu(state, event.area, event.id, event.x, event.y);
    case "contextMenuClosed":
      return same({ ...state, contextMenu: null });
    case "contextMenuChosen":
      return onContextAction(state, event.action);
    case "copied":
      // 英字で終わる名前（GUID）は、メニューの項目と同じく空けて続ける
      return same(withNotice(state, "info", `${event.what}${/[A-Za-z0-9]$/.test(event.what) ? " " : ""}をコピーしました`));
    case "unityMetaChosen": {
      const modal = state.modal;
      if (modal.type !== "unityMeta" || state.phase !== "ready") return same(state);
      if (event.choice === "cancel") return same({ ...state, modal: { type: "none" } });
      const withMeta = event.choice === "withMeta";
      // .meta も出すなら、設定もオンにする（Unity のプロジェクトへ入れるなら、以後も要るため）
      const settings = withMeta ? { ...state.settings, includeMeta: true } : state.settings;
      const request: ExtractRequest = withMeta
        ? { ...modal.request, includeMeta: true }
        : { ...modal.request, unityChecked: true };
      const effects: Effect[] = [{ type: "extract", request }];
      if (withMeta) effects.push({ type: "saveSettings", settings });
      return {
        state: {
          ...state,
          settings,
          modal: { type: "none" },
          phase: "extracting",
          progress: null,
          cancelling: false,
          extracting: request,
        },
        effects,
      };
    }
    case "shellMenuFailed": {
      const next = withNotice(state, "error", event.message);
      if (state.modal.type !== "settings") return same(next);
      // 途中まで変わったかもしれないので、今の状態を読み直す
      return { state: { ...next, modal: { ...state.modal, busy: true } }, effects: [{ type: "loadShellMenu" }] };
    }
    case "aboutClicked":
      if (state.modal.type !== "none") return same({ ...state, menu: null });
      return same({ ...state, menu: null, modal: { type: "about" } });
    case "linkClicked":
      return state.modal.type === "about" ? { state, effects: [{ type: "openLink", link: event.link }] } : same(state);
    case "modalClosed":
      if (state.modal.type === "about" || state.modal.type === "settings") return same({ ...state, modal: { type: "none" } });
      return same(state);

    case "extractSelectedClicked":
      return startExtract({ ...state, menu: null }, state.folder, state.selection);
    case "extractShortcutPressed":
      if (state.phase !== "ready" || state.modal.type !== "none") return same(state);
      return state.selection.length > 0
        ? transition(state, { type: "extractSelectedClicked" })
        : transition(state, { type: "extractAllClicked" });
    case "extractAllClicked": {
      // 開いた unitypackage の中にいるなら、その中身すべて。zip の階層なら zip の中身すべて
      const pkg = state.pkg;
      const root = pkg ? packageRoot(pkg, state.folder) : null;
      const base = pkg && root !== null && pkg.nodes[root].loaded ? root : ROOT;
      return startExtract({ ...state, menu: null }, base, pkg ? pkg.children[base] : []);
    }
    case "cancelClicked":
      if (!isBusy(state) || state.cancelling) return same(state);
      return { state: { ...state, cancelling: true }, effects: [{ type: "cancel" }] };

    case "upClicked": {
      const parent = state.pkg?.nodes[state.folder]?.parent ?? -1;
      if (state.filter || state.codeOnly) return same(clearSearch(state));
      return same(parent >= 0 ? navigate(state, parent) : state);
    }
    case "treeNodeClicked":
      return enter(state, event.id);
    case "treeToggleClicked": {
      if (state.pkg && isUnloaded(state.pkg, event.id)) return enter(state, event.id);
      const open = state.expanded.includes(event.id);
      return same({
        ...state,
        expanded: open ? state.expanded.filter((i) => i !== event.id) : [...state.expanded, event.id],
      });
    }
    case "resizeEnded": {
      const s = state.settings;
      if (s.treeWidth === state.treeWidth && s.previewWidth === state.previewWidth) return same(state);
      const settings = { ...s, treeWidth: state.treeWidth, previewWidth: state.previewWidth };
      return { state: { ...state, settings }, effects: [{ type: "saveSettings", settings }] };
    }
    case "treeResized":
      return same({ ...state, treeWidth: Math.round(Math.min(600, Math.max(140, event.width))) });
    case "treeKey":
      return onTreeKey(state, event.key, event.page);
    case "previewResized":
      return same({ ...state, previewWidth: Math.round(Math.min(1000, Math.max(180, event.width))) });
    case "previewSceneLoaded": {
      const p = state.preview;
      const c = p?.content;
      if (p?.id !== event.id || c?.kind !== "outline" || c.scene.status !== "loading") return same(state);
      return same({ ...state, preview: { ...p, content: { ...c, scene: { status: "ready", data: event.data, stats: null } } } });
    }
    case "previewSceneFailed": {
      const p = state.preview;
      const c = p?.content;
      // 選び直して中止されたものは、もう見ていない（id が違う）ので捨てる
      if (p?.id !== event.id || c?.kind !== "outline" || c.scene.status !== "loading") return same(state);
      return same({ ...state, preview: { ...p, content: { ...c, scene: { status: "failed", text: event.message } } } });
    }
    case "previewModelReady": {
      const p = state.preview;
      const c = p?.content;
      if (p?.id !== event.id) return same(state);
      if (c?.kind === "model") return same({ ...state, preview: { ...p, content: { ...c, stats: event.stats } } });
      if (c?.kind === "outline" && c.scene.status === "ready") {
        return same({ ...state, preview: { ...p, content: { ...c, scene: { ...c.scene, stats: event.stats } } } });
      }
      return same(state);
    }
    case "previewModelFailed": {
      const p = state.preview;
      const c = p?.content;
      if (p?.id !== event.id) return same(state);
      if (c?.kind === "model") return same({ ...state, preview: { ...p, content: { kind: "message", text: MODEL_FAILED } } });
      if (c?.kind === "outline" && c.scene.status === "ready") {
        return same({ ...state, preview: { ...p, content: { ...c, scene: { status: "failed", text: MODEL_FAILED } } } });
      }
      return same(state);
    }
    case "previewModeChanged":
      return loadSceneIfShown({ ...state, previewMode: event.mode });

    case "rowClicked": {
      const { id, ctrl, shift } = event;
      if (!state.pkg) return same(state);
      if (shift && state.anchor !== null) {
        const r = range(listIds(state), state.anchor, id);
        const selection = ctrl ? [...new Set([...state.selection, ...r])] : r;
        return select(state, selection, state.anchor, id);
      }
      if (ctrl) {
        const has = state.selection.includes(id);
        return select(state, has ? state.selection.filter((i) => i !== id) : [...state.selection, id], id, id);
      }
      return select(state, [id], id, id);
    }
    case "rowDoubleClicked":
      return openItem(state, event.id);
    case "rowDragStarted": {
      if (!canDrag(state)) return same(state);
      const picked = state.selection.includes(event.id) ? state.selection : [event.id];
      const base = select(state, picked, picked === state.selection ? state.anchor : event.id, event.id);
      return startDrag(base, state.folder, picked);
    }
    case "treeDragStarted": {
      const pkg = state.pkg;
      if (!canDrag(state) || !pkg || !pkg.nodes[event.id]?.dir) return same(state);
      // 一番上（パッケージ）をつかんだら、中身を全部パッケージ名のフォルダーに入れて。ほかは、そのフォルダーを中身ごと。
      // ツリーの今のフォルダーや一覧の選択は変えない（エクスプローラーと同じ）
      if (event.id === ROOT) return startDrag(same(state), ROOT, pkg.children[ROOT], true);
      return startDrag(same(state), pkg.nodes[event.id].parent, [event.id]);
    }
    case "listBackgroundClicked":
      return select(state, [], null, null);
    case "listKey":
      return onListKey(state, event.key, event.shift, event.page);
    case "sortClicked": {
      const sort = { key: event.key, desc: state.sort.key === event.key ? !state.sort.desc : false };
      const settings = { ...state.settings, sort };
      return { state: { ...state, sort, settings }, effects: [{ type: "saveSettings", settings }] };
    }
    case "filterChanged":
      return same({ ...state, filter: event.text, selection: [], anchor: null, focus: null, preview: null });
    case "codeWarningClicked": {
      // 注意の数と合うよう、パッケージ全体（zip なら開いた unitypackage の中も）から探す
      if (state.phase !== "ready" || !state.pkg) return same(state);
      return same({ ...navigate(state, ROOT), codeOnly: true });
    }

    case "destChanged":
      return same({ ...state, destDraft: event.text });
    case "destCommitted": {
      const dest = state.destDraft.trim();
      if (dest === state.settings.dest) return same(state);
      const settings = { ...state.settings, dest };
      return { state: { ...state, settings }, effects: [{ type: "saveSettings", settings }] };
    }
    case "pickDestClicked":
      if (state.modal.type !== "none") return same(state);
      return {
        state: { ...state, modal: { type: "pickingDest" } },
        effects: [{ type: "pickDest", current: state.destDraft }],
      };
    case "revealDestClicked": {
      const dest = state.destDraft.trim();
      return dest ? { state, effects: [{ type: "reveal", path: dest }] } : same(state);
    }
    case "packageFolderToggled": {
      if (isBusy(state)) return same(state);
      const settings = { ...state.settings, packageFolder: !state.settings.packageFolder };
      return { state: { ...state, settings }, effects: [{ type: "saveSettings", settings }] };
    }
    case "includeMetaToggled": {
      if (isBusy(state)) return same(state);
      const settings = { ...state.settings, includeMeta: !state.settings.includeMeta };
      return { state: { ...state, settings }, effects: [{ type: "saveSettings", settings }] };
    }

    case "conflictChosen": {
      const modal = state.modal;
      if (modal.type !== "conflict" || state.phase !== "ready") return same(state);
      if (event.choice === "cancel") return same({ ...state, modal: { type: "none" } });
      const request: ExtractRequest = { ...modal.request, onConflict: event.choice };
      return {
        state: {
          ...state,
          modal: { type: "none" },
          phase: "extracting",
          progress: null,
          cancelling: false,
          extracting: request,
        },
        effects: [{ type: "extract", request }],
      };
    }
    case "noticeDismissed":
      return same({ ...state, notices: state.notices.filter((n) => n.id !== event.id) });
    case "noticeRevealClicked": {
      const n = state.notices.find((x) => x.id === event.id);
      return n?.reveal ? { state, effects: [{ type: "reveal", path: n.reveal }] } : same(state);
    }
  }
}
