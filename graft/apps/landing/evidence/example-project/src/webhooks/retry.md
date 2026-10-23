# apps/landing/evidence/example-project/src/webhooks/retry.ts

- RetryPolicy · interface · L1-L4 — interface RetryPolicy
- nextDelay · function · L9-L11 — function nextDelay(attempt: number, policy: RetryPolicy = DEFAULT_POLICY): number
- shouldRetry · function · L13-L16 — function shouldRetry(attempt: number, status: number, policy: RetryPolicy = DEFAULT_POLICY): boolean
