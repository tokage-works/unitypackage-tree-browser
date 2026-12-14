import type { Event } from "../app/machine";
import type { ViewModel } from "../app/viewmodel";

/** 左のフォルダーのツリー */
export function TreePane({ props, onEvent }: { props: NonNullable<ViewModel["tree"]>; onEvent: (e: Event) => void }) {
  return (
    <div className="tree" style={{ width: props.width }}>
      <div className="pane-title">フォルダー</div>
      <div className="tree__body">
        {props.rows.map((r) => (
          <div
            key={r.id}
            className={`tree__row${r.current ? " is-current" : ""}`}
            style={{ paddingLeft: 4 + r.depth * 16 }}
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
