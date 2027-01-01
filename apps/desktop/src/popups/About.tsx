import { version } from "../../src-tauri/tauri.conf.json";
import { closeWindow } from "../engine";

export function About() {
  return (
    <div className="popup">
      <h2>Scry {version}</h2>
      <span>A memory scanner and debugger for Windows.</span>
      <span className="dim">Free software, under the GNU GPL, version 3 or later.</span>
      <div className="buttons">
        <button type="button" className="primary" onClick={closeWindow}>
          Close
        </button>
      </div>
    </div>
  );
}
