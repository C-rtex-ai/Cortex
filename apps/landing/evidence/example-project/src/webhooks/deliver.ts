import { nextDelay, shouldRetry } from "./retry";

export interface Delivery {
  url: string;
  body: unknown;
}

const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

export async function deliver(delivery: Delivery): Promise<number> {
  for (let attempt = 1; ; attempt++) {
    const response = await fetch(delivery.url, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(delivery.body),
    });
    if (response.ok) return attempt;
    if (!shouldRetry(attempt, response.status)) {
      throw new Error(`webhook failed after ${attempt} attempts: ${response.status}`);
    }
    await sleep(nextDelay(attempt));
  }
}
