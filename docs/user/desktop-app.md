# The desktop app

The Sommerfeld app edits the same `.sfd` files as the CLI, with the same core underneath. The file is always the source of truth: every change you make in the app is written into the text, keeping your comments and layout, and edits to the file made elsewhere (your editor, `git pull`) appear in the app.

## Installing (no admin rights)

On Windows, run the installer. It installs for you alone, in `%LOCALAPPDATA%\Programs\Sommerfeld`, and never asks for administrator rights. It registers `.sfd` files for your account only, so double-clicking a design opens it in Sommerfeld. The uninstaller removes the program; your designs stay where you saved them.

macOS and Linux packages arrive with the first nightly builds.

## The window

- **Model tree** (left): parameters, with a slider for any parameter that has `min` and `max`; named points; wires, arcs and helices; sources, loads, transmission lines, analyses, goals; the ground.
- **3D view** (centre): the segmented geometry. Drag to orbit, right-drag to pan, scroll to zoom; the buttons switch to front, side and top views, and **Fit** brings the whole model back into view. The camera stays where you put it while you edit. Click a wire to select it.
- **Inspector** (right): the selected wire's or parameter's values as written in the file. Type a number or an expression (`0.25*lambda`, `@feed`, `[0, 0, h]`) and press Enter; expressions are quoted for you in the file. Escape cancels.
- **Table**: every wire in a spreadsheet; cells accept expressions. Emptying a cell removes the key, so it takes its default (automatic segments, perfect conductor). Copies made by transforms are shown but edited through their original.
- **Text**: the live `.sfd` text. Edits apply after a short pause; problems are underlined, with the explanation on hover. While the text has errors, the tree, table and 3D view keep showing the last version that worked, dimmed.
- **Problems**: the model checks (see [checks.md](checks.md)); click one to jump to it in the text.

Undo and redo (Ctrl+Z, Ctrl+Shift+Z or Ctrl+Y) cover every change, whether made in the tree, the table, the inspector or the text. One slider drag is one undo step. Ctrl+K opens the command palette; Ctrl+S saves, Ctrl+O opens, Ctrl+N starts a new design.

New, Open and closing the window ask before discarding unsaved changes, and so does a design handed over from another launch.

If the file changes on disk while you have unsaved changes, the app asks whether to use the file on disk or keep yours. Without unsaved changes it simply reloads (and the reload can be undone).

## Opening designs from anywhere

A second launch never starts a second copy: double-clicking another design, or running `sommerfeld open design.sfd`, hands the file to the running app and brings its window forward.

The installed app can also make the `sommerfeld` command available in terminals. It writes a small launcher script into its own folder for your account, and offers once to add that folder to your user PATH, showing what it will change before doing it. The launcher prints a clear message if the app has moved or been removed.
