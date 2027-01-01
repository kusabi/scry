import type { ValueHint } from "../protocol";

/** What a value looks like. A place in a module is a link to its code. */
export function Hint(props: { hint: ValueHint | null; onShowCode: (address: string) => void }) {
  const { hint, onShowCode } = props;
  if (!hint) return <span />;
  const { kind, text, address } = hint;
  if (!address) {
    return (
      <span className={`hint ${kind}`} title={text}>
        {text}
      </span>
    );
  }
  return (
    <button
      type="button"
      className={`link hint ${kind}`}
      title={text}
      onClick={() => onShowCode(address)}
    >
      {text}
    </button>
  );
}

/** A value with its leading zeros dimmed, so that what matters stands out. */
export function Value({ hex }: { hex: string }) {
  const zeros = /^0*(?=.)/.exec(hex)?.[0] ?? "";
  // All zero: nothing stands out.
  if (/^0+$/.test(hex)) return <span className="dim">{hex}</span>;
  return (
    <>
      <span className="dim">{zeros}</span>
      {hex.slice(zeros.length)}
    </>
  );
}
