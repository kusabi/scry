import { useEffect, useState } from "react";
import { ask, closeWindow, useStatus } from "../engine";
import { Problem } from "../Field";
import { wanted } from "../metadata/collector";

/** The warning before Scry first puts code of its own into a program. */
export function Collector() {
  const { status } = useStatus();
  const [message, setMessage] = useState("");
  const pid = status?.process?.pid;
  // It was about another program.
  const gone = !!status && pid !== wanted()?.pid;
  useEffect(() => {
    if (gone) closeWindow();
  }, [gone]);
  const attach = async () => {
    const compile = wanted()?.compile;
    try {
      await ask({ type: "class", do: "attachCollector", accepted: true });
      if (compile) await ask({ type: "class", do: "compile", ...compile });
      await closeWindow();
    } catch (error) {
      setMessage(String(error));
    }
  };
  return (
    <div className="popup">
      <h2>Put code of Scry into {status?.process?.name}?</h2>
      <span>
        The collector is a few instructions that Scry puts into the program, which the program runs
        to compile a method that has not run yet.
      </span>
      <span className="notice">An anti-cheat may notice it. It is not for online games.</span>
      <Problem text={message} />
      <span className="gap" />
      <div className="buttons">
        <button type="button" className="primary" onClick={attach}>
          Attach
        </button>
        <button type="button" onClick={() => closeWindow()}>
          Cancel
        </button>
      </div>
    </div>
  );
}
