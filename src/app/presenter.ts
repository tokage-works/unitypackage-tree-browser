// Root の Presenter。状態機械（machine.ts）に出来事を1つずつ渡し、返った副作用を実行する。
// 副作用の結果は、また出来事として状態機械に戻す。View とホストはここを通してしか状態を変えられない。

import { useEffect, useSyncExternalStore } from "react";
import { api, subscribe } from "./api";
import { type Effect, type Event, initialState, type State, transition } from "./machine";

const message = (e: unknown) => (e instanceof Error ? e.message : "想定外のエラーが起きました");

export class Store {
  private state: State = initialState;
  private listeners = new Set<() => void>();
  private queue: Event[] = [];
  private dispatching = false;

  constructor(private readonly run: (effect: Effect, dispatch: (e: Event) => void) => void) {}

  getState = (): State => this.state;

  subscribe = (listener: () => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  /** 出来事を順に1つずつ処理する（処理中に来たものは後ろに並べる） */
  dispatch = (event: Event) => {
    this.queue.push(event);
    if (this.dispatching) return;
    this.dispatching = true;
    try {
      for (let next = this.queue.shift(); next; next = this.queue.shift()) {
        const { state, effects } = transition(this.state, next);
        this.state = state;
        for (const effect of effects) this.run(effect, this.dispatch);
      }
    } finally {
      this.dispatching = false;
    }
    for (const l of this.listeners) l();
  };
}

/** 副作用を実行する。結果は出来事として戻す */
export function runEffect(effect: Effect, dispatch: (e: Event) => void): void {
  const failed = (e: unknown) => dispatch({ type: "commandFailed", message: message(e) });
  switch (effect.type) {
    case "open":
      api.openPackage(effect.path).then(
        (pkg) => dispatch({ type: "packageOpened", pkg }),
        (e) => dispatch({ type: "openFailed", message: message(e) }),
      );
      return;
    case "openInner":
      api.openInner(effect.packageId, effect.id).then(
        (inner) => dispatch({ type: "innerLoaded", inner }),
        (e) => dispatch({ type: "innerFailed", message: message(e) }),
      );
      return;
    case "cancel":
      api.cancelJob().catch(failed);
      return;
    case "extract":
      api.extract(effect.request).then(
        (outcome) => dispatch({ type: "extractFinished", outcome }),
        (e) => dispatch({ type: "extractFailed", message: message(e) }),
      );
      return;
    case "drag":
      api.startDrag(effect.request).then(
        (outcome) => dispatch({ type: "dragFinished", outcome }),
        (e) => dispatch({ type: "dragFailed", message: message(e) }),
      );
      return;
    case "openItem":
      api.openItem(effect.packageId, effect.id).then(
        () => dispatch({ type: "itemOpened" }),
        (e) => dispatch({ type: "itemOpenFailed", message: message(e) }),
      );
      return;
    case "reveal":
      api.reveal(effect.path).catch(failed);
      return;
    case "openLink":
      api.openLink(effect.link).catch(failed);
      return;
    case "loadKinds":
      api.fileKinds(effect.keys).then((kinds) => dispatch({ type: "kindsLoaded", kinds }), failed);
      return;
    case "previewTimer":
      setTimeout(() => dispatch({ type: "previewTimerFired", id: effect.id }), effect.ms);
      return;
    case "loadPreview":
      api.preview(effect.packageId, effect.id).then(
        (content) => dispatch({ type: "previewLoaded", id: effect.id, content }),
        (e) => dispatch({ type: "previewFailed", id: effect.id, message: message(e) }),
      );
      return;
    case "loadScene":
      api.previewScene(effect.packageId, effect.id).then(
        (data) => dispatch({ type: "previewSceneLoaded", id: effect.id, data }),
        (e) => dispatch({ type: "previewSceneFailed", id: effect.id, message: message(e) }),
      );
      return;
    case "scanCode":
      api.scanCode(effect.packageId, effect.root).then(
        (result) => dispatch({ type: "codeScanned", packageId: effect.packageId, result }),
        (e) => dispatch({ type: "codeScanFailed", packageId: effect.packageId, message: message(e) }),
      );
      return;
    case "pickPackage":
      api.pickPackage().then(
        (path) => dispatch({ type: "packagePicked", path }),
        (e) => {
          dispatch({ type: "packagePicked", path: null });
          failed(e);
        },
      );
      return;
    case "pickDest":
      api.pickDest(effect.current).then(
        (path) => dispatch({ type: "destPicked", path }),
        (e) => {
          dispatch({ type: "destPicked", path: null });
          failed(e);
        },
      );
      return;
    case "saveSettings":
      api.saveSettings(effect.settings).catch(failed);
      return;
    case "applyUpdate":
      api.applyUpdate().catch((e) => dispatch({ type: "updateFailed", message: message(e) }));
      return;
    case "loadShellMenu":
      api.shellMenuStatus().then(
        (status) => dispatch({ type: "shellMenuLoaded", status }),
        (e) => dispatch({ type: "shellMenuFailed", message: message(e) }),
      );
      return;
    case "setShellMenu":
      api.setShellMenu(effect.target, effect.enabled).then(
        (status) => dispatch({ type: "shellMenuLoaded", status }),
        (e) => dispatch({ type: "shellMenuFailed", message: message(e) }),
      );
      return;
    case "copyText":
      api.copyText(effect.text).then(() => dispatch({ type: "copied", what: effect.what }), failed);
      return;
    case "quit":
      api.quit().catch(failed);
      return;
  }
}

const store = new Store(runEffect);

/** 画面の確かめ（CDP）から、操作と同じ経路で出来事を渡すための入口。開発版と確認用のビルドだけ */
declare global {
  interface Window {
    __uptbDispatch?: (e: Event) => void;
    __uptbState?: () => State;
  }
}
if (import.meta.env.DEV || import.meta.env.MODE === "check") {
  window.__uptbDispatch = store.dispatch;
  window.__uptbState = store.getState;
}

export function useRootPresenter(): { state: State; dispatch: (e: Event) => void } {
  const state = useSyncExternalStore(store.subscribe, store.getState);
  useEffect(() => {
    let off: (() => void) | undefined;
    let disposed = false;
    // 購読を始めてから、起動時の情報を取りに行く（その間の知らせを取りこぼさない）
    subscribe({
      onProgress: (progress) => store.dispatch({ type: "progress", progress }),
      onDragEnter: () => store.dispatch({ type: "dragEntered" }),
      onDragLeave: () => store.dispatch({ type: "dragLeft" }),
      onDrop: (paths) => store.dispatch({ type: "pathsDropped", paths }),
      onUpdateReady: (version) => store.dispatch({ type: "updateReady", version }),
    })
      .then((unlisten) => {
        if (disposed) unlisten();
        else off = unlisten;
        return api.getContext();
      })
      .then(
        (context) => store.dispatch({ type: "contextLoaded", context }),
        (e) => store.dispatch({ type: "contextFailed", message: message(e) }),
      );
    return () => {
      disposed = true;
      off?.();
    };
  }, []);
  return { state, dispatch: store.dispatch };
}
