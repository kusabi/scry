import { useCommands } from "../commands";
import type { Act } from "../engine";
import type { Status } from "../protocol";
import { openTable } from "../tableFiles";

/** Commands for the related tables, for after the popup that offers them at attaching. */
export function useOffers(status: Status, act: Act) {
  useCommands(
    "offers",
    status.table.offers.map((path) => ({
      name: `Open related table: ${path}`,
      run: () => act(openTable(path)),
    })),
    "table",
  );
}
