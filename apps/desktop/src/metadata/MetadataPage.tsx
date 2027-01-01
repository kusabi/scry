import { useState } from "react";
import { useCommands } from "../commands";
import { type Act, ask, useAnswer } from "../engine";
import { Problem } from "../Field";
import { goTo } from "../go";
import { Panes } from "../main/Panes";
import type { ClassName, Status } from "../protocol";
import { ClassList } from "./ClassList";
import { ClassPane } from "./ClassPane";
import { askCollector } from "./collector";
import { Mark } from "./Mark";
import { MemberPane } from "./MemberPane";
import { type Member, memberNamed, parts, sameClass } from "./names";

/** A class that was looked at. `member` is chosen in it: by name until the class is here. */
interface Visit {
  class: ClassName;
  member: Member | string | null;
  /** From the list of classes, where going through it leaves no trail. */
  listed?: boolean;
}

/** The classes that a program was built with. */
export function MetadataPage({ status, act }: { status: Status; act: Act }) {
  const [text, setText] = useState("");
  const [members, setMembers] = useState(false);
  /** Where the user has been. The last one is shown. */
  const [visited, setVisited] = useState<Visit[]>([]);
  const attached = !!status.process;
  const shown = visited.at(-1);
  const cls = shown?.class;

  const { data: list } = useAnswer(
    "classes",
    attached ? { type: "classes", text, members } : null,
    1000,
  );
  const { data: answer, problem } = useAnswer(
    "classDetails",
    attached && cls ? { type: "classDetails", class: cls } : null,
    500,
  );
  const { data: known } = useAnswer("typeOfClass", attached && cls ? { type: "known" } : null);
  // Not that of the class before.
  const view = answer && cls && sameClass(answer.class, cls) ? answer : undefined;
  /** The type of the table that was made from it, or has its name. */
  const type = view && known?.types.find((t) => t.name === view.typeName);
  const named = shown?.member;
  const member = typeof named === "string" ? view && memberNamed(view, named) : named;
  const field =
    member?.kind === "field"
      ? view?.fields.find((f) => f.name === member.name && f.of === member.of)
      : undefined;
  const method =
    member?.kind === "method" ? view?.methods.find((m) => m.id === member.id) : undefined;
  const property =
    member?.kind === "property" ? view?.properties.find((p) => p.name === member.name) : undefined;
  const owner = field?.owner ?? cls;
  const { data: users, fresh } = useAnswer(
    "classUsers",
    attached && owner && member ? { type: "classUsers", class: owner, member: member.name } : null,
    2000,
  );

  const visit = (to: ClassName, chosen: Visit["member"] = null, listed = false) =>
    setVisited((was) => {
      const last = was.at(-1);
      const next = { class: to, member: chosen, listed };
      if (last && sameClass(last.class, to)) return [...was.slice(0, -1), next];
      return [...(listed && last?.listed ? was.slice(0, -1) : was), next];
    });
  const choose = (chosen: Member) =>
    setVisited((was) => was.map((v, i) => (i === was.length - 1 ? { ...v, member: chosen } : v)));
  const back = () => setVisited((was) => (was.length > 1 ? was.slice(0, -1) : was));

  const copy = (what: string) => act(navigator.clipboard.writeText(what));
  const addType = () => cls && act(ask({ type: "class", do: "addType", class: cls }));
  const showType = () => type && goTo({ page: "data", way: type.way ?? "", type: type.name });
  const address = field?.address ?? method?.address;
  const addField = () =>
    cls && field && act(ask({ type: "class", do: "addEntry", class: cls, field: field.name }));
  const showMemory = () => field?.address && goTo({ page: "memory", address: field.address });
  const showCode = () => method?.address && goTo({ page: "code", address: method.address });
  const typeClass = field?.kind.class;
  const pid = status.process?.pid ?? 0;
  const canCompile = !!method && !method.address && !method.noCode;
  const compile = () =>
    cls &&
    method &&
    act(askCollector({ pid, compile: { class: cls, method: method.id } }, !!list?.accepted));
  const attach = () => act(askCollector({ pid, compile: null }, !!list?.accepted));
  const detach = () => act(ask({ type: "class", do: "detachCollector" }));
  const read = () => act(ask({ type: "class", do: "read" }));
  const readable = !!list?.title;
  const compiles = readable && list.compiles;

  useCommands(
    "metadata",
    [
      { name: "Add class to data structures", disabled: !cls || !!type, run: addType },
      { name: "Show data structure of class", disabled: !type, run: showType },
      { name: "Copy class name", disabled: !cls, run: () => cls && copy(cls.name) },
      { name: "Go back to last class", disabled: visited.length < 2, run: back },
      { name: "Add field to table", disabled: !field?.address, run: addField },
      { name: "Show field in memory", disabled: !field?.address, run: showMemory },
      { name: "Show method code", disabled: !method?.address, run: showCode },
      { name: "Compile method", disabled: !canCompile, run: compile },
      {
        name: "Show class of type",
        disabled: !typeClass,
        run: () => typeClass && visit(typeClass),
      },
      {
        name: "Copy member name",
        disabled: !member,
        run: () => member && copy(field?.way ?? member.name),
      },
      { name: "Copy address of member", disabled: !address, run: () => address && copy(address) },
      { name: "Attach collector", disabled: !compiles || list.collector, run: attach },
      { name: "Detach collector", disabled: !list?.collector, run: detach },
      { name: "Read classes again", disabled: !readable || list.reading, run: read },
    ],
    "metadata",
  );

  const empty = !attached
    ? "Select a process to see the classes it was built with."
    : !list
      ? ""
      : list.reading
        ? "Reading the classes…"
        : !readable
          ? "This program has no classes that can be read. Those of .NET programs and of Unity games made with Mono can."
          : "No classes were read.";
  const made = view && parts(view.class);
  return (
    <Panes
      name="metadata"
      page="metadata"
      labels={["classes", "the member"]}
      left={
        <>
          {list?.problem && (
            <p className="notice">
              {list.problem}{" "}
              <button type="button" className="link" onClick={read}>
                Read again
              </button>
            </p>
          )}
          <ClassList
            view={attached ? list : undefined}
            text={text}
            onText={setText}
            members={members}
            onMembers={setMembers}
            isChosen={(hit) =>
              !!cls &&
              sameClass(hit.class, cls) &&
              (hit.member === null || (!!member && hit.member.replace(/\(\)$/, "") === member.name))
            }
            onPick={(hit) => visit(hit.class, hit.member, true)}
            empty={empty}
          />
        </>
      }
      middle={
        <>
          <div className="pane-head class-head">
            {view && <Mark kind={view.kind} />}
            <h2 title={view && `${view.class.name}\n${view.class.file}`}>
              {made?.short ?? (cls ? parts(cls).short : "Class")}
            </h2>
            {view && (
              <small title={view.class.file}>
                {[made?.space, view.class.file].filter(Boolean).join(" in ")}
              </small>
            )}
            <span className="gap" />
            {visited.length > 1 && (
              <button type="button" onClick={back}>
                Back
              </button>
            )}
            <button type="button" disabled={!view} onClick={type ? showType : addType}>
              {type ? "Show structure" : "Add to structures"}
            </button>
          </div>
          <Problem text={problem} />
          {view ? (
            <ClassPane
              key={view.class.name}
              view={view}
              chosen={member ?? null}
              onChoose={choose}
              onOpen={(m) => {
                if (m.kind === "method") showCode();
                if (m.kind === "field") showMemory();
              }}
              onClass={visit}
            />
          ) : (
            <p className="empty">{cls ? "Looking…" : readable ? "Choose a class." : empty}</p>
          )}
        </>
      }
      right={
        <>
          {view && member && (field || property || method) ? (
            <MemberPane
              view={view}
              member={member}
              users={fresh ? users : undefined}
              onLink={visit}
              onClass={visit}
              onAdd={addField}
              onMemory={showMemory}
              onCode={showCode}
              onCompile={compile}
            />
          ) : (
            <>
              <div className="pane-head">
                <h2>Member</h2>
              </div>
              <p className="empty">Choose a field, property or method.</p>
            </>
          )}
          {compiles && (
            <div className="collector">
              <i className={list.collector ? "dot on" : "dot"} />
              <span>
                Collector {list.collector ? "attached" : "not attached"}
                <small>{list.title}. It compiles methods that have not run yet.</small>
              </span>
              <button type="button" onClick={list.collector ? detach : attach}>
                {list.collector ? "Detach" : "Attach…"}
              </button>
            </div>
          )}
        </>
      }
    />
  );
}
