// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

// The 3D view: wires drawn segment by segment, named points, a ground grid,
// orbit/pan/zoom, and front, side and top views. Coordinates are the core's
// SI metres; z is up, as in the design file. The canvas stays dark in both
// themes, like an EDA tool's.
//
// Tools (the right-hand toolbar):
// - Select: click to select; the selected wire's ends and every named point
//   can be dragged (spec 9.2). The core decides what in the file changes (3.4).
// - Place wire: click the start, then the end, on the work plane (the ground
//   plane, or the plane facing a front/side view). Esc cancels.
// Both snap to named points and wire ends within 10 px, else to the grid;
// Alt turns snapping off, Shift snaps to whole grid cells.

import { useEffect, useMemo, useRef, useState } from "react";
import { Canvas, useThree, type ThreeEvent } from "@react-three/fiber";
import { Line, OrbitControls } from "@react-three/drei";
import * as THREE from "three";
import { useStore } from "../store";
import type { Project } from "../store";
import type { DragHandle } from "../bindings";
import { gridStep, sig, unitFactor } from "../util";
import { cursorStore, useViewState, workPlane, type V3, type ViewName } from "../viewstate";
import { useResults, type Results } from "../results";

type SegmentView = Project["segments"][number];

/** The canvas palette: dark in both themes, so geometry reads the same everywhere. */
const C = {
  bg: "#0b1622",
  grid: "#1d2c3c",
  gridMajor: "#2a3d52",
  wire: "#4fb3ff",
  selected: "#ffb347",
  point: "#ff7eb6",
  handle: "#ffffff",
  tick: "#9fd3ff",
  preview: "#ffd166",
};

/**
 * The current ramp: one hue (blue), dim to bright, because the canvas is dark
 * (bright = strong). Steps from the reference sequential blue ramp.
 */
const RAMP = ["#0f4a96", "#1b64be", "#257de0", "#519ced", "#84b9f3", "#b6d5f8", "#e6f1fe"];
export function rampColor(t: number): string {
  const x = Math.min(1, Math.max(0, t)) * (RAMP.length - 1);
  const i = Math.min(RAMP.length - 2, Math.floor(x));
  return new THREE.Color(RAMP[i]).lerp(new THREE.Color(RAMP[i + 1]), x - i).getStyle();
}

/** The 3D pattern: a gain surface around the model, radius by gain (30 dB range), coloured by gain. */
function PatternSurface({ r, center, size }: { r: Results; center: THREE.Vector3; size: number }) {
  const geometry = useMemo(() => {
    const p = r.pattern;
    if (!p) return null;
    const nt = p.thetas.length;
    const np = p.phis.length;
    const full = p.phis[np - 1] + (p.phis[1] - p.phis[0]) >= 359.9;
    const floor = p.peak_dbi - 30;
    const pos: number[] = [];
    const col: number[] = [];
    for (let i = 0; i < nt; i++) {
      for (let j = 0; j < np; j++) {
        const g = p.gain_dbi[i * np + j];
        const t = Math.max(0, (g - floor) / 30);
        const rr = size * 0.55 * t;
        const th = (p.thetas[i] * Math.PI) / 180;
        const ph = (p.phis[j] * Math.PI) / 180;
        pos.push(rr * Math.sin(th) * Math.cos(ph), rr * Math.sin(th) * Math.sin(ph), rr * Math.cos(th));
        const c = new THREE.Color(rampColor(t));
        col.push(c.r, c.g, c.b);
      }
    }
    const idx: number[] = [];
    for (let i = 0; i < nt - 1; i++) {
      for (let j = 0; j < (full ? np : np - 1); j++) {
        const a = i * np + j;
        const b = i * np + ((j + 1) % np);
        const c2 = (i + 1) * np + j;
        const d = (i + 1) * np + ((j + 1) % np);
        idx.push(a, c2, b, b, c2, d);
      }
    }
    const geo = new THREE.BufferGeometry();
    geo.setAttribute("position", new THREE.Float32BufferAttribute(pos, 3));
    geo.setAttribute("color", new THREE.Float32BufferAttribute(col, 3));
    geo.setIndex(idx);
    geo.computeVertexNormals();
    return geo;
  }, [r, size]);
  if (!geometry) return null;
  return (
    <mesh geometry={geometry} position={center} raycast={() => null}>
      <meshStandardMaterial vertexColors transparent opacity={0.5} side={THREE.DoubleSide} depthWrite={false} />
    </mesh>
  );
}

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

/**
 * Points the camera at the model. It moves only when the view changes or a
 * refit is asked for (a new design, Zoom to fit), never on an edit, so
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

/** A place a pointer can snap to: a named point (connected by name) or a wire end. */
type Anchor = { at: V3; point?: string };

type Snapper = (raw: V3, e: { altKey: boolean; shiftKey: boolean }) => { at: V3; point?: string };

/** Snapping: anchors within 10 px on screen, else the grid. */
function useSnapper(anchors: Anchor[], step: number): Snapper {
  const { camera, size } = useThree();
  return (raw, e) => {
    if (e.altKey) return { at: raw };
    const screen = (p: V3) => {
      const v = new THREE.Vector3(...p).project(camera);
      return [((v.x + 1) / 2) * size.width, ((1 - v.y) / 2) * size.height];
    };
    const [px, py] = screen(raw);
    let best = 10;
    let found: Anchor | undefined;
    for (const a of anchors) {
      const [ax, ay] = screen(a.at);
      const d = Math.hypot(ax - px, ay - py);
      if (d < best) (best = d), (found = a);
    }
    if (found) return { at: [...found.at] as V3, point: found.point };
    const g = e.shiftKey ? step * 10 : step;
    return { at: raw.map((x) => Math.round(x / g) * g) as V3 };
  };
}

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
  const { camera, controls, invalidate } = useThree() as any;
  const snap = useSnapper(anchors, step);
  const drag = useRef<Drag | null>(null);
  const [hover, setHover] = useState(false);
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
        const d = drag.current;
        if (!d) return;
        e.stopPropagation();
        const hit = new THREE.Vector3();
        if (!e.ray.intersectPlane(d.plane, hit)) return;
        const s = snap([hit.x, hit.y, hit.z], e);
        drag.current = { ...d, to: s.at, snap: s.point };
        cursorStore.set(s.at);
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

/**
 * The work plane: an invisible plane that reads the cursor position for the
 * status bar, takes clicks on empty space (deselect), and places wires.
 */
function WorkPlane({
  view,
  center,
  size,
  anchors,
  step,
  onPlace,
  onEmptyClick,
  placing,
}: {
  view: ViewName;
  center: THREE.Vector3;
  size: number;
  anchors: Anchor[];
  step: number;
  onPlace: (p: { at: V3; point?: string }) => void;
  onEmptyClick: () => void;
  placing: boolean;
}) {
  const snap = useSnapper(anchors, step);
  const { normal } = workPlane(view);
  // The plane through the origin (the ground), or through the model's centre for side views.
  const quaternion = useMemo(
    () => new THREE.Quaternion().setFromUnitVectors(new THREE.Vector3(0, 0, 1), new THREE.Vector3(...normal)),
    [normal[0], normal[1], normal[2]],
  );
  const read = (e: ThreeEvent<PointerEvent | MouseEvent>) => {
    const p = e.point;
    const raw: V3 = [p.x, p.y, p.z];
    // Exactly on the plane.
    normal.forEach((n, i) => n && (raw[i] = 0));
    return placing ? snap(raw, e) : { at: raw };
  };
  return (
    <mesh
      quaternion={quaternion}
      position={[view === "side" ? 0 : center.x, view === "front" ? 0 : center.y, 0]}
      onPointerMove={(e) => cursorStore.set(read(e).at)}
      onPointerOut={() => cursorStore.set(null)}
      onClick={(e) => {
        if (e.delta > 4) return; // an orbit drag, not a click
        if (placing) onPlace(read(e));
        else onEmptyClick();
      }}
    >
      <planeGeometry args={[size * 60, size * 60]} />
      <meshBasicMaterial transparent opacity={0} depthWrite={false} side={THREE.DoubleSide} />
    </mesh>
  );
}

/** Small marks at segment boundaries, so the mesh density is visible. */
function Ticks({ segs, size }: { segs: SegmentView[]; size: number }) {
  const positions = useMemo(() => {
    const a = new Float32Array(segs.length * 3);
    segs.forEach((s, i) => a.set(s.start, i * 3));
    return a;
  }, [segs]);
  return (
    <points>
      <bufferGeometry>
        <bufferAttribute attach="attributes-position" args={[positions, 3]} />
      </bufferGeometry>
      <pointsMaterial color={C.tick} size={Math.max(size / 220, 1e-5)} sizeAttenuation />
    </points>
  );
}

export function View3D() {
  const { project, selection, select, actions } = useStore();
  const vs = useViewState();
  const res = useResults();
  // Currents: the live result while dragging, else the latest full solve. They
  // colour the wires only when they belong to this mesh (not a coarse live one).
  const curRun = res.live ?? (res.current?.mode === "full" && res.current.currents.length ? res.current : res.full);
  const curs = curRun && curRun.currents.length === (project?.segments.length ?? -1) ? curRun.currents : null;
  const maxI = curs ? Math.max(...curs.map((c) => c.magnitude), 1e-30) : 1;
  const { view, fit, display, tool } = vs;
  const [drag, setDrag] = useState<Drag | null>(null);
  const [wireStart, setWireStart] = useState<{ at: V3; point?: string } | null>(null);
  const [hoverAt, setHoverAt] = useState<V3 | null>(null);
  const segs = project?.segments ?? [];
  const points = project?.points ?? [];
  const { center, size } = useMemo(() => bounds(segs, points), [project?.segments, project?.points]);
  // Refit when another design is opened, or the first geometry appears.
  const hasGeometry = segs.length > 0;
  useEffect(() => vs.zoomFit(), [project?.path, hasGeometry]); // eslint-disable-line react-hooks/exhaustive-deps

  const units = project?.units ?? "m";
  const f = unitFactor(units);
  // The grid: a round number of design units, about a tenth of the model; snapping is a tenth of a cell.
  const cell = gridStep(size / 10, f);
  useEffect(() => vs.setGrid(cell / 10), [cell]); // eslint-disable-line react-hooks/exhaustive-deps
  const gridCenter: V3 = [Math.round(center.x / cell) * cell, Math.round(center.y / cell) * cell, 0];
  const selectedIndex = selection?.kind === "element" ? (project?.elements.findIndex((e) => e.id === selection.id) ?? -1) : -1;
  const selected = selectedIndex >= 0 ? project?.elements[selectedIndex] : undefined;
  const editable = !!project?.resolved && !project.stale;

  // Leaving the wire tool, or Esc, drops a half-placed wire.
  useEffect(() => {
    if (tool !== "wire") setWireStart(null);
  }, [tool]);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && wireStart) {
        e.stopPropagation();
        setWireStart(null);
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [wireStart]);

  // Where a drag or a new wire can snap: named points, and the ends of every wire.
  const anchors: Anchor[] = useMemo(() => {
    const a: Anchor[] = points.map((p) => ({ at: p.position as V3, point: p.name }));
    for (const e of project?.elements ?? []) for (const end of e.ends ?? []) a.push({ at: end as V3 });
    return a;
  }, [project?.points, project?.elements]);
  const without = (p: V3) => anchors.filter((a) => a.at.some((x, i) => Math.abs(x - p[i]) > 1e-12));
  const handleR = size / 90;

  const placeWire = (p: { at: V3; point?: string }) => {
    if (!wireStart) {
      setWireStart(p);
      return;
    }
    if (p.at.every((x, i) => Math.abs(x - wireStart.at[i]) < 1e-12)) return;
    const end = (q: { at: V3; point?: string }) => (q.point ? JSON.stringify(`@${q.point}`) : `[${q.at.map((x) => sig(x / f, 9)).join(", ")}]`);
    let n = (project?.elements.filter((e) => e.kind === "wire").length ?? 0) + 1;
    while (project?.elements.some((e) => e.id === `wire${n}`)) n++;
    const id = `wire${n}`;
    void actions
      .edit({
        kind: "add_entry",
        table: "wire",
        fields: [
          ["id", JSON.stringify(id)],
          ["from", end(wireStart)],
          ["to", end(p)],
          ["radius", JSON.stringify("1 mm")],
        ],
      })
      .then(() => select({ kind: "element", id }));
    setWireStart(null);
  };

  return (
    <div className={`view3d tool-${tool}`} aria-label="3D view">
      <Canvas camera={{ fov: 40 }} frameloop="demand" style={{ background: C.bg }}>
        <ambientLight intensity={0.6} />
        <directionalLight position={[1, -1, 2]} intensity={1.2} />
        <CameraRig view={view} center={center} size={size} fit={fit} />
        {display.grid && (
          <gridHelper key={cell} args={[cell * 20, 20, C.gridMajor, C.grid]} rotation={[Math.PI / 2, 0, 0]} position={gridCenter} />
        )}
        {display.axes && <axesHelper args={[size * 0.15]} />}
        <WorkPlane
          view={view}
          center={center}
          size={size}
          anchors={anchors}
          step={cell / 10}
          placing={tool === "wire" && editable}
          onPlace={placeWire}
          onEmptyClick={() => select(null)}
        />
        {segs.map((s, i) => (
          <Segment
            key={i}
            s={s}
            scale={size}
            color={s.element === selectedIndex ? C.selected : display.currents && curs ? rampColor(curs[i].magnitude / maxI) : C.wire}
            onPick={() => {
              const e = project?.elements[s.element];
              if (e && tool === "select") select({ kind: "element", id: e.id });
            }}
          />
        ))}
        {display.ticks && <Ticks segs={segs} size={size} />}
        {display.pattern && res.full?.pattern && <PatternSurface r={res.full} center={center} size={size} />}
        {display.points &&
          points.map((p) =>
            editable && tool === "select" ? (
              <Handle
                key={p.name}
                at={p.position as V3}
                handle={{ kind: "point", name: p.name }}
                radius={size / 120}
                color={C.point}
                anchors={without(p.position as V3).filter((a) => a.point !== p.name)}
                step={cell / 10}
                onDrag={setDrag}
                onDrop={(d) => actions.drag(d.handle, d.to, null)}
              />
            ) : (
              <mesh key={p.name} position={p.position as V3}>
                <sphereGeometry args={[size / 120, 12, 12]} />
                <meshStandardMaterial color={C.point} />
              </mesh>
            ),
          )}
        {editable &&
          tool === "select" &&
          selected?.ends &&
          selected.ends.map((at, k) => (
            <Handle
              key={`${selected.id}:${k}`}
              at={at as V3}
              fixed={selected.ends![1 - k] as V3}
              handle={{ kind: "end", element: selected.id, end: k }}
              radius={handleR}
              color={C.handle}
              anchors={without(at as V3)}
              step={cell / 10}
              onDrag={setDrag}
              onDrop={(d) => actions.drag(d.handle, d.to, d.snap ?? null)}
            />
          ))}
        {drag && drag.to !== drag.from && (
          <>
            {drag.fixed && <Line points={[drag.fixed, drag.to]} color={C.preview} dashed dashSize={size / 60} gapSize={size / 90} lineWidth={2} />}
            <mesh position={drag.to}>
              <sphereGeometry args={[handleR * 1.2, 16, 16]} />
              <meshStandardMaterial color={C.preview} transparent opacity={0.7} />
            </mesh>
          </>
        )}
        {wireStart && (
          <>
            <mesh position={wireStart.at}>
              <sphereGeometry args={[handleR, 16, 16]} />
              <meshStandardMaterial color={C.preview} />
            </mesh>
            {hoverAt && <Line points={[wireStart.at, hoverAt]} color={C.preview} dashed dashSize={size / 60} gapSize={size / 90} lineWidth={2} />}
          </>
        )}
        {wireStart && <PreviewFollower onMove={setHoverAt} />}
      </Canvas>
      {display.currents && curs && curRun && (
        <div className="overlay-scale" title="Current magnitude for a 1 V source">
          <span>|I|</span>
          <span className="scale-bar" style={{ background: `linear-gradient(to right, ${RAMP.join(", ")})` }} />
          <span>{sig(maxI * 1e3, 3)} mA</span>
          {curRun.mode === "live" && <span className="muted"> live</span>}
        </div>
      )}
      {!drag && project && !project.resolved && (
        <div className="overlay-note">
          {project.stale ? "The design has errors: showing the last version that worked." : "The design has errors, so there is nothing to show yet."}
        </div>
      )}
      {tool === "wire" && (
        <div className="overlay-hint">
          {wireStart ? "Click the end of the wire · Esc cancels" : "Click where the wire starts"} · on the {workPlane(view).label} plane · Alt: no snapping
        </div>
      )}
      {tool === "select" && !drag && editable && selected?.ends && (
        <div className="overlay-hint">Drag an end to move it · Alt: no snapping · Shift: whole cells</div>
      )}
      {drag && (
        <div className="overlay-note mono">
          {drag.to.map((x) => sig(x / f, 6)).join(", ")} {units}
          {drag.snap ? ` → @${drag.snap}` : ""}
        </div>
      )}
    </div>
  );
}

/** While placing a wire, follow the cursor so the preview line tracks it. */
function PreviewFollower({ onMove }: { onMove: (p: V3 | null) => void }) {
  const { invalidate } = useThree();
  useEffect(
    () =>
      cursorStore.subscribe(() => {
        onMove(cursorStore.get());
        invalidate();
      }),
    [onMove, invalidate],
  );
  return null;
}
