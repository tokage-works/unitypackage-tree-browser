// アプリのアイコン（src-tauri/icons/icon.ico と icon.png）を作る。Node の標準機能だけで描く。
//   node scripts/make-icon.mjs
// 図柄：段ボールの箱から伸びるツリー（unitypackage の中をツリーで見る）。ico には 16〜256px を入れる
import { mkdirSync, writeFileSync } from "node:fs";
import { deflateSync } from "node:zlib";

const SIZES = [16, 20, 24, 32, 48, 64, 256];
const SS = 4; // 1 画素を 4x4 で調べて縁を滑らかにする

const rgba = (hex, a = 255) => [
  parseInt(hex.slice(1, 3), 16),
  parseInt(hex.slice(3, 5), 16),
  parseInt(hex.slice(5, 7), 16),
  a,
];

function roundRect(x, y, l, t, r, b, rad) {
  if (x < l || x > r || y < t || y > b) return false;
  const cx = Math.min(Math.max(x, l + rad), r - rad);
  const cy = Math.min(Math.max(y, t + rad), b - rad);
  return (x - cx) ** 2 + (y - cy) ** 2 <= rad ** 2;
}

// 単位座標（0〜1）での色。上に描くものほど後ろに書く
function colorAt(x, y) {
  let c = null;
  if (roundRect(x, y, 0.02, 0.02, 0.98, 0.98, 0.2)) c = rgba("#1f3140");
  // ツリー：上の3つの節と、それをつなぐ線（箱から伸びる）
  const line = (l, t, r, b) => x >= l && x <= r && y >= t && y <= b;
  if (line(0.255, 0.27, 0.745, 0.32) || line(0.475, 0.27, 0.525, 0.42)) c = rgba("#9fc6d8");
  if (line(0.225, 0.2, 0.275, 0.3) || line(0.725, 0.2, 0.775, 0.3)) c = rgba("#9fc6d8");
  for (const cx of [0.25, 0.5, 0.75]) {
    if (roundRect(x, y, cx - 0.08, 0.1, cx + 0.08, 0.24, 0.03)) c = rgba("#e8f3f8");
  }
  // 箱：ふたと前の面、真ん中のテープ
  if (roundRect(x, y, 0.2, 0.5, 0.8, 0.88, 0.04)) c = rgba("#c4843a");
  if (roundRect(x, y, 0.15, 0.42, 0.85, 0.54, 0.03)) c = rgba("#e2a457");
  if (x >= 0.45 && x <= 0.55 && y >= 0.42 && y <= 0.7) c = rgba("#f5dcae");
  return c;
}
function render(size) {
  const px = Buffer.alloc(size * size * 4);
  for (let y = 0; y < size; y++) {
    for (let x = 0; x < size; x++) {
      const acc = [0, 0, 0, 0];
      for (let sy = 0; sy < SS; sy++) {
        for (let sx = 0; sx < SS; sx++) {
          const c = colorAt((x + (sx + 0.5) / SS) / size, (y + (sy + 0.5) / SS) / size);
          if (!c) continue;
          const a = c[3] / 255;
          acc[0] += c[0] * a;
          acc[1] += c[1] * a;
          acc[2] += c[2] * a;
          acc[3] += a;
        }
      }
      const i = (y * size + x) * 4;
      const cov = acc[3];
      if (cov > 0) {
        px[i] = Math.round(acc[0] / cov);
        px[i + 1] = Math.round(acc[1] / cov);
        px[i + 2] = Math.round(acc[2] / cov);
      }
      px[i + 3] = Math.round((cov / (SS * SS)) * 255);
    }
  }
  return px;
}

const CRC_TABLE = Array.from({ length: 256 }, (_, n) => {
  let c = n;
  for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
  return c >>> 0;
});
function crc32(buf) {
  let c = 0xffffffff;
  for (const b of buf) c = CRC_TABLE[(c ^ b) & 0xff] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}

function chunk(type, data) {
  const len = Buffer.alloc(4);
  len.writeUInt32BE(data.length);
  const body = Buffer.concat([Buffer.from(type, "ascii"), data]);
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(crc32(body));
  return Buffer.concat([len, body, crc]);
}

function png(size) {
  const px = render(size);
  const raw = Buffer.alloc(size * (size * 4 + 1));
  for (let y = 0; y < size; y++) {
    raw[y * (size * 4 + 1)] = 0;
    px.copy(raw, y * (size * 4 + 1) + 1, y * size * 4, (y + 1) * size * 4);
  }
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(size, 0);
  ihdr.writeUInt32BE(size, 4);
  ihdr[8] = 8; // 8bit
  ihdr[9] = 6; // RGBA
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk("IHDR", ihdr),
    chunk("IDAT", deflateSync(raw, { level: 9 })),
    chunk("IEND", Buffer.alloc(0)),
  ]);
}

// ico：各サイズの PNG をそのまま入れる（Windows Vista 以降で読める）
const images = SIZES.map((s) => ({ size: s, data: png(s) }));
const header = Buffer.alloc(6);
header.writeUInt16LE(0, 0);
header.writeUInt16LE(1, 2);
header.writeUInt16LE(images.length, 4);
let offset = 6 + 16 * images.length;
const entries = images.map(({ size, data }) => {
  const e = Buffer.alloc(16);
  e[0] = size >= 256 ? 0 : size;
  e[1] = size >= 256 ? 0 : size;
  e.writeUInt16LE(1, 4); // planes
  e.writeUInt16LE(32, 6); // bpp
  e.writeUInt32LE(data.length, 8);
  e.writeUInt32LE(offset, 12);
  offset += data.length;
  return e;
});
mkdirSync("src-tauri/icons", { recursive: true });
writeFileSync("src-tauri/icons/icon.ico", Buffer.concat([header, ...entries, ...images.map((i) => i.data)]));
writeFileSync("src-tauri/icons/icon.png", images.at(-1).data);
console.log(`src-tauri/icons/icon.ico（${SIZES.join("・")} px）と icon.png を作りました`);
