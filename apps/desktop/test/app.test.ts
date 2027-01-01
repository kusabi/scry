/** The real app, engine and a practice program, used as a user would. */

import assert from "node:assert/strict";
import { type ChildProcess, spawn, spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { createInterface } from "node:readline";
import { after, test } from "node:test";
import { setTimeout as sleep } from "node:timers/promises";
import { PORT, until, Window } from "./window.ts";

/** Built elsewhere, it can be tested while the app of `just dev` is open. */
const TARGET = process.env.CARGO_TARGET_DIR ?? join(import.meta.dirname, "../../../target");
const BUILT = resolve(TARGET, "debug");
/** Pictures of the windows, to look at. */
const PICTURES = join(BUILT, "pictures");
mkdirSync(PICTURES, { recursive: true });

// An engine and browser profile of its own, so that a Scry in use is left alone.
const env = {
  ...process.env,
  SCRY_UNSEEN: "1",
  SCRY_PIPE: `scry-app-test-${process.pid}`,
  SCRY_DATA: mkdtempSync(join(tmpdir(), "scry-data-")),
  WEBVIEW2_USER_DATA_FOLDER: mkdtempSync(join(tmpdir(), "scry-test-")),
  WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${PORT}`,
};
const started: ChildProcess[] = [];
after(async () => {
  // Otherwise it waits ten minutes for another app.
  const main = await Window.open(/^main$/).catch(() => null);
  // How it looked when it ended: the first thing to look at after a failure.
  if (main) await picture(main, "end");
  await main?.run(`__TAURI_INTERNALS__.invoke("stop_engine")`);
  for (const child of started) child.kill();
  // Without a window nobody told the engine, and `just test-app` waits for as long as it runs.
  const stop = "run -q -p scry-protocol --features client --example stop".split(" ");
  if (!main) spawnSync("cargo", stop, { env, cwd: BUILT, stdio: "inherit", windowsHide: true });
});
function start(program: string, args: string[] = []) {
  const child = spawn(program, args, {
    env,
    stdio: ["pipe", "pipe", "inherit"],
    windowsHide: true,
  });
  started.push(child);
  return child;
}

const picture = async (window: Window, name: string) =>
  writeFileSync(join(PICTURES, `${name}.png`), await window.picture());

test("find a value, change it, find what writes it, leave", { timeout: 90_000 }, async () => {
  const target = start(join(BUILT, "scry-testbed.exe"));
  const said = createInterface({ input: target.stdout })[Symbol.asyncIterator]();
  let pattern = "";
  /** It shows many values. Gold comes last. */
  const line = async () => {
    for (;;) {
      const next = await Promise.race([said.next(), sleep(8000, null, { ref: false })]);
      // Else it is not told which step it was.
      if (!next) throw new Error("the practice program does not answer");
      const text = String(next.value);
      if (text.startsWith("pattern ")) pattern = text.split(" ")[2] ?? "";
      if (text.startsWith("gold ")) return text;
    }
  };
  const enter = () => {
    target.stdin.write("\n");
    return line();
  };
  const address = (await line()).split(" ")[2];
  assert(address);

  let app = start(join(BUILT, "scry-app.exe"));
  let main = await Window.open(/^main$/);

  const key = (where: string, key: string, more = {}) =>
    main.run(
      `document.querySelector("${where}").dispatchEvent(new KeyboardEvent("keydown", ${JSON.stringify({ key, bubbles: true, cancelable: true, ...more })}))`,
    );

  // Attach.
  await main.until(`button("Select process")`);
  await main.run(`press("Select process")`);
  const processes = await Window.open(/^processes$/);
  await processes.until(`all(".processes button").length > 5`);
  await picture(processes, "processes");
  await processes.run(`fill("input", "${target.pid}")`);
  await processes.run(
    `all(".processes button").find((b) => b.lastChild.textContent === "${target.pid}").click()`,
  );
  await main.until(`document.querySelector(".process").textContent.includes("scry-testbed.exe")`);

  // Scan.
  const scan = async (kind: string, value?: string) => {
    const before = await main.run(`document.querySelector(".results").textContent`);
    await main.run(`fill("[aria-label='Scan type']", "${kind}")`);
    if (value) await main.run(`fill("[aria-label=Value]", "${value}")`);
    await main.run(`document.querySelector(".scan-form").requestSubmit()`);
    await sleep(100);
    await main.until(`!document.querySelector("progress")`);
    await until("results", async () => {
      return before !== (await main.run(`document.querySelector(".results").textContent`));
    });
  };
  await scan("exact", "31337");
  await enter();
  await scan("increasedBy", "5");
  // Copies of it lie around in the program, too.
  const gold = `all(".all .row").find((r) => r.firstChild.title === "${address}")`;
  await main.until(`all(".all .row").length < 10 && ${gold}`);

  // Keep it, name it, change it, freeze it.
  await main.run(`double(${gold})`);
  await main.until(`all("tbody tr").length === 1`);
  const edit = async (cell: string, text: string) => {
    await main.run(`double(document.querySelector("td.${cell}"))`);
    await main.until(`document.querySelector("td.${cell} input")`);
    await main.run(`fill("td.${cell} input", "${text}")`);
    await main.run(
      `document.querySelector("td.${cell} input").dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }))`,
    );
    await main.until(`document.querySelector("td.${cell}").textContent === "${text}"`);
  };
  await edit("description", "Gold");
  await edit("value", "999999");
  assert.match(await enter(), /gold 1000004 /);

  /** From the menu of the picked line of code. */
  const choose = async (item: string) => {
    await main.run(`right(shown(".line.selected"))`);
    const found = `all(".menu button").find((b) => b.textContent.startsWith("${item}") && !b.disabled)`;
    await main.until(found);
    await main.run(`${found}.click()`);
  };

  // Find what writes it, and look at the code.
  await main.run(`right(document.querySelector("td.address"))`);
  await main.until(
    `all(".menu button").some((b) => b.textContent.startsWith("Find what") && !b.disabled)`,
  );
  await main.run(`all(".menu button").find((b) => b.textContent.startsWith("Find what")).click()`);
  await main.until(`button("Writes")`);
  await picture(main, "entry-menu");
  await main.run(`press("Writes")`);
  await main.until(`shown(".points .point")`);
  await enter();
  await main.until(`document.querySelector("button.hit")`);
  const found = await main.run<string>(
    `document.querySelector("button.hit").children[2].textContent`,
  );
  assert.match(found, /\[.+\]/);
  await picture(main, "breakpoints");
  await main.run(
    `document.querySelector("button.hit").dispatchEvent(new MouseEvent("dblclick", { bubbles: true }))`,
  );
  // Not just any line: that of before is selected until the page gets there.
  const there = `shown(".line.selected .op")?.textContent === ${JSON.stringify(found.replaceAll("0x", ""))}`;
  await main.until(there);
  await choose("Open code in own window");
  const code = await Window.open(/^code-/);
  await code.until(there);
  await sleep(200);
  await picture(code, "code");

  const writer = await main.run<string>(`shown(".line.selected").dataset.address`);

  // Take the instruction that writes it away, and bring it back.
  const gold_now = async () => Number((await enter()).split(" ")[1]);
  const before = await gold_now();
  await key("body", "3", { ctrlKey: true });
  await main.run(
    `all("button.action").find((b) => b.querySelector("span").textContent === "Replace with nothing").click()`,
  );
  await key("body", "2", { ctrlKey: true });
  await main.until(`shown(".patch")`);
  assert.equal(await gold_now(), before);
  await picture(main, "patched");
  await main.run(`press("Restore")`);
  await main.until(`!document.querySelector(".patch")`);
  assert.equal(await gold_now(), before + 5);
  // Type another over it: the bytes show first.
  await choose("Edit instruction");
  await main.until(`shown(".edit-line")`);
  await main.run(`fill(".edit-line input", "nop")`);
  await main.run(`press("Show bytes")`);
  await main.until(`shown(".preview")`);
  await picture(main, "editing");
  await main.run(`press("Cancel")`);

  // Functions have headings, by name or by place, and their start can be gone to.
  await key("body", "2", { ctrlKey: true });
  const byPlace = `h.textContent.startsWith("Function scry-testbed.exe+")`;
  await main.until(
    `all(".function").some((h) => h.textContent.startsWith("Function scry-testbed.") && !${byPlace})`,
  );
  await picture(main, "names");
  await choose("Show module+offset");
  await main.until(`all(".function").every((h) => /\\+[0-9A-F]+( |$)/.test(h.textContent))`);
  await choose("Show function names");
  await choose("Go to start of function");
  await main.until(
    `shown(".line.selected") === shown(".line.selected")?.parentElement.children[1]`,
  );

  // The same place as bytes: change them by hand, and undo.
  await key("body", "1", { ctrlKey: true });
  await main.run(`right(document.querySelector("td.address"))`);
  await main.until(`button("Show in memory")`);
  await main.run(`all(".menu button").find((b) => b.textContent === "Show in memory").click()`);
  await main.until(`shown(".memory-row")`);
  await main.run(`document.querySelector("[data-address='${address}']").click()`);
  const byte = `document.querySelector("[data-address='${address}']").textContent`;
  await main.until(`${byte} !== ""`);
  const was = await main.run<string>(byte);
  await key(".memory-view", "4");
  await key(".memory-view", "2");
  await main.until(`${byte} === "42"`);
  await picture(main, "memory");
  await key(".memory-view", "z", { ctrlKey: true });
  await main.until(`${byte} === ${JSON.stringify(was)}`);
  await key("body", "1", { ctrlKey: true });

  // Panes and columns get as wide as they are dragged, and stay so.
  await key("body", "1", { ctrlKey: true });
  await main.until(`shown(".results")`);
  await picture(main, "main");
  const wide = (what: string, width: number) =>
    main.until(`Math.round(shown("${what}").getBoundingClientRect().width) === ${width}`);
  await wide(".results", 320);
  await main.drag("main > .divider", 60);
  await wide(".results", 380);
  await main.drag("main > .divider", -5000);
  await wide(".results", 240);
  await main.drag("main > .divider", 120);
  await wide(".results", 360);
  await main.drag("th:nth-child(2) .divider", -40);
  await wide("td.description", 130);

  // The title bar is ours, so its buttons and menus are, too.
  await main.run(`document.querySelector("[aria-label=Maximise]").click()`);
  await main.until(`document.querySelector("[aria-label=Restore]")`);
  await main.run(`document.querySelector("[aria-label=Restore]").click()`);
  await main.until(`document.querySelector("[aria-label=Maximise]")`);
  await key("body", "e", { altKey: true });
  await main.until(`shown(".menu")`);
  await key("body", "ArrowRight");
  await main.until(`shown(".menu [role=menuitem]")?.textContent.startsWith("Show table")`);
  await picture(main, "menu");
  await key("body", "Escape");
  await main.until(`!document.querySelector(".menu")`);

  // Widths are kept. Not looked at after the app was killed: the browser writes them to disk some seconds later.
  await main.run("window.isOld = true; location.reload()");
  await main.until(`!window.isOld && shown("td.description")?.textContent === "Gold"`);
  await wide(".results", 360);
  await wide("td.description", 130);

  // Nothing is lost with the app.
  app.kill();
  // Else the next step could find the window that is on its way out.
  await until("the old window to go", async () => !(await Window.any()));
  app = start(join(BUILT, "scry-app.exe"));
  main = await Window.open(/^main$/);
  await main.until(`document.querySelector("td.description")?.textContent === "Gold"`);
  await main.until(`document.querySelector("button.hit")`);

  // The same by keyboard, and by name.
  await key("body", "T", { ctrlKey: true, shiftKey: true });
  await main.until(`document.activeElement === document.querySelector(".addresses")`);
  await key(".addresses", "ArrowDown");
  await main.until(`document.querySelector("tbody tr.selected")`);
  await key(".addresses", " ");
  await main.until(`document.querySelector("tbody input[type=checkbox]").checked`);
  await key("body", "k", { ctrlKey: true });
  const palette = await Window.open(/^commands$/);
  await palette.until(`button("Freeze or unfreeze")`);
  await palette.run(`fill("input", "freeze")`);
  await palette.until(`all(".commands button").length === 1`);
  await picture(palette, "commands");
  await palette.run(`document.querySelector("form").requestSubmit()`);
  await main.until(`!document.querySelector("tbody input[type=checkbox]").checked`);

  // A mistake is shown, and gone with the next thing that works.
  await main.run(`fill("[aria-label=Value]", "abc")`);
  await main.run(`document.querySelector(".scan-form").requestSubmit()`);
  await main.until(`document.querySelector("header .message").textContent.includes("abc")`);
  await picture(main, "mistake");

  // The table goes into a file. Choosing one is a dialog of Windows, so the test names it.
  const file = join(env.SCRY_DATA, "gold.CT");
  const titled = (text: string) =>
    main.until(`document.querySelector("header .file")?.textContent === "${text}"`);
  const answer = async (label: string) => {
    const popup = await Window.open(/^unsaved$/);
    await popup.until(`button("${label}")`);
    await picture(popup, "unsaved");
    await popup.run(`setTimeout(() => press("${label}"))`);
    await until("the question to go", () =>
      Window.open(/^unsaved$/, 100).then(
        () => false,
        () => true,
      ),
    );
  };
  await titled("Untitled unsaved");
  const request = { type: "saveTable", path: file, overwrite: false };
  await main.run(`__TAURI_INTERNALS__.invoke("request", { request: ${JSON.stringify(request)} })`);
  await titled("gold.CT");
  await edit("description", "Coins");
  await titled("gold.CT unsaved");
  await key("body", "s", { ctrlKey: true });
  await titled("gold.CT");
  const saved = readFileSync(file, "utf8");
  assert.match(saved, /<Description>"Coins"<\/Description>/);
  assert.match(saved, /<Address>"scry-testbed\.exe"\+[0-9A-F]+<\/Address>/);
  // Changed by something else, it is only overwritten on a yes.
  writeFileSync(file, saved.replace("Coins", "Theirs"));
  await edit("description", "Gold");
  await key("body", "s", { ctrlKey: true });
  await answer("Overwrite");
  await titled("gold.CT");
  assert.match(readFileSync(file, "utf8"), /<Description>"Gold"<\/Description>/);
  // A new table asks about changes. The old one is among the recent files.
  await edit("description", "Lost");
  await key("body", "n", { ctrlKey: true });
  await answer("Discard changes");
  await main.until(`!document.querySelector("tbody tr")`);
  await key("body", "f", { altKey: true });
  await main.until(`shown(".menu")`);
  await picture(main, "file-menu");
  await main.run(`all(".menu button").find((b) => b.textContent.includes("gold.CT")).click()`);
  await main.until(`document.querySelector("td.description")?.textContent === "Gold"`);
  // Closing with changes asks, and can be called off.
  await edit("description", "Kept");
  await main.run(`document.querySelector("[aria-label=Close]").click()`);
  const quit = await Window.open(/^unsaved-exit$/);
  await quit.until(`button("Discard changes")`);
  await quit.run(`setTimeout(() => press("Cancel"))`);
  await sleep(300);
  await titled("gold.CT unsaved");
  await picture(main, "table");

  // Many results: those in sight are there after scrolling far.
  await main.run(`all(".scan-form button").find((b) => b.textContent === "New").click()`);
  await main.until(`button("First scan")`);
  await scan("unknown");
  await main.run(`document.querySelector(".results .scroll").scrollTop = 40000 * 26`);
  await main.until(
    `document.elementFromPoint(100, innerHeight - 120)?.closest(".all .row")?.offsetTop > 39000 * 26`,
  );
  await main.run(`all(".all .row")[12].click()`);
  await main.run(
    `all(".all .row")[15].dispatchEvent(new MouseEvent("click", { shiftKey: true, bubbles: true }))`,
  );
  await main.until(`all(".all .row.selected").length === 4`);
  // A right click on one of them keeps all.
  await main.run(`right(all(".all .row")[13])`);
  await main.until(`shown(".menu.context")`);
  assert.equal(await main.run(`all(".all .row.selected").length`), 4);
  await picture(main, "result-menu");
  await key("body", "Escape");
  await main.until(`!document.querySelector(".menu")`);
  // On another, it alone is selected.
  await main.run(`right(all(".all .row")[20])`);
  await main.until(`all(".all .row.selected").length === 1 && shown(".menu.context")`);
  await key("body", "Escape");
  await key(".results .scroll", "ArrowDown");
  await main.until(`all(".all .row.selected").length === 1`);
  await key(".results .scroll", "End");
  await main.until(`!!document.querySelector(".all .row.selected")`);
  await picture(main, "scrolled");

  // The target is well after the debugger left.
  await main.run(`document.querySelector('.point button[title="Delete"]').click()`);
  await main.until(`!document.querySelector(".point")`);
  assert.match(await enter(), /gold \d+ /);
  assert.equal(target.exitCode, null);

  // Hexadecimal, for an entry and for a scan, which "Not" turns round.
  const newScan = async () => {
    await main.run(`all(".scan-form button").find((b) => b.textContent === "New").click()`);
    await main.until(`button("First scan")`);
  };
  const tick = (label: string) =>
    main.run(`all(".scan-form button").find((b) => b.textContent === "${label}").click()`);
  const type = `document.querySelector("tbody tr").children[3]`;
  await main.run(`double(${type})`);
  await main.until(`${type}.querySelector("select")`);
  await main.run(`fill("tbody tr td:nth-child(4) select", "as:hex")`);
  await main.until(`/^0*F[0-9A-F]{4}$/.test(document.querySelector("td.value").textContent)`);
  await newScan();
  await tick("Hex");
  // "Not" cannot be ticked while the scan type is still "unknown".
  await main.run(`fill("[aria-label='Scan type']", "exact")`);
  await tick("Not");
  await scan("exact", "0");
  await main.until(`all(".all .row").some((r) => /[A-F]/.test(r.children[1].textContent))`);
  await picture(main, "not-hex");

  // A change by a percentage.
  await tick("Not");
  await newScan();
  await tick("Hex");
  await scan("exact", String(Number((await enter()).split(" ")[1])));
  await enter();
  await main.run(`fill("[aria-label=Value]", "0")`);
  await main.run(`fill("[aria-label='Scan type']", "increasedByPercent")`);
  await main.run(`fill("[aria-label='Up to']", "1")`);
  await main.run(`document.querySelector(".scan-form").requestSubmit()`);
  await main.until(`!document.querySelector("progress") && ${gold}`);
  await picture(main, "percent");

  // A byte pattern, in the table with a length.
  await newScan();
  await main.run(`fill("[aria-label='Value type']", "bytes")`);
  await scan("exact", "5C 12 ?? 77 D3 ?? AB 41");
  const found8 = `all(".all .row").find((r) => r.firstChild.textContent === "${pattern}")`;
  await main.until(found8);
  await main.run(`double(${found8})`);
  await main.until(`all("tbody tr").length === 2`);
  await main.run(`double(all("tbody tr")[1].children[3].querySelector("span"))`);
  await main.until(`all("tbody tr")[1].children[3].querySelector("input")`);
  await main.run(`fill("tbody tr:nth-child(2) td:nth-child(4) input", "4")`);
  await main.run(
    `document.querySelector("tbody tr:nth-child(2) td:nth-child(4) input").dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }))`,
  );
  await main.until(`all("tbody tr")[1].children[4].textContent === "5C 12 9E 77"`);
  await picture(main, "bytes");

  // The table stays without a process, and saved ones are offered for the program.
  await key("body", "n", { ctrlKey: true });
  await answer("Discard changes");
  const send = (request: object) =>
    main.run(`__TAURI_INTERNALS__.invoke("request", { request: ${JSON.stringify(request)} })`);
  await main.run(`__TAURI_INTERNALS__.invoke("open_window", { popup: { type: "processes" } })`);
  const again = await Window.open(/^processes$/);
  await again.until(`all(".processes button").length > 5`);
  await again.run(`fill("input", "${target.pid}")`);
  await again.run(
    `all(".processes button").find((b) => b.lastChild.textContent === "${target.pid}").click()`,
  );
  const table = `all(".related button").find((b) => b.firstChild.textContent === "gold.CT")`;
  await again.until(table);
  await picture(again, "related");
  await again.run(`double(${table})`);
  await main.until(`document.querySelector("td.description")?.textContent === "Gold"`);
  await main.until(`document.querySelector("td.value").textContent !== "??"`);
  const attached = `document.querySelector("td.value").textContent !== "??"`;
  await send({ type: "detach", keepPatches: false });
  await main.until(`!(${attached})`);

  // Detaching asks about changed code: to stay attached, to put it back, or to leave it.
  const detach = async () => {
    await key("body", "f", { altKey: true });
    await main.until(`shown(".menu")`);
    await main.run(
      `all(".menu button").find((b) => b.textContent.startsWith("Detach from process")).click()`,
    );
    const popup = await Window.open(/^detach$/);
    await popup.until(`document.querySelector(".patch")`);
    return popup;
  };
  const change = async () => {
    await send({ type: "attach", pid: target.pid });
    await main.until(attached);
    const look = { type: "disassemble", address: writer, before: 0, count: 1 };
    const { data } = (await send(look)) as { data: { bytes: string }[] };
    const expected = data[0]?.bytes ?? "";
    await send({ type: "patch", address: writer, expected, bytes: expected.replace(/../g, "90") });
  };
  const gone = (label: RegExp) =>
    until("the popup to go", () =>
      Window.open(label, 100).then(
        () => false,
        () => true,
      ),
    );
  const rises = async () => {
    const first = await gold_now();
    return first < (await gold_now());
  };
  await change();
  assert.equal(await rises(), false);
  let popup = await detach();
  await picture(popup, "detach");
  await popup.run(`setTimeout(() => press("Cancel"))`);
  await gone(/^detach$/);
  assert(await main.run(attached));
  popup = await detach();
  await popup.run(`setTimeout(() => press("Reverse and detach"))`);
  await main.until(`!(${attached})`);
  assert.equal(await rises(), true);
  await gone(/^detach$/);
  // So does choosing another program, here the same one again.
  await change();
  await main.run(`__TAURI_INTERNALS__.invoke("open_window", { popup: { type: "processes" } })`);
  const other = await Window.open(/^processes$/);
  await other.until(`all(".processes button").length > 5`);
  await other.run(`fill("input", "${target.pid}")`);
  await other.run(
    `all(".processes button").find((b) => b.lastChild.textContent === "${target.pid}").click()`,
  );
  await other.until(`document.querySelector(".patch")`);
  await other.run(`setTimeout(() => press("Leave them and switch"))`);
  await main.until(`!document.querySelector(".patch")`);
  await main.until(attached);
  assert.equal(await rises(), false);

  // A script is written in the page for it. Its Lua asks before it changes the program.
  const go = (page: string) =>
    main.run(`all("nav.pages button").find((b) => b.textContent === "${page}").click()`);
  await go("Scripts");
  await main.run(`shown(".pane-head button").click()`);
  await main.until(`shown(".editor textarea")?.value.includes("[ENABLE]")`);
  await main.run(
    `fill(".editor textarea", "[ENABLE]\\n{$lua}\\nwriteInteger(0x${address}, 123456)\\n{$asm}\\n[DISABLE]\\n")`,
  );
  await main.run(`button("Turn on").click()`);
  const question = await Window.open(/^question$/);
  await question.until(`document.querySelector("pre")?.textContent.includes("writeInteger")`);
  await picture(question, "question");
  await question.run(`setTimeout(() => press("Allow"))`);
  await main.until(`button("Turn off")`);
  await gone(/^question$/);
  const now = await gold_now();
  assert(now >= 123_456 && now < 124_000, `gold is ${now}`);
  await main.run(`fill("textarea[aria-label='Lua to run']", "return 6 * 7")`);
  await key("textarea[aria-label='Lua to run']", "Enter");
  await main.until(`document.querySelector(".console .returned")?.textContent === "42"`);
  await picture(main, "scripts");
  // The table's own Lua is no script for the program: only how it is written is looked at.
  await main.run(
    `all("[aria-label=Scripts] .item").find((e) => e.textContent.startsWith("Table's Lua")).click()`,
  );
  await main.until(`shown(".editor textarea")?.value === ""`);
  await main.run(`fill(".editor textarea", "-- Names things\\nlocal a = 1")`);
  await main.run(`press("Check")`);
  await main.until(`shown(".good")?.textContent.includes("not run")`);
  await main.run(`fill(".editor textarea", "")`);

  // A function gets a name on the page Code, and then shows with its code and what it calls.
  await go("Code");
  await main.run(`fill("[aria-label='Go to address']", "${writer}")`);
  await key("[aria-label='Go to address']", "Enter");
  await main.until(`shown(".line.selected")?.dataset.address === "${writer}"`);
  await choose("Function properties");
  const properties = await Window.open(/^function-/);
  await properties.until(`document.querySelector("textarea")`);
  await properties.run(`fill("input", "void Game::write(int a)")`);
  await properties.run(`fill("textarea", "Writes the gold")`);
  await picture(properties, "function-properties");
  await properties.run(`setTimeout(() => press("Save"))`);
  await gone(/^function-/);
  await go("Functions");
  const named = `all(".page:not([hidden]) .item").find((e) => e.textContent === "Game::write")`;
  await main.until(named);
  await main.run(`${named}.click()`);
  await main.until(`shown("h3.named")?.textContent.includes("Game::write")`);
  await main.until(`shown(".line")`);
  await main.until(`shown(".function-note")?.textContent === "Writes the gold"`);
  await picture(main, "functions");
  // A page that shows has asked the engine by then.
  for (const page of ["Pointers", "Trace", "Data", "Metadata"]) {
    await go(page);
    await main.until(`shown(".page:not([hidden]) .empty")`);
    await picture(main, page.toLowerCase());
  }

  target.kill();
  await main.until(`button("First scan")?.disabled || button("Next scan")?.disabled`);
  await main.run(`__TAURI_INTERNALS__.invoke("stop_engine")`);
  await main.until(`button("Select process")`);
});
