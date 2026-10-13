export interface RetryPolicy {
  maxAttempts: number;
  baseDelaySeconds: number;
}

export const DEFAULT_POLICY: RetryPolicy = { maxAttempts: 5, baseDelaySeconds: 2 };

/** Delay before attempt `attempt` (1-based), with exponential backoff. */
export function nextDelay(attempt: number, policy: RetryPolicy = DEFAULT_POLICY): number {
  return policy.baseDelaySeconds * 2 ** (attempt - 1);
}

export function shouldRetry(attempt: number, status: number, policy: RetryPolicy = DEFAULT_POLICY): boolean {
  if (attempt >= policy.maxAttempts) return false;
  return status === 429 || status >= 500;
}
