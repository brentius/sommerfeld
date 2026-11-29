# The desktop app

The Sommerfeld app edits the same `.sfd` files as the CLI, with the same core underneath. The file is always the source of truth: every change you make in the app is written into the text, keeping your comments and layout, and edits to the file made elsewhere (your editor, `git pull`) appear in the app.

## Installing (no admin rights)

On Windows, run the installer. It installs for you alone, in `%LOCALAPPDATA%\Programs\Sommerfeld`, and never asks for administrator rights. It registers `.sfd` files for your account only, so double-clicking a design opens it in Sommerfeld. The uninstaller removes the program; your designs stay where you saved them.

macOS: open the `.dmg` and drag Sommerfeld to Applications (your own `~/Applications` works without admin rights). Linux: the AppImage runs from anywhere in your home folder; the `.deb` installs system-wide. The downloads are on the project's GitHub Releases page.

### Stable and nightly

**Sommerfeld** is the stable release. **Sommerfeld Nightly** is built from the latest code, usually every day; it has its own (purple) icon, its own settings and the terminal command `sommerfeld-nightly`, and installs next to the stable app, so you can use both. Until the installers are code-signed, Windows warns about an unknown publisher (choose **More info**, then **Run anyway**) and macOS asks you to right-click the app and choose **Open** the first time.

## Updates

Sommerfeld updates itself, quietly. It checks GitHub shortly after it starts and every few hours, downloads a new version in the background, and shows **Update ready** in the status bar. The update installs when you quit, or straight away with **Restart to update** (click the pill, or Ctrl+K, "Updates"). It never installs over unsaved changes: you're asked to save first, and cancelling cancels the update. The dialog shows the release notes of every version you'd skip. A check is an anonymous request to GitHub; it sends nothing about you or your designs.

Each app only updates forward on its own channel: the stable app never turns into a nightly, and a nightly never "updates" to an older stable release.

## The window

The layout follows electronics design tools: a menu bar and a toolbar at the top, the **Model** panel on the left, the 3D view in the middle with display options on its left edge and tools on its right, **Properties** on the right, the table, text and problems below, and a status bar. Drag the thin lines between panels to resize them (double-click one to reset it).

- **Menu bar and toolbar**: File, Edit, View, Place, Inspect and Help. Every item is also in the command palette (Ctrl+K).
- **Model** (left): parameters, with a slider for any parameter that has `min` and `max`; named points; wires, arcs and helices; sources, loads, transmission lines, analyses, goals; the ground.
- **3D view** (centre): the segmented geometry on a dark canvas. Drag to orbit, right-drag to pan, scroll to zoom. The toolbar switches between the 3D, front, side and top views (keys 1 to 4) and zooms to fit (Home). The camera stays where you put it while you edit.
- **Display options** (left of the canvas): the grid, the axes, the named points and the segment ends (the mesh).
- **Tools** (right of the canvas): **Select** (Esc) and **Place wire** (W).
  - *Select*: click a wire to select it; Del deletes it. The selected wire's ends, and every named point, can be dragged. A drag moves in the plane facing you and snaps to named points and wire ends nearby, else to a tenth of a grid cell; hold **Shift** to snap to whole cells, **Alt** to turn snapping off. Dropping an end on a named point connects the wire to it (`to = "@feed"`). Otherwise the app changes what defines the end: plain numbers are rewritten, and an end written with an expression changes its **parameter** (dragging an end at `[0, "-len/2", 0]` changes `len`). If the end depends on several parameters, the app asks which one to change, and if the expressions (or a parameter's `min` and `max`) can't reach the spot, the end goes as close as it can and the app says how far it stopped short. Copies made by transforms can be dragged too: the drag changes their original. A drag is one undo step.
  - *Place wire*: click where the wire starts, then where it ends. Points go on the work plane (the ground plane in the 3D and top views, the vertical plane facing you in the front and side views) and snap like a drag; clicking a named point connects the wire to it. Esc cancels a half-placed wire.
- **Properties** (right): the values of the selected wire, parameter, source, load, transmission line or analysis as written in the file. Type a number or an expression (`0.25*lambda`, `@feed`, `[0, 0, h]`) and press Enter; expressions are quoted for you in the file. Escape cancels.
- **Table**: every wire in a spreadsheet; cells accept expressions. Emptying a cell removes the key, so it takes its default (automatic segments, perfect conductor). Copies made by transforms are shown but edited through their original.
- **Text**: the live `.sfd` text. Edits apply after a short pause; problems are underlined, with the explanation on hover. While the text has errors, the tree, table and 3D view keep showing the last version that worked, dimmed.
- **Problems**: the model checks (see [checks.md](checks.md)); click one to jump to it in the text.
- **Status bar**: the cursor's position on the work plane and the grid step, in the design's unit; the mesh size; problems (click to open them); the engine and the file.

Undo and redo (Ctrl+Z, Ctrl+Shift+Z or Ctrl+Y) cover every change, whether made in the tree, the table, the inspector or the text. One slider drag is one undo step. Ctrl+K opens the command palette; Ctrl+S saves, Ctrl+O opens, Ctrl+N starts a new design.

New, Open and closing the window ask before discarding unsaved changes, and so does a design handed over from another launch.

If the file changes on disk while you have unsaved changes, the app asks what to do: **combine both** (offered when the two sets of changes touch different lines; the result stays unsaved so you can check it), use the file on disk, or keep yours. Without unsaved changes it simply reloads (and the reload can be undone).

## Results and live mode

**Live mode** (the lightning button, on by default) solves as you work, with the same engine and checks as `sommerfeld solve` and `sommerfeld check --goals`:

- **While you drag a slider**, the app solves only the design frequency, impedance and currents, many times a second, and shows the result as a dot on the plots over the last full sweep (dashed). Exact (Sommerfeld) real ground is replaced by the faster reflection approximation, and designs with more than 200 segments are solved on a proportionally coarser mesh; the status bar says **approx. ground** or **coarse mesh** when that happens.
- **When the design settles** (150 ms after the last change), it runs the full sweep through the results cache, then the currents and the full 3D pattern at the centre frequency, then the goals and the trust checks: energy balance, the Average Gain Test and the convergence check (the mesh twice as fine). The status bar shows progress, the time taken and **converged** or **not converged**.

Turn live mode off to solve only when you ask: **Solve** (F5) in the toolbar or the Inspect menu.

The result tabs, next to Table, Text and Problems:

- **SWR**: SWR and return loss against frequency, with the 2:1 line.
- **Impedance**: resistance and reactance against frequency.
- **Smith**: the reflection coefficient on a Smith chart normalized to the port's reference impedance.
- **Pattern**: azimuth and elevation cuts through the peak, and the pattern figures: gain, directivity, efficiency, peak direction, takeoff angle, front-to-back ratio, beamwidths and circular-polarization gains.
- **Currents**: the current along a wire (pick it, or select it in the model), for a 1 V source. The 3D view also colours the wires by current (the scale is at the top right), and can show the 3D pattern around the model (display options on the left).
- **Checks**: each goal and trust check, passed, failed or not applicable, with its numbers.

Every plot shows the previous solve as a faded dashed line, so you see what your last edit did. To compare designs, **Pin as A** and **Pin as B** keep snapshots of the current results, drawn in their own colours until you unpin them. Hover over any plot for the exact values.

## Opening designs from anywhere

A second launch never starts a second copy: double-clicking another design, or running `sommerfeld open design.sfd`, hands the file to the running app and brings its window forward.

The installed app can also make the `sommerfeld` command available in terminals. It writes a small launcher script into its own folder for your account, and offers once to add that folder to your user PATH, showing what it will change before doing it. The launcher prints a clear message if the app has moved or been removed.

## When something goes wrong

- If Sommerfeld can't start, it says so in a dialog with a **Copy diagnostics** button, and saves the same details to a `sommerfeld-startup-error-*.txt` file in your temporary folder. Please attach them to a bug report.
- If the window itself hits an error, it reloads (at most three times a minute; after that it waits for you). Your design is kept outside the window, so a reload loses nothing, not even the undo history.
- Damaged settings or cached results never stop a launch: they are ignored and rebuilt.
