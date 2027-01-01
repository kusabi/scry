import { type Act, ask } from "../engine";
import { openContextMenu } from "../openContextMenu";
import type { Status } from "../protocol";
import { Icon } from "./Icon";
import { KINDS, type Picked, type Selected, watchTitle } from "./selection";
import { DELETE, remove, TOGGLE, toggle } from "./toggle";

/** The processor has this many places, which watches and breakpoints share. */
const PLACES = 4;

/** The watches and breakpoints, each with buttons to turn it on and off and to delete it. */
export function List(props: {
  status: Status;
  act: Act;
  selected: Selected;
  onPick: (picked: Picked) => void;
}) {
  const { status, act, selected, onPick } = props;
  const { paused, watches, breakpoints, slotsUsed, hiddenThreads } = status;
  const stepping = status.debugger === "stepping";
  const items = [
    ...watches.map((watch) => ({
      type: "watch" as const,
      id: watch.id,
      on: watch.active,
      title: watchTitle(status, watch),
      detail: [
        "Watch",
        `${watch.found.reduce((sum, f) => sum + f.count, 0).toLocaleString()} uses`,
        ...(watch.limited ? ["counted in part"] : []),
      ],
      target: { type: "watch" as const, watch },
    })),
    ...breakpoints.map((breakpoint) => ({
      type: "breakpoint" as const,
      id: breakpoint.id,
      on: breakpoint.enabled,
      title: breakpoint.location ?? breakpoint.address,
      detail: [
        `Breakpoint: ${KINDS[breakpoint.kind].toLowerCase()}`,
        `${breakpoint.hits.toLocaleString()} stops`,
        ...(breakpoint.software ? ["in the code"] : []),
      ],
      target: { type: "breakpoint" as const, breakpoint },
    })),
  ];
  /** Lets the stopped program go on, shown on what stopped it. */
  const resume = (
    <button
      type="button"
      className="primary"
      title="F5"
      onClick={() => act(ask({ type: "continue" }))}
    >
      Continue
    </button>
  );
  const picked = (type: string, id: number) =>
    (selected?.type === "watch" && type === "watch" && selected.watch.id === id) ||
    (selected?.type === "breakpoint" && type === "breakpoint" && selected.breakpoint.id === id);
  return (
    <>
      <div className="pane-head">
        <span className="places" title="Places of the processor that are in use">
          {Array.from({ length: PLACES }, (_, i) => (
            <i key={i} className={i < slotsUsed ? "used" : undefined} />
          ))}
          {slotsUsed} of {PLACES} hardware
        </span>
      </div>
      {hiddenThreads > 0 && (
        <p
          className="notice"
          role="status"
          title="These threads told Windows not to report them to debuggers. A breakpoint in one would end the program, so none is set there."
        >
          {hiddenThreads} {hiddenThreads === 1 ? "thread" : "threads"} left out: hidden from
          debuggers
        </p>
      )}
      <div className="fill points">
        {stepping && (
          <p className="notice" role="status">
            Stepping. F5 gives the step up, if the thread waits for something.
          </p>
        )}
        {paused && (
          <div className={selected?.type === "stop" ? "point selected" : "point"}>
            <button type="button" className="what" onClick={() => onPick({ type: "stop" })}>
              <span>
                <i className="dot paused" /> Paused at {paused.location ?? paused.address}
              </span>
              <small>thread {paused.thread}</small>
            </button>
            {paused.breakpoint === null && resume}
          </div>
        )}
        {items.length === 0 && (
          <p className="empty">
            Select an address in the table, then "Find what writes" (F7) or "Find what accesses"
            (F8). Or select an instruction under Code and "Add breakpoint" (F9).
          </p>
        )}
        {items.map((item) => (
          // biome-ignore lint/a11y/noStaticElementInteractions: the menu is also in the palette
          <div
            key={`${item.type}/${item.id}`}
            className={`point${picked(item.type, item.id) ? " selected" : ""}${item.on ? "" : " off"}`}
            onContextMenu={(event) => {
              onPick(item);
              openContextMenu(event, [
                [item.on ? "Disable" : "Enable", TOGGLE],
                ["Delete", DELETE],
              ]);
            }}
          >
            <button type="button" className="what" onClick={() => onPick(item)}>
              <span>{item.title}</span>
              <small>{item.detail.join(", ")}</small>
            </button>
            {item.type === "breakpoint" && paused?.breakpoint === item.id && resume}
            <button
              type="button"
              className="tool"
              title={item.on ? "Pause: turn it off" : "Continue: turn it on"}
              aria-label={item.on ? "Disable" : "Enable"}
              onClick={() => toggle(act, item.target)}
            >
              <Icon name={item.on ? "pause" : "play"} />
            </button>
            <button
              type="button"
              className="tool danger"
              title="Delete"
              aria-label="Delete"
              onClick={() => remove(act, item.target)}
            >
              <Icon name="delete" />
            </button>
          </div>
        ))}
      </div>
    </>
  );
}
