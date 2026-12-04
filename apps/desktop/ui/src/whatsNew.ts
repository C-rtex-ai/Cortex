/**
 * What the window tells once about a new capability (WIT-48): a "New" marker on Chats until it is opened, and its
 * intro card until the person dismisses it. Kept in local storage, so it is said once per computer, not per start;
 * when storage refuses, it is said again next time, which is the lesser harm.
 */
export const CHATS_VISITED_KEY = "cortex.new.chats.visited";
export const CHATS_INTRO_KEY = "cortex.new.chats.intro";

export function seen(key: string): boolean {
  try {
    return window.localStorage.getItem(key) === "1";
  } catch {
    return false;
  }
}

export function markSeen(key: string): void {
  try {
    window.localStorage.setItem(key, "1");
  } catch {
    // Said again next time.
  }
}
