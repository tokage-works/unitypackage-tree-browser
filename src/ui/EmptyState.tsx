import type { Event } from "../app/machine";

/** パッケージを開いていないときの案内 */
export function EmptyState({ starting, onEvent }: { starting: boolean; onEvent: (e: Event) => void }) {
  return (
    <div className="empty">
      {starting ? (
        <p className="empty__lead">読み込んでいます…</p>
      ) : (
        <>
          <p className="empty__lead">unitypackage か zip をこのウィンドウにドロップしてください</p>
          <button type="button" className="button is-primary" onClick={() => onEvent({ type: "openClicked" })}>
            ファイルを選んで開く
          </button>
        </>
      )}
    </div>
  );
}
