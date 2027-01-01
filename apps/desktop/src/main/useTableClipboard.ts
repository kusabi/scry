import { type Act, ask } from "../engine";
import type { EntryRow } from "../protocol";
import { type Node, placeAfter, topPicked } from "./tableLayout";

/** Copying, cutting and pasting entries and groups, as the text of a table file. */
export function useTableClipboard(props: {
  nodes: Node[];
  picked: ReadonlySet<number>;
  act: Act;
  /** What a paste added, to be picked. */
  onPasted: (ids: number[]) => void;
}) {
  const { nodes, picked, act, onPasted } = props;
  const top = topPicked(nodes, picked);
  const entries = nodes.filter((n) => picked.has(n.id)).flatMap((n) => n.entry ?? []);

  /** The text is the engine's, so that the CLI and the app copy alike. */
  const copy = (cut: boolean) => {
    const ids = [...picked];
    const doing = async () => {
      await navigator.clipboard.writeText(await ask({ type: "copyEntries", ids }));
      // Only after it is in the clipboard: a cut that failed must not lose anything.
      if (cut) await ask({ type: "removeEntries", ids });
    };
    return act(doing());
  };

  /** Into the group that is picked, else after what is picked, else at the end of the table. */
  const place = () => {
    const [first] = top;
    const last = top[top.length - 1];
    if (top.length === 1 && first?.group) return { parent: first.id, before: null };
    return last ? placeAfter(nodes, last) : { parent: null, before: null };
  };
  const paste = async (text: string) => {
    const where = place();
    let added: number[] = [];
    const doing = async () => {
      added = await ask({ type: "pasteEntries", text, ...where });
    };
    if (await act(doing())) onPasted(added);
  };
  /** For a command: a key press gets the text from the page's paste event instead. */
  const pasteClipboard = () => act(navigator.clipboard.readText().then(paste));

  const lines = (text: (e: EntryRow) => string) =>
    act(navigator.clipboard.writeText(entries.map(text).join("\n")));
  /** Where the value is now, else where the path says. */
  const copyAddress = () => lines((e) => e.address ?? e.place);
  const copyValue = () => lines((e) => e.value ?? "");
  return { copy, paste, pasteClipboard, copyAddress, copyValue };
}
