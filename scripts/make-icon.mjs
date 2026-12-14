// アプリのアイコン（src-tauri/icons/icon.ico と icon.png）を作る。Node の標準機能だけで描く。
//   node scripts/make-icon.mjs [図柄の id]
// 図柄は scripts/icon-designs.mjs。省くとアプリで使っている cube-box（箱から出てくる白い立方体）。ico には 16〜256px を入れる
import { mkdirSync, writeFileSync } from "node:fs";
import { designs } from "./icon-designs.mjs";
import { encodeIco } from "./icon-lib.mjs";

const SIZES = [16, 20, 24, 32, 48, 64, 256];

const id = process.argv[2] ?? "cube-box";
const design = designs.find((d) => d.id === id);
if (!design) {
  console.error(`図柄 ${id} はありません。使えるもの: ${designs.map((d) => d.id).join(", ")}`);
  process.exit(1);
}
const { ico, largest } = encodeIco(design.colorAt, SIZES);
mkdirSync("src-tauri/icons", { recursive: true });
writeFileSync("src-tauri/icons/icon.ico", ico);
writeFileSync("src-tauri/icons/icon.png", largest);
console.log(`src-tauri/icons/icon.ico（${design.id}、${SIZES.join("・")} px）と icon.png を作りました`);
