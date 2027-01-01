/** Drives the windows of the app through the debugging port of WebView2. */

import { type AddressInfo, createServer } from "node:net";
import { setTimeout as sleep } from "node:timers/promises";

/** A free one, so that the tests of two checkouts do not drive each other's app. */
export const PORT = await new Promise<number>((done) => {
  const server = createServer().listen(0, "127.0.0.1", () => {
    const { port } = server.address() as AddressInfo;
    server.close(() => done(port));
  });
});

/** Runs in the page before each step. */
const HELPERS = `
  var all = (what) => [...document.querySelectorAll(what)];
  var shown = (what) => all(what).find((e) => e.checkVisibility());
  var button = (text) => all("button").find((b) => b.textContent.startsWith(text));
  var press = (text) => { if (button(text).disabled) throw text + " is disabled"; button(text).click() };
  var fill = (what, text) => {
    const box = document.querySelector(what);
    Object.getOwnPropertyDescriptor(Object.getPrototypeOf(box), "value").set.call(box, text);
    box.dispatchEvent(new Event(box.tagName === "SELECT" ? "change" : "input", { bubbles: true }));
  };
  var right = (e) => e.dispatchEvent(new MouseEvent("contextmenu", { button: 2, bubbles: true, cancelable: true }));
  var double = (e) => e.dispatchEvent(new MouseEvent("dblclick", { bubbles: true }));
`;

export async function until<T>(
  what: string,
  look: () => Promise<T>,
  patience = 10_000,
): Promise<NonNullable<T>> {
  const end = Date.now() + patience;
  let last: unknown;
  while (Date.now() < end) {
    try {
      last = await look();
      if (last) return last as NonNullable<T>;
    } catch (error) {
      last = error;
    }
    await sleep(50);
  }
  throw new Error(`${what}: ${last}`);
}

const GONE = "the window is gone";

export class Window {
  #socket: WebSocket;
  #calls = new Map<number, (answer: { result?: unknown; error?: unknown }) => void>();
  #last = 0;

  private constructor(socket: WebSocket) {
    this.#socket = socket;
    socket.onmessage = ({ data }) => {
      const answer = JSON.parse(String(data));
      this.#calls.get(answer.id)?.(answer);
      this.#calls.delete(answer.id);
    };
    // A window that closes takes its answers with it.
    socket.onclose = () => {
      for (const done of this.#calls.values()) done({ error: GONE });
      this.#calls.clear();
    };
  }

  /** The window with this label, see src-tauri/src/windows.rs. */
  static async open(label: RegExp, patience?: number) {
    const url = await until(
      `window ${label}`,
      async () => {
        const pages = await (await fetch(`http://127.0.0.1:${PORT}/json`)).json();
        for (const page of pages) {
          if (page.type !== "page") continue;
          const window = await Window.#connect(page.webSocketDebuggerUrl);
          const its = await window.run<string>("__TAURI_INTERNALS__.metadata.currentWindow.label");
          window.close();
          if (label.test(its)) return page.webSocketDebuggerUrl as string;
        }
      },
      patience,
    );
    return Window.#connect(url);
  }

  /** Whether any window can still be reached. */
  static any() {
    return fetch(`http://127.0.0.1:${PORT}/json`).then(
      () => true,
      () => false,
    );
  }

  static async #connect(url: string) {
    const socket = new WebSocket(url);
    await new Promise((done, failed) => {
      socket.onopen = done;
      socket.onerror = failed;
    });
    return new Window(socket);
  }

  close() {
    this.#socket.close();
  }

  async call(method: string, params: object = {}) {
    const id = ++this.#last;
    const answer = await new Promise<{ result?: unknown; error?: unknown }>((done) => {
      if (this.#socket.readyState !== WebSocket.OPEN) return done({ error: GONE });
      this.#calls.set(id, done);
      this.#socket.send(JSON.stringify({ id, method, params }));
    });
    if (answer.error) throw new Error(JSON.stringify(answer.error));
    return answer.result as Record<string, unknown>;
  }

  async run<T = unknown>(code: string): Promise<T> {
    const expression = `{${HELPERS}} ${code}`;
    const params = { expression, awaitPromise: true, returnByValue: true };
    const { result, exceptionDetails } = await this.call("Runtime.evaluate", params);
    if (exceptionDetails) throw new Error(`${code}: ${JSON.stringify(exceptionDetails)}`);
    return (result as { value: T }).value;
  }

  /** Waits for something to be so. */
  until(code: string) {
    return until(code, () => this.run<boolean>(`!!(${code})`));
  }

  /** Drags the first of these sideways, with a real mouse. */
  async drag(what: string, by: number) {
    const [x, y] = await this.run<[number, number]>(
      `(() => { const r = document.querySelector("${what}").getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2] })()`,
    );
    const mouse = (type: string, x: number, buttons: number) =>
      this.call("Input.dispatchMouseEvent", { type, x, y, buttons, button: "left", clickCount: 1 });
    await mouse("mousePressed", x, 1);
    await mouse("mouseMoved", x + by / 2, 1);
    await mouse("mouseMoved", x + by, 1);
    await mouse("mouseReleased", x + by, 0);
  }

  async picture() {
    const { data } = await this.call("Page.captureScreenshot");
    return Buffer.from(data as string, "base64");
  }
}
