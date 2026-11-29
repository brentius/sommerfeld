// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

// The results tabs (spec 9.2): SWR and return loss, impedance, Smith chart,
// pattern cuts, currents, and the goals and trust checks. Every plot shows
// the current solve, the previous one as a ghost, and pinned snapshots A and B.

import { useMemo, useState } from "react";
import { useResults, type Results } from "../results";
import { useStore } from "../store";
import { LinePlot, Legend, PlotFrame, PolarPlot, SmithChart, type Series } from "./Plots";
import { sig, unitFactor } from "../util";

export type ResultsTab = "swr" | "impedance" | "smith" | "pattern" | "currents" | "checks";

const MHZ = (f: number) => `${sig(f / 1e6, 5)}`;

type Run = { key: string; label: string; color: string; dash?: string; opacity?: number; r: Results };

/** The runs every plot shows: current (or the live point), the ghost, A, B. */
function useRuns(): { runs: Run[]; liveRun: Results | null } {
  const { current, full, ghost, live, pins } = useResults();
  const shown = current && current.mode === "full" && current.ports.some((p) => p.points.length) ? current : full;
  const runs: Run[] = [];
  // While dragging, the last full sweep is out of date: drawn dashed under the live point.
  if (shown) runs.push(live ? { key: "now", label: "Last full solve", color: "var(--series-1)", dash: "5 4", opacity: 0.6, r: shown } : { key: "now", label: "This design", color: "var(--series-1)", r: shown });
  if (ghost && shown && ghost.run !== shown.run && !live) runs.push({ key: "ghost", label: "Previous solve", color: "var(--series-1)", dash: "5 4", opacity: 0.45, r: ghost });
  if (pins.a) runs.push({ key: "a", label: pins.a.label, color: "var(--series-2)", r: pins.a.results });
  if (pins.b) runs.push({ key: "b", label: pins.b.label, color: "var(--series-3)", r: pins.b.results });
  return { runs, liveRun: live };
}

function CompareBar() {
  const { pins, pin, unpin, full } = useResults();
  return (
    <div className="compare-bar">
      <span className="muted">Compare:</span>
      {(["a", "b"] as const).map((s) =>
        pins[s] ? (
          <button key={s} className="chip" onClick={() => unpin(s)} title="Unpin">
            <span className="tt-swatch" style={{ background: s === "a" ? "var(--series-2)" : "var(--series-3)" }} /> {pins[s]!.label} ×
          </button>
        ) : (
          <button key={s} className="chip" disabled={!full} onClick={() => pin(s)} title="Keep the latest full solve as a snapshot to compare against">
            Pin as {s.toUpperCase()}
          </button>
        ),
      )}
    </div>
  );
}

function Empty({ what }: { what: string }) {
  const { current, liveMode, solve } = useResults();
  if (current && (current.state === "failed" || current.error))
    return <div className="plot-empty"><span className="bad">{current.error}</span></div>;
  if (current && current.state !== "done") return <div className="plot-empty muted">Solving…</div>;
  return (
    <div className="plot-empty muted">
      No {what} yet. {liveMode ? "Edit the design or " : ""}
      <button className="link" onClick={() => solve("full")}>
        solve now (F5)
      </button>
      .
    </div>
  );
}

function SwrTab() {
  const { runs, liveRun } = useRuns();
  const port = (r: Results) => r.ports[0];
  const live = liveRun && port(liveRun) ? port(liveRun).points : [];
  if (!runs.length && !live.length) return <Empty what="results" />;
  const swr: Series[] = runs.map((r) => ({ label: r.label, color: r.color, dash: r.dash, opacity: r.opacity, points: (port(r.r)?.points ?? []).map((p) => [p.f, Math.min(p.swr, 20)]) }));
  const rl: Series[] = runs.map((r) => ({ label: r.label, color: r.color, dash: r.dash, opacity: r.opacity, points: (port(r.r)?.points ?? []).map((p) => [p.f, p.rl]) }));
  if (live.length) {
    swr.push({ label: "Live", color: "var(--series-1)", points: live.map((p) => [p.f, Math.min(p.swr, 20)]), dots: true });
    rl.push({ label: "Live", color: "var(--series-1)", points: live.map((p) => [p.f, p.rl]), dots: true });
  }
  const z0 = runs[0] ? port(runs[0].r)?.z0 : undefined;
  return (
    <div className="plots two">
      <PlotFrame title={`SWR${z0 ? ` (${sig(z0, 3)} Ω)` : ""}`} legend={<Legend series={swr} />}>
        <LinePlot series={swr} xFmt={MHZ} yFmt={(y) => sig(y, 3)} xLabel="MHz" yLabel="SWR" yMin={1} refY={[{ y: 2, label: "2:1" }]} />
      </PlotFrame>
      <PlotFrame title="Return loss" legend={<Legend series={rl} />}>
        <LinePlot series={rl} xFmt={MHZ} yFmt={(y) => sig(y, 3)} xLabel="MHz" yLabel="dB" yMin={0} />
      </PlotFrame>
    </div>
  );
}

function ImpedanceTab() {
  const { runs } = useRuns();
  if (!runs.length) return <Empty what="impedance" />;
  // R and X share one unit (ohms), so one plot: hue is the quantity, line style the run.
  const styles = ["", "5 4", "2 3", "8 3 2 3"];
  const series: Series[] = runs.flatMap((r, i) => {
    const pts = r.r.ports[0]?.points ?? [];
    const suffix = runs.length > 1 ? ` · ${r.label}` : "";
    return [
      { label: `R${suffix}`, color: "var(--series-1)", dash: styles[i], opacity: r.opacity, points: pts.map((p) => [p.f, p.r] as [number, number]) },
      { label: `X${suffix}`, color: "var(--series-2)", dash: styles[i], opacity: r.opacity, points: pts.map((p) => [p.f, p.x] as [number, number]) },
    ];
  });
  return (
    <div className="plots">
      <PlotFrame title="Impedance (R + jX)" legend={<Legend series={series} />}>
        <LinePlot series={series} xFmt={MHZ} yFmt={(y) => sig(y, 4)} xLabel="MHz" yLabel="Ω" refY={[{ y: 0, label: "X = 0" }]} />
      </PlotFrame>
    </div>
  );
}

function SmithTab() {
  const { runs, liveRun } = useRuns();
  if (!runs.length && !liveRun) return <Empty what="impedance" />;
  const info = (p: Results["ports"][number]["points"][number]) => [
    `${MHZ(p.f)} MHz`,
    `Z = ${sig(p.r, 4)} ${p.x < 0 ? "−" : "+"} j${sig(Math.abs(p.x), 4)} Ω`,
    `SWR ${sig(p.swr, 3)} · RL ${sig(p.rl, 3)} dB`,
  ];
  const series = runs.map((r) => ({
    label: r.label,
    color: r.color,
    dash: r.dash,
    opacity: r.opacity,
    points: (r.r.ports[0]?.points ?? []).map((p) => ({ g: [p.gamma_re, p.gamma_im] as [number, number], info: info(p) })),
  }));
  if (liveRun?.ports[0]) series.push({ label: "Live", color: "var(--series-1)", marker: true, points: liveRun.ports[0].points.map((p) => ({ g: [p.gamma_re, p.gamma_im] as [number, number], info: info(p) })) } as never);
  const z0 = runs[0]?.r.ports[0]?.z0 ?? liveRun?.ports[0]?.z0;
  return (
    <div className="plots">
      <PlotFrame title={`Smith chart${z0 ? ` (normalized to ${sig(z0, 3)} Ω)` : ""}`} legend={<Legend series={series} />}>
        <SmithChart series={series} detail="The dot marks the lowest frequency." />
      </PlotFrame>
    </div>
  );
}

/** The two standard cuts: azimuth at the peak's elevation, elevation at the peak's azimuth. */
function cuts(r: Results) {
  const p = r.pattern;
  if (!p) return null;
  const nt = p.thetas.length;
  const np = p.phis.length;
  const near = (v: number[], x: number) => v.reduce((b, y, i) => (Math.abs(y - x) < Math.abs(v[b] - x) ? i : b), 0);
  const ti = near(p.thetas, p.peak_theta);
  const pi = near(p.phis, p.peak_phi);
  const az: [number, number][] = p.phis.map((phi, j) => [phi, p.gain_dbi[ti * np + j]]);
  // Elevation: theta along the peak's azimuth and the opposite one, as elevation angle 0..360.
  const back = near(p.phis, (p.peak_phi + 180) % 360);
  const el: [number, number][] = [];
  for (let i = 0; i < nt; i++) el.push([90 - p.thetas[i], p.gain_dbi[i * np + pi]]);
  for (let i = nt - 1; i >= 0; i--) el.push([90 + p.thetas[i], p.gain_dbi[i * np + back]]);
  return { az, el: el.map(([a, g]) => [((a % 360) + 360) % 360, g] as [number, number]).sort((a, b) => a[0] - b[0]), elevation: 90 - p.thetas[ti], azimuth: p.phis[pi] };
}

function PatternTab() {
  const { runs } = useRuns();
  const withPattern = runs.filter((r) => r.r.pattern);
  if (!withPattern.length) return <Empty what="pattern" />;
  const main = withPattern[0].r;
  const c = cuts(main)!;
  const p = main.pattern!;
  const series = (k: "az" | "el") => withPattern.map((r) => ({ label: r.label, color: r.color, dash: r.dash, opacity: r.opacity, points: cuts(r.r)![k] }));
  const az = series("az");
  const el = series("el");
  // Values within 0.005 of zero are zero (a symmetric pattern's front-to-back comes out as 1e-15 dB).
  const f = (x: number | null | undefined, unit: string, d = 3) =>
    x === null || x === undefined ? "—" : `${Math.abs(x) < 0.005 ? "0" : sig(x, d)}${unit === "°" ? "" : " "}${unit}`;
  return (
    <div className="plots three">
      <PlotFrame title={`Azimuth at ${sig(c.elevation, 3)}° elevation · ${MHZ(p.frequency)} MHz · dBi`} legend={<Legend series={az} />}>
        <PolarPlot series={az} zeroAt="right" angleLabel={(a) => `${sig(a, 3)}°`} />
      </PlotFrame>
      <PlotFrame title={`Elevation at ${sig(c.azimuth, 3)}° azimuth · dBi`} legend={<Legend series={el} />}>
        <PolarPlot series={el} zeroAt="right" angleLabel={(a) => `${sig(a <= 180 ? a : a - 360, 3)}°`} />
      </PlotFrame>
      <div className="metrics">
        <h4>At {MHZ(p.frequency)} MHz</h4>
        <dl>
          <dt>Peak gain</dt>
          <dd>{f(p.peak_dbi, "dBi")}</dd>
          <dt>Directivity</dt>
          <dd>{f(p.directivity_dbi, "dBi")}</dd>
          <dt>Efficiency</dt>
          <dd>{f(p.efficiency * 100, "%")}</dd>
          <dt>Peak direction</dt>
          <dd>
            θ {sig(p.peak_theta, 3)}°, φ {sig(p.peak_phi, 3)}°
          </dd>
          <dt>Takeoff angle</dt>
          <dd>{f(p.takeoff, "°")}</dd>
          <dt>Front-to-back</dt>
          <dd>{f(p.front_to_back_db, "dB")}</dd>
          <dt>Beamwidth (az / el)</dt>
          <dd>
            {f(p.beamwidth_az, "°")} / {f(p.beamwidth_el, "°")}
          </dd>
          <dt>RHCP / LHCP</dt>
          <dd>
            {f(p.rhcp_dbi, "dBic")} / {f(p.lhcp_dbi, "dBic")}
          </dd>
        </dl>
      </div>
    </div>
  );
}

function CurrentsTab() {
  const { project, selection } = useStore();
  const { runs, liveRun } = useRuns();
  const shown = liveRun ?? runs[0]?.r;
  const elements = useMemo(() => [...new Set((shown?.currents ?? []).map((c) => c.element))], [shown]);
  const [picked, setPicked] = useState<string | null>(null);
  if (!shown || !shown.currents.length) return <Empty what="currents" />;
  const sel = selection?.kind === "element" ? selection.id : null;
  const element = picked && elements.includes(picked) ? picked : sel && elements.includes(sel) ? sel : elements[0];
  const f = unitFactor(project?.units ?? "m");
  const along = (r: Results): [number, number][] => {
    let d = 0;
    return r.currents
      .filter((c) => c.element === element)
      .map((c) => {
        const len = Math.hypot(c.end[0] - c.start[0], c.end[1] - c.start[1], c.end[2] - c.start[2]);
        const mid = d + len / 2;
        d += len;
        return [mid / f, c.magnitude * 1e3] as [number, number];
      });
  };
  const series: Series[] = [
    { label: liveRun ? "Live" : "This design", color: "var(--series-1)", points: along(shown) },
    ...runs.filter((r) => r.key !== "now" && r.r.currents.length).map((r) => ({ label: r.label, color: r.color, dash: r.dash, opacity: r.opacity, points: along(r.r) })),
  ];
  return (
    <div className="plots">
      <PlotFrame
        title={`Current along ${element} · ${shown.currents_frequency ? `${MHZ(shown.currents_frequency)} MHz` : ""} · 1 V source`}
        legend={
          <span className="row-gap">
            <Legend series={series} />
            <select className="field select" value={element} onChange={(e) => setPicked(e.target.value)} aria-label="Element">
              {elements.map((e) => (
                <option key={e}>{e}</option>
              ))}
            </select>
          </span>
        }
      >
        <LinePlot series={series} xFmt={(x) => sig(x, 4)} yFmt={(y) => sig(y, 3)} xLabel={`distance from start (${project?.units ?? "m"})`} yLabel="|I| mA" yMin={0} />
      </PlotFrame>
    </div>
  );
}

function ChecksTab() {
  const { full, current } = useResults();
  const r = current?.mode === "full" && current.trust ? current : full;
  if (!r?.trust) {
    if (current?.mode === "full" && current.state === "checking") return <div className="plot-empty muted">Running the goals and trust checks…</div>;
    return <Empty what="checks" />;
  }
  return (
    <ul className="checks">
      {r.trust.checks.map((c) => (
        <li key={c.label} className={c.passed === true ? "ok" : c.passed === false ? "fail" : "na"}>
          <span className="check-icon" aria-hidden="true">
            {c.passed === true ? "✓" : c.passed === false ? "✗" : "–"}
          </span>
          <span className="check-label">{c.label}</span>
          <span className="check-state">{c.passed === true ? "passed" : c.passed === false ? "failed" : "not run"}</span>
          <span className="muted">{c.detail}</span>
        </li>
      ))}
    </ul>
  );
}

export function ResultsTabBody({ tab }: { tab: ResultsTab }) {
  return (
    <div className="results-tab">
      {tab !== "checks" && <CompareBar />}
      {tab === "swr" && <SwrTab />}
      {tab === "impedance" && <ImpedanceTab />}
      {tab === "smith" && <SmithTab />}
      {tab === "pattern" && <PatternTab />}
      {tab === "currents" && <CurrentsTab />}
      {tab === "checks" && <ChecksTab />}
    </div>
  );
}
