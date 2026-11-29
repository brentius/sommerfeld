// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

// Small SVG plots for the results tabs: a line plot, a Smith chart and a
// polar pattern plot. One y-axis per plot (two quantities of different scale
// get two plots), 2 px lines, a recessive grid, a legend whenever there are
// two or more series, and a hover readout on every plot.

import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { sig } from "../util";

export type Series = {
  label: string;
  color: string;
  points: [number, number][];
  dash?: string;
  opacity?: number;
  /** Mark these x values with dots (for example, a live single-frequency result). */
  dots?: boolean;
};

function useSize<T extends HTMLElement>(): [React.RefObject<T | null>, { w: number; h: number }] {
  const ref = useRef<T | null>(null);
  const [size, setSize] = useState({ w: 0, h: 0 });
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setSize({ w: el.clientWidth, h: el.clientHeight }));
    ro.observe(el);
    setSize({ w: el.clientWidth, h: el.clientHeight });
    return () => ro.disconnect();
  }, []);
  return [ref, size];
}

/** Round tick values covering [lo, hi]. */
export function niceTicks(lo: number, hi: number, count = 5): number[] {
  if (!(hi > lo)) return [lo];
  const raw = (hi - lo) / count;
  const p = Math.pow(10, Math.floor(Math.log10(raw)));
  const m = raw / p;
  const step = (m < 1.5 ? 1 : m < 3 ? 2 : m < 7 ? 5 : 10) * p;
  const out = [];
  for (let v = Math.ceil(lo / step - 1e-9) * step; v <= hi + step * 1e-9; v += step) out.push(Math.abs(v) < step * 1e-9 ? 0 : v);
  return out;
}

export function Legend({ series }: { series: Pick<Series, "label" | "color" | "dash" | "opacity" | "dots">[] }) {
  if (series.length < 2) return null;
  return (
    <div className="legend">
      {series.map((s) => (
        <span key={s.label} className="legend-item">
          <svg width="22" height="8" aria-hidden="true">
            {s.dots ? (
              <circle cx="11" cy="4" r="3.5" fill={s.color} />
            ) : (
              <line x1="1" y1="4" x2="21" y2="4" stroke={s.color} strokeWidth="2" strokeDasharray={s.dash} opacity={s.opacity ?? 1} />
            )}
          </svg>
          {s.label}
        </span>
      ))}
    </div>
  );
}

export function PlotFrame({ title, legend, children, empty }: { title: string; legend?: ReactNode; children: ReactNode; empty?: string }) {
  return (
    <figure className="plot">
      <figcaption>
        <span className="plot-title">{title}</span>
        {legend}
      </figcaption>
      {empty ? <div className="plot-empty muted">{empty}</div> : children}
    </figure>
  );
}

/**
 * A line plot. `primary` (index into series) is the one the hover snaps to;
 * the readout lists every series at that x.
 */
export function LinePlot({
  series,
  xFmt,
  yFmt,
  xLabel,
  yLabel,
  yMin,
  yMax,
  refY,
  primary = 0,
}: {
  series: Series[];
  xFmt: (x: number) => string;
  yFmt: (y: number) => string;
  xLabel: string;
  yLabel: string;
  yMin?: number;
  yMax?: number;
  refY?: { y: number; label: string }[];
  primary?: number;
}) {
  const [ref, { w, h }] = useSize<HTMLDivElement>();
  const [hover, setHover] = useState<number | null>(null);
  const all = series.flatMap((s) => s.points);
  if (!all.length) return <div ref={ref} className="plot-area" />;
  const xs = all.map((p) => p[0]);
  const ys = all.map((p) => p[1]).concat((refY ?? []).map((r) => r.y));
  let x0 = Math.min(...xs);
  let x1 = Math.max(...xs);
  if (x1 === x0) (x0 -= Math.abs(x0) * 0.01 || 1), (x1 += Math.abs(x1) * 0.01 || 1);
  let y0 = yMin ?? Math.min(...ys);
  let y1 = yMax ?? Math.max(...ys);
  if (y1 === y0) (y0 -= 1), (y1 += 1);
  const pad = (y1 - y0) * 0.06;
  if (yMin === undefined) y0 -= pad;
  if (yMax === undefined) y1 += pad;
  const m = { l: 52, r: 12, t: 20, b: 30 };
  const iw = Math.max(10, w - m.l - m.r);
  const ih = Math.max(10, h - m.t - m.b);
  const sx = (x: number) => m.l + ((x - x0) / (x1 - x0)) * iw;
  const sy = (y: number) => m.t + ih - ((Math.min(Math.max(y, y0), y1) - y0) / (y1 - y0)) * ih;
  const xt = niceTicks(x0, x1, Math.max(2, Math.floor(iw / 90)));
  const yt = niceTicks(y0, y1, Math.max(2, Math.floor(ih / 40)));
  const prim = series[primary]?.points ?? [];
  const hx = hover !== null ? prim[hover]?.[0] : undefined;
  const near = (s: Series, x: number) => s.points.reduce<[number, number] | null>((b, p) => (!b || Math.abs(p[0] - x) < Math.abs(b[0] - x) ? p : b), null);
  return (
    <div
      ref={ref}
      className="plot-area"
      onMouseMove={(e) => {
        if (!prim.length) return;
        const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
        const x = x0 + ((e.clientX - r.left - m.l) / iw) * (x1 - x0);
        let k = 0;
        prim.forEach((p, i) => Math.abs(p[0] - x) < Math.abs(prim[k][0] - x) && (k = i));
        setHover(k);
      }}
      onMouseLeave={() => setHover(null)}
    >
      {w > 0 && (
        <svg width={w} height={h} role="img" aria-label={`${yLabel} against ${xLabel}`}>
          {yt.map((y) => (
            <g key={`y${y}`}>
              <line className="grid-line" x1={m.l} x2={m.l + iw} y1={sy(y)} y2={sy(y)} />
              <text className="tick" x={m.l - 6} y={sy(y) + 4} textAnchor="end">
                {yFmt(y)}
              </text>
            </g>
          ))}
          {xt.map((x) => (
            <text key={`x${x}`} className="tick" x={sx(x)} y={m.t + ih + 16} textAnchor="middle">
              {xFmt(x)}
            </text>
          ))}
          <text className="axis-label" x={m.l + iw} y={h - 2} textAnchor="end">
            {xLabel}
          </text>
          <text className="axis-label" x={4} y={2} dominantBaseline="hanging">
            {yLabel}
          </text>
          {(refY ?? []).map((r) => (
            <g key={r.label}>
              <line className="ref-line" x1={m.l} x2={m.l + iw} y1={sy(r.y)} y2={sy(r.y)} />
              <text className="ref-label" x={m.l + iw - 4} y={sy(r.y) - 4} textAnchor="end">
                {r.label}
              </text>
            </g>
          ))}
          {series.map((s) =>
            s.points.length > 1 && !s.dots ? (
              <polyline
                key={s.label}
                fill="none"
                stroke={s.color}
                strokeWidth={2}
                strokeLinejoin="round"
                strokeDasharray={s.dash}
                opacity={s.opacity ?? 1}
                points={s.points.map(([x, y]) => `${sx(x)},${sy(y)}`).join(" ")}
              />
            ) : (
              s.points.map(([x, y], i) => <circle key={`${s.label}${i}`} cx={sx(x)} cy={sy(y)} r={4} fill={s.color} stroke="var(--bg)" strokeWidth={2} />)
            ),
          )}
          {hx !== undefined && (
            <>
              <line className="crosshair" x1={sx(hx)} x2={sx(hx)} y1={m.t} y2={m.t + ih} />
              {series.map((s) => {
                const p = near(s, hx);
                return p && <circle key={s.label} cx={sx(p[0])} cy={sy(p[1])} r={4} fill={s.color} stroke="var(--bg)" strokeWidth={2} opacity={s.opacity ?? 1} />;
              })}
            </>
          )}
        </svg>
      )}
      {hx !== undefined && (
        <div className="tooltip" style={{ left: Math.min(sx(hx) + 10, w - 170), top: m.t + 4 }}>
          <div className="tt-head">{xFmt(hx)}</div>
          {series.map((s) => {
            const p = near(s, hx);
            return (
              p && (
                <div key={s.label} className="tt-row">
                  <span className="tt-swatch" style={{ background: s.color, opacity: s.opacity ?? 1 }} />
                  <span className="tt-label">{s.label}</span>
                  <span className="tt-value">{yFmt(p[1])}</span>
                </div>
              )
            );
          })}
        </div>
      )}
    </div>
  );
}

/** A Smith chart of reflection coefficients; hovering shows the nearest point's details. */
export function SmithChart({
  series,
  detail,
}: {
  series: (Omit<Series, "points"> & { points: { g: [number, number]; info: string[] }[]; marker?: boolean })[];
  detail?: string;
}) {
  const [ref, { w, h }] = useSize<HTMLDivElement>();
  const [hover, setHover] = useState<{ s: number; i: number } | null>(null);
  const size = Math.max(40, Math.min(w, h) - 16);
  const R = size / 2;
  const cx = w / 2;
  const cy = h / 2;
  const X = (g: [number, number]) => cx + g[0] * R;
  const Y = (g: [number, number]) => cy - g[1] * R;
  // Constant-resistance circles and constant-reactance arcs.
  const rs = [0.2, 0.5, 1, 2, 5];
  const xsv = [0.2, 0.5, 1, 2, 5];
  return (
    <div
      ref={ref}
      className="plot-area"
      onMouseMove={(e) => {
        const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
        const mx = e.clientX - r.left;
        const my = e.clientY - r.top;
        let best: { s: number; i: number; d: number } | null = null;
        series.forEach((s, si) =>
          s.points.forEach((p, i) => {
            const d = Math.hypot(X(p.g) - mx, Y(p.g) - my);
            if (d < 24 && (!best || d < best.d)) best = { s: si, i, d };
          }),
        );
        setHover(best);
      }}
      onMouseLeave={() => setHover(null)}
    >
      {w > 0 && (
        <svg width={w} height={h} role="img" aria-label="Smith chart">
          <defs>
            <clipPath id="smith-clip">
              <circle cx={cx} cy={cy} r={R} />
            </clipPath>
          </defs>
          <circle className="smith-edge" cx={cx} cy={cy} r={R} />
          <g clipPath="url(#smith-clip)">
            <line className="grid-line" x1={cx - R} x2={cx + R} y1={cy} y2={cy} />
            {rs.map((r) => (
              <circle key={`r${r}`} className="grid-line" cx={cx + (r / (1 + r)) * R} cy={cy} r={R / (1 + r)} />
            ))}
            {xsv.flatMap((x) => [
              <circle key={`x${x}`} className="grid-line" cx={cx + R} cy={cy - R / x} r={R / x} />,
              <circle key={`-x${x}`} className="grid-line" cx={cx + R} cy={cy + R / x} r={R / x} />,
            ])}
          </g>
          {rs.map((r) => (
            <text key={`t${r}`} className="tick" x={cx + ((r - 1) / (r + 1)) * R + 3} y={cy - 3}>
              {r}
            </text>
          ))}
          {series.map((s, si) =>
            s.marker ? (
              s.points.map((p, i) => <circle key={`${si}m${i}`} cx={X(p.g)} cy={Y(p.g)} r={5} fill={s.color} stroke="var(--bg)" strokeWidth={2} />)
            ) : (
              <g key={si}>
                <polyline fill="none" stroke={s.color} strokeWidth={2} strokeDasharray={s.dash} opacity={s.opacity ?? 1} points={s.points.map((p) => `${X(p.g)},${Y(p.g)}`).join(" ")} />
                {s.points.length > 0 && <circle cx={X(s.points[0].g)} cy={Y(s.points[0].g)} r={3} fill={s.color} opacity={s.opacity ?? 1} />}
              </g>
            ),
          )}
          {hover && (
            <circle cx={X(series[hover.s].points[hover.i].g)} cy={Y(series[hover.s].points[hover.i].g)} r={5} fill="none" stroke="var(--text)" strokeWidth={2} />
          )}
        </svg>
      )}
      {hover && (
        <div className="tooltip" style={{ left: Math.min(X(series[hover.s].points[hover.i].g) + 12, w - 190), top: Math.max(4, Y(series[hover.s].points[hover.i].g) - 20) }}>
          <div className="tt-head">{series[hover.s].label}</div>
          {series[hover.s].points[hover.i].info.map((l) => (
            <div key={l} className="tt-row">
              {l}
            </div>
          ))}
        </div>
      )}
      {detail && <div className="plot-note muted">{detail}</div>}
    </div>
  );
}

/** A polar plot of gain (dBi) against angle; rings every 10 dB down to `floor` below the peak. */
export function PolarPlot({
  series,
  angleLabel,
  floor = 30,
  zeroAt = "top",
}: {
  series: (Omit<Series, "points"> & { points: [number, number][] })[];
  angleLabel: (deg: number) => string;
  floor?: number;
  zeroAt?: "top" | "right";
}) {
  const [ref, { w, h }] = useSize<HTMLDivElement>();
  const [hover, setHover] = useState<number | null>(null);
  const all = series.flatMap((s) => s.points.map((p) => p[1]));
  const max = all.length ? Math.ceil(Math.max(...all) / 5) * 5 : 0;
  const min = max - floor;
  const R = Math.max(20, Math.min(w, h) / 2 - 22);
  const cx = w / 2;
  const cy = h / 2;
  const rad = (g: number) => (Math.max(g, min) - min) / (max - min);
  const pos = (deg: number, g: number): [number, number] => {
    const a = ((zeroAt === "top" ? deg - 90 : deg) * Math.PI) / 180;
    const r = rad(g) * R;
    return [cx + r * Math.cos(a), cy + (zeroAt === "top" ? 1 : -1) * r * Math.sin(a)];
  };
  const prim = series[0]?.points ?? [];
  useEffect(() => setHover(null), [series.length]);
  return (
    <div
      ref={ref}
      className="plot-area"
      title="Rings: gain in dBi"
      onMouseMove={(e) => {
        if (!prim.length) return;
        const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
        const dx = e.clientX - r.left - cx;
        const dy = e.clientY - r.top - cy;
        let deg = (Math.atan2(zeroAt === "top" ? dy : -dy, dx) * 180) / Math.PI;
        if (zeroAt === "top") deg += 90;
        deg = ((deg % 360) + 360) % 360;
        let k = 0;
        const d = (a: number) => Math.min(Math.abs(a - deg), 360 - Math.abs(a - deg));
        prim.forEach((p, i) => d(p[0]) < d(prim[k][0]) && (k = i));
        setHover(k);
      }}
      onMouseLeave={() => setHover(null)}
    >
      {w > 0 && (
        <svg width={w} height={h} role="img" aria-label="Polar gain plot">
          {[0, 10, 20, 30].filter((d) => d <= floor).map((d) => (
            <g key={d}>
              <circle className={d === 0 ? "smith-edge" : "grid-line"} cx={cx} cy={cy} r={rad(max - d) * R} />
              <text className="tick ring" x={pos(202.5, max - d)[0]} y={pos(202.5, max - d)[1]} textAnchor="middle">
                {max - d}
              </text>
            </g>
          ))}
          {[0, 45, 90, 135, 180, 225, 270, 315].map((a) => {
            const [x, y] = pos(a, max);
            const [lx, ly] = pos(a, max + floor * 0.09);
            return (
              <g key={a}>
                <line className="grid-line" x1={cx} y1={cy} x2={x} y2={y} />
                <text className="tick" x={lx} y={ly + 4} textAnchor="middle">
                  {angleLabel(a)}
                </text>
              </g>
            );
          })}
          {series.map((s) => (
            <polygon
              key={s.label}
              fill="none"
              stroke={s.color}
              strokeWidth={2}
              strokeLinejoin="round"
              strokeDasharray={s.dash}
              opacity={s.opacity ?? 1}
              points={s.points.map(([a, g]) => pos(a, g).join(",")).join(" ")}
            />
          ))}
          {hover !== null && prim[hover] && (
            <circle cx={pos(prim[hover][0], prim[hover][1])[0]} cy={pos(prim[hover][0], prim[hover][1])[1]} r={4} fill={series[0].color} stroke="var(--bg)" strokeWidth={2} />
          )}
        </svg>
      )}
      {hover !== null && prim[hover] && (
        <div className="tooltip" style={{ left: 6, top: 6 }}>
          <div className="tt-head">{angleLabel(prim[hover][0])}</div>
          {series.map((s) => {
            const p = s.points.find((q) => Math.abs(q[0] - prim[hover][0]) < 1e-6);
            return (
              p && (
                <div key={s.label} className="tt-row">
                  <span className="tt-swatch" style={{ background: s.color, opacity: s.opacity ?? 1 }} />
                  <span className="tt-label">{s.label}</span>
                  <span className="tt-value">{sig(p[1], 3)} dBi</span>
                </div>
              )
            );
          })}
        </div>
      )}
    </div>
  );
}
