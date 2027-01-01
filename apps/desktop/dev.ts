/**
 * `just dev`: shows the app, and brings each change to the screen.
 *
 * Not `tauri dev`: on a change it ends all that the app started, so also the engine, and with it the
 * session. In the middle of a watch that ends the target as well.
 */

import { type ChildProcess, spawn } from "node:child_process";
import type { Plugin } from "vite";

const ROOT = "../..";

/** What `just types` does. */
const TYPES = "run -q -p scry-protocol --features types --example types".split(" ");

/**
 * One program, with the features that the whole workspace needs. With `-p` they would be fewer, so
 * `just check` would make another engine from the same code, and the app would call that a new one.
 */
const only = (what: string, program: string) => [what, "--workspace", "--bin", program];

function cargo(...args: string[]) {
  return new Promise<boolean>((done) => {
    const child = spawn("cargo", args, { cwd: ROOT, stdio: "inherit" });
    child.on("error", (error) => {
      console.error(`Cannot run cargo: ${error.message}`);
      done(false);
    });
    child.on("close", (code) => done(code === 0));
  });
}

/** Both bitnesses of `scry-inspector`, beside the engine. */
function inspector() {
  return new Promise<void>((done) => {
    const child = spawn("node", ["tools/inspector.ts"], { cwd: ROOT, stdio: "inherit" });
    child.on("error", (error) => {
      console.error(`Cannot build the inspector: ${error.message}`);
      done();
    });
    child.on("close", () => done());
  });
}

export function scry(): Plugin {
  return {
    name: "scry",
    apply: (_, { command, mode }) => command === "serve" && mode === "app",
    configureServer({ watcher, httpServer }) {
      let app: ChildProcess | null = null;
      let closed = false;
      let shown = false;

      const stop = () => {
        const old = app;
        app = null;
        return new Promise<void>((done) => {
          if (!old) return done();
          old.once("exit", () => done());
          old.kill();
        });
      };
      const start = () => {
        // Only the first time it comes to the front: later it would interrupt whatever the user does.
        const env = { ...process.env, ...(shown && { SCRY_BEHIND: "1" }) };
        shown = true;
        const child = spawn(`${ROOT}/target/debug/scry-app.exe`, { stdio: "inherit", env });
        child.on("exit", () => {
          // Closed by the user, and not by us.
          if (app === child) process.exit(0);
        });
        app = child;
      };

      /** Files that changed and are not built yet. */
      let changed: string[] = [];
      let building = false;
      const build = async () => {
        if (building) return;
        building = true;
        while (changed.length > 0 && !closed) {
          const files = changed;
          changed = [];
          const isInspector = /[\\/]crates[\\/]inspector[\\/]/;
          if (files.some((file) => file === "everything.rs" || isInspector.test(file)))
            await inspector();
          // The app then offers to restart the engine.
          if (!(await cargo(...only("build", "scry-engine")))) continue;
          // Of the crates, the app and the page only use the protocol.
          const engineOnly = /[\\/]crates[\\/](?!protocol[\\/])/;
          if (files.some((file) => /[\\/]protocol[\\/]src[\\/]/.test(file))) await cargo(...TYPES);
          if (app && files.every((file) => engineOnly.test(file))) continue;
          // Windows locks a program that runs, so it has to go first. Not before it can be built.
          if (app && !(await cargo(...only("check", "scry-app")))) continue;
          await stop();
          if ((await cargo(...only("build", "scry-app"))) && !closed) start();
        }
        building = false;
      };

      const change = (file: string) => {
        if (!/\.(rs|toml)$|tauri\.conf\.json$/.test(file)) return;
        changed.push(file);
        build();
      };
      watcher.add([`${ROOT}/crates`, "src-tauri"]);
      watcher.on("change", change);
      // The page has to be there before the app asks for it.
      httpServer?.once("listening", () => change("everything.rs"));
      httpServer?.once("close", () => {
        closed = true;
        stop();
      });
    },
  };
}
