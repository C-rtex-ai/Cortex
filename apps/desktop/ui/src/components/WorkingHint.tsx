import { useId, useMemo, useRef, useState, type CSSProperties } from "react";
import { createPortal } from "react-dom";

import type { AgentDto } from "../api/types";
import { buildFeed, currentProcess } from "../feed";
import { useAgents } from "../state/AgentsProvider";
import { useAgentOutput } from "../state/useAgentOutput";
import { ProcessList } from "./Feed";
import styles from "./WorkingHint.module.css";

const POPOVER_WIDTH = 380;
const GAP = 6;
/** Time to cross from the anchor to the popover before it closes. */
const CLOSE_DELAY_MS = 200;

/**
 * `working…` for an Agent taking a turn. The chat shows only what is said; the commands and thinking of the turn show
 * in a popover while the pointer is on it (or, where it can take the focus, while it has it). The output is read only
 * while the popover is open.
 */
export function WorkingHint({
  agent,
  label = "working…",
  focusable = true,
}: {
  agent: AgentDto;
  label?: string;
  /** Inside a button it cannot be focused itself: the pointer opens it. */
  focusable?: boolean;
}) {
  const id = useId();
  const anchor = useRef<HTMLSpanElement>(null);
  const [place, setPlace] = useState<CSSProperties | null>(null);
  const closing = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);

  const open = () => {
    clearTimeout(closing.current);
    if (place) return;
    const rect = anchor.current?.getBoundingClientRect();
    if (!rect) return;
    // Fixed, so no scrolling list clips it: to the right of a narrow anchor, below a wide one, inside the window.
    const right = rect.right + GAP + POPOVER_WIDTH <= window.innerWidth;
    const left = right ? rect.right + GAP : Math.max(GAP, Math.min(rect.left, window.innerWidth - POPOVER_WIDTH - GAP));
    const below = rect.bottom + GAP + 200 <= window.innerHeight;
    setPlace(
      right
        ? { left, top: Math.max(GAP, Math.min(rect.top, window.innerHeight - 260)) }
        : below
          ? { left, top: rect.bottom + GAP }
          : { left, bottom: window.innerHeight - rect.top + GAP },
    );
  };
  const close = () => {
    clearTimeout(closing.current);
    closing.current = setTimeout(() => setPlace(null), CLOSE_DELAY_MS);
  };

  return (
    <span
      ref={anchor}
      className={styles.hint}
      tabIndex={focusable ? 0 : undefined}
      aria-describedby={place ? id : undefined}
      onMouseEnter={open}
      onMouseLeave={close}
      onFocus={focusable ? open : undefined}
      onBlur={focusable ? close : undefined}
    >
      {label}
      {place
        ? // In the body, so no list clips it and no button around the anchor holds its buttons; a click in it stays in it.
          createPortal(
            <span
              id={id}
              role="tooltip"
              className={styles.popover}
              style={{ ...place, width: POPOVER_WIDTH }}
              onClick={(event) => event.stopPropagation()}
            >
              <AgentProcess agent={agent} />
            </span>,
            document.body,
          )
        : null}
    </span>
  );
}

function AgentProcess({ agent }: { agent: AgentDto }) {
  useAgentOutput(agent);
  const { state } = useAgents();
  const lines = state.output[agent.agent_id]?.lines;
  const items = useMemo(() => currentProcess(buildFeed(lines ?? [])), [lines]);
  return (
    <>
      <span className={styles.title}>{agent.display_name}: commands and thinking</span>
      {items.length === 0 ? (
        <span className={styles.none}>Nothing yet.</span>
      ) : (
        <ProcessList items={items} agentId={agent.agent_id} />
      )}
    </>
  );
}
