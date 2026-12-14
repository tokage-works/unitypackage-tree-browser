import { lazy, Suspense } from "react";
import type { Event } from "../app/machine";
import type { ViewModel } from "../app/viewmodel";
import type { ModelSource } from "./ModelView";

// three.js は大きいので、3D を初めて見せるときに読み込む
const ModelView = lazy(() => import("./ModelView"));

/** 3D の欄（描く所と、その下の説明） */
function Model3d({
  id,
  format,
  data,
  caption,
  hint,
  onEvent,
}: {
  id: number;
  format: ModelSource;
  data: ArrayBuffer;
  caption: string;
  hint: string;
  onEvent: (e: Event) => void;
}) {
  return (
    <>
      <Suspense fallback={<div className="preview__hint">読み込んでいます…</div>}>
        <ModelView key={id} id={id} format={format} data={data} onEvent={onEvent} />
      </Suspense>
      <div className="preview__caption">{caption}</div>
      <div className="preview__caption preview__help">{hint}</div>
    </>
  );
}

/** 右のプレビューの欄。選んだファイルの中身（画像・テキスト・3D・シーンや Prefab の構成）か、案内を出す */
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
            <Model3d id={b.id} format={b.format} data={b.data} caption={b.caption} hint={b.hint} onEvent={onEvent} />
          )}
          {b.kind === "outline" && (
            <>
              <div className="preview__modes" role="group">
                {b.modes.map((m) => (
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
              {b.mode === "3d" ? (
                b.view3d.kind === "ready" ? (
                  <Model3d
                    id={b.view3d.id}
                    format="scene"
                    data={b.view3d.data}
                    caption={b.view3d.caption}
                    hint={b.view3d.hint}
                    onEvent={onEvent}
                  />
                ) : (
                  <div className="preview__hint">
                    {b.view3d.kind === "failed" ? b.view3d.text : "使っているモデルを読み込んでいます…"}
                  </div>
                )
              ) : b.mode === "outline" ? (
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
