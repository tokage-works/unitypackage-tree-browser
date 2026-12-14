// アイコンの図柄。どれも単位座標（0〜1、左上が原点）で、その点の色 [r, g, b, a] か null（透明）を返す。
// 上に重ねるものほど後ろで書く。scripts/make-icon.mjs が ico に、scripts/icon-preview.mjs が見比べる画像にする。

export const rgba = (hex, a = 255) => [
  parseInt(hex.slice(1, 3), 16),
  parseInt(hex.slice(3, 5), 16),
  parseInt(hex.slice(5, 7), 16),
  a,
];

/** 角を丸めた四角 */
export function rr(x, y, l, t, r, b, rad) {
  if (x < l || x > r || y < t || y > b) return false;
  const cx = Math.min(Math.max(x, l + rad), r - rad);
  const cy = Math.min(Math.max(y, t + rad), b - rad);
  return (x - cx) ** 2 + (y - cy) ** 2 <= rad ** 2;
}

export const circle = (x, y, cx, cy, r) => (x - cx) ** 2 + (y - cy) ** 2 <= r * r;

/** 太さ w の線分（端は丸い） */
export function seg(x, y, ax, ay, bx, by, w) {
  const dx = bx - ax;
  const dy = by - ay;
  const t = Math.max(0, Math.min(1, ((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy)));
  return (x - ax - t * dx) ** 2 + (y - ay - t * dy) ** 2 <= (w / 2) ** 2;
}

/** 多角形（頂点を順に並べる） */
export function poly(x, y, pts) {
  let inside = false;
  for (let i = 0, j = pts.length - 1; i < pts.length; j = i++) {
    const [xi, yi] = pts[i];
    const [xj, yj] = pts[j];
    if (yi > y !== yj > y && x < ((xj - xi) * (y - yi)) / (yj - yi) + xi) inside = !inside;
  }
  return inside;
}

/**
 * 斜めから見た立方体。中心 (cx, cy)、中心から上の頂点までが s。
 * 当たった面（"top" | "left" | "right"）か null を返す
 */
export function cube(x, y, cx, cy, s) {
  const w = s * 0.866;
  const top = [cx, cy - s];
  const ur = [cx + w, cy - s / 2];
  const lr = [cx + w, cy + s / 2];
  const bottom = [cx, cy + s];
  const ll = [cx - w, cy + s / 2];
  const ul = [cx - w, cy - s / 2];
  const c = [cx, cy];
  if (poly(x, y, [top, ur, c, ul])) return "top";
  if (poly(x, y, [ul, c, bottom, ll])) return "left";
  if (poly(x, y, [c, ur, lr, bottom])) return "right";
  return null;
}

/** 立方体を3色で塗る（面が無ければ null） */
const cubeColor = (face, [top, left, right]) =>
  face === "top" ? rgba(top) : face === "left" ? rgba(left) : face === "right" ? rgba(right) : null;

/** 2色の間（t は 0〜1） */
const mix = (a, b, t) => a.map((v, i) => Math.round(v + (b[i] - v) * t));

export const designs = [
  {
    id: "box-tree",
    name: "箱から伸びるツリー（今のもの）",
    colorAt(x, y) {
      let c = null;
      if (rr(x, y, 0.02, 0.02, 0.98, 0.98, 0.2)) c = rgba("#1f3140");
      const line = (l, t, r, b) => x >= l && x <= r && y >= t && y <= b;
      if (line(0.255, 0.27, 0.745, 0.32) || line(0.475, 0.27, 0.525, 0.42)) c = rgba("#9fc6d8");
      if (line(0.225, 0.2, 0.275, 0.3) || line(0.725, 0.2, 0.775, 0.3)) c = rgba("#9fc6d8");
      for (const cx of [0.25, 0.5, 0.75]) {
        if (rr(x, y, cx - 0.08, 0.1, cx + 0.08, 0.24, 0.03)) c = rgba("#e8f3f8");
      }
      if (rr(x, y, 0.2, 0.5, 0.8, 0.88, 0.04)) c = rgba("#c4843a");
      if (rr(x, y, 0.15, 0.42, 0.85, 0.54, 0.03)) c = rgba("#e2a457");
      if (x >= 0.45 && x <= 0.55 && y >= 0.42 && y <= 0.7) c = rgba("#f5dcae");
      return c;
    },
  },
  {
    id: "folder-tree",
    name: "フォルダーとツリーの線（エクスプローラー寄り）",
    colorAt(x, y) {
      let c = null;
      if (rr(x, y, 0.06, 0.14, 0.46, 0.32, 0.05)) c = rgba("#d99a1e");
      if (rr(x, y, 0.04, 0.22, 0.96, 0.88, 0.07)) c = rgba("#e8ad2c");
      if (rr(x, y, 0.04, 0.3, 0.96, 0.88, 0.07)) c = rgba("#ffcf5a");
      // ツリー：根の節から幹を下ろし、2つの枝へ
      const ink = rgba("#8a5a0c");
      if (seg(x, y, 0.22, 0.44, 0.22, 0.74, 0.05)) c = ink;
      if (seg(x, y, 0.22, 0.58, 0.36, 0.58, 0.05) || seg(x, y, 0.22, 0.74, 0.36, 0.74, 0.05)) c = ink;
      if (rr(x, y, 0.12, 0.38, 0.52, 0.48, 0.03)) c = rgba("#fff7e0");
      if (rr(x, y, 0.36, 0.535, 0.82, 0.625, 0.03)) c = rgba("#fff7e0");
      if (rr(x, y, 0.36, 0.695, 0.7, 0.785, 0.03)) c = rgba("#fff7e0");
      return c;
    },
  },
  {
    id: "open-box",
    name: "開いた箱から出てくる書類（取り出す）",
    colorAt(x, y) {
      let c = null;
      // 後ろのふた
      if (poly(x, y, [[0.18, 0.5], [0.04, 0.38], [0.12, 0.34], [0.3, 0.5]])) c = rgba("#a8692a");
      if (poly(x, y, [[0.82, 0.5], [0.96, 0.38], [0.88, 0.34], [0.7, 0.5]])) c = rgba("#a8692a");
      // 書類（下半分は箱に隠れる）
      if (rr(x, y, 0.3, 0.06, 0.7, 0.7, 0.05)) c = rgba("#2f5f80");
      if (rr(x, y, 0.33, 0.09, 0.67, 0.7, 0.03)) c = rgba("#ffffff");
      for (const ly of [0.2, 0.3, 0.4]) {
        if (seg(x, y, 0.4, ly, ly === 0.4 ? 0.52 : 0.6, ly, 0.04)) c = rgba("#8fb3cc");
      }
      // 箱の前の面とラベル
      if (rr(x, y, 0.16, 0.5, 0.84, 0.93, 0.04)) c = rgba("#cf8f42");
      if (rr(x, y, 0.16, 0.5, 0.84, 0.56, 0.02)) c = rgba("#e0a65a");
      if (rr(x, y, 0.38, 0.66, 0.62, 0.79, 0.02)) c = rgba("#f6e3c0");
      return c;
    },
  },
  {
    id: "magnifier",
    name: "箱と虫眼鏡（展開せずに中を見る）",
    colorAt(x, y) {
      let c = null;
      // 斜めから見た箱
      if (poly(x, y, [[0.08, 0.34], [0.4, 0.2], [0.72, 0.34], [0.4, 0.48]])) c = rgba("#eab36a");
      if (poly(x, y, [[0.08, 0.34], [0.4, 0.48], [0.4, 0.88], [0.08, 0.74]])) c = rgba("#c98b3f");
      if (poly(x, y, [[0.4, 0.48], [0.72, 0.34], [0.72, 0.74], [0.4, 0.88]])) c = rgba("#a8702e");
      if (seg(x, y, 0.24, 0.27, 0.56, 0.41, 0.06)) c = rgba("#f7e0b4");
      // 虫眼鏡。レンズの中に小さなツリー
      if (seg(x, y, 0.78, 0.76, 0.92, 0.9, 0.09)) c = rgba("#223d55");
      if (circle(x, y, 0.64, 0.62, 0.22)) c = rgba("#223d55");
      if (circle(x, y, 0.64, 0.62, 0.165)) c = rgba("#dff1fb");
      const ink = rgba("#2f6d94");
      if (seg(x, y, 0.56, 0.54, 0.56, 0.7, 0.035)) c = ink;
      if (seg(x, y, 0.56, 0.62, 0.64, 0.62, 0.035) || seg(x, y, 0.56, 0.7, 0.64, 0.7, 0.035)) c = ink;
      if (seg(x, y, 0.53, 0.54, 0.72, 0.54, 0.05)) c = ink;
      if (seg(x, y, 0.66, 0.62, 0.74, 0.62, 0.05) || seg(x, y, 0.66, 0.7, 0.72, 0.7, 0.05)) c = ink;
      return c;
    },
  },
  {
    id: "tree-blocks",
    name: "段になった3本の帯（ツリーを図案化）",
    colorAt(x, y) {
      let c = null;
      if (rr(x, y, 0.02, 0.02, 0.98, 0.98, 0.22)) c = mix(rgba("#14b8a6"), rgba("#0f5f73"), y);
      const line = rgba("#a7f3e8");
      if (seg(x, y, 0.25, 0.34, 0.25, 0.72, 0.05)) c = line;
      if (seg(x, y, 0.25, 0.5, 0.36, 0.5, 0.05) || seg(x, y, 0.25, 0.72, 0.36, 0.72, 0.05)) c = line;
      if (rr(x, y, 0.16, 0.2, 0.7, 0.34, 0.05)) c = rgba("#fcd34d");
      if (rr(x, y, 0.36, 0.43, 0.84, 0.57, 0.05)) c = rgba("#ffffff");
      if (rr(x, y, 0.36, 0.65, 0.7, 0.79, 0.05)) c = rgba("#ffffff");
      return c;
    },
  },
  {
    id: "parcel-arrow",
    name: "紐をかけた小包と、外へ出す矢印（ドラッグで取り出す）",
    colorAt(x, y) {
      let c = null;
      const string = rgba("#6b3f17");
      // 結び目の輪
      if (circle(x, y, 0.31, 0.15, 0.075) && !circle(x, y, 0.31, 0.15, 0.035)) c = string;
      if (circle(x, y, 0.47, 0.15, 0.075) && !circle(x, y, 0.47, 0.15, 0.035)) c = string;
      if (rr(x, y, 0.06, 0.2, 0.72, 0.84, 0.06)) c = rgba("#d9a066");
      if (rr(x, y, 0.06, 0.2, 0.72, 0.27, 0.04)) c = rgba("#e6b680");
      if (seg(x, y, 0.39, 0.2, 0.39, 0.84, 0.05) || seg(x, y, 0.06, 0.52, 0.72, 0.52, 0.05)) c = string;
      if (circle(x, y, 0.39, 0.19, 0.045)) c = string;
      // 右下へ出す矢印（白い縁で、小包の上でも見えるように）
      if (seg(x, y, 0.5, 0.56, 0.8, 0.86, 0.17)) c = rgba("#ffffff");
      if (poly(x, y, [[0.99, 0.99], [0.62, 0.93], [0.93, 0.62]])) c = rgba("#ffffff");
      if (seg(x, y, 0.53, 0.59, 0.8, 0.86, 0.09)) c = rgba("#2563eb");
      if (poly(x, y, [[0.95, 0.95], [0.69, 0.9], [0.9, 0.69]])) c = rgba("#2563eb");
      return c;
    },
  },

  // ここから下は、unitypackage らしさ（立方体・白黒・アセットの中身）を出したもの。Unity のロゴは使わない
  {
    id: "cube-box",
    name: "箱から出てくる白い立方体（3D のアセット）",
    colorAt(x, y) {
      let c = null;
      if (rr(x, y, 0.02, 0.02, 0.98, 0.98, 0.2)) c = rgba("#20262e");
      c = cubeColor(cube(x, y, 0.5, 0.36, 0.26), ["#ffffff", "#c9d1d9", "#8b98a5"]) ?? c;
      if (rr(x, y, 0.2, 0.58, 0.8, 0.9, 0.04)) c = rgba("#c4843a");
      if (rr(x, y, 0.14, 0.52, 0.86, 0.64, 0.03)) c = rgba("#e2a457");
      if (x >= 0.45 && x <= 0.55 && y >= 0.52 && y <= 0.76) c = rgba("#f5dcae");
      return c;
    },
  },
  {
    id: "cube-tree",
    name: "立方体を節にしたツリー（白黒）",
    colorAt(x, y) {
      let c = null;
      if (rr(x, y, 0.02, 0.02, 0.98, 0.98, 0.2)) c = rgba("#1b1b1b");
      const line = rgba("#8a8a8a");
      if (seg(x, y, 0.27, 0.36, 0.27, 0.76, 0.045)) c = line;
      if (seg(x, y, 0.27, 0.54, 0.42, 0.54, 0.045) || seg(x, y, 0.27, 0.76, 0.42, 0.76, 0.045)) c = line;
      const faces = ["#ffffff", "#bdbdbd", "#7d7d7d"];
      c = cubeColor(cube(x, y, 0.27, 0.25, 0.15), faces) ?? c;
      c = cubeColor(cube(x, y, 0.53, 0.54, 0.1), faces) ?? c;
      c = cubeColor(cube(x, y, 0.53, 0.76, 0.1), faces) ?? c;
      if (rr(x, y, 0.5, 0.19, 0.86, 0.31, 0.04)) c = rgba("#ffffff");
      if (rr(x, y, 0.68, 0.49, 0.86, 0.59, 0.04)) c = rgba("#d0d0d0");
      if (rr(x, y, 0.68, 0.71, 0.86, 0.81, 0.04)) c = rgba("#d0d0d0");
      return c;
    },
  },
  {
    id: "assets-box",
    name: "開いた箱に入ったアセット（青い立方体と球）",
    colorAt(x, y) {
      let c = null;
      if (poly(x, y, [[0.16, 0.5], [0.03, 0.36], [0.12, 0.32], [0.3, 0.5]])) c = rgba("#a8692a");
      if (poly(x, y, [[0.84, 0.5], [0.97, 0.36], [0.88, 0.32], [0.7, 0.5]])) c = rgba("#a8692a");
      // 立方体（プレハブ風）と球（マテリアル風）
      c = cubeColor(cube(x, y, 0.35, 0.36, 0.2), ["#7cb7ff", "#3a7fe0", "#245bb0"]) ?? c;
      if (circle(x, y, 0.66, 0.4, 0.17)) {
        const d = Math.hypot(x - 0.61, y - 0.34) / 0.3;
        c = mix(rgba("#f5f5f5"), rgba("#7a7a7a"), Math.min(1, d));
      }
      if (rr(x, y, 0.14, 0.5, 0.86, 0.93, 0.04)) c = rgba("#cf8f42");
      if (rr(x, y, 0.14, 0.5, 0.86, 0.56, 0.02)) c = rgba("#e0a65a");
      if (rr(x, y, 0.38, 0.66, 0.62, 0.79, 0.02)) c = rgba("#f6e3c0");
      return c;
    },
  },
  {
    id: "mono-package",
    name: "白黒の立方体の箱に、ツリーの印",
    colorAt(x, y) {
      let c = null;
      if (rr(x, y, 0.02, 0.02, 0.98, 0.98, 0.2)) c = rgba("#1b1b1b");
      const [cx, cy, s] = [0.44, 0.48, 0.34];
      const w = s * 0.866;
      const face = cube(x, y, cx, cy, s);
      c = cubeColor(face, ["#f2f2f2", "#b5b5b5", "#7a7a7a"]) ?? c;
      // テープ：上の面の、左奥の辺の中点から右手前の辺の中点へ。そこから右の面を真下へ
      const from = [cx - w / 2, cy - (3 * s) / 4];
      const to = [cx + w / 2, cy - s / 4];
      const tape = rgba("#3a3a3a");
      if (face === "top" && seg(x, y, from[0], from[1], to[0], to[1], 0.07)) c = tape;
      if (face === "right" && Math.abs(x - to[0]) <= 0.035) c = tape;
      // 右下の丸い印にツリー
      if (circle(x, y, 0.74, 0.74, 0.23)) c = rgba("#1b1b1b");
      if (circle(x, y, 0.74, 0.74, 0.2)) c = rgba("#ffffff");
      const ink = rgba("#1b1b1b");
      if (seg(x, y, 0.67, 0.64, 0.67, 0.83, 0.04)) c = ink;
      if (seg(x, y, 0.67, 0.74, 0.74, 0.74, 0.04) || seg(x, y, 0.67, 0.83, 0.74, 0.83, 0.04)) c = ink;
      if (rr(x, y, 0.63, 0.6, 0.83, 0.67, 0.02)) c = ink;
      if (rr(x, y, 0.75, 0.71, 0.86, 0.77, 0.02) || rr(x, y, 0.75, 0.8, 0.84, 0.86, 0.02)) c = ink;
      return c;
    },
  },
  {
    id: "box-cubes",
    name: "箱から伸びるツリーの節を立方体に（今のものの手直し）",
    colorAt(x, y) {
      let c = null;
      if (rr(x, y, 0.02, 0.02, 0.98, 0.98, 0.2)) c = rgba("#1f2a33");
      const line = (l, t, r, b) => x >= l && x <= r && y >= t && y <= b;
      if (line(0.225, 0.29, 0.775, 0.335) || line(0.477, 0.29, 0.523, 0.44)) c = rgba("#9aa8b4");
      for (const cx of [0.25, 0.5, 0.75]) {
        c = cubeColor(cube(x, y, cx, 0.2, 0.12), ["#ffffff", "#c5ced6", "#8796a3"]) ?? c;
      }
      if (rr(x, y, 0.2, 0.52, 0.8, 0.9, 0.04)) c = rgba("#c4843a");
      if (rr(x, y, 0.15, 0.44, 0.85, 0.56, 0.03)) c = rgba("#e2a457");
      if (x >= 0.45 && x <= 0.55 && y >= 0.44 && y <= 0.72) c = rgba("#f5dcae");
      return c;
    },
  },
  {
    id: "file-cube",
    name: "ファイルの形に立方体（ファイルの種類のアイコン風）",
    colorAt(x, y) {
      let c = null;
      const page = [[0.16, 0.04], [0.64, 0.04], [0.84, 0.24], [0.84, 0.96], [0.16, 0.96]];
      if (poly(x, y, page)) c = rgba("#f7f7f7");
      // 縁取り
      if (
        poly(x, y, page) &&
        !poly(x, y, [[0.19, 0.07], [0.625, 0.07], [0.81, 0.255], [0.81, 0.93], [0.19, 0.93]])
      )
        c = rgba("#5a5a5a");
      if (poly(x, y, [[0.62, 0.04], [0.84, 0.26], [0.62, 0.26]])) c = rgba("#c9c9c9");
      c = cubeColor(cube(x, y, 0.5, 0.5, 0.22), ["#3c3c3c", "#1b1b1b", "#5e5e5e"]) ?? c;
      if (rr(x, y, 0.16, 0.78, 0.84, 0.96, 0.03)) c = rgba("#1b1b1b");
      for (const [l, r] of [[0.24, 0.4], [0.44, 0.6], [0.64, 0.76]]) {
        if (rr(x, y, l, 0.845, r, 0.895, 0.02)) c = rgba("#ffffff");
      }
      return c;
    },
  },
];
