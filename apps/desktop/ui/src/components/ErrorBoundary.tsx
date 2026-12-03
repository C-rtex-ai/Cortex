import { Component, type ErrorInfo, type ReactNode } from "react";

import { Button } from "./Button";
import styles from "./Loader.module.css";

/**
 * The last line of the UI (QA R-01): a render that throws would otherwise blank the whole window until a restart.
 * It says so and offers a reload; the Core keeps running, so nothing the agents do is lost.
 */
export class ErrorBoundary extends Component<{ children: ReactNode }, { error: Error | null }> {
  state = { error: null as Error | null };

  static getDerivedStateFromError(error: Error) {
    return { error };
  }

  componentDidCatch(error: Error, info: ErrorInfo) {
    console.error("Cortex UI failed to render", error, info.componentStack);
  }

  render() {
    const { error } = this.state;
    if (!error) return this.props.children;
    return (
      <div className={styles.overlay} role="alert">
        <div className={styles.failure}>
          <h2 className={styles.failureTitle}>This window stopped working</h2>
          <p>Cortex keeps running, and your agents with it. Reload the window to go on.</p>
          <p>
            <code>{error.message}</code>
          </p>
          <Button variant="primary" onClick={() => window.location.reload()}>
            Reload the window
          </Button>
        </div>
      </div>
    );
  }
}
