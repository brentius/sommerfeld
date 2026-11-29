// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

import { useEffect, useMemo, useRef, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { StoreContext, useProjectStore, useStore } from "./store";
import { ModelTree } from "./components/ModelTree";
import { View3D } from "./components/View3D";
import { Inspector } from "./components/Inspector";
import { Table } from "./components/Table";
import { TextView, type TextViewHandle } from "./components/TextView";
import { Problems } from "./components/Problems";
import { UpdatePill, UpdatesDialog, useUpdates } from "./components/Updates";
import { commands, type CliStatus_Serialize } from "./bindings";
import { frequency } from "./util";

type Tab = "table" | "text" | "problems";

type Command = { id: string; title: string; keys?: string; run: () => void };

function useCommands(setTab: (t: Tab) => void, openUpdates: () => void): Command[] {
  const { actions } = useStore();
  return [
    { id: "new", title: "New design", keys: "Ctrl+N", run: actions.newProject },
    { id: "open", title: "Open…", keys: "Ctrl+O", run: () => actions.openProject() },
    { id: "save", title: "Save", keys: "Ctrl+S", run: () => actions.save(false) },
    { id: "save-as", title: "Save as…", keys: "Ctrl+Shift+S", run: () => actions.save(true) },
    { id: "undo", title: "Undo", keys: "Ctrl+Z", run: actions.undo },
    { id: "redo", title: "Redo", keys: "Ctrl+Shift+Z", run: actions.redo },
    { id: "table", title: "Show the table", run: () => setTab("table") },
    { id: "text", title: "Show the text", run: () => setTab("text") },
    { id: "problems", title: "Show problems", run: () => setTab("problems") },
    { id: "updates", title: "Updates and version", run: openUpdates },
    {
      id: "check-updates",
      title: "Check for updates",
      run: () => {
        void commands.updateCheck();
        openUpdates();
      },
    },
  ];
}

function Palette({ commands: cmds, onClose }: { commands: Command[]; onClose: () => void }) {
  const [q, setQ] = useState("");
  const [i, setI] = useState(0);
  const hits = cmds.filter((c) => c.title.toLowerCase().includes(q.toLowerCase()));
  return (
    <div className="palette-backdrop" onClick={onClose}>
      <div className="palette" onClick={(e) => e.stopPropagation()} role="dialog" aria-label="Command palette">
        <input
          autoFocus
          placeholder="Type a command"
          value={q}
          onChange={(e) => (setQ(e.target.value), setI(0))}
          onKeyDown={(e) => {
            if (e.key === "Escape") onClose();
            if (e.key === "ArrowDown") (e.preventDefault(), setI(Math.min(i + 1, hits.length - 1)));
            if (e.key === "ArrowUp") (e.preventDefault(), setI(Math.max(i - 1, 0)));
            if (e.key === "Enter" && hits[i]) (onClose(), hits[i].run());
          }}
        />
        <ul>
          {!hits.length && <li className="muted">No matching command</li>}
          {hits.map((c, k) => (
            <li key={c.id} className={k === i ? "active" : ""} onMouseEnter={() => setI(k)} onClick={() => (onClose(), c.run())}>
              {c.title} {c.keys && <span className="muted">{c.keys}</span>}
            </li>
          ))}
        </ul>
      </div>
    </div>
  );
}

function CliOffer() {
  const [status, setStatus] = useState<CliStatus_Serialize | null>(null);
  const [done, setDone] = useState<string | null>(null);
  const [hidden, setHidden] = useState(() => localStorage.getItem("cli-offer-dismissed") === "1");
  useEffect(() => {
    commands.cliStatus().then(setStatus, () => {});
  }, []);
  if (hidden || !status?.launcher || status.on_path) return null;
  return (
    <div className="banner">
      {done ?? (
        <>
          <span>Use Sommerfeld from a terminal? {status.plan}</span>
          <button onClick={() => commands.cliAddToPath().then(setDone, (e) => setDone(String(e)))}>Add to PATH</button>
        </>
      )}
      <button
        className="link"
        onClick={() => {
          localStorage.setItem("cli-offer-dismissed", "1");
          setHidden(true);
        }}
      >
        Dismiss
      </button>
    </div>
  );
}

function Shell() {
  const store = useStore();
  const { project, actions, error, notice, choice } = store;
  const [tab, setTab] = useState<Tab>("table");
  const [palette, setPalette] = useState(false);
  const text = useRef<TextViewHandle>(null);
  const [updatesOpen, setUpdatesOpen] = useState(false);
  const updates = useUpdates();
  const cmds = useCommands(setTab, () => setUpdatesOpen(true));

  // Tells main.tsx the real layout is in the DOM (see the reveal there).
  useEffect(() => void window.dispatchEvent(new Event("sommerfeld-first-commit")), []);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const mod = e.ctrlKey || e.metaKey;
      if (!mod) return;
      const field = e.target instanceof HTMLElement && e.target.hasAttribute("data-draft");
      const k = e.key.toLowerCase();
      const go = (f: () => void) => (e.preventDefault(), f());
      if (palette && k !== "k") return;
      if (k === "k") go(() => setPalette(true));
      else if ((k === "z" || k === "y") && field) return;
      else if (k === "z" && e.shiftKey) go(actions.redo);
      else if (k === "z") go(actions.undo);
      else if (k === "y") go(actions.redo);
      else if (k === "s") go(() => actions.save(e.shiftKey));
      else if (k === "o") go(actions.openProject);
      else if (k === "n") go(actions.newProject);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [actions, palette]);

  // The window title (the native title bar doesn't follow document.title).
  useEffect(() => {
    if (!project) return;
    const title = `${project.dirty ? "• " : ""}${project.name} — Sommerfeld`;
    document.title = title;
    getCurrentWindow()
      .setTitle(title)
      .catch(() => {});
  }, [project?.name, project?.dirty]);

  // Closing the window with unsaved changes asks first.
  const confirmDiscard = actions.confirmDiscard;
  useEffect(() => {
    const off = getCurrentWindow().onCloseRequested(async (e) => {
      if (!(await confirmDiscard())) e.preventDefault();
    });
    return () => {
      off.then((f) => f()).catch(() => {});
    };
  }, [confirmDiscard]);

  const counts = useMemo(() => {
    const d = project?.diagnostics ?? [];
    return { e: d.filter((x) => x.severity === "error").length, w: d.filter((x) => x.severity === "warning").length };
  }, [project?.diagnostics]);

  return (
    <div className="app">
      <header className="topbar">
        <span className="title">
          {project?.dirty && <span className="dirty" title="Unsaved changes">●</span>} {project?.name ?? ""}
        </span>
        <button onClick={() => actions.newProject()}>New</button>
        <button onClick={() => actions.openProject()}>Open</button>
        <button onClick={() => actions.save(false)}>Save</button>
        <button onClick={actions.undo} disabled={!project?.can_undo} title="Undo (Ctrl+Z)">
          ↶
        </button>
        <button onClick={actions.redo} disabled={!project?.can_redo} title="Redo (Ctrl+Shift+Z)">
          ↷
        </button>
        <span className="spacer" />
        <button className="link" onClick={() => setPalette(true)}>
          Ctrl+K
        </button>
      </header>
      {project?.external_change && (
        <div className="banner warn">
          <span>
            The file changed on disk while you have unsaved changes.
            {project?.merge_available ? " The changes don't overlap, so they can be combined." : " The changes overlap."}
          </span>
          {project?.merge_available && <button onClick={() => actions.resolveExternal("merge")}>Combine both</button>}
          <button onClick={() => actions.resolveExternal("disk")}>Use the file on disk</button>
          <button onClick={() => actions.resolveExternal("mine")}>Keep mine</button>
        </div>
      )}
      <CliOffer />
      {error && (
        <div className="banner error" role="alert">
          <span>{error}</span>
          <button className="link close" onClick={actions.dismissError} aria-label="Dismiss">
            Dismiss
          </button>
        </div>
      )}
      {notice && (
        <div className="banner" role="status">
          <span>{notice}</span>
          <button className="link close" onClick={actions.dismissNotice}>
            Dismiss
          </button>
        </div>
      )}
      <main className="body">
        <ModelTree />
        <section className="center">
          <View3D />
          <div className="bottom">
            <nav className="tabs" role="tablist">
              {(["table", "text", "problems"] as Tab[]).map((t) => (
                <button key={t} role="tab" aria-selected={tab === t} className={tab === t ? "active" : ""} onClick={() => setTab(t)}>
                  {t === "table" ? "Table" : t === "text" ? "Text" : `Problems${counts.e + counts.w ? ` (${counts.e + counts.w})` : ""}`}
                </button>
              ))}
            </nav>
            <div className="tab-body">
              <div hidden={tab !== "table"}>
                <Table />
              </div>
              {/* The text view stays mounted so Problems can jump into it. */}
              <div hidden={tab !== "text"} className="fill">
                <TextView ref={text} />
              </div>
              <div hidden={tab !== "problems"}>
                <Problems onJump={(s, e) => (setTab("text"), setTimeout(() => text.current?.jump(s, e)))} />
              </div>
            </div>
          </div>
        </section>
        <Inspector />
      </main>
      <footer className="status">
        <span title="The solver engine">
          {project?.engine ?? (project?.engine_checked ? <span className="bad">nec2c not found</span> : "looking for nec2c…")}
        </span>
        <span>{project?.segments.length ?? 0} segments</span>
        {project && project.f_max > 0 && <span>meshed at {frequency(project.f_max)}</span>}
        <span className={counts.e ? "bad" : ""}>{counts.e} errors</span>
        <span className={counts.w ? "warnc" : ""}>{counts.w} warnings</span>
        <span className="spacer" />
        <UpdatePill state={updates.state} onOpen={() => setUpdatesOpen(true)} />
        <span className="muted path" title={project?.path ?? undefined}>
          {project?.path ?? "not saved"}
        </span>
      </footer>
      {palette && <Palette commands={cmds} onClose={() => setPalette(false)} />}
      {updatesOpen && <UpdatesDialog state={updates.state} info={updates.info} onClose={() => setUpdatesOpen(false)} />}
      {choice && (
        <div className="palette-backdrop" onClick={() => choice.pick(null)}>
          <div className="palette chooser" role="dialog" aria-label="Choose a parameter" onClick={(e) => e.stopPropagation()}>
            <p>This end is set by several parameters. Which one should the drag change?</p>
            <ul>
              {choice.params.map((p) => (
                <li key={p}>
                  <button className="mono" autoFocus={p === choice.params[0]} onClick={() => choice.pick(p)}>
                    {p}
                  </button>
                </li>
              ))}
            </ul>
            <button className="link" onClick={() => choice.pick(null)}>
              Cancel
            </button>
          </div>
        </div>
      )}
    </div>
  );
}

export default function App() {
  const store = useProjectStore();
  return (
    <StoreContext.Provider value={store}>
      <Shell />
    </StoreContext.Provider>
  );
}
