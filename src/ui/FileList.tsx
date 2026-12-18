import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { SortKey } from "../app/listing";
import type { Event, ListKey } from "../app/machine";
import type { ListRow, ViewModel } from "../app/viewmodel";
import { DRAG_THRESHOLD } from "./drag";

const ROW = 22;

interface Column {
  key: SortKey | "location" | "meta" | "caution";
  label: string;
  width: number;
  align?: "right";
  cell: (r: ListRow) => string;
}

const COLUMNS: Column[] = [
  { key: "size", label: "サイズ", width: 90, align: "right", cell: (r) => r.size },
  { key: "type", label: "ファイルの種類", width: 150, cell: (r) => r.type },
  { key: "mtime", label: "更新日時", width: 130, cell: (r) => r.mtime },
  { key: "meta", label: ".meta", width: 50, cell: (r) => (r.meta ? "あり" : "") },
  { key: "guid", label: "GUID", width: 270, cell: (r) => r.guid },
];

const KEYS: Record<string, ListKey> = {
  ArrowUp: "up",
  ArrowDown: "down",
  Home: "home",
  End: "end",
  PageUp: "pageUp",
  PageDown: "pageDown",
  Enter: "enter",
  Backspace: "back",
};

/** 右の一覧。行が多いので、見えている範囲だけを描く */
export function FileList({ props, onEvent }: { props: NonNullable<ViewModel["list"]>; onEvent: (e: Event) => void }) {
  const body = useRef<HTMLDivElement>(null);
  const [scroll, setScroll] = useState({ top: 0, height: 400 });
  const press = useRef<{ id: number; x: number; y: number } | null>(null);

  useLayoutEffect(() => {
    const el = body.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setScroll({ top: el.scrollTop, height: el.clientHeight }));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  // キー操作の位置が見えるようにする
  useEffect(() => {
    const el = body.current;
    if (!el || props.focusIndex < 0) return;
    const top = props.focusIndex * ROW;
    if (top < el.scrollTop) el.scrollTop = top;
    else if (top + ROW > el.scrollTop + el.clientHeight) el.scrollTop = top + ROW - el.clientHeight;
  }, [props.focusIndex]);

  // ドラッグを受け付けない間は、押した印を捨てる（ドラッグが終わっても、ボタンを離した知らせが来ないことがある）
  useEffect(() => {
    if (!props.dragEnabled) press.current = null;
  }, [props.dragEnabled]);

  const first = Math.max(0, Math.floor(scroll.top / ROW) - 5);
  const last = Math.min(props.rows.length, Math.ceil((scroll.top + scroll.height) / ROW) + 5);
  const visible = props.rows.slice(first, last);
  // 「注意」は名前のすぐ右に出す（右の端だと、横に動かさないと見えない）
  const columns: Column[] = [
    ...(props.showCaution ? [{ key: "caution" as const, label: "注意", width: 220, cell: (r: ListRow) => r.caution }] : []),
    ...(props.showLocation ? [{ key: "location" as const, label: "場所", width: 220, cell: (r: ListRow) => r.location }] : []),
    ...COLUMNS,
  ];
  const gridTemplate = `minmax(220px, 1fr) ${columns.map((c) => `${c.width}px`).join(" ")}`;

  const header = (key: Column["key"] | "name", label: string, align?: "right") => {
    const sortable = key !== "location" && key !== "meta" && key !== "caution";
    const active = props.sort.key === key;
    return (
      <div
        key={key}
        className={`list__head-cell${align === "right" ? " is-right" : ""}${sortable ? " is-sortable" : ""}`}
        onClick={sortable ? () => onEvent({ type: "sortClicked", key: key as SortKey }) : undefined}
      >
        {label}
        {active && <span className="list__sort">{props.sort.desc ? "▼" : "▲"}</span>}
      </div>
    );
  };

  return (
    <section
      className="list"
      tabIndex={0}
      onKeyDown={(e) => {
        if (e.nativeEvent.isComposing) return;
        // キーボードの右クリック（アプリケーションキー・Shift+F10）：フォーカスのある行に出す
        if (e.key === "ContextMenu" || (e.shiftKey && e.key === "F10")) {
          e.preventDefault();
          const row = props.rows[props.focusIndex] ?? props.rows.find((r) => r.selected) ?? null;
          const el = body.current?.querySelector(".list__row.is-focused") ?? body.current?.querySelector(".list__row.is-selected");
          const rect = (el ?? body.current)?.getBoundingClientRect();
          onEvent({
            type: "contextMenuRequested",
            area: "list",
            id: row?.id ?? null,
            x: (rect?.left ?? 0) + 24,
            y: el ? (rect?.bottom ?? 0) : (rect?.top ?? 0),
          });
          return;
        }
        if (e.ctrlKey && e.key.toLowerCase() === "a") {
          e.preventDefault();
          onEvent({ type: "listKey", key: "selectAll", shift: false, page: 0 });
          return;
        }
        const key = KEYS[e.key];
        if (!key) return;
        e.preventDefault();
        const page = Math.max(1, Math.floor((body.current?.clientHeight ?? ROW) / ROW) - 1);
        onEvent({ type: "listKey", key, shift: e.shiftKey, page });
      }}
    >
      <div className="list__head" style={{ gridTemplateColumns: gridTemplate }}>
        {header("name", "名前")}
        {columns.map((c) => header(c.key, c.label, c.align))}
      </div>
      <div
        ref={body}
        className="list__body"
        onScroll={(e) => setScroll({ top: e.currentTarget.scrollTop, height: e.currentTarget.clientHeight })}
        onPointerDown={(e) => {
          if (e.target === e.currentTarget && e.button === 0) onEvent({ type: "listBackgroundClicked" });
        }}
        onContextMenu={(e) => {
          e.preventDefault();
          // キーボードから来たもの（button が 0）は onKeyDown で扱う
          if (e.button !== 2) return;
          onEvent({ type: "contextMenuRequested", area: "list", id: null, x: e.clientX, y: e.clientY });
        }}
      >
        {props.empty && <div className="list__empty">{props.empty}</div>}
        <div style={{ height: props.rows.length * ROW, position: "relative" }}>
          {visible.map((r, i) => (
            <div
              key={r.id}
              className={`list__row${r.selected ? " is-selected" : ""}${r.focused ? " is-focused" : ""}`}
              style={{ top: (first + i) * ROW, gridTemplateColumns: gridTemplate }}
              onPointerDown={(e) => {
                if (e.button !== 0) return;
                press.current = { id: r.id, x: e.clientX, y: e.clientY };
                // 選んだものをつかんだときは、離すまで選択を変えない（複数をまとめてドラッグするため）
                if (!r.selected || e.ctrlKey || e.shiftKey) {
                  onEvent({ type: "rowClicked", id: r.id, ctrl: e.ctrlKey, shift: e.shiftKey });
                }
              }}
              onPointerMove={(e) => {
                const p = press.current;
                if (!p || !props.dragEnabled || (e.buttons & 1) === 0) return;
                if (Math.abs(e.clientX - p.x) + Math.abs(e.clientY - p.y) < DRAG_THRESHOLD) return;
                press.current = null;
                onEvent({ type: "rowDragStarted", id: p.id });
              }}
              onPointerUp={(e) => {
                const p = press.current;
                press.current = null;
                // 選んであったものを、動かさずに離した：それだけを選び直す
                if (p && p.id === r.id && r.selected && !e.ctrlKey && !e.shiftKey) {
                  onEvent({ type: "rowClicked", id: r.id, ctrl: false, shift: false });
                }
              }}
              onDoubleClick={() => onEvent({ type: "rowDoubleClicked", id: r.id })}
              onContextMenu={(e) => {
                e.preventDefault();
                e.stopPropagation();
                if (e.button !== 2) return;
                onEvent({ type: "contextMenuRequested", area: "list", id: r.id, x: e.clientX, y: e.clientY });
              }}
            >
              <div className="list__cell list__name">
                {r.icon ? <img className="icon" src={r.icon} alt="" /> : <span className="icon" />}
                <span className="list__text">{r.name}</span>
              </div>
              {columns.map((c) => (
                <div key={c.key} className={`list__cell${c.align === "right" ? " is-right" : ""}`} title={c.key === "caution" && r.caution ? r.caution : undefined}>
                  {c.cell(r)}
                </div>
              ))}
            </div>
          ))}
        </div>
      </div>
    </section>
  );
}
