/** Where entries and groups of the table stand, and where moving them puts them. */

import type { EntryRow, GroupRow, Status } from "../protocol";

export interface Node {
  id: number;
  /** The entry or group it is in. */
  parent: number | null;
  depth: number;
  entry?: EntryRow;
  group?: GroupRow;
}

/** All that is in it shows, unless it is set to hide that while it is off. */
export const showsChildren = ({ entry, group }: Node) =>
  entry ? !entry.hideWhenOff || entry.frozen : !group?.hideWhenOff || group.state !== "off";

/** Where moved items go: into `parent`, before `before`, or at the end if that is null. */
export interface Place {
  parent: number | null;
  before: number | null;
}

/** Everything in the order the engine shows it in, closed groups included. */
export function nodesOf({ entries, groups, order }: Pick<Status, "entries" | "groups" | "order">) {
  const entryOf = new Map(entries.map((e) => [e.id, e]));
  const groupOf = new Map(groups.map((g) => [g.id, g]));
  return order.flatMap((id): Node[] => {
    const entry = entryOf.get(id);
    if (entry) return [{ id, parent: entry.parent, depth: entry.depth, entry }];
    const group = groupOf.get(id);
    return group ? [{ id, parent: group.parent, depth: group.depth, group }] : [];
  });
}

/** What is on screen: nothing that is inside something that hides it. */
export function shownNodes(nodes: Node[]) {
  const shown: Node[] = [];
  let hidden: number | null = null;
  for (const node of nodes) {
    if (hidden !== null && node.depth > hidden) continue;
    hidden = showsChildren(node) ? null : node.depth;
    shown.push(node);
  }
  return shown;
}

/**
 * The rows that belong with the chosen one: what is in it, or if it has nothing on screen, what
 * is beside it with all that is in those. `level` is the depth of what they are all in. None at
 * the top of the table, where there is no line to light.
 */
export function familyOf(shown: Node[], chosen: Node | undefined) {
  const ids = new Set<number>();
  if (!chosen) return { ids, level: 0 };
  const at = shown.findIndex((n) => n.id === chosen.id);
  const holds = shown[at + 1]?.parent === chosen.id;
  const head = holds ? chosen : shown.find((n) => n.id === chosen.parent);
  if (!head) return { ids, level: 0 };
  for (const node of shown.slice(shown.indexOf(head) + 1)) {
    if (node.depth <= head.depth) break;
    ids.add(node.id);
  }
  return { ids, level: head.depth };
}

const siblingsOf = (nodes: Node[], parent: number | null) =>
  nodes.filter((n) => n.parent === parent);

/** The picked ones that are not inside another picked one: moving that moves the rest. */
export function topPicked(nodes: Node[], picked: ReadonlySet<number>) {
  const parentOf = new Map(nodes.map((n) => [n.id, n.parent]));
  const inside = (id: number) => {
    for (let at = parentOf.get(id); at != null; at = parentOf.get(at)) {
      if (picked.has(at)) return true;
    }
    return false;
  };
  return nodes.filter((n) => picked.has(n.id) && !inside(n.id));
}

/** Whether `node` is one of `ids`, or is inside one: nothing can be dropped there. */
export function isWithin(nodes: Node[], node: Node, ids: ReadonlySet<number>) {
  const parentOf = new Map(nodes.map((n) => [n.id, n.parent]));
  for (let at: number | null | undefined = node.id; at != null; at = parentOf.get(at)) {
    if (ids.has(at)) return true;
  }
  return false;
}

/** Right after `node`, beside it: what is in it stays between. */
export function placeAfter(nodes: Node[], node: Node): Place {
  const siblings = siblingsOf(nodes, node.parent);
  const next = siblings[siblings.findIndex((n) => n.id === node.id) + 1];
  return { parent: node.parent, before: next?.id ?? null };
}

/** The places by `target` that something can be dropped to, by what each is called. */
export function dropChoices(nodes: Node[], target: Node): { says: string; place: Place }[] {
  const beside = [
    { says: "Above", place: { parent: target.parent, before: target.id } },
    { says: "Below", place: placeAfter(nodes, target) },
  ];
  const last = { parent: target.id, before: null };
  const first = nodes.find((n) => n.parent === target.id);
  // With nothing in it, there is only one way in.
  if (!first) return [...beside, { says: "Inside", place: last }];
  return [
    ...beside,
    { says: "Inside, first", place: { parent: target.id, before: first.id } },
    { says: "Inside, last", place: last },
  ];
}

/**
 * Where the picked ones go when moved by keyboard: up or down among their neighbours, into the
 * one above, or out of the one they are in. Null if there is nowhere to go, or they are not together.
 */
export function stepPlace(
  nodes: Node[],
  picked: ReadonlySet<number>,
  how: "up" | "down" | "in" | "out",
): Place | null {
  const top = topPicked(nodes, picked);
  const first = top[0];
  if (!first || top.some((n) => n.parent !== first.parent)) return null;
  const siblings = siblingsOf(nodes, first.parent);
  const at = (n: Node) => siblings.findIndex((s) => s.id === n.id);
  const others = siblings.filter((s) => !picked.has(s.id));
  const above = others.filter((s) => at(s) < at(first));
  const below = others.filter((s) => at(s) > at(top[top.length - 1] ?? first));
  if (how === "up") {
    const to = above[above.length - 1];
    return to ? { parent: first.parent, before: to.id } : null;
  }
  if (how === "down") {
    const [to, after] = below;
    return to ? { parent: first.parent, before: after?.id ?? null } : null;
  }
  if (how === "in") {
    const to = above[above.length - 1];
    return to ? { parent: to.id, before: null } : null;
  }
  const parent = nodes.find((n) => n.id === first.parent);
  if (!parent) return null;
  return placeAfter(nodes, parent);
}
