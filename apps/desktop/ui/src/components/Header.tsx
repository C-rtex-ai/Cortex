import type { ReactNode } from "react";

import { Button } from "./Button";
import styles from "./Header.module.css";
import { UsageMonitor } from "./UsageMonitor";
import { WindowControls } from "./WindowControls";

interface HeaderProps {
  title: string;
  /** Already formatted, e.g. "3 agents"; "—" while it is not known. */
  count: string;
  panelOpen: boolean;
  onTogglePanel: () => void;
  /** The primary action of the screen. */
  children: ReactNode;
}

/**
 * The screen's 40px header, which is also the title bar: its empty area drags
 * the window, and while the right panel is hidden it ends with the window controls.
 */
export function Header({ title, count, panelOpen, onTogglePanel, children }: HeaderProps) {
  return (
    <header className={styles.header} data-tauri-drag-region="deep">
      <h1 className={styles.title}>{title}</h1>
      <span className={styles.count}>{count}</span>
      <div className={styles.actions}>
        <UsageMonitor />
        <Button onClick={onTogglePanel}>{`${panelOpen ? "Hide" : "Show"} console`}</Button>
        {children}
      </div>
      {panelOpen ? null : <WindowControls />}
    </header>
  );
}
