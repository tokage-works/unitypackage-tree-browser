import { lazy, type ReactNode, Suspense, useMemo, useRef } from "react";
import type { Event } from "../app/machine";
import type { ViewModel } from "../app/viewmodel";

// three.js は大きいので、3D を初めて見せるときに読み込む
const ModelView = lazy(() => import("./ModelView"));

/** 3D の欄（描く所と、その下の説明） */
function Model3d({
  id,
  data,
  caption,
  hint,
  onEvent,
}: {
  id: number;
  data: ArrayBuffer;
  caption: string;
  hint: string;
  onEvent: (e: Event) => void;
}) {
  return (
    <>
      <Suspense fallback={<div className="preview__hint">読み込んでいます…</div>}>
        <ModelView key={id} id={id} data={data} onEvent={onEvent} />
      </Suspense>
      <div className="preview__caption">{caption}</div>
      <div className="preview__caption preview__help">{hint}</div>
    </>
  );
}

type TextBody = Extract<NonNullable<ViewModel["preview"]>["body"], { kind: "text" }>;

/** 本文。印を付ける行だけを mark にし、残りは連続した文字列のまま並べる */
function marked(text: string, marks: number[]): ReactNode[] {
  if (marks.length === 0) return [text];
  const lines = text.split("\n");
  const out: ReactNode[] = [];
  let from = 0;
  for (const m of marks) {
    if (m < 1 || m > lines.length || m - 1 < from) continue;
    if (m - 1 > from) out.push(lines.slice(from, m - 1).join("\n") + "\n");
    out.push(
      <mark key={m} className="preview__hit" data-line={m}>
        {lines[m - 1]}
      </mark>,
    );
    from = m;
    if (m < lines.length) out.push("\n");
  }
  if (from < lines.length) out.push(lines.slice(from).join("\n"));
  return out;
}

/** テキストの本文。.cs で見つかった書き方があれば、上に一覧を出し、押すと本文の該当の行へ動く */
function TextView({ b }: { b: TextBody }) {
  const pre = useRef<HTMLPreElement>(null);
  // marks は描くたびに新しい配列になるので、中身で比べる（512 KB の本文を毎回分けないため）
  const markKey = b.marks.join(",");
  const body = useMemo(() => marked(b.text, b.marks), [b.text, markKey]);
  const jump = (line: number) => {
    // 表示している先頭の 512 KB より先の行は、mark が無いので何もしない
    pre.current?.querySelector(`mark[data-line="${line}"]`)?.scrollIntoView({ block: "center" });
  };
  return (
    <>
      {b.note && <div className="preview__caption">{b.note}</div>}
      {b.findingsNote && <div className="preview__caption preview__findings-note">{b.findingsNote}</div>}
      {b.findings && b.findings.length > 0 && (
        <div className="findings">
          {b.findings.map((f, i) => (
            <button key={i} type="button" className="findings__row" onClick={() => jump(f.line)} title={f.text}>
              <span className="findings__line">{f.line}</span>
              <span className="findings__label">{f.label}</span>
              <span className="findings__text">{f.text}</span>
            </button>
          ))}
        </div>
      )}
      <pre ref={pre} className="preview__text">
        {body}
      </pre>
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
          {b.kind === "text" && <TextView b={b} />}
          {b.kind === "model" && (
            <Model3d id={b.id} data={b.data} caption={b.caption} hint={b.hint} onEvent={onEvent} />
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
