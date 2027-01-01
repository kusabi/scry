import { memo, useRef, useState } from "react";
import { Headings, useColumns } from "../Headings";
import type { StackWord } from "../protocol";
import { Hint, Value } from "./Hint";

const FILTERS = {
  All: () => true,
  Named: (word: StackWord) => !!word.hint?.address,
  Calls: (word: StackWord) => word.hint?.kind === "call",
};

type Filter = keyof typeof FILTERS;

/** The top of a stack, eight bytes a row. A line sets off each call. */
export const Stack = memo(function Stack(props: {
  words: StackWord[];
  onShowCode: (address: string) => void;
}) {
  const { words, onShowCode } = props;
  const [filter, setFilter] = useState<Filter>("All");
  const rows = useRef<HTMLDivElement>(null);
  const columns = useColumns("stack-table", [52, 128]);
  const shown = words.filter(FILTERS[filter]);
  return (
    <section className="column stack" aria-label="Stack" style={columns.style}>
      <div className="column-head stack-row">
        <Headings names={["Stack", "Value", "Hint"]} of={columns} cell="span" />
        <span className="filters">
          <button
            type="button"
            title="Scroll to the stack pointer"
            onClick={() => rows.current?.scrollTo(0, 0)}
          >
            RSP
          </button>
          {(Object.keys(FILTERS) as Filter[]).map((name) => (
            <button
              key={name}
              type="button"
              aria-pressed={filter === name}
              onClick={() => setFilter(name)}
            >
              {name}
            </button>
          ))}
        </span>
      </div>
      <div className="fill" ref={rows}>
        {words.length === 0 && <p className="empty">The stack could not be read.</p>}
        {shown.map((word) => (
          <div
            key={word.offset}
            className={word.hint?.kind === "call" ? "stack-row call" : "stack-row"}
          >
            <span className="dim">+{word.offset.toString(16).toUpperCase()}</span>
            <span>
              <Value hex={word.value} />
            </span>
            <Hint hint={word.hint} onShowCode={onShowCode} />
          </div>
        ))}
      </div>
    </section>
  );
});
