import type { ReactNode } from "react";

import { Button } from "./Button";
import styles from "./Header.module.css";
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
 * The title and count give way first; the actions keep their width, the Console toggle last (ADR 0044, section 7).
 */
export function Header({ title, count, panelOpen, onTogglePanel, children }: HeaderProps) {
  return (
    <header className={styles.header} data-tauri-drag-region="deep">
      {/* The page takes the focus here when it is opened from the navigation. */}
      <h1 className={styles.title} tabIndex={-1}>
        {title}
      </h1>
      <span className={styles.count}>{count}</span>
      <div className={styles.actions}>
        {children}
        <Button onClick={onTogglePanel}>{`${panelOpen ? "Hide" : "Show"} console`}</Button>
      </div>
      {panelOpen ? null : <WindowControls />}
    </header>
  );
}
