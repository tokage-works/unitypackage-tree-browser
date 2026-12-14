// Rust 側（src-tauri/src/commands.rs）とやりとりする形

export interface Settings {
  /** 展開先のフォルダ（空なら未指定） */
  dest: string;
  /** .meta も書き出す */
  includeMeta: boolean;
  /** 展開先の下にパッケージ名のフォルダを作る */
  packageFolder: boolean;
}

export interface BuildInfo {
  version: string;
  /** UNIX 時刻のミリ秒 */
  builtAt: number;
  commit: string;
  dirty: boolean;
}

/** エクスプローラーの右クリックのメニューへの登録 */
export interface ShellMenu {
  /** 登録されている exe。無ければ null */
  registered: string | null;
  /** 登録が、この exe を指している */
  pointsHere: boolean;
  thisExe: string;
}

export interface Context {
  version: string;
  build: BuildInfo | null;
  settings: Settings;
  notices: string[];
  startupPath: string | null;
  /** ダウンロードまで済んだ新しい版 */
  update: string | null;
}

export interface NodeDto {
  /** 親の番号。根は -1 */
  parent: number;
  name: string;
  dir: boolean;
  size: number;
  files: number;
  /** パッケージに項目の無い途中のフォルダは空 */
  guid: string;
  meta: boolean;
  preview: boolean;
  /** UNIX 時刻の秒。無ければ 0 */
  mtime: number;
}

export interface PackageDto {
  id: number;
  path: string;
  name: string;
  size: number;
  nodes: NodeDto[];
  issues: { unsafePaths: number; duplicates: number; noPathname: number };
}

export interface Progress {
  read: number;
  total: number;
  done: number;
  planned: number;
}

export type OnConflict = "ask" | "overwrite" | "skip";

export interface ExtractRequest {
  packageId: number;
  base: number;
  ids: number[];
  dest: string;
  includeMeta: boolean;
  packageFolder: boolean;
  onConflict: OnConflict;
}

export type ExtractOutcome =
  | { kind: "conflicts"; count: number; samples: string[] }
  | { kind: "done"; written: number; skipped: number; missing: number; dest: string };

export interface DragRequest {
  packageId: number;
  base: number;
  ids: number[];
  includeMeta: boolean;
  /** パッケージ名のフォルダに入れてドラッグする */
  packageFolder: boolean;
}

export interface DragOutcome {
  dropped: boolean;
  released: boolean;
}

export interface FileKind {
  /** `.png` の形（小文字）。フォルダは空 */
  ext: string;
  /** PNG の data URL */
  icon: string | null;
  typeName: string;
}
