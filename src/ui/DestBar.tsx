import type { Event } from "../app/machine";
import type { ViewModel } from "../app/viewmodel";

/** 展開先のバー（Explzh の「展開先」と同じ位置） */
export function DestBar({ props, onEvent }: { props: ViewModel["dest"]; onEvent: (e: Event) => void }) {
  return (
    <div className="destbar">
      <label className="destbar__label" htmlFor="dest">
        展開先
      </label>
      <input
        id="dest"
        className="destbar__input"
        type="text"
        spellCheck={false}
        placeholder="展開先のフォルダー（例 C:\Users\...\Desktop）"
        value={props.value}
        disabled={!props.enabled}
        onChange={(e) => onEvent({ type: "destChanged", text: e.currentTarget.value })}
        onBlur={() => onEvent({ type: "destCommitted" })}
        onKeyDown={(e) => {
          if (e.key === "Enter" && !e.nativeEvent.isComposing && e.keyCode !== 229) onEvent({ type: "destCommitted" });
        }}
      />
      <label className={`check${props.enabled ? "" : " is-disabled"}`}>
        <input
          type="checkbox"
          checked={props.packageFolder}
          disabled={!props.enabled}
          onChange={() => onEvent({ type: "packageFolderToggled" })}
        />
        パッケージ名のフォルダーを作る
      </label>
      <button type="button" className="button" disabled={!props.enabled} onClick={() => onEvent({ type: "pickDestClicked" })}>
        参照…
      </button>
      <button
        type="button"
        className="button"
        disabled={!props.canReveal}
        onClick={() => onEvent({ type: "revealDestClicked" })}
      >
        フォルダーを開く
      </button>
    </div>
  );
}
