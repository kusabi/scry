import type { Act } from "../engine";
import { Action } from "./Action";
import { Condition } from "./Condition";
import { isOn, remove, type Target, toggle } from "./toggle";

/** What can be done with a watch or a breakpoint. */
export function PointActions(props: { target: Target; name: string; act: Act }) {
  const { target, name, act } = props;
  const on = isOn(target);
  const point = target.type === "watch" ? target.watch : target.breakpoint;
  return (
    <>
      <div className="pane-head">
        <h2>{target.type === "watch" ? "This watch" : "This breakpoint"}</h2>
        <span className="gap" />
        <small>{name}</small>
      </div>
      <div className="choices">
        <Action
          icon={on ? "pause" : "play"}
          name={on ? "Disable" : "Enable"}
          detail={target.type === "watch" ? "Keeps what it found" : "Keeps its place in the list"}
          onClick={() => toggle(act, target)}
        />
        {target.type === "breakpoint" && (
          <Condition key={target.breakpoint.id} breakpoint={target.breakpoint} act={act} />
        )}
        <Action
          icon="copy"
          name="Copy address"
          detail={point.location ?? point.address}
          onClick={() => act(navigator.clipboard.writeText(point.location ?? point.address))}
        />
        <Action
          icon="delete"
          name="Delete"
          detail={target.type === "watch" ? "Also what it found" : undefined}
          danger
          onClick={() => remove(act, target)}
        />
      </div>
    </>
  );
}
