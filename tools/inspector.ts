/**
 * Builds `scry-inspector` for both bitnesses and puts `scry-inspector-64.exe` and `-32.exe` beside the
 * engine. Prints nothing when all is well.
 *
 * `inspector.ts [--release]`
 */
import { spawnSync } from "node:child_process";
import { copyFileSync, existsSync, readFileSync, renameSync, rmSync } from "node:fs";
import { join } from "node:path";

const ROOT = join(import.meta.dirname, "..");
const TARGET = join(ROOT, "target");
const release = process.argv.includes("--release");
const profile = release ? "release" : "debug";

const same = (a: string, b: string) => existsSync(b) && readFileSync(a).equals(readFileSync(b));

function build(bits: number, args: string[], from: string) {
  const more = release ? ["--release"] : [];
  const run = spawnSync("cargo", ["build", "-q", ...args, "--bin", "scry-inspector", ...more], {
    cwd: ROOT,
    stdio: "inherit",
  });
  if (run.status !== 0) {
    if (bits === 32) console.error("For 32-bit programs: rustup target add i686-pc-windows-msvc");
    process.exit(run.status ?? 1);
  }
  const made = join(TARGET, from, profile, "scry-inspector.exe");
  const wanted = join(TARGET, profile, `scry-inspector-${bits}.exe`);
  if (same(made, wanted)) return;
  // One that runs cannot be written over, but it can be moved out of the way.
  const old = `${wanted}.old`;
  try {
    rmSync(old, { force: true });
    if (existsSync(wanted)) renameSync(wanted, old);
  } catch {
    // The one before that still runs, and the copy below says so if it matters.
  }
  copyFileSync(made, wanted);
}

// `--workspace` for the same features as the other builds, so that nothing is built twice.
build(64, ["--workspace"], "");
build(32, ["-p", "scry-inspector", "--target", "i686-pc-windows-msvc"], "i686-pc-windows-msvc");
