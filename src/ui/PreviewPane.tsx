import type { ViewModel } from "../app/viewmodel";

/** Unity が作ったプレビュー（preview.png）。選んだ1つにあるときだけ出す */
export function PreviewPane({ props }: { props: NonNullable<ViewModel["preview"]> }) {
  return (
    <aside className="preview">
      <div className="pane-title">プレビュー</div>
      <div className="preview__body">
        <img src={props.url} alt="" />
        <div className="preview__name">{props.name}</div>
      </div>
    </aside>
  );
}
