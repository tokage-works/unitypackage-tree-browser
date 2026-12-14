import { lazy, Suspense } from "react";
import type { Event, PreviewMode } from "../app/machine";
import type { ViewModel } from "../app/viewmodel";

// three.js は大きいので、3D モデルを初めて選んだときに読み込む
const ModelView = lazy(() => import("./ModelView"));

const MODES: { mode: PreviewMode; label: string }[] = [
  { mode: "outline", label: "構成" },
  { mode: "text", label: "テキスト" },
];

/** 右のプレビューの欄。選んだファイルの中身（画像・テキスト・シーンや Prefab の構成）か、案内を出す */
export function PreviewPane({
  props,
  onEvent,
}: {
  props: NonNullable<ViewModel["preview"]>;
  onEvent: (e: Event) => void;
}) {
  const b = props.body;
  return (
    <aside className="preview" style={{ width: props.width }}>
      <div className="pane-title">プレビュー</div>
      {b.kind === "hint" ? (
        <div className="preview__hint">{b.text}</div>
      ) : (
        <>
          <div className="preview__name" title={b.name}>
            {b.name}
          </div>
          {b.kind === "loading" && <div className="preview__hint">読み込んでいます…</div>}
          {b.kind === "message" && <div className="preview__hint">{b.text}</div>}
          {b.kind === "image" && (
            <div className="preview__image">
              <img src={b.url} alt="" />
              {b.caption && <div className="preview__caption">{b.caption}</div>}
            </div>
          )}
          {b.kind === "text" && (
            <>
              {b.note && <div className="preview__caption">{b.note}</div>}
              <pre className="preview__text">{b.text}</pre>
            </>
          )}
          {b.kind === "model" && (
            <>
              <Suspense fallback={<div className="preview__hint">読み込んでいます…</div>}>
                <ModelView key={b.id} id={b.id} format={b.format} data={b.data} onEvent={onEvent} />
              </Suspense>
              <div className="preview__caption">{b.caption}</div>
              <div className="preview__caption preview__help">{b.hint}</div>
            </>
          )}
          {b.kind === "outline" && (
            <>
              <div className="preview__modes" role="group">
                {MODES.map((m) => (
                  <button
                    key={m.mode}
                    type="button"
                    className={"preview__mode" + (b.mode === m.mode ? " is-on" : "")}
                    aria-pressed={b.mode === m.mode}
                    onClick={() => onEvent({ type: "previewModeChanged", mode: m.mode })}
                  >
                    {m.label}
                  </button>
                ))}
              </div>
              {b.mode === "outline" ? (
                <>
                  <div className="preview__caption">{b.note}</div>
                  <div className="outline">
                    {b.rows.map((r, i) => (
                      <div
                        key={i}
                        className={"outline__row" + (r.inactive ? " is-inactive" : "")}
                        style={{ paddingLeft: 8 + r.depth * 14 }}
                      >
                        <div className={"outline__name" + (r.prefab ? " is-prefab" : "")}>{r.name}</div>
                        {r.detail && <div className="outline__detail">{r.detail}</div>}
                      </div>
                    ))}
                  </div>
                </>
              ) : (
                <>
                  {b.textNote && <div className="preview__caption">{b.textNote}</div>}
                  <pre className="preview__text">{b.text}</pre>
                </>
              )}
            </>
          )}
        </>
      )}
    </aside>
  );
}
