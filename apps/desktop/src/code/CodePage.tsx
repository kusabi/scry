import { type ComponentProps, useEffect, useRef, useState } from "react";
import { useCommands } from "../commands";
import { Divider } from "../Divider";
import { Registers } from "../debug/Registers";
import { Stack } from "../debug/Stack";
import { useStopped } from "../debug/useStopped";
import type { Act } from "../engine";
import { Memory } from "../memory/Memory";
import type { Status } from "../protocol";
import { useHandlers } from "../useHandlers";
import { useWidths } from "../widths";
import { Code } from "./Code";

const USUAL = [260];
const LEAST = 100;

/** Registers and stack of the stopped program, beside its code. */
function Stand(props: { status: Status; act: Act; onShowCode: (address: string) => void }) {
  const { status, act, onShowCode } = props;
  const { registers, words, message, set, changed } = useStopped(status, act);
  if (message) {
    return (
      <span className="message" role="alert">
        {message}
      </span>
    );
  }
  if (!registers) return null;
  return (
    <>
      <Registers view={registers} set={set} changed={changed} onShowCode={onShowCode} />
      <Stack words={words} onShowCode={onShowCode} />
    </>
  );
}

/** Code, and below it the bytes of memory, with a divider to drag. */
export function CodePage(
  props: ComponentProps<typeof Code> & {
    status: ComponentProps<typeof Memory>["status"];
    /** What the memory view goes to. */
    looking: { address: string } | null;
    /** Whether the page is the one on screen. */
    shown: boolean;
  },
) {
  const { looking, shown, ...rest } = props;
  /** Where a link beside the code leads. */
  const [gone, setGone] = useState<{ address: string } | null>(null);
  useEffect(() => setGone(null), [rest.target]);
  const code = { ...rest, target: gone ?? rest.target };
  const { onShowCode } = useHandlers({
    onShowCode: (address: string) => setGone({ address }),
  });
  const paused = code.status?.paused;
  const pane = useRef<HTMLDivElement>(null);
  const { widths, set, reset, resetAll } = useWidths("memory", USUAL, LEAST);
  const [height = LEAST] = widths;
  useCommands("memory-pane", [{ name: "Reset memory height", run: resetAll }], "code");
  return (
    <>
      <div className={paused ? "code-stop stopped" : "code-stop"}>
        <Code {...code} />
        {paused && code.status && (
          <Stand status={code.status} act={code.act} onShowCode={onShowCode} />
        )}
      </div>
      <Divider
        across
        label="Height of memory"
        width={height}
        // Down makes it lower.
        onStep={(by) => set(0, height - by)}
        onDrag={(y) => {
          const bottom = pane.current?.getBoundingClientRect().bottom;
          if (bottom) set(0, bottom - y);
        }}
        onReset={() => reset(0)}
      />
      <div ref={pane} className="memory-pane" style={{ height }}>
        <Memory target={looking} status={code.status} act={code.act} shown={shown} />
      </div>
    </>
  );
}
