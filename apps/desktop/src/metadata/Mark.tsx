/** The letter of a kind of class or member, as a small filled square. */
export function Mark({ kind }: { kind: string }) {
  return (
    <span>
      <i className={`mark ${kind.toLowerCase()}`} title={kind}>
        {kind.charAt(0)}
      </i>
    </span>
  );
}
