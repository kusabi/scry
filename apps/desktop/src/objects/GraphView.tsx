/**
 * The view Graph of an object: a box for each object it leads to, and a line for each pointer. Drag
 * the background to move around, the wheel zooms, a title moves its box. Boxes stay where they are
 * until one asks for another arrangement, also when the program changes what they are about.
 */

import {
  type CSSProperties,
  type PointerEvent,
  useEffect,
  useLayoutEffect,
  useReducer,
  useRef,
  useState,
} from "react";
import { createPortal } from "react-dom";
import { useCommands } from "../commands";
import { Switch } from "../Field";
import { goTo } from "../go";
import { openContextMenu } from "../openContextMenu";
import type { ObjectNode } from "../protocolTools";
import { type Hand, NameCell, ValueCell } from "./Cells";
import { type Edge, freePlace, type Item, type Rect, topsOf } from "./graphLayout";
import { offsetText, type Place, type Target } from "./model";

/** As in objects.css. */
const ROW = 24;
const WIDTH = 250;
/** Between two columns, for the lines. */
const STEP = 90;
const GAP = 20;
/** Structures with hundreds of fields are for the other views. */
const MOST_LINES = 40;
/** As many as the engine follows. */
const MOST_BOXES = 150;
const ZOOM = { least: 0.15, most: 2 };
/** Smaller than this it cannot be read, so a graph does not open like that. */
const READABLE = 0.75;
const LEVELS = [1, 2, 3, 4];

type Point = [x: number, y: number];
/** How one graph was left. Boxes are known by the way to their object. */
interface Board {
  places: Map<string, Point>;
  /** Those that were moved by hand. */
  moved: Set<string>;
  pan: Point;
  zoom: number;
  /** To bring everything into view, but no smaller than this. */
  fit: number | null;
  chosen: string | null;
  /** The box of which connections were just turned on or off. */
  turnedAt: string | null;
  levels: number;
}
interface Link {
  from: number;
  /** Which row of the box, from its title down. */
  row: number;
  to: number;
}

const heightOf = (node: ObjectNode) =>
  ROW * (1 + Math.min(node.lines.length, MOST_LINES) + (node.lines.length > MOST_LINES ? 1 : 0));
const middle = (row: number) => ROW * (row + 0.5);

function linksOf(nodes: ObjectNode[]): Link[] {
  return nodes.flatMap((node, from) =>
    node.lines.flatMap((line, i) =>
      line.to === null ? [] : [{ from, row: Math.min(i, MOST_LINES) + 1, to: line.to }],
    ),
  );
}

/** Finds a place for the boxes that have none yet. The others stay. */
function arrange(board: Board, nodes: ObjectNode[], links: Link[]) {
  if (nodes.every((n) => board.places.has(n.way))) return;
  const items: Item[] = nodes.map((n) => ({ column: n.level, height: heightOf(n) }));
  const edges: Edge[] = links.map((l) => ({ from: l.from, down: middle(l.row), to: l.to }));
  const tops = topsOf(items, edges, GAP, middle(0));
  const best = (i: number): Point => [(nodes[i]?.level ?? 0) * (WIDTH + STEP), tops[i] ?? 0];
  const old = new Set(board.places.keys());
  const rect = (node: ObjectNode, [x, y]: Point): Rect => ({
    x,
    y,
    width: WIDTH,
    height: heightOf(node),
  });
  const taken = nodes.flatMap((n) => {
    const at = board.places.get(n.way);
    return at ? [rect(n, at)] : [];
  });
  nodes.forEach((node, i) => {
    if (board.places.has(node.way)) return;
    let at = best(i);
    if (old.size > 0) {
      // Beside the line that leads to it, or among other new ones as it would be all arranged anew.
      const link = links.find((l) => l.to === i);
      const from = link && nodes[link.from];
      const start = from && board.places.get(from.way);
      if (link && from && start) {
        const [x, y] = best(link.from);
        at = old.has(from.way)
          ? [start[0] + WIDTH + STEP, start[1] + ROW * link.row]
          : [start[0] + at[0] - x, start[1] + at[1] - y];
      }
      const free = freePlace(rect(node, at), taken, GAP);
      at = [free.x, free.y];
      taken.push(free);
    }
    board.places.set(node.way, at);
  });
}

/** Around the box of which connections were turned, which stays under the mouse. */
function rearrange(board: Board, way: string, nodes: ObjectNode[], links: Link[]) {
  const old = board.places.get(way);
  const there = new Set(nodes.map((n) => n.way));
  for (const gone of [...board.places.keys()].filter((w) => !there.has(w))) {
    board.places.delete(gone);
    board.moved.delete(gone);
  }
  if (board.moved.size === 0) board.places.clear();
  arrange(board, nodes, links);
  const now = board.places.get(way);
  if (!old || !now) return;
  board.pan = [
    board.pan[0] + (old[0] - now[0]) * board.zoom,
    board.pan[1] + (old[1] - now[1]) * board.zoom,
  ];
}

/** Everything in the middle. What does not fit then starts at the first box. */
function fit(board: Board, rects: Rect[], first: Rect, view: Point, least: number) {
  const start: Point = [Math.min(...rects.map((r) => r.x)), Math.min(...rects.map((r) => r.y))];
  const end: Point = [
    Math.max(...rects.map((r) => r.x + r.width)),
    Math.max(...rects.map((r) => r.y + r.height)),
  ];
  const room: Point = [Math.max(1, view[0] - 2 * GAP), Math.max(1, view[1] - 2 * GAP)];
  const wish = Math.min(room[0] / (end[0] - start[0]), room[1] / (end[1] - start[1]), 1);
  const zoom = Math.max(wish, least);
  const along = (side: 0 | 1, first: number) => {
    const size = (end[side] - start[side]) * zoom;
    if (size <= room[side]) return GAP + (room[side] - size) / 2 - start[side] * zoom;
    // Not further than its end, or half of the view is empty.
    return GAP - Math.min(first * zoom, end[side] * zoom - room[side]);
  };
  board.pan = [along(0, first.x), along(1, first.y)];
  board.zoom = zoom;
}

/** From a line of one box to the title of another, on the sides that face each other. */
function curve(from: Rect, y: number, to: Rect) {
  const [start, end, out, back] =
    to.x >= from.x + from.width
      ? [from.x + from.width, to.x, 1, -1]
      : to.x + to.width <= from.x
        ? [from.x, to.x + to.width, -1, 1]
        : [from.x + from.width, to.x + to.width, 1, 1];
  const bend = Math.max(Math.abs(end - start) / 2, STEP / 2);
  const endY = to.y + middle(0);
  return {
    path: `M${start} ${y}C${start + out * bend} ${y} ${end + back * bend} ${endY} ${end} ${endY}`,
    end: [end, endY] as Point,
  };
}

export function GraphView(props: {
  nodes: ObjectNode[];
  /** Those of each node. */
  places: Place[][];
  hand: Hand;
  slot: HTMLElement | null;
  levels: number;
  onLevels: (levels: number) => void;
  /** Shows or hides what is at the other end of these fields. */
  onTurn: (ways: string[], on: boolean) => void;
  onVisit: (target: Target) => void;
}) {
  const { nodes, places, hand, slot, levels, onTurn } = props;
  const box = useRef<HTMLDivElement>(null);
  /** By its first box, so that Back finds it as it was. */
  const boards = useRef(new Map<string, Board>());
  const [, draw] = useReducer((n: number) => n + 1, 0);
  const [view, setView] = useState<Point>([0, 0]);
  /** Whether everything shows, or only the chosen box, else the first, and what it is connected to. */
  const [isAll, setIsAll] = useState(true);
  const [pointed, setPointed] = useState<string | null>(null);

  const root = nodes[0];
  const name = `${root?.typeName} ${root?.way}`;
  let board = boards.current.get(name);
  if (!board) {
    board = {
      places: new Map(),
      moved: new Set(),
      pan: [0, 0],
      zoom: 1,
      fit: READABLE,
      chosen: null,
      turnedAt: null,
      levels,
    };
    boards.current.set(name, board);
  }
  const now = board;
  const links = linksOf(nodes);
  const centre = Math.max(
    0,
    nodes.findIndex((n) => n.way === now.chosen),
  );
  const seen = isAll ? links : links.filter((l) => l.from === centre || l.to === centre);
  const shows = (i: number) =>
    isAll || i === centre || seen.some((l) => l.from === i || l.to === i);
  const rectOf = (i: number): Rect | null => {
    const node = nodes[i];
    const at = node && now.places.get(node.way);
    return at ? { x: at[0], y: at[1], width: WIDTH, height: heightOf(node) } : null;
  };

  // Before it is painted, so that no box is ever seen elsewhere.
  const shape = nodes.map((n) => `${n.way} ${n.level} ${n.lines.length}`).join("|");
  useLayoutEffect(() => {
    if (nodes.length === 0) return;
    if (now.levels !== levels) {
      now.levels = levels;
      if (now.moved.size === 0) now.places.clear();
    }
    if (now.turnedAt) rearrange(now, now.turnedAt, nodes, links);
    else arrange(now, nodes, links);
    now.turnedAt = null;
    draw();
  }, [name, shape]);
  const wantsFit = now.fit;
  useLayoutEffect(() => {
    if (wantsFit === null || view[0] === 0) return;
    const rects = nodes.flatMap((_, i) => (shows(i) ? (rectOf(i) ?? []) : []));
    const first = rectOf(isAll ? 0 : centre);
    if (!first || rects.length === 0) return;
    fit(now, rects, first, view, wantsFit);
    now.fit = null;
    draw();
  });
  useLayoutEffect(() => {
    const element = box.current;
    if (!element) return;
    const look = () => setView([element.clientWidth, element.clientHeight]);
    const observer = new ResizeObserver(look);
    observer.observe(element);
    return () => observer.disconnect();
  }, []);

  /** What is under the mouse stays there. */
  const zoomTo = (wish: number, [x, y]: Point) => {
    const zoom = Math.max(ZOOM.least, Math.min(ZOOM.most, wish));
    const by = zoom / now.zoom;
    now.pan = [x - (x - now.pan[0]) * by, y - (y - now.pan[1]) * by];
    now.zoom = zoom;
    draw();
  };
  const onWheel = useRef<(event: WheelEvent) => void>(() => {});
  onWheel.current = (event) => {
    event.preventDefault();
    const edges = box.current?.getBoundingClientRect();
    if (!edges) return;
    const at: Point = [event.clientX - edges.left, event.clientY - edges.top];
    zoomTo(now.zoom * Math.exp(-event.deltaY / 500), at);
  };
  useEffect(() => {
    const element = box.current;
    const listener = (event: WheelEvent) => onWheel.current(event);
    // React's own cannot keep the page from scrolling.
    element?.addEventListener("wheel", listener, { passive: false });
    return () => element?.removeEventListener("wheel", listener);
  }, []);

  /** Follows the pointer until it is let go. */
  const drag = (event: PointerEvent<HTMLElement>, move: (x: number, y: number) => void) => {
    const element = event.currentTarget;
    element.setPointerCapture(event.pointerId);
    let last: Point = [event.clientX, event.clientY];
    const onMove = (e: globalThis.PointerEvent) => {
      move(e.clientX - last[0], e.clientY - last[1]);
      last = [e.clientX, e.clientY];
      draw();
    };
    const end = () => {
      element.removeEventListener("pointermove", onMove);
      element.removeEventListener("pointerup", end);
      element.removeEventListener("pointercancel", end);
    };
    element.addEventListener("pointermove", onMove);
    element.addEventListener("pointerup", end);
    element.addEventListener("pointercancel", end);
  };
  const choose = (way: string | null) => {
    now.chosen = way;
    draw();
  };
  const turn = (node: ObjectNode, ways: string[], on: boolean) => {
    now.turnedAt = node.way;
    onTurn(ways, on);
  };

  const chosen = nodes.find((n) => n.way === now.chosen);
  const leading = chosen?.lines.filter((l) => l.leads) ?? [];
  const isAnyOn = leading.some((l) => l.to !== null);
  const at = nodes.findIndex((_, i) => places[i]?.some((p) => p.key === hand.picked));
  const pickedLine = nodes[at]?.lines[places[at]?.findIndex((p) => p.key === hand.picked) ?? -1];
  const tidy = () => {
    now.places.clear();
    now.moved.clear();
    arrange(now, nodes, links);
    now.fit = READABLE;
    draw();
  };
  const fitAll = () => {
    now.fit = ZOOM.least;
    draw();
  };
  useCommands(
    "graph",
    [
      { name: "Tidy up graph", run: tidy },
      { name: "Fit graph", run: fitAll },
      {
        name: "Start graph at this object",
        disabled: !chosen || chosen === root,
        run: () => chosen && props.onVisit({ way: chosen.way, type: chosen.typeName }),
      },
      {
        name: "Show or hide connections of object",
        disabled: leading.length === 0,
        run: () =>
          chosen &&
          turn(
            chosen,
            leading.map((l) => l.way),
            !isAnyOn,
          ),
      },
      {
        name: "Show or hide connection of place",
        disabled: !pickedLine?.leads,
        run: () => {
          const node = nodes[at];
          if (node && pickedLine) turn(node, [pickedLine.way], pickedLine.to === null);
        },
      },
      {
        name: "Show graph object in memory",
        disabled: !chosen?.address,
        run: () => chosen?.address && goTo({ page: "memory", address: chosen.address }),
      },
    ],
    "data",
  );

  const inSight = (r: Rect) => {
    const [x, y] = [r.x * now.zoom + now.pan[0], r.y * now.zoom + now.pan[1]];
    return x < view[0] && y < view[1] && x + r.width * now.zoom > 0 && y + r.height * now.zoom > 0;
  };
  const line = (link: Link) => {
    const [from, to] = [rectOf(link.from), rectOf(link.to)];
    if (!from || !to) return null;
    const isOf = (way: string | null) =>
      way !== null && (nodes[link.from]?.way === way || nodes[link.to]?.way === way);
    const { path, end } = curve(from, from.y + middle(link.row), to);
    // Once a box is chosen, the others step back.
    const look = isOf(now.chosen) ? "near" : chosen && !isOf(pointed) ? "far" : undefined;
    return (
      <g key={`${link.from}/${link.row}/${link.to}`} className={look}>
        <path d={path} />
        <circle cx={end[0]} cy={end[1]} r={3} />
      </g>
    );
  };
  const draws = (node: ObjectNode, i: number) => {
    const rect = rectOf(i);
    if (!rect || !shows(i) || !inSight(rect)) return null;
    const rows = places[i]?.slice(0, MOST_LINES) ?? [];
    const menu = [
      ["Start the graph here", "Start graph at this object"],
      ["Show or hide its connections", "Show or hide connections of object"],
      ["Show in memory", "Show graph object in memory"],
    ] as [string, string][];
    return (
      <div
        key={node.way}
        className={["box", i === 0 && "first", node === chosen && "chosen"]
          .filter(Boolean)
          .join(" ")}
        style={{ left: rect.x, top: rect.y, width: WIDTH, height: rect.height }}
        onPointerEnter={() => setPointed(node.way)}
        onPointerLeave={() => setPointed(null)}
        onPointerDown={(event) => {
          event.stopPropagation();
          if (now.chosen !== node.way) choose(node.way);
        }}
      >
        {/* biome-ignore lint/a11y/noStaticElementInteractions: same */}
        <div
          className="title"
          title={node.way}
          onPointerDown={(event) => {
            hand.onPick(null);
            if (event.button !== 0) return;
            drag(event, (x, y) => {
              const old = now.places.get(node.way);
              if (!old) return;
              now.places.set(node.way, [old[0] + x / now.zoom, old[1] + y / now.zoom]);
              now.moved.add(node.way);
            });
          }}
          onContextMenu={(event) => openContextMenu(event, menu)}
        >
          <span>{node.typeName}</span>
          <small className="mono">{node.problem ? "??" : node.address}</small>
        </div>
        {rows.map((place, n) => {
          const way = node.lines[n];
          const { line } = place;
          const shown = way?.leads
            ? `${line.typeName}${line.kind === "Pointer" ? " *" : ""}`
            : undefined;
          return (
            // biome-ignore lint/a11y/noStaticElementInteractions: same
            // biome-ignore lint/a11y/useKeyWithClickEvents: same
            <div
              key={place.key}
              className={place.key === hand.picked ? "field selected" : "field"}
              onClick={() => hand.onPick(place.key)}
              onContextMenu={(event) => {
                if ((event.target as Element).closest("input, select")) return;
                hand.onPick(place.key);
                hand.onMenu(event, place.key, null);
              }}
            >
              <NameCell {...{ hand, place }} shown={line.name || `+${offsetText(line.offset)}`} />
              <ValueCell {...{ hand, place }} shown={shown} />
              {way?.leads && (
                <button
                  type="button"
                  tabIndex={-1}
                  className={way.to === null ? "connector" : "connector on"}
                  title={way.to === null ? "Show this connection" : "Hide this connection"}
                  aria-label={`Connection ${line.name}`}
                  aria-pressed={way.to !== null}
                  onClick={(event) => {
                    event.stopPropagation();
                    turn(node, [way.way], way.to === null);
                  }}
                />
              )}
            </div>
          );
        })}
        {node.lines.length > MOST_LINES && (
          <div className="field dim">and {node.lines.length - MOST_LINES} more</div>
        )}
      </div>
    );
  };
  return (
    <>
      {slot &&
        createPortal(
          <>
            <Switch
              label="All connections"
              title="Off: only the box you click and what it is connected to"
              on={isAll}
              onChange={setIsAll}
            />
            <select
              aria-label="Levels"
              title="How many steps away from the object"
              value={levels}
              onChange={(e) => props.onLevels(Number(e.target.value))}
            >
              {LEVELS.map((n) => (
                <option key={n} value={n}>
                  {n === 1 ? "1 level" : `${n} levels`}
                </option>
              ))}
            </select>
            <button type="button" title="Arranges all boxes anew" onClick={tidy}>
              Tidy up
            </button>
            <button type="button" title="Shows everything at once" onClick={fitAll}>
              Fit
            </button>
          </>,
          slot,
        )}
      {/* biome-ignore lint/a11y/useSemanticElements: not a form */}
      <div
        className="graph"
        ref={box}
        role="group"
        aria-label="Graph of the object"
        // biome-ignore lint/a11y/noNoninteractiveTabindex: takes the keys of its places
        tabIndex={0}
        onPointerDown={(event) => {
          if (event.button !== 0 && event.button !== 1) return;
          if (event.button === 0) {
            choose(null);
            hand.onPick(null);
          }
          drag(event, (x, y) => {
            now.pan = [now.pan[0] + x, now.pan[1] + y];
          });
        }}
      >
        <div
          className="scene"
          style={
            {
              transform: `translate(${Math.round(now.pan[0])}px, ${Math.round(now.pan[1])}px) scale(${now.zoom})`,
            } as CSSProperties
          }
        >
          <svg aria-hidden="true">{seen.map(line)}</svg>
          {nodes.map(draws)}
        </div>
        {nodes.length >= MOST_BOXES && (
          <small className="note">Only the first {MOST_BOXES} objects are here</small>
        )}
      </div>
    </>
  );
}
