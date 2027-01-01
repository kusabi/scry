import type { Notation, Style, Test, ValueType } from "./protocol";

/** A few bits next to each other: `start` is 0 to 7 in the first byte. */
export type Bits = Extract<ValueType, { bits: unknown }>;
type Plain = Exclude<ValueType, Bits>;

export const isBits = (kind: ValueType): kind is Bits => typeof kind === "object";
export const bitsOf = (start: number, length: number): Bits => ({ bits: { start, length } });
export const sameKind = (a: ValueType, b: ValueType) => JSON.stringify(a) === JSON.stringify(b);
/** The most bits, from any start: they must fit in 8 bytes. */
export const MOST_BITS = 57;
/** Bytes that hold the bits. */
const bitBytes = ({ bits }: Bits) => Math.ceil((bits.start + bits.length) / 8);

export const KINDS: [Plain, string][] = [
  ["byte", "Byte"],
  ["short", "2 bytes"],
  ["int", "4 bytes"],
  ["long", "8 bytes"],
  ["float", "Float"],
  ["double", "Double"],
  ["text", "Text"],
  ["bytes", "Bytes"],
];

export function kindName(kind: ValueType) {
  if (isBits(kind)) {
    const { start, length } = kind.bits;
    return length === 1 ? `Bit ${start}` : `Bits ${start}–${start + length - 1}`;
  }
  return KINDS.find(([k]) => k === kind)?.[1] ?? kind;
}

export const NOTATIONS: [Notation, string][] = [
  ["signed", "Signed"],
  ["unsigned", "Unsigned"],
  ["hex", "Hexadecimal"],
];

const BIT_NOTATIONS: [Notation, string][] = [
  ["unsigned", "Number"],
  ["hex", "Hexadecimal"],
  ["binary", "Binary"],
];

export const isInteger = (kind: ValueType) =>
  ["byte", "short", "int", "long"].includes(kind as string);

/** Whole or fractional: what has a byte order. */
export const isNumber = (kind: ValueType) =>
  isInteger(kind) || kind === "float" || kind === "double";

export const PLAIN_STYLE: Style = { bigEndian: false, utf16: false, ignoreCase: false };

/** What to add to the type of a value that is not kept as usual. */
export const styleName = (kind: ValueType, style: Style) =>
  isNumber(kind) && style.bigEndian
    ? ", big endian"
    : kind === "text" && style.utf16
      ? ", UTF-16"
      : "";

/** The ways a value of this type can be shown, none if there is only one. */
export const notationsOf = (kind: ValueType) =>
  isBits(kind) ? BIT_NOTATIONS : isInteger(kind) ? NOTATIONS : [];

const SIZES = { byte: 1, short: 2, int: 4, long: 8, float: 4, double: 8 };

/** Whether it is as long as it is made, and searched at every address. */
export const hasLength = (kind: ValueType) => kind === "text" || kind === "bytes";

/** How many bytes to watch. Of a text or bytes only the start: the processor cannot watch much. */
export const sizeOf = (kind: ValueType) =>
  isBits(kind) ? bitBytes(kind) : kind === "text" || kind === "bytes" ? 1 : SIZES[kind];

export interface TestInfo {
  /** "Not" is not a test of its own: it turns the others round. */
  kind: Exclude<Test["kind"], "not">;
  label: string;
  /** How many values it takes. */
  values: 0 | 1 | 2;
  /** In which scans it makes sense. */
  when: "first" | "next" | "both";
  text?: true;
  /** The second value may be left out. */
  optional?: true;
}

export const TESTS: TestInfo[] = [
  { kind: "exact", label: "Exact value", values: 1, when: "both", text: true },
  { kind: "bigger", label: "Bigger than", values: 1, when: "both" },
  { kind: "smaller", label: "Smaller than", values: 1, when: "both" },
  { kind: "between", label: "Between", values: 2, when: "both" },
  { kind: "unknown", label: "Unknown initial value", values: 0, when: "first" },
  { kind: "changed", label: "Changed", values: 0, when: "next", text: true },
  { kind: "unchanged", label: "Unchanged", values: 0, when: "next", text: true },
  { kind: "increased", label: "Increased", values: 0, when: "next" },
  { kind: "decreased", label: "Decreased", values: 0, when: "next" },
  { kind: "increasedBy", label: "Increased by", values: 1, when: "next" },
  { kind: "decreasedBy", label: "Decreased by", values: 1, when: "next" },
  { kind: "increasedByPercent", label: "Increased by %", values: 2, optional: true, when: "next" },
  { kind: "decreasedByPercent", label: "Decreased by %", values: 2, optional: true, when: "next" },
];

export function KindSelect(props: {
  value: ValueType;
  onChange: (kind: ValueType) => void;
  disabled?: boolean;
  autoFocus?: boolean;
  /** Where it is only there to choose with: called on Escape and on leaving. */
  onCancel?: () => void;
  /** Its name, where none is written beside it. */
  label?: string;
  /** Offers the notations in the same list, where one can be chosen. */
  onShowAs?: (notation: Notation) => void;
  /** Offers bits too, which need a start and length from `BitsInput`. */
  withBits?: boolean;
}) {
  return (
    <select
      aria-label={props.label}
      value={isBits(props.value) ? "bits" : props.value}
      disabled={props.disabled}
      // biome-ignore lint/a11y/noAutofocus: only where it was just asked for
      autoFocus={props.autoFocus}
      onBlur={props.onCancel}
      onKeyDown={(e) => {
        if (e.key === "Escape") props.onCancel?.();
      }}
      onChange={(e) => {
        const [as, notation] = e.target.value.split(":");
        if (as === "as") props.onShowAs?.(notation as Notation);
        // One that is there already keeps its start and length.
        else if (as === "bits") props.onChange(isBits(props.value) ? props.value : bitsOf(0, 1));
        else props.onChange(e.target.value as Plain);
      }}
    >
      {KINDS.map(([kind, name]) => (
        <option key={kind} value={kind}>
          {name}
        </option>
      ))}
      {(props.withBits || isBits(props.value)) && <option value="bits">Bits</option>}
      {props.onShowAs && (
        <optgroup label="Show as">
          {notationsOf(props.value).map(([notation, name]) => (
            <option key={notation} value={`as:${notation}`}>
              {name}
            </option>
          ))}
        </optgroup>
      )}
    </select>
  );
}
