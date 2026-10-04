import { useLayoutEffect, useRef } from "react";

import type { OutputLineDto } from "../api/types";
import styles from "./OutputLog.module.css";

/** How close to the end counts as "following" the output. */
const FOLLOW_THRESHOLD_PX = 24;

interface OutputLogProps {
  lines: OutputLineDto[];
  dropped: number;
  emptyText: string;
}

export function OutputLog({ lines, dropped, emptyText }: OutputLogProps) {
  const container = useRef<HTMLDivElement>(null);
  const following = useRef(true);

  const onScroll = () => {
    const el = container.current;
    if (el) following.current = el.scrollHeight - el.scrollTop - el.clientHeight < FOLLOW_THRESHOLD_PX;
  };

  useLayoutEffect(() => {
    const el = container.current;
    if (el && following.current) el.scrollTop = el.scrollHeight;
  }, [lines]);

  return (
    // The output grows twice a second: announcing it would drown a screen reader.
    <div
      ref={container}
      className={styles.log}
      role="log"
      aria-label="Agent output"
      aria-live="off"
      tabIndex={0}
      onScroll={onScroll}
    >
      {dropped > 0 ? (
        <p className={styles.dropped}>
          {dropped === 1 ? "1 earlier line was dropped" : `${dropped} earlier lines were dropped`}
        </p>
      ) : null}
      {lines.length === 0 ? <p className={styles.empty}>{emptyText}</p> : null}
      {lines.map((line) => (
        <div key={line.seq} className={`${styles.line} ${line.stream === "stderr" ? styles.stderr : ""}`}>
          {line.stream === "stderr" ? <span className={styles.tag}>stderr</span> : null}
          <span className={styles.text}>{line.text}</span>
        </div>
      ))}
    </div>
  );
}
