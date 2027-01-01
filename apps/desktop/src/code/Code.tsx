import {
  type Dispatch,
  type KeyboardEvent,
  type MouseEvent,
  type SetStateAction,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { type Page, useCommands } from "../commands";
import { type Act, ask, openWindow } from "../engine";
import { goTo } from "../go";
import { Headings, useColumns } from "../Headings";
import { openContextMenu } from "../openContextMenu";
import type { CodeLine, Status, StepKind } from "../protocol";
import { useHandlers } from "../useHandlers";
import { CodeSearch } from "./CodeSearch";
import { codeMenu } from "./codeMenu";
import { type LineHandlers, Listing } from "./Listing";
import { destination, useNames } from "./labels";
import { tellNoted, useNoted } from "./noted";
import { Patches } from "./Patches";
import { replaceWithNothing, spaced } from "./patching";
import { useLineSelection } from "./useLineSelection";
import { useListing } from "./useListing";

/** The same one each time, or the listing would be drawn again. */
const NONE: CodeLine[] = [];

/** Instructions around `target`. Another target adds to where the user has been. */
export function Code(props: {
  target: { address: string } | null;
  status: Status | null;
  act: Act;
  ownWindow?: boolean;
  onShowMemory?: (address: string) => void;
  /** Goes to where the debugger shows what it found. */
  onWatch?: () => void;
  /** The page it is on. */
  page?: Page;
  /** Of several in a window, only one may offer its commands. */
  offers?: boolean;
  /** Where the user has been, for a page that goes along. It then starts nowhere. */
  history?: { visited: string[]; setVisited: Dispatch<SetStateAction<string[]>> };
  /** Tells which function the place that is shown is in, once its code is read. */
  onLocated?: (at: string, start: string | undefined) => void;
  /** Shown while there is nowhere to go. */
  empty?: string;
}) {
  const { target, status, act, ownWindow, onShowMemory, onWatch } = props;
  const { page = "code", offers = true, history, onLocated, empty } = props;
  const own = useState<string[]>([]);
  /** Where the user has been. The last one is shown. */
  const [visited, setVisited] = history ? [history.visited, history.setVisited] : own;
  const [typed, setTyped] = useState("");
  /** The text to find code by. */
  const [looked, setLooked] = useState("");
  const [message, setMessage] = useState("");
  const here = useRef<HTMLDivElement>(null);
  const address = visited.at(-1);
  /** The line with a box to type in. */
  const [editing, setEditing] = useState<string | null>(null);
  const [commenting, setCommenting] = useState<string | null>(null);
  const noted = useNoted();
  const code = useRef<HTMLDivElement>(null);
  const { lines, setLines, onScroll } = useListing(
    // Without a process there is nothing to read.
    status?.process ? address : undefined,
    // Attaching again reads anew, also the same process.
    `${status?.process?.pid}/${status?.patches.map((p) => p.id).join()}/${noted}/${status?.table.path}`,
    code,
    setMessage,
  );
  const columns = useColumns("code", [180, 170, 340]);
  const { picked, line, chosen, selected, isSelected, pick } = useLineSelection(lines);
  const many = selected.length > 1;
  /** Whether the mouse is being dragged over lines. */
  const dragging = useRef(false);
  const { names, toggle } = useNames();
  const start = line?.function?.start;
  const patches = status?.patches ?? [];
  const about = address && lines.find((l) => BigInt(`0x${l.address}`) === BigInt(`0x${address}`));
  const isRead = !!about;
  const aboutStart = about ? about.function?.start : undefined;
  // Before it is drawn, or what goes along would be gone for a moment.
  useLayoutEffect(() => {
    if (address && isRead) onLocated?.(address, aboutStart);
  }, [address, isRead, aboutStart]);

  const visit = (to: string) => setVisited((all) => (all.at(-1) === to ? all : [...all, to]));
  const pid = status?.process?.pid;
  // Another process is other code.
  const shownFor = useRef<number | undefined>(undefined);
  useEffect(() => {
    // What could not be done before may work now.
    setMessage("");
    if (pid === undefined) return;
    if (shownFor.current !== undefined && shownFor.current !== pid) {
      setVisited([]);
      setLines([]);
      setMessage("");
    }
    shownFor.current = pid;
  }, [pid]);
  useEffect(() => {
    if (target) visit(target.address);
  }, [target]);
  // With nowhere to go yet, the program's own code is shown.
  useEffect(() => {
    if (pid === undefined || history) return;
    let old = false;
    ask({ type: "modules" }).then(
      (modules) => {
        if (old) return;
        // The first module is the program itself.
        const [main] = modules;
        if (!main) return;
        setVisited((all) => (all.length ? all : [main.code]));
      },
      (error) => old || setMessage(String(error)),
    );
    return () => {
      old = true;
    };
  }, [pid, address]);

  useEffect(() => {
    pick(address ?? null);
    setEditing(null);
    setCommenting(null);
  }, [address]);

  const paused = status?.paused;
  /** Set by a step: the code page goes to where the program stands when it stops again. */
  const following = useRef(false);
  const stepTo = async (kind: StepKind) => {
    following.current = true;
    if (!(await act(ask({ type: "step", kind })))) following.current = false;
  };
  const runTo = async () => {
    if (!line) return;
    following.current = true;
    if (!(await act(ask({ type: "runTo", address: line.address })))) following.current = false;
  };
  const stoppedAt = paused ? `${paused.thread}/${paused.address}` : "";
  useEffect(() => {
    if (!stoppedAt || !following.current || !paused) return;
    following.current = false;
    visit(paused.address);
  }, [stoppedAt]);
  // Only another address scrolls there, not a change of the code.
  const scrolled = useRef<string | undefined>(undefined);
  useLayoutEffect(() => {
    // A page that is hidden cannot scroll: that waits until it is shown.
    if (!here.current?.offsetParent || scrolled.current === address) return;
    const section = here.current.closest("section");
    const isFirst = section?.querySelector(".line") === here.current;
    // A page about functions shows one from its heading on.
    if (history && isFirst) section?.scrollIntoView({ block: "start" });
    else here.current.scrollIntoView({ block: "center" });
    scrolled.current = address;
  });

  const go = async (to: string) => {
    try {
      // The engine reads what was typed: an address, module+offset or module.Function.
      visit(await ask({ type: "resolve", address: to }));
      setTyped("");
      setMessage("");
    } catch (error) {
      setMessage(String(error));
    }
  };
  /** For the address that was typed, else for the line or function that is picked. */
  const find = async (kind: "uses" | "callers") => {
    const text = typed.trim();
    try {
      const to = text
        ? await ask({ type: "resolve", address: text })
        : kind === "uses"
          ? picked
          : start;
      if (to) await act(ask({ type: "findCode", find: { kind, address: to } }));
    } catch (error) {
      setMessage(String(error));
    }
  };
  const findText = () => {
    const text = looked.trim();
    if (text) act(ask({ type: "findCode", find: { kind: "text", text } }));
  };
  const nothing = async () => {
    // One after the other: each is a patch of its own.
    for (const line of selected) if (!(await replaceWithNothing(act, line))) break;
  };
  const edit = () => line && setEditing(line.address);
  const addBreakpoint = () =>
    line && act(ask({ type: "addBreakpoint", address: line.address, size: 1, kind: "code" }));
  const findAccessed = async () => {
    if (line && (await act(ask({ type: "collect", address: line.address })))) onWatch?.();
  };
  /** The page of the new script shows how it goes. */
  const writeScript = async () => {
    if (!line) return;
    const study = { type: "script", do: "study", address: line.address, byBytes: true } as const;
    if (await act(ask(study))) goTo({ page: "scripts", id: null });
  };
  const trace = () =>
    line && goTo({ page: "trace", from: line.address, place: line.location ?? line.address });
  const setNextLine = () => line && act(ask({ type: "setNextLine", address: line.address }));
  const inMemory = () => address && onShowMemory?.(picked ?? address);
  const back = () => setVisited((all) => (all.length > 1 ? all.slice(0, -1) : all));
  const destined = line && destination(line);
  const follow = () => destined && go(destined);
  const comment = () => line && setCommenting(line.address);
  const save = async (comment: string, header: string) => {
    if (!commenting) return false;
    const request = { type: "setComment", address: commenting, comment, header } as const;
    const saved = await act(ask(request));
    if (saved) tellNoted();
    return !!saved;
  };
  const menu = (event: MouseEvent<HTMLDivElement>) => {
    const rows = event.currentTarget.querySelectorAll<HTMLElement>(".line");
    const clicked = (event.target as Element).closest<HTMLElement>(".line");
    // Boxes to type in keep their own menu.
    if ((event.target as Element).closest(".edit-line")) return;
    // A selected line keeps the others selected with it.
    const at = clicked?.dataset.address;
    const kept = !!at && isSelected(at);
    if (at && !kept) pick(at);
    const row = clicked ?? Array.from(rows).find((r) => r.dataset.address === picked);
    openContextMenu(event, codeMenu(!!ownWindow, many && (!at || kept)), row);
  };
  const toStart = () => {
    if (!start) return;
    // Also when the address was the same before, which would not scroll.
    scrolled.current = undefined;
    pick(start);
    visit(start);
  };
  /** The whole lines, or a part of them: for pasting into a note, or into a box of the app. */
  const copyLine = (what: "line" | "address" | "bytes" | "text") => {
    if (!selected.length) return;
    const texts = selected.map((line) => {
      const bytes = spaced(line.bytes);
      return {
        line: `${line.address}  ${bytes}  ${line.text}`,
        address: line.address,
        bytes,
        text: line.text,
      }[what];
    });
    act(navigator.clipboard.writeText(texts.join("\n")));
  };
  const onKeyDown = (event: KeyboardEvent) => {
    // Text that was selected with the mouse is copied as it is.
    const selecting = window.getSelection()?.isCollapsed === false;
    if (editing || commenting) return;
    const run = { Escape: back, Enter: follow, ";": comment }[event.key];
    if (run) {
      event.preventDefault();
      run();
      return;
    }
    if (event.ctrlKey && event.key.toLowerCase() === "c" && !selecting) {
      event.preventDefault();
      copyLine("line");
      return;
    }
    const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
    if (!step) return;
    const at = lines.findIndex((l) => l.address === picked);
    const to = lines[at + step];
    if (!to) return;
    event.preventDefault();
    pick(to.address, { shiftKey: event.shiftKey, ctrlKey: false });
    const rows = event.currentTarget.querySelectorAll(".line");
    rows[at + step]?.scrollIntoView({ block: "nearest" });
  };
  useCommands(
    ownWindow ? "code-window" : `${page}-lines`,
    !offers
      ? []
      : [
          { name: "Go to target", listKeys: "Enter", disabled: !destined, run: follow },
          { name: "Go back", listKeys: "Esc", disabled: visited.length < 2, run: back },
          { name: "Edit comment", listKeys: ";", disabled: !line, run: comment },
          {
            name: "Open code in own window",
            disabled: !address,
            run: () => address && openWindow({ type: "code", address: picked ?? address }),
          },
          { name: "Replace with nothing", disabled: !selected.length, run: nothing },
          { name: "Edit instruction", disabled: !line, run: edit },
          {
            name: "Copy instruction",
            listKeys: "Ctrl+C",
            disabled: !selected.length,
            run: () => copyLine("line"),
          },
          {
            name: "Copy instruction address",
            disabled: !selected.length,
            run: () => copyLine("address"),
          },
          {
            name: "Copy instruction bytes",
            disabled: !selected.length,
            run: () => copyLine("bytes"),
          },
          {
            name: "Copy instruction text",
            disabled: !selected.length,
            run: () => copyLine("text"),
          },
          { name: "Add breakpoint", keys: "F9", disabled: !line, run: addBreakpoint },
          { name: "Set next line to run here", disabled: !line || !paused, run: setNextLine },
          { name: "Go to start of function", disabled: !start, run: toStart },
          {
            name: "Function properties…",
            disabled: !start,
            run: () => start && act(openWindow({ type: "function", address: start })),
          },
          {
            name: "Find code that uses it",
            disabled: !picked && !typed.trim(),
            run: () => find("uses"),
          },
          { name: "Find callers", disabled: !start && !typed.trim(), run: () => find("callers") },
          { name: "Find what it accesses", disabled: !line || many, run: findAccessed },
          {
            name: names ? "Show module+offset" : "Show function names",
            run: toggle,
          },
          {
            name: "Show instruction in memory",
            disabled: !address || !onShowMemory,
            run: inMemory,
          },
        ],
    page,
  );
  useCommands(
    `${page}-pages`,
    ownWindow || !offers
      ? []
      : [
          { name: "Write script for this code", disabled: !line || many, run: writeScript },
          { name: "Trace from here…", disabled: !line || many, run: trace },
          {
            name: "Show connections of function",
            disabled: !start,
            run: () => start && goTo({ page: "functions", address: start }),
          },
        ],
    page,
  );
  // Without a page: a step is done where the user is, and the code page follows it.
  useCommands(
    `${page}-stepping`,
    ownWindow || !offers
      ? []
      : [
          { name: "Step into", keys: "F11", disabled: !paused, run: () => stepTo("into") },
          { name: "Step over", keys: "F10", disabled: !paused, run: () => stepTo("over") },
          { name: "Step out", keys: "Shift+F11", disabled: !paused, run: () => stepTo("out") },
          { name: "Run to here", keys: "Ctrl+F10", disabled: !paused || !line, run: runTo },
        ],
  );
  const on = useHandlers<LineHandlers>({
    press: (at, event) => {
      if (event.button !== 0) return;
      dragging.current = true;
      pick(at, event);
    },
    enter: (at, event) => {
      if (event.buttons !== 1) dragging.current = false;
      if (dragging.current) pick(at, { shiftKey: true, ctrlKey: false });
    },
    edit: setEditing,
    go,
    write: (at, { expected, bytes }) => act(ask({ type: "patch", address: at, expected, bytes })),
    save,
    done: () => {
      setEditing(null);
      setCommenting(null);
    },
  });
  return (
    <div className="code-view">
      <div className="bar">
        <input
          className="mono"
          aria-label="Go to address"
          placeholder="Go to address"
          autoComplete="off"
          spellCheck={false}
          value={typed}
          onChange={(e) => setTyped(e.target.value)}
          onKeyDown={(e) => {
            if (e.key !== "Enter") return;
            e.preventDefault();
            go(typed.trim());
          }}
        />
        <input
          className="mono"
          aria-label="Find code by text"
          placeholder="Find code by text"
          autoComplete="off"
          spellCheck={false}
          value={looked}
          onChange={(e) => setLooked(e.target.value)}
          onKeyDown={(e) => {
            if (e.key !== "Enter") return;
            e.preventDefault();
            e.stopPropagation();
            findText();
          }}
        />
      </div>
      {message && (
        <span className="message" role="alert">
          {message}
        </span>
      )}
      <div className="listing" style={columns.style}>
        <div className="row head code-head">
          <Headings names={["Address", "Bytes", "Opcode", "Comments"]} of={columns} cell="span" />
        </div>
        {/* biome-ignore lint/a11y/noStaticElementInteractions: keys and menu of the selection */}
        <div
          ref={code}
          className="scroll code"
          tabIndex={-1}
          onKeyDown={onKeyDown}
          onContextMenu={menu}
          onScroll={onScroll}
        >
          {status && !status.process && (
            <p className="empty">No process attached. Attach with Ctrl+P to see its code.</p>
          )}
          {status?.process && !address && empty && <p className="empty">{empty}</p>}
          <Listing
            lines={status?.process && address ? lines : NONE}
            address={address}
            here={here}
            picked={picked}
            chosen={chosen}
            editing={editing}
            commenting={commenting}
            names={names}
            code={code}
            on={on}
          />
        </div>
      </div>
      <CodeSearch status={status} act={act} names={names} onShow={go} />
      <Patches patches={patches} act={act} onShow={go} />
    </div>
  );
}
