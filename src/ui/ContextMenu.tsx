import { useLayoutEffect, useRef, useState } from "react";
import type { Event } from "../app/machine";
import type { ViewModel } from "../app/viewmodel";

/**
 * 一覧とツリーの右クリックメニュー。出す場所と項目は状態機械と viewmodel が決め、ここは描いて押された項目を上げるだけ。
 * ウィンドウの端からはみ出すときだけ、内側へ寄せて描く
 */
export function ContextMenu({
  props,
  onEvent,
}: {
  props: NonNullable<ViewModel["contextMenu"]>;
  onEvent: (e: Event) => void;
}) {
  const menu = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState({ left: props.x, top: props.y });

  useLayoutEffect(() => {
    const el = menu.current;
    if (!el) return;
    const { width, height } = el.getBoundingClientRect();
    setPos({
      left: Math.max(0, Math.min(props.x, window.innerWidth - width - 2)),
      top: Math.max(0, Math.min(props.y, window.innerHeight - height - 2)),
    });
    el.querySelector<HTMLButtonElement>("button:not(:disabled)")?.focus();
  }, [props.x, props.y]);

  const close = () => onEvent({ type: "contextMenuClosed" });
  return (
    <>
      <div
        className="context-backdrop"
        onPointerDown={close}
        onWheel={close}
        onContextMenu={(e) => {
          e.preventDefault();
          close();
        }}
      />
      <div
        ref={menu}
        className="context-menu"
        role="menu"
        style={pos}
        onKeyDown={(e) => {
          // 上下で項目を移る（フォーカスの移動だけ）
          if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
          e.preventDefault();
          const items = [...(menu.current?.querySelectorAll<HTMLButtonElement>("button:not(:disabled)") ?? [])];
          const at = items.indexOf(document.activeElement as HTMLButtonElement);
          const next = e.key === "ArrowDown" ? (at + 1) % items.length : (at - 1 + items.length) % items.length;
          items[next]?.focus();
        }}
      >
        {props.items.map((item) => (
          <div key={item.action}>
            {item.separator && <div className="context-menu__separator" />}
            <button
              type="button"
              role="menuitem"
              className="menubar__item"
              disabled={!item.enabled}
              onClick={() => onEvent({ type: "contextMenuChosen", action: item.action })}
            >
              <span>{item.label}</span>
            </button>
          </div>
        ))}
      </div>
    </>
  );
}
