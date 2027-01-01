import { Icon, type IconName } from "./Icon";

/** A thing to do, with a line that says what it does. */
export function Action(props: {
  icon: IconName;
  name: string;
  detail?: string;
  disabled?: boolean;
  danger?: boolean;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      className={props.danger ? "action danger" : "action"}
      disabled={props.disabled}
      onClick={props.onClick}
    >
      <Icon name={props.icon} />
      <span>{props.name}</span>
      {props.detail && <small title={props.detail}>{props.detail}</small>}
    </button>
  );
}
