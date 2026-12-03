import { screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { Recording } from "../audio";
import { startRecording, toDictationWav } from "../audio";
import type { OutputLineDto } from "../api/types";
import { FakeCore, errorDto, makeAgent } from "./fakeCore";
import { chatPane, openChat, openPage, renderApp } from "./renderApp";

// The microphone and the decoder are the browser's; the tests record "audio" of their own.
vi.mock("../audio", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../audio")>()),
  startRecording: vi.fn(),
  toDictationWav: vi.fn(),
}));

const recorded = new Blob([new Uint8Array([0x1a, 0x45, 0xdf, 0xa3, 1, 2])], { type: "audio/webm" });
let cancelled = 0;

beforeEach(() => {
  cancelled = 0;
  vi.mocked(startRecording).mockImplementation(
    async (): Promise<Recording> => ({
      stop: async () => ({ clip: recorded, durationMs: 4200 }),
      cancel: () => {
        cancelled += 1;
      },
    }),
  );
  vi.mocked(toDictationWav).mockResolvedValue(new Uint8Array(64));
  URL.createObjectURL = vi.fn(() => "blob:clip");
  URL.revokeObjectURL = vi.fn();
  vi.spyOn(HTMLMediaElement.prototype, "play").mockImplementation(async function (this: HTMLMediaElement) {
    this.dispatchEvent(new Event("play"));
  });
  vi.spyOn(HTMLMediaElement.prototype, "pause").mockImplementation(function (this: HTMLMediaElement) {
    this.dispatchEvent(new Event("pause"));
  });
});

afterEach(() => {
  vi.restoreAllMocks();
});

const group = () => within(screen.getByRole("region", { name: "Main group" }));
const field = () => group().getByRole("textbox", { name: "Message for the main group" });

describe("Voice messages (WIT-48)", () => {
  it("dictates into the group's field for review, then sends the text with its clip, which plays in the post", async () => {
    const alpha = makeAgent({ display_name: "Builder", state: "READY" });
    const core = new FakeCore({ agents: [alpha] });
    core.heard = "ahn arroba builder rode os os testes";
    const { user } = await renderApp(core);
    await openPage(user, "Chats");

    await user.type(field(), "Oi.");
    await user.click(group().getByRole("button", { name: "Dictate" }));
    expect(await group().findByText(/Recording 0:00/)).toBeInTheDocument();
    // Nothing is sent while the recording runs.
    expect(group().getByRole("button", { name: "Send" })).toBeDisabled();
    await user.click(group().getByRole("button", { name: "Stop recording" }));

    await waitFor(() => expect(field()).toHaveValue("Oi. @Builder rode os testes."));
    expect(core.callsTo("transcribeVoice")).toEqual([[64, ["Builder"]]]);
    const chips = within(group().getByRole("list", { name: "Mentions and references" }));
    expect(chips.getByRole("group", { name: "Voice message, 0:04" })).toBeInTheDocument();
    // One clip per message: removing it is how to record again.
    expect(group().getByRole("button", { name: "Dictate" })).toBeDisabled();

    await user.click(group().getByRole("button", { name: "Send" }));
    const clip = { id: "1".padStart(32, "0"), duration_ms: 4200 };
    expect(core.callsTo("postToGroup")).toEqual([["Oi. @Builder rode os testes.", [], clip]]);
    await waitFor(() => expect(field()).toHaveValue(""));
    expect(group().queryByRole("list", { name: "Mentions and references" })).toBeNull();

    const post = await within(group().getByRole("list", { name: "Messages" })).findByRole("listitem", { name: "User" });
    await user.click(within(post).getByRole("button", { name: "Play voice message" }));
    expect(core.callsTo("readVoiceClip")).toEqual([[clip.id]]);
    expect(await within(post).findByRole("button", { name: "Pause voice message" })).toBeInTheDocument();
  });

  it("drops a cancelled recording, and says so when nothing was heard", async () => {
    const core = new FakeCore({ agents: [] });
    core.heard = "  mmm [BLANK_AUDIO] ";
    const { user } = await renderApp(core);
    await openPage(user, "Chats");

    await user.click(group().getByRole("button", { name: "Dictate" }));
    await user.click(await group().findByRole("button", { name: "Cancel recording" }));
    expect(cancelled).toBe(1);
    // Escape cancels too.
    await user.click(group().getByRole("button", { name: "Dictate" }));
    await group().findByRole("button", { name: "Stop recording" });
    await user.keyboard("{Escape}");
    await waitFor(() => expect(cancelled).toBe(2));
    expect(core.callsTo("transcribeVoice")).toEqual([]);

    await user.click(group().getByRole("button", { name: "Dictate" }));
    await user.click(await group().findByRole("button", { name: "Stop recording" }));
    expect(await group().findByRole("alert")).toHaveTextContent("Nothing was heard in the recording");
    expect(field()).toHaveValue("");
  });

  it("falls back to Windows speech without Whisper, and offers to install Whisper when that fails too", async () => {
    const core = new FakeCore({ agents: [] });
    core.speech = { ...core.speech, engine: "windows" };
    core.dictationRefusal = errorDto("speech.unavailable", "Windows online speech recognition is off", {
      remediation: "Turn it on in Windows Settings > Privacy & security > Speech, or install local Whisper.",
    });
    const { user } = await renderApp(core);
    await openPage(user, "Chats");

    await user.click(group().getByRole("button", { name: "Dictate" }));

    const alert = await group().findByRole("alert");
    expect(alert).toHaveTextContent("Windows online speech recognition is off");
    expect(cancelled).toBe(1);
    await user.click(within(alert).getByRole("button", { name: "Install local Whisper" }));
    expect(core.callsTo("installWhisper")).toEqual([[]]);
    expect(await group().findByText("Installing local Whisper… 0%")).toBeInTheDocument();
    expect(group().getByRole("button", { name: "Dictate" })).toBeDisabled();
  });

  it("dictates with Windows speech when it works", async () => {
    const core = new FakeCore({ agents: [] });
    core.speech = { ...core.speech, engine: "windows" };
    core.heard = "check the build";
    const { user } = await renderApp(core);
    await openPage(user, "Chats");

    await user.click(group().getByRole("button", { name: "Dictate" }));
    await user.click(await group().findByRole("button", { name: "Stop recording" }));

    await waitFor(() => expect(field()).toHaveValue("Check the build."));
    expect(core.callsTo("startDictation")).toEqual([[]]);
    expect(core.callsTo("stopDictation")).toEqual([[]]);
    expect(core.callsTo("transcribeVoice")).toEqual([]);
  });

  it("sends a dictated instruction in a direct chat with its clip, and plays the clip in the feed", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const core = new FakeCore({ agents: [alpha] });
    core.heard = "run the tests";
    const clip = { id: "f".repeat(32), duration_ms: 65_000 };
    core.voiceClips.set(clip.id, new Uint8Array([1]));
    const line: OutputLineDto = {
      seq: 0,
      stream: "event",
      text: JSON.stringify({ at: "2026-11-22T12:00:00Z", kind: "message", from: { type: "user" }, text: "earlier", voice: clip }),
      at: null,
    };
    core.output.set(alpha.agent_id, [line]);
    const { user } = await renderApp(core);
    await openChat(user, "alpha");
    const pane = within(chatPane());

    const earlier = await pane.findByRole("group", { name: "Voice message, 1:05" });
    await user.click(within(earlier).getByRole("button", { name: "Play voice message" }));
    expect(core.callsTo("readVoiceClip")).toEqual([[clip.id]]);

    await user.click(pane.getByRole("button", { name: "Dictate" }));
    await user.click(await pane.findByRole("button", { name: "Stop recording" }));
    const input = pane.getByRole("textbox", { name: "Instruction for alpha" });
    await waitFor(() => expect(input).toHaveValue("Run the tests."));
    await user.type(input, "{Enter}");

    expect(core.callsTo("sendToAgent")).toEqual([
      // The fake numbers its clips: the one set up front is the first.
      [alpha.agent_id, "Run the tests.", [], { id: "2".padStart(32, "0"), duration_ms: 4200 }],
    ]);
  });

  it("names a clip that is no longer kept instead of playing it", async () => {
    const core = new FakeCore({ agents: [] });
    core.addGroupPost({
      author_kind: "user",
      author_agent_id: null,
      author_name: "User",
      text: "old",
      voice: { id: "e".repeat(32), duration_ms: 1000 },
    });
    const { user } = await renderApp(core);
    await openPage(user, "Chats");

    const post = await within(group().getByRole("list", { name: "Messages" })).findByRole("listitem", { name: "User" });
    await user.click(within(post).getByRole("button", { name: "Play voice message" }));

    expect(await within(post).findByText("This voice clip is no longer kept")).toBeInTheDocument();
    expect(within(post).getByRole("button", { name: "Play voice message" })).toBeDisabled();
  });
});

describe("What is new in Chats (WIT-48)", () => {
  it("marks Chats until it is opened and shows its intro once, until dismissed", async () => {
    localStorage.clear();
    const { user } = await renderApp(new FakeCore({ agents: [] }));
    const chats = () =>
      within(screen.getByRole("navigation", { name: "Primary" })).getByRole("button", { name: /^Chats/ });
    expect(chats()).toHaveTextContent("New");

    await openPage(user, "Chats");

    await waitFor(() => expect(chats()).not.toHaveTextContent("New"));
    const intro = screen.getByRole("region", { name: "New in Chats" });
    expect(within(intro).getByText(/Main group/)).toBeInTheDocument();
    await user.click(within(intro).getByRole("button", { name: "Got it" }));
    expect(screen.queryByRole("region", { name: "New in Chats" })).toBeNull();
    expect(localStorage.getItem("cortex.new.chats.intro")).toBe("1");
    expect(localStorage.getItem("cortex.new.chats.visited")).toBe("1");
  });
});
