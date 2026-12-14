import type { Event, Notice } from "../app/machine";

export function Notices({ notices, onEvent }: { notices: Notice[]; onEvent: (e: Event) => void }) {
  if (notices.length === 0) return null;
  return (
    <div className="notices">
      {notices.map((n) => (
        <div key={n.id} className={`notice is-${n.kind}`} role={n.kind === "error" ? "alert" : "status"}>
          <span className="notice__text">{n.text}</span>
          {n.reveal && (
            <button type="button" className="button" onClick={() => onEvent({ type: "noticeRevealClicked", id: n.id })}>
              フォルダーを開く
            </button>
          )}
          <button
            type="button"
            className="notice__close"
            aria-label="閉じる"
            onClick={() => onEvent({ type: "noticeDismissed", id: n.id })}
          >
            ×
          </button>
        </div>
      ))}
    </div>
  );
}
