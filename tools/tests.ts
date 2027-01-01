/**
 * Runs the Rust tests and prints only what failed. `cargo test` takes one test program after
 * another, and all of them each time. This takes several at once, the longest first, and leaves out
 * those that passed before when nothing they are made of has changed.
 *
 * `tests.ts [--live] [--all] [--rounds 50] [name]`
 * - `--live`: the engine's tests on the testbed, which are `#[ignore]`
 * - `--all`: also those that passed before
 * - `--rounds`: all of them so many times, to hunt a bug that depends on timing
 * - a name: only tests with that in their name
 */
import { spawn, spawnSync } from "node:child_process";
import { globSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { availableParallelism } from "node:os";
import { basename, dirname, join } from "node:path";
import { parseArgs } from "node:util";

const ROOT = join(import.meta.dirname, "..");
const { values: options, positionals } = parseArgs({
  allowPositionals: true,
  options: {
    live: { type: "boolean" },
    all: { type: "boolean" },
    rounds: { type: "string", default: "1" },
  },
});
const [name] = positionals.filter((word) => word !== "quiet"); // See the justfile.
const rounds = Number(options.rounds);

/** Most wait for programs they started, and each of them runs several tests at once as it is. */
const AT_ONCE = Math.max(1, Math.floor(availableParallelism() / 2));
/** One that takes longer hangs, in milliseconds. */
const MOST = 300_000;

const cargo = (...args: string[]) => {
  const run = spawnSync("cargo", args, {
    cwd: ROOT,
    encoding: "utf8",
    stdio: ["ignore", "pipe", "inherit"],
    maxBuffer: 1 << 28,
  });
  if (run.status !== 0) process.exit(run.status ?? 1);
  return run.stdout;
};
if (options.live) cargo("build", "-q", "--workspace", "--bin", "scry-testbed");
// Tests of core and the engine start it.
const inspector = spawnSync("node", [join(ROOT, "tools", "inspector.ts")], { cwd: ROOT, stdio: "inherit" });
if (inspector.status !== 0) process.exit(inspector.status ?? 1);

interface Made {
  reason: string;
  executable?: string;
  manifest_path: string;
  profile: { test: boolean };
}
const programs = cargo("test", "-q", "--no-run", "--message-format=json-render-diagnostics", "--workspace")
  .split("\n")
  .filter((line) => line.startsWith("{"))
  .map((line) => JSON.parse(line) as Made)
  .filter((made) => made.reason === "compiler-artifact" && made.profile.test && made.executable)
  .map((made) => ({ path: made.executable as string, folder: dirname(made.manifest_path) }))
  .filter(({ folder }) => !options.live || basename(folder) === "engine");

/** What passed: how long it took, and what it was made of. */
const KEPT = join(ROOT, "target", "tests.json");
type Passed = Record<string, { seconds: number; madeOf: string }>;
let passed: Passed = {};
try {
  passed = JSON.parse(readFileSync(KEPT, "utf8"));
} catch {
  // The first time.
}
const changed = (path: string) => `${path} ${statSync(path).mtimeMs}`;
// What tests use besides their own program, which Cargo makes anew when its code changes.
const others = globSync(
  ["crates/*/{tests,examples}/**/*.*", "crates/testbed/src/**/*.*", "crates/*/src/main.rs", "target/debug/scry-inspector-*.exe"],
  { cwd: ROOT },
).map((path) => changed(join(ROOT, path)));
const beside = others.sort().join("\n").split("").reduce((hash, c) => (hash * 31 + c.charCodeAt(0)) | 0, 7);
const key = (path: string) => `${basename(path)}${options.live ? " live" : ""}`;
const madeOf = (path: string) => `${changed(path)} ${beside}`;

const run = (path: string, folder: string) =>
  new Promise<boolean>((done) => {
    const started = Date.now();
    const args = [...(options.live ? ["--ignored"] : []), ...(name ? [name] : [])];
    const child = spawn(path, args, { cwd: folder, timeout: MOST, windowsHide: true });
    let said = "";
    child.stdout.on("data", (text) => (said += text));
    child.stderr.on("data", (text) => (said += text));
    child.on("error", (error) => (said += error.message));
    child.on("close", (code) => {
      if (code === 0) {
        if (!name) passed[key(path)] = { seconds: (Date.now() - started) / 1000, madeOf: madeOf(path) };
      } else {
        delete passed[key(path)];
        const lines = said.split(/\r?\n/).filter((line) => line.trim() && !/^test .* \.\.\. ok$/.test(line));
        console.log(`${basename(path)}${code === null ? " did not end" : ""}\n${lines.join("\n")}\n`);
      }
      done(code === 0);
    });
  });

const every = options.all || rounds > 1 || name;
const due = programs
  .filter(({ path }) => every || passed[key(path)]?.madeOf !== madeOf(path))
  .sort((a, b) => (passed[key(b.path)]?.seconds ?? 1e9) - (passed[key(a.path)]?.seconds ?? 1e9));
const started = Date.now();
let good = true;
for (let round = 1; round <= rounds && good; round++) {
  const waiting = [...due];
  const worker = async () => {
    for (let next = waiting.shift(); next; next = waiting.shift()) {
      good = (await run(next.path, next.folder)) && good;
    }
  };
  await Promise.all(Array.from({ length: AT_ONCE }, worker));
  if (!good && rounds > 1) console.log(`Round ${round} failed`);
}
// Of programs that are no longer made there is nothing to know.
const made = new Set(programs.map(({ path }) => basename(path)));
const kept = Object.entries(passed).filter(([k]) => options.live || made.has(k.split(" ")[0] as string));
writeFileSync(KEPT, JSON.stringify(Object.fromEntries(kept), null, 1));
if (good) {
  const same = programs.length - due.length;
  const left = same > 0 ? `, ${same} unchanged since they passed` : "";
  console.log(`${due.length} test programs passed in ${((Date.now() - started) / 1000).toFixed(0)}s${left}`);
}
process.exit(good ? 0 : 1);
