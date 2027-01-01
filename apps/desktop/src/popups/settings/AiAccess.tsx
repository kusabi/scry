import { useState } from "react";
import { Segments, Switch } from "../../Field";
import type { AiLevel, AiView } from "../../protocol";
import type { SectionProps } from "./Settings";

const LEVELS: [AiLevel, string][] = [
  ["look", "Look"],
  ["table", "Edit the table"],
  ["game", "Change the game"],
];
const ABOUT: Record<AiLevel, string> = {
  look: "Read the table and the program's memory and code, scan, and find what uses a value.",
  table:
    "Also add, change and delete entries, names, comments, types and scripts. Each can be undone.",
  game: "Also write memory, turn scripts on and off, pause the program, and set breakpoints and speed.",
};

const ago = (seconds: number) =>
  seconds < 60
    ? `${seconds} s`
    : seconds < 3600
      ? `${Math.floor(seconds / 60)} min`
      : `${Math.floor(seconds / 3600)} h`;

function stateOf({ on, open, seen }: AiView) {
  if (!on) return "Off: no AI gets in.";
  if (!open) return "It did not start. Turn it off and on to try again.";
  if (seen === null) return "On. No AI has used Scry in the last minutes.";
  return `An AI uses Scry. It last asked for something ${ago(seen)} ago.`;
}

/** Whether an AI may use Scry, how far, and what it did. */
export function AiAccess({ options, change }: SectionProps) {
  const { ai } = options;
  const [copied, setCopied] = useState("");
  const copy = (command: string) =>
    navigator.clipboard.writeText(command).then(
      () => setCopied("Copied. Run it once in a terminal."),
      (error) => setCopied(`Not copied: ${error}`),
    );
  return (
    <>
      <p>
        An AI on this computer, such as Claude Code, works on the program and table that you have
        open. What you do not allow is refused.
      </p>
      <Switch
        label="An AI may use Scry"
        on={ai.on}
        onChange={(on) => change({ set: "ai", on, level: ai.level })}
      />
      <Segments
        label="What it may do"
        options={LEVELS}
        value={ai.level}
        onChange={(level) => change({ set: "ai", on: ai.on, level })}
      />
      <small>{ABOUT[ai.level]}</small>
      {ai.command !== null && (
        <div className="bar">
          <button
            type="button"
            title="It has a key in it: do not share it"
            onClick={() => ai.command !== null && copy(ai.command)}
          >
            Copy the command for Claude Code
          </button>
          <small>{copied || "It has a key in it: do not share it."}</small>
        </div>
      )}
      <small>{stateOf(ai)}</small>
      <div className="scroll">
        {ai.deeds.length === 0 && <p className="empty">What an AI does is listed here.</p>}
        {ai.deeds.map((deed, i) => (
          <div key={i} className="deed">
            <small>{ago(deed.age)} ago</small>
            <span>
              {deed.text}
              {deed.count > 1 && ` (${deed.count} times)`}
              {deed.problem && <small className="taken">Not done: {deed.problem}</small>}
            </span>
          </div>
        ))}
      </div>
    </>
  );
}
