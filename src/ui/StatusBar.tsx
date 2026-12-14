import type { ViewModel } from "../app/viewmodel";

export function StatusBar({ props }: { props: ViewModel["status"] }) {
  return (
    <footer className="status">
      <span className="status__counts">{props.counts}</span>
      <span className="status__path">{props.path}</span>
      <span className="status__version">{props.version}</span>
    </footer>
  );
}
