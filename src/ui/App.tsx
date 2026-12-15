import { useEffect } from "react";
import { useRootPresenter } from "../app/presenter";
import { viewModel } from "../app/viewmodel";
import { ContextMenu } from "./ContextMenu";
import { Dialogs } from "./Dialogs";
import { DestBar } from "./DestBar";
import { EmptyState } from "./EmptyState";
import { FileList } from "./FileList";
import { MenuBar } from "./MenuBar";
import { Notices } from "./Notices";
import { PreviewPane } from "./PreviewPane";
import { Splitter } from "./Splitter";
import { StatusBar } from "./StatusBar";
import { Toolbar } from "./Toolbar";
import { TreePane } from "./TreePane";

/** Root。状態は Presenter（状態機械）だけが持ち、子には表示用の値と onEvent を渡す */
export function App() {
  const { state, dispatch } = useRootPresenter();
  const vm = viewModel(state);

  // ウィンドウ全体のキー：Esc と Ctrl+O は、どこにフォーカスがあっても受ける
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.isComposing || e.keyCode === 229) return;
      if (e.key === "Escape") dispatch({ type: "escapePressed" });
      else if (e.ctrlKey && !e.shiftKey && !e.altKey && e.key.toLowerCase() === "o") {
        e.preventDefault();
        dispatch({ type: "openClicked" });
      } else if (e.ctrlKey && !e.shiftKey && !e.altKey && e.key.toLowerCase() === "e") {
        // WebView の既定（検索）を止め、展開先へ展開する
        e.preventDefault();
        dispatch({ type: "extractShortcutPressed" });
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [dispatch]);

  return (
    <div className="app">
      <MenuBar props={vm.menu} onEvent={dispatch} />
      <Toolbar props={vm.toolbar} progress={vm.progress} onEvent={dispatch} />
      <DestBar props={vm.dest} onEvent={dispatch} />
      <Notices notices={vm.notices} onEvent={dispatch} />
      <main className="body">
        {vm.tree && vm.list ? (
          <>
            <TreePane props={vm.tree} onEvent={dispatch} />
            <Splitter
              width={vm.tree.width}
              side="left"
              toEvent={(width) => ({ type: "treeResized", width })}
              onEvent={dispatch}
            />
            <FileList props={vm.list} onEvent={dispatch} />
            {vm.preview && (
              <>
                <Splitter
                  width={vm.preview.width}
                  side="right"
                  toEvent={(width) => ({ type: "previewResized", width })}
                  onEvent={dispatch}
                />
                <PreviewPane props={vm.preview} onEvent={dispatch} />
              </>
            )}
          </>
        ) : (
          <EmptyState starting={vm.phase === "starting" || vm.phase === "opening"} onEvent={dispatch} />
        )}
      </main>
      <StatusBar props={vm.status} onEvent={dispatch} />
      {vm.contextMenu && <ContextMenu props={vm.contextMenu} onEvent={dispatch} />}
      <Dialogs modal={vm.modal} settings={vm.settings} version={vm.status.version} onEvent={dispatch} />
      {vm.dropOverlay && <div className="drop-overlay">ここに落とすと開きます</div>}
    </div>
  );
}
