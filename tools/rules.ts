/**
 * Rules of CLAUDE.md that neither the compiler nor a linter checks. Part of `just check`.
 * Each says what is wrong and what to do about it.
 */

import { execFileSync } from "node:child_process";
import { join } from "node:path";

const ROOT = join(import.meta.dirname, "..");
const run = (program: string, ...args: string[]) =>
  execFileSync(program, args, { cwd: ROOT, encoding: "utf8", maxBuffer: 1 << 28 });
const problems: string[] = [];

// Boundaries between crates.
interface Package {
  name: string;
  dependencies: { name: string; kind: string | null }[];
}
const { packages }: { packages: Package[] } = JSON.parse(
  run("cargo", "metadata", "--format-version=1", "--no-deps"),
);
/** Which of our crates each may use, see "Architecture" in CLAUDE.md. Tests may use more. */
const MAY_USE: Record<string, string[]> = {
  "scry-app": ["scry-protocol"],
  "scry-protocol": [],
  "scry-table": [],
  "scry-core": ["scry-inspector"],
  "scry-inspector": [],
  "scry-session": ["scry-core", "scry-table"],
  "scry-mcp": ["scry-core", "scry-session", "scry-table"],
  "scry-engine": ["scry-protocol", "scry-core", "scry-session", "scry-table", "scry-mcp"],
  "scry-testbed": [],
};
for (const { name, dependencies } of packages) {
  for (const { name: used, kind } of dependencies) {
    if (kind !== null) continue;
    if (used.startsWith("scry-") && !MAY_USE[name]?.includes(used)) {
      problems.push(`${name} must not use ${used}: see "Architecture" in CLAUDE.md`);
    }
    if (used === "tauri" && name !== "scry-app") {
      problems.push(`${name} must not use Tauri: only the app does`);
    }
  }
}

// Commits that are not on GitHub yet.
const log = run("git", "log", "--format=%h %B", "HEAD", "--not", "--remotes");
if (/^(co-authored-by:.*(claude|anthropic)|.*generated with .*claude)/im.test(log)) {
  problems.push("A commit credits an AI: take that line out of its message");
}

for (const problem of problems) console.error(problem);
process.exit(problems.length > 0 ? 1 : 0);
