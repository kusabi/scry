import { useEffect, useState } from "react";
import { ask, closeWindow, useStatus } from "../engine";
import { Problem } from "../Field";

/** Offers what was not saved when Scry ended without warning. */
export function Recovery() {
  const { status } = useStatus();
  const [message, setMessage] = useState("");
  const found = status?.recovery;
  const gone = !!status && !found;
  useEffect(() => {
    if (gone) closeWindow();
  }, [gone]);
  if (!found) return null;
  const run = (doing: Promise<unknown>) => doing.catch((error) => setMessage(String(error)));
  const minutes = Math.round(found.age / 60);
  return (
    <div className="popup">
      <span>
        Scry ended without saving {found.path ?? "a new table"}. Its changes were kept{" "}
        {minutes < 1 ? "just now" : `${minutes.toLocaleString()} minutes ago`}. Restoring them
        replaces the table that is open.
      </span>
      {found.more > 0 && <small>{found.more} more after this one.</small>}
      <Problem text={message} />
      <div className="buttons">
        <button
          type="button"
          className="primary"
          onClick={() => run(ask({ type: "recover", name: found.name, restore: true }))}
        >
          Restore
        </button>
        <button type="button" onClick={() => run(ask({ type: "recoverLater" }))}>
          Ask next time
        </button>
        <button
          type="button"
          onClick={() => run(ask({ type: "recover", name: found.name, restore: false }))}
        >
          Delete them
        </button>
      </div>
    </div>
  );
}
