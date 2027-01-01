import { memo } from "react";
import { hex, PER_ROW, type ShowAs, showChar, showValue, widthOf } from "./format";
import type { Looked } from "./useBytes";

/** The bytes from `start` to `end`, both included. */
export interface Selection {
  start: bigint;
  end: bigint;
}

interface Props {
  top: bigint;
  rows: number;
  as: ShowAs;
  looked: Looked | null;
  selection: Selection | null;
  /** The first digit of a byte that is being typed. */
  pending: string;
  /** Whether typing goes to the text column. */
  inText: boolean;
  onSelect: (from: bigint, width: number, extend: boolean, inText: boolean) => void;
}

export const MemoryRows = memo(function MemoryRows(props: Props) {
  const { top, rows, as, looked, selection, pending, inText, onSelect } = props;
  const width = widthOf(as);
  const offset = (address: bigint) => {
    const at = looked ? Number(address - looked.from) : -1;
    return at >= 0 && at < (looked?.bytes.length ?? 0) ? at : -1;
  };
  const selected = (from: bigint, size: number) =>
    selection !== null && from <= selection.end && from + BigInt(size) > selection.start;

  const cell = (address: bigint, size: number, text: boolean) => {
    const at = offset(address);
    const all = at >= 0 && at + size <= (looked?.bytes.length ?? 0);
    const readable = all && looked?.readable.subarray(at, at + size).every((r) => r === 1);
    let changed = false;
    for (let i = 0; i < size; i++) changed ||= !!looked?.changed(address + BigInt(i));
    const bytes = readable ? looked?.bytes.subarray(at, at + size) : undefined;
    let shown = all ? "??" : "";
    if (bytes) shown = text ? showChar(bytes[0] ?? 0) : showValue(bytes, as);
    const typing = !text && pending !== "" && selection?.start === address;
    const classes = [
      selected(address, size) ? "selected" : "",
      selected(address, size) && text === inText ? "at" : "",
      changed ? "changed" : "",
      readable ? "" : "dim",
    ];
    return (
      // biome-ignore lint/a11y/useKeyWithClickEvents: the view sees to keys
      // biome-ignore lint/a11y/noStaticElementInteractions: same
      <span
        key={String(address)}
        data-address={hex(address)}
        className={classes.filter(Boolean).join(" ")}
        onClick={(e) => onSelect(address, size, e.shiftKey, text)}
      >
        {typing ? `${pending}_` : shown}
      </span>
    );
  };

  return Array.from({ length: rows }, (_, row) => {
    const from = top + BigInt(row * PER_ROW);
    return (
      <div className="memory-row" key={String(from)}>
        <span className="dim">{hex(from).padStart(12, "0")}</span>
        <span className={`cells width-${width}`}>
          {Array.from({ length: PER_ROW / width }, (_, i) =>
            cell(from + BigInt(i * width), width, false),
          )}
        </span>
        <span className="chars">
          {Array.from({ length: PER_ROW }, (_, i) => cell(from + BigInt(i), 1, true))}
        </span>
      </div>
    );
  });
});
