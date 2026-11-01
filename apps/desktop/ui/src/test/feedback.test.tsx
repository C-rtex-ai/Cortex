import { act, render, renderHook, screen } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { FeedbackStack } from "../components/FeedbackStack";
import { useAgentCommands } from "../components/useAgentCommands";
import { AgentsProvider } from "../state/AgentsProvider";
import {
  FEEDBACK_LIFETIME_MS,
  FEEDBACK_LIMIT,
  FeedbackProvider,
  useFeedback,
} from "../state/FeedbackProvider";
import { FakeCore, deferred, errorDto, makeAgent } from "./fakeCore";

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

function mount() {
  const view = renderHook(() => useFeedback(), { wrapper: FeedbackProvider });
  return view;
}

describe("FeedbackProvider", () => {
  it("shows a message, and a success or info one passes by itself while an error stays longer", () => {
    const { result } = mount();

    act(() => {
      result.current.show({ tone: "success", text: "Paused alpha" });
      result.current.show({ tone: "info", text: "Busy" });
      result.current.show({ tone: "error", text: "Could not start beta" });
    });
    expect(result.current.items.map((item) => item.text)).toEqual(["Paused alpha", "Busy", "Could not start beta"]);

    act(() => void vi.advanceTimersByTime(FEEDBACK_LIFETIME_MS.success));
    expect(result.current.items.map((item) => item.text)).toEqual(["Busy", "Could not start beta"]);
    act(() => void vi.advanceTimersByTime(FEEDBACK_LIFETIME_MS.info - FEEDBACK_LIFETIME_MS.success));
    expect(result.current.items.map((item) => item.text)).toEqual(["Could not start beta"]);
    act(() => void vi.advanceTimersByTime(FEEDBACK_LIFETIME_MS.error));
    expect(result.current.items).toEqual([]);
  });

  it("keeps a progress note until it is replaced by its outcome, which then passes by itself", () => {
    const { result } = mount();
    let id = 0;
    act(() => {
      id = result.current.show({ tone: "progress", text: "Starting alpha…" });
    });
    act(() => void vi.advanceTimersByTime(10 * 60_000));
    expect(result.current.items).toHaveLength(1);

    act(() => result.current.update(id, { tone: "success", text: "Started alpha" }));

    expect(result.current.items).toEqual([{ id, tone: "success", text: "Started alpha" }]);
    act(() => void vi.advanceTimersByTime(FEEDBACK_LIFETIME_MS.success));
    expect(result.current.items).toEqual([]);
  });

  it("ignores the outcome of a message that is already gone", () => {
    const { result } = mount();
    let id = 0;
    act(() => {
      id = result.current.show({ tone: "progress", text: "Stopping alpha…" });
    });
    act(() => result.current.dismiss(id));

    act(() => result.current.update(id, { tone: "success", text: "Stopped alpha" }));

    expect(result.current.items).toEqual([]);
    act(() => void vi.advanceTimersByTime(60_000));
    expect(result.current.items).toEqual([]);
  });

  it("never shows more than its limit: a new message pushes the oldest out", () => {
    const { result } = mount();

    act(() => {
      for (let index = 1; index <= FEEDBACK_LIMIT + 3; index++) {
        result.current.show({ tone: "error", text: `message ${index}` });
      }
    });

    expect(result.current.items).toHaveLength(FEEDBACK_LIMIT);
    expect(result.current.items[0]?.text).toBe("message 4");
    expect(result.current.items.at(-1)?.text).toBe(`message ${FEEDBACK_LIMIT + 3}`);
  });

  it("dismisses one message without disturbing the others, and leaves no timer behind", () => {
    const { result, unmount } = mount();
    let first = 0;
    act(() => {
      first = result.current.show({ tone: "success", text: "one" });
      result.current.show({ tone: "success", text: "two" });
    });

    act(() => result.current.dismiss(first));
    expect(result.current.items.map((item) => item.text)).toEqual(["two"]);

    unmount();
    expect(vi.getTimerCount()).toBe(0);
  });
});

describe("FeedbackStack", () => {
  it("announces an error at once and the rest politely, each with a Dismiss", () => {
    function Probe() {
      const feedback = useFeedback();
      return (
        <button
          onClick={() => {
            feedback.show({ tone: "success", text: "Paused alpha" });
            feedback.show({ tone: "error", text: "Could not start beta", detail: "Install it, then try again." });
          }}
        >
          go
        </button>
      );
    }
    render(
      <FeedbackProvider>
        <Probe />
        <FeedbackStack />
      </FeedbackProvider>,
    );

    act(() => screen.getByRole("button", { name: "go" }).click());

    expect(screen.getByRole("status")).toHaveTextContent("Paused alpha");
    expect(screen.getByRole("alert")).toHaveTextContent("Could not start beta");
    expect(screen.getByRole("alert")).toHaveTextContent("Install it, then try again.");
    expect(screen.getAllByRole("button", { name: /Dismiss/ })).toHaveLength(2);
  });

  it("renders nothing without a message", () => {
    const { container } = render(
      <FeedbackProvider>
        <FeedbackStack />
      </FeedbackProvider>,
    );
    expect(container).toBeEmptyDOMElement();
  });

  it("cannot be used outside its provider", () => {
    const error = vi.spyOn(console, "error").mockImplementation(() => {});
    expect(() => renderHook(() => useFeedback())).toThrow(/FeedbackProvider/);
    error.mockRestore();
  });
});

describe("useAgentCommands", () => {
  function wrapperFor(core: FakeCore) {
    return function Wrapper({ children }: { children: ReactNode }) {
      return (
        <AgentsProvider client={core}>
          <FeedbackProvider>{children}</FeedbackProvider>
        </AgentsProvider>
      );
    };
  }

  async function mountCommands(core: FakeCore) {
    const view = renderHook(
      () => ({ run: useAgentCommands(), feedback: useFeedback() }),
      { wrapper: wrapperFor(core) },
    );
    await act(async () => void (await vi.advanceTimersByTimeAsync(0)));
    return view;
  }

  it("says another command is still running when the Agent already has one in flight, and sends nothing twice", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "STOPPED" });
    const core = new FakeCore({ agents: [alpha] });
    const starting = deferred<ReturnType<typeof makeAgent>>();
    const start = vi.spyOn(core, "startAgent").mockImplementation(async () => starting.promise);
    const { result } = await mountCommands(core);

    let first!: Promise<unknown>;
    let second!: Awaited<ReturnType<typeof result.current.run>>;
    await act(async () => {
      first = result.current.run("start", alpha);
      second = await result.current.run("start", alpha);
    });

    expect(second).toEqual({ ok: false, error: null });
    expect(start).toHaveBeenCalledTimes(1);
    expect(result.current.feedback.items.map((item) => [item.tone, item.text])).toEqual([
      ["progress", "Starting alpha…"],
      ["info", "alpha is still busy with another command"],
    ]);

    await act(async () => {
      starting.resolve({ ...alpha, state: "READY" });
      await first;
    });
    expect(result.current.feedback.items.map((item) => [item.tone, item.text])).toEqual([
      ["success", "Started alpha"],
      ["info", "alpha is still busy with another command"],
    ]);
  });

  it("reports the Core's message and remediation when it refuses, and returns the error", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const core = new FakeCore({ agents: [alpha] });
    vi.spyOn(core, "pauseAgent").mockRejectedValue(
      errorDto("agent.state_conflict", "alpha is replying", { remediation: "Pause it once the reply ends." }),
    );
    const { result } = await mountCommands(core);

    let outcome!: Awaited<ReturnType<typeof result.current.run>>;
    await act(async () => {
      outcome = await result.current.run("pause", alpha);
    });

    expect(outcome.ok).toBe(false);
    expect(result.current.feedback.items).toMatchObject([
      {
        tone: "error",
        text: "Could not pause alpha",
        detail: "alpha is replying Pause it once the reply ends.",
      },
    ]);
  });
});
