import { Switch } from "../Field";
import { List } from "../List";
import { openContextMenu } from "../openContextMenu";
import type { ClassesView, ClassHit } from "../protocol";
import { Mark } from "./Mark";
import { parts } from "./names";

const MENU = [
  "Add class to data structures",
  "Show data structure of class",
  "Copy class name",
  null,
  "Read classes again",
];

/** The classes that fit what is typed. */
export function ClassList(props: {
  view: ClassesView | undefined;
  text: string;
  onText: (text: string) => void;
  members: boolean;
  onMembers: (members: boolean) => void;
  isChosen: (hit: ClassHit) => boolean;
  onPick: (hit: ClassHit) => void;
  empty: string;
}) {
  const { view, text, members } = props;
  const rows = view?.rows ?? [];
  const fit = view?.count ?? 0;
  return (
    <>
      <div className="pane-head">
        <h2>Classes</h2>
        <span className="gap" />
        {view && view.total > 0 && (
          <small>
            {fit > rows.length
              ? `${rows.length.toLocaleString()} of ${fit.toLocaleString()} that fit`
              : `${fit.toLocaleString()}${text.trim() ? " fit" : ""}`}
          </small>
        )}
      </div>
      <div className="bar find-class">
        <input
          aria-label="Find a class"
          placeholder={members ? "Class, field, method or text" : "Find a class"}
          spellCheck={false}
          value={text}
          onChange={(e) => props.onText(e.target.value)}
        />
        <Switch
          label="Also fields, methods and texts in code"
          on={members}
          onChange={props.onMembers}
        />
      </div>
      <List
        label="Classes"
        count={rows.length}
        at={(row) => rows[row]}
        keyOf={(hit, row) => `${row}/${hit.class.name}`}
        isPicked={props.isChosen}
        onPick={props.onPick}
        onMenu={(event, hit, element) => hit && openContextMenu(event, MENU, element)}
        style={{ "--columns": "32px minmax(0, 1fr) minmax(0, 0.7fr)" } as React.CSSProperties}
        empty={view?.total ? "Nothing fits that." : props.empty}
      >
        {(hit) => {
          const { space, short } = parts(hit.class);
          const name = hit.member ? `${short}.${hit.member}` : short;
          return (
            <>
              <Mark kind={hit.kind} />
              <span title={`${hit.class.name}\n${hit.class.file}`}>{name}</span>
              <small title={hit.text ?? space}>{hit.text ? `"${hit.text}"` : space}</small>
            </>
          );
        }}
      </List>
    </>
  );
}
