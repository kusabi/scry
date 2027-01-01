import { type ReactNode, useState } from "react";

/** A part that opens and closes, with what it holds said on the right. */
export function Section(props: {
  name: string;
  summary?: string;
  open?: boolean;
  children: ReactNode;
}) {
  const [open, setOpen] = useState(props.open ?? false);
  return (
    <>
      <button
        type="button"
        className="section-head"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
      >
        <span>
          {open ? "▾" : "▸"} {props.name}
        </span>
        <small>{props.summary}</small>
      </button>
      {open && props.children}
    </>
  );
}
