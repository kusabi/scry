import { List } from "../List";
import { openContextMenu } from "../openContextMenu";
import type {
  ClassField,
  ClassMethod,
  ClassName,
  ClassProperty,
  ClassRef,
  ClassView,
} from "../protocol";
import { Mark } from "./Mark";
import { fieldMember, type Member, parts, sameClass } from "./names";

type Row =
  | { head: string; count: number }
  | { field: ClassField }
  | { property: ClassProperty }
  | { method: ClassMethod };

const memberOf = (row: Row): Member | null => {
  if ("field" in row) return fieldMember(row.field);
  if ("property" in row) return { kind: "property", name: row.property.name };
  if ("method" in row) return { kind: "method", name: row.method.name, id: row.method.id };
  return null;
};

const isSame = (a: Member | null, b: Member | null) =>
  !!a && !!b && a.kind === b.kind && a.name === b.name && a.of === b.of && a.id === b.id;

const MENUS = {
  field: [
    "Add field to table",
    "Show field in memory",
    null,
    "Show class of type",
    "Copy member name",
    "Copy address of member",
    null,
    "Add class to data structures",
    "Show data structure of class",
  ],
  property: [
    "Show class of type",
    "Copy member name",
    null,
    "Add class to data structures",
    "Show data structure of class",
  ],
  method: [
    "Show method code",
    "Compile method",
    null,
    "Copy member name",
    "Copy address of member",
    null,
    "Add class to data structures",
    "Show data structure of class",
  ],
};

const rowsOf = (view: ClassView): Row[] => {
  const of = <T,>(head: string, all: T[], row: (one: T) => Row): Row[] =>
    all.length ? [{ head, count: all.length }, ...all.map(row)] : [];
  return [
    ...of("Fields", view.fields, (field) => ({ field })),
    ...of("Properties", view.properties, (property) => ({ property })),
    ...of("Methods", view.methods, (method) => ({ method })),
  ];
};

/** What the class is made from and into, and what it has. */
export function ClassPane(props: {
  view: ClassView;
  chosen: Member | null;
  onChoose: (member: Member) => void;
  onOpen: (member: Member) => void;
  onClass: (to: ClassName) => void;
}) {
  const { view, chosen } = props;
  const rows = rowsOf(view);
  const at = rows.findIndex((row) => isSame(memberOf(row), chosen));
  const links = (title: string, all: ClassRef[], between: string) =>
    all.length > 0 && (
      <>
        <dt>{title}</dt>
        <dd>
          {all.map((one, i) => {
            const to = one.class;
            return (
              <span key={`${one.text}/${i}`}>
                {i > 0 && between}
                {to ? (
                  <button type="button" className="link" onClick={() => props.onClass(to)}>
                    {one.text}
                  </button>
                ) : (
                  <span title="It is not in the files that were read">{one.text}</span>
                )}
              </span>
            );
          })}
        </dd>
      </>
    );
  return (
    <>
      {view.parents.length + view.interfaces.length + view.children.length > 0 && (
        <dl className="made">
          {links("Made from", view.parents, " › ")}
          {links("Interfaces", view.interfaces, ", ")}
          {links("Made from it", view.children, ", ")}
        </dl>
      )}
      <List
        label="Members"
        count={rows.length}
        at={(row) => rows[row]}
        keyOf={(_, row) => row}
        isPicked={(row) => isSame(memberOf(row), chosen)}
        onPick={(row) => {
          const member = memberOf(row);
          if (member) props.onChoose(member);
        }}
        onOpen={(row) => {
          const member = memberOf(row);
          if (member) props.onOpen(member);
        }}
        onMenu={(event, row, element) => {
          const member = row && memberOf(row);
          if (member) openContextMenu(event, MENUS[member.kind], element);
        }}
        classOf={(row) => ("head" in row ? "section-head" : undefined)}
        reveal={at < 0 ? null : at}
        style={
          {
            "--columns": "8.5em minmax(0, 1fr) minmax(0, 1.3fr) minmax(0, 0.8fr)",
          } as React.CSSProperties
        }
        empty="It has no fields, properties or methods."
      >
        {(row) => {
          if ("head" in row) {
            return (
              <h3>
                {row.head} <small>{row.count.toLocaleString()}</small>
              </h3>
            );
          }
          if ("field" in row) {
            const f = row.field;
            const place = f.offset !== null ? `+${f.offset}` : (f.address ?? "");
            const inherited = !sameClass(f.owner, view.class);
            return (
              <>
                <span className="mono dim" title={f.note ?? place}>
                  {place || "—"}
                </span>
                <span title={inherited ? `${f.name}, of ${f.of}` : f.name}>
                  {f.name} {inherited && <small>{parts(f.owner).short}</small>}
                </span>
                <span className="mono dim" title={f.kind.text}>
                  {f.address ? "static " : ""}
                  {f.kind.text}
                </span>
                <span className={f.value === null ? "dim" : "mono"} title={f.value ?? f.note ?? ""}>
                  {f.value ?? f.note}
                </span>
              </>
            );
          }
          if ("property" in row) {
            const p = row.property;
            return (
              <>
                <Mark kind="Property" />
                <span title={p.name}>{p.name}</span>
                <span className="mono dim">{p.kind}</span>
                <span className="dim">{p.access}</span>
              </>
            );
          }
          const m = row.method;
          return (
            <>
              <span className="mono dim" title={m.address ?? m.noCode ?? "Not compiled yet"}>
                {m.address ?? "—"}
              </span>
              <span className="mono signature" title={m.signature}>
                {m.signature}
              </span>
            </>
          );
        }}
      </List>
    </>
  );
}
