import { useEffect, useState } from "react";
import { useLook } from "../engine";
import type { RegionRow, Status } from "../protocol";
import { hex, PER_ROW } from "./format";

/** What the memory at `address` is, and above each column of bytes its place in the row. */
export function MemoryHead({ address, status }: { address: bigint; status: Status }) {
  const [region, setRegion] = useState<RegionRow | null>(null);
  const at = hex(address);
  const attached = !!status.process;
  useLook("region", attached ? { type: "region", address: at } : null, 1000, (got) =>
    setRegion("data" in got ? got.data : null),
  );
  useEffect(() => {
    if (!attached) setRegion(null);
  }, [attached]);
  const columns = Array.from({ length: PER_ROW }, (_, i) =>
    i.toString(16).toUpperCase().padStart(2, "0"),
  );
  return (
    <>
      <div className="memory-info">
        {region &&
          [
            ["Protect", region.protection],
            ["AllocationBase", region.allocationBase],
            ["Base", region.base],
            ["Size", BigInt(region.size).toString(16).toUpperCase()],
            ["Module", region.module],
          ].map(
            ([name, value]) =>
              value && (
                <span key={name}>
                  <small>{name}</small> {value}
                </span>
              ),
          )}
      </div>
      <div className="memory-head">
        <div className="memory-row">
          <span>Address</span>
          <span className="cells">
            {columns.map((c) => (
              <span key={c}>{c}</span>
            ))}
          </span>
          <span />
        </div>
      </div>
    </>
  );
}
