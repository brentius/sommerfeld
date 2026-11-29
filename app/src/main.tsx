// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import App from "./App";
import { Recover } from "./components/Recover";
import { commands } from "./bindings";
import "./styles.css";

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <Recover>
      <App />
    </Recover>
  </StrictMode>,
);

// Reveal the window only once the real layout has painted (spec section 9.5):
// the first animation frame runs before that paint, the second after it.
let ready = false;
const reveal = () => {
  if (ready) return;
  ready = true;
  commands.appReady().then(
    (r) => console.info(`window shown after ${(r.window_shown_ms ?? 0).toFixed(0)} ms`),
    () => {},
  );
};
requestAnimationFrame(() => requestAnimationFrame(reveal));
// WebKit (macOS and Linux) doesn't run animation frames in a hidden window,
// so there the frames never come: shortly after React's first commit, show
// the window anyway (it paints on the theme-matched background straight away).
// WebView2 keeps rendering while hidden and gets there first.
// Not a timer: WebKit stretches timers in hidden windows to about a second.
// A message-channel task runs as soon as the commit's work is done.
window.addEventListener(
  "sommerfeld-first-commit",
  () => {
    const channel = new MessageChannel();
    channel.port1.onmessage = reveal;
    channel.port2.postMessage(null);
  },
  { once: true },
);
