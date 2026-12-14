// 状態から、各 View に渡す表示用の値を作る（純粋な関数）。View はこの値を描くだけ

import { listIds, type SortKey, typeName } from "./listing";
import { isBusy, type Menu, type Modal, type Notice, type State } from "./machine";
import { ancestry, displayPath, kindKey, type Pkg, ROOT } from "./pkg";
import type { BuildInfo } from "./types";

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

export function versionLabel(version: string, build: BuildInfo | null): string {
  if (!build) return `v${version} · 開発中`;
  const d = new Date(build.builtAt);
  const date = `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
  return `v${build.version} · ${date} · ${build.commit}${build.dirty ? "（未コミットの変更あり）" : ""}`;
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
  };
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
  tree: { rows: TreeRow[]; width: number; dragEnabled: boolean } | null;
  list: {
    rows: ListRow[];
    sort: { key: SortKey; desc: boolean };
    showLocation: boolean;
    dragEnabled: boolean;
    focusIndex: number;
    empty: string | null;
  } | null;
  preview: { url: string; name: string } | null;
  progress: { label: string; percent: number | null; cancelling: boolean } | null;
  notices: Notice[];
  modal: Modal;
  /** 設定のダイアログ。開いていなければ null */
  settings: {
    /** 右クリックのメニューに、この exe が登録されている */
    checked: boolean;
    enabled: boolean;
    /** 状態を読み込んでいる、または変えている */
    working: boolean;
    /** 別の場所の exe が登録されているときの、その場所 */
    otherExe: string | null;
  } | null;
  dropOverlay: boolean;
  status: {
    counts: string;
    path: string;
    version: string;
    /** 新しい版の更新ボタン。無ければ出さない */
    update: { label: string; enabled: boolean } | null;
  };
}

function treeRows(state: State, pkg: Pkg): TreeRow[] {
  const rows: TreeRow[] = [];
  const open = new Set(state.expanded);
  const folderIcon = state.kinds[""]?.icon ?? null;
  const walk = (id: number, depth: number) => {
    const kids = pkg.children[id].filter((c) => pkg.nodes[c].dir);
    const expanded = open.has(id);
    rows.push({
      id,
      depth,
      name: pkg.nodes[id].name,
      icon: folderIcon,
      hasChildren: kids.length > 0,
      expanded,
      current: id === state.folder,
    });
    if (expanded) for (const c of kids) walk(c, depth + 1);
  };
  walk(ROOT, 0);
  return rows;
}

function progressLabel(state: State): string {
  switch (state.phase) {
    case "opening":
      return "開いています";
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
    const showLocation = state.filter.trim() !== "";
    const rows = ids.map((id): ListRow => {
      const n = pkg.nodes[id];
      const key = kindKey(n);
      return {
        id,
        name: n.name,
        icon: state.kinds[key]?.icon ?? null,
        dir: n.dir,
        size: n.dir ? "" : formatSize(n.size),
        type: typeName(state.kinds, key),
        mtime: formatDate(n.mtime),
        guid: n.guid,
        meta: n.meta,
        preview: n.preview,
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
      dragEnabled: ready,
      focusIndex: state.focus === null ? -1 : ids.indexOf(state.focus),
      empty: rows.length === 0 ? (showLocation ? "見つかりませんでした" : "このフォルダーは空です") : null,
    };
    const dirs = ids.filter((i) => pkg.nodes[i].dir).length;
    const files = ids.length - dirs;
    const bytes = ids.reduce((sum, i) => sum + pkg.nodes[i].size, 0);
    const sel = state.selection.length;
    counts = `${formatTotal(bytes)}　フォルダー: ${dirs}　ファイル: ${files}${sel ? `　選択: ${sel}` : ""}`;
    const p = displayPath(pkg, state.folder);
    path = p ? `${p}/` : `${pkg.name}`;
  }

  const preview =
    pkg && state.preview?.url ? { url: state.preview.url, name: pkg.nodes[state.preview.id]?.name ?? "" } : null;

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
    },
    toolbar: {
      canOpen: idle,
      canExtractSelected,
      canExtractAll,
      canUp: ready && !!pkg && (state.folder !== ROOT || state.filter !== ""),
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
    tree: pkg ? { rows: treeRows(state, pkg), width: state.treeWidth, dragEnabled: ready } : null,
    list,
    preview,
    progress: busy ? { label: progressLabel(state), percent, cancelling: state.cancelling } : null,
    notices: state.notices,
    modal: state.modal,
    settings:
      state.modal.type === "settings"
        ? {
            checked: state.modal.shellMenu?.pointsHere ?? false,
            enabled: !state.modal.busy && state.modal.shellMenu !== null,
            working: state.modal.busy || state.modal.shellMenu === null,
            otherExe:
              state.modal.shellMenu && !state.modal.shellMenu.pointsHere ? state.modal.shellMenu.registered : null,
          }
        : null,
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
    },
  };
}
