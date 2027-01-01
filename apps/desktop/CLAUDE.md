# Desktop app: UI conventions

- Send addresses and 64-bit integers as strings. JavaScript numbers lose precision above 2^53.
- The engine is the source of truth. The UI holds view state only, and must recover when the engine restarts.
- Virtualise every list that can exceed a few hundred rows.
- Every action is reachable by keyboard and through the command palette.
- Dragging in the page needs `dragDropEnabled: false` on the window: Tauri's file drop takes all drag events on Windows.
- Right-click menus are a main way to act on things. A new action on a row or item goes into its menu: a list of command names, shown with `openContextMenu`. Group related ones in a submenu.
- Use plain names: "Breakpoint", not "Ward". The scrying theme belongs in the logo, not the controls.
- Always show whether the target is running, paused or detached.
- The main window draws its own title bar, with the menus in it, and tabs with icons for the pages.
- Popups are native windows, each with its own minimise, maximise and close buttons. No in-page dialogs, overlays or `<dialog>` elements, and no `alert`, `confirm` or `prompt`.
- Use design tokens for colour and spacing, not one-off values.

## Recipes

**Something to do:** add it to the `useCommands` list of its component. That puts it in the command palette, and `keys` gives it a shortcut. Then name it in the right-click menu of what it acts on, and in `MENUS` in `src/main/MenuBar.tsx` if a user should come across it there.

**A page:** add it to `Page` in `src/commands.ts` and to `PAGES` in `src/main/MainWindow.tsx`, and draw it there beside the others. What opens it from elsewhere goes in `src/go.ts`. `Panes`, `List`, `Field` and `Headings` are what pages are made of.

**A popup:** add it to `Popup` in `src-tauri/src/windows.rs`, with a label, title and size, and to `Popup` in `src/engine.ts`. Draw it for that label in `src/main.tsx`: all windows load the same page.

**Colours and spacing:** `src/styles/tokens.css`. The other files there are in the order of `src/style.css`, and a later one wins.

When `just test-app` fails, look at the pictures in `target/debug/pictures`. Its windows are never drawn on the screen (`SCRY_UNSEEN`).
