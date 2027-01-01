import type { CodeLine, CodeToken } from "../protocol";
import { destination, label } from "./labels";

/**
 * An instruction: its name in bold, what it works on in the colours of what that is. Where it jumps
 * or calls to is a link.
 */
export function Instruction(props: { line: CodeLine; names: boolean; onGo: (to: string) => void }) {
  const { line, names, onGo } = props;
  const to = destination(line);
  const link = (shown: string) => (
    <button type="button" className="link address" tabIndex={-1} onClick={() => to && onGo(to)}>
      {shown}
    </button>
  );
  const named = line.target && label(line.target, names);
  const text = (token: CodeToken) => (names ? (token.name ?? token.text) : token.text);
  return (
    <span className="op">
      {line.tokens.map((token, i) => {
        // biome-ignore-start lint/suspicious/noArrayIndexKey: the parts of a line never move
        if (token.kind === "mnemonic") return <b key={i}>{token.text}</b>;
        if (token.kind === "plain") return token.text;
        if (token.kind === "address" && to && !line.target?.through) {
          return <span key={i}>{link(named ?? text(token))}</span>;
        }
        return (
          <span key={i} className={token.kind}>
            {text(token)}
          </span>
        );
        // biome-ignore-end lint/suspicious/noArrayIndexKey: the parts of a line never move
      })}
      {line.target?.through && named && <> → {link(named)}</>}
    </span>
  );
}
