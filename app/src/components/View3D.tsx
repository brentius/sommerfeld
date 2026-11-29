// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

// The 3D view: wires drawn segment by segment, named points, a ground grid,
// orbit/pan/zoom, and front, side and top views. Coordinates are the core's
// SI metres; z is up, as in the design file.

import { useEffect, useMemo, useRef, useState } from "react";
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

type Colors = { wire: string; selected: string; point: string; grid: string };

/** The view's colours, from the CSS theme variables, updated when the OS theme changes. */
function useThemeColors(): Colors {
  const read = (): Colors => {
    const s = getComputedStyle(document.documentElement);
    const v = (name: string, fallback: string) => s.getPropertyValue(name).trim() || fallback;
    return { wire: v("--wire", "#4fb3ff"), selected: v("--wire-selected", "#ffb347"), point: v("--point", "#ff7eb6"), grid: v("--grid", "#444") };
  };
  const [colors, setColors] = useState(read);
  useEffect(() => {
    const m = window.matchMedia("(prefers-color-scheme: dark)");
    const on = () => setColors(read());
    m.addEventListener("change", on);
    return () => m.removeEventListener("change", on);
  }, []);
  return colors;
}

/**
 * Points the camera at the model. It moves only when the view button changes
 * or a refit is asked for (a new design, the Fit button), never on an edit, so
 * dragging a slider doesn't throw away the user's orbit.
 */
function CameraRig({ view, center, size, fit }: { view: ViewName; center: THREE.Vector3; size: number; fit: number }) {
  const { camera, invalidate } = useThree();
  const controls = useRef<any>(null);
  const frame = useRef({ center, size });
  frame.current = { center, size };
  useEffect(() => {
    const { center, size } = frame.current;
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
    invalidate();
  }, [view, fit, camera, invalidate]);
  return <OrbitControls ref={controls} makeDefault enableDamping={false} />;
}

export function View3D() {
  const { project, selection, select } = useStore();
  const [view, setView] = useState<ViewName>("3d");
  const [fit, setFit] = useState(0);
  const colors = useThemeColors();
  const segs = project?.segments ?? [];
  const { center, size } = useMemo(() => bounds(segs), [project?.segments]);
  // Refit when another design is opened, or the first geometry appears.
  const hasGeometry = segs.length > 0;
  useEffect(() => setFit((n) => n + 1), [project?.path, hasGeometry]);
  const selectedIndex = selection?.kind === "element" ? project?.elements.findIndex((e) => e.id === selection.id) : -1;

  return (
    <div className="view3d" aria-label="3D view">
      <div className="view-buttons">
        {(["3d", "front", "side", "top"] as ViewName[]).map((v) => (
          <button key={v} className={view === v ? "active" : ""} onClick={() => setView(v)}>
            {v === "3d" ? "3D" : v[0].toUpperCase() + v.slice(1)}
          </button>
        ))}
        <button onClick={() => setFit((n) => n + 1)} title="Fit the model in the view">
          Fit
        </button>
      </div>
      <Canvas camera={{ fov: 40 }} onPointerMissed={() => select(null)} frameloop="demand">
        <ambientLight intensity={0.6} />
        <directionalLight position={[1, -1, 2]} intensity={1.2} />
        <CameraRig view={view} center={center} size={size} fit={fit} />
        <gridHelper key={colors.grid} args={[size * 2, 20, colors.grid, colors.grid]} rotation={[Math.PI / 2, 0, 0]} position={[center.x, center.y, 0]} />
        <axesHelper args={[size * 0.15]} />
        {segs.map((s, i) => (
          <Segment
            key={i}
            s={s}
            scale={size}
            color={s.element === selectedIndex ? colors.selected : colors.wire}
            onPick={() => {
              const e = project?.elements[s.element];
              if (e) select({ kind: "element", id: e.id });
            }}
          />
        ))}
        {project?.points.map((p) => (
          <mesh key={p.name} position={p.position as [number, number, number]}>
            <sphereGeometry args={[size / 120, 12, 12]} />
            <meshStandardMaterial color={colors.point} />
          </mesh>
        ))}
      </Canvas>
      {project && !project.resolved && (
        <div className="overlay-note">
          {project.stale ? "The design has errors: showing the last version that worked." : "The design has errors, so there is nothing to show yet."}
        </div>
      )}
    </div>
  );
}
