// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

// A few line icons, drawn inline so they follow the text colour in both themes.

const PATHS = {
  new: "M6 3h8l4 4v14H6zM14 3v4h4M12 11v6M9 14h6",
  open: "M3 7h6l2 2h10v10H3zM3 7v12",
  save: "M5 4h11l3 3v13H5zM8 4v5h7V4M8 20v-6h8v6",
  undo: "M9 14L4 9l5-5M4 9h10a6 6 0 0 1 0 12h-3",
  redo: "M15 14l5-5-5-5M20 9H10a6 6 0 0 0 0 12h3",
  command: "M9 6a3 3 0 1 0-3 3h12a3 3 0 1 0-3-3v12a3 3 0 1 0 3-3H6a3 3 0 1 0 3 3z",
  fit: "M4 9V4h5M20 9V4h-5M4 15v5h5M20 15v5h-5",
  select: "M5 3l14 8-6 1.5L10 19z",
  wire: "M5 19L19 5M5 19m-2 0a2 2 0 1 0 4 0a2 2 0 1 0-4 0M19 5m-2 0a2 2 0 1 0 4 0a2 2 0 1 0-4 0",
  grid: "M4 4h16v16H4zM4 9.3h16M4 14.6h16M9.3 4v16M14.6 4v16",
  axes: "M5 19V4M5 19h15M5 19l-3 3",
  points: "M7 7m-2 0a2 2 0 1 0 4 0a2 2 0 1 0-4 0M17 9m-2 0a2 2 0 1 0 4 0a2 2 0 1 0-4 0M11 17m-2 0a2 2 0 1 0 4 0a2 2 0 1 0-4 0",
  ticks: "M3 18L21 6M7 13.5l1.5 2M12 10.3l1.5 2M17 7l1.5 2",
  cube: "M12 3l8 4.5v9L12 21l-8-4.5v-9zM12 12l8-4.5M12 12v9M12 12L4 7.5",
  front: "M5 5h14v14H5zM5 12h14",
  side: "M5 5h14v14H5zM12 5v14",
  top: "M5 5h14v14H5zM9 9h6v6H9z",
  check: "M12 3l8 4v5c0 4.5-3.4 8.3-8 9-4.6-.7-8-4.5-8-9V7zM8.5 12l2.5 2.5 4.5-5",
  trash: "M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13M10 11v6M14 11v6",
  play: "M7 4l13 8-13 8z",
  bolt: "M13 2L4 14h7l-1 8 9-12h-7z",
  current: "M3 12h4l2-6 4 12 2-6h6",
  pattern: "M12 12m-3 0a3 3 0 1 0 6 0a3 3 0 1 0-6 0M12 3c5 0 9 4 9 9s-4 9-9 9M12 3C7 3 3 7 3 12",
  help: "M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18zM9.5 9.5a2.5 2.5 0 1 1 3.5 2.3c-.6.3-1 .9-1 1.6V14M12 17.5v.01",
} as const;

export type IconName = keyof typeof PATHS;

export function Icon({ name, size = 16 }: { name: IconName; size?: number }) {
  return (
    <svg className="icon" width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth={1.8} strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d={PATHS[name]} />
    </svg>
  );
}
