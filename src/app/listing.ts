// 右の一覧に並べる項目と、その順番（状態機械と viewmodel の両方が使う純粋な関数）

import { codeKind, collator, descendants, kindKey, type Pkg } from "./pkg";
import type { FileKind } from "./types";

export type SortKey = "name" | "size" | "type" | "mtime" | "guid";

export interface Sort {
  key: SortKey;
  desc: boolean;
}

export interface ListSource {
  pkg: Pkg | null;
  folder: number;
  /** 空でなければ、今のフォルダの下を名前で探した結果を出す */
  filter: string;
  /** 今のフォルダの下の、動くコード（スクリプト・DLL など）だけを出す */
  codeOnly: boolean;
  sort: Sort;
  kinds: Record<string, FileKind>;
}

export function typeName(kinds: Record<string, FileKind>, key: string): string {
  const k = kinds[key];
  if (k?.typeName) return k.typeName;
  if (key === "") return "ファイル フォルダー";
  if (key === ".") return "ファイル";
  return `${key.slice(1).toUpperCase()} ファイル`;
}

/** 一覧に出す項目の番号を、表示の順に */
export function listIds(s: ListSource): number[] {
  const { pkg } = s;
  if (!pkg || s.folder < 0 || s.folder >= pkg.nodes.length) return [];
  const needle = s.filter.trim().toLowerCase();
  const match = (i: number) =>
    (!needle || pkg.nodes[i].name.toLowerCase().includes(needle)) && (!s.codeOnly || codeKind(pkg.nodes[i]) !== null);
  const ids = needle || s.codeOnly ? descendants(pkg, s.folder).filter(match) : [...pkg.children[s.folder]];
  const nodes = pkg.nodes;
  const sign = s.sort.desc ? -1 : 1;
  const byName = (a: number, b: number) => collator.compare(nodes[a].name, nodes[b].name);
  const by: Record<SortKey, (a: number, b: number) => number> = {
    name: byName,
    size: (a, b) => nodes[a].size - nodes[b].size,
    type: (a, b) => collator.compare(typeName(s.kinds, kindKey(nodes[a])), typeName(s.kinds, kindKey(nodes[b]))),
    mtime: (a, b) => nodes[a].mtime - nodes[b].mtime,
    guid: (a, b) => nodes[a].guid.localeCompare(nodes[b].guid),
  };
  const cmp = by[s.sort.key];
  // フォルダはいつも先（エクスプローラーと同じ）。同じ値なら名前の順
  return ids.sort((a, b) => {
    if (nodes[a].dir !== nodes[b].dir) return nodes[a].dir ? -1 : 1;
    return sign * cmp(a, b) || byName(a, b);
  });
}
