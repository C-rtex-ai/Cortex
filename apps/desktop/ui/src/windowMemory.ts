/**
 * What the window keeps across a reload of its page (QA-012): the selected Agent.
 * Session storage, so it dies with the window; `kept` asks for local storage, for a preference that outlives it.
 * Either may be missing or refuse, and then nothing is kept.
 */
export const SELECTED_AGENT_KEY = "cortex.selectedAgent";

export function recall(key: string, kept = false): string | null {
  try {
    return (kept ? window.localStorage : window.sessionStorage).getItem(key);
  } catch {
    return null;
  }
}

export function remember(key: string, value: string | null, kept = false): void {
  try {
    const storage = kept ? window.localStorage : window.sessionStorage;
    if (value === null) storage.removeItem(key);
    else storage.setItem(key, value);
  } catch {
    // Kept only while it can be.
  }
}
