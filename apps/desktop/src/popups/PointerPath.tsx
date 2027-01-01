import { type ReactNode, useCallback, useState } from "react";
import { ask, closeWindow, useLook, useStatus } from "../engine";
import type { Edit, EntryRow, PathView } from "../protocol";
import {
  bitsOf,
  hasLength,
  isBits,
  isNumber,
  KindSelect,
  MOST_BITS,
  notationsOf,
  sameKind,
} from "../values";

/** The window that changes one entry. Nothing is changed until Save. */
export function PointerPath({ id }: { id: number }) {
  const { status, message } = useStatus();
  const entry = status?.entries.find((e) => e.id === id);
  if (entry) return <Editor key={entry.id} entry={entry} />;
  return (
    <div className="popup">
      <span className="dim">{status ? "That entry is gone." : message}</span>
    </div>
  );
}

/** Where a field of the path leads. */
const Where = ({ at }: { at: string | undefined }) => (
  <span className="where mono dim">{at ?? "—"}</span>
);

function Field(props: { name: string; children: ReactNode }) {
  return (
    <div className="field">
      <span className="dim">{props.name}</span>
      {props.children}
    </div>
  );
}

function Editor({ entry }: { entry: EntryRow }) {
  // As it was when the window opened: only what differs is saved.
  const [was] = useState(entry);
  const [description, setDescription] = useState(was.description);
  const [kind, setKind] = useState(was.kind);
  const [notation, setNotation] = useState(was.notation);
  const [style, setStyle] = useState(was.style);
  const [length, setLength] = useState(String(was.length));
  const [base, setBase] = useState(was.base);
  const [offsets, setOffsets] = useState(was.offsets);
  /** The value the user typed. Until then what is in the program is shown. */
  const [typed, setTyped] = useState<string | null>(null);
  const [view, setView] = useState<PathView | null>(null);
  const [wrong, setWrong] = useState("");
  const [problem, setProblem] = useState("");

  const followed = useCallback(
    (base: string, offsets: string[]) =>
      ({
        type: "followPath",
        id: was.id,
        base,
        // An offset that is empty is none.
        offsets: offsets.filter((o) => o.trim() !== ""),
        kind,
        notation,
        style,
        length: Number(length) || was.length,
      }) as const,
    [was, kind, notation, style, length],
  );
  const draft = useCallback(
    (base: string, offsets: string[]) => ask(followed(base, offsets)),
    [followed],
  );
  // What is typed is looked at again as the program changes, and when it is typed over.
  useLook("path", followed(base, offsets), 200, (got) => {
    if ("data" in got) {
      setView(got.data);
      setWrong("");
    } else {
      setView(null);
      setWrong(got.error);
    }
  });

  const attempt = async (doing: () => Promise<unknown>) => {
    try {
      await doing();
      setProblem("");
    } catch (error) {
      setProblem(String(error));
    }
  };
  /** Makes offsets of the brackets in a path. */
  const split = (path: string, after: string[]) =>
    attempt(async () => {
      const read = await draft(path, after);
      setBase(read.base);
      setOffsets(read.offsets);
    });

  const notations = notationsOf(kind);
  // Bits show as a number unless asked otherwise: a notation of another type means nothing.
  const shown = notations.some(([n]) => n === notation) ? notation : "unsigned";
  const setBits = (start: string, length: string) => {
    const number = (text: string, least: number, most: number) =>
      Math.min(most, Math.max(least, Math.trunc(Number(text)) || least));
    const first = number(start, 0, 7);
    setKind(bitsOf(first, number(length, 1, Math.min(MOST_BITS, 64 - first))));
  };

  const save = () =>
    attempt(async () => {
      // Fails on a path that cannot be saved, before anything is changed.
      const read = await draft(base, offsets);
      // All in one request, so that one undo takes back all of it.
      const edits: Edit[] = [];
      const edit = (next: Edit) => edits.push(next);
      if (description !== was.description) edit({ field: "description", to: description });
      if (read.base !== was.base || read.offsets.join() !== was.offsets.join()) {
        // A place alone clears the offsets: they are put back after it.
        edit({ field: "address", to: read.base });
        edit({ field: "offsets", to: read.offsets });
      }
      const changed = !sameKind(kind, was.kind);
      if (changed) edit({ field: "kind", to: kind });
      if (hasLength(kind) && (changed || Number(length) !== was.length))
        edit({ field: "length", to: Number(length) });
      if (notations.length > 0 && shown !== was.notation) edit({ field: "notation", to: shown });
      // Before the value: that is typed in the order and encoding that are chosen.
      if (style.bigEndian !== was.style.bigEndian || style.utf16 !== was.style.utf16)
        edit({ field: "style", to: style });
      if (typed !== null) edit({ field: "value", to: typed });
      await ask({ type: "editEntries", ids: [was.id], edits });
      await closeWindow();
    });

  // The steps are of the offsets that are not empty.
  let step = 0;
  const steps = offsets.map((o) => (o.trim() === "" ? undefined : view?.steps[++step]));

  return (
    <form
      className="popup entry-editor"
      onSubmit={(e) => {
        e.preventDefault();
        save();
      }}
      onKeyDown={(e) => {
        if (e.key === "Escape") closeWindow();
      }}
    >
      <Field name="Name">
        <input
          // biome-ignore lint/a11y/noAutofocus: the window was just asked for
          autoFocus
          value={description}
          onChange={(e) => setDescription(e.target.value)}
        />
      </Field>
      <Field name="Type">
        <KindSelect label="Type" value={kind} onChange={setKind} withBits />
      </Field>
      {isBits(kind) && (
        <>
          <Field name="First bit">
            <input
              className="mono"
              aria-label="First bit, 0 to 7"
              value={kind.bits.start}
              onChange={(e) => setBits(e.target.value, String(kind.bits.length))}
            />
          </Field>
          <Field name="Bits">
            <input
              className="mono"
              aria-label="How many bits"
              value={kind.bits.length}
              onChange={(e) => setBits(String(kind.bits.start), e.target.value)}
            />
          </Field>
        </>
      )}
      {hasLength(kind) && (
        <Field name="Length">
          <input className="mono" value={length} onChange={(e) => setLength(e.target.value)} />
        </Field>
      )}
      {notations.length > 0 && (
        <Field name="Show as">
          <select
            aria-label="Show as"
            value={shown}
            onChange={(e) => setNotation(e.target.value as typeof notation)}
          >
            {notations.map(([to, name]) => (
              <option key={to} value={to}>
                {name}
              </option>
            ))}
          </select>
        </Field>
      )}
      {isNumber(kind) && (
        <Field name="Byte order">
          <select
            aria-label="Byte order"
            value={style.bigEndian ? "big" : "little"}
            onChange={(e) => setStyle({ ...style, bigEndian: e.target.value === "big" })}
          >
            <option value="little">Little endian</option>
            <option value="big">Big endian</option>
          </select>
        </Field>
      )}
      {kind === "text" && (
        <Field name="Encoding">
          <select
            aria-label="Encoding"
            value={style.utf16 ? "utf16" : "utf8"}
            onChange={(e) => setStyle({ ...style, utf16: e.target.value === "utf16" })}
          >
            <option value="utf8">UTF-8</option>
            <option value="utf16">UTF-16</option>
          </select>
        </Field>
      )}
      <Field name="Value">
        <input
          className="mono"
          aria-label="Value"
          spellCheck={false}
          placeholder="Cannot be read right now"
          value={typed ?? view?.value ?? ""}
          onChange={(e) => setTyped(e.target.value)}
        />
      </Field>
      <hr />
      <Field name="Address">
        <input
          className="mono"
          aria-label="Address"
          spellCheck={false}
          placeholder="game.exe+1A2B"
          value={base}
          onChange={(e) => setBase(e.target.value)}
        />
        <span className="buttons">
          <Where at={view?.steps[0]} />
          {offsets.length > 0 && (
            // Keeps the fields all as wide.
            <button type="button" className="remove" aria-hidden tabIndex={-1}>
              Remove
            </button>
          )}
        </span>
      </Field>
      {offsets.map((offset, at) => (
        <Field key={at} name={`Offset ${at + 1}`}>
          <input
            className="mono"
            aria-label={`Offset ${at + 1}`}
            spellCheck={false}
            value={offset}
            onChange={(e) => setOffsets(offsets.map((o, i) => (i === at ? e.target.value : o)))}
          />
          <span className="buttons">
            <Where at={steps[at]} />
            <button type="button" onClick={() => setOffsets(offsets.filter((_, i) => i !== at))}>
              Remove
            </button>
          </span>
        </Field>
      ))}
      <div className="buttons">
        <button type="button" onClick={() => setOffsets([...offsets, "0"])}>
          Add offset
        </button>
        <button
          type="button"
          title="As one text: [[base]+10]+8"
          disabled={!view}
          onClick={() => view && attempt(() => navigator.clipboard.writeText(view.path))}
        >
          Copy path
        </button>
        <button
          type="button"
          title="Takes the place of the address and offsets"
          onClick={() =>
            attempt(async () => split((await navigator.clipboard.readText()).trim(), []))
          }
        >
          Paste path
        </button>
        <button
          type="button"
          title="Makes offsets of the brackets in the address"
          disabled={!base.trim().startsWith("[")}
          onClick={() => split(base, offsets)}
        >
          Split into offsets
        </button>
      </div>
      <span className="message" role="alert">
        {problem || wrong}
      </span>
      <div className="buttons end">
        <button type="submit" className="primary">
          Save
        </button>
        <button type="button" onClick={closeWindow}>
          Cancel
        </button>
      </div>
    </form>
  );
}
