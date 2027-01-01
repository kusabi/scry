import { type DragEvent, type HTMLAttributes, useRef, useState } from "react";
import { useCommands } from "../commands";
import type { Items } from "../Menu";
import { openContextMenu } from "../openContextMenu";
import { dropChoices, isWithin, type Node, type Place } from "./tableLayout";

/**
 * Dragging entries and groups of the table to change their order or put them into each other.
 * Something is only dropped onto a row, and a menu then asks where by that row it goes.
 */
export function useTableDrag(props: {
  nodes: Node[];
  picked: ReadonlySet<number>;
  /** What a drag starts on becomes the only one picked, if it was not picked. */
  pick: (ids: ReadonlySet<number>) => void;
  /** Rows cannot be dragged while one is edited: the text would be dragged instead. */
  disabled: boolean;
  moveTo: (ids: ReadonlySet<number>, place: Place) => void;
}) {
  const { nodes, picked, pick, disabled, moveTo } = props;
  const dragged = useRef<ReadonlySet<number> | null>(null);
  /** The row that the drag is over. */
  const [over, setOver] = useState<number | null>(null);
  /** What was dropped on a row and waits for the menu to say where. */
  const [dropped, setDropped] = useState<{ ids: ReadonlySet<number>; on: number } | null>(null);

  const done = () => {
    dragged.current = null;
    setOver(null);
  };
  const choicesFor = (ids: ReadonlySet<number>, on: number) => {
    const rest = nodes.filter((n) => !isWithin(nodes, n, ids));
    const target = rest.find((n) => n.id === on);
    return target ? dropChoices(rest, target) : [];
  };
  // Commands, as that is what a menu is made of. There only while it is asked.
  useCommands(
    "drop",
    dropped
      ? choicesFor(dropped.ids, dropped.on).map(({ says, place }) => ({
          name: `Drop ${says.toLowerCase()}`,
          run: () => moveTo(dropped.ids, place),
        }))
      : [],
    "table",
  );

  const dragOf = (node: Node): HTMLAttributes<HTMLTableRowElement> => ({
    draggable: !disabled,
    onDragStart: (e) => {
      // One that is not picked is dragged alone.
      const ids = picked.has(node.id) ? picked : new Set([node.id]);
      if (!picked.has(node.id)) pick(ids);
      dragged.current = ids;
      e.dataTransfer.effectAllowed = "move";
    },
    onDragOver: (e: DragEvent) => {
      // Not onto itself, or what is in it.
      if (!dragged.current || isWithin(nodes, node, dragged.current)) return setOver(null);
      e.preventDefault();
      setOver(node.id);
    },
    onDragLeave: (e) => {
      if (!e.currentTarget.contains(e.relatedTarget as globalThis.Node | null)) setOver(null);
    },
    onDrop: (e) => {
      e.preventDefault();
      const ids = dragged.current;
      done();
      if (!ids) return;
      setDropped({ ids, on: node.id });
      const items: Items = choicesFor(ids, node.id).map(({ says }) => [
        says,
        `Drop ${says.toLowerCase()}`,
      ]);
      openContextMenu(e, items, e.currentTarget, () => setDropped(null));
    },
    onDragEnd: done,
  });
  /** Whether what is dragged is over this row, or was dropped on it and the menu asks. */
  const dropOn = (node: Node) => over === node.id || dropped?.on === node.id;
  return { dragOf, dropOn };
}
