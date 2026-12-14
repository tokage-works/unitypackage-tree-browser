import { useRef } from "react";
import type { Event } from "../app/machine";

/** ツリーと一覧の境目。つかんで動かした幅を親へ上げる */
export function Splitter({ width, onEvent }: { width: number; onEvent: (e: Event) => void }) {
  const start = useRef<{ x: number; width: number } | null>(null);
  return (
    <div
      className="splitter"
      onPointerDown={(e) => {
        e.currentTarget.setPointerCapture(e.pointerId);
        start.current = { x: e.clientX, width };
      }}
      onPointerMove={(e) => {
        if (start.current) onEvent({ type: "treeResized", width: start.current.width + e.clientX - start.current.x });
      }}
      onPointerUp={() => {
        start.current = null;
      }}
      onPointerCancel={() => {
        start.current = null;
      }}
    />
  );
}
