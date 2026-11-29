// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

// The frontend is a view (spec section 9.1): the core owns the document and
// its history, and every command returns the new ProjectView.

import { createContext, useCallback, useContext, useEffect, useRef, useState } from "react";
import { ask, open, save as saveDialog } from "@tauri-apps/plugin-dialog";
import { sig, unitFactor } from "./util";
import { commands, events, type DragHandle, type EditRequest, type ExternalChoice, type ProjectView_Serialize } from "./bindings";

/**
 * The core never sends NaN or infinity in a view, so the generated
 * `number | null` (how specta types every f64) narrows to `number`.
 */
export type Finite<T> = T extends (infer U)[]
  ? Finite<U>[]
  : T extends object
    ? { [K in keyof T]: Finite<T[K]> }
    : [T] extends [number | null]
      ? T extends null
        ? never
        : number
      : T;

export type Project = Finite<ProjectView_Serialize> & {
  /** The design doesn't resolve; the model and geometry are from the last version that did. */
  stale: boolean;
};

/** What is selected, for the inspector and the 3D view. */
export type Selection =
  | { kind: "element"; id: string }
  | { kind: "param"; name: string }
  | { kind: "entry"; table: string; id: string }
  | null;

export type Actions = {
  edit: (edit: EditRequest, group?: string) => Promise<void>;
  /** Like `edit`, but if an edit with the same `key` is still waiting, only the newest is applied. */
  editLatest: (key: string, edit: EditRequest, group?: string) => void;
  endGroup: () => void;
  undo: () => void;
  redo: () => void;
  newProject: () => void;
  openProject: (path?: string) => void;
  save: (as?: boolean) => void;
  resolveExternal: (choice: ExternalChoice) => void;
  /** Drag a wire end or named point to `to` (metres); may ask which parameter to change. */
  drag: (handle: DragHandle, to: [number, number, number], snap: string | null, param?: string) => void;
  /** Ask before discarding unsaved changes; true to go ahead. */
  confirmDiscard: () => Promise<boolean>;
  dismissError: () => void;
  dismissNotice: () => void;
  /** A slider (or other live control) is being dragged: live mode solves quickly meanwhile. */
  setInteracting: (on: boolean) => void;
};

/** Whether a live control is being dragged right now (read by live mode). */
export const interaction = { active: false };

/** A drag that needs the user to pick the parameter to change. */
export type ParamChoice = { params: string[]; pick: (param: string | null) => void };

export type Store = {
  project: Project | null;
  error: string | null;
  /** A short, non-error message (for example, a drag that couldn't reach its target). */
  notice: string | null;
  choice: ParamChoice | null;
  selection: Selection;
  select: (s: Selection) => void;
  actions: Actions;
  /** The text view registers a function that sends any typing not yet sent. */
  setFlush: (f: (() => void) | null) => void;
};

export const StoreContext = createContext<Store | null>(null);

export function useStore(): Store {
  const s = useContext(StoreContext);
  if (!s) throw new Error("no store");
  return s;
}

/** The fields that come from a resolved model, kept while the text has errors. */
const MODEL_FIELDS = ["units", "frequency", "f_max", "params", "points", "elements", "entries", "ground", "segments"] as const;

/** Merge a new view with the previous one, keeping the last valid model if the new text doesn't resolve. */
export function mergeView(prev: Project | null, next: Finite<ProjectView_Serialize>): Project {
  if (next.resolved || !prev || prev.path !== next.path) {
    return { ...next, stale: false };
  }
  // Same design, now with errors: keep what the user was looking at.
  const keep = Object.fromEntries(MODEL_FIELDS.map((k) => [k, prev[k]]));
  return { ...next, ...keep, stale: prev.segments.length > 0 || prev.params.length > 0 };
}

export function useProjectStore(): Store {
  const [project, setProject] = useState<Project | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [choice, setChoice] = useState<ParamChoice | null>(null);
  const [selection, select] = useState<Selection>(null);
  // Commands run in order, so a fast slider can't apply edits out of order.
  const queue = useRef<Promise<unknown>>(Promise.resolve());
  const latest = useRef(new Map<string, { edit: EditRequest; group?: string }>());
  const flush = useRef<(() => void) | null>(null);
  const current = useRef<Project | null>(null);
  current.current = project;

  const apply = useCallback((v: ProjectView_Serialize) => {
    setProject((prev) => mergeView(prev, v as Finite<ProjectView_Serialize>));
  }, []);

  const run = useCallback(
    (f: () => Promise<ProjectView_Serialize | void>) => {
      queue.current = queue.current.then(async () => {
        try {
          const v = await f();
          if (v) apply(v);
          setError(null);
        } catch (e) {
          setError(String(e));
        }
      });
      return queue.current as Promise<void>;
    },
    [apply],
  );

  /** Send pending typing first, so a quick Ctrl+Z or Ctrl+S acts on what is on screen. */
  const flushed = useCallback(
    (f: () => Promise<ProjectView_Serialize | void>) => {
      flush.current?.();
      return run(f);
    },
    [run],
  );

  const confirmDiscard = useCallback(async () => {
    flush.current?.();
    await queue.current;
    const p = current.current;
    if (!p?.dirty) return true;
    return ask(`${p.name} has unsaved changes. Discard them?`, {
      title: "Unsaved changes",
      kind: "warning",
      okLabel: "Discard changes",
      cancelLabel: "Cancel",
    });
  }, []);

  const openProject = useCallback(
    async (given?: string) => {
      if (!(await confirmDiscard())) return;
      const path =
        given ?? (await open({ multiple: false, filters: [{ name: "Sommerfeld design", extensions: ["sfd"] }] }));
      if (typeof path !== "string") return;
      await run(() => commands.openProject(path));
      select(null);
    },
    [confirmDiscard, run],
  );

  useEffect(() => {
    run(() => commands.getProject());
    const offChanged = events.projectChanged.listen((e) => apply(e.payload as unknown as ProjectView_Serialize));
    // A file handed over by a second launch while we have unsaved changes.
    const offOpen = events.openRequested.listen((e) => void openProject(e.payload));
    return () => {
      offChanged.then((f) => f());
      offOpen.then((f) => f());
    };
  }, [run, apply, openProject]);

  const actions: Actions = {
    edit: (edit, group) => run(() => commands.edit(edit, group ?? null)),
    editLatest: (key, edit, group) => {
      const waiting = latest.current.has(key);
      latest.current.set(key, { edit, group });
      if (waiting) return;
      void run(async () => {
        const next = latest.current.get(key);
        latest.current.delete(key);
        if (next) return commands.edit(next.edit, next.group ?? null);
      });
    },
    endGroup: () => void run(() => commands.endEditGroup()),
    undo: () => void flushed(() => commands.undo()),
    redo: () => void flushed(() => commands.redo()),
    newProject: () =>
      void (async () => {
        if (!(await confirmDiscard())) return;
        await run(() => commands.newProject());
        select(null);
      })(),
    openProject: (path) => void openProject(path),
    save: (as) =>
      void flushed(async () => {
        const p = current.current;
        let path: string | null = null;
        if (as || !p?.path) {
          path = await saveDialog({
            filters: [{ name: "Sommerfeld design", extensions: ["sfd"] }],
            defaultPath: p?.path ?? `${p?.name ?? "design"}.sfd`,
          });
          if (!path) return;
        }
        return commands.save(path);
      }),
    resolveExternal: (choice) => void run(() => commands.resolveExternalChange(choice)),
    drag: (handle, to, snap, param) => {
      setNotice(null);
      void run(async () => {
        const r = await commands.drag(handle, to, snap, param ?? null);
        if (r.choose.length) {
          setChoice({
            params: r.choose,
            pick: (p) => {
              setChoice(null);
              if (p) actions.drag(handle, to, snap, p);
            },
          });
          return;
        }
        const miss = r.miss ?? 0;
        if (miss > 0) {
          const f = unitFactor(current.current?.units ?? "m");
          setNotice(
            `It stopped ${sig(miss / f, 3)} ${current.current?.units ?? "m"} short: the expressions (or a parameter's min and max) don't let it go further.`,
          );
        }
        return r.view ?? undefined;
      });
    },
    confirmDiscard,
    dismissError: () => setError(null),
    dismissNotice: () => setNotice(null),
    setInteracting: (on) => {
      if (interaction.active === on) return;
      interaction.active = on;
      // The end of a drag settles the design: live mode then runs the full solve.
      if (!on) window.dispatchEvent(new Event("sommerfeld-interaction-end"));
    },
  };

  const setFlush = useCallback((f: (() => void) | null) => {
    flush.current = f;
  }, []);

  return { project, error, notice, choice, selection, select, actions, setFlush };
}
