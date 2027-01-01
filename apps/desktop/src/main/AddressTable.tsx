import { type ClipboardEvent, type KeyboardEvent, type MouseEvent, useRef, useState } from "react";
import { useCommands } from "../commands";
import { Drawn } from "../Drawn";
import { type Act, ask, openWindow } from "../engine";
import { goTo } from "../go";
import { Headings, useColumns } from "../Headings";
import { openContextMenu } from "../openContextMenu";
import type { Access, EntryRow, GroupEdit, Notation, Status, Style } from "../protocol";
import { hasLength, isNumber, NOTATIONS, notationsOf, sizeOf } from "../values";
import { EntryLine, type Field, GroupLine } from "./EntryRows";
import { useOffers } from "./Offers";
import {
  familyOf,
  type Node,
  nodesOf,
  type Place,
  shownNodes,
  stepPlace,
  topPicked,
} from "./tableLayout";
import { ENTRY_MENU, GROUP_MENU, TABLE_MENU } from "./tableMenu";
import { useTableClipboard } from "./useTableClipboard";
import { useTableDrag } from "./useTableDrag";

/** Commands that change how entries keep their values: name, which entries, and what changes. */
const STYLES: [string, (e: EntryRow) => boolean, Partial<Style>][] = [
  ["Keep numbers as big endian", (e) => isNumber(e.kind), { bigEndian: true }],
  ["Keep numbers as little endian", (e) => isNumber(e.kind), { bigEndian: false }],
  ["Keep text as UTF-16", (e) => e.kind === "text", { utf16: true }],
  ["Keep text as UTF-8", (e) => e.kind === "text", { utf16: false }],
];

/** The way of an entry after so many of its offsets, the same in every run if it has one. */
function wayOf(entry: EntryRow, offsets: number) {
  // Counted from the entry it is in, which the way cannot say.
  if (/^[+-]/.test(entry.base)) return entry.address ?? "";
  return entry.offsets
    .slice(0, offsets)
    .reduce(
      (way, o) => (o.startsWith("-") ? `[${way}]-${o.slice(1)}` : `[${way}]+${o}`),
      entry.base,
    );
}

export function AddressTable(props: {
  status: Status;
  act: Act;
  /** The debugger watches an address now. */
  onWatch: () => void;
  onShowMemory: (address: string) => void;
}) {
  const { status, act, onWatch, onShowMemory } = props;
  const columns = useColumns("addresses", [64, 170, 140, 100]);
  const box = useRef<HTMLDivElement>(null);
  const [picked, setPicked] = useState<ReadonlySet<number>>(new Set());
  const [editing, setEditing] = useState<{ id: number; field: Field } | null>(null);
  /** Where a range with Shift starts, and the one chosen last. */
  const anchor = useRef(0);
  const current = useRef(0);
  const nodes = nodesOf(status);
  const shown = shownNodes(nodes);
  const selectedNodes = nodes.filter((n) => picked.has(n.id));
  const selected = selectedNodes.flatMap((n) => n.entry ?? []);
  const one = selectedNodes.length === 1 ? selectedNodes[0] : undefined;
  const family = familyOf(shown, one);
  const only = one?.entry;
  const onlyGroup = one?.group;

  const select = (id: number, how: { shiftKey: boolean; ctrlKey: boolean }) => {
    current.current = id;
    if (how.shiftKey) {
      const ids = shown.map((n) => n.id);
      const [a, b] = [ids.indexOf(anchor.current), ids.indexOf(id)];
      setPicked(new Set(ids.slice(Math.max(0, Math.min(a, b)), Math.max(a, b) + 1)));
      return;
    }
    anchor.current = id;
    const next = new Set(how.ctrlKey ? picked : []);
    if (!next.delete(id)) next.add(id);
    setPicked(next);
  };
  const remove = () => act(ask({ type: "removeEntries", ids: [...picked] }));
  const watch = async (access: Access) => {
    if (!only?.address) return;
    const size = sizeOf(only.kind);
    if (await act(ask({ type: "watch", address: only.address, size, access }))) onWatch();
  };
  const stopWhen = async (kind: "written" | "accessed") => {
    if (!only?.address) return;
    const size = sizeOf(only.kind);
    if (await act(ask({ type: "addBreakpoint", address: only.address, size, kind }))) onWatch();
  };
  const freeze = () => {
    // All of them alike: those that are mixed get frozen.
    const on = (n: Node) => (n.entry ? n.entry.frozen : n.group?.state === "on");
    const frozen = !selectedNodes.every(on);
    act(Promise.all(selectedNodes.map(({ id }) => ask({ type: "setFrozen", id, frozen }))));
  };
  /** Those that can be shown that way: integers, and bits, which also show in binary. */
  const showable = (to: Notation) =>
    selected.filter((e) => notationsOf(e.kind).some(([n]) => n === to));
  const showAs = (to: Notation) => {
    const ids = showable(to).map((e) => e.id);
    act(ask({ type: "editEntries", ids, edits: [{ field: "notation", to }] }));
  };
  /** Keeps the numbers or texts of the selected entries in another order or encoding. */
  const restyle = (applies: (e: EntryRow) => boolean, change: Partial<Style>) => {
    const set = (e: EntryRow) =>
      ask({ type: "editEntry", id: e.id, edit: { field: "style", to: { ...e.style, ...change } } });
    act(Promise.all(selected.filter(applies).map(set)));
  };
  const edit = (field: Field) => only && setEditing({ id: only.id, field });
  const editDescription = () => one && setEditing({ id: one.id, field: "description" });
  /** One entry is edited in place, several get one value in a window. */
  const editValue = () => {
    if (onlyGroup && !onlyGroup.passesValues) return;
    if (selectedNodes.length > 1 || onlyGroup) {
      act(openWindow({ type: "values", ids: selectedNodes.map((n) => n.id) }));
    } else edit("value");
  };
  const stopEditing = () => {
    setEditing(null);
    box.current?.focus();
  };

  const editGroup = (id: number, edit: GroupEdit) => act(ask({ type: "editGroup", id, edit }));
  const moveTo = (ids: ReadonlySet<number>, place: Place) => {
    // Before one of themselves is where they are.
    if (place.before !== null && ids.has(place.before)) return;
    act(ask({ type: "moveEntries", ids: [...ids], ...place }));
  };
  const step = (how: "up" | "down" | "in" | "out") => {
    const place = stepPlace(nodes, picked, how);
    if (place) moveTo(new Set(topPicked(nodes, picked).map((n) => n.id)), place);
  };
  /** A new group where the first picked one is, with the picked ones in it if `fill`. */
  const addGroup = async (fill: boolean) => {
    const top = topPicked(nodes, picked);
    const place = { parent: top[0]?.parent ?? null, before: top[0]?.id ?? null };
    let id: number | undefined;
    const make = async () => {
      const ids = fill ? top.map((n) => n.id) : [];
      id = await ask({ type: "addGroup", ...place, ids });
    };
    if ((await act(make())) && id !== undefined) {
      setPicked(new Set([id]));
      setEditing({ id, field: "description" });
    }
  };

  const { dragOf, dropOn } = useTableDrag({
    nodes,
    picked,
    pick: setPicked,
    disabled: editing !== null,
    moveTo,
  });
  const clip = useTableClipboard({
    nodes,
    picked,
    act,
    onPasted: (ids) => setPicked(new Set(ids)),
  });

  const onKeyDown = (event: KeyboardEvent) => {
    // Not in a text box, or on a button.
    if (event.target !== box.current) return;
    const key = event.key;
    const now = shown.findIndex((n) => n.id === current.current);
    if (event.altKey) {
      const how = { ArrowUp: "up", ArrowDown: "down", ArrowRight: "in", ArrowLeft: "out" } as const;
      if (!(key in how)) return;
      step(how[key as keyof typeof how]);
    } else if (key === "ArrowDown" || key === "ArrowUp") {
      const by = key === "ArrowDown" ? 1 : -1;
      const to = shown[now < 0 ? 0 : Math.max(0, Math.min(now + by, shown.length - 1))];
      if (!to) return;
      select(to.id, { shiftKey: event.shiftKey, ctrlKey: false });
      box.current?.querySelector(`[data-id="${to.id}"]`)?.scrollIntoView({ block: "nearest" });
    } else if (event.ctrlKey && "cx".includes(key.toLowerCase()) && picked.size > 0) {
      clip.copy(key.toLowerCase() === "x");
    } else if (key === "Delete" && picked.size > 0) remove();
    else if (key === " ") freeze();
    else if (key === "Enter" || key === "F2") editValue();
    else return;
    event.preventDefault();
  };

  /** Ctrl+V: the page hands over the text, which it would not do to a script without asking. */
  const onPaste = (event: ClipboardEvent) => {
    if (event.target !== box.current) return;
    event.preventDefault();
    clip.paste(event.clipboardData.getData("text"));
  };

  /** A right click on a row that is not picked picks it alone. */
  const onContextMenu = (event: MouseEvent) => {
    const on = event.target as HTMLElement;
    // A text box keeps the menu that can paste into it.
    if (on.closest("input:not([type=checkbox]), select")) return;
    const byKey = event.button !== 2;
    const row = byKey
      ? box.current?.querySelector("tr.selected")
      : on.closest<HTMLElement>("tr[data-id]");
    const id = Number(row?.getAttribute("data-id"));
    const node = row ? nodes.find((n) => n.id === id) : undefined;
    if (!node) setPicked(new Set());
    else if (!picked.has(id)) select(id, { shiftKey: false, ctrlKey: false });
    const items = node ? (node.group ? GROUP_MENU : ENTRY_MENU) : TABLE_MENU;
    openContextMenu(event, items, row);
  };

  /** A row of the table. */
  const line = (node: Node) => {
    const common = {
      selected: picked.has(node.id),
      lit: family.ids.has(node.id) ? family.level : undefined,
      onSelect: (how: { shiftKey: boolean; ctrlKey: boolean }) => select(node.id, how),
      drop: dropOn(node),
      drag: dragOf(node),
      onDone: stopEditing,
      act,
    };
    return node.group ? (
      <GroupLine
        key={node.id}
        {...common}
        group={node.group}
        editing={editing?.id === node.id}
        onEdit={() => setEditing({ id: node.id, field: "description" })}
      />
    ) : node.entry ? (
      <EntryLine
        key={node.id}
        {...common}
        entry={node.entry}
        editing={editing?.id === node.id ? editing.field : null}
        onEdit={(field) => setEditing({ id: node.id, field })}
      />
    ) : null;
  };
  const none = selectedNodes.length === 0;
  const moving = (how: "up" | "down" | "in" | "out") => stepPlace(nodes, picked, how) === null;
  useOffers(status, act);
  useCommands(
    "addresses",
    [
      {
        name: "Add address…",
        keys: "Ctrl+Shift+A",
        disabled: !status.process,
        run: () => act(openWindow({ type: "address" })),
      },
      { name: "Add group", run: () => addGroup(false) },
      {
        name: "Group selected addresses",
        keys: "Ctrl+G",
        disabled: none,
        run: () => addGroup(true),
      },
      { name: "Go to addresses", keys: "Ctrl+Shift+T", run: () => box.current?.focus() },
      {
        name: "Edit value",
        listKeys: "Enter",
        disabled: none || onlyGroup?.passesValues === false,
        run: editValue,
      },
      { name: "Edit description", disabled: !one, run: editDescription },
      { name: "Edit address", disabled: !only, run: () => edit("address") },
      {
        name: "Edit entry…",
        disabled: !only,
        run: () => only && act(openWindow({ type: "path", id: only.id })),
      },
      { name: "Edit value type", disabled: !only, run: () => edit("kind") },
      ...[...NOTATIONS, ["binary", "Binary"] as [Notation, string]].map(([to, name]) => ({
        name: `Show value as ${name.toLowerCase()}`,
        disabled: showable(to).length === 0,
        run: () => showAs(to),
      })),
      {
        name: "Edit length",
        disabled: !only || !hasLength(only.kind),
        run: () => edit("length"),
      },
      ...STYLES.map(([name, applies, change]) => ({
        name,
        disabled: selected.every((e) => !applies(e)),
        run: () => restyle(applies, change),
      })),
      { name: "Freeze or unfreeze", listKeys: "Space", disabled: none, run: freeze },
      { name: "Remove addresses", listKeys: "Delete", disabled: none, run: remove },
      {
        name: "Copy addresses as text",
        listKeys: "Ctrl+C",
        disabled: none,
        run: () => clip.copy(false),
      },
      { name: "Cut addresses", listKeys: "Ctrl+X", disabled: none, run: () => clip.copy(true) },
      { name: "Paste addresses", listKeys: "Ctrl+V", run: clip.pasteClipboard },
      { name: "Copy address", disabled: selected.length === 0, run: clip.copyAddress },
      { name: "Copy value", disabled: selected.length === 0, run: clip.copyValue },
      { name: "Move up", listKeys: "Alt+Up", disabled: moving("up"), run: () => step("up") },
      {
        name: "Move down",
        listKeys: "Alt+Down",
        disabled: moving("down"),
        run: () => step("down"),
      },
      {
        name: "Move into row above",
        listKeys: "Alt+Right",
        disabled: moving("in"),
        run: () => step("in"),
      },
      {
        name: "Move out one level",
        listKeys: "Alt+Left",
        disabled: moving("out"),
        run: () => step("out"),
      },
      {
        name: "Hide children when deactivated",
        disabled: !one,
        checked: (only ?? onlyGroup)?.hideWhenOff,
        run: () => {
          if (only) {
            const edit = { field: "hideWhenOff", to: !only.hideWhenOff } as const;
            act(ask({ type: "editEntry", id: only.id, edit }));
          } else if (onlyGroup) {
            editGroup(onlyGroup.id, { field: "hideWhenOff", to: !onlyGroup.hideWhenOff });
          }
        },
      },
      {
        name: "Group: turning it on or off does the same to its entries",
        disabled: !onlyGroup,
        checked: onlyGroup?.togglesEntries,
        run: () =>
          onlyGroup &&
          editGroup(onlyGroup.id, { field: "togglesEntries", to: !onlyGroup.togglesEntries }),
      },
      {
        name: "Group: a value typed for it goes to all its entries",
        disabled: !onlyGroup,
        checked: onlyGroup?.passesValues,
        run: () =>
          onlyGroup &&
          editGroup(onlyGroup.id, { field: "passesValues", to: !onlyGroup.passesValues }),
      },
      {
        name: "Show address in memory",
        disabled: !only?.address,
        run: () => only?.address && onShowMemory(only.address),
      },
      {
        name: "Find pointers to address…",
        disabled: !only?.address,
        run: () => {
          if (!only?.address) return;
          const { id, description, address, kind } = only;
          goTo({ page: "pointers", entry: id, name: description, address, kind });
        },
      },
      {
        name: "Open object at entry",
        disabled: !only?.address,
        run: () => only && goTo({ page: "objects", way: wayOf(only, only.offsets.length) }),
      },
      {
        name: "Open object that value points to",
        disabled: !only?.address || !["int", "long"].includes(only.kind as string),
        run: () => only && goTo({ page: "objects", way: `[${wayOf(only, only.offsets.length)}]` }),
      },
      {
        // The one at the last pointer of its path.
        name: "Open object that holds entry",
        disabled: !only?.offsets.length,
        run: () =>
          only && goTo({ page: "objects", way: `[${wayOf(only, only.offsets.length - 1)}]` }),
      },
      {
        name: "Edit script",
        disabled: !onlyGroup?.script,
        run: () => onlyGroup && goTo({ page: "scripts", id: onlyGroup.id }),
      },
      { name: "Find what writes", keys: "F7", disabled: !only, run: () => watch("write") },
      { name: "Find what accesses", keys: "F8", disabled: !only, run: () => watch("readOrWrite") },
      {
        name: "Stop when written",
        keys: "Shift+F7",
        disabled: !only?.address,
        run: () => stopWhen("written"),
      },
      {
        name: "Stop when accessed",
        keys: "Shift+F8",
        disabled: !only?.address,
        run: () => stopWhen("accessed"),
      },
    ],
    "table",
  );
  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: moves through the table by keyboard
    <div
      className="addresses"
      ref={box}
      // biome-ignore lint/a11y/noNoninteractiveTabindex: same
      tabIndex={0}
      onKeyDown={onKeyDown}
      onPaste={onPaste}
      onContextMenu={onContextMenu}
    >
      <div className="bar">
        <h2>Table</h2>
        {/* <button
          type="button"
          disabled={!status.process}
          onClick={() => act(openWindow({ type: "address" }))}
        >
          Add…
        </button>
        <button type="button" onClick={() => addGroup(false)}>
          Add group
        </button>
        <button type="button" disabled={none} onClick={remove}>
          Remove
        </button>
        <span className="gap" />
        <button
          type="button"
          disabled={!only?.address}
          onClick={() => only?.address && onShowMemory(only.address)}
        >
          Show in memory
        </button>
        <button type="button" disabled={!only} title="F7" onClick={() => watch("write")}>
          Find what writes
        </button>
        <button type="button" disabled={!only} title="F8" onClick={() => watch("readOrWrite")}>
          Find what accesses
        </button>
        <button
          type="button"
          disabled={!only?.address}
          title="Shift+F7"
          onClick={() => stopWhen("written")}
        >
          Stop when written
        </button>
        <button
          type="button"
          disabled={!only?.address}
          title="Shift+F8"
          onClick={() => stopWhen("accessed")}
        >
          Stop when accessed
        </button> */}
      </div>
      {nodes.length === 0 ? (
        <p className="empty">
          Addresses you keep appear here, to change, freeze, or find the code behind them.
          Right-click to add one.
        </p>
      ) : (
        <div className="scroll">
          <table style={columns.style}>
            <thead>
              <tr>
                <Headings
                  names={["", "Description", "Address", "Type", "Value"]}
                  of={columns}
                  cell="th"
                />
              </tr>
            </thead>
            <tbody>
              <Drawn>{shown.map(line)}</Drawn>
            </tbody>
          </table>
        </div>
      )}
    </div>
  );
}
