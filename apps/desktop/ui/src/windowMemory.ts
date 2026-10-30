/**
 * What the window keeps across a reload of its page (QA-012): the selected Agent and the tab of the right panel.
 * Session storage only, so it dies with the window; it may be missing or refuse, and then nothing is kept.
 */
export const SELECTED_AGENT_KEY = "cortex.selectedAgent";
export const PANEL_TAB_KEY = "cortex.panelTab";

export function recall(key: string): string | null {
  try {
    return window.sessionStorage.getItem(key);
  } catch {
    return null;
  }
}

export function remember(key: string, value: string | null): void {
  try {
    if (value === null) window.sessionStorage.removeItem(key);
    else window.sessionStorage.setItem(key, value);
  } catch {
    // Kept only while it can be.
  }
}
