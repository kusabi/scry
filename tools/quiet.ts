/**
 * Runs commands one after the other and prints only what matters: one line if all pass, or else what
 * the first that failed has to say. `quiet.ts "a command" "another"`.
 */
import { spawnSync } from "node:child_process";

const started = Date.now();
for (const command of process.argv.slice(2)) {
  const run = spawnSync(`${command} 2>&1`, { shell: true, encoding: "utf8", maxBuffer: 1 << 28 });
  if (run.status !== 0) {
    console.log(`${run.stdout?.trim()}\n\nFAILED: ${command}`);
    process.exit(run.status ?? 1);
  }
}
console.log(`Passed in ${((Date.now() - started) / 1000).toFixed(0)}s`);
