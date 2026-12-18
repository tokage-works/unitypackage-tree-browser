// Rust 側（src-tauri/src/commands.rs）とやりとりする形

export interface Settings {
  /** 展開先のフォルダ（空なら未指定） */
  dest: string;
  /** .meta も書き出す */
  includeMeta: boolean;
  /** 展開先の下にパッケージ名のフォルダを作る */
  packageFolder: boolean;
  /** 左のツリーの幅（px） */
  treeWidth: number;
  /** 右のプレビューの幅（px） */
  previewWidth: number;
  /** 一覧の並べ方 */
  sort: { key: "name" | "size" | "type" | "mtime" | "guid"; desc: boolean };
  /** 新しい版を自動で確かめる（Setup で入れた版だけ） */
  checkUpdates: boolean;
  /** 閉じるものが何も無いとき、Esc で終了する */
  escQuits: boolean;
}

export interface BuildInfo {
  version: string;
  /** UNIX 時刻のミリ秒 */
  builtAt: number;
  commit: string;
  dirty: boolean;
}

/** エクスプローラーの右クリックのメニューへの登録（1つの種類のぶん） */
export interface ShellMenuItem {
  /** 登録されている exe。無ければ null */
  registered: string | null;
  /** 登録が、この exe を指している */
  pointsHere: boolean;
  thisExe: string;
}

/** 右クリックのメニューを出す種類 */
export type ShellMenuTarget = "unitypackage" | "zip";

/** エクスプローラーの右クリックのメニューへの登録（.unitypackage と .zip） */
export type ShellMenu = Record<ShellMenuTarget, ShellMenuItem>;

export interface Context {
  version: string;
  build: BuildInfo | null;
  settings: Settings;
  notices: string[];
  startupPath: string | null;
  /** ダウンロードまで済んだ新しい版 */
  update: string | null;
  /** 最近開いたファイル（新しい順） */
  recent: string[];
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
  /** zip の中の unitypackage（dir は true。中へ入ると開く） */
  package: boolean;
  /** package のとき、中を開いてある */
  loaded: boolean;
  /** zip のパスワード付きの項目 */
  encrypted: boolean;
}

export type Issues = { unsafePaths: number; duplicates: number; noPathname: number };

export interface PackageDto {
  id: number;
  path: string;
  name: string;
  size: number;
  nodes: NodeDto[];
  issues: Issues;
  /** 開いたものが zip */
  zip: boolean;
  notices: { kind: "info" | "error"; text: string }[];
  /** 開いたあとの、最近開いたファイル（新しい順） */
  recent: string[];
}

/** zip の中の unitypackage を開いたときに足すノード（番号は start から続く） */
export interface InnerDto {
  node: number;
  start: number;
  nodes: NodeDto[];
  issues: Issues;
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
  /** Unity のプロジェクトの中へ .meta なしで出すことを、確かめ済み */
  unityChecked?: boolean;
}

export type ExtractOutcome =
  | { kind: "conflicts"; count: number; samples: string[] }
  /** 展開先が Unity のプロジェクトの中で、.meta を出さない設定 */
  | { kind: "unityProject"; root: string }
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

/** .cs の「注意する書き方」の1か所。rule は Rust の規則の key（知らない key は「その他」として扱う） */
export interface CodeHitDto {
  /** 1 始まり */
  line: number;
  rule: string;
  text: string;
}

export interface CodeFileDto {
  /** ノードの番号 */
  id: number;
  hits: CodeHitDto[];
  /** 上限を超えて、これ以上ある */
  more: boolean;
  /** 調べなかった理由。調べたなら null */
  skipped: string | null;
}

export interface CodeScanDto {
  files: CodeFileDto[];
}

/** 選んだファイルのプレビュー（commands.rs の PreviewDto） */
export type PreviewContent =
  | {
      kind: "image";
      /** data URL */
      url: string;
      width: number | null;
      height: number | null;
      /** ファイルそのものではなく、Unity が作ったプレビュー */
      unity: boolean;
    }
  | { kind: "text"; text: string; truncated: boolean }
  /** シーン・Prefab の構成と、テキスト。scene は 3D の組み立て（画面が別に読む） */
  | (OutlineDto & { scene: ScenePreview })
  /** 3D モデル。data はファイルの中身。stats は画面が描いたあとに分かる */
  | { kind: "model"; format: ModelFormat; data: ArrayBuffer; stats: ModelStats | null }
  /** 見せられないときの理由 */
  | { kind: "message"; text: string };

export type ModelFormat = "fbx" | "obj";

/** 描いた 3D の、メッシュと三角形の数。missing・missingTextures は、パッケージに無いなどで出せなかった形・テクスチャの数 */
export type ModelStats = { meshes: number; triangles: number; missing: number; missingTextures: number };

/** シーン・Prefab の構成（Rust の preview が返すもの）。shapes は 3D で見せる形を持つものの数 */
export type OutlineDto = {
  kind: "outline";
  rows: OutlineRow[];
  rowsTruncated: boolean;
  text: string;
  truncated: boolean;
  shapes: number;
};

/**
 * シーン・Prefab の 3D の組み立て。
 * idle：まだ読んでいない、loading：読んでいる、ready：読めた（stats は描いたあとに分かる）、failed：読めなかった
 */
export type ScenePreview =
  | { status: "idle" }
  | { status: "loading" }
  | { status: "ready"; data: ArrayBuffer; stats: ModelStats | null }
  | { status: "failed"; text: string };

/** Rust の preview が返すもの。3D モデルは種類だけを返し、中身は preview_model で別に受け取る */
export type PreviewDto =
  | Exclude<PreviewContent, { kind: "model" } | { kind: "outline" }>
  | OutlineDto
  | { kind: "model"; format: ModelFormat };

/** シーン・Prefab の構成の1行（GameObject か、入れ子の Prefab） */
export type OutlineRow = {
  depth: number;
  name: string;
  /** コンポーネントの名前（Transform は除く） */
  components: string[];
  active: boolean;
  /** 入れ子の Prefab */
  prefab: boolean;
  /** 入れ子の Prefab の元のファイル名。パッケージに無ければ null */
  source: string | null;
};

/** バージョン情報から開くリンク：制作者のサイト・このツールのページ・X・BOOTH。行き先は Rust（commands.rs の open_link）が決める */
export type Link = "site" | "github" | "x" | "booth";
