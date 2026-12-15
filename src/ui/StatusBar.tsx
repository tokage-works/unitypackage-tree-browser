import type { Event } from "../app/machine";
import type { ViewModel } from "../app/viewmodel";

export function StatusBar({ props, onEvent }: { props: ViewModel["status"]; onEvent: (e: Event) => void }) {
  return (
    <footer className="status">
      <span className="status__counts">{props.counts}</span>
      <span className="status__path">{props.path}</span>
      {props.codeWarning && (
        <button
          type="button"
          className={`status__warning${props.codeWarning.active ? " is-active" : ""}`}
          title={props.codeWarning.title}
          disabled={!props.codeWarning.enabled}
          onClick={() => onEvent({ type: "codeWarningClicked" })}
        >
          {props.codeWarning.label}
        </button>
      )}
      {props.update && (
        <button
          type="button"
          className="status__update"
          disabled={!props.update.enabled}
          onClick={() => onEvent({ type: "updateClicked" })}
        >
          {props.update.label}
        </button>
      )}
      <span className="status__version">{props.version}</span>
    </footer>
  );
}
