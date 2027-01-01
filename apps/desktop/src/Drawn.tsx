import { createContext, type ReactNode, useContext, useRef } from "react";

/** Whether the page that a component is on can be seen. A window of its own always can. */
export const PageShown = createContext(true);

/**
 * Leaves what is in it as it was while its page is hidden, and draws it anew when that is shown.
 * For long lists: a status comes ten times a second, for the hidden pages too. Not around anything
 * that offers commands, as those work from other pages.
 */
export function Drawn({ children }: { children: ReactNode }) {
  const shown = useContext(PageShown);
  const last = useRef(children);
  if (shown) last.current = children;
  return last.current;
}
