import type { Event, Modal } from "../app/machine";

/** 上書きの確認とバージョン情報。どれを出すかは状態機械が決める */
export function Dialogs({ modal, version, onEvent }: { modal: Modal; version: string; onEvent: (e: Event) => void }) {
  if (modal.type === "about") {
    return (
      <div className="modal">
        <div className="dialog" role="dialog" aria-label="バージョン情報">
          <h2 className="dialog__title">UnityPackage Tree Browser</h2>
          <p>unitypackage の中身をエクスプローラー風に表示して取り出すツール。</p>
          <p className="dialog__version">{version}</p>
          <div className="dialog__buttons">
            <button type="button" className="button is-primary" onClick={() => onEvent({ type: "modalClosed" })}>
              閉じる
            </button>
          </div>
        </div>
      </div>
    );
  }
  if (modal.type === "conflict") {
    return (
      <div className="modal">
        <div className="dialog" role="dialog" aria-label="上書きの確認">
          <h2 className="dialog__title">同じ名前のファイルがあります</h2>
          <p>展開先に、同じ名前のファイルが {modal.count} 個あります。</p>
          <ul className="dialog__list">
            {modal.samples.map((s) => (
              <li key={s}>{s}</li>
            ))}
            {modal.count > modal.samples.length && <li>ほか {modal.count - modal.samples.length} 個</li>}
          </ul>
          <div className="dialog__buttons">
            <button
              type="button"
              className="button is-primary"
              onClick={() => onEvent({ type: "conflictChosen", choice: "overwrite" })}
            >
              上書きする
            </button>
            <button type="button" className="button" onClick={() => onEvent({ type: "conflictChosen", choice: "skip" })}>
              既にあるものは飛ばす
            </button>
            <button type="button" className="button" onClick={() => onEvent({ type: "conflictChosen", choice: "cancel" })}>
              やめる
            </button>
          </div>
        </div>
      </div>
    );
  }
  return null;
}
