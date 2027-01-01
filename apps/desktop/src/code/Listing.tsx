import { Fragment, type MouseEvent, memo, type RefObject } from "react";
import type { CodeLine, Replacement } from "../protocol";
import { CommentBox } from "./CommentBox";
import { EditLine } from "./EditLine";
import { Instruction } from "./Instruction";
import { Jumps } from "./Jumps";
import { byFunction, heading } from "./labels";
import { spaced } from "./patching";

/** What can be done with a line. These must stay the same between renders: see `useHandlers`. */
export type LineHandlers = {
  press: (address: string, event: MouseEvent) => void;
  enter: (address: string, event: MouseEvent) => void;
  edit: (address: string) => void;
  go: (to: string) => void;
  write: (address: string, replacement: Replacement) => Promise<unknown>;
  save: (comment: string, header: string) => Promise<boolean>;
  done: () => void;
};

interface RowProps {
  line: CodeLine;
  /** Whether the first line of the text above is shown elsewhere: as the name of the function. */
  named: boolean;
  selected: boolean;
  /** Given to the line that the listing is about. */
  here: RefObject<HTMLDivElement | null> | undefined;
  box: "edit" | "comment" | null;
  names: boolean;
  on: LineHandlers;
}

const Row = memo(function Row(props: RowProps) {
  const { line, named, selected, here, box, names, on } = props;
  const { address } = line;
  const above = line.header?.split("\n").slice(named ? 1 : 0);
  const note = line.target?.note;
  const padding = line.text === "int3" || line.text === "nop";
  return (
    <>
      {above?.map((text, i) => (
        <div className="above" key={i}>
          {text}
        </div>
      ))}
      {/* biome-ignore lint/a11y/noStaticElementInteractions: the list sees to keys */}
      <div
        ref={here}
        data-address={address}
        className={`line${selected ? " selected" : ""}${padding ? " padding" : ""}`}
        onMouseDown={(e) => on.press(address, e)}
        onMouseEnter={(e) => on.enter(address, e)}
        onDoubleClick={() => on.edit(address)}
      >
        <span className="place" title={address}>
          {line.location ?? address}
        </span>
        <span className="dim bytes">{spaced(line.bytes)}</span>
        <Instruction line={line} names={names} onGo={on.go} />
        <span className="comment">{line.comment ?? (note && `→ ${note}`)}</span>
      </div>
      {box === "edit" && (
        <EditLine
          line={line}
          onWrite={(replacement) => on.write(address, replacement)}
          onDone={on.done}
        />
      )}
      {box === "comment" && <CommentBox line={line} onSave={on.save} onDone={on.done} />}
    </>
  );
});

/**
 * The lines of code under the names of their functions, with arrows for jumps. Hundreds of them, so
 * nothing is drawn again unless what it shows changed.
 */
export const Listing = memo(function Listing(props: {
  lines: CodeLine[];
  /** What the listing is about, and where to put that line. */
  address: string | undefined;
  here: RefObject<HTMLDivElement | null>;
  picked: string | null;
  /** Those selected, when not just the picked one. */
  chosen: ReadonlyMap<string, CodeLine>;
  editing: string | null;
  commenting: string | null;
  names: boolean;
  /** What scrolls. */
  code: RefObject<HTMLDivElement | null>;
  on: LineHandlers;
}) {
  const { lines, address, here, picked, chosen, editing, commenting, names, code, on } = props;
  const about = address === undefined ? null : BigInt(`0x${address}`);
  return (
    <>
      {byFunction(lines).map((group) => {
        const first = group.lines[0];
        const starts = first?.address === group.function?.start;
        /** A function is called what the text above its first line says first. */
        const [name] = (starts && first?.header?.split("\n")) || [];
        return (
          <section key={first?.address}>
            {group.function && (
              <h3 className={name ? "function named" : "function"}>
                {name || `Function ${heading(group.function, names)}`}
              </h3>
            )}
            {group.lines.map((line) => (
              <Fragment key={line.address}>
                <Row
                  line={line}
                  named={!!name && line === first}
                  selected={chosen.size ? chosen.has(line.address) : line.address === picked}
                  here={BigInt(`0x${line.address}`) === about ? here : undefined}
                  box={
                    editing === line.address
                      ? "edit"
                      : commenting === line.address
                        ? "comment"
                        : null
                  }
                  names={names}
                  on={on}
                />
              </Fragment>
            ))}
          </section>
        );
      })}
      <Jumps lines={lines} picked={picked} code={code} />
    </>
  );
});
