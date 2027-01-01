import type { SectionProps } from "./Settings";

const METHODS: [inside: boolean, name: string, about: string][] = [
  [
    false,
    "Windows debugger",
    "Watches the program from outside, and puts nothing into it. The program can tell that it is being debugged, and threads that hide from debuggers cannot be watched.",
  ],
  [
    true,
    "VEH debugger",
    "Puts code into the program, to debug it from the inside. Also sees threads that hide from debuggers. Anti-cheat or the program's own checks may notice the code.",
  ],
];

/** What catches watches and breakpoints. */
export function Debugger({ options, change }: SectionProps) {
  return (
    <div className="scroll">
      {METHODS.map(([inside, name, about]) => (
        <label key={name} className="choice">
          <input
            type="radio"
            name="debugger"
            checked={options.inside === inside}
            onChange={() => change({ set: "debugger", inside })}
          />
          <span>
            {name}
            <small>{about}</small>
          </span>
        </label>
      ))}
      {options.hides && !options.inside && (
        <p className="notice">
          This program hides threads from debuggers. The Windows debugger cannot see what they do,
          the VEH debugger can.
        </p>
      )}
      <p>A change counts once all watches and breakpoints are off.</p>
    </div>
  );
}
