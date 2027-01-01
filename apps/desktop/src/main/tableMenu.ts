import type { Items } from "../Menu";

const UNDO: Items = [
  ["Undo", "Undo table change"],
  ["Redo", "Redo table change"],
];

const COPY = {
  title: "Copy",
  items: [
    ["Address", "Copy address"],
    ["Value", "Copy value"],
    ["As table text", "Copy addresses as text"],
  ],
} satisfies Items[number];

export const ENTRY_MENU: Items = [
  {
    title: "Edit",
    items: [
      ["Value", "Edit value"],
      ["Description", "Edit description"],
      ["Address", "Edit address"],
      ["Type", "Edit value type"],
      ["Length", "Edit length"],
      ["Edit entry…", "Edit entry…"],
    ],
  },
  {
    title: "Keep as",
    items: [
      ["Big endian", "Keep numbers as big endian"],
      ["Little endian", "Keep numbers as little endian"],
      ["UTF-16", "Keep text as UTF-16"],
      ["UTF-8", "Keep text as UTF-8"],
    ],
  },
  ["Freeze or unfreeze", "Freeze or unfreeze"],
  {
    title: "Group config",
    items: ["Hide children when deactivated"],
  },
  null,
  {
    title: "Find what",
    items: [
      ["Writes", "Find what writes"],
      ["Accesses", "Find what accesses"],
    ],
  },
  {
    title: "Stop when",
    items: [
      ["Written", "Stop when written"],
      ["Accessed", "Stop when accessed"],
    ],
  },
  ["Show in memory", "Show address in memory"],
  ["Find pointers to it…", "Find pointers to address…"],
  {
    title: "Open object",
    items: [
      ["At its address", "Open object at entry"],
      ["Where its value points", "Open object that value points to"],
      ["That holds it", "Open object that holds entry"],
    ],
  },
  null,
  COPY,
  ["Cut", "Cut addresses"],
  null,
  ["Group", "Group selected addresses"],
  ["Remove", "Remove addresses"],
  null,
  ...UNDO,
];

export const GROUP_MENU: Items = [
  "Edit script",
  "Edit description",
  "Freeze or unfreeze",
  {
    title: "Group config",
    items: [
      "Hide children when deactivated",
      ["Same on/off for entries", "Group: turning it on or off does the same to its entries"],
      ["Same value for entries", "Group: a value typed for it goes to all its entries"],
    ],
  },
  null,
  ["Copy", "Copy addresses as text"],
  ["Cut", "Cut addresses"],
  null,
  ["Group", "Group selected addresses"],
  ["Remove", "Remove addresses"],
  null,
  ...UNDO,
];

/** For where there is no entry. */
export const TABLE_MENU: Items = [
  "Add address…",
  "Add group",
  ["Add script", "New script"],
  null,
  ...UNDO,
];
