import { useState } from "react";

import { toErrorDto } from "../api/errors";
import { useSettings } from "../state/SettingsProvider";
import styles from "./YoloBanner.module.css";

/**
 * The strip across the top of the window while YOLO is on (ADR 0043): every permission request is allowed at once,
 * so it stays in sight on every screen, with the way out in it.
 */
export function YoloBanner() {
  const { yolo, setYolo } = useSettings();
  const [failure, setFailure] = useState<string | null>(null);
  if (!yolo) return null;

  const turnOff = async () => {
    setFailure(null);
    try {
      await setYolo(false);
    } catch (reason) {
      setFailure(toErrorDto(reason).message);
    }
  };

  return (
    // The strip covers the title bar's top: it keeps the window draggable.
    <div className={styles.banner} role="alert" data-tauri-drag-region>
      <span className={styles.text} data-tauri-drag-region>
        YOLO mode is on: every permission request is allowed without asking.
        {failure ? ` Could not turn it off: ${failure}` : ""}
      </span>
      <button type="button" className={styles.off} onClick={() => void turnOff()}>
        Turn off
      </button>
    </div>
  );
}
