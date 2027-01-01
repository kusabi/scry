import type { Items } from "../Menu";

export const RESULT_MENU: Items = [
  ["Add to table", "Add selected results to table"],
  ["Set value", "Set value of selected results"],
  ["Show in memory", "Show result in memory"],
  null,
  {
    title: "Copy",
    items: [
      ["Address", "Copy result address"],
      ["Value", "Copy result value"],
    ],
  },
  null,
  ["Select all", "Select all results"],
  ["Remove", "Remove selected results"],
];
