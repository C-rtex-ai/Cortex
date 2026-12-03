import type { ReactNode } from "react";

import styles from "./Header.module.css";
import { WindowControls } from "./WindowControls";

interface HeaderProps {
  /** The sidebar group of the page, shown before the title. */
  group?: string;
  title: string;
  /** Already formatted, e.g. "3 agents"; "—" while it is not known. */
  count: string;
  /** The primary action of the screen. */
  children: ReactNode;
}

/**
 * The screen's 40px header, which is also the title bar: its empty area drags
 * the window, and it ends with the window controls.
 * The title and count give way first; the actions keep their width (ADR 0044, section 7).
 */
export function Header({ group, title, count, children }: HeaderProps) {
  return (
    <header className={styles.header} data-tauri-drag-region="deep">
      {group ? <span className={styles.group}>{group}</span> : null}
      {/* The page takes the focus here when it is opened from the navigation. */}
      <h1 className={styles.title} tabIndex={-1}>
        {title}
      </h1>
      <span className={styles.count}>{count}</span>
      <div className={styles.actions}>{children}</div>
      <WindowControls />
    </header>
  );
}
