import { createContext, useContext, useEffect, useMemo, useState, type ReactNode } from "react";

import type { DesktopWindow } from "../api/client";

interface DesktopWindowApi {
  /** Whether the window fills the work area; the middle control then restores it. */
  maximized: boolean;
  minimize(): void;
  toggleMaximize(): void;
  close(): void;
}

const DesktopWindowContext = createContext<DesktopWindowApi | null>(null);

/** The controls the title bar draws; `null` while the window keeps its native frame, or there is no window (tests). */
export function useDesktopWindow(): DesktopWindowApi | null {
  return useContext(DesktopWindowContext);
}

/** Nothing in the UI can recover from a failed window call; the console keeps the reason. */
function report(action: string) {
  return (reason: unknown) => console.error(`Cortex window: ${action} failed`, reason);
}

/**
 * Asks the host once whether the window is frameless and, when it is, follows
 * its maximized state, so every title bar (headers, splash) shares one
 * subscription and a remounted control does not flicker.
 */
export function DesktopWindowProvider({ host, children }: { host?: DesktopWindow; children: ReactNode }) {
  const [frameless, setFrameless] = useState(false);
  const [maximized, setMaximized] = useState(false);

  useEffect(() => {
    if (!host) return;
    let active = true;
    let stop: (() => void) | undefined;
    const sync = () => {
      host.isMaximized().then((value) => {
        if (active) setMaximized(value);
      }, report("reading the maximized state"));
    };
    host.isFrameless().then((value) => {
      if (!active || !value) return;
      setFrameless(true);
      sync();
      host.onResized(sync).then((unlisten) => {
        if (active) stop = unlisten;
        else unlisten();
      }, report("following resizes"));
    }, report("reading the window frame"));
    return () => {
      active = false;
      stop?.();
    };
  }, [host]);

  const api = useMemo<DesktopWindowApi | null>(
    () =>
      host && frameless
        ? {
            maximized,
            minimize: () => void host.minimize().catch(report("minimize")),
            toggleMaximize: () => void host.toggleMaximize().catch(report("maximize")),
            close: () => void host.close().catch(report("close")),
          }
        : null,
    [host, frameless, maximized],
  );

  return <DesktopWindowContext.Provider value={api}>{children}</DesktopWindowContext.Provider>;
}
