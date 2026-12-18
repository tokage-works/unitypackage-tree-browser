// Rust 側との通信。@tauri-apps/api を使うのはこのファイルだけ。
// コマンドの名前・イベントの名前は src-tauri/src/commands.rs と揃える

import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import type {
  CodeScanDto,
  Context,
  DragOutcome,
  DragRequest,
  ExtractOutcome,
  ExtractRequest,
  FileKind,
  InnerDto,
  Link,
  ShellMenu,
  ShellMenuTarget,
  PackageDto,
  PreviewContent,
  PreviewDto,
  Progress,
  Settings,
} from "./types";

/** Rust から返る失敗は文字列。画面では Error に包み直して扱う */
async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(cmd, args);
  } catch (e) {
    throw new Error(typeof e === "string" ? e : "想定外のエラーが起きました");
  }
}

export const api = {
  getContext: () => call<Context>("get_context"),
  saveSettings: (settings: Settings) => call<void>("save_settings", { settings }),
  openPackage: (path: string) => call<PackageDto>("open_package", { path }),
  /** zip の中の unitypackage を開く */
  openInner: (packageId: number, id: number) => call<InnerDto>("open_inner", { packageId, id }),
  cancelJob: () => call<void>("cancel_job"),
  extract: (request: ExtractRequest) => call<ExtractOutcome>("extract", { request }),
  startDrag: (request: DragRequest) => call<DragOutcome>("start_drag", { request }),
  openItem: (packageId: number, id: number) => call<void>("open_item", { packageId, id }),
  reveal: (path: string) => call<void>("reveal", { path }),
  openLink: (link: Link) => call<void>("open_link", { link }),
  /** 3D モデルは、中身をバイト列のまま（文字に直さずに）受け取る */
  preview: async (packageId: number, id: number): Promise<PreviewContent> => {
    const dto = await call<PreviewDto>("preview", { packageId, id });
    if (dto.kind === "outline") return { ...dto, scene: { status: "idle" } };
    if (dto.kind !== "model") return dto;
    const data = await call<ArrayBuffer>("preview_model", { packageId, id });
    return { kind: "model", format: dto.format, data, stats: null };
  },
  /** シーン・Prefab の 3D の組み立て（形の置き場所と、使う fbx・obj の中身をまとめたバイト列。src/ui/scene3d.ts が読む） */
  previewScene: (packageId: number, id: number) => call<ArrayBuffer>("preview_scene", { packageId, id }),
  /** .cs の注意する書き方を調べる（root の下すべて） */
  scanCode: (packageId: number, root: number) => call<CodeScanDto>("scan_code", { packageId, root }),
  fileKinds: (exts: string[]) => call<FileKind[]>("file_kinds", { exts }),
  pickPackage: () => call<string | null>("pick_package"),
  pickDest: (current: string) => call<string | null>("pick_dest", { current }),
  applyUpdate: () => call<void>("apply_update"),
  shellMenuStatus: () => call<ShellMenu>("shell_menu_status"),
  setShellMenu: (target: ShellMenuTarget, enabled: boolean) =>
    call<ShellMenu>("set_shell_menu", { target, enabled }),
  /** クリップボードに文字列を入れる（右クリックメニューのコピー） */
  copyText: (text: string) => call<void>("copy_text", { text }),
  quit: () => call<void>("quit"),
};

export interface HostHandlers {
  onProgress: (p: Progress) => void;
  onDragEnter: () => void;
  onDragLeave: () => void;
  onDrop: (paths: string[]) => void;
  onUpdateReady: (version: string) => void;
}

/** ホストからの知らせを購読する。戻り値で購読をやめる */
export async function subscribe(h: HostHandlers): Promise<UnlistenFn> {
  const offs = await Promise.all([
    listen<Progress>("job-progress", (e) => h.onProgress(e.payload)),
    listen<string>("update-ready", (e) => h.onUpdateReady(e.payload)),
    getCurrentWebview().onDragDropEvent((e) => {
      const p = e.payload;
      if (p.type === "enter") h.onDragEnter();
      else if (p.type === "leave") h.onDragLeave();
      else if (p.type === "drop") h.onDrop(p.paths);
    }),
  ]);
  return () => {
    for (const off of offs) off();
  };
}
