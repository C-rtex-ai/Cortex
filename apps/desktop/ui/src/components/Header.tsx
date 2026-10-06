import type { ReactNode } from "react";

import { Button } from "./Button";
import styles from "./Header.module.css";

interface HeaderProps {
  title: string;
  /** Already formatted, e.g. "3 agents"; "—" while it is not known. */
  count: string;
  /** What the secondary button shows or hides: the active tab of the right panel (`PanelTab`). */
  panelName: string;
  panelOpen: boolean;
  onTogglePanel: () => void;
  /** The primary action of the screen. */
  children: ReactNode;
}

export function Header({ title, count, panelName, panelOpen, onTogglePanel, children }: HeaderProps) {
  return (
    <header className={styles.header}>
      <h1 className={styles.title}>{title}</h1>
      <span className={styles.count}>{count}</span>
      <div className={styles.actions}>
        <Button onClick={onTogglePanel}>{`${panelOpen ? "Hide" : "Show"} ${panelName}`}</Button>
        {children}
      </div>
    </header>
  );
}
