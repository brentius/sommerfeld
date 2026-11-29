// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

import { useState } from "react";
import { useStore } from "../store";
import { length, sig, sliderExpression, unitFactor } from "../util";
import type { Project } from "../store";

function Section({ title, count, children }: { title: string; count: number; children: React.ReactNode }) {
  const [open, setOpen] = useState(true);
  return (
    <div className="tree-section">
      <button className="tree-head" onClick={() => setOpen(!open)} aria-expanded={open}>
        <span className="caret">{open ? "▾" : "▸"}</span> {title} <span className="muted">{count}</span>
      </button>
      {open && <div className="tree-body">{children}</div>}
    </div>
  );
}

/** A parameter with an inline slider when it has a min/max range. */
function ParamRow({ p }: { p: Project["params"][number] }) {
  const { project, actions, selection, select } = useStore();
  const selected = selection?.kind === "param" && selection.name === p.name;
  const hasRange = p.min != null && p.max != null && p.max > p.min;
  return (
    <div className={`tree-row ${selected ? "selected" : ""}`} onClick={() => select({ kind: "param", name: p.name })}>
      <div className="row-line">
        <span className="mono">{p.name}</span>
        <span className="muted mono">{p.display}</span>
      </div>
      {hasRange && (
        <input
          type="range"
          className="slider"
          min={p.min!}
          max={p.max!}
          step={(p.max! - p.min!) / 200}
          value={p.value}
          onChange={(e) => {
            const expr = sliderExpression(Number(e.target.value), p.dimension, project?.units ?? "m");
            actions.edit({ kind: "set_param", name: p.name, value: expr }, `slider:${p.name}`);
          }}
          onPointerUp={() => actions.endGroup()}
          onKeyUp={() => actions.endGroup()}
          aria-label={`${p.name} slider`}
        />
      )}
    </div>
  );
}

export function ModelTree() {
  const { project, selection, select } = useStore();
  if (!project) return <aside className="panel tree" />;
  const entries = (table: string) => project.entries.filter((e) => e.table === table);
  const tables: [string, string][] = [
    ["source", "Sources"],
    ["load", "Loads"],
    ["tline", "Transmission lines"],
    ["analysis", "Analyses"],
    ["goal", "Goals"],
  ];
  return (
    <aside className="panel tree" aria-label="Model">
      <Section title="Params" count={project.params.length}>
        {project.params.map((p) => (
          <ParamRow key={p.name} p={p} />
        ))}
      </Section>
      <Section title="Points" count={project.points.length}>
        {project.points.map((p) => (
          <div key={p.name} className="tree-row">
            <div className="row-line">
              <span className="mono">@{p.name}</span>
              <span className="muted mono">{p.position.map((x) => sig(x / unitFactor(project.units), 4)).join(", ")}</span>
            </div>
          </div>
        ))}
      </Section>
      <Section title="Geometry" count={project.elements.length}>
        {project.elements.map((e) => {
          const selected = selection?.kind === "element" && selection.id === e.id;
          return (
            <div
              key={e.id}
              className={`tree-row ${selected ? "selected" : ""}`}
              onClick={() => select({ kind: "element", id: e.id })}
            >
              <div className="row-line">
                <span className="mono">{e.id}</span>
                <span className="muted">
                  {e.kind} · {length(e.length, project.units)} · {e.segments} seg
                </span>
              </div>
            </div>
          );
        })}
      </Section>
      {tables.map(([t, title]) =>
        entries(t).length ? (
          <Section key={t} title={title} count={entries(t).length}>
            {entries(t).map((x) => {
              const selected = selection?.kind === "entry" && selection.table === t && selection.id === x.id;
              return (
                <div
                  key={x.id}
                  className={`tree-row ${selected ? "selected" : ""}`}
                  onClick={() => select({ kind: "entry", table: t, id: x.id })}
                >
                  <div className="row-line">
                    <span className="mono">{x.id}</span>
                    <span className="muted">{x.summary}</span>
                  </div>
                </div>
              );
            })}
          </Section>
        ) : null,
      )}
      <Section title="Ground" count={1}>
        <div className="tree-row">
          <span className="muted">{project.ground || "free space"}</span>
        </div>
      </Section>
    </aside>
  );
}
