import { type MouseEvent, type ReactNode, useEffect, useState } from "react";
import { closeWindow, titleBar } from "../engine";

/** The top of the window, which Windows does not draw. Dragged where there is no button. */
export function TitleBar({ children }: { children: ReactNode }) {
  const [maximised, setMaximised] = useState(false);
  useEffect(() => {
    const look = () => titleBar("look").then(setMaximised, console.error);
    look();
    window.addEventListener("resize", look);
    return () => window.removeEventListener("resize", look);
  }, []);

  const onMouseDown = (event: MouseEvent) => {
    if (event.button !== 0 || (event.target as Element).closest("button, .menu")) return;
    event.preventDefault();
    titleBar(event.detail === 2 ? "maximise" : "drag");
  };
  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: Windows moves windows by keyboard itself
    <header onMouseDown={onMouseDown}>
      <svg className="logo" viewBox="0 0 16 16" aria-hidden="true">
        <circle cx="8" cy="8" r="6.2" />
        <circle cx="8" cy="8" r="2.4" />
      </svg>
      {children}
      <div className="window-buttons">
        <button type="button" aria-label="Minimise" onClick={() => titleBar("minimise")}>
          <svg viewBox="0 0 10 10" aria-hidden="true">
            <path d="M0 5h10" />
          </svg>
        </button>
        <button
          type="button"
          aria-label={maximised ? "Restore" : "Maximise"}
          onClick={() => titleBar("maximise")}
        >
          <svg viewBox="0 0 10 10" aria-hidden="true">
            <path d={maximised ? "M.5 2.5h7v7h-7zM2.5 2.5v-2h7v7h-2" : "M.5.5h9v9h-9z"} />
          </svg>
        </button>
        <button type="button" aria-label="Close" className="close" onClick={closeWindow}>
          <svg viewBox="0 0 10 10" aria-hidden="true">
            <path d="m.5.5 9 9m0-9-9 9" />
          </svg>
        </button>
      </div>
    </header>
  );
}
