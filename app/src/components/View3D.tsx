// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

// The 3D view: wires drawn segment by segment, named points, a ground grid,
// orbit/pan/zoom, and front, side and top views. Coordinates are the core's
// SI metres; z is up, as in the design file.

import { useMemo, useRef, useState } from "react";
import { Canvas, useThree } from "@react-three/fiber";
import { OrbitControls } from "@react-three/drei";
import * as THREE from "three";
import { useStore } from "../store";
import type { Project } from "../store";

type SegmentView = Project["segments"][number];

type ViewName = "3d" | "front" | "side" | "top";

function bounds(segs: SegmentView[]) {
  const box = new THREE.Box3();
  for (const s of segs) {
    box.expandByPoint(new THREE.Vector3(...s.start));
    box.expandByPoint(new THREE.Vector3(...s.end));
  }
  if (box.isEmpty()) box.set(new THREE.Vector3(-0.5, -0.5, -0.5), new THREE.Vector3(0.5, 0.5, 0.5));
  const center = box.getCenter(new THREE.Vector3());
  const size = Math.max(box.getSize(new THREE.Vector3()).length(), 1e-3);
  return { center, size };
}

function Segment({ s, color, onPick, scale }: { s: SegmentView; color: string; onPick: () => void; scale: number }) {
  const { position, quaternion, len } = useMemo(() => {
    const a = new THREE.Vector3(...s.start);
    const b = new THREE.Vector3(...s.end);
    const d = new THREE.Vector3().subVectors(b, a);
    const q = new THREE.Quaternion().setFromUnitVectors(new THREE.Vector3(0, 1, 0), d.clone().normalize());
    return { position: a.add(b).multiplyScalar(0.5), quaternion: q, len: d.length() };
  }, [s]);
  // Thin wires are drawn at least ~1/300 of the model size, so they stay visible.
  const r = Math.max(s.radius, scale / 300);
  return (
    <mesh position={position} quaternion={quaternion} onClick={(e) => (e.stopPropagation(), onPick())}>
      <cylinderGeometry args={[r, r, len * 0.97, 8]} />
      <meshStandardMaterial color={color} />
    </mesh>
  );
}

function CameraRig({ view, center, size }: { view: ViewName; center: THREE.Vector3; size: number }) {
  const { camera } = useThree();
  const controls = useRef<any>(null);
  useMemo(() => {
    const d = size * 1.6;
    const dir =
      view === "front" ? new THREE.Vector3(0, -1, 0) : view === "side" ? new THREE.Vector3(1, 0, 0) : view === "top" ? new THREE.Vector3(0, 0, 1) : new THREE.Vector3(1, -1.3, 0.8).normalize();
    camera.up.set(0, view === "top" ? 1 : 0, view === "top" ? 0 : 1);
    camera.position.copy(center.clone().add(dir.multiplyScalar(d)));
    camera.near = size / 1000;
    camera.far = size * 100;
    camera.lookAt(center);
    camera.updateProjectionMatrix();
    controls.current?.target.copy(center);
    controls.current?.update();
  }, [view, center, size, camera]);
  return <OrbitControls ref={controls} makeDefault target={center} enableDamping={false} />;
}

export function View3D() {
  const { project, selection, select } = useStore();
  const [view, setView] = useState<ViewName>("3d");
  const segs = project?.segments ?? [];
  const { center, size } = useMemo(() => bounds(segs), [project?.segments]);
  const selectedIndex = selection?.kind === "element" ? project?.elements.findIndex((e) => e.id === selection.id) : -1;

  return (
    <div className="view3d" aria-label="3D view">
      <div className="view-buttons">
        {(["3d", "front", "side", "top"] as ViewName[]).map((v) => (
          <button key={v} className={view === v ? "active" : ""} onClick={() => setView(v)}>
            {v === "3d" ? "3D" : v[0].toUpperCase() + v.slice(1)}
          </button>
        ))}
      </div>
      <Canvas camera={{ fov: 40 }} onPointerMissed={() => select(null)} frameloop="demand">
        <ambientLight intensity={0.6} />
        <directionalLight position={[1, -1, 2]} intensity={1.2} />
        <CameraRig view={view} center={center} size={size} />
        <gridHelper args={[size * 2, 20, "#777", "#444"]} rotation={[Math.PI / 2, 0, 0]} position={[center.x, center.y, 0]} />
        <axesHelper args={[size * 0.15]} />
        {segs.map((s, i) => (
          <Segment
            key={i}
            s={s}
            scale={size}
            color={s.element === selectedIndex ? "#ffb347" : "#4fb3ff"}
            onPick={() => {
              const e = project?.elements[s.element];
              if (e) select({ kind: "element", id: e.id });
            }}
          />
        ))}
        {project?.points.map((p) => (
          <mesh key={p.name} position={p.position as [number, number, number]}>
            <sphereGeometry args={[size / 120, 12, 12]} />
            <meshStandardMaterial color="#ffffff" />
          </mesh>
        ))}
      </Canvas>
      {!project?.resolved && <div className="overlay-note">The design has errors; the view shows the last valid geometry once it resolves.</div>}
    </div>
  );
}
