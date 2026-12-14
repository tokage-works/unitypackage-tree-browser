// WebView をブラウザとして振る舞わせない（webview2-app スキルの browser-behavior.md）。
// release では Rust 側（shell.rs）でも右クリックメニューとブラウザのキーを止めている

/** m: 押している修飾キー（C=Ctrl, S=Shift, A=Alt を並べたもの）、k: e.key を小文字にしたもの */
export function isBrowserShortcut(m: string, k: string, dev: boolean): boolean {
  if (m === "") return ["f3", "f7", "f12"].includes(k) || (!dev && k === "f5");
  if (m === "C") return ["p", "f", "g", "j", "u", "s", "o", "n", "=", "-", "+", "0", ";"].includes(k) || (!dev && ["r", "f5"].includes(k));
  if (m === "CS") return ["r", "g", "p", "s", "j", "c", "n", "=", "-", "+", ";"].includes(k) || (!dev && k === "i");
  if (m === "S") return ["f3", "f5", "f10"].includes(k);
  if (m === "A") return ["arrowleft", "arrowright", "home"].includes(k);
  return false;
}

function mods(e: KeyboardEvent): string {
  return (e.ctrlKey ? "C" : "") + (e.shiftKey ? "S" : "") + (e.altKey ? "A" : "");
}

export function installBrowserGuards(dev: boolean): void {
  // capture 段で止める（要素側の処理より先に）
  window.addEventListener(
    "keydown",
    (e) => {
      if (isBrowserShortcut(mods(e), e.key.toLowerCase(), dev)) e.preventDefault();
    },
    true,
  );
  // Ctrl+ホイールの拡大
  window.addEventListener(
    "wheel",
    (e) => {
      if (e.ctrlKey) e.preventDefault();
    },
    { passive: false, capture: true },
  );
  // マウスの戻る・進むボタン、中ボタンの自動スクロール
  for (const type of ["mousedown", "mouseup"] as const) {
    window.addEventListener(
      type,
      (e) => {
        if (e.button === 1 || e.button === 3 || e.button === 4) e.preventDefault();
      },
      true,
    );
  }
  // 既定の右クリックメニュー（開発中は「検証」を使うので残す）
  if (!dev) {
    window.addEventListener("contextmenu", (e) => e.preventDefault(), true);
  }
  // 画像や文字のドラッグ（ファイルのドロップはネイティブ側で受けるので関係ない）
  window.addEventListener("dragstart", (e) => e.preventDefault(), true);
}
