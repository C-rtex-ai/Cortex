import { act, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { TerminalSliceDto } from "../api/types";
import { FINAL_READS, SESSION_ENDED_NOTE } from "../state/terminalLink";
import { FakeCore, base64, deferred, errorDto, makeAgent } from "./fakeCore";
import { card, openChat, renderApp } from "./renderApp";

/** What the tests see of the emulator the component made: jsdom has no canvas, so xterm is replaced. */
interface FakeTerm {
  options: Record<string, unknown>;
  cols: number;
  rows: number;
  box: HTMLElement | null;
  writes: (string | Uint8Array)[];
  resets: number;
  disposed: number;
  focused: number;
  blurred: number;
  resizes: [number, number][];
  /** What the user types into the emulator. */
  type(data: string): void;
}

const xterm = vi.hoisted(() => ({
  instances: [] as FakeTerm[],
  /** What the fit addon says the box can hold. */
  dimensions: undefined as { cols: number; rows: number } | undefined,
  observers: [] as { callback: () => void; disconnected: boolean }[],
}));

vi.mock("@xterm/xterm", () => {
  class Terminal implements FakeTerm {
    cols: number;
    rows: number;
    box: HTMLElement | null = null;
    writes: (string | Uint8Array)[] = [];
    resets = 0;
    disposed = 0;
    focused = 0;
    blurred = 0;
    resizes: [number, number][] = [];
    private listeners = new Set<(data: string) => void>();

    constructor(public options: Record<string, unknown>) {
      this.cols = options.cols as number;
      this.rows = options.rows as number;
      xterm.instances.push(this);
    }

    loadAddon() {}
    open(box: HTMLElement) {
      this.box = box;
    }
    write(data: string | Uint8Array) {
      this.writes.push(data);
    }
    reset() {
      this.resets += 1;
      this.writes = [];
    }
    resize(cols: number, rows: number) {
      this.cols = cols;
      this.rows = rows;
      this.resizes.push([cols, rows]);
    }
    focus() {
      this.focused += 1;
    }
    blur() {
      this.blurred += 1;
    }
    onData(listener: (data: string) => void) {
      this.listeners.add(listener);
      return { dispose: () => this.listeners.delete(listener) };
    }
    dispose() {
      this.disposed += 1;
      this.listeners.clear();
    }
    type(data: string) {
      for (const listener of [...this.listeners]) listener(data);
    }
  }
  return { Terminal };
});

vi.mock("@xterm/addon-fit", () => ({
  FitAddon: class {
    proposeDimensions() {
      return xterm.dimensions;
    }
  },
}));

class FakeResizeObserver {
  private entry = { callback: () => {}, disconnected: false };
  constructor(callback: () => void) {
    this.entry.callback = callback;
  }
  // Only the terminals' boxes, inside a card: the agent grid observes itself too.
  observe(target: Element) {
    if (target.closest('[role="group"]')) xterm.observers.push(this.entry);
  }
  unobserve() {}
  disconnect() {
    this.entry.disconnected = true;
  }
}

/** Everything written to the emulator, as the text its bytes make. */
function shown(term: FakeTerm): string {
  const encoder = new TextEncoder();
  const parts = term.writes.map((data) => (typeof data === "string" ? encoder.encode(data) : data));
  const all = new Uint8Array(parts.reduce((total, part) => total + part.length, 0));
  let at = 0;
  for (const part of parts) {
    all.set(part, at);
    at += part.length;
  }
  return new TextDecoder().decode(all);
}

const SESSION_ENDED = "Session ended.";

function terminalAgent(name: string, state: "READY" | "STOPPED" | "STARTING" = "READY") {
  return makeAgent({ display_name: name, state, interaction: "terminal" });
}

/** A Core with a READY terminal-mode Agent per name, each with a live session. */
function coreWith(...names: string[]) {
  const agents = names.map((name) => terminalAgent(name));
  const core = new FakeCore({ agents });
  const sessions = agents.map((agent) => core.openTerminal(agent.agent_id));
  return { core, agents, sessions };
}

function termOf(name: string): FakeTerm {
  const term = xterm.instances.find((candidate) => candidate.box && card(name).contains(candidate.box));
  if (!term) throw new Error(`no emulator in the card of ${name}`);
  return term;
}

async function attached(name: string): Promise<FakeTerm> {
  await waitFor(() => expect(() => termOf(name)).not.toThrow());
  return termOf(name);
}

function setVisibility(state: "visible" | "hidden") {
  Object.defineProperty(document, "visibilityState", { configurable: true, get: () => state });
  document.dispatchEvent(new Event("visibilitychange"));
}

/** Waits long enough for a result that must not come, or a call that must not be made. */
const settle = () => act(() => new Promise<void>((resolve) => setTimeout(resolve, 60)));

beforeEach(() => {
  xterm.instances.length = 0;
  xterm.observers.length = 0;
  xterm.dimensions = { cols: 80, rows: 24 };
  vi.stubGlobal("ResizeObserver", FakeResizeObserver);
  vi.spyOn(Element.prototype, "clientWidth", "get").mockReturnValue(400);
  vi.spyOn(Element.prototype, "clientHeight", "get").mockReturnValue(200);
});

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  setVisibility("visible");
});

describe("Terminal in the card front", () => {
  it("draws the session's bytes in the emulator as bytes, never as markup", async () => {
    const { core, agents } = coreWith("alpha");
    const hostile = '<img src=x onerror="alert(1)"><script>boom()</script>\x1b[31mred\x1b[0m';
    core.terminalOutput(agents[0].agent_id, hostile);
    // A UTF-8 character and a VT sequence can be cut anywhere between slices.
    core.terminalOutput(agents[0].agent_id, Uint8Array.of(0xe2, 0x82));
    await renderApp(core);

    const term = await attached("alpha");
    await waitFor(() => expect(shown(term)).toContain(hostile));
    core.terminalOutput(agents[0].agent_id, Uint8Array.of(0xac, 0x1b, 0x5b));
    await waitFor(() => expect(shown(term)).toBe(`${hostile}€\x1b[`));
    expect(term.writes.every((data) => data instanceof Uint8Array)).toBe(true);
    // The card has images of its own (the CLI's mark); the hostile one never becomes one.
    expect(card("alpha").querySelector('img[src="x"], script')).toBeNull();
    expect(card("alpha")).not.toHaveTextContent("onerror");
  });

  it("opens the emulator with the Core's size, the scrollback and the design tokens", async () => {
    const root = document.documentElement.style;
    root.setProperty("--bg", "#0D0F0E");
    root.setProperty("--text", "#F2F3F2");
    root.setProperty("--primary-hover", "#3B7055");
    root.setProperty("--font-mono", '"JetBrains Mono", monospace');
    try {
      const agent = terminalAgent("alpha");
      const core = new FakeCore({ agents: [agent] });
      core.openTerminal(agent.agent_id, { cols: 90, rows: 28 });
      await renderApp(core);

      const term = await attached("alpha");
      expect(term.options).toMatchObject({
        cols: 90,
        rows: 28,
        scrollback: 1000,
        fontSize: 11,
        fontFamily: '"JetBrains Mono", monospace',
        theme: { background: "#0D0F0E", foreground: "#F2F3F2", cursor: "#3B7055" },
      });
      expect(within(card("alpha")).getByRole("group", { name: "alpha terminal" })).toBeInTheDocument();
    } finally {
      for (const name of ["--bg", "--text", "--primary-hover", "--font-mono"]) root.removeProperty(name);
    }
  });

  it("opens the emulator only once the bundled font is loaded, so its cells are measured right", async () => {
    const root = document.documentElement.style;
    root.setProperty("--font-mono", '"JetBrains Mono", monospace');
    const fontLoaded = deferred<unknown[]>();
    const load = vi.fn(() => fontLoaded.promise);
    Object.defineProperty(document, "fonts", { configurable: true, value: { load } });
    try {
      const { core } = coreWith("alpha");
      await renderApp(core);
      await waitFor(() => expect(core.callsTo("agentTerminal")).toHaveLength(1));
      await settle();

      expect(load).toHaveBeenCalledWith('11px "JetBrains Mono", monospace');
      expect(xterm.instances).toEqual([]);
      await act(async () => fontLoaded.resolve([]));
      await attached("alpha");
    } finally {
      Reflect.deleteProperty(document, "fonts");
      root.removeProperty("--font-mono");
    }
  });

  it("attaches only while the Agent is READY, with an honest message before that", async () => {
    const agent = terminalAgent("alpha", "STOPPED");
    const core = new FakeCore({ agents: [agent] });
    await renderApp(core);
    const slot = () => within(card("alpha")).getByRole("group", { name: "alpha terminal" });

    expect(within(slot()).getByText("Start the agent to open its terminal.")).toBeInTheDocument();
    await act(async () => core.transition(agent.agent_id, "STARTING"));
    expect(await within(slot()).findByText("Starting…")).toBeInTheDocument();
    await settle();
    expect(core.callsTo("agentTerminal")).toEqual([]);
    expect(xterm.instances).toEqual([]);

    await act(async () => {
      core.openTerminal(agent.agent_id);
      core.transition(agent.agent_id, "READY");
    });
    const term = await attached("alpha");
    expect(core.callsTo("agentTerminal")).toEqual([[agent.agent_id]]);
    expect(within(slot()).queryByRole("status")).toBeNull();
    expect(term.disposed).toBe(0);
  });

  it("keeps the terminal attached and typeable while the Agent runs a task, without a new attach", async () => {
    const { core, agents } = coreWith("alpha");
    await renderApp(core);
    const term = await attached("alpha");

    await act(async () => core.transition(agents[0].agent_id, "BUSY"));
    await settle();

    expect(core.callsTo("agentTerminal")).toHaveLength(1);
    expect(term.options.disableStdin).toBe(false);
    expect(xterm.instances).toHaveLength(1);
  });

  it("says so when a READY Agent has no terminal session, without creating an emulator", async () => {
    const agent = terminalAgent("alpha");
    const core = new FakeCore({ agents: [agent] });
    await renderApp(core);

    expect(await within(card("alpha")).findByText("No terminal session.")).toBeInTheDocument();
    expect(xterm.instances).toEqual([]);
    expect(core.callsTo("readTerminal")).toEqual([]);
  });

  it("shows why attaching failed and reads nothing", async () => {
    const agent = terminalAgent("alpha");
    const core = new FakeCore({ agents: [agent] });
    core.agentTerminal = async () => {
      throw errorDto("ipc.failed", "The Core did not answer");
    };
    await renderApp(core);

    expect(await within(card("alpha")).findByRole("alert")).toHaveTextContent("The Core did not answer");
    expect(core.callsTo("readTerminal")).toEqual([]);
  });

  it("reads one call at a time, each from the cursor the Core returned", async () => {
    const { core, agents, sessions } = coreWith("alpha");
    await renderApp(core);
    const term = await attached("alpha");

    for (const text of ["one", "two", "three"]) {
      core.terminalOutput(agents[0].agent_id, text);
      await waitFor(() => expect(shown(term)).toContain(text));
    }

    const cursors = core.callsTo("readTerminal").map((args) => args[2]);
    expect(cursors).toEqual([null, 3, 6, 11]);
    expect(core.callsTo("readTerminal").every((args) => args[0] === agents[0].agent_id && args[1] === sessions[0])).toBe(
      true,
    );
    expect(core.maxConcurrentTerminalReads).toBe(1);
  });

  it("marks bytes the Core dropped with a dim line", async () => {
    const { core, agents } = coreWith("alpha");
    const original = core.readTerminal.bind(core);
    let first = true;
    core.readTerminal = async (agentId, sessionId, after) => {
      if (first) {
        first = false;
        return { data: base64("tail"), next: 4096, dropped: 3072, ended: false };
      }
      return original(agentId, sessionId, after);
    };
    await renderApp(core);

    const term = await attached("alpha");
    await waitFor(() => expect(shown(term)).toContain("tail"));
    expect(term.writes[0]).toBe("\r\n\x1b[2m[3072 bytes of terminal output were dropped]\x1b[0m\r\n");
    expect(agents).toHaveLength(1);
  });

  it("stops at a frame it cannot decode and says why", async () => {
    const { core } = coreWith("alpha");
    core.readTerminal = async () => ({ data: "not base64 !", next: 1, dropped: 0, ended: false });
    await renderApp(core);

    expect(await within(card("alpha")).findByRole("alert")).toBeInTheDocument();
    await settle();
    expect(xterm.instances[0].writes).toEqual([]);
  });

  it("keeps the last screen with a dim note when the session ends, and reads no more", async () => {
    const { core, agents } = coreWith("alpha");
    core.terminalOutput(agents[0].agent_id, "bye");
    await renderApp(core);
    const term = await attached("alpha");
    await waitFor(() => expect(shown(term)).toBe("bye"));

    await act(async () => core.endTerminal(agents[0].agent_id));
    await waitFor(() => expect(shown(term)).toBe(`bye${SESSION_ENDED_NOTE}`));
    // The note hides the cursor: the dead screen never looks like it takes input.
    expect(SESSION_ENDED_NOTE).toBe(`\r\n\x1b[2m${SESSION_ENDED}\x1b[0m\r\n\x1b[?25l`);
    const reads = core.callsTo("readTerminal").length;
    // The Agent then leaves READY: the screen stays and the note is not repeated.
    await act(async () => {
      core.transition(agents[0].agent_id, "STOPPING");
      core.transition(agents[0].agent_id, "STOPPED");
    });
    await settle();

    expect(shown(term).split(SESSION_ENDED)).toHaveLength(2);
    expect(core.callsTo("readTerminal")).toHaveLength(reads);
    expect(term.resets).toBe(1);
    expect(term.disposed).toBe(0);
    expect(within(card("alpha")).queryByRole("status")).toBeNull();
  });

  it("makes the screen of an ended session inert, and a new session turns it back on", async () => {
    const { core, agents } = coreWith("alpha");
    const id = agents[0].agent_id;
    const { user } = await renderApp(core);
    const term = await attached("alpha");
    // A live session takes input and shows its cursor; the CLI may ask for a blinking one.
    expect(term.options.disableStdin).toBe(false);
    expect(term.options.cursorInactiveStyle).toBe("outline");
    term.options.cursorBlink = true;
    expect(term.blurred).toBe(0);
    await user.click(within(card("alpha")).getByRole("group", { name: "alpha terminal" }));
    expect(term.focused).toBe(1);

    await act(async () => core.endTerminal(id));
    await waitFor(() => expect(shown(term)).toContain(SESSION_ENDED));

    expect(term.options.cursorBlink).toBe(false);
    expect(term.options.disableStdin).toBe(true);
    expect(term.options.cursorInactiveStyle).toBe("none");
    expect(term.blurred).toBe(1);
    // Clicking the slot no longer gives the dead screen the focus.
    await user.click(within(card("alpha")).getByRole("group", { name: "alpha terminal" }));
    expect(term.focused).toBe(1);

    await act(async () => {
      await core.restartAgent(id);
    });
    await waitFor(() => expect(term.resets).toBe(2));
    expect(term.options.disableStdin).toBe(false);
    expect(term.options.cursorBlink).toBe(false);
    expect(term.options.cursorInactiveStyle).toBe("outline");
    await user.click(within(card("alpha")).getByRole("group", { name: "alpha terminal" }));
    expect(term.focused).toBe(2);
    expect(xterm.instances).toHaveLength(1);
  });

  it("keeps the last words of the CLI when the Agent leaves READY, without sending input, then marks the end", async () => {
    const { core, agents } = coreWith("alpha");
    const id = agents[0].agent_id;
    await renderApp(core);
    const term = await attached("alpha");
    core.terminalOutput(id, "alive");
    await waitFor(() => expect(shown(term)).toBe("alive"));

    await act(async () => core.transition(id, "CRASHED"));
    // While it drains, the screen already takes no input and keeps no focus.
    expect(term.options.disableStdin).toBe(true);
    expect(term.options.cursorInactiveStyle).toBe("none");
    expect(term.blurred).toBe(1);
    // What the CLI printed before its session ended is drained, keys are not sent.
    core.terminalOutput(id, " last words");
    term.type("ls\r");
    core.endTerminal(id);
    await waitFor(() => expect(shown(term)).toBe(`alive last words${SESSION_ENDED_NOTE}`));
    const reads = core.callsTo("readTerminal").length;
    await settle();

    expect(core.callsTo("readTerminal")).toHaveLength(reads);
    expect(core.callsTo("writeTerminal")).toEqual([]);
  });

  it("gives up draining after a bounded number of reads when the session never says it ended", async () => {
    const { core, agents } = coreWith("alpha");
    const id = agents[0].agent_id;
    await renderApp(core);
    const term = await attached("alpha");
    core.terminalOutput(id, "alive");
    await waitFor(() => expect(shown(term)).toBe("alive"));
    // From now on every read answers at once with nothing, never `ended`.
    let reads = 0;
    core.readTerminal = async (_agentId, _sessionId, after) => {
      reads += 1;
      return { data: "", next: after ?? 0, dropped: 0, ended: false };
    };

    await act(async () => core.transition(id, "CRASHED"));
    // Answers the read that was already waiting (the Core bounds every wait).
    core.terminalOutput(id, "!");

    await waitFor(() => expect(shown(term)).toBe(`alive!${SESSION_ENDED_NOTE}`));
    await settle();
    expect(reads).toBeLessThanOrEqual(FINAL_READS);
  });

  it("drops the late result of an old session after a restart and starts the new one on a clean screen", async () => {
    const { core, agents, sessions } = coreWith("alpha");
    const id = agents[0].agent_id;
    const late = deferred<TerminalSliceDto>();
    const original = core.readTerminal.bind(core);
    const readSessions: string[] = [];
    core.readTerminal = (agentId, sessionId, after) => {
      readSessions.push(sessionId);
      return sessionId === sessions[0] ? late.promise : original(agentId, sessionId, after);
    };
    await renderApp(core);
    const term = await attached("alpha");
    await waitFor(() => expect(readSessions).toEqual([sessions[0]]));

    // The restart replaces the session; the old read is still in flight.
    await act(async () => {
      await core.restartAgent(id);
    });
    await waitFor(() => expect(core.callsTo("agentTerminal")).toHaveLength(2));
    const next = core.terminals.get(id)!.session_id;
    expect(next).not.toBe(sessions[0]);
    core.terminalOutput(id, "new session");
    await waitFor(() => expect(shown(term)).toBe("new session"));

    await act(async () => late.resolve({ data: base64("OLD SESSION"), next: 11, dropped: 0, ended: true }));
    await settle();

    expect(xterm.instances).toHaveLength(1);
    expect(term.resets).toBe(2);
    expect(shown(term)).toBe("new session");
    expect(readSessions.at(-1)).toBe(next);
    expect(readSessions.filter((session) => session === sessions[0])).toHaveLength(1);
    expect(term.disposed).toBe(0);
  });

  it("attaches again when a restart passes unseen: the Agent is READY before and after, with a new snapshot", async () => {
    const { core, agents } = coreWith("alpha");
    const id = agents[0].agent_id;
    await renderApp(core);
    const term = await attached("alpha");
    core.terminalOutput(id, "first");
    await waitFor(() => expect(shown(term)).toBe("first"));

    await act(async () => {
      core.openTerminal(id);
      core.transition(id, "READY");
    });
    core.terminalOutput(id, "second");

    await waitFor(() => expect(shown(term)).toBe("second"));
    expect(term.resets).toBe(2);
  });

  it("pauses reading while the window is hidden and goes on from the same cursor", async () => {
    const { core, agents } = coreWith("alpha");
    const id = agents[0].agent_id;
    await renderApp(core);
    const term = await attached("alpha");
    await waitFor(() => expect(core.callsTo("readTerminal")).toHaveLength(1));

    setVisibility("hidden");
    core.terminalOutput(id, "A");
    await waitFor(() => expect(shown(term)).toBe("A"));
    core.terminalOutput(id, "B");
    await settle();
    expect(core.callsTo("readTerminal")).toHaveLength(1);
    expect(shown(term)).toBe("A");

    setVisibility("visible");
    await waitFor(() => expect(shown(term)).toBe("AB"));
    expect(core.callsTo("readTerminal").map((args) => args[2])).toEqual([null, 1, 2]);
  });

  it("disposes the emulator and its listeners exactly once, and reads no more, when the card goes away", async () => {
    const { core, agents } = coreWith("alpha");
    const { unmount } = await renderApp(core);
    const term = await attached("alpha");
    await waitFor(() => expect(core.callsTo("readTerminal")).toHaveLength(1));

    unmount();
    const reads = core.callsTo("readTerminal").length;
    core.terminalOutput(agents[0].agent_id, "after");
    term.type("x");
    await settle();

    expect(term.disposed).toBe(1);
    expect(xterm.observers.every((observer) => observer.disconnected)).toBe(true);
    expect(shown(term)).toBe("");
    expect(core.callsTo("readTerminal")).toHaveLength(reads);
    expect(core.callsTo("writeTerminal")).toEqual([]);
  });

  it("disposes each emulator once under StrictMode too", async () => {
    const { core } = coreWith("alpha");
    const { unmount } = await renderApp(core, { strict: true });
    await attached("alpha");
    await settle();

    unmount();

    expect(xterm.instances.length).toBeGreaterThan(0);
    expect(xterm.instances.every((term) => term.disposed === 1)).toBe(true);
  });
});

describe("Terminal input", () => {
  it("coalesces what is typed in one frame into one call", async () => {
    const { core, agents, sessions } = coreWith("alpha");
    await renderApp(core);
    const term = await attached("alpha");

    term.type("l");
    term.type("s");
    term.type("\r");
    await waitFor(() => expect(core.callsTo("writeTerminal")).toHaveLength(1));

    expect(core.callsTo("writeTerminal")[0]).toEqual([agents[0].agent_id, sessions[0], "ls\r"]);
  });

  it("sends in order and never in parallel: what is typed during a call waits for it", async () => {
    const { core } = coreWith("alpha");
    const first = deferred<void>();
    const original = core.writeTerminal.bind(core);
    let calls = 0;
    core.writeTerminal = async (agentId, sessionId, data) => {
      calls += 1;
      await original(agentId, sessionId, data);
      if (calls === 1) await first.promise;
    };
    await renderApp(core);
    const term = await attached("alpha");

    term.type("a");
    await waitFor(() => expect(calls).toBe(1));
    term.type("b");
    term.type("c");
    await settle();
    expect(core.callsTo("writeTerminal").map((args) => args[2])).toEqual(["a"]);

    await act(async () => first.resolve());
    await waitFor(() => expect(core.callsTo("writeTerminal").map((args) => args[2])).toEqual(["a", "bc"]));
  });

  it("splits a large input at 16 KiB of UTF-8 without cutting a character, in order", async () => {
    const { core } = coreWith("alpha");
    await renderApp(core);
    const term = await attached("alpha");
    const pasted = `${"€".repeat(6000)}${"\u{1F600}".repeat(3000)}x`;

    term.type(pasted);
    await waitFor(() =>
      expect(core.callsTo("writeTerminal").map((args) => args[2]).join("")).toBe(pasted),
    );

    const chunks = core.callsTo("writeTerminal").map((args) => args[2] as string);
    const encoder = new TextEncoder();
    expect(chunks.length).toBeGreaterThan(1);
    expect(chunks.every((chunk) => chunk !== "" && encoder.encode(chunk).length <= 16 * 1024)).toBe(true);
    expect(chunks.every((chunk) => !/[\ud800-\udbff]$/.test(chunk) && !/^[\udc00-\udfff]/.test(chunk))).toBe(true);
  });

  it("reports a refused write and keeps the terminal", async () => {
    const { core } = coreWith("alpha");
    core.writeTerminal = async () => {
      throw errorDto("terminal.session_mismatch", "Not the active session");
    };
    await renderApp(core);
    const term = await attached("alpha");

    term.type("x");

    const alert = await within(card("alpha")).findByRole("alert");
    expect(alert).toHaveTextContent("Not the active session");
    expect(alert).not.toHaveTextContent("terminal.session_mismatch");
    expect(term.disposed).toBe(0);
  });

  it("keeps two terminal cards apart: input and output never cross", async () => {
    const { core, agents, sessions } = coreWith("alpha", "beta");
    core.terminalOutput(agents[0].agent_id, "from alpha");
    core.terminalOutput(agents[1].agent_id, "from beta");
    await renderApp(core);
    const alpha = await attached("alpha");
    const beta = await attached("beta");
    await waitFor(() => expect(shown(alpha)).toBe("from alpha"));
    await waitFor(() => expect(shown(beta)).toBe("from beta"));

    alpha.type("to alpha");
    await waitFor(() => expect(core.callsTo("writeTerminal")).toHaveLength(1));
    beta.type("to beta");
    await waitFor(() => expect(core.callsTo("writeTerminal")).toHaveLength(2));
    core.terminalOutput(agents[1].agent_id, "!");
    await waitFor(() => expect(shown(beta)).toBe("from beta!"));

    expect(core.callsTo("writeTerminal")).toEqual([
      [agents[0].agent_id, sessions[0], "to alpha"],
      [agents[1].agent_id, sessions[1], "to beta"],
    ]);
    expect(shown(alpha)).toBe("from alpha");
    const reads = core.callsTo("readTerminal");
    expect(reads.every((args) => (args[0] === agents[0].agent_id) === (args[1] === sessions[0]))).toBe(true);
  });

  it("keeps keys typed in the terminal from reaching the card and the app, and a click focuses it", async () => {
    const { core } = coreWith("alpha");
    const { user } = await renderApp(core);
    const term = await attached("alpha");
    const spy = vi.fn();
    document.addEventListener("keydown", spy);
    try {
      const slot = within(card("alpha")).getByRole("group", { name: "alpha terminal" });
      fireEvent.keyDown(slot, { key: "Enter" });
      fireEvent.keyDown(term.box!, { key: " " });
      expect(spy).not.toHaveBeenCalled();

      await user.click(slot);
      expect(term.focused).toBe(1);
      expect(card("alpha")).toHaveAttribute("aria-current", "true");
    } finally {
      document.removeEventListener("keydown", spy);
    }
  });
});

describe("Terminal resize", () => {
  const resizes = (core: FakeCore) => core.callsTo("resizeTerminal").map((args) => [args[2], args[3]]);

  it("fits the box right after attaching and tells the Core the size it has now", async () => {
    const { core, agents, sessions } = coreWith("alpha");
    xterm.dimensions = { cols: 50, rows: 12 };
    await renderApp(core);
    const term = await attached("alpha");

    await waitFor(() => expect(core.callsTo("resizeTerminal")).toHaveLength(1));

    expect(core.callsTo("resizeTerminal")[0]).toEqual([agents[0].agent_id, sessions[0], 50, 12]);
    expect([term.cols, term.rows]).toEqual([50, 12]);
  });

  it("does not tell the Core a size it already has", async () => {
    const { core } = coreWith("alpha");
    xterm.dimensions = { cols: 80, rows: 24 };
    await renderApp(core);
    await attached("alpha");

    for (let index = 0; index < 3; index += 1) xterm.observers[0].callback();
    await new Promise((resolve) => setTimeout(resolve, 250));

    expect(core.callsTo("resizeTerminal")).toEqual([]);
  });

  it("debounces a burst of changes into one call with the last size", async () => {
    const { core } = coreWith("alpha");
    xterm.dimensions = { cols: 80, rows: 24 };
    await renderApp(core);
    const term = await attached("alpha");

    for (const [cols, rows] of [
      [60, 20],
      [70, 22],
      [100, 30],
    ]) {
      xterm.dimensions = { cols, rows };
      xterm.observers[0].callback();
    }
    // The emulator follows at once; the Core hears once the box has settled.
    expect([term.cols, term.rows]).toEqual([100, 30]);
    await new Promise((resolve) => setTimeout(resolve, 60));
    expect(resizes(core)).toEqual([]);
    await waitFor(() => expect(resizes(core)).toEqual([[100, 30]]));
    await settle();
    expect(resizes(core)).toEqual([[100, 30]]);
  });

  it("clamps to the sizes the Core accepts and ignores a box it cannot measure", async () => {
    const { core } = coreWith("alpha");
    xterm.dimensions = { cols: 80, rows: 24 };
    await renderApp(core);
    const term = await attached("alpha");

    xterm.dimensions = { cols: 5, rows: 2 };
    xterm.observers[0].callback();
    await waitFor(() => expect(resizes(core)).toEqual([[20, 5]]));
    expect([term.cols, term.rows]).toEqual([20, 5]);

    xterm.dimensions = { cols: 900, rows: 400.7 };
    xterm.observers[0].callback();
    await waitFor(() => expect(resizes(core)).toEqual([[20, 5], [400, 200]]));
    expect([term.cols, term.rows]).toEqual([400, 200]);

    xterm.dimensions = { cols: Number.NaN, rows: 30 };
    xterm.observers[0].callback();
    xterm.dimensions = undefined;
    xterm.observers[0].callback();
    vi.spyOn(Element.prototype, "clientWidth", "get").mockReturnValue(0);
    xterm.dimensions = { cols: 30, rows: 10 };
    xterm.observers[0].callback();
    await settle();
    await new Promise((resolve) => setTimeout(resolve, 200));
    expect(resizes(core)).toEqual([[20, 5], [400, 200]]);
    expect([term.cols, term.rows]).toEqual([400, 200]);
  });

  it("sends the sizes of a session only to that session, and none after it ended", async () => {
    const { core, agents } = coreWith("alpha");
    xterm.dimensions = { cols: 80, rows: 24 };
    await renderApp(core);
    await attached("alpha");

    await act(async () => core.transition(agents[0].agent_id, "STOPPED"));
    xterm.dimensions = { cols: 120, rows: 40 };
    xterm.observers[0].callback();
    await new Promise((resolve) => setTimeout(resolve, 250));

    expect(core.callsTo("resizeTerminal")).toEqual([]);
  });
});

describe("Interaction modes", () => {
  it("keeps structured Agents on the mini-terminal, with no emulator and no terminal call", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const core = new FakeCore({ agents: [alpha] });
    await renderApp(core);
    await settle();

    expect(within(card("alpha")).getByRole("log", { name: "alpha output" })).toBeInTheDocument();
    expect(within(card("alpha")).queryByRole("group", { name: "alpha terminal" })).toBeNull();
    expect(xterm.instances).toEqual([]);
    expect(core.callsTo("agentTerminal")).toEqual([]);
  });

  it("does not poll the structured output of a terminal-mode Agent, in its card or in the console", async () => {
    const { core } = coreWith("alpha");
    const { user } = await renderApp(core);
    await attached("alpha");
    await user.click(card("alpha"));
    await settle();

    expect(core.callsTo("agentOutput")).toEqual([]);
  });

  it("explains terminal mode in the direct chat, keeps the controls and types a sent instruction into the terminal", async () => {
    const { core, agents, sessions } = coreWith("alpha");
    const { user } = await renderApp(core);
    await attached("alpha");
    await openChat(user, "alpha");

    expect(screen.getByText(/^This agent runs in terminal mode/)).toBeInTheDocument();
    const input = screen.getByRole("textbox", { name: "Instruction for alpha" });
    expect(input).toBeEnabled();
    expect(screen.getByRole("button", { name: "Send" })).toBeDisabled();
    await user.type(input, "run the tests");
    await user.click(screen.getByRole("button", { name: "Send" }));
    await waitFor(() => expect(core.callsTo("writeTerminal")).toHaveLength(1));
    expect(core.callsTo("writeTerminal")[0]).toEqual([agents[0].agent_id, sessions[0], "run the tests\r"]);
    expect(core.callsTo("sendToAgent")).toEqual([]);
    expect(screen.queryByRole("log")).toBeNull();
    expect(screen.getAllByRole("button", { name: "Stop" }).length).toBeGreaterThan(0);
    expect(screen.getAllByRole("button", { name: "Restart" }).length).toBeGreaterThan(0);
  });

  it("starts, stops and restarts a terminal-mode Agent from its controls, with one session at a time", async () => {
    const agent = terminalAgent("alpha", "STOPPED");
    const core = new FakeCore({ agents: [agent] });
    const { user } = await renderApp(core);
    const fromMenu = async (action: string) => {
      fireEvent.contextMenu(card("alpha"), { clientX: 0, clientY: 0 });
      await user.click(screen.getByRole("menuitem", { name: new RegExp("^" + action) }));
    };

    await user.click(within(card("alpha")).getByRole("button", { name: "Start" }));
    const emulator = await attached("alpha");
    core.terminalOutput(agent.agent_id, "one");
    await waitFor(() => expect(shown(emulator)).toBe("one"));

    await fromMenu("Restart");
    await waitFor(() => expect(core.callsTo("agentTerminal")).toHaveLength(2));
    core.terminalOutput(agent.agent_id, "two");
    await waitFor(() => expect(shown(emulator)).toBe("two"));

    await fromMenu("Stop");
    await waitFor(() => expect(shown(emulator)).toContain(SESSION_ENDED));
    expect(xterm.instances).toHaveLength(1);
    expect(core.maxConcurrentTerminalReads).toBe(1);
  });

  it("shows the mode on the back of the card", async () => {
    const structured = makeAgent({ display_name: "plain", state: "CREATED" });
    const core = new FakeCore({ agents: [structured, terminalAgent("shell", "STOPPED")] });
    await renderApp(core);

    // Until the card is flipped its back is hidden, so it has no accessible name to query by.
    const mode = (name: string) => {
      const back = document.querySelector<HTMLElement>(`[aria-label="${name} details"]`);
      return within(within(back!).getByText("interaction").parentElement as HTMLElement);
    };
    expect(mode("plain").getByText("structured")).toBeInTheDocument();
    expect(mode("shell").getByText("terminal")).toBeInTheDocument();
  });
});
