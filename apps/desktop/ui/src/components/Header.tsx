import { Button } from "./Button";
import styles from "./Header.module.css";

interface HeaderProps {
  /** `null` while the Agents are not loaded yet. */
  agentCount: number | null;
  consoleOpen: boolean;
  canAdd: boolean;
  onToggleConsole: () => void;
  onAdd: () => void;
}

export function Header({ agentCount, consoleOpen, canAdd, onToggleConsole, onAdd }: HeaderProps) {
  const count = agentCount === null ? "—" : `${agentCount} ${agentCount === 1 ? "agent" : "agents"}`;
  return (
    <header className={styles.header}>
      <h1 className={styles.title}>Agents</h1>
      <span className={styles.count}>{count}</span>
      <div className={styles.actions}>
        <Button onClick={onToggleConsole}>{consoleOpen ? "Hide console" : "Show console"}</Button>
        <Button
          variant="primary"
          onClick={onAdd}
          disabled={!canAdd}
          title={canAdd ? undefined : "Waiting for the agents and projects from the Core"}
        >
          Add agent
        </Button>
      </div>
    </header>
  );
}
