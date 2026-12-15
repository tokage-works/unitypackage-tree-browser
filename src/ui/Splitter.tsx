import { useRef } from "react";
import type { Event } from "../app/machine";

/**
 * 欄の境目。つかんで動かした幅を親へ上げる。
 * side は幅を変える欄の側（左の欄なら右へ動かすと広がり、右の欄なら左へ動かすと広がる）
 */
export function Splitter({
  width,
  side,
  toEvent,
  onEvent,
}: {
  width: number;
  side: "left" | "right";
  toEvent: (width: number) => Event;
  onEvent: (e: Event) => void;
}) {
  const start = useRef<{ x: number; width: number } | null>(null);
  return (
    <div
      className="splitter"
      onPointerDown={(e) => {
        e.currentTarget.setPointerCapture(e.pointerId);
        start.current = { x: e.clientX, width };
      }}
      onPointerMove={(e) => {
        const s = start.current;
        if (!s) return;
        const dx = e.clientX - s.x;
        onEvent(toEvent(side === "left" ? s.width + dx : s.width - dx));
      }}
      onPointerUp={() => {
        // 離したときだけ、幅を保存してもらう
        if (start.current) onEvent({ type: "resizeEnded" });
        start.current = null;
      }}
      onPointerCancel={() => {
        start.current = null;
      }}
    />
  );
}
