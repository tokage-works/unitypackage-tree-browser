import { useEffect, useRef } from "react";
import type { Event, TreeKey } from "../app/machine";
import type { ViewModel } from "../app/viewmodel";
import { DRAG_THRESHOLD } from "./drag";

const ROW = 22;

const KEYS: Record<string, TreeKey> = {
  ArrowUp: "up",
  ArrowDown: "down",
  ArrowLeft: "left",
  ArrowRight: "right",
  Home: "home",
  End: "end",
  PageUp: "pageUp",
  PageDown: "pageDown",
};

/** 左のフォルダーのツリー。行をつかんで動かすと、そのフォルダーを中身ごとドラッグで取り出す */
export function TreePane({ props, onEvent }: { props: NonNullable<ViewModel["tree"]>; onEvent: (e: Event) => void }) {
  const press = useRef<{ id: number; x: number; y: number } | null>(null);
  const body = useRef<HTMLDivElement>(null);

  // ドラッグを受け付けない間は、押した印を捨てる（ドラッグが終わっても、ボタンを離した知らせが来ないことがある）
  useEffect(() => {
    if (!props.dragEnabled) press.current = null;
  }, [props.dragEnabled]);

  // 今のフォルダーの行が見えるようにする
  useEffect(() => {
    body.current?.querySelector(".tree__row.is-current")?.scrollIntoView({ block: "nearest" });
  }, [props.currentIndex]);

  return (
    <div
      className="tree"
      style={{ width: props.width }}
      tabIndex={0}
      onKeyDown={(e) => {
        if (e.nativeEvent.isComposing || e.ctrlKey || e.altKey) return;
        // キーボードの右クリック（アプリケーションキー・Shift+F10）：今のフォルダーの行に出す
        if (e.key === "ContextMenu" || (e.shiftKey && e.key === "F10")) {
          e.preventDefault();
          const row = props.rows[props.currentIndex];
          const rect = body.current?.querySelector(".tree__row.is-current")?.getBoundingClientRect();
          if (row && rect) {
            onEvent({ type: "contextMenuRequested", area: "tree", id: row.id, x: rect.left + 24, y: rect.bottom });
          }
          return;
        }
        const key = KEYS[e.key];
        if (!key) return;
        e.preventDefault();
        const page = Math.max(1, Math.floor((body.current?.clientHeight ?? ROW) / ROW) - 1);
        onEvent({ type: "treeKey", key, page });
      }}
    >
      <div className="pane-title">フォルダー</div>
      <div className="tree__body" ref={body}>
        {props.rows.map((r) => (
          <div
            key={r.id}
            className={`tree__row${r.current ? " is-current" : ""}`}
            style={{ paddingLeft: 4 + r.depth * 16 }}
            onPointerDown={(e) => {
              press.current = e.button === 0 ? { id: r.id, x: e.clientX, y: e.clientY } : null;
            }}
            onPointerMove={(e) => {
              const p = press.current;
              if (!p || !props.dragEnabled || (e.buttons & 1) === 0) return;
              if (Math.abs(e.clientX - p.x) + Math.abs(e.clientY - p.y) < DRAG_THRESHOLD) return;
              press.current = null;
              onEvent({ type: "treeDragStarted", id: p.id });
            }}
            onPointerUp={() => {
              press.current = null;
            }}
            onClick={() => onEvent({ type: "treeNodeClicked", id: r.id })}
            onDoubleClick={() => r.hasChildren && onEvent({ type: "treeToggleClicked", id: r.id })}
            onContextMenu={(e) => {
              e.preventDefault();
              if (e.button !== 2) return;
              onEvent({ type: "contextMenuRequested", area: "tree", id: r.id, x: e.clientX, y: e.clientY });
            }}
          >
            <span
              className={`tree__toggle${r.hasChildren ? "" : " is-leaf"}`}
              onClick={(e) => {
                e.stopPropagation();
                if (r.hasChildren) onEvent({ type: "treeToggleClicked", id: r.id });
              }}
            >
              {r.hasChildren ? (r.expanded ? "▾" : "▸") : ""}
            </span>
            {r.icon ? <img className="icon" src={r.icon} alt="" /> : <span className="icon" />}
            <span className="tree__name">{r.name}</span>
          </div>
        ))}
      </div>
    </div>
  );
}
