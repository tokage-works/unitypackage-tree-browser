// 3D の形を作る。Rust（commands.rs の preview_scene・preview_model）がまとめたシーンを組み立てる。
// fbx・obj を1つ見せるときも、それ1つを置いたシーンとして届く。
// ModelView と一緒に、3D を初めて見せるときにだけ読み込む。
//
// Unity は左手系、three.js は右手系なので、Unity の位置・向きは x を反転して当てる
// （fbx の頂点は、Unity が取り込むときに x を反転するので、ファイルのまま使えば合う）。
//
// 色は .mat の色とメインのテクスチャだけを使う（陰影の付け方は再現しない）。
// テクスチャは描いたあとで読み、読めたものから足して描き直す。
import {
  BackSide,
  BoxGeometry,
  type BufferGeometry,
  CapsuleGeometry,
  CylinderGeometry,
  DoubleSide,
  FrontSide,
  Group,
  LoadingManager,
  type Material,
  Mesh,
  MeshStandardMaterial,
  type Object3D,
  PlaneGeometry,
  PropertyBinding,
  RepeatWrapping,
  SphereGeometry,
  SRGBColorSpace,
  Texture,
} from "three";
import { FBXLoader } from "three/addons/loaders/FBXLoader.js";
import { OBJLoader } from "three/addons/loaders/OBJLoader.js";
import { clone as cloneWithBones } from "three/addons/utils/SkeletonUtils.js";
import type { ModelFormat } from "../app/types";

/** テクスチャの代わりに読ませる、透明な 1×1 の png */
const BLANK =
  "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=";

/** 材質が分からないものの色 */
const GRAY = 0xc3c8d0;

export interface Built {
  object: Object3D;
  /** パッケージに無いなどで、出せなかった形の数 */
  missing: number;
  /** パッケージに無い・読めない形式で、出せなかったテクスチャの数 */
  missingTextures: number;
  /** テクスチャを読み始める。読めるたびに redraw を呼ぶ */
  start: (redraw: () => void) => void;
  /** 描いた物と、持っていたもの（読んだモデルの元、材質、テクスチャ）を片付ける */
  dispose: () => void;
}

function parseModel(format: ModelFormat, data: ArrayBuffer): Object3D {
  const manager = new LoadingManager();
  // モデルが指すテクスチャ（外のファイル・埋め込み）は、どれも読みに行かない
  manager.setURLModifier(() => BLANK);
  return format === "fbx"
    ? new FBXLoader(manager).parse(data, "")
    : new OBJLoader(manager).parse(new TextDecoder().decode(data));
}

function disposeMaterial(m: Material) {
  for (const v of Object.values(m)) {
    if (v && typeof v === "object" && (v as Texture).isTexture) (v as Texture).dispose();
  }
  m.dispose();
}

/** 材質の番号（スロットの順）。null は分からないもの */
type Slots = (number | null)[];

type Shape =
  | { kind: "builtin"; name: string; materials: Slots }
  | { kind: "mesh"; asset: number; names: string[]; materials: Slots }
  | {
      kind: "model";
      asset: number;
      hidden: string[];
      overrides: { name: string; path: string; value: number }[];
      renderers: { name: string; materials: Slots }[];
      single: Slots;
    };

/** commands.rs の SceneHeaderDto */
interface SceneHeader {
  nodes: { parent: number; bone: string | null; t: number[]; shape: Shape | null }[];
  assets: {
    format: ModelFormat;
    offset: number;
    length: number;
    useFileScale: boolean;
    globalScale: number;
    materials: { name: string; material: number }[];
  }[];
  materials: {
    color: number[];
    texture: number | null;
    tiling: number[];
    alpha: "opaque" | "cutout" | "blend";
    cutoff: number;
    side: "front" | "back" | "double";
  }[];
  textures: { mime: string; offset: number; length: number }[];
  missing: number;
  missingTextures: number;
}

/** 読んだモデル。scale は Unity の単位（m）に直す倍率。byName はモデルの中の材質の名前 → 材質 */
interface Template {
  object: Object3D;
  scale: number;
  byName: Map<string, Material>;
}

const sanitize = (name: string) => PropertyBinding.sanitizeNodeName(name);

/** Unity の位置・向き・大きさを当てる */
function applyUnity(o: Object3D, t: number[]) {
  o.position.set(-t[0], t[1], t[2]);
  o.quaternion.set(t[3], -t[4], -t[5], t[6]).normalize();
  o.scale.set(t[7], t[8], t[9]);
}

/** モデルの中のオブジェクトへの上書き（`m_LocalScale.x` など）。位置はモデルの単位に戻す */
function applyOverride(o: Object3D, path: string, value: number, scale: number) {
  const [field, axis] = path.split(".");
  const i = ["x", "y", "z", "w"].indexOf(axis);
  if (i < 0) return;
  const flip = i === 0 ? -1 : 1;
  if (field === "m_LocalPosition" && i < 3) o.position.setComponent(i, (flip * value) / scale);
  else if (field === "m_LocalScale" && i < 3) o.scale.setComponent(i, value);
  else if (field === "m_LocalRotation") {
    const q = o.quaternion;
    if (i === 0) q.x = value;
    else if (i === 1) q.y = -value;
    else if (i === 2) q.z = -value;
    else q.w = value;
  }
}

/** Unity の基本の形（大きさは Unity と同じ） */
function builtinGeometry(name: string): BufferGeometry | null {
  switch (name) {
    case "cube":
      return new BoxGeometry(1, 1, 1);
    case "sphere":
      return new SphereGeometry(0.5, 32, 16);
    case "cylinder":
      return new CylinderGeometry(0.5, 0.5, 2, 32);
    case "capsule":
      return new CapsuleGeometry(0.5, 1, 8, 16);
    case "plane":
      return new PlaneGeometry(10, 10).rotateX(-Math.PI / 2);
    case "quad":
      // Unity の Quad は -Z を向く（three.js の平面は +Z）
      return new PlaneGeometry(1, 1).rotateY(Math.PI);
    default:
      return null;
  }
}

function meshesOf(root: Object3D): Mesh[] {
  const all: Mesh[] = [];
  root.traverse((o) => {
    if ((o as Mesh).isMesh) all.push(o as Mesh);
  });
  return all;
}

/** モデルの中のメッシュを、名前の候補の順に探す。見つからず、メッシュが1つだけならそれ */
function findMesh(root: Object3D, names: string[]): Mesh | null {
  for (const n of names) {
    const o = root.getObjectByName(sanitize(n)) as Mesh | undefined;
    if (o?.isMesh) return o;
  }
  const all = meshesOf(root);
  return all.length === 1 ? all[0] : null;
}

/** preview_scene のバイト列（見出しの長さ・見出しの JSON・モデルとテクスチャの中身）から組み立てる */
export function buildScene(data: ArrayBuffer): Built {
  const length = new DataView(data).getUint32(0, true);
  const header = JSON.parse(new TextDecoder().decode(new Uint8Array(data, 4, length))) as SceneHeader;
  const body = 4 + length;
  let missing = header.missing;

  const owned: { dispose(): void }[] = [];
  const gray = new MeshStandardMaterial({ color: GRAY, roughness: 0.8, metalness: 0, side: DoubleSide });
  owned.push(gray);
  const materials = header.materials.map((m) => {
    // 描く面は .mat のとおり（Unity と左右が逆の座標でも、三角形の向きは変わらない）
    const side = m.side === "double" ? DoubleSide : m.side === "back" ? BackSide : FrontSide;
    const mat = new MeshStandardMaterial({ roughness: 0.8, metalness: 0, side });
    mat.color.setRGB(m.color[0], m.color[1], m.color[2], SRGBColorSpace);
    if (m.alpha === "blend") {
      mat.transparent = true;
      mat.opacity = m.color[3];
      mat.depthWrite = false;
    } else if (m.alpha === "cutout") {
      mat.alphaTest = Math.max(m.cutoff, 0.001);
    }
    owned.push({ dispose: () => disposeMaterial(mat) });
    return mat;
  });
  const material = (i: number | null | undefined) => (i == null ? undefined : materials[i]);
  /** 両面を描く材質（テクスチャは元の材質と同じものを、読めたときに付ける） */
  const doubles = new Map<MeshStandardMaterial, MeshStandardMaterial>();
  const doubleSided = (m: MeshStandardMaterial) => {
    if (m.side === DoubleSide) return m;
    let d = doubles.get(m);
    if (!d) {
      d = m.clone();
      d.side = DoubleSide;
      doubles.set(m, d);
      owned.push(d);
    }
    return d;
  };

  const templates = new Map<number, Template | null>();
  const template = (i: number): Template | null => {
    if (templates.has(i)) return templates.get(i) ?? null;
    const a = header.assets[i];
    let t: Template | null = null;
    try {
      const object = parseModel(a.format, data.slice(body + a.offset, body + a.offset + a.length));
      // fbx の単位（UnitScaleFactor は 1 単位が何 cm か）を m に直す
      const unit = a.format === "fbx" && a.useFileScale ? (Number(object.userData.unitScaleFactor) || 1) / 100 : 1;
      const byName = new Map<string, Material>();
      for (const n of a.materials) {
        const m = material(n.material);
        if (m) byName.set(n.name, m);
      }
      t = { object, scale: unit * (a.globalScale || 1), byName };
      for (const m of meshesOf(object)) {
        owned.push(m.geometry);
        for (const mat of [m.material].flat()) owned.push({ dispose: () => disposeMaterial(mat) });
      }
    } catch {
      t = null;
    }
    templates.set(i, t);
    return t;
  };

  /**
   * メッシュの材質を決める。スロットごとに、指定（slots）・モデルの中の材質と同じ名前の .mat・灰色の順。
   * `original` は読んだモデルでの材質（名前を引くため）
   */
  const paint = (mesh: Mesh, original: Material | Material[], slots: Slots, byName?: Map<string, Material>) => {
    const list = [original].flat();
    const chosen = list.map((m, k) => material(slots[k]) ?? byName?.get(m.name) ?? gray);
    mesh.material = Array.isArray(original) ? chosen : chosen[0];
  };

  const root = new Group();
  // 出したオブジェクトと、そこに置いたモデル（中のオブジェクトの下に子を付けるため）
  const placed: (Object3D | null)[] = [];
  const models: ({ object: Object3D; scale: number } | null)[] = [];
  for (const n of header.nodes) {
    let parent: Object3D | null = n.parent < 0 ? root : (placed[n.parent] ?? null);
    const model = n.parent < 0 ? null : models[n.parent];
    if (parent && n.bone !== null && model) {
      const bone = model.object.getObjectByName(sanitize(n.bone));
      if (bone) {
        // モデルの中は単位を直す前の大きさなので、子は元に戻す
        const fix = new Group();
        fix.scale.setScalar(1 / model.scale);
        bone.add(fix);
        parent = fix;
      }
    }
    if (!parent) {
      placed.push(null);
      models.push(null);
      continue;
    }
    const node = new Group();
    applyUnity(node, n.t);
    parent.add(node);
    placed.push(node);
    let here: { object: Object3D; scale: number } | null = null;
    const s = n.shape;
    if (s?.kind === "builtin") {
      const g = builtinGeometry(s.name);
      if (g) {
        owned.push(g);
        const m = material(s.materials[0]) ?? gray;
        // 板（Quad・Plane）は裏から見ても消えないよう、両面を描く
        node.add(new Mesh(g, s.name === "quad" || s.name === "plane" ? doubleSided(m) : m));
      }
    } else if (s?.kind === "mesh") {
      const t = template(s.asset);
      const src = t && findMesh(t.object, s.names);
      if (t && src) {
        const mesh = new Mesh(src.geometry);
        paint(mesh, src.material, s.materials, t.byName);
        mesh.scale.setScalar(t.scale);
        node.add(mesh);
      } else missing++;
    } else if (s?.kind === "model") {
      const t = template(s.asset);
      if (t) {
        const holder = new Group();
        holder.scale.setScalar(t.scale);
        const object = cloneWithBones(t.object);
        holder.add(object);
        node.add(holder);
        const meshes = meshesOf(object);
        for (const mesh of meshes) {
          const slots =
            s.renderers.find((r) => sanitize(r.name) === mesh.name)?.materials ??
            (meshes.length === 1 ? s.single : []);
          paint(mesh, mesh.material, slots, t.byName);
        }
        for (const name of s.hidden) {
          const o = object.getObjectByName(sanitize(name));
          if (o) o.visible = false;
        }
        const touched = new Set<Object3D>();
        for (const o of s.overrides) {
          const target = object.getObjectByName(sanitize(o.name));
          if (!target) continue;
          applyOverride(target, o.path, o.value, t.scale);
          touched.add(target);
        }
        for (const o of touched) o.quaternion.normalize();
        here = { object, scale: t.scale };
      } else missing++;
    }
    models.push(here);
  }

  let stopped = false;
  const bitmaps: ImageBitmap[] = [];
  /** テクスチャを1つずつ読み、使う材質に付ける。読めないものは飛ばす */
  const start = (redraw: () => void) => {
    header.textures.forEach((t, i) => {
      const users = header.materials.flatMap((m, k) => (m.texture === i ? [{ m, mat: materials[k] }] : []));
      if (users.length === 0) return;
      const bytes = new Uint8Array(data, body + t.offset, t.length);
      createImageBitmap(new Blob([bytes], { type: t.mime }), { imageOrientation: "flipY" })
        .then((bitmap) => {
          if (stopped) {
            bitmap.close();
            return;
          }
          bitmaps.push(bitmap);
          for (const { m, mat } of users) {
            const tex = new Texture(bitmap);
            tex.colorSpace = SRGBColorSpace;
            tex.flipY = false;
            tex.wrapS = tex.wrapT = RepeatWrapping;
            tex.repeat.set(m.tiling[0], m.tiling[1]);
            tex.offset.set(m.tiling[2], m.tiling[3]);
            tex.needsUpdate = true;
            for (const target of [mat, doubles.get(mat)]) {
              if (!target) continue;
              target.map = tex;
              target.needsUpdate = true;
            }
          }
          redraw();
        })
        .catch(() => {});
    });
  };

  return {
    object: root,
    missing,
    missingTextures: header.missingTextures,
    start,
    dispose: () => {
      stopped = true;
      for (const o of owned) o.dispose();
      for (const b of bitmaps) b.close();
    },
  };
}
