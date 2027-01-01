/** Names and comments of code are changed in several windows, and each that shows code reads it anew. */

import { useEffect, useState } from "react";

const CHANNEL = "scry-noted";

export function tellNoted() {
  const channel = new BroadcastChannel(CHANNEL);
  channel.postMessage(null);
  channel.close();
}

/** Counts the changes. */
export function useNoted() {
  const [noted, setNoted] = useState(0);
  useEffect(() => {
    const channel = new BroadcastChannel(CHANNEL);
    channel.onmessage = () => setNoted((n) => n + 1);
    return () => channel.close();
  }, []);
  return noted;
}
