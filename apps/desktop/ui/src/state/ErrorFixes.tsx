import { createContext, useContext } from "react";

import type { FixId } from "../plainError";

/** Does a one-click fix. Offered by the shell; outside it (the start-up splash, for one) no fix button is shown. */
export type RunFix = (fix: FixId) => void;

export const ErrorFixesContext = createContext<RunFix | null>(null);

export function useRunFix(): RunFix | null {
  return useContext(ErrorFixesContext);
}
