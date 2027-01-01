import { useCommands } from "../commands";
import { type Act, ask } from "../engine";
import type { TableState } from "../protocol";
import { newTable, openTable, save } from "../tableFiles";

const nameOf = (path: string) => path.slice(path.lastIndexOf("\\") + 1);

/** The commands of the table's file and history, and its name for the title bar. */
export function TableFile({ table, act }: { table: TableState | undefined; act: Act }) {
  const saveIt = (as: boolean) => () => act(save({ action: "nothing" }, as));
  useCommands("table-file", [
    // On no page: comments are part of the table, and are made on the code page.
    {
      name: "Undo table change",
      keys: "Ctrl+Z",
      disabled: !table?.canUndo,
      run: () => act(ask({ type: "undoTable" })),
    },
    {
      name: "Redo table change",
      keys: "Ctrl+Y",
      disabled: !table?.canRedo,
      run: () => act(ask({ type: "redoTable" })),
    },
    { name: "New table", keys: "Ctrl+N", run: () => act(newTable()) },
    { name: "Open table…", keys: "Ctrl+O", run: () => act(openTable()) },
    { name: "Save table", keys: "Ctrl+S", run: saveIt(false) },
    { name: "Save table as…", keys: "Ctrl+Shift+S", run: saveIt(true) },
    ...(table?.recent ?? []).map((path) => ({
      name: `Open recent: ${path}`,
      run: () => act(openTable(path)),
    })),
  ]);
  if (!table || (!table.path && !table.unsaved)) return null;
  return (
    <span className="file" title={table.path ?? "Not saved yet"}>
      <span>{table.path ? nameOf(table.path) : "Untitled"}</span>
      {table.unsaved && <small> unsaved</small>}
    </span>
  );
}
