// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

// The frontend is a view (spec section 9.1): the core owns the document and
// its history, and every command returns the new ProjectView.

import { createContext, useCallback, useContext, useEffect, useRef, useState } from "react";
import { open, save as saveDialog } from "@tauri-apps/plugin-dialog";
import { commands, events, type EditRequest, type ProjectView_Serialize } from "./bindings";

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

export type Project = Finite<ProjectView_Serialize>;

/** What is selected, for the inspector and the 3D view. */
export type Selection =
  | { kind: "element"; id: string }
  | { kind: "param"; name: string }
  | { kind: "entry"; table: string; id: string }
  | null;

export type Actions = {
  edit: (edit: EditRequest, group?: string) => Promise<void>;
  endGroup: () => void;
  undo: () => void;
  redo: () => void;
  newProject: () => void;
  openProject: () => void;
  save: (as?: boolean) => void;
  resolveExternal: (takeDisk: boolean) => void;
};

export type Store = {
  project: Project | null;
  error: string | null;
  selection: Selection;
  select: (s: Selection) => void;
  actions: Actions;
};

export const StoreContext = createContext<Store | null>(null);

export function useStore(): Store {
  const s = useContext(StoreContext);
  if (!s) throw new Error("no store");
  return s;
}

export function useProjectStore(): Store {
  const [project, setProject] = useState<Project | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [selection, select] = useState<Selection>(null);
  // Commands run in order, so a fast slider can't apply edits out of order.
  const queue = useRef<Promise<unknown>>(Promise.resolve());

  const run = useCallback((f: () => Promise<ProjectView_Serialize | Project | void>) => {
    queue.current = queue.current.then(async () => {
      try {
        const v = await f();
        if (v) setProject(v as Project);
        setError(null);
      } catch (e) {
        setError(String(e));
      }
    });
    return queue.current as Promise<void>;
  }, []);

  useEffect(() => {
    run(() => commands.getProject());
    const off = events.projectChanged.listen((e) => setProject(e.payload as unknown as Project));
    return () => {
      off.then((f) => f());
    };
  }, [run]);

  const actions: Actions = {
    edit: (edit, group) => run(() => commands.edit(edit, group ?? null)),
    endGroup: () => void run(() => commands.endEditGroup()),
    undo: () => void run(() => commands.undo()),
    redo: () => void run(() => commands.redo()),
    newProject: () => void run(() => commands.newProject()),
    openProject: () =>
      void run(async () => {
        const path = await open({ multiple: false, filters: [{ name: "Sommerfeld design", extensions: ["sfd"] }] });
        if (typeof path === "string") return commands.openProject(path);
      }),
    save: (as) =>
      void run(async () => {
        let path: string | null = null;
        if (as || !project?.path) {
          path = await saveDialog({
            filters: [{ name: "Sommerfeld design", extensions: ["sfd"] }],
            defaultPath: `${project?.name ?? "design"}.sfd`,
          });
          if (!path) return;
        }
        return commands.save(path);
      }),
    resolveExternal: (takeDisk) => void run(() => commands.resolveExternalChange(takeDisk)),
  };

  return { project, error, selection, select, actions };
}
