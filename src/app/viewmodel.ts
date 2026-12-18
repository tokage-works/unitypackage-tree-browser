// 状態から、各 View に渡す表示用の値を作る（純粋な関数）。View はこの値を描くだけ

import { listIds, type SortKey, typeName } from "./listing";
import {
  type ContextAction,
  contextTargets,
  isBusy,
  type Menu,
  type Modal,
  type Notice,
  type PreviewMode,
  type State,
} from "./machine";
import {
  ancestry,
  codeCounts,
  codeKind,
  displayPath,
  folderChildren,
  isCsFile,
  isUnloaded,
  kindKey,
  type Pkg,
  ROOT,
  visibleTree,
} from "./pkg";
import type { BuildInfo, CodeFileDto, ModelFormat, ModelStats, OutlineRow, ScenePreview, ShellMenuTarget } from "./types";

export function formatSize(bytes: number): string {
  // エクスプローラーと同じく KB で切り上げる
  const kb = Math.ceil(bytes / 1024);
  return `${kb.toLocaleString("ja-JP")} KB`;
}

export function formatTotal(bytes: number): string {
  if (bytes < 1024) return `${bytes} バイト`;
  const units = ["KB", "MB", "GB", "TB"];
  let v = bytes / 1024;
  let i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i++;
  }
  return `${v >= 100 ? Math.round(v) : v.toFixed(1)} ${units[i]}`;
}

const pad = (n: number) => String(n).padStart(2, "0");

export function formatDate(seconds: number): string {
  if (!seconds) return "";
  const d = new Date(seconds * 1000);
  return `${d.getFullYear()}/${pad(d.getMonth() + 1)}/${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

/** ビルドの記号の起点（2026-01-01 00:00 UTC） */
const BUILD_EPOCH = Date.UTC(2026, 0, 1);

/**
 * ビルドした時刻を、起点からの分を 36 進の大文字 5 桁にした記号。
 * 時刻をそのまま見せないため。桁をそろえてあるので、文字の順に並べると古い順になる（0〜9 は A〜Z より前）
 */
export function buildCode(builtAt: number): string {
  const minutes = Math.max(0, Math.floor((builtAt - BUILD_EPOCH) / 60000));
  return minutes.toString(36).toUpperCase().padStart(5, "0");
}

export function versionLabel(version: string, build: BuildInfo | null): string {
  if (!build) return `v${version} · 開発中`;
  return `v${build.version} · ビルド ${buildCode(build.builtAt)} · ${build.commit}${build.dirty ? "（未コミットの変更あり）" : ""}`;
}

export interface TreeRow {
  id: number;
  depth: number;
  name: string;
  icon: string | null;
  hasChildren: boolean;
  expanded: boolean;
  current: boolean;
}

export interface ListRow {
  id: number;
  name: string;
  icon: string | null;
  dir: boolean;
  size: string;
  type: string;
  mtime: string;
  guid: string;
  meta: boolean;
  preview: boolean;
  /** 注意する書き方（codeOnly のときだけ。空なら何も出さない） */
  caution: string;
  /** 探した結果のとき、今のフォルダから見た場所 */
  location: string;
  selected: boolean;
  focused: boolean;
}

export interface ViewModel {
  phase: State["phase"];
  menu: {
    open: Menu | null;
    canOpen: boolean;
    /** 展開先へ展開（Ctrl+E）。選んだものがあればそれだけ、無ければすべて */
    canExtractToDest: boolean;
    canQuit: boolean;
    canSettings: boolean;
    /** 最近開いたファイル（label は番号と名前、path は押したときに開くもの） */
    recent: { path: string; label: string }[];
    /** 「終了」に出すショートカット（Esc で終了する設定のときだけ） */
    quitShortcut: string | null;
  };
  /** 右クリックのメニュー。出していなければ null */
  contextMenu: { x: number; y: number; items: ContextMenuItem[] } | null;
  toolbar: {
    canOpen: boolean;
    canExtractSelected: boolean;
    canExtractAll: boolean;
    canUp: boolean;
    includeMeta: boolean;
    metaEnabled: boolean;
    filter: string;
    filterEnabled: boolean;
  };
  dest: { value: string; enabled: boolean; canReveal: boolean; packageFolder: boolean };
  tree: {
    rows: TreeRow[];
    width: number;
    dragEnabled: boolean;
    /** 今のフォルダーの行（見えていなければ -1）。キーで動いたときに見える所まで送る */
    currentIndex: number;
  } | null;
  list: {
    rows: ListRow[];
    sort: { key: SortKey; desc: boolean };
    showLocation: boolean;
    /** 「注意」の列を出す（codeOnly のとき） */
    showCaution: boolean;
    dragEnabled: boolean;
    focusIndex: number;
    empty: string | null;
  } | null;
  /** 右のプレビューの欄（パッケージを開いている間は出す） */
  preview: { width: number; body: PreviewBody } | null;
  progress: { label: string; percent: number | null; cancelling: boolean } | null;
  notices: Notice[];
  modal: Modal;
  /** 設定のダイアログ。開いていなければ null */
  settings: {
    /** 右クリックのメニュー（.unitypackage と .zip） */
    items: SettingsItem[];
    /** 状態を読み込んでいる、または変えている */
    working: boolean;
    checkUpdates: boolean;
    escQuits: boolean;
  } | null;
  dropOverlay: boolean;
  status: {
    counts: string;
    path: string;
    version: string;
    /** 新しい版の更新ボタン。無ければ出さない */
    update: { label: string; enabled: boolean } | null;
    /** スクリプト・DLL などが入っているときの注意。押すとそれだけを一覧に出す。無ければ出さない */
    codeWarning: { label: string; title: string; enabled: boolean; active: boolean } | null;
  };
}

export interface ContextMenuItem {
  action: ContextAction;
  label: string;
  enabled: boolean;
  /** 前に区切りの線を引く */
  separator: boolean;
}

function contextMenuView(state: State): ViewModel["contextMenu"] {
  const m = state.contextMenu;
  const pkg = state.pkg;
  if (!m || !pkg) return null;
  const ready = state.phase === "ready";
  const item = (action: ContextAction, label: string, enabled: boolean, separator = false): ContextMenuItem => ({
    action,
    label,
    enabled,
    separator,
  });
  if (m.id === null) return { x: m.x, y: m.y, items: [item("extractAll", "すべて展開", ready)] };
  const targets = contextTargets(state);
  const any = targets.length > 0;
  return {
    x: m.x,
    y: m.y,
    items: [
      item("open", "開く", ready && targets.length === 1),
      item("extract", "展開先へ展開", ready && any, true),
      item("copyName", "名前をコピー", any, true),
      item("copyPath", "パスをコピー", any),
      item("copyGuid", "GUID をコピー", targets.some((i) => pkg.nodes[i]?.guid)),
    ],
  };
}

const baseName = (path: string) => path.slice(Math.max(path.lastIndexOf("\\"), path.lastIndexOf("/")) + 1);

export interface SettingsItem {
  target: ShellMenuTarget;
  label: string;
  /** 右クリックのメニューに、この exe が登録されている */
  checked: boolean;
  enabled: boolean;
  /** 別の場所の exe が登録されているときの、その場所 */
  otherExe: string | null;
}

const SHELL_MENU_LABELS: Record<ShellMenuTarget, string> = {
  unitypackage: ".unitypackage の右クリックメニューに「UnityPackage Tree Browser で開く」を出す",
  zip: ".zip の右クリックメニューにも出す",
};

function settingsView(state: State, modal: Extract<Modal, { type: "settings" }>): NonNullable<ViewModel["settings"]> {
  const menu = modal.shellMenu;
  const targets: ShellMenuTarget[] = ["unitypackage", "zip"];
  return {
    items: targets.map((target) => ({
      target,
      label: SHELL_MENU_LABELS[target],
      checked: menu?.[target].pointsHere ?? false,
      enabled: !modal.busy && menu !== null,
      otherExe: menu && !menu[target].pointsHere ? menu[target].registered : null,
    })),
    working: modal.busy || menu === null,
    checkUpdates: state.settings.checkUpdates,
    escQuits: state.settings.escQuits,
  };
}

export type PreviewBody =
  /** 何を出すかの案内（ファイルを選んでいない、複数を選んでいる、など） */
  | { kind: "hint"; text: string }
  | { kind: "loading"; name: string }
  | { kind: "image"; name: string; url: string; caption: string }
  | {
      kind: "text";
      name: string;
      text: string;
      note: string | null;
      /** .cs で、見つかった書き方。調べていない・.cs でなければ null */
      findings: Finding[] | null;
      /** 本文で印を付ける行（1 始まり、昇順、重複なし） */
      marks: number[];
      findingsNote: string | null;
    }
  /** シーン・Prefab。3D（view3d）・構成（rows）・テキストを、mode で切り替えて見せる */
  | {
      kind: "outline";
      name: string;
      /** 切り替えのボタン（形を持つものが無ければ 3D は出さない） */
      modes: { mode: PreviewMode; label: string }[];
      mode: PreviewMode;
      rows: OutlineRowView[];
      note: string;
      text: string;
      textNote: string | null;
      view3d: View3d;
    }
  /** 3D モデル。id が変わったら描き直す */
  | { kind: "model"; name: string; id: number; format: ModelFormat; data: ArrayBuffer; caption: string; hint: string }
  | { kind: "message"; name: string; text: string };

/** シーン・Prefab の 3D。ready は id が変わったら描き直す */
export type View3d =
  | { kind: "loading" }
  | { kind: "ready"; id: number; data: ArrayBuffer; caption: string; hint: string }
  | { kind: "failed"; text: string };

export type OutlineRowView = {
  depth: number;
  name: string;
  /** コンポーネントの名前など（空なら出さない） */
  detail: string;
  inactive: boolean;
  /** 入れ子の Prefab */
  prefab: boolean;
};

export type Finding = { line: number; label: string; text: string };

/** 規則の表示名（長い形・一覧に出す短い形）。表の順が一覧に出す順 */
const RULES: Record<string, { label: string; short: string }> = {
  process: { label: "外部プログラムの起動", short: "起動" },
  network: { label: "通信", short: "通信" },
  delete: { label: "ファイルの削除", short: "削除" },
  autorun: { label: "Unity で自動で動く処理", short: "自動実行" },
  registry: { label: "レジストリ", short: "レジストリ" },
  native: { label: "Windows の機能の直接呼び出し", short: "ネイティブ" },
  loadCode: { label: "コードの読み込み", short: "コード読込" },
  base64: { label: "Base64 の復元", short: "Base64" },
};
const RULE_ORDER = [...Object.keys(RULES), "other"];
const OTHER_RULE = { label: "その他", short: "その他" };

const ruleKey = (rule: string) => (Object.hasOwn(RULES, rule) ? rule : "other");
const ruleOf = (rule: string) => (Object.hasOwn(RULES, rule) ? RULES[rule] : OTHER_RULE);

const SCAN_NOTE_EXPLAIN =
  "スクリプト（.cs）の中から、外部プログラムの起動・通信・ファイルの削除などの決まった書き方を探します。見つからなくても安全とは限りません。DLL の中は調べていません。";

/** 一覧の「注意」の列。例：「3 · 起動・通信」（列が狭くても数が見えるよう、数を先に出す） */
function cautionOf(state: State, node: Pkg["nodes"][number], id: number): string {
  if (isCsFile(node)) {
    const file = state.scan?.files[id];
    if (!file) return state.scan?.failed ? "" : "調べています…";
    if (file.skipped) return "調べていません";
    if (file.hits.length === 0) return "";
    const keys = new Set(file.hits.map((h) => ruleKey(h.rule)));
    const labels = RULE_ORDER.filter((k) => keys.has(k)).map((k) => (k === "other" ? OTHER_RULE.short : RULES[k].short));
    return `${file.hits.length.toLocaleString()} · ${labels.join("・")}`;
  }
  return codeKind(node) !== null ? "中は調べていません" : "";
}

/** .cs のプレビューに添える、見つかった書き方と印を付ける行 */
function findingsView(
  state: State,
  id: number,
  isCs: boolean,
): { findings: Finding[] | null; marks: number[]; findingsNote: string | null } {
  const none = { findings: null, marks: [], findingsNote: null };
  if (!isCs || !state.scan) return none;
  const file: CodeFileDto | undefined = state.scan.files[id];
  if (!file) return state.scan.running > 0 ? { ...none, findingsNote: "注意する書き方を調べています…" } : none;
  if (file.skipped) return { ...none, findingsNote: file.skipped };
  const findings = file.hits.map((h) => ({ line: h.line, label: ruleOf(h.rule).label, text: h.text }));
  const marks = [...new Set(findings.map((f) => f.line))].sort((a, b) => a - b);
  const findingsNote =
    findings.length === 0
      ? "決まった書き方は見つかりませんでした（安全という意味ではありません）"
      : `注意する書き方 ${findings.length.toLocaleString()} 箇所（見つからなくても安全とは限りません）${file.more ? "。200 箇所まで表示しています" : ""}`;
  return { findings, marks, findingsNote };
}

const TEXT_NOTE = "先頭の 512 KB だけを表示しています";
const MODEL_HINT = "ドラッグで回す · ホイールで寄る · 右ドラッグで動かす · ダブルクリックで戻す（色はパッケージの中の .mat から付け、陰影は再現しません）";

function statsCaption(s: ModelStats | null, empty: string): string {
  if (!s) return "描いています…";
  const parts = [s.triangles === 0 ? empty : `メッシュ ${s.meshes.toLocaleString()} 個 · 三角形 ${s.triangles.toLocaleString()}`];
  if (s.missing > 0) parts.push(`パッケージに無いなどで出せなかったもの ${s.missing.toLocaleString()} 個`);
  if (s.missingTextures > 0) parts.push(`出せなかったテクスチャ ${s.missingTextures.toLocaleString()} 個`);
  return parts.join(" · ");
}

function view3d(scene: ScenePreview, id: number): View3d {
  switch (scene.status) {
    case "idle":
    case "loading":
      return { kind: "loading" };
    case "failed":
      return { kind: "failed", text: scene.text };
    case "ready":
      return {
        kind: "ready",
        id,
        data: scene.data,
        caption: statsCaption(scene.stats, "表示できる形がありませんでした"),
        hint: MODEL_HINT,
      };
  }
}

function outlineRow(r: OutlineRow): OutlineRowView {
  const parts = r.prefab ? [`Prefab：${r.source ?? "パッケージにありません"}`, ...r.components] : r.components;
  return {
    depth: r.depth,
    name: r.name || "（名前なし）",
    detail: parts.join(" · "),
    inactive: !r.active,
    prefab: r.prefab,
  };
}

/** ステータスバーの注意の後ろに足す、.cs を調べた結果（先頭に区切りを含む。何も足さないなら空） */
function scanSummary(state: State): string {
  const scan = state.scan;
  if (!scan) return "";
  if (scan.running > 0) return " · 調べています…";
  if (scan.failed) return " · 調べられませんでした";
  const files = Object.values(scan.files);
  const total = files.reduce((sum, f) => sum + f.hits.length, 0);
  if (total > 0) return ` · 注意する書き方 ${total.toLocaleString()} 箇所${files.some((f) => f.more) ? "以上" : ""}`;
  if (files.some((f) => !f.skipped)) return " · 決まった書き方は見つかりませんでした";
  return "";
}

/** スクリプト・DLL などが入っていれば、その注意 */
function codeWarning(state: State, pkg: Pkg): NonNullable<ViewModel["status"]["codeWarning"]> | null {
  const c = codeCounts(pkg);
  const parts = [
    c.script ? `スクリプト ${c.script.toLocaleString()}` : "",
    c.dll ? `DLL ${c.dll.toLocaleString()}` : "",
    c.program ? `実行ファイル ${c.program.toLocaleString()}` : "",
  ].filter((p) => p !== "");
  if (parts.length === 0) return null;
  const scanned = scanSummary(state);
  const title = [
    c.script || c.dll ? "スクリプトと DLL は、Unity にインポートすると動きます。" : "",
    c.program ? "実行ファイル（exe・bat など）は、開くと Windows の上で動きます。" : "",
    "作者を信頼できるものだけを使ってください。押すと、それらのファイルだけを一覧に出します。",
    c.unloaded ? "まだ開いていない unitypackage の中は数えていません。" : "",
    SCAN_NOTE_EXPLAIN,
  ]
    .filter((t) => t !== "")
    .join("\n");
  return {
    label: `⚠ ${parts.join("・")} が入っています${scanned}`,
    title,
    enabled: state.phase === "ready",
    active: state.codeOnly,
  };
}

function treeRows(state: State, pkg: Pkg): TreeRow[] {
  const open = new Set(state.expanded);
  const folderIcon = state.kinds[""]?.icon ?? null;
  return visibleTree(pkg, state.expanded).map(({ id, depth }) => ({
    id,
    depth,
    name: pkg.nodes[id].name,
    icon: pkg.nodes[id].package ? (state.kinds[".unitypackage"]?.icon ?? folderIcon) : folderIcon,
    // 開いていない unitypackage は、開くと中身が出る
    hasChildren: isUnloaded(pkg, id) || folderChildren(pkg, id).length > 0,
    expanded: open.has(id),
    current: id === state.folder,
  }));
}

function treeView(state: State, pkg: Pkg, ready: boolean): NonNullable<ViewModel["tree"]> {
  const rows = treeRows(state, pkg);
  return {
    rows,
    width: state.treeWidth,
    dragEnabled: ready,
    currentIndex: rows.findIndex((r) => r.current),
  };
}

function previewBody(state: State, pkg: Pkg): PreviewBody {
  const p = state.preview;
  if (!p) {
    const n = state.selection.length;
    if (n > 1) return { kind: "hint", text: `${n} 個を選んでいます` };
    if (n === 1) {
      const node = pkg.nodes[state.selection[0]];
      if (node?.package) {
        if (node.encrypted) return { kind: "hint", text: "パスワード付きのため、開けません" };
        return {
          kind: "hint",
          text: node.loaded
            ? `unitypackage（${formatTotal(node.size)}）。ダブルクリックで中へ移ります`
            : `unitypackage（${formatTotal(node.size)}）。ダブルクリックで中を開きます`,
        };
      }
      return { kind: "hint", text: "フォルダーです" };
    }
    return { kind: "hint", text: "ファイルを1つ選ぶと、中身をここに表示します" };
  }
  const name = pkg.nodes[p.id]?.name ?? "";
  const c = p.content;
  if (!c) return { kind: "loading", name };
  switch (c.kind) {
    case "image": {
      const size = c.width && c.height ? `${c.width} × ${c.height}` : "";
      return { kind: "image", name, url: c.url, caption: c.unity ? "Unity が作ったプレビュー" : size };
    }
    case "text":
      return {
        kind: "text",
        name,
        text: c.text,
        note: c.truncated ? TEXT_NOTE : null,
        ...findingsView(state, p.id, !!pkg.nodes[p.id] && isCsFile(pkg.nodes[p.id])),
      };
    case "outline": {
      // 形を持つものが無ければ 3D は出さず、構成を見せる
      const can3d = c.shapes > 0;
      const modes: { mode: PreviewMode; label: string }[] = [
        ...(can3d ? [{ mode: "3d" as const, label: "3D" }] : []),
        { mode: "outline", label: "構成" },
        { mode: "text", label: "テキスト" },
      ];
      return {
        kind: "outline",
        name,
        modes,
        mode: state.previewMode === "3d" && !can3d ? "outline" : state.previewMode,
        rows: c.rows.map(outlineRow),
        note: c.rowsTruncated
          ? `先頭の ${c.rows.length} 個だけを表示しています`
          : `${c.rows.length} 個のオブジェクト`,
        text: c.text,
        textNote: c.truncated ? TEXT_NOTE : null,
        view3d: view3d(c.scene, p.id),
      };
    }
    case "model":
      return {
        kind: "model",
        name,
        id: p.id,
        format: c.format,
        data: c.data,
        caption: statsCaption(c.stats, "形がありません（アニメーションだけのファイルかもしれません）"),
        hint: MODEL_HINT,
      };
    case "message":
      return { kind: "message", name, text: c.text };
  }
}

function progressLabel(state: State): string {
  switch (state.phase) {
    case "opening":
      return "開いています";
    case "loadingInner":
      return "unitypackage を開いています";
    case "extracting":
      return "展開しています";
    case "dragging":
      return state.progress && state.progress.planned > 0 && state.progress.done >= state.progress.planned
        ? "ドラッグ中"
        : "ドラッグの準備をしています";
    case "launching":
      return "ファイルを開いています";
    default:
      return "";
  }
}

export function viewModel(state: State): ViewModel {
  const pkg = state.pkg;
  const ready = state.phase === "ready";
  const idle = state.phase === "ready" || state.phase === "empty";
  const busy = isBusy(state);
  const canExtractSelected = ready && state.selection.length > 0;
  const canExtractAll = ready && !!pkg;

  let list: ViewModel["list"] = null;
  let counts = "";
  let path = "";
  if (pkg) {
    const ids = listIds(state);
    const selected = new Set(state.selection);
    const showLocation = state.filter.trim() !== "" || state.codeOnly;
    const rows = ids.map((id): ListRow => {
      const n = pkg.nodes[id];
      const key = kindKey(n);
      return {
        id,
        name: n.name,
        icon: state.kinds[key]?.icon ?? null,
        dir: n.dir,
        size: n.dir && !n.package ? "" : formatSize(n.size),
        type: typeName(state.kinds, key),
        mtime: formatDate(n.mtime),
        guid: n.guid,
        meta: n.meta,
        preview: n.preview,
        caution: state.codeOnly ? cautionOf(state, n, id) : "",
        location: showLocation
          ? ancestry(pkg, n.parent)
              .slice(ancestry(pkg, state.folder).length)
              .map((i) => pkg.nodes[i].name)
              .join("/")
          : "",
        selected: selected.has(id),
        focused: id === state.focus,
      };
    });
    list = {
      rows,
      sort: state.sort,
      showLocation,
      showCaution: state.codeOnly,
      dragEnabled: ready,
      focusIndex: state.focus === null ? -1 : ids.indexOf(state.focus),
      empty:
        rows.length === 0
          ? showLocation
            ? "見つかりませんでした"
            : isUnloaded(pkg, state.folder)
              ? "まだ開いていない unitypackage です"
              : "このフォルダーは空です"
          : null,
    };
    // zip の中の unitypackage は、エクスプローラーの zip と同じくファイルとして数える
    const dirs = ids.filter((i) => pkg.nodes[i].dir && !pkg.nodes[i].package).length;
    const files = ids.length - dirs;
    const bytes = ids.reduce((sum, i) => sum + pkg.nodes[i].size, 0);
    const sel = state.selection.length;
    counts = `${formatTotal(bytes)}　フォルダー: ${dirs}　ファイル: ${files}${sel ? `　選択: ${sel}` : ""}`;
    const p = displayPath(pkg, state.folder);
    path = state.codeOnly
      ? "スクリプト・DLL などだけを表示しています（Esc で戻る）"
      : p
        ? `${p}/`
        : `${pkg.name}`;
  }

  const preview = pkg ? { width: state.previewWidth, body: previewBody(state, pkg) } : null;

  let percent: number | null = null;
  const p = state.progress;
  if (p) {
    if (p.planned > 0) percent = Math.min(100, (p.read / Math.max(1, p.total)) * 100);
    else if (p.total > 0) percent = Math.min(100, (p.read / p.total) * 100);
  }

  return {
    phase: state.phase,
    menu: {
      open: state.menu,
      canOpen: idle,
      canExtractToDest: canExtractSelected || canExtractAll,
      canQuit: idle,
      canSettings: idle,
      recent: state.recent.map((path, i) => ({ path, label: `${i + 1} ${baseName(path)}` })),
      quitShortcut: state.settings.escQuits ? "Esc" : null,
    },
    contextMenu: contextMenuView(state),
    toolbar: {
      canOpen: idle,
      canExtractSelected,
      canExtractAll,
      canUp: ready && !!pkg && (state.folder !== ROOT || state.filter !== "" || state.codeOnly),
      includeMeta: state.settings.includeMeta,
      metaEnabled: !busy,
      filter: state.filter,
      filterEnabled: ready,
    },
    dest: {
      value: state.destDraft,
      enabled: !busy,
      canReveal: state.destDraft.trim() !== "",
      packageFolder: state.settings.packageFolder,
    },
    tree: pkg ? treeView(state, pkg, ready) : null,
    list,
    preview,
    progress: busy ? { label: progressLabel(state), percent, cancelling: state.cancelling } : null,
    notices: state.notices,
    modal: state.modal,
    settings: state.modal.type === "settings" ? settingsView(state, state.modal) : null,
    dropOverlay: state.dragOver,
    status: {
      counts,
      path,
      version: versionLabel(state.version, state.build),
      update: state.update
        ? {
            label: state.updating ? `v${state.update} に更新しています…` : `再起動して v${state.update} に更新`,
            enabled: !state.updating && !busy && state.modal.type === "none",
          }
        : null,
      codeWarning: pkg ? codeWarning(state, pkg) : null,
    },
  };
}
