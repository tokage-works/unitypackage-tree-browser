import type { Event, Modal } from "../app/machine";
import type { ViewModel } from "../app/viewmodel";

/** 上書きの確認・設定・バージョン情報。どれを出すかは状態機械が決める */
export function Dialogs({
  modal,
  settings,
  version,
  onEvent,
}: {
  modal: Modal;
  settings: ViewModel["settings"];
  version: string;
  onEvent: (e: Event) => void;
}) {
  if (settings) {
    return (
      <div className="modal">
        <div className="dialog" role="dialog" aria-label="設定">
          <h2 className="dialog__title">設定</h2>
          <h3 className="dialog__section">エクスプローラーの右クリックメニュー</h3>
          {settings.items.map((item) => (
            <div key={item.target}>
              <label className={`check${item.enabled ? "" : " is-disabled"}`}>
                <input
                  type="checkbox"
                  checked={item.checked}
                  disabled={!item.enabled}
                  onChange={() => onEvent({ type: "shellMenuToggled", target: item.target })}
                />
                {item.label}
              </label>
              {item.otherExe && (
                <p className="dialog__note">
                  別の場所の exe が登録されています（{item.otherExe}）。チェックを入れると、この exe に登録し直します。
                </p>
              )}
            </div>
          ))}
          <p className="dialog__note">
            Windows 11 では「その他のオプションを確認」（Shift+F10）の中に出ます。今のユーザーだけに登録し、管理者の権限は要りません。Unity で開く関連付けは変えません。
          </p>
          {settings.working && <p className="dialog__note">確かめています…</p>}
          <h3 className="dialog__section">動作</h3>
          <label className="check">
            <input
              type="checkbox"
              checked={settings.checkUpdates}
              onChange={() => onEvent({ type: "settingToggled", key: "checkUpdates" })}
            />
            新しい版を自動で確かめる（Setup で入れた版だけ。GitHub に問い合わせます）
          </label>
          <label className="check">
            <input
              type="checkbox"
              checked={settings.escQuits}
              onChange={() => onEvent({ type: "settingToggled", key: "escQuits" })}
            />
            閉じるものが何も無いとき、Esc で終了する
          </label>
          <div className="dialog__buttons">
            <button type="button" className="button is-primary" onClick={() => onEvent({ type: "modalClosed" })}>
              閉じる
            </button>
          </div>
        </div>
      </div>
    );
  }
  if (modal.type === "about") {
    return (
      <div className="modal">
        <div className="dialog" role="dialog" aria-label="バージョン情報">
          <h2 className="dialog__title">UnityPackage Tree Browser</h2>
          <p>unitypackage（zip に入ったものも）の中身をエクスプローラー風に表示して取り出すツール。</p>
          <p className="dialog__credit">
            制作：
            <button type="button" className="link" onClick={() => onEvent({ type: "linkClicked", link: "site" })}>
              tokage works
            </button>
          </p>
          <p className="dialog__version">{version}</p>
          <p className="dialog__links">
            <button type="button" className="link" onClick={() => onEvent({ type: "linkClicked", link: "github" })}>
              このツールのページ（GitHub）
            </button>
            <button type="button" className="link" onClick={() => onEvent({ type: "linkClicked", link: "x" })}>
              X（@vrctokage）
            </button>
            <button type="button" className="link" onClick={() => onEvent({ type: "linkClicked", link: "booth" })}>
              BOOTH
            </button>
          </p>
          <div className="dialog__buttons">
            <button type="button" className="button is-primary" onClick={() => onEvent({ type: "modalClosed" })}>
              閉じる
            </button>
          </div>
        </div>
      </div>
    );
  }
  if (modal.type === "unityMeta") {
    return (
      <div className="modal">
        <div className="dialog" role="dialog" aria-label="Unity のプロジェクトへの展開">
          <h2 className="dialog__title">.meta も出しますか？</h2>
          <p>展開先は Unity のプロジェクトの中です（{modal.root}）。</p>
          <p>
            .meta を出さずに入れると、Unity が GUID を振り直し、Prefab とマテリアル・テクスチャなどのつながりが切れます。
          </p>
          <div className="dialog__buttons">
            <button
              type="button"
              className="button is-primary"
              onClick={() => onEvent({ type: "unityMetaChosen", choice: "withMeta" })}
            >
              .meta も出して展開（以後も出す）
            </button>
            <button type="button" className="button" onClick={() => onEvent({ type: "unityMetaChosen", choice: "withoutMeta" })}>
              .meta なしで展開
            </button>
            <button type="button" className="button" onClick={() => onEvent({ type: "unityMetaChosen", choice: "cancel" })}>
              やめる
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
