import { useRef, useState } from "react";

// biome-ignore lint/suspicious/noExplicitAny: any function can be a handler
type Handlers = Record<string, (...args: any[]) => unknown>;

/**
 * Functions that stay the same from one render to the next, each doing what the latest render says.
 * For what is drawn by a `memo` component: a new function would have it drawn again.
 */
export function useHandlers<T extends Handlers>(handlers: T): T {
  const latest = useRef(handlers);
  latest.current = handlers;
  const [stable] = useState(
    () =>
      Object.fromEntries(
        Object.keys(handlers).map((name) => [
          name,
          (...args: unknown[]) => latest.current[name]?.(...args),
        ]),
      ) as T,
  );
  return stable;
}
