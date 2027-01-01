/**
 * Scripts are kept in the table when one leaves them. Before the table is saved or left, what is
 * still being typed is kept too: see `save` and `unlessUnsaved` in tableFiles.ts.
 */

let keep: () => Promise<unknown> = async () => {};

export const setKeeper = (keeper: () => Promise<unknown>) => {
  keep = keeper;
};
export const keepDrafts = () => keep();
