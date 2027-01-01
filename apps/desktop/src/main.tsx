import { getCurrentWindow } from "@tauri-apps/api/window";
import { StrictMode, useState } from "react";
import { createRoot } from "react-dom/client";
import { ContextMenu } from "./ContextMenu";
import { Code } from "./code/Code";
import { useStatus } from "./engine";
import { MainWindow } from "./main/MainWindow";
import { About } from "./popups/About";
import { AddAddress } from "./popups/AddAddress";
import { Detach } from "./popups/Changed";
import { Collector } from "./popups/Collector";
import { Commands } from "./popups/Commands";
import { FunctionProperties } from "./popups/FunctionProperties";
import { Global } from "./popups/Global";
import { PointerPath } from "./popups/PointerPath";
import { Processes } from "./popups/Processes";
import { Question, ScriptBox } from "./popups/Question";
import { Recovery } from "./popups/Recovery";
import { SetValues } from "./popups/SetValues";
import { Settings } from "./popups/settings/Settings";
import { Unsaved } from "./popups/Unsaved";
import "./style.css";

function CodeWindow({ address }: { address: string }) {
  const { status, act, message } = useStatus();
  const [target] = useState({ address });
  return (
    <div className="popup">
      {message && (
        <span className="message" role="alert">
          {message}
        </span>
      )}
      <Code ownWindow target={target} status={status} act={act} />
      {/* Last: its effects must run after those that offer commands. */}
      <ContextMenu />
    </div>
  );
}

/** Every window loads this page. Labels are given in src-tauri/src/windows.rs. */
function Window({ label }: { label: string }) {
  if (label === "processes") return <Processes />;
  if (label === "commands") return <Commands />;
  if (label === "about") return <About />;
  if (label === "settings") return <Settings />;
  if (label === "question") return <Question />;
  if (label === "box") return <ScriptBox />;
  if (label === "recovery") return <Recovery />;
  if (label === "collector") return <Collector />;
  if (label === "address") return <AddAddress />;
  if (label.startsWith("unsaved")) return <Unsaved quitting={label === "unsaved-exit"} />;
  if (label === "detach") return <Detach then="detach" />;
  if (label === "detach-restart") return <Detach then="restart" />;
  if (label === "detach-exit") return <Detach then="exit" />;
  if (label.startsWith("path-")) return <PointerPath id={Number(label.slice("path-".length))} />;
  if (label === "global-new") return <Global id={null} />;
  if (label.startsWith("global-")) return <Global id={Number(label.slice("global-".length))} />;
  if (label.startsWith("function-")) {
    return <FunctionProperties address={label.slice("function-".length)} />;
  }
  if (label.startsWith("values-")) {
    return <SetValues ids={label.slice("values-".length).split("-").map(Number)} />;
  }
  if (label.startsWith("code-")) {
    return <CodeWindow address={label.slice("code-".length)} />;
  }
  return <MainWindow />;
}

const root = document.getElementById("root");
if (root) {
  createRoot(root).render(
    <StrictMode>
      <Window label={getCurrentWindow().label} />
    </StrictMode>,
  );
}
