import { useEffect, useRef } from "react";
import type { Event } from "../app/machine";
import type { ViewModel } from "../app/viewmodel";
import { DRAG_THRESHOLD } from "./drag";

/** 左のフォルダーのツリー。行をつかんで動かすと、そのフォルダーを中身ごとドラッグで取り出す */
export function TreePane({ props, onEvent }: { props: NonNullable<ViewModel["tree"]>; onEvent: (e: Event) => void }) {
  const press = useRef<{ id: number; x: number; y: number } | null>(null);

  // ドラッグを受け付けない間は、押した印を捨てる（ドラッグが終わっても、ボタンを離した知らせが来ないことがある）
  useEffect(() => {
    if (!props.dragEnabled) press.current = null;
  }, [props.dragEnabled]);

  return (
    <div className="tree" style={{ width: props.width }}>
      <div className="pane-title">フォルダー</div>
      <div className="tree__body">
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
