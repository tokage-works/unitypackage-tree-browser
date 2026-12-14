import type { Event } from "../app/machine";
import type { ViewModel } from "../app/viewmodel";

export function Toolbar({
  props,
  progress,
  onEvent,
}: {
  props: ViewModel["toolbar"];
  progress: ViewModel["progress"];
  onEvent: (e: Event) => void;
}) {
  return (
    <div className="toolbar">
      <button type="button" className="tool" disabled={!props.canOpen} onClick={() => onEvent({ type: "openClicked" })}>
        開く
      </button>
      <button type="button" className="tool" disabled={!props.canUp} onClick={() => onEvent({ type: "upClicked" })}>
        上へ
      </button>
      <span className="toolbar__sep" />
      <button
        type="button"
        className="tool"
        disabled={!props.canExtractSelected}
        onClick={() => onEvent({ type: "extractSelectedClicked" })}
      >
        選んだものを展開
      </button>
      <button
        type="button"
        className="tool"
        disabled={!props.canExtractAll}
        onClick={() => onEvent({ type: "extractAllClicked" })}
      >
        すべて展開
      </button>
      <label className={`check${props.metaEnabled ? "" : " is-disabled"}`}>
        <input
          type="checkbox"
          checked={props.includeMeta}
          disabled={!props.metaEnabled}
          onChange={() => onEvent({ type: "includeMetaToggled" })}
        />
        .meta も出す
      </label>
      <span className="toolbar__grow" />
      {progress && (
        <div className="progress">
          <span className="progress__label">{progress.cancelling ? "中止しています" : progress.label}</span>
          <span className="progress__bar">
            <span
              className={`progress__fill${progress.percent === null ? " is-indeterminate" : ""}`}
              style={progress.percent === null ? undefined : { width: `${progress.percent}%` }}
            />
          </span>
          <button
            type="button"
            className="button"
            disabled={progress.cancelling}
            onClick={() => onEvent({ type: "cancelClicked" })}
          >
            中止
          </button>
        </div>
      )}
      <input
        className="search"
        type="search"
        placeholder="このフォルダーの下を検索"
        value={props.filter}
        disabled={!props.filterEnabled}
        onChange={(e) => onEvent({ type: "filterChanged", text: e.currentTarget.value })}
      />
    </div>
  );
}
