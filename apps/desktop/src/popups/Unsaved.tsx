import { useState } from "react";
import { closeWindow, useEvery, useStatus } from "../engine";
import { overwrite, type Pending, pending, proceed, save } from "../tableFiles";

/** Asks before changes to the table are lost, or a file that something else changed. */
export function Unsaved({ quitting }: { quitting: boolean }) {
  const [about, setAbout] = useState<Pending>(() => (quitting ? { action: "exit" } : pending()));
  const [message, setMessage] = useState("");
  // Asked again while the window is open, it is about something else.
  useEvery(500, async () => {
    // The same again is not set: that would draw the window again.
    if (!quitting) setAbout((was) => same(was, pending()));
  });

  const does = (work: () => Promise<boolean>) => async () => {
    try {
      if (!(await work())) return;
      await proceed(about);
      // With the main window gone, this one goes by itself.
      if (about.action !== "exit") await closeWindow();
    } catch (error) {
      setMessage(String(error));
    }
  };
  const conflict = about.conflict;
  return (
    <div className="popup">
      {conflict ? (
        <span>
          {conflict} was changed by something else since it was opened or saved. Overwrite it?
        </span>
      ) : (
        <Question />
      )}
      <span className="message" role="alert">
        {message}
      </span>
      <div className="buttons">
        <button
          type="button"
          className="primary"
          onClick={does(() => (conflict ? overwrite() : save(about)))}
        >
          {conflict ? "Overwrite" : "Save"}
        </button>
        {conflict && (
          <button type="button" onClick={does(() => save(about, true))}>
            Save as…
          </button>
        )}
        {!conflict && (
          <button type="button" onClick={does(async () => true)}>
            Discard changes
          </button>
        )}
        <button type="button" onClick={closeWindow}>
          Cancel
        </button>
      </div>
    </div>
  );
}

/** Keeps `was` when `now` says the same, so that nothing is drawn again. */
const same = (was: Pending, now: Pending) =>
  JSON.stringify(was) === JSON.stringify(now) ? was : now;

function Question() {
  const name = useStatus().status?.table.path ?? "";
  return <span>Save the changes to {name || "the table"}? They are lost otherwise.</span>;
}
