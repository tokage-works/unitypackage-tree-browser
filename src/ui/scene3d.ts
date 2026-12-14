// 3D の形を作る。fbx・obj は1つのファイルを、シーン・Prefab は Rust（commands.rs の preview_scene）がまとめたものを組み立てる。
// ModelView と一緒に、3D を初めて見せるときにだけ読み込む。
//
// Unity は左手系、three.js は右手系なので、Unity の位置・向きは x を反転して当てる
// （fbx の頂点は、Unity が取り込むときに x を反転するので、ファイルのまま使えば合う）。
import {
  BoxGeometry,
  type BufferGeometry,
  CapsuleGeometry,
  CylinderGeometry,
  Group,
  LoadingManager,
  type Material,
  Mesh,
  type Object3D,
  PlaneGeometry,
  PropertyBinding,
  SphereGeometry,
  type Texture,
} from "three";
import { FBXLoader } from "three/addons/loaders/FBXLoader.js";
import { OBJLoader } from "three/addons/loaders/OBJLoader.js";
import { clone as cloneWithBones } from "three/addons/utils/SkeletonUtils.js";
import type { ModelFormat } from "../app/types";

/** テクスチャの代わりに読ませる、透明な 1×1 の png */
const BLANK =
  "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=";

export interface Built {
  object: Object3D;
  /** パッケージに無いなどで、出せなかった形の数 */
  missing: number;
  /** 描いた物の外に持っていたもの（読んだモデルの元など）を片付ける */
  dispose: () => void;
}

export function parseModel(format: ModelFormat, data: ArrayBuffer): Object3D {
  const manager = new LoadingManager();
  // モデルが指すテクスチャ（外のファイル・埋め込み）は、どれも読みに行かない
  manager.setURLModifier(() => BLANK);
  return format === "fbx"
    ? new FBXLoader(manager).parse(data, "")
    : new OBJLoader(manager).parse(new TextDecoder().decode(data));
}

export function disposeMaterial(m: Material) {
  for (const v of Object.values(m)) {
    if (v && typeof v === "object" && (v as Texture).isTexture) (v as Texture).dispose();
  }
  m.dispose();
}

type Shape =
  | { kind: "builtin"; name: string }
  | { kind: "mesh"; asset: number; names: string[] }
  | {
      kind: "model";
      asset: number;
      hidden: string[];
      overrides: { name: string; path: string; value: number }[];
    };

/** commands.rs の SceneHeaderDto */
interface SceneHeader {
  nodes: { parent: number; bone: string | null; t: number[]; shape: Shape | null }[];
  assets: { format: ModelFormat; offset: number; length: number; useFileScale: boolean; globalScale: number }[];
  missing: number;
}

/** 読んだモデル。scale は Unity の単位（m）に直す倍率 */
interface Template {
  object: Object3D;
  scale: number;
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
      return new PlaneGeometry(1, 1);
    default:
      return null;
  }
}

/** モデルの中のメッシュを、名前の候補の順に探す。見つからず、メッシュが1つだけならそれ */
function findMesh(root: Object3D, names: string[]): Mesh | null {
  for (const n of names) {
    const o = root.getObjectByName(sanitize(n)) as Mesh | undefined;
    if (o?.isMesh) return o;
  }
  const all: Mesh[] = [];
  root.traverse((o) => {
    if ((o as Mesh).isMesh) all.push(o as Mesh);
  });
  return all.length === 1 ? all[0] : null;
}

/** preview_scene のバイト列（見出しの長さ・見出しの JSON・モデルの中身）から組み立てる */
export function buildScene(data: ArrayBuffer): Built {
  const length = new DataView(data).getUint32(0, true);
  const header = JSON.parse(new TextDecoder().decode(new Uint8Array(data, 4, length))) as SceneHeader;
  const body = 4 + length;
  let missing = header.missing;

  const owned: { dispose(): void }[] = [];
  const templates = new Map<number, Template | null>();
  const template = (i: number): Template | null => {
    if (templates.has(i)) return templates.get(i) ?? null;
    const a = header.assets[i];
    let t: Template | null = null;
    try {
      const object = parseModel(a.format, data.slice(body + a.offset, body + a.offset + a.length));
      // fbx の単位（UnitScaleFactor は 1 単位が何 cm か）を m に直す
      const unit = a.format === "fbx" && a.useFileScale ? (Number(object.userData.unitScaleFactor) || 1) / 100 : 1;
      t = { object, scale: unit * (a.globalScale || 1) };
      object.traverse((o) => {
        const m = o as Mesh;
        if (!m.isMesh) return;
        owned.push(m.geometry);
        for (const mat of [m.material].flat()) owned.push({ dispose: () => disposeMaterial(mat) });
      });
    } catch {
      t = null;
    }
    templates.set(i, t);
    return t;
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
        node.add(new Mesh(g));
      }
    } else if (s?.kind === "mesh") {
      const t = template(s.asset);
      const src = t && findMesh(t.object, s.names);
      if (t && src) {
        const mesh = new Mesh(src.geometry);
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
  return {
    object: root,
    missing,
    dispose: () => {
      for (const o of owned) o.dispose();
    },
  };
}
