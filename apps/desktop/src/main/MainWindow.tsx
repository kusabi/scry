import { type ReactNode, useEffect, useState } from "react";
import { BreakpointsPage } from "../breakpoints/BreakpointsPage";
import { ContextMenu } from "../ContextMenu";
import { CodePage } from "../code/CodePage";
import { openPalette, openSettings, type Page, useCommands, useShortcuts } from "../commands";
import { PageShown } from "../Drawn";
import { closeWindow, openWindow, useOutdated, useStatus } from "../engine";
import { FunctionsPage } from "../functions/FunctionsPage";
import { pageOf, useGoals } from "../go";
import { leave } from "../leaving";
import { MetadataPage } from "../metadata/MetadataPage";
import { ObjectsPage } from "../objects/ObjectsPage";
import { PointersPage } from "../pointers/PointersPage";
import type { Status } from "../protocol";
import { ScriptsPage } from "../scripts/ScriptsPage";
import { restartEngine } from "../tableFiles";
import { TracePage } from "../trace/TracePage";
import { useHandlers } from "../useHandlers";
import { AddressTable } from "./AddressTable";
import { GameSpeed } from "./GameSpeed";
import { MenuBar } from "./MenuBar";
import { Panes } from "./Panes";
import { Results } from "./Results";
import { ScanForm } from "./ScanForm";
import { TableFile } from "./TableFile";
import { TitleBar } from "./TitleBar";

/** `icon` is a path in a 16 by 16 box, drawn as lines. */
const PAGES: { page: Page; name: string; keys: string; icon: string }[] = [
  { page: "table", name: "table", keys: "Ctrl+1", icon: "M2 3h12v10H2zM2 6.5h12M6 6.5V13" },
  { page: "code", name: "code", keys: "Ctrl+2", icon: "M5.5 4 2 8l3.5 4m5-8L14 8l-3.5 4" },
  {
    page: "data",
    name: "data",
    keys: "Ctrl+3",
    icon: "M8 2l5.5 3v6L8 14l-5.5-3V5zM2.5 5 8 8l5.5-3M8 8v6",
  },
  {
    page: "functions",
    name: "functions",
    keys: "Ctrl+4",
    icon: "M8 2v3M4 11V8h8v3M6 2h4v3H6zM2 11h4v3H2zm8 0h4v3h-4z",
  },
  { page: "scripts", name: "scripts", keys: "Ctrl+5", icon: "M4 2h6l3 3v9H4zM6.5 8h4m-4 3h4" },
  {
    page: "pointers",
    name: "pointers",
    keys: "Ctrl+6",
    icon: "M2 4h5v3H2zm7 5h5v3H9zM4.5 7v3.5H9",
  },
  {
    page: "breakpoints",
    name: "breakpoints",
    keys: "Ctrl+7",
    icon: "M13.5 8a5.5 5.5 0 1 1-11 0 5.5 5.5 0 0 1 11 0M8 6.5a1.5 1.5 0 1 1 0 3 1.5 1.5 0 0 1 0-3",
  },
  { page: "trace", name: "trace", keys: "Ctrl+8", icon: "M3 3h6M5 6.5h7M5 10h5M3 13h8" },
  {
    page: "metadata",
    name: "metadata",
    keys: "Ctrl+9",
    icon: "M6 3C4 3 5 7 3 8c2 1 1 5 3 5M10 3c2 0 1 4 3 5-2 1-1 5-3 5",
  },
];

export function MainWindow() {
  const { status, want, act, message } = useStatus();
  const selectProcess = () => act(openWindow({ type: "processes" }));
  const [page, setPage] = useState<Page>("table");
  /** What the code page goes to. */
  const [target, setTarget] = useState<{ address: string } | null>(null);
  const [looking, setLooking] = useState<{ address: string } | null>(null);
  const { showMemory, showCode } = useHandlers({
    showMemory: (address: string) => {
      // Before the page takes the focus.
      setPage("code");
      setLooking({ address });
    },
    showCode: (address: string) => {
      setTarget({ address });
      setPage("code");
    },
  });
  useGoals((goal) => {
    if (goal.page === "code") showCode(goal.address);
    else if (goal.page === "memory") showMemory(goal.address);
    else setPage(pageOf(goal));
  });
  // What waits for an answer opens by itself. Closed unanswered, a button brings it back.
  const question = status?.question?.id;
  const box = status?.luaBox?.id;
  const lost = status?.recovery?.name;
  useEffect(() => {
    if (question !== undefined) act(openWindow({ type: "question" }));
  }, [question]);
  useEffect(() => {
    if (box !== undefined) act(openWindow({ type: "box" }));
  }, [box]);
  useEffect(() => {
    if (lost !== undefined) act(openWindow({ type: "recovery" }));
  }, [lost]);
  const waits = question !== undefined ? "question" : box !== undefined ? "box" : null;
  const attached = !!status?.process?.running;
  useShortcuts(setPage);
  useCommands("window", [
    ...PAGES.map(({ page, name, keys }) => ({
      name: `Show ${name}`,
      keys,
      run: () => setPage(page),
    })),
    { name: "Show all commands", keys: "Ctrl+K", run: () => act(openPalette()) },
    { name: "Select process…", keys: "Ctrl+P", run: selectProcess },
    {
      name: "Detach from process",
      disabled: !status?.process,
      run: () => act(leave("detach")),
    },
    { name: "Restart engine, losing the session", run: () => act(restartEngine()) },
    { name: "Settings…", keys: "Ctrl+,", run: () => act(openSettings()) },
    { name: "About Scry", run: () => act(openWindow({ type: "about" })) },
    { name: "Exit", run: closeWindow },
  ]);
  return (
    <div className="main">
      <TitleBar>
        <MenuBar />
        <TableFile table={status?.table} act={act} />
        <span className="message" role="alert" title={message}>
          {message}
        </span>
        {waits && (
          <button type="button" onClick={() => act(openWindow({ type: waits }))}>
            A script waits for an answer
          </button>
        )}
        {status?.ai && (
          <button
            type="button"
            title="What it did is in the settings"
            onClick={() => act(openSettings())}
          >
            An AI uses Scry, and may: {status.ai}
          </button>
        )}
        <Outdated onRestart={() => act(restartEngine())} />
        <button type="button" className="process" title="Ctrl+P" onClick={selectProcess}>
          <ProcessLabel status={status} />
        </button>
      </TitleBar>
      <nav className="pages" aria-label="Pages">
        {PAGES.map((p) => (
          <button
            key={p.page}
            type="button"
            title={p.keys}
            aria-current={page === p.page ? "page" : undefined}
            onClick={() => setPage(p.page)}
          >
            <svg viewBox="0 0 16 16" aria-hidden="true">
              <path d={p.icon} />
            </svg>
            {p.name.charAt(0).toUpperCase() + p.name.slice(1)}
          </button>
        ))}
      </nav>
      {/* Hidden pages stay, and with them what was typed, selected and scrolled to. */}
      {status && (
        <>
          <PageOf page="table" shown={page}>
            <Panes
              left={<Results status={status} want={want} act={act} onShowMemory={showMemory} />}
              middle={
                <AddressTable
                  status={status}
                  act={act}
                  onWatch={() => setPage("breakpoints")}
                  onShowMemory={showMemory}
                />
              }
              right={
                <>
                  <ScanForm status={status} act={act} />
                  <GameSpeed speed={status.speed} running={attached} act={act} />
                </>
              }
            />
          </PageOf>
          <PageOf page="code" shown={page}>
            <CodePage
              target={target}
              looking={looking}
              status={status}
              act={act}
              onShowMemory={showMemory}
              onWatch={() => setPage("breakpoints")}
              shown={page === "code"}
              offers={page !== "functions"}
            />
          </PageOf>
          <PageOf page="data" shown={page}>
            <ObjectsPage attached={attached} act={act} />
          </PageOf>
          <PageOf page="functions" shown={page}>
            <FunctionsPage status={status} shown={page === "functions"} act={act} />
          </PageOf>
          <PageOf page="scripts" shown={page}>
            <ScriptsPage status={status} act={act} />
          </PageOf>
          <PageOf page="pointers" shown={page}>
            <PointersPage attached={attached} act={act} />
          </PageOf>
          <PageOf page="breakpoints" shown={page}>
            <BreakpointsPage
              status={status}
              act={act}
              onShowCode={showCode}
              onShowMemory={showMemory}
            />
          </PageOf>
          <PageOf page="trace" shown={page}>
            <TracePage attached={attached} act={act} />
          </PageOf>
          <PageOf page="metadata" shown={page}>
            <MetadataPage key={status.process?.pid} status={status} act={act} />
          </PageOf>
        </>
      )}
      {/* Last: its effects must run after those that offer commands. */}
      <ContextMenu />
    </div>
  );
}

function PageOf(props: { page: Page; shown: Page; children: ReactNode }) {
  const shown = props.page === props.shown;
  return (
    <PageShown value={shown}>
      <div className="page" hidden={!shown}>
        {props.children}
      </div>
    </PageShown>
  );
}

/** Always tells how the target is. */
function ProcessLabel({ status }: { status: Status | null }) {
  const process = status?.process;
  if (!process) {
    return (
      <>
        <i className="dot" />
        Select process…
        <small>detached</small>
      </>
    );
  }
  const debuggers = {
    attached: ", debugger attached",
    leaving: ", debugger leaving…",
    paused: "",
    stepping: ", stepping",
  };
  const paused = process.running && status.debugger === "paused";
  const state = !process.running ? "has ended" : paused ? "paused" : "running";
  return (
    <>
      <i className={process.running ? (paused ? "dot paused" : "dot on") : "dot off"} />
      {process.name}
      {process.running && status.speed.speed !== 1 && (
        <span className="speed" title="Game speed, set on the page Table">
          {status.speed.speed}x
        </span>
      )}
      <small>
        <span className="pid">PID {process.pid}, </span>
        {state}
        {status.debugger && process.running && debuggers[status.debugger]}
      </small>
    </>
  );
}

function Outdated({ onRestart }: { onRestart: () => void }) {
  const outdated = useOutdated();
  if (!outdated) return null;
  return (
    <button
      type="button"
      title="The attached process and the scan are lost, and unsaved changes to the table"
      onClick={onRestart}
    >
      New engine built: restart it
    </button>
  );
}
