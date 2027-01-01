import { useCallback, useRef, useState } from "react";
import { readMemory, useWatchedBytes } from "../engine";
import { hex } from "./format";

/** How long a byte that changed stays marked, in milliseconds. */
const MARKED = 1000;

export interface Looked {
  /** The address of the first byte. */
  from: bigint;
  bytes: Uint8Array;
  readable: Uint8Array;
  /** By address: whether the byte changed a moment ago. */
  changed: (address: bigint) => boolean;
}

/** The bytes on screen: the engine sends them when they differ, and `look` asks at once. */
export function useBytes(from: bigint, length: number, shown: boolean) {
  const [looked, setLooked] = useState<Looked | null>(null);
  const [problem, setProblem] = useState("");
  /** What was there, and when it changed, by address. */
  const known = useRef(new Map<bigint, { byte: number; at: number }>());

  const take = useCallback(
    (data: Uint8Array) => {
      const half = data.length / 2;
      const bytes = data.subarray(0, half);
      const readable = data.subarray(half);
      const now = Date.now();
      const seen = new Map<bigint, { byte: number; at: number }>();
      for (const [i, byte] of bytes.entries()) {
        if (!readable[i]) continue;
        const address = from + BigInt(i);
        const before = known.current.get(address);
        const at = !before ? 0 : before.byte !== byte ? now : before.at;
        seen.set(address, { byte, at });
      }
      known.current = seen;
      const changed = (address: bigint) => now - (seen.get(address)?.at ?? 0) < MARKED;
      setLooked({ from, bytes, readable, changed });
      setProblem("");
    },
    [from],
  );
  const fail = useCallback((problem: string) => {
    setLooked(null);
    setProblem(problem);
  }, []);

  const look = useCallback(async () => {
    if (!shown || length === 0) return;
    try {
      take(await readMemory(hex(from), length));
    } catch (error) {
      fail(String(error));
    }
  }, [from, length, shown, take, fail]);
  useWatchedBytes(hex(from), length, shown, take, fail);
  return { looked, problem, look };
}
