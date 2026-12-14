import type { Event, Menu } from "../app/machine";
import type { ViewModel } from "../app/viewmodel";

interface Item {
  label: string;
  shortcut?: string;
  enabled: boolean;
  event: Event;
}

/** メニューバー。どのメニューが開いているかは状態機械が決める */
export function MenuBar({ props, onEvent }: { props: ViewModel["menu"]; onEvent: (e: Event) => void }) {
  const menus: { id: Menu; label: string; items: Item[] }[] = [
    {
      id: "file",
      label: "ファイル(F)",
      items: [
        { label: "開く…", shortcut: "Ctrl+O", enabled: props.canOpen, event: { type: "openClicked" } },
        { label: "終了", shortcut: "Esc", enabled: props.canQuit, event: { type: "quitClicked" } },
      ],
    },
    {
      id: "extract",
      label: "展開(E)",
      items: [
        {
          label: "展開先へ展開",
          shortcut: "Ctrl+E",
          enabled: props.canExtractToDest,
          event: { type: "extractShortcutPressed" },
        },
        { label: "選んだものを展開", enabled: props.canExtractSelected, event: { type: "extractSelectedClicked" } },
        { label: "すべて展開", enabled: props.canExtractAll, event: { type: "extractAllClicked" } },
      ],
    },
    {
      id: "help",
      label: "ヘルプ(H)",
      items: [{ label: "バージョン情報", enabled: true, event: { type: "aboutClicked" } }],
    },
  ];
  return (
    <nav className="menubar">
      {props.open && <div className="menubar__backdrop" onPointerDown={() => onEvent({ type: "menuClosed" })} />}
      {menus.map((m) => (
        <div key={m.id} className="menubar__menu">
          <button
            type="button"
            className={`menubar__title${props.open === m.id ? " is-open" : ""}`}
            onClick={() => onEvent({ type: "menuClicked", menu: m.id })}
          >
            {m.label}
          </button>
          {props.open === m.id && (
            <div className="menubar__items" role="menu">
              {m.items.map((item) => (
                <button
                  key={item.label}
                  type="button"
                  role="menuitem"
                  className="menubar__item"
                  disabled={!item.enabled}
                  onClick={() => onEvent(item.event)}
                >
                  <span>{item.label}</span>
                  {item.shortcut && <span className="menubar__shortcut">{item.shortcut}</span>}
                </button>
              ))}
            </div>
          )}
        </div>
      ))}
    </nav>
  );
}
