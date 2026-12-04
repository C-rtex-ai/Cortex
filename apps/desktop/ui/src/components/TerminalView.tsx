import { FitAddon } from "@xterm/addon-fit";
import { Terminal } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import { useEffect, useRef, useState, type KeyboardEvent } from "react";

import { toErrorDto } from "../api/errors";
import type { AgentDto, ErrorDto, TerminalInfoDto } from "../api/types";
import { useAgents } from "../state/AgentsProvider";
import {
  SESSION_ENDED_NOTE,
  TerminalLink,
  type TerminalScreen,
  type TerminalSize,
} from "../state/terminalLink";
import { ErrorNotice } from "./ErrorNotice";
import styles from "./TerminalView.module.css";
import { THEME_EVENT } from "../theme";

/** Lines the emulator keeps above the screen. */
const SCROLLBACK_LINES = 1000;
const FONT_SIZE_PX = 11;

/** What the slot has: nothing attached yet, no session offered, a live session, or the screen of one that ended. */
type Status = "idle" | "none" | "live" | "ended";

/** The emulator of one card, made when its first session attaches and disposed with the card. */
interface Emulator {
  term: Terminal;
  fit: FitAddon;
  /** The element xterm draws in; the link measures it. */
  box: HTMLElement;
  /** Disposes the emulator and its listeners. */
  dispose(): void;
}

function token(name: string): string | undefined {
  return getComputedStyle(document.documentElement).getPropertyValue(name).trim() || undefined;
}

/** The emulator's colors, read from the design tokens of the theme in use. */
function terminalTheme() {
  return {
    background: token("--bg"),
    foreground: token("--text"),
    cursor: token("--primary-hover"),
    cursorAccent: token("--bg"),
    selectionBackground: token("--primary"),
  };
}

/** The emulator takes its colors and font from the design tokens, never from literals. */
function createEmulator(
  box: HTMLElement,
  size: TerminalSize,
  onData: (data: string) => void,
  onBoxResize: () => void,
): Emulator {
  const font = token("--font-mono");
  const term = new Terminal({
    cols: size.cols,
    rows: size.rows,
    scrollback: SCROLLBACK_LINES,
    fontSize: FONT_SIZE_PX,
    ...(font ? { fontFamily: font } : {}),
    theme: terminalTheme(),
  });
  const fit = new FitAddon();
  term.loadAddon(fit);
  term.open(box);
  const typing = term.onData(onData);
  const observer = new ResizeObserver(onBoxResize);
  observer.observe(box);
  return {
    term,
    fit,
    box,
    dispose: () => {
      observer.disconnect();
      typing.dispose();
      term.dispose();
    },
  };
}

/**
 * Whether the screen belongs to a running session. The screen of one that ended is
 * kept for reading, but it takes no input, does not blink and shows no cursor, so
 * it cannot pass for a live terminal; a new session turns all of it back on.
 */
function setLive(term: Terminal, live: boolean) {
  term.options.disableStdin = !live;
  term.options.cursorBlink = false;
  term.options.cursorInactiveStyle = live ? "outline" : "none";
  if (!live) term.blur();
}

/** xterm measures its cells when it opens, so the bundled font has to be in by then. */
function fontLoaded(): Promise<unknown> {
  const family = token("--font-mono");
  if (!family || !document.fonts) return Promise.resolve();
  return document.fonts.load(`${FONT_SIZE_PX}px ${family}`).catch(() => []);
}

/** What the emulator can show in its box; `null` while the box has no size, so a hidden card cannot shrink it. */
function measure({ fit, box }: Emulator): TerminalSize | null {
  if (box.clientWidth === 0 || box.clientHeight === 0) return null;
  return fit.proposeDimensions() ?? null;
}

function emptyText(agent: AgentDto, status: Status): string | null {
  if (agent.state === "STARTING") return "Starting…";
  if (status === "live" || status === "ended") return null;
  if (agent.state === "READY" || agent.state === "BUSY") return status === "none" ? "No terminal session." : "Opening the terminal…";
  return agent.state === "STOPPING" ? "Stopping…" : "Start the agent to open its terminal.";
}

/**
 * The real terminal of an Agent in terminal mode, in the card's mini-terminal
 * slot (ADR 0006). A session is attached only while the Agent is `READY` and
 * the Core offers one; the emulator (xterm.js) draws the bytes it is given and
 * is never handed markup. Each attachment is a `TerminalLink` that is closed
 * the moment the Agent leaves `READY` or the session changes, so a late result
 * of an old session is dropped. When the session ends the last screen stays,
 * with a dim note; the next session resets it.
 */
export function TerminalView({ agent }: { agent: AgentDto }) {
  const { terminal } = useAgents();
  const box = useRef<HTMLDivElement>(null);
  const emulator = useRef<Emulator | null>(null);
  const link = useRef<TerminalLink | null>(null);
  /** Whether the screen shows a session that has not been marked as ended. */
  const live = useRef(false);
  const [status, setStatus] = useState<Status>("idle");
  const [error, setError] = useState<ErrorDto | null>(null);
  const agentId = agent.agent_id;
  // While `READY` the snapshot only changes with a new session: a restart can pass
  // through the other states without the UI seeing them, and must still re-attach.
  // A `BUSY` Agent (it runs a task typed into this terminal) keeps the session of the
  // `READY` before it, so the user can answer the CLI and the screen does not reset.
  const ready = useRef<string | null>(null);
  if (agent.state === "READY") ready.current = agent.updated_at;
  else if (agent.state !== "BUSY") ready.current = null;
  const session =
    agent.state === "READY" ? agent.updated_at : agent.state === "BUSY" ? (ready.current ?? agent.updated_at) : null;

  // A theme change repaints an open screen with the new tokens.
  useEffect(() => {
    const repaint = () => {
      if (emulator.current) emulator.current.term.options.theme = terminalTheme();
    };
    window.addEventListener(THEME_EVENT, repaint);
    return () => window.removeEventListener(THEME_EVENT, repaint);
  }, []);

  useEffect(
    () => () => {
      link.current?.close();
      link.current = null;
      emulator.current?.dispose();
      emulator.current = null;
    },
    [],
  );

  useEffect(() => {
    const endSession = () => {
      link.current?.close();
      link.current = null;
      if (!live.current) return;
      live.current = false;
      if (emulator.current) {
        emulator.current.term.write(SESSION_ENDED_NOTE);
        setLive(emulator.current.term, false);
      }
      setStatus("ended");
    };
    // The Agent left READY: the link of its last session drains what the CLI
    // printed before ending. A new session replaces the old link at once, so a
    // late byte of the old session never reaches the reset screen.
    const previous = link.current;
    if (session === null) {
      if (previous) {
        previous.finish();
        // Draining sends nothing, so the screen stops looking like it takes input now.
        if (emulator.current) setLive(emulator.current.term, false);
      } else endSession();
      return;
    }
    previous?.close();
    link.current = null;

    const attach = (info: TerminalInfoDto) => {
      const size = { cols: info.cols, rows: info.rows };
      const element = box.current;
      if (!element) return;
      emulator.current ??= createEmulator(
        element,
        size,
        (data) => link.current?.send(data),
        () => link.current?.fit(),
      );
      const current = emulator.current;
      current.term.reset();
      setLive(current.term, true);
      current.term.resize(size.cols, size.rows);
      const screen: TerminalScreen = {
        write: (data) => current.term.write(data),
        measure: () => measure(current),
        resize: (next) => current.term.resize(next.cols, next.rows),
      };
      const attached = new TerminalLink(terminal, agentId, info.session_id, size, screen, {
        onEnded: endSession,
        onError: setError,
      });
      link.current = attached;
      live.current = true;
      setStatus("live");
      attached.fit(true);
      void attached.read();
    };

    let attaching = true;
    setError(null);
    Promise.all([terminal.agentTerminal(agentId), fontLoaded()]).then(
      ([info]) => {
        if (!attaching) return;
        if (info) attach(info);
        else setStatus("none");
      },
      (reason) => {
        if (!attaching) return;
        setError(toErrorDto(reason));
        setStatus("none");
      },
    );
    return () => {
      attaching = false;
    };
  }, [agentId, session, terminal]);

  // Keys typed in the terminal belong to it: no card or app shortcut sees them.
  const keepKeys = (event: KeyboardEvent<HTMLDivElement>) => event.stopPropagation();
  const text = emptyText(agent, status);

  return (
    <div
      className={styles.slot}
      role="group"
      aria-label={`${agent.display_name} terminal`}
      onKeyDown={keepKeys}
      onClick={() => {
        const term = emulator.current?.term;
        if (live.current && term && !term.options.disableStdin) term.focus();
      }}
    >
      <div ref={box} className={styles.screen} />
      {text ? (
        <div className={styles.message} role="status">
          {text}
        </div>
      ) : null}
      {error ? (
        <div className={styles.notice}>
          <ErrorNotice error={error} />
        </div>
      ) : null}
    </div>
  );
}
