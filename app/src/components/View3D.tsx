// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

// The 3D view: wires drawn segment by segment, named points, a ground grid,
// orbit/pan/zoom, and front, side and top views. Coordinates are the core's
// SI metres; z is up, as in the design file.
//
// The selected wire's ends and the named points can be dragged (spec
// section 9.2). The drag moves in the plane facing the camera, snaps to
// named points and wire ends nearby, else to the grid; Alt turns snapping
// off and Shift snaps to whole grid cells. On release the core works out
// which numbers or parameters in the file to change (section 3.4).

import { useEffect, useMemo, useRef, useState } from "react";
import { Canvas, useThree, type ThreeEvent } from "@react-three/fiber";
import { Line, OrbitControls } from "@react-three/drei";
import * as THREE from "three";
import { useStore } from "../store";
import type { Project } from "../store";
import type { DragHandle } from "../bindings";
import { gridStep, unitFactor } from "../util";

type SegmentView = Project["segments"][number];
type V3 = [number, number, number];

type ViewName = "3d" | "front" | "side" | "top";

function bounds(segs: SegmentView[], points: Project["points"]) {
  const box = new THREE.Box3();
  for (const s of segs) {
    box.expandByPoint(new THREE.Vector3(...s.start));
    box.expandByPoint(new THREE.Vector3(...s.end));
  }
  for (const p of points) box.expandByPoint(new THREE.Vector3(...p.position));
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

type Colors = { wire: string; selected: string; point: string; grid: string; handle: string };

/** The view's colours, from the CSS theme variables, updated when the OS theme changes. */
function useThemeColors(): Colors {
  const read = (): Colors => {
    const s = getComputedStyle(document.documentElement);
    const v = (name: string, fallback: string) => s.getPropertyValue(name).trim() || fallback;
    return {
      wire: v("--wire", "#4fb3ff"),
      selected: v("--wire-selected", "#ffb347"),
      point: v("--point", "#ff7eb6"),
      grid: v("--grid", "#444"),
      handle: v("--text", "#ffffff"),
    };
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

/** A place a drag can snap to: a named point (connected by name) or another wire's end. */
type Anchor = { at: V3; point?: string };

type Drag = { handle: DragHandle; from: V3; fixed?: V3; to: V3; snap?: string; plane: THREE.Plane };

/** A draggable sphere: a wire end or a named point. */
function Handle({
  at,
  handle,
  fixed,
  radius,
  color,
  anchors,
  step,
  onDrag,
  onDrop,
}: {
  at: V3;
  handle: DragHandle;
  fixed?: V3;
  radius: number;
  color: string;
  anchors: Anchor[];
  step: number;
  onDrag: (d: Drag | null) => void;
  onDrop: (d: Drag) => void;
}) {
  const { camera, controls, size, invalidate } = useThree() as any;
  const drag = useRef<Drag | null>(null);
  const [hover, setHover] = useState(false);

  const place = (e: ThreeEvent<PointerEvent>): Drag | null => {
    const d = drag.current;
    if (!d) return null;
    const hit = new THREE.Vector3();
    if (!e.ray.intersectPlane(d.plane, hit)) return d;
    let to: V3 = [hit.x, hit.y, hit.z];
    let snap: string | undefined;
    if (!e.altKey) {
      // Anchors within 10 px on screen win over the grid.
      const screen = (p: V3) => {
        const v = new THREE.Vector3(...p).project(camera);
        return [((v.x + 1) / 2) * size.width, ((1 - v.y) / 2) * size.height];
      };
      const [px, py] = screen(to);
      let best = 10;
      let found: Anchor | undefined;
      for (const a of anchors) {
        const [ax, ay] = screen(a.at);
        const dpx = Math.hypot(ax - px, ay - py);
        if (dpx < best) (best = dpx), (found = a);
      }
      if (found) (to = [...found.at] as V3), (snap = found.point);
      else {
        const g = e.shiftKey ? step * 10 : step;
        to = to.map((x) => Math.round(x / g) * g) as V3;
      }
    }
    return { ...d, to, snap };
  };

  return (
    <mesh
      position={at}
      onPointerOver={(e) => (e.stopPropagation(), setHover(true))}
      onPointerOut={() => setHover(false)}
      onPointerDown={(e) => {
        e.stopPropagation();
        (e.target as Element).setPointerCapture(e.pointerId);
        if (controls) controls.enabled = false;
        const normal = new THREE.Vector3();
        camera.getWorldDirection(normal);
        const plane = new THREE.Plane().setFromNormalAndCoplanarPoint(normal, new THREE.Vector3(...at));
        drag.current = { handle, from: at, fixed, to: at, plane };
        onDrag(drag.current);
      }}
      onPointerMove={(e) => {
        if (!drag.current) return;
        e.stopPropagation();
        drag.current = place(e);
        onDrag(drag.current);
        invalidate();
      }}
      onPointerUp={(e) => {
        const d = drag.current;
        drag.current = null;
        (e.target as Element).releasePointerCapture?.(e.pointerId);
        if (controls) controls.enabled = true;
        onDrag(null);
        // A click without movement just selects.
        if (d && d.to.some((x, i) => Math.abs(x - d.from[i]) > 1e-12)) onDrop(d);
      }}
    >
      <sphereGeometry args={[hover ? radius * 1.4 : radius, 16, 16]} />
      <meshStandardMaterial color={color} />
    </mesh>
  );
}

export function View3D() {
  const { project, selection, select, actions } = useStore();
  const [view, setView] = useState<ViewName>("3d");
  const [fit, setFit] = useState(0);
  const [drag, setDrag] = useState<Drag | null>(null);
  const colors = useThemeColors();
  const segs = project?.segments ?? [];
  const points = project?.points ?? [];
  const { center, size } = useMemo(() => bounds(segs, points), [project?.segments, project?.points]);
  // Refit when another design is opened, or the first geometry appears.
  const hasGeometry = segs.length > 0;
  useEffect(() => setFit((n) => n + 1), [project?.path, hasGeometry]);

  const units = project?.units ?? "m";
  // The grid: a round number of design units, about a tenth of the model; drags snap to a tenth of a cell.
  const cell = gridStep(size / 10, unitFactor(units));
  const gridCenter: V3 = [Math.round(center.x / cell) * cell, Math.round(center.y / cell) * cell, 0];
  const selectedIndex = selection?.kind === "element" ? (project?.elements.findIndex((e) => e.id === selection.id) ?? -1) : -1;
  const selected = selectedIndex >= 0 ? project?.elements[selectedIndex] : undefined;
  const editable = project?.resolved && !project.stale;

  // Where a drag can snap: named points, and the ends of every wire.
  const anchors: Anchor[] = useMemo(() => {
    const a: Anchor[] = points.map((p) => ({ at: p.position as V3, point: p.name }));
    for (const e of project?.elements ?? []) for (const end of e.ends ?? []) a.push({ at: end as V3 });
    return a;
  }, [project?.points, project?.elements]);
  const without = (p: V3) => anchors.filter((a) => a.at.some((x, i) => Math.abs(x - p[i]) > 1e-12));
  const handleR = size / 90;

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
        <gridHelper key={`${colors.grid}${cell}`} args={[cell * 20, 20, colors.grid, colors.grid]} rotation={[Math.PI / 2, 0, 0]} position={gridCenter} />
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
        {points.map((p) =>
          editable ? (
            <Handle
              key={p.name}
              at={p.position as V3}
              handle={{ kind: "point", name: p.name }}
              radius={size / 120}
              color={colors.point}
              anchors={without(p.position as V3).filter((a) => a.point !== p.name)}
              step={cell / 10}
              onDrag={setDrag}
              onDrop={(d) => actions.drag(d.handle, d.to, null)}
            />
          ) : (
            <mesh key={p.name} position={p.position as V3}>
              <sphereGeometry args={[size / 120, 12, 12]} />
              <meshStandardMaterial color={colors.point} />
            </mesh>
          ),
        )}
        {editable &&
          selected?.ends &&
          selected.ends.map((at, k) => (
            <Handle
              key={`${selected.id}:${k}`}
              at={at as V3}
              fixed={selected.ends![1 - k] as V3}
              handle={{ kind: "end", element: selected.id, end: k }}
              radius={handleR}
              color={colors.handle}
              anchors={without(at as V3)}
              step={cell / 10}
              onDrag={setDrag}
              onDrop={(d) => actions.drag(d.handle, d.to, d.snap ?? null)}
            />
          ))}
        {drag && drag.to !== drag.from && (
          <>
            {drag.fixed && <Line points={[drag.fixed, drag.to]} color={colors.selected} dashed dashSize={size / 60} gapSize={size / 90} lineWidth={2} />}
            <mesh position={drag.to}>
              <sphereGeometry args={[handleR * 1.2, 16, 16]} />
              <meshStandardMaterial color={colors.selected} transparent opacity={0.7} />
            </mesh>
          </>
        )}
      </Canvas>
      {drag && (
        <div className="overlay-note mono">
          {drag.to.map((x) => (x / unitFactor(units)).toFixed(Math.max(0, 3 - Math.floor(Math.log10(size / unitFactor(units)))))).join(", ")} {units}
          {drag.snap ? ` → @${drag.snap}` : ""}
        </div>
      )}
      {!drag && project && !project.resolved && (
        <div className="overlay-note">
          {project.stale ? "The design has errors: showing the last version that worked." : "The design has errors, so there is nothing to show yet."}
        </div>
      )}
      {!drag && editable && selected?.ends && (
        <div className="overlay-hint muted">Drag an end to move it · Alt: no snapping · Shift: whole grid cells</div>
      )}
    </div>
  );
}
