/**
 * Where the boxes of a graph go: one column for each step away from the first box, and in it each
 * box as close as possible to what leads to it, so that the lines are short and straight.
 */

export interface Item {
  column: number;
  height: number;
}

/** From a place on the side of one box, so far below its top, to the title of another. */
export interface Edge {
  from: number;
  down: number;
  to: number;
}

export interface Rect {
  x: number;
  y: number;
  width: number;
  height: number;
}

const mean = (values: number[]) =>
  values.length > 0 ? values.reduce((sum, v) => sum + v, 0) / values.length : null;

/**
 * Puts the boxes of one column as close as possible to where they want to be, without touching:
 * those that would overlap become a block, which goes where all of them together are off the least.
 */
function settle(items: Item[], column: number[], wishes: number[], gap: number, tops: number[]) {
  const blocks: { sum: number; count: number }[] = [];
  const offsets: number[] = [];
  let offset = 0;
  column.forEach((item, i) => {
    offsets.push(offset);
    let block = { sum: (wishes[i] ?? 0) - offset, count: 1 };
    offset += (items[item]?.height ?? 0) + gap;
    for (;;) {
      const before = blocks.at(-1);
      if (!before || before.sum / before.count <= block.sum / block.count) break;
      blocks.pop();
      block = { sum: before.sum + block.sum, count: before.count + block.count };
    }
    blocks.push(block);
  });
  const starts = blocks.flatMap((b) => Array<number>(b.count).fill(b.sum / b.count));
  column.forEach((item, i) => {
    tops[item] = (starts[i] ?? 0) + (offsets[i] ?? 0);
  });
}

/** The top of each box. `into`: how far below the top of a box its lines end. */
export function topsOf(items: Item[], edges: Edge[], gap: number, into: number) {
  const last = Math.max(0, ...items.map((i) => i.column));
  const columns = Array.from({ length: last + 1 }, (_, c) =>
    items.flatMap((item, i) => (item.column === c ? [i] : [])),
  );
  const tops = items.map(() => 0);
  const columnOf = (i: number) => items[i]?.column ?? 0;
  const top = (i: number) => tops[i] ?? 0;
  const move = (column: number[], wish: (i: number) => number | null) => {
    const wishes = column.map((i) => wish(i) ?? top(i));
    settle(items, column, wishes, gap, tops);
  };
  const forward = () => {
    for (const column of columns.slice(1)) {
      move(column, (i) =>
        mean(
          edges
            .filter((e) => e.to === i && columnOf(e.from) < columnOf(i))
            .map((e) => top(e.from) + e.down - into),
        ),
      );
    }
  };
  move(columns[0] ?? [], () => 0);
  for (let round = 0; round < 4; round++) {
    forward();
    for (const column of columns.slice(0, last).reverse()) {
      move(column, (i) =>
        mean(
          edges
            .filter((e) => e.from === i && columnOf(e.to) > columnOf(i))
            .map((e) => top(e.to) + into - e.down),
        ),
      );
    }
  }
  forward();
  return tops;
}

/** The closest place above or below where nothing is yet. */
export function freePlace(rect: Rect, taken: Rect[], gap: number): Rect {
  const isFree = (y: number) =>
    !taken.some(
      (t) =>
        t.x < rect.x + rect.width + gap / 2 &&
        rect.x < t.x + t.width + gap / 2 &&
        t.y < y + rect.height + gap / 2 &&
        y < t.y + t.height + gap / 2,
    );
  const ys = [rect.y, ...taken.flatMap((t) => [t.y + t.height + gap, t.y - gap - rect.height])];
  const free = ys.filter(isFree).sort((a, b) => Math.abs(a - rect.y) - Math.abs(b - rect.y));
  return { ...rect, y: free[0] ?? rect.y };
}
