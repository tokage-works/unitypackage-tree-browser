// 開いたパッケージのツリーを、画面で引きやすい形にする（純粋な関数だけ）

import type { InnerDto, NodeDto, PackageDto } from "./types";

export const ROOT = 0;

export interface Pkg {
  id: number;
  path: string;
  name: string;
  size: number;
  nodes: NodeDto[];
  /** 子の番号。フォルダが先、名前の順 */
  children: number[][];
  issues: PackageDto["issues"];
  /** 開いたものが zip */
  zip: boolean;
}

/** 名前の比べ方。エクスプローラーと同じく、数字は数として並べ、大文字小文字は区別しない */
export const collator = new Intl.Collator("ja", { numeric: true, sensitivity: "base" });

export function byKindThenName(nodes: NodeDto[]) {
  return (a: number, b: number) => {
    const na = nodes[a];
    const nb = nodes[b];
    if (na.dir !== nb.dir) return na.dir ? -1 : 1;
    return collator.compare(na.name, nb.name);
  };
}

export function toPkg(dto: PackageDto): Pkg {
  const children: number[][] = dto.nodes.map(() => []);
  dto.nodes.forEach((n, i) => {
    if (n.parent >= 0 && n.parent < dto.nodes.length) children[n.parent].push(i);
  });
  const cmp = byKindThenName(dto.nodes);
  for (const c of children) c.sort(cmp);
  return {
    id: dto.id,
    path: dto.path,
    name: dto.name,
    size: dto.size,
    nodes: dto.nodes,
    children,
    issues: dto.issues,
    zip: dto.zip,
  };
}

/** zip の中の unitypackage を開いて足したノードをつなぐ。番号が合わなければ null */
export function graft(pkg: Pkg, inner: InnerDto): Pkg | null {
  if (inner.start !== pkg.nodes.length || !pkg.nodes[inner.node]?.package) return null;
  const nodes = [...pkg.nodes, ...inner.nodes];
  nodes[inner.node] = { ...nodes[inner.node], loaded: true };
  const children = [...pkg.children, ...inner.nodes.map(() => [] as number[])];
  const touched = new Set<number>();
  inner.nodes.forEach((n, k) => {
    const i = inner.start + k;
    if (n.parent < 0 || n.parent >= nodes.length) return;
    if (!touched.has(n.parent)) {
      children[n.parent] = [...children[n.parent]];
      touched.add(n.parent);
    }
    children[n.parent].push(i);
  });
  const cmp = byKindThenName(nodes);
  for (const p of touched) children[p].sort(cmp);
  return { ...pkg, nodes, children };
}

/** `id` を含む、いちばん近い zip の中の unitypackage のノード。無ければ null */
export function packageRoot(pkg: Pkg, id: number): number | null {
  for (let cur = id; cur >= 0 && cur < pkg.nodes.length; cur = pkg.nodes[cur].parent) {
    if (pkg.nodes[cur].package) return cur;
  }
  return null;
}

/** 開いていない、zip の中の unitypackage のノードか */
export function isUnloaded(pkg: Pkg, id: number): boolean {
  const n = pkg.nodes[id];
  return !!n && n.package && !n.loaded;
}

/** 根から `id` までの番号（根と `id` を含む） */
export function ancestry(pkg: Pkg, id: number): number[] {
  const out: number[] = [];
  for (let cur = id; cur >= 0 && cur < pkg.nodes.length; cur = pkg.nodes[cur].parent) out.push(cur);
  return out.reverse();
}

/** 表示用のパス（根の名前は含めない。`Assets/Foo`） */
export function displayPath(pkg: Pkg, id: number): string {
  return ancestry(pkg, id)
    .slice(1)
    .map((i) => pkg.nodes[i].name)
    .join("/");
}

/** コピーするパス。開いた unitypackage の中なら、その中のパス（`Assets/Foo/bar.png`）。ほかは根から（根の名前は含めない） */
export function innerPath(pkg: Pkg, id: number): string {
  const chain = ancestry(pkg, id);
  const root = packageRoot(pkg, id);
  const from = root !== null && root !== id && pkg.nodes[root].loaded ? chain.indexOf(root) + 1 : 1;
  return chain
    .slice(from)
    .map((i) => pkg.nodes[i].name)
    .join("/");
}

/** 拡張子（`.png` の形、小文字）。無ければ空 */
export function extOf(name: string): string {
  const dot = name.lastIndexOf(".");
  return dot > 0 ? name.slice(dot).toLowerCase() : "";
}

/**
 * 動くコードの種類。script は Unity が読み込むと動くスクリプト、dll はコンパイル済みのコード、
 * program は Unity の外で（ダブルクリックなどで）動くもの
 */
export type CodeKind = "script" | "dll" | "program";

const CODE_KINDS: Record<string, CodeKind> = {
  ".cs": "script",
  ".js": "script",
  ".dll": "dll",
  ".exe": "program",
  ".msi": "program",
  ".bat": "program",
  ".cmd": "program",
  ".ps1": "program",
  ".vbs": "program",
  ".scr": "program",
};

/** 注意する書き方を調べる対象の .cs か（拡張子は大文字小文字を問わない） */
export function isCsFile(node: NodeDto): boolean {
  return !node.dir && extOf(node.name) === ".cs";
}

/** 動くコードなら、その種類。フォルダーと、zip の中の unitypackage は null */
export function codeKind(node: NodeDto): CodeKind | null {
  if (node.dir) return null;
  return CODE_KINDS[extOf(node.name)] ?? null;
}

export type CodeCounts = Record<CodeKind, number> & {
  /** まだ開いていない、zip の中の unitypackage の数（中は数えていない） */
  unloaded: number;
};

// ノードの配列は開き直すか中を開くまで変わらないので、配列ごとに数えた結果を覚える
const countsCache = new WeakMap<NodeDto[], CodeCounts>();

/** パッケージ全体の、動くコードの数 */
export function codeCounts(pkg: Pkg): CodeCounts {
  const hit = countsCache.get(pkg.nodes);
  if (hit) return hit;
  const out: CodeCounts = { script: 0, dll: 0, program: 0, unloaded: 0 };
  for (const n of pkg.nodes) {
    const k = codeKind(n);
    if (k) out[k]++;
    else if (n.package && !n.loaded) out.unloaded++;
  }
  countsCache.set(pkg.nodes, out);
  return out;
}

/** `id` の下にあるすべての番号（`id` は含まない） */
export function descendants(pkg: Pkg, id: number): number[] {
  const out: number[] = [];
  const stack = [...pkg.children[id]].reverse();
  for (let cur = stack.pop(); cur !== undefined; cur = stack.pop()) {
    out.push(cur);
    for (let i = pkg.children[cur].length - 1; i >= 0; i--) stack.push(pkg.children[cur][i]);
  }
  return out;
}

/** アイコンと種類名を引くためのキー。フォルダは空、拡張子の無いファイルは `.`。zip の中の unitypackage は `.unitypackage` */
export function kindKey(node: NodeDto): string {
  if (node.package) return ".unitypackage";
  return node.dir ? "" : extOf(node.name) || ".";
}

/** パッケージに出てくるキー（フォルダを表す空文字を含む） */
export function kindKeys(pkg: Pkg | { nodes: NodeDto[] }): string[] {
  const set = new Set<string>([""]);
  for (const n of pkg.nodes) set.add(kindKey(n));
  return [...set];
}

/** `id` の下のフォルダー（並びは children と同じ） */
export function folderChildren(pkg: Pkg, id: number): number[] {
  return pkg.children[id].filter((c) => pkg.nodes[c].dir);
}

/** 左のツリーに見えているフォルダー（上から順。開いているフォルダーの中だけをたどる） */
export function visibleTree(pkg: Pkg, expanded: number[]): { id: number; depth: number }[] {
  const open = new Set(expanded);
  const out: { id: number; depth: number }[] = [];
  const walk = (id: number, depth: number) => {
    out.push({ id, depth });
    if (open.has(id)) for (const c of folderChildren(pkg, id)) walk(c, depth + 1);
  };
  walk(ROOT, 0);
  return out;
}
