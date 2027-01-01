import type { LuaRule } from "../../protocol";
import type { SectionProps } from "./Settings";

const RULES: [LuaRule, string, string][] = [
  ["ask", "Ask every time", "Shows all the code that will run"],
  ["new", "Ask for new code", "Only code that you did not allow before, or that was changed"],
  ["always", "Run it without asking", "Only if you trust every table that you open"],
  ["never", "Never run it", "Such a script cannot be turned on"],
];

/** When the Lua of a script may change the program or the table. */
export function Lua({ options, change }: SectionProps) {
  return (
    <div className="scroll">
      <p>
        Lua that only reads always runs. Files, other programs and the network are closed to all of
        it. For Lua that changes the program or the table:
      </p>
      {RULES.map(([rule, name, about]) => (
        <label key={rule} className="choice">
          <input
            type="radio"
            name="lua"
            checked={options.lua === rule}
            onChange={() => change({ set: "lua", rule })}
          />
          <span>
            {name}
            <small>{about}</small>
          </span>
        </label>
      ))}
    </div>
  );
}
