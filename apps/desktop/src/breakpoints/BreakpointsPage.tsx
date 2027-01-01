import { useEffect, useState } from "react";
import { replaceWithNothing } from "../code/patching";
import { useCommands } from "../commands";
import { Divider } from "../Divider";
import { CodeAround } from "../debug/CodeAround";
import { HitColumns } from "../debug/HitColumns";
import { Registers } from "../debug/Registers";
import { Stack } from "../debug/Stack";
import { StoppedViews } from "../debug/StoppedViews";
import { type Act, ask } from "../engine";
import { Collection } from "../main/Collection";
import { addToTable } from "../main/operands";
import { Panes } from "../main/Panes";
import type { Status } from "../protocol";
import { useWidths } from "../widths";
import { HitActions } from "./HitActions";
import { Hits, OPEN, REPLACE } from "./Hits";
import { List } from "./List";
import { PointActions } from "./PointActions";
import { type Picked, selected, whereOf } from "./selection";
import { DELETE, remove, type Target, TOGGLE, toggle } from "./toggle";
import { useTouch } from "./useTouch";

const USUAL = [200];
const LEAST = 80;

/** Watches and breakpoints on the left, a hit in the middle, what to do with them on the right. */
export function BreakpointsPage(props: {
  status: Status;
  act: Act;
  onShowCode: (address: string) => void;
  onShowMemory: (address: string) => void;
}) {
  const { status, act, onShowCode, onShowMemory } = props;
  const [picked, setPicked] = useState<Picked | null>(null);
  const [pickedHit, setPickedHit] = useState<string>();
  const chosen = selected(status, picked);
  const watch = chosen?.type === "watch" ? chosen.watch : undefined;
  const collected = !!watch?.collected;
  const hits = chosen?.type === "watch" && !collected ? chosen.hits : [];
  const hit = hits.find((h) => h.next === pickedHit) ?? hits[0];
  const { view, message } = useTouch(hit && watch?.id, hit);
  const { widths, set, reset } = useWidths("hits", USUAL, LEAST);
  const [height = LEAST] = widths;

  // Each stop is shown when it comes.
  const { paused } = status;
  const stop = paused ? `${paused.thread}/${paused.address}` : "";
  useEffect(() => {
    if (!paused) return;
    setPicked(
      paused.breakpoint === null ? { type: "stop" } : { type: "breakpoint", id: paused.breakpoint },
    );
  }, [stop]);

  const target: Target | null =
    chosen?.type === "watch" || chosen?.type === "breakpoint" ? chosen : null;
  const attached = !!status.process?.running;
  const stepping = status.debugger === "stepping";
  const active = status.watches.filter((w) => w.active);
  const instruction = hit?.instruction;
  const operand = view?.operands[0];
  useCommands(
    "breakpoints",
    [
      {
        name: "Pause program",
        keys: "F6",
        disabled: !attached || !!paused || stepping,
        run: () => act(ask({ type: "pause" })),
      },
      {
        name: "Continue program",
        keys: "F5",
        disabled: !paused && !stepping,
        run: () => act(ask({ type: "continue" })),
      },
      { name: TOGGLE, disabled: !target, run: () => target && toggle(act, target) },
      { name: DELETE, disabled: !target, run: () => target && remove(act, target) },
      {
        name: OPEN,
        disabled: !hit,
        run: () => hit && onShowCode(instruction?.address ?? hit.next),
      },
      {
        name: REPLACE,
        disabled: !instruction,
        run: () => instruction && replaceWithNothing(act, instruction),
      },
      {
        name: "Add touched address to table",
        disabled: !operand,
        run: () => operand && act(addToTable(operand)),
      },
      {
        name: "Stop finding code",
        disabled: active.length === 0,
        run: () => act(Promise.all(active.map(({ id }) => ask({ type: "stopWatch", id })))),
      },
      {
        name: "Remove found code",
        disabled: status.watches.length === 0,
        run: () =>
          act(Promise.all(status.watches.map(({ id }) => ask({ type: "removeWatch", id })))),
      },
    ],
    "breakpoints",
  );

  /** Whether the stopped program is what to show: the stop itself, or what made it. */
  const stands =
    chosen?.type === "stop" ||
    (chosen?.type === "breakpoint" && paused?.breakpoint === chosen.breakpoint.id);

  return (
    <Panes
      name="points"
      page="breakpoints"
      labels={["breakpoints", "actions"]}
      left={<List status={status} act={act} selected={chosen} onPick={setPicked} />}
      middle={
        <>
          {chosen?.type === "watch" && (
            <>
              <div className="pane-head">
                <h2>{chosen.title}</h2>
                <span className="gap" />
                <small className="mono">{chosen.watch.address}</small>
              </div>
              {collected ? (
                <div className="fill">
                  <Collection watch={chosen.watch} act={act} />
                </div>
              ) : (
                <>
                  <div className="hits-box" style={{ height }}>
                    <Hits
                      hits={hits}
                      active={chosen.watch.active}
                      picked={hit?.next}
                      onPick={setPickedHit}
                      onShowCode={onShowCode}
                    />
                  </div>
                  <Divider
                    across
                    label="Height of hits"
                    width={height}
                    onStep={(by) => set(0, height + by)}
                    onDrag={(y) => {
                      const top = document.querySelector(".hits-box")?.getBoundingClientRect().top;
                      if (top !== undefined) set(0, y - top);
                    }}
                    onReset={() => reset(0)}
                  />
                  {message && (
                    <span className="message" role="alert">
                      {message}
                    </span>
                  )}
                  {hit && view && (
                    <>
                      <div className="pane-head">
                        <h2>{hit.instruction?.text ?? "Latest time"}</h2>
                        <small>thread {view.registers.thread}</small>
                      </div>
                      <HitColumns
                        name="hit"
                        code={
                          <CodeAround
                            address={hit.instruction?.address ?? hit.next}
                            onShowCode={onShowCode}
                          />
                        }
                        registers={<Registers view={view.registers} onShowCode={onShowCode} />}
                        stack={<Stack words={view.words} onShowCode={onShowCode} />}
                      />
                    </>
                  )}
                </>
              )}
            </>
          )}
          {chosen?.type === "breakpoint" && !stands && (
            <>
              <div className="pane-head">
                <h2>{chosen.breakpoint.location ?? chosen.breakpoint.address}</h2>
              </div>
              <p className="empty">
                Registers and stack show here when the program stops at this breakpoint.
              </p>
            </>
          )}
          {stands && (
            <>
              <div className="pane-head">
                <h2>Paused at {paused?.location ?? paused?.address}</h2>
                <small>thread {paused?.thread}</small>
              </div>
              <StoppedViews status={status} act={act} onShowCode={onShowCode} />
            </>
          )}
        </>
      }
      right={
        <div className="fill">
          {target && (
            <PointActions
              target={target}
              name={
                chosen?.type === "watch"
                  ? chosen.name
                  : chosen?.type === "breakpoint"
                    ? (chosen.breakpoint.location ?? chosen.breakpoint.address)
                    : ""
              }
              act={act}
            />
          )}
          {hit && (
            <HitActions
              key={whereOf(hit)}
              hit={hit}
              view={view}
              act={act}
              onShowCode={onShowCode}
              onShowMemory={onShowMemory}
            />
          )}
        </div>
      }
    />
  );
}
