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
import { CursorReadout, MenuBar, ToolButton, type Command, type Menu } from "./components/Chrome";
import { ViewContext, useViewState, useViewStateRoot } from "./viewstate";
import { ResultsContext, useResults, useResultsRoot } from "./results";
import { interaction } from "./store";
import { ResultsTabBody, type ResultsTab } from "./components/ResultsTabs";
import { DEFAULT_SIZES, Splitter, usePanelSizes } from "./components/Splitter";
import { commands, type CliStatus_Serialize } from "./bindings";
import { frequency } from "./util";

type Tab = "table" | "text" | "problems" | ResultsTab;

const TABS: { id: Tab; title: string }[] = [
  { id: "table", title: "Table" },
  { id: "text", title: "Text" },
  { id: "problems", title: "Problems" },
  { id: "swr", title: "SWR" },
  { id: "impedance", title: "Impedance" },
  { id: "smith", title: "Smith" },
  { id: "pattern", title: "Pattern" },
  { id: "currents", title: "Currents" },
  { id: "checks", title: "Checks" },
];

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
  const [hidden, setHidden] = useState(() => {
    try {
      return localStorage.getItem("cli-offer-dismissed") === "1";
    } catch {
      return false;
    }
  });
  useEffect(() => {
    commands.cliStatus().then(setStatus, () => {});
  }, []);
  if (hidden || !status?.launcher || status.on_path) return null;
  const dismiss = () => {
    try {
      localStorage.setItem("cli-offer-dismissed", "1");
    } catch {
      // Not remembered; it asks again next time.
    }
    setHidden(true);
  };
  return (
    <div className="banner subtle">
      {done ? (
        <span>{done}</span>
      ) : (
        <>
          <span title={status.plan}>Use Sommerfeld from a terminal too? It adds a folder to your user PATH; no admin rights needed.</span>
          <button onClick={() => commands.cliAddToPath().then(setDone, (e) => setDone(String(e)))}>Set up</button>
        </>
      )}
      <button className="link" onClick={dismiss}>
        {done ? "Close" : "Not now"}
      </button>
    </div>
  );
}

function Shell() {
  const store = useStore();
  const { project, actions, error, notice, choice, selection } = store;
  const vs = useViewState();
  const res = useResults();

  // Live mode (spec 9.3): while a slider moves, a quick one-frequency solve per
  // change (one at a time); once the design settles, the full solve after 150 ms.
  const liveBusy = useRef(false);
  const livePending = useRef(false);
  const settle = useRef<number | null>(null);
  const solveable = !!project?.resolved && !project.stale;
  const clearScheduledSolve = () => {
    if (settle.current !== null) window.clearTimeout(settle.current);
    settle.current = null;
  };
  const solveNow = () => {
    if (!solveable) return;
    clearScheduledSolve();
    res.solve("full");
  };
  const scheduleFull = () => {
    clearScheduledSolve();
    settle.current = window.setTimeout(() => {
      settle.current = null;
      res.solve("full");
    }, 150);
  };
  useEffect(() => {
    if (!res.liveMode || !solveable) {
      clearScheduledSolve();
      return;
    }
    if (interaction.active) {
      if (liveBusy.current) livePending.current = true;
      else {
        liveBusy.current = true;
        res.solve("live");
      }
    } else scheduleFull();
  }, [project?.text, res.liveMode, solveable]); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => {
    if (res.current?.mode !== "live" || res.current.state === "sweeping") return;
    liveBusy.current = false;
    if (livePending.current && interaction.active) {
      livePending.current = false;
      liveBusy.current = true;
      res.solve("live");
    }
  }, [res.current]); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => {
    const end = () => res.liveMode && scheduleFull();
    window.addEventListener("sommerfeld-interaction-end", end);
    return () => window.removeEventListener("sommerfeld-interaction-end", end);
  }); // eslint-disable-line react-hooks/exhaustive-deps
  const [tab, setTab] = useState<Tab>("table");
  const [palette, setPalette] = useState(false);
  const text = useRef<TextViewHandle>(null);
  const [updatesOpen, setUpdatesOpen] = useState(false);
  const [sizes, setSize] = usePanelSizes();
  const updates = useUpdates();

  // Tells main.tsx the real layout is in the DOM (see the reveal there).
  useEffect(() => void window.dispatchEvent(new Event("sommerfeld-first-commit")), []);

  const selected = selection?.kind === "element" ? project?.elements.find((e) => e.id === selection.id) : undefined;
  const deleteSelected = () => {
    if (selected && !selected.copy_of) actions.edit({ kind: "remove_entry", table: selected.kind, id: selected.id });
  };

  // Every action, once: the menus, the toolbars and the palette all use these.
  const c = {
    new: { id: "new", title: "New design", keys: "Ctrl+N", icon: "new", run: actions.newProject },
    open: { id: "open", title: "Open…", keys: "Ctrl+O", icon: "open", run: () => actions.openProject() },
    save: { id: "save", title: "Save", keys: "Ctrl+S", icon: "save", run: () => actions.save(false) },
    saveAs: { id: "save-as", title: "Save as…", keys: "Ctrl+Shift+S", run: () => actions.save(true) },
    close: { id: "quit", title: "Close window", run: () => void getCurrentWindow().close() },
    undo: { id: "undo", title: "Undo", keys: "Ctrl+Z", icon: "undo", run: actions.undo, enabled: !!project?.can_undo },
    redo: { id: "redo", title: "Redo", keys: "Ctrl+Shift+Z", icon: "redo", run: actions.redo, enabled: !!project?.can_redo },
    del: { id: "delete", title: "Delete selected wire", keys: "Del", icon: "trash", run: deleteSelected, enabled: !!selected && !selected.copy_of },
    palette: { id: "palette", title: "Command palette…", keys: "Ctrl+K", run: () => setPalette(true) },
    v3d: { id: "view-3d", title: "3D view", keys: "1", icon: "cube", run: () => vs.setView("3d"), checked: vs.view === "3d" },
    vFront: { id: "view-front", title: "Front view", keys: "2", icon: "front", run: () => vs.setView("front"), checked: vs.view === "front" },
    vSide: { id: "view-side", title: "Side view", keys: "3", icon: "side", run: () => vs.setView("side"), checked: vs.view === "side" },
    vTop: { id: "view-top", title: "Top view", keys: "4", icon: "top", run: () => vs.setView("top"), checked: vs.view === "top" },
    fit: { id: "fit", title: "Zoom to fit", keys: "Home", icon: "fit", run: vs.zoomFit },
    grid: { id: "grid", title: "Show grid", icon: "grid", run: () => vs.toggle("grid"), checked: vs.display.grid },
    axes: { id: "axes", title: "Show axes", icon: "axes", run: () => vs.toggle("axes"), checked: vs.display.axes },
    points: { id: "points", title: "Show named points", icon: "points", run: () => vs.toggle("points"), checked: vs.display.points },
    ticks: { id: "ticks", title: "Show segment ends", icon: "ticks", run: () => vs.toggle("ticks"), checked: vs.display.ticks },
    table: { id: "table", title: "Table", run: () => setTab("table"), checked: tab === "table" },
    textTab: { id: "text", title: "Text", run: () => setTab("text"), checked: tab === "text" },
    problems: { id: "problems", title: "Problems", run: () => setTab("problems"), checked: tab === "problems" },
    select: { id: "tool-select", title: "Select and drag", keys: "Esc", icon: "select", run: () => vs.setTool("select"), checked: vs.tool === "select" },
    wire: { id: "tool-wire", title: "Place wire", keys: "W", icon: "wire", run: () => vs.setTool("wire"), checked: vs.tool === "wire" },
    check: { id: "check", title: "Goals and trust checks", icon: "check", run: () => setTab("checks") },
    solveNow: { id: "solve", title: "Solve", keys: "F5", icon: "play", run: solveNow, enabled: solveable },
    live: { id: "live", title: "Live mode: solve as you edit", icon: "bolt", run: () => res.setLiveMode(!res.liveMode), checked: res.liveMode },
    pinA: { id: "pin-a", title: "Pin the results as A", run: () => res.pin("a"), enabled: !!res.full },
    pinB: { id: "pin-b", title: "Pin the results as B", run: () => res.pin("b"), enabled: !!res.full },
    showCurrents: { id: "currents", title: "Show currents on the wires", icon: "current", run: () => vs.toggle("currents"), checked: vs.display.currents },
    showPattern: { id: "pattern", title: "Show the 3D pattern", icon: "pattern", run: () => vs.toggle("pattern"), checked: vs.display.pattern },
    updates: { id: "updates", title: "Updates and version…", run: () => setUpdatesOpen(true) },
    checkUpdates: {
      id: "check-updates",
      title: "Check for updates",
      run: () => {
        void commands.updateCheck();
        setUpdatesOpen(true);
      },
    },
  } satisfies Record<string, Command>;

  const menus: Menu[] = [
    { title: "File", items: [c.new, c.open, "-", c.save, c.saveAs, "-", c.close] },
    { title: "Edit", items: [c.undo, c.redo, "-", c.del, "-", c.palette] },
    { title: "View", items: [c.v3d, c.vFront, c.vSide, c.vTop, "-", c.fit, "-", c.grid, c.axes, c.points, c.ticks, c.showCurrents, c.showPattern, "-", c.table, c.textTab, c.problems] },
    { title: "Place", items: [c.wire] },
    { title: "Inspect", items: [c.solveNow, c.live, "-", c.check, "-", c.pinA, c.pinB] },
    { title: "Help", items: [c.updates, c.checkUpdates] },
  ];
  const all: Command[] = Object.values(c);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const t = e.target as HTMLElement | null;
      const typing = !!t && (t.tagName === "INPUT" || t.tagName === "TEXTAREA" || t.isContentEditable);
      const mod = e.ctrlKey || e.metaKey;
      const go = (f: () => void) => (e.preventDefault(), f());
      if (palette) {
        if (mod && e.key.toLowerCase() === "k") e.preventDefault();
        return;
      }
      if (mod) {
        const field = !!t && t.hasAttribute("data-draft");
        const k = e.key.toLowerCase();
        if (k === "k") go(() => setPalette(true));
        else if ((k === "z" || k === "y") && field) return;
        else if (k === "z" && e.shiftKey) go(actions.redo);
        else if (k === "z") go(actions.undo);
        else if (k === "y") go(actions.redo);
        else if (k === "s") go(() => actions.save(e.shiftKey));
        else if (k === "o") go(() => actions.openProject());
        else if (k === "n") go(actions.newProject);
        return;
      }
      // Single keys, as in EDA tools, only when not typing.
      if (e.key === "F5") return go(solveNow);
      if (typing || e.altKey) return;
      if (e.key === "Home") go(vs.zoomFit);
      else if (e.key === "Escape") vs.setTool("select");
      else if (e.key === "w" || e.key === "W") go(() => vs.setTool("wire"));
      else if (e.key === "Delete") go(deleteSelected);
      else if (e.key === "1") go(() => vs.setView("3d"));
      else if (e.key === "2") go(() => vs.setView("front"));
      else if (e.key === "3") go(() => vs.setView("side"));
      else if (e.key === "4") go(() => vs.setView("top"));
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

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
      <MenuBar menus={menus} />
      <header className="toolbar" role="toolbar" aria-label="Main toolbar">
        <ToolButton cmd={c.new} />
        <ToolButton cmd={c.open} />
        <ToolButton cmd={c.save} />
        <span className="tsep" />
        <ToolButton cmd={c.undo} />
        <ToolButton cmd={c.redo} />
        <span className="tsep" />
        <ToolButton cmd={c.v3d} />
        <ToolButton cmd={c.vFront} />
        <ToolButton cmd={c.vSide} />
        <ToolButton cmd={c.vTop} />
        <ToolButton cmd={c.fit} />
        <span className="tsep" />
        <ToolButton cmd={c.del} />
        <span className="tsep" />
        <ToolButton cmd={c.solveNow} />
        <ToolButton cmd={c.live} />
        <ToolButton cmd={c.check} />
        <span className="spacer" />
        <span className="doc-title" title={project?.path ?? "Not saved yet"}>
          {project?.name ?? ""}
          {project?.dirty && <span className="dirty" title="Unsaved changes"> ●</span>}
        </span>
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
      <main className="body" style={{ gridTemplateColumns: `${sizes.left}px 5px minmax(0, 1fr) 5px ${sizes.right}px` }}>
        <section className="dock">
          <h2 className="dock-title">Model</h2>
          <ModelTree />
        </section>
        <Splitter axis="x" sign={1} value={sizes.left} onChange={(v) => setSize("left", v)} onReset={() => setSize("left", DEFAULT_SIZES.left)} label="Resize the model panel" />
        <section className="center" style={{ gridTemplateRows: `minmax(0, 1fr) 5px ${sizes.bottom}px` }}>
          <div className="canvas-row">
            <div className="vtoolbar" role="toolbar" aria-label="Display">
              <ToolButton cmd={c.grid} />
              <ToolButton cmd={c.axes} />
              <ToolButton cmd={c.points} />
              <ToolButton cmd={c.ticks} />
              <ToolButton cmd={c.showCurrents} />
              <ToolButton cmd={c.showPattern} />
            </div>
            <View3D />
            <div className="vtoolbar" role="toolbar" aria-label="Tools">
              <ToolButton cmd={c.select} />
              <ToolButton cmd={c.wire} />
            </div>
          </div>
          <Splitter axis="y" sign={-1} value={sizes.bottom} onChange={(v) => setSize("bottom", v)} onReset={() => setSize("bottom", DEFAULT_SIZES.bottom)} label="Resize the bottom panel" />
          <div className="bottom">
            <nav className="tabs" role="tablist">
              {TABS.map(({ id: t, title }) => (
                <button key={t} role="tab" aria-selected={tab === t} className={`${tab === t ? "active" : ""} ${t === "swr" ? "tab-gap" : ""}`} onClick={() => setTab(t)}>
                  {title}
                  {t === "problems" && counts.e + counts.w > 0 && <span className={`badge ${counts.e ? "bad" : "warnc"}`}>{counts.e + counts.w}</span>}
                  {t === "checks" && res.full?.trust && (
                    <span className={`badge ${res.full.trust.checks.some((x) => x.passed === false) ? "bad" : ""}`}>
                      {res.full.trust.checks.some((x) => x.passed === false) ? "!" : "✓"}
                    </span>
                  )}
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
              {!["table", "text", "problems"].includes(tab) && <ResultsTabBody tab={tab as ResultsTab} />}
            </div>
          </div>
        </section>
        <Splitter axis="x" sign={-1} value={sizes.right} onChange={(v) => setSize("right", v)} onReset={() => setSize("right", DEFAULT_SIZES.right)} label="Resize the properties panel" />
        <section className="dock">
          <h2 className="dock-title">Properties</h2>
          <Inspector />
        </section>
      </main>
      <footer className="status">
        <CursorReadout units={project?.units ?? "m"} />
        <span className="ssep" />
        <span>
          {project?.segments.length ?? 0} segments{project && project.f_max > 0 && <span className="muted"> at {frequency(project.f_max)}</span>}
        </span>
        <span className="ssep" />
        {counts.e + counts.w === 0 ? (
          <span className="okc">no problems</span>
        ) : (
          <button className="link status-link" onClick={() => setTab("problems")}>
            {counts.e > 0 && <span className="bad">{counts.e} error{counts.e > 1 ? "s" : ""}</span>}
            {counts.e > 0 && counts.w > 0 && ", "}
            {counts.w > 0 && <span className="warnc">{counts.w} warning{counts.w > 1 ? "s" : ""}</span>}
          </button>
        )}
        <span className="ssep" />
        <SolveStatus onChecks={() => setTab("checks")} />
        <span className="spacer" />
        <UpdatePill state={updates.state} onOpen={() => setUpdatesOpen(true)} />
        <span title={project?.engine ? `Solver engine: ${project.engine}` : "The solver engine"}>
          {project?.engine
            ? project.engine.replace(/\s*\(.*\)\s*$/, "")
            : project?.engine_checked
              ? <span className="bad">nec2c not found</span>
              : "looking for nec2c…"}
        </span>
        <span className="ssep" />
        <span className="muted path" title={project?.path ?? undefined}>
          {project?.path ?? "not saved"}
        </span>
      </footer>
      {palette && <Palette commands={all} onClose={() => setPalette(false)} />}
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

/** The status bar's solve state: progress, time, approximations, convergence. */
function SolveStatus({ onChecks }: { onChecks: () => void }) {
  const { current, full, liveMode } = useResults();
  const r = current;
  if (!r) return <span className="muted">{liveMode ? "live mode on" : "not solved"}</span>;
  const secs = (ms: number) => (ms < 1000 ? `${Math.round(ms)} ms` : `${(ms / 1000).toFixed(1)} s`);
  const notes = [r.approx_ground && "approx. ground", r.segments < r.design_segments && `coarse mesh (${r.segments} seg)`].filter(Boolean).join(", ");
  if (r.state === "failed") return <span className="bad" title={r.error ?? undefined}>solve failed</span>;
  // The convergence badge belongs to the solve on screen: only when the latest run is that full solve.
  const conv = r.mode === "full" && full?.run === r.run ? full.trust?.converged : undefined;
  return (
    <span className="solve-status">
      {r.state === "sweeping" && `solving ${r.done}/${r.total}…`}
      {r.state === "pattern" && "pattern…"}
      {r.state === "checking" && "checking…"}
      {r.state === "done" && (r.mode === "live" ? `live ${secs(r.elapsed_ms)}` : `solved in ${secs(r.elapsed_ms)}${r.cached ? ` (${r.cached} cached)` : ""}`)}
      {notes && <span className="warnc"> · {notes}</span>}
      {conv !== undefined && conv !== null && (
        <button className={`link status-link ${conv ? "okc" : "warnc"}`} onClick={onChecks}>
          {" "}
          · {conv ? "✓ converged" : "⚠ not converged"}
        </button>
      )}
    </span>
  );
}

export default function App() {
  const store = useProjectStore();
  const view = useViewStateRoot();
  const results = useResultsRoot();
  return (
    <StoreContext.Provider value={store}>
      <ViewContext.Provider value={view}>
        <ResultsContext.Provider value={results}>
          <Shell />
        </ResultsContext.Provider>
      </ViewContext.Provider>
    </StoreContext.Provider>
  );
}
