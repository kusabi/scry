/** What the forms beside the pages are made of. */

import type { KeyboardEvent, ReactNode } from "react";

/** A box to type in, under its name. */
export function Field(props: {
  label: string;
  value: string;
  onChange: (value: string) => void;
  onEnter?: () => void;
  hint?: string;
  title?: string;
  mono?: boolean;
  disabled?: boolean;
  /** What to choose from, next to typing anything. */
  offers?: string[];
}) {
  const list = props.offers && `offers-${props.label.replaceAll(/\W/g, "-")}`;
  return (
    <label title={props.title}>
      {props.label}
      <input
        className={props.mono ? "mono" : undefined}
        aria-label={props.label}
        placeholder={props.hint}
        autoComplete="off"
        spellCheck={false}
        disabled={props.disabled}
        list={list}
        value={props.value}
        onChange={(e) => props.onChange(e.target.value)}
        onKeyDown={(e) => onEnter(e, props.onEnter)}
      />
      {props.offers && (
        <datalist id={list}>
          {props.offers.map((offer) => (
            <option key={offer} value={offer} />
          ))}
        </datalist>
      )}
    </label>
  );
}

/** Enter does it, and nothing that the form or page would do with the key. */
export function onEnter(event: KeyboardEvent, run: (() => unknown) | undefined) {
  if (event.key !== "Enter" || !run) return;
  event.preventDefault();
  run();
}

export function Switch(props: {
  label: string;
  on: boolean;
  onChange: (on: boolean) => void;
  title?: string;
  disabled?: boolean;
}) {
  return (
    <label className="switch" title={props.title}>
      <input
        type="checkbox"
        checked={props.on}
        disabled={props.disabled}
        onChange={(e) => props.onChange(e.target.checked)}
      />
      {props.label}
    </label>
  );
}

/** A few choices, of which one is made. */
export function Segments<T>(props: {
  label: string;
  options: readonly (readonly [T, string, string?])[];
  value: T | null;
  onChange: (value: T) => void;
  disabled?: boolean;
}) {
  return (
    <fieldset className="segments" aria-label={props.label} disabled={props.disabled}>
      {props.options.map(([value, name, title]) => (
        <button
          key={name}
          type="button"
          title={title}
          aria-pressed={value === props.value}
          onClick={() => props.onChange(value)}
        >
          {name}
        </button>
      ))}
    </fieldset>
  );
}

/** What went wrong, where it was asked for. */
export const Problem = ({ text }: { text: string | null | undefined }) =>
  text ? (
    <span className="message" role="alert">
      {text}
    </span>
  ) : null;

export const Head = ({ title, children }: { title: ReactNode; children?: ReactNode }) => (
  <div className="pane-head">
    <h2>{title}</h2>
    <span className="gap" />
    {children}
  </div>
);
