import { useEffect, useState } from "react";
import { useCommands } from "../commands";
import { type Act, ask } from "../engine";
import { openContextMenu } from "../openContextMenu";
import type { ReachedRow, WatchRow } from "../protocol";
import { addToTable } from "./operands";

const ADD = "Add collected address to table";
const MOST_ROWS = 1000;

/** The places in memory that one instruction worked on, most often met first. */
export function Collection(props: { watch: WatchRow; act: Act }) {
  const { watch, act } = props;
  const { id, collected } = watch;
  const [rows, setRows] = useState<ReachedRow[]>([]);
  const [message, setMessage] = useState("");
  const [chosen, setChosen] = useState<string | null>(null);
  // Again when the instruction ran again: what is there changes with it.
  const ran = watch.found.reduce((sum, f) => sum + f.count, 0);

  useEffect(() => {
    let old = false;
    ask({ type: "reached", watch: id, rows: { from: 0, count: MOST_ROWS } }).then(
      (reply) => {
        if (old) return;
        setRows(reply);
        setMessage("");
      },
      (error) => old || setMessage(String(error)),
    );
    return () => {
      old = true;
    };
  }, [id, ran]);

  const place = rows.find((r) => r.address === chosen);
  useCommands("collection", [
    { name: ADD, disabled: !place, run: () => place && act(addToTable(place)) },
  ]);

  if (!collected) return null;
  return (
    <>
      {message && (
        <span className="message" role="alert">
          {message}
        </span>
      )}
      {collected.full && (
        <p className="message" role="status">
          Stopped at {collected.most.toLocaleString()} addresses: more were met, and are not listed.
        </p>
      )}
      {rows.length === 0 ? (
        <p className="empty">
          {watch.active ? "Nothing yet. Make the program run this line." : "Nothing was found."}
        </p>
      ) : (
        rows.map((row) => (
          // biome-ignore lint/a11y/noStaticElementInteractions: the menu is also in the palette
          <div
            key={`${row.address}/${row.size}`}
            className={chosen === row.address ? "touch selected" : "touch"}
            onContextMenu={(event) => {
              setChosen(row.address);
              openContextMenu(event, [["Add to table", ADD]]);
            }}
          >
            <span className="dim">
              {row.read && row.written ? "reads, writes" : row.written ? "writes" : "reads"}
            </span>
            <span className="mono">{row.location ?? row.address}</span>
            <span className="dim">{row.size} bytes</span>
            {row.value !== null && (
              <span className="mono" title="Now">
                {row.value}
              </span>
            )}
            <span className="gap" />
            <span className="dim">{row.count.toLocaleString()}×</span>
            <button type="button" onClick={() => act(addToTable(row))}>
              Add to table
            </button>
          </div>
        ))
      )}
    </>
  );
}
