import { useEffect, useState } from "react";
import { useCommands } from "../commands";
import { type Act, ask } from "../engine";
import type { CodeHit, Status } from "../protocol";
import { label } from "./labels";

const SHOWN = 200;

/** What a search of the code found: texts, instructions and the functions they are in. */
export function CodeSearch(props: {
  status: Status | null;
  act: Act;
  names: boolean;
  onShow: (to: string) => void;
}) {
  const { status, act, names, onShow } = props;
  const search = status?.codeSearch ?? null;
  const [from, setFrom] = useState(0);
  const [hits, setHits] = useState<CodeHit[]>([]);
  const running = search?.progress != null;
  const [id, count] = [search?.id, search?.count ?? 0];
  // Another search starts at the top.
  useEffect(() => {
    if (id !== undefined) setFrom(0);
  }, [id]);
  useEffect(() => {
    if (id === undefined || running) return setHits([]);
    let old = false;
    ask({ type: "codeResults", from, count: SHOWN }).then(
      (rows) => old || setHits(rows),
      () => old || setHits([]),
    );
    return () => {
      old = true;
    };
  }, [id, running, from]);
  const cancel = () => act(ask({ type: "cancelFindCode" }));
  useCommands(
    "code-search",
    [{ name: "Close code search", disabled: !search, run: cancel }],
    "code",
  );
  if (!search) return null;
  const last = Math.min(from + SHOWN, count);
  return (
    <div className="code-search">
      <div className="bar">
        <h2>{search.what}</h2>
        {running ? (
          <small>Searching {Math.round((search.progress ?? 0) * 100)}%</small>
        ) : (
          <small>
            {count === 0 ? "Nothing found" : `${from + 1}–${last} of ${count}`}
            {search.cut && ", the first ones only"}
          </small>
        )}
        <button type="button" disabled={from === 0} onClick={() => setFrom(from - SHOWN)}>
          Previous
        </button>
        <button type="button" disabled={last >= count} onClick={() => setFrom(from + SHOWN)}>
          Next
        </button>
        <button type="button" onClick={cancel}>
          {running ? "Cancel" : "Close"}
        </button>
      </div>
      <small className="message">{search.cannot}</small>
      {search.error && (
        <span className="message" role="alert">
          {search.error}
        </span>
      )}
      <div className="scroll">
        {hits.map((hit) => (
          <div className="found" key={hit.line.address}>
            {hit.text ? (
              <span className="mono" title={hit.text.address}>
                {hit.text.wide ? "UTF-16" : "UTF-8"} “{hit.text.text}”
              </span>
            ) : (
              <span />
            )}
            <button type="button" className="link mono" onClick={() => onShow(hit.line.address)}>
              {hit.line.location ?? hit.line.address}
            </button>
            <span className="mono">{hit.line.text}</span>
            <span className="dim">
              {hit.line.function
                ? (label(hit.line.function, names) ?? hit.line.function.start)
                : ""}
            </span>
          </div>
        ))}
      </div>
    </div>
  );
}
