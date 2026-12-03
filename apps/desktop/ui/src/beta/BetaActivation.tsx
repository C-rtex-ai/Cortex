import { useId, useState, type FormEvent } from "react";

import type { CortexClient } from "../api/client";
import { toErrorDto } from "../api/errors";
import { Button } from "../components/Button";
import { ACTIVATION_CODE, checkActivationCode, type ActivationOutcome } from "../feedback/betaFeedback";
import styles from "./BetaActivation.module.css";

const FORMAT_TEXT =
  "The activation code has 43 characters: letters, digits, '-' and '_'. Copy it again from the beta page.";

/** The words for a refusal. The code stays in the field, so it can be checked and sent again without retyping. */
/** The host's own check of the code with the beta service, as opposed to a failure to keep it. */
const HOST_CHECK_CODES = new Set(["beta.code_rejected", "beta.rate_limited", "beta.unreachable", "beta.service_failed"]);

function refusalText(outcome: Exclude<ActivationOutcome, { kind: "ok" }>): string {
  switch (outcome.kind) {
    case "invalid":
      return "This code is not valid or has expired. Check it on the beta page.";
    case "rate_limited": {
      if (outcome.retryAfterSeconds === null) return "Too many attempts. Try again later.";
      const minutes = Math.max(1, Math.ceil(outcome.retryAfterSeconds / 60));
      return `Too many attempts. Try again in about ${minutes} ${minutes === 1 ? "minute" : "minutes"}.`;
    }
    case "unreachable":
      return "Could not reach the beta service. Check the connection and try again.";
    case "server":
      return "The beta service could not check the code right now. Try again in a moment.";
  }
}

/**
 * The first start of Cortex asks for the activation code from the beta page. The code is checked with the beta service,
 * the same check the page makes, and kept on this computer; then `onActivated` opens the app. Nothing else is asked.
 */
export function BetaActivation({ client, onActivated }: { client: CortexClient; onActivated: () => void }) {
  const titleId = useId();
  const fieldId = useId();
  const errorId = useId();
  const [code, setCode] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (busy) return;
    const value = code.trim();
    if (!ACTIVATION_CODE.test(value)) {
      setError(FORMAT_TEXT);
      return;
    }
    setBusy(true);
    setError(null);
    const outcome = await checkActivationCode(value);
    if (outcome.kind !== "ok") {
      setBusy(false);
      setError(refusalText(outcome));
      return;
    }
    try {
      await client.storeBetaAccessToken(value);
    } catch (reason) {
      setBusy(false);
      const failure = toErrorDto(reason);
      // The host asks the beta service too (QA S-01): its answer is not a storage problem.
      setError(
        HOST_CHECK_CODES.has(failure.code)
          ? `${failure.message}. ${failure.remediation ?? ""}`.trim()
          : `Cortex could not keep the code on this computer. ${failure.message}`,
      );
      return;
    }
    onActivated();
  };

  return (
    <main className={styles.screen} aria-labelledby={titleId}>
      <form className={styles.panel} noValidate onSubmit={submit}>
        <h1 id={titleId} className={styles.title}>
          Activate Cortex
        </h1>
        <p className={styles.text}>
          Cortex is in beta. Enter the activation code shown on the beta page after you confirm your email. Cortex asks
          for it only the first time it starts.
        </p>
        <label className={styles.label} htmlFor={fieldId}>
          Activation code
        </label>
        <input
          id={fieldId}
          className={styles.input}
          value={code}
          disabled={busy}
          autoComplete="off"
          autoFocus
          spellCheck={false}
          aria-invalid={error !== null}
          aria-describedby={error ? errorId : undefined}
          onChange={(event) => setCode(event.target.value)}
        />
        {error ? (
          <p id={errorId} className={styles.error} role="alert">
            {error}
          </p>
        ) : null}
        <div className={styles.actions}>
          <Button type="submit" disabled={busy}>
            {busy ? "Checking…" : "Activate"}
          </Button>
        </div>
      </form>
    </main>
  );
}
