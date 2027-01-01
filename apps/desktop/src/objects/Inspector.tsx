/** The right of the page Objects: what is chosen, and changing it. */

import { type RefObject, useState } from "react";
import { type Act, ask } from "../engine";
import { Field, Head, onEnter, Switch } from "../Field";
import type { GlobalEdit, GlobalRow, KnownView, ObjectLine, TypeRow } from "../protocolTools";
import { addressAt, canWrite, nextUnnamed, offsetText, type Target, writeRequest } from "./model";

/** A choice that no type has as its name. */
const NEW = "+";

/** An offset typed in hexadecimal, or null. */
export function parseOffset(text: string) {
  const digits = /^([+-]?)(?:0x)?([0-9a-f]+)$/i.exec(text.trim());
  return digits ? Number.parseInt(`${digits[1]}${digits[2]}`, 16) : null;
}

/** One place of an object: what it is, and what is there. */
export function PlaceForm(props: {
  /** Without one, a field that is added. */
  line: ObjectLine | undefined;
  /** The same field more than once: a list in the program. */
  items: ObjectLine[];
  /** Where a new field goes. */
  end: number;
  /** Where the object is, if it can be seen. */
  object: string | null;
  type: string | null;
  /** The global that is open, if one is. */
  global: number | null;
  known: KnownView | undefined;
  act: Act;
  valueBox: RefObject<HTMLInputElement | null>;
  nameBox: RefObject<HTMLInputElement | null>;
  /** The field is there now. `made` is the type that was made for it. */
  onSaved: (offset: number, made: string | null) => void;
}) {
  const { line, items, object, known, act } = props;
  const first = items[0] ?? line;
  const isItem = items.length > 1;
  const was = {
    offset: offsetText(first?.offset ?? props.end),
    name: isItem ? (first?.name.replace(/\[\d+\]$/, "") ?? "") : (first?.name ?? ""),
    kind: line?.kind ?? "4 Bytes",
    size: String(line?.size ?? 4),
    to: line?.typeName ?? "",
  };
  const [edits, setEdits] = useState<Partial<typeof was>>({});
  const [typed, setTyped] = useState<string | null>(null);
  const [problem, setProblem] = useState("");
  const now = { ...was, ...edits };
  const change = (to: Partial<typeof was>) => setEdits({ ...edits, ...to });
  const kinds = known?.kinds ?? [];
  const hasSize = now.kind === "String" || now.kind === "Array of byte";
  const offset = parseOffset(now.offset);
  const isField = line?.field != null;
  const same = isField && Object.keys(edits).length === 0;

  const save = async () => {
    if (offset === null) return setProblem("The offset is a number in hexadecimal.");
    setProblem("");
    const of = props.type ?? nextUnnamed(known);
    const sameKind = line !== undefined && now.kind === line.kind;
    const size = hasSize
      ? Number(now.size) || 1
      : sameKind
        ? line.size
        : (kinds.find((k) => k.name === now.kind)?.size ?? 4);
    // A type that is not a pointer has one in it only if it is that type itself.
    const pointsTo =
      now.kind === "Pointer"
        ? now.to === NEW
          ? ""
          : now.to || null
        : sameKind
          ? line.typeName
          : null;
    const done = await act(
      ask({
        type: "object",
        do: "editField",
        of,
        field: line?.field ?? null,
        change: { offset: offsetText(offset), name: now.name, kind: now.kind, size, pointsTo },
        // The first thing worked out about it: from now on it has a type, still without a name.
        global: props.type ? null : props.global,
      }),
    );
    if (!done) return;
    setEdits({});
    props.onSaved(offset, props.type ? null : of);
  };
  const write = () => {
    if (!line || !object || typed === null) return;
    try {
      const request = writeRequest(line, addressAt(object, line.offset), typed);
      setProblem("");
      act(ask(request)).then((done) => done && setTyped(null));
    } catch (error) {
      setProblem((error as Error).message);
    }
  };
  const value = line?.values[0];
  const writable = line !== undefined && object !== null && canWrite(line.kind) && value != null;

  return (
    <>
      <Head title={line ? `Place at ${offsetText(line.offset)}` : "New field"}>
        {line && !isField && <small>guessed</small>}
      </Head>
      <div className="fields">
        {line && (
          <label>
            Value
            <span className="control">
              <input
                ref={props.valueBox}
                className="mono"
                aria-label="Value of the place"
                spellCheck={false}
                disabled={!writable}
                value={typed ?? value ?? ""}
                onChange={(e) => setTyped(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Escape") setTyped(null);
                  onEnter(e, write);
                }}
              />
              <button type="button" disabled={!writable || typed === null} onClick={write}>
                Write
              </button>
            </span>
          </label>
        )}
        <label>
          Name
          <input
            ref={props.nameBox}
            aria-label="Name of the field"
            spellCheck={false}
            value={now.name}
            onChange={(e) => change({ name: e.target.value })}
            onKeyDown={(e) => onEnter(e, save)}
          />
        </label>
        <label>
          Type
          <select
            aria-label="Type of the field"
            value={now.kind}
            onChange={(e) => change({ kind: e.target.value })}
          >
            {!kinds.some((k) => k.name === now.kind) && (
              <option value={now.kind}>{now.kind}</option>
            )}
            {kinds.map((k) => (
              <option key={k.name} value={k.name}>
                {k.name}
              </option>
            ))}
          </select>
        </label>
        {now.kind === "Pointer" && (
          <label>
            Points to
            <select
              aria-label="Points to"
              value={now.to}
              onChange={(e) => change({ to: e.target.value })}
            >
              <option value="">Nothing known</option>
              <option value={NEW}>A new type without a name</option>
              {known?.types.map((t) => (
                <option key={t.id} value={t.name}>
                  {t.name}
                </option>
              ))}
            </select>
          </label>
        )}
        <div className="control">
          <Field
            label="Offset"
            title="In hexadecimal"
            mono
            value={now.offset}
            onChange={(offset) => change({ offset })}
            onEnter={save}
          />
          {hasSize && (
            <Field
              label="Bytes"
              value={now.size}
              onChange={(size) => change({ size })}
              onEnter={save}
            />
          )}
        </div>
        {isItem && <small>One of {items.length} in a list. The name and offset are of all.</small>}
        {problem && (
          <span className="message" role="alert">
            {problem}
          </span>
        )}
      </div>
      <div className="actions control">
        {isField && (
          <button
            type="button"
            onClick={() =>
              line.field !== null && act(ask({ type: "object", do: "removeField", id: line.field }))
            }
          >
            Remove field
          </button>
        )}
        <button type="button" className="primary grow" disabled={same} onClick={save}>
          {isField ? "Save field" : "Make it a field"}
        </button>
      </div>
    </>
  );
}

/** What a global is, apart from where: a value of a kind, or an object. */
const VALUE = "-";

export function GlobalForm(props: {
  /** None for a new one. */
  global: GlobalRow | undefined;
  /** What a new one starts with. */
  start: { address: string; type: string | null; pointer: boolean };
  known: KnownView | undefined;
  act: Act;
  onSaved: (name: string) => void;
  onCancel: () => void;
}) {
  const { global, start, known, act } = props;
  const was = {
    name: global?.name ?? "",
    address: global?.address ?? start.address,
    what: global ? (global.typeName ?? VALUE) : (start.type ?? "Unknown"),
    pointer: global?.pointer ?? start.pointer,
    kind: global?.kind ?? "4 Bytes",
    note: global?.note ?? "",
  };
  const [edits, setEdits] = useState<Partial<typeof was>>({});
  const now = { ...was, ...edits };
  const change = (to: Partial<typeof was>) => setEdits({ ...edits, ...to });
  const same = !!global && Object.keys(edits).length === 0;
  const kinds = (known?.kinds ?? []).filter((k) => k.name !== "Pointer");

  const save = async () => {
    const name = now.name.trim();
    if (!name || !now.address.trim()) return;
    const what = now.what === NEW ? nextUnnamed(known) : now.what;
    const edit: GlobalEdit = {
      name,
      // Left as it is, it keeps the pointer path it may have.
      address: global && edits.address === undefined ? "" : now.address,
      typeName: what === VALUE ? null : what,
      pointer: what !== VALUE && now.pointer,
      kind: now.kind,
      note: now.note,
    };
    const id = global?.id ?? null;
    if (await act(ask({ type: "object", do: "editGlobal", id, change: edit }))) {
      setEdits({});
      props.onSaved(name);
    }
  };

  return (
    <>
      <Head title={global ? "Global" : "New global"} />
      <div className="fields">
        <Field
          label="Name of the global"
          value={now.name}
          onChange={(name) => change({ name })}
          onEnter={save}
        />
        <Field
          label="Address"
          hint="game.exe+1A2B"
          mono
          value={now.address}
          onChange={(address) => change({ address })}
          onEnter={save}
        />
        <label>
          What is there
          <select
            aria-label="What is there"
            value={now.what}
            onChange={(e) => change({ what: e.target.value })}
          >
            <option value={VALUE}>A single value</option>
            <option value="Unknown">An object, not known yet</option>
            <option value={NEW}>An object of a new type</option>
            {known?.types.map((t) => (
              <option key={t.id} value={t.name}>
                {t.name}
              </option>
            ))}
            {now.what !== VALUE &&
              now.what !== "Unknown" &&
              now.what !== NEW &&
              !known?.types.some((t) => t.name === now.what) && (
                <option value={now.what}>{now.what}</option>
              )}
          </select>
        </label>
        {now.what === VALUE ? (
          <label>
            Value type
            <select
              aria-label="Value type"
              value={now.kind}
              onChange={(e) => change({ kind: e.target.value })}
            >
              {!kinds.some((k) => k.name === now.kind) && (
                <option value={now.kind}>{now.kind}</option>
              )}
              {kinds.map((k) => (
                <option key={k.name} value={k.name}>
                  {k.name}
                </option>
              ))}
            </select>
          </label>
        ) : (
          <Switch
            label="The address holds a pointer to it"
            on={now.pointer}
            onChange={(pointer) => change({ pointer })}
          />
        )}
        <label>
          Note
          <textarea rows={3} value={now.note} onChange={(e) => change({ note: e.target.value })} />
        </label>
      </div>
      <div className="actions control">
        {global ? (
          <button
            type="button"
            onClick={() => act(ask({ type: "object", do: "removeGlobal", id: global.id }))}
          >
            Delete
          </button>
        ) : (
          <button type="button" onClick={props.onCancel}>
            Cancel
          </button>
        )}
        <button
          type="button"
          className="primary grow"
          disabled={same || !now.name.trim() || !now.address.trim()}
          onClick={save}
        >
          {global ? "Save global" : "Add global"}
        </button>
      </div>
    </>
  );
}

export function TypeForm(props: {
  type: TypeRow;
  act: Act;
  onRenamed: (from: string, to: string) => void;
  onOpen: (target: Target) => void;
}) {
  const { type, act } = props;
  const [name, setName] = useState(type.unnamed ? "" : type.name);
  const to = name.trim();
  const same = !to || to === type.name;
  const rename = async () => {
    if (same) return;
    if (await act(ask({ type: "object", do: "renameType", id: type.id, name: to }))) {
      props.onRenamed(type.name, to);
    }
  };
  return (
    <div className="type-form">
      <Head title="Type">
        <small>{type.fields === 1 ? "1 field" : `${type.fields} fields`}</small>
      </Head>
      <div className="fields">
        <Field
          label="Name of the type"
          hint={type.unnamed ? `${type.name}: not named yet` : undefined}
          value={name}
          onChange={setName}
          onEnter={rename}
        />
        {type.way && (
          <button
            type="button"
            className="link"
            onClick={() => type.way && props.onOpen({ way: type.way, type: type.name })}
          >
            Open the one at {type.way}
          </button>
        )}
      </div>
      <div className="actions control">
        <button
          type="button"
          onClick={() => act(ask({ type: "object", do: "removeType", id: type.id }))}
        >
          Delete type
        </button>
        <button type="button" className="primary grow" disabled={same} onClick={rename}>
          Rename
        </button>
      </div>
    </div>
  );
}
