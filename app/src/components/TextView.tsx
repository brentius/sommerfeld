// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

// The live .sfd text with two-way sync (spec section 9.2). Typing is sent to
// the core after a short pause; changes made elsewhere (the tree, the table,
// undo, the file on disk) replace the text here. CodeMirror's own undo
// history is not used: undo and redo go through the core's edit log, so they
// behave the same everywhere (spec section 3.4).

import { forwardRef, useEffect, useImperativeHandle, useRef } from "react";
import { EditorState } from "@codemirror/state";
import { EditorView, drawSelection, highlightActiveLine, keymap, lineNumbers } from "@codemirror/view";
import { defaultKeymap, indentWithTab } from "@codemirror/commands";
import { HighlightStyle, StreamLanguage, syntaxHighlighting, bracketMatching } from "@codemirror/language";
import { tags as t } from "@lezer/highlight";
import { toml } from "@codemirror/legacy-modes/mode/toml";
import { lintGutter, setDiagnostics, type Diagnostic } from "@codemirror/lint";
import { useStore } from "../store";
import { byteToIndex, diffRange } from "../util";

export type TextViewHandle = { jump: (startByte: number, endByte: number) => void };

const PAUSE_MS = 350;

/** Colours from the app's CSS variables, so the editor follows the light and dark themes. */
const theme = EditorView.theme({
  "&": { height: "100%", color: "var(--text)", backgroundColor: "var(--bg)" },
  ".cm-scroller": { fontFamily: "var(--mono)" },
  ".cm-content": { caretColor: "var(--text)" },
  ".cm-cursor, .cm-dropCursor": { borderLeftColor: "var(--text)" },
  "&.cm-focused > .cm-scroller > .cm-selectionLayer .cm-selectionBackground, .cm-selectionBackground": {
    backgroundColor: "var(--selection)",
  },
  ".cm-activeLine": { backgroundColor: "var(--active-line)" },
  ".cm-gutters": { backgroundColor: "var(--panel)", color: "var(--muted)", borderRight: "1px solid var(--line)" },
  ".cm-activeLineGutter": { backgroundColor: "var(--active-line)" },
  ".cm-tooltip": { backgroundColor: "var(--panel)", color: "var(--text)", border: "1px solid var(--line)" },
  ".cm-diagnostic": { whiteSpace: "pre-wrap", maxWidth: "520px" },
});

const highlight = HighlightStyle.define([
  { tag: t.comment, color: "var(--syn-comment)", fontStyle: "italic" },
  { tag: t.string, color: "var(--syn-string)" },
  { tag: t.number, color: "var(--syn-number)" },
  { tag: t.atom, color: "var(--syn-atom)" },
  { tag: t.propertyName, color: "var(--syn-key)" },
  { tag: t.bracket, color: "var(--muted)" },
]);

export const TextView = forwardRef<TextViewHandle>(function TextView(_, ref) {
  const { project, actions, setFlush } = useStore();
  const host = useRef<HTMLDivElement>(null);
  const view = useRef<EditorView | null>(null);
  const pending = useRef<number | null>(null);
  const remote = useRef(false);

  useEffect(() => {
    const v = new EditorView({
      parent: host.current!,
      state: EditorState.create({
        doc: project?.text ?? "",
        extensions: [
          lineNumbers(),
          drawSelection(),
          highlightActiveLine(),
          bracketMatching(),
          StreamLanguage.define(toml),
          syntaxHighlighting(highlight),
          lintGutter(),
          keymap.of([...defaultKeymap, indentWithTab]),
          EditorView.updateListener.of((u) => {
            if (!u.docChanged || remote.current) return;
            if (pending.current) window.clearTimeout(pending.current);
            pending.current = window.setTimeout(() => {
              pending.current = null;
              actions.edit({ kind: "replace_text", text: u.view.state.doc.toString() });
            }, PAUSE_MS);
          }),
          theme,
        ],
      }),
    });
    view.current = v;
    // Undo, redo and save first send typing that is still waiting for the pause.
    setFlush(() => {
      if (pending.current == null) return;
      window.clearTimeout(pending.current);
      pending.current = null;
      actions.edit({ kind: "replace_text", text: v.state.doc.toString() });
    });
    return () => {
      setFlush(null);
      v.destroy();
    };
    // The editor is created once; later text arrives through the effect below.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // Text changed elsewhere: replace it here, keeping the cursor where it can be.
  useEffect(() => {
    const v = view.current;
    if (!v || !project || pending.current) return;
    const current = v.state.doc.toString();
    if (current !== project.text) {
      remote.current = true;
      v.dispatch({ changes: diffRange(current, project.text) });
      remote.current = false;
    }
  }, [project?.text]);

  // Diagnostics as inline marks.
  useEffect(() => {
    const v = view.current;
    if (!v || !project) return;
    const text = v.state.doc.toString();
    if (text !== project.text) return;
    const diags: Diagnostic[] = project.diagnostics
      .filter((d) => d.span)
      .map((d) => {
        const from = byteToIndex(text, d.span!.start);
        const to = Math.max(from + 1, byteToIndex(text, d.span!.end));
        return {
          from: Math.min(from, text.length),
          to: Math.min(to, text.length),
          severity: d.severity === "info" ? "info" : (d.severity as "error" | "warning"),
          message: `${d.message}${d.help ? `\n${d.help}` : ""}\n\n${d.why}`,
          source: d.code,
        };
      });
    v.dispatch(setDiagnostics(v.state, diags));
  }, [project?.diagnostics, project?.text]);

  useImperativeHandle(ref, () => ({
    jump: (start, end) => {
      const v = view.current;
      if (!v) return;
      const text = v.state.doc.toString();
      const from = byteToIndex(text, start);
      const to = byteToIndex(text, end);
      v.dispatch({ selection: { anchor: from, head: to }, scrollIntoView: true });
      v.focus();
    },
  }));

  return <div className="textview" ref={host} aria-label="Design text" />;
});
