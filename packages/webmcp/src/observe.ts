import { parseObserveTransport } from "gua-value-tools";
import { GuaWebError } from "./index.js";

export function inPageObservation(input: unknown, kind: "snapshot" | "changes") {
  const observation = parseObserveTransport(input, kind);
  if (observation.networkPlaytest) throw new GuaWebError("invalid_request", "Expected an in-page observation.");
  return observation;
}
