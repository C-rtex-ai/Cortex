import type { ErrorDto } from "./types";

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null;
}

/**
 * Normalizes whatever a rejected IPC call carries into an `ErrorDto`. A real
 * `ErrorDto` from the Core passes through; anything else (a string from the
 * Tauri layer, a thrown `Error`) is a communication failure with the Core.
 */
export function toErrorDto(reason: unknown): ErrorDto {
  if (isRecord(reason) && typeof reason.code === "string" && typeof reason.message === "string") {
    return {
      code: reason.code,
      category:
        reason.category === "user" || reason.category === "integration" ? reason.category : "internal",
      message: reason.message,
      remediation: typeof reason.remediation === "string" ? reason.remediation : null,
      causes: Array.isArray(reason.causes)
        ? reason.causes.filter((cause): cause is string => typeof cause === "string")
        : [],
      correlation_id: typeof reason.correlation_id === "string" ? reason.correlation_id : "",
    };
  }
  const message =
    typeof reason === "string" ? reason : reason instanceof Error ? reason.message : String(reason);
  return {
    code: "ipc.failed",
    category: "internal",
    message,
    remediation: null,
    causes: [],
    correlation_id: "",
  };
}
