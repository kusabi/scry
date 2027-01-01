import { type RefObject, useLayoutEffect, useState } from "react";
import type { CodeLine } from "../protocol";
import { destination } from "./labels";

/** So many arrows fit beside each other. */
const LANES = 6;
const LANE = 7;
/** Where the arrows point: the left edge of the text, as `.line` in the style sheet has it. */
const RIGHT = 52;
/** A call that goes further than this many lines gets no arrow. */
const NEAR = 40;

interface Arrow {
  to: number;
  from: number[];
  kind: "forward" | "back" | "call";
  lane: number;
}

/** The arrows between these lines, by their numbers. */
function arrows(lines: CodeLine[]) {
  const at = new Map(lines.map((l, i) => [BigInt(`0x${l.address}`), i]));
  const groups = new Map<string, Arrow>();
  lines.forEach((line, i) => {
    const mnemonic = line.text.split(" ")[0] ?? "";
    const call = mnemonic === "call";
    if (!call && !/^(j|loop)/.test(mnemonic)) return;
    const target = destination(line);
    if (!target || line.target?.through) return;
    const to = at.get(BigInt(`0x${target}`));
    if (to === undefined) return;
    // A jump out of the function is a call in all but name.
    const inside = line.function?.start === lines[to]?.function?.start;
    if ((call || !inside) && Math.abs(to - i) > NEAR) return;
    const kind = call || !inside ? "call" : to <= i ? "back" : "forward";
    const key = `${to}/${kind}`;
    const arrow = groups.get(key) ?? { to, from: [], kind, lane: 0 };
    arrow.from.push(i);
    groups.set(key, arrow);
  });
  const ends = (a: Arrow) => [Math.min(a.to, ...a.from), Math.max(a.to, ...a.from)] as const;
  const length = (a: Arrow) => ends(a)[1] - ends(a)[0];
  // The shortest are closest to the code, so that long ones go around them.
  const sorted = [...groups.values()].sort((a, b) => length(a) - length(b));
  const taken: (readonly [number, number])[][] = Array.from({ length: LANES }, () => []);
  for (const arrow of sorted) {
    const [low, high] = ends(arrow);
    const free = taken.findIndex((lane) => lane.every(([l, h]) => high < l || low > h));
    arrow.lane = free < 0 ? LANES - 1 : free;
    taken[arrow.lane]?.push([low, high]);
  }
  return sorted;
}

/** Arrows left of the code, from each jump to where it goes. Those of the picked line stand out. */
export function Jumps(props: {
  lines: CodeLine[];
  picked: string | null;
  code: RefObject<HTMLDivElement | null>;
}) {
  const { lines, picked, code } = props;
  /** The middle of each line, joined: a string, so that nothing is drawn anew for no change. */
  const [measured, setMeasured] = useState("");
  useLayoutEffect(() => {
    const box = code.current;
    if (!box) return;
    const measure = () => {
      // Nothing has a place on a page that is hidden.
      if (!box.offsetParent) return;
      const rows = box.querySelectorAll<HTMLElement>(".line");
      setMeasured(Array.from(rows, (r) => r.offsetTop + r.offsetHeight / 2).join());
    };
    measure();
    // Lines move when the page is shown, and when a box to type in opens or grows.
    const observer = new ResizeObserver(measure);
    for (const part of box.querySelectorAll("section")) observer.observe(part);
    return () => observer.disconnect();
  }, [lines, code]);
  const middles = measured.split(",").map(Number);
  if (middles.length !== lines.length) return null;
  const y = (line: number) => middles[line] ?? 0;
  const chosen = lines.findIndex((l) => l.address === picked);
  const isChosen = (a: Arrow) => a.to === chosen || a.from.includes(chosen);
  const all = arrows(lines).sort((a, b) => Number(isChosen(a)) - Number(isChosen(b)));
  return (
    <svg className="jumps" width={RIGHT} height={Math.max(0, ...middles) + 12} aria-hidden="true">
      {all.map((arrow) => {
        const x = RIGHT - 10 - arrow.lane * LANE;
        const ys = [arrow.to, ...arrow.from].map(y);
        const to = y(arrow.to);
        const froms = arrow.from.map((from) => `M${RIGHT} ${y(from)}H${x}`).join("");
        return (
          <g
            key={`${arrow.to}/${arrow.kind}`}
            className={isChosen(arrow) ? `${arrow.kind} chosen` : arrow.kind}
          >
            <path
              d={`${froms}M${x} ${Math.min(...ys)}V${Math.max(...ys)}M${x} ${to}H${RIGHT - 5}`}
            />
            <path className="head" d={`M${RIGHT} ${to}l-6 -3.5v7z`} />
          </g>
        );
      })}
    </svg>
  );
}
