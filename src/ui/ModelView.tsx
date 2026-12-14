// 3D を描く。fbx・obj は1つのファイルを、シーン・Prefab は組み立てたもの（scene3d.ts）を描く。
// three.js ごと、3D を初めて見せるときにだけ読み込む（PreviewPane の lazy）。
// 形だけを灰色で描き、テクスチャは読みに行かない（パッケージの外のファイルを指すことが多く、読めても色が合わないため）。
// 視点（回す・寄る）は、この中だけの一時的な表示の状態として持つ。描けたか・描けなかったかは親へ上げる。
import { useEffect, useRef } from "react";
import {
  Box3,
  DirectionalLight,
  DoubleSide,
  HemisphereLight,
  type Material,
  type Mesh,
  MeshStandardMaterial,
  type Object3D,
  PerspectiveCamera,
  Scene,
  type SkinnedMesh,
  Vector3,
  WebGLRenderer,
} from "three";
import { OrbitControls } from "three/addons/controls/OrbitControls.js";
import type { Event } from "../app/machine";
import type { ModelFormat, ModelStats } from "../app/types";
import { type Built, buildScene, disposeMaterial, parseModel } from "./scene3d";

/** fbx・obj のファイル、または preview_scene がまとめたシーン・Prefab */
export type ModelSource = ModelFormat | "scene";

function build(format: ModelSource, data: ArrayBuffer): Built {
  if (format === "scene") return buildScene(data);
  return { object: parseModel(format, data), missing: 0, dispose: () => {} };
}

export default function ModelView({
  id,
  format,
  data,
  onEvent,
}: {
  id: number;
  format: ModelSource;
  data: ArrayBuffer;
  onEvent: (e: Event) => void;
}) {
  const hostRef = useRef<HTMLDivElement>(null);
  const onEventRef = useRef(onEvent);
  onEventRef.current = onEvent;

  useEffect(() => {
    const host = hostRef.current;
    if (!host) return;
    const canvas = document.createElement("canvas");
    host.appendChild(canvas);
    let cleanup = () => {};
    let stopped = false;
    // 「描いています」を一度出してから読む（大きいモデルは読むのに時間がかかり、その間は画面が止まるため）
    let frame = requestAnimationFrame(() => {
      frame = requestAnimationFrame(() => {
        if (stopped) return;
        try {
          cleanup = show(host, canvas, build(format, data), (stats) =>
            onEventRef.current({ type: "previewModelReady", id, stats }),
          );
        } catch {
          onEventRef.current({ type: "previewModelFailed", id });
        }
      });
    });
    return () => {
      stopped = true;
      cancelAnimationFrame(frame);
      cleanup();
      canvas.remove();
    };
  }, [id, format, data]);

  return <div className="model" ref={hostRef} />;
}

/** 見えているメッシュ全体を囲む箱（スキンのメッシュは、骨で動かしたあとの形で） */
function visibleBounds(object: Object3D): Box3 {
  const box = new Box3();
  const part = new Box3();
  object.traverseVisible((o) => {
    const mesh = o as Mesh;
    if (!mesh.isMesh) return;
    const skinned = o as SkinnedMesh;
    if (skinned.isSkinnedMesh) {
      skinned.computeBoundingBox();
      if (!skinned.boundingBox) return;
      part.copy(skinned.boundingBox);
    } else {
      if (!mesh.geometry.boundingBox) mesh.geometry.computeBoundingBox();
      if (!mesh.geometry.boundingBox) return;
      part.copy(mesh.geometry.boundingBox);
    }
    box.union(part.applyMatrix4(mesh.matrixWorld));
  });
  return box;
}

/** 描き、片付ける関数を返す。読めなければ例外 */
function show(
  host: HTMLElement,
  canvas: HTMLCanvasElement,
  built: Built,
  ready: (stats: ModelStats) => void,
): () => void {
  const { object } = built;

  // 材質はすべて灰色の1つに置き換える。法線が無ければ作る
  const material = new MeshStandardMaterial({ color: 0xc3c8d0, roughness: 0.8, metalness: 0, side: DoubleSide });
  const old = new Set<Material>();
  object.traverse((o) => {
    const mesh = o as Mesh;
    if (!mesh.isMesh) return;
    for (const m of [mesh.material].flat()) if (m !== material) old.add(m);
    mesh.material = material;
    const g = mesh.geometry;
    if (!g.getAttribute("normal")) g.computeVertexNormals();
  });
  for (const m of old) disposeMaterial(m);

  const scene = new Scene();
  scene.add(object);
  object.updateMatrixWorld(true);
  object.traverse((o) => {
    const s = o as SkinnedMesh;
    if (s.isSkinnedMesh) s.skeleton.update();
  });
  // 数えるのは見えているものだけ（隠したオブジェクトは除く）
  let meshes = 0;
  let triangles = 0;
  object.traverseVisible((o) => {
    const mesh = o as Mesh;
    if (!mesh.isMesh) return;
    meshes++;
    const g = mesh.geometry;
    const count = g.index ? g.index.count : (g.getAttribute("position")?.count ?? 0);
    triangles += Math.floor(count / 3);
  });

  // 全体が収まる位置から、少し斜め上・正面寄りに見る
  const bounds = visibleBounds(object);
  if (bounds.isEmpty()) bounds.set(new Vector3(-1, -1, -1), new Vector3(1, 1, 1));
  const center = bounds.getCenter(new Vector3());
  const radius = Math.max(bounds.getSize(new Vector3()).length() / 2, 1e-3);
  const camera = new PerspectiveCamera(35, 1, radius / 100, radius * 100);
  // 光はカメラに付ける（どこから見ても、見ている側が明るい）
  const light = new DirectionalLight(0xffffff, 2.2);
  light.position.set(1, 2, 3);
  camera.add(light);
  scene.add(camera, new HemisphereLight(0xffffff, 0x777777, 1.4));

  const renderer = new WebGLRenderer({ canvas, antialias: true });
  renderer.setPixelRatio(window.devicePixelRatio);
  renderer.setClearColor(0xf3f3f3);
  const render = () => renderer.render(scene, camera);

  const controls = new OrbitControls(camera, canvas);
  controls.addEventListener("change", render);
  // 縦と横の狭いほうの画角で、全体を包む球が収まる距離（少し余白を足す）
  const home = () => {
    const half = (camera.fov * Math.PI) / 360;
    const narrow = Math.min(half, Math.atan(Math.tan(half) * camera.aspect));
    const distance = (radius / Math.sin(narrow)) * 1.05;
    camera.position.copy(center).add(new Vector3(0.5, 0.35, 1).normalize().multiplyScalar(distance));
    controls.target.copy(center);
    controls.update();
  };
  const fit = () => {
    const w = host.clientWidth;
    const h = host.clientHeight;
    if (w === 0 || h === 0) return;
    renderer.setSize(w, h, false);
    camera.aspect = w / h;
    camera.updateProjectionMatrix();
    render();
  };
  const resize = new ResizeObserver(fit);
  resize.observe(host);
  canvas.addEventListener("dblclick", home);
  fit();
  home();
  ready({ meshes, triangles, missing: built.missing });

  return () => {
    resize.disconnect();
    canvas.removeEventListener("dblclick", home);
    controls.dispose();
    object.traverse((o) => {
      const mesh = o as Mesh;
      if (mesh.isMesh) mesh.geometry.dispose();
    });
    built.dispose();
    material.dispose();
    renderer.dispose();
    renderer.forceContextLoss();
  };
}
