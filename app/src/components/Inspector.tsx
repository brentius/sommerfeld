// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

import { useEffect, useState } from "react";
import { useStore } from "../store";
import { length } from "../util";

/** A field that commits on Enter or blur and shows the value as written in the file. */
export function FieldInput({
  value,
  onCommit,
  label,
  placeholder,
}: {
  value: string;
  onCommit: (v: string) => void;
  label: string;
  placeholder?: string;
}) {
  const [draft, setDraft] = useState(value);
  useEffect(() => setDraft(value), [value]);
  const commit = () => {
    if (draft !== value) onCommit(draft);
  };
  return (
    <input
      className="field mono"
      aria-label={label}
      value={draft}
      spellCheck={false}
      placeholder={placeholder}
      onChange={(e) => setDraft(e.target.value)}
      onBlur={commit}
      onKeyDown={(e) => {
        if (e.key === "Enter") commit();
        if (e.key === "Escape") setDraft(value);
      }}
    />
  );
}

/** TOML source for something typed into a field: numbers, arrays and quoted strings stay as typed; anything else is quoted. */
export function toToml(input: string): string {
  const t = input.trim();
  if (/^[-+]?(\d+\.?\d*|\.\d+)([eE][-+]?\d+)?$/.test(t)) return t;
  if (t.startsWith("[") || t.startsWith("{") || t.startsWith('"') || t === "true" || t === "false") return t;
  return JSON.stringify(t);
}

export function Inspector() {
  const { project, selection, actions } = useStore();
  if (!project || !selection) {
    return (
      <aside className="panel inspector" aria-label="Inspector">
        <p className="muted">Select a wire or parameter.</p>
      </aside>
    );
  }
  if (selection.kind === "param") {
    const p = project.params.find((x) => x.name === selection.name);
    if (!p) return <aside className="panel inspector" />;
    return (
      <aside className="panel inspector" aria-label="Inspector">
        <h3>
          param <span className="mono">{p.name}</span>
        </h3>
        <label>value</label>
        <FieldInput label="value" value={p.expression} onCommit={(v) => actions.edit({ kind: "set_param", name: p.name, value: v })} />
        <p className="muted">
          = {p.display} ({p.dimension})
        </p>
      </aside>
    );
  }
  if (selection.kind === "element") {
    const e = project.elements.find((x) => x.id === selection.id);
    if (!e) return <aside className="panel inspector" />;
    return (
      <aside className="panel inspector" aria-label="Inspector">
        <h3>
          {e.kind} <span className="mono">{e.id}</span>
        </h3>
        {e.copy_of ? (
          <p className="muted">
            A copy of <span className="mono">{e.copy_of}</span>, made by a transform. Edit the original.
          </p>
        ) : (
          e.fields.map((f) => (
            <div key={f.key} className="field-row">
              <label>{f.key}</label>
              <FieldInput
                label={f.key}
                value={f.source}
                onCommit={(v) => actions.edit({ kind: "set_field", table: e.kind, id: e.id, key: f.key, value: toToml(v) })}
              />
            </div>
          ))
        )}
        <p className="muted">
          {e.segments} segments · length {length(e.length, project.units)} · radius {length(e.radius, project.units)}
        </p>
        {!e.copy_of && (
          <button className="danger" onClick={() => actions.edit({ kind: "remove_entry", table: e.kind, id: e.id })}>
            Delete {e.kind}
          </button>
        )}
      </aside>
    );
  }
  const x = project.entries.find((y) => y.table === selection.table && y.id === selection.id);
  return (
    <aside className="panel inspector" aria-label="Inspector">
      <h3>
        {selection.table} <span className="mono">{selection.id}</span>
      </h3>
      <p className="muted">{x?.summary}</p>
      <p className="muted">Edit it in the Text tab.</p>
    </aside>
  );
}
