import type { Items } from "../Menu";

const FIND = {
  title: "Find",
  items: [
    ["Code that uses it", "Find code that uses it"],
    ["Callers", "Find callers"],
    ["What it accesses", "Find what it accesses"],
  ],
} satisfies Items[number];

const COPY = {
  title: "Copy",
  items: [
    ["Line", "Copy instruction"],
    ["Address", "Copy instruction address"],
    ["Bytes", "Copy instruction bytes"],
    ["Instruction", "Copy instruction text"],
  ],
} satisfies Items[number];

const COPY_MANY = {
  title: "Copy",
  items: [
    ["Lines", "Copy instruction"],
    ["Addresses", "Copy instruction address"],
    ["Bytes", "Copy instruction bytes"],
    ["Instructions", "Copy instruction text"],
  ],
} satisfies Items[number];

/** For several lines: only what can be done with all of them. */
const MANY: Items = [
  COPY_MANY,
  "Replace with nothing",
  null,
  "Show module+offset|Show function names",
];

const one = (ownWindow: boolean): Items => [
  "Go to target",
  ["Back", "Go back"],
  "Go to start of function",
  "Function properties…",
  FIND,
  null,
  ["Comment…", "Edit comment"],
  "Edit instruction",
  "Replace with nothing",
  "Add breakpoint",
  "Set next line to run here",
  ...(ownWindow
    ? []
    : ([
        null,
        "Write script for this code",
        "Trace from here…",
        ["Callers and calls", "Show connections of function"],
      ] satisfies Items)),
  ...(ownWindow
    ? []
    : [{ title: "Run", items: ["Run to here", "Step into", "Step over", "Step out"] }]),
  null,
  ...(ownWindow
    ? []
    : ([
        ["Show in memory", "Show instruction in memory"],
        "Open code in own window",
      ] satisfies Items)),
  COPY,
  "Show module+offset|Show function names",
];

/** The menu of the selected lines. The window of its own cannot step, nor show other pages. */
export const codeMenu = (ownWindow: boolean, many: boolean): Items =>
  many ? MANY : one(ownWindow);
