import type { Event, Menu } from "../app/machine";
import type { ViewModel } from "../app/viewmodel";

interface Item {
  label: string;
  shortcut?: string | null;
  enabled: boolean;
  event: Event;
  /** マウスを載せたときに出す文（最近のファイルのパス） */
  title?: string;
  /** 前に区切りの線を引く */
  separator?: boolean;
}

/** メニューバー。どのメニューが開いているかは状態機械が決める */
export function MenuBar({ props, onEvent }: { props: ViewModel["menu"]; onEvent: (e: Event) => void }) {
  const menus: { id: Menu; label: string; items: Item[] }[] = [
    {
      id: "file",
      label: "ファイル(F)",
      items: [
        { label: "開く…", shortcut: "Ctrl+O", enabled: props.canOpen, event: { type: "openClicked" } },
        ...props.recent.map(
          (r, i): Item => ({
            label: r.label,
            title: r.path,
            enabled: props.canOpen,
            event: { type: "recentClicked", path: r.path },
            separator: i === 0,
          }),
        ),
        // 選んだものがあればそれだけ、無ければすべてを、展開先のバーのフォルダーへ
        {
          label: "展開先へ展開",
          shortcut: "Ctrl+E",
          enabled: props.canExtractToDest,
          event: { type: "extractShortcutPressed" },
          separator: props.recent.length > 0,
        },
        { label: "設定…", enabled: props.canSettings, event: { type: "settingsClicked" } },
        { label: "終了", shortcut: props.quitShortcut, enabled: props.canQuit, event: { type: "quitClicked" } },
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
                <div key={`${item.label}|${item.title ?? ""}`}>
                  {item.separator && <div className="context-menu__separator" />}
                  <button
                    type="button"
                    role="menuitem"
                    className="menubar__item"
                    title={item.title}
                    disabled={!item.enabled}
                    onClick={() => onEvent(item.event)}
                  >
                    <span className="menubar__label">{item.label}</span>
                    {item.shortcut && <span className="menubar__shortcut">{item.shortcut}</span>}
                  </button>
                </div>
              ))}
            </div>
          )}
        </div>
      ))}
    </nav>
  );
}
