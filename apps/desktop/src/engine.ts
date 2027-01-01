/** The way to the engine. All state is there: a reload of the UI loses nothing. */

import { Channel, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useCallback, useContext, useEffect, useRef, useState } from "react";
import { PageShown } from "./Drawn";
import type { Reply, Request, Rows, Status } from "./protocol";

type Named<T> = Extract<Reply, { type: T }>;
/** What comes back for a request. Those without a reply of their own answer nothing. */
type Answer<T> = [Named<T>] extends [{ data: infer Data }]
  ? [Named<T>] extends [never]
    ? undefined
    : Data
  : undefined;

export async function ask<R extends Request>(request: R): Promise<Answer<R["type"]>> {
  const reply = await invoke<{ data?: unknown }>("request", { request });
  return reply.data as Answer<R["type"]>;
}

/** Memory as bytes, not JSON: see `Message::Read` of the protocol. */
export const readMemory = async (address: string, length: number) =>
  new Uint8Array(await invoke<ArrayBuffer>("memory", { address, length }));

export type Popup =
  | { type: "processes" | "address" | "commands" | "about" | "settings" }
  | { type: "question" | "box" | "recovery" | "collector" }
  | { type: "code" | "function"; address: string }
  | { type: "values"; ids: number[] }
  | { type: "path"; id: number }
  | { type: "global"; id: number | null }
  | { type: "unsaved"; quitting: boolean }
  | { type: "detach"; then: Then };
/** Why the program is left. */
export type Then = "detach" | "restart" | "exit";

export const openWindow = (popup: Popup) => invoke<void>("open_window", { popup });
export const closeWindow = () => invoke<void>("close_window");
/** Resolves to whether the window is maximised. */
export const titleBar = (action: "drag" | "minimise" | "maximise" | "look") =>
  invoke<boolean>("title_bar", { action });
/** The full path, or null if the user cancelled. */
export const chooseFile = (save: boolean, what: "table" | "pointers" = "table") =>
  invoke<string | null>("choose_file", { save, what });
export const exitApp = () => invoke<void>("exit_app");
export const engineIsOutdated = () => invoke<boolean>("engine_is_outdated");
export const stopEngine = () => invoke<void>("stop_engine");

/** Does what the user asked for. Resolves to whether it worked. */
export type Act = (doing: Promise<unknown>) => Promise<boolean>;

/**
 * Does something again and again, with a pause in between, for as long as it is on screen.
 * The latest `work` is the one that runs: a new function on each render does not restart the timer.
 */
export function useEvery(pause: number, work: () => Promise<unknown>) {
  const latest = useRef(work);
  latest.current = work;
  useEffect(() => {
    let timer = 0;
    let gone = false;
    const run = async () => {
      await latest.current();
      if (!gone) timer = window.setTimeout(run, pause);
    };
    run();
    return () => {
      gone = true;
      clearTimeout(timer);
    };
  }, [pause]);
}

/**
 * The engine tells the window what changed, see `watch.rs` of the protocol: the shell passes on what it
 * pushes, to this window only while it can be seen.
 */
export type Result<T> = { Ok: T } | { Err: string };

/** Tells the shell what this window watches, for as long as it is on screen. */
function useWatch(
  start: (channel: Channel<unknown>) => Promise<unknown>,
  stop: (channel: number) => Promise<unknown>,
  onPushed: (pushed: unknown) => void,
  deps: readonly unknown[],
) {
  const latest = useRef(onPushed);
  latest.current = onPushed;
  useEffect(() => {
    const channel = new Channel<unknown>();
    channel.onmessage = (pushed) => latest.current(pushed);
    start(channel).catch(() => {});
    // The shell ends only this channel: commands do not arrive in order.
    return () => void stop(channel.id).catch(() => {});
  }, deps);
}

/**
 * A request that only looks, answered when the answer differs. `name` is the window's own.
 * Nothing is watched while `request` is null.
 */
export function useLook<R extends Request>(
  name: string,
  request: R | null,
  every: number,
  onAnswer: (got: { data: Answer<R["type"]> } | { error: string }) => void,
) {
  const key = JSON.stringify(request);
  useWatch(
    (on_reply) =>
      request
        ? invoke("watch_look", { name, request, every, onReply: on_reply })
        : Promise.resolve(),
    (channel) => invoke("unwatch_look", { name, channel }),
    (pushed) => {
      const result = pushed as Result<{ data: Answer<R["type"]> }>;
      onAnswer("Err" in result ? { error: result.Err } : { data: result.Ok.data });
    },
    [name, key, every],
  );
}

/** The bytes at an address, one message when they differ, as `Message::Read` gives them. */
export function useWatchedBytes(
  address: string,
  length: number,
  watching: boolean,
  onBytes: (bytes: Uint8Array) => void,
  onProblem: (problem: string) => void,
) {
  useWatch(
    (on_bytes) =>
      watching && length > 0
        ? invoke("watch_bytes", { address, length, onBytes: on_bytes })
        : Promise.resolve(),
    (channel) => invoke("unwatch_bytes", { channel }),
    (pushed) => {
      if (pushed instanceof ArrayBuffer) onBytes(new Uint8Array(pushed));
      else onProblem(String(pushed));
    },
    [address, length, watching],
  );
}

/** The latest answer to a request that only looks. Keeps what it had while its page is hidden. */
export function useAnswer<R extends Request>(name: string, request: R | null, every = 300) {
  const shown = useContext(PageShown);
  const key = JSON.stringify(request);
  const [got, setGot] = useState<{ of: string; data?: Answer<R["type"]>; problem: string }>();
  useLook(name, shown ? request : null, every, (answer) =>
    setGot((was) => ({
      of: key,
      data: "data" in answer ? answer.data : was?.data,
      problem: "error" in answer ? answer.error : "",
    })),
  );
  // What was asked before is no answer to this.
  const is = request !== null && got?.of === key;
  return {
    data: request === null ? undefined : got?.data,
    problem: is ? got.problem : "",
    fresh: is,
  };
}

/** Whether a newer engine was built than the one that runs. */
export function useOutdated() {
  const [outdated, setOutdated] = useState(false);
  useEffect(() => {
    engineIsOutdated()
      .then(setOutdated)
      .catch(() => {});
    const gone = listen<boolean>("engine-outdated", (event) => setOutdated(event.payload));
    return () => void gone.then((stop) => stop());
  }, []);
  return outdated;
}

/** How things are. `from` is the number of the first result in `rows`. */
export type Seen = Status & { from: number };

export function useStatus() {
  const [status, setStatus] = useState<Seen | null>(null);
  /** Why the engine did not answer the last time. */
  const [lost, setLost] = useState("");
  /** Why what the user did last failed. */
  const [problem, setProblem] = useState("");
  const asked = useRef(0);
  const shown = useRef(0);
  const wanted = useRef<Rows | null>(null);

  /** Asks at once, for after something the user did. The engine tells of the rest. */
  const refresh = useCallback(async () => {
    const number = ++asked.current;
    const rows = wanted.current;
    try {
      const status = await ask({ type: "status", rows });
      // An older answer that comes late is out of date.
      if (number < shown.current) return;
      shown.current = number;
      setStatus({ ...status, from: rows?.from ?? 0 });
      setLost("");
    } catch (error) {
      setLost(String(error));
    }
  }, []);

  const channel = useRef<Channel<unknown> | null>(null);
  /** Commands do not arrive in order, so each waits for the one before. */
  const sending = useRef<Promise<unknown>>(Promise.resolve());
  const open = useRef(false);
  /** Tells the shell what is on screen, which then comes along with each status. */
  const watch = useCallback(() => {
    const sent = sending.current.then(async () => {
      if (!open.current) return;
      const rows = wanted.current;
      // A new one each time: a channel ends for good when the shell gets another in its place.
      const on = new Channel<unknown>();
      on.onmessage = (pushed) => {
        // What the one before still had to say is about other rows.
        if (channel.current !== on) return;
        // Newer than any answer that is still on its way.
        shown.current = ++asked.current;
        setStatus({ ...(pushed as Status), from: rows?.from ?? 0 });
        setLost("");
      };
      channel.current = on;
      await invoke("watch_status", { rows, onStatus: on });
    });
    sending.current = sent.catch(() => {});
    return sent;
  }, []);
  useEffect(() => {
    open.current = true;
    watch().catch((error) => setLost(String(error)));
    refresh();
    const lostEngine = listen<string>("engine-lost", (event) => setLost(event.payload));
    return () => {
      open.current = false;
      sending.current = sending.current.then(() => {
        const on = channel.current;
        if (open.current || !on) return;
        channel.current = null;
        return invoke("unwatch_status", { channel: on.id }).catch(() => {});
      });
      lostEngine.then((stop) => stop());
    };
  }, [watch, refresh]);

  /** Which results are on screen: each status brings them along. */
  const want = useCallback(
    (rows: Rows | null) => {
      const was = wanted.current;
      if (was?.from === rows?.from && was?.count === rows?.count) return;
      wanted.current = rows;
      watch().catch(() => {});
      if (rows) refresh();
    },
    [refresh, watch],
  );

  const act: Act = useCallback(
    async (doing) => {
      let worked = true;
      try {
        await doing;
        setProblem("");
      } catch (error) {
        worked = false;
        setProblem(String(error));
      }
      await refresh();
      return worked;
    },
    [refresh],
  );
  return { status, want, act, message: problem || lost || status?.scanError || "" };
}
