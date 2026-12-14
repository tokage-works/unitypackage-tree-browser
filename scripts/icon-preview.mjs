// アイコンの見本を並べた画像を作る（out/icons/sheet.png と、図柄ごとの 256px）。
//   node scripts/icon-preview.mjs [図柄の番号 ...]（省くとすべて。番号は 1 から）
// 行が図柄。左から 256・64・32・16 px（明るい地）、64・32・16 px（暗い地）。16〜32 px は 4 倍に拡大して並べる
import { mkdirSync, writeFileSync } from "node:fs";
import { designs } from "./icon-designs.mjs";
import { encodePng, render } from "./icon-lib.mjs";

const picked = process.argv.slice(2).map(Number);
const rows = designs
  .map((d, i) => ({ ...d, no: i + 1 }))
  .filter((d) => picked.length === 0 || picked.includes(d.no));

const PAD = 16;
const CELL = 256;
const cols = [
  { size: 256, bg: [243, 243, 243] },
  { size: 64, bg: [243, 243, 243] },
  { size: 32, bg: [243, 243, 243] },
  { size: 16, bg: [243, 243, 243] },
  { size: 64, bg: [32, 32, 32] },
  { size: 32, bg: [32, 32, 32] },
  { size: 16, bg: [32, 32, 32] },
];
const W = PAD + cols.length * (CELL + PAD);
const H = PAD + rows.length * (CELL + PAD);
const sheet = Buffer.alloc(W * H * 4, 255);

function put(px, size, scale, left, top, bg) {
  // 枠いっぱいに地の色を塗り、真ん中に貼る
  for (let y = 0; y < CELL; y++) {
    for (let x = 0; x < CELL; x++) {
      const o = ((top + y) * W + left + x) * 4;
      sheet[o] = bg[0];
      sheet[o + 1] = bg[1];
      sheet[o + 2] = bg[2];
    }
  }
  const off = (CELL - size * scale) / 2;
  for (let y = 0; y < size * scale; y++) {
    for (let x = 0; x < size * scale; x++) {
      const i = (Math.floor(y / scale) * size + Math.floor(x / scale)) * 4;
      const a = px[i + 3] / 255;
      const o = ((top + off + y) * W + left + off + x) * 4;
      for (let k = 0; k < 3; k++) sheet[o + k] = Math.round(px[i + k] * a + bg[k] * (1 - a));
    }
  }
}

mkdirSync("out/icons", { recursive: true });
rows.forEach((d, row) => {
  const cache = new Map();
  cols.forEach(({ size, bg }, col) => {
    if (!cache.has(size)) cache.set(size, render(d.colorAt, size));
    const scale = size <= 32 ? 4 : 1;
    put(cache.get(size), size, scale, PAD + col * (CELL + PAD), PAD + row * (CELL + PAD), bg);
  });
  writeFileSync(`out/icons/${d.no}-${d.id}.png`, encodePng(cache.get(256), 256, 256));
});
writeFileSync("out/icons/sheet.png", encodePng(sheet, W, H));
console.log(rows.map((d) => `${d.no}. ${d.name}`).join("\n"));
console.log("out/icons/sheet.png を作りました");
