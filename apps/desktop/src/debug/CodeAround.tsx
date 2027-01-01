import { Fragment, memo, useEffect, useLayoutEffect, useRef, useState } from "react";
import { Instruction } from "../code/Instruction";
import { byFunction, heading, useNames } from "../code/labels";
import { spaced } from "../code/patching";
import { ask } from "../engine";
import { Headings, useColumns } from "../Headings";
import type { CodeLine } from "../protocol";

const BEFORE = 40;
const COUNT = 100;

/** The code around an instruction, with that one marked. */
export const CodeAround = memo(function CodeAround(props: {
  address: string;
  onShowCode: (address: string) => void;
}) {
  const { address, onShowCode } = props;
  const [lines, setLines] = useState<CodeLine[]>([]);
  const [message, setMessage] = useState("");
  const here = useRef<HTMLDivElement>(null);
  const { names } = useNames();
  const columns = useColumns("asm-table", [124, 62]);

  useEffect(() => {
    let old = false;
    ask({ type: "disassemble", address, before: BEFORE, count: COUNT }).then(
      (lines) => {
        if (old) return;
        setLines(lines);
        setMessage("");
      },
      (error) => old || setMessage(String(error)),
    );
    return () => {
      old = true;
    };
  }, [address]);
  useLayoutEffect(() => {
    // Braces: newer browsers return a promise here, which React takes for a mistake.
    here.current?.scrollIntoView({ block: "center" });
  }, [lines]);

  return (
    <section className="column around" aria-label="Code" style={columns.style}>
      <div className="column-head asm-row">
        <Headings names={["Address", "Bytes", "Opcode"]} of={columns} cell="span" />
      </div>
      {message && (
        <span className="message" role="alert">
          {message}
        </span>
      )}
      <div className="fill">
        {byFunction(lines).map((group) => (
          <Fragment key={group.lines[0]?.address}>
            {group.function && (
              <h3 className="function">Function {heading(group.function, names)}</h3>
            )}
            {group.lines.map((line) => (
              <div
                key={line.address}
                ref={line.address === address ? here : undefined}
                className={line.address === address ? "asm-row selected" : "asm-row"}
              >
                <span className="dim" title={line.location ?? undefined}>
                  {line.address}
                </span>
                <span className="dim">{spaced(line.bytes)}</span>
                <Instruction line={line} names={names} onGo={onShowCode} />
              </div>
            ))}
          </Fragment>
        ))}
      </div>
    </section>
  );
});
