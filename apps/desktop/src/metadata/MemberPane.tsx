import { useState } from "react";
import { List } from "../List";
import type { ClassName, ClassUse, ClassView } from "../protocol";
import { type Member, memberIn } from "./names";

/** What a method does, and what is done to a member, under their headings. */
const DOES: [how: string, title: string][] = [
  ["calls", "Calls"],
  ["makes", "Creates"],
  ["reads", "Reads"],
  ["writes", "Changes"],
  ["takes the place of", "Lends out"],
  ["text", "Texts"],
];
const DONE: [how: string, title: string][] = [
  ["calls", "Called by"],
  ["makes", "Created by"],
  ["reads", "Read by"],
  ["writes", "Changed by"],
  ["takes the place of", "Lent out by"],
];

type Row = { head: string; count: number } | { use: ClassUse };

const grouped = (all: ClassUse[], titles: [string, string][]): Row[] =>
  titles.flatMap(([how, title]) => {
    const of = all.filter((use) => use.how === how);
    return of.length ? [{ head: title, count: of.length }, ...of.map((use): Row => ({ use }))] : [];
  });

/** The facts about one field, property or method, what can be done with it and what is linked. */
export function MemberPane(props: {
  view: ClassView;
  member: Member;
  /** Undefined while it is asked. */
  users: ClassUse[] | undefined;
  onLink: (to: ClassName, member: string) => void;
  onClass: (to: ClassName) => void;
  onAdd: () => void;
  onMemory: () => void;
  onCode: () => void;
  onCompile: () => void;
}) {
  const { view, member, users } = props;
  const field =
    member.kind === "field"
      ? view.fields.find((f) => f.name === member.name && f.of === member.of)
      : undefined;
  const property =
    member.kind === "property" ? view.properties.find((p) => p.name === member.name) : undefined;
  const method =
    member.kind === "method" ? view.methods.find((m) => m.id === member.id) : undefined;
  const facts: [string, React.ReactNode][] = [];
  const type = (text: string, to: ClassName | null) =>
    to ? (
      <button type="button" className="link" onClick={() => props.onClass(to)}>
        {text}
      </button>
    ) : (
      text
    );
  if (field) {
    facts.push(["Type", type(field.kind.text, field.kind.class)]);
    if (field.offset !== null) facts.push(["Offset", `+${field.offset}`]);
    if (field.address !== null) facts.push(["Address", field.address]);
    if (field.way !== null) facts.push(["By name", field.way]);
    if (field.value !== null) facts.push(["Value", field.value]);
    if (field.note !== null) facts.push(["Note", field.note]);
  }
  if (property) facts.push(["Type", property.kind], ["Can", property.access]);
  if (method) {
    facts.push(["Code at", method.address ?? method.noCode ?? "Not compiled yet"]);
  }
  /** The row that the keyboard is on. */
  const [at, setAt] = useState(-1);
  const follow = (row: Row) => {
    if ("use" in row && row.use.class) props.onLink(row.use.class, memberIn(row.use.text));
  };
  const uses = method?.uses ?? property?.uses ?? [];
  const rows = [...grouped(uses, DOES), ...grouped(users ?? [], DONE)];
  return (
    <>
      <div className="pane-head">
        <h2 title={member.name}>{member.name}</h2>
        <span className="gap" />
        <small>{member.kind}</small>
      </div>
      {method && <p className="signature mono">{method.signature}</p>}
      <dl className="facts">
        {facts.map(([name, value]) => (
          <div key={name}>
            <dt>{name}</dt>
            <dd className="mono">{value}</dd>
          </div>
        ))}
      </dl>
      <div className="actions control">
        {field?.address != null && (
          <>
            <button type="button" className="primary" onClick={props.onAdd}>
              Add to table
            </button>
            <button type="button" onClick={props.onMemory}>
              Show in memory
            </button>
          </>
        )}
        {method?.address && (
          <button type="button" className="primary" onClick={props.onCode}>
            Show code
          </button>
        )}
        {method && !method.address && !method.noCode && (
          <button
            type="button"
            className="primary"
            title="The program is asked for the code of this method, through the collector"
            onClick={props.onCompile}
          >
            Compile
          </button>
        )}
      </div>
      <List
        label="What it uses and what uses it"
        count={rows.length}
        at={(row) => rows[row]}
        keyOf={(_, row) => row}
        isPicked={(_, row) => row === at}
        onPick={(_, row) => setAt(row)}
        onOpen={follow}
        classOf={(row) => ("head" in row ? "section-head" : undefined)}
        empty={users ? "No code of the program names it." : "Looking…"}
      >
        {(row) =>
          "head" in row ? (
            <h3>
              {row.head} <small>{row.count.toLocaleString()}</small>
            </h3>
          ) : row.use.class ? (
            <span title={row.use.text}>
              <button type="button" className="link" onClick={() => follow(row)}>
                {row.use.text}
              </button>
            </span>
          ) : (
            <span className="dim" title={row.use.text}>
              {row.use.how === "text" ? `"${row.use.text}"` : row.use.text}
            </span>
          )
        }
      </List>
    </>
  );
}
