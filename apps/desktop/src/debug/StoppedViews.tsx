import type { Act } from "../engine";
import type { Status } from "../protocol";
import { CodeAround } from "./CodeAround";
import { HitColumns } from "./HitColumns";
import { Registers } from "./Registers";
import { Stack } from "./Stack";
import { useStopped } from "./useStopped";

/** Code, registers and stack where the stopped program stands. */
export function StoppedViews(props: {
  status: Status;
  act: Act;
  onShowCode: (address: string) => void;
}) {
  const { status, act, onShowCode } = props;
  const { registers, words, message, set, changed } = useStopped(status, act);
  if (!status.paused || !registers) {
    return (
      <span className="message" role="alert">
        {message}
      </span>
    );
  }
  return (
    <HitColumns
      name="hit"
      code={<CodeAround address={status.paused.address} onShowCode={onShowCode} />}
      registers={<Registers view={registers} set={set} changed={changed} onShowCode={onShowCode} />}
      stack={<Stack words={words} onShowCode={onShowCode} />}
    />
  );
}
